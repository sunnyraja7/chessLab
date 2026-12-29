// SPDX-License-Identifier: GPL-3.0-or-later

//! Unit, scripted fake-engine, and real Stockfish 19 integration tests (`docs/SPEC.md` Parts 4, 5.1, 17.2).

#![cfg(unix)]
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use chesslab_lib::engine::{
    AnalysisProfile, CacheKeyInput, DEEP_MULTIPV, DEEP_NODES, EngineConfig, EngineEvent,
    EngineHandle, EngineOptions, EngineState, InfoCollector, JobPriority, MAXIMUM_MULTIPV,
    MAXIMUM_NODES, MoverScore, QUICK_MULTIPV, QUICK_NODES, ScoreValue, SearchLimit, SearchOutcome,
    SearchRequest, UciMessage, UciScore, ValidatedPosition, Wdl, WhiteScore, compute_cache_key,
    default_hash_mb, default_threads, parse_uci_line, validate_bestmove, validate_pv_moves,
};
use chesslab_lib::error::ErrorCode;
use serde::Deserialize;
use shakmaty::{Chess, Color, fen::Fen};

const STOCKFISH_LINUX_PATH: &str =
    "/home/antigravity/chesslab/src-tauri/resources/engine/stockfish-linux-x86-64-universal";
const STOCKFISH_LINUX_SHA256: &str =
    "0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19";
const PERSPECTIVE_FIXTURE_PATH: &str =
    "/home/antigravity/chesslab/tests/fixtures/positions/engine_perspective.json";

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chesslab-engine-test-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create test temp dir");
        Self(dir)
    }

    fn write_script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, body).expect("write fake engine script");
        let mut perms = fs::metadata(&path).expect("script metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).expect("chmod script");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn pid_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // Check /proc/<pid>/stat to ignore zombies on Linux when checking orphan cleanup.
    let stat_path = format!("/proc/{pid}/stat");
    if let Ok(stat) = fs::read_to_string(stat_path)
        && let Some(after_comm) = stat.rsplit_once(')')
    {
        let state = after_comm.1.trim_start().chars().next();
        if state == Some('Z') {
            return false;
        }
    }
    // SAFETY: signal 0 only checks process existence without delivering a signal.
    unsafe { libc::kill(pid, 0) == 0 }
}

async fn wait_for_pid_exit(pid: i32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !pid_alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    !pid_alive(pid)
}

fn read_pids_file(path: &Path) -> Vec<i32> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| line.trim().parse::<i32>().ok())
        .collect()
}

fn fake_engine_header() -> &'static str {
    "#!/usr/bin/env python3\nimport os, sys, time, threading\n\ndef send(msg):\n    sys.stdout.write(msg + '\\n')\n    sys.stdout.flush()\n"
}

fn chess_from_fen(fen: &str) -> Chess {
    let parsed: Fen = fen.parse().expect("valid test fen");
    parsed
        .into_position(shakmaty::CastlingMode::Standard)
        .expect("legal test fen")
}

// ---------------------------------------------------------------------------
// 1. Pure unit tests: perspective newtypes, profiles, hardware defaults, cache key, parser, validation
// ---------------------------------------------------------------------------

#[test]
fn perspective_newtypes_convert_explicitly_and_safely() {
    let uci_pos = UciScore::cp(918);
    assert_eq!(uci_pos.into_white(Color::White), WhiteScore::cp(918));
    assert_eq!(uci_pos.into_white(Color::Black), WhiteScore::cp(-918));
    assert_eq!(
        uci_pos.into_mover(Color::Black, Color::Black),
        MoverScore::cp(918)
    );
    assert_eq!(
        uci_pos.into_mover(Color::Black, Color::White),
        MoverScore::cp(-918)
    );

    let white_mate = UciScore::mate(1).into_white(Color::Black);
    assert_eq!(white_mate, WhiteScore::mate(-1));
    assert_eq!(white_mate.into_mover(Color::Black), MoverScore::mate(1));
    assert_eq!(white_mate.into_mover(Color::White), MoverScore::mate(-1));

    // Roundtrip and saturating negation for i32::MIN.
    assert_eq!(
        WhiteScore::cp(-350)
            .into_mover(Color::Black)
            .into_white(Color::Black),
        WhiteScore::cp(-350)
    );
    assert_eq!(
        UciScore::new(ScoreValue::Cp(i32::MIN)).into_white(Color::Black),
        WhiteScore::cp(i32::MAX)
    );
    assert_eq!(
        UciScore::mate(0).into_white(Color::Black),
        WhiteScore::mate(0)
    );

    let wdl = Wdl {
        win: 800,
        draw: 150,
        loss: 50,
    };
    assert_eq!(
        wdl.into_white(Color::Black),
        Wdl {
            win: 50,
            draw: 150,
            loss: 800,
        }
    );

    // JSON roundtrip.
    let json = serde_json::to_string(&WhiteScore::mate(-3)).expect("serialize WhiteScore");
    let back: WhiteScore = serde_json::from_str(&json).expect("deserialize WhiteScore");
    assert_eq!(back, WhiteScore::mate(-3));
}

#[test]
fn profiles_and_hardware_defaults_match_spec_part_4_7() {
    assert_eq!(
        AnalysisProfile::Quick.limit(),
        SearchLimit::Nodes(QUICK_NODES)
    );
    assert_eq!(QUICK_NODES, 300_000);
    assert_eq!(AnalysisProfile::Quick.multipv(), QUICK_MULTIPV);
    assert_eq!(QUICK_MULTIPV, 2);

    assert_eq!(
        AnalysisProfile::Deep.limit(),
        SearchLimit::Nodes(DEEP_NODES)
    );
    assert_eq!(DEEP_NODES, 2_000_000);
    assert_eq!(AnalysisProfile::Deep.multipv(), DEEP_MULTIPV);
    assert_eq!(DEEP_MULTIPV, 3);

    assert_eq!(
        AnalysisProfile::Maximum.limit(),
        SearchLimit::Nodes(MAXIMUM_NODES)
    );
    assert_eq!(MAXIMUM_NODES, 12_000_000);
    assert_eq!(AnalysisProfile::Maximum.multipv(), MAXIMUM_MULTIPV);
    assert_eq!(MAXIMUM_MULTIPV, 4);

    assert!(
        AnalysisProfile::Custom {
            limit: SearchLimit::Depth(16),
            multipv: 1
        }
        .validate()
        .is_ok()
    );
    assert!(
        AnalysisProfile::Custom {
            limit: SearchLimit::MovetimeMs(500),
            multipv: 8
        }
        .validate()
        .is_ok()
    );
    assert!(
        AnalysisProfile::Custom {
            limit: SearchLimit::Infinite,
            multipv: 4
        }
        .validate()
        .is_ok()
    );

    for bad_mpv in [0u8, 9, 255] {
        assert!(
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(10_000),
                multipv: bad_mpv
            }
            .validate()
            .is_err()
        );
    }
    for bad_limit in [
        SearchLimit::Nodes(0),
        SearchLimit::Depth(0),
        SearchLimit::MovetimeMs(0),
    ] {
        assert!(
            AnalysisProfile::Custom {
                limit: bad_limit,
                multipv: 2
            }
            .validate()
            .is_err()
        );
    }

    assert_eq!(default_threads(0), 1);
    assert_eq!(default_threads(1), 1);
    assert_eq!(default_threads(2), 1);
    assert_eq!(default_threads(4), 2);
    assert_eq!(default_threads(8), 4);
    assert_eq!(default_threads(16), 8);
    assert_eq!(default_threads(64), 32);

    assert_eq!(default_hash_mb(0), 64);
    assert_eq!(default_hash_mb(512), 64);
    assert_eq!(default_hash_mb(1024), 64);
    assert_eq!(default_hash_mb(4096), 256);
    assert_eq!(default_hash_mb(16384), 1024);
    assert_eq!(default_hash_mb(65536), 1024);
}

