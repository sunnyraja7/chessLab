// SPDX-License-Identifier: GPL-3.0-or-later

//! Core SQL + Rust aggregation engine for dashboard stats, F5 progress reports,
//! opening statistics, and Phase 8 H opponent analysis (`docs/METRICS.md`).

use std::collections::BTreeMap;

use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult};
use crate::patterns::{WeaknessCallout, weakness_callout};

use super::dates::{shift_iso_date, today_utc_iso_date};
use super::time_trouble::{
    TimeTroubleAccumulator, TimeTroubleConfig, TimeTroubleReport, is_daily_time_control,
    resolve_base_seconds,
};
use super::{
    AggregateStats, ClassCounts, ClassRates, MixedRunsWarning, PhaseBucketStats, PhaseStats,
    ProgressWindow, RecentGameSummary, ScopeCounts, StatsFilter, aggregate_accuracy,
    canonical_class, in_scope_sql_condition, is_owner_ply, is_scored_class,
    mixed_runs_warning_from_pairs, move_accuracy_from_loss, start_fen_is_white,
};

const DEFAULT_RECENT_GAMES_LIMIT: usize = 10;

/// Dashboard summary snapshot (Part 3.2 & Part 11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DashboardStats {
    /// Non-deleted games imported into the library (`deleted_at IS NULL`).
    pub total_imported: usize,
    pub in_scope: usize,
    pub analysed: usize,
    pub pending: usize,
    pub partial: usize,
    pub stats: AggregateStats,
    pub recent_games: Vec<RecentGameSummary>,
    /// Populated only when a confirmed motif pattern meets the F2 weakness threshold.
    pub weakness_callout: Option<WeaknessCallout>,
}

/// F5 progress report comparing `current` with an immediately preceding equal window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ProgressReport {
    pub window: ProgressWindow,
    pub filters: StatsFilter,
    pub current_range: Option<(String, String)>,
    pub preceding_range: Option<(String, String)>,
    pub undated_excluded_count: usize,
    pub current: AggregateStats,
    pub preceding: Option<AggregateStats>,
    pub mixed_runs_warning: Option<MixedRunsWarning>,
}

/// Aggregated statistics for a single ECO/opening bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OpeningStatRow {
    pub eco: Option<String>,
    pub opening_name: String,
    pub games: usize,
    pub result_games: usize,
    pub analysed_games: usize,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    pub win_pct: Option<f64>,
    pub draw_pct: Option<f64>,
    pub loss_pct: Option<f64>,
    pub score_pct: Option<f64>,
    pub avg_accuracy: Option<f64>,
    pub acpl: Option<f64>,
}

/// Opening statistics summary across matching in-scope games.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OpeningStatsReport {
    pub openings: Vec<OpeningStatRow>,
    pub sample_size: ScopeCounts,
    pub mixed_runs_warning: Option<MixedRunsWarning>,
}

/// Per-colour split within [`OpponentAnalysis`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct OpponentColorSplit {
    pub games: usize,
    pub result_games: usize,
    pub analysed_games: usize,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    pub score_pct: Option<f64>,
    pub avg_accuracy: Option<f64>,
    pub acpl: Option<f64>,
}

/// Phase 8 H opponent analysis derived strictly from stored in-scope games.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OpponentAnalysis {
    pub opponent_name: String,
    pub sample_size: ScopeCounts,
    pub stats: AggregateStats,
    pub as_white: OpponentColorSplit,
    pub as_black: OpponentColorSplit,
    pub top_openings: Vec<OpeningStatRow>,
    pub recent_games: Vec<RecentGameSummary>,
}

#[derive(Debug, Clone)]
pub(crate) struct ScopedGameRow {
    pub id: i64,
    pub start_fen: String,
    pub white: Option<String>,
    pub black: Option<String>,
    pub played_date: Option<String>,
    pub utc_time: Option<String>,
    pub result: String,
    pub user_color: String,
    pub platform: Option<String>,
    pub time_control: Option<String>,
    pub base_seconds: Option<i64>,
    pub eco: Option<String>,
    pub opening_name: Option<String>,
    pub analysis_status: String,
    pub current_run_id: Option<i64>,
    pub run_status: Option<String>,
    pub profile: Option<String>,
    pub classifier_version: Option<i64>,
}

impl ScopedGameRow {
    pub(crate) fn has_complete_run(&self) -> bool {
        self.current_run_id.is_some() && self.run_status.as_deref() == Some("complete")
    }

    pub(crate) fn is_partial(&self) -> bool {
        !self.has_complete_run()
            && (self.run_status.as_deref() == Some("partial") || self.analysis_status == "partial")
    }
}

