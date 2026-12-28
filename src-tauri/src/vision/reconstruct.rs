// SPDX-License-Identifier: GPL-3.0-or-later

//! Beam-search legal move reconstruction, board-position cross-checking, multi-screenshot
//! fragment merging, and mandatory verification payload gating.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use shakmaty::{Board, Chess, File, Position, Rank, Square};
use ts_rs::TS;

use crate::chess::{
    STARTING_FEN, Side, apply_move, format_fen, format_san, format_uci, legal_moves,
    parse_fen_strict, parse_san_move, position_key,
};

use super::error::VisionError;
use super::recognize::BoardRecognition;
use super::types::{BoardDetection, PieceClass, QualityStatus};

/// One candidate move string emitted by OCR for a single ply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OcrTokenCandidate {
    pub text: String,
    /// Confidence score in `[0.0, 1.0]`.
    pub score: f64,
    /// Optional piece-icon template hint (e.g. `"N"`, `"B"`, `"R"`, `"Q"`, `"K"`).
    #[serde(default)]
    pub icon_hint: Option<String>,
    /// Explicitly marks ambiguous/low-confidence icon or character guesses.
    #[serde(default)]
    pub is_ambiguous: bool,
}

/// Ordered OCR candidate tokens for one ply in the move list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct OcrPlyCandidates {
    pub ply_index: usize,
    #[serde(default)]
    pub move_number: Option<u32>,
    #[serde(default)]
    pub side: Option<Side>,
    pub candidates: Vec<OcrTokenCandidate>,
}

/// Configuration for legal-move beam search reconstruction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct BeamSearchConfig {
    pub beam_width: usize,
    pub max_candidates_per_ply: usize,
    /// Plies whose top two distinct legal moves lie within this score gap are flagged ambiguous.
    pub ambiguity_margin: f64,
    /// Optional starting FEN; defaults to standard starting position when `None`.
    pub start_fen: Option<String>,
}

impl Default for BeamSearchConfig {
    fn default() -> Self {
        Self {
            beam_width: 16,
            max_candidates_per_ply: 16,
            ambiguity_margin: 0.08,
            start_fen: None,
        }
    }
}

/// One reconstructed step along a legal move beam.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReconstructedPly {
    pub ply_index: usize,
    pub san: String,
    pub uci: String,
    pub source_token: String,
    pub score: f64,
    pub position_key_after: String,
    pub resolved_by_legality: bool,
}

/// One square where the reconstructed board and recognized screenshot board disagree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SquareDiff {
    pub square: String,
    pub expected: PieceClass,
    pub actual: PieceClass,
}

/// Result of comparing the reconstructed final position against the recognized board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BoardComparison {
    pub matched: bool,
    pub placement_matched: bool,
    pub position_key_matched: Option<bool>,
    pub expected: String,
    pub actual_placement: String,
    pub actual_position_key: String,
    pub differing_squares: Vec<SquareDiff>,
}

/// Overall status of legal move reconstruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ReconstructionStatus {
    ExactMatch,
    AmbiguousMatch,
    BoardMismatch,
    LegalWithoutBoardCheck,
    NoLegalSequence,
}

/// One legal candidate sequence surviving beam search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReconstructedLine {
    pub moves: Vec<ReconstructedPly>,
    pub total_score: f64,
    pub final_fen: String,
    pub final_position_key: String,
    pub final_placement: String,
    pub board_comparison: Option<BoardComparison>,
}

/// Explicit ambiguity flagged at a single ply rather than silently resolved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PlyAmbiguity {
    pub ply_index: usize,
    pub candidate_sans: Vec<String>,
    pub reason: String,
}

/// Complete beam-search reconstruction report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReconstructionResult {
    pub status: ReconstructionStatus,
    pub beams: Vec<ReconstructedLine>,
    pub ambiguous_plies: Vec<PlyAmbiguity>,
    pub failed_at_ply: Option<usize>,
    pub partial_prefix: Vec<ReconstructedPly>,
    pub requires_confirmation: bool,
}

