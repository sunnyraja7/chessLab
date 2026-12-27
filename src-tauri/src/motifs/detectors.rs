// SPDX-License-Identifier: GPL-3.0-or-later

//! Tactical and positional motif detectors (Part 5.7 + Phase 6.4).

use serde::{Deserialize, Serialize};
use shakmaty::attacks as sm_attacks;
use shakmaty::{
    Bitboard, Board, Chess, Color, File, FromSetup, Move, Position, Rank, Role, Setup, Square,
};

use super::attacks::{
    back_rank, defenders_of, first_piece_beyond, format_piece_square, forward_step,
    is_endgame_board, is_king_boxed_on_back_rank, material_value, move_origin_and_dest,
    moved_role_after, piece_attacks, shield_rank, tactical_value,
};
use super::see::{see_after_move_hanging, see_capture, see_square_for_attacker};

/// Tactical and positional motif tag names aligned with `docs/SPEC.md` Part 5.7 and curated fixtures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotifTag {
    HangingPiece,
    MissedCapture,
    MissedMate,
    AllowedMate,
    MissedWin,
    KnightFork,
    QueenFork,
    BishopFork,
    RookFork,
    PawnFork,
    Fork,
    DoubleAttack,
    Pin,
    AbsolutePin,
    RelativePin,
    Skewer,
    DiscoveredAttack,
    DiscoveredCheck,
    DoubleCheck,
    BackRank,
    MissedDefence,
    KingSafety,
    PawnStructure,
    BadExchange,
    EndgameError,
    PositionalInaccuracy,
    Deflection,
    SmotheredMate,
    GreekGift,
}

impl MotifTag {
    /// Returns the canonical snake_case string stored in `motifs.tag`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HangingPiece => "hanging_piece",
            Self::MissedCapture => "missed_capture",
            Self::MissedMate => "missed_mate",
            Self::AllowedMate => "allowed_mate",
            Self::MissedWin => "missed_win",
            Self::KnightFork => "knight_fork",
            Self::QueenFork => "queen_fork",
            Self::BishopFork => "bishop_fork",
            Self::RookFork => "rook_fork",
            Self::PawnFork => "pawn_fork",
            Self::Fork => "fork",
            Self::DoubleAttack => "double_attack",
            Self::Pin => "pin",
            Self::AbsolutePin => "absolute_pin",
            Self::RelativePin => "relative_pin",
            Self::Skewer => "skewer",
            Self::DiscoveredAttack => "discovered_attack",
            Self::DiscoveredCheck => "discovered_check",
            Self::DoubleCheck => "double_check",
            Self::BackRank => "back_rank",
            Self::MissedDefence => "missed_defence",
            Self::KingSafety => "king_safety",
            Self::PawnStructure => "pawn_structure",
            Self::BadExchange => "bad_exchange",
            Self::EndgameError => "endgame_error",
            Self::PositionalInaccuracy => "positional_inaccuracy",
            Self::Deflection => "deflection",
            Self::SmotheredMate => "smothered_mate",
            Self::GreekGift => "greek_gift",
        }
    }

    /// Returns `true` for concrete tactical motifs that require PV consequence verification
    /// (material won or mate delivered within 8 plies) before becoming `confirmed`.
    pub const fn is_tactical(self) -> bool {
        !matches!(
            self,
            Self::KingSafety
                | Self::PawnStructure
                | Self::EndgameError
                | Self::PositionalInaccuracy
                | Self::MissedWin
        )
    }
}

/// Confidence level stored in `motifs.confidence` (`ADR-013`).
/// Only [`MotifConfidence::Confirmed`] tags may feed statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotifConfidence {
    Confirmed,
    Possible,
}

/// Direction stored in `motifs.direction` (`ADR-013`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotifDirection {
    Allowed,
    Missed,
}

/// Intermediate candidate returned by geometric/SEE detectors prior to PV confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MotifCandidate {
    pub tag: MotifTag,
    pub squares: Vec<Square>,
    pub pieces: Vec<String>,
    pub see_value: Option<i32>,
    pub mate_in: Option<i32>,
    pub summary: String,
    /// When `true`, structural verification already proves the tag without requiring material gain
    /// (e.g. a positional defect paired with significant eval loss).
    pub structural_confirmed: bool,
}

/// King-safety metrics for one side on a board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KingSafetyMetrics {
    pub king_square: Option<String>,
    /// Friendly pawns on adjacent files 1–2 ranks ahead of the king (when on back 2 ranks).
    pub pawn_shield_count: u32,
    /// Shield pawns pushed 2+ squares off their starting rank near a castled/back-rank king.
    pub shield_pushed_far: u32,
    /// Files within 1 of the king file containing zero friendly pawns.
    pub open_files_near_king: u32,
    /// Empty squares radiating along diagonals from the king before hitting a piece or edge.
    pub open_diagonal_squares: u32,
    /// Distinct opponent pieces attacking the king zone (`king_attacks(k) | k`).
    pub king_zone_attackers: u32,
}

/// Delta describing how a move altered the mover's own king safety.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KingSafetyDelta {
    pub before: KingSafetyMetrics,
    pub after: KingSafetyMetrics,
    pub shield_lost: i32,
    pub pushed_far_gained: i32,
    pub open_files_gained: i32,
    pub diagonal_squares_gained: i32,
    pub zone_attackers_gained: i32,
}

impl KingSafetyDelta {
    /// Returns `true` if king safety measurably worsened.
    pub fn worsened(&self) -> bool {
        self.shield_lost > 0
            || self.pushed_far_gained > 0
            || self.open_files_gained > 0
            || self.diagonal_squares_gained >= 2
            || self.zone_attackers_gained > 0
    }
}

/// Pawn-structure metrics for one side on a board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PawnStructureMetrics {
    pub isolated: Vec<Square>,
    pub doubled: Vec<Square>,
    pub backward: Vec<Square>,
    pub passed: Vec<Square>,
}

/// Measures king safety indicators for `color` on `board`.
pub fn analyze_king_safety(board: &Board, color: Color) -> KingSafetyMetrics {
    let Some(king_sq) = board.king_of(color) else {
        return KingSafetyMetrics {
            king_square: None,
            pawn_shield_count: 0,
            shield_pushed_far: 0,
            open_files_near_king: 0,
            open_diagonal_squares: 0,
            king_zone_attackers: 0,
        };
    };

    let opp = color.other();
    let own_pawns = board.pawns() & board.by_color(color);
    let occ = board.occupied();
    let kf = king_sq.file() as i8;
    let kr = king_sq.rank() as i8;
    let step = forward_step(color);
    let home_shield_rank = shield_rank(color) as i8;

    let mut pawn_shield_count = 0u32;
    let mut shield_pushed_far = 0u32;
    let mut open_files_near_king = 0u32;

    let near_home = (color == Color::White && kr <= 1) || (color == Color::Black && kr >= 6);

    for df in -1..=1 {
        let f_idx = kf + df;
        if !(0..=7).contains(&f_idx) {
            continue;
        }
        let Some(file) = File::ALL.get(f_idx as usize).copied() else {
            continue;
        };

        let mut file_has_own_pawn = false;
        for r in Rank::ALL {
            let sq = Square::from_coords(file, r);
            if own_pawns.contains(sq) {
                file_has_own_pawn = true;
                if near_home {
                    let dr = (r as i8 - kr) * step;
                    if dr == 1 || dr == 2 {
                        pawn_shield_count += 1;
                    }
                    let push_dist = (r as i8 - home_shield_rank) * step;
                    if push_dist >= 2 {
                        shield_pushed_far += 1;
                    }
                }
            }
        }
        if !file_has_own_pawn {
            open_files_near_king += 1;
        }
    }

    // Count empty squares visible along king diagonals (captures Fool's Mate f2-f3 exposure).
    let open_diagonal_squares = sm_attacks::bishop_attacks(king_sq, occ) & !occ;
    let open_diag_count = open_diagonal_squares.count();

    let king_zone = sm_attacks::king_attacks(king_sq) | Bitboard::from_square(king_sq);
    let mut attacker_squares = Bitboard::EMPTY;
    for sq in king_zone {
        attacker_squares |= board.attacks_to(sq, opp, occ);
    }

    KingSafetyMetrics {
        king_square: Some(king_sq.to_string()),
        pawn_shield_count,
        shield_pushed_far,
        open_files_near_king,
        open_diagonal_squares: open_diag_count as u32,
        king_zone_attackers: attacker_squares.count() as u32,
    }
}

