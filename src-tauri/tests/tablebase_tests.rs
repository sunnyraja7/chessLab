// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration and unit tests for Phase 6.1 (F6) local Syzygy tablebases.
//!
//! NOTE: Real-file Syzygy probing against genuine compressed `.rtbw`/`.rtbz` binaries is
//! **UNVERIFIED — no local Syzygy files** exist in this environment. Scan classification
//! tests write minimal 16-byte header-only stubs (magic bytes + zero padding) strictly to
//! exercise directory scanning, piece-count classification, WDL-only detection, and
//! `tb_set_id` hashing; those stubs contain zero compressed table payload and cannot
//! produce WDL/DTZ values (confirmed by testing that probing them fails gracefully).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chesslab_lib::engine::{AnalysisProfile, CacheKeyInput, compute_cache_key};
use chesslab_lib::error::ErrorCode;
use chesslab_lib::tablebase::{
    AUTO_DOWNLOAD_ENABLED, DtzAvailability, DtzInfo, EvaluationSource, LABEL_ENGINE_ESTIMATE,
    LABEL_TABLEBASE_EXACT, SYZYGY_3_5_GUIDANCE, SYZYGY_6_GUIDANCE, SYZYGY_7_GUIDANCE,
    SYZYGY_GUIDANCE_SUMMARY, SYZYGY_MANUAL_DOWNLOAD_NOTE, SYZYGY_SIZE_GUIDANCE, TableFileKind,
    TablebaseBestMovesOutcome, TablebaseProbeOutcome, TablebaseWdl, classify_table_filename,
    explain_fifty_move_rule, load_tablebase_from_dir, probe_best_moves, probe_position,
    resolve_wdl_with_fifty_move_rule, scan_tablebase_dir, validate_tablebase_dir,
};
use shakmaty::fen::Fen;
use shakmaty::{CastlingMode, Chess};
use shakmaty_syzygy::{Dtz, MaybeRounded, Tablebase, Wdl};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "chesslab-tb-test-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Ok(entries) = fs::read_dir(&self.path) {
            use std::os::unix::fs::PermissionsExt;
            for entry in entries.flatten() {
                let p = entry.path();
                if let Ok(meta) = fs::symlink_metadata(&p) {
                    let mut perms = meta.permissions();
                    perms.set_mode(if meta.is_dir() { 0o755 } else { 0o644 });
                    let _ = fs::set_permissions(&p, perms);
                }
            }
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Writes a 16-byte (or `size_bytes`) magic-header-only fixture strictly for directory scanner
/// classification tests. Contains NO compressed Syzygy payload and cannot be probed for WDL/DTZ.
fn write_header_only_scan_fixture(
    dir: &Path,
    file_name: &str,
    kind: TableFileKind,
    size_bytes: usize,
) {
    assert!(
        size_bytes >= 16 && size_bytes % 64 == 16,
        "scan fixture size must satisfy size % 64 == 16"
    );
    let mut bytes = vec![0u8; size_bytes];
    bytes[..4].copy_from_slice(&kind.magic());
    fs::write(dir.join(file_name), bytes).expect("write scan fixture");
}

fn parse_pos(fen: &str) -> Chess {
    fen.parse::<Fen>()
        .expect("valid FEN")
        .into_position(CastlingMode::Standard)
        .expect("legal position")
}

