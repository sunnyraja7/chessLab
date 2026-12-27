// SPDX-License-Identifier: GPL-3.0-or-later

//! Strictly monotonic game-phase tracking and per-phase conversion/defence
//! metrics (`docs/SPEC.md` Part 7, `docs/METRICS.md`, and ADR-013).
//!
//! `PhasePoints` (`minor=1, rook=2, queen=4`, start `24`) is intentionally kept
//! separate from `MaterialPoints` (`P=1, N=3, B=3, R=5, Q=9`).

use serde::{Deserialize, Serialize};
use shakmaty::{Board, CastlingMode, Chess, Color, Position, Square, attacks, fen::Fen};

use crate::classify::{MoveClassification, game_accuracy};

/// Starting non-pawn phase points across both sides (4 minors + 2 rooks + 1 queen per side).
pub const PHASE_POINTS_START: u8 = 24;

/// Phase point weight for a knight or bishop.
pub const PHASE_POINT_MINOR: u8 = 1;

/// Phase point weight for a rook.
pub const PHASE_POINT_ROOK: u8 = 2;

/// Phase point weight for a queen.
pub const PHASE_POINT_QUEEN: u8 = 4;

/// Endgame begins at `phase_points <= 8`, or with no queens and `phase_points <= 12`.
pub const ENDGAME_POINTS_THRESHOLD: u8 = 8;
pub const ENDGAME_NO_QUEENS_POINTS_THRESHOLD: u8 = 12;

/// Middlegame triggers once out of book when `phase_points < 20` (or home minors / connected rooks).
pub const MIDDLEGAME_POINTS_THRESHOLD: u8 = 20;
pub const MIDDLEGAME_HOME_MINORS_MAX: u8 = 3;

/// Default conversion threshold: reached `E >= 0.85` for 2 consecutive own moves, then won.
pub const DEFAULT_CONVERSION_E: f64 = 0.85;
pub const DEFAULT_CONVERSION_CONSECUTIVE: usize = 2;

/// Default defence threshold: fell to `E <= 0.25`, then drew or won.
pub const DEFAULT_DEFENCE_E: f64 = 0.25;

/// Small floating-point tolerance for exact threshold comparisons (`0.85`, `0.25`).
const BOUNDARY_EPS: f64 = 1e-12;

/// Non-pawn phase material scale (`minor=1, rook=2, queen=4`, start `24`).
///
/// Distinct type from `MaterialPoints` (`P=1, N=3, B=3, R=5, Q=9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PhasePoints(pub u8);

impl PhasePoints {
    #[must_use]
    pub const fn value(self) -> u8 {
        self.0
    }
}

/// Game phases ordered monotonically so transitions can never move backwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamePhase {
    Opening,
    Middlegame,
    Endgame,
}

impl GamePhase {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Opening => "opening",
            Self::Middlegame => "middlegame",
            Self::Endgame => "endgame",
        }
    }
}

/// Result of a game from the **owner's** perspective for conversion/defence scoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerResult {
    Win,
    Draw,
    Loss,
    Unfinished,
}

impl OwnerResult {
    /// Parses a PGN result string given the owner's color.
    #[must_use]
    pub fn from_pgn(result: &str, owner: Color) -> Self {
        match (result, owner) {
            ("1-0", Color::White) | ("0-1", Color::Black) => Self::Win,
            ("1-0", Color::Black) | ("0-1", Color::White) => Self::Loss,
            ("1/2-1/2", _) => Self::Draw,
            _ => Self::Unfinished,
        }
    }
}

/// Computes non-pawn phase points across both sides (`minor=1, rook=2, queen=4`, start `24`).
#[must_use]
pub fn phase_points(board: &Board) -> PhasePoints {
    let minors = (board.knights().count() + board.bishops().count()) as u8;
    let rooks = board.rooks().count() as u8;
    let queens = board.queens().count() as u8;
    PhasePoints(
        minors
            .saturating_mul(PHASE_POINT_MINOR)
            .saturating_add(rooks.saturating_mul(PHASE_POINT_ROOK))
            .saturating_add(queens.saturating_mul(PHASE_POINT_QUEEN)),
    )
}

