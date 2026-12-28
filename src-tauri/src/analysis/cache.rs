// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine evaluation cache (`engine_evals`) keyed by deterministic SHA-256
//! cache keys (`docs/SPEC.md` Part 4.8; `docs/DECISIONS.md` ADR-013 #2).
//!
//! Only completed searches are stored. Exact key matches are required by default;
//! reusing a stronger cached profile is strictly opt-in and always carries a
//! human-readable settings label so profiles are never silently mixed.
//! Clearing `engine_evals` never erases `move_analysis` because analysed move
//! details are snapshotted directly inside `move_analysis`.

use std::time::SystemTime;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use shakmaty::{EnPassantMode, fen::Fen};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::engine::{
    AnalysisProfile, CacheKeyInput, EngineInfo, PvLine, SearchResult, ValidatedPosition,
    compute_cache_key,
};
use crate::error::{AppError, AppResult};
use crate::logging::format_utc_rfc3339;

/// Controls whether cache lookups may offer a stronger cached profile with an explicit label.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CacheReuseMode {
    /// Default: require an exact `engine_evals.cache_key` match.
    #[default]
    ExactOnly,
    /// Explicit opt-in: allow reusing a strictly stronger entry for the same engine,
    /// full 6-field FEN (at `halfmove_clock == 0` so history cannot affect repetitions),
    /// `searchmoves`, and `tb_set`, ALWAYS returning a settings label.
    AllowStrongerLabeled,
}

/// Decoded row from `engine_evals`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedEval {
    pub cache_key: String,
    pub fen: String,
    pub engine_name: String,
    pub engine_sha256: String,
    pub limit_type: String,
    pub limit_value: u64,
    pub multipv: u8,
    pub searchmoves: Option<String>,
    pub tb_set: Option<String>,
    pub threads: Option<u32>,
    pub hash_mb: Option<u32>,
    pub depth: Option<u32>,
    pub nodes: Option<u64>,
    pub lines: Vec<PvLine>,
    pub bestmove: Option<String>,
    pub created_at: String,
}

impl CachedEval {
    /// Formats a clear label describing the cached search settings (Part 4.8).
    #[must_use]
    pub fn settings_label(&self) -> String {
        let mut parts = vec![
            format!("{} {}", self.limit_type, self.limit_value),
            format!("multipv {}", self.multipv),
        ];
        if let Some(t) = self.threads {
            parts.push(format!("threads {t}"));
        }
        if let Some(h) = self.hash_mb {
            parts.push(format!("hash {h}MB"));
        }
        parts.join(", ")
    }
}

/// Outcome of a cache lookup, explicitly distinguishing exact hits from labeled stronger reuses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheLookupResult {
    pub eval: CachedEval,
    pub is_exact_match: bool,
    /// Always `Some(...)` when `is_exact_match == false` so profiles are never mixed silently.
    pub reused_settings_label: Option<String>,
}

/// Computes the canonical [`CacheKeyInput`] and SHA-256 `cache_key` matching `EngineActor`.
#[must_use]
pub fn build_cache_key_for_position(
    validated: &ValidatedPosition,
    engine_info: &EngineInfo,
    profile: AnalysisProfile,
    tb_set: Option<&str>,
) -> (CacheKeyInput, String) {
    let input = CacheKeyInput::from_parts(
        &validated.position_key,
        validated.halfmove_clock,
        &validated.prior_history_hash,
        &engine_info.id_name,
        &engine_info.engine_version,
        &engine_info.binary_sha256,
        profile,
        &validated.searchmoves,
        tb_set,
    );
    let key = compute_cache_key(&input);
    (input, key)
}

/// Formats canonical 6-field FEN stored in `engine_evals.fen`.
#[must_use]
pub fn canonical_full_fen(validated: &ValidatedPosition) -> String {
    Fen::from_position(&validated.current_pos, EnPassantMode::Legal).to_string()
}

/// Normalizes `searchmoves` into the DB representation (`None` when empty, sorted comma list otherwise).
#[must_use]
pub fn format_searchmoves_column(searchmoves: &[String]) -> Option<String> {
    let mut normalized: Vec<String> = searchmoves
        .iter()
        .map(|m| m.trim().to_ascii_lowercase())
        .filter(|m| !m.is_empty())
        .collect();
    if normalized.is_empty() {
        return None;
    }
    normalized.sort();
    normalized.dedup();
    Some(normalized.join(","))
}

/// Looks up an exact `engine_evals` row by `cache_key`.
pub fn lookup_eval(conn: &Connection, cache_key: &str) -> AppResult<Option<CachedEval>> {
    let row = conn
        .query_row(
            "SELECT cache_key, fen, engine_name, engine_sha256, limit_type, limit_value, \
                    multipv, searchmoves, tb_set, threads, hash_mb, depth, nodes, \
                    lines_json, bestmove, created_at \
             FROM engine_evals WHERE cache_key = ?1;",
            params![cache_key],
            map_eval_row,
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "lookup engine_evals by cache_key"))?;

    row.map(decode_eval_row).transpose()
}