#[test]
fn guidance_constants_and_labels_match_spec_f6() {
    const { assert!(!AUTO_DOWNLOAD_ENABLED) };
    assert!(SYZYGY_3_5_GUIDANCE.contains("3–5 piece"));
    assert!(SYZYGY_3_5_GUIDANCE.contains("1 GB"));
    assert!(SYZYGY_6_GUIDANCE.contains("6 piece"));
    assert!(SYZYGY_6_GUIDANCE.contains("150 GB"));
    assert!(SYZYGY_7_GUIDANCE.contains("7 piece"));
    assert!(SYZYGY_7_GUIDANCE.contains("many terabytes"));
    assert!(SYZYGY_7_GUIDANCE.contains("impractical"));
    assert!(SYZYGY_MANUAL_DOWNLOAD_NOTE.contains("Nothing is downloaded automatically"));
    assert!(SYZYGY_GUIDANCE_SUMMARY.contains("1 GB"));
    assert!(SYZYGY_GUIDANCE_SUMMARY.contains("150 GB"));
    assert!(SYZYGY_GUIDANCE_SUMMARY.contains("many terabytes"));

    assert_eq!(SYZYGY_SIZE_GUIDANCE.len(), 3);
    assert!(SYZYGY_SIZE_GUIDANCE[0].practical_for_home);
    assert!(SYZYGY_SIZE_GUIDANCE[1].practical_for_home);
    assert!(!SYZYGY_SIZE_GUIDANCE[2].practical_for_home);

    assert_eq!(LABEL_TABLEBASE_EXACT, "Tablebase (exact)");
    assert_eq!(LABEL_ENGINE_ESTIMATE, "Engine estimate");
    assert_eq!(
        EvaluationSource::TablebaseExact.label(),
        "Tablebase (exact)"
    );
    assert_eq!(
        EvaluationSource::TablebaseExact.to_string(),
        "Tablebase (exact)"
    );
    assert!(EvaluationSource::TablebaseExact.is_exact());
    assert_eq!(EvaluationSource::EngineEstimate.label(), "Engine estimate");
    assert_eq!(
        EvaluationSource::EngineEstimate.to_string(),
        "Engine estimate"
    );
    assert!(!EvaluationSource::EngineEstimate.is_exact());
}

#[test]
fn scan_rejects_nonexistent_empty_path_control_chars_and_file_instead_of_dir() {
    let dir = TempDir::new("invalid-dirs");
    let missing = dir.path().join("does-not-exist");

    let missing_err = scan_tablebase_dir(&missing).expect_err("missing folder must fail");
    assert_eq!(missing_err.code, ErrorCode::TablebaseInvalid);
    assert!(missing_err.message.contains("does-not-exist"));

    let empty_err = validate_tablebase_dir(Path::new("   ")).expect_err("blank path must fail");
    assert_eq!(empty_err.code, ErrorCode::TablebaseInvalid);

    let newline_err =
        validate_tablebase_dir(Path::new("/tmp/syzygy\nsetoption")).expect_err("newline must fail");
    assert_eq!(newline_err.code, ErrorCode::TablebaseInvalid);

    let nul_err = validate_tablebase_dir(Path::new("/tmp/syzygy\0bad")).expect_err("NUL must fail");
    assert_eq!(nul_err.code, ErrorCode::TablebaseInvalid);

    let regular_file = dir.path().join("not-a-dir.txt");
    fs::write(&regular_file, b"hello").expect("write regular file");
    let file_err = scan_tablebase_dir(&regular_file).expect_err("file instead of dir must fail");
    assert_eq!(file_err.code, ErrorCode::TablebaseInvalid);
    assert!(file_err.message.contains("not-a-dir.txt"));
}

#[test]
fn scan_empty_folder_disables_gracefully_without_error() {
    let dir = TempDir::new("empty");
    let sub = dir.path().join("tables");
    fs::create_dir(&sub).expect("create subdir");
    let non_canonical = sub.join("..").join("tables");

    let status = scan_tablebase_dir(&non_canonical).expect("empty folder scans cleanly");
    assert_eq!(status.path, fs::canonicalize(&sub).expect("canonicalize"));
    assert!(!status.enabled);
    assert!(status.disabled_reason.is_some());
    assert_eq!(status.wdl_file_count, 0);
    assert_eq!(status.dtz_file_count, 0);
    assert_eq!(status.unique_materials, 0);
    assert!(!status.wdl_only);
    assert_eq!(status.dtz_availability, DtzAvailability::None);
    assert_eq!(status.max_pieces, 0);
    assert!(status.piece_sets.is_empty());
    assert!(status.valid_files.is_empty());
    assert!(status.invalid_files.is_empty());
    assert_eq!(status.tb_set_id, None);
    assert!(status.to_app_error().is_none());
}

