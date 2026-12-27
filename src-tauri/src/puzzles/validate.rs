// SPDX-License-Identifier: GPL-3.0-or-later

//! Puzzle candidate extraction, Part 10 MultiPV validation, multi-ply extension,
//! deterministic JSON serialization (`ADR-013`), and difficulty scoring.

use std::collections::HashMap;
use std::str::FromStr;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Position};

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult, ErrorCode};

/// Minimum expected-score loss qualifying an owner move as a puzzle candidate (Part 10).
pub const CANDIDATE_MIN_LOSS: f64 = 0.10;

/// Maximum expected-score gap below PV1 for an alternative move to also be accepted (Part 10).
pub const ACCEPTED_MOVE_TOLERANCE: f64 = 0.02;

/// Minimum required expected-score gap between PV1 and the best non-accepted move (Part 10).
/// Any non-accepted move within `0.10` of best rejects the puzzle.
pub const REJECT_NON_ACCEPTED_GAP: f64 = 0.10;

/// Maximum number of accepted moves allowed per solver turn (Part 10).
pub const MAX_ACCEPTED_MOVES: usize = 2;

/// Maximum number of solver moves allowed in an extended puzzle solution (Part 10).
pub const MAX_SOLVER_MOVES: usize = 6;

/// Default cap on 4× puzzle verification node budget for `Maximum` runs (`docs/DECISIONS.md` ADR-013).
pub const DEFAULT_MAX_VERIFICATION_NODES: u64 = 16_000_000;

/// Floating-point guard for inclusive boundary comparisons such as `0.80 - 0.78 <= 0.02`.
const SCORE_EPS: f64 = 1e-9;

/// Single MultiPV line returned by the engine verification search (4× nodes, MultiPV 3).
///
/// `cp` and `mate` MUST be in the **side-to-move (mover)** perspective of the searched position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchLine {
    /// Principal variation moves in UCI notation, starting at the searched position.
    pub pv_uci: Vec<String>,
    /// Centipawn score from the side to move's perspective.
    pub cp: Option<i32>,
    /// Mate distance from the side to move's perspective (`> 0` mating, `< 0` getting mated).
    pub mate: Option<i32>,
}

impl SearchLine {
    /// Returns the first UCI move of this PV, if non-empty.
    #[must_use]
    pub fn first_move(&self) -> Option<&str> {
        self.pv_uci
            .first()
            .map(String::as_str)
            .filter(|m| !m.trim().is_empty())
    }

    /// Computes Part 5.2 expected score `E` in `[0.0, 1.0]` from the mover's perspective.
    #[must_use]
    pub fn expected_score(&self) -> Option<f64> {
        if let Some(mate) = self.mate {
            Some(expected_score_mate(mate))
        } else {
            self.cp.map(expected_score_cp)
        }
    }
}

/// Reason a candidate position or continuation failed Part 10 validation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValidationRejectReason {
    InvalidFen { message: String },
    ForcedSingleMove,
    NoValidLines,
    IllegalMove { uci: String },
    TooManyAcceptedMoves { count: usize },
    AlternativeTooClose { alternative_uci: String, gap: f64 },
}

/// Outcome of validating one solver position's MultiPV lines under Part 10.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcceptedPosition {
    pub best_uci: String,
    pub accepted_uci: Vec<String>,
    pub best_expected_score: f64,
}

/// Result of running [`validate_search_lines`] on a single position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ValidationDecision {
    Accepted(AcceptedPosition),
    Rejected { reason: ValidationRejectReason },
}

/// A validated multi-ply puzzle ready for difficulty scoring and persistence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidatedPuzzle {
    pub fen: String,
    pub side: String,
    /// Alternating UCI moves `[solver, opponent, solver, ...]`, always ending on a solver move.
    pub solution_moves_uci: Vec<String>,
    /// Accepted UCI moves for each solver move in order (`len == solver_move_count`).
    pub accepted_by_solver_ply: Vec<Vec<String>>,
    /// Accepted UCI moves for the initial key move (`accepted_by_solver_ply[0]`).
    pub root_accepted_uci: Vec<String>,
    pub solver_move_count: usize,
    /// `true` if the first solver move is neither a capture (incl. en passant) nor a check.
    pub is_quiet_key_move: bool,
}

/// Deterministic compact JSON payload stored in `puzzles.solution_json` (`ADR-013`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolutionJson {
    pub moves_uci: Vec<String>,
}

