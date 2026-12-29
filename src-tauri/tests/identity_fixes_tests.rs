// SPDX-License-Identifier: GPL-3.0-or-later

//! Regression tests covering all 6 fixes requested after live Chess.com import:
//! 1/2. Case-insensitive identity re-matching across existing games, stats recompute,
//!      and missing puzzle creation from stored analysis (no re-import needed).
//! 3.   Opening names populated from bundled CC0 OpeningBook (even without `[Opening]` tag)
//!      and Library accuracy (`owner_accuracy`, plus `white_accuracy`/`black_accuracy`).
//! 4.   Dashboard `recent_games` includes imported games even when `user_color` is NULL.
//! 5/6. Queue cancellation & engine preemption requeue jobs instead of marking them failed,
//!      plus legacy Job #6 recovery.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use chesslab_lib::analysis::{
    MoveAlternativesSnapshot, enqueue_game, get_job, mark_job_running, requeue_job_after_cancel,
};
use chesslab_lib::chess::OpeningBook;
use chesslab_lib::db::Database;
use chesslab_lib::engine::{AnalysisProfile, PvLine, WhiteScore};
use chesslab_lib::library::{
    GameQuery, LEGACY_CANCELLED_ERROR_MSG, backfill_missing_opening_names, create_identity,
    delete_identity, query_games, rematch_all_games_and_sync_puzzles,
    requeue_cancelled_failed_jobs, update_identity,
};
use chesslab_lib::pgn::{ImportOptions, import_pgn_bytes_into_db_with_book};
use chesslab_lib::stats::{StatsFilter, dashboard_stats};
use rusqlite::params;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "chesslab-identity-fixes-{label}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load_bundled_book() -> OpeningBook {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/openings");
    OpeningBook::from_dir(&dir).expect("load bundled opening book")
}