/// Move fragment extracted from a single screenshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MoveFragment {
    pub source_id: String,
    pub start_move_number: u32,
    pub start_side: Side,
    pub moves: Vec<String>,
}

/// One aligned ply in a merged multi-screenshot move list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MergedPly {
    pub ply_index: usize,
    pub move_number: u32,
    pub side: Side,
    pub san: String,
    pub sources: Vec<String>,
}

/// Missing range of plies between fragments (or before the first fragment).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MoveGap {
    pub start_ply_index: usize,
    pub end_ply_index: usize,
    pub start_move_number: u32,
    pub start_side: Side,
    pub missing_plies: usize,
    pub is_leading_gap: bool,
}

/// Source entry contributing to a move conflict at an overlapping ply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ConflictEntry {
    pub source_id: String,
    pub token: String,
}

/// Conflicting move tokens observed across overlapping screenshots at the same ply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MoveConflict {
    pub ply_index: usize,
    pub move_number: u32,
    pub side: Side,
    pub entries: Vec<ConflictEntry>,
}

/// Result of ordering, aligning, and checking multiple partial move-list screenshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MergedMoveList {
    pub ordered_sources: Vec<String>,
    pub plies: Vec<MergedPly>,
    pub gaps: Vec<MoveGap>,
    pub conflicts: Vec<MoveConflict>,
    pub is_complete_from_move_one: bool,
    pub requires_confirmation: bool,
}

/// Mandatory pre-save verification payload produced by the screenshot pipeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct VerificationPayload {
    pub board_detection: Option<BoardDetection>,
    pub recognition: Option<BoardRecognition>,
    pub proposed_placement: Option<String>,
    pub proposed_side_to_move: Option<Side>,
    pub proposed_castling: Option<String>,
    pub proposed_fen: Option<String>,
    pub low_confidence_squares: Vec<(usize, usize)>,
    pub needs_orientation_confirmation: bool,
    pub reconstruction: Option<ReconstructionResult>,
    pub merged_fragments: Option<MergedMoveList>,
    pub quality_status: QualityStatus,
    /// Always `false` until the user submits a validated [`UserConfirmation`].
    pub can_save: bool,
    pub requires_user_confirmation: bool,
}

/// Explicit user verification choices submitted from the side-by-side verification screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UserConfirmation {
    pub user_confirmed: bool,
    pub orientation_confirmed: bool,
    pub resolved_unknown_squares: bool,
    pub confirmed_fen: String,
    /// Set when the user claims a complete move sequence (PGN) rather than board-only FEN.
    pub claim_full_pgn: bool,
    pub confirmed_moves_san: Option<Vec<String>>,
}

/// Validated import record returned only after passing every confirmation & legality gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ConfirmedImport {
    pub fen: String,
    pub position_key: String,
    pub moves_san: Vec<String>,
    pub is_position_only: bool,
}

#[derive(Clone)]
struct BeamState {
    position: Chess,
    moves: Vec<ReconstructedPly>,
    total_score: f64,
}

