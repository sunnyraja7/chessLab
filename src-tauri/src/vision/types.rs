// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared data types and quality-gate constants for screenshot recognition.

use serde::{Deserialize, Serialize};
use shakmaty::{Color, Piece, Role};
use ts_rs::TS;

/// Canonical warped square board dimension in pixels (`8 * 64`).
pub const CANONICAL_BOARD_SIZE: u32 = 512;

/// Canonical single-square crop dimension in pixels.
pub const CANONICAL_SQUARE_SIZE: u32 = 64;

/// Default minimum confidence before a square is flagged `needs_review`.
pub const DEFAULT_CONFIDENCE_THRESHOLD: f64 = 0.72;

/// Minimum board detection rate required by `docs/SPEC.md` Part 8.4.
pub const QUALITY_TARGET_BOARD_DETECT_RATE: f64 = 0.95;

/// Minimum per-square accuracy required by `docs/SPEC.md` Part 8.4.
pub const QUALITY_TARGET_SQUARE_ACCURACY: f64 = 0.99;

/// Thirteen-class square occupancy label used by both template matching and ONNX CNN.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PieceClass {
    Empty,
    WhitePawn,
    WhiteKnight,
    WhiteBishop,
    WhiteRook,
    WhiteQueen,
    WhiteKing,
    BlackPawn,
    BlackKnight,
    BlackBishop,
    BlackRook,
    BlackQueen,
    BlackKing,
}

impl PieceClass {
    /// Ordered list of all 13 classes matching the model output indices `0..13`.
    pub const ALL: [Self; 13] = [
        Self::Empty,
        Self::WhitePawn,
        Self::WhiteKnight,
        Self::WhiteBishop,
        Self::WhiteRook,
        Self::WhiteQueen,
        Self::WhiteKing,
        Self::BlackPawn,
        Self::BlackKnight,
        Self::BlackBishop,
        Self::BlackRook,
        Self::BlackQueen,
        Self::BlackKing,
    ];

    /// Numeric class index in `0..13`.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Empty => 0,
            Self::WhitePawn => 1,
            Self::WhiteKnight => 2,
            Self::WhiteBishop => 3,
            Self::WhiteRook => 4,
            Self::WhiteQueen => 5,
            Self::WhiteKing => 6,
            Self::BlackPawn => 7,
            Self::BlackKnight => 8,
            Self::BlackBishop => 9,
            Self::BlackRook => 10,
            Self::BlackQueen => 11,
            Self::BlackKing => 12,
        }
    }

    /// Converts a class index in `0..13` back into a `PieceClass`.
    #[must_use]
    pub const fn from_index(idx: usize) -> Option<Self> {
        if idx < Self::ALL.len() {
            Some(Self::ALL[idx])
        } else {
            None
        }
    }

    /// Converts an optional `shakmaty::Piece` into its corresponding class.
    #[must_use]
    pub const fn from_piece(piece: Option<Piece>) -> Self {
        match piece {
            None => Self::Empty,
            Some(Piece {
                color: Color::White,
                role: Role::Pawn,
            }) => Self::WhitePawn,
            Some(Piece {
                color: Color::White,
                role: Role::Knight,
            }) => Self::WhiteKnight,
            Some(Piece {
                color: Color::White,
                role: Role::Bishop,
            }) => Self::WhiteBishop,
            Some(Piece {
                color: Color::White,
                role: Role::Rook,
            }) => Self::WhiteRook,
            Some(Piece {
                color: Color::White,
                role: Role::Queen,
            }) => Self::WhiteQueen,
            Some(Piece {
                color: Color::White,
                role: Role::King,
            }) => Self::WhiteKing,
            Some(Piece {
                color: Color::Black,
                role: Role::Pawn,
            }) => Self::BlackPawn,
            Some(Piece {
                color: Color::Black,
                role: Role::Knight,
            }) => Self::BlackKnight,
            Some(Piece {
                color: Color::Black,
                role: Role::Bishop,
            }) => Self::BlackBishop,
            Some(Piece {
                color: Color::Black,
                role: Role::Rook,
            }) => Self::BlackRook,
            Some(Piece {
                color: Color::Black,
                role: Role::Queen,
            }) => Self::BlackQueen,
            Some(Piece {
                color: Color::Black,
                role: Role::King,
            }) => Self::BlackKing,
        }
    }

    /// Converts a piece class into `Option<shakmaty::Piece>`.
    #[must_use]
    pub const fn to_piece(self) -> Option<Piece> {
        match self {
            Self::Empty => None,
            Self::WhitePawn => Some(Piece {
                color: Color::White,
                role: Role::Pawn,
            }),
            Self::WhiteKnight => Some(Piece {
                color: Color::White,
                role: Role::Knight,
            }),
            Self::WhiteBishop => Some(Piece {
                color: Color::White,
                role: Role::Bishop,
            }),
            Self::WhiteRook => Some(Piece {
                color: Color::White,
                role: Role::Rook,
            }),
            Self::WhiteQueen => Some(Piece {
                color: Color::White,
                role: Role::Queen,
            }),
            Self::WhiteKing => Some(Piece {
                color: Color::White,
                role: Role::King,
            }),
            Self::BlackPawn => Some(Piece {
                color: Color::Black,
                role: Role::Pawn,
            }),
            Self::BlackKnight => Some(Piece {
                color: Color::Black,
                role: Role::Knight,
            }),
            Self::BlackBishop => Some(Piece {
                color: Color::Black,
                role: Role::Bishop,
            }),
            Self::BlackRook => Some(Piece {
                color: Color::Black,
                role: Role::Rook,
            }),
            Self::BlackQueen => Some(Piece {
                color: Color::Black,
                role: Role::Queen,
            }),
            Self::BlackKing => Some(Piece {
                color: Color::Black,
                role: Role::King,
            }),
        }
    }

    /// Returns the FEN character for non-empty classes, or `None` for `Empty`.
    #[must_use]
    pub const fn fen_char(self) -> Option<char> {
        match self {
            Self::Empty => None,
            Self::WhitePawn => Some('P'),
            Self::WhiteKnight => Some('N'),
            Self::WhiteBishop => Some('B'),
            Self::WhiteRook => Some('R'),
            Self::WhiteQueen => Some('Q'),
            Self::WhiteKing => Some('K'),
            Self::BlackPawn => Some('p'),
            Self::BlackKnight => Some('n'),
            Self::BlackBishop => Some('b'),
            Self::BlackRook => Some('r'),
            Self::BlackQueen => Some('q'),
            Self::BlackKing => Some('k'),
        }
    }

    /// Short canonical code (`"empty"`, `"wP"`, ..., `"bK"`).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::WhitePawn => "wP",
            Self::WhiteKnight => "wN",
            Self::WhiteBishop => "wB",
            Self::WhiteRook => "wR",
            Self::WhiteQueen => "wQ",
            Self::WhiteKing => "wK",
            Self::BlackPawn => "bP",
            Self::BlackKnight => "bN",
            Self::BlackBishop => "bB",
            Self::BlackRook => "bR",
            Self::BlackQueen => "bQ",
            Self::BlackKing => "bK",
        }
    }

    /// Returns `true` when the class is `Empty`.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        matches!(self, Self::Empty)
    }

    /// Returns the piece color if occupied.
    #[must_use]
    pub const fn color(self) -> Option<Color> {
        match self.to_piece() {
            Some(piece) => Some(piece.color),
            None => None,
        }
    }
}

