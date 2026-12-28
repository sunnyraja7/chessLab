// SPDX-License-Identifier: GPL-3.0-or-later

//! Full `.clbackup` zip archive creation, verification, and atomic restore with
//! strict zip-slip, symlink, absolute-path, duplicate-entry, and zip-bomb
//! rejection (`docs/SPEC.md` Parts 15.1, 15.2).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::{format_utc_compact, format_utc_rfc3339};
use crate::platform;

use super::{
    BackupKind, BackupManifest, VerifiedBackupInfo, compute_file_sha256,
    create_verified_backup_from_conn, sidecar_path, verify_backup_file,
};

pub const CLBACKUP_FORMAT_NAME: &str = "chesslab-clbackup";
pub const CLBACKUP_ARCHIVE_VERSION: u32 = 1;
pub const CLBACKUP_MANIFEST_ENTRY: &str = "manifest.json";
pub const CLBACKUP_DB_ENTRY: &str = "chesslab.db";
pub const CLBACKUP_REPERTOIRES_ENTRY: &str = "repertoires.json";
pub const CLBACKUP_SCREENSHOTS_PREFIX: &str = "screenshots/";

pub const DEFAULT_MAX_ARCHIVE_ENTRIES: usize = 10_000;
pub const DEFAULT_MAX_ENTRY_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const DEFAULT_MAX_TOTAL_EXTRACTED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const DEFAULT_MAX_ARCHIVE_RATIO: u64 = 200;
const RATIO_CHECK_MIN_UNCOMPRESSED_BYTES: u64 = 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const COPY_CHUNK_BYTES: usize = 64 * 1024;
const BACKUP_PAGES_PER_STEP: i32 = 128;
const BACKUP_PAUSE_MS: u64 = 2;
const BACKUP_BUSY_TIMEOUT_MS: u64 = 5_000;

/// Options controlling optional attachments inside a `.clbackup` archive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClbackupOptions {
    /// When `Some(dir)`, regular non-symlink files inside `dir` are packed under `screenshots/`.
    pub screenshots_dir: Option<PathBuf>,
    /// When `true`, exports `repertoires` and `repertoire_moves` as `repertoires.json`.
    pub include_repertoires: bool,
}

/// Security limits enforced during `.clbackup` verification and extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClbackupRestoreLimits {
    pub max_entries: usize,
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    pub max_compression_ratio: u64,
}

impl Default for ClbackupRestoreLimits {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_ARCHIVE_ENTRIES,
            max_entry_bytes: DEFAULT_MAX_ENTRY_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_EXTRACTED_BYTES,
            max_compression_ratio: DEFAULT_MAX_ARCHIVE_RATIO,
        }
    }
}

/// Metadata entry for an optional file packaged inside a `.clbackup` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClbackupFileEntry {
    pub archive_path: String,
    pub sha256: String,
    pub size_bytes: u64,
}

/// Manifest JSON stored at `manifest.json` inside every `.clbackup` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClbackupManifest {
    pub format: String,
    pub archive_version: u32,
    pub app_version: String,
    pub schema_version: u32,
    pub created_at: String,
    pub db_file: String,
    pub db_sha256: String,
    pub db_size_bytes: u64,
    pub row_counts: BTreeMap<String, u64>,
    pub included_screenshots: bool,
    pub screenshot_files: Vec<ClbackupFileEntry>,
    pub included_repertoires: bool,
    pub repertoires_file: Option<ClbackupFileEntry>,
}

/// Verification summary returned by [`verify_clbackup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClbackupVerifyResult {
    pub manifest: ClbackupManifest,
    pub verified_db: VerifiedBackupInfo,
    pub entry_count: usize,
}