/// Deterministic compact JSON payload stored in `puzzles.accepted_json` (`ADR-013`).
/// Field order is strictly alphabetical (`by_ply`, `root_uci`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptedJson {
    pub by_ply: Vec<Vec<String>>,
    pub root_uci: Vec<String>,
}

/// A raw candidate extracted from an analysed game before 4× MultiPV verification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateMove {
    pub game_id: i64,
    pub run_id: i64,
    pub ply: i64,
    pub fen_before: String,
    pub side: String,
    pub played_uci: String,
    pub loss: Option<f64>,
    pub classification: Option<String>,
    pub is_missed_win: bool,
}

/// Inputs for computing initial puzzle difficulty (`1..=5`, Part 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DifficultyInputs {
    /// Number of solver moves in the solution (`1..=6`).
    pub solution_len: usize,
    /// `true` when the key move (first solver move) is neither a check nor a capture.
    pub is_quiet_key_move: bool,
    /// Node budget at which the key move first appeared during search.
    pub first_appeared_nodes: u64,
}

/// Lichess published expected score curve from mover centipawns (SPEC Part 5.2).
#[must_use]
pub fn expected_score_cp(cp_mover: i32) -> f64 {
    let clamped = f64::from(cp_mover.clamp(-1000, 1000));
    1.0 / (1.0 + (-0.003_682_08 * clamped).exp())
}

/// Expected score for forced mate from mover perspective (SPEC Part 5.2).
#[must_use]
pub const fn expected_score_mate(mate_mover: i32) -> f64 {
    if mate_mover > 0 {
        1.0
    } else if mate_mover < 0 {
        0.0
    } else {
        0.5
    }
}

/// Computes the 4× puzzle verification node budget capped at [`DEFAULT_MAX_VERIFICATION_NODES`]
/// (`16_000_000` nodes for `Maximum` runs per `docs/DECISIONS.md` ADR-013).
#[must_use]
pub const fn verification_node_budget(profile_nodes: u64) -> u64 {
    verification_node_budget_with_cap(profile_nodes, DEFAULT_MAX_VERIFICATION_NODES)
}

/// Computes the 4× puzzle verification node budget with an explicit user-configurable cap.
#[must_use]
pub const fn verification_node_budget_with_cap(profile_nodes: u64, max_nodes: u64) -> u64 {
    let quadrupled = profile_nodes.saturating_mul(4);
    if quadrupled < max_nodes {
        quadrupled
    } else {
        max_nodes
    }
}

/// Part 10 candidate extraction rule: owner moves with `loss >= 0.10` or `missed_win`.
#[must_use]
pub fn is_puzzle_candidate(
    is_owner_move: bool,
    loss: Option<f64>,
    classification: Option<&str>,
    missed_win: bool,
) -> bool {
    if !is_owner_move {
        return false;
    }
    let class_is_missed_win = classification.is_some_and(|c| c.eq_ignore_ascii_case("missed_win"));
    if missed_win || class_is_missed_win {
        return true;
    }
    loss.is_some_and(|l| l.is_finite() && l + SCORE_EPS >= CANDIDATE_MIN_LOSS)
}

/// Extracts all unverified puzzle candidate moves for `game_id` from its current complete run.
pub fn extract_candidates_from_db(
    conn: &Connection,
    game_id: i64,
) -> AppResult<Vec<CandidateMove>> {
    let mut stmt = conn
        .prepare(
            "SELECT g.id, g.current_run_id, g.user_color, m.ply, m.fen_before, m.uci, \
                    ma.loss, ma.classification \
             FROM games g \
             JOIN analysis_runs r ON r.id = g.current_run_id AND r.game_id = g.id \
             JOIN moves m ON m.game_id = g.id \
             JOIN move_analysis ma ON ma.run_id = r.id AND ma.ply = m.ply \
             WHERE g.id = ?1 \
               AND g.deleted_at IS NULL \
               AND g.user_color IS NOT NULL \
               AND r.status = 'complete' \
             ORDER BY m.ply ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare extract puzzle candidates"))?;

    struct CandidateRow {
        game_id: i64,
        run_id: i64,
        user_color: String,
        ply: i64,
        fen_before: String,
        played_uci: String,
        loss: Option<f64>,
        classification: Option<String>,
    }

    let rows: Vec<CandidateRow> = stmt
        .query_map(params![game_id], |r| {
            Ok(CandidateRow {
                game_id: r.get(0)?,
                run_id: r.get(1)?,
                user_color: r.get(2)?,
                ply: r.get(3)?,
                fen_before: r.get(4)?,
                played_uci: r.get(5)?,
                loss: r.get(6)?,
                classification: r.get(7)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query extract puzzle candidates"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read puzzle candidate row"))?;

    let mut out = Vec::new();
    for row in rows {
        let mover = side_from_fen(&row.fen_before);
        let is_owner = mover == Some(row.user_color.as_str());
        let is_missed_win = row
            .classification
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("missed_win"));

        if is_puzzle_candidate(
            is_owner,
            row.loss,
            row.classification.as_deref(),
            is_missed_win,
        ) {
            out.push(CandidateMove {
                game_id: row.game_id,
                run_id: row.run_id,
                ply: row.ply,
                fen_before: row.fen_before,
                side: row.user_color,
                played_uci: row.played_uci,
                loss: row.loss,
                classification: row.classification,
                is_missed_win,
            });
        }
    }
    Ok(out)
}

