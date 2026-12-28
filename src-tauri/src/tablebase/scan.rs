// SPDX-License-Identifier: GPL-3.0-or-later

//! Local Syzygy directory validation, scanning, classification, and `tb_set_id` hashing.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shakmaty::{ByRole, Chess};
use shakmaty_syzygy::{Syzygy, Tablebase};
use ts_rs::TS;

use crate::error::{AppError, AppResult, ErrorCode};
use crate::tablebase::{DTZ_EXTENSION, MAX_TABLE_PIECES, MIN_TABLE_PIECES, WDL_EXTENSION};

const TB_SET_HASH_DOMAIN: &[u8] = b"chesslab-syzygy-tb-set-v1\0";
const SYZYGY_SIZE_MODULUS: u64 = 64;
const SYZYGY_SIZE_REMAINDER: u64 = 16;
const MAGIC_LEN: usize = 4;

/// Metric stored in a Syzygy table file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TableFileKind {
    Wdl,
    Dtz,
}

impl TableFileKind {
    /// Expected lowercase filename extension (`rtbw` or `rtbz`).
    #[must_use]
    pub const fn ext(self) -> &'static str {
        match self {
            Self::Wdl => WDL_EXTENSION,
            Self::Dtz => DTZ_EXTENSION,
        }
    }

    /// Expected 4-byte Syzygy header magic for standard chess.
    #[must_use]
    pub const fn magic(self) -> [u8; MAGIC_LEN] {
        match self {
            Self::Wdl => Chess::TBW.magic,
            Self::Dtz => Chess::TBZ.magic,
        }
    }

    /// Short uppercase metric label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Wdl => "WDL",
            Self::Dtz => "DTZ",
        }
    }
}

/// Availability of DTZ (`.rtbz`) files alongside WDL (`.rtbw`) tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum DtzAvailability {
    /// No valid WDL tables exist in the folder.
    None,
    /// Valid WDL tables exist, but zero DTZ tables were found (WDL-only mode).
    Missing,
    /// Some WDL materials have matching DTZ files and some do not.
    Partial,
    /// Every scanned WDL material has a matching DTZ file.
    Complete,
}

/// Parsed metadata from a Syzygy table filename (before inspecting bytes on disk).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedTableFile {
    pub file_name: String,
    pub stem: String,
    pub normalized_material: String,
    pub piece_count: u8,
    pub kind: TableFileKind,
}

/// Validated Syzygy table file discovered during directory scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ValidTableFile {
    pub file_name: String,
    #[ts(type = "string")]
    pub path: PathBuf,
    pub normalized_material: String,
    pub piece_count: u8,
    pub kind: TableFileKind,
    pub size_bytes: u64,
}

/// Invalid or unreadable `.rtbw`/`.rtbz` entry recorded without crashing the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct InvalidTableFile {
    pub file_name: String,
    #[ts(type = "string")]
    pub path: PathBuf,
    pub reason: String,
}

/// Per-piece-count summary across scanned valid table files (3–7 pieces).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PieceCountSet {
    pub piece_count: u8,
    pub wdl_files: usize,
    pub dtz_files: usize,
    pub unique_materials: usize,
    pub materials_with_both: usize,
    pub missing_dtz_count: usize,
}

/// Scan result for a local Syzygy folder (`docs/SPEC.md` Parts 3.8 F6, 4.8, 16).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TablebaseStatus {
    /// Canonicalized directory path.
    #[ts(type = "string")]
    pub path: PathBuf,
    /// `true` only when at least one valid WDL table exists and zero files are invalid.
    pub enabled: bool,
    /// Plain explanation whenever `enabled` is `false` (names invalid files when applicable).
    pub disabled_reason: Option<String>,
    pub wdl_file_count: usize,
    pub dtz_file_count: usize,
    pub unique_materials: usize,
    /// `true` when WDL tables are present but zero DTZ tables are present.
    pub wdl_only: bool,
    pub dtz_availability: DtzAvailability,
    /// Sorted normalized material keys (e.g. `KQvK`) that have `.rtbw` without `.rtbz`.
    pub missing_dtz_tables: Vec<String>,
    /// Highest piece count among valid WDL tables (`0` when no valid WDL tables exist).
    pub max_pieces: u8,
    /// Sorted per-piece-count breakdown (3–7) for present piece counts.
    pub piece_sets: Vec<PieceCountSet>,
    /// Valid table files sorted deterministically by filename.
    pub valid_files: Vec<ValidTableFile>,
    /// Corrupt, malformed, duplicate, or unreadable table entries sorted by filename.
    pub invalid_files: Vec<InvalidTableFile>,
    /// Deterministic SHA-256 identifier for engine cache keys (Part 4.8); `None` if disabled.
    pub tb_set_id: Option<String>,
    /// Count of non-Syzygy files or subdirectories ignored during scanning.
    pub ignored_entry_count: usize,
}

