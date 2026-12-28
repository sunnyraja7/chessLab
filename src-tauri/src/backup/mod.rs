// SPDX-License-Identifier: GPL-3.0-or-later

//! Verified SQLite backup creation, manifest enumeration, retention pruning,
//! and backup reminder calculations (`docs/SPEC.md` Part 15.2, `ADR-005`).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;
use uuid::Uuid;

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::{format_utc_compact, format_utc_rfc3339, parse_utc_rfc3339_secs};

pub mod clbackup;

pub use self::clbackup::{
    CLBACKUP_ARCHIVE_VERSION, CLBACKUP_DB_ENTRY, CLBACKUP_FORMAT_NAME, CLBACKUP_MANIFEST_ENTRY,
    CLBACKUP_REPERTOIRES_ENTRY, CLBACKUP_SCREENSHOTS_PREFIX, ClbackupFileEntry, ClbackupManifest,
    ClbackupOptions, ClbackupRestoreLimits, ClbackupRestoreResult, ClbackupVerifyResult,
    DEFAULT_MAX_ARCHIVE_ENTRIES, DEFAULT_MAX_ARCHIVE_RATIO, DEFAULT_MAX_ENTRY_BYTES,
    DEFAULT_MAX_TOTAL_EXTRACTED_BYTES, create_clbackup, restore_clbackup, verify_clbackup,
};

pub const MAX_AUTO_SNAPSHOTS: usize = 5;
pub const BACKUP_REMINDER_DAYS: u64 = 14;
pub const BACKUP_REMINDER_GAMES: u64 = 25;
const HASH_CHUNK_BYTES: usize = 64 * 1024;
const BACKUP_PAGES_PER_STEP: i32 = 128;
const BACKUP_PAUSE_MS: u64 = 2;
const BACKUP_BUSY_TIMEOUT_MS: u64 = 5_000;
const MANIFEST_SUFFIX: &str = ".manifest.json";

/// Core tables counted in every backup manifest (present tables are counted so
/// pre-v1 migration snapshots also succeed cleanly).
const CORE_TABLES: &[&str] = &[
    "settings",
    "identities",
    "import_batches",
    "games",
    "game_tags",
    "moves",
    "engine_evals",
    "analysis_runs",
    "move_analysis",
    "motifs",
    "analysis_jobs",
    "notes",
    "bookmarks",
    "user_variations",
    "journal_entries",
    "repertoires",
    "repertoire_moves",
    "puzzles",
    "puzzle_attempts",
    "activity_log",
    "screenshot_sessions",
];

/// Origin classification of a local backup snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackupKind {
    Manual,
    AutoMigration,
    AutoRestore,
    AutoBulkDelete,
}

impl BackupKind {
    #[must_use]
    pub const fn as_slug(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AutoMigration => "auto_migration",
            Self::AutoRestore => "auto_restore",
            Self::AutoBulkDelete => "auto_bulk_delete",
        }
    }

    #[must_use]
    pub const fn is_auto(self) -> bool {
        !matches!(self, Self::Manual)
    }
}

/// Companion `.manifest.json` written atomically alongside every verified `.db` backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BackupManifest {
    pub file_name: String,
    pub app_version: String,
    pub schema_version: u32,
    pub created_at: String,
    pub kind: BackupKind,
    pub sha256: String,
    pub size_bytes: u64,
    pub row_counts: BTreeMap<String, u64>,
}

/// Entry surfaced by `backup_list`, including corrupt or incomplete pairs honestly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BackupListEntry {
    pub file_name: String,
    pub manifest_file_name: String,
    pub manifest: Option<BackupManifest>,
    /// One of `"valid"`, `"corrupt_manifest"`, `"missing_db"`, `"size_mismatch"`.
    pub status: String,
    pub error: Option<String>,
}

/// Result of checking whether the user should be reminded to create a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BackupReminderStatus {
    pub should_remind: bool,
    pub days_since_backup: Option<u64>,
    pub games_since_backup: u64,
    pub last_backup_at: Option<String>,
    pub total_games: u64,
}

/// Details returned after verifying a standalone SQLite backup file read-only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedBackupInfo {
    pub schema_version: u32,
    pub sha256: String,
    pub size_bytes: u64,
    pub row_counts: BTreeMap<String, u64>,
}

struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
            let wal = sidecar_path(&self.path, "-wal");
            let shm = sidecar_path(&self.path, "-shm");
            let journal = sidecar_path(&self.path, "-journal");
            let _ = fs::remove_file(wal);
            let _ = fs::remove_file(shm);
            let _ = fs::remove_file(journal);
        }
    }
}

pub(crate) fn sidecar_path(base: &Path, suffix: &str) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// Rejects path traversal, separators, drive letters, NUL bytes, control characters,
/// and leading/trailing whitespace or dots in backup filenames.
pub fn validate_backup_file_name(file_name: &str) -> AppResult<()> {
    if file_name.is_empty() || file_name.trim() != file_name {
        return Err(AppError::backup_path_invalid(
            "Backup filename cannot be empty or have surrounding whitespace.",
            None::<String>,
        ));
    }
    if file_name == "."
        || file_name == ".."
        || file_name.contains("..")
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains(':')
        || file_name.starts_with('.')
        || file_name.ends_with('.')
        || file_name.bytes().any(|b| b == 0)
        || file_name.chars().any(char::is_control)
    {
        return Err(AppError::backup_path_invalid(
            "Backup filename contains forbidden path characters.",
            Some(format!("rejected filename={file_name:?}")),
        ));
    }
    Ok(())
}

/// Resolves `file_name` strictly as a direct non-symlink child of `backups_dir`.
pub fn resolve_backup_child(backups_dir: &Path, file_name: &str) -> AppResult<PathBuf> {
    validate_backup_file_name(file_name)?;
    let candidate = backups_dir.join(file_name);

    match fs::symlink_metadata(&candidate) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(AppError::backup_path_invalid(
                    "Backup path must not be a symbolic link.",
                    Some(format!("symlink={file_name}")),
                ));
            }
            let canonical_dir = fs::canonicalize(backups_dir).map_err(|err| {
                AppError::backup_path_invalid(
                    "Could not resolve the backups directory.",
                    Some(err.to_string()),
                )
            })?;
            let canonical_child = fs::canonicalize(&candidate).map_err(|err| {
                AppError::backup_path_invalid(
                    "Could not resolve the backup file path.",
                    Some(err.to_string()),
                )
            })?;
            if canonical_child.parent() != Some(canonical_dir.as_path()) {
                return Err(AppError::backup_path_invalid(
                    "Backup file resolves outside ChessLabData/backups.",
                    Some(format!("filename={file_name}")),
                ));
            }
            Ok(canonical_child)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(candidate),
        Err(err) => Err(AppError::from(err)),
    }
}

