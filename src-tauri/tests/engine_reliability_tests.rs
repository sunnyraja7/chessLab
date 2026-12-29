// SPDX-License-Identifier: GPL-3.0-or-later

//! Engine & analysis-profile reliability regression tests:
//! - Resettable silence watchdog (long searches emitting `info` do not time out)
//! - True silence triggers kill, restart, and one automatic retry
//! - `retry_job` clears `last_error` and preserves `next_ply`
//! - Safe `Threads` / `Hash` defaults & clamping + partial `Reconfigure` preserves unset options
//! - Measured ETA is `None` before ply 1 finishes and strictly derived from measured speed after
//! - `cancel_interactive` leaves batch jobs running; `cancel_batch` stops batch jobs promptly

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use chesslab_lib::analysis::progress::compute_measured_eta_seconds;
use chesslab_lib::analysis::queue::{
    JobStatus, cancel_job, clear_finished_jobs, clear_queue_jobs, enqueue_game, fail_job,
    format_error_with_recovery, list_queue_jobs, mark_job_running, retry_job, update_job_progress,
};
use chesslab_lib::db::Database;
use chesslab_lib::engine::AnalysisProfile;
use chesslab_lib::engine::config::{
    DEFAULT_FALLBACK_RAM_MB, MAX_SAFE_DESKTOP_HASH_MB, clamp_safe_hash_mb, clamp_safe_threads,
    default_hash_mb, default_threads,
};
use chesslab_lib::error::{AppError, ErrorCode};
use chesslab_lib::pgn::db_import::{ImportItemOutcome, ImportOptions, import_pgn_bytes_into_db};

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "chesslab-engine-rel-{label}-{}-{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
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

fn import_sample_game(db: &Database) -> i64 {
    let pgn = "\
[Event \"Reliability\"]\n\
[White \"Owner\"]\n\
[Black \"Opponent\"]\n\
[Result \"1-0\"]\n\n\
1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 1-0\n";
    let opts = ImportOptions {
        fallback_user_color: Some("white".to_string()),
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
            .expect("single imported game");
        Ok(game_id)
    })
    .expect("import sample game")
}

#[test]
fn retry_job_clears_last_error_and_preserves_next_ply() {
    let temp = TempDir::new("retry-job");
    let db = Database::open(temp.path()).expect("open temp db");
    let game_id = import_sample_game(&db);

    let (job_id, failed, retried) = db
        .write(move |conn| {
            let queued = enqueue_game(conn, game_id, AnalysisProfile::Quick, 0)?;
            let _ = mark_job_running(conn, queued.id)?;
            update_job_progress(conn, queued.id, 4)?;
            let failed = fail_job(
                conn,
                queued.id,
                "Engine stalled. Next step: Retry analysis.",
            )?;
            let retried = retry_job(conn, queued.id)?;
            Ok((queued.id, failed, retried))
        })
        .expect("queue fail retry flow");

    assert_eq!(failed.id, job_id);
    assert_eq!(failed.status, JobStatus::Failed);
    assert_eq!(failed.next_ply, 4);
    assert!(failed.last_error.is_some());

    assert_eq!(retried.status, JobStatus::Queued);
    assert_eq!(retried.next_ply, 4);
    assert_eq!(retried.attempts, 1);
    assert_eq!(retried.last_error, None);
}

#[test]
fn safe_threads_and_hash_clamping_and_defaults() {
    assert_eq!(default_threads(1), 1);
    assert_eq!(default_threads(2), 1);
    assert_eq!(default_threads(8), 4);
    assert_eq!(default_threads(16), 8);

    assert_eq!(clamp_safe_threads(0, 8), 1);
    assert_eq!(clamp_safe_threads(1, 1), 1);
    assert_eq!(clamp_safe_threads(8, 8), 7);
    assert_eq!(clamp_safe_threads(64, 8), 7);
    assert_eq!(clamp_safe_threads(4, 2), 1);

    assert_eq!(default_hash_mb(DEFAULT_FALLBACK_RAM_MB), 256);
    assert_eq!(default_hash_mb(512), 64);
    assert_eq!(default_hash_mb(65_536), 1_024);

    assert_eq!(clamp_safe_hash_mb(1, MAX_SAFE_DESKTOP_HASH_MB), 16);
    assert_eq!(clamp_safe_hash_mb(512, MAX_SAFE_DESKTOP_HASH_MB), 512);
    assert_eq!(clamp_safe_hash_mb(16_384, MAX_SAFE_DESKTOP_HASH_MB), 2_048);
    assert_eq!(clamp_safe_hash_mb(4, 8), 4);
}

