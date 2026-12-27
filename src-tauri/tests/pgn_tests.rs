// SPDX-License-Identifier: GPL-3.0-or-later

//! Comprehensive integration tests for Phase 1.4 streaming PGN parser, validator,
//! encoding fallback, deep-nesting safety, manual move parsers, hashing, export
//! round-tripping, and transaction-per-game SQLite import.

use std::collections::BTreeSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use chesslab_lib::db::Database;
use chesslab_lib::error::ErrorCode;
use chesslab_lib::pgn::{
    ContentConflictPolicy, DetectedEncoding, ExportMode, ImportItemOutcome, ImportLimits,
    ImportOptions, ParsedMove, PossibleDuplicatePolicy, SoftDeletedPolicy, compute_identity_hash,
    compute_moves_hash, compute_time_spent_ms, export_game_pgn, import_pgn_bytes_into_db,
    import_pgn_file_into_db, import_pgn_reader_into_db, parse_clock_ms, parse_foreign_eval,
    parse_pgn_bytes, parse_pgn_date, parse_pgn_file, parse_pgn_str, parse_san_move_list,
    parse_time_control, parse_uci_move_list, parse_utc_time,
};
use rusqlite::{Connection, params};
use uuid::Uuid;

struct TempDataDir(PathBuf);

impl TempDataDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("chesslab-pgntest-{label}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/pgn")
        .join(name)
}

fn open_test_conn(tmp: &TempDataDir) -> Connection {
    let _db = Database::open(tmp.path()).expect("init database schema");
    drop(_db);
    let conn = Connection::open(tmp.path().join("chesslab.db")).expect("open sqlite connection");
    conn.pragma_update(None, "foreign_keys", "ON")
        .expect("enable foreign_keys");
    conn
}

fn max_variation_depth(moves: &[ParsedMove]) -> usize {
    let mut stack: Vec<(&[ParsedMove], usize)> = vec![(moves, 0)];
    let mut max_depth = 0usize;
    while let Some((line, depth)) = stack.pop() {
        max_depth = max_depth.max(depth);
        for mv in line {
            for var in &mv.variations {
                stack.push((var.as_slice(), depth + 1));
            }
        }
    }
    max_depth
}

#[test]
fn chesscom_sample_parses_clocks_evals_ravs_daily_fen_and_skips_crazyhouse() {
    let path = fixture_path("chesscom_sample.pgn");
    let res = parse_pgn_file(&path, &ImportLimits::default()).expect("parse chesscom_sample.pgn");

    assert_eq!(res.encoding_used, DetectedEncoding::Utf8);
    assert_eq!(res.found, 7);
    assert_eq!(res.games.len(), 6);
    assert_eq!(res.unsupported_variants.len(), 1);
    assert_eq!(res.failed.len(), 0);
    assert_eq!(res.unsupported_variants[0].variant, "Crazyhouse");
    assert_eq!(res.unsupported_variants[0].game_number, 6);

    // G1: Fried Liver rapid 600+0 with [%clk], [%eval], NAGs, nested RAVs.
    let g1 = &res.games[0];
    assert_eq!(g1.game_number, 1);
    assert_eq!(g1.platform.as_deref(), Some("chess.com"));
    assert_eq!(g1.white.as_deref(), Some("ChessLabOwner"));
    assert_eq!(g1.black.as_deref(), Some("TacticalHawk92"));
    assert_eq!(g1.white_elo, Some(1482));
    assert_eq!(g1.black_elo, Some(1455));
    assert_eq!(g1.played_date.as_deref(), Some("2026-11-14"));
    assert_eq!(g1.utc_time.as_deref(), Some("18:22:10"));
    assert_eq!(g1.result, "1-0");
    assert_eq!(g1.eco.as_deref(), Some("C57"));
    assert_eq!(
        g1.site_link.as_deref(),
        Some("https://www.chess.com/game/live/9001001001")
    );
    let tc1 = g1.time_control.as_ref().expect("g1 time control");
    assert_eq!(tc1.base_seconds, Some(600));
    assert_eq!(tc1.increment_seconds, Some(0));
    assert!(!tc1.is_daily);
    assert_eq!(g1.ply_count, 27);
    assert_eq!(g1.moves[0].san, "e4");
    assert_eq!(g1.moves[0].uci, "e2e4");
    assert_eq!(g1.moves[0].clock_after_ms, Some(598_200));
    assert_eq!(g1.moves[0].time_spent_ms, Some(1_800));
    assert_eq!(g1.moves[0].foreign_eval.as_deref(), Some("0.28"));
    // 2. Nf3 clock 0:09:55.1 -> spent = 598200 - 595100 + 0 = 3100
    assert_eq!(g1.moves[2].time_spent_ms, Some(3_100));
    // 3. Bc4 carries a 2-level nested variation.
    assert_eq!(g1.moves[4].variations.len(), 1);
    assert_eq!(max_variation_depth(&g1.moves), 2);
    // 4. Ng5 $6
    assert_eq!(g1.moves[6].nags, vec![6]);
    // 5... Nxd5 $4
    assert_eq!(g1.moves[9].nags, vec![4]);
    assert_eq!(g1.moves[9].foreign_eval.as_deref(), Some("4.25"));
    assert_eq!(g1.moves.last().expect("last move").san, "Bb5#");

    // G2: Blitz 180+2 increments.
    let g2 = &res.games[1];
    let tc2 = g2.time_control.as_ref().expect("g2 time control");
    assert_eq!(tc2.base_seconds, Some(180));
    assert_eq!(tc2.increment_seconds, Some(2));
    assert!(!tc2.is_daily);
    // 1. e4 {[%clk 0:02:59.5]} -> 180000 - 179500 + 2000 = 2500
    assert_eq!(g2.moves[0].time_spent_ms, Some(2_500));
    // 2. exd5 {[%clk 0:02:58.1]} -> 179500 - 178100 + 2000 = 3400
    assert_eq!(g2.moves[2].time_spent_ms, Some(3_400));

    // G3: Daily 1/86400 — MUST parse clock_after_ms while excluding time_spent_ms (F7).
    let g3 = &res.games[2];
    let tc3 = g3.time_control.as_ref().expect("g3 time control");
    assert!(tc3.is_daily);
    assert_eq!(tc3.base_seconds, None);
    assert_eq!(tc3.increment_seconds, None);
    assert!(g3.moves.iter().all(|m| m.clock_after_ms.is_some()));
    assert!(g3.moves.iter().all(|m| m.time_spent_ms.is_none()));

    // G4: 12-level nested legal RAV stress game.
    let g4 = &res.games[3];
    assert_eq!(max_variation_depth(&g4.moves), 12);

    // G5: SetUp/FEN back-rank mate.
    let g5 = &res.games[4];
    assert_eq!(g5.start_fen, "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1");
    assert_eq!(g5.moves.len(), 1);
    assert_eq!(g5.moves[0].san, "Ra8#");
    assert_eq!(g5.moves[0].uci, "a1a8");

    // G7: French Defense 0-1 (game_number 7).
    let g7 = &res.games[5];
    assert_eq!(g7.game_number, 7);
    assert_eq!(g7.result, "0-1");
    assert_eq!(g7.eco.as_deref(), Some("C02"));
}

