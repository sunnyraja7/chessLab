// SPDX-License-Identifier: GPL-3.0-or-later

//! SQLite database lifecycle, wrapped forward-only migrations (`ADR-005`),
//! single-writer thread, read-only connection pool, integrity checks, and
//! startup recovery (`ADR-013`).

pub mod error;
pub mod readers;
pub mod settings;
pub mod writer;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, OpenFlags, params};
use rusqlite_migration::{M, Migrations};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::backup::{
    self, BackupKind, BackupListEntry, BackupManifest, BackupReminderStatus,
    compute_backup_reminder,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::format_utc_rfc3339;
use crate::platform;

use self::error::{map_migration_error, map_rusqlite_error};
use self::readers::{ReaderPool, open_read_only_connection};
use self::settings::{AppSettingsDto, SettingEntryDto};
use self::writer::WriterHandle;

pub const APP_MAX_SCHEMA_VERSION: usize = 1;
pub const WRITER_QUEUE_CAPACITY: usize = 64;
pub const READ_POOL_SIZE: usize = 4;
pub const BUSY_TIMEOUT_MS: u64 = 5_000;
pub const INITIAL_MIGRATION_SQL: &str = include_str!("../../migrations/0001_initial.sql");

static PRODUCTION_MIGRATIONS: LazyLock<Vec<M<'static>>> =
    LazyLock::new(|| vec![M::up(INITIAL_MIGRATION_SQL).foreign_key_check()]);

/// Returns the production forward-only migration list.
#[must_use]
pub fn production_migrations() -> &'static [M<'static>] {
    PRODUCTION_MIGRATIONS.as_slice()
}

/// Counts of rows transitioned during single-transaction startup recovery (`ADR-013` #5).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct StartupRecoverySummary {
    pub jobs_requeued: u64,
    pub runs_marked_partial: u64,
    pub games_status_synced: u64,
}

/// Live database health and backup reminder snapshot returned by `db_status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DbStatusDto {
    /// One of `"ready"`, `"schema_too_new"`, `"recovery_needed"`, `"unavailable"`.
    pub state: String,
    pub schema_version: u32,
    pub max_schema_version: u32,
    pub db_size_bytes: u64,
    pub db_path: String,
    pub game_count: u64,
    pub startup_recovery: StartupRecoverySummary,
    pub backup_reminder: BackupReminderStatus,
    pub error: Option<AppError>,
}

/// Full read-only integrity check report returned by `db_integrity_check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DbIntegrityReport {
    pub integrity_ok: bool,
    pub integrity_messages: Vec<String>,
    pub foreign_key_errors: u64,
    pub dangling_current_run_ids: u64,
    pub checked_at: String,
}

/// Classifies a startup database [`AppError`] into the UI-facing `db_status` state string.
#[must_use]
pub const fn classify_db_error_state(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::MigrationDowngrade => "schema_too_new",
        ErrorCode::DatabaseCorrupt | ErrorCode::MigrationFailed => "recovery_needed",
        _ => "unavailable",
    }
}

/// Builds a [`DbStatusDto`] when the database could not be opened safely at startup.
#[must_use]
pub fn unavailable_status(data_dir: Option<&Path>, err: AppError) -> DbStatusDto {
    let db_path = data_dir
        .map(|dir| platform::db_path(dir).to_string_lossy().into_owned())
        .unwrap_or_default();
    let db_size_bytes = data_dir
        .map(|dir| total_db_size_bytes(&platform::db_path(dir)))
        .unwrap_or(0);
    DbStatusDto {
        state: classify_db_error_state(err.code).to_string(),
        schema_version: 0,
        max_schema_version: u32::try_from(APP_MAX_SCHEMA_VERSION).unwrap_or(1),
        db_size_bytes,
        db_path,
        game_count: 0,
        startup_recovery: StartupRecoverySummary::default(),
        backup_reminder: compute_backup_reminder(None, 0, 0, SystemTime::now()),
        error: Some(err),
    }
}

/// Owned database handle managing one dedicated writer thread and a read-only pool.
pub struct Database {
    data_dir: PathBuf,
    backups_dir: PathBuf,
    db_path: PathBuf,
    max_schema_version: usize,
    startup_recovery: StartupRecoverySummary,
    writer: WriterHandle,
    readers: ReaderPool,
}

impl Database {
    /// Opens (or initializes) `<data_dir>/chesslab.db` with production migrations.
    pub fn open(data_dir: &Path) -> AppResult<Self> {
        Self::open_with_config(data_dir, production_migrations(), APP_MAX_SCHEMA_VERSION)
    }