#[derive(Debug, Clone)]
pub(crate) struct OwnerMoveRow {
    pub ply: i64,
    pub phase: Option<String>,
    pub cpl: Option<i32>,
    pub move_accuracy: Option<f64>,
    pub canonical_class: Option<&'static str>,
    pub clock_after_ms: Option<i64>,
    pub time_spent_ms: Option<i64>,
}

pub(crate) fn append_filter_clauses(
    sql: &mut String,
    params: &mut Vec<Value>,
    filters: &StatsFilter,
) {
    if let Some(ref platform) = filters.platform {
        let idx = params.len() + 1;
        sql.push_str(&format!(
            " AND LOWER(TRIM(COALESCE(g.platform, ''))) = LOWER(TRIM(?{idx}))"
        ));
        params.push(Value::Text(platform.clone()));
    }
    if let Some(ref time_control) = filters.time_control {
        let idx = params.len() + 1;
        sql.push_str(&format!(
            " AND LOWER(TRIM(COALESCE(g.time_control, ''))) = LOWER(TRIM(?{idx}))"
        ));
        params.push(Value::Text(time_control.clone()));
    }
    if let Some(ref color) = filters.color {
        let idx = params.len() + 1;
        sql.push_str(&format!(
            " AND LOWER(TRIM(g.user_color)) = LOWER(TRIM(?{idx}))"
        ));
        params.push(Value::Text(color.clone()));
    }
}

pub(crate) fn load_in_scope_games(
    conn: &Connection,
    filters: &StatsFilter,
) -> AppResult<Vec<ScopedGameRow>> {
    let mut sql = format!(
        "SELECT g.id, g.start_fen, g.white, g.black, g.played_date, g.utc_time,
                g.result, g.user_color, g.platform, g.time_control, g.base_seconds,
                g.eco, g.opening_name, g.analysis_status, g.current_run_id,
                r.status, r.profile, r.classifier_version
         FROM games g
         LEFT JOIN analysis_runs r
           ON r.id = g.current_run_id AND r.game_id = g.id
         WHERE {}",
        in_scope_sql_condition()
    );
    let mut params = Vec::new();
    append_filter_clauses(&mut sql, &mut params, filters);
    sql.push_str(
        " ORDER BY (g.played_date IS NULL) ASC, g.played_date DESC,
                   (g.utc_time IS NULL) ASC, g.utc_time DESC, g.id DESC",
    );

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| map_rusqlite_error(err, "prepare in-scope games query"))?;
    let rows = stmt
        .query_map(params_from_iter(params), |r| {
            Ok(ScopedGameRow {
                id: r.get(0)?,
                start_fen: r.get(1)?,
                white: r.get(2)?,
                black: r.get(3)?,
                played_date: r.get(4)?,
                utc_time: r.get(5)?,
                result: r.get(6)?,
                user_color: r.get(7)?,
                platform: r.get(8)?,
                time_control: r.get(9)?,
                base_seconds: r.get(10)?,
                eco: r.get(11)?,
                opening_name: r.get(12)?,
                analysis_status: r.get(13)?,
                current_run_id: r.get(14)?,
                run_status: r.get(15)?,
                profile: r.get(16)?,
                classifier_version: r.get(17)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query in-scope games"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read in-scope game row"))?;
    Ok(rows)
}

pub(crate) fn load_owner_move_rows(
    conn: &Connection,
    game_id: i64,
    start_fen: &str,
    user_color: &str,
    run_id: Option<i64>,
) -> AppResult<Vec<OwnerMoveRow>> {
    let start_is_white = start_fen_is_white(start_fen);
    let mut stmt = conn
        .prepare(
            "SELECT m.ply, m.clock_after_ms, m.time_spent_ms,
                    ma.phase, ma.cpl, ma.move_accuracy, ma.loss,
                    ma.classification, ma.tags_json
             FROM moves m
             LEFT JOIN move_analysis ma
               ON ma.run_id = ?2 AND ma.ply = m.ply
             WHERE m.game_id = ?1
             ORDER BY m.ply ASC",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare owner move rows query"))?;

    let rows = stmt
        .query_map(rusqlite::params![game_id, run_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<i32>>(4)?,
                r.get::<_, Option<f64>>(5)?,
                r.get::<_, Option<f64>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
            ))
        })
        .map_err(|err| map_rusqlite_error(err, "query owner move rows"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read owner move row"))?;

    let mut out = Vec::new();
    for (ply, clock_after_ms, time_spent_ms, phase, cpl, move_acc, loss, class_raw, tags_json) in
        rows
    {
        if !is_owner_ply(ply, start_is_white, user_color) {
            continue;
        }
        let move_accuracy = move_acc.or_else(|| loss.map(move_accuracy_from_loss));
        let canon = canonical_class(class_raw.as_deref(), tags_json.as_deref());
        out.push(OwnerMoveRow {
            ply,
            phase: phase.map(|p| p.trim().to_ascii_lowercase()),
            cpl,
            move_accuracy,
            canonical_class: canon,
            clock_after_ms,
            time_spent_ms,
        });
    }
    Ok(out)
}

pub(crate) fn canonical_class_counts_for_run(
    conn: &Connection,
    run_id: i64,
) -> AppResult<ClassCounts> {
    let mut stmt = conn
        .prepare("SELECT classification, tags_json FROM move_analysis WHERE run_id = ?1")
        .map_err(|err| map_rusqlite_error(err, "prepare run class counts query"))?;
    let mut counts = ClassCounts::default();
    let rows = stmt
        .query_map([run_id], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
            ))
        })
        .map_err(|err| map_rusqlite_error(err, "query run class counts"))?;
    for row in rows {
        let (class_raw, tags_json) =
            row.map_err(|err| map_rusqlite_error(err, "read run class row"))?;
        if let Some(c) = canonical_class(class_raw.as_deref(), tags_json.as_deref()) {
            counts.increment(c);
        }
    }
    Ok(counts)
}