/// Validates a single position's MultiPV search lines using exact Part 10 thresholds.
///
/// - Deduplicates by first UCI move (keeping the highest-scoring entry).
/// - Accepts every move within `0.02` expected score of the best move.
/// - Rejects if more than 2 moves qualify.
/// - Rejects if the best non-accepted move is within `0.10` expected score of best.
#[must_use]
pub fn validate_search_lines(lines: &[SearchLine]) -> ValidationDecision {
    let scored = sort_and_dedup_lines(lines);
    if scored.is_empty() {
        return ValidationDecision::Rejected {
            reason: ValidationRejectReason::NoValidLines,
        };
    }

    let best = &scored[0];
    let best_score = best.score;

    let mut accepted = Vec::new();
    let mut first_non_accepted: Option<&ScoredLine> = None;

    for entry in &scored {
        let gap = best_score - entry.score;
        if gap <= ACCEPTED_MOVE_TOLERANCE + SCORE_EPS {
            accepted.push(entry);
        } else {
            first_non_accepted = Some(entry);
            break;
        }
    }

    if accepted.len() > MAX_ACCEPTED_MOVES {
        return ValidationDecision::Rejected {
            reason: ValidationRejectReason::TooManyAcceptedMoves {
                count: accepted.len(),
            },
        };
    }

    if let Some(alt) = first_non_accepted {
        let gap = best_score - alt.score;
        if gap <= REJECT_NON_ACCEPTED_GAP + SCORE_EPS {
            return ValidationDecision::Rejected {
                reason: ValidationRejectReason::AlternativeTooClose {
                    alternative_uci: alt.first_uci.clone(),
                    gap,
                },
            };
        }
    }

    let mut accepted_uci: Vec<String> = accepted.into_iter().map(|l| l.first_uci.clone()).collect();
    // Keep PV1 first, and sort any tied/secondary accepted moves deterministically.
    if accepted_uci.len() > 1 {
        let rest = &mut accepted_uci[1..];
        rest.sort();
    }

    ValidationDecision::Accepted(AcceptedPosition {
        best_uci: best.first_uci.clone(),
        accepted_uci,
        best_expected_score: best_score,
    })
}

