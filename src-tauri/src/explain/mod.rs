// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic 7-part structured move explanation generator (`docs/SPEC.md` Part 5.8).
//!
//! Only **confirmed** motif tags (and deterministic engine mate/missed-win tags)
//! feed tactical claims. Whenever no confirmed tag is available, the generator
//! emits the exact honest fallback string and the engine's preferred SAN line.

use serde::{Deserialize, Serialize};
use shakmaty::Color;

use crate::classify::{
    ClassificationConfig, EvalBand, EvalScore, MoveClassification, MoveTag, MoverEval, eval_band,
};
use crate::phase::GamePhase;

/// Verbatim fallback prefix required by `docs/SPEC.md` Part 5.8.
pub const NO_CLEAR_TACTICAL_REASON_PREFIX: &str =
    "No clear tactical reason was detected. The engine prefers this line:";

/// Neutral fixed lesson used when no confirmed motif tag is present.
pub const FALLBACK_LESSON: &str = "When no single tactic stands out, compare your candidate move with the opponent's strongest reply and check piece activity.";

/// Confidence level of a detected motif (`docs/SPEC.md` Part 5.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotifConfidence {
    Confirmed,
    Possible,
}

/// Direction of a detected motif (`docs/DECISIONS.md` ADR-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotifDirection {
    /// Allowed by the played move (opponent gains this tactic).
    Allowed,
    /// Missed on the best move (mover had this tactic).
    Missed,
}

/// Structured motif evidence passed into [`generate_explanation`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotifInput {
    pub tag: String,
    pub confidence: MotifConfidence,
    pub direction: Option<MotifDirection>,
    pub squares: Vec<String>,
    pub pieces: Vec<String>,
    pub material_delta_points: Option<i32>,
    pub pv_san: Vec<String>,
}

mod color_serde {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};
    use shakmaty::Color;

    pub fn serialize<S>(color: &Color, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match color {
            Color::White => serializer.serialize_str("white"),
            Color::Black => serializer.serialize_str("black"),
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Color, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        match raw.as_str() {
            "white" => Ok(Color::White),
            "black" => Ok(Color::Black),
            other => Err(D::Error::unknown_variant(other, &["white", "black"])),
        }
    }
}

/// Inputs for producing a 7-part Part 5.8 explanation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExplanationInput {
    pub move_number: u32,
    #[serde(with = "color_serde")]
    pub mover: Color,
    pub played_san: String,
    pub best_san: String,
    pub classification: MoveClassification,
    pub move_tags: Vec<MoveTag>,
    pub expected_best: f64,
    pub expected_played: f64,
    pub best_eval: MoverEval,
    pub played_eval: MoverEval,
    pub cpl: i32,
    /// Net material change for the mover in `MaterialPoints` (`P1 N3 B3 R5 Q9`), if known.
    pub material_delta_points: Option<i32>,
    /// Actual engine PV after the played move, in SAN (what the opponent can now do).
    pub opponent_pv_san: Vec<String>,
    /// Engine's preferred PV from the pre-move position, in SAN (shown in honest fallback).
    pub best_pv_san: Vec<String>,
    /// Candidate motif findings; only `Confirmed` entries are allowed to feed claims.
    pub motifs: Vec<MotifInput>,
    pub phase: Option<GamePhase>,
}

/// Exact 7-part structured explanation (`docs/SPEC.md` Part 5.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveExplanation {
    /// 1. What you played.
    pub played: String,
    /// 2. What you should have played.
    pub recommended: String,
    /// 3. Why yours was weaker (change in winning chance and material).
    pub why_weaker: String,
    /// 4. What the opponent can now do (the actual PV in SAN).
    pub opponent_line_san: String,
    /// 5. The idea you missed (strictly from confirmed tags, or honest fallback).
    pub missed_idea: String,
    /// 6. How the position changes.
    pub position_change: String,
    /// 7. What to learn (short fixed curated lesson per tag).
    pub lesson: String,
    /// `true` when no confirmed tag was available and the honest fallback was emitted.
    pub used_fallback: bool,
    /// Confirmed canonical tags that actually contributed to `missed_idea` and `lesson`.
    pub confirmed_tags: Vec<String>,
    pub classification: MoveClassification,
}

