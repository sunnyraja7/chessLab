// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests for `repertoire` (F1) and `puzzles` (F3 + SM-2).
//!
//! Uses in-memory SQLite databases initialized directly from
//! `src-tauri/migrations/0001_initial.sql` with `PRAGMA foreign_keys = ON`.

use std::fs;
use std::path::PathBuf;

use chesslab_lib::error::ErrorCode;
use chesslab_lib::puzzles::{
    ACTIVITY_KIND_PUZZLE_ATTEMPT, AttemptInput, AttemptOutcome, DEFAULT_DAILY_NEW_LIMIT,
    DEFAULT_EASE, DEFAULT_MAX_VERIFICATION_NODES, DifficultyInputs, IsoDate, MAX_EASE,
    MAX_SOLVER_MOVES, MIN_EASE, NewPuzzleInput, PuzzleStatus, QueueBucket, QueueCandidate,
    SearchLine, Sm2State, ValidationDecision, ValidationRejectReason,
    adjust_difficulty_for_owner_rate, apply_sm2, compute_difficulty, delete_for_game,
    expected_score_cp, extend_puzzle_line, extract_candidates_from_db, get_daily_queue, get_puzzle,
    insert_puzzle, is_puzzle_candidate, is_quiet_move, list_puzzles, order_queue, puzzle_stats,
    record_attempt, restore_for_game, serialize_accepted_json, serialize_solution_json,
    suspend_for_recycled_game, validate_search_lines, verification_node_budget,
    verification_node_budget_with_cap,
};
use chesslab_lib::repertoire::{
    ColorSide, DeviationBy, RepertoireImportOptions, STARTPOS_FEN, canonical_fen_of,
    compare_game_with_repertoire, create_repertoire, delete_repertoire, delete_repertoire_move,
    get_moves_at_position, get_repertoire, get_repertoire_tree, import_repertoire_pgn,
    list_repertoires, parse_move_for_position, parse_position, play_repertoire_move,
    position_key_of, record_game_deviation, rename_repertoire, repertoire_stats, set_move_note,
    set_move_preferred,
};
use rusqlite::{Connection, params};
use shakmaty::uci::UciMove;
use shakmaty::{Chess, Position};
use uuid::Uuid;

const INITIAL_SQL: &str = include_str!("../migrations/0001_initial.sql");

fn open_test_db() -> Connection {
    let conn = Connection::open_in_memory().expect("open in-memory sqlite");
    conn.pragma_update(None, "foreign_keys", "ON")
        .expect("enable foreign_keys");
    conn.execute_batch(INITIAL_SQL)
        .expect("apply 0001_initial.sql");
    conn
}

fn repertoire_fixture_pgn() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/pgn/repertoire_sample.pgn");
    fs::read_to_string(&path).expect("read repertoire_sample.pgn")
}

/// Inserts a game plus its validated mainline moves into `games` and `moves`.
fn insert_game_with_moves(
    conn: &Connection,
    tag: &str,
    user_color: Option<&str>,
    result: &str,
    san_moves: &[&str],
    deleted_at: Option<&str>,
    is_primary: i64,
) -> i64 {
    let now = "2026-12-26T12:00:00.000Z";
    conn.execute(
        "INSERT INTO games (
           uuid, original_pgn, normalized_pgn, start_fen,
           white, black, played_date, utc_time, result, user_color,
           ply_count, import_source, moves_hash, identity_hash, content_hash,
           is_primary, analysis_status, created_at, updated_at, deleted_at
         ) VALUES (
           ?1, '1. e4', '1. e4', ?2,
           'ChessLabOwner', 'Opponent', '2026-12-20', '12:00:00', ?3, ?4,
           ?5, 'test', ?6, ?7, ?8,
           ?9, 'none', ?10, ?10, ?11
         );",
        params![
            Uuid::new_v4().to_string(),
            STARTPOS_FEN,
            result,
            user_color,
            san_moves.len() as i64,
            format!("mh-{tag}"),
            format!("ih-{tag}"),
            format!("ch-{tag}"),
            is_primary,
            now,
            deleted_at,
        ],
    )
    .expect("insert game");
    let game_id = conn.last_insert_rowid();

    let mut pos = Chess::default();
    for (idx, san_str) in san_moves.iter().enumerate() {
        let mv = parse_move_for_position(&pos, san_str).expect("parse game move");
        let fen_before = canonical_fen_of(&pos);
        let pos_key = position_key_of(&pos);
        let uci = UciMove::from_standard(mv).to_string();
        conn.execute(
            "INSERT INTO moves (game_id, ply, san, uci, fen_before, position_key) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6);",
            params![game_id, (idx + 1) as i64, san_str, uci, fen_before, pos_key],
        )
        .expect("insert move");
        pos.play_unchecked(mv);
    }

    game_id
}

type MoveAnalysisSeed<'a> = (i64, &'a str, f64, Option<f64>, Option<&'a str>);

/// Inserts a complete analysis run pointing `games.current_run_id` at it, plus optional
/// opening move analyses `(ply, classification, loss, move_accuracy, tags_json)`.
fn attach_complete_run(
    conn: &Connection,
    game_id: i64,
    status: &str,
    analyses: &[MoveAnalysisSeed<'_>],
) -> i64 {
    conn.execute(
        "INSERT INTO analysis_runs (
           game_id, profile, settings_json, engine_name, classifier_version,
           status, started_at, finished_at
         ) VALUES (?1, 'deep', '{}', 'Stockfish 19', 1, ?2,
                   '2026-12-26T12:00:00.000Z', '2026-12-26T12:01:00.000Z');",
        params![game_id, status],
    )
    .expect("insert analysis run");
    let run_id = conn.last_insert_rowid();

    conn.execute(
        "UPDATE games SET current_run_id = ?1, analysis_status = ?2 WHERE id = ?3;",
        params![run_id, status, game_id],
    )
    .expect("link current_run_id");

    for &(ply, class, loss, move_acc, tags_json) in analyses {
        conn.execute(
            "INSERT INTO move_analysis (
               run_id, ply, loss, move_accuracy, classification, phase, tags_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, 'opening', ?6);",
            params![run_id, ply, loss, move_acc, class, tags_json],
        )
        .expect("insert move_analysis");
    }

    run_id
}

fn position_key_after(moves: &[&str]) -> String {
    let mut pos = Chess::default();
    for m in moves {
        let mv = parse_move_for_position(&pos, m).expect("legal move");
        pos.play_unchecked(mv);
    }
    position_key_of(&pos)
}

fn line(uci: &str, cp: Option<i32>, mate: Option<i32>) -> SearchLine {
    SearchLine {
        pv_uci: vec![uci.to_string()],
        cp,
        mate,
    }
}

