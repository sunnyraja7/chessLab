// SPDX-License-Identifier: GPL-3.0-or-later

//! Evaluation perspective newtypes, expected score, loss/CPL, accuracy, and
//! 11-step move classification (`docs/SPEC.md` Parts 5.1–5.6, `docs/METRICS.md`,
//! and `docs/DECISIONS.md` ADR-013).

use serde::{Deserialize, Serialize};
use shakmaty::Color;

/// Lichess published curve constant: `1 / (1 + exp(-0.00368208 * clamp(cp, -1000, 1000)))`.
pub const EXPECTED_SCORE_K: f64 = 0.003_682_08;

/// Centipawn clamp used by both expected-score conversion and CPL calculation.
pub const EVAL_CP_CLAMP: i32 = 1000;

/// Lichess move-accuracy scale factor (`docs/SPEC.md` Part 5.5).
pub const ACCURACY_SCALE: f64 = 103.1668;

/// Lichess move-accuracy exponential decay factor (`docs/SPEC.md` Part 5.5).
pub const ACCURACY_DECAY: f64 = -0.04354;

/// Lichess move-accuracy constant offset (`docs/SPEC.md` Part 5.5).
pub const ACCURACY_OFFSET: f64 = -3.1669;

/// Per-move accuracy floor used only inside the harmonic mean (`docs/SPEC.md` Part 5.5).
pub const HARMONIC_MEAN_FLOOR: f64 = 1.0;

/// Current default classifier threshold version (`docs/DECISIONS.md` ADR-013).
pub const CURRENT_CLASSIFIER_VERSION: u32 = 1;

/// Tiny floating-point tolerance so decimal band edges such as `0.80 - 0.65`
/// classify consistently under IEEE-754 arithmetic without shifting real gaps.
const BOUNDARY_EPS: f64 = 1e-12;

/// Engine evaluation score before perspective tagging.
///
/// For `Mate(n)`, positive `n` means the side whose perspective owns the score
/// delivers checkmate in `n` moves; negative `n` means that side gets mated in
/// `|n|` moves. Terminal checkmate delivered on the board should use
/// [`TerminalOutcome::DeliveredCheckmate`] rather than ambiguous `Mate(0)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum EvalScore {
    Cp(i32),
    Mate(i32),
}

impl EvalScore {
    /// Flips perspective between White and Black without overflowing on `i32::MIN`.
    #[must_use]
    pub const fn negate(self) -> Self {
        match self {
            Self::Cp(cp) => Self::Cp(cp.saturating_neg()),
            Self::Mate(m) => Self::Mate(m.saturating_neg()),
        }
    }

    /// Returns `true` when this perspective has a forced mate (`Mate(m)` with `m > 0`).
    #[must_use]
    pub const fn is_forcing_mate(self) -> bool {
        matches!(self, Self::Mate(m) if m > 0)
    }

    /// Returns `true` when this perspective is getting mated (`Mate(m)` with `m < 0`).
    #[must_use]
    pub const fn is_getting_mated(self) -> bool {
        matches!(self, Self::Mate(m) if m < 0)
    }

    /// Maps centipawns clamped to `[-1000, 1000]` and forced mate scores to `±1000`.
    #[must_use]
    pub const fn clamped_cp(self) -> i32 {
        match self {
            Self::Cp(cp) => {
                if cp > EVAL_CP_CLAMP {
                    EVAL_CP_CLAMP
                } else if cp < -EVAL_CP_CLAMP {
                    -EVAL_CP_CLAMP
                } else {
                    cp
                }
            }
            Self::Mate(m) if m > 0 => EVAL_CP_CLAMP,
            Self::Mate(m) if m < 0 => -EVAL_CP_CLAMP,
            Self::Mate(_) => 0,
        }
    }

    /// Total ordering key from worst to best within the same perspective:
    /// faster mate > slower mate > higher cp > lower cp > slower loss > faster loss.
    #[must_use]
    const fn ordering_key(self) -> (u8, i32) {
        match self {
            Self::Mate(m) if m > 0 => (2, m.saturating_neg()),
            Self::Cp(cp) => (1, cp),
            Self::Mate(m) if m < 0 => (0, m.saturating_neg()),
            Self::Mate(_) => (0, 0),
        }
    }
}