/// Outcome returned by [`restore_clbackup`] after atomic swap and post-swap verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClbackupRestoreResult {
    pub manifest: ClbackupManifest,
    /// Verified `auto_restore` backup manifest when the previous live DB was healthy.
    pub safety_backup: Option<BackupManifest>,
    /// File name inside `<target_data_dir>/backups` preserving the previous live DB
    /// (including raw copy fallback when restoring over a corrupt DB).
    pub safety_backup_file_name: Option<String>,
    pub restored_db_path: PathBuf,
    pub restored_screenshots_count: usize,
    pub repertoires_json_bytes: Option<Vec<u8>>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RepertoireBundle {
    repertoires: Vec<RepertoireRow>,
    repertoire_moves: Vec<RepertoireMoveRow>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RepertoireRow {
    id: i64,
    name: String,
    color: String,
    created_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct RepertoireMoveRow {
    id: i64,
    repertoire_id: i64,
    position_key: String,
    fen: String,
    uci: String,
    san: String,
    is_preferred: i64,
    note: Option<String>,
}

struct TempDirGuard {
    path: PathBuf,
    armed: bool,
}

impl TempDirGuard {
    fn create(parent: &Path, prefix: &str) -> AppResult<Self> {
        let dir = parent.join(format!(".{prefix}-{}", Uuid::new_v4().simple()));
        fs::create_dir(&dir).map_err(|err| {
            AppError::backup_failed(
                "Could not create temporary staging directory.",
                Some(format!("{}: {err}", dir.display())),
            )
        })?;
        Ok(Self {
            path: dir,
            armed: true,
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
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
        }
    }
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn bytes_sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn sync_dir_best_effort(dir: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Validates a relative archive entry name strictly against zip-slip traversal,
/// absolute Unix/Windows paths, backslashes, drive letters, NUL/control bytes,
/// `.` / `..` components, symlinks, and special Unix file types.
fn validate_entry_path_string(raw_name: &str, allow_dir_slash: bool) -> AppResult<String> {
    if raw_name.is_empty() {
        return Err(AppError::backup_path_invalid(
            "Archive contains an empty entry path.",
            None::<String>,
        ));
    }
    if raw_name.bytes().any(|b| b == 0) || raw_name.chars().any(char::is_control) {
        return Err(AppError::backup_path_invalid(
            "Archive entry contains forbidden control or NUL characters.",
            Some(format!("entry={raw_name:?}")),
        ));
    }
    if raw_name.contains('\\') || raw_name.contains(':') {
        return Err(AppError::backup_path_invalid(
            "Archive entry contains forbidden Windows path separators or drive prefix.",
            Some(format!("entry={raw_name:?}")),
        ));
    }
    if raw_name.starts_with('/') {
        return Err(AppError::backup_path_invalid(
            "Archive entry uses an absolute path and was rejected.",
            Some(format!("entry={raw_name:?}")),
        ));
    }

    let trimmed = if allow_dir_slash {
        raw_name.trim_end_matches('/')
    } else {
        raw_name
    };
    if trimmed.is_empty() {
        return Err(AppError::backup_path_invalid(
            "Archive entry path resolves to empty.",
            Some(format!("entry={raw_name:?}")),
        ));
    }
    if trimmed.contains("//") {
        return Err(AppError::backup_path_invalid(
            "Archive entry contains empty path segments.",
            Some(format!("entry={raw_name:?}")),
        ));
    }

    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(AppError::backup_path_invalid(
                "Archive entry attempts path traversal and was rejected.",
                Some(format!("entry={raw_name:?}")),
            ));
        }
    }

    let path = Path::new(trimmed);
    for comp in path.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(AppError::backup_path_invalid(
                "Archive entry contains non-normal path components.",
                Some(format!("entry={raw_name:?}")),
            ));
        }
    }

    Ok(trimmed.to_string())
}

fn is_allowed_archive_entry(normalized: &str) -> bool {
    if normalized == CLBACKUP_MANIFEST_ENTRY
        || normalized == CLBACKUP_DB_ENTRY
        || normalized == CLBACKUP_REPERTOIRES_ENTRY
    {
        return true;
    }
    if let Some(rest) = normalized.strip_prefix(CLBACKUP_SCREENSHOTS_PREFIX) {
        return !rest.is_empty();
    }
    false
}

fn check_unix_mode_is_safe(entry_name: &str, mode: Option<u32>, is_dir: bool) -> AppResult<()> {
    let Some(m) = mode else {
        return Ok(());
    };
    let file_type = m & 0o170000;
    if file_type == 0 {
        return Ok(());
    }
    if file_type == 0o120000 {
        return Err(AppError::backup_path_invalid(
            "Archive contains a symbolic link and was rejected.",
            Some(format!("entry={entry_name:?}")),
        ));
    }
    let expected = if is_dir { 0o040000 } else { 0o100000 };
    if file_type != expected {
        return Err(AppError::backup_path_invalid(
            "Archive contains an unsupported special file type.",
            Some(format!("entry={entry_name:?}, mode={m:#o}")),
        ));
    }
    Ok(())
}

fn check_declared_size_and_ratio(
    entry_name: &str,
    declared_size: u64,
    compressed_size: u64,
    limits: &ClbackupRestoreLimits,
) -> AppResult<()> {
    if declared_size > limits.max_entry_bytes {
        return Err(AppError::backup_verify_failed(
            "Backup archive entry exceeds the maximum allowed size.",
            Some(format!(
                "entry={entry_name:?}, size={declared_size}, limit={}",
                limits.max_entry_bytes
            )),
        ));
    }
    if entry_name == CLBACKUP_MANIFEST_ENTRY && declared_size > MAX_MANIFEST_BYTES {
        return Err(AppError::backup_verify_failed(
            "Backup manifest exceeds the maximum allowed size.",
            Some(format!("size={declared_size}")),
        ));
    }
    if declared_size >= RATIO_CHECK_MIN_UNCOMPRESSED_BYTES && compressed_size > 0 {
        let ratio = declared_size / compressed_size;
        if ratio > limits.max_compression_ratio {
            return Err(AppError::backup_verify_failed(
                "Backup archive entry has a suspicious compression ratio and was rejected.",
                Some(format!(
                    "entry={entry_name:?}, ratio={ratio}, limit={}",
                    limits.max_compression_ratio
                )),
            ));
        }
    }
    Ok(())
}

fn export_repertoires_json(conn: &Connection) -> AppResult<Option<Vec<u8>>> {
    let has_rep: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'repertoires');",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let has_moves: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'repertoire_moves');",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if has_rep == 0 || has_moves == 0 {
        return Ok(None);
    }

    let mut rep_stmt = conn
        .prepare("SELECT id, name, color, created_at FROM repertoires ORDER BY id ASC;")
        .map_err(|err| {
            AppError::backup_failed(
                "Failed to query repertoires for backup.",
                Some(err.to_string()),
            )
        })?;
    let repertoires = rep_stmt
        .query_map([], |r| {
            Ok(RepertoireRow {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(|err| {
            AppError::backup_failed(
                "Failed to read repertoires for backup.",
                Some(err.to_string()),
            )
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| {
            AppError::backup_failed("Failed to collect repertoires.", Some(err.to_string()))
        })?;

    let mut mv_stmt = conn
        .prepare(
            "SELECT id, repertoire_id, position_key, fen, uci, san, is_preferred, note \
             FROM repertoire_moves ORDER BY id ASC;",
        )
        .map_err(|err| {
            AppError::backup_failed(
                "Failed to query repertoire moves for backup.",
                Some(err.to_string()),
            )
        })?;
    let repertoire_moves = mv_stmt
        .query_map([], |r| {
            Ok(RepertoireMoveRow {
                id: r.get(0)?,
                repertoire_id: r.get(1)?,
                position_key: r.get(2)?,
                fen: r.get(3)?,
                uci: r.get(4)?,
                san: r.get(5)?,
                is_preferred: r.get(6)?,
                note: r.get(7)?,
            })
        })
        .map_err(|err| {
            AppError::backup_failed(
                "Failed to read repertoire moves for backup.",
                Some(err.to_string()),
            )
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| {
            AppError::backup_failed("Failed to collect repertoire moves.", Some(err.to_string()))
        })?;

    let bundle = RepertoireBundle {
        repertoires,
        repertoire_moves,
    };
    let bytes = serde_json::to_vec_pretty(&bundle).map_err(|err| {
        AppError::backup_failed(
            "Failed to serialize repertoires for backup.",
            Some(err.to_string()),
        )
    })?;
    Ok(Some(bytes))
}

fn collect_screenshot_files(root: &Path) -> AppResult<Vec<(PathBuf, String)>> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let meta = fs::symlink_metadata(root).map_err(AppError::from)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(AppError::backup_path_invalid(
            "Screenshots directory must be a regular non-symlink folder.",
            Some(root.display().to_string()),
        ));
    }

    let mut stack = vec![(root.to_path_buf(), String::new())];
    let mut files = Vec::new();
    while let Some((dir, rel_prefix)) = stack.pop() {
        let mut entries: Vec<_> = fs::read_dir(&dir)
            .map_err(AppError::from)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(AppError::from)?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let entry_meta = fs::symlink_metadata(&path).map_err(AppError::from)?;
            if entry_meta.file_type().is_symlink() {
                continue;
            }
            let rel = if rel_prefix.is_empty() {
                name
            } else {
                format!("{rel_prefix}/{name}")
            };
            if entry_meta.is_dir() {
                stack.push((path, rel));
            } else if entry_meta.is_file() {
                let archive_path = format!("{CLBACKUP_SCREENSHOTS_PREFIX}{rel}");
                let normalized = validate_entry_path_string(&archive_path, false)?;
                files.push((path, normalized));
            }
        }
    }
    files.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(files)
}

fn write_file_into_zip<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    archive_path: &str,
    disk_path: &Path,
    options: SimpleFileOptions,
) -> AppResult<()> {
    zip.start_file(archive_path, options).map_err(|err| {
        AppError::backup_failed(
            "Could not start backup archive entry.",
            Some(format!("{archive_path}: {err}")),
        )
    })?;
    let mut file = File::open(disk_path).map_err(AppError::from)?;
    let mut buf = vec![0u8; COPY_CHUNK_BYTES];
    loop {
        let read = file.read(&mut buf).map_err(AppError::from)?;
        if read == 0 {
            break;
        }
        zip.write_all(&buf[..read]).map_err(|err| {
            AppError::backup_failed(
                "Could not write backup archive entry data.",
                Some(format!("{archive_path}: {err}")),
            )
        })?;
    }
    Ok(())
}

fn snapshot_connection_to_file(src_conn: &Connection, dst_path: &Path) -> AppResult<i64> {
    let expected_version: i64 = src_conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|err| {
            AppError::backup_failed(
                "Could not read source database schema version.",
                Some(err.to_string()),
            )
        })?;
    if expected_version < 0 {
        return Err(AppError::backup_failed(
            "Source database has an invalid negative schema version.",
            Some(format!("user_version={expected_version}")),
        ));
    }

    {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let mut dst_conn = Connection::open_with_flags(dst_path, flags).map_err(|err| {
            AppError::backup_failed(
                "Could not create temporary SQLite snapshot.",
                Some(err.to_string()),
            )
        })?;
        dst_conn
            .busy_timeout(Duration::from_millis(BACKUP_BUSY_TIMEOUT_MS))
            .map_err(|err| {
                AppError::backup_failed(
                    "Could not configure temporary snapshot timeout.",
                    Some(err.to_string()),
                )
            })?;
        {
            let backup = rusqlite::backup::Backup::new(src_conn, &mut dst_conn).map_err(|err| {
                AppError::backup_failed(
                    "Could not initialize SQLite online backup.",
                    Some(err.to_string()),
                )
            })?;
            backup
                .run_to_completion(
                    BACKUP_PAGES_PER_STEP,
                    Duration::from_millis(BACKUP_PAUSE_MS),
                    None,
                )
                .map_err(|err| {
                    AppError::backup_failed(
                        "Could not copy SQLite pages for backup.",
                        Some(err.to_string()),
                    )
                })?;
        }
        dst_conn
            .pragma_update(None, "journal_mode", "DELETE")
            .map_err(|err| {
                AppError::backup_failed(
                    "Could not switch snapshot to single-file journal mode.",
                    Some(err.to_string()),
                )
            })?;
    }

    OpenOptions::new()
        .write(true)
        .open(dst_path)
        .and_then(|f| f.sync_all())
        .map_err(|err| {
            AppError::backup_failed(
                "Could not flush SQLite snapshot to disk.",
                Some(err.to_string()),
            )
        })?;

    Ok(expected_version)
}

/// Creates a verified `.clbackup` zip archive atomically at `archive_path`.
pub fn create_clbackup(
    src_conn: &Connection,
    archive_path: &Path,
    options: &ClbackupOptions,
    app_version: &str,
    now: SystemTime,
) -> AppResult<ClbackupManifest> {
    let parent = archive_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            AppError::backup_path_invalid(
                "Archive destination path must include a parent directory.",
                Some(archive_path.display().to_string()),
            )
        })?;
    fs::create_dir_all(parent).map_err(AppError::from)?;

    if let Ok(meta) = fs::symlink_metadata(archive_path)
        && meta.file_type().is_symlink()
    {
        return Err(AppError::backup_path_invalid(
            "Refusing to overwrite a symbolic link as a backup archive.",
            Some(archive_path.display().to_string()),
        ));
    }

    let staging = TempDirGuard::create(parent, "clbackup-create")?;
    let snapshot_path = staging.path().join(CLBACKUP_DB_ENTRY);
    let expected_version = snapshot_connection_to_file(src_conn, &snapshot_path)?;
    let verified = verify_backup_file(&snapshot_path, Some(expected_version))?;

    let screenshot_sources = match options.screenshots_dir.as_deref() {
        Some(dir) => collect_screenshot_files(dir)?,
        None => Vec::new(),
    };
    let mut screenshot_entries = Vec::with_capacity(screenshot_sources.len());
    for (disk_path, rel_archive_path) in &screenshot_sources {
        let (sha256, size_bytes) = compute_file_sha256(disk_path)?;
        screenshot_entries.push(ClbackupFileEntry {
            archive_path: rel_archive_path.clone(),
            sha256,
            size_bytes,
        });
    }

    let repertoires_bytes = if options.include_repertoires {
        export_repertoires_json(src_conn)?
    } else {
        None
    };
    let repertoires_file = repertoires_bytes.as_ref().map(|bytes| ClbackupFileEntry {
        archive_path: CLBACKUP_REPERTOIRES_ENTRY.to_string(),
        sha256: bytes_sha256_hex(bytes),
        size_bytes: bytes.len() as u64,
    });

    let manifest = ClbackupManifest {
        format: CLBACKUP_FORMAT_NAME.to_string(),
        archive_version: CLBACKUP_ARCHIVE_VERSION,
        app_version: app_version.to_string(),
        schema_version: verified.schema_version,
        created_at: format_utc_rfc3339(now),
        db_file: CLBACKUP_DB_ENTRY.to_string(),
        db_sha256: verified.sha256,
        db_size_bytes: verified.size_bytes,
        row_counts: verified.row_counts,
        included_screenshots: options.screenshots_dir.is_some(),
        screenshot_files: screenshot_entries,
        included_repertoires: repertoires_file.is_some(),
        repertoires_file,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|err| {
        AppError::backup_failed(
            "Could not serialize .clbackup manifest.",
            Some(err.to_string()),
        )
    })?;

    let tmp_archive_path = parent.join(format!(".clbackup-{}.tmp", Uuid::new_v4().simple()));
    let mut tmp_archive_guard = TempFileGuard::new(tmp_archive_path.clone());
    {
        let tmp_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_archive_path)
            .map_err(AppError::from)?;
        let mut zip = ZipWriter::new(tmp_file);
        let zip_opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        zip.start_file(CLBACKUP_MANIFEST_ENTRY, zip_opts)
            .map_err(|err| {
                AppError::backup_failed(
                    "Could not write manifest entry to .clbackup archive.",
                    Some(err.to_string()),
                )
            })?;
        zip.write_all(&manifest_bytes).map_err(AppError::from)?;

        write_file_into_zip(&mut zip, CLBACKUP_DB_ENTRY, &snapshot_path, zip_opts)?;

        if let Some(bytes) = repertoires_bytes.as_deref() {
            zip.start_file(CLBACKUP_REPERTOIRES_ENTRY, zip_opts)
                .map_err(|err| {
                    AppError::backup_failed(
                        "Could not write repertoires entry to .clbackup archive.",
                        Some(err.to_string()),
                    )
                })?;
            zip.write_all(bytes).map_err(AppError::from)?;
        }

        for (disk_path, rel_archive_path) in &screenshot_sources {
            write_file_into_zip(&mut zip, rel_archive_path, disk_path, zip_opts)?;
        }

        let finished_file = zip.finish().map_err(|err| {
            AppError::backup_failed(
                "Could not finalize .clbackup zip archive.",
                Some(err.to_string()),
            )
        })?;
        finished_file.sync_all().map_err(|err| {
            AppError::backup_failed(
                "Could not flush .clbackup zip archive.",
                Some(err.to_string()),
            )
        })?;
    }

    fs::rename(&tmp_archive_path, archive_path).map_err(|err| {
        AppError::backup_failed(
            "Could not finalize .clbackup archive at destination path.",
            Some(err.to_string()),
        )
    })?;
    tmp_archive_guard.disarm();
    sync_dir_best_effort(parent);

    Ok(manifest)
}