#[test]
fn cache_key_hits_on_identical_and_misses_on_any_semantic_change() {
    let base = CacheKeyInput::from_parts(
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -",
        0,
        "hist-a",
        "Stockfish 19",
        "19",
        "0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19",
        AnalysisProfile::Deep,
        &["e7e5".to_string(), "c7c5".to_string()],
        Some("tb-345"),
    );
    let base_key = compute_cache_key(&base);
    assert_eq!(base_key.len(), 64);

    // Searchmoves ordering and duplicate entries hit the same key.
    let reordered = CacheKeyInput::from_parts(
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -",
        0,
        "hist-a",
        "Stockfish 19",
        "19",
        "0F83D24CC46D2C66C60F16001AF5444873BC112B7D028594513426894C12DA19",
        AnalysisProfile::Deep,
        &["C7C5".to_string(), "e7e5".to_string(), "c7c5".to_string()],
        Some("tb-345"),
    );
    assert_eq!(compute_cache_key(&reordered), base_key);

    // Each semantic field change MUST miss.
    let mut diff_fen = base.clone();
    diff_fen.canonical_fen_4field =
        "rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b KQkq -".to_string();
    assert_ne!(compute_cache_key(&diff_fen), base_key);

    let mut diff_halfmove = base.clone();
    diff_halfmove.halfmove_clock = 5;
    assert_ne!(compute_cache_key(&diff_halfmove), base_key);

    let mut diff_history = base.clone();
    diff_history.prior_history_hash = "hist-b".to_string();
    assert_ne!(compute_cache_key(&diff_history), base_key);

    let mut diff_name = base.clone();
    diff_name.engine_name = "Stockfish 19.1".to_string();
    assert_ne!(compute_cache_key(&diff_name), base_key);

    let mut diff_version = base.clone();
    diff_version.engine_version = "20".to_string();
    assert_ne!(compute_cache_key(&diff_version), base_key);

    let mut diff_sha = base.clone();
    diff_sha.binary_sha256 = "aaaa".repeat(16);
    assert_ne!(compute_cache_key(&diff_sha), base_key);

    let mut diff_limit_type = base.clone();
    diff_limit_type.limit_type = "depth".to_string();
    assert_ne!(compute_cache_key(&diff_limit_type), base_key);

    let mut diff_limit_val = base.clone();
    diff_limit_val.limit_value = 300_000;
    assert_ne!(compute_cache_key(&diff_limit_val), base_key);

    let mut diff_mpv = base.clone();
    diff_mpv.multipv = 2;
    assert_ne!(compute_cache_key(&diff_mpv), base_key);

    let mut diff_searchmoves = base.clone();
    diff_searchmoves.searchmoves = vec!["e7e5".to_string()];
    assert_ne!(compute_cache_key(&diff_searchmoves), base_key);

    let mut diff_tb = base.clone();
    diff_tb.tb_set = None;
    assert_ne!(compute_cache_key(&diff_tb), base_key);
}

#[test]
fn cache_key_canonicalizes_legal_ep_and_tracks_history_since_irreversible() {
    // 1.e4 sets a phantom EP square e3 with no adjacent Black pawn -> canonical 4-field strips it.
    let v1 = ValidatedPosition::validate(None, &["e2e4".to_string()], &[]).expect("valid 1.e4");
    let v2 = ValidatedPosition::validate(
        Some("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"),
        &[],
        &[],
    )
    .expect("valid direct fen");
    assert_eq!(v1.position_key, v2.position_key);
    assert!(v1.position_key.ends_with(" -"));

    // Repeating history before a quiet move differs from reaching the same FEN directly.
    let direct = ValidatedPosition::validate(
        Some("rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R b KQkq - 1 1"),
        &[],
        &[],
    )
    .expect("direct Nf3");
    let via_shuffle = ValidatedPosition::validate(
        None,
        &[
            "g1f3".to_string(),
            "g8f6".to_string(),
            "f3g1".to_string(),
            "f6g8".to_string(),
            "g1f3".to_string(),
        ],
        &[],
    )
    .expect("shuffle Nf3");
    assert_eq!(direct.position_key, via_shuffle.position_key);
    assert_ne!(direct.prior_history_hash, via_shuffle.prior_history_hash);
}

