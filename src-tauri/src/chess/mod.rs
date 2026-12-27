// SPDX-License-Identifier: GPL-3.0-or-later

//! Authoritative chess rules, strict FEN validation, canonical `position_key`,
//! distinct material scales, opening book lookup, and `perft`.

pub mod error;
pub mod fen;
pub mod material;
pub mod openings;
pub mod position;

pub use error::{ChessError, FenError, FenErrorCode};
pub use fen::{
    STARTING_FEN, format_fen, format_fen_ep, parse_fen_strict, position_key, position_key_from_fen,
    validate_fen,
};
pub use material::{
    MAX_PHASE_POINTS, MaterialPoints, PhasePoints, board_material_points, board_phase_points,
    material_balance, material_points, material_points_by_color, phase_points,
    piece_material_points, piece_phase_points,
};
pub use openings::{OPENING_TSV_FILES, OpeningBook, OpeningEntry, OpeningMatch};
pub use position::{
    ClaimableDraw, DrawReason, GameOutcome, GameState, PositionStatus, RepetitionTracker, Side,
    apply_move, apply_san, apply_uci, checkers, format_san, format_uci, game_outcome, is_check,
    is_checkmate, is_fifty_move_claimable, is_insufficient_material, is_seventy_five_move_draw,
    is_stalemate, legal_moves, legal_moves_san, legal_moves_uci, parse_san_move, parse_uci_move,
    perft, position_status,
};
