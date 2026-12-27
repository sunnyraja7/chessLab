// SPDX-License-Identifier: GPL-3.0-or-later

//! Core board attack, x-ray, material, and pinned-defender helpers on `shakmaty`.

use shakmaty::{
    Bitboard, Board, Chess, Color, File, Move, Piece, Position, Rank, Role, Square, attacks,
};

/// Material value of a piece role (P=1, N=3, B=3, R=5, Q=9, K=0).
///
/// King returns `0` so material sums never include kings. Use [`tactical_value`]
/// when comparing threat ordering that includes the king.
#[inline]
pub const fn material_value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight => 3,
        Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    }
}

/// Sentinel tactical ordering value for a king (effectively infinite compared to material).
pub const KING_TACTICAL_VALUE: i32 = 10_000;

/// Tactical value for ordering threats and skewers (P=1, N=3, B=3, R=5, Q=9, K=10_000).
#[inline]
pub const fn tactical_value(role: Role) -> i32 {
    match role {
        Role::King => KING_TACTICAL_VALUE,
        other => material_value(other),
    }
}

/// Non-pawn phase points per `docs/SPEC.md` Part 7 (minor=1, rook=2, queen=4, start=24).
///
/// Kept intentionally separate from [`material_value`] (`ADR-013`).
#[inline]
pub fn phase_points(board: &Board) -> u32 {
    let minors = (board.knights() | board.bishops()).count() as u32;
    let rooks = board.rooks().count() as u32;
    let queens = board.queens().count() as u32;
    minors + 2 * rooks + 4 * queens
}

/// Returns `true` if `board` qualifies as an endgame per `docs/SPEC.md` Part 7:
/// `phase_points <= 8`, or no queens remain and `phase_points <= 12`.
#[inline]
pub fn is_endgame_board(board: &Board) -> bool {
    let pts = phase_points(board);
    pts <= 8 || (board.queens().is_empty() && pts <= 12)
}

/// Total material points for `color` (P=1, N=3, B=3, R=5, Q=9).
pub fn material_side(board: &Board, color: Color) -> i32 {
    let side = board.by_color(color);
    let p = (board.pawns() & side).count() as i32;
    let n = (board.knights() & side).count() as i32;
    let b = (board.bishops() & side).count() as i32;
    let r = (board.rooks() & side).count() as i32;
    let q = (board.queens() & side).count() as i32;
    p + 3 * n + 3 * b + 5 * r + 9 * q
}

/// Material balance (`perspective` minus opponent).
#[inline]
pub fn material_balance(board: &Board, perspective: Color) -> i32 {
    material_side(board, perspective) - material_side(board, perspective.other())
}

/// Resolves a `Move` into `(origin, destination)` using king destination for castling.
#[inline]
pub fn move_origin_and_dest(mv: Move) -> (Option<Square>, Square) {
    match mv {
        Move::Castle { king, rook } => {
            let dest_file = if rook.file() > king.file() {
                File::G
            } else {
                File::C
            };
            (Some(king), Square::from_coords(dest_file, king.rank()))
        }
        other => (other.from(), other.to()),
    }
}

/// Returns the piece role standing on the destination square after `mv` (handling promotions).
#[inline]
pub fn moved_role_after(mv: Move) -> Role {
    mv.promotion().unwrap_or_else(|| mv.role())
}

/// Returns all direct attackers (including kings and pinned pieces) of `color` hitting `sq`.
#[inline]
pub fn attackers_to(board: &Board, sq: Square, attacker: Color) -> Bitboard {
    board.attacks_to(sq, attacker, board.occupied())
}

/// Returns direct attackers of `color` hitting `sq` under a custom `occupied` bitboard.
#[inline]
pub fn attackers_to_with_occ(
    board: &Board,
    sq: Square,
    attacker: Color,
    occupied: Bitboard,
) -> Bitboard {
    board.attacks_to(sq, attacker, occupied)
}