impl TablebaseStatus {
    /// Returns `true` if at least one valid WDL file was scanned for `pieces`.
    #[must_use]
    pub fn has_piece_count(&self, pieces: u8) -> bool {
        self.piece_sets
            .iter()
            .any(|set| set.piece_count == pieces && set.wdl_files > 0)
    }

    /// Returns the piece-count breakdown for `pieces` when present.
    #[must_use]
    pub fn piece_set(&self, pieces: u8) -> Option<&PieceCountSet> {
        self.piece_sets.iter().find(|set| set.piece_count == pieces)
    }

    /// Returns `true` when at least one valid DTZ (`.rtbz`) file was scanned.
    #[must_use]
    pub const fn has_dtz(&self) -> bool {
        self.dtz_file_count > 0
    }

    /// Converts an invalid or unusable scan result into a Part 16 typed [`AppError`].
    ///
    /// Returns `None` when the tablebase is healthy or when the directory is simply empty.
    #[must_use]
    pub fn to_app_error(&self) -> Option<AppError> {
        if !self.invalid_files.is_empty() {
            let names = format_invalid_file_names(&self.invalid_files);
            let message = format!(
                "Tablebase disabled because invalid or unreadable file(s) were found: {names}."
            );
            let detail = self
                .invalid_files
                .iter()
                .map(|bad| format!("{}: {}", bad.file_name, bad.reason))
                .collect::<Vec<_>>()
                .join("; ");
            return Some(AppError::with_default_recovery(
                ErrorCode::TablebaseInvalid,
                message,
                Some(detail),
            ));
        }
        if self.wdl_file_count == 0 && self.dtz_file_count > 0 {
            return Some(AppError::with_default_recovery(
                ErrorCode::TablebaseInvalid,
                "Tablebase disabled because DTZ (.rtbz) files were found without WDL (.rtbw) files.",
                Some(format!(
                    "path={} dtz_files={}",
                    self.path.display(),
                    self.dtz_file_count
                )),
            ));
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedSide {
    by_role: ByRole<u8>,
}

impl ParsedSide {
    fn parse(s: &str) -> Result<Self, String> {
        if s.is_empty() {
            return Err("side material string is empty".to_string());
        }
        let mut by_role = ByRole::default();
        for ch in s.chars() {
            let role = match ch {
                'K' => shakmaty::Role::King,
                'Q' => shakmaty::Role::Queen,
                'R' => shakmaty::Role::Rook,
                'B' => shakmaty::Role::Bishop,
                'N' => shakmaty::Role::Knight,
                'P' => shakmaty::Role::Pawn,
                _ => {
                    return Err(format!(
                        "invalid piece character '{ch}' in table filename (expected uppercase K, Q, R, B, N, or P)"
                    ));
                }
            };
            let count: &mut u8 = by_role.get_mut(role);
            *count = count.saturating_add(1);
        }
        if by_role.king != 1 {
            return Err(format!(
                "each side must contain exactly one king (found {})",
                by_role.king
            ));
        }
        Ok(Self { by_role })
    }

    fn count(&self) -> usize {
        self.by_role.into_iter().map(usize::from).sum()
    }

    fn sort_key(&self) -> (usize, u8, u8, u8, u8, u8, u8) {
        (
            self.count(),
            self.by_role.king,
            self.by_role.queen,
            self.by_role.rook,
            self.by_role.bishop,
            self.by_role.knight,
            self.by_role.pawn,
        )
    }

    fn canonical_str(&self) -> String {
        let mut out = String::new();
        for (ch, count) in [
            ('K', self.by_role.king),
            ('Q', self.by_role.queen),
            ('R', self.by_role.rook),
            ('B', self.by_role.bishop),
            ('N', self.by_role.knight),
            ('P', self.by_role.pawn),
        ] {
            for _ in 0..count {
                out.push(ch);
            }
        }
        out
    }
}

/// Classifies a filename as a non-table file (`None`), valid Syzygy table (`Some(Ok(...))`),
/// or malformed `.rtbw`/`.rtbz` filename (`Some(Err(reason))`).
#[must_use]
pub fn classify_table_filename(file_name: &str) -> Option<Result<ParsedTableFile, String>> {
    let (stem, raw_ext) = file_name.rsplit_once('.')?;
    let kind = if raw_ext == WDL_EXTENSION {
        TableFileKind::Wdl
    } else if raw_ext == DTZ_EXTENSION {
        TableFileKind::Dtz
    } else if raw_ext.eq_ignore_ascii_case(WDL_EXTENSION)
        || raw_ext.eq_ignore_ascii_case(DTZ_EXTENSION)
    {
        return Some(Err(format!(
            "table extension '.{raw_ext}' must be lowercase '.{WDL_EXTENSION}' or '.{DTZ_EXTENSION}'"
        )));
    } else {
        return None;
    };

    if stem.is_empty() || stem.len() > 65 {
        return Some(Err("table filename stem has invalid length".to_string()));
    }

    let Some((white_str, black_str)) = stem.split_once('v') else {
        return Some(Err(
            "table filename must separate sides with 'v' (for example KQvK.rtbw)".to_string(),
        ));
    };
    if black_str.contains('v') {
        return Some(Err(
            "table filename must contain exactly one 'v' separator".to_string()
        ));
    }

    let white = match ParsedSide::parse(white_str) {
        Ok(side) => side,
        Err(reason) => return Some(Err(reason)),
    };
    let black = match ParsedSide::parse(black_str) {
        Ok(side) => side,
        Err(reason) => return Some(Err(reason)),
    };

    let total_pieces = white.count().saturating_add(black.count());
    if !(MIN_TABLE_PIECES..=MAX_TABLE_PIECES).contains(&total_pieces) {
        return Some(Err(format!(
            "table piece count {total_pieces} is outside supported range {MIN_TABLE_PIECES}–{MAX_TABLE_PIECES}"
        )));
    }

    let (first, second) = if white.sort_key() >= black.sort_key() {
        (white, black)
    } else {
        (black, white)
    };
    let normalized_material = format!("{}v{}", first.canonical_str(), second.canonical_str());
    let piece_count = u8::try_from(total_pieces).unwrap_or(u8::MAX);

    Some(Ok(ParsedTableFile {
        file_name: file_name.to_string(),
        stem: stem.to_string(),
        normalized_material,
        piece_count,
        kind,
    }))
}

/// Validates that `path` is an existing, readable, canonicalizable directory with no control chars.
pub fn validate_tablebase_dir(path: &Path) -> AppResult<PathBuf> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return Err(AppError::with_default_recovery(
            ErrorCode::TablebaseInvalid,
            "No Syzygy tablebase folder path was provided.",
            None::<String>,
        ));
    }
    if raw.contains('\0') || raw.contains('\n') || raw.contains('\r') {
        return Err(AppError::with_default_recovery(
            ErrorCode::TablebaseInvalid,
            "Syzygy tablebase folder path contains invalid control characters.",
            Some(raw.to_string()),
        ));
    }

    let canonical = fs::canonicalize(path).map_err(|err| {
        let message = if err.kind() == std::io::ErrorKind::NotFound {
            format!("Syzygy tablebase folder does not exist: {}", path.display())
        } else {
            format!(
                "Syzygy tablebase folder could not be accessed: {}",
                path.display()
            )
        };
        AppError::with_default_recovery(ErrorCode::TablebaseInvalid, message, Some(err.to_string()))
    })?;

    let meta = fs::metadata(&canonical).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::TablebaseInvalid,
            format!(
                "Syzygy tablebase folder metadata could not be read: {}",
                canonical.display()
            ),
            Some(err.to_string()),
        )
    })?;

    if !meta.is_dir() {
        return Err(AppError::with_default_recovery(
            ErrorCode::TablebaseInvalid,
            format!(
                "Syzygy tablebase path is not a folder: {}",
                canonical.display()
            ),
            Some("expected a readable directory containing .rtbw/.rtbz files"),
        ));
    }

    // Confirm the directory is actually listable before scanning entries.
    fs::read_dir(&canonical).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::TablebaseInvalid,
            format!(
                "Syzygy tablebase folder cannot be read: {}",
                canonical.display()
            ),
            Some(err.to_string()),
        )
    })?;

    Ok(canonical)
}

