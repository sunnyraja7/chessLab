// SPDX-License-Identifier: GPL-3.0-or-later

//! Repertoire game comparison and per-line opening statistics (`docs/SPEC.md`
//! Parts 3.8 F1 and 11).

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{ColorSide, RepertoireMove, get_repertoire, load_repertoire_map};
use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult};

/// Minimum number of finished games required before a line may be flagged as weak (F1).
pub const WEAK_LINE_MIN_GAMES: usize = 5;

/// Default maximum score percentage (exclusive) for flagging a line with `>= 5` games as weak.
pub const WEAK_LINE_MAX_SCORE_PCT: f64 = 45.0;

/// Who left the prepared repertoire first in a compared game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum DeviationBy {
    Owner,
    Opponent,
    None,
}

/// Comparison result between a single game and a color-matched repertoire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GameRepertoireComparison {
    pub game_id: i64,
    pub repertoire_id: i64,
    pub owner_color: ColorSide,
    /// Number of consecutive plies from the start of the game that matched the repertoire.
    pub matched_plies: usize,
    /// 1-based ply of the first deviation from a covered repertoire node, if any.
    pub first_deviation_ply: Option<i64>,
    pub deviated_by: DeviationBy,
    pub deviation_position_key: Option<String>,
    pub deviation_fen: Option<String>,
    pub played_uci: Option<String>,
    pub played_san: Option<String>,
    /// Preferred repertoire moves expected at the deviation position (empty if none flagged).
    pub expected_preferred_moves: Vec<RepertoireMove>,
    /// All repertoire moves stored at the deviation position.
    pub expected_all_moves: Vec<RepertoireMove>,
}

/// Frequency entry for a continuation move played after a repertoire move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct VariationCount {
    pub position_key: String,
    pub uci: String,
    pub san: String,
    pub games: usize,
}

/// Frequency entry for an observed deviation away from a repertoire node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DeviationCount {
    pub position_key: String,
    pub played_uci: String,
    pub played_san: String,
    pub deviated_by: DeviationBy,
    pub expected_preferred_san: Vec<String>,
    pub games: usize,
}

/// Per-line statistics for one `(position_key, uci)` repertoire move.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RepertoireLineStats {
    pub move_id: i64,
    pub position_key: String,
    pub fen: String,
    pub uci: String,
    pub san: String,
    pub is_preferred: bool,
    pub note: Option<String>,
    /// Total in-scope games (including unfinished `*`) that played this line.
    pub games: usize,
    /// Finished games (`1-0`, `0-1`, `1/2-1/2`) used for W/D/L and score %.
    pub result_games: usize,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    pub unfinished: usize,
    pub win_pct: Option<f64>,
    pub draw_pct: Option<f64>,
    pub loss_pct: Option<f64>,
    pub score_pct: Option<f64>,
    pub avg_opening_accuracy: Option<f64>,
    pub opening_accuracy_games: usize,
    pub frequent_variations: Vec<VariationCount>,
    pub common_deviations: Vec<DeviationCount>,
    /// `true` ONLY when `games >= 5` (and finished games `>= 5` with score below threshold).
    pub is_weak_line: bool,
}

/// Aggregated statistics for a whole repertoire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RepertoireStats {
    pub repertoire_id: i64,
    pub name: String,
    pub color: ColorSide,
    pub total_games: usize,
    pub total_result_games: usize,
    pub avg_opening_accuracy: Option<f64>,
    pub opening_accuracy_games: usize,
    pub frequent_variations: Vec<VariationCount>,
    pub common_deviations: Vec<DeviationCount>,
    pub lines: Vec<RepertoireLineStats>,
    pub weak_line_count: usize,
}

#[derive(Debug, Clone)]
struct GameMoveRow {
    ply: i64,
    san: String,
    uci: String,
    fen_before: String,
    position_key: String,
}

#[derive(Debug, Clone)]
struct ScopedGame {
    id: i64,
    result: String,
    current_run_id: Option<i64>,
    moves: Vec<GameMoveRow>,
}

