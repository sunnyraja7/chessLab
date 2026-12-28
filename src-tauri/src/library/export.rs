// SPDX-License-Identifier: GPL-3.0-or-later

//! PGN collection export (original, normalized, or annotated via `crate::pgn`)
//! and complete versioned JSON export/parse (`docs/SPEC.md` Parts 3.7, 15.2).

use std::collections::BTreeMap;
use std::time::SystemTime;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult};
use crate::logging::format_utc_rfc3339;
use crate::pgn::{ExportMode, export_games_pgn};

/// Canonical format identifier written into every versioned JSON export.
pub const JSON_EXPORT_FORMAT_NAME: &str = "chesslab-json-export";
/// Current documented JSON export schema version.
pub const JSON_EXPORT_SCHEMA_VERSION: u32 = 1;
/// Default maximum JSON export payload size accepted by [`parse_database_json`] (512 MiB).
pub const DEFAULT_MAX_JSON_IMPORT_BYTES: usize = 512 * 1024 * 1024;

/// Controls which optional datasets are included in a complete JSON export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonExportOptions {
    /// Include soft-deleted games in the recycle bin (and their dependent rows).
    pub include_deleted: bool,
    /// Include cached `engine_evals` entries (can be large; `move_analysis` keeps snapshots).
    pub include_engine_evals: bool,
}

impl Default for JsonExportOptions {
    fn default() -> Self {
        Self {
            include_deleted: true,
            include_engine_evals: false,
        }
    }
}