/// Computes isolated, doubled, backward, and passed pawns for `color`.
pub fn analyze_pawn_structure(board: &Board, color: Color) -> PawnStructureMetrics {
    let own_pawns = board.pawns() & board.by_color(color);
    let opp_pawns = board.pawns() & board.by_color(color.other());
    let step = forward_step(color);

    let mut per_file: [Vec<Rank>; 8] = Default::default();
    let mut opp_per_file: [Vec<Rank>; 8] = Default::default();
    for sq in own_pawns {
        per_file[sq.file() as usize].push(sq.rank());
    }
    for sq in opp_pawns {
        opp_per_file[sq.file() as usize].push(sq.rank());
    }

    let mut isolated = Vec::new();
    let mut doubled = Vec::new();
    let mut backward = Vec::new();
    let mut passed = Vec::new();

    for f in 0..8usize {
        if per_file[f].len() >= 2 {
            let mut ranks = per_file[f].clone();
            ranks.sort_by_key(|r| *r as i8 * step);
            for r in ranks {
                doubled.push(Square::from_coords(File::ALL[f], r));
            }
        }

        let adj_files: Vec<usize> = [f.checked_sub(1), if f < 7 { Some(f + 1) } else { None }]
            .into_iter()
            .flatten()
            .collect();

        for &r in &per_file[f] {
            let sq = Square::from_coords(File::ALL[f], r);
            let r_i = r as i8;

            let has_any_adj_own = adj_files.iter().any(|&af| !per_file[af].is_empty());
            if !has_any_adj_own {
                isolated.push(sq);
            } else {
                // Backward: at least one neighbor exists on an adjacent file, none are level or behind,
                // AND either an opponent pawn stands ahead on the same file or the advance square is
                // attacked by an opponent pawn.
                let has_support_level_or_behind = adj_files
                    .iter()
                    .any(|&af| per_file[af].iter().any(|&ar| (ar as i8 - r_i) * step <= 0));
                if !has_support_level_or_behind {
                    let opp_ahead_same_file = opp_per_file[f]
                        .iter()
                        .any(|&or| (or as i8 - r_i) * step > 0);
                    let stop_rank = r_i + step;
                    let stop_attacked_by_opp_pawn = if (0..=7).contains(&stop_rank) {
                        let stop_sq =
                            Square::from_coords(File::ALL[f], Rank::ALL[stop_rank as usize]);
                        !(sm_attacks::pawn_attacks(color, stop_sq) & opp_pawns).is_empty()
                    } else {
                        false
                    };
                    if opp_ahead_same_file || stop_attacked_by_opp_pawn {
                        backward.push(sq);
                    }
                }
            }

            // Passed: no opponent pawn ahead on the same or adjacent files.
            let mut blocked_by_opp = false;
            for check_f in std::iter::once(f).chain(adj_files.iter().copied()) {
                if opp_per_file[check_f]
                    .iter()
                    .any(|&or| (or as i8 - r_i) * step > 0)
                {
                    blocked_by_opp = true;
                    break;
                }
            }
            if !blocked_by_opp {
                passed.push(sq);
            }
        }
    }

    isolated.sort();
    doubled.sort();
    backward.sort();
    passed.sort();

    PawnStructureMetrics {
        isolated,
        doubled,
        backward,
        passed,
    }
}

/// Detects hanging pieces created or left en prise by `mv` (opponent SEE > 0 after `mv`).
pub fn detect_hanging_pieces(before_pos: &Chess, mv: Move) -> Vec<MotifCandidate> {
    let hanging = see_after_move_hanging(before_pos, mv);
    let mut out = Vec::new();
    for info in hanging {
        if info.raw_opponent_see <= 0 {
            continue;
        }
        // Only flag pre-existing hanging pieces if they remained vulnerable with no capture offset
        // or the moved piece itself is en prise.
        if info.net_opponent_gain <= 0 {
            continue;
        }
        let mut squares = Vec::new();
        if let Ok(sq) = info.square.parse::<Square>() {
            squares.push(sq);
        }
        if let Some(att) = &info.attacker_square
            && let Ok(asq) = att.parse::<Square>()
        {
            squares.push(asq);
        }
        let mut pieces = vec![info.piece.clone()];
        if let (Some(att_sq), Some(att_role)) = (&info.attacker_square, &info.attacker_role) {
            pieces.push(format!("{att_role}@{att_sq}"));
        }
        let summary = if info.is_moved_piece {
            format!(
                "Leaves {} on {} en prise (opponent wins ~{} pts by SEE).",
                info.role, info.square, info.net_opponent_gain
            )
        } else {
            format!(
                "Leaves {} on {} hanging (opponent wins ~{} pts by SEE).",
                info.role, info.square, info.net_opponent_gain
            )
        };
        out.push(MotifCandidate {
            tag: MotifTag::HangingPiece,
            squares,
            pieces,
            see_value: Some(-info.net_opponent_gain),
            mate_in: None,
            summary,
            structural_confirmed: false,
        });
    }
    out
}

/// Detects forks created by `mv` (`fork` plus piece-specific `<piece>_fork` tag).
pub fn detect_forks(before_pos: &Chess, mv: Move) -> Vec<MotifCandidate> {
    let mover = before_pos.turn();
    let opp = mover.other();
    let (_, dest) = move_origin_and_dest(mv);
    let mover_role = moved_role_after(mv);
    if mover_role == Role::King {
        return Vec::new();
    }

    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    let after_board = after_pos.board();

    // Ensure the forking piece cannot simply be captured for net material profit.
    let opp_see_on_dest = see_square_for_attacker(after_board, dest, opp);
    if opp_see_on_dest > 0 && !after_pos.is_checkmate() {
        return Vec::new();
    }

    let occ = after_board.occupied();
    let attacks_bb = piece_attacks(
        dest,
        shakmaty::Piece {
            color: mover,
            role: mover_role,
        },
        occ,
    );
    let mut targets: Vec<(Square, Role)> = Vec::new();

    for t_sq in attacks_bb & after_board.by_color(opp) {
        let Some(t_role) = after_board.role_at(t_sq) else {
            continue;
        };
        let is_valid_target = t_role == Role::King
            || material_value(t_role) > material_value(mover_role)
            || (t_role != Role::Pawn && see_square_for_attacker(after_board, t_sq, mover) > 0)
            || (mover_role == Role::Pawn
                && t_role == Role::Pawn
                && defenders_of(after_board, t_sq, opp).is_empty());
        if is_valid_target {
            targets.push((t_sq, t_role));
        }
    }

    if targets.len() < 2 {
        return Vec::new();
    }

    // Require at least one non-pawn target (king, minor, rook, or queen) so pawn-vs-two-pawns
    // doesn't trigger noisy fork tags.
    let has_major_or_minor_or_king = targets.iter().any(|(_, r)| *r != Role::Pawn);
    if !has_major_or_minor_or_king {
        return Vec::new();
    }

    targets.sort_by(|a, b| {
        tactical_value(b.1)
            .cmp(&tactical_value(a.1))
            .then(a.0.cmp(&b.0))
    });

    let mut squares = vec![dest];
    let mut pieces = vec![format_piece_square(
        shakmaty::Piece {
            color: mover,
            role: mover_role,
        },
        dest,
    )];
    let mut target_desc = Vec::new();
    for (t_sq, t_role) in &targets {
        squares.push(*t_sq);
        pieces.push(format_piece_square(
            shakmaty::Piece {
                color: opp,
                role: *t_role,
            },
            *t_sq,
        ));
        target_desc.push(format!("{} on {t_sq}", super::see::role_name(*t_role)));
    }

    let specific_tag = match mover_role {
        Role::Knight => Some(MotifTag::KnightFork),
        Role::Queen => Some(MotifTag::QueenFork),
        Role::Bishop => Some(MotifTag::BishopFork),
        Role::Rook => Some(MotifTag::RookFork),
        Role::Pawn => Some(MotifTag::PawnFork),
        Role::King => None,
    };

    let summary = format!(
        "{} on {} forks {}.",
        super::see::role_name(mover_role),
        dest,
        target_desc.join(", ")
    );

    let mut out = vec![MotifCandidate {
        tag: MotifTag::Fork,
        squares: squares.clone(),
        pieces: pieces.clone(),
        see_value: None,
        mate_in: None,
        summary: summary.clone(),
        structural_confirmed: false,
    }];
    if let Some(tag) = specific_tag {
        out.push(MotifCandidate {
            tag,
            squares,
            pieces,
            see_value: None,
            mate_in: None,
            summary,
            structural_confirmed: false,
        });
    }
    out
}