/// Finds a centipawn value (from mover perspective) whose `E(cp)` is approximately `target`.
fn cp_for_expected_score(target: f64) -> i32 {
    let clamped = target.clamp(0.03, 0.97);
    let logit = (clamped / (1.0 - clamped)).ln();
    (logit / 0.003_682_08).round() as i32
}

fn make_puzzle_input(
    fen: &str,
    sol: &[&str],
    game_id: Option<i64>,
    due: Option<IsoDate>,
) -> NewPuzzleInput {
    let side = if fen.split_whitespace().nth(1) == Some("b") {
        "black"
    } else {
        "white"
    };
    NewPuzzleInput {
        fen: fen.to_string(),
        side: side.to_string(),
        solution_moves_uci: sol.iter().map(|s| (*s).to_string()).collect(),
        root_accepted_uci: vec![sol[0].to_string()],
        accepted_by_solver_ply: vec![vec![sol[0].to_string()]],
        explanation_json: None,
        themes: Some("tactics".to_string()),
        difficulty: Some(2),
        source_game_id: game_id,
        source_ply: Some(10),
        due_date: due,
    }
}

// ============================================================================
// Repertoire (F1) tests
// ============================================================================

#[test]
fn repertoire_crud_and_move_editing_work() {
    let conn = open_test_db();

    assert!(create_repertoire(&conn, "   ", ColorSide::White).is_err());

    let white = create_repertoire(&conn, "1.e4 White", ColorSide::White).expect("create white");
    let black = create_repertoire(&conn, "vs 1.d4 Black", ColorSide::Black).expect("create black");
    assert_eq!(white.color, ColorSide::White);
    assert_eq!(black.color, ColorSide::Black);

    assert_eq!(list_repertoires(&conn, None).expect("list all").len(), 2);
    assert_eq!(
        list_repertoires(&conn, Some(ColorSide::White))
            .expect("list white")
            .len(),
        1
    );
    assert_eq!(
        list_repertoires(&conn, Some(ColorSide::Black))
            .expect("list black")
            .len(),
        1
    );

    rename_repertoire(&conn, white.id, "Italian White").expect("rename");
    assert_eq!(
        get_repertoire(&conn, white.id).expect("get").name,
        "Italian White"
    );

    let played = play_repertoire_move(
        &conn,
        white.id,
        STARTPOS_FEN,
        "e4",
        false,
        Some("King's pawn"),
    )
    .expect("play e4");
    assert_eq!(played.mv.uci, "e2e4");
    assert_eq!(played.mv.san, "e4");
    assert!(!played.mv.is_preferred);
    assert_eq!(played.mv.note.as_deref(), Some("King's pawn"));

    // Illegal move rejected cleanly.
    let illegal = play_repertoire_move(&conn, white.id, STARTPOS_FEN, "e5", false, None);
    assert_eq!(
        illegal.expect_err("illegal move").code,
        ErrorCode::PgnIllegalMove
    );

    // Update preferred and note flags.
    set_move_preferred(&conn, played.mv.id, true).expect("set preferred");
    set_move_note(&conn, played.mv.id, Some("Main weapon")).expect("set note");
    let fetched = get_moves_at_position(&conn, white.id, &played.mv.position_key).expect("lookup");
    assert_eq!(fetched.len(), 1);
    assert!(fetched[0].is_preferred);
    assert_eq!(fetched[0].note.as_deref(), Some("Main weapon"));

    // Play reply by UCI.
    let reply = play_repertoire_move(&conn, white.id, &played.resulting_fen, "e7e5", false, None)
        .expect("play e7e5");
    assert_eq!(reply.mv.san, "e5");

    // Delete single move and then cascade delete repertoire.
    delete_repertoire_move(&conn, reply.mv.id).expect("delete move");
    delete_repertoire(&conn, white.id).expect("delete repertoire");
    assert_eq!(
        get_repertoire(&conn, white.id)
            .expect_err("missing repertoire")
            .code,
        ErrorCode::NotFound
    );
    let remaining_moves: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM repertoire_moves WHERE repertoire_id = ?1;",
            params![white.id],
            |r| r.get(0),
        )
        .expect("count moves");
    assert_eq!(remaining_moves, 0);
}