/// Runs beam search over ordered OCR candidate tokens keeping only legal `shakmaty` sequences,
/// then compares final positions against `expected_board_key_or_placement` when provided.
pub fn reconstruct_moves(
    plies: &[OcrPlyCandidates],
    expected_board_key_or_placement: Option<&str>,
    config: &BeamSearchConfig,
) -> Result<ReconstructionResult, VisionError> {
    if config.beam_width == 0 {
        return Err(VisionError::InvalidInput {
            reason: "beam_width must be at least 1".to_string(),
        });
    }
    let start_fen = config.start_fen.as_deref().unwrap_or(STARTING_FEN);
    let initial_pos = parse_fen_strict(start_fen)?;

    if plies.is_empty() {
        let board_comparison = expected_board_key_or_placement
            .map(|exp| compare_position(&initial_pos, exp))
            .transpose()?;
        let line = ReconstructedLine {
            moves: Vec::new(),
            total_score: 0.0,
            final_fen: format_fen(&initial_pos),
            final_position_key: position_key(&initial_pos),
            final_placement: board_placement_str(initial_pos.board()),
            board_comparison,
        };
        let status = match &line.board_comparison {
            Some(c) if c.matched => ReconstructionStatus::ExactMatch,
            Some(_) => ReconstructionStatus::BoardMismatch,
            None => ReconstructionStatus::LegalWithoutBoardCheck,
        };
        return Ok(ReconstructionResult {
            status,
            beams: vec![line],
            ambiguous_plies: Vec::new(),
            failed_at_ply: None,
            partial_prefix: Vec::new(),
            requires_confirmation: true,
        });
    }

    let mut beam = vec![BeamState {
        position: initial_pos,
        moves: Vec::new(),
        total_score: 0.0,
    }];
    let mut ambiguous_plies = Vec::new();
    let mut best_partial = Vec::new();

    for ply in plies {
        if ply.candidates.is_empty() {
            return Ok(ReconstructionResult {
                status: ReconstructionStatus::NoLegalSequence,
                beams: Vec::new(),
                ambiguous_plies,
                failed_at_ply: Some(ply.ply_index),
                partial_prefix: best_partial,
                requires_confirmation: true,
            });
        }

        let mut next_beam = Vec::new();
        let mut ply_matches: HashMap<String, f64> = HashMap::new();

        for state in &beam {
            let expanded = expand_candidates(&ply.candidates, config.max_candidates_per_ply);
            let mut matched_moves_for_state: Vec<(String, ReconstructedPly, Chess)> = Vec::new();
            let mut had_multiple_tokens = ply.candidates.len() > 1
                || ply
                    .candidates
                    .iter()
                    .any(|c| c.is_ambiguous || c.text.contains('?'));

            for (token, score, src_text, expanded_from_icon) in expanded {
                let Some(mv) = try_parse_legal_san(&state.position, &token) else {
                    continue;
                };
                let canonical_san =
                    format_san(&state.position, mv).map_err(|err| VisionError::InvalidInput {
                        reason: format!("failed to format legal move SAN: {err}"),
                    })?;
                let uci = format_uci(mv);
                if expanded_from_icon {
                    had_multiple_tokens = true;
                }
                let next_pos =
                    apply_move(&state.position, mv).map_err(|_| VisionError::InvalidInput {
                        reason: format!("legal move failed to apply: {canonical_san}"),
                    })?;

                // Deduplicate same SAN within one beam state, keeping the highest score.
                if let Some(existing) = matched_moves_for_state
                    .iter_mut()
                    .find(|(s, _, _)| s == &canonical_san)
                {
                    if score > existing.1.score {
                        existing.1.score = score;
                        existing.1.source_token = src_text;
                    }
                    continue;
                }

                let key_after = position_key(&next_pos);
                let step = ReconstructedPly {
                    ply_index: ply.ply_index,
                    san: canonical_san.clone(),
                    uci,
                    source_token: src_text,
                    score,
                    position_key_after: key_after,
                    resolved_by_legality: had_multiple_tokens,
                };
                matched_moves_for_state.push((canonical_san, step, next_pos));
            }

            if matched_moves_for_state.len() > 1 {
                had_multiple_tokens = true;
            }
            for (san, mut step, next_pos) in matched_moves_for_state {
                step.resolved_by_legality = had_multiple_tokens;
                let entry = ply_matches.entry(san).or_insert(f64::NEG_INFINITY);
                if step.score > *entry {
                    *entry = step.score;
                }
                let mut moves = state.moves.clone();
                let next_score = state.total_score + step.score;
                moves.push(step);
                next_beam.push(BeamState {
                    position: next_pos,
                    moves,
                    total_score: next_score,
                });
            }
        }

        if next_beam.is_empty() {
            return Ok(ReconstructionResult {
                status: ReconstructionStatus::NoLegalSequence,
                beams: Vec::new(),
                ambiguous_plies,
                failed_at_ply: Some(ply.ply_index),
                partial_prefix: best_partial,
                requires_confirmation: true,
            });
        }

        // Record ambiguity when two or more distinct legal moves fit within `ambiguity_margin`.
        let mut ranked_sans: Vec<(String, f64)> = ply_matches.into_iter().collect();
        ranked_sans.sort_by(|a, b| b.1.total_cmp(&a.1));
        if ranked_sans.len() >= 2 {
            let best_s = ranked_sans[0].1;
            let close: Vec<String> = ranked_sans
                .iter()
                .filter(|(_, s)| best_s - *s <= config.ambiguity_margin)
                .map(|(san, _)| san.clone())
                .collect();
            if close.len() >= 2 {
                ambiguous_plies.push(PlyAmbiguity {
                    ply_index: ply.ply_index,
                    candidate_sans: close,
                    reason: "multiple legal moves fit OCR candidates with similar scores"
                        .to_string(),
                });
            }
        }

        next_beam.sort_by(|a, b| b.total_score.total_cmp(&a.total_score));
        next_beam.truncate(config.beam_width);
        best_partial = next_beam[0].moves.clone();
        beam = next_beam;
    }

    let mut lines = Vec::with_capacity(beam.len());
    for state in beam {
        let board_comparison = expected_board_key_or_placement
            .map(|exp| compare_position(&state.position, exp))
            .transpose()?;
        lines.push(ReconstructedLine {
            final_fen: format_fen(&state.position),
            final_position_key: position_key(&state.position),
            final_placement: board_placement_str(state.position.board()),
            total_score: state.total_score,
            moves: state.moves,
            board_comparison,
        });
    }

    // Check whether multiple distinct final positions match the expected board.
    let mut matching_keys = Vec::new();
    for line in &lines {
        if line.board_comparison.as_ref().is_some_and(|c| c.matched)
            && !matching_keys.contains(&line.final_position_key)
        {
            matching_keys.push(line.final_position_key.clone());
        }
    }

    // Sort board-matching lines ahead of mismatches while preserving score order within each group.
    lines.sort_by(|a, b| {
        let am = a.board_comparison.as_ref().is_some_and(|c| c.matched);
        let bm = b.board_comparison.as_ref().is_some_and(|c| c.matched);
        bm.cmp(&am)
            .then_with(|| b.total_score.total_cmp(&a.total_score))
    });

    let status = if expected_board_key_or_placement.is_some() {
        if matching_keys.is_empty() {
            ReconstructionStatus::BoardMismatch
        } else if matching_keys.len() > 1 || !ambiguous_plies.is_empty() {
            ReconstructionStatus::AmbiguousMatch
        } else {
            ReconstructionStatus::ExactMatch
        }
    } else if !ambiguous_plies.is_empty() {
        ReconstructionStatus::AmbiguousMatch
    } else {
        ReconstructionStatus::LegalWithoutBoardCheck
    };

    Ok(ReconstructionResult {
        status,
        beams: lines,
        ambiguous_plies,
        failed_at_ply: None,
        partial_prefix: best_partial,
        requires_confirmation: true,
    })
}