/// Fixed curated lesson per recognized motif/classification tag (`docs/SPEC.md` Part 5.8).
#[must_use]
pub fn lesson_for_tag(tag: &str) -> Option<&'static str> {
    match tag {
        "knight_fork" => Some(
            "Always watch for knight checks and jumps that hit two valuable pieces at once, especially your king, queen, or rooks.",
        ),
        "queen_fork" | "bishop_fork" | "rook_fork" | "pawn_fork" | "fork" | "double_attack" => {
            Some(
                "Before moving, check whether one enemy piece can attack two of your undefended or higher-value targets at the same time.",
            )
        }
        "pin" | "absolute_pin" => Some(
            "A pinned piece cannot move legally to defend elsewhere; avoid placing pieces on lines with your king.",
        ),
        "relative_pin" => Some(
            "Keep track of pieces shielded only by your queen or rook—if they are attacked again, moving them can drop heavy material.",
        ),
        "skewer" => Some(
            "Avoid lining up your king or queen directly in front of another valuable piece along an open file, rank, or diagonal.",
        ),
        "discovered_attack" => Some(
            "Notice which friendly or enemy pieces sit behind blockers; moving the front piece can unleash a sudden hidden attack.",
        ),
        "hanging_piece" => Some(
            "Do a quick blunder check on every move to confirm none of your pieces are left undefended or under-defended.",
        ),
        "missed_capture" => Some(
            "On every turn, scan all legal captures first so free or under-defended enemy pieces never slip by.",
        ),
        "back_rank" => Some(
            "Give your castled king an escape square (luft) or keep the back rank guarded whenever heavy pieces remain on the board.",
        ),
        "missed_defence" => Some(
            "Ask what your opponent is threatening before carrying out your own plan, and neutralize forcing threats first.",
        ),
        "king_safety" => Some(
            "Think twice before pushing pawns in front of your castled king, as opened lines invite quick attacks.",
        ),
        "pawn_structure" => Some(
            "Avoid creating permanent weaknesses like isolated, doubled, or backward pawns without concrete compensation.",
        ),
        "bad_exchange" => Some(
            "Count every recapture before initiating trades, and make sure the resulting material and position actually favour you.",
        ),
        "endgame_error" => Some(
            "In the endgame, activate your king, push passed pawns carefully, and double-check opposition and stalemate traps.",
        ),
        "positional_inaccuracy" => Some(
            "When tactics are quiet, improve your worst piece, contest key central squares, and limit your opponent's best squares.",
        ),
        "missed_mate" => Some(
            "When the enemy king looks exposed, calculate checks and forcing moves deeply before settling for a slower continuation.",
        ),
        "allowed_mate" => Some(
            "Check your opponent's forcing checks and mating nets on every turn before making a quiet or greedy move.",
        ),
        "missed_win" | "missed_opportunity" => Some(
            "Right after your opponent makes a serious error, pause and search for the forcing continuation that locks in the advantage.",
        ),
        "deflection" => Some(
            "Look for ways to drag a key defender away from its duty—and guard against the same trick targeting your own defenders.",
        ),
        "greek_gift" => Some(
            "When the defender on f6/f3 is missing, watch for bishop sacrifices on h7/h2 followed by a knight check.",
        ),
        "smothered_mate" => Some(
            "A king boxed in by its own pieces is vulnerable to knight checks and queen sacrifices.",
        ),
        _ => None,
    }
}

/// Formats a SAN PV with standard PGN move numbering starting at `move_number` and `side`.
#[must_use]
pub fn format_pv_san(moves: &[String], starting_move_number: u32, starting_side: Color) -> String {
    let mut parts = Vec::with_capacity(moves.len());
    let mut move_num = starting_move_number.max(1);
    let mut side = starting_side;

    for (idx, san) in moves.iter().enumerate() {
        let trimmed = san.trim();
        if trimmed.is_empty() {
            continue;
        }
        match side {
            Color::White => {
                parts.push(format!("{move_num}. {trimmed}"));
                side = Color::Black;
            }
            Color::Black => {
                if idx == 0 {
                    parts.push(format!("{move_num}... {trimmed}"));
                } else {
                    parts.push(trimmed.to_string());
                }
                side = Color::White;
                move_num = move_num.saturating_add(1);
            }
        }
    }

    parts.join(" ")
}