/// Evaluation stored strictly from **White's** perspective (`docs/SPEC.md` Part 5.1).
///
/// Intentionally a separate newtype from [`MoverEval`] so the two perspectives
/// cannot be compared or mixed accidentally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WhiteEval(EvalScore);

impl WhiteEval {
    #[must_use]
    pub const fn new(score: EvalScore) -> Self {
        Self(score)
    }

    #[must_use]
    pub const fn cp(cp: i32) -> Self {
        Self(EvalScore::Cp(cp))
    }

    #[must_use]
    pub const fn mate(moves: i32) -> Self {
        Self(EvalScore::Mate(moves))
    }

    #[must_use]
    pub const fn score(self) -> EvalScore {
        self.0
    }

    /// Converts a raw UCI score (side-to-move perspective) into White's perspective.
    #[must_use]
    pub const fn from_uci(side_to_move: Color, uci_score: EvalScore) -> Self {
        match side_to_move {
            Color::White => Self(uci_score),
            Color::Black => Self(uci_score.negate()),
        }
    }

    /// Converts this White-perspective evaluation into the moving side's perspective.
    #[must_use]
    pub const fn to_mover(self, mover: Color) -> MoverEval {
        MoverEval::from_white(self, mover)
    }
}

/// Evaluation expressed strictly from the **mover's** perspective (`docs/SPEC.md` Part 5.1).
///
/// Intentionally a separate newtype from [`WhiteEval`] so the two perspectives
/// cannot be compared or mixed accidentally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MoverEval(EvalScore);

impl MoverEval {
    #[must_use]
    pub const fn new(score: EvalScore) -> Self {
        Self(score)
    }

    #[must_use]
    pub const fn cp(cp: i32) -> Self {
        Self(EvalScore::Cp(cp))
    }

    #[must_use]
    pub const fn mate(moves: i32) -> Self {
        Self(EvalScore::Mate(moves))
    }

    #[must_use]
    pub const fn score(self) -> EvalScore {
        self.0
    }

    /// Converts a [`WhiteEval`] into the perspective of `mover`.
    #[must_use]
    pub const fn from_white(white_eval: WhiteEval, mover: Color) -> Self {
        match mover {
            Color::White => Self(white_eval.0),
            Color::Black => Self(white_eval.0.negate()),
        }
    }

    /// Converts a raw UCI score directly into the perspective of `mover`.
    #[must_use]
    pub const fn from_uci(side_to_move: Color, uci_score: EvalScore, mover: Color) -> Self {
        Self::from_white(WhiteEval::from_uci(side_to_move, uci_score), mover)
    }

    /// Converts this mover-perspective evaluation back into White's perspective.
    #[must_use]
    pub const fn to_white(self, mover: Color) -> WhiteEval {
        match mover {
            Color::White => WhiteEval(self.0),
            Color::Black => WhiteEval(self.0.negate()),
        }
    }

    #[must_use]
    pub const fn is_forcing_mate(self) -> bool {
        self.0.is_forcing_mate()
    }

    #[must_use]
    pub const fn is_getting_mated(self) -> bool {
        self.0.is_getting_mated()
    }

    #[must_use]
    pub const fn clamped_cp(self) -> i32 {
        self.0.clamped_cp()
    }

    /// Returns `true` if `self` is strictly better than `other` for the mover.
    #[must_use]
    pub const fn is_better_than(self, other: Self) -> bool {
        let (a_tier, a_val) = self.0.ordering_key();
        let (b_tier, b_val) = other.0.ordering_key();
        if a_tier != b_tier {
            a_tier > b_tier
        } else {
            a_val > b_val
        }
    }
}

/// Terminal game outcomes handled explicitly by Part 5.2 expected-score rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalOutcome {
    /// The mover just delivered checkmate.
    DeliveredCheckmate,
    /// The mover is checkmated.
    Checkmated,
    /// Stalemate.
    Stalemate,
    /// Dead draw (e.g. insufficient material).
    DeadDraw,
}