/// Orders overlapping partial move fragments by move number, aligns overlapping plies,
/// and reports every gap and conflict honestly.
#[must_use]
pub fn merge_move_fragments(fragments: &[MoveFragment]) -> MergedMoveList {
    let mut indexed: Vec<(&MoveFragment, usize)> = fragments
        .iter()
        .filter_map(|f| {
            if f.start_move_number == 0 {
                return None;
            }
            let ply = (f.start_move_number.saturating_sub(1) as usize) * 2
                + usize::from(f.start_side == Side::Black);
            Some((f, ply))
        })
        .collect();
    indexed.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| a.0.source_id.cmp(&b.0.source_id))
    });

    let ordered_sources: Vec<String> = indexed.iter().map(|(f, _)| f.source_id.clone()).collect();
    let mut by_ply: BTreeMap<usize, Vec<(String, String)>> = BTreeMap::new();

    for (frag, start_ply) in &indexed {
        for (offset, raw_move) in frag.moves.iter().enumerate() {
            let trimmed = raw_move.trim();
            if trimmed.is_empty() {
                continue;
            }
            by_ply
                .entry(*start_ply + offset)
                .or_default()
                .push((frag.source_id.clone(), trimmed.to_string()));
        }
    }

    let mut plies = Vec::new();
    let mut conflicts = Vec::new();
    let mut gaps = Vec::new();

    let mut prev_ply: Option<usize> = None;
    for (&ply_idx, entries) in &by_ply {
        match prev_ply {
            None if ply_idx > 0 => {
                gaps.push(MoveGap {
                    start_ply_index: 0,
                    end_ply_index: ply_idx - 1,
                    start_move_number: 1,
                    start_side: Side::White,
                    missing_plies: ply_idx,
                    is_leading_gap: true,
                });
            }
            Some(prev) if ply_idx > prev + 1 => {
                let gap_start = prev + 1;
                let gap_end = ply_idx - 1;
                gaps.push(MoveGap {
                    start_ply_index: gap_start,
                    end_ply_index: gap_end,
                    start_move_number: (gap_start / 2 + 1) as u32,
                    start_side: if gap_start % 2 == 0 {
                        Side::White
                    } else {
                        Side::Black
                    },
                    missing_plies: gap_end - gap_start + 1,
                    is_leading_gap: false,
                });
            }
            _ => {}
        }
        prev_ply = Some(ply_idx);

        let move_number = (ply_idx / 2 + 1) as u32;
        let side = if ply_idx % 2 == 0 {
            Side::White
        } else {
            Side::Black
        };
        let first_norm = normalize_compare_san(&entries[0].1);
        let all_match = entries
            .iter()
            .skip(1)
            .all(|(_, tok)| normalize_compare_san(tok) == first_norm);

        let sources: Vec<String> = entries.iter().map(|(s, _)| s.clone()).collect();
        if !all_match {
            conflicts.push(MoveConflict {
                ply_index: ply_idx,
                move_number,
                side,
                entries: entries
                    .iter()
                    .map(|(s, tok)| ConflictEntry {
                        source_id: s.clone(),
                        token: tok.clone(),
                    })
                    .collect(),
            });
        }
        plies.push(MergedPly {
            ply_index: ply_idx,
            move_number,
            side,
            san: entries[0].1.clone(),
            sources,
        });
    }

    let is_complete_from_move_one =
        !plies.is_empty() && plies[0].ply_index == 0 && gaps.is_empty() && conflicts.is_empty();

    MergedMoveList {
        ordered_sources,
        plies,
        gaps,
        conflicts,
        is_complete_from_move_one,
        requires_confirmation: true,
    }
}

