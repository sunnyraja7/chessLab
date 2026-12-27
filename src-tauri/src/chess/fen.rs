// SPDX-License-Identifier: GPL-3.0-or-later

//! Strict 6-field `SetUp` FEN validation, formatting, and canonical `position_key`.

use std::num::NonZeroU32;

use shakmaty::{
    Bitboard, Board, CastlingMode, Chess, Color, EnPassantMode, File, FromSetup, Piece,
    PositionErrorKinds, Rank, Role, Setup, Square,
    fen::{Epd, Fen},
};

use super::error::{FenError, FenErrorCode};

/// Standard initial chess position FEN.
pub const STARTING_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Validates a 6-field standard-chess FEN string strictly without mutating state.
pub fn validate_fen(fen: &str) -> Result<(), FenError> {
    parse_fen_strict(fen).map(|_| ())
}

/// Strictly parses and validates a 6-field standard-chess FEN string.
///
/// Rejects relaxed FEN features accepted by `shakmaty::fen::Fen::from_ascii`
/// (missing fields, underscores, Shredder-FEN castling files, promoted markers,
/// variant pockets, `0` fullmove numbers, missing kings/rooks for castling rights,
/// and non-zero halfmove clocks when an en passant square is set).
pub fn parse_fen_strict(fen: &str) -> Result<Chess, FenError> {
    let trimmed = fen.trim();
    if trimmed.is_empty() {
        return Err(FenError::new(FenErrorCode::EmptyFen, "FEN string is empty"));
    }

    let fields: Vec<&str> = trimmed.split(' ').collect();
    if fields.len() != 6 {
        return Err(FenError::new(
            FenErrorCode::BadFieldCount,
            format!("expected 6 fields, got {}", fields.len()),
        ));
    }
    if let Some((idx, _field)) = fields
        .iter()
        .enumerate()
        .find(|(_, f)| f.is_empty() || f.chars().any(char::is_whitespace))
    {
        return Err(FenError::new(
            FenErrorCode::BadFieldCount,
            format!(
                "field {} is empty or contains unexpected whitespace",
                idx + 1
            ),
        ));
    }

    let board_field = fields[0];
    let turn_field = fields[1];
    let castling_field = fields[2];
    let ep_field = fields[3];
    let halfmove_field = fields[4];
    let fullmove_field = fields[5];

    let (board, back_rank_pawn) = parse_board_strict(board_field)?;

    let white_kings = board.by_piece(Color::White.king());
    let black_kings = board.by_piece(Color::Black.king());
    if white_kings.count() != 1 {
        return Err(FenError::new(
            FenErrorCode::KingCount,
            format!("expected 1 white king, got {}", white_kings.count()),
        ));
    }
    if black_kings.count() != 1 {
        return Err(FenError::new(
            FenErrorCode::KingCount,
            format!("expected 1 black king, got {}", black_kings.count()),
        ));
    }

    if let Some((ch, sq)) = back_rank_pawn {
        return Err(FenError::new(
            FenErrorCode::PawnOnBackRank,
            format!("pawn '{ch}' on {sq}"),
        ));
    }

    let (Some(white_king), Some(black_king)) = (white_kings.first(), black_kings.first()) else {
        return Err(FenError::new(
            FenErrorCode::KingCount,
            "missing king after count check",
        ));
    };

    let turn = match turn_field {
        "w" => Color::White,
        "b" => Color::Black,
        other => {
            return Err(FenError::new(
                FenErrorCode::BadTurn,
                format!("invalid side to move '{other}'"),
            ));
        }
    };

    let castling_rights = parse_castling_strict(castling_field, &board, white_king, black_king)?;

    if kings_are_adjacent(white_king, black_king) {
        return Err(FenError::new(
            FenErrorCode::KingsAdjacent,
            "kings cannot be adjacent",
        ));
    }

    let opp_king = match turn {
        Color::White => black_king,
        Color::Black => white_king,
    };
    if board.attacks_to(opp_king, turn, board.occupied()).any() {
        return Err(FenError::new(
            FenErrorCode::OpponentInCheck,
            format!("side not to move ({}) is in check", (!turn).char()),
        ));
    }

    let ep_square = parse_ep_strict(ep_field, turn, &board)?;

    let halfmoves = parse_halfmove_strict(halfmove_field)?;
    let fullmoves = parse_fullmove_strict(fullmove_field)?;

    if ep_square.is_some() && halfmoves != 0 {
        return Err(FenError::new(
            FenErrorCode::InvalidEpHalfmove,
            format!("halfmove clock must be 0 when EP is set, got {halfmoves}"),
        ));
    }

    let setup = Setup {
        board,
        promoted: Bitboard::EMPTY,
        pockets: None,
        turn,
        castling_rights,
        ep_square,
        remaining_checks: None,
        halfmoves,
        fullmoves,
    };

    Chess::from_setup(setup, CastlingMode::Standard).map_err(|err| {
        let kinds = err.kinds();
        if kinds.contains(PositionErrorKinds::OPPOSITE_CHECK) {
            FenError::new(
                FenErrorCode::OpponentInCheck,
                format!("side not to move ({}) is in check", (!turn).char()),
            )
        } else if kinds.contains(PositionErrorKinds::IMPOSSIBLE_CHECK) {
            FenError::new(
                FenErrorCode::ImpossibleCheck,
                "impossible check configuration for the given pieces and en passant state",
            )
        } else if kinds.contains(PositionErrorKinds::INVALID_CASTLING_RIGHTS) {
            FenError::new(
                FenErrorCode::InvalidCastlingRights,
                "castling rights are incompatible with the board state",
            )
        } else if kinds.contains(PositionErrorKinds::INVALID_EP_SQUARE) {
            FenError::new(
                FenErrorCode::InvalidEpSquare,
                "en passant square is incompatible with the board state",
            )
        } else if kinds.contains(PositionErrorKinds::PAWNS_ON_BACKRANK) {
            FenError::new(
                FenErrorCode::PawnOnBackRank,
                "pawns are not allowed on rank 1 or rank 8",
            )
        } else if kinds.contains(PositionErrorKinds::MISSING_KING)
            || kinds.contains(PositionErrorKinds::TOO_MANY_KINGS)
            || kinds.contains(PositionErrorKinds::EMPTY_BOARD)
        {
            FenError::new(
                FenErrorCode::KingCount,
                "expected exactly one king per side",
            )
        } else {
            FenError::new(FenErrorCode::ImpossibleCheck, err.to_string())
        }
    })
}