#[test]
fn scan_flags_corrupt_bogus_and_malformed_table_files_and_names_them() {
    let dir = TempDir::new("corrupt");
    write_header_only_scan_fixture(dir.path(), "KQvK.rtbw", TableFileKind::Wdl, 16);
    fs::write(dir.path().join("KRvK.rtbw"), b"corrupt syzygy bytes").expect("write wrong size");
    fs::write(dir.path().join("KBvK.rtbw"), vec![0u8; 80]).expect("write bad magic");
    fs::write(dir.path().join("bogus_name.rtbw"), vec![0u8; 16]).expect("write bogus name");
    fs::write(dir.path().join("KPvK.RTBW"), vec![0u8; 16]).expect("write uppercase ext");
    fs::create_dir(dir.path().join("KNvK.rtbw")).expect("create dir named like table");
    fs::write(dir.path().join("README.txt"), b"notes").expect("write non-table file");

    let status = scan_tablebase_dir(dir.path()).expect("corrupt files do not crash scan");
    assert!(!status.enabled);
    assert_eq!(status.tb_set_id, None);
    assert_eq!(status.wdl_file_count, 1);
    assert_eq!(status.ignored_entry_count, 1);
    assert_eq!(status.invalid_files.len(), 5);

    let bad_names: Vec<&str> = status
        .invalid_files
        .iter()
        .map(|f| f.file_name.as_str())
        .collect();
    assert_eq!(
        bad_names,
        vec![
            "KBvK.rtbw",
            "KNvK.rtbw",
            "KPvK.RTBW",
            "KRvK.rtbw",
            "bogus_name.rtbw"
        ]
    );

    let reason = status.disabled_reason.as_deref().unwrap_or("");
    assert!(reason.contains("KRvK.rtbw"));
    assert!(reason.contains("KBvK.rtbw"));

    let app_err = status.to_app_error().expect("typed TablebaseInvalid error");
    assert_eq!(app_err.code, ErrorCode::TablebaseInvalid);
    assert!(app_err.message.contains("KBvK.rtbw"));
    assert!(app_err.detail.as_deref().unwrap_or("").contains("magic"));
    assert!(app_err.detail.as_deref().unwrap_or("").contains("size"));

    let load_err = load_tablebase_from_dir(dir.path()).expect_err("loader rejects corrupt folder");
    assert_eq!(load_err.code, ErrorCode::TablebaseInvalid);
    assert!(load_err.message.contains("KBvK.rtbw"));
}

#[test]
fn scan_flags_duplicate_normalized_material_and_dtz_without_wdl() {
    let dup_dir = TempDir::new("duplicate");
    write_header_only_scan_fixture(dup_dir.path(), "KQvKR.rtbw", TableFileKind::Wdl, 16);
    write_header_only_scan_fixture(dup_dir.path(), "KRvKQ.rtbw", TableFileKind::Wdl, 16);

    let dup_status = scan_tablebase_dir(dup_dir.path()).expect("scan duplicate dir");
    assert!(!dup_status.enabled);
    assert_eq!(dup_status.invalid_files.len(), 1);
    assert!(
        dup_status.invalid_files[0]
            .reason
            .contains("duplicate WDL table")
    );

    let dtz_only_dir = TempDir::new("dtz-only");
    write_header_only_scan_fixture(dtz_only_dir.path(), "KQvK.rtbz", TableFileKind::Dtz, 16);
    let dtz_status = scan_tablebase_dir(dtz_only_dir.path()).expect("scan dtz-only dir");
    assert!(!dtz_status.enabled);
    assert!(!dtz_status.wdl_only);
    assert!(dtz_status.has_dtz());
    assert_eq!(dtz_status.tb_set_id, None);
    let err = dtz_status.to_app_error().expect("dtz-without-wdl error");
    assert_eq!(err.code, ErrorCode::TablebaseInvalid);
    assert!(err.message.contains("without WDL"));
}