/// Scans a local Syzygy folder without downloading anything and without crashing on bad files.
///
/// Missing, non-directory, or unreadable folders return [`Err(AppError)`] with
/// [`ErrorCode::TablebaseInvalid`]. Individual corrupt, malformed, duplicate, or unreadable
/// `.rtbw`/`.rtbz` files are recorded in [`TablebaseStatus::invalid_files`], and the tablebase
/// is gracefully disabled (`enabled: false`, `tb_set_id: None`) with a message naming the file(s).
pub fn scan_tablebase_dir(path: &Path) -> AppResult<TablebaseStatus> {
    let canonical = validate_tablebase_dir(path)?;
    let read_dir = fs::read_dir(&canonical).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::TablebaseInvalid,
            format!(
                "Syzygy tablebase folder cannot be read: {}",
                canonical.display()
            ),
            Some(err.to_string()),
        )
    })?;

    let mut valid_files = Vec::new();
    let mut invalid_files = Vec::new();
    let mut ignored_entry_count = 0usize;
    let mut seen_keys: BTreeMap<(String, TableFileKind), String> = BTreeMap::new();

    for entry_result in read_dir {
        let entry = match entry_result {
            Ok(entry) => entry,
            Err(err) => {
                invalid_files.push(InvalidTableFile {
                    file_name: "<unreadable directory entry>".to_string(),
                    path: canonical.clone(),
                    reason: format!("failed to read directory entry: {err}"),
                });
                continue;
            }
        };

        let entry_path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();

        let Some(classification) = classify_table_filename(&file_name) else {
            ignored_entry_count = ignored_entry_count.saturating_add(1);
            continue;
        };

        let parsed = match classification {
            Ok(parsed) => parsed,
            Err(reason) => {
                invalid_files.push(InvalidTableFile {
                    file_name,
                    path: entry_path,
                    reason,
                });
                continue;
            }
        };

        let meta = match fs::metadata(&entry_path) {
            Ok(meta) => meta,
            Err(err) => {
                invalid_files.push(InvalidTableFile {
                    file_name,
                    path: entry_path,
                    reason: format!("cannot inspect file metadata: {err}"),
                });
                continue;
            }
        };

        if !meta.is_file() {
            invalid_files.push(InvalidTableFile {
                file_name,
                path: entry_path,
                reason: "table path is not a regular file".to_string(),
            });
            continue;
        }

        let size_bytes = meta.len();
        if size_bytes < MAGIC_LEN as u64
            || size_bytes % SYZYGY_SIZE_MODULUS != SYZYGY_SIZE_REMAINDER
        {
            invalid_files.push(InvalidTableFile {
                file_name,
                path: entry_path,
                reason: format!(
                    "invalid Syzygy file size ({size_bytes} bytes; expected size % {SYZYGY_SIZE_MODULUS} == {SYZYGY_SIZE_REMAINDER})"
                ),
            });
            continue;
        }

        if let Err(reason) = verify_magic_header(&entry_path, parsed.kind) {
            invalid_files.push(InvalidTableFile {
                file_name,
                path: entry_path,
                reason,
            });
            continue;
        }

        let dedup_key = (parsed.normalized_material.clone(), parsed.kind);
        if let Some(existing) = seen_keys.get(&dedup_key) {
            invalid_files.push(InvalidTableFile {
                file_name,
                path: entry_path,
                reason: format!(
                    "duplicate {} table for normalized material {} (already provided by {existing})",
                    parsed.kind.label(),
                    parsed.normalized_material
                ),
            });
            continue;
        }
        seen_keys.insert(dedup_key, file_name.clone());

        valid_files.push(ValidTableFile {
            file_name,
            path: entry_path,
            normalized_material: parsed.normalized_material,
            piece_count: parsed.piece_count,
            kind: parsed.kind,
            size_bytes,
        });
    }

    valid_files.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    invalid_files.sort_by(|a, b| a.file_name.cmp(&b.file_name));

    let mut wdl_materials: BTreeSet<String> = BTreeSet::new();
    let mut dtz_materials: BTreeSet<String> = BTreeSet::new();
    let mut wdl_file_count = 0usize;
    let mut dtz_file_count = 0usize;
    let mut max_pieces = 0u8;

    let mut per_piece_wdl: BTreeMap<u8, BTreeSet<String>> = BTreeMap::new();
    let mut per_piece_dtz: BTreeMap<u8, BTreeSet<String>> = BTreeMap::new();
    let mut all_pieces: BTreeSet<u8> = BTreeSet::new();

    for file in &valid_files {
        all_pieces.insert(file.piece_count);
        match file.kind {
            TableFileKind::Wdl => {
                wdl_file_count = wdl_file_count.saturating_add(1);
                wdl_materials.insert(file.normalized_material.clone());
                per_piece_wdl
                    .entry(file.piece_count)
                    .or_default()
                    .insert(file.normalized_material.clone());
                max_pieces = max_pieces.max(file.piece_count);
            }
            TableFileKind::Dtz => {
                dtz_file_count = dtz_file_count.saturating_add(1);
                dtz_materials.insert(file.normalized_material.clone());
                per_piece_dtz
                    .entry(file.piece_count)
                    .or_default()
                    .insert(file.normalized_material.clone());
            }
        }
    }

    let missing_dtz_tables: Vec<String> =
        wdl_materials.difference(&dtz_materials).cloned().collect();

    let all_materials: BTreeSet<&String> = wdl_materials.union(&dtz_materials).collect();
    let unique_materials = all_materials.len();

    let piece_sets = all_pieces
        .into_iter()
        .map(|piece_count| {
            let empty = BTreeSet::new();
            let wdl_set = per_piece_wdl.get(&piece_count).unwrap_or(&empty);
            let dtz_set = per_piece_dtz.get(&piece_count).unwrap_or(&empty);
            let union_count = wdl_set.union(dtz_set).count();
            let both_count = wdl_set.intersection(dtz_set).count();
            let missing_dtz_count = wdl_set.difference(dtz_set).count();
            PieceCountSet {
                piece_count,
                wdl_files: wdl_set.len(),
                dtz_files: dtz_set.len(),
                unique_materials: union_count,
                materials_with_both: both_count,
                missing_dtz_count,
            }
        })
        .collect();

    let wdl_only = wdl_file_count > 0 && dtz_file_count == 0;
    let dtz_availability = if wdl_file_count == 0 {
        DtzAvailability::None
    } else if dtz_file_count == 0 {
        DtzAvailability::Missing
    } else if missing_dtz_tables.is_empty() {
        DtzAvailability::Complete
    } else {
        DtzAvailability::Partial
    };

    let (enabled, disabled_reason) = if !invalid_files.is_empty() {
        let names = format_invalid_file_names(&invalid_files);
        (
            false,
            Some(format!(
                "Tablebase disabled because invalid or unreadable file(s) were found: {names}."
            )),
        )
    } else if wdl_file_count == 0 && dtz_file_count > 0 {
        (
            false,
            Some(
                "Tablebase disabled because DTZ (.rtbz) files were found without required WDL (.rtbw) files."
                    .to_string(),
            ),
        )
    } else if wdl_file_count == 0 {
        (
            false,
            Some("No Syzygy .rtbw or .rtbz files were found in this folder.".to_string()),
        )
    } else {
        (true, None)
    };

    let tb_set_id = if enabled {
        compute_tb_set_id(&valid_files)
    } else {
        None
    };

    Ok(TablebaseStatus {
        path: canonical,
        enabled,
        disabled_reason,
        wdl_file_count,
        dtz_file_count,
        unique_materials,
        wdl_only,
        dtz_availability,
        missing_dtz_tables,
        max_pieces,
        piece_sets,
        valid_files,
        invalid_files,
        tb_set_id,
        ignored_entry_count,
    })
}

