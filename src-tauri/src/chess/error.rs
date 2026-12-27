// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed errors for chess validation, move parsing, and opening book loading.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::{AppError, ErrorCode};

/// Stable machine-readable rejection categories for strict FEN validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FenErrorCode {
    EmptyFen,
    BadFieldCount,
    BadRankCount,
    RankWidth,
    BadPiece,
    BadTurn,
    KingCount,
    KingsAdjacent,
    PawnOnBackRank,
    OpponentInCheck,
    ImpossibleCheck,
    InvalidCastlingRights,
    InvalidEpSquare,
    InvalidEpRank,
    InvalidEpPawn,
    InvalidEpOccupied,
    InvalidEpHalfmove,
    BadHalfmove,
    BadFullmove,
}

impl FenErrorCode {
    /// Returns the canonical `snake_case` code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyFen => "empty_fen",
            Self::BadFieldCount => "bad_field_count",
            Self::BadRankCount => "bad_rank_count",
            Self::RankWidth => "rank_width",
            Self::BadPiece => "bad_piece",
            Self::BadTurn => "bad_turn",
            Self::KingCount => "king_count",
            Self::KingsAdjacent => "kings_adjacent",
            Self::PawnOnBackRank => "pawn_on_back_rank",
            Self::OpponentInCheck => "opponent_in_check",
            Self::ImpossibleCheck => "impossible_check",
            Self::InvalidCastlingRights => "invalid_castling_rights",
            Self::InvalidEpSquare => "invalid_ep_square",
            Self::InvalidEpRank => "invalid_ep_rank",
            Self::InvalidEpPawn => "invalid_ep_pawn",
            Self::InvalidEpOccupied => "invalid_ep_occupied",
            Self::InvalidEpHalfmove => "invalid_ep_halfmove",
            Self::BadHalfmove => "bad_halfmove",
            Self::BadFullmove => "bad_fullmove",
        }
    }
}

impl fmt::Display for FenErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Strict FEN validation error with a stable code and human-readable explanation.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{code}: {message}")]
pub struct FenError {
    pub code: FenErrorCode,
    pub message: String,
}

impl FenError {
    #[must_use]
    pub fn new(code: FenErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl From<FenError> for AppError {
    fn from(err: FenError) -> Self {
        let user_msg = format!("Invalid FEN position: {}", err.message);
        let detail = err.to_string();
        AppError::with_default_recovery(ErrorCode::InvalidFen, user_msg, Some(detail))
    }
}

/// Errors produced by the authoritative chess core.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ChessError {
    #[error("{0}")]
    InvalidFen(#[from] FenError),

    #[error("invalid move syntax '{input}': {reason}")]
    InvalidMoveSyntax { input: String, reason: String },

    #[error("illegal move '{input}': {reason}")]
    IllegalMove { input: String, reason: String },

    #[error("ambiguous SAN move '{input}' matches multiple legal moves")]
    AmbiguousSan { input: String },

    #[error("failed to read opening book at '{path}': {reason}")]
    OpeningBookIo { path: String, reason: String },

    #[error("malformed opening book entry in {file}:{line}: {reason}")]
    OpeningBookFormat {
        file: String,
        line: usize,
        reason: String,
    },
}

impl From<ChessError> for AppError {
    fn from(err: ChessError) -> Self {
        match err {
            ChessError::InvalidFen(fen_err) => fen_err.into(),
            ChessError::IllegalMove { .. } => AppError::with_default_recovery(
                ErrorCode::PgnIllegalMove,
                err.to_string(),
                None::<String>,
            ),
            ChessError::InvalidMoveSyntax { .. } | ChessError::AmbiguousSan { .. } => {
                AppError::with_default_recovery(
                    ErrorCode::InvalidInput,
                    err.to_string(),
                    None::<String>,
                )
            }
            ChessError::OpeningBookIo { .. } => {
                AppError::with_default_recovery(ErrorCode::Io, err.to_string(), None::<String>)
            }
            ChessError::OpeningBookFormat { .. } => AppError::with_default_recovery(
                ErrorCode::InvalidInput,
                err.to_string(),
                None::<String>,
            ),
        }
    }
}