#[test]
fn parser_is_tolerant_and_collector_keeps_deepest_complete_exact_multipv() {
    assert_eq!(
        parse_uci_line("id name Stockfish 19"),
        UciMessage::IdName("Stockfish 19".to_string())
    );
    assert_eq!(
        parse_uci_line("garbage unknown tokens 123"),
        UciMessage::Unknown("garbage unknown tokens 123".to_string())
    );
    assert_eq!(
        parse_uci_line("bestmove (none)"),
        UciMessage::BestMove {
            bestmove: None,
            ponder: None
        }
    );
    assert_eq!(
        parse_uci_line("bestmove 0000"),
        UciMessage::BestMove {
            bestmove: None,
            ponder: None
        }
    );
    assert_eq!(
        parse_uci_line("bestmove e2e4 ponder e7e5"),
        UciMessage::BestMove {
            bestmove: Some("e2e4".to_string()),
            ponder: Some("e7e5".to_string())
        }
    );

    let crit = parse_uci_line("info string CRITICAL ERROR: invalid FEN");
    assert!(matches!(crit, UciMessage::Info(info) if info.is_critical_error));

    let opt = parse_uci_line("option name Hash type spin default 16 min 1 max 33554432");
    assert!(matches!(
        opt,
        UciMessage::Option(o) if o.name == "Hash" && o.min == Some(1) && o.max == Some(33554432)
    ));

    let mut collector = InfoCollector::new(Color::White, 2);
    for line in [
        "info depth 10 seldepth 14 multipv 1 score cp 40 nodes 1000 nps 100000 time 10 pv e2e4 e7e5",
        "info depth 10 seldepth 12 multipv 2 score cp 35 nodes 1200 nps 120000 time 10 pv d2d4 d7d5",
        // Bound line at higher depth must be ignored completely.
        "info depth 11 multipv 1 score cp 999 lowerbound nodes 2000 nps 100000 time 20 pv e2e4",
        "info depth 11 multipv 2 score cp -999 upperbound nodes 2100 nps 100000 time 21 pv d2d4",
        // Incomplete depth 11 (only multipv 1 exact) must NOT overwrite complete depth 10 pair.
        "info depth 11 seldepth 16 multipv 1 score cp 45 nodes 2500 nps 125000 time 20 pv c2c4 e7e5",
    ] {
        if let UciMessage::Info(raw) = parse_uci_line(line) {
            collector.record(&raw);
        }
    }

    let lines = collector.finalize_lines();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].depth, 10);
    assert_eq!(lines[0].score_white, WhiteScore::cp(40));
    assert_eq!(lines[1].depth, 10);
    assert_eq!(lines[1].score_white, WhiteScore::cp(35));
    assert_eq!(collector.max_nodes, 2500);
}

#[test]
fn pre_send_and_pv_validation_reject_illegal_inputs_and_faults() {
    assert_eq!(
        ValidatedPosition::validate(Some("not a fen"), &[], &[])
            .expect_err("bad fen")
            .code,
        ErrorCode::InvalidFen
    );
    assert_eq!(
        ValidatedPosition::validate(None, &["e2e5".to_string()], &[])
            .expect_err("illegal move")
            .code,
        ErrorCode::InvalidInput
    );
    // Horizontal EP pin: exd3 (e4d3) must be rejected.
    let ep_pin_fen = "8/8/8/8/k2Pp2Q/8/8/3K4 b - d3 0 1";
    assert!(ValidatedPosition::validate(Some(ep_pin_fen), &[], &[]).is_ok());
    assert_eq!(
        ValidatedPosition::validate(Some(ep_pin_fen), &["e4d3".to_string()], &[])
            .expect_err("illegal ep pin")
            .code,
        ErrorCode::InvalidInput
    );
    assert_eq!(
        ValidatedPosition::validate(None, &[], &["e2e5".to_string()])
            .expect_err("illegal searchmove")
            .code,
        ErrorCode::InvalidInput
    );

    let start = chess_from_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
    assert!(validate_pv_moves(&start, &["e2e4".to_string(), "e7e5".to_string()]).is_ok());
    assert_eq!(
        validate_pv_moves(&start, &["e2e4".to_string(), "e2e5".to_string()])
            .expect_err("illegal pv")
            .code,
        ErrorCode::EngineProtocolFault
    );
    assert_eq!(
        validate_bestmove(&start, Some("d2d4"), &["e2e4".to_string()])
            .expect_err("outside searchmoves")
            .code,
        ErrorCode::EngineProtocolFault
    );
}

// ---------------------------------------------------------------------------
// 2. Scripted fake UCI engine integration tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn fake_engine_handshake_multipv_ignores_bounds_and_handles_terminal_none() {
    let dir = TempDir::new("multipv");
    let script = format!(
        "{}\n{}",
        fake_engine_header(),
        r#"
cur_fen = ""
for raw in sys.stdin:
    line = raw.strip()
    if line == "uci":
        send("id name FakeUCI 1.0")
        send("id author TestSuite")
        send("option name Threads type spin default 1 min 1 max 8")
        send("option name Hash type spin default 16 min 1 max 1024")
        send("option name MultiPV type spin default 1 min 1 max 8")
        send("option name UCI_ShowWDL type check default false")
        send("totally unknown header token")
        send("uciok")
    elif line == "isready":
        send("readyok")
    elif line.startswith("position "):
        cur_fen = line
    elif line.startswith("go "):
        if "7k/5Q2/6K1/8/8/8/8/8" in cur_fen:
            send("info depth 0 score cp 0")
            send("bestmove (none)")
        else:
            send("info depth 8 multipv 1 score cp 42 nodes 500 nps 50000 time 10 wdl 600 300 100 pv e2e4 e7e5")
            send("info depth 8 multipv 2 score cp 31 nodes 600 nps 60000 time 10 wdl 550 350 100 pv d2d4 d7d5")
            send("info depth 9 multipv 1 score cp 999 lowerbound nodes 700 nps 70000 time 11 pv e2e4")
            send("info depth 9 multipv 2 score cp -999 upperbound nodes 750 nps 75000 time 12 pv d2d4")
            send("info depth 9 multipv 1 score cp 50 nodes 800 nps 80000 time 13 pv c2c4")
            send("info nonsense foo bar")
            send("bestmove e2e4 ponder e7e5")
    elif line == "quit":
        break
"#
    );
    let path = dir.write_script("fake_multipv.py", &script);
    let engine = EngineHandle::spawn(EngineConfig::new(path));
    let info = engine.start().await.expect("start fake engine");
    assert_eq!(info.id_name, "FakeUCI 1.0");
    assert_eq!(info.engine_version, "1.0");
    assert!(info.has_threads && info.has_hash && info.has_multipv && info.has_show_wdl);
    assert_eq!(engine.state(), EngineState::Idle);

    let res = engine
        .search(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Quick,
            JobPriority::Interactive,
        ))
        .await
        .expect("multipv search");
    assert_eq!(res.bestmove.as_deref(), Some("e2e4"));
    assert_eq!(res.ponder.as_deref(), Some("e7e5"));
    assert_eq!(res.lines.len(), 2);
    assert_eq!(res.lines[0].depth, 8);
    assert_eq!(res.lines[0].score_white, WhiteScore::cp(42));
    assert_eq!(res.lines[1].score_white, WhiteScore::cp(31));

    let stalemate = engine
        .search(SearchRequest::new(
            Some("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1".to_string()),
            vec![],
            AnalysisProfile::Quick,
            JobPriority::Interactive,
        ))
        .await
        .expect("stalemate search");
    assert!(stalemate.bestmove.is_none());
    assert!(stalemate.is_terminal);
    assert!(stalemate.lines.is_empty());
    assert_eq!(stalemate.terminal_score_white, Some(WhiteScore::cp(0)));

    engine.shutdown().await.expect("shutdown");
    assert_eq!(engine.state(), EngineState::Stopped);
}

