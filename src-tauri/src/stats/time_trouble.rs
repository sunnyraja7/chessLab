// SPDX-License-Identifier: GPL-3.0-or-later

//! Time-trouble analysis (`docs/SPEC.md` Part 3.8 F7 & `docs/DECISIONS.md` ADR-013).
//!
//! Excludes daily/correspondence games, never estimates missing clocks, and
//! reports both all-own-clocked-moves and scored-moves error denominators.

use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult};

use super::aggregate::{OwnerMoveRow, append_filter_clauses, load_owner_move_rows};
use super::{
    MixedRunsWarning, StatsFilter, aggregate_accuracy, in_scope_sql_condition, is_error_class,
    is_scored_class, mixed_runs_warning_from_pairs,
};

pub const DEFAULT_TIME_TROUBLE_FRACTION: f64 = 0.10;
pub const DEFAULT_TIME_TROUBLE_MIN_MS: i64 = 20_000;
pub const DEFAULT_VERY_FAST_BLUNDER_MS: i64 = 2_000;
pub const DEFAULT_LONG_THINK_RATIO: f64 = 0.15;
pub const DAILY_BASE_SECONDS_THRESHOLD: i64 = 86_400;

/// Configurable thresholds for F7 time-trouble analysis (`ADR-013`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct TimeTroubleConfig {
    /// Fraction of base time defining time trouble (default `0.10`).
    pub threshold_fraction: f64,
    /// Minimum time-trouble threshold in milliseconds (default `20_000`).
    pub threshold_min_ms: i64,
    /// Maximum think time in ms for a blunder to count as very fast (default `2_000`).
    pub very_fast_blunder_ms: i64,
    /// Optional fraction of base time defining a long think (default `Some(0.15)`).
    pub long_think_ratio: Option<f64>,
    /// Optional fixed floor in ms defining a long think (default `None`; set `Some(30_000)` for fixed 30s).
    pub long_think_min_ms: Option<i64>,
}

impl Default for TimeTroubleConfig {
    fn default() -> Self {
        Self {
            threshold_fraction: DEFAULT_TIME_TROUBLE_FRACTION,
            threshold_min_ms: DEFAULT_TIME_TROUBLE_MIN_MS,
            very_fast_blunder_ms: DEFAULT_VERY_FAST_BLUNDER_MS,
            long_think_ratio: Some(DEFAULT_LONG_THINK_RATIO),
            long_think_min_ms: None,
        }
    }
}

impl TimeTroubleConfig {
    /// Convenience constructor matching a fixed long-think threshold (e.g. `30_000` ms).
    #[must_use]
    pub fn with_fixed_long_think_ms(min_ms: i64) -> Self {
        Self {
            long_think_ratio: None,
            long_think_min_ms: Some(min_ms.max(0)),
            ..Self::default()
        }
    }

    /// Computes `max(floor(threshold_fraction * base_seconds * 1000), threshold_min_ms)`.
    #[must_use]
    pub fn time_trouble_threshold_ms(&self, base_seconds: i64) -> i64 {
        let base_ms = base_seconds.max(0).saturating_mul(1_000);
        let pct_ms = (self.threshold_fraction.max(0.0) * base_ms as f64).floor() as i64;
        pct_ms.max(self.threshold_min_ms.max(0))
    }

    /// Computes the long-think threshold in ms for a game with `base_seconds`.
    #[must_use]
    pub fn long_think_threshold_ms(&self, base_seconds: i64) -> Option<i64> {
        let base_ms = base_seconds.max(0).saturating_mul(1_000);
        let ratio_ms = self
            .long_think_ratio
            .map(|ratio| (ratio.max(0.0) * base_ms as f64).floor() as i64);
        match (ratio_ms, self.long_think_min_ms.map(|m| m.max(0))) {
            (Some(r), Some(min_ms)) => Some(r.max(min_ms)),
            (Some(r), None) => Some(r),
            (None, Some(min_ms)) => Some(min_ms),
            (None, None) => None,
        }
    }
}

/// Scope selector for [`time_trouble_report`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeTroubleScope {
    Game(i64),
    Filtered(StatsFilter),
}

/// Error-rate and accuracy summary for either inside or outside time trouble.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct TimeTroubleBucket {
    pub all_own_clocked_moves: usize,
    pub scored_own_clocked_moves: usize,
    pub errors: usize,
    pub error_rate_all_own_moves_pct: Option<f64>,
    pub error_rate_scored_moves_pct: Option<f64>,
    pub accuracy: Option<f64>,
}