/// Streams a file in 64 KiB chunks to compute its lowercase SHA-256 hex digest.
pub fn compute_file_sha256(path: &Path) -> AppResult<(String, u64)> {
    let mut file = File::open(path).map_err(|err| {
        AppError::backup_failed(
            "Could not read backup file to compute checksum.",
            Some(err.to_string()),
        )
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_CHUNK_BYTES];
    let mut total: u64 = 0;

    loop {
        let read = file.read(&mut buf).map_err(|err| {
            AppError::backup_failed(
                "Failed while reading backup file for checksum.",
                Some(err.to_string()),
            )
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        total = total.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
    }

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok((hex, total))
}

fn sync_existing_file(path: &Path) -> AppResult<()> {
    let file = OpenOptions::new().write(true).open(path).map_err(|err| {
        AppError::backup_failed(
            "Could not open temporary backup file for durability sync.",
            Some(err.to_string()),
        )
    })?;
    file.sync_all().map_err(|err| {
        AppError::backup_failed(
            "Could not flush temporary backup file to disk.",
            Some(err.to_string()),
        )
    })
}

/// Verifies a standalone SQLite backup file using a fresh read-only connection
/// (never follows symlinks and never enables URI parsing).
pub fn verify_backup_file(
    db_file_path: &Path,
    expected_schema_version: Option<i64>,
) -> AppResult<VerifiedBackupInfo> {
    let meta = fs::symlink_metadata(db_file_path).map_err(|err| {
        AppError::backup_verify_failed(
            "Backup database file is missing or unreadable.",
            Some(err.to_string()),
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(AppError::backup_path_invalid(
            "Refusing to verify a symbolic link as a backup database.",
            None::<String>,
        ));
    }
    if !meta.is_file() {
        return Err(AppError::backup_verify_failed(
            "Backup target is not a regular file.",
            None::<String>,
        ));
    }

    let (schema_version, row_counts) = {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let conn = Connection::open_with_flags(db_file_path, flags)
            .map_err(|err| map_rusqlite_error(err, "open backup for verification"))?;
        conn.busy_timeout(Duration::from_millis(BACKUP_BUSY_TIMEOUT_MS))
            .map_err(|err| map_rusqlite_error(err, "backup busy_timeout"))?;
        conn.pragma_update(None, "busy_timeout", BACKUP_BUSY_TIMEOUT_MS as i64)
            .map_err(|err| map_rusqlite_error(err, "backup PRAGMA busy_timeout"))?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|err| map_rusqlite_error(err, "backup PRAGMA foreign_keys"))?;

        let integrity_rows = query_integrity_check(&conn)?;
        if integrity_rows.len() != 1 || integrity_rows[0] != "ok" {
            return Err(AppError::backup_verify_failed(
                "Backup failed SQLite integrity check.",
                Some(integrity_rows.join("; ")),
            ));
        }

        let fk_errors = count_foreign_key_errors(&conn)?;
        if fk_errors > 0 {
            return Err(AppError::backup_verify_failed(
                "Backup failed SQLite foreign-key check.",
                Some(format!("{fk_errors} foreign-key violation(s)")),
            ));
        }

        let raw_version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(|err| map_rusqlite_error(err, "backup PRAGMA user_version"))?;
        if raw_version < 0 {
            return Err(AppError::backup_verify_failed(
                "Backup contains an invalid negative schema version.",
                Some(format!("user_version={raw_version}")),
            ));
        }
        if let Some(expected) = expected_schema_version
            && raw_version != expected
        {
            return Err(AppError::backup_verify_failed(
                "Backup schema version does not match the source database.",
                Some(format!("expected={expected}, actual={raw_version}")),
            ));
        }
        let schema_version = u32::try_from(raw_version).map_err(|_| {
            AppError::backup_verify_failed(
                "Backup schema version is out of supported range.",
                Some(format!("user_version={raw_version}")),
            )
        })?;

        let row_counts = collect_row_counts(&conn)?;
        (schema_version, row_counts)
    };

    let (sha256, size_bytes) = compute_file_sha256(db_file_path)?;
    Ok(VerifiedBackupInfo {
        schema_version,
        sha256,
        size_bytes,
        row_counts,
    })
}

fn query_integrity_check(conn: &Connection) -> AppResult<Vec<String>> {
    let mut stmt = conn
        .prepare("PRAGMA integrity_check;")
        .map_err(|err| map_rusqlite_error(err, "prepare PRAGMA integrity_check"))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|err| map_rusqlite_error(err, "run PRAGMA integrity_check"))?;
    let mut messages = Vec::new();
    for row in rows {
        messages.push(row.map_err(|err| map_rusqlite_error(err, "read integrity_check row"))?);
    }
    Ok(messages)
}

fn count_foreign_key_errors(conn: &Connection) -> AppResult<u64> {
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_foreign_key_check;",
            [],
            |row| row.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "run pragma_foreign_key_check"))?;
    Ok(u64::try_from(count.max(0)).unwrap_or(0))
}

fn collect_row_counts(conn: &Connection) -> AppResult<BTreeMap<String, u64>> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%';",
        )
        .map_err(|err| map_rusqlite_error(err, "list tables for backup manifest"))?;
    let existing: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|err| map_rusqlite_error(err, "query tables for backup manifest"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read table name"))?;

    let mut counts = BTreeMap::new();
    for &table in CORE_TABLES {
        if existing.iter().any(|name| name == table) {
            // `table` comes exclusively from the hardcoded `CORE_TABLES` allowlist.
            let sql = format!("SELECT COUNT(*) FROM \"{table}\";");
            let count: i64 = conn
                .query_row(&sql, [], |row| row.get(0))
                .map_err(|err| map_rusqlite_error(err, "count backup table rows"))?;
            counts.insert(table.to_string(), u64::try_from(count.max(0)).unwrap_or(0));
        }
    }
    Ok(counts)
}