#[test]
fn measured_eta_is_none_before_first_ply_and_derived_after() {
    assert_eq!(compute_measured_eta_seconds(0, 10, 0), None);
    assert_eq!(compute_measured_eta_seconds(0, 10, 5_000), None);
    assert_eq!(compute_measured_eta_seconds(2, 10, 0), None);
    assert_eq!(compute_measured_eta_seconds(10, 10, 5_000), None);
    assert_eq!(compute_measured_eta_seconds(12, 10, 5_000), None);

    // 2 plies took 4000 ms -> 2000 ms/ply; 8 remaining -> 16 s.
    assert_eq!(compute_measured_eta_seconds(2, 10, 4_000), Some(16));
    // 1 ply took 1500 ms; 3 remaining -> 4500 ms -> ceil 5 s.
    assert_eq!(compute_measured_eta_seconds(1, 4, 1_500), Some(5));
}

#[test]
fn format_error_with_recovery_includes_reason_and_next_step() {
    let err = AppError::with_default_recovery(
        ErrorCode::EngineTimeout,
        "Engine stopped producing output.",
        Some("stall"),
    );
    let formatted = format_error_with_recovery(&err);
    assert!(formatted.contains("Engine stopped producing output."));
    assert!(formatted.contains("Next step:"));
    assert!(formatted.contains(&err.recovery));

    let already = AppError::new(
        ErrorCode::EngineTimeout,
        "Timed out. Check settings.",
        None::<String>,
        "Check settings.",
    );
    let dedup = format_error_with_recovery(&already);
    assert_eq!(dedup, "Timed out. Check settings.");
}

#[test]
fn clear_finished_jobs_removes_only_done_and_cancelled_and_preserves_games() {
    let dir = TempDir::new("clear-finished");
    let db = Database::open(dir.path()).expect("open temp db");
    let pgn = concat!(
        "[Event \"Test\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0\n\n",
        "[Event \"Test2\"]\n[White \"C\"]\n[Black \"D\"]\n[Result \"0-1\"]\n\n1. d4 d5 0-1\n\n",
        "[Event \"Test3\"]\n[White \"E\"]\n[Black \"F\"]\n[Result \"1/2-1/2\"]\n\n1. c4 e5 1/2-1/2\n"
    )
    .as_bytes();
    let ids: Vec<i64> = db
        .write(|conn| {
            let report = import_pgn_bytes_into_db(conn, pgn, &ImportOptions::default())?;
            Ok(report
                .items
                .into_iter()
                .filter_map(|item| match item {
                    ImportItemOutcome::Imported { game_id, .. } => Some(game_id),
                    _ => None,
                })
                .collect())
        })
        .expect("import 3 games");
    assert_eq!(ids.len(), 3);

    let (removed, remaining_jobs, game_count) = db
        .write(move |conn| {
            let j_cancel = enqueue_game(conn, ids[0], AnalysisProfile::Quick, 0)?;
            let _ = cancel_job(conn, j_cancel.id)?;

            let j_done = enqueue_game(conn, ids[1], AnalysisProfile::Quick, 0)?;
            let _ = mark_job_running(conn, j_done.id)?;
            conn.execute(
                "UPDATE analysis_jobs SET status = 'done' WHERE id = ?1;",
                [j_done.id],
            )
            .expect("mark done");

            let _j_queued = enqueue_game(conn, ids[2], AnalysisProfile::Quick, 0)?;

            let removed = clear_finished_jobs(conn)?;
            let remaining = list_queue_jobs(conn)?;
            let games: i64 = conn
                .query_row("SELECT COUNT(*) FROM games;", [], |r| r.get(0))
                .expect("count games");
            Ok((removed, remaining, games))
        })
        .expect("clear finished jobs");

    assert_eq!(removed, 2);
    assert_eq!(remaining_jobs.len(), 1);
    assert_eq!(remaining_jobs[0].status, JobStatus::Queued);
    assert_eq!(game_count, 3);
}