/// Finds squares where a piece of `mover` currently at `dest` would deliver checkmate on the
/// very next turn if the opponent passed (used for double-attack mate-threat detection).
fn mate_in_one_threats_from(after_pos: &Chess, mover: Color, dest: Square) -> Vec<Square> {
    if after_pos.is_check() {
        return Vec::new();
    }
    let mut setup = Setup::from_board_and_turn(after_pos.board().clone(), mover);
    let Ok(null_pos) = Chess::from_setup(setup.clone(), shakmaty::CastlingMode::Standard) else {
        // Fallback: keep castling rights from after_pos if valid.
        setup = after_pos.to_setup(shakmaty::EnPassantMode::Legal);
        setup.turn = mover;
        setup.ep_square = None;
        let Ok(p) = Chess::from_setup(setup, shakmaty::CastlingMode::Standard) else {
            return Vec::new();
        };
        return collect_mate_dests(&p, dest);
    };
    collect_mate_dests(&null_pos, dest)
}

fn collect_mate_dests(pos: &Chess, dest: Square) -> Vec<Square> {
    let mut mates = Vec::new();
    for m in pos.legal_moves() {
        if m.from() != Some(dest) {
            continue;
        }
        let mut test = pos.clone();
        test.play_unchecked(m);
        if test.is_checkmate() {
            mates.push(m.to());
        }
    }
    mates.sort();
    mates.dedup();
    mates
}

trait SetupExt {
    fn from_board_and_turn(board: Board, turn: Color) -> Setup;
}

impl SetupExt for Setup {
    fn from_board_and_turn(board: Board, turn: Color) -> Setup {
        Setup {
            board,
            promoted: Bitboard::EMPTY,
            pockets: None,
            turn,
            castling_rights: Bitboard::EMPTY,
            ep_square: None,
            remaining_checks: None,
            halfmoves: 0,
            fullmoves: std::num::NonZeroU32::new(1).unwrap_or(std::num::NonZeroU32::MIN),
        }
    }
}

/// Detects double attacks combining a mate-in-1 threat with a piece threat (or two distinct
/// mate-in-1 threats, or a moved-piece threat paired with a newly uncovered slider threat).
pub fn detect_double_attack(before_pos: &Chess, mv: Move) -> Vec<MotifCandidate> {
    let mover = before_pos.turn();
    let opp = mover.other();
    let (_, dest) = move_origin_and_dest(mv);
    let mover_role = moved_role_after(mv);
    if mover_role == Role::King {
        return Vec::new();
    }

    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    let after_board = after_pos.board();

    if after_pos.is_checkmate() {
        return Vec::new();
    }

    let opp_see_on_dest = see_square_for_attacker(after_board, dest, opp);
    if opp_see_on_dest > 0 {
        return Vec::new();
    }

    let mate_targets = mate_in_one_threats_from(&after_pos, mover, dest);
    let occ = after_board.occupied();
    let piece_targets: Vec<(Square, Role)> = piece_attacks(
        dest,
        shakmaty::Piece {
            color: mover,
            role: mover_role,
        },
        occ,
    )
    .into_iter()
    .filter_map(|sq| {
        if after_board.color_at(sq) != Some(opp) {
            return None;
        }
        let role = after_board.role_at(sq)?;
        if role == Role::Pawn {
            return None;
        }
        if role == Role::King
            || material_value(role) > material_value(mover_role)
            || see_square_for_attacker(after_board, sq, mover) > 0
        {
            Some((sq, role))
        } else {
            None
        }
    })
    .collect();

    if mate_targets.len() >= 2 || (!mate_targets.is_empty() && !piece_targets.is_empty()) {
        let mut squares = vec![dest];
        let mut pieces = vec![format_piece_square(
            shakmaty::Piece {
                color: mover,
                role: mover_role,
            },
            dest,
        )];
        let mut parts = Vec::new();
        for m_sq in &mate_targets {
            squares.push(*m_sq);
            parts.push(format!("mate on {m_sq}"));
        }
        for (p_sq, p_role) in &piece_targets {
            if !squares.contains(p_sq) {
                squares.push(*p_sq);
            }
            pieces.push(format_piece_square(
                shakmaty::Piece {
                    color: opp,
                    role: *p_role,
                },
                *p_sq,
            ));
            parts.push(format!("{} on {p_sq}", super::see::role_name(*p_role)));
        }
        return vec![MotifCandidate {
            tag: MotifTag::DoubleAttack,
            squares,
            pieces,
            see_value: None,
            mate_in: None,
            summary: format!(
                "{} on {} creates a double attack ({}).",
                super::see::role_name(mover_role),
                dest,
                parts.join(" and ")
            ),
            structural_confirmed: false,
        }];
    }

    // Check simultaneous moved-piece threat + newly discovered slider threat.
    let discovered = detect_discovered_attacks(before_pos, mv);
    if !discovered.is_empty() && !piece_targets.is_empty() {
        let mut squares = vec![dest];
        let mut pieces = vec![format_piece_square(
            shakmaty::Piece {
                color: mover,
                role: mover_role,
            },
            dest,
        )];
        for (p_sq, p_role) in &piece_targets {
            squares.push(*p_sq);
            pieces.push(format_piece_square(
                shakmaty::Piece {
                    color: opp,
                    role: *p_role,
                },
                *p_sq,
            ));
        }
        for d in &discovered {
            for &sq in &d.squares {
                if !squares.contains(&sq) {
                    squares.push(sq);
                }
            }
            for p in &d.pieces {
                if !pieces.contains(p) {
                    pieces.push(p.clone());
                }
            }
        }
        return vec![MotifCandidate {
            tag: MotifTag::DoubleAttack,
            squares,
            pieces,
            see_value: None,
            mate_in: None,
            summary: format!(
                "{} on {} creates a double attack with a discovered threat.",
                super::see::role_name(mover_role),
                dest
            ),
            structural_confirmed: false,
        }];
    }

    Vec::new()
}