#[tokio::test]
async fn fake_engine_cancel_drains_stale_output_before_starting_next_job() {
    let dir = TempDir::new("cancel_drain");
    let log_path = dir.0.join("commands.log");
    let script = format!(
        "{}\nLOG_PATH = {:?}\n{}",
        fake_engine_header(),
        log_path.to_string_lossy(),
        r#"
def log(msg):
    with open(LOG_PATH, "a") as f:
        f.write(msg + "\n")

searching = threading.Event()
stop_ev = threading.Event()
job_num = 0
worker = None

def run_slow_job():
    send("info depth 5 multipv 1 score cp 999 nodes 100 nps 1000 time 5 pv e2e4")
    while not stop_ev.wait(0.02):
        send("info depth 6 multipv 1 score cp 999 nodes 200 nps 1000 time 10 pv e2e4")
    # Emit stale lines AFTER stop arrives, before bestmove!
    for i in range(5):
        send(f"info depth {7+i} multipv 1 score cp 999 nodes {300+i} nps 1000 time 15 pv e2e4")
    send("bestmove e2e4")
    searching.clear()

for raw in sys.stdin:
    line = raw.strip()
    log(line)
    if line == "uci":
        send("id name CancelDrainEngine 1")
        send("option name MultiPV type spin default 1 min 1 max 4")
        send("uciok")
    elif line == "isready":
        if worker is not None:
            worker.join(timeout=2.0)
        send("readyok")
    elif line.startswith("go "):
        job_num += 1
        if job_num == 1:
            stop_ev.clear()
            searching.set()
            worker = threading.Thread(target=run_slow_job, daemon=True)
            worker.start()
        else:
            send("info depth 10 multipv 1 score cp 42 nodes 5000 nps 50000 time 10 pv d2d4 d7d5")
            send("bestmove d2d4")
    elif line == "stop":
        stop_ev.set()
    elif line == "quit":
        stop_ev.set()
        if worker is not None:
            worker.join(timeout=2.0)
        break
"#
    );
    let path = dir.write_script("fake_cancel.py", &script);
    let engine = EngineHandle::spawn(EngineConfig::new(path));
    engine.start().await.expect("start");
    let mut events = engine.subscribe();

    let ticket1 = engine
        .submit(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Custom {
                limit: SearchLimit::Infinite,
                multipv: 1,
            },
            JobPriority::Interactive,
        ))
        .await
        .expect("submit job 1");

    // Wait until job 1 actually emits progress so it is guaranteed mid-search.
    loop {
        if let Ok(EngineEvent::SearchProgress { generation, .. }) = events.recv().await
            && generation == ticket1.generation
        {
            break;
        }
    }

    assert!(
        engine
            .cancel(ticket1.generation)
            .await
            .expect("cancel job 1")
    );
    let ticket2 = engine
        .submit(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(5_000),
                multipv: 1,
            },
            JobPriority::Interactive,
        ))
        .await
        .expect("submit job 2");

    let gen2 = ticket2.generation;
    assert_eq!(
        ticket1.wait().await.expect("job 1 outcome"),
        SearchOutcome::Cancelled
    );
    let outcome2 = ticket2.wait().await.expect("job 2 outcome");
    let SearchOutcome::Completed(res2) = outcome2 else {
        panic!("job 2 must complete");
    };
    assert_eq!(res2.bestmove.as_deref(), Some("d2d4"));
    assert_eq!(res2.lines[0].score_white, WhiteScore::cp(42));

    // Verify no event belonging to job 2 ever carried stale score 999.
    while let Ok(ev) = events.try_recv() {
        match ev {
            EngineEvent::SearchProgress {
                generation, lines, ..
            } if generation == gen2 => {
                assert!(lines.iter().all(|l| l.score_white != WhiteScore::cp(999)));
            }
            EngineEvent::SearchCompleted {
                generation, result, ..
            } if generation == gen2 => {
                assert!(
                    result
                        .lines
                        .iter()
                        .all(|l| l.score_white != WhiteScore::cp(999))
                );
            }
            _ => {}
        }
    }

    let log_text = fs::read_to_string(&log_path).expect("read command log");
    let stop_idx = log_text.find("stop").expect("stop command logged");
    let isready_after_stop = log_text[stop_idx..]
        .find("isready")
        .expect("isready after stop");
    let second_go = log_text[stop_idx + isready_after_stop..]
        .find("go nodes 5000")
        .expect("second go after isready");
    assert!(second_go > 0);

    engine.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn fake_engine_preempts_batch_for_interactive_and_merges_queued_requests() {
    let dir = TempDir::new("preempt_merge");
    let count_path = dir.0.join("merged_count.txt");
    let script = format!(
        "{}\nCOUNT_PATH = {:?}\n{}",
        fake_engine_header(),
        count_path.to_string_lossy(),
        r#"
stop_ev = threading.Event()
worker = None
cur_pos = ""
batch_runs = 0
merged_runs = 0

def run_batch(pos_line):
    global batch_runs
    batch_runs += 1
    send("info depth 1 multipv 1 score cp 10 nodes 10 nps 100 time 1 pv e2e4")
    if batch_runs == 1:
        # Stay busy until preempted by interactive job!
        stop_ev.wait(5.0)
        send("bestmove e2e4")
    else:
        time.sleep(0.03)
        send("info depth 5 multipv 1 score cp 11 nodes 50 nps 500 time 5 pv e2e4")
        send("bestmove e2e4")

for raw in sys.stdin:
    line = raw.strip()
    if line == "uci":
        send("id name PreemptMerge 1")
        send("option name MultiPV type spin default 1 min 1 max 4")
        send("uciok")
    elif line == "isready":
        if worker is not None:
            worker.join(timeout=2.0)
        send("readyok")
    elif line.startswith("position "):
        cur_pos = line
    elif line.startswith("go "):
        if "moves c2c4" in cur_pos:
            merged_runs += 1
            with open(COUNT_PATH, "w") as f:
                f.write(str(merged_runs))
            send("info depth 5 multipv 1 score cp 25 nodes 50 nps 500 time 5 pv e7e5")
            send("bestmove e7e5")
        elif "moves d2d4" in cur_pos:
            send("info depth 5 multipv 1 score cp 77 nodes 50 nps 500 time 5 pv d7d5")
            send("bestmove d7d5")
        else:
            stop_ev.clear()
            worker = threading.Thread(target=run_batch, args=(cur_pos,), daemon=True)
            worker.start()
    elif line == "stop":
        stop_ev.set()
    elif line == "quit":
        stop_ev.set()
        if worker is not None:
            worker.join(timeout=2.0)
        break
"#
    );
    let path = dir.write_script("fake_preempt.py", &script);
    let engine = EngineHandle::spawn(EngineConfig::new(path));
    engine.start().await.expect("start");
    let mut events = engine.subscribe();

    let batch_ticket = engine
        .submit(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Batch,
        ))
        .await
        .expect("submit batch");

    // Wait until batch job starts emitting progress.
    loop {
        if let Ok(EngineEvent::SearchProgress { generation, .. }) = events.recv().await
            && generation == batch_ticket.generation
        {
            break;
        }
    }

    // Submit two identical Batch jobs while batch #1 is busy (must merge into one execution).
    let merge_req = SearchRequest::new(
        None,
        vec!["c2c4".to_string()],
        AnalysisProfile::Custom {
            limit: SearchLimit::Nodes(100),
            multipv: 1,
        },
        JobPriority::Batch,
    );
    let m1 = engine
        .submit(merge_req.clone())
        .await
        .expect("submit merge 1");
    let m2 = engine.submit(merge_req).await.expect("submit merge 2");
    assert!(!m1.merged);
    assert!(m2.merged);
    assert_eq!(m1.generation, m2.generation);

    // Submit an Interactive job which must preempt batch #1 and finish FIRST.
    let interactive_ticket = engine
        .submit(SearchRequest::new(
            None,
            vec!["d2d4".to_string()],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Interactive,
        ))
        .await
        .expect("submit interactive");

    let mut completion_order = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while completion_order.len() < 3 && tokio::time::Instant::now() < deadline {
        if let Ok(Ok(EngineEvent::SearchCompleted { generation, .. })) =
            tokio::time::timeout(Duration::from_secs(2), events.recv()).await
        {
            completion_order.push(generation);
        }
    }

    assert_eq!(
        completion_order.first().copied(),
        Some(interactive_ticket.generation),
        "interactive job must finish before preempted batch jobs; order={completion_order:?}"
    );
    assert!(matches!(
        interactive_ticket.wait().await.expect("interactive"),
        SearchOutcome::Completed(r) if r.bestmove.as_deref() == Some("d7d5")
    ));
    assert!(matches!(
        batch_ticket.wait().await.expect("batch"),
        SearchOutcome::Completed(r) if r.bestmove.as_deref() == Some("e2e4")
    ));
    let r1 = m1.wait().await.expect("merge 1");
    let r2 = m2.wait().await.expect("merge 2");
    assert!(matches!(r1, SearchOutcome::Completed(_)));
    assert_eq!(r1, r2);
    assert_eq!(
        fs::read_to_string(&count_path)
            .expect("read merged count")
            .trim(),
        "1"
    );

    engine.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn fake_engine_invalid_pv_triggers_protocol_fault_restart_and_recovers() {
    let dir = TempDir::new("invalid_pv");
    let state_path = dir.0.join("count.txt");
    let pids_path = dir.0.join("pids.txt");
    let script = format!(
        "{}\nSTATE = {:?}\nPIDS = {:?}\n{}",
        fake_engine_header(),
        state_path.to_string_lossy(),
        pids_path.to_string_lossy(),
        r#"
with open(PIDS, "a") as f:
    f.write(f"{os.getpid()}\n")

for raw in sys.stdin:
    line = raw.strip()
    if line == "uci":
        send("id name FaultyPV 1")
        send("option name MultiPV type spin default 1 min 1 max 4")
        send("uciok")
    elif line == "isready":
        send("readyok")
    elif line.startswith("go "):
        count = 0
        if os.path.exists(STATE):
            count = int(open(STATE).read().strip() or "0")
        count += 1
        with open(STATE, "w") as f:
            f.write(str(count))
        if count == 1:
            # Illegal PV move for startpos!
            send("info depth 4 multipv 1 score cp 50 nodes 100 nps 1000 time 1 pv e2e5")
            send("bestmove e2e4")
        else:
            send("info depth 4 multipv 1 score cp 30 nodes 100 nps 1000 time 1 pv e2e4 e7e5")
            send("bestmove e2e4")
    elif line == "quit":
        break
"#
    );
    let path = dir.write_script("fake_bad_pv.py", &script);
    let engine = EngineHandle::spawn(EngineConfig::new(path));
    let res = engine
        .search(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Interactive,
        ))
        .await
        .expect("should restart and succeed on retry");
    assert_eq!(res.bestmove.as_deref(), Some("e2e4"));

    let pids = read_pids_file(&pids_path);
    assert_eq!(
        pids.len(),
        2,
        "must have restarted into a new PID: {pids:?}"
    );
    assert_ne!(pids[0], pids[1]);
    assert!(wait_for_pid_exit(pids[0], Duration::from_secs(2)).await);

    engine.shutdown().await.expect("shutdown");
    assert!(wait_for_pid_exit(pids[1], Duration::from_secs(2)).await);
}