/// Counts minor pieces (knights and bishops) still occupying their home squares across both sides.
#[must_use]
pub fn minors_on_home_squares(board: &Board) -> u8 {
    let white_knights = [Square::B1, Square::G1];
    let white_bishops = [Square::C1, Square::F1];
    let black_knights = [Square::B8, Square::G8];
    let black_bishops = [Square::C8, Square::F8];

    let mut count = 0u8;
    for sq in white_knights {
        if matches!(
            board.piece_at(sq),
            Some(p) if p.color == Color::White && p.role == shakmaty::Role::Knight
        ) {
            count += 1;
        }
    }
    for sq in white_bishops {
        if matches!(
            board.piece_at(sq),
            Some(p) if p.color == Color::White && p.role == shakmaty::Role::Bishop
        ) {
            count += 1;
        }
    }
    for sq in black_knights {
        if matches!(
            board.piece_at(sq),
            Some(p) if p.color == Color::Black && p.role == shakmaty::Role::Knight
        ) {
            count += 1;
        }
    }
    for sq in black_bishops {
        if matches!(
            board.piece_at(sq),
            Some(p) if p.color == Color::Black && p.role == shakmaty::Role::Bishop
        ) {
            count += 1;
        }
    }
    count
}

/// Returns `true` if `color` has at least two rooks attacking each other along a rank or file
/// with no intervening pieces of either color.
#[must_use]
pub fn has_connected_rooks(board: &Board, color: Color) -> bool {
    let rooks: Vec<Square> = (board.rooks() & board.by_color(color))
        .into_iter()
        .collect();
    if rooks.len() < 2 {
        return false;
    }
    let occupied = board.occupied();
    for (idx, &sq_a) in rooks.iter().enumerate() {
        let reachable = attacks::rook_attacks(sq_a, occupied);
        for &sq_b in &rooks[idx + 1..] {
            if reachable.contains(sq_b) {
                return true;
            }
        }
    }
    false
}

/// Returns `true` if `board` qualifies as an endgame under Part 7.
#[must_use]
pub fn qualifies_for_endgame(board: &Board) -> bool {
    let pts = phase_points(board).value();
    let no_queens = board.queens().is_empty();
    pts <= ENDGAME_POINTS_THRESHOLD || (no_queens && pts <= ENDGAME_NO_QUEENS_POINTS_THRESHOLD)
}

/// Returns `true` if `board` qualifies as a middlegame under Part 7 (assuming not endgame).
#[must_use]
pub fn qualifies_for_middlegame(board: &Board, is_out_of_book: bool) -> bool {
    if !is_out_of_book {
        return false;
    }
    let pts = phase_points(board).value();
    pts < MIDDLEGAME_POINTS_THRESHOLD
        || minors_on_home_squares(board) <= MIDDLEGAME_HOME_MINORS_MAX
        || has_connected_rooks(board, Color::White)
        || has_connected_rooks(board, Color::Black)
}

/// Computes the raw qualifying phase for a single position without monotonicity clamping.
#[must_use]
pub fn detect_position_phase(board: &Board, is_out_of_book: bool) -> GamePhase {
    if qualifies_for_endgame(board) {
        GamePhase::Endgame
    } else if qualifies_for_middlegame(board, is_out_of_book) {
        GamePhase::Middlegame
    } else {
        GamePhase::Opening
    }
}

/// Advances the game phase monotonically (`Opening -> Middlegame -> Endgame`, never backwards).
#[must_use]
pub fn advance_phase(previous: GamePhase, board: &Board, is_out_of_book: bool) -> GamePhase {
    previous.max(detect_position_phase(board, is_out_of_book))
}

/// Assigns strictly monotonic phases across a game starting from `start_pos`.
///
/// For non-standard `SetUp` start FENs, `start_pos` initializes the starting phase
/// directly into the furthest-progressed qualifying phase (e.g. `Endgame` when
/// `phase_points <= 8`, or `Middlegame` when out of book and qualifying).
/// Once any move leaves book (`is_in_book == false`), `out_of_book` remains `true`
/// for the rest of the game.
#[must_use]
pub fn assign_game_phases(
    start_pos: &Chess,
    start_in_book: bool,
    positions_after_moves: &[(Chess, bool)],
) -> Vec<GamePhase> {
    let mut out_of_book = !start_in_book;
    let mut current = detect_position_phase(start_pos.board(), out_of_book);
    let mut result = Vec::with_capacity(positions_after_moves.len());

    for (pos, is_in_book) in positions_after_moves {
        if !*is_in_book {
            out_of_book = true;
        }
        current = advance_phase(current, pos.board(), out_of_book);
        result.push(current);
    }

    result
}