impl TerminalOutcome {
    /// Expected score for the mover on a terminal position (`docs/SPEC.md` Part 5.2).
    #[must_use]
    pub const fn expected_score(self) -> f64 {
        match self {
            Self::DeliveredCheckmate => 1.0,
            Self::Checkmated => 0.0,
            Self::Stalemate | Self::DeadDraw => 0.5,
        }
    }

    /// Equivalent centipawn representation for CPL clamping.
    #[must_use]
    pub const fn clamped_cp(self) -> i32 {
        match self {
            Self::DeliveredCheckmate => EVAL_CP_CLAMP,
            Self::Checkmated => -EVAL_CP_CLAMP,
            Self::Stalemate | Self::DeadDraw => 0,
        }
    }
}

/// Lichess expected score for a centipawn value in `[-1000, 1000]` (clamped).
#[must_use]
pub fn expected_score_cp(cp: i32) -> f64 {
    let clamped = f64::from(cp.clamp(-EVAL_CP_CLAMP, EVAL_CP_CLAMP));
    1.0 / (1.0 + (-EXPECTED_SCORE_K * clamped).exp())
}

/// Expected score in `[0.0, 1.0]` from the mover's perspective (`docs/SPEC.md` Part 5.2).
#[must_use]
pub fn expected_score(eval: MoverEval) -> f64 {
    match eval.score() {
        EvalScore::Cp(cp) => expected_score_cp(cp),
        EvalScore::Mate(m) if m > 0 => 1.0,
        EvalScore::Mate(_) => 0.0,
    }
}

/// Expected score in `[0.0, 1.0]` from White's perspective.
#[must_use]
pub fn expected_score_white(eval: WhiteEval) -> f64 {
    expected_score(eval.to_mover(Color::White))
}

/// Expected score in `[0.0, 1.0]` for a terminal position outcome.
#[must_use]
pub const fn expected_score_terminal(outcome: TerminalOutcome) -> f64 {
    outcome.expected_score()
}

/// Per Part 5.3: if `searchmoves` returns a score above `best`, clamp `best = played`.
#[must_use]
pub const fn normalize_best_and_played(
    best: MoverEval,
    played: MoverEval,
) -> (MoverEval, MoverEval) {
    if played.is_better_than(best) {
        (played, played)
    } else {
        (best, played)
    }
}

/// Computes expected-score loss `max(0, E(best) - E(played))` in the mover's perspective.
///
/// If `played` scores better than `best`, `best` is clamped to `played` (loss = `0.0`).
/// If both force checkmate, loss is `0.0` (`slower_mate` incurs zero penalty per ADR-013).
#[must_use]
pub fn compute_loss(best: MoverEval, played: MoverEval) -> f64 {
    let (eff_best, eff_played) = normalize_best_and_played(best, played);
    if eff_best.is_forcing_mate() && eff_played.is_forcing_mate() {
        return 0.0;
    }
    (expected_score(eff_best) - expected_score(eff_played)).max(0.0)
}

/// Computes centipawn loss `max(0, cp(best) - cp(played))` with each side clamped to `±1000`
/// and forced mate scores mapped to `±1000` (`docs/SPEC.md` Part 5.3).
#[must_use]
pub fn compute_cpl(best: MoverEval, played: MoverEval) -> i32 {
    let (eff_best, eff_played) = normalize_best_and_played(best, played);
    (eff_best.clamped_cp() - eff_played.clamped_cp()).max(0)
}

/// Computes per-move accuracy using Lichess's published formula (`docs/SPEC.md` Part 5.5):
/// `clamp(103.1668 * exp(-0.04354 * (100 * loss)) - 3.1669, 0.0, 100.0)`.
#[must_use]
pub fn move_accuracy(loss: f64) -> f64 {
    let safe_loss = if loss.is_finite() { loss.max(0.0) } else { 1.0 };
    let d = 100.0 * safe_loss;
    (ACCURACY_SCALE * (ACCURACY_DECAY * d).exp() + ACCURACY_OFFSET).clamp(0.0, 100.0)
}