#[test]
fn repertoire_sample_pgn_imports_variations_notes_and_joins_transpositions() {
    let mut conn = open_test_db();
    let pgn = repertoire_fixture_pgn();

    let white = create_repertoire(&conn, "White 1.e4", ColorSide::White).expect("create white");
    let white_opts = RepertoireImportOptions {
        owner_name_filter: Some("ChessLabOwner".to_string()),
        ..RepertoireImportOptions::default()
    };
    let white_report = import_repertoire_pgn(&mut conn, white.id, &pgn, &white_opts)
        .expect("import white repertoire");
    assert_eq!(white_report.games_found, 2);
    assert_eq!(white_report.games_imported, 1);
    assert_eq!(white_report.games_skipped, 1);
    assert!(white_report.errors.is_empty());

    // Both move orders reach the exact same 4-field position_key:
    // 1. e4 e5 2. Nf3 Nc6 3. Bc4 Nf6 4. Nc3
    // 1. e4 e5 2. Nf3 Nf6 3. Nc3 Nc6 4. Bc4
    let key_via_italian = position_key_after(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Nf6", "Nc3"]);
    let key_via_petrov = position_key_after(&["e4", "e5", "Nf3", "Nf6", "Nc3", "Nc6", "Bc4"]);
    assert_eq!(key_via_italian, key_via_petrov);

    // Transposition joins directly onto the shared continuation 4... Nxe4.
    let shared_moves =
        get_moves_at_position(&conn, white.id, &key_via_petrov).expect("get transposed moves");
    assert_eq!(shared_moves.len(), 1);
    assert_eq!(shared_moves[0].san, "Nxe4");

    // Check preferred vs non-preferred alternative at 1. e4 e5 2. Nf3 Nc6 3. Bc4 Nf6.
    let key_before_4 = position_key_after(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Nf6"]);
    let options_at_4 = get_moves_at_position(&conn, white.id, &key_before_4).expect("moves at 4");
    assert_eq!(options_at_4.len(), 2);
    assert_eq!(options_at_4[0].san, "Nc3");
    assert!(options_at_4[0].is_preferred);
    assert!(
        options_at_4[0]
            .note
            .as_deref()
            .is_some_and(|n| n.contains("two move orders"))
    );
    assert_eq!(options_at_4[1].san, "Ng5");
    assert!(!options_at_4[1].is_preferred);

    // Verify Petrov Defense comment and $1 preferred marker on 3. Nc3.
    let key_after_petrov_2 = position_key_after(&["e4", "e5", "Nf3"]);
    let petrov_edges = get_moves_at_position(&conn, white.id, &key_after_petrov_2).expect("petrov");
    let nf6_edge = petrov_edges
        .iter()
        .find(|m| m.san == "Nf6")
        .expect("2...Nf6 present");
    assert_eq!(nf6_edge.note.as_deref(), Some("Petrov Defense"));

    let key_after_2nf6 = position_key_after(&["e4", "e5", "Nf3", "Nf6"]);
    let after_2nf6 =
        get_moves_at_position(&conn, white.id, &key_after_2nf6).expect("after 2...Nf6");
    assert_eq!(after_2nf6[0].san, "Nc3");
    assert!(after_2nf6[0].is_preferred);
    assert_eq!(
        after_2nf6[0].note.as_deref(),
        Some("Transposing toward Four Knights")
    );

    // Black QGD repertoire transposition (with EP square cleared).
    let black = create_repertoire(&conn, "Black QGD", ColorSide::Black).expect("create black");
    let black_opts = RepertoireImportOptions {
        game_index: Some(1),
        ..RepertoireImportOptions::default()
    };
    let black_report = import_repertoire_pgn(&mut conn, black.id, &pgn, &black_opts)
        .expect("import black repertoire");
    assert_eq!(black_report.games_imported, 1);
    assert!(black_report.errors.is_empty());

    let qgd_main = position_key_after(&["d4", "d5", "c4", "e6", "Nc3", "Nf6", "Nf3"]);
    let qgd_alt = position_key_after(&["d4", "Nf6", "c4", "e6", "Nf3", "d5", "Nc3"]);
    assert_eq!(qgd_main, qgd_alt);
    assert_eq!(qgd_main.split_whitespace().count(), 4);
    assert_eq!(qgd_main.split_whitespace().nth(3), Some("-"));

    let qgd_continuations = get_moves_at_position(&conn, black.id, &qgd_alt).expect("QGD shared");
    assert_eq!(qgd_continuations.len(), 1);
    assert_eq!(qgd_continuations[0].san, "Be7");
}

#[test]
fn repertoire_import_handles_bom_bad_game_recovery_nesting_and_cycles() {
    let mut conn = open_test_db();
    let rep = create_repertoire(&conn, "Resilience", ColorSide::White).expect("create rep");

    // Game 1 has an illegal move, Game 2 is valid with a UTF-8 BOM.
    let pgn = "\u{feff}[Event \"Broken\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n\
               1. e4 e5 2. Ke5 *\n\n\
               [Event \"Valid\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n\
               1. d4 d5 (1... Nf6) 2. c4 *\n";
    let report = import_repertoire_pgn(&mut conn, rep.id, pgn, &RepertoireImportOptions::default())
        .expect("import mixed pgn");
    assert_eq!(report.games_found, 2);
    assert_eq!(report.games_imported, 1);
    assert_eq!(report.errors.len(), 1);
    assert_eq!(report.errors[0].game_number, 1);

    // Excessive variation nesting is safely bounded without stack overflow.
    let deep = format!(
        "[Event \"Deep\"]\n[Result \"*\"]\n\n1. e4 {} 1... e5 {} *\n",
        "(1. d4 ".repeat(40),
        ")".repeat(40)
    );
    let opts = RepertoireImportOptions {
        max_variation_depth: 10,
        ..RepertoireImportOptions::default()
    };
    let deep_report = import_repertoire_pgn(&mut conn, rep.id, &deep, &opts).expect("deep import");
    assert_eq!(deep_report.errors.len(), 1);
    assert!(deep_report.errors[0].reason.contains("nesting"));

    // Cycle-safe tree expansion terminates when a repetition loop exists.
    let mut pos = Chess::default();
    let mut fens = vec![canonical_fen_of(&pos)];
    for m in ["Nf3", "Nf6", "Ng1", "Ng8"] {
        let mv = parse_move_for_position(&pos, m).expect("legal cycle move");
        pos.play_unchecked(mv);
        fens.push(canonical_fen_of(&pos));
    }
    for (idx, m) in ["Nf3", "Nf6", "Ng1", "Ng8"].iter().enumerate() {
        let _ = play_repertoire_move(&conn, rep.id, &fens[idx], m, false, None)
            .expect("insert cycle edge");
    }
    let tree = get_repertoire_tree(&conn, rep.id, STARTPOS_FEN, 12).expect("expand cyclic tree");
    fn has_cycle(node: &chesslab_lib::repertoire::RepertoireTreeNode) -> bool {
        node.is_cycle || node.edges.iter().any(|e| has_cycle(&e.child))
    }
    assert!(has_cycle(&tree));
}

#[test]
fn repertoire_deviation_detection_distinguishes_owner_opponent_and_end_of_line() {
    let mut conn = open_test_db();
    let white = create_repertoire(&conn, "White 1.e4", ColorSide::White).expect("create white");
    let opts = RepertoireImportOptions {
        game_index: Some(0),
        ..RepertoireImportOptions::default()
    };
    let _ = import_repertoire_pgn(&mut conn, white.id, &repertoire_fixture_pgn(), &opts)
        .expect("import white");

    // Opponent deviates on ply 4 (2... d6 instead of 2... Nc6 / 2... Nf6).
    let opp_dev_game = insert_game_with_moves(
        &conn,
        "opp-dev",
        Some("white"),
        "1-0",
        &["e4", "e5", "Nf3", "d6", "d4"],
        None,
        1,
    );
    let cmp_opp =
        compare_game_with_repertoire(&conn, opp_dev_game, white.id).expect("compare opp dev");
    assert_eq!(cmp_opp.first_deviation_ply, Some(4));
    assert_eq!(cmp_opp.deviated_by, DeviationBy::Opponent);
    assert_eq!(cmp_opp.played_san.as_deref(), Some("d6"));
    assert_eq!(cmp_opp.matched_plies, 3);
    assert_eq!(cmp_opp.expected_all_moves.len(), 2);

    // Owner deviates on ply 5 (3. d4 instead of preferred 3. Bc4).
    let own_dev_game = insert_game_with_moves(
        &conn,
        "own-dev",
        Some("white"),
        "0-1",
        &["e4", "e5", "Nf3", "Nc6", "d4"],
        None,
        1,
    );
    let cmp_own =
        compare_game_with_repertoire(&conn, own_dev_game, white.id).expect("compare own dev");
    assert_eq!(cmp_own.first_deviation_ply, Some(5));
    assert_eq!(cmp_own.deviated_by, DeviationBy::Owner);
    assert_eq!(cmp_own.played_san.as_deref(), Some("d4"));
    assert_eq!(cmp_own.expected_preferred_moves.len(), 1);
    assert_eq!(cmp_own.expected_preferred_moves[0].san, "Bc4");

    // Persist deviation JSON onto an analysis run.
    let run_id = attach_complete_run(&conn, own_dev_game, "complete", &[]);
    record_game_deviation(&conn, run_id, &cmp_own).expect("record deviation");
    let saved_json: String = conn
        .query_row(
            "SELECT repertoire_deviation_json FROM analysis_runs WHERE id = ?1;",
            params![run_id],
            |r| r.get(0),
        )
        .expect("read deviation json");
    assert!(saved_json.contains("\"deviated_by\":\"owner\""));

    // Reaching end of repertoire coverage via transposed move order is NOT a deviation.
    let exact_game = insert_game_with_moves(
        &conn,
        "exact-transposed",
        Some("white"),
        "1-0",
        &[
            "e4", "e5", "Nf3", "Nf6", "Nc3", "Nc6", "Bc4", "Nxe4", "Nxe4", "d5", "Bd3", "dxe4",
            "Bxe4", "Bd6", "O-O", "O-O", "d3",
        ],
        None,
        1,
    );
    let cmp_exact = compare_game_with_repertoire(&conn, exact_game, white.id).expect("exact");
    assert_eq!(cmp_exact.first_deviation_ply, None);
    assert_eq!(cmp_exact.deviated_by, DeviationBy::None);
    assert_eq!(cmp_exact.matched_plies, 16);

    // Mismatched color fails explicitly.
    let black_game = insert_game_with_moves(
        &conn,
        "wrong-color",
        Some("black"),
        "0-1",
        &["e4", "e5"],
        None,
        1,
    );
    assert_eq!(
        compare_game_with_repertoire(&conn, black_game, white.id)
            .expect_err("color mismatch")
            .code,
        ErrorCode::InvalidInput
    );
}

#[test]
fn repertoire_stats_enforces_weak_line_five_game_threshold_and_part11_scope() {
    let conn = open_test_db();
    let white = create_repertoire(&conn, "White Stats", ColorSide::White).expect("create");
    let _ = play_repertoire_move(&conn, white.id, STARTPOS_FEN, "e4", true, None).expect("e4");
    let after_e4 = canonical_fen_of(&{
        let mut p = parse_position(STARTPOS_FEN).expect("pos");
        p.play_unchecked(parse_move_for_position(&p, "e4").expect("e4"));
        p
    });
    let _ = play_repertoire_move(&conn, white.id, &after_e4, "c5", false, None).expect("c5");
    let _ = play_repertoire_move(&conn, white.id, &after_e4, "e5", false, None).expect("e5");
    let _ = play_repertoire_move(&conn, white.id, &after_e4, "e6", false, None).expect("e6");

    // 4 lost games vs 1... c5 -> MUST NOT be marked weak (< 5 games).
    for i in 0..4 {
        let _ = insert_game_with_moves(
            &conn,
            &format!("sic-{i}"),
            Some("white"),
            "0-1",
            &["e4", "c5", "Nf3"],
            None,
            1,
        );
    }

    // Deleted and non-primary games MUST be excluded from stats (even if they would push c5 to 6 games).
    let _ = insert_game_with_moves(
        &conn,
        "sic-deleted",
        Some("white"),
        "0-1",
        &["e4", "c5"],
        Some("2026-12-25T00:00:00.000Z"),
        1,
    );
    let _ = insert_game_with_moves(
        &conn,
        "sic-secondary",
        Some("white"),
        "0-1",
        &["e4", "c5"],
        None,
        0,
    );

    // 5 games vs 1... e5 (1W 0D 4L = 20% score) -> MUST be marked weak!
    for i in 0..5 {
        let res = if i == 0 { "1-0" } else { "0-1" };
        let gid = insert_game_with_moves(
            &conn,
            &format!("e5-{i}"),
            Some("white"),
            res,
            &["e4", "e5", "Bc4"],
            None,
            1,
        );
        if i == 0 {
            // Complete run with one book move (excluded) and one non-book move (80.0).
            let _ = attach_complete_run(
                &conn,
                gid,
                "complete",
                &[
                    (1, "book", 0.0, Some(100.0), None),
                    (3, "good", 0.03, Some(80.0), None),
                    (5, "forced", 0.0, Some(100.0), Some("[\"forced\"]")),
                ],
            );
        } else if i == 1 {
            // Partial run must be excluded from opening accuracy!
            let _ = attach_complete_run(
                &conn,
                gid,
                "partial",
                &[(3, "blunder", 0.4, Some(10.0), None)],
            );
        }
    }

    // 5 unfinished (*) games vs 1... e6 -> result_games = 0 -> MUST NOT be marked weak.
    for i in 0..5 {
        let _ = insert_game_with_moves(
            &conn,
            &format!("fr-{i}"),
            Some("white"),
            "*",
            &["e4", "e6"],
            None,
            1,
        );
    }

    // 1 deviation vs 1. e4 (Black played 1... d5).
    let _ = insert_game_with_moves(
        &conn,
        "scandi",
        Some("white"),
        "1-0",
        &["e4", "d5"],
        None,
        1,
    );

    let stats = repertoire_stats(&conn, white.id).expect("repertoire stats");
    assert_eq!(stats.total_games, 15);
    assert_eq!(stats.total_result_games, 10);
    assert_eq!(stats.opening_accuracy_games, 1);
    let acc = stats.avg_opening_accuracy.expect("opening accuracy");
    assert!((acc - 80.0).abs() < 1e-6);

    let c5 = stats.lines.iter().find(|l| l.san == "c5").expect("c5 line");
    assert_eq!(c5.games, 4);
    assert_eq!(c5.loss_pct, Some(100.0));
    assert!(!c5.is_weak_line, "4 games must NOT trigger weak line");

    let e5 = stats.lines.iter().find(|l| l.san == "e5").expect("e5 line");
    assert_eq!(e5.games, 5);
    assert_eq!(e5.wins, 1);
    assert_eq!(e5.losses, 4);
    assert!((e5.score_pct.expect("score") - 20.0).abs() < 1e-6);
    assert!(
        e5.is_weak_line,
        "5 finished games at 20% MUST trigger weak line"
    );
    assert_eq!(e5.frequent_variations[0].san, "Bc4");
    assert_eq!(e5.frequent_variations[0].games, 5);

    let e6 = stats.lines.iter().find(|l| l.san == "e6").expect("e6 line");
    assert_eq!(e6.games, 5);
    assert_eq!(e6.result_games, 0);
    assert_eq!(e6.score_pct, None);
    assert!(!e6.is_weak_line);

    let e4 = stats.lines.iter().find(|l| l.san == "e4").expect("e4 line");
    assert_eq!(e4.result_games, 10);
    assert!((e4.score_pct.expect("score") - 20.0).abs() < 1e-6);
    assert!(
        e4.is_weak_line,
        "10 finished games at 20% MUST trigger weak line"
    );

    assert_eq!(stats.weak_line_count, 2);
    assert!(
        stats
            .common_deviations
            .iter()
            .any(|d| d.played_san == "d5" && d.deviated_by == DeviationBy::Opponent)
    );
}

// ============================================================================
// Puzzles (F3 + SM-2) tests
// ============================================================================

#[test]
fn puzzle_candidate_extraction_and_verification_budget_match_spec_and_adr013() {
    assert!(is_puzzle_candidate(
        true,
        Some(0.10),
        Some("inaccuracy"),
        false
    ));
    assert!(is_puzzle_candidate(
        true,
        Some(0.05),
        Some("missed_win"),
        true
    ));
    assert!(is_puzzle_candidate(true, None, Some("missed_win"), false));
    assert!(!is_puzzle_candidate(
        true,
        Some(0.09),
        Some("inaccuracy"),
        false
    ));
    assert!(!is_puzzle_candidate(
        false,
        Some(0.50),
        Some("blunder"),
        true
    ));

    assert_eq!(verification_node_budget(300_000), 1_200_000);
    assert_eq!(verification_node_budget(2_000_000), 8_000_000);
    assert_eq!(DEFAULT_MAX_VERIFICATION_NODES, 16_000_000);
    assert_eq!(verification_node_budget(12_000_000), 16_000_000);
    assert_eq!(
        verification_node_budget_with_cap(12_000_000, 24_000_000),
        24_000_000
    );

    let conn = open_test_db();
    let game_id = insert_game_with_moves(
        &conn,
        "cand",
        Some("white"),
        "0-1",
        &["e4", "e5", "Nf3", "Nc6"],
        None,
        1,
    );
    let _ = attach_complete_run(
        &conn,
        game_id,
        "complete",
        &[
            (1, "inaccuracy", 0.08, Some(70.0), None), // below 0.10
            (2, "blunder", 0.35, Some(10.0), None),    // opponent move
            (3, "missed_win", 0.18, Some(40.0), None), // owner missed_win
        ],
    );
    let candidates = extract_candidates_from_db(&conn, game_id).expect("extract");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].ply, 3);
    assert!(candidates[0].is_missed_win);

    // Partial run returns no candidates.
    let partial_game = insert_game_with_moves(
        &conn,
        "cand-partial",
        Some("white"),
        "0-1",
        &["e4", "e5"],
        None,
        1,
    );
    let _ = attach_complete_run(
        &conn,
        partial_game,
        "partial",
        &[(1, "blunder", 0.40, Some(5.0), None)],
    );
    assert!(
        extract_candidates_from_db(&conn, partial_game)
            .expect("partial")
            .is_empty()
    );
}