/// Generates a 7-part structured explanation for `Inaccuracy`, `Mistake`, `Blunder`,
/// and `MissedWin` moves. Returns `None` for non-error classifications.
#[must_use]
pub fn generate_explanation(input: &ExplanationInput) -> Option<MoveExplanation> {
    if !input.classification.is_error() {
        return None;
    }

    let config = ClassificationConfig::default();
    let move_prefix = format_single_move(input.move_number, input.mover, &input.played_san);
    let best_prefix = format_single_move(input.move_number, input.mover, &input.best_san);
    let class_label = input.classification.display_label().to_lowercase();
    let symbol = classification_punctuation(input.classification);

    // 1. What you played.
    let played = format!("You played {move_prefix}{symbol} ({class_label}).");

    // 2. What you should have played.
    let recommended = if input.best_san.trim().is_empty() {
        "No stronger alternative move was available.".to_string()
    } else {
        format!("You should have played {best_prefix}.")
    };

    // 3. Why yours was weaker (change in winning chance and material).
    let why_weaker = format_why_weaker(input);

    // 4. What the opponent can now do (actual PV in SAN).
    let opponent_side = input.mover.other();
    let opponent_move_num = match input.mover {
        Color::White => input.move_number,
        Color::Black => input.move_number.saturating_add(1),
    };
    let formatted_opponent_pv =
        format_pv_san(&input.opponent_pv_san, opponent_move_num, opponent_side);
    let opponent_line_san = if formatted_opponent_pv.is_empty() {
        "No follow-up line from the opponent was recorded.".to_string()
    } else {
        format!("Your opponent can now play: {formatted_opponent_pv}.")
    };

    // 5. The idea you missed (strictly from confirmed, recognized tags).
    let (missed_idea, lesson, confirmed_tags, used_fallback) = build_idea_and_lesson(input);

    // 6. How the position changes.
    let position_change = format_position_change(input, &config);

    Some(MoveExplanation {
        played,
        recommended,
        why_weaker,
        opponent_line_san,
        missed_idea,
        position_change,
        lesson,
        used_fallback,
        confirmed_tags,
        classification: input.classification,
    })
}

fn format_single_move(move_number: u32, mover: Color, san: &str) -> String {
    let num = move_number.max(1);
    match mover {
        Color::White => format!("{num}. {san}"),
        Color::Black => format!("{num}... {san}"),
    }
}

const fn classification_punctuation(class: MoveClassification) -> &'static str {
    match class {
        MoveClassification::Inaccuracy => "?!",
        MoveClassification::Mistake => "?",
        MoveClassification::Blunder => "??",
        MoveClassification::MissedWin => "?",
        _ => "",
    }
}

fn format_why_weaker(input: &ExplanationInput) -> String {
    let best_pct = (input.expected_best.clamp(0.0, 1.0) * 100.0).round() as i32;
    let played_pct = (input.expected_played.clamp(0.0, 1.0) * 100.0).round() as i32;
    let drop_pct = (best_pct - played_pct).max(0);

    let material_clause = match input.material_delta_points {
        Some(delta) if delta < 0 => {
            let lost = delta.saturating_abs();
            format!(" and loses about {lost} {} of material", point_word(lost))
        }
        Some(delta) if delta > 0 => {
            format!(" despite gaining {delta} {} of material", point_word(delta))
        }
        Some(_) => " with no immediate material change shown".to_string(),
        None => String::new(),
    };

    if input.move_tags.contains(&MoveTag::AllowedMate)
        && let EvalScore::Mate(m) = input.played_eval.score()
    {
        let n = m.saturating_abs();
        return format!(
            "This move allows forced checkmate in {n} {} (winning chance dropped by {drop_pct} percentage points, from {best_pct}% to {played_pct}%).",
            move_word(n)
        );
    }
    if input.move_tags.contains(&MoveTag::MissedMate)
        && let EvalScore::Mate(m) = input.best_eval.score()
    {
        return format!(
            "This move misses a forced checkmate in {m} {} (winning chance dropped by {drop_pct} percentage points, from {best_pct}% to {played_pct}%{material_clause}).",
            move_word(m)
        );
    }

    let cpl_clause = if input.cpl > 0 {
        format!(" ({} centipawns)", input.cpl)
    } else {
        String::new()
    };

    format!(
        "Your winning chance dropped by {drop_pct} percentage points, from {best_pct}% to {played_pct}%{cpl_clause}{material_clause}."
    )
}

