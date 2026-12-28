// SPDX-License-Identifier: GPL-3.0-or-later

//! Per-game charts (F4 swing graph, material balance), game comparison
//! (Phase 8 C), and training activity calendar (Phase 8 D).

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult};

use super::aggregate::{canonical_class_counts_for_run, load_owner_move_rows};
use super::dates::{civil_from_days, days_from_civil, format_iso_date, parse_iso_date};
use super::{
    ClassCounts, MixedRunsWarning, aggregate_accuracy, canonical_class, expected_score_white,
    is_owner_ply, mixed_runs_warning_from_pairs, start_fen_is_white,
};

pub const CRITICAL_SWING_THRESHOLD: f64 = 0.20;
pub const LOSING_BAND_UPPER: f64 = 0.35;
pub const WINNING_BAND_LOWER: f64 = 0.65;

/// Classification band used to detect critical band-crossing swings (F4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EvalBand {
    Losing,
    Equal,
    Winning,
}

impl EvalBand {
    #[must_use]
    pub fn from_expected_score(score: f64) -> Self {
        if score < LOSING_BAND_UPPER {
            Self::Losing
        } else if score > WINNING_BAND_LOWER {
            Self::Winning
        } else {
            Self::Equal
        }
    }
}

/// One ply point in the F4 White-perspective winning-chance swing graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SwingPoint {
    pub ply: i64,
    pub san: String,
    pub is_owner_move: bool,
    /// White-perspective winning chance in `0.0..=100.0`; `None` preserves partial-analysis gaps.
    pub win_chance_white: Option<f64>,
    pub before_cp_white: Option<i32>,
    pub before_mate_white: Option<i32>,
    pub cp_white: Option<i32>,
    pub mate_white: Option<i32>,
    pub classification: Option<String>,
    /// Absolute winning-chance swing (`0.0..=1.0`) between before and after evals.
    pub swing_abs: Option<f64>,
    pub crossed_band: bool,
    pub is_critical: bool,
    /// UI marker kind when the move is a blunder, mistake, missed win, or critical moment.
    pub marker: Option<String>,
}

/// F4 game swing graph payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SwingGraph {
    pub game_id: i64,
    pub run_id: Option<i64>,
    pub run_status: Option<String>,
    pub is_partial: bool,
    pub has_gaps: bool,
    pub points: Vec<SwingPoint>,
}

/// One ply point in the material balance chart (`own - opponent` in `MaterialPoints`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MaterialPoint {
    pub ply: i64,
    pub san: String,
    pub material_white: Option<i32>,
    pub material_black: Option<i32>,
    /// Owner minus opponent material points (`P1 N3 B3 R5 Q9`); `None` when not stored.
    pub balance: Option<i32>,
}

/// Material balance series for a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MaterialChart {
    pub game_id: i64,
    /// `"white"` or `"black"` when owner colour is known; defaults to White perspective otherwise.
    pub perspective: String,
    pub points: Vec<MaterialPoint>,
}

/// Side-by-side game stats summary for [`compare_two_games`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ComparedGameSummary {
    pub game_id: i64,
    pub white: Option<String>,
    pub black: Option<String>,
    pub played_date: Option<String>,
    pub result: String,
    pub user_color: Option<String>,
    pub eco: Option<String>,
    pub opening_name: Option<String>,
    pub ply_count: i64,
    pub analysis_status: String,
    pub is_complete: bool,
    pub is_partial: bool,
    pub profile: Option<String>,
    pub classifier_version: Option<i64>,
    pub owner_accuracy: Option<f64>,
    pub owner_acpl: Option<f64>,
    pub owner_scored_moves: usize,
    pub class_counts_all: ClassCounts,
    pub mistakes: usize,
    pub blunders: usize,
    pub missed_wins: usize,
    pub inaccuracies: usize,
}

/// Divergence point details when comparing two games.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DivergenceInfo {
    pub ply: i64,
    pub game_a_uci: Option<String>,
    pub game_a_san: Option<String>,
    pub game_b_uci: Option<String>,
    pub game_b_san: Option<String>,
}

/// Phase 8 C comparison between two stored games.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GameComparison {
    pub same_start_fen: bool,
    pub shared_opening_plies: usize,
    pub divergence: Option<DivergenceInfo>,
    pub game_a: ComparedGameSummary,
    pub game_b: ComparedGameSummary,
    pub mixed_runs_warning: Option<MixedRunsWarning>,
}

/// Activity totals for a single calendar day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrainingCalendarDay {
    pub date: String,
    pub total_count: u64,
    pub by_kind: BTreeMap<String, u64>,
}