#[test]
fn puzzle_validation_accepts_one_or_two_and_rejects_ambiguous_or_close_gaps() {
    let best_cp = cp_for_expected_score(0.85);
    let second_within_002 = cp_for_expected_score(0.835);
    let third_within_002 = cp_for_expected_score(0.832);
    let alt_far = cp_for_expected_score(0.70); // gap ~0.15 > 0.10
    let alt_008 = cp_for_expected_score(0.77); // gap ~0.08 <= 0.10

    // 1. Unique move accepted.
    let unique = validate_search_lines(&[
        line("d1h5", Some(best_cp), None),
        line("e2e4", Some(alt_far), None),
    ]);
    match unique {
        ValidationDecision::Accepted(acc) => {
            assert_eq!(acc.best_uci, "d1h5");
            assert_eq!(acc.accepted_uci, vec!["d1h5"]);
        }
        other => panic!("expected accepted unique, got {other:?}"),
    }

    // 2. Two moves within 0.02 accepted (with duplicate best deduplicated).
    let two_ok = validate_search_lines(&[
        line("d1h5", Some(best_cp), None),
        line("d1h5", Some(alt_far), None), // duplicate worse entry ignored
        line("f1c4", Some(second_within_002), None),
        line("e2e4", Some(alt_far), None),
    ]);
    match two_ok {
        ValidationDecision::Accepted(acc) => {
            assert_eq!(acc.best_uci, "d1h5");
            assert_eq!(acc.accepted_uci, vec!["d1h5", "f1c4"]);
        }
        other => panic!("expected 2 accepted, got {other:?}"),
    }

    // 3. >2 moves within 0.02 rejected.
    let three_ambig = validate_search_lines(&[
        line("d1h5", Some(best_cp), None),
        line("f1c4", Some(second_within_002), None),
        line("g1f3", Some(third_within_002), None),
    ]);
    assert!(matches!(
        three_ambig,
        ValidationDecision::Rejected {
            reason: ValidationRejectReason::TooManyAcceptedMoves { count: 3 }
        }
    ));

    // 4. Best non-accepted move ~0.08 behind best rejected.
    let actual_gap = expected_score_cp(best_cp) - expected_score_cp(alt_008);
    assert!(actual_gap > 0.06 && actual_gap < 0.10);
    let too_close = validate_search_lines(&[
        line("d1h5", Some(best_cp), None),
        line("e2e4", Some(alt_008), None),
    ]);
    assert!(matches!(
        too_close,
        ValidationDecision::Rejected {
            reason: ValidationRejectReason::AlternativeTooClose { .. }
        }
    ));

    // 5. Forced mate beats high cp and orders faster mate first.
    let mate_pick = validate_search_lines(&[
        line("d1f7", None, Some(3)),
        line("e2e4", None, Some(1)),
        line("a2a3", Some(0), None),
    ]);
    match mate_pick {
        ValidationDecision::Accepted(acc) => {
            assert_eq!(acc.best_uci, "e2e4");
            assert_eq!(acc.accepted_uci, vec!["e2e4", "d1f7"]);
        }
        other => panic!("expected mate accepted, got {other:?}"),
    }
}