/// Creates a verified standalone SQLite backup + `.manifest.json` using the
/// SQLite online backup API (`rusqlite::backup::Backup`), then atomically renames
/// both files into `backups_dir`.
pub fn create_verified_backup_from_conn(
    src_conn: &Connection,
    backups_dir: &Path,
    kind: BackupKind,
    app_version: &str,
    now: SystemTime,
) -> AppResult<BackupManifest> {
    fs::create_dir_all(backups_dir).map_err(|err| {
        let mapped = AppError::from(err);
        if matches!(
            mapped.code,
            ErrorCode::DiskFull | ErrorCode::StorageReadOnly
        ) {
            mapped
        } else {
            AppError::backup_failed("Could not create the backups directory.", mapped.detail)
        }
    })?;

    let expected_version: i64 = src_conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|err| map_rusqlite_error(err, "read source PRAGMA user_version"))?;
    if expected_version < 0 {
        return Err(AppError::backup_failed(
            "Source database has an invalid negative schema version.",
            Some(format!("user_version={expected_version}")),
        ));
    }

    let created_at = format_utc_rfc3339(now);
    let compact_ts = format_utc_compact(now);
    let short_id = &Uuid::new_v4().simple().to_string()[..8];
    let base_name = format!("chesslab-{}-{compact_ts}-{short_id}", kind.as_slug());
    let final_db_name = format!("{base_name}.db");
    let final_manifest_name = format!("{base_name}{MANIFEST_SUFFIX}");
    validate_backup_file_name(&final_db_name)?;
    validate_backup_file_name(&final_manifest_name)?;

    let tmp_db_path = backups_dir.join(format!(".{base_name}.tmp.db"));
    let tmp_manifest_path = backups_dir.join(format!(".{base_name}.tmp{MANIFEST_SUFFIX}"));
    let final_db_path = backups_dir.join(&final_db_name);
    let final_manifest_path = backups_dir.join(&final_manifest_name);

    let mut tmp_db_guard = TempFileGuard::new(tmp_db_path.clone());
    let mut tmp_manifest_guard = TempFileGuard::new(tmp_manifest_path.clone());

    {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let mut dst_conn = Connection::open_with_flags(&tmp_db_path, flags)
            .map_err(|err| map_backup_sqlite_error(err, "create temporary backup database"))?;
        dst_conn
            .busy_timeout(Duration::from_millis(BACKUP_BUSY_TIMEOUT_MS))
            .map_err(|err| map_backup_sqlite_error(err, "set backup destination timeout"))?;

        {
            let backup = rusqlite::backup::Backup::new(src_conn, &mut dst_conn)
                .map_err(|err| map_backup_sqlite_error(err, "initialize SQLite online backup"))?;
            backup
                .run_to_completion(
                    BACKUP_PAGES_PER_STEP,
                    Duration::from_millis(BACKUP_PAUSE_MS),
                    None,
                )
                .map_err(|err| map_backup_sqlite_error(err, "copy database pages for backup"))?;
        }

        // Convert backup header away from WAL so the backup stays a single self-contained `.db` file.
        dst_conn
            .pragma_update(None, "journal_mode", "DELETE")
            .map_err(|err| map_backup_sqlite_error(err, "switch backup to single-file journal"))?;
    }

    sync_existing_file(&tmp_db_path)?;

    let verified = verify_backup_file(&tmp_db_path, Some(expected_version))?;
    let manifest = BackupManifest {
        file_name: final_db_name,
        app_version: app_version.to_string(),
        schema_version: verified.schema_version,
        created_at,
        kind,
        sha256: verified.sha256,
        size_bytes: verified.size_bytes,
        row_counts: verified.row_counts,
    };

    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|err| {
        AppError::backup_failed(
            "Could not serialize backup manifest.",
            Some(err.to_string()),
        )
    })?;
    {
        let mut manifest_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_manifest_path)
            .map_err(|err| {
                let mapped = AppError::from(err);
                if matches!(
                    mapped.code,
                    ErrorCode::DiskFull | ErrorCode::StorageReadOnly
                ) {
                    mapped
                } else {
                    AppError::backup_failed(
                        "Could not create temporary backup manifest.",
                        mapped.detail,
                    )
                }
            })?;
        manifest_file.write_all(&manifest_bytes).map_err(|err| {
            let mapped = AppError::from(err);
            if matches!(
                mapped.code,
                ErrorCode::DiskFull | ErrorCode::StorageReadOnly
            ) {
                mapped
            } else {
                AppError::backup_failed("Could not write temporary backup manifest.", mapped.detail)
            }
        })?;
        manifest_file.sync_all().map_err(|err| {
            AppError::backup_failed(
                "Could not flush temporary backup manifest to disk.",
                Some(err.to_string()),
            )
        })?;
    }

    fs::rename(&tmp_db_path, &final_db_path).map_err(|err| {
        AppError::backup_failed(
            "Could not finalize verified backup database file.",
            Some(err.to_string()),
        )
    })?;
    tmp_db_guard.disarm();

    if let Err(err) = fs::rename(&tmp_manifest_path, &final_manifest_path) {
        let _ = fs::remove_file(&final_db_path);
        return Err(AppError::backup_failed(
            "Could not finalize verified backup manifest file.",
            Some(err.to_string()),
        ));
    }
    tmp_manifest_guard.disarm();

    if kind.is_auto() {
        let _ = prune_auto_backups(backups_dir, MAX_AUTO_SNAPSHOTS);
    }

    Ok(manifest)
}

