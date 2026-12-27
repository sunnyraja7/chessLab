// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests for the Phase 1.3 authoritative chess core (`src/chess/`).

use std::fs;
use std::path::PathBuf;

use chesslab_lib::chess::{
    ClaimableDraw, DrawReason, FenErrorCode, GameOutcome, GameState, MAX_PHASE_POINTS,
    MaterialPoints, OpeningBook, PhasePoints, RepetitionTracker, Side, apply_uci, checkers,
    format_fen, format_san, format_uci, game_outcome, is_check, is_checkmate,
    is_fifty_move_claimable, is_insufficient_material, is_seventy_five_move_draw, is_stalemate,
    legal_moves, material_balance, material_points, material_points_by_color, parse_fen_strict,
    parse_san_move, parse_uci_move, perft, phase_points, position_key_from_fen, position_status,
    validate_fen,
};
use chesslab_lib::error::{AppError, ErrorCode};
use serde_json::Value;
use shakmaty::{Color, Position, Role};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri has repo root parent")
        .to_path_buf()
}

fn load_fixture(rel_path: &str) -> Value {
    let path = repo_root().join(rel_path);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read fixture {}: {e}", path.display()));
    serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("failed to parse JSON {}: {e}", path.display()))
}

#[test]
fn perft_all_fixture_cases() {
    let fixture = load_fixture("tests/fixtures/positions/perft.json");
    let cases = fixture["cases"].as_array().expect("cases array");
    assert_eq!(cases.len(), 5);

    for case in cases {
        let id = case["id"].as_str().expect("case id");
        let fen = case["fen"].as_str().expect("case fen");
        let required_depth = case["required_depth"].as_u64().expect("required_depth") as u32;
        let expected_nodes = case["expected_nodes"]
            .as_object()
            .expect("expected_nodes object");
        let pos = parse_fen_strict(fen).unwrap_or_else(|e| panic!("{id}: invalid FEN: {e}"));

        for (depth_str, expected_val) in expected_nodes {
            let depth: u32 = depth_str.parse().expect("numeric depth key");
            if depth > required_depth {
                continue;
            }
            let expected = expected_val.as_u64().expect("expected node count");
            let actual = perft(&pos, depth);
            assert_eq!(
                actual, expected,
                "perft mismatch for {id} at depth {depth}: got {actual}, expected {expected}"
            );
        }
    }
}

