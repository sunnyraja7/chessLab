// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests for Phase 1.2: schema 0001, ADR-013 constraints, WAL/pragmas,
//! downgrade refusal, pre-migration verified backup, rollback, startup recovery,
//! concurrency, backup verification/pruning/traversal safety, and settings.
//!
//! All tests use RAII temp directories under `std::env::temp_dir()` and never
//! touch a live `ChessLabData` folder.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chesslab_lib::backup::{
    BackupKind, compute_file_sha256, list_backups, prune_auto_backups, validate_backup_file_name,
    verify_backup_file,
};
use chesslab_lib::db::error::map_rusqlite_error;
use chesslab_lib::db::{
    APP_MAX_SCHEMA_VERSION, Database, INITIAL_MIGRATION_SQL, READ_POOL_SIZE, settings,
};
use chesslab_lib::error::ErrorCode;
use chesslab_lib::logging::format_utc_rfc3339;
use proptest::prelude::*;
use rusqlite::{Connection, ffi, params};
use rusqlite_migration::M;
use uuid::Uuid;

struct TempDataDir(PathBuf);

impl TempDataDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("chesslab-dbtest-{label}-{}", Uuid::new_v4()));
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

fn insert_sample_game(conn: &Connection, tag: &str, result: &str, deleted_at: Option<&str>) -> i64 {
    let now = "2026-12-25T12:00:00.000Z";
    conn.execute(
        "INSERT INTO games (
           uuid, original_pgn, normalized_pgn, start_fen,
           white, black, played_date, utc_time, result, user_color,
           ply_count, import_source, moves_hash, identity_hash, content_hash,
           created_at, updated_at, deleted_at
         ) VALUES (
           ?1, '1. e4 e5', '1. e4 e5',
           'rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1',
           'Alice', 'Bob', '2026-12-20', '12:00:00', ?2, 'white',
           2, 'test', ?3, ?4, ?5,
           ?6, ?6, ?7
         );",
        params![
            Uuid::new_v4().to_string(),
            result,
            format!("moves-{tag}"),
            format!("id-{tag}"),
            format!("content-{tag}"),
            now,
            deleted_at,
        ],
    )
    .expect("insert sample game");
    conn.last_insert_rowid()
}

fn file_sha256(path: &Path) -> String {
    compute_file_sha256(path).expect("hash file").0
}

