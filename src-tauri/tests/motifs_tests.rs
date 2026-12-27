// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests for `chesslab_lib::motifs` covering Part 5.4 SEE, Part 5.7 detectors,
//! Part 17.2 knight fork, pinned defenders, PV consequence verification, ADR-013 missed/allowed
//! separation, and all 59 positions in `tests/fixtures/positions/curated_motifs.json`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use chesslab_lib::motifs::{
    MotifAnalysisInput, MotifConfidence, MotifDirection, MotifError, MotifEval, MotifEvidence,
    MotifTag, analyze_king_safety, analyze_move_pair, analyze_pawn_structure, confirmed_tags,
    defenders_of, detect_and_verify_tactics, evaluate_pv, filter_by_direction,
    is_absolutely_pinned, is_real_sacrifice, parse_fen, parse_legal_move, parse_pv_moves,
    pinned_pieces, see_after_move_hanging, see_capture, see_capture_with_options,
    see_square_for_attacker, xray_attackers_to,
};
use serde::Deserialize;
use shakmaty::{Color, Position, Square};

#[derive(Debug, Deserialize)]
struct FixtureFile {
    count: usize,
    positions: Vec<FixturePosition>,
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

#[derive(Debug, Deserialize)]
struct FixtureSf19 {
    best_score_uci: FixtureScore,
    played_score_uci: FixtureScore,
    best_pv_uci: Vec<String>,
    played_pv_uci: Vec<String>,
    see_played: i32,
    loss: f64,
}

#[derive(Debug, Deserialize)]
struct FixturePosition {
    id: String,
    category: String,
    expected_tags: Vec<String>,
    fen: String,
    played_move: FixtureMove,
    best_move: FixtureMove,
    is_brilliant_expected: bool,
    sf19_verification: FixtureSf19,
}

fn load_fixture() -> FixtureFile {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/positions/curated_motifs.json");
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("valid curated_motifs.json")
}

#[test]
fn part_17_2_knight_fork_nc7() {
    let fen = "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1";
    let pos = parse_fen(fen).expect("valid FEN");
    let mv = parse_legal_move(&pos, fen, "d5c7").expect("legal Nc7+");
    let pv = vec![
        "d5c7".to_string(),
        "e8e7".to_string(),
        "c7a8".to_string(),
        "e7f6".to_string(),
    ];

    let recs = detect_and_verify_tactics(&pos, mv, &pv, 8);
    let fork = recs
        .iter()
        .find(|r| r.tag == MotifTag::Fork)
        .expect("expected fork tag");
    let kfork = recs
        .iter()
        .find(|r| r.tag == MotifTag::KnightFork)
        .expect("expected knight_fork tag");

    assert_eq!(fork.confidence, MotifConfidence::Confirmed);
    assert_eq!(kfork.confidence, MotifConfidence::Confirmed);
    assert_eq!(kfork.evidence.material_delta, 5);
    assert!(kfork.evidence.squares.contains(&"c7".to_string()));
    assert!(kfork.evidence.squares.contains(&"e8".to_string()));
    assert!(kfork.evidence.squares.contains(&"a8".to_string()));
    assert_eq!(kfork.evidence.pv_san[0], "Nc7+");
    assert!(kfork.is_stat_eligible());

    // Without PV winning material (truncated to 1 ply), tactical tag must stay `possible`.
    let unconfirmed = detect_and_verify_tactics(&pos, mv, &["d5c7".to_string()], 1);
    let unconf_kfork = unconfirmed
        .iter()
        .find(|r| r.tag == MotifTag::KnightFork)
        .expect("expected geometric knight_fork");
    assert_eq!(unconf_kfork.confidence, MotifConfidence::Possible);
    assert!(!unconf_kfork.is_stat_eligible());

    // JSON round-trip check.
    let json = kfork.evidence_json().expect("serialize evidence");
    let parsed: MotifEvidence = serde_json::from_str(&json).expect("deserialize evidence");
    assert_eq!(parsed, kfork.evidence);
}

#[test]
fn pinned_defenders_and_xrays_are_accurate() {
    // Black knight on c6 is absolutely pinned to Ke8 by White bishop on b5.
    // White knight on d4 is undefended? Actually place a White pawn/knight on d4:
    // Nc6 attacks d4, but cannot legally capture d4 because it is pinned off b5-e8.
    let fen = "4k3/8/2n5/1B6/3N4/8/8/4K3 w - - 0 1";
    let pos = parse_fen(fen).expect("valid FEN");
    let board = pos.board();
    assert!(is_absolutely_pinned(board, Square::C6, Color::Black));
    assert!(!is_absolutely_pinned(board, Square::B5, Color::White));
    assert!(pinned_pieces(board, Color::Black).contains(Square::C6));

    // Pinned Nc6 cannot legally defend/attack d4 (off the b5-e8 pin ray).
    assert!(!defenders_of(board, Square::D4, Color::Black).contains(Square::C6));
    // White's knight on d4 has Black SEE = 0 because Nc6 is pinned.
    assert_eq!(see_square_for_attacker(board, Square::D4, Color::Black), 0);

    // Capturing a pawn on d4 protected ONLY by pinned Nf6:
    // Black Nf6 pinned to Kg8? Use e-file rook pinning Ne7 to Ke8 defending d5!
    let pin_see_fen = "4k3/4n3/8/3p4/8/3R4/8/4R1K1 w - - 0 1";
    let pin_pos = parse_fen(pin_see_fen).expect("valid FEN");
    let rxd5 = parse_legal_move(&pin_pos, pin_see_fen, "d3d5").expect("legal Rxd5");
    // Pin-aware SEE knows Ne7 cannot recapture Rxd5 (+1), whereas pin-blind SEE falsely says -4.
    assert_eq!(see_capture(&pin_pos, rxd5), 1);
    assert_eq!(see_capture_with_options(&pin_pos, rxd5, false), -4);

    // X-ray battery: Re1 behind Rd3? Use two rooks on e-file targeting e7.
    let xray_fen = "4k3/4q3/8/8/8/8/4R3/4R1K1 w - - 0 1";
    let xray_pos = parse_fen(xray_fen).expect("valid FEN");
    let xrays = xray_attackers_to(xray_pos.board(), Square::E7, Color::White);
    assert!(xrays.contains(Square::E2));
    assert!(xrays.contains(Square::E1));
    assert_eq!(xrays.count(), 2);
}

#[test]
fn see_and_sacrifice_accuracy_on_iconic_positions() {
    // 1. Opera Game: 16. Qb8+!! (SEE = -9, real sacrifice)
    let opera_fen = "4kb1r/p2n1ppp/4q3/4p1B1/4P3/1Q6/PPP2PPP/2KR4 w k - 0 16";
    let opera_pos = parse_fen(opera_fen).expect("valid FEN");
    let qb8 = parse_legal_move(&opera_pos, opera_fen, "b3b8").expect("legal Qb8+");
    let opera_pv = parse_pv_moves(
        &opera_pos,
        &["b3b8".into(), "d7b8".into(), "d1d8".into()],
        8,
    );
    let opera_sac = is_real_sacrifice(&opera_pos, qb8, Some(&opera_pv));
    assert_eq!(opera_sac.see_played, -9);
    assert!(opera_sac.is_real_sacrifice);
    assert_eq!(opera_sac.regained_next_move, Some(false));

    // 2. Smothered mate: Qg8+!! (SEE = -7 via Rxg8 Nxg8 Rxg8, real sacrifice)
    let sm_fen = "3r1r1k/6pp/7N/8/2Q5/8/1q3PPP/6K1 w - - 0 1";
    let sm_pos = parse_fen(sm_fen).expect("valid FEN");
    let qg8 = parse_legal_move(&sm_pos, sm_fen, "c4g8").expect("legal Qg8+");
    let sm_pv = parse_pv_moves(&sm_pos, &["c4g8".into(), "f8g8".into(), "h6f7".into()], 8);
    let sm_sac = is_real_sacrifice(&sm_pos, qg8, Some(&sm_pv));
    assert_eq!(sm_sac.see_played, -7);
    assert!(sm_sac.is_real_sacrifice);
    assert_eq!(sm_sac.regained_next_move, Some(false));

    // 3. Greek Gift: Bxh7+! (captures pawn +1, loses B -3 => SEE = -2, real sacrifice)
    let gg_fen = "r1bq1rk1/pp1n1ppp/2n1p3/3pP3/3P4/3B1N2/PP3PPP/R1BQ1RK1 w - - 0 1";
    let gg_pos = parse_fen(gg_fen).expect("valid FEN");
    let bxh7 = parse_legal_move(&gg_pos, gg_fen, "d3h7").expect("legal Bxh7+");
    let gg_pv = parse_pv_moves(
        &gg_pos,
        &["d3h7".into(), "g8h7".into(), "f3g5".into(), "h7g6".into()],
        8,
    );
    let gg_sac = is_real_sacrifice(&gg_pos, bxh7, Some(&gg_pv));
    assert_eq!(gg_sac.see_played, -2);
    assert!(gg_sac.is_real_sacrifice);
    assert_eq!(gg_sac.regained_next_move, Some(false));

    // 4. Non-brilliant recaptures / free captures must NOT be sacrifices.
    let cap_fen = "r1bqkb1r/pppp1ppp/2n5/4p3/4n3/2N2N2/PPPP1PPP/R1BQKB1R w KQkq - 0 4";
    let cap_pos = parse_fen(cap_fen).expect("valid FEN");
    let nxe4 = parse_legal_move(&cap_pos, cap_fen, "c3e4").expect("legal Nxe4");
    let nxe4_sac = is_real_sacrifice(&cap_pos, nxe4, None);
    assert_eq!(nxe4_sac.see_played, 3);
    assert!(!nxe4_sac.is_real_sacrifice);

    // 5. Removed defender: Rc2?? leaves Nd3 hanging to Rd4xd3.
    let rem_fen = "6k1/5pp1/7p/8/3r4/3N4/3R1PPP/6K1 w - - 0 1";
    let rem_pos = parse_fen(rem_fen).expect("valid FEN");
    let rc2 = parse_legal_move(&rem_pos, rem_fen, "d2c2").expect("legal Rc2");
    assert_eq!(see_capture(&rem_pos, rc2), 0);
    let hanging = see_after_move_hanging(&rem_pos, rc2);
    assert!(
        hanging
            .iter()
            .any(|h| h.square == "d3" && h.raw_opponent_see == 3 && !h.is_moved_piece)
    );
    let rem_sac = is_real_sacrifice(&rem_pos, rc2, None);
    assert!(rem_sac.is_real_sacrifice);

    // 6. Quiet-position material counting at a non-quiet PV endpoint (fixture #50 ends on ...Nxd2).
    let q_fen = "r1bq1rk1/ppp1bppp/2n1pn2/3p4/2PP4/2N1PN2/PP3PPP/R1BQKB1R w KQ - 0 7";
    let q_pos = parse_fen(q_fen).expect("valid FEN");
    let pv = parse_pv_moves(
        &q_pos,
        &[
            "c4c5".into(),
            "b7b6".into(),
            "c5b6".into(),
            "a7b6".into(),
            "f1e2".into(),
            "f6e4".into(),
            "c1d2".into(),
            "e4d2".into(),
        ],
        8,
    );
    let outcome = evaluate_pv(&q_pos, &pv, 8);
    assert_eq!(
        outcome.quiet_material_delta, 0,
        "after ...Nxd2, quiescence must recapture so quiet material delta is 0"
    );

    // 7. En passant capture SEE and checkmate SEE (delivering mate returns capture gain, no replies).
    let ep_fen = "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1";
    let ep_pos = parse_fen(ep_fen).expect("valid FEN");
    let exd6 = parse_legal_move(&ep_pos, ep_fen, "e5d6").expect("legal exd6 e.p.");
    assert_eq!(see_capture(&ep_pos, exd6), 1);

    let mate_fen = "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1";
    let mate_pos = parse_fen(mate_fen).expect("valid FEN");
    let ra8 = parse_legal_move(&mate_pos, mate_fen, "a1a8").expect("legal Ra8#");
    assert_eq!(see_capture(&mate_pos, ra8), 0);
    assert!(see_after_move_hanging(&mate_pos, ra8).is_empty());

    // 8. Promotion SEE (uncontested promotion gains +8).
    let promo_fen = "4k3/P7/8/8/8/8/8/4K3 w - - 0 1";
    let promo_pos = parse_fen(promo_fen).expect("valid FEN");
    let a8q = parse_legal_move(&promo_pos, promo_fen, "a7a8q").expect("legal a8=Q");
    assert_eq!(see_capture(&promo_pos, a8q), 8);
}

#[test]
fn missed_vs_allowed_direction_and_error_handling() {
    // White misses Ra8# mate-in-1 and plays h3 instead (fixture #45).
    let fen = "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1";
    let mut input = MotifAnalysisInput::new(
        fen,
        "h2h3",
        "a1a8",
        vec!["h2h3".into(), "f7f6".into()],
        vec!["a1a8".into()],
    );
    input.best_eval = Some(MotifEval {
        cp: None,
        mate: Some(1),
    });
    input.played_eval = Some(MotifEval {
        cp: Some(679),
        mate: None,
    });
    let recs = analyze_move_pair(&input).expect("analysis ok");
    let missed = filter_by_direction(&recs, MotifDirection::Missed);
    assert!(
        missed
            .iter()
            .any(|r| r.tag == MotifTag::MissedMate && r.is_stat_eligible())
    );
    assert!(
        missed
            .iter()
            .any(|r| r.tag == MotifTag::BackRank && r.is_stat_eligible())
    );
    assert!(confirmed_tags(&recs).contains(&MotifTag::MissedMate));

    // Invalid inputs return typed errors (no panics).
    let bad_fen = MotifAnalysisInput::new("not a fen", "e2e4", "e2e4", vec![], vec![]);
    assert!(matches!(
        analyze_move_pair(&bad_fen),
        Err(MotifError::InvalidFen { .. })
    ));
    let bad_uci = MotifAnalysisInput::new(fen, "zzzz", "a1a8", vec![], vec![]);
    assert!(matches!(
        analyze_move_pair(&bad_uci),
        Err(MotifError::InvalidUci { .. })
    ));
    let illegal = MotifAnalysisInput::new(fen, "a1a9", "a1a8", vec![], vec![]);
    assert!(matches!(
        analyze_move_pair(&illegal),
        Err(MotifError::InvalidUci { .. } | MotifError::IllegalMove { .. })
    ));
    let illegal_legal_shape = MotifAnalysisInput::new(fen, "a1b2", "a1a8", vec![], vec![]);
    assert!(matches!(
        analyze_move_pair(&illegal_legal_shape),
        Err(MotifError::IllegalMove { .. })
    ));
}

#[test]
fn king_safety_and_pawn_structure_helpers() {
    let ks_fen = "r1bq1rk1/ppp2ppp/2n2n2/3pp3/1bPP4/2N1PN2/PP3PPP/R1BQKB1R b KQ - 0 6";
    let ks_pos = parse_fen(ks_fen).expect("valid FEN");
    let before = analyze_king_safety(ks_pos.board(), Color::Black);
    let g5 = parse_legal_move(&ks_pos, ks_fen, "g7g5").expect("legal g5");
    let mut after_pos = ks_pos.clone();
    after_pos.play_unchecked(g5);
    let after = analyze_king_safety(after_pos.board(), Color::Black);
    assert!(after.pawn_shield_count < before.pawn_shield_count);
    assert!(after.shield_pushed_far > before.shield_pushed_far);

    let ps_fen = "6k1/5ppp/8/3p4/8/2p5/1P1P2PP/6K1 w - - 0 30";
    let ps_pos = parse_fen(ps_fen).expect("valid FEN");
    let bxc3 = parse_legal_move(&ps_pos, ps_fen, "b2c3").expect("legal bxc3");
    let mut ps_after = ps_pos.clone();
    ps_after.play_unchecked(bxc3);
    let after_struct = analyze_pawn_structure(ps_after.board(), Color::White);
    assert!(after_struct.backward.contains(&Square::D2));
}

#[test]
fn sweep_all_59_curated_motifs() {
    let fixture = load_fixture();
    assert_eq!(fixture.count, 59, "fixture count must stay 59");
    assert_eq!(fixture.positions.len(), 59, "expected all 59 positions");

    // Classification-only labels that belong to `classify/`, not motif detectors.
    let classifier_only: BTreeSet<&str> = ["best", "blunder", "brilliant", "already_winning"]
        .into_iter()
        .collect();

    let mut missing_expected: Vec<String> = Vec::new();
    let mut see_mismatches: Vec<String> = Vec::new();
    let mut bad_confirmed: Vec<String> = Vec::new();

    for p in &fixture.positions {
        let pos = parse_fen(&p.fen).unwrap_or_else(|e| panic!("[{}] bad fen: {e}", p.id));
        let played_mv = parse_legal_move(&pos, &p.fen, &p.played_move.uci)
            .unwrap_or_else(|e| panic!("[{}] bad played {}: {e}", p.id, p.played_move.uci));
        let _best_mv = parse_legal_move(&pos, &p.fen, &p.best_move.uci)
            .unwrap_or_else(|e| panic!("[{}] bad best {}: {e}", p.id, p.best_move.uci));

        // 1. Exact SEE verification against fixture SF19/Python ground truth on every position.
        let actual_see = see_capture(&pos, played_mv);
        if actual_see != p.sf19_verification.see_played {
            see_mismatches.push(format!(
                "[{}] {} ({}): actual_see={actual_see} != fixture={}",
                p.id, p.played_move.san, p.played_move.uci, p.sf19_verification.see_played
            ));
        }

        // 2. Brilliant vs non-brilliant static sacrifice checks.
        if p.is_brilliant_expected {
            let pv_moves = parse_pv_moves(&pos, &p.sf19_verification.played_pv_uci, 8);
            let sac = is_real_sacrifice(&pos, played_mv, Some(&pv_moves));
            assert!(
                sac.is_real_sacrifice,
                "[{}] expected real sacrifice for brilliant position",
                p.id
            );
            assert_eq!(
                sac.regained_next_move,
                Some(false),
                "[{}] brilliant sac should not trivially regain on next move",
                p.id
            );
        }
        if matches!(
            p.id.as_str(),
            "non_brilliant_obvious_recapture" | "non_brilliant_simple_hanging_capture"
        ) {
            let sac = is_real_sacrifice(&pos, played_mv, None);
            assert!(
                !sac.is_real_sacrifice,
                "[{}] simple capture must NOT be a sacrifice",
                p.id
            );
        }

        // 3. Run executed-tactic verifier on played move AND move-pair analyzer.
        let exec_recs =
            detect_and_verify_tactics(&pos, played_mv, &p.sf19_verification.played_pv_uci, 8);

        let mut pair_input = MotifAnalysisInput::new(
            &p.fen,
            &p.played_move.uci,
            &p.best_move.uci,
            p.sf19_verification.played_pv_uci.clone(),
            p.sf19_verification.best_pv_uci.clone(),
        );
        pair_input.best_eval = Some(MotifEval {
            cp: p.sf19_verification.best_score_uci.cp,
            mate: p.sf19_verification.best_score_uci.mate,
        });
        pair_input.played_eval = Some(MotifEval {
            cp: p.sf19_verification.played_score_uci.cp,
            mate: p.sf19_verification.played_score_uci.mate,
        });
        pair_input.loss = Some(p.sf19_verification.loss);
        let pair_recs = analyze_move_pair(&pair_input)
            .unwrap_or_else(|e| panic!("[{}] analyze failed: {e}", p.id));

        // 4. Verify evidence JSON serializes cleanly on every record.
        for rec in exec_recs.iter().chain(pair_recs.iter()) {
            let json = rec
                .evidence_json()
                .unwrap_or_else(|e| panic!("[{}] json failed: {e}", p.id));
            let decoded: MotifEvidence = serde_json::from_str(&json)
                .unwrap_or_else(|e| panic!("[{}] json decode failed: {e}", p.id));
            assert_eq!(decoded, rec.evidence);

            // 5. Verify zero false `confirmed` tactical claims contradict the PV outcome.
            if rec.is_stat_eligible() && rec.tag.is_tactical() {
                let pv_confirms_win =
                    rec.evidence.material_delta > 0 || rec.evidence.mate_in.is_some_and(|m| m > 0);
                let pv_confirms_loss =
                    rec.evidence.material_delta < 0 || rec.evidence.mate_in.is_some_and(|m| m < 0);
                let allowed_structural_tactic = matches!(
                    rec.tag,
                    MotifTag::MissedMate | MotifTag::AllowedMate | MotifTag::MissedDefence
                );
                if !allowed_structural_tactic {
                    match rec.direction {
                        None | Some(MotifDirection::Missed) if !pv_confirms_win => {
                            bad_confirmed.push(format!(
                                "[{}] {:?} {:?} confirmed without winning PV (delta={}, mate={:?})",
                                p.id,
                                rec.direction,
                                rec.tag,
                                rec.evidence.material_delta,
                                rec.evidence.mate_in
                            ));
                        }
                        Some(MotifDirection::Allowed) if !pv_confirms_loss => {
                            bad_confirmed.push(format!(
                                "[{}] {:?} {:?} confirmed without losing PV (delta={}, mate={:?})",
                                p.id,
                                rec.direction,
                                rec.tag,
                                rec.evidence.material_delta,
                                rec.evidence.mate_in
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }

        // 6. Ensure brilliant sacrifices never emit false allowed hanging/bad_exchange tags.
        if p.is_brilliant_expected {
            assert!(
                !pair_recs.iter().any(|r| matches!(
                    r.tag,
                    MotifTag::HangingPiece | MotifTag::BadExchange
                ) && r.direction == Some(MotifDirection::Allowed)),
                "[{}] brilliant move must not trigger allowed hanging_piece/bad_exchange",
                p.id
            );
        }

        // 7. Check every expected motif tag for the position is detected by our toolkit.
        let detected_tags: BTreeSet<&str> = exec_recs
            .iter()
            .chain(pair_recs.iter())
            .map(|r| r.tag.as_str())
            .collect();

        // Two curated_motifs.json entries contain geometric mislabels confirmed directly on the board:
        // - `rook_fork_two_pieces` (`6k1/5pp1/7p/8/1n4b1/8/R4PPP/6K1 w - - 0 1`, `Ra4`):
        //   `a4 -> b4 (n) -> g4 (b)` are collinear on rank 4, so Nb4 blocks Ra4 from attacking Bg4.
        //   It is an equal-value undefended x-ray/skewer (confirmed +3), not a simultaneous fork.
        // - `discovered_check_bishop_queen` (`r5k1/5ppp/3q4/8/8/3B1P1P/6P1/3R2K1 w - - 0 1`, `Bxh7+`):
        //   Bh7 checks Kg8 directly while Rd1 discovers an attack on Qd6 (not on Kg8).
        //   Verify we accurately report `discovered_attack` and do NOT falsely emit `discovered_check`.
        if p.id == "rook_fork_two_pieces" {
            assert!(
                !detected_tags.contains("fork") && !detected_tags.contains("rook_fork"),
                "Ra4 must not falsely claim a fork through blocking Nb4"
            );
            assert!(
                exec_recs
                    .iter()
                    .any(|r| r.tag == MotifTag::Skewer && r.is_stat_eligible()),
                "Ra4 must detect confirmed equal-value skewer on Nb4/Bg4"
            );
            continue;
        }
        if p.id == "discovered_check_bishop_queen" {
            assert!(
                detected_tags.contains("discovered_attack"),
                "Bxh7+ must detect discovered_attack on Qd6"
            );
            assert!(
                !detected_tags.contains("discovered_check"),
                "Bxh7+ checks directly from h7; Rd1 attacks Qd6, not Kg8"
            );
            continue;
        }

        for expected in &p.expected_tags {
            if classifier_only.contains(expected.as_str()) {
                continue;
            }
            if !detected_tags.contains(expected.as_str()) {
                missing_expected.push(format!(
                    "[{}] (cat={}) missing '{expected}'; detected={detected_tags:?}",
                    p.id, p.category
                ));
            }
        }

        // Quiet positional loss fixtures must NOT emit false confirmed material-tactic tags.
        if p.category == "quiet_positional_loss" {
            let false_tactics: Vec<MotifTag> = pair_recs
                .iter()
                .filter(|r| r.is_stat_eligible() && r.tag.is_tactical())
                .map(|r| r.tag)
                .collect();
            assert!(
                false_tactics.is_empty(),
                "[{}] quiet positional loss emitted confirmed tactical tags: {false_tactics:?}",
                p.id
            );
        }
    }

    assert!(
        see_mismatches.is_empty(),
        "SEE mismatches across curated_motifs.json:\n{}",
        see_mismatches.join("\n")
    );
    assert!(
        bad_confirmed.is_empty(),
        "False confirmed tactical claims across curated_motifs.json:\n{}",
        bad_confirmed.join("\n")
    );
    assert!(
        missing_expected.is_empty(),
        "Missing expected motif tags across curated_motifs.json:\n{}",
        missing_expected.join("\n")
    );
}