#[test]
fn rules_edge_cases_all_94() {
    let fixture = load_fixture("tests/fixtures/positions/rules_edge_cases.json");
    let mut total_cases = 0usize;

    // 1. En passant (5)
    let ep_cases = fixture["en_passant"].as_array().expect("en_passant");
    for case in ep_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let fen = case["fen"].as_str().expect("fen");
        let uci = case["test_move_uci"].as_str().expect("test_move_uci");
        let expected_legal = case["expected_legal"].as_bool().expect("expected_legal");
        let pos = parse_fen_strict(fen).unwrap_or_else(|e| panic!("{id}: {e}"));

        if let Some(count) = case.get("legal_moves_count").and_then(Value::as_u64) {
            assert_eq!(legal_moves(&pos).len() as u64, count, "{id}: legal count");
        }

        let res = parse_uci_move(&pos, uci);
        assert_eq!(res.is_ok(), expected_legal, "{id}: legality of {uci}");
        if expected_legal {
            let m = res.expect("legal ep move");
            let san = format_san(&pos, m).expect("format ep san");
            assert_eq!(
                san,
                case["expected_san"].as_str().expect("expected_san"),
                "{id}"
            );
            let (after, _) = apply_uci(&pos, uci).expect("apply ep");
            assert_eq!(
                format_fen(&after),
                case["fen_after"].as_str().expect("fen_after"),
                "{id}: fen_after"
            );
        }
    }

    // 2. Stalemate (3)
    let stale_cases = fixture["stalemate"].as_array().expect("stalemate");
    for case in stale_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let fen = case["fen"].as_str().expect("fen");
        let pos = parse_fen_strict(fen).unwrap_or_else(|e| panic!("{id}: {e}"));

        if let Some(move_uci) = case.get("move_uci").and_then(Value::as_str) {
            let m = parse_uci_move(&pos, move_uci).expect("move_uci");
            assert_eq!(
                format_san(&pos, m).expect("san"),
                case["move_san"].as_str().expect("move_san"),
                "{id}"
            );
            let (after, _) = apply_uci(&pos, move_uci).expect("apply stalemate move");
            assert_eq!(
                is_stalemate(&after),
                case["expected_stalemate_after"]
                    .as_bool()
                    .expect("expected_stalemate_after"),
                "{id}"
            );
            assert_eq!(
                format_fen(&after),
                case["fen_after"].as_str().expect("fen_after"),
                "{id}"
            );
            assert_eq!(
                game_outcome(&after, 1),
                GameOutcome::Draw {
                    reason: DrawReason::Stalemate
                },
                "{id}"
            );
        } else {
            assert_eq!(
                is_stalemate(&pos),
                case["expected_stalemate"]
                    .as_bool()
                    .expect("expected_stalemate"),
                "{id}"
            );
            assert_eq!(
                is_checkmate(&pos),
                case["expected_checkmate"]
                    .as_bool()
                    .expect("expected_checkmate"),
                "{id}"
            );
            assert_eq!(
                is_check(&pos),
                case["expected_in_check"]
                    .as_bool()
                    .expect("expected_in_check"),
                "{id}"
            );
            assert_eq!(
                legal_moves(&pos).len() as u64,
                case["expected_legal_moves"]
                    .as_u64()
                    .expect("expected_legal_moves"),
                "{id}"
            );
        }
    }

    // 3. Castling (22)
    let castle_cases = fixture["castling"].as_array().expect("castling");
    for case in castle_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let fen = case["fen"].as_str().expect("fen");
        let uci = case["move_uci"].as_str().expect("move_uci");
        let expected_legal = case["expected_legal"].as_bool().expect("expected_legal");
        let pos = parse_fen_strict(fen).unwrap_or_else(|e| panic!("{id}: {e}"));

        let res = parse_uci_move(&pos, uci);
        assert_eq!(res.is_ok(), expected_legal, "{id}: castling {uci}");
        if expected_legal {
            let m = res.expect("legal castling");
            assert_eq!(
                format_san(&pos, m).expect("castle san"),
                case["expected_san"].as_str().expect("expected_san"),
                "{id}"
            );
            let (after, _) = apply_uci(&pos, uci).expect("apply castle");
            assert_eq!(
                format_fen(&after),
                case["fen_after"].as_str().expect("fen_after"),
                "{id}"
            );
        }
    }

    // 4. Under-promotion (10)
    let up_cases = fixture["under_promotion"]
        .as_array()
        .expect("under_promotion");
    for case in up_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let fen = case["fen"].as_str().expect("fen");
        let uci = case["move_uci"].as_str().expect("move_uci");
        let pos = parse_fen_strict(fen).unwrap_or_else(|e| panic!("{id}: {e}"));
        let m = parse_uci_move(&pos, uci).expect("legal under-promotion");
        assert_eq!(
            format_san(&pos, m).expect("under-promo san"),
            case["expected_san"].as_str().expect("expected_san"),
            "{id}"
        );
        let (after, _) = apply_uci(&pos, uci).expect("apply under-promotion");
        assert_eq!(
            format_fen(&after),
            case["fen_after"].as_str().expect("fen_after"),
            "{id}"
        );
        assert_eq!(
            is_check(&after),
            case["in_check_after"].as_bool().expect("in_check_after"),
            "{id}"
        );
        assert_eq!(
            is_checkmate(&after),
            case["is_checkmate_after"]
                .as_bool()
                .expect("is_checkmate_after"),
            "{id}"
        );
    }

    // 5. Check (3)
    let check_cases = fixture["check"].as_array().expect("check");
    for case in check_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let fen = case["fen"].as_str().expect("fen");
        let pos = parse_fen_strict(fen).unwrap_or_else(|e| panic!("{id}: {e}"));

        if let Some(move_uci) = case.get("move_uci").and_then(Value::as_str) {
            let m = parse_uci_move(&pos, move_uci).expect("move_uci");
            assert_eq!(
                format_san(&pos, m).expect("san"),
                case["expected_san"].as_str().expect("expected_san"),
                "{id}"
            );
            let (after, _) = apply_uci(&pos, move_uci).expect("apply");
            assert_eq!(
                is_check(&after),
                case["expected_in_check_after"]
                    .as_bool()
                    .expect("expected_in_check_after"),
                "{id}"
            );
            assert_eq!(
                is_checkmate(&after),
                case["expected_checkmate_after"]
                    .as_bool()
                    .expect("expected_checkmate_after"),
                "{id}"
            );
            assert_eq!(
                format_fen(&after),
                case["fen_after"].as_str().expect("fen_after"),
                "{id}"
            );
        } else {
            assert_eq!(
                is_check(&pos),
                case["expected_in_check"]
                    .as_bool()
                    .expect("expected_in_check"),
                "{id}"
            );
            assert_eq!(
                is_checkmate(&pos),
                case["expected_checkmate"]
                    .as_bool()
                    .expect("expected_checkmate"),
                "{id}"
            );
            assert_eq!(
                checkers(&pos).len() as u64,
                case["expected_checkers_count"]
                    .as_u64()
                    .expect("expected_checkers_count"),
                "{id}"
            );
            if case
                .get("all_legal_moves_are_king")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                let moves = legal_moves(&pos);
                assert!(
                    moves.iter().all(|m| m.role() == Role::King),
                    "{id}: expected all legal moves to be king moves"
                );
                assert_eq!(
                    moves.len() as u64,
                    case["expected_legal_moves"]
                        .as_u64()
                        .expect("expected_legal_moves"),
                    "{id}"
                );
            }
        }
    }

    // 6. Checkmate (4)
    let mate_cases = fixture["checkmate"].as_array().expect("checkmate");
    for case in mate_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let pos = if let Some(start_fen) = case.get("start_fen").and_then(Value::as_str) {
            let mut state = GameState::from_fen(start_fen).expect("start_fen");
            let moves_uci = case["moves_uci"].as_array().expect("moves_uci");
            let moves_san = case["moves_san"].as_array().expect("moves_san");
            assert_eq!(moves_uci.len(), moves_san.len());

            for (uci_v, san_v) in moves_uci.iter().zip(moves_san.iter()) {
                let uci = uci_v.as_str().expect("uci");
                let expected_san = san_v.as_str().expect("san");
                let m = parse_uci_move(state.position(), uci).expect("parse uci");
                assert_eq!(
                    format_san(state.position(), m).expect("format san"),
                    expected_san,
                    "{id}"
                );
                let san_parsed = parse_san_move(state.position(), expected_san).expect("parse san");
                assert_eq!(san_parsed, m, "{id}: SAN/UCI roundtrip mismatch");
                state.push_move(m).expect("push move");
            }
            assert_eq!(
                state.to_fen(),
                case["end_fen"].as_str().expect("end_fen"),
                "{id}"
            );
            assert!(matches!(state.outcome(), GameOutcome::Checkmate { .. }));
            state.position().clone()
        } else {
            parse_fen_strict(case["fen"].as_str().expect("fen")).expect("fen")
        };

        assert_eq!(
            is_checkmate(&pos),
            case["expected_checkmate"]
                .as_bool()
                .expect("expected_checkmate"),
            "{id}"
        );
        assert_eq!(
            legal_moves(&pos).len() as u64,
            case["expected_legal_moves"]
                .as_u64()
                .expect("expected_legal_moves"),
            "{id}"
        );
    }

    // 7. Repetition (3)
    let rep_cases = fixture["repetition"].as_array().expect("repetition");
    for case in rep_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let start_fen = case["start_fen"].as_str().expect("start_fen");
        let mut state = GameState::from_fen(start_fen).expect("start_fen");
        let moves_uci = case["moves_uci"].as_array().expect("moves_uci");
        let moves_san = case["moves_san"].as_array().expect("moves_san");
        let threefold_at = case.get("threefold_at_ply").and_then(Value::as_u64);
        let fivefold_at = case.get("fivefold_at_ply").and_then(Value::as_u64);

        for (idx, (uci_v, san_v)) in moves_uci.iter().zip(moves_san.iter()).enumerate() {
            let ply = (idx + 1) as u64;
            let uci = uci_v.as_str().expect("uci");
            let san = san_v.as_str().expect("san");
            let m = parse_uci_move(state.position(), uci).expect("uci move");
            assert_eq!(format_san(state.position(), m).expect("san"), san, "{id}");
            state.push_move(m).expect("push");

            if Some(ply) == threefold_at {
                assert_eq!(state.repetition_count(), 3, "{id}: threefold at ply {ply}");
                assert!(state.status().is_threefold_claimable, "{id}");
                assert!(
                    state
                        .claimable_draws()
                        .contains(&ClaimableDraw::ThreefoldRepetition),
                    "{id}"
                );
                assert_eq!(state.outcome(), GameOutcome::Ongoing, "{id}");
            }
            if Some(ply) == fivefold_at {
                assert_eq!(state.repetition_count(), 5, "{id}: fivefold at ply {ply}");
                assert!(state.status().is_fivefold_draw, "{id}");
                assert_eq!(
                    state.outcome(),
                    GameOutcome::Draw {
                        reason: DrawReason::FivefoldRepetition
                    },
                    "{id}"
                );
            }
        }

        if let Some(expected_count) = case
            .get("expected_repetition_count_at_end")
            .and_then(Value::as_u64)
        {
            assert_eq!(state.repetition_count() as u64, expected_count, "{id}");
        }
        if let Some(end_castling) = case.get("end_castling").and_then(Value::as_str) {
            let key = state.position_key();
            let parts: Vec<&str> = key.split(' ').collect();
            assert_eq!(parts[2], end_castling, "{id}: end_castling");
        }
    }

    // 8. 50- and 75-move rules (4)
    let fifty_cases = fixture["fifty_and_seventy_five_move"]
        .as_array()
        .expect("fifty_and_seventy_five_move");
    for case in fifty_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let fen = case["fen"].as_str().expect("fen");
        let move_uci = case["move_uci"].as_str().expect("move_uci");
        let pos = parse_fen_strict(fen).unwrap_or_else(|e| panic!("{id}: {e}"));
        let m = parse_uci_move(&pos, move_uci).expect("move_uci");
        assert_eq!(
            format_san(&pos, m).expect("san"),
            case["move_san"].as_str().expect("move_san"),
            "{id}"
        );
        let (after, _) = apply_uci(&pos, move_uci).expect("apply");
        assert_eq!(
            after.halfmoves() as u64,
            case["expected_halfmove_after"]
                .as_u64()
                .expect("expected_halfmove_after"),
            "{id}"
        );

        if let Some(expected_50) = case
            .get("expected_50_move_claimable")
            .and_then(Value::as_bool)
        {
            assert_eq!(is_fifty_move_claimable(&after), expected_50, "{id}");
        }
        if let Some(expected_75) = case
            .get("expected_75_move_automatic")
            .and_then(Value::as_bool)
        {
            assert_eq!(is_seventy_five_move_draw(&after), expected_75, "{id}");
            if expected_75 {
                assert_eq!(
                    game_outcome(&after, 1),
                    GameOutcome::Draw {
                        reason: DrawReason::SeventyFiveMoveRule
                    },
                    "{id}"
                );
            }
        }
        if let Some(expected_mate) = case
            .get("expected_checkmate_after")
            .and_then(Value::as_bool)
        {
            assert_eq!(is_checkmate(&after), expected_mate, "{id}");
            assert!(
                !is_seventy_five_move_draw(&after),
                "{id}: FIDE 9.6.2 override"
            );
            let outcome = game_outcome(&after, 1);
            assert_eq!(
                outcome.result_str(),
                case["expected_result"].as_str().expect("expected_result"),
                "{id}"
            );
            assert_eq!(
                outcome,
                GameOutcome::Checkmate {
                    winner: Side::White
                },
                "{id}"
            );
        }
    }

    // 9. Insufficient material (9)
    let insuff_cases = fixture["insufficient_material"]
        .as_array()
        .expect("insufficient_material");
    for case in insuff_cases {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let fen = case["fen"].as_str().expect("fen");
        let expected = case["expected_insufficient_material"]
            .as_bool()
            .expect("expected_insufficient_material");
        let pos = parse_fen_strict(fen).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(is_insufficient_material(&pos), expected, "{id}");
        if expected {
            assert_eq!(
                game_outcome(&pos, 1),
                GameOutcome::Draw {
                    reason: DrawReason::InsufficientMaterial
                },
                "{id}"
            );
        } else {
            assert_eq!(game_outcome(&pos, 1), GameOutcome::Ongoing, "{id}");
        }
    }

    // 10. Illegal FENs (31)
    let bad_fens = fixture["illegal_fens"].as_array().expect("illegal_fens");
    for case in bad_fens {
        total_cases += 1;
        let id = case["id"].as_str().expect("id");
        let fen = case["fen"].as_str().expect("fen");
        let expected_code = case["error_code"].as_str().expect("error_code");
        let err = parse_fen_strict(fen).expect_err(&format!("{id}: expected FEN rejection"));
        assert_eq!(
            err.code.as_str(),
            expected_code,
            "{id}: got error '{err}', expected code '{expected_code}'"
        );
        assert!(!err.message.is_empty(), "{id}: empty error message");
        assert!(validate_fen(fen).is_err(), "{id}: validate_fen mismatch");

        let app_err: AppError = err.into();
        assert_eq!(app_err.code, ErrorCode::InvalidFen, "{id}: AppError code");
    }

    assert_eq!(
        total_cases, 94,
        "expected all 94 rules_edge_cases.json cases"
    );
}