/// A blunder made within `very_fast_blunder_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct VeryFastBlunder {
    pub game_id: i64,
    pub ply: i64,
    pub time_spent_ms: i64,
}

/// An owner move meeting or exceeding the configured long-think threshold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LongThink {
    pub game_id: i64,
    pub ply: i64,
    pub time_spent_ms: i64,
    pub threshold_ms: i64,
}

/// Total recorded think time (ms) grouped by game phase.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PhaseTimeSpent {
    pub opening: i64,
    pub middlegame: i64,
    pub endgame: i64,
}

/// Full F7 time-trouble report for a single game or filtered game set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct TimeTroubleReport {
    pub has_clock_data: bool,
    pub has_complete_analysis: bool,
    pub is_daily_excluded: bool,
    pub eligible_games: usize,
    pub eligible_game_ids: Vec<i64>,
    pub daily_excluded_games: usize,
    pub no_clock_games: usize,
    pub threshold_ms: Option<i64>,
    pub inside: TimeTroubleBucket,
    pub outside: TimeTroubleBucket,
    pub very_fast_blunders: Vec<VeryFastBlunder>,
    pub long_thinks: Vec<LongThink>,
    pub time_spent_ms_by_phase: PhaseTimeSpent,
    pub message: Option<String>,
    pub mixed_runs_warning: Option<MixedRunsWarning>,
}

#[derive(Default)]
pub(crate) struct TimeTroubleAccumulator {
    eligible_game_ids: Vec<i64>,
    daily_excluded_games: usize,
    no_clock_games: usize,
    inside_all: usize,
    inside_scored: usize,
    inside_errors: usize,
    inside_accs: Vec<f64>,
    outside_all: usize,
    outside_scored: usize,
    outside_errors: usize,
    outside_accs: Vec<f64>,
    very_fast_blunders: Vec<VeryFastBlunder>,
    long_thinks: Vec<LongThink>,
    time_spent_by_phase: PhaseTimeSpent,
    single_threshold_ms: Option<i64>,
    has_complete_analysis: bool,
}

impl TimeTroubleAccumulator {
    pub(crate) fn record_daily_excluded(&mut self) {
        self.daily_excluded_games += 1;
    }

    pub(crate) fn record_no_clock_game(&mut self) {
        self.no_clock_games += 1;
    }

    pub(crate) fn add_game(
        &mut self,
        game_id: i64,
        base_seconds: i64,
        has_complete_run: bool,
        rows: &[OwnerMoveRow],
        config: &TimeTroubleConfig,
    ) {
        let clocked_count = rows.iter().filter(|r| r.clock_after_ms.is_some()).count();
        if clocked_count == 0 {
            self.no_clock_games += 1;
            return;
        }

        let tt_threshold = config.time_trouble_threshold_ms(base_seconds);
        let long_threshold = config.long_think_threshold_ms(base_seconds);
        self.single_threshold_ms = Some(tt_threshold);
        self.eligible_game_ids.push(game_id);
        if has_complete_run {
            self.has_complete_analysis = true;
        }

        for row in rows {
            if let Some(spent) = row.time_spent_ms
                && spent >= 0
            {
                match row.phase.as_deref() {
                    Some("opening") => self.time_spent_by_phase.opening += spent,
                    Some("middlegame") => self.time_spent_by_phase.middlegame += spent,
                    Some("endgame") => self.time_spent_by_phase.endgame += spent,
                    _ => {}
                }

                if let Some(lt) = long_threshold
                    && spent >= lt
                {
                    self.long_thinks.push(LongThink {
                        game_id,
                        ply: row.ply,
                        time_spent_ms: spent,
                        threshold_ms: lt,
                    });
                }

                if has_complete_run
                    && row.canonical_class == Some("blunder")
                    && spent <= config.very_fast_blunder_ms
                {
                    self.very_fast_blunders.push(VeryFastBlunder {
                        game_id,
                        ply: row.ply,
                        time_spent_ms: spent,
                    });
                }
            }

            let Some(clock_after) = row.clock_after_ms else {
                continue;
            };
            if !has_complete_run {
                continue;
            }

            let in_tt = clock_after <= tt_threshold;
            let scored = row.canonical_class.is_some_and(is_scored_class);
            let is_err = row.canonical_class.is_some_and(is_error_class);

            if in_tt {
                self.inside_all += 1;
                if scored {
                    self.inside_scored += 1;
                    if let Some(acc) = row.move_accuracy {
                        self.inside_accs.push(acc);
                    }
                }
                if is_err {
                    self.inside_errors += 1;
                }
            } else {
                self.outside_all += 1;
                if scored {
                    self.outside_scored += 1;
                    if let Some(acc) = row.move_accuracy {
                        self.outside_accs.push(acc);
                    }
                }
                if is_err {
                    self.outside_errors += 1;
                }
            }
        }
    }