    /// Opens `<data_dir>/chesslab.db` with an explicit migration slice (used by tests
    /// to verify pre-migration backup, upgrade, downgrade refusal, and rollback without
    /// introducing fake migrations into production `src-tauri/migrations/`).
    pub fn open_with_config(
        data_dir: &Path,
        migrations: &[M<'_>],
        max_version: usize,
    ) -> AppResult<Self> {
        if migrations.len() != max_version {
            return Err(AppError::internal(
                "Database migration configuration mismatch.",
                Some(format!(
                    "migrations.len()={} != max_version={max_version}",
                    migrations.len()
                )),
            ));
        }

        let validated_dir = platform::data_dir(Some(data_dir))?;
        let backups_dir = platform::backups_dir(&validated_dir);
        let logs_dir = platform::logs_dir(&validated_dir);
        let screenshots_dir = platform::screenshots_dir(&validated_dir);

        for dir in [&validated_dir, &backups_dir, &logs_dir, &screenshots_dir] {
            fs::create_dir_all(dir).map_err(AppError::from)?;
        }

        let db_path = platform::db_path(&validated_dir);
        let mut existed_non_empty = false;
        if let Ok(meta) = fs::symlink_metadata(&db_path) {
            if meta.file_type().is_symlink() {
                return Err(AppError::path_invalid(
                    "Refusing to open a symbolic link as the database file.",
                    Some(db_path.display().to_string()),
                ));
            }
            if !meta.is_file() {
                return Err(AppError::path_invalid(
                    "Database path exists but is not a regular file.",
                    Some(db_path.display().to_string()),
                ));
            }
            existed_non_empty = meta.len() > 0;
        }

        // Pre-flight existing files strictly READ-ONLY so downgrade refusals and corrupt
        // databases remain byte-for-byte untouched on disk.
        let mut needs_backup = false;
        if existed_non_empty {
            let ro_conn = open_read_only_connection(&db_path, BUSY_TIMEOUT_MS)?;
            let raw_version = read_user_version(&ro_conn)?;
            guard_schema_version(raw_version, max_version)?;
            run_quick_check(&ro_conn)?;
            let user_tables = count_user_tables(&ro_conn)?;
            let version_usize = usize::try_from(raw_version).unwrap_or(0);
            needs_backup = (version_usize > 0 && version_usize < max_version)
                || (version_usize == 0 && user_tables > 0);
            drop(ro_conn);
        }

        // Open writer connection without SQLITE_OPEN_URI so `#`/`?` stay literal.
        let writer_flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let writer_conn = Connection::open_with_flags(&db_path, writer_flags)
            .map_err(|err| map_rusqlite_error(err, "open writer SQLite connection"))?;
        let pre_timeout_i64 = i64::try_from(BUSY_TIMEOUT_MS).unwrap_or(5_000);
        writer_conn
            .busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
            .map_err(|err| map_rusqlite_error(err, "configure writer busy_timeout"))?;
        writer_conn
            .pragma_update(None, "busy_timeout", pre_timeout_i64)
            .map_err(|err| map_rusqlite_error(err, "configure writer PRAGMA busy_timeout"))?;

        // Re-check schema version BEFORE setting journal_mode=WAL in case the file changed
        // between pre-flight and writer open, so newer-schema files remain untouched.
        let raw_version = read_user_version(&writer_conn)?;
        guard_schema_version(raw_version, max_version)?;
        let current_version = usize::try_from(raw_version).unwrap_or(0);
        let mut writer_conn = writer_conn;
        configure_writer_pragmas(&writer_conn)?;

        let mut backup_file_name: Option<String> = None;
        if needs_backup {
            let manifest = backup::create_verified_backup_from_conn(
                &writer_conn,
                &backups_dir,
                BackupKind::AutoMigration,
                env!("CARGO_PKG_VERSION"),
                SystemTime::now(),
            )?;
            backup_file_name = Some(manifest.file_name);
        }

        if current_version < max_version {
            // `rusqlite_migration` wraps all pending migrations + `user_version` update
            // inside one atomic transaction and rolls back on failure.
            let migrator = Migrations::from_slice(migrations);
            if let Err(err) = migrator.to_latest(&mut writer_conn) {
                return Err(map_migration_error(err, backup_file_name.as_deref()));
            }
        }

        let startup_recovery = run_startup_recovery(&mut writer_conn, SystemTime::now())?;

        let writer = WriterHandle::spawn(writer_conn, WRITER_QUEUE_CAPACITY)?;
        let readers = ReaderPool::open(&db_path, READ_POOL_SIZE, BUSY_TIMEOUT_MS)?;

        Ok(Self {
            data_dir: validated_dir,
            backups_dir,
            db_path,
            max_schema_version: max_version,
            startup_recovery,
            writer,
            readers,
        })
    }

    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    #[must_use]
    pub fn backups_dir(&self) -> &Path {
        &self.backups_dir
    }

    #[must_use]
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    #[must_use]
    pub const fn max_schema_version(&self) -> usize {
        self.max_schema_version
    }

    #[must_use]
    pub const fn startup_recovery(&self) -> &StartupRecoverySummary {
        &self.startup_recovery
    }

    #[must_use]
    pub const fn reader_pool(&self) -> &ReaderPool {
        &self.readers
    }

    #[must_use]
    pub const fn writer_queue_capacity(&self) -> usize {
        self.writer.queue_capacity()
    }

    /// Executes a read-only closure on a pooled read-only connection.
    pub fn read<T, F>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&Connection) -> AppResult<T>,
    {
        let conn = self.readers.checkout()?;
        f(&conn)
    }