#[test]
fn position_key_transpositions_and_canonical_ep() {
    // 1. d4 Nf6 2. c4 == 1. c4 Nf6 2. d4
    let mut g1 = GameState::startpos();
    for m in ["d4", "Nf6", "c4"] {
        g1.push_san(m).expect("g1 move");
    }
    let mut g2 = GameState::startpos();
    for m in ["c4", "Nf6", "d4"] {
        g2.push_san(m).expect("g2 move");
    }
    assert_eq!(g1.position_key(), g2.position_key());
    assert_eq!(g1.position_key().split(' ').count(), 4);

    // Move counters do not affect position_key.
    let k_a = position_key_from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").expect("valid fen a");
    let k_b = position_key_from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 42 75").expect("valid fen b");
    assert_eq!(k_a, k_b);

    // Pinned EP square is stripped to '-' in position_key.
    let pinned_ep =
        position_key_from_fen("8/8/8/8/k2Pp2Q/8/8/3K4 b - d3 0 1").expect("valid pinned ep");
    assert_eq!(pinned_ep, "8/8/8/8/k2Pp2Q/8/8/3K4 b - -");

    // Double push with no opposing pawn capable of capturing strips EP to '-'.
    let mut after_e4 = GameState::startpos();
    after_e4.push_san("e4").expect("e4");
    assert_eq!(
        after_e4.position_key(),
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -"
    );

    // Legal EP square IS preserved and distinguishes position_key from '-'.
    let with_ep =
        position_key_from_fen("rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 2")
            .expect("with ep");
    let without_ep =
        position_key_from_fen("rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2")
            .expect("without ep");
    assert!(with_ep.ends_with(" d6"));
    assert!(without_ep.ends_with(" -"));
    assert_ne!(with_ep, without_ep);

    // Castling rights participate in position_key.
    let with_castling =
        position_key_from_fen("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").expect("castling");
    let without_castling =
        position_key_from_fen("r3k2r/8/8/8/8/8/8/R3K2R w Kq - 0 1").expect("partial castling");
    assert_ne!(with_castling, without_castling);
}

