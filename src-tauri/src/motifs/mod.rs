// SPDX-License-Identifier: GPL-3.0-or-later

//! Tactical & positional motif detection toolkit and PV consequence verifier (Part 5.7, Phase 6.4).
//!
//! Enforces `ADR-013` separation between `missed` (detectors run on best line) and `allowed`
//! (detectors run on played line), and attaches tactical tags as `confirmed` **only** when the
//! engine PV (up to 8 plies, using quiet-position material counting) verifies the consequence.

pub mod attacks;
pub mod detectors;
pub mod see;

use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, Move, Position};
use thiserror::Error;

pub use attacks::{
    KING_TACTICAL_VALUE, attackers_to, defenders_of, first_piece_beyond, is_absolutely_pinned,
    is_endgame_board, is_king_boxed_on_back_rank, is_piece_defended, legal_attackers_to_in_pos,
    material_balance, material_side, material_value, phase_points, pinned_pieces, tactical_value,
    xray_attackers_to,
};
pub use detectors::{
    KingSafetyDelta, KingSafetyMetrics, MotifCandidate, MotifConfidence, MotifDirection, MotifTag,
    PawnStructureMetrics, analyze_king_safety, analyze_pawn_structure,
};
pub use see::{
    HangingPieceInfo, REAL_SACRIFICE_MIN_NET, SacrificeAnalysis, is_real_sacrifice,
    see_after_move_hanging, see_capture, see_capture_with_options, see_square_for_attacker,
};

/// Maximum PV verification horizon specified by `docs/SPEC.md` Part 5.7.
pub const MAX_PV_PLIES: usize = 8;

/// Maximum capture quiescence depth used to count material at a quiet position after the PV.
const QUIESCE_MAX_DEPTH: u8 = 4;

/// Typed errors returned when parsing FENs, UCI moves, or serializing motif evidence.
#[derive(Debug, Error)]
pub enum MotifError {
    #[error("invalid FEN '{fen}': {reason}")]
    InvalidFen { fen: String, reason: String },
    #[error("invalid UCI move '{uci}': {reason}")]
    InvalidUci { uci: String, reason: String },
    #[error("illegal move '{uci}' in position '{fen}'")]
    IllegalMove { uci: String, fen: String },
    #[error("failed to serialize motif evidence: {0}")]
    Serialization(#[from] serde_json::Error),
}

/// Mover-perspective evaluation input for motif verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotifEval {
    /// Centipawns from the side-to-move's perspective (mutually exclusive with `mate`).
    pub cp: Option<i32>,
    /// Moves to mate from the side-to-move's perspective (positive = mover mates).
    pub mate: Option<i32>,
}

impl MotifEval {
    /// Computes expected score using Lichess's published curve (`docs/SPEC.md` Part 5.2).
    pub fn expected_score(self) -> f64 {
        if let Some(mate) = self.mate {
            return if mate > 0 { 1.0 } else { 0.0 };
        }
        let cp = self.cp.unwrap_or(0).clamp(-1000, 1000) as f64;
        1.0 / (1.0 + (-0.003_682_08 * cp).exp())
    }
}

/// Structured evidence payload persisted to `motifs.evidence_json` (`ADR-013`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotifEvidence {
    pub squares: Vec<String>,
    pub pieces: Vec<String>,
    pub pv_uci: Vec<String>,
    pub pv_san: Vec<String>,
    /// Mover-perspective quiet-position material delta over the verified PV.
    pub material_delta: i32,
    /// Moves to mate from the mover's perspective when mate occurs in the PV or eval.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mate_in: Option<i32>,
    /// Relevant SEE value when SEE contributed to the detection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub see_value: Option<i32>,
    pub confidence: MotifConfidence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<MotifDirection>,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tb_wdl_before: Option<i8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tb_wdl_after: Option<i8>,
}

/// Complete motif record ready for DB storage (`motifs` table) and downstream explanation/stats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotifRecord {
    pub tag: MotifTag,
    pub direction: Option<MotifDirection>,
    pub confidence: MotifConfidence,
    pub evidence: MotifEvidence,
}

impl MotifRecord {
    /// Returns `true` if this record is eligible to feed aggregate statistics (`confirmed` only).
    #[inline]
    pub const fn is_stat_eligible(&self) -> bool {
        matches!(self.confidence, MotifConfidence::Confirmed)
    }