struct ExtractedArchive {
    manifest: ClbackupManifest,
    verified_db: VerifiedBackupInfo,
    extracted_db_path: PathBuf,
    extracted_screenshots: Vec<String>,
    repertoires_bytes: Option<Vec<u8>>,
    entry_count: usize,
}

fn ensure_archive_is_regular_file(archive_path: &Path) -> AppResult<()> {
    let meta = fs::symlink_metadata(archive_path).map_err(|err| {
        AppError::backup_verify_failed(
            "Backup archive file is missing or unreadable.",
            Some(err.to_string()),
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(AppError::backup_path_invalid(
            "Refusing to open a symbolic link as a backup archive.",
            Some(archive_path.display().to_string()),
        ));
    }
    if !meta.is_file() {
        return Err(AppError::backup_verify_failed(
            "Backup archive path is not a regular file.",
            Some(archive_path.display().to_string()),
        ));
    }
    Ok(())
}

fn extract_and_verify_into(
    archive_path: &Path,
    staging_dir: &Path,
    limits: &ClbackupRestoreLimits,
) -> AppResult<ExtractedArchive> {
    ensure_archive_is_regular_file(archive_path)?;

    let file = File::open(archive_path).map_err(AppError::from)?;
    let mut archive = ZipArchive::new(file).map_err(|err| {
        AppError::backup_verify_failed(
            "Selected file is not a valid .clbackup zip archive.",
            Some(err.to_string()),
        )
    })?;

    if archive.has_duplicate_names() {
        return Err(AppError::backup_verify_failed(
            "Archive contains duplicate entry paths.",
            Some("central directory contains duplicate file names"),
        ));
    }

    let entry_count = archive.len();
    if entry_count > limits.max_entries {
        return Err(AppError::backup_verify_failed(
            "Backup archive contains too many entries.",
            Some(format!(
                "entries={entry_count}, limit={}",
                limits.max_entries
            )),
        ));
    }

    let canonical_staging = fs::canonicalize(staging_dir).map_err(|err| {
        AppError::backup_failed(
            "Could not resolve temporary extraction directory.",
            Some(err.to_string()),
        )
    })?;

    let mut seen_entries = BTreeSet::new();
    let mut extracted_files = BTreeSet::new();
    let mut total_extracted: u64 = 0;

    for idx in 0..entry_count {
        let mut entry = archive.by_index(idx).map_err(|err| {
            AppError::backup_verify_failed(
                "Could not read entry from backup archive.",
                Some(format!("index={idx}: {err}")),
            )
        })?;

        let raw_name = entry
            .name()
            .map_err(|err| {
                AppError::backup_path_invalid(
                    "Archive entry name is not valid UTF-8.",
                    Some(err.to_string()),
                )
            })?
            .into_owned();
        let is_dir = entry.is_dir();

        if entry.is_symlink() {
            return Err(AppError::backup_path_invalid(
                "Archive contains a symbolic link and was rejected.",
                Some(format!("entry={raw_name:?}")),
            ));
        }
        check_unix_mode_is_safe(&raw_name, entry.unix_mode(), is_dir)?;

        let normalized = validate_entry_path_string(&raw_name, is_dir)?;
        if entry.enclosed_name().is_none() {
            return Err(AppError::backup_path_invalid(
                "Archive entry failed path-containment validation.",
                Some(format!("entry={raw_name:?}")),
            ));
        }
        if !is_allowed_archive_entry(&normalized) {
            return Err(AppError::backup_path_invalid(
                "Archive contains an unexpected file path outside allowed backup contents.",
                Some(format!("entry={normalized:?}")),
            ));
        }
        if !seen_entries.insert(normalized.clone()) {
            return Err(AppError::backup_verify_failed(
                "Archive contains duplicate entry paths.",
                Some(format!("entry={normalized:?}")),
            ));
        }

        if is_dir {
            continue;
        }

        check_declared_size_and_ratio(&normalized, entry.size(), entry.compressed_size(), limits)?;

        let dest_path = staging_dir.join(&normalized);
        let dest_parent = dest_path.parent().ok_or_else(|| {
            AppError::backup_path_invalid(
                "Archive entry target has no parent directory.",
                Some(format!("entry={normalized:?}")),
            )
        })?;
        fs::create_dir_all(dest_parent).map_err(AppError::from)?;
        let canonical_parent = fs::canonicalize(dest_parent).map_err(AppError::from)?;
        if !canonical_parent.starts_with(&canonical_staging) {
            return Err(AppError::backup_path_invalid(
                "Archive entry resolved outside the temporary extraction directory.",
                Some(format!("entry={normalized:?}")),
            ));
        }

        let mut out_file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest_path)
            .map_err(AppError::from)?;
        let mut buf = vec![0u8; COPY_CHUNK_BYTES];
        let mut entry_written: u64 = 0;

        loop {
            let read = entry.read(&mut buf).map_err(|err| {
                AppError::backup_verify_failed(
                    "Failed while decompressing backup archive entry.",
                    Some(format!("entry={normalized:?}: {err}")),
                )
            })?;
            if read == 0 {
                break;
            }
            let chunk_len = u64::try_from(read).unwrap_or(u64::MAX);
            entry_written = entry_written.saturating_add(chunk_len);
            total_extracted = total_extracted.saturating_add(chunk_len);

            if entry_written > limits.max_entry_bytes
                || (normalized == CLBACKUP_MANIFEST_ENTRY && entry_written > MAX_MANIFEST_BYTES)
            {
                return Err(AppError::backup_verify_failed(
                    "Backup archive entry exceeded the maximum allowed uncompressed size.",
                    Some(format!(
                        "entry={normalized:?}, actual>{}",
                        limits.max_entry_bytes
                    )),
                ));
            }
            if total_extracted > limits.max_total_bytes {
                return Err(AppError::backup_verify_failed(
                    "Backup archive exceeded the maximum total extracted size.",
                    Some(format!("limit={}", limits.max_total_bytes)),
                ));
            }

            out_file.write_all(&buf[..read]).map_err(AppError::from)?;
        }
        out_file.sync_all().map_err(AppError::from)?;
        extracted_files.insert(normalized);
    }

    let manifest_path = staging_dir.join(CLBACKUP_MANIFEST_ENTRY);
    if !extracted_files.contains(CLBACKUP_MANIFEST_ENTRY) {
        return Err(AppError::backup_verify_failed(
            "Backup archive is missing manifest.json.",
            None::<String>,
        ));
    }
    let manifest_raw = fs::read_to_string(&manifest_path).map_err(|err| {
        AppError::backup_verify_failed(
            "Could not read manifest.json from backup archive.",
            Some(err.to_string()),
        )
    })?;
    let manifest: ClbackupManifest = serde_json::from_str(&manifest_raw).map_err(|err| {
        AppError::backup_verify_failed(
            "Backup archive manifest.json is malformed.",
            Some(err.to_string()),
        )
    })?;

    if manifest.format != CLBACKUP_FORMAT_NAME {
        return Err(AppError::backup_verify_failed(
            "Unrecognized backup archive format.",
            Some(format!("format={:?}", manifest.format)),
        ));
    }
    if manifest.archive_version != CLBACKUP_ARCHIVE_VERSION {
        return Err(AppError::backup_verify_failed(
            "Unsupported backup archive version.",
            Some(format!("archive_version={}", manifest.archive_version)),
        ));
    }
    if manifest.db_file != CLBACKUP_DB_ENTRY {
        return Err(AppError::backup_path_invalid(
            "Manifest database entry name must be chesslab.db.",
            Some(format!("db_file={:?}", manifest.db_file)),
        ));
    }
    if !is_valid_sha256_hex(&manifest.db_sha256) {
        return Err(AppError::backup_verify_failed(
            "Manifest database SHA-256 checksum is invalid.",
            None::<String>,
        ));
    }
    if !extracted_files.contains(CLBACKUP_DB_ENTRY) {
        return Err(AppError::backup_verify_failed(
            "Backup archive is missing chesslab.db.",
            None::<String>,
        ));
    }

    let extracted_db_path = staging_dir.join(CLBACKUP_DB_ENTRY);
    let (actual_db_sha, actual_db_size) = compute_file_sha256(&extracted_db_path)?;
    if actual_db_size != manifest.db_size_bytes {
        return Err(AppError::backup_verify_failed(
            "Extracted database size does not match manifest.json.",
            Some(format!(
                "expected={actual_db_size} vs manifest={}",
                manifest.db_size_bytes
            )),
        ));
    }
    if !actual_db_sha.eq_ignore_ascii_case(&manifest.db_sha256) {
        return Err(AppError::backup_verify_failed(
            "Extracted database SHA-256 checksum does not match manifest.json.",
            Some(format!(
                "expected={}, actual={actual_db_sha}",
                manifest.db_sha256
            )),
        ));
    }

    let verified_db =
        verify_backup_file(&extracted_db_path, Some(i64::from(manifest.schema_version)))?;
    if verified_db.row_counts != manifest.row_counts {
        return Err(AppError::backup_verify_failed(
            "Extracted database row counts do not match manifest.json.",
            None::<String>,
        ));
    }

    let mut expected_entries = BTreeSet::new();
    expected_entries.insert(CLBACKUP_MANIFEST_ENTRY.to_string());
    expected_entries.insert(CLBACKUP_DB_ENTRY.to_string());

    let repertoires_bytes = if let Some(ref rep_entry) = manifest.repertoires_file {
        let norm_rep = validate_entry_path_string(&rep_entry.archive_path, false)?;
        if norm_rep != CLBACKUP_REPERTOIRES_ENTRY || !is_valid_sha256_hex(&rep_entry.sha256) {
            return Err(AppError::backup_verify_failed(
                "Manifest repertoires entry metadata is invalid.",
                Some(format!("path={norm_rep:?}")),
            ));
        }
        let rep_path = staging_dir.join(&norm_rep);
        if !extracted_files.contains(&norm_rep) {
            return Err(AppError::backup_verify_failed(
                "Backup archive is missing repertoires.json declared in manifest.json.",
                None::<String>,
            ));
        }
        let (sha, size) = compute_file_sha256(&rep_path)?;
        if size != rep_entry.size_bytes || !sha.eq_ignore_ascii_case(&rep_entry.sha256) {
            return Err(AppError::backup_verify_failed(
                "Repertoires file checksum or size does not match manifest.json.",
                None::<String>,
            ));
        }
        expected_entries.insert(norm_rep);
        Some(fs::read(&rep_path).map_err(AppError::from)?)
    } else {
        None
    };

    let mut extracted_screenshots = Vec::with_capacity(manifest.screenshot_files.len());
    for shot in &manifest.screenshot_files {
        let norm_shot = validate_entry_path_string(&shot.archive_path, false)?;
        if !norm_shot.starts_with(CLBACKUP_SCREENSHOTS_PREFIX) || !is_valid_sha256_hex(&shot.sha256)
        {
            return Err(AppError::backup_verify_failed(
                "Manifest screenshot entry metadata is invalid.",
                Some(format!("path={norm_shot:?}")),
            ));
        }
        if !extracted_files.contains(&norm_shot) {
            return Err(AppError::backup_verify_failed(
                "Backup archive is missing a screenshot declared in manifest.json.",
                Some(format!("entry={norm_shot:?}")),
            ));
        }
        let shot_path = staging_dir.join(&norm_shot);
        let (sha, size) = compute_file_sha256(&shot_path)?;
        if size != shot.size_bytes || !sha.eq_ignore_ascii_case(&shot.sha256) {
            return Err(AppError::backup_verify_failed(
                "Screenshot checksum or size does not match manifest.json.",
                Some(format!("entry={norm_shot:?}")),
            ));
        }
        expected_entries.insert(norm_shot.clone());
        extracted_screenshots.push(norm_shot);
    }

    if extracted_files != expected_entries {
        return Err(AppError::backup_verify_failed(
            "Backup archive contains undeclared files not listed in manifest.json.",
            None::<String>,
        ));
    }

    Ok(ExtractedArchive {
        manifest,
        verified_db,
        extracted_db_path,
        extracted_screenshots,
        repertoires_bytes,
        entry_count,
    })
}

/// Verifies a `.clbackup` archive strictly without touching the live database.
pub fn verify_clbackup(
    archive_path: &Path,
    limits: &ClbackupRestoreLimits,
) -> AppResult<ClbackupVerifyResult> {
    let temp_parent = std::env::temp_dir();
    let staging = TempDirGuard::create(&temp_parent, "chesslab-clbackup-verify")?;
    let extracted = extract_and_verify_into(archive_path, staging.path(), limits)?;
    Ok(ClbackupVerifyResult {
        manifest: extracted.manifest,
        verified_db: extracted.verified_db,
        entry_count: extracted.entry_count,
    })
}

fn create_safety_backup_if_live_exists(
    live_db: &Path,
    backups_dir: &Path,
    app_version: &str,
    now: SystemTime,
) -> AppResult<(Option<BackupManifest>, Option<String>, Option<String>)> {
    let Ok(meta) = fs::symlink_metadata(live_db) else {
        return Ok((None, None, None));
    };
    if meta.file_type().is_symlink() {
        return Err(AppError::backup_path_invalid(
            "Existing live database path is a symbolic link.",
            Some(live_db.display().to_string()),
        ));
    }
    if !meta.is_file() || meta.len() == 0 {
        return Ok((None, None, None));
    }

    fs::create_dir_all(backups_dir).map_err(AppError::from)?;

    let ro_flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let online_res = Connection::open_with_flags(live_db, ro_flags).inspect(|conn| {
        let _ = conn.busy_timeout(Duration::from_millis(BACKUP_BUSY_TIMEOUT_MS));
    });

    if let Ok(conn) = online_res
        && let Ok(manifest) = create_verified_backup_from_conn(
            &conn,
            backups_dir,
            BackupKind::AutoRestore,
            app_version,
            now,
        )
    {
        let file_name = manifest.file_name.clone();
        return Ok((Some(manifest), Some(file_name), None));
    }

    // Fallback when restoring over a damaged/unreadable live DB: preserve the raw bytes
    // verbatim (including sidecars if present) so recovery never destroys the previous copy.
    let raw_name = format!(
        "chesslab-corrupt-prerestore-{}-{}.db",
        format_utc_compact(now),
        &Uuid::new_v4().simple().to_string()[..8]
    );
    let raw_dest = backups_dir.join(&raw_name);
    fs::copy(live_db, &raw_dest).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::RestoreFailed,
            "Could not create a safety copy of the existing database before restoring.",
            Some(err.to_string()),
        )
    })?;
    for suffix in ["-wal", "-shm"] {
        let src_sidecar = sidecar_path(live_db, suffix);
        if src_sidecar.exists() {
            let _ = fs::copy(&src_sidecar, sidecar_path(&raw_dest, suffix));
        }
    }
    Ok((
        None,
        Some(raw_name.clone()),
        Some(format!(
            "Existing database could not be snapshotted online; raw safety copy saved as {raw_name}."
        )),
    ))
}