/// Detects absolute and relative pins created by `mv` (`pin` plus `absolute_pin` / `relative_pin`).
pub fn detect_pins(before_pos: &Chess, mv: Move) -> Vec<MotifCandidate> {
    let mover = before_pos.turn();
    let opp = mover.other();
    let (_, dest) = move_origin_and_dest(mv);
    let mover_role = moved_role_after(mv);
    if !matches!(mover_role, Role::Bishop | Role::Rook | Role::Queen) {
        return Vec::new();
    }

    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    let after_board = after_pos.board();

    // Do not call a blunder hanging the pinning piece for profit a pin.
    if see_square_for_attacker(after_board, dest, opp) > 0 && !after_pos.is_checkmate() {
        return Vec::new();
    }

    let occ = after_board.occupied();
    let direct = piece_attacks(
        dest,
        shakmaty::Piece {
            color: mover,
            role: mover_role,
        },
        occ,
    );
    let mover_val = material_value(mover_role);
    let mut out = Vec::new();

    for front_sq in direct & after_board.by_color(opp) {
        let Some(front_role) = after_board.role_at(front_sq) else {
            continue;
        };
        if front_role == Role::King {
            continue;
        }
        let Some((back_sq, back_piece)) = first_piece_beyond(after_board, dest, front_sq) else {
            continue;
        };
        if back_piece.color != opp {
            continue;
        }

        let is_absolute = back_piece.role == Role::King;
        let front_val = material_value(front_role);
        let back_val = material_value(back_piece.role);
        let is_relative =
            !is_absolute && back_val > front_val && back_val > mover_val && back_val >= 5;

        if !is_absolute && !is_relative {
            continue;
        }

        let squares = vec![dest, front_sq, back_sq];
        let pieces = vec![
            format_piece_square(
                shakmaty::Piece {
                    color: mover,
                    role: mover_role,
                },
                dest,
            ),
            format_piece_square(
                shakmaty::Piece {
                    color: opp,
                    role: front_role,
                },
                front_sq,
            ),
            format_piece_square(back_piece, back_sq),
        ];
        let specific = if is_absolute {
            MotifTag::AbsolutePin
        } else {
            MotifTag::RelativePin
        };
        let kind_label = if is_absolute {
            "absolutely"
        } else {
            "relatively"
        };
        let summary = format!(
            "{} on {} {} pins {} on {} to {} on {}.",
            super::see::role_name(mover_role),
            dest,
            kind_label,
            super::see::role_name(front_role),
            front_sq,
            super::see::role_name(back_piece.role),
            back_sq
        );
        out.push(MotifCandidate {
            tag: MotifTag::Pin,
            squares: squares.clone(),
            pieces: pieces.clone(),
            see_value: None,
            mate_in: None,
            summary: summary.clone(),
            structural_confirmed: false,
        });
        out.push(MotifCandidate {
            tag: specific,
            squares,
            pieces,
            see_value: None,
            mate_in: None,
            summary,
            structural_confirmed: false,
        });
        break;
    }

    out
}

/// Detects skewers created by `mv` along orthogonal or diagonal slider lines.
pub fn detect_skewers(before_pos: &Chess, mv: Move) -> Vec<MotifCandidate> {
    let mover = before_pos.turn();
    let opp = mover.other();
    let (_, dest) = move_origin_and_dest(mv);
    let mover_role = moved_role_after(mv);
    if !matches!(mover_role, Role::Bishop | Role::Rook | Role::Queen) {
        return Vec::new();
    }

    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    let after_board = after_pos.board();

    if see_square_for_attacker(after_board, dest, opp) > 0 && !after_pos.is_checkmate() {
        return Vec::new();
    }

    let occ = after_board.occupied();
    let direct = piece_attacks(
        dest,
        shakmaty::Piece {
            color: mover,
            role: mover_role,
        },
        occ,
    );
    let mover_val = material_value(mover_role);
    let mut out = Vec::new();

    for front_sq in direct & after_board.by_color(opp) {
        let Some(front_role) = after_board.role_at(front_sq) else {
            continue;
        };
        if front_role == Role::Pawn {
            continue;
        }
        let Some((back_sq, back_piece)) = first_piece_beyond(after_board, dest, front_sq) else {
            continue;
        };
        if back_piece.color != opp || back_piece.role == Role::King {
            continue;
        }
        let is_equal_undefended_pair = front_role != Role::Pawn
            && back_piece.role != Role::Pawn
            && tactical_value(front_role) == tactical_value(back_piece.role)
            && see_square_for_attacker(after_board, front_sq, mover) > 0;
        if tactical_value(front_role) < tactical_value(back_piece.role)
            || (tactical_value(front_role) == tactical_value(back_piece.role)
                && !is_equal_undefended_pair)
        {
            continue;
        }
        // Front piece must be forced/motivated to move (king, higher value, or hanging).
        let front_threatened = front_role == Role::King
            || material_value(front_role) > mover_val
            || see_square_for_attacker(after_board, front_sq, mover) > 0;
        if !front_threatened {
            continue;
        }
        // Back piece must actually be vulnerable once the front piece steps aside.
        let mut without_front = after_board.clone();
        without_front.discard_piece_at(front_sq);
        let back_vulnerable = back_piece.role != Role::Pawn
            && (material_value(back_piece.role) > mover_val
                || see_square_for_attacker(&without_front, back_sq, mover) > 0);
        if !back_vulnerable {
            continue;
        }

        let squares = vec![dest, front_sq, back_sq];
        let pieces = vec![
            format_piece_square(
                shakmaty::Piece {
                    color: mover,
                    role: mover_role,
                },
                dest,
            ),
            format_piece_square(
                shakmaty::Piece {
                    color: opp,
                    role: front_role,
                },
                front_sq,
            ),
            format_piece_square(back_piece, back_sq),
        ];
        out.push(MotifCandidate {
            tag: MotifTag::Skewer,
            squares,
            pieces,
            see_value: None,
            mate_in: None,
            summary: format!(
                "{} on {} skewers {} on {} and {} on {}.",
                super::see::role_name(mover_role),
                dest,
                super::see::role_name(front_role),
                front_sq,
                super::see::role_name(back_piece.role),
                back_sq
            ),
            structural_confirmed: false,
        });
        break;
    }

    out
}