#[test]
fn lichess_sample_parses_ep_underpromo_opposite_castling_and_unfinished() {
    let path = fixture_path("lichess_sample.pgn");
    let res = parse_pgn_file(&path, &ImportLimits::default()).expect("parse lichess_sample.pgn");

    assert_eq!(res.found, 5);
    assert_eq!(res.games.len(), 5);
    assert_eq!(res.unsupported_variants.len(), 0);
    assert_eq!(res.failed.len(), 0);

    let g1 = &res.games[0];
    assert_eq!(g1.platform.as_deref(), Some("lichess"));
    assert_eq!(
        g1.site_link.as_deref(),
        Some("https://lichess.org/ChLsAb01")
    );
    assert_eq!(g1.played_date.as_deref(), Some("2026-12-05"));
    assert_eq!(g1.utc_time.as_deref(), Some("11:18:42"));
    assert_eq!(g1.moves[0].foreign_eval.as_deref(), Some("0.20"));
    assert_eq!(g1.moves[0].clock_after_ms, Some(600_000));
    assert_eq!(g1.moves[0].time_spent_ms, Some(0));
    assert!(
        g1.tags
            .iter()
            .any(|(k, v)| k == "WhiteRatingDiff" && v == "+7")
    );

    // G2: en passant exf6.
    let g2 = &res.games[1];
    assert!(g2.moves.iter().any(|m| m.san == "exf6" && m.uci == "e5f6"));

    // G3: under-promotion knight fork with =Q and =R sibling RAVs.
    let g3 = &res.games[2];
    assert_eq!(g3.start_fen, "8/3k1P2/4q3/8/8/8/6PP/6K1 w - - 0 1");
    assert_eq!(g3.moves[0].san, "f8=N+");
    assert_eq!(g3.moves[0].uci, "f7f8n");
    assert_eq!(g3.moves[0].variations.len(), 2);
    assert_eq!(g3.moves[0].variations[0][0].san, "f8=Q");
    assert_eq!(g3.moves[0].variations[1][0].san, "f8=R");

    // G4: opposite-side castling draw.
    let g4 = &res.games[3];
    assert_eq!(g4.result, "1/2-1/2");
    assert!(g4.moves.iter().any(|m| m.san == "O-O" && m.uci == "e8g8"));
    assert!(g4.moves.iter().any(|m| m.san == "O-O-O" && m.uci == "e1c1"));

    // G5: unfinished `*`.
    let g5 = &res.games[4];
    assert_eq!(g5.result, "*");
    assert_eq!(g5.ply_count, 3);
}