#[tokio::test]
async fn fake_engine_crash_retries_once_continues_queue_and_halts_after_three_crashes() {
    // Part A: crash once then recover on retry.
    let dir = TempDir::new("crash_retry");
    let count_path = dir.0.join("count.txt");
    let script = format!(
        "{}\nSTATE = {:?}\n{}",
        fake_engine_header(),
        count_path.to_string_lossy(),
        r#"
for raw in sys.stdin:
    line = raw.strip()
    if line == "uci":
        send("id name CrashOnce 1")
        send("uciok")
    elif line == "isready":
        send("readyok")
    elif line.startswith("go "):
        count = int(open(STATE).read().strip()) if os.path.exists(STATE) else 0
        count += 1
        open(STATE, "w").write(str(count))
        if count == 1:
            sys.stderr.write("simulated segfault once\n")
            sys.stderr.flush()
            os._exit(139)
        send("info depth 4 multipv 1 score cp 20 nodes 100 nps 1000 time 1 pv e2e4")
        send("bestmove e2e4")
    elif line == "quit":
        break
"#
    );
    let path = dir.write_script("fake_crash_once.py", &script);
    let engine = EngineHandle::spawn(EngineConfig::new(path));
    let res = engine
        .search(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Batch,
        ))
        .await
        .expect("retry after single crash succeeds");
    assert_eq!(res.bestmove.as_deref(), Some("e2e4"));
    engine.shutdown().await.expect("shutdown");

    // Part B: 2 crashes on Job 1 fails Job 1 (with stderr detail) and queue continues to Job 2
    // when crash halt threshold > 2.
    let cont_dir = TempDir::new("crash_continue");
    let cont_script = format!(
        "{}\n{}",
        fake_engine_header(),
        r#"
cur_pos = ""
for raw in sys.stdin:
    line = raw.strip()
    if line == "uci":
        send("id name CrashBadPos 1")
        send("uciok")
    elif line == "isready":
        send("readyok")
    elif line.startswith("position "):
        cur_pos = line
    elif line.startswith("go "):
        if "moves e2e4" in cur_pos:
            sys.stderr.write("bad position crash detail\n")
            sys.stderr.flush()
            os._exit(1)
        send("info depth 4 multipv 1 score cp 15 nodes 100 nps 1000 time 1 pv d2d4")
        send("bestmove d2d4")
    elif line == "quit":
        break
"#
    );
    let cont_path = cont_dir.write_script("fake_crash_cont.py", &cont_script);
    let mut cont_cfg = EngineConfig::new(cont_path);
    cont_cfg.max_crashes_in_window = 5;
    cont_cfg.max_job_attempts = 2;
    let cont_engine = EngineHandle::spawn(cont_cfg);
    let bad = cont_engine
        .submit(SearchRequest::new(
            None,
            vec!["e2e4".to_string()],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Batch,
        ))
        .await
        .expect("submit bad");
    let good = cont_engine
        .submit(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Batch,
        ))
        .await
        .expect("submit good");
    let bad_err = bad
        .wait()
        .await
        .expect_err("bad job must fail after 2 tries");
    assert_eq!(bad_err.code, ErrorCode::EngineCrash);
    assert!(
        bad_err
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("bad position crash detail")),
        "stderr detail must be captured: {bad_err:?}"
    );
    assert!(matches!(
        good.wait().await.expect("good job must succeed"),
        SearchOutcome::Completed(r) if r.bestmove.as_deref() == Some("d2d4")
    ));
    cont_engine.shutdown().await.expect("shutdown");

    // Part C: 3 crashes in 5 minutes halts queue with typed error and emits QueueHalted.
    let halt_dir = TempDir::new("crash_halt");
    let halt_script = format!(
        "{}\n{}",
        fake_engine_header(),
        r#"
for raw in sys.stdin:
    line = raw.strip()
    if line == "uci":
        send("id name AlwaysCrash 1")
        send("uciok")
    elif line == "isready":
        send("readyok")
    elif line.startswith("go "):
        sys.stderr.write("fatal crash\n")
        sys.stderr.flush()
        os._exit(2)
    elif line == "quit":
        break
"#
    );
    let halt_path = halt_dir.write_script("fake_halt.py", &halt_script);
    let halt_engine = EngineHandle::spawn(EngineConfig::new(halt_path));
    let mut events = halt_engine.subscribe();
    let j1 = halt_engine
        .submit(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Batch,
        ))
        .await
        .expect("submit j1");
    let j2 = halt_engine
        .submit(SearchRequest::new(
            None,
            vec!["d2d4".to_string()],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Batch,
        ))
        .await
        .expect("submit j2");

    let e1 = j1.wait().await.expect_err("j1 fails");
    let e2 = j2.wait().await.expect_err("j2 halted");
    assert_eq!(e1.code, ErrorCode::EngineCrash);
    assert_eq!(e2.code, ErrorCode::EngineCrash);
    assert!(e2.message.contains("3 times"));
    assert_eq!(halt_engine.state(), EngineState::Failed);

    let mut saw_halted = false;
    while let Ok(ev) = events.try_recv() {
        if matches!(ev, EngineEvent::QueueHalted { error } if error.code == ErrorCode::EngineCrash)
        {
            saw_halted = true;
        }
    }
    assert!(saw_halted, "must emit QueueHalted event");

    // Further submissions stay rejected while halted.
    let j3 = halt_engine
        .submit(SearchRequest::new(
            None,
            vec!["c2c4".to_string()],
            AnalysisProfile::Quick,
            JobPriority::Batch,
        ))
        .await;
    assert_eq!(
        j3.err().expect("must reject halted submit").code,
        ErrorCode::EngineCrash
    );
    halt_engine.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn fake_engine_timeout_kills_and_restarts_cleanly() {
    let dir = TempDir::new("timeout");
    let state_path = dir.0.join("count.txt");
    let pids_path = dir.0.join("pids.txt");
    let script = format!(
        "{}\nSTATE = {:?}\nPIDS = {:?}\n{}",
        fake_engine_header(),
        state_path.to_string_lossy(),
        pids_path.to_string_lossy(),
        r#"
with open(PIDS, "a") as f:
    f.write(f"{os.getpid()}\n")

for raw in sys.stdin:
    line = raw.strip()
    if line == "uci":
        send("id name HangOnce 1")
        send("uciok")
    elif line == "isready":
        send("readyok")
    elif line.startswith("go "):
        count = int(open(STATE).read().strip()) if os.path.exists(STATE) else 0
        count += 1
        open(STATE, "w").write(str(count))
        if count == 1:
            # Ignore stop and hang until killed!
            time.sleep(30.0)
        send("info depth 4 multipv 1 score cp 25 nodes 100 nps 1000 time 1 pv e2e4")
        send("bestmove e2e4")
    elif line == "quit":
        break
"#
    );
    let path = dir.write_script("fake_hang.py", &script);
    let mut cfg = EngineConfig::new(path);
    cfg.stop_grace_timeout = Duration::from_millis(120);
    let engine = EngineHandle::spawn(cfg);

    let err = engine
        .search(
            SearchRequest::new(
                None,
                vec![],
                AnalysisProfile::Custom {
                    limit: SearchLimit::Nodes(100),
                    multipv: 1,
                },
                JobPriority::Interactive,
            )
            .with_timeout(Duration::from_millis(120)),
        )
        .await
        .expect_err("first job must time out");
    assert_eq!(err.code, ErrorCode::EngineTimeout);

    // Next job must run on restarted engine PID and succeed.
    let res = engine
        .search(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(100),
                multipv: 1,
            },
            JobPriority::Interactive,
        ))
        .await
        .expect("second job succeeds after restart");
    assert_eq!(res.bestmove.as_deref(), Some("e2e4"));

    let pids = read_pids_file(&pids_path);
    assert_eq!(pids.len(), 2, "must kill old PID and spawn new PID");
    assert!(wait_for_pid_exit(pids[0], Duration::from_secs(2)).await);

    engine.shutdown().await.expect("shutdown");
    assert!(wait_for_pid_exit(pids[1], Duration::from_secs(2)).await);
}