/// If `piece_sq` (occupied by `color`) is absolutely pinned to `color`'s king under `occupied`,
/// returns `Some(pin_ray)` containing the full line through king, pinned piece, and pinner.
///
/// Only pieces on `pin_ray` can be legally captured by the pinned piece (moving along the ray).
pub fn pin_ray_with_occ(
    board: &Board,
    piece_sq: Square,
    color: Color,
    occupied: Bitboard,
) -> Option<Bitboard> {
    let king_sq = board.king_of(color)?;
    if piece_sq == king_sq {
        return None;
    }

    let line = attacks::ray(king_sq, piece_sq);
    if line.is_empty() {
        return None;
    }

    // Must have no blockers between king and piece_sq.
    if !(attacks::between(king_sq, piece_sq) & occupied).is_empty() {
        return None;
    }

    let without_piece = occupied & !Bitboard::from_square(piece_sq);
    let opp = color.other();
    let opp_pieces = board.by_color(opp);
    let is_ortho = king_sq.file() == piece_sq.file() || king_sq.rank() == piece_sq.rank();

    let sliders = if is_ortho {
        attacks::rook_attacks(king_sq, without_piece) & board.rooks_and_queens() & opp_pieces
    } else {
        attacks::bishop_attacks(king_sq, without_piece) & board.bishops_and_queens() & opp_pieces
    };

    if (sliders & line).is_empty() {
        None
    } else {
        Some(line)
    }
}

/// Returns `true` if `piece_sq` is absolutely pinned to `color`'s king on `board`.
#[inline]
pub fn is_absolutely_pinned(board: &Board, piece_sq: Square, color: Color) -> bool {
    pin_ray_with_occ(board, piece_sq, color, board.occupied()).is_some()
}

/// Returns all pieces of `color` currently absolutely pinned to `color`'s king.
pub fn pinned_pieces(board: &Board, color: Color) -> Bitboard {
    let mut pinned = Bitboard::EMPTY;
    let Some(king_sq) = board.king_of(color) else {
        return pinned;
    };
    let occ = board.occupied();
    for sq in board.by_color(color) {
        if sq != king_sq && pin_ray_with_occ(board, sq, color, occ).is_some() {
            pinned.add(sq);
        }
    }
    pinned
}

/// Checks whether a piece of `attacker` at `attacker_sq` may legally attack/capture on `target_sq`
/// under `board` and `occupied`, honoring absolute pins and king-capture safety.
pub fn can_attacker_legally_capture(
    board: &Board,
    attacker_sq: Square,
    attacker_color: Color,
    target_sq: Square,
    occupied: Bitboard,
) -> bool {
    let Some(role) = board.role_at(attacker_sq) else {
        return false;
    };
    if board.color_at(attacker_sq) != Some(attacker_color) {
        return false;
    }

    if role == Role::King {
        // King cannot capture onto a square defended by the opponent after the king moves there
        // and the captured piece is replaced.
        let next_occ =
            (occupied & !Bitboard::from_square(attacker_sq)) | Bitboard::from_square(target_sq);
        let opp_attackers = board.attacks_to(target_sq, attacker_color.other(), next_occ)
            & !Bitboard::from_square(target_sq);
        return opp_attackers.is_empty();
    }

    if let Some(pin_ray) = pin_ray_with_occ(board, attacker_sq, attacker_color, occupied) {
        return pin_ray.contains(target_sq);
    }

    true
}

/// Returns attackers of `attacker` to `sq` filtered for absolute pins and king-capture legality.
///
/// Works for either side regardless of whose turn it is in the position.
pub fn legal_attackers_to_with_occ(
    board: &Board,
    sq: Square,
    attacker: Color,
    occupied: Bitboard,
) -> Bitboard {
    let raw = board.attacks_to(sq, attacker, occupied);
    let mut legal = Bitboard::EMPTY;
    for a_sq in raw {
        if can_attacker_legally_capture(board, a_sq, attacker, sq, occupied) {
            legal.add(a_sq);
        }
    }
    legal
}