#[test]
fn utf8_bom_strips_bom_and_preserves_unicode_text() {
    let raw = fs::read(fixture_path("utf8_bom.pgn")).expect("read utf8_bom.pgn");
    assert!(raw.starts_with(b"\xef\xbb\xbf"));

    let res = parse_pgn_bytes(&raw, &ImportLimits::default()).expect("parse utf8_bom.pgn");
    assert_eq!(res.encoding_used, DetectedEncoding::Utf8Bom);
    assert_eq!(res.found, 3);
    assert_eq!(res.games.len(), 3);
    assert_eq!(res.failed.len(), 0);

    assert!(!res.games[0].original_pgn.starts_with('\u{feff}'));
    assert_eq!(res.games[0].white.as_deref(), Some("Carlsen, Magnus"));
    assert_eq!(
        res.games[0].site_link.as_deref(),
        Some("Stavanger / München")
    );
    assert!(
        res.games[0].moves[0]
            .comment
            .as_deref()
            .unwrap_or("")
            .contains("André")
    );
    assert_eq!(res.games[1].site_link.as_deref(), Some("Łódź, Polska"));
    assert!(
        res.games[1]
            .moves
            .iter()
            .any(|m| m.comment.as_deref().unwrap_or("").contains("Zürich")
                && m.comment.as_deref().unwrap_or("").contains("Reykjavík"))
    );
    assert_eq!(res.games[2].black.as_deref(), Some("Müller, Jürgen"));
}

#[test]
fn windows_1252_falls_back_cleanly_without_data_loss() {
    let raw = fs::read(fixture_path("windows_1252.pgn")).expect("read windows_1252.pgn");
    assert!(
        std::str::from_utf8(&raw).is_err(),
        "fixture must be invalid UTF-8"
    );

    let res = parse_pgn_bytes(&raw, &ImportLimits::default()).expect("parse windows_1252.pgn");
    assert_eq!(res.encoding_used, DetectedEncoding::Windows1252);
    assert_eq!(res.found, 2);
    assert_eq!(res.games.len(), 2);
    assert_eq!(res.failed.len(), 0);

    let g1 = &res.games[0];
    assert_eq!(g1.white.as_deref(), Some("Moreau, André"));
    assert_eq!(g1.black.as_deref(), Some("Schäfer, Jürgen"));
    assert_eq!(g1.site_link.as_deref(), Some("Düsseldorf / München"));
    assert!(
        g1.moves.iter().any(|m| m.comment.as_deref().unwrap_or("")
            == "“Sehr ruhige Eröffnung” — André sagt: 10€ wert!")
    );

    let g2 = &res.games[1];
    assert_eq!(g2.white.as_deref(), Some("Muñoz, François"));
    assert_eq!(g2.black.as_deref(), Some("Großmann, Katrin"));
    assert_eq!(g2.site_link.as_deref(), Some("São Paulo"));
    assert!(
        g2.moves
            .iter()
            .any(|m| m.comment.as_deref().unwrap_or("").contains("Äußerst"))
    );
}

#[test]
fn mixed_with_broken_isolates_all_failures_and_recovers_later_games() {
    let res = parse_pgn_file(
        &fixture_path("mixed_with_broken.pgn"),
        &ImportLimits::default(),
    )
    .expect("parse mixed_with_broken.pgn");

    assert_eq!(res.found, 11);
    assert_eq!(res.games.len(), 7);
    assert_eq!(res.failed.len(), 4);
    assert_eq!(res.unsupported_variants.len(), 0);

    let valid_nums: Vec<usize> = res.games.iter().map(|g| g.game_number).collect();
    assert_eq!(valid_nums, vec![1, 3, 5, 7, 9, 10, 11]);

    // G2: illegal move 3... Qxe4
    let f2 = &res.failed[0];
    assert_eq!(f2.game_number, 2);
    assert_eq!(f2.code, ErrorCode::PgnIllegalMove);
    assert_eq!(f2.move_number, Some(3));
    assert_eq!(f2.offending_token.as_deref(), Some("Qxe4"));
    assert!(f2.original_pgn.contains("Broken 2 - Illegal Move"));

    // G4: invalid FEN (White pawn on e8)
    let f4 = &res.failed[1];
    assert_eq!(f4.game_number, 4);
    assert_eq!(f4.code, ErrorCode::InvalidFen);
    assert!(
        f4.offending_token
            .as_deref()
            .unwrap_or("")
            .starts_with("4P3/")
    );

    // G6: unclosed brace comment — must NOT swallow G7..G11!
    let f6 = &res.failed[2];
    assert_eq!(f6.game_number, 6);
    assert_eq!(f6.code, ErrorCode::PgnMalformed);
    assert!(f6.reason.to_lowercase().contains("unclosed"));
    assert!(f6.original_pgn.contains("Broken 6 - Unclosed Comment"));

    // G8: missing move token `3. 3... Bc5`
    let f8 = &res.failed[3];
    assert_eq!(f8.game_number, 8);
    assert_eq!(f8.code, ErrorCode::PgnMalformed);
    assert_eq!(f8.move_number, Some(3));
    assert_eq!(f8.offending_token.as_deref(), Some("3..."));

    // G10: 25-level nested variation stress game.
    let g10 = res.games.iter().find(|g| g.game_number == 10).expect("g10");
    assert_eq!(max_variation_depth(&g10.moves), 25);

    // G11: Scholar's Mate recovery game.
    let g11 = res.games.iter().find(|g| g.game_number == 11).expect("g11");
    assert_eq!(g11.moves.last().expect("last move").san, "Qxf7#");
}