fn build_idea_and_lesson(input: &ExplanationInput) -> (String, String, Vec<String>, bool) {
    // Prefer deterministic engine mate tags first, then confirmed recognized motifs.
    let mut confirmed_tags = Vec::new();
    let mut sentences = Vec::new();

    if input.move_tags.contains(&MoveTag::AllowedMate) {
        confirmed_tags.push("allowed_mate".to_string());
        sentences.push(describe_allowed_mate(input.played_eval));
    }
    if input.move_tags.contains(&MoveTag::MissedMate) {
        confirmed_tags.push("missed_mate".to_string());
        sentences.push(describe_missed_mate(input.best_eval));
    }

    for motif in &input.motifs {
        if motif.confidence != MotifConfidence::Confirmed {
            continue;
        }
        let tag = motif.tag.as_str();
        // Only accept tags backed by curated templates so no unverified free-form claims leak.
        if lesson_for_tag(tag).is_none() {
            continue;
        }
        if !confirmed_tags.iter().any(|t| t == tag) {
            confirmed_tags.push(tag.to_string());
        }
        if let Some(desc) = describe_confirmed_motif(motif) {
            sentences.push(desc);
        }
    }

    if confirmed_tags.is_empty()
        && input.classification == MoveClassification::MissedWin
        && input.move_tags.contains(&MoveTag::MissedOpportunity)
    {
        confirmed_tags.push("missed_opportunity".to_string());
        sentences.push(
            "Your opponent's previous mistake gave you a winning opportunity that you missed."
                .to_string(),
        );
    }

    if confirmed_tags.is_empty() {
        let best_line = if !input.best_pv_san.is_empty() {
            format_pv_san(&input.best_pv_san, input.move_number, input.mover)
        } else {
            format_single_move(input.move_number, input.mover, &input.best_san)
        };
        let fallback = format!("{NO_CLEAR_TACTICAL_REASON_PREFIX} {best_line}");
        return (fallback, FALLBACK_LESSON.to_string(), Vec::new(), true);
    }

    let primary_tag = confirmed_tags[0].as_str();
    let lesson = lesson_for_tag(primary_tag)
        .unwrap_or(FALLBACK_LESSON)
        .to_string();

    (sentences.join(" "), lesson, confirmed_tags, false)
}

fn describe_allowed_mate(played_eval: MoverEval) -> String {
    match played_eval.score() {
        EvalScore::Mate(m) if m < 0 => {
            let n = m.saturating_abs();
            format!("You allowed a forced checkmate in {n} {}.", move_word(n))
        }
        _ => "You allowed a forced checkmate.".to_string(),
    }
}

fn describe_missed_mate(best_eval: MoverEval) -> String {
    match best_eval.score() {
        EvalScore::Mate(m) if m > 0 => {
            format!("You missed a forced checkmate in {m} {}.", move_word(m))
        }
        _ => "You missed a forced checkmate.".to_string(),
    }
}