#[test]
fn puzzle_extension_caps_at_six_solver_moves_and_stops_when_uniqueness_breaks() {
    // 1. Always unique position sequence -> stops strictly at MAX_SOLVER_MOVES (6).
    let mut query_idx = 0usize;
    let legal_seq: Vec<(&str, &str)> = vec![
        ("g1f3", "b1c3"),
        ("b8c6", "a7a6"),
        ("f3g1", "c3b1"),
        ("c6b8", "a6a5"),
        ("g1f3", "b1c3"),
        ("b8c6", "a7a6"),
        ("f3g1", "c3b1"),
        ("c6b8", "a6a5"),
        ("g1f3", "b1c3"),
        ("b8c6", "a7a6"),
        ("f3g1", "c3b1"),
        ("c6b8", "a6a5"),
        ("g1f3", "b1c3"),
        ("b8c6", "a7a6"),
    ];
    let extended = extend_puzzle_line(STARTPOS_FEN, |_fen| {
        let (best, alt) = legal_seq[query_idx];
        query_idx += 1;
        vec![line(best, Some(600), None), line(alt, Some(0), None)]
    })
    .expect("6-move extension");
    assert_eq!(extended.solver_move_count, MAX_SOLVER_MOVES);
    assert_eq!(extended.solver_move_count, 6);
    // 6 solver moves + 5 opponent replies = 11 plies (always ends on solver move!).
    assert_eq!(extended.solution_moves_uci.len(), 11);
    assert_eq!(extended.accepted_by_solver_ply.len(), 6);
    assert!(extended.is_quiet_key_move);

    // Deterministic compact JSON serialization.
    let sol_json = serialize_solution_json(&extended.solution_moves_uci).expect("sol json");
    let sol_json_2 = serialize_solution_json(&extended.solution_moves_uci).expect("sol json 2");
    assert_eq!(sol_json, sol_json_2);
    assert!(sol_json.starts_with("{\"moves_uci\":["));
    let acc_json = serialize_accepted_json(
        &extended.root_accepted_uci,
        &extended.accepted_by_solver_ply,
    )
    .expect("acc json");
    assert!(acc_json.starts_with("{\"by_ply\":["));

    // 2. Uniqueness breaks on solver move #3 -> stops after solver move #2 (3 plies total).
    let mut step = 0usize;
    let short_ext = extend_puzzle_line(STARTPOS_FEN, |_fen| {
        step += 1;
        match step {
            1 => vec![line("e2e4", Some(600), None), line("a2a3", Some(0), None)], // solver 1 OK
            2 => vec![line("e7e5", Some(-400), None)],                             // opp 1
            3 => vec![line("d1h5", Some(600), None), line("a2a3", Some(0), None)], // solver 2 OK
            4 => vec![line("b8c6", Some(-400), None)],                             // opp 2
            _ => vec![line("f1c4", Some(100), None), line("g1f3", Some(0), None)], // gap ~0.091 <= 0.10!
        }
    })
    .expect("stops cleanly");
    assert_eq!(short_ext.solver_move_count, 2);
    assert_eq!(short_ext.solution_moves_uci, vec!["e2e4", "e7e5", "d1h5"]);

    // 3. Forced single legal move position is rejected (only Kh8 is legal).
    let forced_fen = "6k1/5Q2/6K1/8/8/8/8/8 b - - 0 1";
    assert!(matches!(
        extend_puzzle_line(forced_fen, |_| vec![line("g8h8", Some(-500), None)]),
        Err(ValidationRejectReason::ForcedSingleMove)
    ));
    let invalid = extend_puzzle_line("not-a-fen", |_| vec![]);
    assert!(matches!(
        invalid,
        Err(ValidationRejectReason::InvalidFen { .. })
    ));
}