    /// Executes a write closure sequentially on the dedicated bounded writer thread.
    pub fn write<T, F>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
        T: Send + 'static,
    {
        self.writer.execute(f)
    }

    /// Returns live schema, file-size, game-count, startup-recovery, and backup-reminder status.
    pub fn status(&self) -> AppResult<DbStatusDto> {
        let db_path = self.db_path.clone();
        let db_size_bytes = total_db_size_bytes(&db_path);
        let max_schema_version = u32::try_from(self.max_schema_version).unwrap_or(1);
        let startup_recovery = self.startup_recovery.clone();

        let (schema_version, game_count, last_backup_at, games_since_backup) =
            self.read(|conn| {
                let raw_ver = read_user_version(conn)?;
                let ver = u32::try_from(raw_ver.max(0)).unwrap_or(0);
                let games: i64 = if table_exists(conn, "games")? {
                    conn.query_row(
                        "SELECT COUNT(*) FROM games WHERE deleted_at IS NULL;",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|err| map_rusqlite_error(err, "count active games"))?
                } else {
                    0
                };
                let (last_backup, since_backup, _had_corrupt) = if table_exists(conn, "settings")? {
                    settings::read_backup_reminder_settings_lenient(conn)
                } else {
                    (None, 0, false)
                };
                Ok((
                    ver,
                    u64::try_from(games.max(0)).unwrap_or(0),
                    last_backup,
                    since_backup,
                ))
            })?;

        let backup_reminder = compute_backup_reminder(
            last_backup_at.as_deref(),
            games_since_backup,
            game_count,
            SystemTime::now(),
        );

        Ok(DbStatusDto {
            state: "ready".to_string(),
            schema_version,
            max_schema_version,
            db_size_bytes,
            db_path: db_path.to_string_lossy().into_owned(),
            game_count,
            startup_recovery,
            backup_reminder,
            error: None,
        })
    }