#[cfg(unix)]
#[test]
fn scan_flags_unreadable_table_file_gracefully() {
    use std::os::unix::fs::PermissionsExt;

    // Root ignores chmod 0o000 read restrictions on Linux.
    let euid = unsafe { libc::geteuid() };
    if euid == 0 {
        return;
    }

    let dir = TempDir::new("unreadable");
    let bad_path = dir.path().join("KBvK.rtbw");
    write_header_only_scan_fixture(dir.path(), "KBvK.rtbw", TableFileKind::Wdl, 16);
    let mut perms = fs::metadata(&bad_path).expect("metadata").permissions();
    perms.set_mode(0o000);
    fs::set_permissions(&bad_path, perms).expect("chmod 000");

    let status = scan_tablebase_dir(dir.path()).expect("unreadable file does not crash scan");
    assert!(!status.enabled);
    assert_eq!(status.invalid_files.len(), 1);
    assert_eq!(status.invalid_files[0].file_name, "KBvK.rtbw");
    assert!(
        status
            .disabled_reason
            .as_deref()
            .unwrap_or("")
            .contains("KBvK.rtbw")
    );
}

#[test]
fn filename_classifier_covers_valid_and_invalid_names() {
    assert!(classify_table_filename("README.md").is_none());
    assert!(classify_table_filename("notes.txt").is_none());

    let parsed = classify_table_filename("KRvKQ.rtbz")
        .expect("recognized ext")
        .expect("valid name");
    assert_eq!(parsed.normalized_material, "KQvKR");
    assert_eq!(parsed.piece_count, 4);
    assert_eq!(parsed.kind, TableFileKind::Dtz);

    for bad in [
        "KvK.rtbw",
        "KQv.rtbw",
        "PPvNN.rtbw",
        "KKvKQ.rtbw",
        "KQRBNPvKQ.rtbw",
        "KQvKRvK.rtbw",
        "kqvK.rtbw",
        "KQvK.RTBZ",
        "no_separator.rtbw",
    ] {
        assert!(
            matches!(classify_table_filename(bad), Some(Err(_))),
            "expected invalid classification for {bad}"
        );
    }
}