/// Complete, self-describing, versioned JSON export of a CHESSLAB database
/// (`docs/SPEC.md` Part 15.2).
///
/// Format contract (`format = "chesslab-json-export"`, `export_schema_version = 1`):
/// - `db_schema_version`: SQLite `PRAGMA user_version` at export time.
/// - `app_version`: CHESSLAB crate version string.
/// - `exported_at`: UTC RFC 3339 timestamp.
/// - All user data collections (`settings`, `identities`, `import_batches`, `games`,
///   `game_tags`, `moves`, `analysis_runs`, `move_analyses`, `motifs`, `analysis_jobs`,
///   `notes`, `bookmarks`, `user_variations`, `journal_entries`, `repertoires`,
///   `repertoire_moves`, `puzzles`, `puzzle_attempts`, `activity_log`,
///   `screenshot_sessions`) plus optional `engine_evals`.
/// - `row_counts`: per-section element counts for quick verification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChesslabJsonExport {
    pub format: String,
    pub export_schema_version: u32,
    pub db_schema_version: u32,
    pub app_version: String,
    pub exported_at: String,
    pub settings: Vec<SettingExportRow>,
    pub identities: Vec<IdentityExportRow>,
    pub import_batches: Vec<ImportBatchExportRow>,
    pub games: Vec<GameExportRow>,
    pub game_tags: Vec<GameTagExportRow>,
    pub moves: Vec<MoveExportRow>,
    pub engine_evals: Vec<EngineEvalExportRow>,
    pub analysis_runs: Vec<AnalysisRunExportRow>,
    pub move_analyses: Vec<MoveAnalysisExportRow>,
    pub motifs: Vec<MotifExportRow>,
    pub analysis_jobs: Vec<AnalysisJobExportRow>,
    pub notes: Vec<NoteExportRow>,
    pub bookmarks: Vec<BookmarkExportRow>,
    pub user_variations: Vec<UserVariationExportRow>,
    pub journal_entries: Vec<JournalEntryExportRow>,
    pub repertoires: Vec<RepertoireExportRow>,
    pub repertoire_moves: Vec<RepertoireMoveExportRow>,
    pub puzzles: Vec<PuzzleExportRow>,
    pub puzzle_attempts: Vec<PuzzleAttemptExportRow>,
    pub activity_log: Vec<ActivityLogExportRow>,
    pub screenshot_sessions: Vec<ScreenshotSessionExportRow>,
    pub row_counts: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingExportRow {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityExportRow {
    pub id: i64,
    pub platform: String,
    pub username: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportBatchExportRow {
    pub id: i64,
    pub source: String,
    pub file_name: Option<String>,
    pub created_at: String,
    pub found: Option<i64>,
    pub imported: Option<i64>,
    pub duplicates: Option<i64>,
    pub possible_variants: i64,
    pub unsupported_variants: i64,
    pub failed: Option<i64>,
    pub errors_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameExportRow {
    pub id: i64,
    pub uuid: String,
    pub original_pgn: String,
    pub normalized_pgn: String,
    pub start_fen: String,
    pub white: Option<String>,
    pub black: Option<String>,
    pub white_elo: Option<i64>,
    pub black_elo: Option<i64>,
    pub played_date: Option<String>,
    pub utc_time: Option<String>,
    pub result: String,
    pub termination: Option<String>,
    pub user_color: Option<String>,
    pub platform: Option<String>,
    pub site_link: Option<String>,
    pub time_control: Option<String>,
    pub base_seconds: Option<i64>,
    pub increment_seconds: Option<i64>,
    pub eco: Option<String>,
    pub opening_name: Option<String>,
    pub ply_count: i64,
    pub import_source: String,
    pub batch_id: Option<i64>,
    pub moves_hash: String,
    pub identity_hash: String,
    pub content_hash: String,
    pub version_group_id: Option<String>,
    pub is_primary: i64,
    pub analysis_status: String,
    pub current_run_id: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameTagExportRow {
    pub game_id: i64,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveExportRow {
    pub game_id: i64,
    pub ply: i64,
    pub san: String,
    pub uci: String,
    pub fen_before: String,
    pub position_key: String,
    pub clock_after_ms: Option<i64>,
    pub time_spent_ms: Option<i64>,
    pub comment: Option<String>,
    pub nags: Option<String>,
    pub foreign_eval: Option<String>,
    pub material_white: Option<i64>,
    pub material_black: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineEvalExportRow {
    pub cache_key: String,
    pub fen: String,
    pub engine_name: String,
    pub engine_sha256: String,
    pub limit_type: String,
    pub limit_value: i64,
    pub multipv: i64,
    pub searchmoves: Option<String>,
    pub tb_set: Option<String>,
    pub threads: Option<i64>,
    pub hash_mb: Option<i64>,
    pub depth: Option<i64>,
    pub nodes: Option<i64>,
    pub lines_json: String,
    pub bestmove: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisRunExportRow {
    pub id: i64,
    pub game_id: i64,
    pub profile: String,
    pub settings_json: String,
    pub engine_name: String,
    pub classifier_version: i64,
    pub status: String,
    pub white_accuracy: Option<f64>,
    pub black_accuracy: Option<f64>,
    pub white_acpl: Option<f64>,
    pub black_acpl: Option<f64>,
    pub repertoire_deviation_json: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoveAnalysisExportRow {
    pub run_id: i64,
    pub ply: i64,
    pub eval_before_key: Option<String>,
    pub eval_played_key: Option<String>,
    pub before_cp_white: Option<i64>,
    pub before_mate_white: Option<i64>,
    pub after_cp_white: Option<i64>,
    pub after_mate_white: Option<i64>,
    pub best_uci: Option<String>,
    pub loss: Option<f64>,
    pub cpl: Option<i64>,
    pub move_accuracy: Option<f64>,
    pub classification: Option<String>,
    pub phase: Option<String>,
    pub is_critical: Option<i64>,
    pub depth: Option<i64>,
    pub nodes: Option<i64>,
    pub alternatives_json: Option<String>,
    pub tags_json: Option<String>,
    pub explanation_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotifExportRow {
    pub id: i64,
    pub run_id: i64,
    pub ply: i64,
    pub tag: String,
    pub direction: Option<String>,
    pub confidence: String,
    pub evidence_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisJobExportRow {
    pub id: i64,
    pub game_id: i64,
    pub profile_json: String,
    pub priority: i64,
    pub status: String,
    pub next_ply: i64,
    pub attempts: i64,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteExportRow {
    pub id: i64,
    pub game_id: Option<i64>,
    pub ply: Option<i64>,
    pub fen: Option<String>,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkExportRow {
    pub id: i64,
    pub game_id: Option<i64>,
    pub ply: Option<i64>,
    pub fen: String,
    pub title: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserVariationExportRow {
    pub id: i64,
    pub game_id: i64,
    pub from_ply: i64,
    pub moves_uci: String,
    pub comment: Option<String>,
    pub origin: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntryExportRow {
    pub id: i64,
    pub game_id: Option<i64>,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepertoireExportRow {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepertoireMoveExportRow {
    pub id: i64,
    pub repertoire_id: i64,
    pub position_key: String,
    pub fen: String,
    pub uci: String,
    pub san: String,
    pub is_preferred: i64,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PuzzleExportRow {
    pub id: i64,
    pub fen: String,
    pub side: String,
    pub solution_json: String,
    pub accepted_json: String,
    pub explanation_json: Option<String>,
    pub themes: Option<String>,
    pub difficulty: Option<i64>,
    pub source_game_id: Option<i64>,
    pub source_ply: Option<i64>,
    pub status: String,
    pub ease: f64,
    pub interval_days: i64,
    pub repetitions: i64,
    pub lapses: i64,
    pub due_date: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleAttemptExportRow {
    pub id: i64,
    pub puzzle_id: i64,
    pub solved: i64,
    pub used_hint: i64,
    pub duration_ms: Option<i64>,
    pub attempted_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityLogExportRow {
    pub id: i64,
    pub kind: String,
    pub ref_id: Option<i64>,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenshotSessionExportRow {
    pub id: i64,
    pub status: String,
    pub images_json: String,
    pub detections_json: Option<String>,
    pub corrections_json: Option<String>,
    pub game_id: Option<i64>,
    pub created_at: String,
}

/// Exports either the selected game IDs or every game matching `include_deleted`
/// as a single PGN collection string separated by blank lines.
pub fn export_collection_pgn(
    conn: &Connection,
    game_ids: Option<&[i64]>,
    mode: ExportMode,
    include_deleted: bool,
) -> AppResult<String> {
    if let Some(ids) = game_ids {
        return export_games_pgn(conn, ids, mode);
    }

    let sql = if include_deleted {
        "SELECT id FROM games ORDER BY COALESCE(played_date, '') ASC, id ASC;"
    } else {
        "SELECT id FROM games WHERE deleted_at IS NULL ORDER BY COALESCE(played_date, '') ASC, id ASC;"
    };
    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_rusqlite_error(err, "prepare collection PGN export ids"))?;
    let ids: Vec<i64> = stmt
        .query_map([], |row| row.get(0))
        .map_err(|err| map_rusqlite_error(err, "query collection PGN export ids"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read collection PGN export id"))?;
    export_games_pgn(conn, &ids, mode)
}

fn query_all<T, F>(conn: &Connection, sql: &str, context: &str, mapper: F) -> AppResult<Vec<T>>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
{
    let mut stmt = conn
        .prepare(sql)
        .map_err(|err| map_rusqlite_error(err, context))?;
    let rows = stmt
        .query_map([], mapper)
        .map_err(|err| map_rusqlite_error(err, context))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, context))?;
    Ok(rows)
}

/// Builds a complete versioned [`ChesslabJsonExport`] snapshot from SQLite.
///
/// Callers needing strict cross-table snapshot isolation on a live writer can
/// invoke this inside a read transaction or writer closure.
pub fn export_database_json(
    conn: &Connection,
    options: &JsonExportOptions,
    app_version: &str,
    now: SystemTime,
) -> AppResult<ChesslabJsonExport> {
    let raw_version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|err| map_rusqlite_error(err, "read user_version for JSON export"))?;
    let db_schema_version = u32::try_from(raw_version.max(0)).unwrap_or(0);

    let settings = query_all(
        conn,
        "SELECT key, value FROM settings ORDER BY key ASC;",
        "export settings",
        |r| {
            Ok(SettingExportRow {
                key: r.get(0)?,
                value: r.get(1)?,
            })
        },
    )?;

    let identities = query_all(
        conn,
        "SELECT id, platform, username FROM identities ORDER BY id ASC;",
        "export identities",
        |r| {
            Ok(IdentityExportRow {
                id: r.get(0)?,
                platform: r.get(1)?,
                username: r.get(2)?,
            })
        },
    )?;

    let import_batches = query_all(
        conn,
        "SELECT id, source, file_name, created_at, found, imported, duplicates, \
                possible_variants, unsupported_variants, failed, errors_json \
         FROM import_batches ORDER BY id ASC;",
        "export import_batches",
        |r| {
            Ok(ImportBatchExportRow {
                id: r.get(0)?,
                source: r.get(1)?,
                file_name: r.get(2)?,
                created_at: r.get(3)?,
                found: r.get(4)?,
                imported: r.get(5)?,
                duplicates: r.get(6)?,
                possible_variants: r.get(7)?,
                unsupported_variants: r.get(8)?,
                failed: r.get(9)?,
                errors_json: r.get(10)?,
            })
        },
    )?;

    let games_sql = if options.include_deleted {
        "SELECT id, uuid, original_pgn, normalized_pgn, start_fen, white, black, \
                white_elo, black_elo, played_date, utc_time, result, termination, \
                user_color, platform, site_link, time_control, base_seconds, \
                increment_seconds, eco, opening_name, ply_count, import_source, \
                batch_id, moves_hash, identity_hash, content_hash, version_group_id, \
                is_primary, analysis_status, current_run_id, created_at, updated_at, deleted_at \
         FROM games ORDER BY id ASC;"
    } else {
        "SELECT id, uuid, original_pgn, normalized_pgn, start_fen, white, black, \
                white_elo, black_elo, played_date, utc_time, result, termination, \
                user_color, platform, site_link, time_control, base_seconds, \
                increment_seconds, eco, opening_name, ply_count, import_source, \
                batch_id, moves_hash, identity_hash, content_hash, version_group_id, \
                is_primary, analysis_status, current_run_id, created_at, updated_at, deleted_at \
         FROM games WHERE deleted_at IS NULL ORDER BY id ASC;"
    };
    let games = query_all(conn, games_sql, "export games", |r| {
        Ok(GameExportRow {
            id: r.get(0)?,
            uuid: r.get(1)?,
            original_pgn: r.get(2)?,
            normalized_pgn: r.get(3)?,
            start_fen: r.get(4)?,
            white: r.get(5)?,
            black: r.get(6)?,
            white_elo: r.get(7)?,
            black_elo: r.get(8)?,
            played_date: r.get(9)?,
            utc_time: r.get(10)?,
            result: r.get(11)?,
            termination: r.get(12)?,
            user_color: r.get(13)?,
            platform: r.get(14)?,
            site_link: r.get(15)?,
            time_control: r.get(16)?,
            base_seconds: r.get(17)?,
            increment_seconds: r.get(18)?,
            eco: r.get(19)?,
            opening_name: r.get(20)?,
            ply_count: r.get(21)?,
            import_source: r.get(22)?,
            batch_id: r.get(23)?,
            moves_hash: r.get(24)?,
            identity_hash: r.get(25)?,
            content_hash: r.get(26)?,
            version_group_id: r.get(27)?,
            is_primary: r.get(28)?,
            analysis_status: r.get(29)?,
            current_run_id: r.get(30)?,
            created_at: r.get(31)?,
            updated_at: r.get(32)?,
            deleted_at: r.get(33)?,
        })
    })?;

    let game_scope_filter = if options.include_deleted {
        ""
    } else {
        " WHERE game_id IN (SELECT id FROM games WHERE deleted_at IS NULL)"
    };
    let run_scope_filter = if options.include_deleted {
        ""
    } else {
        " WHERE run_id IN ( \
            SELECT r.id FROM analysis_runs r \
            JOIN games g ON g.id = r.game_id \
            WHERE g.deleted_at IS NULL \
          )"
    };

    let tags_sql = format!(
        "SELECT game_id, name, value FROM game_tags{game_scope_filter} ORDER BY game_id ASC, name ASC;"
    );
    let game_tags = query_all(conn, &tags_sql, "export game_tags", |r| {
        Ok(GameTagExportRow {
            game_id: r.get(0)?,
            name: r.get(1)?,
            value: r.get(2)?,
        })
    })?;

    let moves_sql = format!(
        "SELECT game_id, ply, san, uci, fen_before, position_key, clock_after_ms, \
                time_spent_ms, comment, nags, foreign_eval, material_white, material_black \
         FROM moves{game_scope_filter} ORDER BY game_id ASC, ply ASC;"
    );
    let moves = query_all(conn, &moves_sql, "export moves", |r| {
        Ok(MoveExportRow {
            game_id: r.get(0)?,
            ply: r.get(1)?,
            san: r.get(2)?,
            uci: r.get(3)?,
            fen_before: r.get(4)?,
            position_key: r.get(5)?,
            clock_after_ms: r.get(6)?,
            time_spent_ms: r.get(7)?,
            comment: r.get(8)?,
            nags: r.get(9)?,
            foreign_eval: r.get(10)?,
            material_white: r.get(11)?,
            material_black: r.get(12)?,
        })
    })?;

    let engine_evals = if options.include_engine_evals {
        query_all(
            conn,
            "SELECT cache_key, fen, engine_name, engine_sha256, limit_type, limit_value, \
                    multipv, searchmoves, tb_set, threads, hash_mb, depth, nodes, \
                    lines_json, bestmove, created_at \
             FROM engine_evals ORDER BY cache_key ASC;",
            "export engine_evals",
            |r| {
                Ok(EngineEvalExportRow {
                    cache_key: r.get(0)?,
                    fen: r.get(1)?,
                    engine_name: r.get(2)?,
                    engine_sha256: r.get(3)?,
                    limit_type: r.get(4)?,
                    limit_value: r.get(5)?,
                    multipv: r.get(6)?,
                    searchmoves: r.get(7)?,
                    tb_set: r.get(8)?,
                    threads: r.get(9)?,
                    hash_mb: r.get(10)?,
                    depth: r.get(11)?,
                    nodes: r.get(12)?,
                    lines_json: r.get(13)?,
                    bestmove: r.get(14)?,
                    created_at: r.get(15)?,
                })
            },
        )?
    } else {
        Vec::new()
    };

    let runs_sql = format!(
        "SELECT id, game_id, profile, settings_json, engine_name, classifier_version, \
                status, white_accuracy, black_accuracy, white_acpl, black_acpl, \
                repertoire_deviation_json, started_at, finished_at \
         FROM analysis_runs{game_scope_filter} ORDER BY id ASC;"
    );
    let analysis_runs = query_all(conn, &runs_sql, "export analysis_runs", |r| {
        Ok(AnalysisRunExportRow {
            id: r.get(0)?,
            game_id: r.get(1)?,
            profile: r.get(2)?,
            settings_json: r.get(3)?,
            engine_name: r.get(4)?,
            classifier_version: r.get(5)?,
            status: r.get(6)?,
            white_accuracy: r.get(7)?,
            black_accuracy: r.get(8)?,
            white_acpl: r.get(9)?,
            black_acpl: r.get(10)?,
            repertoire_deviation_json: r.get(11)?,
            started_at: r.get(12)?,
            finished_at: r.get(13)?,
        })
    })?;

    let ma_sql = format!(
        "SELECT run_id, ply, eval_before_key, eval_played_key, before_cp_white, \
                before_mate_white, after_cp_white, after_mate_white, best_uci, loss, \
                cpl, move_accuracy, classification, phase, is_critical, depth, nodes, \
                alternatives_json, tags_json, explanation_json \
         FROM move_analysis{run_scope_filter} ORDER BY run_id ASC, ply ASC;"
    );
    let move_analyses = query_all(conn, &ma_sql, "export move_analysis", |r| {
        Ok(MoveAnalysisExportRow {
            run_id: r.get(0)?,
            ply: r.get(1)?,
            eval_before_key: r.get(2)?,
            eval_played_key: r.get(3)?,
            before_cp_white: r.get(4)?,
            before_mate_white: r.get(5)?,
            after_cp_white: r.get(6)?,
            after_mate_white: r.get(7)?,
            best_uci: r.get(8)?,
            loss: r.get(9)?,
            cpl: r.get(10)?,
            move_accuracy: r.get(11)?,
            classification: r.get(12)?,
            phase: r.get(13)?,
            is_critical: r.get(14)?,
            depth: r.get(15)?,
            nodes: r.get(16)?,
            alternatives_json: r.get(17)?,
            tags_json: r.get(18)?,
            explanation_json: r.get(19)?,
        })
    })?;

    let motifs_sql = format!(
        "SELECT id, run_id, ply, tag, direction, confidence, evidence_json \
         FROM motifs{run_scope_filter} ORDER BY id ASC;"
    );
    let motifs = query_all(conn, &motifs_sql, "export motifs", |r| {
        Ok(MotifExportRow {
            id: r.get(0)?,
            run_id: r.get(1)?,
            ply: r.get(2)?,
            tag: r.get(3)?,
            direction: r.get(4)?,
            confidence: r.get(5)?,
            evidence_json: r.get(6)?,
        })
    })?;

    let jobs_sql = format!(
        "SELECT id, game_id, profile_json, priority, status, next_ply, attempts, \
                last_error, created_at, updated_at \
         FROM analysis_jobs{game_scope_filter} ORDER BY id ASC;"
    );
    let analysis_jobs = query_all(conn, &jobs_sql, "export analysis_jobs", |r| {
        Ok(AnalysisJobExportRow {
            id: r.get(0)?,
            game_id: r.get(1)?,
            profile_json: r.get(2)?,
            priority: r.get(3)?,
            status: r.get(4)?,
            next_ply: r.get(5)?,
            attempts: r.get(6)?,
            last_error: r.get(7)?,
            created_at: r.get(8)?,
            updated_at: r.get(9)?,
        })
    })?;

    let nullable_game_filter = if options.include_deleted {
        ""
    } else {
        " WHERE game_id IS NULL OR game_id IN (SELECT id FROM games WHERE deleted_at IS NULL)"
    };

    let notes_sql = format!(
        "SELECT id, game_id, ply, fen, body, created_at, updated_at \
         FROM notes{nullable_game_filter} ORDER BY id ASC;"
    );
    let notes = query_all(conn, &notes_sql, "export notes", |r| {
        Ok(NoteExportRow {
            id: r.get(0)?,
            game_id: r.get(1)?,
            ply: r.get(2)?,
            fen: r.get(3)?,
            body: r.get(4)?,
            created_at: r.get(5)?,
            updated_at: r.get(6)?,
        })
    })?;

    let bookmarks_sql = format!(
        "SELECT id, game_id, ply, fen, title, created_at \
         FROM bookmarks{nullable_game_filter} ORDER BY id ASC;"
    );
    let bookmarks = query_all(conn, &bookmarks_sql, "export bookmarks", |r| {
        Ok(BookmarkExportRow {
            id: r.get(0)?,
            game_id: r.get(1)?,
            ply: r.get(2)?,
            fen: r.get(3)?,
            title: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;

    let vars_sql = format!(
        "SELECT id, game_id, from_ply, moves_uci, comment, origin, created_at \
         FROM user_variations{game_scope_filter} ORDER BY id ASC;"
    );
    let user_variations = query_all(conn, &vars_sql, "export user_variations", |r| {
        Ok(UserVariationExportRow {
            id: r.get(0)?,
            game_id: r.get(1)?,
            from_ply: r.get(2)?,
            moves_uci: r.get(3)?,
            comment: r.get(4)?,
            origin: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;

    let journal_sql = format!(
        "SELECT id, game_id, body, created_at \
         FROM journal_entries{nullable_game_filter} ORDER BY id ASC;"
    );
    let journal_entries = query_all(conn, &journal_sql, "export journal_entries", |r| {
        Ok(JournalEntryExportRow {
            id: r.get(0)?,
            game_id: r.get(1)?,
            body: r.get(2)?,
            created_at: r.get(3)?,
        })
    })?;

    let repertoires = query_all(
        conn,
        "SELECT id, name, color, created_at FROM repertoires ORDER BY id ASC;",
        "export repertoires",
        |r| {
            Ok(RepertoireExportRow {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                created_at: r.get(3)?,
            })
        },
    )?;

    let repertoire_moves = query_all(
        conn,
        "SELECT id, repertoire_id, position_key, fen, uci, san, is_preferred, note \
         FROM repertoire_moves ORDER BY id ASC;",
        "export repertoire_moves",
        |r| {
            Ok(RepertoireMoveExportRow {
                id: r.get(0)?,
                repertoire_id: r.get(1)?,
                position_key: r.get(2)?,
                fen: r.get(3)?,
                uci: r.get(4)?,
                san: r.get(5)?,
                is_preferred: r.get(6)?,
                note: r.get(7)?,
            })
        },
    )?;

    let puzzles = query_all(
        conn,
        "SELECT id, fen, side, solution_json, accepted_json, explanation_json, \
                themes, difficulty, source_game_id, source_ply, status, ease, \
                interval_days, repetitions, lapses, due_date, created_at \
         FROM puzzles ORDER BY id ASC;",
        "export puzzles",
        |r| {
            Ok(PuzzleExportRow {
                id: r.get(0)?,
                fen: r.get(1)?,
                side: r.get(2)?,
                solution_json: r.get(3)?,
                accepted_json: r.get(4)?,
                explanation_json: r.get(5)?,
                themes: r.get(6)?,
                difficulty: r.get(7)?,
                source_game_id: r.get(8)?,
                source_ply: r.get(9)?,
                status: r.get(10)?,
                ease: r.get(11)?,
                interval_days: r.get(12)?,
                repetitions: r.get(13)?,
                lapses: r.get(14)?,
                due_date: r.get(15)?,
                created_at: r.get(16)?,
            })
        },
    )?;

    let puzzle_attempts = query_all(
        conn,
        "SELECT id, puzzle_id, solved, used_hint, duration_ms, attempted_at \
         FROM puzzle_attempts ORDER BY id ASC;",
        "export puzzle_attempts",
        |r| {
            Ok(PuzzleAttemptExportRow {
                id: r.get(0)?,
                puzzle_id: r.get(1)?,
                solved: r.get(2)?,
                used_hint: r.get(3)?,
                duration_ms: r.get(4)?,
                attempted_at: r.get(5)?,
            })
        },
    )?;

    let activity_log = query_all(
        conn,
        "SELECT id, kind, ref_id, at FROM activity_log ORDER BY id ASC;",
        "export activity_log",
        |r| {
            Ok(ActivityLogExportRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                ref_id: r.get(2)?,
                at: r.get(3)?,
            })
        },
    )?;

    let screenshot_sessions_sql = format!(
        "SELECT id, status, images_json, detections_json, corrections_json, game_id, created_at \
         FROM screenshot_sessions{nullable_game_filter} ORDER BY id ASC;"
    );
    let screenshot_sessions = query_all(
        conn,
        &screenshot_sessions_sql,
        "export screenshot_sessions",
        |r| {
            Ok(ScreenshotSessionExportRow {
                id: r.get(0)?,
                status: r.get(1)?,
                images_json: r.get(2)?,
                detections_json: r.get(3)?,
                corrections_json: r.get(4)?,
                game_id: r.get(5)?,
                created_at: r.get(6)?,
            })
        },
    )?;

    let mut row_counts = BTreeMap::new();
    row_counts.insert("settings".to_string(), settings.len() as u64);
    row_counts.insert("identities".to_string(), identities.len() as u64);
    row_counts.insert("import_batches".to_string(), import_batches.len() as u64);
    row_counts.insert("games".to_string(), games.len() as u64);
    row_counts.insert("game_tags".to_string(), game_tags.len() as u64);
    row_counts.insert("moves".to_string(), moves.len() as u64);
    row_counts.insert("engine_evals".to_string(), engine_evals.len() as u64);
    row_counts.insert("analysis_runs".to_string(), analysis_runs.len() as u64);
    row_counts.insert("move_analysis".to_string(), move_analyses.len() as u64);
    row_counts.insert("motifs".to_string(), motifs.len() as u64);
    row_counts.insert("analysis_jobs".to_string(), analysis_jobs.len() as u64);
    row_counts.insert("notes".to_string(), notes.len() as u64);
    row_counts.insert("bookmarks".to_string(), bookmarks.len() as u64);
    row_counts.insert("user_variations".to_string(), user_variations.len() as u64);
    row_counts.insert("journal_entries".to_string(), journal_entries.len() as u64);
    row_counts.insert("repertoires".to_string(), repertoires.len() as u64);
    row_counts.insert(
        "repertoire_moves".to_string(),
        repertoire_moves.len() as u64,
    );
    row_counts.insert("puzzles".to_string(), puzzles.len() as u64);
    row_counts.insert("puzzle_attempts".to_string(), puzzle_attempts.len() as u64);
    row_counts.insert("activity_log".to_string(), activity_log.len() as u64);
    row_counts.insert(
        "screenshot_sessions".to_string(),
        screenshot_sessions.len() as u64,
    );

    Ok(ChesslabJsonExport {
        format: JSON_EXPORT_FORMAT_NAME.to_string(),
        export_schema_version: JSON_EXPORT_SCHEMA_VERSION,
        db_schema_version,
        app_version: app_version.to_string(),
        exported_at: format_utc_rfc3339(now),
        settings,
        identities,
        import_batches,
        games,
        game_tags,
        moves,
        engine_evals,
        analysis_runs,
        move_analyses,
        motifs,
        analysis_jobs,
        notes,
        bookmarks,
        user_variations,
        journal_entries,
        repertoires,
        repertoire_moves,
        puzzles,
        puzzle_attempts,
        activity_log,
        screenshot_sessions,
        row_counts,
    })
}

/// Serializes a complete versioned JSON export as pretty-printed UTF-8 JSON.
pub fn export_database_json_string(
    conn: &Connection,
    options: &JsonExportOptions,
    app_version: &str,
    now: SystemTime,
) -> AppResult<String> {
    let payload = export_database_json(conn, options, app_version, now)?;
    serde_json::to_string_pretty(&payload).map_err(|err| {
        AppError::internal(
            "Failed to serialize database JSON export.",
            Some(err.to_string()),
        )
    })
}

/// Parses and validates a versioned [`ChesslabJsonExport`] JSON payload,
/// enforcing a strict byte-size limit (`DEFAULT_MAX_JSON_IMPORT_BYTES`).
pub fn parse_database_json(raw: &str) -> AppResult<ChesslabJsonExport> {
    parse_database_json_with_limit(raw, DEFAULT_MAX_JSON_IMPORT_BYTES)
}

/// Same as [`parse_database_json`] with an explicit byte-size ceiling.
pub fn parse_database_json_with_limit(
    raw: &str,
    max_bytes: usize,
) -> AppResult<ChesslabJsonExport> {
    if raw.len() > max_bytes {
        return Err(AppError::invalid_input(
            "JSON export file exceeds the maximum supported size.",
            Some(format!("size={} > max={max_bytes}", raw.len())),
        ));
    }

    let parsed: ChesslabJsonExport = serde_json::from_str(raw).map_err(|err| {
        AppError::invalid_input(
            "Malformed CHESSLAB JSON export file.",
            Some(err.to_string()),
        )
    })?;

    if parsed.format != JSON_EXPORT_FORMAT_NAME {
        return Err(AppError::invalid_input(
            "Unrecognized JSON export format.",
            Some(format!("format={:?}", parsed.format)),
        ));
    }
    if parsed.export_schema_version != JSON_EXPORT_SCHEMA_VERSION {
        return Err(AppError::invalid_input(
            "Unsupported JSON export schema version.",
            Some(format!(
                "version={} != supported={JSON_EXPORT_SCHEMA_VERSION}",
                parsed.export_schema_version
            )),
        ));
    }

    Ok(parsed)
}