#[test]
fn puzzle_difficulty_distinguishes_quiet_vs_capture_and_adjusts_for_owner_rate() {
    // Capture vs quiet check using real chess positions.
    let tact_fen = "rnbqkbnr/ppp2ppp/8/3pp3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 0 3";
    assert!(!is_quiet_move(tact_fen, "e4d5").expect("capture check"));
    assert!(is_quiet_move(tact_fen, "d2d3").expect("quiet check"));
    let check_fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
    assert!(is_quiet_move(check_fen, "f1b5").expect("Bb5 is quiet"));
    let real_check_fen = "rnbqkbnr/pppp2pp/5p2/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 3";
    assert!(!is_quiet_move(real_check_fen, "d1h5").expect("Qh5+ is check"));

    let capture_diff = compute_difficulty(DifficultyInputs {
        solution_len: 1,
        is_quiet_key_move: false,
        first_appeared_nodes: 300_000,
    });
    let quiet_diff = compute_difficulty(DifficultyInputs {
        solution_len: 1,
        is_quiet_key_move: true,
        first_appeared_nodes: 300_000,
    });
    assert!(quiet_diff > capture_diff);
    assert_eq!(capture_diff, 1);
    assert_eq!(quiet_diff, 2);

    let hard_diff = compute_difficulty(DifficultyInputs {
        solution_len: 6,
        is_quiet_key_move: true,
        first_appeared_nodes: 12_000_000,
    });
    assert_eq!(hard_diff, 5);

    // Owner success rate adjuster.
    assert_eq!(adjust_difficulty_for_owner_rate(3, 0.95, 2), 3); // too few attempts
    assert_eq!(adjust_difficulty_for_owner_rate(3, 0.90, 5), 2); // high rate -> easier
    assert_eq!(adjust_difficulty_for_owner_rate(1, 0.95, 5), 1); // clamped >= 1
    assert_eq!(adjust_difficulty_for_owner_rate(3, 0.25, 5), 4); // low rate -> harder
    assert_eq!(adjust_difficulty_for_owner_rate(5, 0.10, 5), 5); // clamped <= 5
    assert_eq!(adjust_difficulty_for_owner_rate(3, 0.60, 5), 3); // mid rate -> unchanged
}