/// Formats a position as a full 6-field FEN using canonical legal en passant output.
#[must_use]
pub fn format_fen(pos: &Chess) -> String {
    format_fen_ep(pos, EnPassantMode::Legal)
}

/// Formats a position as a full 6-field FEN with the requested en passant mode.
#[must_use]
pub fn format_fen_ep(pos: &Chess, mode: EnPassantMode) -> String {
    Fen::from_position(pos, mode).to_string()
}

/// Returns the canonical 4-field position key (placement, side to move, castling, legal EP).
///
/// Move counters are omitted and the en passant square is included only when a
/// fully legal en passant capture exists (`EnPassantMode::Legal`), matching
/// ADR-013, FIDE repetition rules, transposition joining, and opening book lookup.
#[must_use]
pub fn position_key(pos: &Chess) -> String {
    Epd::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Validates `fen` strictly and returns its canonical 4-field `position_key`.
pub fn position_key_from_fen(fen: &str) -> Result<String, FenError> {
    let pos = parse_fen_strict(fen)?;
    Ok(position_key(&pos))
}

fn parse_board_strict(board_field: &str) -> Result<(Board, Option<(char, Square)>), FenError> {
    let ranks: Vec<&str> = board_field.split('/').collect();
    if ranks.len() != 8 {
        return Err(FenError::new(
            FenErrorCode::BadRankCount,
            format!("expected 8 ranks, got {}", ranks.len()),
        ));
    }

    let mut board = Board::empty();
    let mut first_back_rank_pawn: Option<(char, Square)> = None;

    for (rank_idx, rank_str) in ranks.iter().enumerate() {
        let fen_rank = 8 - rank_idx;
        let rank = Rank::try_from((7 - rank_idx) as i8).map_err(|_| {
            FenError::new(
                FenErrorCode::BadRankCount,
                format!("invalid rank index {fen_rank}"),
            )
        })?;

        let mut file_idx: u8 = 0;
        for ch in rank_str.chars() {
            if ('1'..='8').contains(&ch) {
                file_idx += (ch as u8) - b'0';
                if file_idx > 8 {
                    return Err(FenError::new(
                        FenErrorCode::RankWidth,
                        format!("rank {fen_rank} has {file_idx} squares, expected 8"),
                    ));
                }
            } else if matches!(
                ch,
                'P' | 'N' | 'B' | 'R' | 'Q' | 'K' | 'p' | 'n' | 'b' | 'r' | 'q' | 'k'
            ) {
                let Some(piece) = Piece::from_char(ch) else {
                    return Err(FenError::new(
                        FenErrorCode::BadPiece,
                        format!("invalid character '{ch}' in placement"),
                    ));
                };
                if file_idx >= 8 {
                    return Err(FenError::new(
                        FenErrorCode::RankWidth,
                        format!("rank {fen_rank} has more than 8 squares, expected 8"),
                    ));
                }
                let file = File::try_from(file_idx as i8).map_err(|_| {
                    FenError::new(
                        FenErrorCode::RankWidth,
                        format!("rank {fen_rank} exceeds 8 squares"),
                    )
                })?;
                let sq = Square::from_coords(file, rank);
                if piece.role == Role::Pawn
                    && (fen_rank == 1 || fen_rank == 8)
                    && first_back_rank_pawn.is_none()
                {
                    first_back_rank_pawn = Some((ch, sq));
                }
                board.set_piece_at(sq, piece);
                file_idx += 1;
            } else {
                return Err(FenError::new(
                    FenErrorCode::BadPiece,
                    format!("invalid character '{ch}' in placement"),
                ));
            }
        }

        if file_idx != 8 {
            return Err(FenError::new(
                FenErrorCode::RankWidth,
                format!("rank {fen_rank} has {file_idx} squares, expected 8"),
            ));
        }
    }

    Ok((board, first_back_rank_pawn))
}

fn parse_castling_strict(
    castling_field: &str,
    board: &Board,
    white_king: Square,
    black_king: Square,
) -> Result<Bitboard, FenError> {
    if castling_field == "-" {
        return Ok(Bitboard::EMPTY);
    }

    let mut rights = Bitboard::EMPTY;
    let mut seen_k_white = false;
    let mut seen_q_white = false;
    let mut seen_k_black = false;
    let mut seen_q_black = false;

    for ch in castling_field.chars() {
        match ch {
            'K' => {
                if seen_k_white {
                    return Err(FenError::new(
                        FenErrorCode::InvalidCastlingRights,
                        "duplicate castling right 'K'",
                    ));
                }
                seen_k_white = true;
                if white_king != Square::E1
                    || board.piece_at(Square::H1) != Some(Color::White.rook())
                {
                    return Err(FenError::new(
                        FenErrorCode::InvalidCastlingRights,
                        "K right without white K on e1 and R on h1",
                    ));
                }
                rights.add(Square::H1);
            }
            'Q' => {
                if seen_q_white {
                    return Err(FenError::new(
                        FenErrorCode::InvalidCastlingRights,
                        "duplicate castling right 'Q'",
                    ));
                }
                seen_q_white = true;
                if white_king != Square::E1
                    || board.piece_at(Square::A1) != Some(Color::White.rook())
                {
                    return Err(FenError::new(
                        FenErrorCode::InvalidCastlingRights,
                        "Q right without white K on e1 and R on a1",
                    ));
                }
                rights.add(Square::A1);
            }
            'k' => {
                if seen_k_black {
                    return Err(FenError::new(
                        FenErrorCode::InvalidCastlingRights,
                        "duplicate castling right 'k'",
                    ));
                }
                seen_k_black = true;
                if black_king != Square::E8
                    || board.piece_at(Square::H8) != Some(Color::Black.rook())
                {
                    return Err(FenError::new(
                        FenErrorCode::InvalidCastlingRights,
                        "k right without black k on e8 and r on h8",
                    ));
                }
                rights.add(Square::H8);
            }
            'q' => {
                if seen_q_black {
                    return Err(FenError::new(
                        FenErrorCode::InvalidCastlingRights,
                        "duplicate castling right 'q'",
                    ));
                }
                seen_q_black = true;
                if black_king != Square::E8
                    || board.piece_at(Square::A8) != Some(Color::Black.rook())
                {
                    return Err(FenError::new(
                        FenErrorCode::InvalidCastlingRights,
                        "q right without black k on e8 and r on a8",
                    ));
                }
                rights.add(Square::A8);
            }
            other => {
                return Err(FenError::new(
                    FenErrorCode::InvalidCastlingRights,
                    format!("invalid castling character '{other}'"),
                ));
            }
        }
    }

    Ok(rights)
}

fn kings_are_adjacent(a: Square, b: Square) -> bool {
    let file_diff = (u8::from(a.file())).abs_diff(u8::from(b.file()));
    let rank_diff = (u8::from(a.rank())).abs_diff(u8::from(b.rank()));
    file_diff <= 1 && rank_diff <= 1
}

fn parse_ep_strict(ep_field: &str, turn: Color, board: &Board) -> Result<Option<Square>, FenError> {
    if ep_field == "-" {
        return Ok(None);
    }

    let ep_sq = Square::from_ascii(ep_field.as_bytes()).map_err(|_| {
        FenError::new(
            FenErrorCode::InvalidEpSquare,
            format!("invalid en passant square '{ep_field}'"),
        )
    })?;

    let (expected_rank, pawn_rank, origin_rank, side_name, opp_name) = match turn {
        Color::White => (Rank::Sixth, Rank::Fifth, Rank::Seventh, "white", "black"),
        Color::Black => (Rank::Third, Rank::Fourth, Rank::Second, "black", "white"),
    };

    if ep_sq.rank() != expected_rank {
        let rank_num = u8::from(expected_rank) + 1;
        return Err(FenError::new(
            FenErrorCode::InvalidEpRank,
            format!("{side_name} to move EP must be rank {rank_num}, got {ep_sq}"),
        ));
    }

    let pushed_pawn_sq = Square::from_coords(ep_sq.file(), pawn_rank);
    let expected_pawn = (!turn).pawn();
    if board.piece_at(pushed_pawn_sq) != Some(expected_pawn) {
        return Err(FenError::new(
            FenErrorCode::InvalidEpPawn,
            format!("missing {opp_name} pawn on {pushed_pawn_sq}"),
        ));
    }

    let origin_sq = Square::from_coords(ep_sq.file(), origin_rank);
    if board.piece_at(ep_sq).is_some() || board.piece_at(origin_sq).is_some() {
        return Err(FenError::new(
            FenErrorCode::InvalidEpOccupied,
            format!("EP path squares must be empty for {ep_sq}"),
        ));
    }

    Ok(Some(ep_sq))
}

fn parse_halfmove_strict(field: &str) -> Result<u32, FenError> {
    if field.is_empty() || !field.bytes().all(|b| b.is_ascii_digit()) {
        return Err(FenError::new(
            FenErrorCode::BadHalfmove,
            format!("invalid halfmove clock '{field}'"),
        ));
    }
    field.parse::<u32>().map_err(|_| {
        FenError::new(
            FenErrorCode::BadHalfmove,
            format!("halfmove clock out of range: '{field}'"),
        )
    })
}

fn parse_fullmove_strict(field: &str) -> Result<NonZeroU32, FenError> {
    if field.is_empty() || !field.bytes().all(|b| b.is_ascii_digit()) {
        return Err(FenError::new(
            FenErrorCode::BadFullmove,
            format!("invalid fullmove number '{field}'"),
        ));
    }
    let value = field.parse::<u32>().map_err(|_| {
        FenError::new(
            FenErrorCode::BadFullmove,
            format!("fullmove number out of range: '{field}'"),
        )
    })?;
    NonZeroU32::new(value).ok_or_else(|| {
        FenError::new(
            FenErrorCode::BadFullmove,
            format!("invalid fullmove number '{field}'"),
        )
    })
}
