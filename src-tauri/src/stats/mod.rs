// SPDX-License-Identifier: GPL-3.0-or-later

//! Player statistics, F4 swing graph, F5 progress report, F7 time-trouble
//! analysis, material balance, opening stats, opponent analysis, game
//! comparison, and training calendar (`docs/SPEC.md` Parts 3.2, 3.8, 3.9, 11).

pub mod aggregate;
pub mod charts;
pub mod dates;
pub mod time_trouble;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use self::aggregate::{
    DashboardStats, OpeningStatRow, OpeningStatsReport, OpponentAnalysis, OpponentColorSplit,
    ProgressReport, dashboard_stats, opening_stats, opponent_analysis, progress_report,
    progress_report_at,
};
pub use self::charts::{
    CRITICAL_SWING_THRESHOLD, ComparedGameSummary, DivergenceInfo, EvalBand, GameComparison,
    LOSING_BAND_UPPER, MaterialChart, MaterialPoint, SwingGraph, SwingPoint, TrainingCalendar,
    TrainingCalendarDay, WINNING_BAND_LOWER, compare_two_games, material_chart, swing_graph,
    training_calendar,
};
pub use self::time_trouble::{
    DAILY_BASE_SECONDS_THRESHOLD, DEFAULT_LONG_THINK_RATIO, DEFAULT_TIME_TROUBLE_FRACTION,
    DEFAULT_TIME_TROUBLE_MIN_MS, DEFAULT_VERY_FAST_BLUNDER_MS, LongThink, PhaseTimeSpent,
    TimeTroubleBucket, TimeTroubleConfig, TimeTroubleReport, TimeTroubleScope, VeryFastBlunder,
    is_daily_time_control, time_trouble_report,
};

/// Lichess expected-score logistic slope (`docs/SPEC.md` Part 5.2).
pub const EXPECTED_SCORE_K: f64 = 0.003_682_08;

/// Optional filters shared across dashboard, progress, opening, time-trouble, and pattern reports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StatsFilter {
    pub platform: Option<String>,
    pub time_control: Option<String>,
    pub color: Option<String>,
}

/// Time or game window selector for F5 progress reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProgressWindow {
    LastGames(usize),
    LastDays(usize),
    AllTime,
}

/// Warning surfaced when an aggregate mixes analysis runs with different profiles or classifier versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MixedRunsWarning {
    pub profiles: Vec<String>,
    pub classifier_versions: Vec<i64>,
    pub message: String,
}

/// Sample-size counts accompanying every statistical summary (`docs/METRICS.md`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ScopeCounts {
    pub in_scope_games: usize,
    pub in_scope_game_ids: Vec<i64>,
    pub result_eligible_games: usize,
    pub analysis_eligible_complete_games: usize,
    pub partial_runs_in_scope: usize,
    pub owner_total_moves_complete_runs: usize,
    pub owner_scored_moves_non_book_non_forced: usize,
    pub time_trouble_eligible_games: usize,
}

/// Counts for all 11 disjoint move classifications (`docs/SPEC.md` Part 5.4 & `ADR-013`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClassCounts {
    pub book: usize,
    pub forced: usize,
    pub brilliant: usize,
    pub great: usize,
    pub missed_win: usize,
    pub best: usize,
    pub excellent: usize,
    pub good: usize,
    pub inaccuracy: usize,
    pub mistake: usize,
    pub blunder: usize,
}

impl ClassCounts {
    pub(crate) fn increment(&mut self, canonical: &str) {
        match canonical {
            "book" => self.book += 1,
            "forced" => self.forced += 1,
            "brilliant" => self.brilliant += 1,
            "great" => self.great += 1,
            "missed_win" => self.missed_win += 1,
            "best" => self.best += 1,
            "excellent" => self.excellent += 1,
            "good" => self.good += 1,
            "inaccuracy" => self.inaccuracy += 1,
            "mistake" => self.mistake += 1,
            "blunder" => self.blunder += 1,
            _ => {}
        }
    }

    /// Returns a copy with `book` and `forced` zeroed for scored-move reporting.
    #[must_use]
    pub fn scored_only(&self) -> Self {
        Self {
            book: 0,
            forced: 0,
            brilliant: self.brilliant,
            great: self.great,
            missed_win: self.missed_win,
            best: self.best,
            excellent: self.excellent,
            good: self.good,
            inaccuracy: self.inaccuracy,
            mistake: self.mistake,
            blunder: self.blunder,
        }
    }
}