    /// Runs `PRAGMA integrity_check`, `pragma_foreign_key_check`, and checks for
    /// dangling `games.current_run_id` references (`ADR-013` #1).
    pub fn integrity_check(&self) -> AppResult<DbIntegrityReport> {
        let checked_at = format_utc_rfc3339(SystemTime::now());
        self.read(|conn| {
            let mut stmt = conn
                .prepare("PRAGMA integrity_check;")
                .map_err(|err| map_rusqlite_error(err, "prepare integrity_check"))?;
            let integrity_messages: Vec<String> = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|err| map_rusqlite_error(err, "query integrity_check"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read integrity_check rows"))?;
            let integrity_ok = integrity_messages.len() == 1 && integrity_messages[0] == "ok";

            let fk_i64: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM pragma_foreign_key_check;",
                    [],
                    |row| row.get(0),
                )
                .map_err(|err| map_rusqlite_error(err, "query pragma_foreign_key_check"))?;
            let foreign_key_errors = u64::try_from(fk_i64.max(0)).unwrap_or(0);

            let dangling_i64: i64 =
                if table_exists(conn, "games")? && table_exists(conn, "analysis_runs")? {
                    conn.query_row(
                        "SELECT COUNT(*) FROM games g \
                     WHERE g.current_run_id IS NOT NULL \
                       AND NOT EXISTS ( \
                         SELECT 1 FROM analysis_runs r \
                         WHERE r.id = g.current_run_id AND r.game_id = g.id \
                       );",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(|err| map_rusqlite_error(err, "query dangling current_run_id"))?
                } else {
                    0
                };
            let dangling_current_run_ids = u64::try_from(dangling_i64.max(0)).unwrap_or(0);

            Ok(DbIntegrityReport {
                integrity_ok,
                integrity_messages,
                foreign_key_errors,
                dangling_current_run_ids,
                checked_at,
            })
        })
    }

    pub fn get_setting(&self, key: &str) -> AppResult<SettingEntryDto> {
        let key_owned = key.to_string();
        self.read(|conn| settings::get_setting(conn, &key_owned))
    }

    pub fn set_setting(&self, key: &str, value_json: &str) -> AppResult<SettingEntryDto> {
        let key_owned = key.to_string();
        let val_owned = value_json.to_string();
        self.write(move |conn| settings::set_setting(conn, &key_owned, &val_owned))
    }

    pub fn get_all_settings(&self) -> AppResult<AppSettingsDto> {
        self.read(settings::get_all_settings)
    }

    /// Creates a verified backup via the dedicated writer thread. Manual backups
    /// also reset `games_since_backup = 0` and update `last_backup_at`.
    pub fn create_backup(&self, kind: BackupKind) -> AppResult<BackupManifest> {
        let backups_dir = self.backups_dir.clone();
        self.write(move |conn| {
            let manifest = backup::create_verified_backup_from_conn(
                conn,
                &backups_dir,
                kind,
                env!("CARGO_PKG_VERSION"),
                SystemTime::now(),
            )?;
            if kind == BackupKind::Manual {
                settings::record_manual_backup(conn, &manifest.created_at)?;
            }
            Ok(manifest)
        })
    }

    pub fn list_backups(&self) -> AppResult<Vec<BackupListEntry>> {
        backup::list_backups(&self.backups_dir)
    }
}

fn configure_writer_pragmas(conn: &Connection) -> AppResult<()> {
    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
        .map_err(|err| map_rusqlite_error(err, "configure writer busy_timeout"))?;
    let timeout_i64 = i64::try_from(BUSY_TIMEOUT_MS).unwrap_or(5_000);
    conn.pragma_update(None, "busy_timeout", timeout_i64)
        .map_err(|err| map_rusqlite_error(err, "configure writer PRAGMA busy_timeout"))?;
    // Database-level pragmas MUST execute outside any transaction.
    let journal: String = conn
        .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
        .map_err(|err| map_rusqlite_error(err, "configure PRAGMA journal_mode=WAL"))?;
    if !journal.eq_ignore_ascii_case("wal") {
        return Err(AppError::internal(
            "SQLite could not enable write-ahead logging (WAL).",
            Some(format!("journal_mode returned {journal:?}")),
        ));
    }
    conn.pragma_update(None, "synchronous", "FULL")
        .map_err(|err| map_rusqlite_error(err, "configure PRAGMA synchronous=FULL"))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|err| map_rusqlite_error(err, "configure writer PRAGMA foreign_keys=ON"))?;
    Ok(())
}

fn read_user_version(conn: &Connection) -> AppResult<i64> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|err| map_rusqlite_error(err, "read PRAGMA user_version"))
}

fn guard_schema_version(raw_version: i64, max_version: usize) -> AppResult<()> {
    if raw_version < 0 {
        return Err(AppError::with_default_recovery(
            ErrorCode::DatabaseCorrupt,
            "Database schema version is invalid (negative).",
            Some(format!("PRAGMA user_version={raw_version}")),
        ));
    }
    let version = usize::try_from(raw_version).unwrap_or(usize::MAX);
    if version > max_version {
        return Err(AppError::with_default_recovery(
            ErrorCode::MigrationDowngrade,
            "This database was created by a newer CHESSLAB version.",
            Some(format!(
                "database schema version {version} > supported {max_version}"
            )),
        ));
    }
    Ok(())
}

fn run_quick_check(conn: &Connection) -> AppResult<()> {
    let mut stmt = conn
        .prepare("PRAGMA quick_check;")
        .map_err(|err| map_rusqlite_error(err, "prepare PRAGMA quick_check"))?;
    let rows: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|err| map_rusqlite_error(err, "run PRAGMA quick_check"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read PRAGMA quick_check row"))?;
    if rows.len() != 1 || rows[0] != "ok" {
        return Err(AppError::with_default_recovery(
            ErrorCode::DatabaseCorrupt,
            "The database failed its startup integrity check.",
            Some(rows.join("; ")),
        ));
    }
    Ok(())
}

fn count_user_tables(conn: &Connection) -> AppResult<u64> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%';",
            [],
            |row| row.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "count user tables"))?;
    Ok(u64::try_from(count.max(0)).unwrap_or(0))
}