#[derive(Default)]
struct PhaseAccumulator {
    scored_accs: Vec<f64>,
    cpl_sum: i64,
    cpl_count: usize,
    mistakes: usize,
    blunders: usize,
    missed_wins: usize,
    inaccuracies: usize,
}

impl PhaseAccumulator {
    fn record(&mut self, row: &OwnerMoveRow) {
        let Some(class) = row.canonical_class else {
            return;
        };
        if !is_scored_class(class) {
            return;
        }
        if let Some(acc) = row.move_accuracy {
            self.scored_accs.push(acc);
        }
        if let Some(cpl) = row.cpl {
            self.cpl_sum += i64::from(cpl);
            self.cpl_count += 1;
        }
        match class {
            "mistake" => self.mistakes += 1,
            "blunder" => self.blunders += 1,
            "missed_win" => self.missed_wins += 1,
            "inaccuracy" => self.inaccuracies += 1,
            _ => {}
        }
    }

    fn finish(self) -> PhaseBucketStats {
        let scored_move_count = self.scored_accs.len();
        PhaseBucketStats {
            scored_move_count,
            accuracy: aggregate_accuracy(&self.scored_accs),
            acpl: if self.cpl_count > 0 {
                Some(self.cpl_sum as f64 / self.cpl_count as f64)
            } else {
                None
            },
            mistakes: self.mistakes,
            blunders: self.blunders,
            missed_wins: self.missed_wins,
            inaccuracies: self.inaccuracies,
        }
    }
}

fn pct_opt(num: f64, den: usize) -> Option<f64> {
    if den == 0 {
        None
    } else {
        Some((num / den as f64) * 100.0)
    }
}

fn per_game_opt(count: usize, games: usize) -> Option<f64> {
    if games == 0 {
        None
    } else {
        Some(count as f64 / games as f64)
    }
}

fn classify_outcome(user_color: &str, result: &str) -> Option<(usize, usize, usize)> {
    match (user_color, result) {
        ("white", "1-0") | ("black", "0-1") => Some((1, 0, 0)),
        ("white" | "black", "1/2-1/2") => Some((0, 1, 0)),
        ("white", "0-1") | ("black", "1-0") => Some((0, 0, 1)),
        _ => None,
    }
}