/// Detects discovered attacks, discovered checks, and double checks created by moving a piece off
/// a friendly slider's ray.
pub fn detect_discovered_attacks(before_pos: &Chess, mv: Move) -> Vec<MotifCandidate> {
    let mover = before_pos.turn();
    let opp = mover.other();
    let (Some(from), dest) = move_origin_and_dest(mv) else {
        return Vec::new();
    };
    if mv.is_castle() {
        return Vec::new();
    }

    let ep_sq = if mv.is_en_passant() {
        Some(Square::from_coords(dest.file(), from.rank()))
    } else {
        None
    };

    let before_board = before_pos.board();
    let before_occ = before_board.occupied();
    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    let after_board = after_pos.board();
    let after_occ = after_board.occupied();

    let opp_king = after_board.king_of(opp);
    let moved_role = moved_role_after(mv);
    let moved_gives_check = opp_king.is_some_and(|k| {
        piece_attacks(
            dest,
            shakmaty::Piece {
                color: mover,
                role: moved_role,
            },
            after_occ,
        )
        .contains(k)
    });

    let sliders = (after_board.bishops() | after_board.rooks() | after_board.queens())
        & after_board.by_color(mover)
        & !Bitboard::from_square(dest);

    let mut best_target: Option<(Square, Role, Square, Role)> = None;

    for s_sq in sliders {
        let Some(s_piece) = after_board.piece_at(s_sq) else {
            continue;
        };
        let prev_hits = piece_attacks(s_sq, s_piece, before_occ);
        let next_hits = piece_attacks(s_sq, s_piece, after_occ);
        let new_hits = next_hits & !prev_hits & after_board.by_color(opp);

        for t_sq in new_hits {
            let between = sm_attacks::between(s_sq, t_sq);
            let cleared_via_from = between.contains(from);
            let cleared_via_ep = ep_sq.is_some_and(|ep| between.contains(ep));
            if !cleared_via_from && !cleared_via_ep {
                continue;
            }
            let Some(t_role) = after_board.role_at(t_sq) else {
                continue;
            };
            let meaningful = t_role == Role::King
                || material_value(t_role) > material_value(s_piece.role)
                || (t_role != Role::Pawn && see_square_for_attacker(after_board, t_sq, mover) > 0);
            if !meaningful {
                continue;
            }
            if best_target
                .is_none_or(|(_, bt_r, _, _)| tactical_value(t_role) > tactical_value(bt_r))
            {
                best_target = Some((s_sq, s_piece.role, t_sq, t_role));
            }
        }
    }

    let Some((slider_sq, slider_role, target_sq, target_role)) = best_target else {
        return Vec::new();
    };

    let squares = vec![from, dest, slider_sq, target_sq];
    let pieces = vec![
        format_piece_square(
            shakmaty::Piece {
                color: mover,
                role: moved_role,
            },
            dest,
        ),
        format_piece_square(
            shakmaty::Piece {
                color: mover,
                role: slider_role,
            },
            slider_sq,
        ),
        format_piece_square(
            shakmaty::Piece {
                color: opp,
                role: target_role,
            },
            target_sq,
        ),
    ];

    let is_disc_check = target_role == Role::King;
    let is_double_check = is_disc_check && moved_gives_check;

    let mut out = vec![MotifCandidate {
        tag: MotifTag::DiscoveredAttack,
        squares: squares.clone(),
        pieces: pieces.clone(),
        see_value: None,
        mate_in: None,
        summary: format!(
            "Moving {} from {} to {} uncovers {} on {} attacking {} on {}.",
            super::see::role_name(mv.role()),
            from,
            dest,
            super::see::role_name(slider_role),
            slider_sq,
            super::see::role_name(target_role),
            target_sq
        ),
        structural_confirmed: false,
    }];

    if is_disc_check {
        out.push(MotifCandidate {
            tag: MotifTag::DiscoveredCheck,
            squares: squares.clone(),
            pieces: pieces.clone(),
            see_value: None,
            mate_in: None,
            summary: format!(
                "Discovered check from {} on {} against king on {}.",
                super::see::role_name(slider_role),
                slider_sq,
                target_sq
            ),
            structural_confirmed: false,
        });
    }
    if is_double_check {
        out.push(MotifCandidate {
            tag: MotifTag::DoubleCheck,
            squares,
            pieces,
            see_value: None,
            mate_in: None,
            summary: format!(
                "Double check from {} on {} and {} on {} against king on {}.",
                super::see::role_name(moved_role),
                dest,
                super::see::role_name(slider_role),
                slider_sq,
                target_sq
            ),
            structural_confirmed: false,
        });
    }

    out
}

/// Detects back-rank mate or threat against a boxed king along its home back rank.
///
/// If `pv_moves` is non-empty, checks whether checkmate occurs on the victim's back rank against
/// a boxed king within up to 8 plies. Also detects immediate back-rank checks by R/Q against a boxed king.
pub fn detect_back_rank(
    before_pos: &Chess,
    mv: Move,
    pv_moves: &[Move],
    victim: Color,
) -> Option<MotifCandidate> {
    let victim_back_rank = back_rank(victim);

    // First inspect the PV (up to 8 plies) for an actual back-rank checkmate against a boxed king.
    if !pv_moves.is_empty() {
        let mut pos = before_pos.clone();
        for (idx, &pmv) in pv_moves.iter().take(8).enumerate() {
            if !pos.is_legal(pmv) {
                break;
            }
            let mover = pos.turn();
            let (_, dest) = move_origin_and_dest(pmv);
            let moved_role = moved_role_after(pmv);
            pos.play_unchecked(pmv);
            if pos.is_checkmate()
                && mover != victim
                && dest.rank() == victim_back_rank
                && matches!(moved_role, Role::Rook | Role::Queen)
                && let Some(king_sq) = pos.board().king_of(victim)
                && king_sq.rank() == victim_back_rank
                && is_king_boxed_on_back_rank(pos.board(), victim)
            {
                let ply = idx + 1;
                let mate_moves = ply.div_ceil(2) as i32;
                let signed_mate = if mover == before_pos.turn() {
                    mate_moves
                } else {
                    -mate_moves
                };
                return Some(MotifCandidate {
                    tag: MotifTag::BackRank,
                    squares: vec![dest, king_sq],
                    pieces: vec![
                        format_piece_square(
                            shakmaty::Piece {
                                color: mover,
                                role: moved_role,
                            },
                            dest,
                        ),
                        format_piece_square(
                            shakmaty::Piece {
                                color: victim,
                                role: Role::King,
                            },
                            king_sq,
                        ),
                    ],
                    see_value: None,
                    mate_in: Some(signed_mate),
                    summary: format!(
                        "Back-rank mate delivered by {} on {} against boxed king on {}.",
                        super::see::role_name(moved_role),
                        dest,
                        king_sq
                    ),
                    structural_confirmed: false,
                });
            }
        }
    }

    // Immediate back-rank check by R/Q against a boxed king.
    let mut after_pos = before_pos.clone();
    if before_pos.is_legal(mv) {
        let mover = before_pos.turn();
        let (_, dest) = move_origin_and_dest(mv);
        let moved_role = moved_role_after(mv);
        after_pos.play_unchecked(mv);
        if mover != victim
            && after_pos.is_check()
            && dest.rank() == victim_back_rank
            && matches!(moved_role, Role::Rook | Role::Queen)
            && let Some(king_sq) = after_pos.board().king_of(victim)
            && king_sq.rank() == victim_back_rank
            && is_king_boxed_on_back_rank(after_pos.board(), victim)
        {
            return Some(MotifCandidate {
                tag: MotifTag::BackRank,
                squares: vec![dest, king_sq],
                pieces: vec![
                    format_piece_square(
                        shakmaty::Piece {
                            color: mover,
                            role: moved_role,
                        },
                        dest,
                    ),
                    format_piece_square(
                        shakmaty::Piece {
                            color: victim,
                            role: Role::King,
                        },
                        king_sq,
                    ),
                ],
                see_value: None,
                mate_in: if after_pos.is_checkmate() {
                    Some(1)
                } else {
                    None
                },
                summary: format!(
                    "Back-rank check by {} on {} against boxed king on {}.",
                    super::see::role_name(moved_role),
                    dest,
                    king_sq
                ),
                structural_confirmed: false,
            });
        }
    }

    None
}

/// Detects smothered mate delivered by a knight within the PV (up to 8 plies).
pub fn detect_smothered_mate(before_pos: &Chess, pv_moves: &[Move]) -> Option<MotifCandidate> {
    let mut pos = before_pos.clone();
    for (idx, &pmv) in pv_moves.iter().take(8).enumerate() {
        if !pos.is_legal(pmv) {
            break;
        }
        let mover = pos.turn();
        let victim = mover.other();
        let (_, dest) = move_origin_and_dest(pmv);
        let moved_role = moved_role_after(pmv);
        pos.play_unchecked(pmv);
        if pos.is_checkmate()
            && moved_role == Role::Knight
            && let Some(king_sq) = pos.board().king_of(victim)
        {
            let adj = sm_attacks::king_attacks(king_sq);
            let all_blocked_by_own = adj
                .into_iter()
                .all(|sq| pos.board().color_at(sq) == Some(victim));
            if all_blocked_by_own {
                let mate_moves = (idx + 1).div_ceil(2) as i32;
                let signed = if mover == before_pos.turn() {
                    mate_moves
                } else {
                    -mate_moves
                };
                return Some(MotifCandidate {
                    tag: MotifTag::SmotheredMate,
                    squares: vec![dest, king_sq],
                    pieces: vec![
                        format_piece_square(
                            shakmaty::Piece {
                                color: mover,
                                role: Role::Knight,
                            },
                            dest,
                        ),
                        format_piece_square(
                            shakmaty::Piece {
                                color: victim,
                                role: Role::King,
                            },
                            king_sq,
                        ),
                    ],
                    see_value: None,
                    mate_in: Some(signed),
                    summary: format!(
                        "Smothered mate delivered by knight on {} against boxed king on {}.",
                        dest, king_sq
                    ),
                    structural_confirmed: false,
                });
            }
        }
    }
    None
}