#[test]
fn iso_date_and_sm2_variant_math_and_ease_bounds_are_exact() {
    let leap = IsoDate::parse("2024-02-29").expect("leap day");
    assert_eq!(leap.add_days(1).to_iso_string(), "2024-03-01");
    assert!(IsoDate::parse("2025-02-29").is_err());
    let nye = IsoDate::parse("2026-12-31").expect("nye");
    assert_eq!(nye.add_days(1).to_iso_string(), "2027-01-01");
    assert_eq!(nye.add_days(5).days_after(nye), 5);

    let today = IsoDate::parse("2026-12-26").expect("today");

    // Clean success sequence: intervals 1, 3, round(3 * 2.60) = 8; ease +0.05 capped at 2.8.
    let s0 = Sm2State::default();
    assert!((s0.ease - DEFAULT_EASE).abs() < 1e-9);
    let u1 = apply_sm2(&s0, AttemptOutcome::CleanSuccess, today);
    assert!(!u1.repeat_this_session);
    assert_eq!(u1.next_state.interval_days, 1);
    assert_eq!(u1.next_state.repetitions, 1);
    assert!((u1.next_state.ease - 2.55).abs() < 1e-9);
    assert_eq!(u1.next_state.due_date.as_deref(), Some("2026-12-27"));

    let u2 = apply_sm2(&u1.next_state, AttemptOutcome::CleanSuccess, today);
    assert_eq!(u2.next_state.interval_days, 3);
    assert_eq!(u2.next_state.repetitions, 2);
    assert!((u2.next_state.ease - 2.60).abs() < 1e-9);
    assert_eq!(u2.next_state.due_date.as_deref(), Some("2026-12-29"));

    let u3 = apply_sm2(&u2.next_state, AttemptOutcome::CleanSuccess, today);
    assert_eq!(u3.next_state.interval_days, 8);
    assert_eq!(u3.next_state.repetitions, 3);
    assert!((u3.next_state.ease - 2.65).abs() < 1e-9);

    // Hint success: max(1, round(interval * 1.2)).
    let h0 = apply_sm2(&s0, AttemptOutcome::HintSuccess, today);
    assert_eq!(h0.next_state.interval_days, 1);
    assert!((h0.next_state.ease - 2.50).abs() < 1e-9);
    let h3 = apply_sm2(&u2.next_state, AttemptOutcome::HintSuccess, today);
    assert_eq!(h3.next_state.interval_days, 4); // round(3 * 1.2 = 3.6) = 4
    let h5 = apply_sm2(
        &Sm2State {
            interval_days: 5,
            ..Sm2State::default()
        },
        AttemptOutcome::HintSuccess,
        today,
    );
    assert_eq!(h5.next_state.interval_days, 6);

    // Fail: interval 0, repeat session, due tomorrow, reps 0, lapses +1, ease -0.2 (min 1.3).
    let f1 = apply_sm2(&u3.next_state, AttemptOutcome::Fail, today);
    assert!(f1.repeat_this_session);
    assert_eq!(f1.next_state.interval_days, 0);
    assert_eq!(f1.next_state.repetitions, 0);
    assert_eq!(f1.next_state.lapses, 1);
    assert!((f1.next_state.ease - 2.45).abs() < 1e-9);
    assert_eq!(f1.next_state.due_date.as_deref(), Some("2026-12-27"));

    // Lower ease bound: 1.3.
    let mut low = s0.clone();
    for _ in 0..20 {
        low = apply_sm2(&low, AttemptOutcome::Fail, today).next_state;
    }
    assert!((low.ease - MIN_EASE).abs() < 1e-9);
    assert_eq!(low.lapses, 20);

    // Upper ease bound: 2.8.
    let mut high = s0;
    for _ in 0..20 {
        high = apply_sm2(&high, AttemptOutcome::CleanSuccess, today).next_state;
    }
    assert!((high.ease - MAX_EASE).abs() < 1e-9);

    // "Show solution" always counts as fail, even if solved=true.
    assert_eq!(
        AttemptOutcome::from_flags(true, false, true),
        AttemptOutcome::Fail
    );
    assert_eq!(
        AttemptOutcome::from_flags(true, true, false),
        AttemptOutcome::HintSuccess
    );
    assert_eq!(
        AttemptOutcome::from_flags(true, false, false),
        AttemptOutcome::CleanSuccess
    );
}

#[test]
fn puzzle_queue_ordering_caps_new_at_ten_and_orders_overdue_by_lapses() {
    let today = IsoDate::parse("2026-12-26").expect("today");
    let mut items = vec![
        QueueCandidate {
            id: 1,
            due_date: Some("2026-12-25".into()),
            repetitions: 1,
            lapses: 1,
            interval_days: 1,
            attempt_count: 1,
            created_at: "2026-12-01T00:00:00Z".into(),
        },
        QueueCandidate {
            id: 2,
            due_date: Some("2026-12-24".into()),
            repetitions: 0,
            lapses: 4,
            interval_days: 0,
            attempt_count: 4,
            created_at: "2026-12-01T00:00:00Z".into(),
        },
        QueueCandidate {
            id: 3,
            due_date: Some("2026-12-26".into()),
            repetitions: 1,
            lapses: 0,
            interval_days: 1,
            attempt_count: 1,
            created_at: "2026-12-01T00:00:00Z".into(),
        },
        QueueCandidate {
            id: 4,
            due_date: Some("2026-12-28".into()), // future -> excluded
            repetitions: 2,
            lapses: 0,
            interval_days: 3,
            attempt_count: 2,
            created_at: "2026-12-01T00:00:00Z".into(),
        },
    ];
    // Add 13 new puzzles -> default daily cap MUST return exactly 10.
    for id in 10..23 {
        items.push(QueueCandidate {
            id,
            due_date: None,
            repetitions: 0,
            lapses: 0,
            interval_days: 0,
            attempt_count: 0,
            created_at: format!("2026-12-{id:02}T00:00:00Z"),
        });
    }

    let ordered = order_queue(&items, today, DEFAULT_DAILY_NEW_LIMIT);
    assert_eq!(ordered.len(), 3 + 10);
    assert_eq!(ordered[0].puzzle_id, 2);
    assert_eq!(ordered[0].bucket, QueueBucket::Overdue);
    assert_eq!(ordered[1].puzzle_id, 1);
    assert_eq!(ordered[1].bucket, QueueBucket::Overdue);
    assert_eq!(ordered[2].puzzle_id, 3);
    assert_eq!(ordered[2].bucket, QueueBucket::Due);
    assert_eq!(ordered[3].puzzle_id, 10);
    assert_eq!(ordered[3].bucket, QueueBucket::New);
    assert_eq!(ordered[12].puzzle_id, 19);
    assert!(!ordered.iter().any(|e| e.puzzle_id == 4));
}