/// Class rates per 100 owner scored (non-book, non-forced) moves; `None` when denominator is 0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct ClassRates {
    pub brilliant: Option<f64>,
    pub great: Option<f64>,
    pub missed_win: Option<f64>,
    pub best: Option<f64>,
    pub excellent: Option<f64>,
    pub good: Option<f64>,
    pub inaccuracy: Option<f64>,
    pub mistake: Option<f64>,
    pub blunder: Option<f64>,
}

impl ClassRates {
    #[must_use]
    pub fn from_counts(counts: &ClassCounts, scored_moves: usize) -> Self {
        let rate = |c: usize| -> Option<f64> {
            if scored_moves == 0 {
                None
            } else {
                Some((c as f64 / scored_moves as f64) * 100.0)
            }
        };
        Self {
            brilliant: rate(counts.brilliant),
            great: rate(counts.great),
            missed_win: rate(counts.missed_win),
            best: rate(counts.best),
            excellent: rate(counts.excellent),
            good: rate(counts.good),
            inaccuracy: rate(counts.inaccuracy),
            mistake: rate(counts.mistake),
            blunder: rate(counts.blunder),
        }
    }
}

/// Accuracy, ACPL, and error counts for a single game phase.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct PhaseBucketStats {
    pub scored_move_count: usize,
    pub accuracy: Option<f64>,
    pub acpl: Option<f64>,
    pub mistakes: usize,
    pub blunders: usize,
    pub missed_wins: usize,
    pub inaccuracies: usize,
}

/// Opening, middlegame, and endgame aggregate metrics.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct PhaseStats {
    pub opening: PhaseBucketStats,
    pub middlegame: PhaseBucketStats,
    pub endgame: PhaseBucketStats,
}

/// Compact summary row for recent-game lists on Dashboard and Opponent Analysis views.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RecentGameSummary {
    pub game_id: i64,
    pub white: Option<String>,
    pub black: Option<String>,
    pub played_date: Option<String>,
    pub utc_time: Option<String>,
    pub result: String,
    pub user_color: Option<String>,
    pub platform: Option<String>,
    pub time_control: Option<String>,
    pub eco: Option<String>,
    pub opening_name: Option<String>,
    pub analysis_status: String,
    pub is_partial: bool,
    pub owner_accuracy: Option<f64>,
}

/// Complete aggregate statistics bundle computed strictly per `docs/METRICS.md`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct AggregateStats {
    pub sample_sizes: ScopeCounts,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
    pub win_pct: Option<f64>,
    pub draw_pct: Option<f64>,
    pub loss_pct: Option<f64>,
    pub score_pct: Option<f64>,
    pub analysed_pct: Option<f64>,
    pub per_game_accuracy: BTreeMap<i64, f64>,
    pub avg_accuracy: Option<f64>,
    pub acpl: Option<f64>,
    pub class_counts_all: ClassCounts,
    pub class_counts_scored: ClassCounts,
    pub errors_per_game_complete: Option<f64>,
    pub blunders_per_game_complete: Option<f64>,
    pub mistakes_per_game_complete: Option<f64>,
    pub inaccuracies_per_game_complete: Option<f64>,
    pub rates_per_100_scored_moves: ClassRates,
    pub phase_stats: PhaseStats,
    pub time_trouble: TimeTroubleReport,
    pub mixed_runs_warning: Option<MixedRunsWarning>,
}

/// Canonical SQL `WHERE` predicate enforcing Part 11 scope on table alias `g`.
///
/// Requires: not deleted, primary version, `user_color` known, and standard chess
/// (`Variant` tag absent, empty, or `"standard"`).
#[must_use]
pub const fn in_scope_sql_condition() -> &'static str {
    "g.deleted_at IS NULL \
     AND g.is_primary = 1 \
     AND g.user_color IS NOT NULL \
     AND NOT EXISTS ( \
       SELECT 1 FROM game_tags gt \
       WHERE gt.game_id = g.id \
         AND LOWER(gt.name) = 'variant' \
         AND LOWER(TRIM(gt.value)) NOT IN ('', 'standard') \
     )"
}

/// Computes `E(cp) = 1 / (1 + exp(-0.00368208 * clamp(cp, -1000, 1000)))`.
#[must_use]
pub fn expected_score_from_cp(cp: i32) -> f64 {
    let clamped = f64::from(cp.clamp(-1000, 1000));
    1.0 / (1.0 + (-EXPECTED_SCORE_K * clamped).exp())
}

/// Computes White-perspective expected score (`0.0..=1.0`) from stored mate/cp fields.
#[must_use]
pub fn expected_score_white(
    cp_white: Option<i32>,
    mate_white: Option<i32>,
    ply_is_white: bool,
    is_after: bool,
) -> Option<f64> {
    if let Some(mate) = mate_white {
        return Some(if mate > 0 {
            1.0
        } else if mate < 0 {
            0.0
        } else if is_after {
            if ply_is_white { 1.0 } else { 0.0 }
        } else if ply_is_white {
            0.0
        } else {
            1.0
        });
    }
    cp_white.map(expected_score_from_cp)
}