/// Detects the classic Greek Gift bishop sacrifice (`Bxh7+` / `Bxh2+` taking a pawn next to a
/// castled king with negative immediate SEE).
pub fn detect_greek_gift(before_pos: &Chess, mv: Move) -> Option<MotifCandidate> {
    let mover = before_pos.turn();
    let opp = mover.other();
    if mv.role() != Role::Bishop || mv.capture() != Some(Role::Pawn) {
        return None;
    }
    let (_, dest) = move_origin_and_dest(mv);
    let expected_sq = match opp {
        Color::Black => Square::H7,
        Color::White => Square::H2,
    };
    let expected_king_sq = match opp {
        Color::Black => Square::G8,
        Color::White => Square::G1,
    };
    if dest != expected_sq || before_pos.board().king_of(opp) != Some(expected_king_sq) {
        return None;
    }
    let see = see_capture(before_pos, mv);
    if see > -2 {
        return None;
    }
    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    if !after_pos.is_check() {
        return None;
    }
    Some(MotifCandidate {
        tag: MotifTag::GreekGift,
        squares: vec![dest, expected_king_sq],
        pieces: vec![
            format_piece_square(
                shakmaty::Piece {
                    color: mover,
                    role: Role::Bishop,
                },
                dest,
            ),
            format_piece_square(
                shakmaty::Piece {
                    color: opp,
                    role: Role::King,
                },
                expected_king_sq,
            ),
        ],
        see_value: Some(see),
        mate_in: None,
        summary: format!(
            "Greek Gift bishop sacrifice on {} stripping the king's pawn shelter.",
            dest
        ),
        structural_confirmed: false,
    })
}

/// Detects deflection when a forcing move lures an opponent piece away from blocking or defending
/// the square where the mover delivers checkmate on ply 3.
pub fn detect_deflection(before_pos: &Chess, pv_moves: &[Move]) -> Option<MotifCandidate> {
    if pv_moves.len() < 3 {
        return None;
    }
    let m0 = pv_moves[0];
    let m1 = pv_moves[1];
    let m2 = pv_moves[2];
    if !before_pos.is_legal(m0) {
        return None;
    }
    let mut pos1 = before_pos.clone();
    pos1.play_unchecked(m0);
    if !pos1.is_legal(m1) {
        return None;
    }
    let (Some(deflect_from), deflect_to) = move_origin_and_dest(m1) else {
        return None;
    };
    let (_, m0_dest) = move_origin_and_dest(m0);
    if deflect_to != m0_dest {
        return None;
    }
    let mut pos2 = pos1.clone();
    pos2.play_unchecked(m1);
    if !pos2.is_legal(m2) {
        return None;
    }
    let (Some(m2_from), m2_dest) = move_origin_and_dest(m2) else {
        return None;
    };
    let mut pos3 = pos2.clone();
    pos3.play_unchecked(m2);
    if !pos3.is_checkmate() {
        return None;
    }

    let mover = before_pos.turn();
    let opp = mover.other();
    let opp_deflected_role = pos1.board().role_at(deflect_from)?;
    let blocked_line = sm_attacks::between(m2_from, m2_dest).contains(deflect_from);
    let guarded_dest_before = pos1
        .board()
        .attacks_to(m2_dest, opp, pos1.board().occupied())
        .contains(deflect_from);
    let guarded_dest_after = pos2
        .board()
        .attacks_to(m2_dest, opp, pos2.board().occupied())
        .contains(deflect_to);
    if blocked_line || (guarded_dest_before && !guarded_dest_after) {
        return Some(MotifCandidate {
            tag: MotifTag::Deflection,
            squares: vec![m0_dest, deflect_from, m2_dest],
            pieces: vec![
                format_piece_square(
                    shakmaty::Piece {
                        color: mover,
                        role: moved_role_after(m0),
                    },
                    m0_dest,
                ),
                format_piece_square(
                    shakmaty::Piece {
                        color: opp,
                        role: opp_deflected_role,
                    },
                    deflect_from,
                ),
            ],
            see_value: Some(see_capture(before_pos, m0)),
            mate_in: Some(2),
            summary: format!(
                "Deflects {} off {} to allow mate on {}.",
                super::see::role_name(opp_deflected_role),
                deflect_from,
                m2_dest
            ),
            structural_confirmed: false,
        });
    }
    None
}

/// Detects missed capture per Part 5.7: best move captures with positive SEE while played does not
/// achieve the same SEE capture gain.
pub fn detect_missed_capture(
    before_pos: &Chess,
    best_mv: Move,
    played_mv: Move,
) -> Option<MotifCandidate> {
    if !best_mv.is_capture() {
        return None;
    }
    let best_see = see_capture(before_pos, best_mv);
    if best_see <= 0 {
        return None;
    }
    let played_see = if played_mv.is_capture() {
        see_capture(before_pos, played_mv)
    } else {
        0
    };
    if played_see >= best_see {
        return None;
    }
    let (_, dest) = move_origin_and_dest(best_mv);
    let captured_role = best_mv.capture()?;
    let mover = before_pos.turn();
    Some(MotifCandidate {
        tag: MotifTag::MissedCapture,
        squares: vec![dest],
        pieces: vec![
            format_piece_square(
                shakmaty::Piece {
                    color: mover,
                    role: best_mv.role(),
                },
                dest,
            ),
            format_piece_square(
                shakmaty::Piece {
                    color: mover.other(),
                    role: captured_role,
                },
                dest,
            ),
        ],
        see_value: Some(best_see),
        mate_in: None,
        summary: format!(
            "Missed capturing {} on {} (SEE +{}).",
            super::see::role_name(captured_role),
            dest,
            best_see
        ),
        structural_confirmed: false,
    })
}

/// Detects missed defence per Part 5.7: the played line allows an opponent mate or winning capture
/// threat that the best move neutralizes.
pub fn detect_missed_defence(
    before_pos: &Chess,
    best_mv: Move,
    played_mv: Move,
    best_pv: &[Move],
    played_pv: &[Move],
    best_mate_mover: Option<i32>,
    played_mate_mover: Option<i32>,
) -> Option<MotifCandidate> {
    let mover = before_pos.turn();
    let opp = mover.other();

    // Case 1: Played line allows forced mate, best move prevents it.
    let played_allows_mate =
        played_mate_mover.is_some_and(|m| m < 0) || pv_ends_in_mate_for(before_pos, played_pv, opp);
    let best_avoids_mate =
        !best_mate_mover.is_some_and(|m| m < 0) && !pv_ends_in_mate_for(before_pos, best_pv, opp);
    if played_allows_mate && best_avoids_mate {
        let threat_sq = played_pv
            .get(1)
            .map(|m| move_origin_and_dest(*m).1)
            .unwrap_or_else(|| move_origin_and_dest(played_mv).1);
        return Some(MotifCandidate {
            tag: MotifTag::MissedDefence,
            squares: vec![move_origin_and_dest(best_mv).1, threat_sq],
            pieces: Vec::new(),
            see_value: None,
            mate_in: played_mate_mover,
            summary: format!(
                "Missed defensive move stopping opponent's mate threat near {threat_sq}."
            ),
            structural_confirmed: true,
        });
    }

    // Case 2: Opponent's immediate reply in played PV captures a piece with positive SEE,
    // and best_mv stops that same threat (moves piece, defends it, captures attacker, or blocks).
    if played_pv.len() < 2 {
        return None;
    }
    let opp_reply = played_pv[1];
    if !opp_reply.is_capture() {
        return None;
    }
    let mut after_played = before_pos.clone();
    if !after_played.is_legal(played_mv) {
        return None;
    }
    after_played.play_unchecked(played_mv);
    if !after_played.is_legal(opp_reply) {
        return None;
    }
    let opp_see = see_capture(&after_played, opp_reply);
    if opp_see <= 0 {
        return None;
    }
    let (_, target_sq) = move_origin_and_dest(opp_reply);
    let threatened_role = opp_reply.capture()?;

    let mut after_best = before_pos.clone();
    if !after_best.is_legal(best_mv) {
        return None;
    }
    after_best.play_unchecked(best_mv);
    let still_hanging_same_sq = after_best.board().piece_at(target_sq).is_some_and(|p| {
        p.color == mover
            && p.role == threatened_role
            && see_square_for_attacker(after_best.board(), target_sq, opp) >= opp_see
    });
    if still_hanging_same_sq {
        return None;
    }

    Some(MotifCandidate {
        tag: MotifTag::MissedDefence,
        squares: vec![move_origin_and_dest(best_mv).1, target_sq],
        pieces: vec![format_piece_square(
            shakmaty::Piece {
                color: mover,
                role: threatened_role,
            },
            target_sq,
        )],
        see_value: Some(opp_see),
        mate_in: None,
        summary: format!(
            "Missed defending {} on {} against opponent's winning capture threat.",
            super::see::role_name(threatened_role),
            target_sq
        ),
        structural_confirmed: false,
    })
}