/// Builds a verification payload that always requires explicit user confirmation before save.
#[must_use]
pub fn build_verification_payload(
    board_detection: Option<BoardDetection>,
    recognition: Option<BoardRecognition>,
    reconstruction: Option<ReconstructionResult>,
    merged_fragments: Option<MergedMoveList>,
    quality_status: QualityStatus,
) -> VerificationPayload {
    let proposed_placement = recognition.as_ref().map(|r| r.placement.clone());
    let low_confidence_squares = recognition
        .as_ref()
        .map(|r| r.low_confidence_squares.clone())
        .unwrap_or_default();

    // Never invent castling/side-to-move/move counters as confirmed facts.
    let proposed_side_to_move = None;
    let proposed_castling = None;
    let proposed_fen = None;

    VerificationPayload {
        board_detection,
        recognition,
        proposed_placement,
        proposed_side_to_move,
        proposed_castling,
        proposed_fen,
        low_confidence_squares,
        needs_orientation_confirmation: true,
        reconstruction,
        merged_fragments,
        quality_status,
        can_save: false,
        requires_user_confirmation: true,
    }
}

/// Enforces `docs/SPEC.md` Part 8.3 mandatory verification before allowing persistence.
pub fn validate_confirmation(
    payload: &VerificationPayload,
    confirmation: &UserConfirmation,
) -> Result<ConfirmedImport, VisionError> {
    if !confirmation.user_confirmed {
        return Err(VisionError::ConfirmationRejected {
            reason: "explicit user confirmation is required before saving".to_string(),
        });
    }
    if payload.needs_orientation_confirmation && !confirmation.orientation_confirmed {
        return Err(VisionError::ConfirmationRejected {
            reason: "board orientation must be confirmed before saving".to_string(),
        });
    }
    if !payload.low_confidence_squares.is_empty() && !confirmation.resolved_unknown_squares {
        return Err(VisionError::ConfirmationRejected {
            reason: format!(
                "{} low-confidence square(s) must be reviewed before saving",
                payload.low_confidence_squares.len()
            ),
        });
    }

    let final_pos = parse_fen_strict(&confirmation.confirmed_fen)?;
    let final_key = position_key(&final_pos);

    if confirmation.claim_full_pgn {
        if let Some(merged) = &payload.merged_fragments
            && (!merged.gaps.is_empty() || !merged.conflicts.is_empty())
        {
            return Err(VisionError::ConfirmationRejected {
                reason: "unresolved gaps or conflicts remain in merged move fragments".to_string(),
            });
        }
        let Some(moves) = &confirmation.confirmed_moves_san else {
            return Err(VisionError::ConfirmationRejected {
                reason: "confirmed_moves_san is required when claiming a full PGN".to_string(),
            });
        };
        let mut cur = parse_fen_strict(STARTING_FEN)?;
        let mut canonical = Vec::with_capacity(moves.len());
        for (i, token) in moves.iter().enumerate() {
            let mv =
                parse_san_move(&cur, token).map_err(|err| VisionError::ConfirmationRejected {
                    reason: format!("move {} ('{token}') is illegal: {err}", i + 1),
                })?;
            canonical.push(format_san(&cur, mv).map_err(|err| {
                VisionError::ConfirmationRejected {
                    reason: format!("move {} ('{token}') failed to format: {err}", i + 1),
                }
            })?);
            cur = apply_move(&cur, mv).map_err(|err| VisionError::ConfirmationRejected {
                reason: format!("move {} failed to apply: {err}", i + 1),
            })?;
        }
        let moves_key = position_key(&cur);
        if moves_key != final_key {
            return Err(VisionError::ConfirmationRejected {
                reason: format!(
                    "confirmed moves end at '{moves_key}', which does not match confirmed FEN '{final_key}'"
                ),
            });
        }
        return Ok(ConfirmedImport {
            fen: format_fen(&final_pos),
            position_key: final_key,
            moves_san: canonical,
            is_position_only: false,
        });
    }

    Ok(ConfirmedImport {
        fen: format_fen(&final_pos),
        position_key: final_key,
        moves_san: Vec::new(),
        is_position_only: true,
    })
}