    pub(crate) fn finish(self, is_single_game_daily: bool) -> TimeTroubleReport {
        let eligible_games = self.eligible_game_ids.len();
        let has_clock_data = eligible_games > 0;
        let threshold_ms = if eligible_games == 1 {
            self.single_threshold_ms
        } else {
            None
        };

        let inside = TimeTroubleBucket {
            all_own_clocked_moves: self.inside_all,
            scored_own_clocked_moves: self.inside_scored,
            errors: self.inside_errors,
            error_rate_all_own_moves_pct: pct_opt(self.inside_errors, self.inside_all),
            error_rate_scored_moves_pct: pct_opt(self.inside_errors, self.inside_scored),
            accuracy: aggregate_accuracy(&self.inside_accs),
        };
        let outside = TimeTroubleBucket {
            all_own_clocked_moves: self.outside_all,
            scored_own_clocked_moves: self.outside_scored,
            errors: self.outside_errors,
            error_rate_all_own_moves_pct: pct_opt(self.outside_errors, self.outside_all),
            error_rate_scored_moves_pct: pct_opt(self.outside_errors, self.outside_scored),
            accuracy: aggregate_accuracy(&self.outside_accs),
        };

        let message = if is_single_game_daily {
            Some(
                "Daily and correspondence games are excluded from time-trouble analysis."
                    .to_string(),
            )
        } else if !has_clock_data {
            Some("No clock data for this game".to_string())
        } else {
            None
        };

        TimeTroubleReport {
            has_clock_data,
            has_complete_analysis: self.has_complete_analysis,
            is_daily_excluded: is_single_game_daily,
            eligible_games,
            eligible_game_ids: self.eligible_game_ids,
            daily_excluded_games: self.daily_excluded_games,
            no_clock_games: self.no_clock_games,
            threshold_ms,
            inside,
            outside,
            very_fast_blunders: self.very_fast_blunders,
            long_thinks: self.long_thinks,
            time_spent_ms_by_phase: self.time_spent_by_phase,
            message,
            mixed_runs_warning: None,
        }
    }
}

fn pct_opt(num: usize, den: usize) -> Option<f64> {
    if den == 0 {
        None
    } else {
        Some((num as f64 / den as f64) * 100.0)
    }
}

/// Returns `true` when the game's time control is daily/correspondence and must be excluded from F7.
#[must_use]
pub fn is_daily_time_control(time_control: Option<&str>, base_seconds: Option<i64>) -> bool {
    if let Some(base) = base_seconds
        && base >= DAILY_BASE_SECONDS_THRESHOLD
    {
        return true;
    }
    if let Some(tc) = time_control {
        let lower = tc.trim().to_ascii_lowercase();
        if lower.contains('/') || lower.contains("daily") || lower.contains("correspondence") {
            return true;
        }
    }
    false
}

/// Resolves `base_seconds` from the column or a `"base+inc"` time control fallback.
#[must_use]
pub(crate) fn resolve_base_seconds(
    time_control: Option<&str>,
    base_seconds: Option<i64>,
) -> Option<i64> {
    if let Some(base) = base_seconds
        && base > 0
    {
        return Some(base);
    }
    let tc = time_control?.trim();
    if tc.contains('/') {
        return None;
    }
    let base_part = tc.split('+').next()?;
    let parsed: i64 = base_part.trim().parse().ok()?;
    if parsed > 0 { Some(parsed) } else { None }
}

/// Generates an F7 time-trouble report for either one game or a filtered set of games.
pub fn time_trouble_report(
    conn: &Connection,
    scope: &TimeTroubleScope,
    config: &TimeTroubleConfig,
) -> AppResult<TimeTroubleReport> {
    match scope {
        TimeTroubleScope::Game(game_id) => single_game_time_trouble(conn, *game_id, config),
        TimeTroubleScope::Filtered(filters) => filtered_time_trouble(conn, filters, config),
    }
}

struct SingleGameTimeRow {
    start_fen: String,
    user_color: Option<String>,
    time_control: Option<String>,
    base_seconds: Option<i64>,
    current_run_id: Option<i64>,
    is_complete: bool,
}