#[test]
fn puzzle_attempts_activity_log_first_try_rate_and_recycle_lifecycle() {
    let mut conn = open_test_db();
    let today = IsoDate::parse("2026-12-26").expect("today");

    let game_a = insert_game_with_moves(&conn, "ga", Some("white"), "1-0", &["e4", "e5"], None, 1);
    let game_b = insert_game_with_moves(&conn, "gb", Some("white"), "0-1", &["d4", "d5"], None, 1);

    // Empty stats -> None success rate ("—").
    let empty_stats = puzzle_stats(&conn).expect("empty stats");
    assert_eq!(empty_stats.first_tries, 0);
    assert_eq!(empty_stats.success_rate_pct, None);

    let p_a = insert_puzzle(
        &conn,
        &make_puzzle_input(
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
            &["e7e5"],
            Some(game_a),
            Some(today),
        ),
    )
    .expect("p_a");
    let p_b = insert_puzzle(
        &conn,
        &make_puzzle_input(
            "rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b KQkq - 0 1",
            &["d7d5"],
            Some(game_a),
            Some(today),
        ),
    )
    .expect("p_b");
    let p_c = insert_puzzle(
        &conn,
        &make_puzzle_input(
            "rnbqkbnr/pppppppp/8/8/2P5/8/PP1PPPPP/RNBQKBNR b KQkq - 0 1",
            &["c7c5"],
            Some(game_b),
            Some(today),
        ),
    )
    .expect("p_c");

    // Insert an invalid puzzle on game_a to confirm suspend/restore do not overwrite it.
    let p_inv = insert_puzzle(
        &conn,
        &make_puzzle_input(STARTPOS_FEN, &["e2e4"], Some(game_a), Some(today)),
    )
    .expect("p_inv");
    conn.execute(
        "UPDATE puzzles SET status = 'invalid' WHERE id = ?1;",
        params![p_inv.id],
    )
    .expect("mark invalid");

    // p_a: "Show solution" first (fail), then clean solve -> first try is FAIL.
    let r_a1 = record_attempt(
        &mut conn,
        AttemptInput {
            puzzle_id: p_a.id,
            solved: true,
            used_hint: false,
            showed_solution: true,
            duration_ms: Some(1200),
        },
        today,
        Some("2026-12-26T10:00:00.000Z"),
    )
    .expect("a1");
    assert_eq!(r_a1.outcome, AttemptOutcome::Fail);
    assert!(r_a1.repeat_this_session);
    let _ = record_attempt(
        &mut conn,
        AttemptInput {
            puzzle_id: p_a.id,
            solved: true,
            used_hint: false,
            showed_solution: false,
            duration_ms: Some(900),
        },
        today,
        Some("2026-12-26T10:01:00.000Z"),
    )
    .expect("a2");

    // p_b: hint solve first -> NOT a clean first-try solve.
    let r_b1 = record_attempt(
        &mut conn,
        AttemptInput {
            puzzle_id: p_b.id,
            solved: true,
            used_hint: true,
            showed_solution: false,
            duration_ms: Some(2000),
        },
        today,
        Some("2026-12-26T10:02:00.000Z"),
    )
    .expect("b1");
    assert_eq!(r_b1.outcome, AttemptOutcome::HintSuccess);

    // p_c: clean solve first, then fail later -> first try IS clean!
    let r_c1 = record_attempt(
        &mut conn,
        AttemptInput {
            puzzle_id: p_c.id,
            solved: true,
            used_hint: false,
            showed_solution: false,
            duration_ms: Some(800),
        },
        today,
        Some("2026-12-26T10:03:00.000Z"),
    )
    .expect("c1");
    assert_eq!(r_c1.outcome, AttemptOutcome::CleanSuccess);
    let _ = record_attempt(
        &mut conn,
        AttemptInput {
            puzzle_id: p_c.id,
            solved: false,
            used_hint: false,
            showed_solution: false,
            duration_ms: Some(1500),
        },
        today,
        Some("2026-12-26T10:04:00.000Z"),
    )
    .expect("c2");

    // activity_log has 5 entries for all 5 attempts.
    let activity_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM activity_log WHERE kind = ?1;",
            params![ACTIVITY_KIND_PUZZLE_ATTEMPT],
            |r| r.get(0),
        )
        .expect("count activity_log");
    assert_eq!(activity_count, 5);

    // First-try clean rate = 1 / 3 = 33.333...%
    let stats_all = puzzle_stats(&conn).expect("stats all");
    assert_eq!(stats_all.active_puzzles, 3);
    assert_eq!(stats_all.first_tries, 3);
    assert_eq!(stats_all.first_try_clean_solves, 1);
    assert!((stats_all.success_rate_pct.expect("pct") - (100.0 / 3.0)).abs() < 1e-6);

    // Recycle game_a: suspends p_a & p_b, leaves p_inv as invalid!
    let suspended = suspend_for_recycled_game(&conn, game_a).expect("suspend game_a");
    assert_eq!(suspended, 2);
    assert_eq!(
        get_puzzle(&conn, p_a.id).expect("p_a").status,
        PuzzleStatus::Suspended
    );
    assert_eq!(
        get_puzzle(&conn, p_inv.id).expect("p_inv").status,
        PuzzleStatus::Invalid
    );
    assert_eq!(
        list_puzzles(&conn, Some(PuzzleStatus::Suspended))
            .expect("list suspended")
            .len(),
        2
    );

    // Suspended puzzles cannot receive attempts and are excluded from queue & stats.
    assert_eq!(
        record_attempt(
            &mut conn,
            AttemptInput {
                puzzle_id: p_a.id,
                solved: true,
                used_hint: false,
                showed_solution: false,
                duration_ms: None,
            },
            today,
            None,
        )
        .expect_err("suspended attempt rejected")
        .code,
        ErrorCode::InvalidInput
    );
    let queue_while_suspended = get_daily_queue(&conn, today, 10).expect("queue");
    assert!(!queue_while_suspended.iter().any(|q| q.puzzle.id == p_a.id));

    let stats_suspended = puzzle_stats(&conn).expect("stats suspended");
    assert_eq!(stats_suspended.active_puzzles, 1);
    assert_eq!(stats_suspended.suspended_puzzles, 2);
    assert_eq!(stats_suspended.first_tries, 1);
    assert_eq!(stats_suspended.first_try_clean_solves, 1);
    assert_eq!(stats_suspended.success_rate_pct, Some(100.0));

    // Restore game_a: restores p_a & p_b, leaves p_inv invalid.
    let restored = restore_for_game(&conn, game_a).expect("restore game_a");
    assert_eq!(restored, 2);
    assert_eq!(
        get_puzzle(&conn, p_a.id).expect("p_a restored").status,
        PuzzleStatus::Active
    );
    assert_eq!(
        get_puzzle(&conn, p_inv.id)
            .expect("p_inv still invalid")
            .status,
        PuzzleStatus::Invalid
    );

    // Permanent delete removes puzzles & cascades puzzle_attempts.
    let deleted = delete_for_game(&conn, game_a).expect("delete game_a puzzles");
    assert_eq!(deleted, 3); // p_a, p_b, p_inv
    let orphan_attempts: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM puzzle_attempts WHERE puzzle_id IN (?1, ?2);",
            params![p_a.id, p_b.id],
            |r| r.get(0),
        )
        .expect("check cascaded attempts");
    assert_eq!(orphan_attempts, 0);
}
