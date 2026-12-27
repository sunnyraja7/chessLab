// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact Static Exchange Evaluation (SEE) with x-ray discovery and pin awareness.

use serde::{Deserialize, Serialize};
use shakmaty::{Bitboard, Board, Chess, Color, Move, Piece, Position, Role, Square};

use super::attacks::{
    format_piece_square, least_valuable_attacker, legal_attackers_to_with_occ, material_value,
    move_origin_and_dest,
};

/// Minimum net material loss on N/B/R/Q required for a real sacrifice (Part 5.4 item 3).
pub const REAL_SACRIFICE_MIN_NET: i32 = 2;

/// Information about a friendly piece left hanging after a move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HangingPieceInfo {
    /// Square of the hanging piece (e.g. `"e7"`).
    pub square: String,
    /// Piece role label (e.g. `"knight"`, `"rook"`).
    pub role: String,
    /// Formatted piece-at-square string (e.g. `"wR@e7"`).
    pub piece: String,
    /// Positive net material the opponent can win by capturing on `square` (before subtracting
    /// material already captured by the move itself).
    pub raw_opponent_see: i32,
    /// Net material the opponent wins accounting for what the move itself captured.
    pub net_opponent_gain: i32,
    /// Least-valuable opponent attacker square, if known.
    pub attacker_square: Option<String>,
    /// Role of that attacker, if known.
    pub attacker_role: Option<String>,
    /// True if this piece is the piece moved by the move being evaluated.
    pub is_moved_piece: bool,
    /// True if this piece was already hanging before the move.
    pub was_already_hanging: bool,
}

/// Result of checking Part 5.4 item 3's static sacrifice condition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SacrificeAnalysis {
    /// True when after `mv`, the opponent can win at least 2 points net from a N/B/R/Q that
    /// `mv` moved or deliberately left en prise (accounting for material captured by `mv`).
    pub is_real_sacrifice: bool,
    /// SEE value of `mv` itself from the mover's perspective (negative means net loss on the target square).
    pub see_played: i32,
    /// Material captured directly by `mv` itself.
    pub captured_value: i32,
    /// Maximum net material the opponent can win from any friendly N/B/R/Q after `mv`.
    pub max_net_opponent_gain: i32,
    /// Hanging N/B/R/Q pieces contributing to the sacrifice analysis.
    pub sacrificed_pieces: Vec<HangingPieceInfo>,
    /// If an accepted continuation PV was supplied, whether the sacrificed material is regained
    /// on the mover's very next move (ply 3 of the PV, i.e., `pv[2]`).
    pub regained_next_move: Option<bool>,
}

/// Computes the exact swap-list minimax SEE score on `target_sq` starting after an initial move
/// has already placed a piece of `initial_mover_color` and role `initial_piece_role` on `target_sq`
/// capturing `initial_captured_value` (with `board` already reflecting the state after the initial
/// move and `occ` equal to `board.occupied()`).
fn solve_swap_list(
    mut board: Board,
    target_sq: Square,
    initial_mover_color: Color,
    initial_piece_role: Role,
    initial_captured_value: i32,
    respect_pins: bool,
) -> i32 {
    const MAX_PLY: usize = 32;
    let mut gain = [0i32; MAX_PLY];
    gain[0] = initial_captured_value;

    let mut depth = 0usize;
    let mut occ = board.occupied();
    let mut side = initial_mover_color.other();
    let mut piece_on_sq_val = material_value(initial_piece_role);
    let mut piece_on_sq_is_king = initial_piece_role == Role::King;

    while depth + 1 < MAX_PLY {
        let attackers = if respect_pins {
            legal_attackers_to_with_occ(&board, target_sq, side, occ)
        } else {
            board.attacks_to(target_sq, side, occ)
        };
        let Some((att_sq, att_role)) = least_valuable_attacker(&board, attackers) else {
            break;
        };

        // Never capture a king in SEE (illegal position guard).
        if piece_on_sq_is_king {
            break;
        }

        depth += 1;
        gain[depth] = piece_on_sq_val - gain[depth - 1];

        // Remove attacker from its origin square and place it on target_sq so x-rays and pin state
        // stay exact as exchanges unfold.
        board.discard_piece_at(att_sq);
        board.set_piece_at(
            target_sq,
            Piece {
                color: side,
                role: att_role,
            },
        );
        occ &= !Bitboard::from_square(att_sq);

        // Pawn reaching the back rank during recapture promotes to a queen.
        let effective_role = if att_role == Role::Pawn
            && ((side == Color::White && target_sq.rank() == shakmaty::Rank::Eighth)
                || (side == Color::Black && target_sq.rank() == shakmaty::Rank::First))
        {
            gain[depth] += material_value(Role::Queen) - material_value(Role::Pawn);
            board.set_piece_at(
                target_sq,
                Piece {
                    color: side,
                    role: Role::Queen,
                },
            );
            Role::Queen
        } else {
            att_role
        };

        piece_on_sq_val = material_value(effective_role);
        piece_on_sq_is_king = effective_role == Role::King;
        side = side.other();
    }

    for i in (1..=depth).rev() {
        gain[i - 1] = -((-gain[i - 1]).max(gain[i]));
    }

    gain[0]
}