#[test]
fn schema_has_exact_21_tables_10_indexes_and_adr013_constraints() {
    let tmp = TempDataDir::new("schema");
    let db = Database::open(tmp.path()).expect("open db");

    db.read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name;",
            )
            .expect("prepare tables");
        let tables: BTreeSet<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .expect("query tables")
            .collect::<Result<_, _>>()
            .expect("read tables");

        let expected_tables: BTreeSet<String> = [
            "activity_log",
            "analysis_jobs",
            "analysis_runs",
            "bookmarks",
            "engine_evals",
            "game_tags",
            "games",
            "identities",
            "import_batches",
            "journal_entries",
            "motifs",
            "move_analysis",
            "moves",
            "notes",
            "puzzle_attempts",
            "puzzles",
            "repertoire_moves",
            "repertoires",
            "screenshot_sessions",
            "settings",
            "user_variations",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        assert_eq!(tables.len(), 21);
        assert_eq!(tables, expected_tables);
        assert!(!tables.contains("saved_variations"));

        let mut idx_stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type = 'index' AND name NOT LIKE 'sqlite_autoindex_%' ORDER BY name;",
            )
            .expect("prepare indexes");
        let indexes: BTreeSet<String> = idx_stmt
            .query_map([], |r| r.get::<_, String>(0))
            .expect("query indexes")
            .collect::<Result<_, _>>()
            .expect("read indexes");

        let expected_indexes: BTreeSet<String> = [
            "idx_activity_at",
            "idx_games_date",
            "idx_games_filters",
            "idx_games_moves_hash",
            "idx_ma_class",
            "idx_motifs_tag",
            "idx_moves_position",
            "idx_puzzles_due",
            "idx_runs_game",
            "one_active_job",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        assert_eq!(indexes.len(), 10);
        assert_eq!(indexes, expected_indexes);

        let columns_of = |table: &str| -> BTreeSet<String> {
            let mut s = conn
                .prepare(&format!("PRAGMA table_info(\"{table}\");"))
                .expect("table_info");
            s.query_map([], |r| r.get::<_, String>(1))
                .expect("query cols")
                .collect::<Result<_, _>>()
                .expect("read cols")
        };

        let ib_cols = columns_of("import_batches");
        assert!(ib_cols.contains("possible_variants"));
        assert!(ib_cols.contains("unsupported_variants"));

        let moves_cols = columns_of("moves");
        assert!(moves_cols.contains("foreign_eval"));

        let runs_cols = columns_of("analysis_runs");
        assert!(runs_cols.contains("repertoire_deviation_json"));

        let ma_cols = columns_of("move_analysis");
        assert!(ma_cols.contains("depth"));
        assert!(ma_cols.contains("nodes"));
        assert!(ma_cols.contains("alternatives_json"));
        assert!(ma_cols.contains("tags_json"));
        assert!(!ma_cols.contains("lines_json"));

        let motif_cols = columns_of("motifs");
        assert!(motif_cols.contains("direction"));

        // Verify NO FK on games.current_run_id and NO FK on move_analysis eval keys.
        let mut fk_games = conn
            .prepare("PRAGMA foreign_key_list(games);")
            .expect("fk games");
        let game_fk_from: Vec<String> = fk_games
            .query_map([], |r| r.get::<_, String>(3))
            .expect("query fk games")
            .collect::<Result<_, _>>()
            .expect("read fk games");
        assert!(!game_fk_from.iter().any(|c| c == "current_run_id"));

        let mut fk_ma = conn
            .prepare("PRAGMA foreign_key_list(move_analysis);")
            .expect("fk ma");
        let ma_fk_from: Vec<String> = fk_ma
            .query_map([], |r| r.get::<_, String>(3))
            .expect("query fk ma")
            .collect::<Result<_, _>>()
            .expect("read fk ma");
        assert!(!ma_fk_from.iter().any(|c| c == "eval_before_key"));
        assert!(!ma_fk_from.iter().any(|c| c == "eval_played_key"));
        Ok(())
    })
    .expect("read schema");

    // Verify CHECK constraints, UNIQUE across soft-deleted rows, and cache clear safety.
    db.write(|conn| {
        let now = "2026-12-25T12:00:00.000Z";
        let g1 = insert_sample_game(conn, "dup", "1-0", Some(now));

        // Duplicate (identity_hash, content_hash) against a soft-deleted row MUST fail.
        let dup_res = conn.execute(
            "INSERT INTO games (
               uuid, original_pgn, normalized_pgn, start_fen, result, ply_count,
               import_source, moves_hash, identity_hash, content_hash, created_at, updated_at
             ) VALUES (?1, 'p', 'p', 'fen', '1-0', 0, 't', 'm', 'id-dup', 'content-dup', ?2, ?2);",
            params![Uuid::new_v4().to_string(), now],
        );
        assert!(dup_res.is_err(), "UNIQUE must span soft-deleted rows");

        // Invalid puzzle side and difficulty rejected; NULL and 1..5 accepted.
        assert!(
            conn.execute(
                "INSERT INTO puzzles (fen, side, solution_json, accepted_json, created_at) \
                 VALUES ('f1', 'red', '[]', '[]', ?1);",
                params![now],
            )
            .is_err()
        );
        for bad_diff in [0, 6] {
            assert!(
                conn.execute(
                    "INSERT INTO puzzles (fen, side, solution_json, accepted_json, difficulty, created_at) \
                     VALUES (?1, 'white', '[]', '[]', ?2, ?3);",
                    params![format!("fd-{bad_diff}"), bad_diff, now],
                )
                .is_err()
            );
        }
        conn.execute(
            "INSERT INTO puzzles (fen, side, solution_json, accepted_json, difficulty, created_at) \
             VALUES ('f-null', 'white', '[]', '[]', NULL, ?1);",
            params![now],
        )
        .expect("NULL difficulty allowed");
        conn.execute(
            "INSERT INTO puzzles (fen, side, solution_json, accepted_json, difficulty, created_at) \
             VALUES ('f-1', 'black', '[]', '[]', 1, ?1);",
            params![now],
        )
        .expect("difficulty 1 allowed");

        // Invalid motifs.direction rejected; allowed/missed/NULL accepted.
        conn.execute(
            "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
             VALUES (?1, 'standard', '{}', 'sf19', 1, 'complete', ?2);",
            params![g1, now],
        )
        .expect("insert run");
        let run_id = conn.last_insert_rowid();

        assert!(
            conn.execute(
                "INSERT INTO motifs (run_id, ply, tag, direction, confidence, evidence_json) \
                 VALUES (?1, 1, 'fork', 'other', 'confirmed', '{}');",
                params![run_id],
            )
            .is_err()
        );
        for dir in [Some("allowed"), Some("missed"), None] {
            conn.execute(
                "INSERT INTO motifs (run_id, ply, tag, direction, confidence, evidence_json) \
                 VALUES (?1, 1, 'fork', ?2, 'confirmed', '{}');",
                params![run_id, dir],
            )
            .expect("valid motif direction");
        }

        // Invalid games.result / user_color / analysis_status / user_variations.origin rejected.
        assert!(
            conn.execute(
                "INSERT INTO games (uuid, original_pgn, normalized_pgn, start_fen, result, ply_count, import_source, moves_hash, identity_hash, content_hash, created_at, updated_at) \
                 VALUES (?1, 'p', 'p', 'f', '2-0', 0, 't', 'm1', 'i1', 'c1', ?2, ?2);",
                params![Uuid::new_v4().to_string(), now],
            )
            .is_err()
        );
        assert!(
            conn.execute(
                "INSERT INTO user_variations (game_id, from_ply, moves_uci, origin, created_at) \
                 VALUES (?1, 0, 'e2e4', 'other', ?2);",
                params![g1, now],
            )
            .is_err()
        );

        // Cache clear (DELETE FROM engine_evals) preserves move_analysis snapshots.
        conn.execute(
            "INSERT INTO engine_evals (cache_key, fen, engine_name, engine_sha256, limit_type, limit_value, multipv, lines_json, created_at) \
             VALUES ('key-1', 'fen', 'sf19', 'sha', 'depth', 20, 3, '[{\"pv\":\"e2e4\"}]', ?1);",
            params![now],
        )
        .expect("insert eval cache");
        conn.execute(
            "INSERT INTO move_analysis (run_id, ply, eval_before_key, eval_played_key, depth, nodes, alternatives_json, tags_json, classification) \
             VALUES (?1, 1, 'key-1', 'missing-key', 20, 123456, '[{\"uci\":\"e2e4\"}]', '[\"forced\"]', 'best');",
            params![run_id],
        )
        .expect("insert move_analysis");
        conn.execute("DELETE FROM engine_evals;", []).expect("clear cache");

        let (depth, nodes, alts): (i64, i64, String) = conn
            .query_row(
                "SELECT depth, nodes, alternatives_json FROM move_analysis WHERE run_id = ?1 AND ply = 1;",
                params![run_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("move_analysis survives cache clear");
        assert_eq!(depth, 20);
        assert_eq!(nodes, 123_456);
        assert_eq!(alts, "[{\"uci\":\"e2e4\"}]");

        // Fresh DB creates zero unnecessary pre-migration backups.
        Ok(())
    })
    .expect("constraint checks");

    assert!(db.list_backups().expect("list backups").is_empty());
}