/// 2D point in image pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct BoardPoint {
    pub x: f64,
    pub y: f64,
}

impl BoardPoint {
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Four corners of a chess board ordered clockwise from the top-left of the rendered image.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct BoardQuad {
    pub top_left: BoardPoint,
    pub top_right: BoardPoint,
    pub bottom_right: BoardPoint,
    pub bottom_left: BoardPoint,
}

impl BoardQuad {
    /// Constructs a `BoardQuad` from an axis-aligned rectangle `(x, y, width, height)`.
    #[must_use]
    pub fn from_rect(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            top_left: BoardPoint::new(x, y),
            top_right: BoardPoint::new(x + width, y),
            bottom_right: BoardPoint::new(x + width, y + height),
            bottom_left: BoardPoint::new(x, y + height),
        }
    }

    /// Returns the corners in clockwise order `[TL, TR, BR, BL]`.
    #[must_use]
    pub const fn corners(self) -> [BoardPoint; 4] {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
    }
}

/// How the board quadrilateral was obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum DetectionMethod {
    AutoGrid,
    Manual,
}

/// Result of locating the 8×8 board in a screenshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct BoardDetection {
    pub quad: BoardQuad,
    pub confidence: f64,
    pub method: DetectionMethod,
    pub image_width: u32,
    pub image_height: u32,
    pub candidates_evaluated: usize,
}

/// Feature quality gate status per `docs/SPEC.md` Part 8.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum QualityStatus {
    TargetMet,
    Experimental,
}

impl QualityStatus {
    /// Evaluates measured rates against `SPEC.md` Part 8.4 targets (≥95% detect, ≥99% square).
    #[must_use]
    pub fn evaluate(board_detect_rate: f64, square_accuracy: f64) -> Self {
        if board_detect_rate >= QUALITY_TARGET_BOARD_DETECT_RATE
            && square_accuracy >= QUALITY_TARGET_SQUARE_ACCURACY
        {
            Self::TargetMet
        } else {
            Self::Experimental
        }
    }
}