/// Computes Lichess move accuracy from mover loss (`docs/SPEC.md` Part 5.5).
#[must_use]
pub fn move_accuracy_from_loss(loss: f64) -> f64 {
    let d = 100.0 * loss.max(0.0);
    (103.1668 * (-0.04354 * d).exp() - 3.1669).clamp(0.0, 100.0)
}

/// Computes ChessLab aggregate accuracy `(arithmetic_mean + harmonic_mean_floor_1) / 2`.
#[must_use]
pub fn aggregate_accuracy(move_accuracies: &[f64]) -> Option<f64> {
    if move_accuracies.is_empty() {
        return None;
    }
    let n = move_accuracies.len() as f64;
    let arith = move_accuracies.iter().copied().sum::<f64>() / n;
    let inv_sum: f64 = move_accuracies.iter().map(|a| 1.0 / a.max(1.0)).sum();
    let harm = n / inv_sum;
    Some((arith + harm) / 2.0)
}

/// Returns `true` if the game's `start_fen` has White to move on ply 1.
#[must_use]
pub fn start_fen_is_white(start_fen: &str) -> bool {
    !matches!(start_fen.split_whitespace().nth(1), Some("b" | "B"))
}

/// Returns `true` when 1-based `ply` belongs to `user_color` given `start_fen`'s initial turn.
#[must_use]
pub fn is_owner_ply(ply: i64, start_is_white: bool, user_color: &str) -> bool {
    let ply_is_white = (ply % 2 == 1) == start_is_white;
    match user_color {
        "white" => ply_is_white,
        "black" => !ply_is_white,
        _ => false,
    }
}

/// Checks whether `tags_json` marks the move with the `"forced"` tag (`ADR-013`).
#[must_use]
pub fn is_forced_tag(tags_json: Option<&str>) -> bool {
    let Some(raw) = tags_json else {
        return false;
    };
    serde_json::from_str::<Vec<String>>(raw)
        .map(|tags| tags.iter().any(|t| t.eq_ignore_ascii_case("forced")))
        .unwrap_or(false)
}

/// Canonicalizes a move's classification, honouring `"forced"` in `tags_json`.
#[must_use]
pub fn canonical_class(
    classification: Option<&str>,
    tags_json: Option<&str>,
) -> Option<&'static str> {
    if is_forced_tag(tags_json) {
        return Some("forced");
    }
    let raw = classification?.trim().to_ascii_lowercase();
    match raw.as_str() {
        "book" => Some("book"),
        "forced" => Some("forced"),
        "brilliant" => Some("brilliant"),
        "great" => Some("great"),
        "missed_win" | "missed win" => Some("missed_win"),
        "best" => Some("best"),
        "excellent" => Some("excellent"),
        "good" => Some("good"),
        "inaccuracy" => Some("inaccuracy"),
        "mistake" => Some("mistake"),
        "blunder" => Some("blunder"),
        _ => None,
    }
}

/// Returns `true` when a canonical classification counts as a scored (non-book, non-forced) move.
#[must_use]
pub fn is_scored_class(canonical: &str) -> bool {
    !matches!(canonical, "book" | "forced")
}

/// Returns `true` for classes counted in F7 time-trouble error rate (`mistakes + blunders + missed wins`).
#[must_use]
pub fn is_error_class(canonical: &str) -> bool {
    matches!(canonical, "mistake" | "blunder" | "missed_win")
}

/// Builds a warning when `(profile, classifier_version)` pairs are not uniform.
#[must_use]
pub(crate) fn mixed_runs_warning_from_pairs(pairs: &[(String, i64)]) -> Option<MixedRunsWarning> {
    let mut profiles: BTreeSet<String> = BTreeSet::new();
    let mut versions: BTreeSet<i64> = BTreeSet::new();
    for (p, v) in pairs {
        profiles.insert(p.clone());
        versions.insert(*v);
    }
    if profiles.len() > 1 || versions.len() > 1 {
        let profiles_vec: Vec<String> = profiles.into_iter().collect();
        let versions_vec: Vec<i64> = versions.into_iter().collect();
        let message = format!(
            "Included analysis runs mix profiles ({}) or classifier versions ({}). Consider re-analysing with one consistent profile for fair comparisons.",
            profiles_vec.join(", "),
            versions_vec
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
        Some(MixedRunsWarning {
            profiles: profiles_vec,
            classifier_versions: versions_vec,
            message,
        })
    } else {
        None
    }
}