/// Computes **ChessLab accuracy** across a player's non-book, non-forced moves:
/// `(arithmetic_mean + harmonic_mean) / 2.0`, flooring each move accuracy at `1.0`
/// solely for the harmonic mean (`docs/SPEC.md` Part 5.5).
///
/// Returns `None` for an empty slice (avoiding division by zero per Part 11).
#[must_use]
pub fn game_accuracy(move_accuracies: &[f64]) -> Option<f64> {
    if move_accuracies.is_empty() {
        return None;
    }
    let n = move_accuracies.len() as f64;
    let arithmetic = move_accuracies.iter().copied().sum::<f64>() / n;
    let harmonic_denom: f64 = move_accuracies
        .iter()
        .map(|&acc| 1.0 / acc.max(HARMONIC_MEAN_FLOOR))
        .sum();
    if harmonic_denom <= 0.0 || !harmonic_denom.is_finite() {
        return None;
    }
    let harmonic = n / harmonic_denom;
    Some((arithmetic + harmonic) / 2.0)
}

/// Evaluation band used by the `Great` move check (`docs/SPEC.md` Part 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvalBand {
    Losing,
    Equal,
    Winning,
}

/// Maps expected score into `losing < 0.35 <= equal <= 0.65 < winning` (configurable).
#[must_use]
pub fn eval_band(expected: f64, config: &ClassificationConfig) -> EvalBand {
    if expected < config.band_losing_upper - BOUNDARY_EPS {
        EvalBand::Losing
    } else if expected > config.band_winning_lower + BOUNDARY_EPS {
        EvalBand::Winning
    } else {
        EvalBand::Equal
    }
}

/// Editable, versioned classification threshold configuration (`docs/SPEC.md` Part 5.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClassificationConfig {
    pub classifier_version: u32,
    pub book_max_loss: f64,
    pub brilliant_max_loss: f64,
    pub brilliant_min_sacrifice_points: i32,
    pub brilliant_min_expected_score: f64,
    pub brilliant_max_non_sac_expected_score: f64,
    pub great_min_gap: f64,
    pub band_losing_upper: f64,
    pub band_winning_lower: f64,
    pub missed_win_min_best: f64,
    pub missed_win_max_played: f64,
    pub missed_win_min_loss: f64,
    pub missed_opportunity_prev_loss: f64,
    pub best_max_loss: f64,
    pub excellent_max_loss: f64,
    pub good_max_loss: f64,
    pub inaccuracy_max_loss: f64,
    pub mistake_max_loss: f64,
}

impl Default for ClassificationConfig {
    fn default() -> Self {
        Self {
            classifier_version: CURRENT_CLASSIFIER_VERSION,
            book_max_loss: 0.05,
            brilliant_max_loss: 0.02,
            brilliant_min_sacrifice_points: 2,
            brilliant_min_expected_score: 0.50,
            brilliant_max_non_sac_expected_score: 0.95,
            great_min_gap: 0.15,
            band_losing_upper: 0.35,
            band_winning_lower: 0.65,
            missed_win_min_best: 0.80,
            missed_win_max_played: 0.65,
            missed_win_min_loss: 0.15,
            missed_opportunity_prev_loss: 0.10,
            best_max_loss: 0.002,
            excellent_max_loss: 0.02,
            good_max_loss: 0.05,
            inaccuracy_max_loss: 0.10,
            mistake_max_loss: 0.20,
        }
    }
}

impl ClassificationConfig {
    /// Restores every threshold and `classifier_version` to its compiled default.
    pub fn reset_to_defaults(&mut self) {
        *self = Self::default();
    }