/// Looks up an evaluation using either exact matching (default) or explicit labeled reuse
/// of a stronger cached profile (`docs/SPEC.md` Part 4.8).
pub fn lookup_eval_with_policy(
    conn: &Connection,
    full_fen: &str,
    input: &CacheKeyInput,
    mode: CacheReuseMode,
) -> AppResult<Option<CacheLookupResult>> {
    let exact_key = compute_cache_key(input);
    if let Some(eval) = lookup_eval(conn, &exact_key)? {
        return Ok(Some(CacheLookupResult {
            eval,
            is_exact_match: true,
            reused_settings_label: None,
        }));
    }

    if mode != CacheReuseMode::AllowStrongerLabeled || input.halfmove_clock != 0 {
        return Ok(None);
    }

    // Only reuse stronger entries when the limit type matches (`nodes` or `depth`),
    // `limit_value` is strictly greater, `multipv >= requested`, and the exact engine
    // binary, 6-field FEN (at halfmove 0), searchmoves, and tablebase set match.
    if input.limit_type != "nodes" && input.limit_type != "depth" {
        return Ok(None);
    }

    let searchmoves_col = format_searchmoves_column(&input.searchmoves);
    let sha_lower = input.binary_sha256.to_ascii_lowercase();
    let limit_i64 = i64::try_from(input.limit_value).unwrap_or(i64::MAX);
    let multipv_i64 = i64::from(input.multipv);

    let row = conn
        .query_row(
            "SELECT cache_key, fen, engine_name, engine_sha256, limit_type, limit_value, \
                    multipv, searchmoves, tb_set, threads, hash_mb, depth, nodes, \
                    lines_json, bestmove, created_at \
             FROM engine_evals \
             WHERE fen = ?1 \
               AND engine_name = ?2 \
               AND LOWER(engine_sha256) = ?3 \
               AND limit_type = ?4 \
               AND limit_value > ?5 \
               AND multipv >= ?6 \
               AND searchmoves IS ?7 \
               AND tb_set IS ?8 \
             ORDER BY limit_value DESC, multipv DESC, created_at DESC \
             LIMIT 1;",
            params![
                full_fen,
                &input.engine_name,
                &sha_lower,
                &input.limit_type,
                limit_i64,
                multipv_i64,
                searchmoves_col.as_deref(),
                input.tb_set.as_deref(),
            ],
            map_eval_row,
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "lookup stronger cached engine_eval"))?;

    let Some(raw) = row else {
        return Ok(None);
    };
    let eval = decode_eval_row(raw)?;
    let label = eval.settings_label();
    Ok(Some(CacheLookupResult {
        eval,
        is_exact_match: false,
        reused_settings_label: Some(label),
    }))
}

/// Persists a completed [`SearchResult`] into `engine_evals`.
///
/// Rejects incomplete non-terminal searches that contain zero PV lines so partial
/// or cancelled output can never poison the cache (`docs/SPEC.md` Part 4.8).
pub fn store_completed_eval(
    conn: &Connection,
    full_fen: &str,
    input: &CacheKeyInput,
    result: &SearchResult,
) -> AppResult<String> {
    if !result.is_terminal && result.lines.is_empty() {
        return Err(AppError::invalid_input(
            "Refusing to cache an incomplete engine search with no PV lines.",
            Some(format!("cache_key={}", result.cache_key)),
        ));
    }

    let expected_key = compute_cache_key(input);
    let cache_key = if result.cache_key.is_empty() {
        expected_key
    } else {
        result.cache_key.clone()
    };

    let lines_json = serde_json::to_string(&result.lines).map_err(|err| {
        AppError::internal(
            "Failed to serialize engine PV lines.",
            Some(err.to_string()),
        )
    })?;
    let searchmoves_col = format_searchmoves_column(&input.searchmoves);
    let created_at = format_utc_rfc3339(SystemTime::now());
    let limit_i64 = i64::try_from(input.limit_value).unwrap_or(i64::MAX);
    let depth_i64 = i64::from(result.depth);
    let nodes_i64 = i64::try_from(result.nodes).unwrap_or(i64::MAX);
    let threads_i64 = i64::from(result.threads);
    let hash_i64 = i64::from(result.hash_mb);
    let sha_lower = result.engine_sha256.to_ascii_lowercase();

    conn.execute(
        "INSERT INTO engine_evals ( \
           cache_key, fen, engine_name, engine_sha256, limit_type, limit_value, \
           multipv, searchmoves, tb_set, threads, hash_mb, depth, nodes, \
           lines_json, bestmove, created_at \
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
         ON CONFLICT(cache_key) DO NOTHING;",
        params![
            &cache_key,
            full_fen,
            &input.engine_name,
            &sha_lower,
            &input.limit_type,
            limit_i64,
            i64::from(input.multipv),
            searchmoves_col.as_deref(),
            input.tb_set.as_deref(),
            threads_i64,
            hash_i64,
            depth_i64,
            nodes_i64,
            &lines_json,
            result.bestmove.as_deref(),
            &created_at,
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "store completed engine_eval"))?;

    Ok(cache_key)
}