#[tokio::test]
async fn fake_engine_missing_path_and_zero_orphan_cleanup_on_drop() {
    let missing_path = PathBuf::from("/nonexistent/chesslab/missing-stockfish-bin");
    let missing_engine = EngineHandle::spawn(EngineConfig::new(&missing_path));
    let err = missing_engine.start().await.expect_err("missing binary");
    assert_eq!(err.code, ErrorCode::EngineMissing);
    assert!(err.message.contains("missing-stockfish-bin"));
    assert!(!err.recovery.is_empty());
    assert_eq!(missing_engine.state(), EngineState::Failed);
    missing_engine.shutdown().await.expect("shutdown missing");

    // Verify dropping EngineHandle kills both parent script and its grandchild process.
    let dir = TempDir::new("orphan_drop");
    let pids_path = dir.0.join("pids.txt");
    let script = format!(
        "{}\nPIDS = {:?}\n{}",
        fake_engine_header(),
        pids_path.to_string_lossy(),
        r#"
import subprocess
child = subprocess.Popen(["sleep", "30"])
with open(PIDS, "w") as f:
    f.write(f"{os.getpid()}\n{child.pid}\n")

for raw in sys.stdin:
    line = raw.strip()
    if line == "uci":
        send("id name OrphanCheck 1")
        send("uciok")
    elif line == "isready":
        send("readyok")
    elif line == "quit":
        # Deliberately ignore quit without killing grandchild so group kill/reap is exercised!
        time.sleep(30.0)
"#
    );
    let path = dir.write_script("fake_orphan.py", &script);
    let mut cfg = EngineConfig::new(path);
    cfg.shutdown_grace_timeout = Duration::from_millis(150);
    let engine = EngineHandle::spawn(cfg);
    engine.start().await.expect("start orphan engine");

    let pids = read_pids_file(&pids_path);
    assert_eq!(pids.len(), 2, "expected parent and grandchild pids");
    assert!(pid_alive(pids[0]) && pid_alive(pids[1]));

    drop(engine);
    assert!(
        wait_for_pid_exit(pids[0], Duration::from_secs(3)).await,
        "parent pid {} leaked",
        pids[0]
    );
    assert!(
        wait_for_pid_exit(pids[1], Duration::from_secs(3)).await,
        "grandchild pid {} leaked",
        pids[1]
    );
}