#[test]
fn duplicates_and_variants_matrix_matches_spec_and_readme_moves_hash() {
    let res = parse_pgn_file(
        &fixture_path("duplicates_and_variants.pgn"),
        &ImportLimits::default(),
    )
    .expect("parse duplicates_and_variants.pgn");

    assert_eq!(res.found, 6);
    assert_eq!(res.games.len(), 4);
    assert_eq!(res.unsupported_variants.len(), 2);
    assert_eq!(res.failed.len(), 0);

    let g1 = &res.games[0];
    let g2 = &res.games[1];
    let g3 = &res.games[2];
    let g4 = &res.games[3];

    // Matches tests/fixtures/pgn/README.md moves_hash for Legal's Trap!
    assert_eq!(
        g1.hashes.moves_hash,
        "2a7fd43bc382a0ee2478c975a544df5a892660b861df77c4a8d149bd4a54a15e"
    );
    assert_eq!(g1.hashes.moves_hash, g2.hashes.moves_hash);
    assert_eq!(g1.hashes.moves_hash, g3.hashes.moves_hash);
    assert_eq!(g1.hashes.moves_hash, g4.hashes.moves_hash);

    // Exact duplicate (G1 == G2).
    assert_eq!(g1.hashes.identity_hash, g2.hashes.identity_hash);
    assert_eq!(g1.hashes.content_hash, g2.hashes.content_hash);

    // Same identity, different content (G1 vs G3).
    assert_eq!(g1.hashes.identity_hash, g3.hashes.identity_hash);
    assert_ne!(g1.hashes.content_hash, g3.hashes.content_hash);

    // Same moves_hash only, different identity (G1 vs G4).
    assert_ne!(g1.hashes.identity_hash, g4.hashes.identity_hash);

    // Unsupported variants skipped.
    let variants: Vec<&str> = res
        .unsupported_variants
        .iter()
        .map(|v| v.variant.as_str())
        .collect();
    assert_eq!(variants, vec!["Crazyhouse", "Chess960"]);

    // Verify ADR-013 identity_hash treats None vs Some("") as distinct.
    let h_null = compute_identity_hash(&g1.hashes.moves_hash, None, None, None, None, "1-0", None);
    let h_empty = compute_identity_hash(
        &g1.hashes.moves_hash,
        Some(""),
        None,
        None,
        None,
        "1-0",
        None,
    );
    assert_ne!(h_null, h_empty);
}

#[test]
fn deep_nesting_dos_150_levels_parses_safely_and_enforces_lower_limit() {
    let path = fixture_path("deep_nesting_dos.pgn");

    // Default limit (256): parses all 150 levels without stack overflow + G2 recovers.
    let ok_res = parse_pgn_file(&path, &ImportLimits::default()).expect("parse with depth 256");
    assert_eq!(ok_res.found, 2);
    assert_eq!(ok_res.games.len(), 2);
    assert_eq!(ok_res.failed.len(), 0);
    assert_eq!(max_variation_depth(&ok_res.games[0].moves), 150);
    assert_eq!(ok_res.games[1].moves.last().expect("mate").san, "Qxf7#");

    // Lower configured limit (64): G1 fails cleanly without overflow, G2 still succeeds!
    let capped_limits = ImportLimits {
        max_variation_depth: 64,
        ..ImportLimits::default()
    };
    let capped_res = parse_pgn_file(&path, &capped_limits).expect("parse with depth 64");
    assert_eq!(capped_res.found, 2);
    assert_eq!(capped_res.failed.len(), 1);
    assert_eq!(capped_res.failed[0].game_number, 1);
    assert_eq!(capped_res.failed[0].code, ErrorCode::PgnMalformed);
    assert!(capped_res.failed[0].reason.contains("depth"));
    assert_eq!(capped_res.games.len(), 1);
    assert_eq!(capped_res.games[0].game_number, 2);
    assert_eq!(capped_res.games[0].moves.last().expect("mate").san, "Qxf7#");
}

#[test]
fn repertoire_sample_transpositions_join_on_canonical_position_key() {
    let res = parse_pgn_file(
        &fixture_path("repertoire_sample.pgn"),
        &ImportLimits::default(),
    )
    .expect("parse repertoire_sample.pgn");

    assert_eq!(res.found, 2);
    assert_eq!(res.games.len(), 2);
    assert_eq!(res.failed.len(), 0);

    // G1: White 1.e4 transposition into Four Knights Italian.
    let g1 = &res.games[0];
    let target_w = "r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/2N2N2/PPPP1PPP/R1BQK2R b KQkq -";
    assert!(g1.moves.iter().any(|m| m.position_key == target_w));
    // Also check variation 2... Nf6 3. Nc3 Nc6 4. Bc4 ends at target_w!
    let v1 = &g1.moves[3].variations[0];
    assert_eq!(v1[0].san, "Nf6");
    assert_eq!(v1[0].nags, Vec::<u8>::new());
    assert_eq!(v1[1].san, "Nc3");
    assert_eq!(v1[1].nags, vec![1]);
    // After 4. Bc4 (index 3 in v1), fen_before of next move or position after applying Bc4 equals target_w.
    let mut pos: shakmaty::Chess = shakmaty::fen::Fen::from_ascii(v1[3].fen_before.as_bytes())
        .expect("fen")
        .into_position(shakmaty::CastlingMode::Standard)
        .expect("pos");
    let mv: shakmaty::Move = v1[3]
        .uci
        .parse::<shakmaty::uci::UciMove>()
        .expect("uci")
        .to_move(&pos)
        .expect("legal");
    shakmaty::Position::play_unchecked(&mut pos, mv);
    let key = shakmaty::fen::Epd::from_position(&pos, shakmaty::EnPassantMode::Legal).to_string();
    assert_eq!(key, target_w);

    // G2: Black vs 1.d4 transposition into QGD main line (EP square cleared).
    let g2 = &res.games[1];
    let target_b = "rnbqkb1r/ppp2ppp/4pn2/3p4/2PP4/2N2N2/PP2PPPP/R1BQKB1R b KQkq -";
    assert!(g2.moves.iter().any(|m| m.position_key == target_b));
}