    /// Serializes thresholds to pretty JSON for storage or Advanced Settings export.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes thresholds from JSON, filling any omitted fields from defaults.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Validates that all configured thresholds are finite, bounded, and monotonic.
    pub fn validate(&self) -> Result<(), String> {
        if self.classifier_version == 0 {
            return Err("classifier_version must be >= 1".to_string());
        }
        if self.brilliant_min_sacrifice_points < 1 {
            return Err("brilliant_min_sacrifice_points must be >= 1".to_string());
        }
        let unit_fields = [
            ("book_max_loss", self.book_max_loss),
            ("brilliant_max_loss", self.brilliant_max_loss),
            (
                "brilliant_min_expected_score",
                self.brilliant_min_expected_score,
            ),
            (
                "brilliant_max_non_sac_expected_score",
                self.brilliant_max_non_sac_expected_score,
            ),
            ("great_min_gap", self.great_min_gap),
            ("band_losing_upper", self.band_losing_upper),
            ("band_winning_lower", self.band_winning_lower),
            ("missed_win_min_best", self.missed_win_min_best),
            ("missed_win_max_played", self.missed_win_max_played),
            ("missed_win_min_loss", self.missed_win_min_loss),
            (
                "missed_opportunity_prev_loss",
                self.missed_opportunity_prev_loss,
            ),
            ("best_max_loss", self.best_max_loss),
            ("excellent_max_loss", self.excellent_max_loss),
            ("good_max_loss", self.good_max_loss),
            ("inaccuracy_max_loss", self.inaccuracy_max_loss),
            ("mistake_max_loss", self.mistake_max_loss),
        ];
        for (name, val) in unit_fields {
            if !val.is_finite() || !(0.0..=1.0).contains(&val) {
                return Err(format!("{name} must be finite and within [0.0, 1.0]"));
            }
        }
        if self.band_losing_upper >= self.band_winning_lower {
            return Err("band_losing_upper must be < band_winning_lower".to_string());
        }
        if !(self.best_max_loss <= self.excellent_max_loss
            && self.excellent_max_loss <= self.good_max_loss
            && self.good_max_loss <= self.inaccuracy_max_loss
            && self.inaccuracy_max_loss <= self.mistake_max_loss)
        {
            return Err(
                "loss thresholds must be monotonic: best <= excellent <= good <= inaccuracy <= mistake"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// Disjoint 11-class move classification (`docs/SPEC.md` Part 5.4 & ADR-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveClassification {
    Book,
    Forced,
    Brilliant,
    Great,
    MissedWin,
    Best,
    Excellent,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
}

impl MoveClassification {
    /// Canonical `snake_case` database/JSON key.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Book => "book",
            Self::Forced => "forced",
            Self::Brilliant => "brilliant",
            Self::Great => "great",
            Self::MissedWin => "missed_win",
            Self::Best => "best",
            Self::Excellent => "excellent",
            Self::Good => "good",
            Self::Inaccuracy => "inaccuracy",
            Self::Mistake => "mistake",
            Self::Blunder => "blunder",
        }
    }

    /// UI display label. Per Part 5.4, `Forced` moves are shown as `"Best"` with a `forced` tag.
    #[must_use]
    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Book => "Book",
            Self::Forced | Self::Best => "Best",
            Self::Brilliant => "Brilliant",
            Self::Great => "Great",
            Self::MissedWin => "Missed win",
            Self::Excellent => "Excellent",
            Self::Good => "Good",
            Self::Inaccuracy => "Inaccuracy",
            Self::Mistake => "Mistake",
            Self::Blunder => "Blunder",
        }
    }

    /// Whether moves in this class are included in accuracy and ACPL calculations.
    #[must_use]
    pub const fn counts_in_accuracy(self) -> bool {
        !matches!(self, Self::Book | Self::Forced)
    }

    /// Whether this class requires a 7-part Part 5.8 explanation.
    #[must_use]
    pub const fn is_error(self) -> bool {
        matches!(
            self,
            Self::Inaccuracy | Self::Mistake | Self::Blunder | Self::MissedWin
        )
    }
}

/// Secondary classification tags stored in `move_analysis.tags_json` (ADR-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveTag {
    Forced,
    MissedOpportunity,
    MissedMate,
    AllowedMate,
    SlowerMate,
}

impl MoveTag {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Forced => "forced",
            Self::MissedOpportunity => "missed_opportunity",
            Self::MissedMate => "missed_mate",
            Self::AllowedMate => "allowed_mate",
            Self::SlowerMate => "slower_mate",
        }
    }
}