/// Compares a game's moves against a repertoire matching the game's owner color.
///
/// Reaching the end of prepared repertoire coverage (a position with no stored
/// repertoire moves) returns `DeviationBy::None` rather than falsely flagging
/// a deviation.
pub fn compare_game_with_repertoire(
    conn: &Connection,
    game_id: i64,
    repertoire_id: i64,
) -> AppResult<GameRepertoireComparison> {
    let repertoire = get_repertoire(conn, repertoire_id)?;
    let game_row: (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT user_color, deleted_at FROM games WHERE id = ?1;",
            params![game_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load game for repertoire comparison"))?
        .ok_or_else(|| {
            AppError::not_found("Game not found.", Some(format!("game_id={game_id}")))
        })?;

    let owner_color_str = game_row.0.ok_or_else(|| {
        AppError::invalid_input(
            "Cannot compare game with repertoire before owner color is set.",
            Some(format!("game_id={game_id}")),
        )
    })?;
    let owner_color = ColorSide::parse(&owner_color_str)?;
    if owner_color != repertoire.color {
        return Err(AppError::invalid_input(
            "Game owner color does not match the selected repertoire color.",
            Some(format!(
                "game_color={} repertoire_color={}",
                owner_color.as_str(),
                repertoire.color.as_str()
            )),
        ));
    }

    let moves = load_game_moves(conn, game_id)?;
    let rep_map = load_repertoire_map(conn, repertoire_id)?;

    Ok(compare_moves_against_map(
        game_id,
        repertoire_id,
        owner_color,
        &moves,
        &rep_map,
    ))
}

/// Persists a serialized [`GameRepertoireComparison`] in `analysis_runs.repertoire_deviation_json`.
pub fn record_game_deviation(
    conn: &Connection,
    run_id: i64,
    comparison: &GameRepertoireComparison,
) -> AppResult<()> {
    let json = serde_json::to_string(comparison).map_err(|err| {
        AppError::internal(
            "Failed to serialize repertoire deviation record.",
            Some(err.to_string()),
        )
    })?;
    let changed = conn
        .execute(
            "UPDATE analysis_runs SET repertoire_deviation_json = ?1 WHERE id = ?2;",
            params![&json, run_id],
        )
        .map_err(|err| map_rusqlite_error(err, "save repertoire_deviation_json"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Analysis run not found.",
            Some(format!("run_id={run_id}")),
        ));
    }
    Ok(())
}

/// Computes F1 repertoire statistics using the default weak-line thresholds
/// (`>= 5` games and score `< 45.0%`).
pub fn repertoire_stats(conn: &Connection, repertoire_id: i64) -> AppResult<RepertoireStats> {
    repertoire_stats_with_thresholds(
        conn,
        repertoire_id,
        WEAK_LINE_MIN_GAMES,
        WEAK_LINE_MAX_SCORE_PCT,
    )
}

/// Computes F1 repertoire statistics with explicit weak-line thresholds.
///
/// Enforces `min_games >= 5` semantically only via the caller, keeping Part 3.8 F1
/// default at [`WEAK_LINE_MIN_GAMES`].
pub fn repertoire_stats_with_thresholds(
    conn: &Connection,
    repertoire_id: i64,
    weak_min_games: usize,
    weak_max_score_pct: f64,
) -> AppResult<RepertoireStats> {
    let repertoire = get_repertoire(conn, repertoire_id)?;
    let rep_map = load_repertoire_map(conn, repertoire_id)?;
    let games = load_scoped_games(conn, repertoire.color)?;

    let mut opening_acc_cache: HashMap<i64, Option<f64>> = HashMap::new();
    for game in &games {
        if let Some(run_id) = game.current_run_id
            && let std::collections::hash_map::Entry::Vacant(e) = opening_acc_cache.entry(run_id)
        {
            e.insert(compute_run_opening_accuracy(
                conn,
                run_id,
                repertoire.color,
            )?);
        }
    }

    type LineKey = (String, String);
    type VariationKey = (String, String, String);
    type DeviationKey = (String, String, String, DeviationBy);
    type VariationCounts = HashMap<VariationKey, usize>;
    type DeviationCounts = HashMap<DeviationKey, usize>;

    // Track overall deviations and frequent moves.
    let mut overall_deviations: DeviationCounts = HashMap::new();
    let mut overall_variations: VariationCounts = HashMap::new();
    let mut overall_acc_sum = 0.0_f64;
    let mut overall_acc_count = 0usize;
    let mut total_result_games = 0usize;

    // Per-line accumulators keyed by (position_key, uci).
    let mut line_games: HashMap<LineKey, Vec<usize>> = HashMap::new();
    let mut line_next_moves: HashMap<LineKey, VariationCounts> = HashMap::new();
    let mut line_deviations: HashMap<LineKey, DeviationCounts> = HashMap::new();

    for (game_idx, game) in games.iter().enumerate() {
        if is_finished_result(&game.result) {
            total_result_games = total_result_games.saturating_add(1);
        }
        if let Some(run_id) = game.current_run_id
            && let Some(Some(acc)) = opening_acc_cache.get(&run_id)
        {
            overall_acc_sum += acc;
            overall_acc_count = overall_acc_count.saturating_add(1);
        }

        let cmp = compare_moves_against_map(
            game.id,
            repertoire_id,
            repertoire.color,
            &game.moves,
            &rep_map,
        );
        if let (Some(pos_key), Some(uci), Some(san)) = (
            cmp.deviation_position_key.as_deref(),
            cmp.played_uci.as_deref(),
            cmp.played_san.as_deref(),
        ) {
            *overall_deviations
                .entry((
                    pos_key.to_string(),
                    uci.to_string(),
                    san.to_string(),
                    cmp.deviated_by,
                ))
                .or_insert(0) += 1;
        }

        let mut seen_lines_in_game: HashSet<(String, String)> = HashSet::new();
        for (idx, mv) in game.moves.iter().enumerate() {
            let line_key = (mv.position_key.clone(), mv.uci.clone());
            let in_rep = rep_map
                .get(&mv.position_key)
                .is_some_and(|edges| edges.iter().any(|e| e.uci == mv.uci));
            if !in_rep {
                continue;
            }

            if seen_lines_in_game.insert(line_key.clone()) {
                line_games
                    .entry(line_key.clone())
                    .or_default()
                    .push(game_idx);
                *overall_variations
                    .entry((mv.position_key.clone(), mv.uci.clone(), mv.san.clone()))
                    .or_insert(0) += 1;
            }

            if let Some(next_mv) = game.moves.get(idx + 1) {
                *line_next_moves
                    .entry(line_key.clone())
                    .or_default()
                    .entry((
                        next_mv.position_key.clone(),
                        next_mv.uci.clone(),
                        next_mv.san.clone(),
                    ))
                    .or_insert(0) += 1;

                if let Some(rep_next_edges) = rep_map.get(&next_mv.position_key) {
                    let next_in_rep = rep_next_edges.iter().any(|e| e.uci == next_mv.uci);
                    if !next_in_rep {
                        let mover = side_to_move_from_fen(&next_mv.fen_before);
                        let deviated_by = match mover {
                            Some(c) if c == repertoire.color => DeviationBy::Owner,
                            Some(_) => DeviationBy::Opponent,
                            None => DeviationBy::None,
                        };
                        *line_deviations
                            .entry(line_key)
                            .or_default()
                            .entry((
                                next_mv.position_key.clone(),
                                next_mv.uci.clone(),
                                next_mv.san.clone(),
                                deviated_by,
                            ))
                            .or_insert(0) += 1;
                    }
                }
            }
        }
    }

    let mut all_rep_moves: Vec<RepertoireMove> = rep_map.values().flatten().cloned().collect();
    all_rep_moves.sort_by(|a, b| {
        a.position_key
            .cmp(&b.position_key)
            .then_with(|| b.is_preferred.cmp(&a.is_preferred))
            .then_with(|| a.san.cmp(&b.san))
            .then_with(|| a.uci.cmp(&b.uci))
    });

    let mut lines = Vec::with_capacity(all_rep_moves.len());
    let mut weak_line_count = 0usize;

    for rm in all_rep_moves {
        let line_key = (rm.position_key.clone(), rm.uci.clone());
        let indices = line_games.get(&line_key).map(Vec::as_slice).unwrap_or(&[]);
        let mut wins = 0usize;
        let mut draws = 0usize;
        let mut losses = 0usize;
        let mut unfinished = 0usize;
        let mut acc_sum = 0.0_f64;
        let mut acc_count = 0usize;

        for &game_idx in indices {
            let game = &games[game_idx];
            match classify_result_for_owner(&game.result, repertoire.color) {
                OwnerOutcome::Win => wins += 1,
                OwnerOutcome::Draw => draws += 1,
                OwnerOutcome::Loss => losses += 1,
                OwnerOutcome::Unfinished => unfinished += 1,
            }
            if let Some(run_id) = game.current_run_id
                && let Some(Some(acc)) = opening_acc_cache.get(&run_id)
            {
                acc_sum += acc;
                acc_count += 1;
            }
        }

        let total = indices.len();
        let result_games = wins + draws + losses;
        let (win_pct, draw_pct, loss_pct, score_pct) = if result_games == 0 {
            (None, None, None, None)
        } else {
            let denom = result_games as f64;
            (
                Some(wins as f64 / denom * 100.0),
                Some(draws as f64 / denom * 100.0),
                Some(losses as f64 / denom * 100.0),
                Some((wins as f64 + 0.5 * draws as f64) / denom * 100.0),
            )
        };

        let is_weak_line = total >= weak_min_games
            && result_games >= weak_min_games
            && score_pct.is_some_and(|score| score < weak_max_score_pct);
        if is_weak_line {
            weak_line_count = weak_line_count.saturating_add(1);
        }

        let avg_opening_accuracy = (acc_count > 0).then_some(acc_sum / acc_count as f64);
        let frequent_variations = line_next_moves
            .get(&line_key)
            .map(sorted_variations)
            .unwrap_or_default();
        let common_deviations = line_deviations
            .get(&line_key)
            .map(|m| sorted_deviations(m, &rep_map))
            .unwrap_or_default();

        lines.push(RepertoireLineStats {
            move_id: rm.id,
            position_key: rm.position_key,
            fen: rm.fen,
            uci: rm.uci,
            san: rm.san,
            is_preferred: rm.is_preferred,
            note: rm.note,
            games: total,
            result_games,
            wins,
            draws,
            losses,
            unfinished,
            win_pct,
            draw_pct,
            loss_pct,
            score_pct,
            avg_opening_accuracy,
            opening_accuracy_games: acc_count,
            frequent_variations,
            common_deviations,
            is_weak_line,
        });
    }

    let avg_opening_accuracy =
        (overall_acc_count > 0).then_some(overall_acc_sum / overall_acc_count as f64);

    Ok(RepertoireStats {
        repertoire_id: repertoire.id,
        name: repertoire.name,
        color: repertoire.color,
        total_games: games.len(),
        total_result_games,
        avg_opening_accuracy,
        opening_accuracy_games: overall_acc_count,
        frequent_variations: sorted_variations(&overall_variations),
        common_deviations: sorted_deviations(&overall_deviations, &rep_map),
        lines,
        weak_line_count,
    })
}

fn compare_moves_against_map(
    game_id: i64,
    repertoire_id: i64,
    owner_color: ColorSide,
    moves: &[GameMoveRow],
    rep_map: &HashMap<String, Vec<RepertoireMove>>,
) -> GameRepertoireComparison {
    let mut matched_plies = 0usize;

    for mv in moves {
        let Some(edges) = rep_map.get(&mv.position_key) else {
            // Reached the end of prepared repertoire coverage (or empty repertoire).
            return GameRepertoireComparison {
                game_id,
                repertoire_id,
                owner_color,
                matched_plies,
                first_deviation_ply: None,
                deviated_by: DeviationBy::None,
                deviation_position_key: None,
                deviation_fen: None,
                played_uci: None,
                played_san: None,
                expected_preferred_moves: Vec::new(),
                expected_all_moves: Vec::new(),
            };
        };

        if edges.iter().any(|e| e.uci == mv.uci) {
            matched_plies = matched_plies.saturating_add(1);
            continue;
        }

        let mover = side_to_move_from_fen(&mv.fen_before);
        let deviated_by = match mover {
            Some(c) if c == owner_color => DeviationBy::Owner,
            Some(_) => DeviationBy::Opponent,
            None => DeviationBy::None,
        };
        let expected_preferred_moves: Vec<RepertoireMove> =
            edges.iter().filter(|e| e.is_preferred).cloned().collect();

        return GameRepertoireComparison {
            game_id,
            repertoire_id,
            owner_color,
            matched_plies,
            first_deviation_ply: Some(mv.ply),
            deviated_by,
            deviation_position_key: Some(mv.position_key.clone()),
            deviation_fen: Some(mv.fen_before.clone()),
            played_uci: Some(mv.uci.clone()),
            played_san: Some(mv.san.clone()),
            expected_preferred_moves,
            expected_all_moves: edges.clone(),
        };
    }

    GameRepertoireComparison {
        game_id,
        repertoire_id,
        owner_color,
        matched_plies,
        first_deviation_ply: None,
        deviated_by: DeviationBy::None,
        deviation_position_key: None,
        deviation_fen: None,
        played_uci: None,
        played_san: None,
        expected_preferred_moves: Vec::new(),
        expected_all_moves: Vec::new(),
    }
}

fn load_game_moves(conn: &Connection, game_id: i64) -> AppResult<Vec<GameMoveRow>> {
    let mut stmt = conn
        .prepare(
            "SELECT ply, san, uci, fen_before, position_key \
             FROM moves WHERE game_id = ?1 ORDER BY ply ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare load game moves"))?;
    let rows = stmt
        .query_map(params![game_id], |r| {
            Ok(GameMoveRow {
                ply: r.get(0)?,
                san: r.get(1)?,
                uci: r.get(2)?,
                fen_before: r.get(3)?,
                position_key: r.get(4)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query load game moves"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read game move row"))?;
    Ok(rows)
}

fn load_scoped_games(conn: &Connection, owner_color: ColorSide) -> AppResult<Vec<ScopedGame>> {
    // Part 11 scope: not deleted, primary version, standard chess, user_color matches.
    let mut stmt = conn
        .prepare(
            "SELECT g.id, g.result, \
               CASE WHEN r.status = 'complete' THEN g.current_run_id ELSE NULL END \
             FROM games g \
             LEFT JOIN analysis_runs r ON r.id = g.current_run_id AND r.game_id = g.id \
             WHERE g.deleted_at IS NULL \
               AND g.is_primary = 1 \
               AND g.user_color = ?1 \
               AND NOT EXISTS ( \
                 SELECT 1 FROM game_tags t \
                 WHERE t.game_id = g.id AND LOWER(t.name) = 'variant' \
                   AND LOWER(TRIM(t.value)) NOT IN ('', 'standard') \
               ) \
             ORDER BY g.id ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare load scoped games for repertoire"))?;
    let game_headers: Vec<(i64, String, Option<i64>)> = stmt
        .query_map(params![owner_color.as_str()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(|err| map_rusqlite_error(err, "query scoped games for repertoire"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read scoped game row"))?;

    let mut out = Vec::with_capacity(game_headers.len());
    for (id, result, current_run_id) in game_headers {
        let moves = load_game_moves(conn, id)?;
        out.push(ScopedGame {
            id,
            result,
            current_run_id,
            moves,
        });
    }
    Ok(out)
}

/// Computes ChessLab's `game_acc` formula over the owner's non-book, non-forced
/// moves in `phase = 'opening'` (`docs/SPEC.md` Parts 5.5 and 11).
fn compute_run_opening_accuracy(
    conn: &Connection,
    run_id: i64,
    owner_color: ColorSide,
) -> AppResult<Option<f64>> {
    let mut stmt = conn
        .prepare(
            "SELECT m.fen_before, ma.move_accuracy, ma.loss, ma.classification, ma.tags_json \
             FROM move_analysis ma \
             JOIN analysis_runs r ON r.id = ma.run_id \
             JOIN moves m ON m.game_id = r.game_id AND m.ply = ma.ply \
             WHERE ma.run_id = ?1 AND ma.phase = 'opening' \
             ORDER BY ma.ply ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare opening accuracy query"))?;
    struct OpeningMoveRow {
        fen_before: String,
        move_acc: Option<f64>,
        loss: Option<f64>,
        classification: Option<String>,
        tags_json: Option<String>,
    }

    let rows: Vec<OpeningMoveRow> = stmt
        .query_map(params![run_id], |r| {
            Ok(OpeningMoveRow {
                fen_before: r.get(0)?,
                move_acc: r.get(1)?,
                loss: r.get(2)?,
                classification: r.get(3)?,
                tags_json: r.get(4)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query opening accuracy"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read opening accuracy row"))?;

    let mut scores = Vec::new();
    for row in rows {
        if side_to_move_from_fen(&row.fen_before) != Some(owner_color) {
            continue;
        }
        let class_lower = row
            .classification
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase());
        if matches!(class_lower.as_deref(), Some("book" | "forced")) {
            continue;
        }
        if is_forced_tag(row.tags_json.as_deref()) {
            continue;
        }

        let acc = if let Some(a) = row.move_acc {
            a.clamp(0.0, 100.0)
        } else if let Some(l) = row.loss {
            if !l.is_finite() {
                continue;
            }
            move_accuracy_from_loss(l)
        } else {
            continue;
        };
        if acc.is_finite() {
            scores.push(acc);
        }
    }

    if scores.is_empty() {
        return Ok(None);
    }

    let n = scores.len() as f64;
    let arith = scores.iter().sum::<f64>() / n;
    let harm_denom: f64 = scores.iter().map(|s| 1.0 / s.max(1.0)).sum();
    let harm = n / harm_denom;
    Ok(Some((arith + harm) / 2.0))
}

fn move_accuracy_from_loss(loss: f64) -> f64 {
    let d = 100.0 * loss.max(0.0);
    (103.1668 * (-0.04354 * d).exp() - 3.1669).clamp(0.0, 100.0)
}

fn is_forced_tag(tags_json: Option<&str>) -> bool {
    let Some(raw) = tags_json else {
        return false;
    };
    if let Ok(tags) = serde_json::from_str::<Vec<String>>(raw) {
        tags.iter().any(|t| t.eq_ignore_ascii_case("forced"))
    } else {
        false
    }
}

fn side_to_move_from_fen(fen: &str) -> Option<ColorSide> {
    match fen.split_whitespace().nth(1) {
        Some("w") => Some(ColorSide::White),
        Some("b") => Some(ColorSide::Black),
        _ => None,
    }
}

enum OwnerOutcome {
    Win,
    Draw,
    Loss,
    Unfinished,
}

fn is_finished_result(result: &str) -> bool {
    matches!(result, "1-0" | "0-1" | "1/2-1/2")
}

fn classify_result_for_owner(result: &str, owner: ColorSide) -> OwnerOutcome {
    match (result, owner) {
        ("1-0", ColorSide::White) | ("0-1", ColorSide::Black) => OwnerOutcome::Win,
        ("0-1", ColorSide::White) | ("1-0", ColorSide::Black) => OwnerOutcome::Loss,
        ("1/2-1/2", _) => OwnerOutcome::Draw,
        _ => OwnerOutcome::Unfinished,
    }
}

fn sorted_variations(counts: &HashMap<(String, String, String), usize>) -> Vec<VariationCount> {
    let mut list: Vec<VariationCount> = counts
        .iter()
        .map(|((position_key, uci, san), &games)| VariationCount {
            position_key: position_key.clone(),
            uci: uci.clone(),
            san: san.clone(),
            games,
        })
        .collect();
    list.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then_with(|| a.san.cmp(&b.san))
            .then_with(|| a.uci.cmp(&b.uci))
    });
    list
}

fn sorted_deviations(
    counts: &HashMap<(String, String, String, DeviationBy), usize>,
    rep_map: &HashMap<String, Vec<RepertoireMove>>,
) -> Vec<DeviationCount> {
    let mut list: Vec<DeviationCount> = counts
        .iter()
        .map(
            |((position_key, played_uci, played_san, deviated_by), &games)| {
                let expected_preferred_san = rep_map
                    .get(position_key)
                    .map(|edges| {
                        edges
                            .iter()
                            .filter(|e| e.is_preferred)
                            .map(|e| e.san.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                DeviationCount {
                    position_key: position_key.clone(),
                    played_uci: played_uci.clone(),
                    played_san: played_san.clone(),
                    deviated_by: *deviated_by,
                    expected_preferred_san,
                    games,
                }
            },
        )
        .collect();
    list.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then_with(|| a.played_san.cmp(&b.played_san))
            .then_with(|| a.played_uci.cmp(&b.played_uci))
    });
    list
}