#[test]
fn scan_classifies_3_to_7_piece_sets_wdl_only_and_deterministic_tb_set_id() {
    let dir_a = TempDir::new("sets-a");
    let dir_b = TempDir::new("sets-b");

    let wdl_names = [
        "KQvK.rtbw",
        "KRvKP.rtbw",
        "KQPvKR.rtbw",
        "KQRvKRP.rtbw",
        "KQRBvKRN.rtbw",
    ];
    for name in wdl_names {
        write_header_only_scan_fixture(dir_a.path(), name, TableFileKind::Wdl, 16);
    }
    for name in wdl_names.iter().rev() {
        write_header_only_scan_fixture(dir_b.path(), name, TableFileKind::Wdl, 16);
    }

    let status_a = scan_tablebase_dir(dir_a.path()).expect("scan set A");
    let status_b = scan_tablebase_dir(dir_b.path()).expect("scan set B");

    assert!(status_a.enabled);
    assert!(status_a.wdl_only);
    assert_eq!(status_a.dtz_availability, DtzAvailability::Missing);
    assert_eq!(status_a.wdl_file_count, 5);
    assert_eq!(status_a.dtz_file_count, 0);
    assert_eq!(status_a.unique_materials, 5);
    assert_eq!(status_a.max_pieces, 7);
    assert_eq!(status_a.missing_dtz_tables.len(), 5);
    assert_eq!(
        status_a
            .piece_sets
            .iter()
            .map(|s| s.piece_count)
            .collect::<Vec<_>>(),
        vec![3, 4, 5, 6, 7]
    );
    for pieces in 3..=7u8 {
        assert!(status_a.has_piece_count(pieces));
        let set = status_a.piece_set(pieces).expect("piece set present");
        assert_eq!(set.wdl_files, 1);
        assert_eq!(set.dtz_files, 0);
        assert_eq!(set.missing_dtz_count, 1);
    }

    // Path-independent and traversal-order-independent determinism.
    let id_a = status_a.tb_set_id.clone().expect("tb_set_id A");
    let id_b = status_b.tb_set_id.clone().expect("tb_set_id B");
    assert_eq!(id_a.len(), 64);
    assert_eq!(id_a, id_b);

    // Adding one DTZ file flips wdl_only -> false, dtz_availability -> Partial, and changes tb_set_id.
    write_header_only_scan_fixture(dir_a.path(), "KQvK.rtbz", TableFileKind::Dtz, 16);
    let partial = scan_tablebase_dir(dir_a.path()).expect("scan partial DTZ");
    assert!(!partial.wdl_only);
    assert_eq!(partial.dtz_availability, DtzAvailability::Partial);
    assert_eq!(partial.missing_dtz_tables.len(), 4);
    assert!(!partial.missing_dtz_tables.contains(&"KQvK".to_string()));
    let id_partial = partial.tb_set_id.clone().expect("tb_set_id partial");
    assert_ne!(id_a, id_partial);

    // Changing a table file's byte length also changes tb_set_id.
    write_header_only_scan_fixture(dir_b.path(), "KQvK.rtbw", TableFileKind::Wdl, 80);
    let resized = scan_tablebase_dir(dir_b.path()).expect("scan resized");
    assert_ne!(id_a, resized.tb_set_id.expect("tb_set_id resized"));

    // Cache key integration: tb_set_id participates in Part 4.8 SHA-256 key.
    let key_none = compute_cache_key(&CacheKeyInput::from_parts(
        "8/8/8/4k3/8/8/3Q4/4K3 w - -",
        0,
        "hist",
        "Stockfish 19",
        "19",
        "abc",
        AnalysisProfile::default(),
        &[],
        None,
    ));
    let key_tb_a = compute_cache_key(&CacheKeyInput::from_parts(
        "8/8/8/4k3/8/8/3Q4/4K3 w - -",
        0,
        "hist",
        "Stockfish 19",
        "19",
        "abc",
        AnalysisProfile::default(),
        &[],
        Some(&id_a),
    ));
    let key_tb_partial = compute_cache_key(&CacheKeyInput::from_parts(
        "8/8/8/4k3/8/8/3Q4/4K3 w - -",
        0,
        "hist",
        "Stockfish 19",
        "19",
        "abc",
        AnalysisProfile::default(),
        &[],
        Some(&id_partial),
    ));
    assert_ne!(key_none, key_tb_a);
    assert_ne!(key_tb_a, key_tb_partial);

    // Swapped-color DTZ file still pairs with normalized WDL material -> Complete.
    let pair_dir = TempDir::new("swapped-pair");
    write_header_only_scan_fixture(pair_dir.path(), "KQvKR.rtbw", TableFileKind::Wdl, 16);
    write_header_only_scan_fixture(pair_dir.path(), "KRvKQ.rtbz", TableFileKind::Dtz, 16);
    let paired = scan_tablebase_dir(pair_dir.path()).expect("scan swapped pair");
    assert!(!paired.wdl_only);
    assert_eq!(paired.dtz_availability, DtzAvailability::Complete);
    assert!(paired.missing_dtz_tables.is_empty());
    assert_eq!(
        paired
            .piece_set(4)
            .expect("4-piece set")
            .materials_with_both,
        1
    );

    // Confirm probing a header-only stub fails gracefully without fabricating any WDL result.
    let stub_dir = TempDir::new("stub-probe");
    write_header_only_scan_fixture(stub_dir.path(), "KQvK.rtbw", TableFileKind::Wdl, 16);
    let (_, tb) = load_tablebase_from_dir(stub_dir.path()).expect("load header-only fixture");
    let pos = parse_pos("8/8/8/4k3/8/8/3Q4/4K3 w - - 0 1");
    let outcome = probe_position(&tb, &pos);
    assert_eq!(outcome.source(), EvaluationSource::EngineEstimate);
    assert_eq!(outcome.source_label(), "Engine estimate");
    match outcome {
        TablebaseProbeOutcome::Error { error, .. } => {
            assert_eq!(error.code, ErrorCode::TablebaseInvalid);
            assert!(error.message.contains("KQvK.rtbw"));
        }
        other => panic!("expected graceful probe Error on header-only fixture, got {other:?}"),
    }
}