/// FEN-based wrapper around [`assign_game_phases`] for callers that store FEN strings.
pub fn assign_game_phases_from_fens(
    start_fen: &str,
    start_in_book: bool,
    fens_after_moves: &[(String, bool)],
) -> Result<Vec<GamePhase>, String> {
    let start_pos = parse_fen(start_fen)?;
    let mut parsed = Vec::with_capacity(fens_after_moves.len());
    for (idx, (fen, in_book)) in fens_after_moves.iter().enumerate() {
        let pos = parse_fen(fen).map_err(|err| format!("ply {}: {err}", idx + 1))?;
        parsed.push((pos, *in_book));
    }
    Ok(assign_game_phases(&start_pos, start_in_book, &parsed))
}

fn parse_fen(fen_str: &str) -> Result<Chess, String> {
    let fen = fen_str
        .parse::<Fen>()
        .map_err(|err| format!("invalid FEN '{fen_str}': {err}"))?;
    fen.into_position::<Chess>(CastlingMode::Standard)
        .map_err(|err| format!("illegal position for FEN '{fen_str}': {err}"))
}

/// Per-move owner sample fed into phase conversion, defence, and summary calculators.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseMoveSample {
    pub phase: GamePhase,
    /// Owner's expected score (e.g. post-move `E` in `[0.0, 1.0]`).
    pub expected_score: f64,
    /// `None` for excluded moves (`book`/`forced`).
    pub move_accuracy: Option<f64>,
    pub cpl: Option<i32>,
    pub classification: MoveClassification,
    /// Material points lost on this move in `MaterialPoints` scale (non-negative).
    pub material_lost: i32,
    /// Number of tablebase WDL result regressions on this move (if Syzygy active).
    pub tablebase_result_changes: usize,
}

/// Per-game conversion outcome for one phase (`docs/SPEC.md` Part 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversionOutcome {
    /// `true` if owner reached `E >= 0.85` for two consecutive own moves in this phase.
    pub reached_winning: bool,
    /// `true` if `reached_winning` and owner won the game.
    pub converted: bool,
}

/// Per-game defence outcome for one phase (`docs/SPEC.md` Part 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefenceOutcome {
    /// `true` if owner fell to `E <= 0.25` in this phase.
    pub fell_losing: bool,
    /// `true` if `fell_losing` and owner drew or won the game.
    pub held: bool,
}

/// Checks whether owner reached `E >= 0.85` for 2 consecutive own moves and won.
#[must_use]
pub fn evaluate_conversion(
    owner_expected_scores: &[f64],
    result: OwnerResult,
) -> ConversionOutcome {
    let mut streak = 0usize;
    let mut reached = false;
    for &e in owner_expected_scores {
        if e.is_finite() && e >= DEFAULT_CONVERSION_E - BOUNDARY_EPS {
            streak += 1;
            if streak >= DEFAULT_CONVERSION_CONSECUTIVE {
                reached = true;
                break;
            }
        } else {
            streak = 0;
        }
    }
    let converted = reached && result == OwnerResult::Win;
    ConversionOutcome {
        reached_winning: reached,
        converted,
    }
}

/// Checks whether owner fell to `E <= 0.25` and drew or won.
#[must_use]
pub fn evaluate_defence(owner_expected_scores: &[f64], result: OwnerResult) -> DefenceOutcome {
    let fell = owner_expected_scores
        .iter()
        .any(|&e| e.is_finite() && e <= DEFAULT_DEFENCE_E + BOUNDARY_EPS);
    let held = fell && matches!(result, OwnerResult::Draw | OwnerResult::Win);
    DefenceOutcome {
        fell_losing: fell,
        held,
    }
}