    /// Serializes [`Self::evidence`] deterministically as compact JSON.
    pub fn evidence_json(&self) -> Result<String, MotifError> {
        Ok(serde_json::to_string(&self.evidence)?)
    }
}

/// Outcome of verifying a PV (up to 8 plies) from a starting position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PvOutcome {
    pub pv_uci: Vec<String>,
    pub pv_san: Vec<String>,
    /// Quiet-position material delta from `before_pos.turn()`'s perspective.
    pub quiet_material_delta: i32,
    /// Positive if `before_pos.turn()` mates within the PV; negative if opponent mates.
    pub mate_in_mover: Option<i32>,
    /// True if either side delivers stalemate within the PV.
    pub stalemate: bool,
}

/// Full input to [`analyze_move_pair`].
#[derive(Debug, Clone)]
pub struct MotifAnalysisInput {
    pub fen: String,
    pub played_move_uci: String,
    pub best_move_uci: String,
    pub played_pv_uci: Vec<String>,
    pub best_pv_uci: Vec<String>,
    pub best_eval: Option<MotifEval>,
    pub played_eval: Option<MotifEval>,
    pub loss: Option<f64>,
    pub tb_wdl_before: Option<i8>,
    pub tb_wdl_after: Option<i8>,
    pub max_pv_plies: usize,
}

impl MotifAnalysisInput {
    /// Convenience constructor with default 8-ply PV horizon and no tablebase data.
    pub fn new(
        fen: impl Into<String>,
        played_move_uci: impl Into<String>,
        best_move_uci: impl Into<String>,
        played_pv_uci: Vec<String>,
        best_pv_uci: Vec<String>,
    ) -> Self {
        Self {
            fen: fen.into(),
            played_move_uci: played_move_uci.into(),
            best_move_uci: best_move_uci.into(),
            played_pv_uci,
            best_pv_uci,
            best_eval: None,
            played_eval: None,
            loss: None,
            tb_wdl_before: None,
            tb_wdl_after: None,
            max_pv_plies: MAX_PV_PLIES,
        }
    }
}

/// Parses a FEN string into a standard `shakmaty::Chess` position without panicking.
pub fn parse_fen(fen: &str) -> Result<Chess, MotifError> {
    let parsed = Fen::from_ascii(fen.as_bytes()).map_err(|err| MotifError::InvalidFen {
        fen: fen.to_string(),
        reason: err.to_string(),
    })?;
    parsed
        .into_position(CastlingMode::Standard)
        .map_err(|err| MotifError::InvalidFen {
            fen: fen.to_string(),
            reason: err.to_string(),
        })
}

/// Parses a UCI move and validates legality in `pos`.
pub fn parse_legal_move(pos: &Chess, fen_label: &str, uci: &str) -> Result<Move, MotifError> {
    let parsed = UciMove::from_ascii(uci.as_bytes()).map_err(|err| MotifError::InvalidUci {
        uci: uci.to_string(),
        reason: err.to_string(),
    })?;
    parsed.to_move(pos).map_err(|_| MotifError::IllegalMove {
        uci: uci.to_string(),
        fen: fen_label.to_string(),
    })
}

/// Parses up to `max_plies` (clamped to [`MAX_PV_PLIES`]) legal UCI moves along a PV.
/// Stops cleanly if an illegal or unparseable trailing token appears.
pub fn parse_pv_moves(pos: &Chess, pv_uci: &[String], max_plies: usize) -> Vec<Move> {
    let limit = max_plies.min(MAX_PV_PLIES);
    let mut cur = pos.clone();
    let mut out = Vec::with_capacity(limit.min(pv_uci.len()));
    for token in pv_uci.iter().take(limit) {
        let Ok(uci) = token.parse::<UciMove>() else {
            break;
        };
        let Ok(mv) = uci.to_move(&cur) else {
            break;
        };
        cur.play_unchecked(mv);
        out.push(mv);
    }
    out
}

/// Converts legal PV moves into paired UCI and SAN string vectors.
pub fn format_pv_uci_san(pos: &Chess, moves: &[Move]) -> (Vec<String>, Vec<String>) {
    let mut cur = pos.clone();
    let mut uci_out = Vec::with_capacity(moves.len());
    let mut san_out = Vec::with_capacity(moves.len());
    for &mv in moves {
        if !cur.is_legal(mv) {
            break;
        }
        uci_out.push(mv.to_uci(CastlingMode::Standard).to_string());
        san_out.push(SanPlus::from_move_and_play_unchecked(&mut cur, mv).to_string());
    }
    (uci_out, san_out)
}