pub(crate) fn compute_aggregate_for_games(
    conn: &Connection,
    games: &[ScopedGameRow],
    tt_config: &TimeTroubleConfig,
) -> AppResult<AggregateStats> {
    let mut wins = 0usize;
    let mut draws = 0usize;
    let mut losses = 0usize;
    let mut analysed_games = 0usize;
    let mut partial_runs = 0usize;
    let mut owner_total_moves = 0usize;
    let mut owner_scored_moves = 0usize;
    let mut cpl_sum = 0i64;
    let mut cpl_count = 0usize;
    let mut game_accs = Vec::new();
    let mut per_game_accuracy = BTreeMap::new();
    let mut class_counts_all = ClassCounts::default();
    let mut opening_phase = PhaseAccumulator::default();
    let mut middlegame_phase = PhaseAccumulator::default();
    let mut endgame_phase = PhaseAccumulator::default();
    let mut run_pairs = Vec::new();
    let mut tt_acc = TimeTroubleAccumulator::default();

    for game in games {
        if let Some((w, d, l)) = classify_outcome(&game.user_color, &game.result) {
            wins += w;
            draws += d;
            losses += l;
        }
        if game.is_partial() {
            partial_runs += 1;
        }
        if !game.has_complete_run() {
            continue;
        }
        let Some(run_id) = game.current_run_id else {
            continue;
        };
        analysed_games += 1;
        if let (Some(profile), Some(cv)) = (&game.profile, game.classifier_version) {
            run_pairs.push((profile.clone(), cv));
        }

        let owner_moves = load_owner_move_rows(
            conn,
            game.id,
            &game.start_fen,
            &game.user_color,
            Some(run_id),
        )?;

        let mut this_game_accs = Vec::new();
        for row in &owner_moves {
            if let Some(class) = row.canonical_class {
                owner_total_moves += 1;
                class_counts_all.increment(class);
                if is_scored_class(class) {
                    owner_scored_moves += 1;
                    if let Some(acc) = row.move_accuracy {
                        this_game_accs.push(acc);
                    }
                    if let Some(cpl) = row.cpl {
                        cpl_sum += i64::from(cpl);
                        cpl_count += 1;
                    }
                }
                match row.phase.as_deref() {
                    Some("opening") => opening_phase.record(row),
                    Some("middlegame") => middlegame_phase.record(row),
                    Some("endgame") => endgame_phase.record(row),
                    _ => {}
                }
            }
        }

        if let Some(g_acc) = aggregate_accuracy(&this_game_accs) {
            game_accs.push(g_acc);
            per_game_accuracy.insert(game.id, g_acc);
        }

        if is_daily_time_control(game.time_control.as_deref(), game.base_seconds) {
            tt_acc.record_daily_excluded();
        } else if let Some(base_secs) =
            resolve_base_seconds(game.time_control.as_deref(), game.base_seconds)
        {
            tt_acc.add_game(game.id, base_secs, true, &owner_moves, tt_config);
        } else {
            tt_acc.record_no_clock_game();
        }
    }

    let in_scope_games = games.len();
    let result_eligible_games = wins + draws + losses;
    let total_errors =
        class_counts_all.mistake + class_counts_all.blunder + class_counts_all.missed_win;

    let avg_accuracy = if game_accs.is_empty() {
        None
    } else {
        Some(game_accs.iter().sum::<f64>() / game_accs.len() as f64)
    };
    let acpl = if cpl_count > 0 {
        Some(cpl_sum as f64 / cpl_count as f64)
    } else {
        None
    };

    let class_counts_scored = class_counts_all.scored_only();
    let rates_per_100_scored_moves =
        ClassRates::from_counts(&class_counts_scored, owner_scored_moves);
    let time_trouble: TimeTroubleReport = tt_acc.finish(false);
    let mixed_runs_warning = mixed_runs_warning_from_pairs(&run_pairs);

    let blunders = class_counts_all.blunder;
    let mistakes = class_counts_all.mistake;
    let inaccuracies = class_counts_all.inaccuracy;

    Ok(AggregateStats {
        sample_sizes: ScopeCounts {
            in_scope_games,
            in_scope_game_ids: games.iter().map(|g| g.id).collect(),
            result_eligible_games,
            analysis_eligible_complete_games: analysed_games,
            partial_runs_in_scope: partial_runs,
            owner_total_moves_complete_runs: owner_total_moves,
            owner_scored_moves_non_book_non_forced: owner_scored_moves,
            time_trouble_eligible_games: time_trouble.eligible_games,
        },
        wins,
        draws,
        losses,
        win_pct: pct_opt(wins as f64, result_eligible_games),
        draw_pct: pct_opt(draws as f64, result_eligible_games),
        loss_pct: pct_opt(losses as f64, result_eligible_games),
        score_pct: pct_opt(wins as f64 + 0.5 * draws as f64, result_eligible_games),
        analysed_pct: pct_opt(analysed_games as f64, in_scope_games),
        per_game_accuracy,
        avg_accuracy,
        acpl,
        class_counts_all,
        class_counts_scored,
        errors_per_game_complete: per_game_opt(total_errors, analysed_games),
        blunders_per_game_complete: per_game_opt(blunders, analysed_games),
        mistakes_per_game_complete: per_game_opt(mistakes, analysed_games),
        inaccuracies_per_game_complete: per_game_opt(inaccuracies, analysed_games),
        rates_per_100_scored_moves,
        phase_stats: PhaseStats {
            opening: opening_phase.finish(),
            middlegame: middlegame_phase.finish(),
            endgame: endgame_phase.finish(),
        },
        time_trouble,
        mixed_runs_warning,
    })
}

fn build_recent_games(
    games: &[ScopedGameRow],
    per_game_accuracy: &BTreeMap<i64, f64>,
    limit: usize,
) -> Vec<RecentGameSummary> {
    games
        .iter()
        .take(limit)
        .map(|g| RecentGameSummary {
            game_id: g.id,
            white: g.white.clone(),
            black: g.black.clone(),
            played_date: g.played_date.clone(),
            utc_time: g.utc_time.clone(),
            result: g.result.clone(),
            user_color: Some(g.user_color.clone()),
            platform: g.platform.clone(),
            time_control: g.time_control.clone(),
            eco: g.eco.clone(),
            opening_name: g.opening_name.clone(),
            analysis_status: g.analysis_status.clone(),
            is_partial: g.is_partial(),
            owner_accuracy: per_game_accuracy.get(&g.id).copied(),
        })
        .collect()
}