/// Computes exact Static Exchange Evaluation (SEE) for move `mv` played from `before_pos`,
/// from the **mover's perspective**.
///
/// Accounts for:
/// - Material captured by `mv` itself (including en passant).
/// - Promotion bonus (`promo_val - 1`) and promoted piece value on the destination square.
/// - X-ray attackers uncovered during recaptures.
/// - Absolute pins and legal king captures (so pinned defenders cannot recapture off their pin line).
/// - Checkmate: if `mv` delivers checkmate, returns the immediate captured value with no replies.
pub fn see_capture(before_pos: &Chess, mv: Move) -> i32 {
    see_capture_with_options(before_pos, mv, true)
}

/// Same as [`see_capture`], with explicit pin-awareness toggle (primarily for differential tests).
pub fn see_capture_with_options(before_pos: &Chess, mv: Move, respect_pins: bool) -> i32 {
    let mover = before_pos.turn();
    if mv.is_castle() {
        return 0;
    }

    let (_, dest) = move_origin_and_dest(mv);
    let captured_val = mv.capture().map(material_value).unwrap_or(0);
    let promo_role = mv.promotion();
    let initial_gain = match promo_role {
        Some(promo) => captured_val + material_value(promo) - material_value(Role::Pawn),
        None => captured_val,
    };
    let placed_role = promo_role.unwrap_or_else(|| mv.role());

    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);

    // If `mv` delivers checkmate, the opponent has no legal recapture.
    if after_pos.is_checkmate() {
        return initial_gain;
    }

    solve_swap_list(
        after_pos.board().clone(),
        dest,
        mover,
        placed_role,
        initial_gain,
        respect_pins,
    )
}

/// Computes the maximum net material `attacker` can win by initiating a capture sequence on `sq`
/// on `board` (returns `0` if `sq` is empty, belongs to `attacker`, or has no winning capture).
///
/// Respects absolute pins and legal king captures.
pub fn see_square_for_attacker(board: &Board, sq: Square, attacker: Color) -> i32 {
    see_square_for_attacker_with_pos(board, None, sq, attacker)
}

fn see_square_for_attacker_with_pos(
    board: &Board,
    pos_if_attacker_turn: Option<&Chess>,
    sq: Square,
    attacker: Color,
) -> i32 {
    let Some(target) = board.piece_at(sq) else {
        return 0;
    };
    if target.color == attacker || target.role == Role::King {
        return 0;
    }

    let candidates = if let Some(pos) = pos_if_attacker_turn
        && pos.turn() == attacker
    {
        let mut legal = Bitboard::EMPTY;
        for mv in pos.legal_moves() {
            if mv.to() == sq
                && let Some(from) = mv.from()
                && !mv.is_castle()
            {
                legal.add(from);
            }
        }
        legal
    } else {
        legal_attackers_to_with_occ(board, sq, attacker, board.occupied())
    };

    let Some((att_sq, att_role)) = least_valuable_attacker(board, candidates) else {
        return 0;
    };

    let mut next_board = board.clone();
    next_board.discard_piece_at(att_sq);

    let is_promo = att_role == Role::Pawn
        && ((attacker == Color::White && sq.rank() == shakmaty::Rank::Eighth)
            || (attacker == Color::Black && sq.rank() == shakmaty::Rank::First));
    let placed_role = if is_promo { Role::Queen } else { att_role };
    let initial_gain = material_value(target.role)
        + if is_promo {
            material_value(Role::Queen) - material_value(Role::Pawn)
        } else {
            0
        };

    next_board.set_piece_at(
        sq,
        Piece {
            color: attacker,
            role: placed_role,
        },
    );

    solve_swap_list(next_board, sq, attacker, placed_role, initial_gain, true).max(0)
}

/// Returns the best legal capture attacker of `attacker` against `sq` if one exists.
fn best_legal_attacker_info(
    board: &Board,
    pos_if_attacker_turn: Option<&Chess>,
    sq: Square,
    attacker: Color,
) -> Option<(Square, Role)> {
    let candidates = if let Some(pos) = pos_if_attacker_turn
        && pos.turn() == attacker
    {
        let mut legal = Bitboard::EMPTY;
        for mv in pos.legal_moves() {
            if mv.to() == sq
                && let Some(from) = mv.from()
                && !mv.is_castle()
            {
                legal.add(from);
            }
        }
        legal
    } else {
        legal_attackers_to_with_occ(board, sq, attacker, board.occupied())
    };
    least_valuable_attacker(board, candidates)
}