#[test]
fn strict_fen_additional_edge_cases() {
    // Underscores, Shredder castling, promoted marker, duplicate castling, impossible check.
    let cases = [
        (
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR_w_KQkq_-_0_1",
            FenErrorCode::BadFieldCount,
        ),
        (
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KKkq - 0 1",
            FenErrorCode::InvalidCastlingRights,
        ),
        (
            "r3k2r/8/8/8/8/8/8/R3K2R w HAha - 0 1",
            FenErrorCode::InvalidCastlingRights,
        ),
        ("4k3/8/8/8/8/8/8/4K3 w - - +0 1", FenErrorCode::BadHalfmove),
        ("4k3/8/8/8/8/8/8/4K3 w - - 0 1a", FenErrorCode::BadFullmove),
        (
            "4k3/8/8/8/8/8/8/4K3 w - e9 0 1",
            FenErrorCode::InvalidEpSquare,
        ),
        (
            "4k3/3n4/8/3pP3/8/8/8/4K3 w - d6 0 1",
            FenErrorCode::InvalidEpOccupied,
        ),
        // Three simultaneous checkers (Q+R+B/N) is impossible.
        (
            "4k3/4R3/3N4/1B6/8/8/8/7K b - - 0 1",
            FenErrorCode::ImpossibleCheck,
        ),
    ];

    for (fen, expected) in cases {
        let err = parse_fen_strict(fen).expect_err(&format!("expected failure for {fen}"));
        assert_eq!(err.code, expected, "fen={fen}, err={err}");
    }
}