#[test]
fn probe_refuses_castling_rights_and_positions_above_max_pieces() {
    let empty_tb = Tablebase::<Chess>::new();
    let start_pos = Chess::default();

    let start_outcome = probe_position(&empty_tb, &start_pos);
    assert!(matches!(
        start_outcome,
        TablebaseProbeOutcome::SkippedCastlingRights { .. }
    ));
    assert_eq!(start_outcome.source(), EvaluationSource::EngineEstimate);
    assert_eq!(start_outcome.source_label(), "Engine estimate");
    assert_eq!(start_outcome.wdl_i8(), None);

    // Even when piece_count (4) <= loaded max_pieces (5), castling rights MUST be refused.
    let dir = TempDir::new("guards");
    write_header_only_scan_fixture(dir.path(), "KQvK.rtbw", TableFileKind::Wdl, 16);
    write_header_only_scan_fixture(dir.path(), "KQPvKR.rtbw", TableFileKind::Wdl, 16);
    let (_, tb_5) = load_tablebase_from_dir(dir.path()).expect("load 5-piece header-only set");
    assert_eq!(tb_5.max_pieces(), 5);

    let castling_4pc = parse_pos("4k2r/8/8/8/8/8/8/4K2R w Kk - 0 1");
    assert!(matches!(
        probe_position(&tb_5, &castling_4pc),
        TablebaseProbeOutcome::SkippedCastlingRights { .. }
    ));
    assert!(matches!(
        probe_best_moves(&tb_5, &castling_4pc),
        TablebaseBestMovesOutcome::SkippedCastlingRights { .. }
    ));

    // Strictly refuse piece_count > max_pieces (even max_pieces + 1!).
    let pos_6pc = parse_pos("8/8/8/4k3/8/2r1r3/2Q1Q3/4K3 w - - 0 1");
    let over_outcome = probe_position(&tb_5, &pos_6pc);
    assert_eq!(over_outcome.source(), EvaluationSource::EngineEstimate);
    assert_eq!(over_outcome.source_label(), "Engine estimate");
    match over_outcome {
        TablebaseProbeOutcome::OutOfRange {
            piece_count,
            max_pieces,
            ..
        } => {
            assert_eq!(piece_count, 6);
            assert_eq!(max_pieces, 5);
        }
        other => panic!("expected OutOfRange, got {other:?}"),
    }

    assert!(matches!(
        probe_best_moves(&tb_5, &pos_6pc),
        TablebaseBestMovesOutcome::OutOfRange {
            piece_count: 6,
            max_pieces: 5,
            ..
        }
    ));

    // Empty tablebase also reports OutOfRange for non-castling 3-piece position.
    let pos_3pc = parse_pos("8/8/8/4k3/8/8/3Q4/4K3 w - - 0 1");
    assert!(matches!(
        probe_position(&empty_tb, &pos_3pc),
        TablebaseProbeOutcome::OutOfRange {
            piece_count: 3,
            max_pieces: 0,
            ..
        }
    ));
}