fn single_game_time_trouble(
    conn: &Connection,
    game_id: i64,
    config: &TimeTroubleConfig,
) -> AppResult<TimeTroubleReport> {
    let row: Option<SingleGameTimeRow> = conn
        .query_row(
            "SELECT g.start_fen, g.user_color, g.time_control, g.base_seconds, g.current_run_id,
                    EXISTS(
                      SELECT 1 FROM analysis_runs r
                      WHERE r.id = g.current_run_id AND r.game_id = g.id AND r.status = 'complete'
                    )
             FROM games g
             WHERE g.id = ?1 AND g.deleted_at IS NULL",
            [game_id],
            |r| {
                Ok(SingleGameTimeRow {
                    start_fen: r.get(0)?,
                    user_color: r.get(1)?,
                    time_control: r.get(2)?,
                    base_seconds: r.get(3)?,
                    current_run_id: r.get(4)?,
                    is_complete: r.get(5)?,
                })
            },
        )
        .map(Some)
        .or_else(|err| match err {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err(map_rusqlite_error(
                other,
                "load game for time_trouble_report",
            )),
        })?;

    let Some(SingleGameTimeRow {
        start_fen,
        user_color,
        time_control,
        base_seconds,
        current_run_id,
        is_complete,
    }) = row
    else {
        return Err(AppError::not_found(
            "Game not found.",
            Some(format!("game_id={game_id}")),
        ));
    };

    let mut acc = TimeTroubleAccumulator::default();
    if is_daily_time_control(time_control.as_deref(), base_seconds) {
        acc.record_daily_excluded();
        return Ok(acc.finish(true));
    }

    let Some(color) = user_color else {
        acc.record_no_clock_game();
        let mut report = acc.finish(false);
        report.message = Some("Owner colour is unknown for this game.".to_string());
        return Ok(report);
    };

    let Some(resolved_base) = resolve_base_seconds(time_control.as_deref(), base_seconds) else {
        acc.record_no_clock_game();
        let mut report = acc.finish(false);
        report.message = Some("No time control base duration recorded for this game.".to_string());
        return Ok(report);
    };

    let run_id_for_join = if is_complete { current_run_id } else { None };
    let moves = load_owner_move_rows(conn, game_id, &start_fen, &color, run_id_for_join)?;
    acc.add_game(game_id, resolved_base, is_complete, &moves, config);
    Ok(acc.finish(false))
}

fn filtered_time_trouble(
    conn: &Connection,
    filters: &StatsFilter,
    config: &TimeTroubleConfig,
) -> AppResult<TimeTroubleReport> {
    let mut sql = format!(
        "SELECT g.id, g.start_fen, g.user_color, g.time_control, g.base_seconds,
                g.current_run_id, r.profile, r.classifier_version
         FROM games g
         JOIN analysis_runs r
           ON r.id = g.current_run_id AND r.game_id = g.id AND r.status = 'complete'
         WHERE {}",
        in_scope_sql_condition()
    );
    let mut params: Vec<rusqlite::types::Value> = Vec::new();
    append_filter_clauses(&mut sql, &mut params, filters);
    sql.push_str(
        " ORDER BY (g.played_date IS NULL) ASC, g.played_date DESC,
                   (g.utc_time IS NULL) ASC, g.utc_time DESC, g.id DESC",
    );

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| map_rusqlite_error(err, "prepare filtered time trouble query"))?;
    let games = stmt
        .query_map(params_from_iter(params), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, i64>(7)?,
            ))
        })
        .map_err(|err| map_rusqlite_error(err, "query filtered time trouble games"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read filtered time trouble game row"))?;

    let mut acc = TimeTroubleAccumulator::default();
    let mut run_pairs = Vec::new();
    for (
        game_id,
        start_fen,
        user_color,
        time_control,
        base_seconds,
        run_id,
        profile,
        classifier_version,
    ) in games
    {
        if is_daily_time_control(time_control.as_deref(), base_seconds) {
            acc.record_daily_excluded();
            continue;
        }
        let Some(resolved_base) = resolve_base_seconds(time_control.as_deref(), base_seconds)
        else {
            acc.record_no_clock_game();
            continue;
        };
        let moves = load_owner_move_rows(conn, game_id, &start_fen, &user_color, Some(run_id))?;
        let has_clocked = moves.iter().any(|m| m.clock_after_ms.is_some());
        if has_clocked {
            run_pairs.push((profile, classifier_version));
        }
        acc.add_game(game_id, resolved_base, true, &moves, config);
    }

    let mut report = acc.finish(false);
    report.mixed_runs_warning = mixed_runs_warning_from_pairs(&run_pairs);
    if !report.has_clock_data {
        report.message = Some("No clock data available for matching games.".to_string());
    }
    Ok(report)
}
