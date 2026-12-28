// SPDX-License-Identifier: GPL-3.0-or-later

//! Legal move handling, UCI/SAN parsing and formatting, terminal/draw detection,
//! repetition tracking, and `perft`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use shakmaty::{
    CastlingMode, Chess, Color, Move, Position, Square,
    san::{San, SanError, SanPlus},
    uci::UciMove,
};
use ts_rs::TS;

use super::error::{ChessError, FenError};
use super::fen::{format_fen, parse_fen_strict, position_key};

/// Serializable side-to-move / winner representation (avoids requiring `shakmaty/serde`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    White,
    Black,
}

impl Side {
    #[must_use]
    pub const fn to_color(self) -> Color {
        match self {
            Self::White => Color::White,
            Self::Black => Color::Black,
        }
    }
}

impl From<Color> for Side {
    fn from(color: Color) -> Self {
        match color {
            Color::White => Self::White,
            Color::Black => Self::Black,
        }
    }
}

/// Automatic draw reason recognized under FIDE Laws of Chess.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum DrawReason {
    Stalemate,
    InsufficientMaterial,
    FivefoldRepetition,
    SeventyFiveMoveRule,
}

/// Claimable draw condition (not automatically ending the game).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ClaimableDraw {
    ThreefoldRepetition,
    FiftyMoveRule,
}

/// Authoritative game status outcome, honoring FIDE Art. 9.6.2 checkmate precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GameOutcome {
    Checkmate { winner: Side },
    Draw { reason: DrawReason },
    Ongoing,
}

impl GameOutcome {
    /// Returns the PGN result token (`"1-0"`, `"0-1"`, `"1/2-1/2"`, or `"*"`).
    #[must_use]
    pub const fn result_str(self) -> &'static str {
        match self {
            Self::Checkmate {
                winner: Side::White,
            } => "1-0",
            Self::Checkmate {
                winner: Side::Black,
            } => "0-1",
            Self::Draw { .. } => "1/2-1/2",
            Self::Ongoing => "*",
        }
    }

    #[must_use]
    pub const fn is_game_over(self) -> bool {
        !matches!(self, Self::Ongoing)
    }
}

/// Full serializable snapshot of a position's rule state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PositionStatus {
    pub fen: String,
    pub position_key: String,
    pub side_to_move: Side,
    pub in_check: bool,
    pub checkers: Vec<String>,
    pub is_checkmate: bool,
    pub is_stalemate: bool,
    pub is_insufficient_material: bool,
    pub halfmoves: u32,
    pub fullmoves: u32,
    pub legal_move_count: usize,
    pub repetition_count: u32,
    pub is_threefold_claimable: bool,
    pub is_fivefold_draw: bool,
    pub is_fifty_move_claimable: bool,
    pub is_seventy_five_move_draw: bool,
    pub outcome: GameOutcome,
    pub claimable_draws: Vec<ClaimableDraw>,
}

/// Generates all legal moves in `pos`.
#[must_use]
pub fn legal_moves(pos: &Chess) -> Vec<Move> {
    pos.legal_moves().into_iter().collect()
}

/// Generates all legal moves in canonical standard UCI notation.
#[must_use]
pub fn legal_moves_uci(pos: &Chess) -> Vec<String> {
    pos.legal_moves().into_iter().map(format_uci).collect()
}

/// Generates all legal moves in SAN (including `+`/`#` suffixes).
#[must_use]
pub fn legal_moves_san(pos: &Chess) -> Vec<String> {
    pos.legal_moves()
        .into_iter()
        .map(|m| SanPlus::from_move(pos.clone(), m).to_string())
        .collect()
}

/// Formats a move in canonical standard-chess UCI notation (e.g., `e1g1`, `c7c8n`).
#[must_use]
pub fn format_uci(m: Move) -> String {
    UciMove::from_standard(m).to_string()
}