#[test]
fn uci_and_san_validation_rejects_invalid_and_nonstandard_inputs() {
    let start = parse_fen_strict("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")
        .expect("startpos");
    for bad in ["", "   ", "0000", "Q@f7", "E2E4", "e2e5", "e2e4q"] {
        assert!(
            parse_uci_move(&start, bad).is_err(),
            "expected UCI rejection: {bad}"
        );
    }

    let castle_pos = parse_fen_strict("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1").expect("castle_pos");
    // Reject Chess960 king-to-rook castling in standard mode.
    assert!(parse_uci_move(&castle_pos, "e1h1").is_err());
    let ks = parse_uci_move(&castle_pos, "e1g1").expect("standard O-O");
    assert_eq!(format_uci(ks), "e1g1");
    assert_eq!(format_san(&castle_pos, ks).expect("san"), "O-O");

    // Reject uppercase promotion char in UCI.
    let promo_pos = parse_fen_strict("4k3/2P5/8/8/8/8/8/4K3 w - - 0 1").expect("promo_pos");
    assert!(parse_uci_move(&promo_pos, "c7c8N").is_err());
    assert!(parse_uci_move(&promo_pos, "c7c8n").is_ok());

    // Reject null moves & invalid SAN syntax.
    for bad in ["", "--", "Z0", "e4=X", "Qh9"] {
        assert!(
            parse_san_move(&start, bad).is_err(),
            "expected SAN rejection: {bad}"
        );
    }

    // Ambiguous rook move: both Ra1 and Rh1 can legally reach d1 with Ke2.
    let ambig_pos = parse_fen_strict("4k3/8/8/8/8/8/4K3/R6R w - - 0 1").expect("ambig_pos");
    assert!(parse_san_move(&ambig_pos, "Rd1").is_err());
    assert!(parse_san_move(&ambig_pos, "Rad1").is_ok());
    assert!(parse_san_move(&ambig_pos, "Rhd1").is_ok());
}