/// Loads recent non-deleted primary standard-chess games regardless of whether
/// `user_color` is known yet, so Dashboard Recent Games never falsely reports
/// "No games imported yet" when games exist awaiting identity matching.
fn load_recent_games_any_owner(
    conn: &Connection,
    filters: &StatsFilter,
    per_game_accuracy: &BTreeMap<i64, f64>,
    limit: usize,
) -> AppResult<Vec<RecentGameSummary>> {
    let mut sql = "SELECT g.id, g.white, g.black, g.played_date, g.utc_time,
                          g.result, g.user_color, g.platform, g.time_control,
                          g.eco, g.opening_name, g.analysis_status, r.status
                   FROM games g
                   LEFT JOIN analysis_runs r
                     ON r.id = g.current_run_id AND r.game_id = g.id
                   WHERE g.deleted_at IS NULL
                     AND g.is_primary = 1
                     AND NOT EXISTS (
                       SELECT 1 FROM game_tags gt
                       WHERE gt.game_id = g.id
                         AND LOWER(gt.name) = 'variant'
                         AND LOWER(TRIM(gt.value)) NOT IN ('', 'standard')
                     )"
    .to_string();
    let mut params = Vec::new();
    if let Some(ref platform) = filters.platform {
        let idx = params.len() + 1;
        sql.push_str(&format!(
            " AND LOWER(TRIM(COALESCE(g.platform, ''))) = LOWER(TRIM(?{idx}))"
        ));
        params.push(Value::Text(platform.clone()));
    }
    if let Some(ref time_control) = filters.time_control {
        let idx = params.len() + 1;
        sql.push_str(&format!(
            " AND LOWER(TRIM(COALESCE(g.time_control, ''))) = LOWER(TRIM(?{idx}))"
        ));
        params.push(Value::Text(time_control.clone()));
    }
    if let Some(ref color) = filters.color {
        let idx = params.len() + 1;
        sql.push_str(&format!(
            " AND LOWER(TRIM(COALESCE(g.user_color, ''))) = LOWER(TRIM(?{idx}))"
        ));
        params.push(Value::Text(color.clone()));
    }
    let limit_idx = params.len() + 1;
    sql.push_str(&format!(
        " ORDER BY (g.played_date IS NULL) ASC, g.played_date DESC,
                   (g.utc_time IS NULL) ASC, g.utc_time DESC, g.id DESC
          LIMIT ?{limit_idx}"
    ));
    params.push(Value::Integer(i64::try_from(limit).unwrap_or(10)));

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| map_rusqlite_error(err, "prepare recent games query"))?;
    let rows = stmt
        .query_map(params_from_iter(params), |r| {
            let game_id: i64 = r.get(0)?;
            let analysis_status: String = r.get(11)?;
            let run_status: Option<String> = r.get(12)?;
            let is_partial = run_status.as_deref() == Some("partial")
                || (run_status.as_deref() != Some("complete") && analysis_status == "partial");
            Ok(RecentGameSummary {
                game_id,
                white: r.get(1)?,
                black: r.get(2)?,
                played_date: r.get(3)?,
                utc_time: r.get(4)?,
                result: r.get(5)?,
                user_color: r.get(6)?,
                platform: r.get(7)?,
                time_control: r.get(8)?,
                eco: r.get(9)?,
                opening_name: r.get(10)?,
                analysis_status,
                is_partial,
                owner_accuracy: per_game_accuracy.get(&game_id).copied(),
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query recent games"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read recent game row"))?;
    Ok(rows)
}

/// Computes dashboard summary statistics matching `docs/METRICS.md` and Part 3.2.
pub fn dashboard_stats(conn: &Connection, filters: &StatsFilter) -> AppResult<DashboardStats> {
    let total_imported: usize =
        conn.query_row(
            "SELECT COUNT(*) FROM games WHERE deleted_at IS NULL",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|err| map_rusqlite_error(err, "count total imported games"))? as usize;

    let games = load_in_scope_games(conn, filters)?;
    let stats = compute_aggregate_for_games(conn, &games, &TimeTroubleConfig::default())?;
    let recent_games = load_recent_games_any_owner(
        conn,
        filters,
        &stats.per_game_accuracy,
        DEFAULT_RECENT_GAMES_LIMIT,
    )?;
    let callout = weakness_callout(conn, filters)?;

    let in_scope = stats.sample_sizes.in_scope_games;
    let analysed = stats.sample_sizes.analysis_eligible_complete_games;
    let partial = stats.sample_sizes.partial_runs_in_scope;
    let pending = in_scope.saturating_sub(analysed);

    Ok(DashboardStats {
        total_imported,
        in_scope,
        analysed,
        pending,
        partial,
        stats,
        recent_games,
        weakness_callout: callout,
    })
}

/// Computes an F5 progress report using today's UTC date as the window end date.
pub fn progress_report(
    conn: &Connection,
    window: ProgressWindow,
    filters: &StatsFilter,
) -> AppResult<ProgressReport> {
    let today = today_utc_iso_date();
    progress_report_at(conn, window, filters, &today, &TimeTroubleConfig::default())
}

/// Computes an F5 progress report anchored at an explicit `YYYY-MM-DD` `reference_date`.
pub fn progress_report_at(
    conn: &Connection,
    window: ProgressWindow,
    filters: &StatsFilter,
    reference_date: &str,
    time_trouble_config: &TimeTroubleConfig,
) -> AppResult<ProgressReport> {
    let games = load_in_scope_games(conn, filters)?;
    match window {
        ProgressWindow::AllTime => {
            let current = compute_aggregate_for_games(conn, &games, time_trouble_config)?;
            let mixed_runs_warning = current.mixed_runs_warning.clone();
            Ok(ProgressReport {
                window,
                filters: filters.clone(),
                current_range: None,
                preceding_range: None,
                undated_excluded_count: 0,
                current,
                preceding: None,
                mixed_runs_warning,
            })
        }
        ProgressWindow::LastGames(n) => {
            if n == 0 {
                return Err(AppError::invalid_input(
                    "Game window size must be positive.",
                    Some("window=LastGames(0)"),
                ));
            }
            let current_slice: Vec<ScopedGameRow> = games.iter().take(n).cloned().collect();
            let preceding_slice: Vec<ScopedGameRow> =
                games.iter().skip(n).take(n).cloned().collect();

            let mut combined = Vec::with_capacity(current_slice.len() + preceding_slice.len());
            combined.extend(current_slice.iter().cloned());
            combined.extend(preceding_slice.iter().cloned());
            let mixed_runs_warning = mixed_warning_for_games(&combined);

            let current = compute_aggregate_for_games(conn, &current_slice, time_trouble_config)?;
            let preceding =
                compute_aggregate_for_games(conn, &preceding_slice, time_trouble_config)?;

            Ok(ProgressReport {
                window,
                filters: filters.clone(),
                current_range: None,
                preceding_range: None,
                undated_excluded_count: 0,
                current,
                preceding: Some(preceding),
                mixed_runs_warning,
            })
        }
        ProgressWindow::LastDays(days) => {
            if days == 0 {
                return Err(AppError::invalid_input(
                    "Day window size must be positive.",
                    Some("window=LastDays(0)"),
                ));
            }
            let span = days as i64;
            let cur_start = shift_iso_date(reference_date, -(span - 1)).ok_or_else(|| {
                AppError::invalid_input(
                    "Reference date must use YYYY-MM-DD format.",
                    Some(format!("reference_date={reference_date}")),
                )
            })?;
            let cur_end = reference_date.to_string();
            let prev_end = shift_iso_date(reference_date, -span).ok_or_else(|| {
                AppError::invalid_input(
                    "Reference date is out of supported range.",
                    Some(format!("reference_date={reference_date}")),
                )
            })?;
            let prev_start = shift_iso_date(reference_date, -(2 * span - 1)).ok_or_else(|| {
                AppError::invalid_input(
                    "Reference date is out of supported range.",
                    Some(format!("reference_date={reference_date}")),
                )
            })?;

            let mut undated_excluded_count = 0usize;
            let mut current_slice = Vec::new();
            let mut preceding_slice = Vec::new();

            for g in games {
                let Some(ref played_date) = g.played_date else {
                    undated_excluded_count += 1;
                    continue;
                };
                if played_date >= &cur_start && played_date <= &cur_end {
                    current_slice.push(g);
                } else if played_date >= &prev_start && played_date <= &prev_end {
                    preceding_slice.push(g);
                }
            }

            let mut combined = Vec::with_capacity(current_slice.len() + preceding_slice.len());
            combined.extend(current_slice.iter().cloned());
            combined.extend(preceding_slice.iter().cloned());
            let mixed_runs_warning = mixed_warning_for_games(&combined);

            let current = compute_aggregate_for_games(conn, &current_slice, time_trouble_config)?;
            let preceding =
                compute_aggregate_for_games(conn, &preceding_slice, time_trouble_config)?;

            Ok(ProgressReport {
                window,
                filters: filters.clone(),
                current_range: Some((cur_start, cur_end)),
                preceding_range: Some((prev_start, prev_end)),
                undated_excluded_count,
                current,
                preceding: Some(preceding),
                mixed_runs_warning,
            })
        }
    }
}

fn mixed_warning_for_games(games: &[ScopedGameRow]) -> Option<MixedRunsWarning> {
    let pairs: Vec<(String, i64)> = games
        .iter()
        .filter(|g| g.has_complete_run())
        .filter_map(|g| Some((g.profile.clone()?, g.classifier_version?)))
        .collect();
    mixed_runs_warning_from_pairs(&pairs)
}

struct GameEvalSummary {
    accuracy: Option<f64>,
    cpl_sum: i64,
    cpl_count: usize,
}

fn build_opening_rows(
    games: &[ScopedGameRow],
    per_game_stats: &BTreeMap<i64, GameEvalSummary>,
) -> Vec<OpeningStatRow> {
    #[derive(Default)]
    struct OpeningAcc {
        games: usize,
        wins: usize,
        draws: usize,
        losses: usize,
        analysed_games: usize,
        game_accs: Vec<f64>,
        cpl_sum: i64,
        cpl_count: usize,
    }

    let mut map: BTreeMap<(String, String), OpeningAcc> = BTreeMap::new();
    for g in games {
        let eco_key = g.eco.clone().unwrap_or_default();
        let name_key = g
            .opening_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Unknown opening".to_string());
        let entry = map.entry((eco_key, name_key)).or_default();
        entry.games += 1;
        if let Some((w, d, l)) = classify_outcome(&g.user_color, &g.result) {
            entry.wins += w;
            entry.draws += d;
            entry.losses += l;
        }
        if g.has_complete_run() {
            entry.analysed_games += 1;
            if let Some(summary) = per_game_stats.get(&g.id) {
                if let Some(acc) = summary.accuracy {
                    entry.game_accs.push(acc);
                }
                entry.cpl_sum += summary.cpl_sum;
                entry.cpl_count += summary.cpl_count;
            }
        }
    }

    let mut rows: Vec<OpeningStatRow> = map
        .into_iter()
        .map(|((eco_key, opening_name), acc)| {
            let result_games = acc.wins + acc.draws + acc.losses;
            OpeningStatRow {
                eco: if eco_key.is_empty() {
                    None
                } else {
                    Some(eco_key)
                },
                opening_name,
                games: acc.games,
                result_games,
                analysed_games: acc.analysed_games,
                wins: acc.wins,
                draws: acc.draws,
                losses: acc.losses,
                win_pct: pct_opt(acc.wins as f64, result_games),
                draw_pct: pct_opt(acc.draws as f64, result_games),
                loss_pct: pct_opt(acc.losses as f64, result_games),
                score_pct: pct_opt(acc.wins as f64 + 0.5 * acc.draws as f64, result_games),
                avg_accuracy: if acc.game_accs.is_empty() {
                    None
                } else {
                    Some(acc.game_accs.iter().sum::<f64>() / acc.game_accs.len() as f64)
                },
                acpl: if acc.cpl_count > 0 {
                    Some(acc.cpl_sum as f64 / acc.cpl_count as f64)
                } else {
                    None
                },
            }
        })
        .collect();

    rows.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then_with(|| a.eco.cmp(&b.eco))
            .then_with(|| a.opening_name.cmp(&b.opening_name))
    });
    rows
}