/// Mini capture-only quiescence search returning quiet material balance from `perspective`.
///
/// Only explores profitable captures (`see_capture > 0`) and promotions up to `depth` plies,
/// preventing PV endpoints mid-exchange (e.g. `...Nxd2` awaiting `Qxd2`) from producing phantom
/// material deltas.
fn quiesce_material_balance(pos: &Chess, perspective: Color, depth: u8) -> i32 {
    if pos.is_checkmate() {
        return if pos.turn() == perspective {
            -1_000
        } else {
            1_000
        };
    }
    let stand_pat = material_balance(pos.board(), perspective);
    if depth == 0 {
        return stand_pat;
    }

    let maximizing = pos.turn() == perspective;
    let mut best = stand_pat;

    let mut tactical_moves: Vec<(i32, Move)> = pos
        .legal_moves()
        .into_iter()
        .filter_map(|mv| {
            if !mv.is_capture() && !mv.is_promotion() {
                return None;
            }
            let see = see_capture(pos, mv);
            if see > 0 { Some((see, mv)) } else { None }
        })
        .collect();

    tactical_moves.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (_, mv) in tactical_moves {
        let mut next = pos.clone();
        next.play_unchecked(mv);
        let score = quiesce_material_balance(&next, perspective, depth - 1);
        if maximizing {
            if score > best {
                best = score;
            }
        } else if score < best {
            best = score;
        }
    }

    best
}

/// Computes quiet-position material delta and mate outcome over `pv_moves` (capped at 8 plies).
pub fn evaluate_pv(before_pos: &Chess, pv_moves: &[Move], max_plies: usize) -> PvOutcome {
    let limit = max_plies.min(MAX_PV_PLIES);
    let mover = before_pos.turn();
    let start_bal = material_balance(before_pos.board(), mover);

    let mut applied = Vec::new();
    let mut cur = before_pos.clone();
    let mut mate_in_mover = None;
    let mut stalemate = false;

    for (idx, &mv) in pv_moves.iter().take(limit).enumerate() {
        if !cur.is_legal(mv) {
            break;
        }
        let side = cur.turn();
        cur.play_unchecked(mv);
        applied.push(mv);
        if cur.is_checkmate() {
            let moves = (idx + 1).div_ceil(2) as i32;
            mate_in_mover = Some(if side == mover { moves } else { -moves });
            break;
        }
        if cur.is_stalemate() {
            stalemate = true;
            break;
        }
    }

    let quiet_end_bal = if mate_in_mover.is_some() || stalemate {
        material_balance(cur.board(), mover)
    } else {
        quiesce_material_balance(&cur, mover, QUIESCE_MAX_DEPTH)
    };
    let (pv_uci, pv_san) = format_pv_uci_san(before_pos, &applied);

    PvOutcome {
        pv_uci,
        pv_san,
        quiet_material_delta: quiet_end_bal - start_bal,
        mate_in_mover,
        stalemate,
    }
}

/// Runs offensive tactical detectors on a single executed move `mv` and verifies each candidate
/// against `pv_uci` (up to [`MAX_PV_PLIES`]).
///
/// Useful both for inspecting executed tactics (e.g. a fork/pin/skewer/sacrifice the player played)
/// and as the building block for `missed` best-line checks.
///
/// Candidates are marked [`MotifConfidence::Confirmed`] **only** when the PV delivers mate or wins
/// net material (`quiet_material_delta > 0`) for the mover.
pub fn detect_and_verify_tactics(
    before_pos: &Chess,
    mv: Move,
    pv_uci: &[String],
    max_plies: usize,
) -> Vec<MotifRecord> {
    let mut pv_moves = parse_pv_moves(before_pos, pv_uci, max_plies);
    if pv_moves.first().copied() != Some(mv) {
        pv_moves.clear();
        pv_moves.push(mv);
    }
    let outcome = evaluate_pv(before_pos, &pv_moves, max_plies);
    let mover_wins_in_pv =
        outcome.quiet_material_delta > 0 || outcome.mate_in_mover.is_some_and(|m| m > 0);

    let mut candidates = Vec::new();
    candidates.extend(detectors::detect_forks(before_pos, mv));
    candidates.extend(detectors::detect_double_attack(before_pos, mv));
    candidates.extend(detectors::detect_pins(before_pos, mv));
    candidates.extend(detectors::detect_skewers(before_pos, mv));
    candidates.extend(detectors::detect_discovered_attacks(before_pos, mv));
    if let Some(br) =
        detectors::detect_back_rank(before_pos, mv, &pv_moves, before_pos.turn().other())
    {
        candidates.push(br);
    }
    if let Some(sm) = detectors::detect_smothered_mate(before_pos, &pv_moves) {
        candidates.push(sm);
    }
    if let Some(gg) = detectors::detect_greek_gift(before_pos, mv) {
        candidates.push(gg);
    }
    if let Some((ks_opp, _)) = detectors::detect_opponent_king_safety_damage(before_pos, mv) {
        candidates.push(ks_opp);
    }
    if let Some(df) = detectors::detect_deflection(before_pos, &pv_moves) {
        candidates.push(df);
    }

    finalize_candidates(candidates, None, &outcome, mover_wins_in_pv, None, None)
}