#[test]
fn batch_1000_all_legal_unique_moves_hashes_and_daily_exclusion() {
    let res = parse_pgn_file(&fixture_path("batch_1000.pgn"), &ImportLimits::default())
        .expect("parse batch_1000.pgn");

    assert_eq!(res.found, 1_000);
    assert_eq!(res.games.len(), 1_000);
    assert_eq!(res.unsupported_variants.len(), 0);
    assert_eq!(res.failed.len(), 0);

    let total_plies: usize = res.games.iter().map(|g| g.ply_count).sum();
    let unique_hashes: BTreeSet<&str> = res
        .games
        .iter()
        .map(|g| g.hashes.moves_hash.as_str())
        .collect();
    let checkmates = res
        .games
        .iter()
        .filter(|g| g.moves.last().is_some_and(|m| m.san.ends_with('#')))
        .count();

    assert_eq!(total_plies, 30_538);
    assert_eq!(unique_hashes.len(), 1_000);
    assert_eq!(checkmates, 5);

    for g in &res.games {
        if g.time_control.as_ref().is_some_and(|tc| tc.is_daily) {
            assert!(g.moves.iter().all(|m| m.time_spent_ms.is_none()));
        }
    }
}

#[test]
fn tag_and_clock_edge_cases_handled_safely() {
    assert_eq!(parse_pgn_date("????.??.??"), None);
    assert_eq!(parse_pgn_date("2026.??.??"), None);
    assert_eq!(parse_pgn_date("2026.02.29"), None);
    assert_eq!(parse_pgn_date("2024.02.29").as_deref(), Some("2024-02-29"));
    assert_eq!(parse_pgn_date("2026.12.26").as_deref(), Some("2026-12-26"));
    assert_eq!(parse_utc_time("23:59:59").as_deref(), Some("23:59:59"));
    assert_eq!(parse_utc_time("24:00:00"), None);
    assert_eq!(parse_utc_time("??:??:??"), None);

    assert_eq!(parse_clock_ms("[%clk 0:09:58.2]"), Some(598_200));
    assert_eq!(
        parse_clock_ms("[%eval 0.25] [%clk 1:02:03.45]"),
        Some(3_723_450)
    );
    assert_eq!(parse_clock_ms("[%clk -0:01:00]"), None);
    assert_eq!(parse_clock_ms("[%clk 0:60:00]"), None);
    assert_eq!(
        parse_foreign_eval("[%clk 0:05:00] [%eval #4]").as_deref(),
        Some("#4")
    );
    assert_eq!(
        parse_foreign_eval("[%eval -1.80] note").as_deref(),
        Some("-1.80")
    );

    let blitz = parse_time_control("180+2");
    assert_eq!(
        compute_time_spent_ms(None, 179_500, Some(&blitz)),
        Some(2_500)
    );
    // Negative time spent (clock jumped up beyond increment) -> None.
    assert_eq!(
        compute_time_spent_ms(Some(100_000), 105_000, Some(&blitz)),
        None
    );
    // Daily excluded even when clocks are present.
    let daily = parse_time_control("1/86400");
    assert!(daily.is_daily);
    assert_eq!(
        compute_time_spent_ms(Some(86_000_000), 85_000_000, Some(&daily)),
        None
    );

    // Partial/unknown date PGN parses cleanly with played_date = None.
    let pgn = "[Event \"Old\"]\n[Date \"????.??.??\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 *\n";
    let res = parse_pgn_str(pgn, &ImportLimits::default()).expect("parse unknown date");
    assert_eq!(res.games[0].played_date, None);
    assert!(
        res.games[0]
            .tags
            .iter()
            .any(|(k, v)| k == "Date" && v == "????.??.??")
    );
}

#[test]
fn manual_san_and_uci_parsers_validate_strictly_and_match_moves_hash() {
    let san = parse_san_move_list("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 *", None).expect("parse SAN");
    let uci = parse_uci_move_list("e2e4 e7e5 g1f3 b8c6 f1b5 a7a6", None).expect("parse UCI");
    assert_eq!(san.uci_line, uci.uci_line);
    assert_eq!(san.san_line, uci.san_line);
    assert_eq!(san.final_fen, uci.final_fen);
    assert_eq!(san.moves_hash, uci.moves_hash);
    assert_eq!(
        san.moves_hash,
        compute_moves_hash(&san.start_fen, &san.uci_line)
    );

    // Custom start FEN (back-rank mate).
    let fen = "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1";
    let mate_san = parse_san_move_list("1. Ra8#", Some(fen)).expect("mate SAN");
    let mate_uci = parse_uci_move_list("a1a8", Some(fen)).expect("mate UCI");
    assert_eq!(mate_san.moves_hash, mate_uci.moves_hash);

    // Illegal move is rejected, never auto-repaired.
    let bad_san = parse_san_move_list("1. e4 e5 2. Qxe4", None).unwrap_err();
    assert_eq!(bad_san.code, ErrorCode::PgnIllegalMove);
    let bad_uci = parse_uci_move_list("e2e4 e7e5 e1e8", None).unwrap_err();
    assert_eq!(bad_uci.code, ErrorCode::PgnIllegalMove);
    let bad_fen =
        parse_san_move_list("1. Kf2", Some("4P3/4k3/8/8/8/8/8/4K3 w - - 0 1")).unwrap_err();
    assert_eq!(bad_fen.code, ErrorCode::InvalidFen);
}