fn load_per_game_eval_summaries(
    conn: &Connection,
    games: &[ScopedGameRow],
) -> AppResult<BTreeMap<i64, GameEvalSummary>> {
    let mut map = BTreeMap::new();
    for g in games {
        if !g.has_complete_run() {
            continue;
        }
        let Some(run_id) = g.current_run_id else {
            continue;
        };
        let moves = load_owner_move_rows(conn, g.id, &g.start_fen, &g.user_color, Some(run_id))?;
        let mut accs = Vec::new();
        let mut cpl_sum = 0i64;
        let mut cpl_count = 0usize;
        for m in &moves {
            if let Some(c) = m.canonical_class
                && is_scored_class(c)
            {
                if let Some(acc) = m.move_accuracy {
                    accs.push(acc);
                }
                if let Some(cpl) = m.cpl {
                    cpl_sum += i64::from(cpl);
                    cpl_count += 1;
                }
            }
        }
        map.insert(
            g.id,
            GameEvalSummary {
                accuracy: aggregate_accuracy(&accs),
                cpl_sum,
                cpl_count,
            },
        );
    }
    Ok(map)
}

/// Computes opening-level results and analysis metrics across matching in-scope games.
pub fn opening_stats(conn: &Connection, filters: &StatsFilter) -> AppResult<OpeningStatsReport> {
    let games = load_in_scope_games(conn, filters)?;
    let overall = compute_aggregate_for_games(conn, &games, &TimeTroubleConfig::default())?;
    let per_game = load_per_game_eval_summaries(conn, &games)?;
    let openings = build_opening_rows(&games, &per_game);
    Ok(OpeningStatsReport {
        openings,
        sample_size: overall.sample_sizes,
        mixed_runs_warning: overall.mixed_runs_warning,
    })
}