/// Full Part 5.7 + `ADR-013` move-pair analyzer comparing `best_move_uci` (`missed` direction)
/// against `played_move_uci` (`allowed` direction).
///
/// - When `played_move_uci == best_move_uci` and `loss <= 0.02`, no `missed` or blunder `allowed`
///   records are fabricated.
/// - Every tactical tag is attached as `confirmed` **only if** the supplied PV (up to 8 plies,
///   with quiet-position material counting) proves the material/mate consequence.
pub fn analyze_move_pair(input: &MotifAnalysisInput) -> Result<Vec<MotifRecord>, MotifError> {
    let before_pos = parse_fen(&input.fen)?;
    let played_mv = parse_legal_move(&before_pos, &input.fen, &input.played_move_uci)?;
    let best_mv = parse_legal_move(&before_pos, &input.fen, &input.best_move_uci)?;
    let max_plies = input.max_pv_plies.min(MAX_PV_PLIES);

    let mut played_pv = parse_pv_moves(&before_pos, &input.played_pv_uci, max_plies);
    if played_pv.first().copied() != Some(played_mv) {
        played_pv = vec![played_mv];
    }
    let mut best_pv = parse_pv_moves(&before_pos, &input.best_pv_uci, max_plies);
    if best_pv.first().copied() != Some(best_mv) {
        best_pv = vec![best_mv];
    }

    let played_outcome = evaluate_pv(&before_pos, &played_pv, max_plies);
    let best_outcome = evaluate_pv(&before_pos, &best_pv, max_plies);

    let loss = input
        .loss
        .or_else(|| match (input.best_eval, input.played_eval) {
            (Some(b), Some(p)) => Some((b.expected_score() - p.expected_score()).max(0.0)),
            _ => None,
        });

    // If the player matched the best move with negligible loss, do not emit missed/blunder tags.
    if played_mv == best_mv && loss.unwrap_or(0.0) <= 0.02 {
        return Ok(Vec::new());
    }

    let best_mate_eval = input
        .best_eval
        .and_then(|e| e.mate)
        .or(best_outcome.mate_in_mover);
    let played_mate_eval = input
        .played_eval
        .and_then(|e| e.mate)
        .or(played_outcome.mate_in_mover);

    let mut records = Vec::new();
    let mover = before_pos.turn();
    let opp = mover.other();

    // --- 1. MISSED direction (detectors run on best_mv / best_pv) ---
    if played_mv != best_mv {
        let best_wins_in_pv = best_outcome.quiet_material_delta > 0
            || best_outcome.mate_in_mover.is_some_and(|m| m > 0);
        let mut missed_cands = Vec::new();

        if let Some(mc) = detectors::detect_missed_capture(&before_pos, best_mv, played_mv) {
            missed_cands.push(mc);
        }
        if let Some(md) = detectors::detect_missed_defence(
            &before_pos,
            best_mv,
            played_mv,
            &best_pv,
            &played_pv,
            best_mate_eval,
            played_mate_eval,
        ) {
            missed_cands.push(md);
        }
        if best_mate_eval.is_some_and(|m| m > 0) && !played_mate_eval.is_some_and(|m| m > 0) {
            missed_cands.push(MotifCandidate {
                tag: MotifTag::MissedMate,
                squares: vec![attacks::move_origin_and_dest(best_mv).1],
                pieces: Vec::new(),
                see_value: None,
                mate_in: best_mate_eval,
                summary: format!("Missed forced mate in {}.", best_mate_eval.unwrap_or(1)),
                structural_confirmed: true,
            });
        }

        // Part 5.4 rule 5: Missed win.
        if let (Some(b), Some(p)) = (input.best_eval, input.played_eval) {
            let e_best = b.expected_score();
            let e_played = p.expected_score();
            if (e_best >= 0.80 || b.mate.is_some_and(|m| m > 0))
                && e_played <= 0.65
                && (e_best - e_played) >= 0.15
            {
                missed_cands.push(MotifCandidate {
                    tag: MotifTag::MissedWin,
                    squares: vec![attacks::move_origin_and_dest(best_mv).1],
                    pieces: Vec::new(),
                    see_value: None,
                    mate_in: best_mate_eval,
                    summary: format!(
                        "Missed winning chance (expected score dropped from {:.2} to {:.2}).",
                        e_best, e_played
                    ),
                    structural_confirmed: true,
                });
            }
        }

        missed_cands.extend(detectors::detect_forks(&before_pos, best_mv));
        missed_cands.extend(detectors::detect_double_attack(&before_pos, best_mv));
        missed_cands.extend(detectors::detect_pins(&before_pos, best_mv));
        missed_cands.extend(detectors::detect_skewers(&before_pos, best_mv));
        missed_cands.extend(detectors::detect_discovered_attacks(&before_pos, best_mv));
        if let Some(br) = detectors::detect_back_rank(&before_pos, best_mv, &best_pv, opp) {
            missed_cands.push(br);
        }
        if let Some(sm) = detectors::detect_smothered_mate(&before_pos, &best_pv) {
            missed_cands.push(sm);
        }
        if let Some(gg) = detectors::detect_greek_gift(&before_pos, best_mv) {
            missed_cands.push(gg);
        }
        if let Some(df) = detectors::detect_deflection(&before_pos, &best_pv) {
            missed_cands.push(df);
        }

        records.extend(finalize_candidates(
            missed_cands,
            Some(MotifDirection::Missed),
            &best_outcome,
            best_wins_in_pv,
            input.tb_wdl_before,
            input.tb_wdl_after,
        ));
    }

    // --- 2. ALLOWED direction (detectors run on played_mv / played_pv) ---
    let opp_wins_in_pv = played_outcome.quiet_material_delta < 0
        || played_outcome.mate_in_mover.is_some_and(|m| m < 0);
    let mut allowed_cands = Vec::new();

    if played_mate_eval.is_some_and(|m| m < 0) && !best_mate_eval.is_some_and(|m| m < 0) {
        allowed_cands.push(MotifCandidate {
            tag: MotifTag::AllowedMate,
            squares: vec![attacks::move_origin_and_dest(played_mv).1],
            pieces: Vec::new(),
            see_value: None,
            mate_in: played_mate_eval,
            summary: format!(
                "Allowed forced mate in {}.",
                played_mate_eval.map(i32::abs).unwrap_or(1)
            ),
            structural_confirmed: true,
        });
    }

    // Only emit self-inflicted hanging pieces when the move actually worsens the position
    // (or loses material in PV), preventing false hanging claims on sound sacrifices.
    if opp_wins_in_pv || loss.is_some_and(|l| l >= 0.05) {
        allowed_cands.extend(detectors::detect_hanging_pieces(&before_pos, played_mv));
    }

    if let Some(be) = detectors::detect_bad_exchange(&before_pos, played_mv, loss) {
        allowed_cands.push(be);
    }

    if let Some(br) = detectors::detect_back_rank(&before_pos, played_mv, &played_pv, mover) {
        allowed_cands.push(br);
    }

    // Run offensive detectors on the opponent's reply in played_pv[1] to catch allowed tactics.
    if played_pv.len() >= 2 {
        let mut after_played = before_pos.clone();
        after_played.play_unchecked(played_mv);
        let opp_reply = played_pv[1];
        if after_played.is_legal(opp_reply) {
            allowed_cands.extend(detectors::detect_forks(&after_played, opp_reply));
            allowed_cands.extend(detectors::detect_double_attack(&after_played, opp_reply));
            allowed_cands.extend(detectors::detect_pins(&after_played, opp_reply));
            allowed_cands.extend(detectors::detect_skewers(&after_played, opp_reply));
            allowed_cands.extend(detectors::detect_discovered_attacks(
                &after_played,
                opp_reply,
            ));
        }
    }

    if let Some((ks, _)) = detectors::detect_king_safety(&before_pos, played_mv, loss) {
        allowed_cands.push(ks);
    }
    allowed_cands.extend(detectors::detect_pawn_structure(
        &before_pos,
        played_mv,
        &played_pv,
        loss,
    ));
    if let Some(ee) = detectors::detect_endgame_error(
        &before_pos,
        played_mv,
        loss,
        input.tb_wdl_before,
        input.tb_wdl_after,
    ) {
        allowed_cands.push(ee);
    }

    let allowed_records = finalize_candidates(
        allowed_cands,
        Some(MotifDirection::Allowed),
        &played_outcome,
        opp_wins_in_pv,
        input.tb_wdl_before,
        input.tb_wdl_after,
    );

    let has_material_or_mate_delta = played_outcome.quiet_material_delta != 0
        || played_outcome.mate_in_mover.is_some()
        || best_outcome.mate_in_mover.is_some()
        || best_mate_eval.is_some()
        || played_mate_eval.is_some();

    let has_confirmed_tactic = records
        .iter()
        .chain(allowed_records.iter())
        .any(|r| r.tag.is_tactical() && r.is_stat_eligible());

    records.extend(allowed_records);

    if let Some(pos_inacc) = detectors::detect_positional_inaccuracy(
        played_mv,
        loss,
        has_material_or_mate_delta,
        has_confirmed_tactic,
    ) {
        records.extend(finalize_candidates(
            vec![pos_inacc],
            Some(MotifDirection::Allowed),
            &played_outcome,
            false,
            input.tb_wdl_before,
            input.tb_wdl_after,
        ));
    }

    dedup_records(&mut records);
    Ok(records)
}