#[test]
fn size_and_file_limits_reject_oversized_games_without_aborting_later_games() {
    let pgn = concat!(
        "[Event \"Too Big\"]\n[Site \"T\"]\n[Date \"2026.01.01\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n",
        "1. e4 {XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX} *\n\n",
        "[Event \"Small OK\"]\n[Site \"T\"]\n[Date \"2026.01.01\"]\n[White \"C\"]\n[Black \"D\"]\n[Result \"1-0\"]\n\n",
        "1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n"
    );
    let limits = ImportLimits {
        max_game_bytes: 150,
        ..ImportLimits::default()
    };
    let res = parse_pgn_str(pgn, &limits).expect("bounded parse");
    assert_eq!(res.found, 2);
    assert_eq!(res.failed.len(), 1);
    assert_eq!(res.failed[0].game_number, 1);
    assert!(res.failed[0].reason.contains("maximum supported size"));
    assert_eq!(res.games.len(), 1);
    assert_eq!(res.games[0].game_number, 2);

    // max_file_bytes on empty/first read returns error cleanly.
    let tiny_limits = ImportLimits {
        max_file_bytes: 20,
        ..ImportLimits::default()
    };
    assert!(parse_pgn_str(pgn, &tiny_limits).is_err());

    // max_games_per_batch truncates batch cleanly after limit.
    let cap_games = ImportLimits {
        max_games_per_batch: 2,
        ..ImportLimits::default()
    };
    let truncated =
        parse_pgn_file(&fixture_path("chesscom_sample.pgn"), &cap_games).expect("truncated parse");
    assert_eq!(truncated.found, 2);
    assert!(truncated.truncated_by_limit);
}