#[test]
fn pragmas_enforced_on_writer_and_all_readers_and_special_path_chars_work() {
    let base = TempDataDir::new("special #1?dir тест");
    let db = Database::open(base.path()).expect("open db with # ? unicode spaces");

    db.write(|conn| {
        let journal: String = conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .expect("journal_mode");
        let sync: i64 = conn
            .pragma_query_value(None, "synchronous", |r| r.get(0))
            .expect("synchronous");
        let fk: i64 = conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .expect("foreign_keys");
        let timeout: i64 = conn
            .pragma_query_value(None, "busy_timeout", |r| r.get(0))
            .expect("busy_timeout");
        assert_eq!(journal.to_lowercase(), "wal");
        assert_eq!(sync, 2); // FULL
        assert_eq!(fk, 1);
        assert_eq!(timeout, 5_000);
        Ok(())
    })
    .expect("writer pragmas");

    // Check out ALL reader connections simultaneously so every single slot is verified.
    let mut guards = Vec::new();
    for _ in 0..READ_POOL_SIZE {
        guards.push(db.reader_pool().checkout().expect("checkout reader"));
    }
    assert_eq!(guards.len(), READ_POOL_SIZE);
    for (idx, conn) in guards.iter().enumerate() {
        let fk: i64 = conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .expect("reader fk");
        let timeout: i64 = conn
            .pragma_query_value(None, "busy_timeout", |r| r.get(0))
            .expect("reader timeout");
        assert_eq!(fk, 1, "reader {idx} foreign_keys");
        assert_eq!(timeout, 5_000, "reader {idx} busy_timeout");
        let write_attempt = conn.execute(
            "INSERT INTO settings (key, value) VALUES ('theme', '\"light\"');",
            [],
        );
        assert!(write_attempt.is_err(), "reader {idx} must reject writes");
    }
}

#[test]
fn downgrade_guard_and_negative_user_version_leave_file_untouched() {
    let tmp = TempDataDir::new("downgrade");
    let db_path = tmp.path().join("chesslab.db");
    {
        let db = Database::open(tmp.path()).expect("init db");
        db.write(|conn| {
            insert_sample_game(conn, "future", "1-0", None);
            conn.pragma_update(None, "user_version", 99i64)
                .expect("bump version");
            Ok(())
        })
        .expect("bump user_version");
    }
    let before_hash = file_sha256(&db_path);
    let err = Database::open(tmp.path())
        .err()
        .expect("must refuse newer schema");
    assert_eq!(err.code, ErrorCode::MigrationDowngrade);
    assert_eq!(file_sha256(&db_path), before_hash);

    // Negative user_version must also refuse cleanly without modifying file.
    {
        let conn = Connection::open(&db_path).expect("raw open");
        conn.pragma_update(None, "user_version", -3i64)
            .expect("set negative version");
    }
    let neg_hash = file_sha256(&db_path);
    let neg_err = Database::open(tmp.path())
        .err()
        .expect("must refuse negative version");
    assert_eq!(neg_err.code, ErrorCode::DatabaseCorrupt);
    assert_eq!(file_sha256(&db_path), neg_hash);
}

#[test]
fn pre_migration_verified_backup_upgrade_and_auto_snapshot_pruning() {
    let tmp = TempDataDir::new("upgrade");
    let v1 = [M::up(INITIAL_MIGRATION_SQL).foreign_key_check()];
    let v2 = [
        M::up(INITIAL_MIGRATION_SQL).foreign_key_check(),
        M::up("CREATE TABLE test_v2_marker (id INTEGER PRIMARY KEY, label TEXT NOT NULL);")
            .foreign_key_check(),
    ];

    {
        let db = Database::open_with_config(tmp.path(), &v1, 1).expect("open v1");
        db.write(|conn| {
            insert_sample_game(conn, "before-upgrade", "1/2-1/2", None);
            Ok(())
        })
        .expect("insert v1 game");
    }

    let upgraded = Database::open_with_config(tmp.path(), &v2, 2).expect("upgrade v1 -> v2");
    upgraded
        .read(|conn| {
            let ver: i64 = conn
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .expect("user_version");
            assert_eq!(ver, 2);
            let games: i64 = conn
                .query_row("SELECT COUNT(*) FROM games;", [], |r| r.get(0))
                .expect("count games");
            assert_eq!(games, 1);
            let marker: i64 = conn
                .query_row("SELECT COUNT(*) FROM test_v2_marker;", [], |r| r.get(0))
                .expect("marker table exists");
            assert_eq!(marker, 0);
            Ok(())
        })
        .expect("verify upgraded db");

    // Pre-migration backup must exist, be verified, have schema_version=1, and row_counts.games=1.
    let backups = upgraded.list_backups().expect("list backups");
    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0].status, "valid");
    let manifest = backups[0].manifest.as_ref().expect("manifest");
    assert_eq!(manifest.kind, BackupKind::AutoMigration);
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.row_counts.get("games").copied(), Some(1));
    let verified = verify_backup_file(&upgraded.backups_dir().join(&manifest.file_name), Some(1))
        .expect("verify backup file");
    assert_eq!(verified.sha256, manifest.sha256);

    // Create 1 manual backup + 6 more auto snapshots -> auto pruned to 5, manual untouched!
    let manual = upgraded
        .create_backup(BackupKind::Manual)
        .expect("manual backup");
    for i in 0..6 {
        let kind = if i % 2 == 0 {
            BackupKind::AutoRestore
        } else {
            BackupKind::AutoBulkDelete
        };
        let _ = upgraded.create_backup(kind).expect("auto snapshot");
        thread::sleep(Duration::from_millis(5));
    }

    let remaining = upgraded.list_backups().expect("list after prune");
    let auto_count = remaining
        .iter()
        .filter(|e| e.manifest.as_ref().is_some_and(|m| m.kind.is_auto()))
        .count();
    let manual_present = remaining.iter().any(|e| e.file_name == manual.file_name);
    assert_eq!(auto_count, 5, "must keep newest 5 automatic snapshots");
    assert!(manual_present, "manual backup must never be auto-pruned");

    // Also confirm explicit prune is idempotent.
    assert_eq!(
        prune_auto_backups(upgraded.backups_dir(), 5).expect("prune"),
        0
    );
}