#[test]
fn material_points_and_phase_points_are_distinct_and_accurate() {
    let start = GameState::startpos();
    let by_color = material_points_by_color(start.position());
    assert_eq!(by_color.white, MaterialPoints(39));
    assert_eq!(by_color.black, MaterialPoints(39));
    assert_eq!(material_balance(start.position(), Color::White), 0);
    assert_eq!(material_balance(start.position(), Color::Black), 0);
    assert_eq!(
        phase_points(start.position()),
        PhasePoints(MAX_PHASE_POINTS)
    );
    assert_eq!(MAX_PHASE_POINTS, 24);

    // White up a queen (9) and knight (3) vs Black rook (5) and 2 pawns (2).
    // MaterialPoints: W = 9+3 = 12, B = 5+2 = 7 => balance W = +5, B = -5.
    // PhasePoints: Q(4)+N(1)+R(2) = 7 (pawns = 0!).
    let asym = parse_fen_strict("4k3/pp6/8/8/8/8/3N1Q2/r3K3 w - - 0 1").expect("asymmetric fen");
    assert_eq!(material_points(&asym, Color::White), MaterialPoints(12));
    assert_eq!(material_points(&asym, Color::Black), MaterialPoints(7));
    assert_eq!(material_balance(&asym, Color::White), 5);
    assert_eq!(material_balance(&asym, Color::Black), -5);
    assert_eq!(phase_points(&asym), PhasePoints(7));
}

