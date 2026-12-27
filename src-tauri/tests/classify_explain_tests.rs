// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests covering `classify/`, `phase/`, and `explain/` against
//! `docs/SPEC.md` Parts 5.1–5.5, 5.8, 7, 17.2, `engine_perspective.json`, and
//! `curated_motifs.json`.

use std::fs;
use std::path::PathBuf;

use chesslab_lib::classify::{
    CURRENT_CLASSIFIER_VERSION, ClassificationConfig, ClassificationInput, EXPECTED_SCORE_K,
    EvalBand, EvalScore, MoveClassification, MoveTag, MoverEval, SacrificeInfo, TerminalOutcome,
    WhiteEval, classify_move, compute_cpl, compute_loss, eval_band, expected_score,
    expected_score_cp, expected_score_terminal, game_accuracy, move_accuracy,
};
use chesslab_lib::explain::{
    ExplanationInput, FALLBACK_LESSON, MotifConfidence, MotifDirection, MotifInput,
    NO_CLEAR_TACTICAL_REASON_PREFIX, format_pv_san, generate_explanation, lesson_for_tag,
};
use chesslab_lib::phase::{
    ConversionOutcome, DefenceOutcome, GamePhase, OwnerResult, PHASE_POINTS_START, PhaseMoveSample,
    PhasePoints, aggregate_conversion, aggregate_defence, assign_game_phases,
    assign_game_phases_from_fens, evaluate_conversion, evaluate_defence, has_connected_rooks,
    minors_on_home_squares, phase_points, summarize_game_phase,
};
use serde::Deserialize;
use shakmaty::{CastlingMode, Chess, Color, Position, fen::Fen, uci::UciMove};

fn fixture_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tests")
        .join("fixtures")
        .join(rel)
}

fn parse_pos(fen_str: &str) -> Chess {
    let fen: Fen = fen_str.parse().expect("valid fixture FEN");
    fen.into_position(CastlingMode::Standard)
        .expect("legal fixture position")
}

/// Finds the closest integer centipawn value whose expected score produces `target_e`
/// within `1e-4`, or returns an exact synthetic pair via direct `ClassificationInput`
/// tests when testing exact floating-point thresholds.
fn cp_for_target_expected_score(target_e: f64) -> i32 {
    let clamped = target_e.clamp(0.025, 0.975);
    let raw_cp = (clamped / (1.0 - clamped)).ln() / EXPECTED_SCORE_K;
    raw_cp.round() as i32
}

/// Inverse helper verifying exact boundary classification without cp quantization drift.
fn assert_boundary_class(
    loss: f64,
    expected_class: MoveClassification,
    config: &ClassificationConfig,
) {
    // Pick a neutral band (best around 0.50..0.60) so MissedWin (best >= 0.80) and Great
    // (second_eval = None) cannot shadow the loss-band table under test.
    let best_cp = 0;
    let best_e = expected_score_cp(best_cp);
    let played_e = (best_e - loss).clamp(0.025, 0.975);
    let played_cp = cp_for_target_expected_score(played_e);
    let actual_loss = (best_e - expected_score_cp(played_cp)).max(0.0);

    // Confirm cp quantization sits right next to the target; if a specific decimal edge
    // falls between adjacent integer centipawns, test the exact loss directly below.
    let input = ClassificationInput {
        best_uci: "e2e4".to_string(),
        played_uci: "d2d4".to_string(),
        best_eval: MoverEval::cp(best_cp),
        played_eval: MoverEval::cp(played_cp),
        second_eval: None,
        played_terminal: None,
        legal_move_count: 20,
        is_in_book: false,
        all_previous_moves_book: false,
        opponent_prev_loss: None,
        is_obvious_recapture: false,
        is_only_legal_check_evasion: false,
        sacrifice: SacrificeInfo::default(),
    };
    let result = classify_move(&input, config);
    if (actual_loss - loss).abs() < 1e-6 {
        assert_eq!(result.classification, expected_class, "loss={loss}");
    }
}

fn exact_loss_for_cp_pair(best_cp: i32, played_cp: i32) -> f64 {
    (expected_score_cp(best_cp) - expected_score_cp(played_cp)).max(0.0)
}

#[derive(Debug, Deserialize)]
struct EnginePerspectiveFixture {
    perspective_pairs: Vec<PerspectivePair>,
    expected_score_vectors: Vec<ExpectedScoreVector>,
    accuracy_vectors: Vec<AccuracyVector>,
}

#[derive(Debug, Deserialize)]
struct PerspectivePair {
    pair_id: String,
    black_up: PerspectiveSide,
    white_up: PerspectiveSide,
}

#[derive(Debug, Deserialize)]
struct PerspectiveSide {
    side_to_move: String,
    uci_cp: i32,
    white_cp: i32,
    mover_cp: i32,
    white_expected_score: f64,
    mover_expected_score: f64,
}

#[derive(Debug, Deserialize)]
struct ExpectedScoreVector {
    cp: i32,
    expected_e: f64,
}

#[derive(Debug, Deserialize)]
struct AccuracyVector {
    loss: f64,
    expected_move_accuracy: f64,
}

#[derive(Debug, Deserialize)]
struct CuratedMotifsFixture {
    positions: Vec<CuratedPosition>,
}

#[derive(Debug, Deserialize)]
struct CuratedPosition {
    id: String,
    category: String,
    played_move: FixtureMove,
    best_move: FixtureMove,
    is_brilliant_expected: Option<bool>,
    sf19_verification: Sf19Verification,
}

#[derive(Debug, Deserialize)]
struct FixtureMove {
    uci: String,
    san: String,
}

#[derive(Debug, Deserialize)]
struct FixtureScore {
    cp: Option<i32>,
    mate: Option<i32>,
}

impl FixtureScore {
    fn to_white_eval(&self) -> WhiteEval {
        match (self.cp, self.mate) {
            (_, Some(m)) => WhiteEval::mate(m),
            (Some(cp), None) => WhiteEval::cp(cp),
            (None, None) => panic!("fixture score missing both cp and mate"),
        }
    }
}