fn swap_sidecars_aside(live_db: &Path, prev_db: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut moved = Vec::new();
    for suffix in ["-wal", "-shm", "-journal"] {
        let src = sidecar_path(live_db, suffix);
        if src.exists() {
            let dst = sidecar_path(prev_db, suffix);
            if fs::rename(&src, &dst).is_ok() {
                moved.push((src, dst));
            }
        }
    }
    moved
}

fn restore_sidecars(moved: &[(PathBuf, PathBuf)]) {
    for (src, dst) in moved {
        let _ = fs::rename(dst, src);
    }
}

fn remove_sidecar_backups(moved: &[(PathBuf, PathBuf)]) {
    for (_src, dst) in moved {
        let _ = fs::remove_file(dst);
    }
}

fn swap_screenshots(
    staging_dir: &Path,
    extracted_screenshots: &[String],
    target_screenshots_dir: &Path,
) -> AppResult<usize> {
    if extracted_screenshots.is_empty() {
        return Ok(0);
    }
    let parent = target_screenshots_dir
        .parent()
        .unwrap_or_else(|| Path::new("."));
    let temp_new = TempDirGuard::create(parent, "screenshots-new")?;

    for rel_archive in extracted_screenshots {
        let sub = rel_archive
            .strip_prefix(CLBACKUP_SCREENSHOTS_PREFIX)
            .ok_or_else(|| {
                AppError::backup_path_invalid(
                    "Invalid screenshot path inside archive.",
                    Some(rel_archive.clone()),
                )
            })?;
        let src = staging_dir.join(rel_archive);
        let dst = temp_new.path().join(sub);
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p).map_err(AppError::from)?;
        }
        fs::copy(&src, &dst).map_err(AppError::from)?;
    }

    let backup_old = parent.join(format!(".screenshots-prev-{}", Uuid::new_v4().simple()));
    let had_existing = target_screenshots_dir.exists();
    if had_existing {
        fs::rename(target_screenshots_dir, &backup_old).map_err(AppError::from)?;
    }

    if let Err(err) = fs::rename(temp_new.path(), target_screenshots_dir) {
        if had_existing {
            let _ = fs::rename(&backup_old, target_screenshots_dir);
        }
        return Err(AppError::with_default_recovery(
            ErrorCode::RestoreFailed,
            "Failed to swap restored screenshots into place.",
            Some(err.to_string()),
        ));
    }

    let mut temp_new = temp_new;
    temp_new.armed = false;
    if had_existing {
        let _ = fs::remove_dir_all(&backup_old);
    }
    Ok(extracted_screenshots.len())
}