fn map_backup_sqlite_error(err: rusqlite::Error, context: &str) -> AppError {
    let mapped = map_rusqlite_error(err, context);
    if matches!(
        mapped.code,
        ErrorCode::DiskFull
            | ErrorCode::StorageReadOnly
            | ErrorCode::DatabaseReadOnly
            | ErrorCode::DatabaseLocked
            | ErrorCode::DatabaseCorrupt
    ) {
        mapped
    } else {
        AppError::backup_failed("Failed to create a verified local backup.", mapped.detail)
    }
}

/// Deletes automatic snapshots (`auto_migration`, `auto_restore`, `auto_bulk_delete`)
/// beyond the newest `keep` entries. Manual backups and corrupt manifests are never removed.
pub fn prune_auto_backups(backups_dir: &Path, keep: usize) -> AppResult<usize> {
    if !backups_dir.exists() {
        return Ok(0);
    }
    let mut autos: Vec<(String, String, String)> = Vec::new();
    for entry in fs::read_dir(backups_dir).map_err(AppError::from)? {
        let entry = entry.map_err(AppError::from)?;
        let Ok(manifest_name) = entry.file_name().into_string() else {
            continue;
        };
        if manifest_name.starts_with('.') || !manifest_name.ends_with(MANIFEST_SUFFIX) {
            continue;
        }
        let Ok(manifest_path) = resolve_backup_child(backups_dir, &manifest_name) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<BackupManifest>(&raw) else {
            continue;
        };
        if !manifest.kind.is_auto() {
            continue;
        }
        if validate_backup_file_name(&manifest.file_name).is_err() {
            continue;
        }
        autos.push((manifest.created_at, manifest.file_name, manifest_name));
    }

    autos.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

    let mut removed = 0usize;
    for (_, db_name, manifest_name) in autos.into_iter().skip(keep) {
        if let Ok(db_path) = resolve_backup_child(backups_dir, &db_name)
            && db_path.exists()
        {
            let _ = fs::remove_file(&db_path);
        }
        if let Ok(manifest_path) = resolve_backup_child(backups_dir, &manifest_name)
            && manifest_path.exists()
        {
            let _ = fs::remove_file(&manifest_path);
            removed += 1;
        }
    }
    Ok(removed)
}