/// Computes a deterministic SHA-256 tablebase set identifier for engine cache keys (Part 4.8).
///
/// Hashes canonical table metadata (normalized material, metric, piece count, filename, and
/// byte length) rather than reading multi-gigabyte file contents. Independent of folder path
/// and directory traversal order so moving the identical tablebase set preserves cache hits.
#[must_use]
pub fn compute_tb_set_id(valid_files: &[ValidTableFile]) -> Option<String> {
    if valid_files.is_empty() {
        return None;
    }

    let mut ordered: Vec<&ValidTableFile> = valid_files.iter().collect();
    ordered.sort_by(|a, b| {
        a.normalized_material
            .cmp(&b.normalized_material)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.file_name.cmp(&b.file_name))
            .then_with(|| a.size_bytes.cmp(&b.size_bytes))
    });

    let mut hasher = Sha256::new();
    hasher.update(TB_SET_HASH_DOMAIN);
    let count = u64::try_from(ordered.len()).unwrap_or(u64::MAX);
    hasher.update(count.to_be_bytes());

    for file in ordered {
        update_len_prefixed(&mut hasher, file.normalized_material.as_bytes());
        let kind_tag = match file.kind {
            TableFileKind::Wdl => 0u8,
            TableFileKind::Dtz => 1u8,
        };
        hasher.update([kind_tag, file.piece_count]);
        update_len_prefixed(&mut hasher, file.file_name.as_bytes());
        hasher.update(file.size_bytes.to_be_bytes());
    }

    Some(digest_to_hex(hasher.finalize()))
}