/// Safely restores a `.clbackup` archive into `target_data_dir`:
/// 1. Extracts into a private staging directory on the same filesystem while
///    enforcing strict zip-slip, symlink, absolute-path, duplicate, and zip-bomb checks.
/// 2. Verifies manifest, SHA-256 digests, `integrity_check`, `foreign_key_check`,
///    and row counts, refusing schema downgrades (`MigrationDowngrade`).
/// 3. Captures a safety backup of the current live DB (`auto_restore`, pruned to 5;
///    raw copy fallback if the live DB is corrupt).
/// 4. Atomically swaps the restored DB in place (moving old `-wal`/`-shm` aside),
///    opens and re-verifies the swapped file, and rolls back automatically on failure.
///
/// Callers must close active connections to `<target_data_dir>/chesslab.db` first.
pub fn restore_clbackup(
    archive_path: &Path,
    target_data_dir: &Path,
    max_supported_schema_version: u32,
    limits: &ClbackupRestoreLimits,
    app_version: &str,
    now: SystemTime,
) -> AppResult<ClbackupRestoreResult> {
    let backups_dir = platform::backups_dir(target_data_dir);
    let live_db = platform::db_path(target_data_dir);
    let screenshots_dir = platform::screenshots_dir(target_data_dir);
    fs::create_dir_all(target_data_dir).map_err(AppError::from)?;
    fs::create_dir_all(&backups_dir).map_err(AppError::from)?;

    let staging = TempDirGuard::create(target_data_dir, "clbackup-restore")?;
    let extracted = extract_and_verify_into(archive_path, staging.path(), limits)?;

    if extracted.manifest.schema_version > max_supported_schema_version {
        return Err(AppError::with_default_recovery(
            ErrorCode::MigrationDowngrade,
            "This backup was created by a newer CHESSLAB version.",
            Some(format!(
                "backup schema version {} > supported {max_supported_schema_version}",
                extracted.manifest.schema_version
            )),
        ));
    }

    let mut warnings = Vec::new();
    let (safety_backup, safety_backup_file_name, safety_warning) =
        create_safety_backup_if_live_exists(&live_db, &backups_dir, app_version, now)?;
    if let Some(w) = safety_warning {
        warnings.push(w);
    }

    let staged_swap_db =
        target_data_dir.join(format!(".chesslab-restore-{}.db", Uuid::new_v4().simple()));
    let mut staged_guard = TempFileGuard::new(staged_swap_db.clone());
    fs::rename(&extracted.extracted_db_path, &staged_swap_db)
        .or_else(|_| fs::copy(&extracted.extracted_db_path, &staged_swap_db).map(|_| ()))
        .map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::RestoreFailed,
                "Could not stage verified database for atomic swap.",
                Some(err.to_string()),
            )
        })?;
    OpenOptions::new()
        .write(true)
        .open(&staged_swap_db)
        .and_then(|f| f.sync_all())
        .map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::RestoreFailed,
                "Could not flush staged database to disk.",
                Some(err.to_string()),
            )
        })?;

    let prev_db = target_data_dir.join(format!(".chesslab-prev-{}.db", Uuid::new_v4().simple()));
    let had_live_db = live_db.exists();
    if had_live_db {
        fs::rename(&live_db, &prev_db).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::RestoreFailed,
                "Could not move the existing database aside for atomic swap.",
                Some(err.to_string()),
            )
        })?;
    }
    let moved_sidecars = swap_sidecars_aside(&live_db, &prev_db);

    if let Err(err) = fs::rename(&staged_swap_db, &live_db) {
        if had_live_db {
            let _ = fs::rename(&prev_db, &live_db);
        }
        restore_sidecars(&moved_sidecars);
        return Err(AppError::with_default_recovery(
            ErrorCode::RestoreFailed,
            "Failed to swap restored database into place; previous database preserved.",
            Some(err.to_string()),
        ));
    }
    staged_guard.disarm();
    sync_dir_best_effort(target_data_dir);

    if let Err(verify_err) =
        verify_backup_file(&live_db, Some(i64::from(extracted.manifest.schema_version)))
    {
        let _ = fs::remove_file(&live_db);
        if had_live_db {
            let _ = fs::rename(&prev_db, &live_db);
        }
        restore_sidecars(&moved_sidecars);
        sync_dir_best_effort(target_data_dir);
        return Err(AppError::with_default_recovery(
            ErrorCode::RestoreFailed,
            "Restored database failed post-swap verification; previous database was restored.",
            verify_err.detail,
        ));
    }

    if had_live_db {
        let _ = fs::remove_file(&prev_db);
    }
    remove_sidecar_backups(&moved_sidecars);

    let restored_screenshots_count = swap_screenshots(
        staging.path(),
        &extracted.extracted_screenshots,
        &screenshots_dir,
    )?;

    Ok(ClbackupRestoreResult {
        manifest: extracted.manifest,
        safety_backup,
        safety_backup_file_name,
        restored_db_path: live_db,
        restored_screenshots_count,
        repertoires_json_bytes: extracted.repertoires_bytes,
        warnings,
    })
}