/// Validates a starting position and iteratively extends opponent best replies
/// and solver moves up to [`MAX_SOLVER_MOVES`] (6) while Part 10 uniqueness holds.
///
/// The closure `query_lines(fen)` is called with canonical FEN strings and must
/// return MultiPV lines with scores in that position's **side-to-move** perspective.
pub fn extend_puzzle_line<F>(
    start_fen: &str,
    mut query_lines: F,
) -> Result<ValidatedPuzzle, ValidationRejectReason>
where
    F: FnMut(&str) -> Vec<SearchLine>,
{
    let start_pos = parse_fen_for_puzzle(start_fen)?;
    if start_pos.legal_moves().len() < 2 {
        return Err(ValidationRejectReason::ForcedSingleMove);
    }

    let canonical_start_fen = Fen::from_position(&start_pos, EnPassantMode::Legal).to_string();
    let solver_color = start_pos.turn();
    let side = match solver_color {
        Color::White => "white",
        Color::Black => "black",
    }
    .to_string();

    let root_lines = query_lines(&canonical_start_fen);
    let root_acc = match validate_search_lines(&root_lines) {
        ValidationDecision::Accepted(acc) => acc,
        ValidationDecision::Rejected { reason } => return Err(reason),
    };

    let root_move = parse_legal_uci(&start_pos, &root_acc.best_uci)?;
    let mut pos = start_pos;
    pos.play_unchecked(root_move);
    let is_quiet_key_move = !root_move.is_capture() && !pos.is_check();

    let mut solution_moves_uci = vec![UciMove::from_standard(root_move).to_string()];
    let mut accepted_by_solver_ply = vec![root_acc.accepted_uci.clone()];
    let mut solver_move_count = 1usize;

    while solver_move_count < MAX_SOLVER_MOVES {
        if pos.is_game_over() {
            break;
        }

        let opp_fen = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
        let opp_lines = sort_and_dedup_lines(&query_lines(&opp_fen));
        let Some(opp_best) = opp_lines.first() else {
            break;
        };
        let Ok(opp_move) = parse_legal_uci(&pos, &opp_best.first_uci) else {
            break;
        };

        let mut after_opp = pos.clone();
        after_opp.play_unchecked(opp_move);
        if after_opp.is_game_over() || after_opp.legal_moves().len() < 2 {
            break;
        }

        let next_solver_fen = Fen::from_position(&after_opp, EnPassantMode::Legal).to_string();
        let next_lines = query_lines(&next_solver_fen);
        let ValidationDecision::Accepted(next_acc) = validate_search_lines(&next_lines) else {
            // Stop before appending the opponent reply so the solution always ends on a solver move.
            break;
        };
        let Ok(next_solver_move) = parse_legal_uci(&after_opp, &next_acc.best_uci) else {
            break;
        };

        solution_moves_uci.push(UciMove::from_standard(opp_move).to_string());
        solution_moves_uci.push(UciMove::from_standard(next_solver_move).to_string());
        accepted_by_solver_ply.push(next_acc.accepted_uci);
        solver_move_count += 1;

        after_opp.play_unchecked(next_solver_move);
        pos = after_opp;
    }

    Ok(ValidatedPuzzle {
        fen: canonical_start_fen,
        side,
        solution_moves_uci,
        accepted_by_solver_ply,
        root_accepted_uci: root_acc.accepted_uci,
        solver_move_count,
        is_quiet_key_move,
    })
}

/// Serializes `solution_moves_uci` into deterministic compact JSON (`ADR-013`).
pub fn serialize_solution_json(solution_moves_uci: &[String]) -> AppResult<String> {
    let payload = SolutionJson {
        moves_uci: solution_moves_uci.to_vec(),
    };
    serde_json::to_string(&payload).map_err(|err| {
        AppError::internal(
            "Failed to serialize puzzle solution.",
            Some(err.to_string()),
        )
    })
}

/// Serializes accepted moves into deterministic compact JSON with alphabetical keys (`ADR-013`).
pub fn serialize_accepted_json(
    root_accepted_uci: &[String],
    accepted_by_solver_ply: &[Vec<String>],
) -> AppResult<String> {
    let payload = AcceptedJson {
        by_ply: accepted_by_solver_ply.to_vec(),
        root_uci: root_accepted_uci.to_vec(),
    };
    serde_json::to_string(&payload).map_err(|err| {
        AppError::internal(
            "Failed to serialize accepted puzzle moves.",
            Some(err.to_string()),
        )
    })
}

/// Computes base puzzle difficulty `1..=5` from Part 10 factors:
/// - solution length (number of solver moves),
/// - whether the key move is quiet (not capture, not check),
/// - node budget at which the key move first appeared.
#[must_use]
pub fn compute_difficulty(inputs: DifficultyInputs) -> u8 {
    let len_bonus: f64 = match inputs.solution_len {
        0 | 1 => 0.0,
        2 => 0.5,
        3 => 1.0,
        4 => 1.5,
        _ => 2.0,
    };
    let quiet_bonus: f64 = if inputs.is_quiet_key_move { 1.0 } else { 0.0 };
    let budget_bonus: f64 = if inputs.first_appeared_nodes <= 300_000 {
        0.0
    } else if inputs.first_appeared_nodes <= 2_000_000 {
        0.5
    } else if inputs.first_appeared_nodes <= 8_000_000 {
        1.0
    } else {
        1.5
    };

    let raw = 1.0 + len_bonus + quiet_bonus + budget_bonus;
    raw.round().clamp(1.0, 5.0) as u8
}

