// SPDX-License-Identifier: GPL-3.0-or-later

//! Owner identity re-matching across existing games, stored-analysis puzzle
//! backfill, and opening-book name backfill (`docs/SPEC.md` Parts 3.1, 6.2, 10).

use std::str::FromStr;
use std::time::SystemTime;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, Position};
use ts_rs::TS;

use crate::analysis::MoveAlternativesSnapshot;
use crate::analysis::queue::sync_game_analysis_status;
use crate::chess::OpeningBook;
use crate::db::error::map_rusqlite_error;
use crate::engine::PvLine;
use crate::engine::score::ScoreValue as EngineScoreValue;
use crate::error::AppResult;
use crate::logging::format_utc_rfc3339;
use crate::puzzles::{
    DifficultyInputs, NewPuzzleInput, SearchLine as PuzzleSearchLine, ValidationDecision,
    compute_difficulty, extract_candidates_from_db, insert_puzzle, serialize_solution_json,
    validate_search_lines,
};

/// Exact error string previously written when `EngineHandle::search` turned a
/// `SearchOutcome::Cancelled` into an error.
pub const LEGACY_CANCELLED_ERROR_MSG: &str = "The engine search was cancelled before finishing.";

/// Summary returned after re-matching identities across existing games.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct IdentityRematchSummary {
    pub games_checked: usize,
    pub games_updated: usize,
    pub puzzles_created: usize,
    pub openings_backfilled: usize,
}

/// Resolves `"white"`, `"black"`, or `None` for a single game strictly against
/// the configured `(platform, username)` identities (case-insensitive).
///
/// Mirrors `pgn::db_import::match_user_color_internal`:
/// - platform `"any"` or empty matches all platforms
/// - a game with unknown platform (`None`) matches any identity platform
/// - self-play (both sides match) stays `None`
#[must_use]
pub fn resolve_user_color(
    game_platform: Option<&str>,
    white: Option<&str>,
    black: Option<&str>,
    identities: &[(String, String)],
) -> Option<String> {
    let gp_norm = game_platform
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let matches_side = |player: Option<&str>| -> bool {
        let Some(name) = player
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        identities.iter().any(|(plat, user)| {
            let plat_norm = plat.trim().to_ascii_lowercase();
            let user_norm = user.trim().to_lowercase();
            let platform_ok = match gp_norm.as_deref() {
                Some(gp) => plat_norm.is_empty() || plat_norm == "any" || plat_norm == gp,
                None => true,
            };
            platform_ok && user_norm == name
        })
    };

    let is_white = matches_side(white);
    let is_black = matches_side(black);

    match (is_white, is_black) {
        (true, false) => Some("white".to_owned()),
        (false, true) => Some("black".to_owned()),
        _ => None,
    }
}

/// Re-matches ALL non-deleted games against the current `identities` table
/// (case-insensitive) and creates any missing puzzles from complete stored
/// analysis runs. Runs inside a single transaction with zero engine calls.
pub fn rematch_all_games_and_sync_puzzles(
    conn: &mut Connection,
) -> AppResult<IdentityRematchSummary> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin identity rematch tx"))?;

    let identities = load_identity_pairs(&tx)?;
    let (games_checked, games_updated) = rematch_games_tx(&tx, &identities, &now_ts, false)?;
    let puzzles_created = create_missing_puzzles_from_stored_analysis_tx(&tx)?;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit identity rematch tx"))?;

    Ok(IdentityRematchSummary {
        games_checked,
        games_updated,
        puzzles_created,
        openings_backfilled: 0,
    })
}

/// Safe startup backfill: only fills `user_color` on games where it is currently
/// `NULL` and an identity matches, then creates any missing puzzles from stored
/// complete analysis. Never overwrites existing non-null `user_color` values.
pub fn startup_backfill_identities_and_puzzles(
    conn: &mut Connection,
) -> AppResult<IdentityRematchSummary> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin startup identity backfill tx"))?;

    let identities = load_identity_pairs(&tx)?;
    let (games_checked, games_updated) = if identities.is_empty() {
        (0, 0)
    } else {
        rematch_games_tx(&tx, &identities, &now_ts, true)?
    };
    let puzzles_created = create_missing_puzzles_from_stored_analysis_tx(&tx)?;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit startup identity backfill tx"))?;

    Ok(IdentityRematchSummary {
        games_checked,
        games_updated,
        puzzles_created,
        openings_backfilled: 0,
    })
}