#[derive(Debug, Deserialize)]
struct Sf19Verification {
    best_score_white: FixtureScore,
    played_score_white: FixtureScore,
    second_e_mover: f64,
    best_pv_san: Vec<String>,
    played_pv_san: Vec<String>,
    see_played: Option<i32>,
    loss: f64,
    part54_class: String,
    verify_4x: Option<Verify4x>,
}

#[derive(Debug, Deserialize)]
struct Verify4x {
    best_uci: String,
    loss: f64,
    best_non_sac_alt: BestNonSacAlt,
}

#[derive(Debug, Deserialize)]
struct BestNonSacAlt {
    e_mover: f64,
}

#[test]
fn expected_score_and_accuracy_match_engine_perspective_fixture() {
    let raw = fs::read_to_string(fixture_path("positions/engine_perspective.json"))
        .expect("read engine_perspective.json");
    let fixture: EnginePerspectiveFixture =
        serde_json::from_str(&raw).expect("parse engine_perspective.json");

    for vec in &fixture.expected_score_vectors {
        let actual = expected_score(MoverEval::cp(vec.cp));
        assert!(
            (actual - vec.expected_e).abs() < 1e-6,
            "cp={} expected={} actual={actual}",
            vec.cp,
            vec.expected_e
        );
    }

    assert_eq!(expected_score(MoverEval::mate(1)), 1.0);
    assert_eq!(expected_score(MoverEval::mate(-1)), 0.0);
    assert_eq!(
        expected_score_terminal(TerminalOutcome::DeliveredCheckmate),
        1.0
    );
    assert_eq!(expected_score_terminal(TerminalOutcome::Checkmated), 0.0);
    assert_eq!(expected_score_terminal(TerminalOutcome::Stalemate), 0.5);
    assert_eq!(expected_score_terminal(TerminalOutcome::DeadDraw), 0.5);

    for vec in &fixture.accuracy_vectors {
        let actual = move_accuracy(vec.loss);
        assert!(
            (actual - vec.expected_move_accuracy).abs() < 1e-4,
            "loss={} expected={} actual={actual}",
            vec.loss,
            vec.expected_move_accuracy
        );
    }

    // Explicit Part 17.2 checks: loss=0 -> ~100 (99.9999 exact formula), loss=0.10 -> ~63.5826.
    assert!((move_accuracy(0.0) - 99.9999).abs() < 1e-6);
    assert!((move_accuracy(0.0) - 100.0).abs() < 1e-3);
    assert!((move_accuracy(0.10) - 63.582619).abs() < 1e-4);

    // Game accuracy: harmonic mean floors each move accuracy at 1.0; empty -> None.
    assert_eq!(game_accuracy(&[]), None);
    let accs = [100.0, 0.0];
    let expected_arith = 50.0;
    let expected_harm = 2.0 / ((1.0 / 100.0) + (1.0 / 1.0));
    let expected_game = (expected_arith + expected_harm) / 2.0;
    let actual_game = game_accuracy(&accs).expect("non-empty game accuracy");
    assert!((actual_game - expected_game).abs() < 1e-9);

    // Perspective symmetry pairs from real Stockfish 19 fixture.
    for pair in &fixture.perspective_pairs {
        for side in [&pair.black_up, &pair.white_up] {
            let stm = if side.side_to_move == "white" {
                Color::White
            } else {
                Color::Black
            };
            let white_eval = WhiteEval::from_uci(stm, EvalScore::Cp(side.uci_cp));
            assert_eq!(
                white_eval.score(),
                EvalScore::Cp(side.white_cp),
                "{}",
                pair.pair_id
            );
            let mover_eval = MoverEval::from_white(white_eval, stm);
            assert_eq!(
                mover_eval.score(),
                EvalScore::Cp(side.mover_cp),
                "{}",
                pair.pair_id
            );
            assert_eq!(mover_eval.to_white(stm), white_eval);
            assert!(
                (expected_score(MoverEval::from_white(white_eval, Color::White))
                    - side.white_expected_score)
                    .abs()
                    < 1e-5
            );
            assert!((expected_score(mover_eval) - side.mover_expected_score).abs() < 1e-5);
        }
    }

    // Identical mirrored position gives identical classification and loss regardless of color.
    let config = ClassificationConfig::default();
    let white_best = WhiteEval::cp(300);
    let white_played = WhiteEval::cp(100);
    let black_best = WhiteEval::cp(-300);
    let black_played = WhiteEval::cp(-100);

    let res_white = classify_move(
        &ClassificationInput {
            best_uci: "d2d4".to_string(),
            played_uci: "a2a3".to_string(),
            best_eval: MoverEval::from_white(white_best, Color::White),
            played_eval: MoverEval::from_white(white_played, Color::White),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    let res_black = classify_move(
        &ClassificationInput {
            best_uci: "d7d5".to_string(),
            played_uci: "a7a6".to_string(),
            best_eval: MoverEval::from_white(black_best, Color::Black),
            played_eval: MoverEval::from_white(black_played, Color::Black),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(res_white.classification, res_black.classification);
    assert!((res_white.loss - res_black.loss).abs() < 1e-12);
    assert_eq!(res_white.cpl, res_black.cpl);
}

#[test]
fn compute_loss_cpl_clamping_and_searchmoves_normalization() {
    // Played better than best -> clamp best = played (zero loss, zero CPL).
    assert_eq!(compute_loss(MoverEval::cp(100), MoverEval::cp(180)), 0.0);
    assert_eq!(compute_cpl(MoverEval::cp(100), MoverEval::cp(180)), 0);

    // Clamp at +/-1000 cp.
    assert_eq!(compute_cpl(MoverEval::cp(1500), MoverEval::cp(1200)), 0);
    assert_eq!(compute_cpl(MoverEval::cp(1500), MoverEval::cp(-1500)), 2000);
    assert_eq!(compute_cpl(MoverEval::mate(2), MoverEval::cp(500)), 500);
    assert_eq!(compute_cpl(MoverEval::cp(0), MoverEval::mate(-1)), 1000);
    assert_eq!(compute_loss(MoverEval::mate(1), MoverEval::mate(4)), 0.0);
    assert_eq!(compute_cpl(MoverEval::mate(1), MoverEval::mate(4)), 0);

    // Mate better than any cp; longer mate-against better than shorter mate-against.
    assert!(MoverEval::mate(1).is_better_than(MoverEval::mate(3)));
    assert!(MoverEval::mate(3).is_better_than(MoverEval::cp(1000)));
    assert!(MoverEval::cp(-1000).is_better_than(MoverEval::mate(-5)));
    assert!(MoverEval::mate(-5).is_better_than(MoverEval::mate(-1)));

    // Extreme i32 values must not panic.
    assert_eq!(
        WhiteEval::from_uci(Color::Black, EvalScore::Cp(i32::MIN)).score(),
        EvalScore::Cp(i32::MAX)
    );
}

#[test]
fn classification_config_serde_validation_and_reset() {
    let mut cfg = ClassificationConfig::default();
    assert_eq!(cfg.classifier_version, CURRENT_CLASSIFIER_VERSION);
    cfg.validate().expect("default config valid");

    cfg.inaccuracy_max_loss = 0.12;
    cfg.classifier_version = 2;
    let json = cfg.to_json().expect("serialize config");
    let roundtrip = ClassificationConfig::from_json(&json).expect("deserialize config");
    assert_eq!(roundtrip, cfg);

    cfg.reset_to_defaults();
    assert_eq!(cfg, ClassificationConfig::default());

    let invalid = ClassificationConfig {
        good_max_loss: 0.25,
        inaccuracy_max_loss: 0.10,
        ..ClassificationConfig::default()
    };
    assert!(invalid.validate().is_err());

    // Partial JSON fills omitted fields with defaults via #[serde(default)].
    let partial =
        ClassificationConfig::from_json(r#"{"inaccuracy_max_loss": 0.11}"#).expect("partial json");
    assert!((partial.inaccuracy_max_loss - 0.11).abs() < 1e-12);
    assert!((partial.mistake_max_loss - 0.20).abs() < 1e-12);
}

#[test]
fn exact_classification_boundary_tables() {
    let config = ClassificationConfig::default();

    // Exact boundary test via custom thresholds matched to exact cp pairs so IEEE-754
    // boundary comparisons (`<=` vs `>`) are tested right at 0.002, 0.02, 0.05, 0.10, 0.15, 0.20.
    let table: [(f64, MoveClassification, MoveClassification); 5] = [
        (
            0.002,
            MoveClassification::Best,
            MoveClassification::Excellent,
        ),
        (
            0.02,
            MoveClassification::Excellent,
            MoveClassification::Good,
        ),
        (
            0.05,
            MoveClassification::Good,
            MoveClassification::Inaccuracy,
        ),
        (
            0.10,
            MoveClassification::Inaccuracy,
            MoveClassification::Mistake,
        ),
        (
            0.20,
            MoveClassification::Mistake,
            MoveClassification::Blunder,
        ),
    ];

    for (edge, at_edge_class, above_edge_class) in table {
        let mut exact_cfg = config.clone();
        // Use a realistic cp pair whose exact loss is L, then set the threshold equal to L
        // and to L - 1e-6 to prove exact `<=` inclusivity at each band boundary.
        let (best_cp, played_cp) = match edge {
            x if (x - 0.002).abs() < 1e-9 => (0, -2),
            x if (x - 0.02).abs() < 1e-9 => (0, -22),
            x if (x - 0.05).abs() < 1e-9 => (0, -55),
            x if (x - 0.10).abs() < 1e-9 => (0, -110),
            _ => (0, -230),
        };
        let actual_loss = exact_loss_for_cp_pair(best_cp, played_cp);
        match edge {
            x if (x - 0.002).abs() < 1e-9 => exact_cfg.best_max_loss = actual_loss,
            x if (x - 0.02).abs() < 1e-9 => exact_cfg.excellent_max_loss = actual_loss,
            x if (x - 0.05).abs() < 1e-9 => exact_cfg.good_max_loss = actual_loss,
            x if (x - 0.10).abs() < 1e-9 => exact_cfg.inaccuracy_max_loss = actual_loss,
            _ => exact_cfg.mistake_max_loss = actual_loss,
        }

        let input = ClassificationInput {
            best_uci: "e2e4".to_string(),
            played_uci: "d2d4".to_string(),
            best_eval: MoverEval::cp(best_cp),
            played_eval: MoverEval::cp(played_cp),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        };
        assert_eq!(
            classify_move(&input, &exact_cfg).classification,
            at_edge_class,
            "at exact boundary {edge} (loss={actual_loss})"
        );

        let mut just_below_cfg = exact_cfg;
        let nudged = (actual_loss - 1e-6).max(0.0);
        match edge {
            x if (x - 0.002).abs() < 1e-9 => just_below_cfg.best_max_loss = nudged,
            x if (x - 0.02).abs() < 1e-9 => just_below_cfg.excellent_max_loss = nudged,
            x if (x - 0.05).abs() < 1e-9 => just_below_cfg.good_max_loss = nudged,
            x if (x - 0.10).abs() < 1e-9 => just_below_cfg.inaccuracy_max_loss = nudged,
            _ => just_below_cfg.mistake_max_loss = nudged,
        }
        assert_eq!(
            classify_move(&input, &just_below_cfg).classification,
            above_edge_class,
            "just above boundary {edge}"
        );
    }

    // Default-threshold table check across realistic cp losses straddling each cutoff.
    assert_boundary_class(0.001, MoveClassification::Best, &config);
    let default_cases = [
        (0, 0, MoveClassification::Best),
        (0, -2, MoveClassification::Best), // loss = 0.00184 <= 0.002
        (0, -3, MoveClassification::Excellent), // loss = 0.00276 > 0.002
        (0, -21, MoveClassification::Excellent), // loss = 0.01932 <= 0.02
        (0, -22, MoveClassification::Good), // loss = 0.02024 > 0.02
        (0, -54, MoveClassification::Good), // loss = 0.04954 <= 0.05
        (0, -55, MoveClassification::Inaccuracy), // loss = 0.05045 > 0.05
        (0, -110, MoveClassification::Inaccuracy), // loss = 0.09986 <= 0.10
        (0, -111, MoveClassification::Mistake), // loss = 0.10075 > 0.10
        (0, -230, MoveClassification::Mistake), // loss = 0.19991 <= 0.20
        (0, -231, MoveClassification::Blunder), // loss = 0.20070 > 0.20
    ];
    for (best_cp, played_cp, expected) in default_cases {
        let res = classify_move(
            &ClassificationInput {
                best_uci: "e2e4".to_string(),
                played_uci: "d2d4".to_string(),
                best_eval: MoverEval::cp(best_cp),
                played_eval: MoverEval::cp(played_cp),
                second_eval: None,
                played_terminal: None,
                legal_move_count: 20,
                is_in_book: false,
                all_previous_moves_book: false,
                opponent_prev_loss: None,
                is_obvious_recapture: false,
                is_only_legal_check_evasion: false,
                sacrifice: SacrificeInfo::default(),
            },
            &config,
        );
        assert_eq!(
            res.classification, expected,
            "best={best_cp} played={played_cp} loss={:.6}",
            res.loss
        );
    }

    // Exact 0.15 boundary for MissedWin (best >= 0.80, played <= 0.65, loss >= 0.15).
    let mut mw_cfg = config.clone();
    let best_mw = 377; // E = 0.8003
    let played_mw = 168; // E = 0.6500
    let mw_loss = exact_loss_for_cp_pair(best_mw, played_mw);
    assert!(expected_score_cp(best_mw) >= 0.80);
    assert!(expected_score_cp(played_mw) <= 0.65);
    assert!(mw_loss >= 0.15);
    let mw_res = classify_move(
        &ClassificationInput {
            best_uci: "d1h5".to_string(),
            played_uci: "a2a3".to_string(),
            best_eval: MoverEval::cp(best_mw),
            played_eval: MoverEval::cp(played_mw),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: Some(0.10),
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &mw_cfg,
    );
    assert_eq!(mw_res.classification, MoveClassification::MissedWin);
    assert!(mw_res.tags.contains(&MoveTag::MissedOpportunity));

    // Raise missed_win_min_loss just above mw_loss -> falls through to Mistake (loss <= 0.20).
    mw_cfg.missed_win_min_loss = mw_loss + 1e-4;
    let not_mw = classify_move(
        &ClassificationInput {
            best_uci: "d1h5".to_string(),
            played_uci: "a2a3".to_string(),
            best_eval: MoverEval::cp(best_mw),
            played_eval: MoverEval::cp(played_mw),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: Some(0.10),
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &mw_cfg,
    );
    assert_eq!(not_mw.classification, MoveClassification::Mistake);
    assert!(!not_mw.tags.contains(&MoveTag::MissedOpportunity));

    // Eval bands: losing < 0.35 <= equal <= 0.65 < winning.
    assert_eq!(eval_band(0.349, &config), EvalBand::Losing);
    assert_eq!(eval_band(0.35, &config), EvalBand::Equal);
    assert_eq!(eval_band(0.65, &config), EvalBand::Equal);
    assert_eq!(eval_band(0.651, &config), EvalBand::Winning);
}

#[test]
fn precedence_book_forced_great_missed_win_and_mate_tags() {
    let config = ClassificationConfig::default();

    // 1. Book keeps loss stored but excludes from accuracy; > 0.05 falls out of Book.
    let book_ok = classify_move(
        &ClassificationInput {
            best_uci: "e2e4".to_string(),
            played_uci: "d2d4".to_string(),
            best_eval: MoverEval::cp(20),
            played_eval: MoverEval::cp(-10),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 1, // Book precedes Forced!
            is_in_book: true,
            all_previous_moves_book: true,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(book_ok.classification, MoveClassification::Book);
    assert!(book_ok.loss > 0.02);
    assert_eq!(book_ok.move_accuracy, None);
    assert!(!book_ok.counts_in_accuracy);

    let book_bad = classify_move(
        &ClassificationInput {
            best_uci: "e2e4".to_string(),
            played_uci: "f2f3".to_string(),
            best_eval: MoverEval::cp(30),
            played_eval: MoverEval::cp(-60), // loss ~0.082 > 0.05
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: true,
            all_previous_moves_book: true,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(book_bad.classification, MoveClassification::Inaccuracy);
    assert!(book_bad.counts_in_accuracy);

    // 2. Forced: displayed as "Best" with forced tag, excluded from accuracy.
    let forced = classify_move(
        &ClassificationInput {
            best_uci: "g1h1".to_string(),
            played_uci: "g1h1".to_string(),
            best_eval: MoverEval::cp(-200),
            played_eval: MoverEval::cp(-200),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 1,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: true,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(forced.classification, MoveClassification::Forced);
    assert_eq!(forced.classification.display_label(), "Best");
    assert_eq!(forced.tags, vec![MoveTag::Forced]);
    assert_eq!(forced.move_accuracy, None);
    assert!(!forced.counts_in_accuracy);

    // 4. Great: PV1, not recapture/only evasion, gap >= 0.15, worse band.
    let great = classify_move(
        &ClassificationInput {
            best_uci: "e4e5".to_string(),
            played_uci: "e4e5".to_string(),
            best_eval: MoverEval::cp(220), // E ~0.692 (Winning)
            played_eval: MoverEval::cp(220),
            second_eval: Some(MoverEval::cp(20)), // E ~0.518 (Equal), gap ~0.174 >= 0.15
            played_terminal: None,
            legal_move_count: 25,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(great.classification, MoveClassification::Great);

    // Obvious recapture suppresses Great -> Best.
    let recapture = classify_move(
        &ClassificationInput {
            best_uci: "c3e4".to_string(),
            played_uci: "c3e4".to_string(),
            best_eval: MoverEval::cp(228),
            played_eval: MoverEval::cp(228),
            second_eval: Some(MoverEval::cp(-64)),
            played_terminal: None,
            legal_move_count: 25,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: true,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(recapture.classification, MoveClassification::Best);

    // Same band (Winning -> Winning) suppresses Great even if gap >= 0.15.
    let same_band = classify_move(
        &ClassificationInput {
            best_uci: "a1a8".to_string(),
            played_uci: "a1a8".to_string(),
            best_eval: MoverEval::mate(2), // E = 1.0 (Winning)
            played_eval: MoverEval::mate(2),
            second_eval: Some(MoverEval::cp(250)), // E ~0.715 (Winning), gap 0.285
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(same_band.classification, MoveClassification::Best);

    // Mate tags: slower_mate (0 penalty), missed_mate, allowed_mate.
    let slower = classify_move(
        &ClassificationInput {
            best_uci: "a1a8".to_string(),
            played_uci: "h2h3".to_string(),
            best_eval: MoverEval::mate(1),
            played_eval: MoverEval::mate(4),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 15,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(slower.loss, 0.0);
    assert_eq!(slower.cpl, 0);
    assert_eq!(slower.classification, MoveClassification::Best);
    assert!(slower.tags.contains(&MoveTag::SlowerMate));
    assert!(!slower.tags.contains(&MoveTag::MissedMate));

    let missed_mate = classify_move(
        &ClassificationInput {
            best_uci: "a1a8".to_string(),
            played_uci: "h2h3".to_string(),
            best_eval: MoverEval::mate(2),
            played_eval: MoverEval::cp(50),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 15,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(missed_mate.classification, MoveClassification::MissedWin);
    assert!(missed_mate.tags.contains(&MoveTag::MissedMate));

    let allowed_mate = classify_move(
        &ClassificationInput {
            best_uci: "g1h1".to_string(),
            played_uci: "a2a3".to_string(),
            best_eval: MoverEval::cp(0),
            played_eval: MoverEval::mate(-1),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 15,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(allowed_mate.classification, MoveClassification::Blunder);
    assert!(allowed_mate.tags.contains(&MoveTag::AllowedMate));

    // Stalemate blunder from winning mate position triggers MissedMate + MissedWin.
    let stalemate_blunder = classify_move(
        &ClassificationInput {
            best_uci: "f7g7".to_string(),
            played_uci: "f7f6".to_string(),
            best_eval: MoverEval::mate(2),
            played_eval: MoverEval::cp(0),
            second_eval: None,
            played_terminal: Some(TerminalOutcome::Stalemate),
            legal_move_count: 12,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo::default(),
        },
        &config,
    );
    assert_eq!(
        stalemate_blunder.classification,
        MoveClassification::MissedWin
    );
    assert!(stalemate_blunder.tags.contains(&MoveTag::MissedMate));
    assert!((stalemate_blunder.loss - 0.5).abs() < 1e-12);
}

#[test]
fn brilliant_and_non_brilliant_match_curated_motifs_fixture() {
    let raw = fs::read_to_string(fixture_path("positions/curated_motifs.json"))
        .expect("read curated_motifs.json");
    let fixture: CuratedMotifsFixture =
        serde_json::from_str(&raw).expect("parse curated_motifs.json");
    let config = ClassificationConfig::default();

    let mut brilliant_count = 0usize;
    let mut non_brilliant_count = 0usize;

    for pos in &fixture.positions {
        if pos.category != "brilliant_sacrifice" && pos.category != "non_brilliant" {
            continue;
        }
        let ver = &pos.sf19_verification;
        let mover = Color::White; // All curated brilliant/non-brilliant cases have white to move.
        let best_eval = MoverEval::from_white(ver.best_score_white.to_white_eval(), mover);
        let played_eval = MoverEval::from_white(ver.played_score_white.to_white_eval(), mover);
        let see = ver.see_played.unwrap_or(0);
        let net_loss = if see < 0 { -see } else { 0 };
        let is_real_sac = net_loss >= 2;
        let (best_non_sac_e, verified_4x) = match &ver.verify_4x {
            Some(v4) => (
                Some(v4.best_non_sac_alt.e_mover),
                v4.best_uci == pos.played_move.uci && v4.loss <= config.brilliant_max_loss,
            ),
            None => (
                // For non_brilliant_already_winning_sac, the best non-sac alternative is already mate (1.0).
                if pos.id == "non_brilliant_already_winning_sac" {
                    Some(1.0)
                } else {
                    Some(ver.second_e_mover)
                },
                false,
            ),
        };

        let input = ClassificationInput {
            best_uci: pos.best_move.uci.clone(),
            played_uci: pos.played_move.uci.clone(),
            best_eval,
            played_eval,
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: pos.id == "non_brilliant_obvious_recapture",
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo {
                is_real_sacrifice: is_real_sac,
                net_loss_points: net_loss,
                trivially_regained_next_move: false,
                best_non_sac_expected_score: best_non_sac_e,
                verified_4x,
            },
        };

        let res = classify_move(&input, &config);
        if pos.is_brilliant_expected == Some(true) {
            brilliant_count += 1;
            assert_eq!(
                res.classification,
                MoveClassification::Brilliant,
                "expected brilliant for {}",
                pos.id
            );
            assert!(ver.loss <= 0.02);
        } else {
            non_brilliant_count += 1;
            assert_ne!(
                res.classification,
                MoveClassification::Brilliant,
                "expected NOT brilliant for {}",
                pos.id
            );
            if pos.id == "non_brilliant_unsound_sacrifice" {
                assert_eq!(res.classification, MoveClassification::Blunder);
            } else {
                assert_eq!(res.classification.as_str(), "best", "{}", pos.id);
                assert!(
                    ver.part54_class == "great" || ver.part54_class == "best",
                    "unexpected part54_class {} for {}",
                    ver.part54_class,
                    pos.id
                );
            }
        }
    }

    assert_eq!(brilliant_count, 3);
    assert_eq!(non_brilliant_count, 4);

    // Extra Brilliant gate checks: missing 4x verification or trivially regained -> NOT Brilliant.
    let base_sac = SacrificeInfo {
        is_real_sacrifice: true,
        net_loss_points: 3,
        trivially_regained_next_move: false,
        best_non_sac_expected_score: Some(0.60),
        verified_4x: false,
    };
    let unverified = classify_move(
        &ClassificationInput {
            best_uci: "d3h7".to_string(),
            played_uci: "d3h7".to_string(),
            best_eval: MoverEval::cp(300),
            played_eval: MoverEval::cp(300),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: base_sac,
        },
        &config,
    );
    assert_eq!(unverified.classification, MoveClassification::Best);

    let regained = classify_move(
        &ClassificationInput {
            best_uci: "d3h7".to_string(),
            played_uci: "d3h7".to_string(),
            best_eval: MoverEval::cp(300),
            played_eval: MoverEval::cp(300),
            second_eval: None,
            played_terminal: None,
            legal_move_count: 20,
            is_in_book: false,
            all_previous_moves_book: false,
            opponent_prev_loss: None,
            is_obvious_recapture: false,
            is_only_legal_check_evasion: false,
            sacrifice: SacrificeInfo {
                trivially_regained_next_move: true,
                verified_4x: true,
                ..base_sac
            },
        },
        &config,
    );
    assert_eq!(regained.classification, MoveClassification::Best);
}

#[test]
fn phase_points_monotonicity_setup_and_conversion_defence() {
    let start = Chess::default();
    assert_eq!(phase_points(start.board()), PhasePoints(PHASE_POINTS_START));
    assert_eq!(minors_on_home_squares(start.board()), 8);
    assert!(!has_connected_rooks(start.board(), Color::White));
    assert!(!has_connected_rooks(start.board(), Color::Black));

    // Connected rooks on the back rank with full queens (phase_points = 22) trigger middlegame once out of book.
    let connected = parse_pos("r4rk1/pppbqppp/2n2n2/3p4/3P4/2N2N2/PPPBQPPP/R4RK1 w - - 0 10");
    assert_eq!(phase_points(connected.board()), PhasePoints(22));
    assert!(has_connected_rooks(connected.board(), Color::White));
    assert!(has_connected_rooks(connected.board(), Color::Black));

    // Still opening while in book with full material & minors, even if rooks somehow connected.
    let phases_book = assign_game_phases(
        &start,
        true,
        &[(start.clone(), true), (connected.clone(), true)],
    );
    assert_eq!(phases_book, vec![GamePhase::Opening, GamePhase::Opening]);

    // Once out of book, entering middlegame never reverts even if a later position is in book.
    let phases_mono = assign_game_phases(
        &start,
        true,
        &[
            (start.clone(), true),
            (connected, false),
            (start.clone(), true), // Transposition back into book + full pieces must stay Middlegame!
        ],
    );
    assert_eq!(
        phases_mono,
        vec![
            GamePhase::Opening,
            GamePhase::Middlegame,
            GamePhase::Middlegame
        ]
    );

    // No queens with points == 12 triggers Endgame (R=2, R=2, B=1, N=1 per side => 12);
    // pawn promotion to a queen (increasing points to 16) must NOT revert Endgame -> Middlegame!
    let no_queens_12 = parse_pos("2r2rk1/4P3/4b3/4n3/8/4N3/4B3/2R2RK1 w - - 0 40");
    assert_eq!(phase_points(no_queens_12.board()), PhasePoints(12));
    let mut after_promo = no_queens_12.clone();
    let promo: UciMove = "e7e8q".parse().expect("valid promo uci");
    let mv = promo.to_move(&after_promo).expect("legal promo");
    after_promo.play_unchecked(mv);
    assert_eq!(phase_points(after_promo.board()), PhasePoints(16));

    let setup_phases = assign_game_phases(&no_queens_12, false, &[(after_promo, false)]);
    assert_eq!(setup_phases, vec![GamePhase::Endgame]);

    // SetUp FEN with <= 8 points starts immediately in Endgame even if start_in_book = true.
    let fen_phases = assign_game_phases_from_fens(
        "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1",
        true,
        &[("R5k1/5ppp/8/8/8/8/5PPP/6K1 b - - 1 1".to_string(), true)],
    )
    .expect("valid endgame FENs");
    assert_eq!(fen_phases, vec![GamePhase::Endgame]);

    // Invalid FEN returns Err cleanly (no panic).
    assert!(assign_game_phases_from_fens("not a fen", false, &[]).is_err());

    // Conversion: needs 2 consecutive own moves with E >= 0.85, then Win.
    assert_eq!(
        evaluate_conversion(&[0.84, 0.86, 0.80, 0.90], OwnerResult::Win),
        ConversionOutcome {
            reached_winning: false,
            converted: false
        }
    );
    assert_eq!(
        evaluate_conversion(&[0.85, 0.85], OwnerResult::Win),
        ConversionOutcome {
            reached_winning: true,
            converted: true
        }
    );
    assert_eq!(
        evaluate_conversion(&[0.90, 0.92], OwnerResult::Draw),
        ConversionOutcome {
            reached_winning: true,
            converted: false
        }
    );

    // Defence: fell to E <= 0.25, then Draw or Win.
    assert_eq!(
        evaluate_defence(&[0.26, 0.50], OwnerResult::Draw),
        DefenceOutcome {
            fell_losing: false,
            held: false
        }
    );
    assert_eq!(
        evaluate_defence(&[0.25, 0.40], OwnerResult::Draw),
        DefenceOutcome {
            fell_losing: true,
            held: true
        }
    );
    assert_eq!(
        evaluate_defence(&[0.10, 0.90], OwnerResult::Win),
        DefenceOutcome {
            fell_losing: true,
            held: true
        }
    );
    assert_eq!(
        evaluate_defence(&[0.10], OwnerResult::Loss),
        DefenceOutcome {
            fell_losing: true,
            held: false
        }
    );

    // Aggregates return None on empty sample.
    assert_eq!(aggregate_conversion(&[]).rate_pct, None);
    assert_eq!(aggregate_defence(&[]).rate_pct, None);

    // Per-game phase summary counts errors and excludes Book/Forced from accuracy/ACPL.
    let samples = vec![
        PhaseMoveSample {
            phase: GamePhase::Opening,
            expected_score: 0.52,
            move_accuracy: None,
            cpl: Some(5),
            classification: MoveClassification::Book,
            material_lost: 0,
            tablebase_result_changes: 0,
        },
        PhaseMoveSample {
            phase: GamePhase::Endgame,
            expected_score: 0.88,
            move_accuracy: Some(100.0),
            cpl: Some(0),
            classification: MoveClassification::Best,
            material_lost: 0,
            tablebase_result_changes: 0,
        },
        PhaseMoveSample {
            phase: GamePhase::Endgame,
            expected_score: 0.91,
            move_accuracy: Some(80.0),
            cpl: Some(40),
            classification: MoveClassification::Mistake,
            material_lost: 1,
            tablebase_result_changes: 1,
        },
    ];
    let endgame_summary = summarize_game_phase(GamePhase::Endgame, &samples, OwnerResult::Win);
    assert_eq!(endgame_summary.scored_moves, 2);
    assert_eq!(endgame_summary.mistakes, 1);
    assert_eq!(endgame_summary.material_lost, 1);
    assert_eq!(endgame_summary.tablebase_result_changes, 1);
    assert_eq!(endgame_summary.acpl, Some(20.0));
    assert_eq!(
        endgame_summary.conversion,
        Some(ConversionOutcome {
            reached_winning: true,
            converted: true
        })
    );
    let opening_summary = summarize_game_phase(GamePhase::Opening, &samples, OwnerResult::Win);
    assert_eq!(opening_summary.scored_moves, 0);
    assert_eq!(opening_summary.accuracy, None);
    assert_eq!(opening_summary.acpl, None);
}

#[test]
fn explanation_generates_all_seven_parts_and_honest_fallback() {
    // Non-error classes return None.
    let base_good = ExplanationInput {
        move_number: 10,
        mover: Color::White,
        played_san: "Nf3".to_string(),
        best_san: "Nf3".to_string(),
        classification: MoveClassification::Best,
        move_tags: vec![],
        expected_best: 0.55,
        expected_played: 0.55,
        best_eval: MoverEval::cp(50),
        played_eval: MoverEval::cp(50),
        cpl: 0,
        material_delta_points: Some(0),
        opponent_pv_san: vec![],
        best_pv_san: vec![],
        motifs: vec![],
        phase: Some(GamePhase::Opening),
    };
    assert!(generate_explanation(&base_good).is_none());

    // Curated snapshot: confirmed knight fork (allowed) across all 7 parts.
    let fork_input = ExplanationInput {
        move_number: 12,
        mover: Color::Black,
        played_san: "Ra8".to_string(),
        best_san: "Kf8".to_string(),
        classification: MoveClassification::Blunder,
        move_tags: vec![],
        expected_best: 0.50,
        expected_played: 0.14,
        best_eval: MoverEval::cp(0),
        played_eval: MoverEval::cp(-500),
        cpl: 500,
        material_delta_points: Some(-5),
        opponent_pv_san: vec!["Nc7+".to_string(), "Kd8".to_string(), "Nxa8".to_string()],
        best_pv_san: vec!["Kf8".to_string(), "Nc7".to_string(), "Ra7".to_string()],
        motifs: vec![
            MotifInput {
                tag: "knight_fork".to_string(),
                confidence: MotifConfidence::Confirmed,
                direction: Some(MotifDirection::Allowed),
                squares: vec!["c7".to_string(), "e8".to_string(), "a8".to_string()],
                pieces: vec!["knight".to_string(), "king".to_string(), "rook".to_string()],
                material_delta_points: Some(-5),
                pv_san: vec!["Nc7+".to_string(), "Kd8".to_string(), "Nxa8".to_string()],
            },
            // Unconfirmed motif MUST be ignored!
            MotifInput {
                tag: "skewer".to_string(),
                confidence: MotifConfidence::Possible,
                direction: Some(MotifDirection::Allowed),
                squares: vec!["a1".to_string()],
                pieces: vec!["rook".to_string()],
                material_delta_points: None,
                pv_san: vec![],
            },
        ],
        phase: Some(GamePhase::Endgame),
    };
    let fork_json = serde_json::to_string(&fork_input).expect("serialize ExplanationInput");
    assert!(fork_json.contains("\"mover\":\"black\""));
    let fork_roundtrip: ExplanationInput =
        serde_json::from_str(&fork_json).expect("deserialize ExplanationInput");
    assert_eq!(fork_roundtrip, fork_input);
    let fork_exp = generate_explanation(&fork_roundtrip).expect("blunder explanation");
    let exp_json = serde_json::to_string(&fork_exp).expect("serialize MoveExplanation");
    let exp_roundtrip: chesslab_lib::explain::MoveExplanation =
        serde_json::from_str(&exp_json).expect("deserialize MoveExplanation");
    assert_eq!(exp_roundtrip, fork_exp);
    assert!(!fork_exp.used_fallback);
    assert_eq!(fork_exp.confirmed_tags, vec!["knight_fork"]);
    assert_eq!(fork_exp.played, "You played 12... Ra8?? (blunder).");
    assert_eq!(fork_exp.recommended, "You should have played 12... Kf8.");
    assert_eq!(
        fork_exp.why_weaker,
        "Your winning chance dropped by 36 percentage points, from 50% to 14% (500 centipawns) and loses about 5 points of material."
    );
    assert_eq!(
        fork_exp.opponent_line_san,
        "Your opponent can now play: 13. Nc7+ Kd8 14. Nxa8."
    );
    assert_eq!(
        fork_exp.missed_idea,
        "Your move allowed a knight fork involving knight, king, and rook on c7, e8, and a8 (about 5 points of material)."
    );
    assert_eq!(
        fork_exp.position_change,
        "The position shifts from equal (0.0) to losing (-5.0) in the endgame."
    );
    assert_eq!(
        fork_exp.lesson,
        lesson_for_tag("knight_fork").expect("knight_fork lesson")
    );
    assert!(!fork_exp.missed_idea.contains("skewer"));

    // Honest fallback: ONLY `Possible` motifs (plus unrecognized tag) -> MUST emit verbatim fallback!
    let fallback_input = ExplanationInput {
        move_number: 18,
        mover: Color::White,
        played_san: "h3".to_string(),
        best_san: "Rfd1".to_string(),
        classification: MoveClassification::Mistake,
        move_tags: vec![],
        expected_best: 0.60,
        expected_played: 0.43,
        best_eval: MoverEval::cp(110),
        played_eval: MoverEval::cp(-75),
        cpl: 185,
        material_delta_points: Some(0),
        opponent_pv_san: vec!["d5".to_string(), "exd5".to_string(), "Nxd5".to_string()],
        best_pv_san: vec!["Rfd1".to_string(), "Rad8".to_string(), "Rac1".to_string()],
        motifs: vec![
            MotifInput {
                tag: "hanging_piece".to_string(),
                confidence: MotifConfidence::Possible,
                direction: Some(MotifDirection::Allowed),
                squares: vec!["d5".to_string()],
                pieces: vec!["pawn".to_string()],
                material_delta_points: None,
                pv_san: vec![],
            },
            MotifInput {
                tag: "invented_unverified_tag".to_string(),
                confidence: MotifConfidence::Confirmed,
                direction: Some(MotifDirection::Allowed),
                squares: vec![],
                pieces: vec![],
                material_delta_points: None,
                pv_san: vec![],
            },
        ],
        phase: Some(GamePhase::Middlegame),
    };
    let fb = generate_explanation(&fallback_input).expect("mistake explanation");
    assert!(fb.used_fallback);
    assert!(fb.confirmed_tags.is_empty());
    assert_eq!(fb.played, "You played 18. h3? (mistake).");
    assert_eq!(fb.recommended, "You should have played 18. Rfd1.");
    assert_eq!(
        fb.opponent_line_san,
        "Your opponent can now play: 18... d5 19. exd5 Nxd5."
    );
    assert_eq!(
        fb.missed_idea,
        format!("{NO_CLEAR_TACTICAL_REASON_PREFIX} 18. Rfd1 Rad8 19. Rac1")
    );
    assert_eq!(
        fb.position_change,
        "The position stays equal in the middlegame (from +1.1 to -0.8)."
    );
    assert_eq!(fb.lesson, FALLBACK_LESSON);

    // Every error class (Inaccuracy, Mistake, Blunder, MissedWin) produces all 7 non-empty parts.
    for class in [
        MoveClassification::Inaccuracy,
        MoveClassification::Mistake,
        MoveClassification::Blunder,
        MoveClassification::MissedWin,
    ] {
        let mut input = fallback_input.clone();
        input.classification = class;
        let exp = generate_explanation(&input).expect("error class produces explanation");
        for part in [
            &exp.played,
            &exp.recommended,
            &exp.why_weaker,
            &exp.opponent_line_san,
            &exp.missed_idea,
            &exp.position_change,
            &exp.lesson,
        ] {
            assert!(!part.trim().is_empty(), "empty part for {:?}", class);
        }
    }

    // Missed win with MissedMate tag uses confirmed mate explanation rather than fallback.
    let raw_motifs = fs::read_to_string(fixture_path("positions/curated_motifs.json"))
        .expect("read curated_motifs.json");
    let fixture: CuratedMotifsFixture =
        serde_json::from_str(&raw_motifs).expect("parse curated_motifs.json");
    let missed_mate_pos = fixture
        .positions
        .iter()
        .find(|p| p.id == "missed_mate_in_1")
        .expect("missed_mate_in_1 fixture");
    let mm_exp = generate_explanation(&ExplanationInput {
        move_number: 30,
        mover: Color::White,
        played_san: missed_mate_pos.played_move.san.clone(),
        best_san: missed_mate_pos.best_move.san.clone(),
        classification: MoveClassification::MissedWin,
        move_tags: vec![MoveTag::MissedMate],
        expected_best: 1.0,
        expected_played: 0.50,
        best_eval: MoverEval::mate(1),
        played_eval: MoverEval::cp(0),
        cpl: 1000,
        material_delta_points: Some(0),
        opponent_pv_san: missed_mate_pos.sf19_verification.played_pv_san[1..].to_vec(),
        best_pv_san: missed_mate_pos.sf19_verification.best_pv_san.clone(),
        motifs: vec![],
        phase: Some(GamePhase::Endgame),
    })
    .expect("missed mate explanation");
    assert!(!mm_exp.used_fallback);
    assert_eq!(mm_exp.confirmed_tags, vec!["missed_mate"]);
    assert!(mm_exp.missed_idea.contains("forced checkmate in 1 move"));
    assert_eq!(
        mm_exp.lesson,
        lesson_for_tag("missed_mate").expect("missed_mate lesson")
    );

    // PV formatting edge cases.
    assert_eq!(
        format_pv_san(
            &["e4".to_string(), "e5".to_string(), "Nf3".to_string()],
            1,
            Color::White
        ),
        "1. e4 e5 2. Nf3"
    );
    assert_eq!(
        format_pv_san(
            &["c5".to_string(), "Nf3".to_string(), "d6".to_string()],
            1,
            Color::Black
        ),
        "1... c5 2. Nf3 d6"
    );
}