#[test]
fn user_version_zero_with_existing_tables_creates_pre_migration_backup() {
    let tmp = TempDataDir::new("v0-legacy");
    let db_path = tmp.path().join("chesslab.db");
    {
        let conn = Connection::open(&db_path).expect("raw create");
        conn.execute_batch("CREATE TABLE legacy_note (id INTEGER PRIMARY KEY, body TEXT); INSERT INTO legacy_note (body) VALUES ('keep');")
            .expect("seed legacy table");
    }
    let db = Database::open(tmp.path()).expect("migrate from v0 with user tables");
    let backups = db.list_backups().expect("list backups");
    assert_eq!(backups.len(), 1);
    assert_eq!(
        backups[0].manifest.as_ref().expect("manifest").kind,
        BackupKind::AutoMigration
    );
    assert_eq!(
        backups[0]
            .manifest
            .as_ref()
            .expect("manifest")
            .schema_version,
        0
    );
}

#[test]
fn failed_migration_rolls_back_and_preserves_original_data_and_backup() {
    let tmp = TempDataDir::new("rollback");
    let v1 = [M::up(INITIAL_MIGRATION_SQL).foreign_key_check()];
    let failing_v2 = [
        M::up(INITIAL_MIGRATION_SQL).foreign_key_check(),
        M::up(
            "CREATE TABLE partial_should_rollback (id INTEGER PRIMARY KEY); THIS IS NOT VALID SQL;",
        ),
    ];

    {
        let db = Database::open_with_config(tmp.path(), &v1, 1).expect("open v1");
        db.write(|conn| {
            let gid = insert_sample_game(conn, "safe", "1-0", None);
            conn.execute(
                "INSERT INTO moves (game_id, ply, san, uci, fen_before, position_key) \
                 VALUES (?1, 1, 'e4', 'e2e4', 'start', 'start-4');",
                params![gid],
            )
            .expect("insert move");
            Ok(())
        })
        .expect("seed v1");
    }

    let err = Database::open_with_config(tmp.path(), &failing_v2, 2)
        .err()
        .expect("failing v2 must error");
    assert_eq!(err.code, ErrorCode::MigrationFailed);
    assert!(
        err.recovery.contains("chesslab-auto_migration-"),
        "recovery should reference preserved backup: {}",
        err.recovery
    );

    let reopened = Database::open_with_config(tmp.path(), &v1, 1).expect("reopen intact v1");
    reopened
        .read(|conn| {
            let ver: i64 = conn
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .expect("user_version");
            assert_eq!(ver, 1);
            let games: i64 = conn
                .query_row("SELECT COUNT(*) FROM games;", [], |r| r.get(0))
                .expect("games count");
            let moves: i64 = conn
                .query_row("SELECT COUNT(*) FROM moves;", [], |r| r.get(0))
                .expect("moves count");
            let partial_table: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'partial_should_rollback';",
                    [],
                    |r| r.get(0),
                )
                .expect("check rollback table");
            assert_eq!(games, 1);
            assert_eq!(moves, 1);
            assert_eq!(partial_table, 0);
            Ok(())
        })
        .expect("verify rollback");
    assert_eq!(reopened.list_backups().expect("list").len(), 1);
}