/// Parses and validates a standard-chess UCI move against `pos`.
///
/// Rejects null moves (`0000`), variant drops (`Q@f7`), uppercase notation, and
/// Chess960-style castling (`e1h1`) when standard notation (`e1g1`) is required.
pub fn parse_uci_move(pos: &Chess, uci: &str) -> Result<Move, ChessError> {
    let trimmed = uci.trim();
    if trimmed.is_empty() {
        return Err(ChessError::InvalidMoveSyntax {
            input: uci.to_string(),
            reason: "empty UCI move".to_string(),
        });
    }
    if !trimmed.is_ascii() || trimmed != trimmed.to_ascii_lowercase() {
        return Err(ChessError::InvalidMoveSyntax {
            input: uci.to_string(),
            reason: "UCI move must be lowercase ASCII".to_string(),
        });
    }

    let parsed =
        UciMove::from_ascii(trimmed.as_bytes()).map_err(|_| ChessError::InvalidMoveSyntax {
            input: uci.to_string(),
            reason: "expected 4-character coordinate move or 5-character promotion".to_string(),
        })?;

    if matches!(parsed, UciMove::Null | UciMove::Put { .. }) {
        return Err(ChessError::IllegalMove {
            input: uci.to_string(),
            reason: "null moves and piece drops are not legal in standard chess".to_string(),
        });
    }

    let candidate = parsed.to_move(pos).map_err(|_| ChessError::IllegalMove {
        input: uci.to_string(),
        reason: "move is not legal in the current position".to_string(),
    })?;

    // Guard against shakmaty accepting Chess960 king-to-rook castling (e.g. e1h1).
    let canonical = format_uci(candidate);
    if canonical != trimmed {
        return Err(ChessError::IllegalMove {
            input: uci.to_string(),
            reason: format!("expected standard UCI notation '{canonical}'"),
        });
    }

    Ok(candidate)
}

/// Parses and validates a SAN move (with optional `+` or `#` suffix) against `pos`.
pub fn parse_san_move(pos: &Chess, san: &str) -> Result<Move, ChessError> {
    let trimmed = san.trim();
    if trimmed.is_empty() {
        return Err(ChessError::InvalidMoveSyntax {
            input: san.to_string(),
            reason: "empty SAN move".to_string(),
        });
    }

    let parsed =
        SanPlus::from_ascii(trimmed.as_bytes()).map_err(|_| ChessError::InvalidMoveSyntax {
            input: san.to_string(),
            reason: "malformed SAN move".to_string(),
        })?;

    if matches!(parsed.san, San::Null | San::Put { .. }) {
        return Err(ChessError::IllegalMove {
            input: san.to_string(),
            reason: "null moves and piece drops are not legal in standard chess".to_string(),
        });
    }

    parsed.san.to_move(pos).map_err(|err| match err {
        SanError::AmbiguousSan => ChessError::AmbiguousSan {
            input: san.to_string(),
        },
        SanError::IllegalSan => ChessError::IllegalMove {
            input: san.to_string(),
            reason: "move is not legal in the current position".to_string(),
        },
    })
}

/// Formats a legal move as SAN including `+` or `#` suffix.
pub fn format_san(pos: &Chess, m: Move) -> Result<String, ChessError> {
    if !pos.is_legal(m) {
        return Err(ChessError::IllegalMove {
            input: m.to_uci(CastlingMode::Standard).to_string(),
            reason: "move is not legal in the current position".to_string(),
        });
    }
    Ok(SanPlus::from_move(pos.clone(), m).to_string())
}

/// Applies a legal `Move` and returns the resulting position without mutating `pos`.
pub fn apply_move(pos: &Chess, m: Move) -> Result<Chess, ChessError> {
    let input = format_uci(m);
    pos.clone().play(m).map_err(|_| ChessError::IllegalMove {
        input,
        reason: "move is not legal in the current position".to_string(),
    })
}

/// Parses and applies a UCI move string, returning the next position and validated `Move`.
pub fn apply_uci(pos: &Chess, uci: &str) -> Result<(Chess, Move), ChessError> {
    let m = parse_uci_move(pos, uci)?;
    let next = apply_move(pos, m)?;
    Ok((next, m))
}

/// Parses and applies a SAN move string, returning the next position and validated `Move`.
pub fn apply_san(pos: &Chess, san: &str) -> Result<(Chess, Move), ChessError> {
    let m = parse_san_move(pos, san)?;
    let next = apply_move(pos, m)?;
    Ok((next, m))
}

/// Returns true if the side to move is currently in check.
#[must_use]
pub fn is_check(pos: &Chess) -> bool {
    pos.is_check()
}

