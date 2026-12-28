// SPDX-License-Identifier: GPL-3.0-or-later

//! F2 blunder pattern detector (`docs/SPEC.md` Part 3.8 F2 & `docs/METRICS.md`).
//!
//! Aggregates **confirmed** motifs only across in-scope games with complete
//! current analysis runs. A pattern is labelled a `"weakness"` only when
//! `analysed_games >= 20 && count >= 5 && games_affected >= 3`; trends require
//! at least `20` analysed games on each side.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::error::AppResult;
use crate::stats::aggregate::{ScopedGameRow, load_in_scope_games, load_owner_move_rows};
use crate::stats::{
    MixedRunsWarning, StatsFilter, is_owner_ply, is_scored_class, mixed_runs_warning_from_pairs,
    start_fen_is_white,
};

pub const MIN_ANALYSED_GAMES_FOR_WEAKNESS: usize = 20;
pub const MIN_OCCURRENCES_FOR_WEAKNESS: usize = 5;
pub const MIN_GAMES_AFFECTED_FOR_WEAKNESS: usize = 3;
pub const MIN_GAMES_PER_SIDE_FOR_TREND: usize = 20;
pub const DEFAULT_EVIDENCE_LIMIT: usize = 50;

/// Threshold-gated classification for a recurring motif pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PatternStatus {
    Weakness,
    TooLittleData,
}

/// Availability status for a pattern's recent-vs-older trend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PatternTrendStatus {
    Available,
    TooLittleData,
}

/// Direction of change in occurrences per 100 owner scored moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TrendDirection {
    Improving,
    Worsening,
    Stable,
}

/// Recent-vs-older trend comparison (requires `>= 20` analysed games on each side).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PatternTrend {
    pub status: PatternTrendStatus,
    pub recent_games: usize,
    pub older_games: usize,
    pub recent_count: usize,
    pub older_count: usize,
    pub recent_rate_per_100: Option<f64>,
    pub older_rate_per_100: Option<f64>,
    pub delta_rate_per_100: Option<f64>,
    pub direction: Option<TrendDirection>,
}

/// Clickable evidence position tied to a confirmed motif occurrence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PatternEvidence {
    pub game_id: i64,
    pub run_id: i64,
    pub ply: i64,
    pub fen_before: Option<String>,
    pub san: Option<String>,
    pub uci: Option<String>,
    pub played_date: Option<String>,
    pub white: Option<String>,
    pub black: Option<String>,
    pub user_color: String,
    pub loss: Option<f64>,
    pub classification: Option<String>,
    pub direction: Option<String>,
    pub evidence_json: String,
}

/// Aggregated statistics and evidence for one `(tag, direction)` motif pair.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PatternEntry {
    pub tag: String,
    pub direction: Option<String>,
    pub status: PatternStatus,
    pub count: usize,
    pub games_affected: usize,
    pub rate_per_100_scored_moves: Option<f64>,
    pub total_expected_points_lost: f64,
    pub trend: PatternTrend,
    pub evidence: Vec<PatternEvidence>,
}

/// Dashboard callout returned only when at least one pattern meets the weakness threshold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct WeaknessCallout {
    pub tag: String,
    pub direction: Option<String>,
    pub count: usize,
    pub games_affected: usize,
    pub analysed_games: usize,
    pub rate_per_100_scored_moves: Option<f64>,
    pub total_expected_points_lost: f64,
}

/// Full F2 blunder pattern detector report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PatternsReport {
    pub analysed_games: usize,
    pub owner_scored_moves: usize,
    pub overall_status: PatternStatus,
    pub trend_status: PatternTrendStatus,
    pub trend_games_per_side: usize,
    pub patterns: Vec<PatternEntry>,
    pub weakest_pattern: Option<WeaknessCallout>,
    pub mixed_runs_warning: Option<MixedRunsWarning>,
}

/// Configuration for [`patterns_report`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PatternsConfig {
    /// Maximum evidence positions returned per pattern (`0` means unlimited).
    pub evidence_limit: usize,
}

impl Default for PatternsConfig {
    fn default() -> Self {
        Self {
            evidence_limit: DEFAULT_EVIDENCE_LIMIT,
        }
    }
}

type PatternKey = (String, Option<String>);

#[derive(Default)]
struct PatternAcc {
    count: usize,
    games_affected: BTreeSet<i64>,
    loss_by_position: BTreeMap<(i64, i64), f64>,
    recent_count: usize,
    older_count: usize,
    evidence: Vec<PatternEvidence>,
}