#[test]
fn clear_queue_jobs_supports_cancelled_only_and_optional_delete_analysis() {
    let dir = TempDir::new("clear-queue-modes");
    let db = Database::open(dir.path()).expect("open temp db");
    let pgn = concat!(
        "[Event \"M1\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0\n\n",
        "[Event \"M2\"]\n[White \"C\"]\n[Black \"D\"]\n[Result \"0-1\"]\n\n1. d4 d5 0-1\n"
    )
    .as_bytes();
    let ids: Vec<i64> = db
        .write(|conn| {
            let report = import_pgn_bytes_into_db(conn, pgn, &ImportOptions::default())?;
            Ok(report
                .items
                .into_iter()
                .filter_map(|item| match item {
                    ImportItemOutcome::Imported { game_id, .. } => Some(game_id),
                    _ => None,
                })
                .collect())
        })
        .expect("import 2 games");

    let (rem_cancelled, rem_done, runs_left, status_after, games_left) = db
        .write(move |conn| {
            let j_c = enqueue_game(conn, ids[0], AnalysisProfile::Quick, 0)?;
            let _ = cancel_job(conn, j_c.id)?;

            let j_d = enqueue_game(conn, ids[1], AnalysisProfile::Quick, 0)?;
            let _ = mark_job_running(conn, j_d.id)?;
            conn.execute(
                "UPDATE analysis_jobs SET status = 'done' WHERE id = ?1;",
                [j_d.id],
            )
            .expect("mark done");
            conn.execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, \
                 classifier_version, status, started_at) VALUES (?1, 'quick', '{}', \
                 'Stockfish 19', 1, 'complete', '2026-12-30T00:00:00Z');",
                [ids[1]],
            )
            .expect("insert run");

            let rem_cancelled = clear_queue_jobs(conn, "cancelled", false)?;
            let rem_done = clear_queue_jobs(conn, "done", true)?;
            let runs_left: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM analysis_runs WHERE game_id = ?1;",
                    [ids[1]],
                    |r| r.get(0),
                )
                .expect("count runs");
            let status_after: String = conn
                .query_row(
                    "SELECT analysis_status FROM games WHERE id = ?1;",
                    [ids[1]],
                    |r| r.get(0),
                )
                .expect("read game status");
            let games_left: i64 = conn
                .query_row("SELECT COUNT(*) FROM games;", [], |r| r.get(0))
                .expect("count games");
            Ok((rem_cancelled, rem_done, runs_left, status_after, games_left))
        })
        .expect("run clear modes");

    assert_eq!(rem_cancelled, 1);
    assert_eq!(rem_done, 1);
    assert_eq!(runs_left, 0);
    assert_eq!(status_after, "none");
    assert_eq!(games_left, 2);
}

#[cfg(unix)]
mod unix_fake_engine_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use chesslab_lib::engine::{
        AnalysisProfile, EngineConfig, EngineHandle, JobPriority, SearchLimit, SearchOutcome,
        SearchRequest,
    };

    fn write_exec_script(dir: &TempDir, name: &str, body: &str) -> PathBuf {
        let path = dir.path().join(name);
        fs::write(&path, body).expect("write fake engine script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod +x");
        path
    }

    #[tokio::test]
    async fn silence_watchdog_resets_on_periodic_info_output() {
        let dir = TempDir::new("watchdog-reset");
        let script = write_exec_script(
            &dir,
            "fake_slow_info.sh",
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    uci)
      echo "id name SlowChatty 1.0"
      echo "option name Threads type spin default 1 min 1 max 4"
      echo "option name Hash type spin default 16 min 1 max 256"
      echo "option name MultiPV type spin default 1 min 1 max 4"
      echo "uciok"
      ;;
    isready)
      echo "readyok"
      ;;
    go*)
      for d in 1 2 3 4; do
        sleep 0.12
        echo "info depth $d multipv 1 score cp 20 nodes $((d*100)) nps 1000 time $((d*120)) pv e2e4"
      done
      echo "bestmove e2e4"
      ;;
    quit)
      exit 0
      ;;
  esac