fn pv_ends_in_mate_for(before_pos: &Chess, pv: &[Move], target_winner: Color) -> bool {
    let mut pos = before_pos.clone();
    for &mv in pv.iter().take(8) {
        if !pos.is_legal(mv) {
            break;
        }
        let mover = pos.turn();
        pos.play_unchecked(mv);
        if pos.is_checkmate() {
            return mover == target_winner;
        }
    }
    false
}

/// Detects weakening of the mover's own king safety by `mv` (pawn shield, pushed shield pawns,
/// open files/diagonals near king, king-zone attackers).
pub fn detect_king_safety(
    before_pos: &Chess,
    mv: Move,
    loss: Option<f64>,
) -> Option<(MotifCandidate, KingSafetyDelta)> {
    let mover = before_pos.turn();
    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);

    let before = analyze_king_safety(before_pos.board(), mover);
    let after = analyze_king_safety(after_pos.board(), mover);
    let delta = KingSafetyDelta {
        shield_lost: before.pawn_shield_count as i32 - after.pawn_shield_count as i32,
        pushed_far_gained: after.shield_pushed_far as i32 - before.shield_pushed_far as i32,
        open_files_gained: after.open_files_near_king as i32 - before.open_files_near_king as i32,
        diagonal_squares_gained: after.open_diagonal_squares as i32
            - before.open_diagonal_squares as i32,
        zone_attackers_gained: after.king_zone_attackers as i32 - before.king_zone_attackers as i32,
        before,
        after,
    };

    if !delta.worsened() {
        return None;
    }

    let (_, dest) = move_origin_and_dest(mv);
    // Require a meaningful worsening (not simply stepping the king around in an endgame with no queens).
    let endgame_quiet_king = is_endgame_board(before_pos.board()) && mv.role() == Role::King;
    if endgame_quiet_king && delta.zone_attackers_gained <= 0 {
        return None;
    }

    let mut squares = vec![dest];
    if let Some(ksq) = before_pos.board().king_of(mover)
        && !squares.contains(&ksq)
    {
        squares.push(ksq);
    }
    let mut reasons = Vec::new();
    if delta.shield_lost > 0 {
        reasons.push(format!("pawn shield -{}", delta.shield_lost));
    }
    if delta.pushed_far_gained > 0 {
        reasons.push("shield pawn pushed far".to_string());
    }
    if delta.open_files_gained > 0 {
        reasons.push(format!("open files +{}", delta.open_files_gained));
    }
    if delta.diagonal_squares_gained >= 2 {
        reasons.push("opens diagonal near king".to_string());
    }
    if delta.zone_attackers_gained > 0 {
        reasons.push(format!(
            "attackers in king zone +{}",
            delta.zone_attackers_gained
        ));
    }

    let significant_loss = loss.is_some_and(|l| l >= 0.05);
    Some((
        MotifCandidate {
            tag: MotifTag::KingSafety,
            squares,
            pieces: Vec::new(),
            see_value: None,
            mate_in: None,
            summary: format!("Weakens king safety ({}).", reasons.join(", ")),
            structural_confirmed: significant_loss,
        },
        delta,
    ))
}

/// Detects attacks that directly strip the **opponent** king's pawn shelter and open a file near
/// the king with check or added attackers (e.g. Greek Gift `Bxh7+`).
pub fn detect_opponent_king_safety_damage(
    before_pos: &Chess,
    mv: Move,
) -> Option<(MotifCandidate, KingSafetyDelta)> {
    let opp = before_pos.turn().other();
    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);

    let before = analyze_king_safety(before_pos.board(), opp);
    let after = analyze_king_safety(after_pos.board(), opp);
    let delta = KingSafetyDelta {
        shield_lost: before.pawn_shield_count as i32 - after.pawn_shield_count as i32,
        pushed_far_gained: after.shield_pushed_far as i32 - before.shield_pushed_far as i32,
        open_files_gained: after.open_files_near_king as i32 - before.open_files_near_king as i32,
        diagonal_squares_gained: after.open_diagonal_squares as i32
            - before.open_diagonal_squares as i32,
        zone_attackers_gained: after.king_zone_attackers as i32 - before.king_zone_attackers as i32,
        before,
        after,
    };

    if !(delta.shield_lost > 0
        && delta.open_files_gained > 0
        && (after_pos.is_check() || delta.zone_attackers_gained > 0))
    {
        return None;
    }

    let (_, dest) = move_origin_and_dest(mv);
    let mut squares = vec![dest];
    if let Some(ksq) = before_pos.board().king_of(opp)
        && !squares.contains(&ksq)
    {
        squares.push(ksq);
    }

    Some((
        MotifCandidate {
            tag: MotifTag::KingSafety,
            squares,
            pieces: Vec::new(),
            see_value: None,
            mate_in: None,
            summary: format!(
                "Damages opponent king safety (pawn shield -{}, open files +{}).",
                delta.shield_lost, delta.open_files_gained
            ),
            structural_confirmed: true,
        },
        delta,
    ))
}