const CHESSCOM_C25_NO_OPENING_TAG: &str = "\
[Event \"Live Chess\"]
[Site \"Chess.com\"]
[Date \"2026.12.29\"]
[White \"4roti\"]
[Black \"DefensibleComp\"]
[Result \"1-0\"]
[TimeControl \"600\"]
[ECO \"C25\"]
[Link \"https://www.chess.com/game/live/191156259910\"]

1. e4 e5 2. Nc3 Nf6 3. Nf3 Nc6 4. Bb5 1-0
";

const CHESSCOM_C20_NO_OPENING_TAG: &str = "\
[Event \"Live Chess\"]
[Site \"Chess.com\"]
[Date \"2026.12.29\"]
[White \"4roti\"]
[Black \"Imchassxxs\"]
[Result \"0-1\"]
[TimeControl \"600\"]
[ECO \"C20\"]
[Link \"https://www.chess.com/game/live/191158253230\"]

1. e4 e5 2. Ke2 Nf6 3. Ke1 Nxe4 0-1
";

#[test]
fn identity_rematch_updates_existing_games_stats_and_creates_unique_puzzles() {
    let tmp = TempDir::new("rematch-puzzles");
    let db = Database::open(&tmp.0).expect("open db");
    let book = load_bundled_book();

    let (g1_id, g2_id) = db
        .write(move |conn| {
            let r1 = import_pgn_bytes_into_db_with_book(
                conn,
                CHESSCOM_C20_NO_OPENING_TAG.as_bytes(),
                &ImportOptions::default(),
                Some(&book),
            )?;
            let r2 = import_pgn_bytes_into_db_with_book(
                conn,
                CHESSCOM_C25_NO_OPENING_TAG.as_bytes(),
                &ImportOptions::default(),
                Some(&book),
            )?;
            assert_eq!(r1.imported, 1);
            assert_eq!(r2.imported, 1);

            let g1: i64 = conn
                .query_row("SELECT id FROM games WHERE eco = 'C20';", [], |r| r.get(0))
                .expect("g1");
            let g2: i64 = conn
                .query_row("SELECT id FROM games WHERE eco = 'C25';", [], |r| r.get(0))
                .expect("g2");

            // Insert complete runs + move_analysis for both games BEFORE adding identity.
            conn.execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, white_accuracy, black_accuracy, white_acpl, black_acpl, started_at, finished_at) \
                 VALUES (?1, 'deep', '{}', 'Stockfish 19', 1, 'complete', 75.4, 86.1, 102.5, 65.7, '2026-12-29T10:00:00Z', '2026-12-29T10:02:00Z');",
                params![g1],
            )
            .expect("insert r1");
            let r1_id = conn.last_insert_rowid();
            conn.execute(
                "UPDATE games SET current_run_id = ?1, analysis_status = 'complete' WHERE id = ?2;",
                params![r1_id, g1],
            )
            .expect("update g1");

            conn.execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, white_accuracy, black_accuracy, white_acpl, black_acpl, started_at, finished_at) \
                 VALUES (?1, 'maximum', '{}', 'Stockfish 19', 1, 'complete', 90.5, 80.3, 44.9, 96.5, '2026-12-29T10:05:00Z', '2026-12-29T10:07:00Z');",
                params![g2],
            )
            .expect("insert r2");
            let r2_id = conn.last_insert_rowid();
            conn.execute(
                "UPDATE games SET current_run_id = ?1, analysis_status = 'complete' WHERE id = ?2;",
                params![r2_id, g2],
            )
            .expect("update g2");

            // Ply 3 of g2 (White to move): unique best move (g1f3 +281 vs g2g3 +98, gap ~0.149 > 0.10) -> ACCEPTED puzzle.
            let unique_snap = serde_json::to_string(&MoveAlternativesSnapshot {
                lines: vec![
                    PvLine {
                        multipv: 1,
                        depth: 18,
                        seldepth: None,
                        score_white: WhiteScore::cp(281),
                        wdl_white: None,
                        nodes: Some(1_000_000),
                        nps: Some(1_000_000),
                        time_ms: Some(1_000),
                        tbhits: Some(0),
                        pv_uci: vec!["g1f3".to_string()],
                    },
                    PvLine {
                        multipv: 2,
                        depth: 18,
                        seldepth: None,
                        score_white: WhiteScore::cp(98),
                        wdl_white: None,
                        nodes: Some(1_000_000),
                        nps: Some(1_000_000),
                        time_ms: Some(1_000),
                        tbhits: Some(0),
                        pv_uci: vec!["g2g3".to_string()],
                    },
                ],
                played_line: None,
                reused_cache_label: None,
                played_reused_cache_label: None,
                was_in_book: false,
                verified_4x: None,
                best_non_sac_expected_score: None,
            })
            .expect("serialize unique snap");
            conn.execute(
                "INSERT INTO move_analysis (run_id, ply, best_uci, loss, cpl, move_accuracy, classification, phase, is_critical, depth, nodes, alternatives_json, tags_json) \
                 VALUES (?1, 3, 'g1f3', 0.15, 183, 55.0, 'mistake', 'opening', 0, 18, 1000000, ?2, '[]');",
                params![r2_id, &unique_snap],
            )
            .expect("insert unique ply");

            // Ply 5 of g2 (White to move): ambiguous (f1c4 +100 vs f1b5 +50, gap < 0.10) -> REJECTED.
            let ambig_snap = serde_json::to_string(&MoveAlternativesSnapshot {
                lines: vec![
                    PvLine {
                        multipv: 1,
                        depth: 18,
                        seldepth: None,
                        score_white: WhiteScore::cp(100),
                        wdl_white: None,
                        nodes: Some(1_000_000),
                        nps: Some(1_000_000),
                        time_ms: Some(1_000),
                        tbhits: Some(0),
                        pv_uci: vec!["f1c4".to_string()],
                    },
                    PvLine {
                        multipv: 2,
                        depth: 18,
                        seldepth: None,
                        score_white: WhiteScore::cp(50),
                        wdl_white: None,
                        nodes: Some(1_000_000),
                        nps: Some(1_000_000),
                        time_ms: Some(1_000),
                        tbhits: Some(0),
                        pv_uci: vec!["f1b5".to_string()],
                    },
                ],
                played_line: None,
                reused_cache_label: None,
                played_reused_cache_label: None,
                was_in_book: false,
                verified_4x: None,
                best_non_sac_expected_score: None,
            })
            .expect("serialize ambig snap");
            conn.execute(
                "INSERT INTO move_analysis (run_id, ply, best_uci, loss, cpl, move_accuracy, classification, phase, is_critical, depth, nodes, alternatives_json, tags_json) \
                 VALUES (?1, 5, 'f1c4', 0.12, 120, 60.0, 'mistake', 'opening', 0, 18, 1000000, ?2, '[]');",
                params![r2_id, &ambig_snap],
            )
            .expect("insert ambig ply");

            Ok((g1, g2))
        })
        .expect("seed games");

    // BEFORE adding identity: dashboard reports 2 imported, 0 in scope, BUT still lists both recent games.
    let dash_before = db
        .read(|conn| dashboard_stats(conn, &StatsFilter::default()))
        .expect("dash before");
    assert_eq!(dash_before.total_imported, 2);
    assert_eq!(dash_before.in_scope, 0);
    assert_eq!(dash_before.recent_games.len(), 2);
    assert!(
        dash_before
            .recent_games
            .iter()
            .all(|g| g.user_color.is_none())
    );

    // Library exposes white_accuracy / black_accuracy even before user_color is known.
    let lib_before = db
        .read(|conn| query_games(conn, &GameQuery::default()))
        .expect("lib before");
    let lib_g2_before = lib_before
        .items
        .iter()
        .find(|g| g.id == g2_id)
        .expect("g2 row");
    assert_eq!(lib_g2_before.owner_accuracy, None);
    assert_eq!(lib_g2_before.white_accuracy, Some(90.5));
    assert_eq!(lib_g2_before.black_accuracy, Some(80.3));
    assert!(
        lib_g2_before
            .opening_name
            .as_deref()
            .is_some_and(|n| !n.is_empty())
    );

    // Add identity with DIFFERENT casing ("4ROTI" matches "4roti").
    let (id_row, summary) = db
        .write(|conn| {
            let ident = create_identity(conn, "chess.com", "4ROTI")?;
            let sum = rematch_all_games_and_sync_puzzles(conn)?;
            Ok((ident, sum))
        })
        .expect("add identity and rematch");
    assert_eq!(summary.games_checked, 2);
    assert_eq!(summary.games_updated, 2);
    assert_eq!(summary.puzzles_created, 1);

    // Idempotent second run creates 0 duplicate puzzles.
    let summary_again = db
        .write(rematch_all_games_and_sync_puzzles)
        .expect("rematch again");
    assert_eq!(summary_again.games_updated, 0);
    assert_eq!(summary_again.puzzles_created, 0);

    // Dashboard now has 2 in scope, 2 analysed, and owner accuracies computed.
    let dash_after = db
        .read(|conn| dashboard_stats(conn, &StatsFilter::default()))
        .expect("dash after");
    assert_eq!(dash_after.total_imported, 2);
    assert_eq!(dash_after.in_scope, 2);
    assert_eq!(dash_after.analysed, 2);
    assert!(
        dash_after
            .recent_games
            .iter()
            .all(|g| g.user_color.as_deref() == Some("white"))
    );

    // Library now populates owner_accuracy for both complete games.
    let lib_after = db
        .read(|conn| query_games(conn, &GameQuery::default()))
        .expect("lib after");
    let lib_g1 = lib_after
        .items
        .iter()
        .find(|g| g.id == g1_id)
        .expect("g1 row");
    let lib_g2 = lib_after
        .items
        .iter()
        .find(|g| g.id == g2_id)
        .expect("g2 row");
    assert_eq!(lib_g1.owner_accuracy, Some(75.4));
    assert_eq!(lib_g2.owner_accuracy, Some(90.5));

    // Updating identity to opponent name flips user_color to black.
    db.write(move |conn| {
        update_identity(conn, id_row.id, "chess.com", "defensiblecomp")?;
        rematch_all_games_and_sync_puzzles(conn)?;
        Ok(())
    })
    .expect("update identity");
    let colors: (Option<String>, Option<String>) = db
        .read(move |conn| {
            let c1 = conn
                .query_row(
                    "SELECT user_color FROM games WHERE id = ?1;",
                    params![g1_id],
                    |r| r.get(0),
                )
                .expect("c1");
            let c2 = conn
                .query_row(
                    "SELECT user_color FROM games WHERE id = ?1;",
                    params![g2_id],
                    |r| r.get(0),
                )
                .expect("c2");
            Ok((c1, c2))
        })
        .expect("read updated colors");
    assert_eq!(colors, (None, Some("black".to_string())));

    // Deleting identity clears user_color cleanly.
    db.write(move |conn| {
        delete_identity(conn, id_row.id)?;
        rematch_all_games_and_sync_puzzles(conn)?;
        Ok(())
    })
    .expect("delete identity");
    let dash_deleted = db
        .read(|conn| dashboard_stats(conn, &StatsFilter::default()))
        .expect("dash deleted");
    assert_eq!(dash_deleted.in_scope, 0);
    assert_eq!(dash_deleted.recent_games.len(), 2);
}

#[test]
fn opening_backfill_populates_existing_games_missing_opening_name() {
    let tmp = TempDir::new("opening-backfill");
    let db = Database::open(&tmp.0).expect("open db");
    let book = load_bundled_book();

    db.write(|conn| {
        import_pgn_bytes_into_db_with_book(
            conn,
            CHESSCOM_C25_NO_OPENING_TAG.as_bytes(),
            &ImportOptions::default(),
            None,
        )?;
        Ok(())
    })
    .expect("import without book");

    let before: Option<String> = db
        .read(|conn| {
            Ok(conn
                .query_row("SELECT opening_name FROM games LIMIT 1;", [], |r| r.get(0))
                .expect("opening before"))
        })
        .expect("read before");
    assert_eq!(before, None);

    let updated = db
        .write(move |conn| backfill_missing_opening_names(conn, &book))
        .expect("backfill openings");
    assert_eq!(updated, 1);

    let after: Option<String> = db
        .read(|conn| {
            Ok(conn
                .query_row("SELECT opening_name FROM games LIMIT 1;", [], |r| r.get(0))
                .expect("opening after"))
        })
        .expect("read after");
    assert!(
        after
            .as_deref()
            .is_some_and(|name| name.contains("Vienna") || name.contains("Four Knights")),
        "expected OpeningBook name for C25 game, got {after:?}"
    );
}

#[test]
fn legacy_cancelled_failed_job_and_requeue_after_cancel_preserve_next_ply() {
    let tmp = TempDir::new("queue-requeue");
    let db = Database::open(&tmp.0).expect("open db");

    let job_id = db
        .write(|conn| {
            import_pgn_bytes_into_db_with_book(
                conn,
                CHESSCOM_C25_NO_OPENING_TAG.as_bytes(),
                &ImportOptions::default(),
                None,
            )?;
            let gid: i64 = conn
                .query_row("SELECT id FROM games LIMIT 1;", [], |r| r.get(0))
                .expect("gid");
            let job = enqueue_game(conn, gid, AnalysisProfile::Maximum, 0)?;
            mark_job_running(conn, job.id)?;
            conn.execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
                 VALUES (?1, 'maximum', '{}', 'Stockfish 19', 1, 'running', '2026-12-29T11:17:25Z');",
                params![gid],
            )
            .expect("insert running run");
            Ok(job.id)
        })
        .expect("seed running job");

    // Requeue after external engine cancel preserves next_ply, clears last_error, decrements attempts.
    let requeued = db
        .write(move |conn| requeue_job_after_cancel(conn, job_id, 42))
        .expect("requeue job");
    assert_eq!(requeued.status, chesslab_lib::analysis::JobStatus::Queued);
    assert_eq!(requeued.next_ply, 42);
    assert_eq!(requeued.attempts, 0);
    assert_eq!(requeued.last_error, None);

    // Simulate legacy Job #6 row stuck in `failed` with exact cancellation error text.
    db.write(move |conn| {
        conn.execute(
            "UPDATE analysis_jobs SET status = 'failed', next_ply = 42, attempts = 1, last_error = ?1 WHERE id = ?2;",
            params![LEGACY_CANCELLED_ERROR_MSG, job_id],
        )
        .expect("simulate legacy failed");
        Ok(())
    })
    .expect("simulate legacy failed job");

    let recovered = db
        .write(requeue_cancelled_failed_jobs)
        .expect("recover cancelled failed jobs");
    assert_eq!(recovered, 1);

    let after = db.read(move |conn| get_job(conn, job_id)).expect("get job");
    assert_eq!(after.status, chesslab_lib::analysis::JobStatus::Queued);
    assert_eq!(after.next_ply, 42);
    assert_eq!(after.last_error, None);
}

#[cfg(unix)]
#[tokio::test]
async fn external_engine_cancel_requeues_analysis_job_instead_of_failing() {
    use chesslab_lib::analysis::{
        NoopProgressEmitter, PipelineControl, PipelineOptions, PipelineOutcome, run_analysis_job,
    };
    use chesslab_lib::engine::{EngineConfig, EngineHandle, EngineOptions};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::time::Duration;

    let tmp = TempDir::new("ext-cancel-requeue");
    let script = tmp.0.join("slow_fake_uci.sh");
    std::fs::write(
        &script,
        r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    uci)
      echo "id name FakeSlow 1.0"
      echo "option name Threads type spin default 1 min 1 max 4"
      echo "option name Hash type spin default 16 min 1 max 128"
      echo "option name MultiPV type spin default 1 min 1 max 4"
      echo "uciok"
      ;;
    isready)
      echo "readyok"
      ;;
    go*)
      echo "info depth 1 multipv 1 score cp 20 nodes 100 nps 1000 time 10 pv e2e4"
      sleep 5 &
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
    )
    .expect("write fake engine");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake engine");

    let db = Arc::new(Database::open(&tmp.0).expect("open db"));
    let job_id = db
        .write(|conn| {
            import_pgn_bytes_into_db_with_book(
                conn,
                CHESSCOM_C25_NO_OPENING_TAG.as_bytes(),
                &ImportOptions::default(),
                None,
            )?;
            let gid: i64 = conn
                .query_row("SELECT id FROM games LIMIT 1;", [], |r| r.get(0))
                .expect("gid");
            Ok(enqueue_game(conn, gid, AnalysisProfile::Quick, 0)?.id)
        })
        .expect("enqueue");

    let mut cfg = EngineConfig::new(script);
    cfg.options = EngineOptions {
        threads: 1,
        hash_mb: 16,
        syzygy_path: None,
        show_wdl: false,
    };
    let handle = EngineHandle::spawn(cfg);
    let control = PipelineControl::new();
    let db_run = Arc::clone(&db);
    let handle_run = handle.clone();
    let control_run = control.clone();

    let task = tokio::spawn(async move {
        let mut emitter = NoopProgressEmitter;
        run_analysis_job(
            db_run,
            &handle_run,
            job_id,
            &PipelineOptions::default(),
            &control_run,
            &mut emitter,
        )
        .await
    });

    tokio::time::sleep(Duration::from_millis(250)).await;
    handle.cancel_all().await.expect("cancel all externally");

    let summary = task.await.expect("join").expect("pipeline result");
    assert_eq!(summary.outcome, PipelineOutcome::Requeued);

    let stored = db.read(move |conn| get_job(conn, job_id)).expect("get job");
    assert_eq!(stored.status, chesslab_lib::analysis::JobStatus::Queued);
    assert_eq!(stored.last_error, None);

    let _ = handle.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn dedup_merged_batch_waiter_is_not_failed_by_interactive_cancel() {
    use chesslab_lib::engine::{
        EngineConfig, EngineHandle, JobPriority, SearchOutcome, SearchRequest,
    };
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new("dedup-merge");
    let script = tmp.0.join("fake_uci_merge.sh");
    std::fs::write(
        &script,
        r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    uci)
      echo "id name FakeMerge 1.0"
      echo "option name Threads type spin default 1 min 1 max 4"
      echo "option name Hash type spin default 16 min 1 max 128"
      echo "option name MultiPV type spin default 1 min 1 max 4"
      echo "uciok"
      ;;
    isready)
      echo "readyok"
      ;;
    go*)
      (sleep 0.25; echo "info depth 1 multipv 1 score cp 15 nodes 500 nps 2000 time 250 pv e2e4"; echo "bestmove e2e4") &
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
    )
    .expect("write script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");

    let cfg = EngineConfig::new(script);
    let handle = EngineHandle::spawn(cfg);
    handle.start().await.expect("start");

    let batch_ticket = handle
        .submit(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Quick,
            JobPriority::Batch,
        ))
        .await
        .expect("submit batch");
    let inter_ticket = handle
        .submit(SearchRequest::new(
            None,
            vec![],
            AnalysisProfile::Quick,
            JobPriority::Interactive,
        ))
        .await
        .expect("submit interactive");
    assert!(inter_ticket.merged);

    // Cancelling the interactive generation must NOT cancel the shared batch waiter.
    handle
        .cancel(inter_ticket.generation)
        .await
        .expect("cancel interactive");

    let inter_out = inter_ticket.wait().await.expect("inter wait");
    assert!(matches!(inter_out, SearchOutcome::Cancelled));

    let batch_out = batch_ticket.wait().await.expect("batch wait");
    assert!(matches!(batch_out, SearchOutcome::Completed(_)));

    let _ = handle.shutdown().await;
}