/// Returns defenders of `color` protecting `sq`, excluding absolutely pinned defenders that cannot
/// move off their pin line and illegal king recaptures.
#[inline]
pub fn defenders_of(board: &Board, sq: Square, color: Color) -> Bitboard {
    legal_attackers_to_with_occ(board, sq, color, board.occupied())
}

/// Returns `true` if `sq` has at least one legal defender of `color`.
#[inline]
pub fn is_piece_defended(board: &Board, sq: Square, color: Color) -> bool {
    !defenders_of(board, sq, color).is_empty()
}

/// Returns legal attackers to `sq` verified against `pos.legal_moves()` when `attacker == pos.turn()`,
/// or pin-aware static legal attackers when querying the opponent side.
pub fn legal_attackers_to_in_pos(pos: &Chess, sq: Square, attacker: Color) -> Bitboard {
    if attacker == pos.turn() {
        let mut bb = Bitboard::EMPTY;
        for mv in pos.legal_moves() {
            if mv.to() == sq
                && let Some(from) = mv.from()
                && !mv.is_castle()
            {
                bb.add(from);
            }
        }
        bb
    } else {
        legal_attackers_to_with_occ(pos.board(), sq, attacker, pos.board().occupied())
    }
}

/// Finds all attackers of `attacker` to `sq` including slider x-rays behind friendly/enemy blockers.
///
/// Iteratively removes blocking pieces along each ray until no new slider attackers appear.
pub fn xray_attackers_to(board: &Board, sq: Square, attacker: Color) -> Bitboard {
    let mut occ = board.occupied();
    let direct = board.attacks_to(sq, attacker, occ);
    let mut found = direct;

    // Peel away blockers on orthogonal and diagonal lines to expose slider batteries/x-rays.
    loop {
        let next_ortho =
            attacks::rook_attacks(sq, occ) & board.rooks_and_queens() & board.by_color(attacker);
        let next_diag = attacks::bishop_attacks(sq, occ)
            & board.bishops_and_queens()
            & board.by_color(attacker);
        let newly = (next_ortho | next_diag) & !found;
        if newly.is_empty() {
            // Remove current direct slider/piece blockers to see deeper behind them.
            let blockers =
                (attacks::rook_attacks(sq, occ) | attacks::bishop_attacks(sq, occ)) & occ;
            let removable = blockers & !(board.kings());
            if removable.is_empty() {
                break;
            }
            let next_occ = occ & !removable;
            if next_occ == occ {
                break;
            }
            occ = next_occ;
            let after_ortho = attacks::rook_attacks(sq, occ)
                & board.rooks_and_queens()
                & board.by_color(attacker);
            let after_diag = attacks::bishop_attacks(sq, occ)
                & board.bishops_and_queens()
                & board.by_color(attacker);
            let deeper = (after_ortho | after_diag) & !found;
            if deeper.is_empty() {
                break;
            }
            found |= deeper;
        } else {
            found |= newly;
            occ &= !newly;
        }
    }

    found
}

/// Returns the first occupied square strictly beyond `front` along the ray from `origin` through `front`.
pub fn first_piece_beyond(board: &Board, origin: Square, front: Square) -> Option<(Square, Piece)> {
    let line = attacks::ray(origin, front);
    if line.is_empty() {
        return None;
    }

    let is_ortho = origin.file() == front.file() || origin.rank() == front.rank();
    let without_front = board.occupied() & !Bitboard::from_square(front);
    let ray_hits = if is_ortho {
        attacks::rook_attacks(front, without_front) & line
    } else {
        attacks::bishop_attacks(front, without_front) & line
    };

    // Exclude origin and any square on the origin side of `front`.
    let between_orig = attacks::between(origin, front);
    let candidates = ray_hits & !between_orig & !Bitboard::from_square(origin);
    let mut best: Option<(i32, Square, Piece)> = None;
    let ff = front.file() as i32;
    let fr = front.rank() as i32;
    for sq in candidates {
        if let Some(piece) = board.piece_at(sq) {
            let dist = (sq.file() as i32 - ff)
                .abs()
                .max((sq.rank() as i32 - fr).abs());
            if best.is_none_or(|(d, _, _)| dist < d) {
                best = Some((dist, sq, piece));
            }
        }
    }

    best.map(|(_, sq, piece)| (sq, piece))
}

