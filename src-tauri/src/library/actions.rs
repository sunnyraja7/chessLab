// SPDX-License-Identifier: GPL-3.0-or-later

//! Library bulk actions, 30-day recycle bin lifecycle, automatic pre-delete
//! snapshot hooks, and full `GameDetail` loader (`docs/SPEC.md` Parts 3.7, 15.2).

use std::collections::BTreeSet;
use std::path::Path;
use std::time::SystemTime;

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::backup::{self, BackupKind, BackupManifest};
use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult};
use crate::logging::{format_utc_rfc3339, parse_utc_rfc3339_secs};

use super::annotations::{
    Bookmark, GameTag, JournalEntry, Note, UserVariation, list_bookmarks, list_game_tags,
    list_journal_entries, list_notes, list_user_variations,
};
use super::query::numbered_placeholders;

/// Number of days a soft-deleted game stays in the recycle bin before purge eligibility.
pub const RECYCLE_BIN_RETENTION_DAYS: u64 = 30;
/// Automatic local snapshot triggers before bulk permanent deletes of at least this many games.
pub const BULK_DELETE_SNAPSHOT_THRESHOLD: usize = 2;

/// Summary returned by soft delete, restore, permanent delete, and recycle-bin purge actions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BulkActionResult {
    pub games_affected: u64,
    pub puzzles_affected: u64,
    /// Populated when an automatic `auto_bulk_delete` local snapshot was captured first.
    pub snapshot_manifest: Option<BackupManifest>,
}