/// Creates missing puzzles strictly from real Stockfish MultiPV lines already
/// snapshotted in `move_analysis.alternatives_json` on complete current runs.
pub fn create_missing_puzzles_from_stored_analysis(conn: &mut Connection) -> AppResult<usize> {
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin puzzle backfill tx"))?;
    let created = create_missing_puzzles_from_stored_analysis_tx(&tx)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit puzzle backfill tx"))?;
    Ok(created)
}

/// Backfills missing `games.opening_name` (and `games.eco` when absent) using
/// the deepest matching position in the bundled CC0 `OpeningBook`.
pub fn backfill_missing_opening_names(
    conn: &mut Connection,
    book: &OpeningBook,
) -> AppResult<usize> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin opening backfill tx"))?;

    let candidates: Vec<(i64, String, Option<String>)> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, start_fen, eco FROM games \
                 WHERE deleted_at IS NULL \
                   AND (opening_name IS NULL OR TRIM(opening_name) = '');",
            )
            .map_err(|err| map_rusqlite_error(err, "prepare opening backfill query"))?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|err| map_rusqlite_error(err, "query opening backfill candidates"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read opening backfill candidate"))?
    };

    let mut updated = 0usize;
    for (game_id, start_fen, existing_eco) in candidates {
        let Ok(parsed_fen) = Fen::from_str(start_fen.trim()) else {
            continue;
        };
        let Ok(start_pos) = parsed_fen.into_position::<Chess>(CastlingMode::Standard) else {
            continue;
        };
        let uci_moves: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT uci FROM moves WHERE game_id = ?1 ORDER BY ply ASC;")
                .map_err(|err| {
                    map_rusqlite_error(err, "prepare game moves for opening backfill")
                })?;
            stmt.query_map(params![game_id], |r| r.get::<_, String>(0))
                .map_err(|err| map_rusqlite_error(err, "query game moves for opening backfill"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read game move for opening backfill"))?
        };
        let refs: Vec<&str> = uci_moves.iter().map(String::as_str).collect();
        let Ok(Some(matched)) = book.deepest_match_uci(&start_pos, &refs) else {
            continue;
        };
        let eco_to_set = existing_eco
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&matched.eco);
        tx.execute(
            "UPDATE games SET opening_name = ?1, eco = ?2, updated_at = ?3 WHERE id = ?4;",
            params![&matched.name, eco_to_set, &now_ts, game_id],
        )
        .map_err(|err| map_rusqlite_error(err, "update backfilled opening name"))?;
        updated += 1;
    }

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit opening backfill tx"))?;
    Ok(updated)
}