/// Phase 8 D training activity calendar summary over an inclusive date range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrainingCalendar {
    pub from_date: String,
    pub to_date: String,
    pub total_events: u64,
    pub active_days: usize,
    pub longest_streak_days: usize,
    pub current_streak_days: usize,
    pub totals_by_kind: BTreeMap<String, u64>,
    pub days: Vec<TrainingCalendarDay>,
}

/// Builds the F4 White-perspective winning-chance swing graph for a game.
///
/// Missing move evaluations are preserved strictly as `None` (never interpolated).
pub fn swing_graph(conn: &Connection, game_id: i64, run_id: Option<i64>) -> AppResult<SwingGraph> {
    let game_row: Option<(String, Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT start_fen, user_color, current_run_id
             FROM games
             WHERE id = ?1 AND deleted_at IS NULL",
            [game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load game for swing_graph"))?;

    let Some((start_fen, user_color, current_run_id)) = game_row else {
        return Err(AppError::not_found(
            "Game not found.",
            Some(format!("game_id={game_id}")),
        ));
    };

    let selected_run_id = match run_id.or(current_run_id) {
        Some(rid) => Some(rid),
        None => conn
            .query_row(
                "SELECT id FROM analysis_runs WHERE game_id = ?1 ORDER BY id DESC LIMIT 1",
                [game_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|err| map_rusqlite_error(err, "load latest analysis_run for swing_graph"))?,
    };
    let run_status: Option<String> = if let Some(rid) = selected_run_id {
        let status: Option<String> = conn
            .query_row(
                "SELECT status FROM analysis_runs WHERE id = ?1 AND game_id = ?2",
                [rid, game_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|err| map_rusqlite_error(err, "load analysis_run for swing_graph"))?;
        if status.is_none() && run_id.is_some() {
            return Err(AppError::not_found(
                "Analysis run not found for this game.",
                Some(format!("game_id={game_id} run_id={rid}")),
            ));
        }
        status
    } else {
        None
    };

    let effective_run_id = if run_status.is_some() {
        selected_run_id
    } else {
        None
    };
    let start_is_white = start_fen_is_white(&start_fen);

    let mut stmt = conn
        .prepare(
            "SELECT m.ply, m.san,
                    ma.before_cp_white, ma.before_mate_white,
                    ma.after_cp_white, ma.after_mate_white,
                    ma.classification, ma.tags_json, ma.is_critical
             FROM moves m
             LEFT JOIN move_analysis ma
               ON ma.run_id = ?2 AND ma.ply = m.ply
             WHERE m.game_id = ?1
             ORDER BY m.ply ASC",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare swing_graph query"))?;

    let mut has_gaps = false;
    let points = stmt
        .query_map(rusqlite::params![game_id, effective_run_id], |r| {
            let ply: i64 = r.get(0)?;
            let san: String = r.get(1)?;
            let before_cp: Option<i32> = r.get(2)?;
            let before_mate: Option<i32> = r.get(3)?;
            let after_cp: Option<i32> = r.get(4)?;
            let after_mate: Option<i32> = r.get(5)?;
            let class_raw: Option<String> = r.get(6)?;
            let tags_json: Option<String> = r.get(7)?;
            let stored_critical: Option<i64> = r.get(8)?;
            Ok((
                ply,
                san,
                before_cp,
                before_mate,
                after_cp,
                after_mate,
                class_raw,
                tags_json,
                stored_critical,
            ))
        })
        .map_err(|err| map_rusqlite_error(err, "query swing_graph points"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read swing_graph point"))?
        .into_iter()
        .map(
            |(
                ply,
                san,
                before_cp,
                before_mate,
                after_cp,
                after_mate,
                class_raw,
                tags_json,
                stored_critical,
            )| {
                let ply_is_white = (ply % 2 == 1) == start_is_white;
                let is_owner = user_color
                    .as_deref()
                    .is_some_and(|c| is_owner_ply(ply, start_is_white, c));

                let e_before = expected_score_white(before_cp, before_mate, ply_is_white, false);
                let e_after = expected_score_white(after_cp, after_mate, ply_is_white, true);
                if e_after.is_none() {
                    has_gaps = true;
                }

                let swing_abs = match (e_before, e_after) {
                    (Some(b), Some(a)) => Some((a - b).abs()),
                    _ => None,
                };
                let crossed_band = match (e_before, e_after) {
                    (Some(b), Some(a)) => {
                        EvalBand::from_expected_score(b) != EvalBand::from_expected_score(a)
                    }
                    _ => false,
                };
                let is_critical = e_after.is_some()
                    && (stored_critical == Some(1)
                        || swing_abs.is_some_and(|s| s >= CRITICAL_SWING_THRESHOLD)
                        || crossed_band);

                let canon = canonical_class(class_raw.as_deref(), tags_json.as_deref());
                let marker = match canon {
                    Some("blunder") => Some("blunder".to_string()),
                    Some("missed_win") => Some("missed_win".to_string()),
                    Some("mistake") => Some("mistake".to_string()),
                    _ if is_critical => Some("critical".to_string()),
                    _ => None,
                };

                SwingPoint {
                    ply,
                    san,
                    is_owner_move: is_owner,
                    win_chance_white: e_after.map(|e| e * 100.0),
                    before_cp_white: before_cp,
                    before_mate_white: before_mate,
                    cp_white: after_cp,
                    mate_white: after_mate,
                    classification: canon.map(str::to_string),
                    swing_abs,
                    crossed_band,
                    is_critical,
                    marker,
                }
            },
        )
        .collect::<Vec<_>>();

    let is_partial = run_status.as_deref() == Some("partial")
        || run_status.as_deref() == Some("running")
        || run_status.as_deref() == Some("paused")
        || (effective_run_id.is_some() && has_gaps);

    Ok(SwingGraph {
        game_id,
        run_id: effective_run_id,
        run_status,
        is_partial,
        has_gaps,
        points,
    })
}

/// Computes `own - opponent` material balance (`MaterialPoints`) by ply for a game.
pub fn material_chart(conn: &Connection, game_id: i64) -> AppResult<MaterialChart> {
    let user_color: Option<Option<String>> = conn
        .query_row(
            "SELECT user_color FROM games WHERE id = ?1 AND deleted_at IS NULL",
            [game_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load game for material_chart"))?;

    let Some(user_color_opt) = user_color else {
        return Err(AppError::not_found(
            "Game not found.",
            Some(format!("game_id={game_id}")),
        ));
    };

    let is_black = user_color_opt.as_deref() == Some("black");
    let perspective = if is_black {
        "black".to_string()
    } else {
        "white".to_string()
    };

    let mut stmt = conn
        .prepare(
            "SELECT ply, san, material_white, material_black
             FROM moves
             WHERE game_id = ?1
             ORDER BY ply ASC",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare material_chart query"))?;

    let points = stmt
        .query_map([game_id], |r| {
            let ply: i64 = r.get(0)?;
            let san: String = r.get(1)?;
            let mw: Option<i32> = r.get(2)?;
            let mb: Option<i32> = r.get(3)?;
            let balance = match (mw, mb) {
                (Some(w), Some(b)) => Some(if is_black { b - w } else { w - b }),
                _ => None,
            };
            Ok(MaterialPoint {
                ply,
                san,
                material_white: mw,
                material_black: mb,
                balance,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query material_chart rows"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read material_chart row"))?;

    Ok(MaterialChart {
        game_id,
        perspective,
        points,
    })
}

/// Compares two stored games side by side (shared opening plies, divergence, accuracy, mistakes).
pub fn compare_two_games(
    conn: &Connection,
    game_a_id: i64,
    game_b_id: i64,
) -> AppResult<GameComparison> {
    let (start_a, moves_a, summary_a, run_pair_a) = load_compared_game(conn, game_a_id)?;
    let (start_b, moves_b, summary_b, run_pair_b) = load_compared_game(conn, game_b_id)?;

    let same_start_fen = start_a.trim() == start_b.trim();
    let mut shared_opening_plies = 0usize;
    if same_start_fen {
        for ((uci_a, _), (uci_b, _)) in moves_a.iter().zip(moves_b.iter()) {
            if uci_a == uci_b {
                shared_opening_plies += 1;
            } else {
                break;
            }
        }
    }

    let divergence = if !same_start_fen {
        Some(DivergenceInfo {
            ply: 1,
            game_a_uci: moves_a.first().map(|m| m.0.clone()),
            game_a_san: moves_a.first().map(|m| m.1.clone()),
            game_b_uci: moves_b.first().map(|m| m.0.clone()),
            game_b_san: moves_b.first().map(|m| m.1.clone()),
        })
    } else if shared_opening_plies < moves_a.len() || shared_opening_plies < moves_b.len() {
        let ma = moves_a.get(shared_opening_plies);
        let mb = moves_b.get(shared_opening_plies);
        Some(DivergenceInfo {
            ply: (shared_opening_plies + 1) as i64,
            game_a_uci: ma.map(|m| m.0.clone()),
            game_a_san: ma.map(|m| m.1.clone()),
            game_b_uci: mb.map(|m| m.0.clone()),
            game_b_san: mb.map(|m| m.1.clone()),
        })
    } else {
        None
    };

    let mut pairs = Vec::new();
    if let Some(p) = run_pair_a {
        pairs.push(p);
    }
    if let Some(p) = run_pair_b {
        pairs.push(p);
    }
    let mixed_runs_warning = mixed_runs_warning_from_pairs(&pairs);

    Ok(GameComparison {
        same_start_fen,
        shared_opening_plies,
        divergence,
        game_a: summary_a,
        game_b: summary_b,
        mixed_runs_warning,
    })
}

type ComparedGameLoaded = (
    String,
    Vec<(String, String)>,
    ComparedGameSummary,
    Option<(String, i64)>,
);

struct ComparedGameDbRow {
    start_fen: String,
    white: Option<String>,
    black: Option<String>,
    played_date: Option<String>,
    result: String,
    user_color: Option<String>,
    eco: Option<String>,
    opening_name: Option<String>,
    ply_count: i64,
    analysis_status: String,
    current_run_id: Option<i64>,
    run_status: Option<String>,
    profile: Option<String>,
    classifier_version: Option<i64>,
}

fn load_compared_game(conn: &Connection, game_id: i64) -> AppResult<ComparedGameLoaded> {
    let row: Option<ComparedGameDbRow> = conn
        .query_row(
            "SELECT g.start_fen, g.white, g.black, g.played_date, g.result,
                    g.user_color, g.eco, g.opening_name, g.ply_count, g.analysis_status,
                    g.current_run_id, r.status, r.profile, r.classifier_version
             FROM games g
             LEFT JOIN analysis_runs r ON r.id = g.current_run_id AND r.game_id = g.id
             WHERE g.id = ?1 AND g.deleted_at IS NULL",
            [game_id],
            |r| {
                Ok(ComparedGameDbRow {
                    start_fen: r.get(0)?,
                    white: r.get(1)?,
                    black: r.get(2)?,
                    played_date: r.get(3)?,
                    result: r.get(4)?,
                    user_color: r.get(5)?,
                    eco: r.get(6)?,
                    opening_name: r.get(7)?,
                    ply_count: r.get(8)?,
                    analysis_status: r.get(9)?,
                    current_run_id: r.get(10)?,
                    run_status: r.get(11)?,
                    profile: r.get(12)?,
                    classifier_version: r.get(13)?,
                })
            },
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load game for compare_two_games"))?;

    let Some(ComparedGameDbRow {
        start_fen,
        white,
        black,
        played_date,
        result,
        user_color,
        eco,
        opening_name,
        ply_count,
        analysis_status,
        current_run_id,
        run_status,
        profile,
        classifier_version,
    }) = row
    else {
        return Err(AppError::not_found(
            "Game not found.",
            Some(format!("game_id={game_id}")),
        ));
    };

    let mut move_stmt = conn
        .prepare("SELECT uci, san FROM moves WHERE game_id = ?1 ORDER BY ply ASC")
        .map_err(|err| map_rusqlite_error(err, "prepare compare moves query"))?;
    let moves = move_stmt
        .query_map([game_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|err| map_rusqlite_error(err, "query compare moves"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read compare move"))?;

    let is_complete = run_status.as_deref() == Some("complete");
    let is_partial =
        !is_complete && (run_status.as_deref() == Some("partial") || analysis_status == "partial");

    let mut class_counts_all = ClassCounts::default();
    let mut owner_accuracy = None;
    let mut owner_acpl = None;
    let mut owner_scored_moves = 0usize;
    let run_pair = if is_complete {
        if let (Some(p), Some(cv)) = (&profile, classifier_version) {
            Some((p.clone(), cv))
        } else {
            None
        }
    } else {
        None
    };

    if is_complete && let (Some(rid), Some(color)) = (current_run_id, user_color.as_deref()) {
        let owner_moves = load_owner_move_rows(conn, game_id, &start_fen, color, Some(rid))?;
        let mut accs = Vec::new();
        let mut cpl_sum = 0i64;
        let mut cpl_count = 0usize;
        for m in &owner_moves {
            if let Some(c) = m.canonical_class {
                class_counts_all.increment(c);
                if super::is_scored_class(c) {
                    owner_scored_moves += 1;
                    if let Some(acc) = m.move_accuracy {
                        accs.push(acc);
                    }
                    if let Some(cpl) = m.cpl {
                        cpl_sum += i64::from(cpl);
                        cpl_count += 1;
                    }
                }
            }
        }
        owner_accuracy = aggregate_accuracy(&accs);
        owner_acpl = if cpl_count > 0 {
            Some(cpl_sum as f64 / cpl_count as f64)
        } else {
            None
        };
    } else if is_complete && let Some(rid) = current_run_id {
        class_counts_all = canonical_class_counts_for_run(conn, rid)?;
    }

    let summary = ComparedGameSummary {
        game_id,
        white,
        black,
        played_date,
        result,
        user_color,
        eco,
        opening_name,
        ply_count,
        analysis_status,
        is_complete,
        is_partial,
        profile,
        classifier_version,
        owner_accuracy,
        owner_acpl,
        owner_scored_moves,
        mistakes: class_counts_all.mistake,
        blunders: class_counts_all.blunder,
        missed_wins: class_counts_all.missed_win,
        inaccuracies: class_counts_all.inaccuracy,
        class_counts_all,
    };

    Ok((start_fen, moves, summary, run_pair))
}

/// Builds a training activity calendar from `activity_log` over inclusive ISO dates.
pub fn training_calendar(
    conn: &Connection,
    from_date: &str,
    to_date: &str,
) -> AppResult<TrainingCalendar> {
    let Some((fy, fm, fd)) = parse_iso_date(from_date) else {
        return Err(AppError::invalid_input(
            "Start date must use YYYY-MM-DD format.",
            Some(format!("from_date={from_date}")),
        ));
    };
    let Some((ty, tm, td)) = parse_iso_date(to_date) else {
        return Err(AppError::invalid_input(
            "End date must use YYYY-MM-DD format.",
            Some(format!("to_date={to_date}")),
        ));
    };
    let from_day = days_from_civil(fy, fm, fd);
    let to_day = days_from_civil(ty, tm, td);
    if from_day > to_day {
        return Err(AppError::invalid_input(
            "Start date must not be after end date.",
            Some(format!("from_date={from_date} to_date={to_date}")),
        ));
    }

    let mut stmt = conn
        .prepare(
            "SELECT substr(at, 1, 10) AS day, kind, COUNT(*) AS cnt
             FROM activity_log
             WHERE substr(at, 1, 10) BETWEEN ?1 AND ?2
             GROUP BY day, kind
             ORDER BY day ASC, kind ASC",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare training_calendar query"))?;

    let rows = stmt
        .query_map([from_date, to_date], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?.max(0) as u64,
            ))
        })
        .map_err(|err| map_rusqlite_error(err, "query training_calendar rows"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read training_calendar row"))?;

    let mut by_day: BTreeMap<String, TrainingCalendarDay> = BTreeMap::new();
    let mut totals_by_kind: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_events = 0u64;

    for (day, kind, cnt) in rows {
        if parse_iso_date(&day).is_none() {
            continue;
        }
        total_events += cnt;
        *totals_by_kind.entry(kind.clone()).or_insert(0) += cnt;
        let entry = by_day
            .entry(day.clone())
            .or_insert_with(|| TrainingCalendarDay {
                date: day,
                total_count: 0,
                by_kind: BTreeMap::new(),
            });
        entry.total_count += cnt;
        *entry.by_kind.entry(kind).or_insert(0) += cnt;
    }

    let mut longest_streak_days = 0usize;
    let mut running_streak = 0usize;
    let mut prev_day_num: Option<i64> = None;

    for date_key in by_day.keys() {
        if let Some((y, m, d)) = parse_iso_date(date_key) {
            let day_num = days_from_civil(y, m, d);
            if prev_day_num == Some(day_num - 1) {
                running_streak += 1;
            } else {
                running_streak = 1;
            }
            if running_streak > longest_streak_days {
                longest_streak_days = running_streak;
            }
            prev_day_num = Some(day_num);
        }
    }

    let mut current_streak_days = 0usize;
    let mut cursor = to_day;
    while cursor >= from_day {
        let (y, m, d) = civil_from_days(cursor);
        let key = format_iso_date(y, m, d);
        if by_day.contains_key(&key) {
            current_streak_days += 1;
            cursor -= 1;
        } else {
            break;
        }
    }

    let active_days = by_day.len();
    let days = by_day.into_values().collect();

    Ok(TrainingCalendar {
        from_date: from_date.to_string(),
        to_date: to_date.to_string(),
        total_events,
        active_days,
        longest_streak_days,
        current_streak_days,
        totals_by_kind,
        days,
    })
}