#[test]
fn repetition_tracker_clears_on_irreversible_move_and_checkmate_overrides_fivefold() {
    let mut state = GameState::startpos();
    for _ in 0..4 {
        for m in ["Nf3", "Nf6", "Ng1", "Ng8"] {
            state.push_san(m).expect("knight dance");
        }
    }
    assert_eq!(state.repetition_count(), 5);
    assert_eq!(
        state.outcome(),
        GameOutcome::Draw {
            reason: DrawReason::FivefoldRepetition
        }
    );

    // Pawn push resets halfmove clock and clears prior repetition segment.
    state.push_san("e3").expect("pawn move");
    assert_eq!(state.repetition_count(), 1);
    assert_eq!(state.outcome(), GameOutcome::Ongoing);

    // Verify FIDE Art. 9.6.2 precedence: checkmate overrides repetition_count >= 5.
    let mate_pos = parse_fen_strict("R5k1/5ppp/8/8/8/8/5PPP/6K1 b - - 0 1").expect("mate");
    let status = position_status(&mate_pos, 5);
    assert_eq!(
        status.outcome,
        GameOutcome::Checkmate {
            winner: Side::White
        }
    );
    assert!(!status.is_fivefold_draw);
    assert!(!status.is_threefold_claimable);
    assert!(status.claimable_draws.is_empty());

    // Direct RepetitionTracker check: halfmoves > 0 increments; halfmoves == 0 clears.
    let mut tracker = RepetitionTracker::new(state.position());
    assert_eq!(tracker.count(state.position()), 1);
    assert_eq!(tracker.record(state.position()), 1);
    state.push_san("Nf6").expect("quiet move for halfmoves > 0");
    assert_eq!(state.position().halfmoves(), 1);
    tracker.reset(state.position());
    assert_eq!(tracker.count(state.position()), 1);
    assert_eq!(tracker.record(state.position()), 2);
    tracker.reset(state.position());
    assert_eq!(tracker.count(state.position()), 1);
}

#[test]
fn opening_book_loads_all_tsv_files_and_handles_transpositions() {
    let openings_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/openings");
    let book = OpeningBook::from_dir(&openings_dir).expect("load openings TSVs");

    assert_eq!(book.rows_loaded(), 3865);
    assert!(
        book.len() > 3500,
        "expected >3500 unique positions, got {}",
        book.len()
    );

    let start = GameState::startpos();

    // Sicilian Najdorf + out-of-book continuation returns deepest book match.
    let najdorf = book
        .deepest_match_san(
            start.position(),
            &[
                "e4", "c5", "Nf3", "d6", "d4", "cxd4", "Nxd4", "Nf6", "Nc3", "a6", "h4", "h5",
                "a3", "b5",
            ],
        )
        .expect("najdorf lookup")
        .expect("najdorf match");
    assert!(
        najdorf.eco.starts_with('B'),
        "unexpected ECO: {}",
        najdorf.eco
    );
    assert!(
        najdorf.name.contains("Sicilian"),
        "unexpected opening name: {}",
        najdorf.name
    );
    assert!(
        najdorf.ply >= 10,
        "expected deep ply match, got {}",
        najdorf.ply
    );

    // Transposition check: 1. c4 Nf6 2. d4 vs 1. d4 Nf6 2. c4.
    let order_a = book
        .deepest_match_san(start.position(), &["d4", "Nf6", "c4"])
        .expect("order a")
        .expect("match a");
    let order_b = book
        .deepest_match_san(start.position(), &["c4", "Nf6", "d4"])
        .expect("order b")
        .expect("match b");
    assert_eq!(order_a.position_key, order_b.position_key);
    assert_eq!(order_a.eco, order_b.eco);
    assert_eq!(order_a.name, order_b.name);

    // UCI deepest match works identically.
    let uci_match = book
        .deepest_match_uci(start.position(), &["d2d4", "g8f6", "c2c4"])
        .expect("uci lookup")
        .expect("uci match");
    assert_eq!(uci_match, order_a);

    // Malformed TSV fails cleanly with typed error.
    let bad =
        OpeningBook::from_tsv_sources(&[("bad.tsv", "eco\tname\tpgn\nA00\tBad\t1. e4 Qxe9\n")]);
    assert!(bad.is_err());
    let bad_cols =
        OpeningBook::from_tsv_sources(&[("bad.tsv", "eco\tname\tpgn\nA00\tMissingPgn\n")]);
    assert!(bad_cols.is_err());
}
