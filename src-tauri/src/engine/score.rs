// SPDX-License-Identifier: GPL-3.0-or-later

//! Perspective-safe evaluation score newtypes (`docs/SPEC.md` Part 5.1).
//!
//! UCI `score` values are reported from the perspective of the **side to move**
//! in the searched position. CHESSLAB stores White-perspective scores only and
//! converts to mover perspective explicitly during classification. Distinct
//! newtypes ([`UciScore`], [`WhiteScore`], [`MoverScore`]) prevent accidentally
//! comparing or mixing values from different perspectives.

use serde::{Deserialize, Serialize};
use shakmaty::Color;
use ts_rs::TS;

/// Raw evaluation magnitude in centipawns or forced mate distance in moves.
///
/// Positive values favor whichever perspective owns the wrapper type; negative
/// values favor the opponent. `Mate(0)` represents a delivered checkmate on the
/// board (loss for the side to move).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ScoreValue {
    Cp(i32),
    Mate(i32),
}

impl ScoreValue {
    /// Negates the score using saturating arithmetic so `i32::MIN` never overflows.
    #[must_use]
    pub const fn negate(self) -> Self {
        match self {
            Self::Cp(cp) => Self::Cp(cp.saturating_neg()),
            Self::Mate(mate) => Self::Mate(mate.saturating_neg()),
        }
    }

    #[must_use]
    pub const fn as_cp(self) -> Option<i32> {
        match self {
            Self::Cp(cp) => Some(cp),
            Self::Mate(_) => None,
        }
    }

    #[must_use]
    pub const fn as_mate(self) -> Option<i32> {
        match self {
            Self::Cp(_) => None,
            Self::Mate(mate) => Some(mate),
        }
    }
}

/// Evaluation reported directly by a UCI engine (side-to-move perspective).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UciScore(ScoreValue);

impl UciScore {
    #[must_use]
    pub const fn new(value: ScoreValue) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn cp(cp: i32) -> Self {
        Self(ScoreValue::Cp(cp))
    }

    #[must_use]
    pub const fn mate(moves: i32) -> Self {
        Self(ScoreValue::Mate(moves))
    }

    #[must_use]
    pub const fn value(self) -> ScoreValue {
        self.0
    }

    /// Converts from UCI side-to-move perspective into White perspective.
    #[must_use]
    pub const fn into_white(self, side_to_move: Color) -> WhiteScore {
        match side_to_move {
            Color::White => WhiteScore(self.0),
            Color::Black => WhiteScore(self.0.negate()),
        }
    }

    /// Converts from UCI side-to-move perspective into the given `mover`'s perspective.
    #[must_use]
    pub const fn into_mover(self, side_to_move: Color, mover: Color) -> MoverScore {
        self.into_white(side_to_move).into_mover(mover)
    }
}

/// Evaluation normalized to White's perspective (positive favors White).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(transparent)]
#[ts(as = "ScoreValue")]
pub struct WhiteScore(ScoreValue);

impl WhiteScore {
    #[must_use]
    pub const fn new(value: ScoreValue) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn cp(cp: i32) -> Self {
        Self(ScoreValue::Cp(cp))
    }

    #[must_use]
    pub const fn mate(moves: i32) -> Self {
        Self(ScoreValue::Mate(moves))
    }

    #[must_use]
    pub const fn from_uci(uci: UciScore, side_to_move: Color) -> Self {
        uci.into_white(side_to_move)
    }

    #[must_use]
    pub const fn value(self) -> ScoreValue {
        self.0
    }

    #[must_use]
    pub const fn as_cp(self) -> Option<i32> {
        self.0.as_cp()
    }

    #[must_use]
    pub const fn as_mate(self) -> Option<i32> {
        self.0.as_mate()
    }

    /// Converts from White's perspective into `mover`'s perspective.
    #[must_use]
    pub const fn into_mover(self, mover: Color) -> MoverScore {
        match mover {
            Color::White => MoverScore(self.0),
            Color::Black => MoverScore(self.0.negate()),
        }
    }
}

/// Evaluation normalized to the moving player's perspective (positive favors `mover`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MoverScore(ScoreValue);

impl MoverScore {
    #[must_use]
    pub const fn new(value: ScoreValue) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn cp(cp: i32) -> Self {
        Self(ScoreValue::Cp(cp))
    }

    #[must_use]
    pub const fn mate(moves: i32) -> Self {
        Self(ScoreValue::Mate(moves))
    }

    #[must_use]
    pub const fn from_white(white: WhiteScore, mover: Color) -> Self {
        white.into_mover(mover)
    }

    #[must_use]
    pub const fn from_uci(uci: UciScore, side_to_move: Color, mover: Color) -> Self {
        uci.into_mover(side_to_move, mover)
    }

    #[must_use]
    pub const fn value(self) -> ScoreValue {
        self.0
    }

    #[must_use]
    pub const fn as_cp(self) -> Option<i32> {
        self.0.as_cp()
    }

    #[must_use]
    pub const fn as_mate(self) -> Option<i32> {
        self.0.as_mate()
    }

    /// Converts back to White's perspective given the color owning this score.
    #[must_use]
    pub const fn into_white(self, mover: Color) -> WhiteScore {
        match mover {
            Color::White => WhiteScore(self.0),
            Color::Black => WhiteScore(self.0.negate()),
        }
    }
}

/// Per-mille win/draw/loss probabilities reported by `UCI_ShowWDL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub struct Wdl {
    pub win: u32,
    pub draw: u32,
    pub loss: u32,
}

impl Wdl {
    /// Normalizes UCI side-to-move WDL values into White's perspective.
    #[must_use]
    pub const fn into_white(self, side_to_move: Color) -> Self {
        match side_to_move {
            Color::White => self,
            Color::Black => Self {
                win: self.loss,
                draw: self.draw,
                loss: self.win,
            },
        }
    }
}