fn expand_candidates(
    candidates: &[OcrTokenCandidate],
    max_candidates: usize,
) -> Vec<(String, f64, String, bool)> {
    let mut out = Vec::new();
    for cand in candidates.iter().take(max_candidates) {
        let base_score = cand.score.clamp(0.0, 1.0);
        let raw = cand.text.trim();
        if raw.is_empty() {
            continue;
        }
        let normalized = normalize_ocr_token(raw);
        let src = raw.to_string();

        if let Some(hint) = &cand.icon_hint
            && !hint.is_empty()
            && !normalized.starts_with(hint)
        {
            out.push((
                format!("{hint}{}", normalized.trim_start_matches('?')),
                base_score,
                src.clone(),
                true,
            ));
        }

        if let Some(rest) = normalized.strip_prefix('?') {
            for prefix in ["", "N", "B", "R", "Q", "K"] {
                out.push((
                    format!("{prefix}{rest}"),
                    base_score * 0.96,
                    src.clone(),
                    true,
                ));
            }
        } else {
            out.push((normalized.clone(), base_score, src.clone(), false));
            // Castling OCR confusion fallback (`0-0` / `0-0-0`).
            if normalized == "0-0" {
                out.push(("O-O".to_string(), base_score * 0.98, src, true));
            } else if normalized == "0-0-0" {
                out.push(("O-O-O".to_string(), base_score * 0.98, src, true));
            }
        }
    }
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out.truncate(max_candidates.saturating_mul(2).max(max_candidates));
    out
}