#[test]
fn startup_recovery_runs_in_single_tx_and_syncs_game_statuses() {
    let tmp = TempDataDir::new("recovery");
    let old_ts = "2026-12-01T00:00:00.000Z";
    let (game_a, game_b, game_c, run_a_running, run_b_running, run_c_running) = {
        let db = Database::open(tmp.path()).expect("open db");
        db.write(move |conn| {
            let ga = insert_sample_game(conn, "a", "1-0", None);
            let gb = insert_sample_game(conn, "b", "0-1", None);
            let gc = insert_sample_game(conn, "c", "1/2-1/2", None);

            // Game A: complete current run + running re-analysis run + running job.
            conn.execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at, finished_at) \
                 VALUES (?1, 'standard', '{}', 'sf19', 1, 'complete', ?2, ?2);",
                params![ga, old_ts],
            ).expect("run a complete");
            let ra_complete = conn.last_insert_rowid();
            conn.execute(
                "UPDATE games SET current_run_id = ?1, analysis_status = 'complete' WHERE id = ?2;",
                params![ra_complete, ga],
            ).expect("set current_run_id");
            conn.execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
                 VALUES (?1, 'deep', '{}', 'sf19', 1, 'running', ?2);",
                params![ga, old_ts],
            ).expect("run a running");
            let ra_run = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO analysis_jobs (game_id, profile_json, status, created_at, updated_at) \
                 VALUES (?1, '{}', 'running', ?2, ?2);",
                params![ga, old_ts],
            ).expect("job a running");

            // Game B: no complete run + running run + running job.
            conn.execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
                 VALUES (?1, 'standard', '{}', 'sf19', 1, 'running', ?2);",
                params![gb, old_ts],
            ).expect("run b running");
            let rb_run = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO analysis_jobs (game_id, profile_json, status, created_at, updated_at) \
                 VALUES (?1, '{}', 'running', ?2, ?2);",
                params![gb, old_ts],
            ).expect("job b running");

            // Game C: no complete run + running run + cancelled job.
            conn.execute(
                "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
                 VALUES (?1, 'standard', '{}', 'sf19', 1, 'running', ?2);",
                params![gc, old_ts],
            ).expect("run c running");
            let rc_run = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO analysis_jobs (game_id, profile_json, status, created_at, updated_at) \
                 VALUES (?1, '{}', 'cancelled', ?2, ?2);",
                params![gc, old_ts],
            ).expect("job c cancelled");

            Ok((ga, gb, gc, ra_run, rb_run, rc_run))
        })
        .expect("seed crash state")
    };

    let recovered = Database::open(tmp.path()).expect("reopen with recovery");
    let summary = recovered.startup_recovery();
    assert_eq!(summary.jobs_requeued, 2);
    assert_eq!(summary.runs_marked_partial, 3);
    assert_eq!(summary.games_status_synced, 2);

    recovered
        .read(|conn| {
            let status_of = |gid: i64| -> String {
                conn.query_row(
                    "SELECT analysis_status FROM games WHERE id = ?1;",
                    params![gid],
                    |r| r.get(0),
                )
                .expect("game status")
            };
            assert_eq!(status_of(game_a), "complete");
            assert_eq!(status_of(game_b), "queued");
            assert_eq!(status_of(game_c), "partial");

            for rid in [run_a_running, run_b_running, run_c_running] {
                let (st, fin): (String, Option<String>) = conn
                    .query_row(
                        "SELECT status, finished_at FROM analysis_runs WHERE id = ?1;",
                        params![rid],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .expect("run state");
                assert_eq!(st, "partial");
                assert_eq!(fin, None, "finished_at must remain NULL for partial runs");
            }

            let (job_a_st, job_a_upd): (String, String) = conn
                .query_row(
                    "SELECT status, updated_at FROM analysis_jobs WHERE game_id = ?1;",
                    params![game_a],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .expect("job a");
            assert_eq!(job_a_st, "queued");
            assert_ne!(job_a_upd, old_ts);
            Ok(())
        })
        .expect("verify recovery");
}

#[test]
fn detects_corrupt_bytes_and_dangling_current_run_id() {
    let corrupt_dir = TempDataDir::new("corrupt-bytes");
    let corrupt_db = corrupt_dir.path().join("chesslab.db");
    fs::write(
        &corrupt_db,
        b"this is definitely not a valid sqlite database file",
    )
    .expect("write garbage");
    let before = file_sha256(&corrupt_db);
    let err = Database::open(corrupt_dir.path())
        .err()
        .expect("garbage db must fail");
    assert_eq!(err.code, ErrorCode::DatabaseCorrupt);
    assert_eq!(file_sha256(&corrupt_db), before);

    let dangling_dir = TempDataDir::new("dangling");
    let db = Database::open(dangling_dir.path()).expect("open db");
    db.write(|conn| {
        let g1 = insert_sample_game(conn, "g1", "1-0", None);
        let g2 = insert_sample_game(conn, "g2", "0-1", None);
        conn.execute(
            "INSERT INTO analysis_runs (game_id, profile, settings_json, engine_name, classifier_version, status, started_at) \
             VALUES (?1, 'standard', '{}', 'sf19', 1, 'complete', '2026-12-25T00:00:00.000Z');",
            params![g1],
        )
        .expect("insert run");
        let run_for_g1 = conn.last_insert_rowid();

        // Non-existent run ID on g1, and cross-game run ID on g2.
        conn.execute(
            "UPDATE games SET current_run_id = 99999 WHERE id = ?1;",
            params![g1],
        )
        .expect("dangling id");
        conn.execute(
            "UPDATE games SET current_run_id = ?1 WHERE id = ?2;",
            params![run_for_g1, g2],
        )
        .expect("cross-game id");
        Ok(())
    })
    .expect("seed dangling");

    let report = db.integrity_check().expect("integrity check");
    assert!(report.integrity_ok);
    assert_eq!(report.foreign_key_errors, 0);
    assert_eq!(report.dangling_current_run_ids, 2);
}

#[test]
fn concurrent_writers_and_readers_complete_cleanly() {
    let tmp = TempDataDir::new("concurrent");
    let db = Arc::new(Database::open(tmp.path()).expect("open db"));

    let mut handles = Vec::new();
    for t in 0..8 {
        let db_w = Arc::clone(&db);
        handles.push(thread::spawn(move || {
            for i in 0..10 {
                let tag = format!("t{t}-i{i}");
                db_w.write(move |conn| {
                    insert_sample_game(conn, &tag, "1-0", None);
                    Ok(())
                })
                .expect("concurrent write");
            }
        }));
    }
    for _ in 0..4 {
        let db_r = Arc::clone(&db);
        handles.push(thread::spawn(move || {
            for _ in 0..15 {
                let count: i64 = db_r
                    .read(|conn| {
                        conn.query_row("SELECT COUNT(*) FROM games;", [], |r| r.get(0))
                            .map_err(|e| map_rusqlite_error(e, "count"))
                    })
                    .expect("concurrent read");
                assert!(count >= 0);
            }
        }));
    }

    for h in handles {
        h.join().expect("thread join");
    }

    let total: i64 = db
        .read(|conn| {
            conn.query_row("SELECT COUNT(*) FROM games;", [], |r| r.get(0))
                .map_err(|e| map_rusqlite_error(e, "final count"))
        })
        .expect("final count");
    assert_eq!(total, 80);
    drop(db);
}

#[test]
fn backup_verify_no_leftovers_reminder_rules_and_list_safety() {
    let tmp = TempDataDir::new("backup-full");
    let db = Database::open(tmp.path()).expect("open db");

    // Brand-new 0-game DB must not show a false backup reminder.
    let empty_status = db.status().expect("empty status");
    assert!(!empty_status.backup_reminder.should_remind);
    assert_eq!(empty_status.schema_version, APP_MAX_SCHEMA_VERSION as u32);

    // 25 games triggers reminder; manual backup resets games_since_backup and updates last_backup_at.
    db.write(|conn| {
        for i in 0..25 {
            insert_sample_game(conn, &format!("b-{i}"), "1-0", None);
        }
        settings::set_games_since_backup(conn, 25)?;
        Ok(())
    })
    .expect("seed 25 games");
    assert!(
        db.status()
            .expect("status 25")
            .backup_reminder
            .should_remind
    );

    let manifest = db.create_backup(BackupKind::Manual).expect("manual backup");
    assert_eq!(manifest.row_counts.get("games").copied(), Some(25));

    // Only final .db + .manifest.json inside backups/ (no .tmp, -wal, -shm).
    let mut files: Vec<String> = fs::read_dir(db.backups_dir())
        .expect("read backups dir")
        .map(|e| e.expect("entry").file_name().into_string().expect("utf8"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 2, "unexpected files in backups/: {files:?}");
    assert!(
        files
            .iter()
            .all(|f| !f.starts_with('.') && !f.contains("-wal") && !f.contains("-shm"))
    );

    let verified =
        verify_backup_file(&db.backups_dir().join(&manifest.file_name), Some(1)).expect("verify");
    assert_eq!(verified.sha256, manifest.sha256);
    assert_eq!(verified.size_bytes, manifest.size_bytes);

    let after = db.status().expect("status after backup");
    assert!(!after.backup_reminder.should_remind);
    assert_eq!(after.backup_reminder.games_since_backup, 0);
    assert_eq!(
        after.backup_reminder.last_backup_at.as_deref(),
        Some(manifest.created_at.as_str())
    );

    // 15 days ago triggers reminder when total_games > 0.
    let fifteen_days_ago = SystemTime::now() - Duration::from_secs(15 * 86_400);
    let old_ts = format_utc_rfc3339(fifteen_days_ago);
    db.write(move |conn| settings::set_last_backup_at(conn, Some(&old_ts)))
        .expect("backdate backup");
    assert!(
        db.status()
            .expect("status 15d")
            .backup_reminder
            .should_remind
    );

    // Corrupt manifests, missing DBs, traversal filenames, and symlinks handled cleanly.
    fs::write(
        db.backups_dir().join("bad.manifest.json"),
        "{not valid json",
    )
    .expect("bad json");
    fs::write(
        db.backups_dir().join("missing.manifest.json"),
        serde_json::json!({
            "file_name": "does-not-exist.db",
            "app_version": "0.1.0",
            "schema_version": 1,
            "created_at": "2026-12-20T00:00:00.000Z",
            "kind": "manual",
            "sha256": "abc",
            "size_bytes": 12,
            "row_counts": {}
        })
        .to_string(),
    )
    .expect("missing db manifest");
    fs::write(
        db.backups_dir().join("traversal.manifest.json"),
        serde_json::json!({
            "file_name": "../chesslab.db",
            "app_version": "0.1.0",
            "schema_version": 1,
            "created_at": "2026-12-20T00:00:00.000Z",
            "kind": "manual",
            "sha256": "abc",
            "size_bytes": 12,
            "row_counts": {}
        })
        .to_string(),
    )
    .expect("traversal manifest");

    #[cfg(unix)]
    {
        let outside = tmp.path().join("outside.manifest.json");
        fs::write(&outside, "{}").expect("outside");
        std::os::unix::fs::symlink(&outside, db.backups_dir().join("link.manifest.json"))
            .expect("symlink");
    }

    let entries = list_backups(db.backups_dir()).expect("list backups safely");
    assert!(entries.iter().any(|e| e.manifest_file_name
        == format!(
            "{}.manifest.json",
            manifest.file_name.trim_end_matches(".db")
        )
        && e.status == "valid"));
    assert!(
        entries
            .iter()
            .any(|e| e.manifest_file_name == "bad.manifest.json" && e.status == "corrupt_manifest")
    );
    assert!(
        entries
            .iter()
            .any(|e| e.manifest_file_name == "missing.manifest.json" && e.status == "missing_db")
    );
    assert!(entries.iter().any(
        |e| e.manifest_file_name == "traversal.manifest.json" && e.status == "corrupt_manifest"
    ));
    #[cfg(unix)]
    assert!(entries.iter().any(|e| e.manifest_file_name == "link.manifest.json" && e.status == "corrupt_manifest"));
}

#[test]
fn settings_persist_validate_allowlist_handle_corrupt_json_and_map_sqlite_errors() {
    let tmp = TempDataDir::new("settings");
    {
        let db = Database::open(tmp.path()).expect("open db");
        let defaults = db.get_all_settings().expect("defaults");
        assert_eq!(defaults.theme, settings::ThemeSetting::Dark);
        assert_eq!(defaults.last_backup_at, None);
        assert_eq!(defaults.games_since_backup, 0);
        assert!(!defaults.pause_on_battery);

        db.set_setting("theme", "\"light\"").expect("set theme");
        db.set_setting("pause_on_battery", "true")
            .expect("set battery");
        db.set_setting("games_since_backup", "7")
            .expect("set games count");
        db.set_setting("last_backup_at", "\"2026-12-25T10:00:00.000Z\"")
            .expect("set last backup");

        assert_eq!(
            db.set_setting("unknown_key", "true").expect_err("err").code,
            ErrorCode::SettingsInvalidKey
        );
        assert_eq!(
            db.set_setting("theme", "\"neon\"").expect_err("err").code,
            ErrorCode::SettingsInvalidValue
        );
        assert_eq!(
            db.set_setting("games_since_backup", "-1")
                .expect_err("err")
                .code,
            ErrorCode::SettingsInvalidValue
        );
        assert_eq!(
            db.set_setting("last_backup_at", "\"not-a-date\"")
                .expect_err("err")
                .code,
            ErrorCode::SettingsInvalidValue
        );
        assert_eq!(
            db.set_setting("pause_on_battery", "\"yes\"")
                .expect_err("err")
                .code,
            ErrorCode::SettingsInvalidValue
        );
    }

    // Reopen and verify persistence.
    let reopened = Database::open(tmp.path()).expect("reopen");
    let loaded = reopened.get_all_settings().expect("loaded settings");
    assert_eq!(loaded.theme, settings::ThemeSetting::Light);
    assert!(loaded.pause_on_battery);
    assert_eq!(loaded.games_since_backup, 7);
    assert_eq!(
        loaded.last_backup_at.as_deref(),
        Some("2026-12-25T10:00:00.000Z")
    );

    // Inject corrupt JSON directly; reads must return SettingsInvalidValue without panicking,
    // while `status()` remains resilient.
    reopened
        .write(|conn| {
            conn.execute(
                "UPDATE settings SET value = '{corrupt' WHERE key = 'games_since_backup';",
                [],
            )
            .expect("inject corrupt json");
            Ok(())
        })
        .expect("inject");
    assert_eq!(
        reopened
            .get_setting("games_since_backup")
            .expect_err("corrupt err")
            .code,
        ErrorCode::SettingsInvalidValue
    );
    assert_eq!(
        reopened.get_all_settings().expect_err("corrupt all").code,
        ErrorCode::SettingsInvalidValue
    );
    assert_eq!(reopened.status().expect("resilient status").state, "ready");

    // Verify SQLite error mappings.
    let cases = [
        (ffi::SQLITE_FULL, ErrorCode::DiskFull),
        (ffi::SQLITE_READONLY, ErrorCode::DatabaseReadOnly),
        (ffi::SQLITE_BUSY, ErrorCode::DatabaseLocked),
        (ffi::SQLITE_LOCKED, ErrorCode::DatabaseLocked),
        (ffi::SQLITE_CORRUPT, ErrorCode::DatabaseCorrupt),
        (ffi::SQLITE_NOTADB, ErrorCode::DatabaseCorrupt),
        (ffi::SQLITE_PERM, ErrorCode::StorageReadOnly),
        (ffi::SQLITE_CONSTRAINT, ErrorCode::InvalidInput),
        (ffi::SQLITE_IOERR, ErrorCode::Io),
        (ffi::SQLITE_CANTOPEN, ErrorCode::Io),
    ];
    for (sqlite_code, expected) in cases {
        let mapped = map_rusqlite_error(
            rusqlite::Error::SqliteFailure(ffi::Error::new(sqlite_code), None),
            "test",
        );
        assert_eq!(
            mapped.code, expected,
            "sqlite_code={sqlite_code} expected={expected:?}"
        );
    }

    // Silence unused import warning check on UNIX_EPOCH if needed.
    assert!(SystemTime::now() > UNIX_EPOCH);
}

proptest! {
    #[test]
    fn backup_filename_rejects_traversal_and_separators(name in ".*(/|\\\\|:|\\.\\.|\\x00).*") {
        prop_assert!(validate_backup_file_name(&name).is_err());
    }

    #[test]
    fn theme_setting_validation_never_panics(raw in ".*") {
        let res = settings::validate_and_canonicalize("theme", &raw);
        match res {
            Ok(canonical) => prop_assert!(canonical == "\"dark\"" || canonical == "\"light\""),
            Err(err) => prop_assert_eq!(err.code, ErrorCode::SettingsInvalidValue),
        }
    }
}

#[test]
fn engine_syzygy_classification_and_time_trouble_settings_persist_and_validate() {
    let tmp = TempDataDir::new("settings-wave6");
    let custom_profile =
        r#"{"profile":"custom","limit":{"type":"nodes","value":500000},"multipv":4}"#;
    let valid_cls = serde_json::json!({
        "classifier_version": 1,
        "book_max_loss": 0.05,
        "brilliant_max_loss": 0.02,
        "brilliant_min_sacrifice_points": 2,
        "brilliant_min_expected_score": 0.5,
        "brilliant_max_non_sac_expected_score": 0.95,
        "great_min_gap": 0.15,
        "band_losing_upper": 0.35,
        "band_winning_lower": 0.65,
        "missed_win_min_best": 0.8,
        "missed_win_max_played": 0.65,
        "missed_win_min_loss": 0.15,
        "missed_opportunity_prev_loss": 0.1,
        "best_max_loss": 0.002,
        "excellent_max_loss": 0.02,
        "good_max_loss": 0.05,
        "inaccuracy_max_loss": 0.1,
        "mistake_max_loss": 0.2
    })
    .to_string();
    let valid_tt = serde_json::json!({
        "threshold_fraction": 0.1,
        "threshold_min_ms": 20000,
        "very_fast_blunder_ms": 2000,
        "long_think_ratio": 0.15,
        "long_think_min_ms": null
    })
    .to_string();

    {
        let db = Database::open(tmp.path()).expect("open db");

        // Verify defaults for every new key.
        assert_eq!(
            db.get_setting("engine_profile")
                .expect("default profile")
                .value_json,
            r#"{"profile":"deep"}"#
        );
        assert_eq!(
            db.get_setting("engine_threads")
                .expect("default threads")
                .value_json,
            "2"
        );
        assert_eq!(
            db.get_setting("engine_hash_mb")
                .expect("default hash")
                .value_json,
            "256"
        );
        assert_eq!(
            db.get_setting("engine_custom_path")
                .expect("default custom path")
                .value_json,
            "null"
        );
        assert_eq!(
            db.get_setting("syzygy_path")
                .expect("default syzygy path")
                .value_json,
            "null"
        );
        assert!(
            db.get_setting("classification_config")
                .expect("default cls")
                .value_json
                .contains("\"classifier_version\":1")
        );
        assert!(
            db.get_setting("time_trouble_config")
                .expect("default tt")
                .value_json
                .contains("\"threshold_fraction\":0.1")
        );

        // Persist valid values matching SettingsScreen payloads.
        for preset in [
            r#"{"profile":"quick"}"#,
            r#"{"profile":"deep"}"#,
            r#"{"profile":"maximum"}"#,
        ] {
            db.set_setting("engine_profile", preset)
                .expect("valid preset");
        }
        db.set_setting("engine_profile", custom_profile)
            .expect("custom profile");
        db.set_setting("engine_threads", "4").expect("threads");
        db.set_setting("engine_hash_mb", "512").expect("hash");
        db.set_setting("engine_custom_path", r#""/opt/stockfish/sf""#)
            .expect("custom path");
        db.set_setting("syzygy_path", r#""/data/syzygy""#)
            .expect("syzygy path");
        db.set_setting("classification_config", &valid_cls)
            .expect("cls config");
        db.set_setting("time_trouble_config", &valid_tt)
            .expect("tt config");

        // Reject invalid values for every new key.
        let invalid_cases = [
            ("engine_profile", r#"{"profile":"ultra"}"#),
            (
                "engine_profile",
                r#"{"profile":"custom","limit":{"type":"nodes","value":0},"multipv":2}"#,
            ),
            (
                "engine_profile",
                r#"{"profile":"custom","limit":{"type":"depth","value":10},"multipv":9}"#,
            ),
            (
                "engine_profile",
                r#"{"profile":"custom","limit":{"type":"depth","value":10},"multipv":0}"#,
            ),
            ("engine_threads", "0"),
            ("engine_threads", "257"),
            ("engine_threads", "-1"),
            ("engine_threads", r#""4""#),
            ("engine_hash_mb", "0"),
            ("engine_hash_mb", "65537"),
            ("engine_hash_mb", "-16"),
            ("engine_hash_mb", r#""256""#),
            ("engine_custom_path", r#""""#),
            ("engine_custom_path", r#""   ""#),
            ("engine_custom_path", r#""/bad\u0000path""#),
            ("engine_custom_path", r#""/bad\npath""#),
            ("engine_custom_path", r#""/bad\rpath""#),
            ("engine_custom_path", "123"),
            ("syzygy_path", r#""""#),
            ("syzygy_path", r#""/bad\u0000dir""#),
            ("syzygy_path", r#""/bad\ndir""#),
            ("syzygy_path", "true"),
            ("classification_config", "null"),
            ("classification_config", "[]"),
            ("classification_config", r#"{"classifier_version":0}"#),
            (
                "classification_config",
                r#"{"best_max_loss":0.3,"excellent_max_loss":0.02}"#,
            ),
            (
                "classification_config",
                r#"{"band_losing_upper":0.7,"band_winning_lower":0.6}"#,
            ),
            ("classification_config", r#"{"book_max_loss":1.5}"#),
            ("time_trouble_config", "null"),
            (
                "time_trouble_config",
                r#"{"threshold_fraction":1.2,"threshold_min_ms":20000,"very_fast_blunder_ms":2000,"long_think_ratio":0.15,"long_think_min_ms":null}"#,
            ),
            (
                "time_trouble_config",
                r#"{"threshold_fraction":0.1,"threshold_min_ms":-1,"very_fast_blunder_ms":2000,"long_think_ratio":0.15,"long_think_min_ms":null}"#,
            ),
            (
                "time_trouble_config",
                r#"{"threshold_fraction":0.1,"threshold_min_ms":20000,"very_fast_blunder_ms":-5,"long_think_ratio":0.15,"long_think_min_ms":null}"#,
            ),
            (
                "time_trouble_config",
                r#"{"threshold_fraction":0.1,"threshold_min_ms":20000,"very_fast_blunder_ms":2000,"long_think_ratio":1.5,"long_think_min_ms":null}"#,
            ),
            (
                "time_trouble_config",
                r#"{"threshold_fraction":0.1,"threshold_min_ms":20000,"very_fast_blunder_ms":2000,"long_think_ratio":null,"long_think_min_ms":-10}"#,
            ),
        ];
        for (key, bad_json) in invalid_cases {
            let err = db
                .set_setting(key, bad_json)
                .expect_err(&format!("{key}={bad_json}"));
            assert_eq!(
                err.code,
                ErrorCode::SettingsInvalidValue,
                "expected SettingsInvalidValue for {key}={bad_json}, got {:?}",
                err.code
            );
        }

        let too_long = serde_json::to_string(&format!("/{}", "a".repeat(4_096))).expect("json");
        assert_eq!(
            db.set_setting("syzygy_path", &too_long)
                .expect_err("too long")
                .code,
            ErrorCode::SettingsInvalidValue
        );
    }

    // Reopen and confirm all 7 keys persisted, then clear optional paths with null.
    let reopened = Database::open(tmp.path()).expect("reopen");
    assert_eq!(
        reopened
            .get_setting("engine_profile")
            .expect("profile")
            .value_json,
        custom_profile
    );
    assert_eq!(
        reopened
            .get_setting("engine_threads")
            .expect("threads")
            .value_json,
        "4"
    );
    assert_eq!(
        reopened
            .get_setting("engine_hash_mb")
            .expect("hash")
            .value_json,
        "512"
    );
    assert_eq!(
        reopened
            .get_setting("engine_custom_path")
            .expect("path")
            .value_json,
        r#""/opt/stockfish/sf""#
    );
    assert_eq!(
        reopened
            .get_setting("syzygy_path")
            .expect("syzygy")
            .value_json,
        r#""/data/syzygy""#
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(
            &reopened
                .get_setting("classification_config")
                .expect("cls")
                .value_json
        )
        .expect("parse cls"),
        serde_json::from_str::<serde_json::Value>(&valid_cls).expect("parse valid cls")
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(
            &reopened
                .get_setting("time_trouble_config")
                .expect("tt")
                .value_json
        )
        .expect("parse tt"),
        serde_json::from_str::<serde_json::Value>(&valid_tt).expect("parse valid tt")
    );

    reopened
        .set_setting("engine_custom_path", "null")
        .expect("clear custom path");
    reopened
        .set_setting("syzygy_path", "null")
        .expect("clear syzygy path");
    assert_eq!(
        reopened
            .get_setting("engine_custom_path")
            .expect("cleared path")
            .value_json,
        "null"
    );
    assert_eq!(
        reopened
            .get_setting("syzygy_path")
            .expect("cleared syzygy")
            .value_json,
        "null"
    );
}
