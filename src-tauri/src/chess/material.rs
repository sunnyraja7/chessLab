// SPDX-License-Identifier: GPL-3.0-or-later

//! Distinct material scales: `MaterialPoints` (balance) and `PhasePoints` (game phase).
//!
//! Keeping these as separate newtypes prevents accidentally substituting standard
//! material balance values (P=1, N=3, B=3, R=5, Q=9; `docs/SPEC.md` Part 11) for
//! game-phase points (minor=1, rook=2, queen=4, start=24; `docs/SPEC.md` Part 7).

use serde::{Deserialize, Serialize};
use shakmaty::{Board, ByColor, Chess, Color, Position, Role};

/// Initial non-pawn phase points across both sides in standard chess (Part 7).
pub const MAX_PHASE_POINTS: u8 = 24;

/// Standard material balance points for a single side (P=1, N=3, B=3, R=5, Q=9, K=0).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct MaterialPoints(pub u32);

impl MaterialPoints {
    #[must_use]
    pub const fn value(self) -> u32 {
        self.0
    }
}

/// Non-pawn game-phase points across both sides (minor=1, rook=2, queen=4; start=24).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct PhasePoints(pub u8);

impl PhasePoints {
    #[must_use]
    pub const fn value(self) -> u8 {
        self.0
    }
}

/// Standard piece value used for material balance charts (Part 11).
#[must_use]
pub const fn piece_material_points(role: Role) -> u32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    }
}

/// Game-phase weight of a single piece (minor=1, rook=2, queen=4; Part 7).
#[must_use]
pub const fn piece_phase_points(role: Role) -> u8 {
    match role {
        Role::Pawn | Role::King => 0,
        Role::Knight | Role::Bishop => 1,
        Role::Rook => 2,
        Role::Queen => 4,
    }
}

/// Calculates total material points for `color` on `pos` (P=1, N=3, B=3, R=5, Q=9).
#[must_use]
pub fn material_points(pos: &Chess, color: Color) -> MaterialPoints {
    board_material_points(pos.board(), color)
}

/// Calculates total material points for `color` on a raw `Board`.
#[must_use]
pub fn board_material_points(board: &Board, color: Color) -> MaterialPoints {
    let total = [
        Role::Pawn,
        Role::Knight,
        Role::Bishop,
        Role::Rook,
        Role::Queen,
    ]
    .into_iter()
    .map(|role| board.by_piece(role.of(color)).count() as u32 * piece_material_points(role))
    .sum();
    MaterialPoints(total)
}

/// Returns per-color material points for White and Black.
#[must_use]
pub fn material_points_by_color(pos: &Chess) -> ByColor<MaterialPoints> {
    ByColor {
        white: material_points(pos, Color::White),
        black: material_points(pos, Color::Black),
    }
}

/// Returns signed material balance (`own - opponent`) from `perspective`'s point of view.
#[must_use]
pub fn material_balance(pos: &Chess, perspective: Color) -> i32 {
    let own = material_points(pos, perspective).value() as i32;
    let opp = material_points(pos, !perspective).value() as i32;
    own - opp
}

/// Calculates non-pawn phase points across both sides (minor=1, rook=2, queen=4, start=24).
#[must_use]
pub fn phase_points(pos: &Chess) -> PhasePoints {
    board_phase_points(pos.board())
}

/// Calculates non-pawn phase points across both sides on a raw `Board`.
#[must_use]
pub fn board_phase_points(board: &Board) -> PhasePoints {
    let total = [Role::Knight, Role::Bishop, Role::Rook, Role::Queen]
        .into_iter()
        .fold(0u8, |acc, role| {
            let count = (board.by_role(role).count()).min(usize::from(u8::MAX)) as u8;
            acc.saturating_add(count.saturating_mul(piece_phase_points(role)))
        });
    PhasePoints(total)
}