/// Requeues jobs left in `failed` solely due to the legacy cancellation error string
/// (e.g. job #6) when no other active job exists for the same game.
pub fn requeue_cancelled_failed_jobs(conn: &mut Connection) -> AppResult<u64> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin requeue cancelled jobs tx"))?;

    let candidates: Vec<(i64, i64)> = {
        let mut stmt = tx
            .prepare(
                "SELECT j.id, j.game_id FROM analysis_jobs j \
                 WHERE j.status = 'failed' \
                   AND j.last_error = ?1 \
                   AND NOT EXISTS ( \
                     SELECT 1 FROM analysis_jobs a \
                     WHERE a.game_id = j.game_id \
                       AND a.status IN ('queued', 'running', 'paused') \
                   );",
            )
            .map_err(|err| map_rusqlite_error(err, "prepare requeue cancelled jobs"))?;
        stmt.query_map(params![LEGACY_CANCELLED_ERROR_MSG], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(|err| map_rusqlite_error(err, "query requeue cancelled jobs"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read requeue cancelled job row"))?
    };

    let mut requeued = 0u64;
    for (job_id, game_id) in candidates {
        let changed = tx
            .execute(
                "UPDATE analysis_jobs \
                 SET status = 'queued', last_error = NULL, updated_at = ?1 \
                 WHERE id = ?2 AND status = 'failed';",
                params![&now_ts, job_id],
            )
            .map_err(|err| map_rusqlite_error(err, "requeue cancelled failed job"))?;
        if changed > 0 {
            sync_game_analysis_status(&tx, game_id, &now_ts)?;
            requeued = requeued.saturating_add(changed as u64);
        }
    }

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit requeue cancelled jobs tx"))?;
    Ok(requeued)
}

fn load_identity_pairs(conn: &Connection) -> AppResult<Vec<(String, String)>> {
    let mut stmt = conn
        .prepare("SELECT platform, username FROM identities;")
        .map_err(|err| map_rusqlite_error(err, "prepare load identities for rematch"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|err| map_rusqlite_error(err, "query identities for rematch"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read identity pair for rematch"))?;
    Ok(rows)
}

fn rematch_games_tx(
    conn: &Connection,
    identities: &[(String, String)],
    now_ts: &str,
    only_fill_null: bool,
) -> AppResult<(usize, usize)> {
    let sql = if only_fill_null {
        "SELECT id, platform, white, black, user_color FROM games \
         WHERE deleted_at IS NULL AND user_color IS NULL;"
    } else {
        "SELECT id, platform, white, black, user_color FROM games \
         WHERE deleted_at IS NULL;"
    };

    let games: Vec<(
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = {
        let mut stmt = conn
            .prepare(sql)
            .map_err(|err| map_rusqlite_error(err, "prepare games query for rematch"))?;
        stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .map_err(|err| map_rusqlite_error(err, "query games for rematch"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read game row for rematch"))?
    };

    let checked = games.len();
    let mut updated = 0usize;

    for (game_id, platform, white, black, existing_color) in games {
        let resolved = resolve_user_color(
            platform.as_deref(),
            white.as_deref(),
            black.as_deref(),
            identities,
        );
        if only_fill_null && resolved.is_none() {
            continue;
        }
        if resolved != existing_color {
            conn.execute(
                "UPDATE games SET user_color = ?1, updated_at = ?2 WHERE id = ?3;",
                params![resolved.as_deref(), now_ts, game_id],
            )
            .map_err(|err| map_rusqlite_error(err, "update rematched user_color"))?;
            updated += 1;
        }
    }

    Ok((checked, updated))
}

fn create_missing_puzzles_from_stored_analysis_tx(conn: &Connection) -> AppResult<usize> {
    let eligible_games: Vec<i64> = {
        let mut stmt = conn
            .prepare(
                "SELECT g.id FROM games g \
                 JOIN analysis_runs r ON r.id = g.current_run_id AND r.game_id = g.id \
                 WHERE g.deleted_at IS NULL \
                   AND g.user_color IS NOT NULL \
                   AND r.status = 'complete' \
                 ORDER BY g.id ASC;",
            )
            .map_err(|err| map_rusqlite_error(err, "prepare puzzle backfill games query"))?;
        stmt.query_map([], |r| r.get::<_, i64>(0))
            .map_err(|err| map_rusqlite_error(err, "query puzzle backfill games"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read puzzle backfill game id"))?
    };

    let mut created = 0usize;

    for game_id in eligible_games {
        let candidates = extract_candidates_from_db(conn, game_id)?;
        for cand in candidates {
            let row: Option<(Option<String>, Option<String>, Option<i64>)> = conn
                .query_row(
                    "SELECT alternatives_json, explanation_json, nodes \
                     FROM move_analysis WHERE run_id = ?1 AND ply = ?2;",
                    params![cand.run_id, cand.ply],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|err| map_rusqlite_error(err, "load move_analysis snapshot for puzzle"))?;

            let Some((Some(alt_json), explanation_json, nodes_opt)) = row else {
                continue;
            };
            let lines = parse_pv_lines_from_alternatives(&alt_json);
            if lines.len() < 2 {
                continue;
            }

            let Ok(parsed_fen) = Fen::from_str(cand.fen_before.trim()) else {
                continue;
            };
            let Ok(pos) = parsed_fen.into_position::<Chess>(CastlingMode::Standard) else {
                continue;
            };
            let side_to_move = pos.turn();
            if pos.legal_moves().len() < 2 {
                continue;
            }

            let search_lines: Vec<PuzzleSearchLine> = lines
                .iter()
                .map(|l| pv_line_to_puzzle_line(l, side_to_move))
                .collect();
            let ValidationDecision::Accepted(acc) = validate_search_lines(&search_lines) else {
                continue;
            };

            let Ok(best_uci_mv) = UciMove::from_str(&acc.best_uci) else {
                continue;
            };
            let Ok(best_mv) = best_uci_mv.to_move(&pos) else {
                continue;
            };
            let mut after_pos = pos.clone();
            after_pos.play_unchecked(best_mv);
            let is_quiet_key_move = !best_mv.is_capture() && !after_pos.is_check();

            let solution_moves = vec![acc.best_uci.clone()];
            let Ok(solution_json) = serialize_solution_json(&solution_moves) else {
                continue;
            };

            let already_exists: i64 = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM puzzles WHERE fen = ?1 AND solution_json = ?2);",
                    params![cand.fen_before.trim(), &solution_json],
                    |r| r.get(0),
                )
                .map_err(|err| map_rusqlite_error(err, "check existing puzzle"))?;
            if already_exists != 0 {
                continue;
            }

            let themes: Vec<String> = {
                let mut stmt = conn
                    .prepare(
                        "SELECT DISTINCT tag FROM motifs \
                         WHERE run_id = ?1 AND ply = ?2 AND confidence = 'confirmed' \
                         ORDER BY tag ASC;",
                    )
                    .map_err(|err| map_rusqlite_error(err, "prepare puzzle motif tags"))?;
                stmt.query_map(params![cand.run_id, cand.ply], |r| r.get::<_, String>(0))
                    .map_err(|err| map_rusqlite_error(err, "query puzzle motif tags"))?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|err| map_rusqlite_error(err, "read puzzle motif tag"))?
            };
            let themes_json = if themes.is_empty() {
                None
            } else {
                serde_json::to_string(&themes).ok()
            };

            let first_appeared_nodes = nodes_opt
                .filter(|&n| n > 0)
                .map(|n| u64::try_from(n).unwrap_or(300_000))
                .unwrap_or(300_000);
            let difficulty = compute_difficulty(DifficultyInputs {
                solution_len: 1,
                is_quiet_key_move,
                first_appeared_nodes,
            });

            insert_puzzle(
                conn,
                &NewPuzzleInput {
                    fen: cand.fen_before,
                    side: cand.side,
                    solution_moves_uci: solution_moves,
                    root_accepted_uci: acc.accepted_uci.clone(),
                    accepted_by_solver_ply: vec![acc.accepted_uci],
                    explanation_json,
                    themes: themes_json,
                    difficulty: Some(difficulty),
                    source_game_id: Some(cand.game_id),
                    source_ply: Some(cand.ply),
                    due_date: None,
                },
            )?;
            created += 1;
        }
    }

    Ok(created)
}

fn parse_pv_lines_from_alternatives(raw: &str) -> Vec<PvLine> {
    if let Ok(snap) = serde_json::from_str::<MoveAlternativesSnapshot>(raw) {
        return snap.lines;
    }
    serde_json::from_str::<Vec<PvLine>>(raw).unwrap_or_default()
}

fn pv_line_to_puzzle_line(line: &PvLine, side_to_move: Color) -> PuzzleSearchLine {
    let mover = line.score_white.into_mover(side_to_move);
    match mover.value() {
        EngineScoreValue::Cp(cp) => PuzzleSearchLine {
            pv_uci: line.pv_uci.clone(),
            cp: Some(cp),
            mate: None,
        },
        EngineScoreValue::Mate(m) => PuzzleSearchLine {
            pv_uci: line.pv_uci.clone(),
            cp: None,
            mate: Some(m),
        },
    }
}