/// Detects new isolated, doubled, backward pawns created by `mv` (or after an immediate recapture
/// in `played_pv`), new passed pawns granted to the opponent, or an existing opponent passed pawn
/// ignored while it marches forward in `played_pv`.
pub fn detect_pawn_structure(
    before_pos: &Chess,
    mv: Move,
    played_pv: &[Move],
    loss: Option<f64>,
) -> Vec<MotifCandidate> {
    let mover = before_pos.turn();
    let opp = mover.other();
    let before_own = analyze_pawn_structure(before_pos.board(), mover);
    let before_opp = analyze_pawn_structure(before_pos.board(), opp);

    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    let after_own_1 = analyze_pawn_structure(after_pos.board(), mover);
    let after_opp_1 = analyze_pawn_structure(after_pos.board(), opp);

    // Also inspect the board right after an immediate recapture on ply 2 (e.g. e3e4 dxe4 isolating d4).
    let (after_own_2, after_opp_2) = if played_pv.len() >= 2 && after_pos.is_legal(played_pv[1]) {
        let m1 = played_pv[1];
        if m1.is_capture() {
            let mut p2 = after_pos.clone();
            p2.play_unchecked(m1);
            (
                Some(analyze_pawn_structure(p2.board(), mover)),
                Some(analyze_pawn_structure(p2.board(), opp)),
            )
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let own_cmp = after_own_2.as_ref().unwrap_or(&after_own_1);
    let opp_cmp = after_opp_2.as_ref().unwrap_or(&after_opp_1);

    let new_isolated: Vec<Square> = own_cmp
        .isolated
        .iter()
        .copied()
        .filter(|sq| !before_own.isolated.contains(sq))
        .collect();
    let new_doubled: Vec<Square> = own_cmp
        .doubled
        .iter()
        .copied()
        .filter(|sq| !before_own.doubled.contains(sq))
        .collect();
    let new_backward: Vec<Square> = own_cmp
        .backward
        .iter()
        .copied()
        .filter(|sq| !before_own.backward.contains(sq))
        .collect();
    let new_opp_passed: Vec<Square> = opp_cmp
        .passed
        .iter()
        .copied()
        .filter(|sq| !before_opp.passed.contains(sq))
        .collect();

    let mut details = Vec::new();
    let mut squares = Vec::new();

    if !new_isolated.is_empty() {
        details.push(format!(
            "new isolated pawn(s): {}",
            join_squares(&new_isolated)
        ));
        squares.extend(new_isolated);
    }
    if !new_doubled.is_empty() {
        details.push(format!(
            "new doubled pawn(s): {}",
            join_squares(&new_doubled)
        ));
        squares.extend(new_doubled);
    }
    if !new_backward.is_empty() {
        details.push(format!(
            "new backward pawn(s): {}",
            join_squares(&new_backward)
        ));
        squares.extend(new_backward);
    }
    if !new_opp_passed.is_empty() {
        details.push(format!(
            "grants opponent passed pawn(s): {}",
            join_squares(&new_opp_passed)
        ));
        squares.extend(new_opp_passed);
    }

    // Check whether an existing opponent passed pawn advances >= 2 ranks (or promotes) in played_pv
    // while `mv` ignored it.
    if details.is_empty() && !before_opp.passed.is_empty() && played_pv.len() >= 4 {
        let opp_step = forward_step(opp);
        for &pp_sq in &before_opp.passed {
            let mut cur_pos = before_pos.clone();
            let mut tracked_sq = pp_sq;
            let mut promoted = false;
            for &pmv in played_pv.iter().take(8) {
                if !cur_pos.is_legal(pmv) {
                    break;
                }
                let turn = cur_pos.turn();
                if turn == opp && pmv.from() == Some(tracked_sq) {
                    tracked_sq = pmv.to();
                    if pmv.is_promotion() {
                        promoted = true;
                    }
                }
                cur_pos.play_unchecked(pmv);
            }
            let advance = (tracked_sq.rank() as i8 - pp_sq.rank() as i8) * opp_step;
            if advance >= 2 || promoted {
                details.push(format!(
                    "opponent passed pawn advances from {pp_sq} to {tracked_sq}"
                ));
                squares.push(pp_sq);
                if tracked_sq != pp_sq {
                    squares.push(tracked_sq);
                }
                break;
            }
        }
    }

    if details.is_empty() {
        return Vec::new();
    }

    squares.sort();
    squares.dedup();
    let significant_loss = loss.is_some_and(|l| l >= 0.05);
    vec![MotifCandidate {
        tag: MotifTag::PawnStructure,
        squares,
        pieces: Vec::new(),
        see_value: None,
        mate_in: None,
        summary: format!("Pawn structure issue: {}.", details.join("; ")),
        structural_confirmed: significant_loss,
    }]
}

fn join_squares(squares: &[Square]) -> String {
    squares
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Detects bad exchanges: losing capture sequences (SEE < 0 with non-trivial loss) or equal
/// trades entering a clearly worse endgame (`loss >= 0.10`).
pub fn detect_bad_exchange(
    before_pos: &Chess,
    mv: Move,
    loss: Option<f64>,
) -> Option<MotifCandidate> {
    if !mv.is_capture() {
        return None;
    }
    let see = see_capture(before_pos, mv);
    let (_, dest) = move_origin_and_dest(mv);
    let significant_loss = loss.unwrap_or(0.0);

    // Do not misclassify sound sacrifices (e.g. Greek Gift Bxh7+ with loss <= 0.05) as bad exchanges.
    if loss.is_some_and(|l| l <= 0.05) {
        return None;
    }

    if see < 0 {
        return Some(MotifCandidate {
            tag: MotifTag::BadExchange,
            squares: vec![dest],
            pieces: vec![format_piece_square(
                shakmaty::Piece {
                    color: before_pos.turn(),
                    role: mv.role(),
                },
                dest,
            )],
            see_value: Some(see),
            mate_in: None,
            summary: format!("Losing capture sequence on {dest} (SEE {see})."),
            structural_confirmed: false,
        });
    }

    // Equal piece trade entering a clearly worse endgame.
    let mut after_pos = before_pos.clone();
    after_pos.play_unchecked(mv);
    let traded_major_or_minor = mv.capture().is_some_and(|r| r != Role::Pawn);
    if see == 0
        && traded_major_or_minor
        && significant_loss >= 0.10
        && is_endgame_board(after_pos.board())
    {
        return Some(MotifCandidate {
            tag: MotifTag::BadExchange,
            squares: vec![dest],
            pieces: vec![format_piece_square(
                shakmaty::Piece {
                    color: before_pos.turn(),
                    role: mv.role(),
                },
                dest,
            )],
            see_value: Some(0),
            mate_in: None,
            summary: format!(
                "Unfavourable exchange on {dest} entering a worse endgame (loss {:.2}).",
                significant_loss
            ),
            structural_confirmed: true,
        });
    }

    None
}

/// Detects endgame errors in endgame-phase positions (`loss >= 0.05` or Syzygy WDL drop).
pub fn detect_endgame_error(
    before_pos: &Chess,
    mv: Move,
    loss: Option<f64>,
    tb_wdl_before: Option<i8>,
    tb_wdl_after: Option<i8>,
) -> Option<MotifCandidate> {
    if !is_endgame_board(before_pos.board()) {
        return None;
    }
    let wdl_worsened = match (tb_wdl_before, tb_wdl_after) {
        (Some(b), Some(a)) => a < b,
        _ => false,
    };
    let loss_val = loss.unwrap_or(0.0);
    if !wdl_worsened && loss_val < 0.05 {
        return None;
    }
    let (_, dest) = move_origin_and_dest(mv);
    let summary = if let (Some(b), Some(a)) = (tb_wdl_before, tb_wdl_after) {
        format!("Endgame error on {dest}: tablebase WDL dropped from {b} to {a}.")
    } else {
        format!("Endgame error on {dest} (loss {:.2}).", loss_val)
    };
    Some(MotifCandidate {
        tag: MotifTag::EndgameError,
        squares: vec![dest],
        pieces: Vec::new(),
        see_value: None,
        mate_in: None,
        summary,
        structural_confirmed: wdl_worsened || loss_val >= 0.05,
    })
}

/// Detects positional inaccuracies: significant eval loss with no material or mate change in the line.
pub fn detect_positional_inaccuracy(
    mv: Move,
    loss: Option<f64>,
    has_material_or_mate_delta: bool,
    has_confirmed_tactic: bool,
) -> Option<MotifCandidate> {
    let loss_val = loss?;
    if loss_val < 0.05 || has_material_or_mate_delta || has_confirmed_tactic {
        return None;
    }
    let (_, dest) = move_origin_and_dest(mv);
    Some(MotifCandidate {
        tag: MotifTag::PositionalInaccuracy,
        squares: vec![dest],
        pieces: Vec::new(),
        see_value: None,
        mate_in: None,
        summary: format!(
            "Positional loss ({:.2}) with no immediate material or mate swing in the line.",
            loss_val
        ),
        structural_confirmed: true,
    })
}
