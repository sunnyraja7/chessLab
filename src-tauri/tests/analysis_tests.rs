// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for Phase 2.1–2.4 analysis queue, evaluation cache, throttled progress emitter,
//! zero-engine reclassification, and real Stockfish 19 end-to-end game analysis pipeline.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use chesslab_lib::analysis::{
    AnalysisProgress, CacheReuseMode, JobStatus, MoveAlternativesSnapshot, NoopProgressEmitter,
    PipelineControl, PipelineOptions, PipelineOutcome, ProgressEmitter, ProgressStage,
    ThrottledProgressEmitter, build_cache_key_for_position, cancel_job, canonical_full_fen,
    claim_next_job, clear_all_engine_evals, clear_unreferenced_engine_evals, delete_job,
    engine_eval_count, enqueue_batch, enqueue_game, fail_job, get_job, list_queue_jobs,
    lookup_eval, lookup_eval_with_policy, pause_job, queue_summary, reclassify_run,
    recover_interrupted_jobs, resume_job, retry_job, run_analysis_job, store_completed_eval,
    update_job_priority,
};
use chesslab_lib::chess::OpeningBook;
use chesslab_lib::classify::ClassificationConfig;
use chesslab_lib::db::Database;
use chesslab_lib::engine::{
    AnalysisProfile, EngineConfig, EngineHandle, EngineInfo, PvLine, SearchLimit, SearchResult,
    ValidatedPosition, WhiteScore,
};
use chesslab_lib::error::ErrorCode;
use chesslab_lib::explain::MoveExplanation;
use chesslab_lib::pgn::db_import::{ImportItemOutcome, ImportOptions, import_pgn_bytes_into_db};
use chesslab_lib::repertoire::{ColorSide, create_repertoire, play_repertoire_move};
use rusqlite::{Connection, params};

const STOCKFISH_LINUX_PATH: &str =
    "/home/antigravity/chesslab/src-tauri/resources/engine/stockfish-linux-x86-64-universal";
const OPENINGS_DIR: &str = "/home/antigravity/chesslab/src-tauri/resources/openings";

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chesslab-analysis-test-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create test temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn import_single_pgn(db: &Database, pgn: &str, user_color: Option<&str>) -> i64 {
    let opts = ImportOptions {
        fallback_user_color: user_color.map(ToOwned::to_owned),
        ..ImportOptions::default()
    };
    let bytes = pgn.as_bytes().to_vec();
    db.write(move |conn| {
        let report = import_pgn_bytes_into_db(conn, &bytes, &opts)?;
        let game_id = report
            .items
            .into_iter()
            .find_map(|item| match item {
                ImportItemOutcome::Imported { game_id, .. } => Some(game_id),
                _ => None,
            })
            .expect("expected single imported game");
        Ok(game_id)
    })
    .expect("import PGN game")
}