/// Deletes `engine_evals` entries that are not referenced by any `move_analysis` row.
/// Never modifies `games`, `analysis_runs`, or `move_analysis`.
pub fn clear_unreferenced_engine_evals(conn: &Connection) -> AppResult<u64> {
    let deleted = conn
        .execute(
            "DELETE FROM engine_evals \
             WHERE cache_key NOT IN ( \
               SELECT eval_before_key FROM move_analysis WHERE eval_before_key IS NOT NULL \
               UNION \
               SELECT eval_played_key FROM move_analysis WHERE eval_played_key IS NOT NULL \
             );",
            [],
        )
        .map_err(|err| map_rusqlite_error(err, "clear unreferenced engine_evals"))?;
    Ok(deleted as u64)
}

/// Deletes ALL `engine_evals` rows (`docs/SPEC.md` Part 13, `docs/DECISIONS.md` ADR-013 #2).
///
/// Safe because `move_analysis` holds no foreign key to `engine_evals` and snapshots
/// `depth`, `nodes`, `alternatives_json`, `tags_json`, and `explanation_json`.
pub fn clear_all_engine_evals(conn: &Connection) -> AppResult<u64> {
    let deleted = conn
        .execute("DELETE FROM engine_evals;", [])
        .map_err(|err| map_rusqlite_error(err, "clear all engine_evals"))?;
    Ok(deleted as u64)
}

/// Counts total cached rows currently stored in `engine_evals`.
pub fn engine_eval_count(conn: &Connection) -> AppResult<u64> {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM engine_evals;", [], |row| row.get(0))
        .map_err(|err| map_rusqlite_error(err, "count engine_evals"))?;
    Ok(u64::try_from(count.max(0)).unwrap_or(0))
}

struct RawEvalRow {
    cache_key: String,
    fen: String,
    engine_name: String,
    engine_sha256: String,
    limit_type: String,
    limit_value: i64,
    multipv: i64,
    searchmoves: Option<String>,
    tb_set: Option<String>,
    threads: Option<i64>,
    hash_mb: Option<i64>,
    depth: Option<i64>,
    nodes: Option<i64>,
    lines_json: String,
    bestmove: Option<String>,
    created_at: String,
}

fn map_eval_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawEvalRow> {
    Ok(RawEvalRow {
        cache_key: row.get(0)?,
        fen: row.get(1)?,
        engine_name: row.get(2)?,
        engine_sha256: row.get(3)?,
        limit_type: row.get(4)?,
        limit_value: row.get(5)?,
        multipv: row.get(6)?,
        searchmoves: row.get(7)?,
        tb_set: row.get(8)?,
        threads: row.get(9)?,
        hash_mb: row.get(10)?,
        depth: row.get(11)?,
        nodes: row.get(12)?,
        lines_json: row.get(13)?,
        bestmove: row.get(14)?,
        created_at: row.get(15)?,
    })
}

fn decode_eval_row(row: RawEvalRow) -> AppResult<CachedEval> {
    let lines: Vec<PvLine> = serde_json::from_str(&row.lines_json).map_err(|err| {
        AppError::internal(
            "Cached engine evaluation lines could not be parsed.",
            Some(format!("cache_key={}: {err}", row.cache_key)),
        )
    })?;

    Ok(CachedEval {
        cache_key: row.cache_key,
        fen: row.fen,
        engine_name: row.engine_name,
        engine_sha256: row.engine_sha256,
        limit_type: row.limit_type,
        limit_value: u64::try_from(row.limit_value.max(0)).unwrap_or(0),
        multipv: u8::try_from(row.multipv.max(0)).unwrap_or(1),
        searchmoves: row.searchmoves,
        tb_set: row.tb_set,
        threads: row.threads.and_then(|v| u32::try_from(v).ok()),
        hash_mb: row.hash_mb.and_then(|v| u32::try_from(v).ok()),
        depth: row.depth.and_then(|v| u32::try_from(v).ok()),
        nodes: row.nodes.and_then(|v| u64::try_from(v).ok()),
        lines,
        bestmove: row.bestmove,
        created_at: row.created_at,
    })
}