/// Sacrifice evidence required by the `Brilliant` classification rule (Part 5.4 item 3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SacrificeInfo {
    /// True when after `m`, opponent SEE can win net material from a N/B/R/Q moved
    /// or deliberately left en prise (after counting material won by `m` itself).
    pub is_real_sacrifice: bool,
    /// Positive net points sacrificed (e.g. `2` for `SEE = -2`, `9` for `SEE = -9`).
    pub net_loss_points: i32,
    /// True when the sacrificed material is trivially regained on the very next move.
    pub trivially_regained_next_move: bool,
    /// Expected score of the best non-sacrificing alternative, if known.
    pub best_non_sac_expected_score: Option<f64>,
    /// True when confirmed by a verification search at 4x the node budget.
    pub verified_4x: bool,
}

/// All inputs required to classify a single played move from position P.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassificationInput {
    pub best_uci: String,
    pub played_uci: String,
    pub best_eval: MoverEval,
    pub played_eval: MoverEval,
    pub second_eval: Option<MoverEval>,
    /// Set when `played` reaches a terminal position (delivered mate, stalemate, dead draw).
    pub played_terminal: Option<TerminalOutcome>,
    pub legal_move_count: usize,
    pub is_in_book: bool,
    pub all_previous_moves_book: bool,
    pub opponent_prev_loss: Option<f64>,
    pub is_obvious_recapture: bool,
    pub is_only_legal_check_evasion: bool,
    pub sacrifice: SacrificeInfo,
}

/// Complete output of [`classify_move`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassificationResult {
    pub classification: MoveClassification,
    pub tags: Vec<MoveTag>,
    pub best_eval: MoverEval,
    pub played_eval: MoverEval,
    pub expected_best: f64,
    pub expected_played: f64,
    pub loss: f64,
    pub cpl: i32,
    /// `None` for `Book` and `Forced` moves (excluded from game accuracy).
    pub move_accuracy: Option<f64>,
    pub counts_in_accuracy: bool,
    pub classifier_version: u32,
}