/// Complete record for a single game, including moves, current run, annotations, and puzzle count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GameDetail {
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
    pub is_primary: bool,
    pub analysis_status: String,
    pub current_run_id: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
    pub tags: Vec<GameTag>,
    pub moves: Vec<GameMoveEntry>,
    pub current_run: Option<AnalysisRunSummary>,
    pub move_analyses: Vec<MoveAnalysisEntry>,
    pub motifs: Vec<MotifEntry>,
    pub notes: Vec<Note>,
    pub bookmarks: Vec<Bookmark>,
    pub user_variations: Vec<UserVariation>,
    pub journal_entries: Vec<JournalEntry>,
    pub linked_puzzles_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GameMoveEntry {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AnalysisRunSummary {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct MoveAnalysisEntry {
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
    pub is_critical: bool,
    pub depth: Option<i64>,
    pub nodes: Option<i64>,
    pub alternatives_json: Option<String>,
    pub tags_json: Option<String>,
    pub explanation_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MotifEntry {
    pub id: i64,
    pub run_id: i64,
    pub ply: i64,
    pub tag: String,
    pub direction: Option<String>,
    pub confidence: String,
    pub evidence_json: String,
}

/// Returns `true` when a permanent delete count meets the Part 15.2 automatic
/// snapshot threshold (`auto_bulk_delete`).
#[must_use]
pub const fn should_snapshot_bulk_delete(unique_game_count: usize) -> bool {
    unique_game_count >= BULK_DELETE_SNAPSHOT_THRESHOLD
}

fn unique_ids(game_ids: &[i64]) -> Vec<i64> {
    let set: BTreeSet<i64> = game_ids.iter().copied().collect();
    set.into_iter().collect()
}

/// Soft-deletes one or more active games (`deleted_at = now`) and suspends any
/// `'active'` puzzles sourced from those games in one transaction.
pub fn soft_delete_games(
    conn: &mut Connection,
    game_ids: &[i64],
    now: SystemTime,
) -> AppResult<BulkActionResult> {
    let ids = unique_ids(game_ids);
    if ids.is_empty() {
        return Ok(BulkActionResult::default());
    }

    let now_ts = format_utc_rfc3339(now);
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin soft delete transaction"))?;

    let mut game_values = vec![Value::Text(now_ts)];
    let id_placeholders = (0..ids.len())
        .map(|i| {
            game_values.push(Value::Integer(ids[i]));
            format!("?{}", i + 2)
        })
        .collect::<Vec<_>>()
        .join(", ");

    let delete_sql = format!(
        "UPDATE games SET deleted_at = ?1, updated_at = ?1 \
         WHERE deleted_at IS NULL AND id IN ({id_placeholders});"
    );
    let games_affected =
        tx.execute(&delete_sql, params_from_iter(game_values.iter()))
            .map_err(|err| map_rusqlite_error(err, "soft delete games"))? as u64;

    let puzzle_values: Vec<Value> = ids.iter().copied().map(Value::Integer).collect();
    let puzzle_placeholders = numbered_placeholders(puzzle_values.len());
    let suspend_sql = format!(
        "UPDATE puzzles SET status = 'suspended' \
         WHERE status = 'active' AND source_game_id IN ({puzzle_placeholders});"
    );
    let puzzles_affected = tx
        .execute(&suspend_sql, params_from_iter(puzzle_values.iter()))
        .map_err(|err| map_rusqlite_error(err, "suspend puzzles for soft-deleted games"))?
        as u64;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit soft delete transaction"))?;

    Ok(BulkActionResult {
        games_affected,
        puzzles_affected,
        snapshot_manifest: None,
    })
}

/// Restores one or more soft-deleted games from the recycle bin and reactivates
/// `'suspended'` puzzles belonging only to games that were actually restored.
pub fn restore_games(
    conn: &mut Connection,
    game_ids: &[i64],
    now: SystemTime,
) -> AppResult<BulkActionResult> {
    let ids = unique_ids(game_ids);
    if ids.is_empty() {
        return Ok(BulkActionResult::default());
    }

    let now_ts = format_utc_rfc3339(now);
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin restore games transaction"))?;

    let id_values: Vec<Value> = ids.iter().copied().map(Value::Integer).collect();
    let select_placeholders = numbered_placeholders(id_values.len());
    let find_sql = format!(
        "SELECT id FROM games WHERE deleted_at IS NOT NULL AND id IN ({select_placeholders});"
    );
    let actually_deleted: Vec<i64> = {
        let mut stmt = tx
            .prepare(&find_sql)
            .map_err(|err| map_rusqlite_error(err, "find soft-deleted games to restore"))?;
        stmt.query_map(params_from_iter(id_values.iter()), |row| row.get(0))
            .map_err(|err| map_rusqlite_error(err, "query soft-deleted games to restore"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read soft-deleted game ids"))?
    };

    if actually_deleted.is_empty() {
        return Ok(BulkActionResult::default());
    }

    let mut update_values = vec![Value::Text(now_ts)];
    let update_placeholders = (0..actually_deleted.len())
        .map(|i| {
            update_values.push(Value::Integer(actually_deleted[i]));
            format!("?{}", i + 2)
        })
        .collect::<Vec<_>>()
        .join(", ");

    let restore_sql = format!(
        "UPDATE games SET deleted_at = NULL, updated_at = ?1 \
         WHERE id IN ({update_placeholders});"
    );
    let games_affected = tx
        .execute(&restore_sql, params_from_iter(update_values.iter()))
        .map_err(|err| map_rusqlite_error(err, "restore games"))? as u64;

    let puzzle_values: Vec<Value> = actually_deleted
        .iter()
        .copied()
        .map(Value::Integer)
        .collect();
    let puzzle_placeholders = numbered_placeholders(puzzle_values.len());
    let reactivate_sql = format!(
        "UPDATE puzzles SET status = 'active' \
         WHERE status = 'suspended' AND source_game_id IN ({puzzle_placeholders});"
    );
    let puzzles_affected = tx
        .execute(&reactivate_sql, params_from_iter(puzzle_values.iter()))
        .map_err(|err| map_rusqlite_error(err, "reactivate puzzles for restored games"))?
        as u64;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit restore games transaction"))?;

    Ok(BulkActionResult {
        games_affected,
        puzzles_affected,
        snapshot_manifest: None,
    })
}

/// Permanently deletes the specified games (active or soft-deleted) in one transaction.
///
/// - When `delete_puzzles` is `true`, linked `puzzles` rows are deleted BEFORE the games
///   are removed so `ON DELETE SET NULL` does not leave them orphaned.
/// - When `delete_puzzles` is `false`, SQLite's `ON DELETE SET NULL` preserves the
///   puzzles with `source_game_id = NULL` and unchanged status.
///
/// For bulk permanent deletes initiated by the UI, prefer
/// [`permanent_delete_games_with_snapshot`] so an automatic `auto_bulk_delete` backup
/// snapshot is captured first (`docs/SPEC.md` Part 15.2).
pub fn permanent_delete_games(
    conn: &mut Connection,
    game_ids: &[i64],
    delete_puzzles: bool,
) -> AppResult<BulkActionResult> {
    let ids = unique_ids(game_ids);
    if ids.is_empty() {
        return Ok(BulkActionResult::default());
    }

    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin permanent delete transaction"))?;

    let id_values: Vec<Value> = ids.iter().copied().map(Value::Integer).collect();
    let placeholders = numbered_placeholders(id_values.len());

    let puzzles_affected = if delete_puzzles {
        let del_puzzles_sql =
            format!("DELETE FROM puzzles WHERE source_game_id IN ({placeholders});");
        tx.execute(&del_puzzles_sql, params_from_iter(id_values.iter()))
            .map_err(|err| map_rusqlite_error(err, "delete puzzles for games"))? as u64
    } else {
        0
    };

    let del_games_sql = format!("DELETE FROM games WHERE id IN ({placeholders});");
    let games_affected =
        tx.execute(&del_games_sql, params_from_iter(id_values.iter()))
            .map_err(|err| map_rusqlite_error(err, "permanently delete games"))? as u64;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit permanent delete transaction"))?;

    Ok(BulkActionResult {
        games_affected,
        puzzles_affected,
        snapshot_manifest: None,
    })
}

/// Captures an automatic verified `auto_bulk_delete` snapshot (and rotates auto
/// snapshots to keep the last 5) whenever deleting at least
/// [`BULK_DELETE_SNAPSHOT_THRESHOLD`] unique games, then executes [`permanent_delete_games`].
pub fn permanent_delete_games_with_snapshot(
    conn: &mut Connection,
    backups_dir: &Path,
    game_ids: &[i64],
    delete_puzzles: bool,
    app_version: &str,
    now: SystemTime,
) -> AppResult<BulkActionResult> {
    let ids = unique_ids(game_ids);
    if ids.is_empty() {
        return Ok(BulkActionResult::default());
    }

    let snapshot_manifest = if should_snapshot_bulk_delete(ids.len()) {
        Some(backup::create_verified_backup_from_conn(
            conn,
            backups_dir,
            BackupKind::AutoBulkDelete,
            app_version,
            now,
        )?)
    } else {
        None
    };

    let mut result = permanent_delete_games(conn, &ids, delete_puzzles)?;
    result.snapshot_manifest = snapshot_manifest;
    Ok(result)
}

/// Returns the IDs of recycle-bin games whose `deleted_at` timestamp is at least
/// [`RECYCLE_BIN_RETENTION_DAYS`] days old relative to `now`.
/// Rows with unparseable timestamps are left untouched (fail-safe).
pub fn find_expired_recycle_bin_game_ids(
    conn: &Connection,
    now: SystemTime,
) -> AppResult<Vec<i64>> {
    let now_secs = parse_utc_rfc3339_secs(&format_utc_rfc3339(now)).unwrap_or(0);
    let retention_secs =
        i64::try_from(RECYCLE_BIN_RETENTION_DAYS.saturating_mul(86_400)).unwrap_or(30 * 86_400);
    let cutoff_secs = now_secs.saturating_sub(retention_secs);

    let mut stmt = conn
        .prepare("SELECT id, deleted_at FROM games WHERE deleted_at IS NOT NULL ORDER BY id ASC;")
        .map_err(|err| map_rusqlite_error(err, "prepare expired recycle bin query"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|err| map_rusqlite_error(err, "query expired recycle bin"))?;

    let mut expired = Vec::new();
    for row in rows {
        let (id, deleted_at) =
            row.map_err(|err| map_rusqlite_error(err, "read recycle bin row"))?;
        if let Some(deleted_secs) = parse_utc_rfc3339_secs(&deleted_at)
            && deleted_secs <= cutoff_secs
        {
            expired.push(id);
        }
    }
    Ok(expired)
}

/// Permanently purges recycle-bin games older than [`RECYCLE_BIN_RETENTION_DAYS`] days.
pub fn purge_expired_recycle_bin(
    conn: &mut Connection,
    now: SystemTime,
    delete_puzzles: bool,
) -> AppResult<BulkActionResult> {
    let expired_ids = find_expired_recycle_bin_game_ids(conn, now)?;
    if expired_ids.is_empty() {
        return Ok(BulkActionResult::default());
    }
    permanent_delete_games(conn, &expired_ids, delete_puzzles)
}

/// Same as [`purge_expired_recycle_bin`], taking an automatic `auto_bulk_delete`
/// snapshot first if the number of expired games meets [`BULK_DELETE_SNAPSHOT_THRESHOLD`].
pub fn purge_expired_recycle_bin_with_snapshot(
    conn: &mut Connection,
    backups_dir: &Path,
    now: SystemTime,
    delete_puzzles: bool,
    app_version: &str,
) -> AppResult<BulkActionResult> {
    let expired_ids = find_expired_recycle_bin_game_ids(conn, now)?;
    if expired_ids.is_empty() {
        return Ok(BulkActionResult::default());
    }
    permanent_delete_games_with_snapshot(
        conn,
        backups_dir,
        &expired_ids,
        delete_puzzles,
        app_version,
        now,
    )
}

/// Loads the complete [`GameDetail`] bundle for a single game ID.
pub fn load_game_detail(conn: &Connection, game_id: i64) -> AppResult<GameDetail> {
    let base_row = conn
        .query_row(
            "SELECT id, uuid, original_pgn, normalized_pgn, start_fen, \
                    white, black, white_elo, black_elo, played_date, utc_time, \
                    result, termination, user_color, platform, site_link, \
                    time_control, base_seconds, increment_seconds, eco, opening_name, \
                    ply_count, import_source, batch_id, moves_hash, identity_hash, \
                    content_hash, version_group_id, is_primary, analysis_status, \
                    current_run_id, created_at, updated_at, deleted_at \
             FROM games WHERE id = ?1;",
            params![game_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                    r.get::<_, Option<i64>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, String>(11)?,
                    r.get::<_, Option<String>>(12)?,
                    r.get::<_, Option<String>>(13)?,
                    r.get::<_, Option<String>>(14)?,
                    r.get::<_, Option<String>>(15)?,
                    r.get::<_, Option<String>>(16)?,
                    r.get::<_, Option<i64>>(17)?,
                    r.get::<_, Option<i64>>(18)?,
                    r.get::<_, Option<String>>(19)?,
                    r.get::<_, Option<String>>(20)?,
                    r.get::<_, i64>(21)?,
                    r.get::<_, String>(22)?,
                    r.get::<_, Option<i64>>(23)?,
                    r.get::<_, String>(24)?,
                    r.get::<_, String>(25)?,
                    r.get::<_, String>(26)?,
                    r.get::<_, Option<String>>(27)?,
                    r.get::<_, i64>(28)? != 0,
                    r.get::<_, String>(29)?,
                    r.get::<_, Option<i64>>(30)?,
                    r.get::<_, String>(31)?,
                    r.get::<_, String>(32)?,
                    r.get::<_, Option<String>>(33)?,
                ))
            },
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load game detail"))?;

    let Some((
        id,
        uuid,
        original_pgn,
        normalized_pgn,
        start_fen,
        white,
        black,
        white_elo,
        black_elo,
        played_date,
        utc_time,
        result,
        termination,
        user_color,
        platform,
        site_link,
        time_control,
        base_seconds,
        increment_seconds,
        eco,
        opening_name,
        ply_count,
        import_source,
        batch_id,
        moves_hash,
        identity_hash,
        content_hash,
        version_group_id,
        is_primary,
        analysis_status,
        current_run_id,
        created_at,
        updated_at,
        deleted_at,
    )) = base_row
    else {
        return Err(AppError::not_found(
            "Game not found.",
            Some(format!("game_id={game_id}")),
        ));
    };

    let tags = list_game_tags(conn, id)?;

    let mut moves_stmt = conn
        .prepare(
            "SELECT ply, san, uci, fen_before, position_key, clock_after_ms, \
                    time_spent_ms, comment, nags, foreign_eval, material_white, material_black \
             FROM moves WHERE game_id = ?1 ORDER BY ply ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare game detail moves"))?;
    let moves = moves_stmt
        .query_map(params![id], |r| {
            Ok(GameMoveEntry {
                ply: r.get(0)?,
                san: r.get(1)?,
                uci: r.get(2)?,
                fen_before: r.get(3)?,
                position_key: r.get(4)?,
                clock_after_ms: r.get(5)?,
                time_spent_ms: r.get(6)?,
                comment: r.get(7)?,
                nags: r.get(8)?,
                foreign_eval: r.get(9)?,
                material_white: r.get(10)?,
                material_black: r.get(11)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query game detail moves"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read game detail move row"))?;

    let (current_run, move_analyses, motifs) = if let Some(run_id) = current_run_id {
        let run = conn
            .query_row(
                "SELECT id, game_id, profile, settings_json, engine_name, classifier_version, \
                        status, white_accuracy, black_accuracy, white_acpl, black_acpl, \
                        repertoire_deviation_json, started_at, finished_at \
                 FROM analysis_runs WHERE id = ?1 AND game_id = ?2;",
                params![run_id, id],
                |r| {
                    Ok(AnalysisRunSummary {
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
                },
            )
            .optional()
            .map_err(|err| map_rusqlite_error(err, "load current analysis run"))?;

        if run.is_some() {
            let mut ma_stmt = conn
                .prepare(
                    "SELECT run_id, ply, eval_before_key, eval_played_key, \
                            before_cp_white, before_mate_white, after_cp_white, after_mate_white, \
                            best_uci, loss, cpl, move_accuracy, classification, phase, \
                            is_critical, depth, nodes, alternatives_json, tags_json, explanation_json \
                     FROM move_analysis WHERE run_id = ?1 ORDER BY ply ASC;",
                )
                .map_err(|err| map_rusqlite_error(err, "prepare game detail move_analysis"))?;
            let analyses = ma_stmt
                .query_map(params![run_id], |r| {
                    Ok(MoveAnalysisEntry {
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
                        is_critical: r.get::<_, Option<i64>>(14)?.unwrap_or(0) != 0,
                        depth: r.get(15)?,
                        nodes: r.get(16)?,
                        alternatives_json: r.get(17)?,
                        tags_json: r.get(18)?,
                        explanation_json: r.get(19)?,
                    })
                })
                .map_err(|err| map_rusqlite_error(err, "query game detail move_analysis"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read move_analysis row"))?;

            let mut motif_stmt = conn
                .prepare(
                    "SELECT id, run_id, ply, tag, direction, confidence, evidence_json \
                     FROM motifs WHERE run_id = ?1 ORDER BY ply ASC, id ASC;",
                )
                .map_err(|err| map_rusqlite_error(err, "prepare game detail motifs"))?;
            let motif_rows = motif_stmt
                .query_map(params![run_id], |r| {
                    Ok(MotifEntry {
                        id: r.get(0)?,
                        run_id: r.get(1)?,
                        ply: r.get(2)?,
                        tag: r.get(3)?,
                        direction: r.get(4)?,
                        confidence: r.get(5)?,
                        evidence_json: r.get(6)?,
                    })
                })
                .map_err(|err| map_rusqlite_error(err, "query game detail motifs"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read motif row"))?;

            (run, analyses, motif_rows)
        } else {
            (None, Vec::new(), Vec::new())
        }
    } else {
        (None, Vec::new(), Vec::new())
    };

    let notes = list_notes(conn, Some(id), None)?;
    let bookmarks = list_bookmarks(conn, Some(id), None)?;
    let user_variations = list_user_variations(conn, id, None)?;
    let journal_entries = list_journal_entries(conn, Some(id), None, None, None)?;

    let linked_puzzles_i64: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM puzzles WHERE source_game_id = ?1;",
            params![id],
            |r| r.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "count linked puzzles for game"))?;

    Ok(GameDetail {
        id,
        uuid,
        original_pgn,
        normalized_pgn,
        start_fen,
        white,
        black,
        white_elo,
        black_elo,
        played_date,
        utc_time,
        result,
        termination,
        user_color,
        platform,
        site_link,
        time_control,
        base_seconds,
        increment_seconds,
        eco,
        opening_name,
        ply_count,
        import_source,
        batch_id,
        moves_hash,
        identity_hash,
        content_hash,
        version_group_id,
        is_primary,
        analysis_status,
        current_run_id,
        created_at,
        updated_at,
        deleted_at,
        tags,
        moves,
        current_run,
        move_analyses,
        motifs,
        notes,
        bookmarks,
        user_variations,
        journal_entries,
        linked_puzzles_count: u64::try_from(linked_puzzles_i64.max(0)).unwrap_or(0),
    })
}