/// Scans `path` and constructs a ready-to-probe `shakmaty_syzygy::Tablebase<Chess>`.
///
/// Fails with [`ErrorCode::TablebaseInvalid`] (naming the bad file) if any table file in
/// the folder is invalid or unreadable, or if no usable WDL tables exist.
pub fn load_tablebase_from_dir(path: &Path) -> AppResult<(TablebaseStatus, Tablebase<Chess>)> {
    let status = scan_tablebase_dir(path)?;
    if !status.enabled {
        let err = status.to_app_error().unwrap_or_else(|| {
            AppError::with_default_recovery(
                ErrorCode::TablebaseInvalid,
                status
                    .disabled_reason
                    .clone()
                    .unwrap_or_else(|| "No usable Syzygy tables were found.".to_string()),
                Some(status.path.display().to_string()),
            )
        });
        return Err(err);
    }

    let mut tb = Tablebase::new();
    for file in &status.valid_files {
        tb.add_file(&file.path).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::TablebaseInvalid,
                format!(
                    "Tablebase disabled because file {} could not be loaded.",
                    file.file_name
                ),
                Some(err.to_string()),
            )
        })?;
    }

    Ok((status, tb))
}

fn verify_magic_header(path: &Path, kind: TableFileKind) -> Result<(), String> {
    let mut file = File::open(path).map_err(|err| format!("cannot open table file: {err}"))?;
    let mut header = [0u8; MAGIC_LEN];
    file.read_exact(&mut header)
        .map_err(|err| format!("cannot read Syzygy header bytes: {err}"))?;
    let expected = kind.magic();
    if header != expected {
        return Err(format!(
            "invalid {} magic header bytes {:02x?} (expected {:02x?})",
            kind.label(),
            header,
            expected
        ));
    }
    Ok(())
}

fn format_invalid_file_names(invalid_files: &[InvalidTableFile]) -> String {
    const MAX_NAMED_FILES: usize = 5;
    let shown: Vec<&str> = invalid_files
        .iter()
        .take(MAX_NAMED_FILES)
        .map(|bad| bad.file_name.as_str())
        .collect();
    if invalid_files.len() <= MAX_NAMED_FILES {
        shown.join(", ")
    } else {
        format!(
            "{} (and {} more)",
            shown.join(", "),
            invalid_files.len().saturating_sub(MAX_NAMED_FILES)
        )
    }
}

fn update_len_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    hasher.update(len.to_be_bytes());
    hasher.update(bytes);
}

fn digest_to_hex(digest: impl AsRef<[u8]>) -> String {
    let bytes = digest.as_ref();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}