fn finalize_candidates(
    candidates: Vec<MotifCandidate>,
    direction: Option<MotifDirection>,
    outcome: &PvOutcome,
    pv_confirms_tactic: bool,
    tb_wdl_before: Option<i8>,
    tb_wdl_after: Option<i8>,
) -> Vec<MotifRecord> {
    candidates
        .into_iter()
        .map(|cand| {
            let confirmed = if cand.structural_confirmed {
                true
            } else if cand.tag.is_tactical() {
                pv_confirms_tactic
            } else {
                false
            };
            let confidence = if confirmed {
                MotifConfidence::Confirmed
            } else {
                MotifConfidence::Possible
            };
            let evidence = MotifEvidence {
                squares: cand.squares.into_iter().map(|s| s.to_string()).collect(),
                pieces: cand.pieces,
                pv_uci: outcome.pv_uci.clone(),
                pv_san: outcome.pv_san.clone(),
                material_delta: outcome.quiet_material_delta,
                mate_in: cand.mate_in.or(outcome.mate_in_mover),
                see_value: cand.see_value,
                confidence,
                direction,
                summary: cand.summary,
                tb_wdl_before,
                tb_wdl_after,
            };
            MotifRecord {
                tag: cand.tag,
                direction,
                confidence,
                evidence,
            }
        })
        .collect()
}

/// Deduplicates `(tag, direction)` keeping `Confirmed` over `Possible` when both exist.
fn dedup_records(records: &mut Vec<MotifRecord>) {
    let mut kept: Vec<MotifRecord> = Vec::with_capacity(records.len());
    for rec in records.drain(..) {
        if let Some(existing) = kept
            .iter_mut()
            .find(|e| e.tag == rec.tag && e.direction == rec.direction)
        {
            if !existing.is_stat_eligible() && rec.is_stat_eligible() {
                *existing = rec;
            }
        } else {
            kept.push(rec);
        }
    }
    *records = kept;
}

/// Convenience helper returning only `confirmed` tags eligible for statistics.
pub fn confirmed_tags(records: &[MotifRecord]) -> Vec<MotifTag> {
    records
        .iter()
        .filter(|r| r.is_stat_eligible())
        .map(|r| r.tag)
        .collect()
}

/// Convenience helper filtering motif records by direction (`Missed` or `Allowed`).
pub fn filter_by_direction(records: &[MotifRecord], dir: MotifDirection) -> Vec<&MotifRecord> {
    records
        .iter()
        .filter(|r| r.direction == Some(dir))
        .collect()
}