/// Computes Phase 8 H opponent analysis from stored in-scope games only.
pub fn opponent_analysis(conn: &Connection, opponent_name: &str) -> AppResult<OpponentAnalysis> {
    let trimmed = opponent_name.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input(
            "Opponent name must not be empty.",
            Some("opponent_name was blank"),
        ));
    }

    let sql = format!(
        "SELECT g.id, g.start_fen, g.white, g.black, g.played_date, g.utc_time,
                g.result, g.user_color, g.platform, g.time_control, g.base_seconds,
                g.eco, g.opening_name, g.analysis_status, g.current_run_id,
                r.status, r.profile, r.classifier_version
         FROM games g
         LEFT JOIN analysis_runs r
           ON r.id = g.current_run_id AND r.game_id = g.id
         WHERE {}
           AND (
             (g.user_color = 'white' AND LOWER(TRIM(COALESCE(g.black, ''))) = LOWER(?1))
             OR (g.user_color = 'black' AND LOWER(TRIM(COALESCE(g.white, ''))) = LOWER(?1))
           )
         ORDER BY (g.played_date IS NULL) ASC, g.played_date DESC,
                  (g.utc_time IS NULL) ASC, g.utc_time DESC, g.id DESC",
        in_scope_sql_condition()
    );

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| map_rusqlite_error(err, "prepare opponent_analysis query"))?;
    let games = stmt
        .query_map([trimmed], |r| {
            Ok(ScopedGameRow {
                id: r.get(0)?,
                start_fen: r.get(1)?,
                white: r.get(2)?,
                black: r.get(3)?,
                played_date: r.get(4)?,
                utc_time: r.get(5)?,
                result: r.get(6)?,
                user_color: r.get(7)?,
                platform: r.get(8)?,
                time_control: r.get(9)?,
                base_seconds: r.get(10)?,
                eco: r.get(11)?,
                opening_name: r.get(12)?,
                analysis_status: r.get(13)?,
                current_run_id: r.get(14)?,
                run_status: r.get(15)?,
                profile: r.get(16)?,
                classifier_version: r.get(17)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query opponent games"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read opponent game row"))?;

    let stats = compute_aggregate_for_games(conn, &games, &TimeTroubleConfig::default())?;
    let per_game = load_per_game_eval_summaries(conn, &games)?;
    let top_openings = build_opening_rows(&games, &per_game);
    let recent_games =
        build_recent_games(&games, &stats.per_game_accuracy, DEFAULT_RECENT_GAMES_LIMIT);

    let white_games: Vec<ScopedGameRow> = games
        .iter()
        .filter(|g| g.user_color == "white")
        .cloned()
        .collect();
    let black_games: Vec<ScopedGameRow> = games
        .iter()
        .filter(|g| g.user_color == "black")
        .cloned()
        .collect();

    let as_white = build_color_split(&white_games, &per_game);
    let as_black = build_color_split(&black_games, &per_game);

    Ok(OpponentAnalysis {
        opponent_name: trimmed.to_string(),
        sample_size: stats.sample_sizes.clone(),
        stats,
        as_white,
        as_black,
        top_openings,
        recent_games,
    })
}

fn build_color_split(
    games: &[ScopedGameRow],
    per_game: &BTreeMap<i64, GameEvalSummary>,
) -> OpponentColorSplit {
    let mut wins = 0usize;
    let mut draws = 0usize;
    let mut losses = 0usize;
    let mut analysed_games = 0usize;
    let mut game_accs = Vec::new();
    let mut cpl_sum = 0i64;
    let mut cpl_count = 0usize;

    for g in games {
        if let Some((w, d, l)) = classify_outcome(&g.user_color, &g.result) {
            wins += w;
            draws += d;
            losses += l;
        }
        if g.has_complete_run() {
            analysed_games += 1;
            if let Some(summary) = per_game.get(&g.id) {
                if let Some(acc) = summary.accuracy {
                    game_accs.push(acc);
                }
                cpl_sum += summary.cpl_sum;
                cpl_count += summary.cpl_count;
            }
        }
    }

    let result_games = wins + draws + losses;
    OpponentColorSplit {
        games: games.len(),
        result_games,
        analysed_games,
        wins,
        draws,
        losses,
        score_pct: pct_opt(wins as f64 + 0.5 * draws as f64, result_games),
        avg_accuracy: if game_accs.is_empty() {
            None
        } else {
            Some(game_accs.iter().sum::<f64>() / game_accs.len() as f64)
        },
        acpl: if cpl_count > 0 {
            Some(cpl_sum as f64 / cpl_count as f64)
        } else {
            None
        },
    }
}