/// Returns all squares currently giving check to the side to move.
#[must_use]
pub fn checkers(pos: &Chess) -> Vec<Square> {
    pos.checkers().into_iter().collect()
}

/// Returns true if the side to move is checkmated.
#[must_use]
pub fn is_checkmate(pos: &Chess) -> bool {
    pos.is_checkmate()
}

/// Returns true if the side to move is stalemated.
#[must_use]
pub fn is_stalemate(pos: &Chess) -> bool {
    pos.is_stalemate()
}

/// Returns true if neither side has sufficient mating material (FIDE Art. 6.9 / `shakmaty`).
#[must_use]
pub fn is_insufficient_material(pos: &Chess) -> bool {
    pos.is_insufficient_material()
}

/// Returns true if the 50-move rule draw is claimable (halfmove clock >= 100 and not checkmate).
#[must_use]
pub fn is_fifty_move_claimable(pos: &Chess) -> bool {
    pos.halfmoves() >= 100 && !pos.is_checkmate()
}

/// Returns true if the automatic 75-move rule draw applies (FIDE Art. 9.6.2: checkmate overrides).
#[must_use]
pub fn is_seventy_five_move_draw(pos: &Chess) -> bool {
    pos.halfmoves() >= 150 && !pos.is_checkmate()
}

/// Computes the authoritative outcome for `pos` given its current repetition count.
///
/// Precedence follows FIDE Art. 9.6.2: checkmate takes precedence over both the
/// 75-move rule and fivefold repetition.
#[must_use]
pub fn game_outcome(pos: &Chess, repetition_count: u32) -> GameOutcome {
    if pos.is_checkmate() {
        GameOutcome::Checkmate {
            winner: Side::from(!pos.turn()),
        }
    } else if pos.is_stalemate() {
        GameOutcome::Draw {
            reason: DrawReason::Stalemate,
        }
    } else if pos.is_insufficient_material() {
        GameOutcome::Draw {
            reason: DrawReason::InsufficientMaterial,
        }
    } else if repetition_count >= 5 {
        GameOutcome::Draw {
            reason: DrawReason::FivefoldRepetition,
        }
    } else if pos.halfmoves() >= 150 {
        GameOutcome::Draw {
            reason: DrawReason::SeventyFiveMoveRule,
        }
    } else {
        GameOutcome::Ongoing
    }
}

/// Builds a serializable rule-status snapshot for `pos` and its repetition count.
#[must_use]
pub fn position_status(pos: &Chess, repetition_count: u32) -> PositionStatus {
    let is_mate = pos.is_checkmate();
    let is_stale = pos.is_stalemate();
    let is_insuff = pos.is_insufficient_material();
    let outcome = game_outcome(pos, repetition_count);
    let is_threefold = !is_mate && repetition_count >= 3;
    let is_fivefold = !is_mate && repetition_count >= 5;
    let is_fifty = is_fifty_move_claimable(pos);
    let is_seventy_five = is_seventy_five_move_draw(pos);

    let mut claimable_draws = Vec::new();
    if !outcome.is_game_over() {
        if is_threefold {
            claimable_draws.push(ClaimableDraw::ThreefoldRepetition);
        }
        if is_fifty {
            claimable_draws.push(ClaimableDraw::FiftyMoveRule);
        }
    }

    PositionStatus {
        fen: format_fen(pos),
        position_key: position_key(pos),
        side_to_move: Side::from(pos.turn()),
        in_check: pos.is_check(),
        checkers: checkers(pos).into_iter().map(|sq| sq.to_string()).collect(),
        is_checkmate: is_mate,
        is_stalemate: is_stale,
        is_insufficient_material: is_insuff,
        halfmoves: pos.halfmoves(),
        fullmoves: pos.fullmoves().get(),
        legal_move_count: pos.legal_moves().len(),
        repetition_count,
        is_threefold_claimable: is_threefold,
        is_fivefold_draw: is_fivefold,
        is_fifty_move_claimable: is_fifty,
        is_seventy_five_move_draw: is_seventy_five,
        outcome,
        claimable_draws,
    }
}

/// Counts legal move paths from `pos` to `depth` plies.
#[must_use]
pub fn perft(pos: &Chess, depth: u32) -> u64 {
    shakmaty::perft(pos, depth)
}