/// Returns a role label matching motif evidence conventions.
#[inline]
pub const fn role_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

/// Finds all friendly pieces (including pawns when `include_pawns` is true) that the opponent can
/// capture for net material gain after `mv` is played from `before_pos`.
///
/// Accounts for material captured by `mv` itself (`net_opponent_gain = raw_opponent_see - captured_value`)
/// and uses full `after_pos.legal_moves()` when checking replies (so checkmate yields empty and in-check
/// responses only allow capturing the checker).
pub fn see_after_move_hanging(before_pos: &Chess, mv: Move) -> Vec<HangingPieceInfo> {
    let mover = before_pos.turn();
    let opponent = mover.other();
    let (_, dest) = move_origin_and_dest(mv);
    let captured_val = mv.capture().map(material_value).unwrap_or(0);
    let move_see = see_capture(before_pos, mv);

    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    if after_pos.is_checkmate() {
        return Vec::new();
    }

    let before_board = before_pos.board();
    let after_board = after_pos.board();
    let mut result = Vec::new();

    for sq in after_board.by_color(mover) {
        let Some(piece) = after_board.piece_at(sq) else {
            continue;
        };
        if piece.role == Role::King {
            continue;
        }

        let is_moved_piece = sq == dest;
        let raw_opp_see =
            see_square_for_attacker_with_pos(after_board, Some(&after_pos), sq, opponent);
        if raw_opp_see <= 0 {
            continue;
        }

        let net_opponent_gain = if is_moved_piece {
            (-move_see).max(0)
        } else {
            raw_opp_see - captured_val
        };

        let was_already_hanging = if is_moved_piece {
            false
        } else {
            see_square_for_attacker(before_board, sq, opponent) > 0
        };

        let attacker_info = best_legal_attacker_info(after_board, Some(&after_pos), sq, opponent);

        result.push(HangingPieceInfo {
            square: sq.to_string(),
            role: role_name(piece.role).to_string(),
            piece: format_piece_square(piece, sq),
            raw_opponent_see: raw_opp_see,
            net_opponent_gain,
            attacker_square: attacker_info.map(|(s, _)| s.to_string()),
            attacker_role: attacker_info.map(|(_, r)| role_name(r).to_string()),
            is_moved_piece,
            was_already_hanging,
        });
    }

    result.sort_by(|a, b| {
        b.net_opponent_gain
            .cmp(&a.net_opponent_gain)
            .then_with(|| b.raw_opponent_see.cmp(&a.raw_opponent_see))
            .then_with(|| a.square.cmp(&b.square))
    });
    result
}

/// Evaluates Part 5.4 item 3's real-sacrifice condition for move `mv` played from `before_pos`.
///
/// If `accepted_pv` (UCI strings starting with `mv`, e.g. `["d3h7", "g8h7", "f3g5", ...]`) is
/// supplied, also computes `regained_next_move` by checking whether the mover regains the lost
/// material on ply 3 (`accepted_pv[2]`) without delivering immediate mate.
pub fn is_real_sacrifice(
    before_pos: &Chess,
    mv: Move,
    accepted_pv: Option<&[Move]>,
) -> SacrificeAnalysis {
    let mover = before_pos.turn();
    let captured_value = mv.capture().map(material_value).unwrap_or(0);
    let see_played = see_capture(before_pos, mv);

    let hanging = see_after_move_hanging(before_pos, mv);
    let major_or_minor: Vec<HangingPieceInfo> = hanging
        .into_iter()
        .filter(|h| h.role != "pawn" && h.net_opponent_gain >= REAL_SACRIFICE_MIN_NET)
        .collect();

    let max_net_opponent_gain = major_or_minor
        .iter()
        .map(|h| h.net_opponent_gain)
        .max()
        .unwrap_or(0);
    let is_sac = !major_or_minor.is_empty();

    let regained_next_move = if is_sac {
        accepted_pv.and_then(|pv| {
            if pv.len() < 3 {
                return None;
            }
            let start_bal = super::attacks::material_balance(before_pos.board(), mover);
            let mut pos = before_pos.clone();
            for &pmv in pv.iter().take(3) {
                if !pos.is_legal(pmv) {
                    return None;
                }
                pos.play_unchecked(pmv);
            }
            if pos.is_checkmate() {
                return Some(false);
            }
            let after_bal = super::attacks::material_balance(pos.board(), mover);
            Some(after_bal >= start_bal)
        })
    } else {
        None
    };

    SacrificeAnalysis {
        is_real_sacrifice: is_sac,
        see_played,
        captured_value,
        max_net_opponent_gain,
        sacrificed_pieces: major_or_minor,
        regained_next_move,
    }
}