/// Returns squares directly attacked by a piece of `piece` standing on `sq` under `occupied`.
#[inline]
pub fn piece_attacks(sq: Square, piece: Piece, occupied: Bitboard) -> Bitboard {
    attacks::attacks(sq, piece, occupied)
}

/// Returns the least-valuable piece square from `candidates` on `board`, ordering by [`tactical_value`]
/// and then by square index for deterministic tie-breaking.
pub fn least_valuable_attacker(board: &Board, candidates: Bitboard) -> Option<(Square, Role)> {
    let mut best: Option<(i32, Square, Role)> = None;
    for sq in candidates {
        if let Some(role) = board.role_at(sq) {
            let val = tactical_value(role);
            if best.is_none_or(|(bv, _, _)| val < bv) {
                best = Some((val, sq, role));
            }
        }
    }
    best.map(|(_, sq, role)| (sq, role))
}

/// Returns the back rank for `color` (`First` for White, `Eighth` for Black).
#[inline]
pub const fn back_rank(color: Color) -> Rank {
    match color {
        Color::White => Rank::First,
        Color::Black => Rank::Eighth,
    }
}

/// Returns the forward rank adjacent to `color`'s back rank (`Second` for White, `Seventh` for Black).
#[inline]
pub const fn shield_rank(color: Color) -> Rank {
    match color {
        Color::White => Rank::Second,
        Color::Black => Rank::Seventh,
    }
}

/// Returns the forward rank step for `color` (`+1` for White, `-1` for Black).
#[inline]
pub const fn forward_step(color: Color) -> i8 {
    match color {
        Color::White => 1,
        Color::Black => -1,
    }
}

/// Returns `true` if `king_sq` is on `color`'s back rank and every adjacent square on the next rank
/// forward is either occupied by `color`'s own piece or controlled by the opponent.
pub fn is_king_boxed_on_back_rank(board: &Board, color: Color) -> bool {
    let Some(king_sq) = board.king_of(color) else {
        return false;
    };
    if king_sq.rank() != back_rank(color) {
        return false;
    }

    let opp = color.other();
    let own = board.by_color(color);
    let occ = board.occupied();
    let next_rank = shield_rank(color);
    let k_file = king_sq.file() as i8;

    let mut checked_any = false;
    for df in -1..=1 {
        let f_idx = k_file + df;
        if !(0..=7).contains(&f_idx) {
            continue;
        }
        let Some(file) = File::ALL.get(f_idx as usize).copied() else {
            continue;
        };
        let sq = Square::from_coords(file, next_rank);
        checked_any = true;
        if own.contains(sq) {
            continue;
        }
        if !board.attacks_to(sq, opp, occ).is_empty() {
            continue;
        }
        return false;
    }

    checked_any
}

/// Formats a piece tag such as `"wN@c7"` or `"bK@e8"` for structured evidence JSON.
pub fn format_piece_square(piece: Piece, sq: Square) -> String {
    let color = match piece.color {
        Color::White => 'w',
        Color::Black => 'b',
    };
    let role = match piece.role {
        Role::Pawn => 'P',
        Role::Knight => 'N',
        Role::Bishop => 'B',
        Role::Rook => 'R',
        Role::Queen => 'Q',
        Role::King => 'K',
    };
    format!("{color}{role}@{sq}")
}