fn read_game_status(conn: &Connection, game_id: i64) -> (String, Option<i64>) {
    conn.query_row(
        "SELECT analysis_status, current_run_id FROM games WHERE id = ?1;",
        params![game_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .expect("read game status")
}

fn fast_test_profile() -> AnalysisProfile {
    AnalysisProfile::Custom {
        limit: SearchLimit::Nodes(20_000),
        multipv: 2,
    }
}

fn synthetic_engine_info() -> EngineInfo {
    EngineInfo {
        id_name: "Stockfish 19".to_string(),
        engine_version: "19".to_string(),
        id_author: Some("the Stockfish developers".to_string()),
        binary_sha256: "0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19"
            .to_string(),
        options: Vec::new(),
        has_threads: true,
        has_hash: true,
        has_multipv: true,
        has_syzygy_path: true,
        has_show_wdl: true,
    }
}

fn synthetic_search_result(
    info: &EngineInfo,
    cache_key: &str,
    position_key: &str,
    cp_white: i32,
    depth: u32,
    nodes: u64,
    first_uci: &str,
) -> SearchResult {
    SearchResult {
        generation: 1,
        position_key: position_key.to_string(),
        cache_key: cache_key.to_string(),
        engine_name: info.id_name.clone(),
        engine_version: info.engine_version.clone(),
        engine_sha256: info.binary_sha256.clone(),
        bestmove: Some(first_uci.to_string()),
        ponder: None,
        lines: vec![PvLine {
            multipv: 1,
            depth,
            seldepth: Some(depth + 2),
            score_white: WhiteScore::cp(cp_white),
            wdl_white: None,
            nodes: Some(nodes),
            nps: Some(500_000),
            time_ms: Some(40),
            tbhits: Some(0),
            pv_uci: vec![first_uci.to_string()],
        }],
        terminal_score_white: None,
        depth,
        seldepth: Some(depth + 2),
        nodes,
        nps: 500_000,
        tbhits: 0,
        time_ms: 40,
        is_terminal: false,
        threads: 1,
        hash_mb: 64,
    }
}

#[derive(Default)]
struct RecordingEmitter {
    events: Vec<AnalysisProgress>,
}

impl ProgressEmitter for RecordingEmitter {
    fn emit(&mut self, event: AnalysisProgress) {
        self.events.push(event);
    }
}

struct PauseOnFirstRunningEmitter {
    control: PipelineControl,
    paused_once: bool,
    events: Vec<AnalysisProgress>,
}

impl ProgressEmitter for PauseOnFirstRunningEmitter {
    fn emit(&mut self, event: AnalysisProgress) {
        if event.stage == ProgressStage::Running && !self.paused_once {
            self.paused_once = true;
            self.control.request_pause();
        }
        self.events.push(event);
    }
}

// ---------------------------------------------------------------------------
// 1. Persistent queue tests
// ---------------------------------------------------------------------------

#[test]
fn queue_enqueue_duplicate_guard_batch_priority_pause_resume_cancel_fail_retry() {
    let temp = TempDir::new("queue-lifecycle");
    let db = Database::open(temp.path()).expect("open temp db");
    let g1 = import_single_pgn(
        &db,
        "[Event \"G1\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n",
        Some("white"),
    );
    let g2 = import_single_pgn(
        &db,
        "[Event \"G2\"]\n[White \"C\"]\n[Black \"D\"]\n[Result \"0-1\"]\n\n1. f3 e5 2. g4 Qh4# 0-1\n",
        Some("white"),
    );

    let profile = fast_test_profile();

    db.write(move |conn| {
        // Single enqueue + duplicate active guard (`one_active_job` partial index).
        let j1 = enqueue_game(conn, g1, profile, 1)?;
        assert_eq!(j1.status, JobStatus::Queued);
        assert_eq!(j1.next_ply, 0);
        assert_eq!(read_game_status(conn, g1), ("queued".to_string(), None));

        let dup_err =
            enqueue_game(conn, g1, profile, 5).expect_err("duplicate active job must fail");
        assert_eq!(dup_err.code, ErrorCode::InvalidInput);
        assert!(dup_err.message.contains("already active"));

        // Batch enqueue skips active g1, enqueues g2, reports missing game 9999 cleanly.
        let batch = enqueue_batch(conn, &[g1, g2, 9999], profile, 2)?;
        assert_eq!(batch.enqueued.len(), 1);
        assert_eq!(batch.enqueued[0].game_id, g2);
        assert_eq!(batch.skipped_active, vec![g1]);
        assert_eq!(batch.failed.len(), 1);
        assert_eq!(batch.failed[0].game_id, 9999);
        assert_eq!(batch.failed[0].error.code, ErrorCode::NotFound);
        let j2_id = batch.enqueued[0].id;

        // Priority update causes j1 (priority 10) to be claimed before j2 (priority 2).
        let j1 = update_job_priority(conn, j1.id, 10)?;
        assert_eq!(j1.priority, 10);
        let listed = list_queue_jobs(conn)?;
        assert_eq!(listed[0].id, j1.id);
        assert_eq!(listed[1].id, j2_id);

        // Claim j1 -> running (attempts = 1).
        let claimed = claim_next_job(conn)?.expect("claim job");
        assert_eq!(claimed.id, j1.id);
        assert_eq!(claimed.status, JobStatus::Running);
        assert_eq!(claimed.attempts, 1);

        // Advance next_ply to 3, pause, and resume preserving next_ply = 3.
        chesslab_lib::analysis::update_job_progress(conn, j1.id, 3)?;
        let paused = pause_job(conn, j1.id)?;
        assert_eq!(paused.status, JobStatus::Paused);
        assert_eq!(paused.next_ply, 3);

        let resumed = resume_job(conn, j1.id)?;
        assert_eq!(resumed.status, JobStatus::Queued);
        assert_eq!(resumed.next_ply, 3);

        // Fail tracking + retry preserves next_ply and cumulative attempts.
        let failed = fail_job(conn, j1.id, "engine exited")?;
        assert_eq!(failed.status, JobStatus::Failed);
        assert_eq!(failed.attempts, 2);
        assert_eq!(failed.last_error.as_deref(), Some("engine exited"));
        assert_eq!(failed.next_ply, 3);
        assert_eq!(read_game_status(conn, g1).0, "failed");

        let retried = retry_job(conn, j1.id)?;
        assert_eq!(retried.status, JobStatus::Queued);
        assert_eq!(retried.next_ply, 3);
        assert_eq!(retried.attempts, 2);
        assert_eq!(read_game_status(conn, g1).0, "queued");

        // Cancel frees up `one_active_job` so the game can be enqueued again.
        let cancelled = cancel_job(conn, j1.id)?;
        assert_eq!(cancelled.status, JobStatus::Cancelled);
        let j1_new = enqueue_game(conn, g1, profile, 0)?;
        assert_ne!(j1_new.id, j1.id);

        // Summary counts match every status.
        let summary = queue_summary(conn)?;
        assert_eq!(summary.queued, 2); // j2, j1_new
        assert_eq!(summary.cancelled, 1); // j1
        assert_eq!(summary.total, 3);

        // Delete removes the job cleanly.
        delete_job(conn, j1_new.id)?;
        assert!(get_job(conn, j1_new.id).is_err());
        assert_eq!(read_game_status(conn, g1).0, "none");

        Ok(())
    })
    .expect("queue lifecycle assertions");
}

#[test]
fn recover_interrupted_jobs_syncs_jobs_runs_and_games_preserving_complete_current_run() {
    let temp = TempDir::new("queue-recovery");
    let db = Database::open(temp.path()).expect("open temp db");
    let g_no_complete = import_single_pgn(
        &db,
        "[Event \"Incomplete\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 *\n",
        Some("white"),
    );
    let g_reanalysis = import_single_pgn(
        &db,
        "[Event \"Reanalysis\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 1-0\n",
        Some("white"),
    );

    let profile = fast_test_profile();
    db.write(move |conn| {
        // Game 1: no complete run, running job at ply 1 + running run.
        let j1 = enqueue_game(conn, g_no_complete, profile, 0)?;
        conn.execute(
            "UPDATE analysis_jobs SET status = 'running', next_ply = 1 WHERE id = ?1;",
            params![j1.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
             VALUES (?1, 'custom', '{}', 'Stockfish 19', 1, 'running', '2026-12-27T00:00:00Z');",
            params![g_no_complete],
        )
        .unwrap();
        let r1 = conn.last_insert_rowid();

        // Game 2: existing complete current run, plus interrupted re-analysis running job/run.
        conn.execute(
            "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at, finished_at) \
             VALUES (?1, 'deep', '{}', 'Stockfish 19', 1, 'complete', '2026-12-26T00:00:00Z', '2026-12-26T00:01:00Z');",
            params![g_reanalysis],
        )
        .unwrap();
        let complete_run_id = conn.last_insert_rowid();
        conn.execute(
            "UPDATE games SET current_run_id = ?1, analysis_status = 'complete' WHERE id = ?2;",
            params![complete_run_id, g_reanalysis],
        )
        .unwrap();
        let j2 = enqueue_game(conn, g_reanalysis, profile, 0)?;
        conn.execute(
            "UPDATE analysis_jobs SET status = 'running', next_ply = 2 WHERE id = ?1;",
            params![j2.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
             VALUES (?1, 'custom', '{}', 'Stockfish 19', 1, 'running', '2026-12-27T00:00:00Z');",
            params![g_reanalysis],
        )
        .unwrap();
        let r2 = conn.last_insert_rowid();

        let rec = recover_interrupted_jobs(conn)?;
        assert_eq!(rec.jobs_requeued, 2);
        assert_eq!(rec.runs_marked_partial, 2);

        let j1_after = get_job(conn, j1.id)?;
        assert_eq!(j1_after.status, JobStatus::Queued);
        assert_eq!(j1_after.next_ply, 1);

        let j2_after = get_job(conn, j2.id)?;
        assert_eq!(j2_after.status, JobStatus::Queued);
        assert_eq!(j2_after.next_ply, 2);

        let (r1_status, r1_fin): (String, Option<String>) = conn
            .query_row(
                "SELECT status, finished_at FROM analysis_runs WHERE id = ?1;",
                params![r1],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(r1_status, "partial");
        assert!(r1_fin.is_none());

        let r2_status: String = conn
            .query_row(
                "SELECT status FROM analysis_runs WHERE id = ?1;",
                params![r2],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(r2_status, "partial");

        assert_eq!(
            read_game_status(conn, g_no_complete),
            ("queued".to_string(), None)
        );
        // Existing complete run MUST stay current during re-analysis.
        assert_eq!(
            read_game_status(conn, g_reanalysis),
            ("complete".to_string(), Some(complete_run_id))
        );
        Ok(())
    })
    .expect("startup recovery assertions");
}

// ---------------------------------------------------------------------------
// 2. Cache tests
// ---------------------------------------------------------------------------

#[test]
fn cache_exact_match_labeled_stronger_reuse_incomplete_rejection_and_safe_clears() {
    let temp = TempDir::new("cache-tests");
    let db = Database::open(temp.path()).expect("open temp db");
    let game_id = import_single_pgn(
        &db,
        "[Event \"Cache\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 *\n",
        Some("white"),
    );

    let info = synthetic_engine_info();
    let validated_start = ValidatedPosition::validate(None, &[], &[]).expect("validate startpos");
    let full_fen = canonical_full_fen(&validated_start);
    let quick = AnalysisProfile::Quick;
    let deep = AnalysisProfile::Deep;

    let (quick_in, quick_key) = build_cache_key_for_position(&validated_start, &info, quick, None);
    let (deep_in, deep_key) = build_cache_key_for_position(&validated_start, &info, deep, None);
    assert_ne!(quick_key, deep_key);

    let unref_validated =
        ValidatedPosition::validate(None, &["e2e4".to_string()], &[]).expect("validate after e4");
    let unref_fen = canonical_full_fen(&unref_validated);
    let (unref_in, unref_key) = build_cache_key_for_position(&unref_validated, &info, quick, None);

    db.write(move |conn| {
        // Incomplete non-terminal search with zero PV lines must be rejected.
        let mut incomplete =
            synthetic_search_result(&info, &quick_key, &validated_start.position_key, 20, 0, 0, "e2e4");
        incomplete.lines.clear();
        let err = store_completed_eval(conn, &full_fen, &quick_in, &incomplete)
            .expect_err("incomplete search must not be cached");
        assert_eq!(err.code, ErrorCode::InvalidInput);

        // Store Deep (stronger) result on startpos and Quick result on e4.
        let deep_res = synthetic_search_result(
            &info,
            &deep_key,
            &validated_start.position_key,
            35,
            18,
            2_000_000,
            "e2e4",
        );
        store_completed_eval(conn, &full_fen, &deep_in, &deep_res)?;

        let unref_res = synthetic_search_result(
            &info,
            &unref_key,
            &unref_validated.position_key,
            30,
            14,
            300_000,
            "e7e5",
        );
        store_completed_eval(conn, &unref_fen, &unref_in, &unref_res)?;
        assert_eq!(engine_eval_count(conn)?, 2);

        // Exact lookup for Deep hits; exact lookup for Quick misses (never mixed silently).
        assert!(lookup_eval(conn, &deep_key)?.is_some());
        assert!(
            lookup_eval_with_policy(conn, &full_fen, &quick_in, CacheReuseMode::ExactOnly)?
                .is_none()
        );

        // Opt-in AllowStrongerLabeled returns the Deep row WITH an explicit label.
        let labeled = lookup_eval_with_policy(
            conn,
            &full_fen,
            &quick_in,
            CacheReuseMode::AllowStrongerLabeled,
        )?
        .expect("stronger labeled reuse");
        assert!(!labeled.is_exact_match);
        assert_eq!(labeled.eval.cache_key, deep_key);
        let label = labeled
            .reused_settings_label
            .expect("must label reused stronger settings");
        assert!(label.contains("nodes 2000000"));
        assert!(label.contains("multipv 3"));

        // Non-zero halfmove_clock refuses stronger labeled reuse to protect repetition semantics.
        let mut nonzero_hm = quick_in.clone();
        nonzero_hm.halfmove_clock = 4;
        assert!(
            lookup_eval_with_policy(
                conn,
                &full_fen,
                &nonzero_hm,
                CacheReuseMode::AllowStrongerLabeled,
            )?
            .is_none()
        );

        // Create a run referencing deep_key inside move_analysis with snapshotted fields.
        conn.execute(
            "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at, finished_at) \
             VALUES (?1, 'deep', '{}', 'Stockfish 19', 1, 'complete', '2026-12-27T00:00:00Z', '2026-12-27T00:01:00Z');",
            params![game_id],
        )
        .unwrap();
        let run_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO move_analysis (run_id, ply, eval_before_key, depth, nodes, alternatives_json, tags_json, classification) \
             VALUES (?1, 1, ?2, 18, 2000000, '[]', '[]', 'best');",
            params![run_id, &deep_key],
        )
        .unwrap();

        // clear_unreferenced_engine_evals removes only unref_key, keeping deep_key.
        let removed_unref = clear_unreferenced_engine_evals(conn)?;
        assert_eq!(removed_unref, 1);
        assert!(lookup_eval(conn, &deep_key)?.is_some());
        assert!(lookup_eval(conn, &unref_key)?.is_none());

        // clear_all_engine_evals deletes ALL cache entries without erasing move_analysis snapshots.
        let removed_all = clear_all_engine_evals(conn)?;
        assert_eq!(removed_all, 1);
        assert_eq!(engine_eval_count(conn)?, 0);

        let (depth, nodes, alts, class): (i64, i64, String, String) = conn
            .query_row(
                "SELECT depth, nodes, alternatives_json, classification \
                 FROM move_analysis WHERE run_id = ?1 AND ply = 1;",
                params![run_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(depth, 18);
        assert_eq!(nodes, 2_000_000);
        assert_eq!(alts, "[]");
        assert_eq!(class, "best");

        Ok(())
    })
    .expect("cache assertions");
}

// ---------------------------------------------------------------------------
// 3. Throttled progress emitter tests (max 4 Hz / >= 250 ms)
// ---------------------------------------------------------------------------

#[test]
fn throttled_progress_emitter_caps_running_updates_at_4hz_and_flushes_transitions() {
    let base = Instant::now();
    let mut throttled = ThrottledProgressEmitter::new(RecordingEmitter::default());

    let make = |stage: ProgressStage, done: usize| AnalysisProgress {
        job_id: 1,
        run_id: Some(1),
        game_id: 1,
        stage,
        profile_label: "Deep".to_string(),
        done_plies: done,
        total_plies: 10,
        position_index: done,
        current_ply: Some(done as u32),
        depth: 12,
        nodes: 20_000,
        nps: 400_000,
        elapsed_ms: 1_000,
        eta_seconds: None,
        cache_hit: false,
        message: None,
    };

    assert!(throttled.emit_at(make(ProgressStage::Starting, 0), base));
    // Running updates inside 250 ms are suppressed.
    assert!(!throttled.emit_at(
        make(ProgressStage::Running, 1),
        base + Duration::from_millis(50)
    ));
    assert!(!throttled.emit_at(
        make(ProgressStage::Running, 2),
        base + Duration::from_millis(249)
    ));
    // Exactly at 250 ms -> forwarded!
    assert!(throttled.emit_at(
        make(ProgressStage::Running, 3),
        base + Duration::from_millis(250)
    ));
    // Inside next 250 ms window -> suppressed!
    assert!(!throttled.emit_at(
        make(ProgressStage::Running, 4),
        base + Duration::from_millis(400)
    ));
    // Transition stage bypasses throttling immediately and resets timer!
    assert!(throttled.emit_at(
        make(ProgressStage::Paused, 4),
        base + Duration::from_millis(410)
    ));
    assert!(!throttled.emit_at(
        make(ProgressStage::Running, 5),
        base + Duration::from_millis(600)
    ));
    assert!(throttled.emit_at(
        make(ProgressStage::Running, 6),
        base + Duration::from_millis(660)
    ));
    assert!(throttled.emit_at(
        make(ProgressStage::Completed, 10),
        base + Duration::from_millis(670)
    ));

    assert_eq!(throttled.emitted_count(), 5);
    assert_eq!(throttled.suppressed_count(), 4);
    let stages: Vec<ProgressStage> = throttled.inner().events.iter().map(|e| e.stage).collect();
    assert_eq!(
        stages,
        vec![
            ProgressStage::Starting,
            ProgressStage::Running,
            ProgressStage::Paused,
            ProgressStage::Running,
            ProgressStage::Completed,
        ]
    );
}

// ---------------------------------------------------------------------------
// 4. Real Stockfish 19 end-to-end game analysis pipeline test
// ---------------------------------------------------------------------------

#[tokio::test]
async fn real_stockfish_19_end_to_end_pipeline_pause_resume_cache_clear_and_reclassify() {
    let sf_path = PathBuf::from(STOCKFISH_LINUX_PATH);
    assert!(
        sf_path.is_file(),
        "real Stockfish 19 binary missing at {}",
        sf_path.display()
    );

    let temp = TempDir::new("sf19-pipeline");
    let db = Arc::new(Database::open(temp.path()).expect("open temp db"));

    // Import Fool's Mate (White owner blunders with 2. g4?? allowing 2... Qh4#)
    // plus a White repertoire covering 1. e4 so repertoire comparison runs and records deviation.
    let fools_mate_pgn = "\
[Event \"Fool's Mate\"]\n\
[White \"Owner\"]\n\
[Black \"Opponent\"]\n\
[Result \"0-1\"]\n\n\
1. f3 e5 2. g4 Qh4# 0-1\n";
    let game_id = import_single_pgn(&db, fools_mate_pgn, Some("white"));

    db.write(move |conn| {
        let rep = create_repertoire(conn, "White Main", ColorSide::White)?;
        play_repertoire_move(
            conn,
            rep.id,
            chesslab_lib::chess::STARTING_FEN,
            "e4",
            true,
            Some("Preferred first move"),
        )?;
        Ok(())
    })
    .expect("seed white repertoire");

    let opening_book = Arc::new(
        OpeningBook::from_dir(Path::new(OPENINGS_DIR)).expect("load CC0 opening book TSVs"),
    );

    let mut cfg = EngineConfig::new(&sf_path);
    cfg.options.threads = 1;
    cfg.options.hash_mb = 32;
    cfg.search_timeout = Duration::from_secs(30);
    let engine = EngineHandle::spawn(cfg);

    let profile = fast_test_profile();
    let job1_id = db
        .write(move |conn| enqueue_game(conn, game_id, profile, 1).map(|j| j.id))
        .expect("enqueue job1");

    let options = PipelineOptions {
        opening_book: Some(opening_book.clone()),
        extract_puzzles: true,
        max_verification_nodes: 200_000,
        ..PipelineOptions::default()
    };

    // 4a. Start run 1 and pause immediately after ply 1 to verify position-granularity resume.
    let control = PipelineControl::new();
    let mut pause_emitter = PauseOnFirstRunningEmitter {
        control: control.clone(),
        paused_once: false,
        events: Vec::new(),
    };
    let paused_summary = run_analysis_job(
        Arc::clone(&db),
        &engine,
        job1_id,
        &options,
        &control,
        &mut pause_emitter,
    )
    .await
    .expect("run1 paused cleanly");
    assert_eq!(paused_summary.outcome, PipelineOutcome::Paused);
    assert!(
        (1..4).contains(&paused_summary.processed_plies),
        "expected partial progress before pause (throttled at 4 Hz), got {}",
        paused_summary.processed_plies
    );
    assert_eq!(paused_summary.total_plies, 4);
    assert!(
        pause_emitter
            .events
            .iter()
            .any(|e| e.stage == ProgressStage::Starting)
    );
    assert!(
        pause_emitter
            .events
            .iter()
            .any(|e| e.stage == ProgressStage::Paused)
    );

    let paused_ply = paused_summary.processed_plies;
    db.read(move |conn| {
        let j = get_job(conn, job1_id)?;
        assert_eq!(j.status, JobStatus::Paused);
        assert_eq!(j.next_ply, paused_ply);
        assert_eq!(
            read_game_status(conn, game_id),
            ("queued".to_string(), None)
        );
        Ok(())
    })
    .expect("verify paused state");

    // 4b. Resume job 1 to completion.
    db.write(move |conn| resume_job(conn, job1_id).map(|_| ()))
        .expect("resume job1");
    control.reset();
    let mut emitter1 = RecordingEmitter::default();
    let run1 = run_analysis_job(
        Arc::clone(&db),
        &engine,
        job1_id,
        &options,
        &control,
        &mut emitter1,
    )
    .await
    .expect("run1 complete");

    assert_eq!(run1.outcome, PipelineOutcome::Completed);
    assert_eq!(run1.processed_plies, 4);
    assert_eq!(run1.total_plies, 4);
    assert!(paused_summary.engine_searches + run1.engine_searches >= 3);
    assert!(run1.repertoire_compared);
    assert!(run1.white_accuracy.is_some());
    assert!(run1.white_acpl.is_some());
    assert!(
        emitter1
            .events
            .iter()
            .any(|e| e.stage == ProgressStage::Completed)
    );

    // Verify DB records: engine_evals, analysis_runs, move_analysis snapshots, motifs,
    // explanation_json, repertoire_deviation_json, games.current_run_id, and puzzles!
    let (cached_before_clear, ply3_class_before, ply3_exp_json, ply3_depth, ply3_nodes) = db
        .read(move |conn| {
            let eval_count = engine_eval_count(conn)?;
            assert!(eval_count >= 3, "expected cached engine_evals, got {eval_count}");

            let (game_status, current_run_id) = read_game_status(conn, game_id);
            assert_eq!(game_status, "complete");
            assert_eq!(current_run_id, Some(run1.run_id));

            let (run_status, rep_dev, finished_at): (String, Option<String>, Option<String>) = conn
                .query_row(
                    "SELECT status, repertoire_deviation_json, finished_at \
                     FROM analysis_runs WHERE id = ?1;",
                    params![run1.run_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(run_status, "complete");
            assert!(finished_at.is_some());
            let rep_dev_str = rep_dev.expect("repertoire_deviation_json populated");
            assert!(rep_dev_str.contains("\"deviated_by\":\"owner\""));

            let ma_count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM move_analysis WHERE run_id = ?1;",
                    params![run1.run_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(ma_count, 4);

            // Ply 3 = White's 2. g4?? allowing 2... Qh4#
            let (class3, tags3, exp3, depth3, nodes3, alts3): (
                String,
                String,
                Option<String>,
                i64,
                i64,
                String,
            ) = conn
                .query_row(
                    "SELECT classification, tags_json, explanation_json, depth, nodes, alternatives_json \
                     FROM move_analysis WHERE run_id = ?1 AND ply = 3;",
                    params![run1.run_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .unwrap();
            assert!(tags3.contains("allowed_mate"), "tags3={tags3}");
            let exp_raw = exp3.expect("2. g4?? must produce a 7-part explanation");
            let parsed_exp: MoveExplanation =
                serde_json::from_str(&exp_raw).expect("valid MoveExplanation JSON");
            assert!(!parsed_exp.played.is_empty());
            assert!(!parsed_exp.recommended.is_empty());
            assert!(!parsed_exp.why_weaker.is_empty());
            assert!(!parsed_exp.opponent_line_san.is_empty());
            assert!(!parsed_exp.missed_idea.is_empty());
            assert!(!parsed_exp.position_change.is_empty());
            assert!(!parsed_exp.lesson.is_empty());
            assert!(depth3 > 0);
            assert!(nodes3 > 0);
            let snap: MoveAlternativesSnapshot =
                serde_json::from_str(&alts3).expect("valid MoveAlternativesSnapshot JSON");
            assert!(!snap.lines.is_empty());

            let motif_count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM motifs WHERE run_id = ?1 AND ply = 3 AND direction = 'allowed';",
                    params![run1.run_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(motif_count >= 1, "expected allowed motif on 2. g4??");

            Ok((eval_count, class3, exp_raw, depth3, nodes3))
        })
        .expect("verify run1 DB state");

    // 4c. Second run (re-analysis) hits cache AND keeps old current_run_id until completion!
    let job2_id = db
        .write(move |conn| enqueue_game(conn, game_id, profile, 1).map(|j| j.id))
        .expect("enqueue job2");
    let options_no_puzzles = PipelineOptions {
        opening_book: Some(opening_book),
        extract_puzzles: false,
        ..PipelineOptions::default()
    };
    let control2 = PipelineControl::new();
    // Request pause up front because 4 cached plies can finish inside one 250 ms throttle window.
    control2.request_pause();
    let mut pause2 = RecordingEmitter::default();
    let run2_paused = run_analysis_job(
        Arc::clone(&db),
        &engine,
        job2_id,
        &options_no_puzzles,
        &control2,
        &mut pause2,
    )
    .await
    .expect("run2 paused");
    assert_eq!(run2_paused.outcome, PipelineOutcome::Paused);
    assert_ne!(run2_paused.run_id, run1.run_id);

    // Old run MUST stay current while new run is paused/partial!
    db.read(move |conn| {
        assert_eq!(
            read_game_status(conn, game_id),
            ("complete".to_string(), Some(run1.run_id))
        );
        Ok(())
    })
    .expect("old run stays current during paused re-analysis");

    db.write(move |conn| resume_job(conn, job2_id).map(|_| ()))
        .expect("resume job2");
    control2.reset();
    let mut emitter2 = NoopProgressEmitter;
    let run2 = run_analysis_job(
        Arc::clone(&db),
        &engine,
        job2_id,
        &options_no_puzzles,
        &control2,
        &mut emitter2,
    )
    .await
    .expect("run2 complete");
    assert_eq!(run2.outcome, PipelineOutcome::Completed);
    assert_eq!(
        run2.engine_searches, 0,
        "expected 100% cache hit on resumed re-analysis"
    );
    assert!(run2.cache_hits >= 3);
    assert_ne!(run2.run_id, run1.run_id);

    db.read(move |conn| {
        assert_eq!(
            read_game_status(conn, game_id),
            ("complete".to_string(), Some(run2.run_id))
        );
        Ok(())
    })
    .expect("current_run_id atomically swapped on completion");

    // 4d. Clear ALL engine_evals and confirm move_analysis snapshots survive intact.
    let cleared = db
        .write(|conn| clear_all_engine_evals(conn))
        .expect("clear all engine_evals");
    assert_eq!(cleared, cached_before_clear);

    db.read(move |conn| {
        assert_eq!(engine_eval_count(conn)?, 0);
        let (class3, exp3, depth3, nodes3): (String, String, i64, i64) = conn
            .query_row(
                "SELECT classification, explanation_json, depth, nodes \
                 FROM move_analysis WHERE run_id = ?1 AND ply = 3;",
                params![run1.run_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(class3, ply3_class_before);
        assert_eq!(exp3, ply3_exp_json);
        assert_eq!(depth3, ply3_depth);
        assert_eq!(nodes3, ply3_nodes);
        Ok(())
    })
    .expect("snapshots survive clear_all_engine_evals");

    // 4e. Shut down Stockfish cleanly, then run zero-engine `reclassify_run` from snapshots!
    engine.shutdown().await.expect("shutdown stockfish cleanly");

    let strict_cfg = ClassificationConfig {
        classifier_version: 2,
        best_max_loss: 0.0,
        excellent_max_loss: 0.001,
        good_max_loss: 0.005,
        inaccuracy_max_loss: 0.01,
        mistake_max_loss: 0.02,
        ..ClassificationConfig::default()
    };

    let reclass = db
        .write(move |conn| reclassify_run(conn, run1.run_id, &strict_cfg))
        .expect("reclassify run without engine or cache");
    assert_eq!(reclass.run_id, run1.run_id);
    assert_eq!(reclass.classifier_version, 2);
    assert_eq!(reclass.moves_reclassified, 4);

    db.read(move |conn| {
        let ver: i64 = conn
            .query_row(
                "SELECT classifier_version FROM analysis_runs WHERE id = ?1;",
                params![run1.run_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ver, 2);
        // engine_evals must still be 0 (reclassify never calls Stockfish).
        assert_eq!(engine_eval_count(conn)?, 0);
        Ok(())
    })
    .expect("verify reclassified version with empty cache");
}

#[tokio::test]
async fn real_stockfish_19_short_miniature_covers_book_motifs_and_puzzles() {
    let sf_path = PathBuf::from(STOCKFISH_LINUX_PATH);
    let temp = TempDir::new("sf19-miniature");
    let db = Arc::new(Database::open(temp.path()).expect("open temp db"));

    // 6-move miniature with opening book moves, a hanging/blundered piece, and mate/tactic.
    let pgn = "\
[Event \"Miniature\"]\n\
[White \"Owner\"]\n\
[Black \"Opponent\"]\n\
[Result \"1-0\"]\n\n\
1. e4 e5 2. Nf3 Nc6 3. Bc4 h6 4. Nc3 Nf6 5. d3 Bc5 6. O-O Ng4 1-0\n";
    let game_id = import_single_pgn(&db, pgn, Some("white"));
    let opening_book =
        Arc::new(OpeningBook::from_dir(Path::new(OPENINGS_DIR)).expect("load opening book"));

    let mut cfg = EngineConfig::new(&sf_path);
    cfg.options.threads = 1;
    cfg.options.hash_mb = 32;
    cfg.search_timeout = Duration::from_secs(30);
    let engine = EngineHandle::spawn(cfg);

    let job_id = db
        .write(move |conn| enqueue_game(conn, game_id, fast_test_profile(), 0).map(|j| j.id))
        .expect("enqueue miniature");

    let options = PipelineOptions {
        opening_book: Some(opening_book),
        extract_puzzles: true,
        max_verification_nodes: 80_000,
        ..PipelineOptions::default()
    };
    let control = PipelineControl::new();
    let mut emitter = NoopProgressEmitter;
    let summary = run_analysis_job(
        Arc::clone(&db),
        &engine,
        job_id,
        &options,
        &control,
        &mut emitter,
    )
    .await
    .expect("miniature analysis complete");

    engine.shutdown().await.expect("shutdown engine");

    assert_eq!(summary.outcome, PipelineOutcome::Completed);
    assert_eq!(summary.processed_plies, 12);
    assert_eq!(summary.total_plies, 12);
    assert!(summary.engine_searches >= 12);

    db.read(move |conn| {
        let book_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM move_analysis WHERE run_id = ?1 AND classification = 'book';",
                params![summary.run_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(book_count >= 1, "expected Italian Game opening book moves, got {book_count}");

        let phase_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM move_analysis WHERE run_id = ?1 AND phase IN ('opening','middlegame','endgame');",
                params![summary.run_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(phase_count, 12);

        // Verify phases are strictly non-decreasing (opening <= middlegame <= endgame).
        let mut stmt = conn
            .prepare("SELECT phase FROM move_analysis WHERE run_id = ?1 ORDER BY ply ASC;")
            .unwrap();
        let phases: Vec<u8> = stmt
            .query_map(params![summary.run_id], |r| {
                let s: String = r.get(0)?;
                Ok(match s.as_str() {
                    "opening" => 0,
                    "middlegame" => 1,
                    "endgame" => 2,
                    _ => 99,
                })
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        for pair in phases.windows(2) {
            assert!(pair[0] <= pair[1], "phases must be monotonic: {phases:?}");
        }

        // Verify no dangling current_run_id.
        let (status, cur) = read_game_status(conn, game_id);
        assert_eq!(status, "complete");
        assert_eq!(cur, Some(summary.run_id));
        Ok(())
    })
    .expect("verify miniature analysis results");
}