fn describe_confirmed_motif(motif: &MotifInput) -> Option<String> {
    let (allowed_verb, tag_phrase) = match motif.tag.as_str() {
        "knight_fork" => ("Your move allowed", "a knight fork"),
        "queen_fork" => ("Your move allowed", "a queen fork"),
        "bishop_fork" => ("Your move allowed", "a bishop fork"),
        "rook_fork" => ("Your move allowed", "a rook fork"),
        "pawn_fork" => ("Your move allowed", "a pawn fork"),
        "fork" => ("Your move allowed", "a fork"),
        "double_attack" => ("Your move allowed", "a double attack"),
        "pin" => ("Your move allowed", "a pin"),
        "absolute_pin" => ("Your move allowed", "an absolute pin against the king"),
        "relative_pin" => ("Your move allowed", "a relative pin"),
        "skewer" => ("Your move allowed", "a skewer"),
        "discovered_attack" => ("Your move allowed", "a discovered attack"),
        "hanging_piece" => ("Your move left", "a hanging piece"),
        "missed_capture" => ("Your move overlooked", "a winning capture"),
        "back_rank" => ("Your move allowed", "a back-rank tactic"),
        "missed_defence" => ("Your move overlooked", "a key defensive move"),
        "king_safety" => ("Your move created", "weakened king safety"),
        "pawn_structure" => ("Your move created", "a pawn-structure weakness"),
        "bad_exchange" => ("Your move entered", "an unfavourable exchange"),
        "endgame_error" => ("Your move made", "an endgame mistake"),
        "positional_inaccuracy" => ("Your move made", "a quiet positional concession"),
        "missed_mate" => ("Your move overlooked", "a forced checkmate"),
        "allowed_mate" => ("Your move allowed", "a forced checkmate threat"),
        "missed_win" | "missed_opportunity" => {
            ("Your move overlooked", "a winning tactical opportunity")
        }
        "deflection" => ("Your move allowed", "a deflection tactic"),
        "greek_gift" => (
            "Your move allowed",
            "a bishop sacrifice against the castled king",
        ),
        "smothered_mate" => ("Your move allowed", "a smothered mate pattern"),
        _ => return None,
    };

    let verb = match motif.direction {
        Some(MotifDirection::Missed) => "You missed",
        Some(MotifDirection::Allowed) | None => allowed_verb,
    };

    let mut detail_parts = Vec::new();
    if !motif.pieces.is_empty() {
        detail_parts.push(format!("involving {}", join_list(&motif.pieces)));
    }
    if !motif.squares.is_empty() {
        detail_parts.push(format!("on {}", join_list(&motif.squares)));
    }
    if let Some(delta) = motif.material_delta_points
        && delta != 0
    {
        let pts = delta.saturating_abs();
        detail_parts.push(format!("(about {pts} {} of material)", point_word(pts)));
    }

    if detail_parts.is_empty() {
        Some(format!("{verb} {tag_phrase}."))
    } else {
        Some(format!("{verb} {tag_phrase} {}.", detail_parts.join(" ")))
    }
}

fn format_position_change(input: &ExplanationInput, config: &ClassificationConfig) -> String {
    let before_band = eval_band(input.expected_best, config);
    let after_band = eval_band(input.expected_played, config);
    let before_label = band_label(before_band);
    let after_label = band_label(after_band);
    let before_eval_str = format_mover_eval(input.best_eval);
    let after_eval_str = format_mover_eval(input.played_eval);

    let phase_clause = match input.phase {
        Some(phase) => format!(" in the {}", phase.as_str()),
        None => String::new(),
    };

    if before_band == after_band {
        format!(
            "The position stays {after_label}{phase_clause} (from {before_eval_str} to {after_eval_str})."
        )
    } else {
        format!(
            "The position shifts from {before_label} ({before_eval_str}) to {after_label} ({after_eval_str}){phase_clause}."
        )
    }
}

const fn band_label(band: EvalBand) -> &'static str {
    match band {
        EvalBand::Losing => "losing",
        EvalBand::Equal => "equal",
        EvalBand::Winning => "winning",
    }
}

fn format_mover_eval(eval: MoverEval) -> String {
    match eval.score() {
        EvalScore::Cp(cp) => {
            let pawns = f64::from(cp) / 100.0;
            if cp > 0 {
                format!("+{pawns:.1}")
            } else if cp == 0 {
                "0.0".to_string()
            } else {
                format!("{pawns:.1}")
            }
        }
        EvalScore::Mate(m) if m > 0 => format!("mate in {m}"),
        EvalScore::Mate(m) if m < 0 => format!("getting mated in {}", m.saturating_abs()),
        EvalScore::Mate(_) => "checkmate".to_string(),
    }
}

fn join_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

const fn point_word(n: i32) -> &'static str {
    if n == 1 { "point" } else { "points" }
}

const fn move_word(n: i32) -> &'static str {
    if n == 1 { "move" } else { "moves" }
}