/// Tracks position repetitions keyed strictly by canonical 4-field `position_key`.
///
/// Clears history whenever `pos.halfmoves() == 0` (pawn move or capture), keeping
/// memory bounded to the current irreversible-move segment without losing any
/// reachable repetition.
#[derive(Debug, Clone)]
pub struct RepetitionTracker {
    counts: HashMap<String, u32>,
}

impl RepetitionTracker {
    /// Creates a tracker initialized with `initial` recorded once.
    #[must_use]
    pub fn new(initial: &Chess) -> Self {
        let mut counts = HashMap::new();
        counts.insert(position_key(initial), 1);
        Self { counts }
    }

    /// Records `pos` and returns its total occurrence count in the current segment.
    pub fn record(&mut self, pos: &Chess) -> u32 {
        if pos.halfmoves() == 0 {
            self.counts.clear();
        }
        let key = position_key(pos);
        let entry = self.counts.entry(key).or_insert(0);
        *entry = entry.saturating_add(1);
        *entry
    }

    /// Returns the occurrence count of `pos` in the current segment.
    #[must_use]
    pub fn count(&self, pos: &Chess) -> u32 {
        self.count_key(&position_key(pos))
    }

    /// Returns the occurrence count of a canonical `position_key`.
    #[must_use]
    pub fn count_key(&self, key: &str) -> u32 {
        self.counts.get(key).copied().unwrap_or(0)
    }

    /// Returns true if `pos` has occurred at least 3 times.
    #[must_use]
    pub fn is_threefold(&self, pos: &Chess) -> bool {
        self.count(pos) >= 3
    }

    /// Returns true if `pos` has occurred at least 5 times.
    #[must_use]
    pub fn is_fivefold(&self, pos: &Chess) -> bool {
        self.count(pos) >= 5
    }

    /// Resets history to contain only `pos` once.
    pub fn reset(&mut self, pos: &Chess) {
        self.counts.clear();
        self.counts.insert(position_key(pos), 1);
    }
}

/// Authoritative game state pairing a `shakmaty::Chess` position with repetition history.
#[derive(Debug, Clone)]
pub struct GameState {
    position: Chess,
    repetitions: RepetitionTracker,
    history: Vec<Move>,
}

impl Default for GameState {
    fn default() -> Self {
        Self::startpos()
    }
}

impl GameState {
    #[must_use]
    pub fn startpos() -> Self {
        Self::new(Chess::default())
    }

    pub fn from_fen(fen: &str) -> Result<Self, FenError> {
        let pos = parse_fen_strict(fen)?;
        Ok(Self::new(pos))
    }

    #[must_use]
    pub fn new(position: Chess) -> Self {
        let repetitions = RepetitionTracker::new(&position);
        Self {
            position,
            repetitions,
            history: Vec::new(),
        }
    }

    #[must_use]
    pub fn position(&self) -> &Chess {
        &self.position
    }

    #[must_use]
    pub fn repetition_count(&self) -> u32 {
        self.repetitions.count(&self.position)
    }

    #[must_use]
    pub fn ply_history(&self) -> &[Move] {
        &self.history
    }

    pub fn push_move(&mut self, m: Move) -> Result<(), ChessError> {
        let next = apply_move(&self.position, m)?;
        self.repetitions.record(&next);
        self.history.push(m);
        self.position = next;
        Ok(())
    }

    pub fn push_uci(&mut self, uci: &str) -> Result<Move, ChessError> {
        let m = parse_uci_move(&self.position, uci)?;
        self.push_move(m)?;
        Ok(m)
    }

    pub fn push_san(&mut self, san: &str) -> Result<Move, ChessError> {
        let m = parse_san_move(&self.position, san)?;
        self.push_move(m)?;
        Ok(m)
    }

    #[must_use]
    pub fn outcome(&self) -> GameOutcome {
        game_outcome(&self.position, self.repetition_count())
    }

    #[must_use]
    pub fn claimable_draws(&self) -> Vec<ClaimableDraw> {
        self.status().claimable_draws
    }

    #[must_use]
    pub fn status(&self) -> PositionStatus {
        position_status(&self.position, self.repetition_count())
    }

    #[must_use]
    pub fn position_key(&self) -> String {
        position_key(&self.position)
    }

    #[must_use]
    pub fn to_fen(&self) -> String {
        format_fen(&self.position)
    }
}