/// Enumerates backup manifests inside `backups_dir` safely, rejecting symlinks
/// and traversal filenames without panicking. Sorted newest-first.
pub fn list_backups(backups_dir: &Path) -> AppResult<Vec<BackupListEntry>> {
    if !backups_dir.exists() {
        return Ok(Vec::new());
    }

    let mut entries = Vec::new();
    for dir_entry in fs::read_dir(backups_dir).map_err(AppError::from)? {
        let dir_entry = dir_entry.map_err(AppError::from)?;
        let Ok(manifest_name) = dir_entry.file_name().into_string() else {
            continue;
        };
        if manifest_name.starts_with('.') || !manifest_name.ends_with(MANIFEST_SUFFIX) {
            continue;
        }

        let manifest_path = match resolve_backup_child(backups_dir, &manifest_name) {
            Ok(path) => path,
            Err(err) => {
                entries.push(BackupListEntry {
                    file_name: manifest_name.trim_end_matches(MANIFEST_SUFFIX).to_string(),
                    manifest_file_name: manifest_name,
                    manifest: None,
                    status: "corrupt_manifest".to_string(),
                    error: Some(err.message),
                });
                continue;
            }
        };

        let raw = match fs::read_to_string(&manifest_path) {
            Ok(text) => text,
            Err(_) => {
                entries.push(BackupListEntry {
                    file_name: manifest_name.trim_end_matches(MANIFEST_SUFFIX).to_string(),
                    manifest_file_name: manifest_name,
                    manifest: None,
                    status: "corrupt_manifest".to_string(),
                    error: Some("Backup manifest file could not be read.".to_string()),
                });
                continue;
            }
        };

        let manifest: BackupManifest = match serde_json::from_str(&raw) {
            Ok(parsed) => parsed,
            Err(_) => {
                entries.push(BackupListEntry {
                    file_name: manifest_name.trim_end_matches(MANIFEST_SUFFIX).to_string(),
                    manifest_file_name: manifest_name,
                    manifest: None,
                    status: "corrupt_manifest".to_string(),
                    error: Some("Backup manifest JSON is malformed.".to_string()),
                });
                continue;
            }
        };

        let db_path = match resolve_backup_child(backups_dir, &manifest.file_name) {
            Ok(path) => path,
            Err(err) => {
                entries.push(BackupListEntry {
                    file_name: manifest.file_name.clone(),
                    manifest_file_name: manifest_name,
                    manifest: None,
                    status: "corrupt_manifest".to_string(),
                    error: Some(err.message),
                });
                continue;
            }
        };

        match fs::symlink_metadata(&db_path) {
            Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
                if meta.len() == manifest.size_bytes {
                    entries.push(BackupListEntry {
                        file_name: manifest.file_name.clone(),
                        manifest_file_name: manifest_name,
                        manifest: Some(manifest),
                        status: "valid".to_string(),
                        error: None,
                    });
                } else {
                    entries.push(BackupListEntry {
                        file_name: manifest.file_name.clone(),
                        manifest_file_name: manifest_name,
                        manifest: Some(manifest),
                        status: "size_mismatch".to_string(),
                        error: Some(
                            "Backup file size does not match the recorded manifest.".to_string(),
                        ),
                    });
                }
            }
            _ => {
                entries.push(BackupListEntry {
                    file_name: manifest.file_name.clone(),
                    manifest_file_name: manifest_name,
                    manifest: Some(manifest),
                    status: "missing_db".to_string(),
                    error: Some(
                        "Backup database file referenced by this manifest is missing.".to_string(),
                    ),
                });
            }
        }
    }

    entries.sort_by(|a, b| match (&a.manifest, &b.manifest) {
        (Some(ma), Some(mb)) => mb
            .created_at
            .cmp(&ma.created_at)
            .then_with(|| mb.file_name.cmp(&ma.file_name)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.manifest_file_name.cmp(&b.manifest_file_name),
    });

    Ok(entries)
}

/// Computes backup reminder state (`docs/SPEC.md` Part 15.2).
/// Brand-new 0-game databases never trigger a false reminder.
#[must_use]
pub fn compute_backup_reminder(
    last_backup_at: Option<&str>,
    games_since_backup: u64,
    total_games: u64,
    now: SystemTime,
) -> BackupReminderStatus {
    let now_secs = parse_utc_rfc3339_secs(&format_utc_rfc3339(now)).unwrap_or(0);
    let days_since_backup = last_backup_at
        .and_then(parse_utc_rfc3339_secs)
        .map(|then_secs| {
            let diff = now_secs.saturating_sub(then_secs).max(0);
            u64::try_from(diff / 86_400).unwrap_or(0)
        });

    let should_remind = total_games > 0
        && (days_since_backup.is_some_and(|days| days >= BACKUP_REMINDER_DAYS)
            || games_since_backup >= BACKUP_REMINDER_GAMES);

    BackupReminderStatus {
        should_remind,
        days_since_backup,
        games_since_backup,
        last_backup_at: last_backup_at.map(ToString::to_string),
        total_games,
    }
}