/// Evaluates Part 5.4's exact 11-step precedence rules (first match wins) and
/// attaches mate/forced/missed-opportunity tags.
#[must_use]
pub fn classify_move(
    input: &ClassificationInput,
    config: &ClassificationConfig,
) -> ClassificationResult {
    let (eff_best, eff_played) = match input.played_terminal {
        Some(TerminalOutcome::DeliveredCheckmate) => (
            if input.best_eval.is_forcing_mate() {
                input.best_eval
            } else {
                MoverEval::mate(1)
            },
            MoverEval::mate(1),
        ),
        Some(TerminalOutcome::Checkmated) => (input.best_eval, MoverEval::mate(0)),
        Some(TerminalOutcome::Stalemate | TerminalOutcome::DeadDraw) => {
            // Best evaluation might still be higher than a draw; handle loss via terminal score.
            (input.best_eval, input.played_eval)
        }
        None => normalize_best_and_played(input.best_eval, input.played_eval),
    };

    let expected_best = match input.played_terminal {
        Some(TerminalOutcome::DeliveredCheckmate) => 1.0,
        _ => expected_score(eff_best),
    };
    let expected_played = match input.played_terminal {
        Some(outcome) => outcome.expected_score(),
        None => expected_score(eff_played),
    };

    let both_forcing_mate = eff_best.is_forcing_mate() && eff_played.is_forcing_mate();
    let loss = if both_forcing_mate
        || matches!(
            input.played_terminal,
            Some(TerminalOutcome::DeliveredCheckmate)
        ) {
        0.0
    } else if let Some(outcome) = input.played_terminal {
        (expected_best - outcome.expected_score()).max(0.0)
    } else {
        (expected_best - expected_played).max(0.0)
    };

    let cpl = match input.played_terminal {
        Some(TerminalOutcome::DeliveredCheckmate) => 0,
        Some(outcome) => (eff_best.clamped_cp() - outcome.clamped_cp()).max(0),
        None => (eff_best.clamped_cp() - eff_played.clamped_cp()).max(0),
    };

    let mut tags = Vec::new();
    let is_pv1 = !input.best_uci.is_empty() && input.played_uci == input.best_uci;

    // Mate tags (in addition to class).
    let terminal_not_mate = matches!(
        input.played_terminal,
        Some(TerminalOutcome::Stalemate | TerminalOutcome::DeadDraw | TerminalOutcome::Checkmated)
    );
    if eff_best.is_forcing_mate()
        && (terminal_not_mate || !eff_played.is_forcing_mate())
        && !matches!(
            input.played_terminal,
            Some(TerminalOutcome::DeliveredCheckmate)
        )
    {
        tags.push(MoveTag::MissedMate);
    }
    if !eff_best.is_getting_mated() && eff_played.is_getting_mated() {
        tags.push(MoveTag::AllowedMate);
    }
    if let (EvalScore::Mate(best_m), EvalScore::Mate(played_m)) =
        (eff_best.score(), eff_played.score())
        && best_m > 0
        && played_m > best_m
    {
        tags.push(MoveTag::SlowerMate);
    }

    let is_brilliant = loss <= config.brilliant_max_loss + BOUNDARY_EPS
        && input.sacrifice.is_real_sacrifice
        && input.sacrifice.net_loss_points >= config.brilliant_min_sacrifice_points
        && !input.sacrifice.trivially_regained_next_move
        && expected_played >= config.brilliant_min_expected_score - BOUNDARY_EPS
        && matches!(
            input.sacrifice.best_non_sac_expected_score,
            Some(alt_e) if alt_e < config.brilliant_max_non_sac_expected_score - BOUNDARY_EPS
        )
        && input.sacrifice.verified_4x;

    let is_great = is_pv1
        && !input.is_obvious_recapture
        && !input.is_only_legal_check_evasion
        && input.second_eval.is_some_and(|second| {
            let expected_second = expected_score(second);
            expected_best - expected_second >= config.great_min_gap - BOUNDARY_EPS
                && eval_band(expected_second, config) < eval_band(expected_best, config)
        });

    let is_missed_win = (expected_best >= config.missed_win_min_best - BOUNDARY_EPS
        || eff_best.is_forcing_mate())
        && expected_played <= config.missed_win_max_played + BOUNDARY_EPS
        && loss >= config.missed_win_min_loss - BOUNDARY_EPS;

    // Exact 11-step precedence (first match wins).
    let classification = if input.is_in_book
        && input.all_previous_moves_book
        && loss <= config.book_max_loss + BOUNDARY_EPS
    {
        MoveClassification::Book
    } else if input.legal_move_count == 1 {
        tags.push(MoveTag::Forced);
        MoveClassification::Forced
    } else if is_brilliant {
        MoveClassification::Brilliant
    } else if is_great {
        MoveClassification::Great
    } else if is_missed_win {
        if input
            .opponent_prev_loss
            .is_some_and(|prev| prev >= config.missed_opportunity_prev_loss - BOUNDARY_EPS)
        {
            tags.push(MoveTag::MissedOpportunity);
        }
        MoveClassification::MissedWin
    } else if is_pv1 || loss <= config.best_max_loss + BOUNDARY_EPS {
        MoveClassification::Best
    } else if loss <= config.excellent_max_loss + BOUNDARY_EPS {
        MoveClassification::Excellent
    } else if loss <= config.good_max_loss + BOUNDARY_EPS {
        MoveClassification::Good
    } else if loss <= config.inaccuracy_max_loss + BOUNDARY_EPS {
        MoveClassification::Inaccuracy
    } else if loss <= config.mistake_max_loss + BOUNDARY_EPS {
        MoveClassification::Mistake
    } else {
        MoveClassification::Blunder
    };

    let counts_in_accuracy = classification.counts_in_accuracy();
    let acc = counts_in_accuracy.then(|| move_accuracy(loss));

    ClassificationResult {
        classification,
        tags,
        best_eval: eff_best,
        played_eval: eff_played,
        expected_best,
        expected_played,
        loss,
        cpl,
        move_accuracy: acc,
        counts_in_accuracy,
        classifier_version: config.classifier_version,
    }
}