done
"#,
        );

        let mut cfg = EngineConfig::new(script);
        // Total runtime ~480 ms exceeds the 250 ms silence watchdog, but info arrives every 120 ms.
        cfg.search_stall_timeout = Duration::from_millis(250);
        cfg.stop_grace_timeout = Duration::from_millis(150);
        let engine = EngineHandle::spawn(cfg);

        let res = engine
            .search(SearchRequest::new(
                None,
                vec![],
                AnalysisProfile::Custom {
                    limit: SearchLimit::Nodes(400),
                    multipv: 1,
                },
                JobPriority::Batch,
            ))
            .await
            .expect("slow search emitting periodic info must not time out");
        assert_eq!(res.bestmove.as_deref(), Some("e2e4"));
        assert_eq!(res.depth, 4);

        engine.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn true_silence_triggers_kill_restart_and_retry_once() {
        let dir = TempDir::new("watchdog-retry");
        let count_file = dir.path().join("count.txt");
        let pids_file = dir.path().join("pids.txt");
        let script_body = format!(
            r#"#!/bin/sh
COUNT_FILE="{count_path}"
PIDS_FILE="{pids_path}"
echo "$$" >> "$PIDS_FILE"
while IFS= read -r line; do
  case "$line" in
    uci)
      echo "id name SilentOnce 1.0"
      echo "option name Threads type spin default 1 min 1 max 4"
      echo "option name Hash type spin default 16 min 1 max 256"
      echo "option name MultiPV type spin default 1 min 1 max 4"
      echo "uciok"
      ;;
    isready)
      echo "readyok"
      ;;
    go*)
      c=0
      if [ -f "$COUNT_FILE" ]; then
        c=$(cat "$COUNT_FILE")
      fi
      c=$((c + 1))
      echo "$c" > "$COUNT_FILE"
      if [ "$c" -eq 1 ]; then
        sleep 10
      else
        echo "info depth 3 multipv 1 score cp 30 nodes 300 nps 3000 time 10 pv e2e4"
        echo "bestmove e2e4"
      fi
      ;;
    quit)
      exit 0
      ;;
  esac
done
"#,
            count_path = count_file.display(),
            pids_path = pids_file.display()
        );
        let script = write_exec_script(&dir, "fake_silent_once.sh", &script_body);

        let mut cfg = EngineConfig::new(script);
        cfg.search_stall_timeout = Duration::from_millis(180);
        cfg.stop_grace_timeout = Duration::from_millis(100);
        cfg.max_job_attempts = 2;
        let engine = EngineHandle::spawn(cfg);

        let res = engine
            .search(SearchRequest::new(
                None,
                vec![],
                AnalysisProfile::Custom {
                    limit: SearchLimit::Nodes(300),
                    multipv: 1,
                },
                JobPriority::Batch,
            ))
            .await
            .expect("single stall must kill, restart, retry once, and succeed");
        assert_eq!(res.bestmove.as_deref(), Some("e2e4"));

        let pids_text = fs::read_to_string(&pids_file).expect("read pids file");
        let pid_count = pids_text.lines().filter(|l| !l.trim().is_empty()).count();
        assert_eq!(pid_count, 2, "must spawn a fresh engine PID on stall retry");

        engine.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn reconfigure_partial_preserves_unset_options() {
        let dir = TempDir::new("partial-reconfig");
        let script = write_exec_script(
            &dir,
            "fake_options.sh",
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    uci)
      echo "id name OptionEcho 1.0"
      echo "option name Threads type spin default 1 min 1 max 8"
      echo "option name Hash type spin default 64 min 1 max 1024"
      echo "option name MultiPV type spin default 1 min 1 max 4"
      echo "option name SyzygyPath type string default <empty>"
      echo "option name UCI_ShowWDL type check default true"
      echo "uciok"
      ;;
    isready)
      echo "readyok"
      ;;
    quit)
      exit 0
      ;;
  esac