/// Aggregates confirmed motifs across in-scope games with complete current runs.
pub fn patterns_report(
    conn: &Connection,
    filters: &StatsFilter,
    config: &PatternsConfig,
) -> AppResult<PatternsReport> {
    let all_in_scope = load_in_scope_games(conn, filters)?;
    let complete_games: Vec<ScopedGameRow> = all_in_scope
        .into_iter()
        .filter(ScopedGameRow::has_complete_run)
        .collect();

    let analysed_games = complete_games.len();
    let mut run_pairs = Vec::new();
    let mut owner_scored_moves = 0usize;
    let mut per_game_scored: BTreeMap<i64, usize> = BTreeMap::new();

    for g in &complete_games {
        if let (Some(profile), Some(cv)) = (&g.profile, g.classifier_version) {
            run_pairs.push((profile.clone(), cv));
        }
        if let Some(run_id) = g.current_run_id {
            let moves =
                load_owner_move_rows(conn, g.id, &g.start_fen, &g.user_color, Some(run_id))?;
            let scored = moves
                .iter()
                .filter(|m| m.canonical_class.is_some_and(is_scored_class))
                .count();
            owner_scored_moves += scored;
            per_game_scored.insert(g.id, scored);
        }
    }

    let trend_available = analysed_games >= 2 * MIN_GAMES_PER_SIDE_FOR_TREND;
    let half = if trend_available {
        analysed_games / 2
    } else {
        0
    };
    let recent_ids: BTreeSet<i64> = complete_games.iter().take(half).map(|g| g.id).collect();
    let older_ids: BTreeSet<i64> = complete_games
        .iter()
        .skip(half)
        .take(half)
        .map(|g| g.id)
        .collect();

    let recent_scored_moves: usize = recent_ids
        .iter()
        .filter_map(|id| per_game_scored.get(id))
        .sum();
    let older_scored_moves: usize = older_ids
        .iter()
        .filter_map(|id| per_game_scored.get(id))
        .sum();

    let game_meta: BTreeMap<i64, &ScopedGameRow> =
        complete_games.iter().map(|g| (g.id, g)).collect();

    let mut pattern_map: BTreeMap<PatternKey, PatternAcc> = BTreeMap::new();

    for game in &complete_games {
        let Some(run_id) = game.current_run_id else {
            continue;
        };
        let start_is_white = start_fen_is_white(&game.start_fen);

        let mut stmt = conn
            .prepare(
                "SELECT m.ply, m.tag, m.direction, m.evidence_json,
                        mv.fen_before, mv.san, mv.uci,
                        ma.loss, ma.classification
                 FROM motifs m
                 LEFT JOIN moves mv
                   ON mv.game_id = ?2 AND mv.ply = m.ply
                 LEFT JOIN move_analysis ma
                   ON ma.run_id = m.run_id AND ma.ply = m.ply
                 WHERE m.run_id = ?1
                   AND LOWER(m.confidence) = 'confirmed'
                 ORDER BY m.ply ASC, m.id ASC",
            )
            .map_err(|err| map_rusqlite_error(err, "prepare confirmed motifs query"))?;

        let rows = stmt
            .query_map(rusqlite::params![run_id, game.id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<f64>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                ))
            })
            .map_err(|err| map_rusqlite_error(err, "query confirmed motifs"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read confirmed motif row"))?;

        for (ply, tag, direction, evidence_json, fen_before, san, uci, loss, classification) in rows
        {
            if !is_owner_ply(ply, start_is_white, &game.user_color) {
                continue;
            }
            let norm_tag = tag.trim().to_string();
            let norm_dir = direction.map(|d| d.trim().to_ascii_lowercase());
            let key = (norm_tag, norm_dir.clone());
            let acc = pattern_map.entry(key).or_default();
            acc.count += 1;
            acc.games_affected.insert(game.id);
            if let Some(l) = loss {
                acc.loss_by_position
                    .entry((run_id, ply))
                    .or_insert_with(|| l.max(0.0));
            }
            if trend_available {
                if recent_ids.contains(&game.id) {
                    acc.recent_count += 1;
                } else if older_ids.contains(&game.id) {
                    acc.older_count += 1;
                }
            }
            if let Some(meta) = game_meta.get(&game.id) {
                acc.evidence.push(PatternEvidence {
                    game_id: game.id,
                    run_id,
                    ply,
                    fen_before,
                    san,
                    uci,
                    played_date: meta.played_date.clone(),
                    white: meta.white.clone(),
                    black: meta.black.clone(),
                    user_color: meta.user_color.clone(),
                    loss,
                    classification,
                    direction: norm_dir,
                    evidence_json,
                });
            }
        }
    }

    let overall_status = if analysed_games >= MIN_ANALYSED_GAMES_FOR_WEAKNESS {
        PatternStatus::Weakness
    } else {
        PatternStatus::TooLittleData
    };
    let trend_status = if trend_available {
        PatternTrendStatus::Available
    } else {
        PatternTrendStatus::TooLittleData
    };

    let mut patterns: Vec<PatternEntry> = pattern_map
        .into_iter()
        .map(|((tag, direction), mut acc)| {
            let games_affected = acc.games_affected.len();
            let total_expected_points_lost: f64 = acc.loss_by_position.values().sum();
            let rate_per_100_scored_moves = rate_per_100(acc.count, owner_scored_moves);

            let status = if analysed_games >= MIN_ANALYSED_GAMES_FOR_WEAKNESS
                && acc.count >= MIN_OCCURRENCES_FOR_WEAKNESS
                && games_affected >= MIN_GAMES_AFFECTED_FOR_WEAKNESS
            {
                PatternStatus::Weakness
            } else {
                PatternStatus::TooLittleData
            };

            let trend = if trend_available {
                let recent_rate = rate_per_100(acc.recent_count, recent_scored_moves);
                let older_rate = rate_per_100(acc.older_count, older_scored_moves);
                let delta = match (recent_rate, older_rate) {
                    (Some(r), Some(o)) => Some(r - o),
                    _ => None,
                };
                let direction_flag = delta.map(|d| {
                    if d < -0.1 {
                        TrendDirection::Improving
                    } else if d > 0.1 {
                        TrendDirection::Worsening
                    } else {
                        TrendDirection::Stable
                    }
                });
                PatternTrend {
                    status: PatternTrendStatus::Available,
                    recent_games: half,
                    older_games: half,
                    recent_count: acc.recent_count,
                    older_count: acc.older_count,
                    recent_rate_per_100: recent_rate,
                    older_rate_per_100: older_rate,
                    delta_rate_per_100: delta,
                    direction: direction_flag,
                }
            } else {
                PatternTrend {
                    status: PatternTrendStatus::TooLittleData,
                    recent_games: half,
                    older_games: half,
                    recent_count: 0,
                    older_count: 0,
                    recent_rate_per_100: None,
                    older_rate_per_100: None,
                    delta_rate_per_100: None,
                    direction: None,
                }
            };

            acc.evidence.sort_by(|a, b| {
                let la = a.loss.unwrap_or(-1.0);
                let lb = b.loss.unwrap_or(-1.0);
                lb.total_cmp(&la)
                    .then_with(|| b.game_id.cmp(&a.game_id))
                    .then_with(|| a.ply.cmp(&b.ply))
            });
            if config.evidence_limit > 0 && acc.evidence.len() > config.evidence_limit {
                acc.evidence.truncate(config.evidence_limit);
            }

            PatternEntry {
                tag,
                direction,
                status,
                count: acc.count,
                games_affected,
                rate_per_100_scored_moves,
                total_expected_points_lost,
                trend,
                evidence: acc.evidence,
            }
        })
        .collect();

    patterns.sort_by(|a, b| {
        let wa = matches!(a.status, PatternStatus::Weakness);
        let wb = matches!(b.status, PatternStatus::Weakness);
        wb.cmp(&wa)
            .then_with(|| {
                b.total_expected_points_lost
                    .total_cmp(&a.total_expected_points_lost)
            })
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.tag.cmp(&b.tag))
            .then_with(|| a.direction.cmp(&b.direction))
    });

    let weakest_pattern = patterns
        .iter()
        .find(|p| p.status == PatternStatus::Weakness)
        .map(|p| WeaknessCallout {
            tag: p.tag.clone(),
            direction: p.direction.clone(),
            count: p.count,
            games_affected: p.games_affected,
            analysed_games,
            rate_per_100_scored_moves: p.rate_per_100_scored_moves,
            total_expected_points_lost: p.total_expected_points_lost,
        });

    let mixed_runs_warning = mixed_runs_warning_from_pairs(&run_pairs);

    Ok(PatternsReport {
        analysed_games,
        owner_scored_moves,
        overall_status,
        trend_status,
        trend_games_per_side: half,
        patterns,
        weakest_pattern,
        mixed_runs_warning,
    })
}

/// Returns the top recurring weakness callout if any confirmed pattern meets the F2 threshold.
pub fn weakness_callout(
    conn: &Connection,
    filters: &StatsFilter,
) -> AppResult<Option<WeaknessCallout>> {
    let report = patterns_report(conn, filters, &PatternsConfig { evidence_limit: 1 })?;
    Ok(report.weakest_pattern)
}

fn rate_per_100(count: usize, scored_moves: usize) -> Option<f64> {
    if scored_moves == 0 {
        None
    } else {
        Some((count as f64 / scored_moves as f64) * 100.0)
    }
}