// ---------------------------------------------------------------------------
// 3. Real Stockfish 19 integration tests & measured 10-position benchmark
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct PerspectiveFixture {
    mate_in_one: Vec<MateInOneCase>,
    perspective_pairs: Vec<PerspectivePair>,
    terminal_none: Vec<TerminalNoneCase>,
}

#[derive(Deserialize)]
struct MateInOneCase {
    id: String,
    fen: String,
    side_to_move: String,
    nodes: u64,
    expected_bestmove_uci: String,
    white_mate: i32,
    uci_mate: i32,
}

#[derive(Deserialize)]
struct PerspectivePair {
    pair_id: String,
    nodes: u64,
    expected_white_cp_sign_black_up: i32,
    expected_white_cp_sign_white_up: i32,
    black_up: PerspectiveSide,
    white_up: PerspectiveSide,
}

#[derive(Deserialize)]
struct PerspectiveSide {
    id: String,
    fen: String,
    side_to_move: String,
    uci_cp: i32,
}

#[derive(Deserialize)]
struct TerminalNoneCase {
    id: String,
    fen: String,
    terminal_kind: String,
}

fn stockfish_if_available() -> Option<PathBuf> {
    let path = PathBuf::from(STOCKFISH_LINUX_PATH);
    if path.is_file() {
        Some(path)
    } else {
        eprintln!("SKIP: Stockfish 19 binary not found at {}", path.display());
        None
    }
}

#[tokio::test]
async fn real_stockfish_19_perspective_mate_terminal_and_cache_keys() {
    let Some(sf_path) = stockfish_if_available() else {
        return;
    };
    let fixture_text =
        fs::read_to_string(PERSPECTIVE_FIXTURE_PATH).expect("read engine_perspective.json");
    let fixture: PerspectiveFixture =
        serde_json::from_str(&fixture_text).expect("parse engine_perspective.json");

    let mut cfg = EngineConfig::new(&sf_path);
    cfg.expected_sha256 = Some(STOCKFISH_LINUX_SHA256.to_string());
    cfg.options = EngineOptions {
        threads: 1,
        hash_mb: 64,
        syzygy_path: None,
        show_wdl: true,
    };

    let engine = EngineHandle::spawn(cfg);
    let info = engine.start().await.expect("start Stockfish 19");
    assert_eq!(info.id_name, "Stockfish 19");
    assert_eq!(info.engine_version, "19");
    assert_eq!(info.binary_sha256, STOCKFISH_LINUX_SHA256);

    // 1. Mate-in-1 cases (incl. Part 17.2 a1a8)
    for case in &fixture.mate_in_one {
        let mover = if case.side_to_move == "white" {
            Color::White
        } else {
            Color::Black
        };
        let res = engine
            .search(
                SearchRequest::new(
                    Some(case.fen.clone()),
                    vec![],
                    AnalysisProfile::Custom {
                        limit: SearchLimit::Nodes(case.nodes),
                        multipv: 1,
                    },
                    JobPriority::Interactive,
                )
                .with_force_new_game(true),
            )
            .await
            .expect("mate_in_one search");

        assert!(
            res.bestmove.is_some(),
            "case {} must return a move",
            case.id
        );
        if case.id == "mate_in_1_white_spec" || case.id == "mate_in_1_black_mirror" {
            assert_eq!(
                res.bestmove.as_deref(),
                Some(case.expected_bestmove_uci.as_str()),
                "case {}",
                case.id
            );
        }
        let line1 = res.lines.first().expect("PV1 line present");
        assert_eq!(
            line1.score_white,
            WhiteScore::mate(case.white_mate),
            "case {} white mate mismatch",
            case.id
        );
        assert_eq!(
            line1.score_white.into_mover(mover),
            MoverScore::mate(case.uci_mate),
            "case {} mover mate mismatch",
            case.id
        );
    }

    // 2. Three mirrored perspective pairs (Threads=1, Hash=64)
    for pair in &fixture.perspective_pairs {
        for (side, expected_sign) in [
            (&pair.black_up, pair.expected_white_cp_sign_black_up),
            (&pair.white_up, pair.expected_white_cp_sign_white_up),
        ] {
            let mover = if side.side_to_move == "white" {
                Color::White
            } else {
                Color::Black
            };
            let res = engine
                .search(
                    SearchRequest::new(
                        Some(side.fen.clone()),
                        vec![],
                        AnalysisProfile::Custom {
                            limit: SearchLimit::Nodes(pair.nodes),
                            multipv: 1,
                        },
                        JobPriority::Interactive,
                    )
                    .with_force_new_game(true),
                )
                .await
                .expect("perspective search");

            let white_cp = res
                .lines
                .first()
                .expect("PV1 line")
                .score_white
                .as_cp()
                .expect("cp score expected");
            assert_eq!(
                white_cp.signum(),
                expected_sign,
                "pair={} side={} white_cp={white_cp}",
                pair.pair_id,
                side.id
            );
            let mover_cp = res.lines[0]
                .score_white
                .into_mover(mover)
                .as_cp()
                .expect("mover cp");
            assert_eq!(
                mover_cp.signum(),
                side.uci_cp.signum(),
                "pair={} side={} mover_cp={mover_cp} expected uci_cp={}",
                pair.pair_id,
                side.id,
                side.uci_cp
            );
            let diff = (mover_cp - side.uci_cp).abs();
            assert!(
                diff <= 80,
                "pair={} side={} drifted too far from SF19 fixture: got {mover_cp}, fixture {}",
                pair.pair_id,
                side.id,
                side.uci_cp
            );
        }
    }

    // 3. Stalemate & checkmate bestmove (none)
    for term in &fixture.terminal_none {
        let res = engine
            .search(SearchRequest::new(
                Some(term.fen.clone()),
                vec![],
                AnalysisProfile::Custom {
                    limit: SearchLimit::Nodes(10_000),
                    multipv: 1,
                },
                JobPriority::Interactive,
            ))
            .await
            .expect("terminal search");
        assert!(
            res.bestmove.is_none(),
            "terminal case {} ({}) expected (none), got {:?}",
            term.id,
            term.terminal_kind,
            res.bestmove
        );
        assert!(res.is_terminal);
        assert!(res.lines.is_empty());
    }

    // 4. Pre-send validation rejects invalid FEN/moves without killing SF19.
    let bad_fen = engine
        .submit(SearchRequest::new(
            Some("8/8/8/8/8/8/8/8 w - - 0 1".to_string()),
            vec![],
            AnalysisProfile::Quick,
            JobPriority::Interactive,
        ))
        .await;
    assert_eq!(
        bad_fen.err().expect("missing kings must fail").code,
        ErrorCode::InvalidFen
    );
    assert_eq!(engine.state(), EngineState::Idle);

    // 5. Real SF19 cache key hit/miss check.
    let r_a = engine
        .search(SearchRequest::new(
            None,
            vec!["e2e4".to_string()],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(50_000),
                multipv: 2,
            },
            JobPriority::Interactive,
        ))
        .await
        .expect("cache run A");
    let r_b = engine
        .search(SearchRequest::new(
            None,
            vec!["e2e4".to_string()],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(50_000),
                multipv: 2,
            },
            JobPriority::Interactive,
        ))
        .await
        .expect("cache run B");
    assert_eq!(r_a.cache_key, r_b.cache_key);

    let r_mpv = engine
        .search(SearchRequest::new(
            None,
            vec!["e2e4".to_string()],
            AnalysisProfile::Custom {
                limit: SearchLimit::Nodes(50_000),
                multipv: 3,
            },
            JobPriority::Interactive,
        ))
        .await
        .expect("cache run mpv3");
    assert_ne!(r_a.cache_key, r_mpv.cache_key);

    engine.shutdown().await.expect("shutdown Stockfish 19");
}