fn table_exists(conn: &Connection, table: &str) -> AppResult<bool> {
    let exists: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1);",
            params![table],
            |row| row.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "check table existence"))?;
    Ok(exists != 0)
}

fn total_db_size_bytes(db_path: &Path) -> u64 {
    let main = fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    let mut wal_os = db_path.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal = fs::metadata(PathBuf::from(wal_os))
        .map(|m| m.len())
        .unwrap_or(0);
    main.saturating_add(wal)
}

/// Runs startup recovery inside a single transaction (`docs/SPEC.md` Part 6.3, `ADR-013` #5):
/// - `analysis_jobs`: `running` -> `queued` (updates `updated_at`)
/// - `analysis_runs`: `running` -> `partial` (keeps `finished_at` untouched / NULL)
/// - `games.analysis_status` synced for affected games.
fn run_startup_recovery(
    conn: &mut Connection,
    now: SystemTime,
) -> AppResult<StartupRecoverySummary> {
    if !table_exists(conn, "analysis_jobs")?
        || !table_exists(conn, "analysis_runs")?
        || !table_exists(conn, "games")?
    {
        return Ok(StartupRecoverySummary::default());
    }

    let now_ts = format_utc_rfc3339(now);
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin startup recovery transaction"))?;

    let affected_games: Vec<i64> = {
        let mut stmt = tx
            .prepare(
                "SELECT DISTINCT game_id FROM analysis_jobs WHERE status = 'running' \
                 UNION \
                 SELECT DISTINCT game_id FROM analysis_runs WHERE status = 'running';",
            )
            .map_err(|err| map_rusqlite_error(err, "select games for startup recovery"))?;
        stmt.query_map([], |row| row.get::<_, i64>(0))
            .map_err(|err| map_rusqlite_error(err, "query games for startup recovery"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read game_id for startup recovery"))?
    };

    let jobs_requeued =
        tx.execute(
            "UPDATE analysis_jobs SET status = 'queued', updated_at = ?1 WHERE status = 'running';",
            params![&now_ts],
        )
        .map_err(|err| map_rusqlite_error(err, "requeue running analysis_jobs"))? as u64;

    let runs_marked_partial = tx
        .execute(
            "UPDATE analysis_runs SET status = 'partial' WHERE status = 'running';",
            [],
        )
        .map_err(|err| map_rusqlite_error(err, "mark running analysis_runs partial"))?
        as u64;

    let mut games_status_synced = 0u64;
    for game_id in affected_games {
        let has_complete_current: i64 = tx
            .query_row(
                "SELECT EXISTS( \
                   SELECT 1 FROM games g \
                   JOIN analysis_runs r ON r.id = g.current_run_id AND r.game_id = g.id \
                   WHERE g.id = ?1 AND r.status = 'complete' \
                 );",
                params![game_id],
                |row| row.get(0),
            )
            .map_err(|err| map_rusqlite_error(err, "check complete current run"))?;

        let target_status = if has_complete_current != 0 {
            Some("complete")
        } else {
            let has_active_job: i64 = tx
                .query_row(
                    "SELECT EXISTS( \
                       SELECT 1 FROM analysis_jobs \
                       WHERE game_id = ?1 AND status IN ('queued','running','paused') \
                     );",
                    params![game_id],
                    |row| row.get(0),
                )
                .map_err(|err| map_rusqlite_error(err, "check active analysis job"))?;
            if has_active_job != 0 {
                Some("queued")
            } else {
                let has_partial_run: i64 = tx
                    .query_row(
                        "SELECT EXISTS( \
                           SELECT 1 FROM analysis_runs \
                           WHERE game_id = ?1 AND status = 'partial' \
                         );",
                        params![game_id],
                        |row| row.get(0),
                    )
                    .map_err(|err| map_rusqlite_error(err, "check partial analysis run"))?;
                if has_partial_run != 0 {
                    Some("partial")
                } else {
                    None
                }
            }
        };

        if let Some(status) = target_status {
            let changed = tx
                .execute(
                    "UPDATE games SET analysis_status = ?1, updated_at = ?2 \
                     WHERE id = ?3 AND analysis_status != ?1;",
                    params![status, &now_ts, game_id],
                )
                .map_err(|err| map_rusqlite_error(err, "sync game analysis_status"))?;
            games_status_synced = games_status_synced.saturating_add(changed as u64);
        }
    }

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit startup recovery transaction"))?;

    Ok(StartupRecoverySummary {
        jobs_requeued,
        runs_marked_partial,
        games_status_synced,
    })
}