fn normalize_ocr_token(raw: &str) -> String {
    let mut s = raw
        .trim()
        .trim_end_matches(['!', '?'])
        .replace(['♘', '♞'], "N")
        .replace(['♗', '♝'], "B")
        .replace(['♖', '♜'], "R")
        .replace(['♕', '♛'], "Q")
        .replace(['♔', '♚'], "K")
        .replace('×', "x")
        .replace(['–', '—'], "-");
    if s == "o-o" {
        s = "O-O".to_string();
    } else if s == "o-o-o" {
        s = "O-O-O".to_string();
    }
    s
}

fn normalize_compare_san(raw: &str) -> String {
    let s = normalize_ocr_token(raw);
    let s = match s.as_str() {
        "0-0" => "O-O".to_string(),
        "0-0-0" => "O-O-O".to_string(),
        _ => s,
    };
    s.trim_end_matches(['+', '#']).to_string()
}

fn try_parse_legal_san(pos: &Chess, token: &str) -> Option<shakmaty::Move> {
    if let Ok(mv) = parse_san_move(pos, token) {
        return Some(mv);
    }
    // Check/mate symbols are often dropped or misread by OCR; compare against stripped legal SANs.
    let stripped = token.trim_end_matches(['+', '#']);
    if stripped != token
        && let Ok(mv) = parse_san_move(pos, stripped)
    {
        return Some(mv);
    }
    for mv in legal_moves(pos) {
        if let Ok(san) = format_san(pos, mv)
            && san.trim_end_matches(['+', '#']) == stripped
        {
            return Some(mv);
        }
    }
    None
}

fn compare_position(pos: &Chess, expected: &str) -> Result<BoardComparison, VisionError> {
    let trimmed = expected.trim();
    let actual_key = position_key(pos);
    let actual_placement = board_placement_str(pos.board());

    let expected_placement = trimmed.split_whitespace().next().unwrap_or(trimmed);
    let placement_matched = actual_placement == expected_placement;

    let position_key_matched = if trimmed.contains(' ') {
        let exp_pos = parse_fen_strict(trimmed).ok();
        let exp_key = exp_pos
            .map(|p| position_key(&p))
            .unwrap_or_else(|| trimmed.to_string());
        Some(actual_key == exp_key)
    } else {
        None
    };

    let expected_board =
        Board::from_ascii_board_fen(expected_placement.as_bytes()).map_err(|err| {
            VisionError::InvalidInput {
                reason: format!("invalid expected board placement '{expected_placement}': {err}"),
            }
        })?;

    let mut differing_squares = Vec::new();
    for rank_idx in (0..8i8).rev() {
        for file_idx in 0..8i8 {
            if let (Ok(rank), Ok(file)) = (Rank::try_from(rank_idx), File::try_from(file_idx)) {
                let sq = Square::from_coords(file, rank);
                let exp_cls = PieceClass::from_piece(expected_board.piece_at(sq));
                let act_cls = PieceClass::from_piece(pos.board().piece_at(sq));
                if exp_cls != act_cls {
                    differing_squares.push(SquareDiff {
                        square: sq.to_string(),
                        expected: exp_cls,
                        actual: act_cls,
                    });
                }
            }
        }
    }

    let matched = position_key_matched.unwrap_or(placement_matched) && placement_matched;

    Ok(BoardComparison {
        matched,
        placement_matched,
        position_key_matched,
        expected: trimmed.to_string(),
        actual_placement,
        actual_position_key: actual_key,
        differing_squares,
    })
}

fn board_placement_str(board: &Board) -> String {
    let mut ranks = Vec::with_capacity(8);
    for rank_idx in (0..8i8).rev() {
        let mut s = String::new();
        let mut empty = 0u8;
        for file_idx in 0..8i8 {
            let piece = Rank::try_from(rank_idx)
                .ok()
                .zip(File::try_from(file_idx).ok())
                .and_then(|(r, f)| board.piece_at(Square::from_coords(f, r)));
            if let Some(ch) = PieceClass::from_piece(piece).fen_char() {
                if empty > 0 {
                    s.push((b'0' + empty) as char);
                    empty = 0;
                }
                s.push(ch);
            } else {
                empty += 1;
            }
        }
        if empty > 0 {
            s.push((b'0' + empty) as char);
        }
        ranks.push(s);
    }
    ranks.join("/")
}