#[test]
fn wdl_mapping_and_fifty_move_rule_cursed_win_blessed_loss_are_honest() {
    let all = [
        (Wdl::Loss, TablebaseWdl::Loss, -2i8, "Loss", false),
        (
            Wdl::BlessedLoss,
            TablebaseWdl::BlessedLoss,
            -1i8,
            "Blessed loss (50-move draw)",
            true,
        ),
        (Wdl::Draw, TablebaseWdl::Draw, 0i8, "Draw", false),
        (
            Wdl::CursedWin,
            TablebaseWdl::CursedWin,
            1i8,
            "Cursed win (50-move draw)",
            true,
        ),
        (Wdl::Win, TablebaseWdl::Win, 2i8, "Win", false),
    ];

    for (raw, mapped, code, label, is_50) in all {
        assert_eq!(TablebaseWdl::from_syzygy(raw), mapped);
        assert_eq!(mapped.to_syzygy(), raw);
        assert_eq!(mapped.as_i8(), code);
        assert_eq!(TablebaseWdl::from_i8(code), Some(mapped));
        assert_eq!(mapped.label(), label);
        assert_eq!(mapped.to_string(), label);
        assert_eq!(mapped.is_fifty_move_rule_draw(), is_50);

        let json = serde_json::to_string(&mapped).expect("serialize WDL");
        let back: TablebaseWdl = serde_json::from_str(&json).expect("deserialize WDL");
        assert_eq!(back, mapped);
    }
    assert_eq!(TablebaseWdl::from_i8(3), None);
    assert_eq!(TablebaseWdl::CursedWin.negate(), TablebaseWdl::BlessedLoss);
    assert_eq!(TablebaseWdl::BlessedLoss.negate(), TablebaseWdl::CursedWin);
    assert_eq!(TablebaseWdl::Win.negate(), TablebaseWdl::Loss);
    assert_eq!(TablebaseWdl::Draw.negate(), TablebaseWdl::Draw);

    // Direct CursedWin and BlessedLoss at halfmove_clock = 0.
    let (cw, cw_amb, cw_exp) =
        resolve_wdl_with_fifty_move_rule(Wdl::CursedWin, Some(MaybeRounded::Precise(Dtz(105))), 0);
    assert_eq!(cw, TablebaseWdl::CursedWin);
    assert!(!cw_amb);
    let cw_text = cw_exp.expect("cursed win explanation");
    assert!(cw_text.contains("Cursed win"));
    assert!(cw_text.contains("50-move rule"));
    assert!(cw_text.contains("+105"));
    assert!(cw_text.contains("100 halfmove(s)"));

    let (bl, bl_amb, bl_exp) = resolve_wdl_with_fifty_move_rule(
        Wdl::BlessedLoss,
        Some(MaybeRounded::Precise(Dtz(-105))),
        0,
    );
    assert_eq!(bl, TablebaseWdl::BlessedLoss);
    assert!(!bl_amb);
    let bl_text = bl_exp.expect("blessed loss explanation");
    assert!(bl_text.contains("Blessed loss"));
    assert!(bl_text.contains("50-move rule"));
    assert!(bl_text.contains("-105"));

    // Theoretical win/loss pushed over 100 halfmoves by existing halfmove_clock.
    let (shifted_cw, shifted_cw_amb, shifted_cw_exp) =
        resolve_wdl_with_fifty_move_rule(Wdl::Win, Some(MaybeRounded::Precise(Dtz(41))), 60);
    assert_eq!(shifted_cw, TablebaseWdl::CursedWin);
    assert!(!shifted_cw_amb);
    assert!(
        shifted_cw_exp
            .expect("shifted cursed win note")
            .contains("40 halfmove(s)")
    );

    let (shifted_bl, shifted_bl_amb, shifted_bl_exp) =
        resolve_wdl_with_fifty_move_rule(Wdl::Loss, Some(MaybeRounded::Precise(Dtz(-41))), 60);
    assert_eq!(shifted_bl, TablebaseWdl::BlessedLoss);
    assert!(!shifted_bl_amb);
    assert!(
        shifted_bl_exp
            .expect("shifted blessed loss note")
            .contains("40 halfmove(s)")
    );

    // DTZ rounding ambiguity at exact 100-halfmove boundary.
    let (amb_w, is_amb, amb_exp) =
        resolve_wdl_with_fifty_move_rule(Wdl::Win, Some(MaybeRounded::Rounded(Dtz(40))), 60);
    assert_eq!(amb_w, TablebaseWdl::Win);
    assert!(is_amb);
    assert!(amb_exp.expect("ambiguity note").contains("ambiguous"));

    // Fresh zeroing clock resolves Rounded(Dtz(100)) unambiguously as Win.
    let (fresh_w, fresh_amb, fresh_exp) =
        resolve_wdl_with_fifty_move_rule(Wdl::Win, Some(MaybeRounded::Rounded(Dtz(100))), 0);
    assert_eq!(fresh_w, TablebaseWdl::Win);
    assert!(!fresh_amb);
    assert!(fresh_exp.is_none());

    // WDL-only CursedWin still gives an honest explanation without inventing DTZ.
    let (_, _, wdl_only_exp) = resolve_wdl_with_fifty_move_rule(Wdl::CursedWin, None, 12);
    assert!(
        wdl_only_exp
            .expect("wdl-only cursed win note")
            .contains("DTZ is unavailable")
    );

    // Rounded display formatting check.
    assert_eq!(
        DtzInfo {
            plies: 12,
            rounded: true
        }
        .to_string(),
        "DTZ +12 plies (rounded)"
    );
    assert_eq!(
        DtzInfo {
            plies: -7,
            rounded: false
        }
        .to_string(),
        "DTZ -7 plies"
    );
    assert!(explain_fifty_move_rule(TablebaseWdl::Draw, None, 50, false).is_none());
}