/// Per-phase performance summary for one game (omitting `Unfinished` games from conversion/defence).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhasePerformanceSummary {
    pub phase: GamePhase,
    pub scored_moves: usize,
    pub accuracy: Option<f64>,
    pub acpl: Option<f64>,
    pub inaccuracies: usize,
    pub mistakes: usize,
    pub blunders: usize,
    pub missed_wins: usize,
    pub material_lost: i32,
    pub tablebase_result_changes: usize,
    pub conversion: Option<ConversionOutcome>,
    pub defence: Option<DefenceOutcome>,
}

/// Summarizes owner performance within `phase` for a single game.
#[must_use]
pub fn summarize_game_phase(
    phase: GamePhase,
    owner_moves: &[PhaseMoveSample],
    result: OwnerResult,
) -> PhasePerformanceSummary {
    let mut accuracies = Vec::new();
    let mut expected_scores = Vec::new();
    let mut cpl_sum = 0i64;
    let mut cpl_count = 0usize;
    let mut inaccuracies = 0usize;
    let mut mistakes = 0usize;
    let mut blunders = 0usize;
    let mut missed_wins = 0usize;
    let mut material_lost = 0i32;
    let mut tablebase_result_changes = 0usize;

    for sample in owner_moves.iter().filter(|m| m.phase == phase) {
        expected_scores.push(sample.expected_score);
        if sample.classification.counts_in_accuracy() {
            if let Some(acc) = sample.move_accuracy {
                accuracies.push(acc);
            }
            if let Some(cpl) = sample.cpl {
                cpl_sum += i64::from(cpl);
                cpl_count += 1;
            }
        }
        match sample.classification {
            MoveClassification::Inaccuracy => inaccuracies += 1,
            MoveClassification::Mistake => mistakes += 1,
            MoveClassification::Blunder => blunders += 1,
            MoveClassification::MissedWin => missed_wins += 1,
            _ => {}
        }
        material_lost = material_lost.saturating_add(sample.material_lost.max(0));
        tablebase_result_changes =
            tablebase_result_changes.saturating_add(sample.tablebase_result_changes);
    }

    let acpl = if cpl_count == 0 {
        None
    } else {
        Some(cpl_sum as f64 / cpl_count as f64)
    };

    let (conversion, defence) = if result == OwnerResult::Unfinished {
        (None, None)
    } else {
        (
            Some(evaluate_conversion(&expected_scores, result)),
            Some(evaluate_defence(&expected_scores, result)),
        )
    };

    PhasePerformanceSummary {
        phase,
        scored_moves: accuracies.len(),
        accuracy: game_accuracy(&accuracies),
        acpl,
        inaccuracies,
        mistakes,
        blunders,
        missed_wins,
        material_lost,
        tablebase_result_changes,
        conversion,
        defence,
    }
}

/// Aggregated conversion rate across multiple decided games in a phase.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConversionRateSummary {
    pub opportunities: usize,
    pub converted: usize,
    pub rate_pct: Option<f64>,
}

/// Aggregates conversion outcomes (`None` rate when sample size is 0).
#[must_use]
pub fn aggregate_conversion(outcomes: &[ConversionOutcome]) -> ConversionRateSummary {
    let opportunities = outcomes.iter().filter(|o| o.reached_winning).count();
    let converted = outcomes
        .iter()
        .filter(|o| o.reached_winning && o.converted)
        .count();
    let rate_pct = if opportunities == 0 {
        None
    } else {
        Some(converted as f64 / opportunities as f64 * 100.0)
    };
    ConversionRateSummary {
        opportunities,
        converted,
        rate_pct,
    }
}

/// Aggregated defence rate across multiple decided games in a phase.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DefenceRateSummary {
    pub opportunities: usize,
    pub held: usize,
    pub rate_pct: Option<f64>,
}

/// Aggregates defence outcomes (`None` rate when sample size is 0).
#[must_use]
pub fn aggregate_defence(outcomes: &[DefenceOutcome]) -> DefenceRateSummary {
    let opportunities = outcomes.iter().filter(|o| o.fell_losing).count();
    let held = outcomes.iter().filter(|o| o.fell_losing && o.held).count();
    let rate_pct = if opportunities == 0 {
        None
    } else {
        Some(held as f64 / opportunities as f64 * 100.0)
    };
    DefenceRateSummary {
        opportunities,
        held,
        rate_pct,
    }
}