/// Adjusts a puzzle's difficulty (`1..=5`) based on the owner's success rate.
///
/// Requires at least 3 recorded first-try attempts before adjusting so one
/// lucky or unlucky try does not swing difficulty prematurely.
#[must_use]
pub fn adjust_difficulty_for_owner_rate(
    base_difficulty: u8,
    owner_success_rate: f64,
    attempts: usize,
) -> u8 {
    let clamped = base_difficulty.clamp(1, 5);
    if attempts < 3 || !owner_success_rate.is_finite() {
        return clamped;
    }
    if owner_success_rate >= 0.85 {
        clamped.saturating_sub(1).max(1)
    } else if owner_success_rate <= 0.35 {
        clamped.saturating_add(1).min(5)
    } else {
        clamped
    }
}

/// Checks whether a UCI move on `fen` is a quiet move (neither capture nor check).
pub fn is_quiet_move(fen: &str, move_uci: &str) -> AppResult<bool> {
    let pos = parse_fen_for_puzzle(fen).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::InvalidFen,
            "Invalid puzzle FEN.",
            Some(format!("{err:?}")),
        )
    })?;
    let mv = parse_legal_uci(&pos, move_uci).map_err(|_| {
        AppError::with_default_recovery(
            ErrorCode::PgnIllegalMove,
            "Move is illegal in the given puzzle position.",
            Some(format!("uci={move_uci}")),
        )
    })?;
    let mut after = pos;
    after.play_unchecked(mv);
    Ok(!mv.is_capture() && !after.is_check())
}

#[derive(Debug, Clone)]
struct ScoredLine {
    first_uci: String,
    score: f64,
    mate: Option<i32>,
    cp: Option<i32>,
}

fn sort_and_dedup_lines(lines: &[SearchLine]) -> Vec<ScoredLine> {
    let mut by_first: HashMap<String, ScoredLine> = HashMap::new();
    for line in lines {
        let Some(first) = line.first_move() else {
            continue;
        };
        let Some(score) = line.expected_score() else {
            continue;
        };
        let key = first.trim().to_ascii_lowercase();
        let candidate = ScoredLine {
            first_uci: key.clone(),
            score,
            mate: line.mate,
            cp: line.cp,
        };
        match by_first.get(&key) {
            Some(existing) if compare_scored_lines(&candidate, existing).is_ge() => {}
            _ => {
                by_first.insert(key, candidate);
            }
        }
    }

    let mut out: Vec<ScoredLine> = by_first.into_values().collect();
    out.sort_by(compare_scored_lines);
    out
}

fn compare_scored_lines(a: &ScoredLine, b: &ScoredLine) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    match b.score.total_cmp(&a.score) {
        Ordering::Equal => {}
        ord => return ord,
    }
    match (a.mate, b.mate) {
        (Some(ma), Some(mb)) if ma != mb => {
            let ord = if ma > 0 && mb > 0 {
                // Faster forced mate wins (M1 before M3).
                ma.cmp(&mb)
            } else if ma < 0 && mb < 0 {
                // Slower getting mated is less bad (-5 before -2).
                ma.cmp(&mb)
            } else {
                mb.cmp(&ma)
            };
            if ord != Ordering::Equal {
                return ord;
            }
        }
        (Some(ma), None) => {
            return if ma > 0 {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        (None, Some(mb)) => {
            return if mb < 0 {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        _ => {}
    }
    match b.cp.cmp(&a.cp) {
        Ordering::Equal => a.first_uci.cmp(&b.first_uci),
        ord => ord,
    }
}

fn parse_fen_for_puzzle(fen: &str) -> Result<Chess, ValidationRejectReason> {
    let parsed: Fen = fen
        .trim()
        .parse()
        .map_err(|err| ValidationRejectReason::InvalidFen {
            message: format!("{err}"),
        })?;
    parsed
        .into_position::<Chess>(CastlingMode::Standard)
        .map_err(|err| ValidationRejectReason::InvalidFen {
            message: format!("{err}"),
        })
}

fn parse_legal_uci(pos: &Chess, uci_str: &str) -> Result<shakmaty::Move, ValidationRejectReason> {
    let uci =
        UciMove::from_str(uci_str.trim()).map_err(|_| ValidationRejectReason::IllegalMove {
            uci: uci_str.to_string(),
        })?;
    uci.to_move(pos)
        .map_err(|_| ValidationRejectReason::IllegalMove {
            uci: uci_str.to_string(),
        })
}

fn side_from_fen(fen: &str) -> Option<&str> {
    match fen.split_whitespace().nth(1) {
        Some("w") => Some("white"),
        Some("b") => Some("black"),
        _ => None,
    }
}