#[tokio::test]
async fn real_stockfish_19_benchmark_10_positions_quick() {
    let Some(sf_path) = stockfish_if_available() else {
        return;
    };

    let positions: [(&str, Option<&str>, &[&str]); 10] = [
        ("startpos", None, &[]),
        (
            "sicilian",
            None,
            &["e2e4", "c7c5", "g1f3", "d7d6", "d2d4", "c5d4", "f3d4"],
        ),
        (
            "ruy_lopez",
            None,
            &["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4"],
        ),
        (
            "qgd",
            None,
            &["d2d4", "d7d5", "c2c4", "e7e6", "b1c3", "g8f6"],
        ),
        (
            "middlegame_1",
            Some("r1bq1rk1/ppp2ppp/2n1pn2/3p4/2PP4/2N2NP1/PP2PPBP/R1BQ1RK1 b - - 2 7"),
            &[],
        ),
        (
            "middlegame_2",
            Some("r2q1rk1/pp2bppp/2n1bn2/3pp3/4P3/1NN1B3/PPPBQPPP/R4RK1 w - - 4 10"),
            &[],
        ),
        (
            "tactical_1",
            Some("r1b1kb1r/pppp1ppp/2n2n2/4p2q/2B1P3/3P1N2/PPP2PPP/RNBQ1RK1 w kq - 2 6"),
            &[],
        ),
        (
            "knight_up",
            Some("r4rk1/ppp2ppp/5n2/3p4/3P4/2N2N2/PPP2PPP/R4RK1 w - - 0 12"),
            &[],
        ),
        (
            "rook_endgame",
            Some("8/5pk1/4p1p1/3pP2p/3P1P2/5K2/5R2/2r5 w - - 0 40"),
            &[],
        ),
        (
            "pawn_endgame",
            Some("8/5pk1/4p1p1/3pP3/3P4/5K2/5PP1/8 w - - 0 45"),
            &[],
        ),
    ];

    let logical_cpus = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(2);
    let threads = default_threads(logical_cpus);
    let mut cfg = EngineConfig::new(&sf_path);
    cfg.options = EngineOptions {
        threads,
        hash_mb: 64,
        syzygy_path: None,
        show_wdl: true,
    };

    let engine = EngineHandle::spawn(cfg);
    engine.start().await.expect("start Stockfish 19 benchmark");

    let start_all = Instant::now();
    let mut total_nodes: u64 = 0;

    for (label, fen, moves) in positions {
        let pos_start = Instant::now();
        let res = engine
            .search(
                SearchRequest::new(
                    fen.map(str::to_string),
                    moves.iter().map(|m| (*m).to_string()).collect(),
                    AnalysisProfile::Quick,
                    JobPriority::Batch,
                )
                .with_force_new_game(true),
            )
            .await
            .expect("benchmark search");
        let elapsed_ms = pos_start.elapsed().as_secs_f64() * 1000.0;
        total_nodes = total_nodes.saturating_add(res.nodes);
        println!(
            "bench pos={label} depth={} nodes={} nps={} time_ms={:.1} bestmove={:?}",
            res.depth, res.nodes, res.nps, elapsed_ms, res.bestmove
        );
    }

    let total_secs = start_all.elapsed().as_secs_f64();
    let ms_per_pos = (total_secs * 1000.0) / positions.len() as f64;
    let avg_nps = if total_secs > 0.0 {
        total_nodes as f64 / total_secs
    } else {
        0.0
    };
    println!(
        "BENCHMARK_SUMMARY threads={threads} hash_mb=64 profile=Quick(300k,mpv=2) positions=10 total_ms={:.1} ms_per_pos={:.1} total_nodes={total_nodes} measured_nps={:.0}",
        total_secs * 1000.0,
        ms_per_pos,
        avg_nps
    );
    assert!(total_nodes > 0);

    engine.shutdown().await.expect("shutdown benchmark engine");
}