#[test]
fn db_import_handles_duplicates_merge_versions_soft_delete_restore_identities_and_export() {
    let tmp = TempDataDir::new("db-import");
    let mut conn = open_test_conn(&tmp);

    // Configure identities (case-insensitive matching per platform).
    conn.execute(
        "INSERT INTO identities (platform, username) VALUES ('chess.com', 'chesslabowner');",
        [],
    )
    .expect("insert chess.com identity");
    conn.execute(
        "INSERT INTO identities (platform, username) VALUES ('lichess', 'CHESSLAB_OWNER');",
        [],
    )
    .expect("insert lichess identity");

    // 1. Import chesscom_sample.pgn and verify identity matching, foreign_eval, and daily exclusion.
    let opts = ImportOptions {
        source: "file".to_owned(),
        file_name: Some("chesscom_sample.pgn".to_owned()),
        ..ImportOptions::default()
    };
    let rep_cc = import_pgn_file_into_db(&mut conn, &fixture_path("chesscom_sample.pgn"), &opts)
        .expect("import chesscom_sample.pgn");
    assert_eq!(rep_cc.found, 7);
    assert_eq!(rep_cc.imported, 6);
    assert_eq!(rep_cc.unsupported_variants, 1);
    assert_eq!(rep_cc.failed, 0);

    // Verify owner color: G1 White, G2 Black, G7 Black.
    let g1_color: Option<String> = conn
        .query_row(
            "SELECT user_color FROM games WHERE site_link = 'https://www.chess.com/game/live/9001001001';",
            [],
            |r| r.get(0),
        )
        .expect("g1 user_color");
    assert_eq!(g1_color.as_deref(), Some("white"));

    let g2_color: Option<String> = conn
        .query_row(
            "SELECT user_color FROM games WHERE site_link = 'https://www.chess.com/game/live/9001001002';",
            [],
            |r| r.get(0),
        )
        .expect("g2 user_color");
    assert_eq!(g2_color.as_deref(), Some("black"));

    // Foreign eval stored separately in moves.foreign_eval; zero analysis_runs created!
    let foreign_eval_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM moves WHERE foreign_eval IS NOT NULL;",
            [],
            |r| r.get(0),
        )
        .expect("count foreign eval");
    assert!(foreign_eval_count > 10);
    let analysis_run_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM analysis_runs;", [], |r| r.get(0))
        .expect("count analysis_runs");
    assert_eq!(analysis_run_count, 0);

    // 2. Export -> re-import gives identical moves_hash & byte-for-byte original PGN.
    let first_id: i64 = conn
        .query_row(
            "SELECT id FROM games WHERE site_link = 'https://www.chess.com/game/live/9001001001';",
            [],
            |r| r.get(0),
        )
        .expect("first id");
    let first_moves_hash: String = conn
        .query_row(
            "SELECT moves_hash FROM games WHERE id = ?1;",
            params![first_id],
            |r| r.get(0),
        )
        .expect("moves_hash");
    let exported_orig =
        export_game_pgn(&conn, first_id, ExportMode::Original).expect("export orig");
    let exported_norm =
        export_game_pgn(&conn, first_id, ExportMode::Normalized).expect("export norm");
    let exported_ann = export_game_pgn(&conn, first_id, ExportMode::Annotated).expect("export ann");
    assert!(exported_orig.contains("[Link \"https://www.chess.com/game/live/9001001001\"]"));
    assert_eq!(
        parse_pgn_str(&exported_orig, &ImportLimits::default())
            .expect("reimport orig")
            .games[0]
            .hashes
            .moves_hash,
        first_moves_hash
    );
    assert_eq!(
        parse_pgn_str(&exported_norm, &ImportLimits::default())
            .expect("reimport norm")
            .games[0]
            .hashes
            .moves_hash,
        first_moves_hash
    );
    assert_eq!(
        parse_pgn_str(&exported_ann, &ImportLimits::default())
            .expect("reimport ann")
            .games[0]
            .hashes
            .moves_hash,
        first_moves_hash
    );

    // 3. Soft-delete restore prompt + restore.
    conn.execute(
        "UPDATE games SET deleted_at = '2026-12-20T00:00:00.000Z' WHERE id = ?1;",
        params![first_id],
    )
    .expect("soft delete g1");
    conn.execute(
        "INSERT INTO puzzles (fen, side, solution_json, accepted_json, source_game_id, source_ply, status, created_at) \
         VALUES ('6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1', 'white', '[\"a1a8\"]', '[\"a1a8\"]', ?1, 1, 'suspended', '2026-12-20T00:00:00.000Z');",
        params![first_id],
    )
    .expect("insert suspended puzzle");

    let prompt_rep = import_pgn_bytes_into_db(&mut conn, exported_orig.as_bytes(), &opts)
        .expect("reimport soft deleted prompt");
    assert!(matches!(
        prompt_rep.items[0],
        ImportItemOutcome::SoftDeletedNeedsRestore { existing_game_id, .. } if existing_game_id == first_id
    ));

    let restore_opts = ImportOptions {
        soft_deleted: SoftDeletedPolicy::Restore,
        ..opts.clone()
    };
    let restore_rep = import_pgn_bytes_into_db(&mut conn, exported_orig.as_bytes(), &restore_opts)
        .expect("reimport soft deleted restore");
    assert_eq!(restore_rep.restored, 1);
    let restored_deleted: Option<String> = conn
        .query_row(
            "SELECT deleted_at FROM games WHERE id = ?1;",
            params![first_id],
            |r| r.get(0),
        )
        .expect("check restored");
    assert!(restored_deleted.is_none());
    let puzzle_status: String = conn
        .query_row(
            "SELECT status FROM puzzles WHERE source_game_id = ?1;",
            params![first_id],
            |r| r.get(0),
        )
        .expect("check puzzle reactivated");
    assert_eq!(puzzle_status, "active");

    // 4. Duplicate matrix with duplicates_and_variants.pgn (Prompt vs SeparateVersion vs Merge).
    let dup_bytes = fs::read(fixture_path("duplicates_and_variants.pgn")).expect("read dups");
    let dup_prompt = import_pgn_bytes_into_db(&mut conn, &dup_bytes, &opts).expect("dup prompt");
    assert_eq!(dup_prompt.found, 6);
    assert_eq!(dup_prompt.imported, 1); // G1
    assert_eq!(dup_prompt.exact_duplicates, 1); // G2
    assert_eq!(dup_prompt.possible_variants, 2); // G3 (content conflict) + G4 (moves_hash only)
    assert_eq!(dup_prompt.unsupported_variants, 2); // G5 + G6
    assert!(matches!(
        dup_prompt.items[1],
        ImportItemOutcome::ExactDuplicateSkipped { .. }
    ));
    assert!(matches!(
        dup_prompt.items[2],
        ImportItemOutcome::ContentConflictNeedsDecision { .. }
    ));
    assert!(matches!(
        dup_prompt.items[3],
        ImportItemOutcome::PossibleDuplicateNeedsDecision { .. }
    ));

    // Re-import G3 as SeparateVersion linked by version_group_id (is_primary = 0).
    let sep_opts = ImportOptions {
        content_conflict: ContentConflictPolicy::SeparateVersion,
        possible_duplicate: PossibleDuplicatePolicy::ImportAnyway,
        ..opts.clone()
    };
    let sep_rep = import_pgn_bytes_into_db(&mut conn, &dup_bytes, &sep_opts).expect("dup separate");
    assert_eq!(sep_rep.imported, 2); // G3 separate version + G4 imported anyway
    let version_rows: Vec<(Option<String>, i64)> = conn
        .prepare(
            "SELECT version_group_id, is_primary FROM games \
             WHERE site_link = 'https://www.chess.com/game/live/7770001' ORDER BY is_primary DESC;",
        )
        .expect("prepare version query")
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("query versions")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect versions");
    assert_eq!(version_rows.len(), 2);
    assert!(version_rows[0].0.is_some());
    assert_eq!(version_rows[0].0, version_rows[1].0);
    assert_eq!(version_rows[0].1, 1);
    assert_eq!(version_rows[1].1, 0);

    // 5. MergeClocksComments fills NULL clocks & comments on an unannotated existing game.
    let merge_tmp = TempDataDir::new("merge");
    let mut merge_conn = open_test_conn(&merge_tmp);
    let base_pgn = "[Event \"M\"]\n[Site \"https://chess.com/game/1\"]\n[Date \"2026.12.01\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n[TimeControl \"600+0\"]\n\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n";
    let ann_pgn = "[Event \"M\"]\n[Site \"https://chess.com/game/1\"]\n[Date \"2026.12.01\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n[TimeControl \"600+0\"]\n\n1. e4 {[%clk 0:09:58] Best opening} e5 {[%clk 0:09:57]} 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n";
    let base_rep =
        import_pgn_bytes_into_db(&mut merge_conn, base_pgn.as_bytes(), &opts).expect("import base");
    assert_eq!(base_rep.imported, 1);
    let merge_opts = ImportOptions {
        content_conflict: ContentConflictPolicy::MergeClocksComments,
        ..opts.clone()
    };
    let merge_rep = import_pgn_bytes_into_db(&mut merge_conn, ann_pgn.as_bytes(), &merge_opts)
        .expect("import merge");
    match &merge_rep.items[0] {
        ImportItemOutcome::MergedIntoExisting {
            clocks_added,
            comments_added,
            ..
        } => {
            assert_eq!(*clocks_added, 2);
            assert_eq!(*comments_added, 2);
        }
        other => panic!("expected MergedIntoExisting, got {other:?}"),
    }
    let (clk, spent, comment): (Option<i64>, Option<i64>, Option<String>) = merge_conn
        .query_row(
            "SELECT clock_after_ms, time_spent_ms, comment FROM moves WHERE ply = 1;",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("query merged ply 1");
    assert_eq!(clk, Some(598_000));
    assert_eq!(spent, Some(2_000));
    assert!(comment.as_deref().unwrap_or("").contains("Best opening"));

    // 6. mixed_with_broken.pgn imports 7 valid games into DB, records 4 failures in import_batches.
    let mixed_rep =
        import_pgn_file_into_db(&mut conn, &fixture_path("mixed_with_broken.pgn"), &opts)
            .expect("import mixed_with_broken");
    assert_eq!(mixed_rep.found, 11);
    assert_eq!(mixed_rep.imported, 7);
    assert_eq!(mixed_rep.failed, 4);
    let (db_found, db_imported, db_failed, db_errors): (i64, i64, i64, Option<String>) = conn
        .query_row(
            "SELECT found, imported, failed, errors_json FROM import_batches WHERE id = ?1;",
            params![mixed_rep.batch_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("query batch row");
    assert_eq!((db_found, db_imported, db_failed), (11, 7, 4));
    assert!(db_errors.is_some());

    // 7. Streaming reader import of batch_1000.pgn imports 1000/1000 games cleanly.
    let batch_bytes = fs::read(fixture_path("batch_1000.pgn")).expect("read batch_1000.pgn");
    let batch_tmp = TempDataDir::new("batch1000");
    let mut batch_conn = open_test_conn(&batch_tmp);
    let batch_rep = import_pgn_reader_into_db(&mut batch_conn, Cursor::new(batch_bytes), &opts)
        .expect("import batch_1000");
    assert_eq!(batch_rep.found, 1_000);
    assert_eq!(batch_rep.imported, 1_000);
    assert_eq!(batch_rep.failed, 0);
    let db_plies: i64 = batch_conn
        .query_row("SELECT COUNT(*) FROM moves;", [], |r| r.get(0))
        .expect("count moves");
    assert_eq!(db_plies, 30_538);

    // 8. Annotated export with a synthetic move_analysis run includes ChessLab comment and re-imports cleanly.
    let run_id: i64 = {
        merge_conn
            .execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
                 VALUES (1, 'quick', '{}', 'Stockfish 19', 1, 'complete', '2026-12-26T00:00:00.000Z');",
                [],
            )
            .expect("insert analysis run");
        let rid = merge_conn.last_insert_rowid();
        merge_conn
            .execute(
                "UPDATE games SET current_run_id = ?1 WHERE id = 1;",
                params![rid],
            )
            .expect("set current_run_id");
        merge_conn
            .execute(
                "INSERT INTO move_analysis (run_id, ply, best_uci, after_cp_white, classification) \
                 VALUES (?1, 1, 'e2e4', 30, 'Best');",
                params![rid],
            )
            .expect("insert move_analysis");
        rid
    };
    let _ = run_id;
    let ann_with_run =
        export_game_pgn(&merge_conn, 1, ExportMode::Annotated).expect("export annotated run");
    assert!(ann_with_run.contains("ChessLab: Best (+0.30)"));
    let orig_hash: String = merge_conn
        .query_row("SELECT moves_hash FROM games WHERE id = 1;", [], |r| {
            r.get(0)
        })
        .expect("orig hash");
    assert_eq!(
        parse_pgn_str(&ann_with_run, &ImportLimits::default())
            .expect("reimport annotated run")
            .games[0]
            .hashes
            .moves_hash,
        orig_hash
    );
}