done
"#,
        );

        let cfg = EngineConfig::new(script);
        let engine = EngineHandle::spawn(cfg);
        engine.start().await.expect("start");

        let after_first = engine
            .reconfigure_partial(Some(3), Some(128), None, Some(false))
            .await
            .expect("first partial reconfigure");
        assert_eq!(after_first.threads, 3);
        assert_eq!(after_first.hash_mb, 128);
        assert!(!after_first.show_wdl);

        let after_second = engine
            .reconfigure_partial(Some(2), None, None, None)
            .await
            .expect("second partial reconfigure");
        assert_eq!(after_second.threads, 2);
        assert_eq!(after_second.hash_mb, 128);
        assert!(!after_second.show_wdl);

        let current = engine.current_options().await.expect("current options");
        assert_eq!(current, after_second);

        engine.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn cancel_interactive_does_not_abort_batch_search() {
        let dir = TempDir::new("cancel-inter");
        let script = write_exec_script(
            &dir,
            "fake_batch_slow.sh",
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    uci)
      echo "id name BatchKeep 1.0"
      echo "option name Threads type spin default 1 min 1 max 4"
      echo "option name Hash type spin default 16 min 1 max 256"
      echo "option name MultiPV type spin default 1 min 1 max 4"
      echo "uciok"
      ;;
    isready)
      echo "readyok"
      ;;
    go*)
      sleep 0.25
      echo "info depth 2 multipv 1 score cp 15 nodes 200 nps 800 time 250 pv e2e4"
      echo "bestmove e2e4"
      ;;
    quit)
      exit 0
      ;;
  esac
done
"#,
        );

        let cfg = EngineConfig::new(script);
        let engine = EngineHandle::spawn(cfg);
        engine.start().await.expect("start");

        let batch_ticket = engine
            .submit(SearchRequest::new(
                None,
                vec![],
                AnalysisProfile::Quick,
                JobPriority::Batch,
            ))
            .await
            .expect("submit batch");

        tokio::time::sleep(Duration::from_millis(50)).await;
        let cancelled = engine
            .cancel_interactive()
            .await
            .expect("cancel interactive");
        assert_eq!(cancelled, 0);

        let outcome = batch_ticket.wait().await.expect("batch wait");
        assert!(matches!(outcome, SearchOutcome::Completed(_)));

        engine.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn cancel_batch_stops_running_batch_search_promptly() {
        let dir = TempDir::new("cancel-batch");
        let script = write_exec_script(
            &dir,
            "fake_batch_stop.sh",
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    uci)
      echo "id name BatchStop 1.0"
      echo "option name Threads type spin default 1 min 1 max 4"
      echo "option name Hash type spin default 16 min 1 max 256"
      echo "option name MultiPV type spin default 1 min 1 max 4"
      echo "uciok"
      ;;
    isready)
      echo "readyok"
      ;;
    go*)
      echo "info depth 1 multipv 1 score cp 10 nodes 50 nps 500 time 10 pv e2e4"
      ;;
    stop)
      echo "bestmove e2e4"
      ;;
    quit)
      exit 0
      ;;
  esac
done
"#,
        );

        let mut cfg = EngineConfig::new(script);
        cfg.search_stall_timeout = Duration::from_secs(10);
        let engine = EngineHandle::spawn(cfg);
        engine.start().await.expect("start");

        let batch_ticket = engine
            .submit(SearchRequest::new(
                None,
                vec![],
                AnalysisProfile::Maximum,
                JobPriority::Batch,
            ))
            .await
            .expect("submit batch");

        tokio::time::sleep(Duration::from_millis(50)).await;
        let cancelled = engine.cancel_batch().await.expect("cancel batch");
        assert_eq!(cancelled, 1);

        let outcome = tokio::time::timeout(Duration::from_secs(2), batch_ticket.wait())
            .await
            .expect("cancel_batch must stop promptly")
            .expect("batch wait ok");
        assert_eq!(outcome, SearchOutcome::Cancelled);

        engine.shutdown().await.expect("shutdown");
    }
}
