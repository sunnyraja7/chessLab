// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed Tauri IPC command layer across all CHESSLAB domain modules.

pub mod analytics_training;
pub mod chess_pgn;
pub mod engine_analysis;
pub mod fetch_games;
pub mod library_backup;
pub mod tablebase_vision;

pub use analytics_training::*;
pub use chess_pgn::*;
pub use engine_analysis::*;
pub use fetch_games::*;
pub use library_backup::*;
pub use tablebase_vision::*;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use serde::{Deserialize, Serialize};
use shakmaty::Chess;
use shakmaty_syzygy::Tablebase;
use ts_rs::TS;

use crate::analysis::PipelineControl;
use crate::backup::{self, BackupKind, BackupListEntry, BackupManifest};
use crate::chess::OpeningBook;
use crate::db::settings::{AppSettingsDto, SettingEntryDto};
use crate::db::{self, Database, DbIntegrityReport, DbStatusDto};
use crate::engine::EngineHandle;
use crate::error::{AppError, AppResult};
use crate::logging::{AppLogger, LogLevel};
use crate::platform::{self, PlatformInfo};
use crate::tablebase::TablebaseStatus;
use crate::vision::TemplateBank;

const GPL_3_TEXT: &str = include_str!("../../../LICENSE");
const THIRD_PARTY_NOTICES_TEXT: &str = include_str!("../../../THIRD_PARTY_NOTICES.md");
const INTER_OFL_TEXT: &str = include_str!("../../resources/licenses/inter-OFL-1.1.txt");
const JETBRAINS_MONO_OFL_TEXT: &str =
    include_str!("../../resources/licenses/jetbrains-mono-OFL-1.1.txt");

/// Application identity and version metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub identifier: String,
    pub license: String,
}

/// Startup health diagnostics surfaced in Settings (never hides logging or DB failures).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppHealth {
    pub status: String,
    pub logging_ready: bool,
    pub logging_error: Option<String>,
    pub data_dir: Option<String>,
    pub debug_logging: bool,
    pub db_status: String,
    pub db_error: Option<String>,
}

/// Single licence or notices document bundled with CHESSLAB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LicenceEntry {
    pub id: String,
    pub title: String,
    pub spdx: String,
    pub text: String,
}

/// Complete offline licences bundle returned to About → Licences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LicencesBundle {
    pub app_license: String,
    pub entries: Vec<LicenceEntry>,
}

/// Sanitized payload emitted when a second CHESSLAB instance focuses the primary window.
/// Omits raw argv and working directory paths so sensitive paths are not broadcast.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SingleInstanceEvent {
    pub focus_requested: bool,
    pub arg_count: usize,
}

/// Represents whether the local SQLite database opened cleanly at startup.
pub enum DbHandleState {
    Ready(Arc<Database>),
    Unavailable(AppError),
}

pub type LoadedTablebase = Option<(TablebaseStatus, Tablebase<Chess>)>;

/// Managed runtime state shared across IPC commands.
pub struct AppState {
    pub data_dir: Option<PathBuf>,
    pub logger: Option<Arc<AppLogger>>,
    pub logging_error: Option<String>,
    pub db: RwLock<DbHandleState>,
    pub engine: Arc<tokio::sync::Mutex<Option<Arc<EngineHandle>>>>,
    pub engine_binary_path: Option<PathBuf>,
    pub opening_book: Option<Arc<OpeningBook>>,
    pub ocr_traineddata_path: Option<PathBuf>,
    pub tablebase: Arc<Mutex<LoadedTablebase>>,
    pub pipeline_control: PipelineControl,
    pub analysis_running: Arc<AtomicBool>,
    pub template_bank: Arc<Mutex<Option<TemplateBank>>>,
    pub fetch_cancel: Arc<AtomicBool>,
    pub fetch_etag_cache: Arc<tokio::sync::Mutex<crate::fetch::EtagCache>>,
}

impl AppState {
    #[must_use]
    pub fn new(
        data_dir: Option<PathBuf>,
        logger: Option<Arc<AppLogger>>,
        logging_error: Option<String>,
        db: DbHandleState,
        engine_binary_path: Option<PathBuf>,
        opening_book: Option<Arc<OpeningBook>>,
        ocr_traineddata_path: Option<PathBuf>,
    ) -> Self {
        Self {
            data_dir,
            logger,
            logging_error,
            db: RwLock::new(db),
            engine: Arc::new(tokio::sync::Mutex::new(None)),
            engine_binary_path,
            opening_book,
            ocr_traineddata_path,
            tablebase: Arc::new(Mutex::new(None)),
            pipeline_control: PipelineControl::new(),
            analysis_running: Arc::new(AtomicBool::new(false)),
            template_bank: Arc::new(Mutex::new(None)),
            fetch_cancel: Arc::new(AtomicBool::new(false)),
            fetch_etag_cache: Arc::new(tokio::sync::Mutex::new(crate::fetch::EtagCache::new())),
        }
    }

    #[must_use]
    pub fn degraded(data_dir: Option<PathBuf>, logging_error: String, db_error: AppError) -> Self {
        Self::new(
            data_dir,
            None,
            Some(logging_error),
            DbHandleState::Unavailable(db_error),
            None,
            None,
            None,
        )
    }
}

pub(crate) fn require_db(state: &AppState) -> AppResult<Arc<Database>> {
    let guard = state
        .db
        .read()
        .map_err(|_| AppError::internal("Database state lock poisoned.", None::<String>))?;
    match &*guard {
        DbHandleState::Ready(db) => Ok(Arc::clone(db)),
        DbHandleState::Unavailable(err) => Err(err.clone()),
    }
}

fn reject_nul_or_empty(raw: &str, label: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b == 0) {
        return Err(AppError::path_invalid(
            format!("{label} path is empty or contains invalid characters."),
            None::<String>,
        ));
    }
    Ok(trimmed.to_string())
}

/// Validates that `raw` refers to an existing non-symlink regular file and returns its canonical path.
pub(crate) fn validate_existing_file_path(raw: &str, label: &str) -> AppResult<PathBuf> {
    let trimmed = reject_nul_or_empty(raw, label)?;
    let path = PathBuf::from(&trimmed);
    let meta = fs::symlink_metadata(&path).map_err(|err| {
        AppError::path_invalid(
            format!("{label} does not exist or cannot be accessed."),
            Some(err.to_string()),
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(AppError::path_invalid(
            format!("Refusing to open a symbolic link as {label}."),
            Some(trimmed),
        ));
    }
    let canonical = fs::canonicalize(&path).map_err(|err| {
        AppError::path_invalid(
            format!("Could not canonicalize {label} path."),
            Some(err.to_string()),
        )
    })?;
    if !canonical.is_file() {
        return Err(AppError::path_invalid(
            format!("{label} path is not a regular file."),
            Some(canonical.display().to_string()),
        ));
    }
    Ok(canonical)
}

/// Validates that `raw` refers to an existing non-symlink directory and returns its canonical path.
pub(crate) fn validate_existing_dir_path(raw: &str, label: &str) -> AppResult<PathBuf> {
    let trimmed = reject_nul_or_empty(raw, label)?;
    let path = PathBuf::from(&trimmed);
    let meta = fs::symlink_metadata(&path).map_err(|err| {
        AppError::path_invalid(
            format!("{label} does not exist or cannot be accessed."),
            Some(err.to_string()),
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(AppError::path_invalid(
            format!("Refusing to use a symbolic link as {label}."),
            Some(trimmed),
        ));
    }
    let canonical = fs::canonicalize(&path).map_err(|err| {
        AppError::path_invalid(
            format!("Could not canonicalize {label} path."),
            Some(err.to_string()),
        )
    })?;
    if !canonical.is_dir() {
        return Err(AppError::path_invalid(
            format!("{label} path is not a directory."),
            Some(canonical.display().to_string()),
        ));
    }
    Ok(canonical)
}

/// Validates a destination file path by canonicalizing its existing parent directory and rejecting symlinks.
pub(crate) fn validate_output_file_path(raw: &str, label: &str) -> AppResult<PathBuf> {
    let trimmed = reject_nul_or_empty(raw, label)?;
    let path = PathBuf::from(&trimmed);
    let file_name = path.file_name().ok_or_else(|| {
        AppError::path_invalid(
            format!("{label} must include a file name."),
            Some(trimmed.clone()),
        )
    })?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            AppError::path_invalid(
                format!("{label} must include an existing parent directory."),
                Some(trimmed.clone()),
            )
        })?;
    let canonical_parent =
        validate_existing_dir_path(&parent.to_string_lossy(), "Parent directory")?;
    let dest = canonical_parent.join(file_name);
    if let Ok(meta) = fs::symlink_metadata(&dest)
        && meta.file_type().is_symlink()
    {
        return Err(AppError::path_invalid(
            format!("Refusing to overwrite a symbolic link at {label}."),
            Some(dest.display().to_string()),
        ));
    }
    Ok(dest)
}

#[must_use]
pub fn build_app_info() -> AppInfo {
    AppInfo {
        name: "CHESSLAB".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        identifier: crate::APP_IDENTIFIER.to_string(),
        license: env!("CARGO_PKG_LICENSE").to_string(),
    }
}

#[must_use]
pub fn build_app_health(state: &AppState) -> AppHealth {
    let logging_ready = state.logger.is_some() && state.logging_error.is_none();
    let (db_ready, db_status, db_error) = match state.db.read() {
        Ok(guard) => match &*guard {
            DbHandleState::Ready(_) => (true, "ready".to_string(), None),
            DbHandleState::Unavailable(err) => (
                false,
                db::classify_db_error_state(err.code).to_string(),
                Some(err.message.clone()),
            ),
        },
        Err(_) => (
            false,
            "unavailable".to_string(),
            Some("Database lock poisoned.".to_string()),
        ),
    };
    let status = if logging_ready && db_ready {
        "ok"
    } else {
        "degraded"
    }
    .to_string();
    let debug_logging = state
        .logger
        .as_ref()
        .is_some_and(|logger| logger.is_debug_logging());
    AppHealth {
        status,
        logging_ready,
        logging_error: state.logging_error.clone(),
        data_dir: state
            .data_dir
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        debug_logging,
        db_status,
        db_error,
    }
}

#[must_use]
pub fn build_db_status(state: &AppState) -> DbStatusDto {
    match require_db(state) {
        Ok(db) => db
            .status()
            .unwrap_or_else(|err| db::unavailable_status(state.data_dir.as_deref(), err)),
        Err(err) => db::unavailable_status(state.data_dir.as_deref(), err),
    }
}

pub fn build_db_integrity_check(state: &AppState) -> AppResult<DbIntegrityReport> {
    let db = require_db(state)?;
    db.integrity_check()
}

pub fn build_settings_get(state: &AppState, key: &str) -> AppResult<SettingEntryDto> {
    let db = require_db(state)?;
    db.get_setting(key)
}

pub fn build_settings_set(
    state: &AppState,
    key: &str,
    value_json: &str,
) -> AppResult<SettingEntryDto> {
    let db = require_db(state)?;
    db.set_setting(key, value_json)
}

pub fn build_settings_get_all(state: &AppState) -> AppResult<AppSettingsDto> {
    let db = require_db(state)?;
    db.get_all_settings()
}

pub fn build_backup_create(state: &AppState) -> AppResult<BackupManifest> {
    let db = require_db(state)?;
    let manifest = db.create_backup(BackupKind::Manual)?;
    if let Some(logger) = &state.logger {
        let _ = logger.log_event(
            LogLevel::Info,
            "backup",
            "manual_backup_created",
            None,
            Some(&format!(
                "file={} sha256={} size={}",
                manifest.file_name, manifest.sha256, manifest.size_bytes
            )),
        );
    }
    Ok(manifest)
}

pub fn build_backup_list(state: &AppState) -> AppResult<Vec<BackupListEntry>> {
    match require_db(state) {
        Ok(db) => db.list_backups(),
        Err(_) => {
            let Some(data_dir) = state.data_dir.as_deref() else {
                return Ok(Vec::new());
            };
            backup::list_backups(&platform::backups_dir(data_dir))
        }
    }
}

pub fn build_platform_info(data_dir_override: Option<&Path>) -> AppResult<PlatformInfo> {
    platform::platform_info(data_dir_override)
}

pub fn build_licences_bundle() -> AppResult<LicencesBundle> {
    let entries = vec![
        LicenceEntry {
            id: "chesslab-gpl3".to_string(),
            title: "CHESSLAB — GNU General Public License v3.0".to_string(),
            spdx: "GPL-3.0-or-later".to_string(),
            text: GPL_3_TEXT.to_string(),
        },
        LicenceEntry {
            id: "third-party-notices".to_string(),
            title: "Third-Party Notices".to_string(),
            spdx: "Various".to_string(),
            text: THIRD_PARTY_NOTICES_TEXT.to_string(),
        },
        LicenceEntry {
            id: "font-inter".to_string(),
            title: "Inter Font Family — SIL Open Font License 1.1".to_string(),
            spdx: "OFL-1.1".to_string(),
            text: INTER_OFL_TEXT.to_string(),
        },
        LicenceEntry {
            id: "font-jetbrains-mono".to_string(),
            title: "JetBrains Mono Font Family — SIL Open Font License 1.1".to_string(),
            spdx: "OFL-1.1".to_string(),
            text: JETBRAINS_MONO_OFL_TEXT.to_string(),
        },
    ];

    if entries.iter().any(|entry| entry.text.trim().is_empty()) {
        return Err(AppError::licence_read_failed(
            "One or more bundled licence documents are empty.",
            None::<String>,
        ));
    }

    Ok(LicencesBundle {
        app_license: env!("CARGO_PKG_LICENSE").to_string(),
        entries,
    })
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    build_app_info()
}

#[tauri::command]
pub fn app_health(state: tauri::State<'_, AppState>) -> AppHealth {
    build_app_health(&state)
}

#[tauri::command]
pub fn app_platform_info(state: tauri::State<'_, AppState>) -> AppResult<PlatformInfo> {
    build_platform_info(state.data_dir.as_deref())
}

#[tauri::command]
pub fn app_get_licences() -> AppResult<LicencesBundle> {
    build_licences_bundle()
}

#[tauri::command]
pub fn db_status(state: tauri::State<'_, AppState>) -> DbStatusDto {
    build_db_status(&state)
}

#[tauri::command]
pub fn db_integrity_check(state: tauri::State<'_, AppState>) -> AppResult<DbIntegrityReport> {
    build_db_integrity_check(&state)
}

#[tauri::command]
pub fn settings_get(state: tauri::State<'_, AppState>, key: String) -> AppResult<SettingEntryDto> {
    build_settings_get(&state, &key)
}

#[tauri::command]
pub fn settings_set(
    state: tauri::State<'_, AppState>,
    key: String,
    value_json: String,
) -> AppResult<SettingEntryDto> {
    build_settings_set(&state, &key, &value_json)
}

#[tauri::command]
pub fn settings_get_all(state: tauri::State<'_, AppState>) -> AppResult<AppSettingsDto> {
    build_settings_get_all(&state)
}

#[tauri::command]
pub fn backup_create(state: tauri::State<'_, AppState>) -> AppResult<BackupManifest> {
    build_backup_create(&state)
}

#[tauri::command]
pub fn backup_list(state: tauri::State<'_, AppState>) -> AppResult<Vec<BackupListEntry>> {
    build_backup_list(&state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{
        AnalysisJob, AnalysisProgress, BatchEnqueueResult, PipelineRunSummary, QueueSummary,
        ReclassifySummary,
    };
    use crate::backup::BackupReminderStatus;
    use crate::chess::{OpeningMatch, PositionStatus};
    use crate::db::StartupRecoverySummary;
    use crate::db::settings::ThemeSetting;
    use crate::engine::{EngineInfo, SearchResult};
    use crate::error::ErrorCode;
    use crate::library::{
        Bookmark, BulkActionResult, GameDetail, GamePage, GameQuery, GameTag, Identity,
        JournalEntry, Note, UserVariation,
    };
    use crate::patterns::{PatternsConfig, PatternsReport};
    use crate::pgn::{ExportMode, ImportBatchReport, ImportOptions};
    use crate::platform::{PowerSource, PowerStatus};
    use crate::puzzles::{AttemptResult, PuzzleRecord, PuzzleStats, PuzzleStatus, QueuedPuzzle};
    use crate::repertoire::{
        ColorSide, GameRepertoireComparison, PlayedRepertoireMove, Repertoire, RepertoireStats,
        RepertoireTreeNode,
    };
    use crate::stats::{
        DashboardStats, GameComparison, MaterialChart, OpeningStatsReport, OpponentAnalysis,
        ProgressReport, ProgressWindow, StatsFilter, SwingGraph, TimeTroubleReport,
        TrainingCalendar,
    };
    use crate::tablebase::{TablebaseBestMovesOutcome, TablebaseProbeOutcome, TablebaseStatus};
    use crate::vision::{
        MergedMoveList, MoveFragment, QualityStatus, ReconstructionResult, UserConfirmation,
        VerificationPayload, build_verification_payload, validate_confirmation,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TestTempDir(PathBuf);

    impl TestTempDir {
        fn new(label: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("chesslab-cmd-{label}-{}-{seq}", std::process::id()));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TestTempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_test_state(tmp: &TestTempDir) -> AppState {
        let logger = AppLogger::new(crate::logging::LoggerConfig::with_defaults(
            tmp.0.join("logs"),
        ))
        .expect("logger");
        let db = Arc::new(Database::open(&tmp.0).expect("open db"));
        let openings_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/openings");
        let book = OpeningBook::from_dir(&openings_dir).ok().map(Arc::new);
        AppState::new(
            Some(tmp.0.clone()),
            Some(Arc::new(logger)),
            None,
            DbHandleState::Ready(db),
            None,
            book,
            None,
        )
    }

    #[test]
    fn app_info_matches_package_metadata() {
        let info = build_app_info();
        assert_eq!(info.name, "CHESSLAB");
        assert_eq!(info.version, "0.1.0");
        assert_eq!(info.identifier, "app.chesslab.desktop");
        assert_eq!(info.license, "GPL-3.0-or-later");
    }

    #[test]
    fn app_health_reports_ok_and_degraded_honestly() {
        let tmp = TestTempDir::new("health");
        let ok_state = make_test_state(&tmp);
        let ok_health = build_app_health(&ok_state);
        assert_eq!(ok_health.status, "ok");
        assert!(ok_health.logging_ready);
        assert_eq!(ok_health.logging_error, None);
        assert!(!ok_health.debug_logging);
        assert_eq!(ok_health.db_status, "ready");
        assert_eq!(ok_health.db_error, None);

        let downgrade_err = AppError::with_default_recovery(
            ErrorCode::MigrationDowngrade,
            "Database is newer.",
            None::<String>,
        );
        let degraded = AppState::degraded(None, "Permission denied".to_string(), downgrade_err);
        let degraded_health = build_app_health(&degraded);
        assert_eq!(degraded_health.status, "degraded");
        assert!(!degraded_health.logging_ready);
        assert_eq!(
            degraded_health.logging_error.as_deref(),
            Some("Permission denied")
        );
        assert_eq!(degraded_health.db_status, "schema_too_new");
        assert_eq!(
            degraded_health.db_error.as_deref(),
            Some("Database is newer.")
        );

        let db_arc = require_db(&ok_state).expect("db");
        let write_err_state = AppState::new(
            Some(tmp.0.clone()),
            ok_state.logger,
            Some("Disk full".to_string()),
            DbHandleState::Ready(db_arc),
            None,
            None,
            None,
        );
        let write_err_health = build_app_health(&write_err_state);
        assert_eq!(write_err_health.status, "degraded");
        assert!(!write_err_health.logging_ready);
        assert_eq!(write_err_health.logging_error.as_deref(), Some("Disk full"));
        assert_eq!(write_err_health.db_status, "ready");
    }

    #[test]
    fn app_get_licences_embeds_non_empty_texts() {
        let bundle = build_licences_bundle().expect("licences bundle");
        assert_eq!(bundle.app_license, "GPL-3.0-or-later");
        assert_eq!(bundle.entries.len(), 4);
        assert!(bundle.entries.iter().all(|e| !e.text.trim().is_empty()));
    }

    #[test]
    fn explorer_and_import_and_identity_builders_work_end_to_end() {
        let tmp = TestTempDir::new("explorer-import");
        let state = make_test_state(&tmp);

        let valid = build_explorer_validate_fen(crate::chess::STARTING_FEN);
        assert!(valid.valid);
        let invalid = build_explorer_validate_fen("not a fen");
        assert!(!invalid.valid);

        let legal = build_explorer_legal_moves(crate::chess::STARTING_FEN).expect("legal");
        assert_eq!(legal.uci.len(), 20);
        let moved = build_explorer_apply_move(crate::chess::STARTING_FEN, "e4").expect("e4");
        assert_eq!(moved.uci, "e2e4");
        assert_eq!(moved.san, "e4");

        let mat = build_explorer_material_phase(&state, crate::chess::STARTING_FEN).expect("mat");
        assert_eq!(mat.material_white, 39);
        assert_eq!(mat.phase_points, 24);

        let opening =
            build_explorer_opening_lookup(&state, &["e2e4".to_string(), "e7e5".to_string()], None)
                .expect("opening");
        assert!(opening.is_some());

        let id = build_identities_add(&state, "lichess".to_string(), "tester".to_string())
            .expect("add identity");
        assert_eq!(build_identities_list(&state).expect("list").len(), 1);

        let pgn = "[Event \"Test\"]\n[Site \"https://lichess.org/abc\"]\n[White \"tester\"]\n[Black \"opp\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0\n";
        let report = build_import_pgn_text(&state, pgn.to_string(), None).expect("import pgn");
        assert_eq!(report.imported, 1);

        let batches = build_import_batches_list(&state).expect("batches");
        assert_eq!(batches.len(), 1);

        let exported = build_pgn_export_collection(
            &state,
            None,
            Some(ExportMode::Normalized),
            Some(false),
            None,
        )
        .expect("export pgn");
        assert_eq!(exported.game_count, 1);

        build_identities_delete(&state, id.id).expect("delete identity");
        assert!(build_identities_list(&state).expect("list").is_empty());
    }

    #[test]
    fn manual_moves_and_path_validation_and_vision_confirmation_gate() {
        let tmp = TestTempDir::new("gates");
        let state = make_test_state(&tmp);

        let res = build_import_manual_moves(
            &state,
            ImportManualMovesRequest {
                start_fen: None,
                moves_text: "1. e4 e5 2. Nf3 Nc6".to_string(),
                notation: "san".to_string(),
                white: Some("Me".to_string()),
                black: Some("Opp".to_string()),
                result: Some("*".to_string()),
                played_date: None,
                fallback_user_color: Some("white".to_string()),
            },
        )
        .expect("manual moves");
        assert_eq!(res.import_report.imported, 1);
        assert_eq!(res.parsed.uci_line.len(), 4);

        assert!(validate_existing_file_path("", "file").is_err());
        assert!(validate_existing_file_path("/nonexistent/file.pgn\0", "file").is_err());
        assert!(validate_existing_dir_path("/nonexistent/dir", "dir").is_err());

        let payload =
            build_verification_payload(None, None, None, None, QualityStatus::Experimental);
        assert!(!payload.can_save);
        let unconfirmed = UserConfirmation {
            user_confirmed: false,
            orientation_confirmed: true,
            resolved_unknown_squares: true,
            confirmed_fen: crate::chess::STARTING_FEN.to_string(),
            claim_full_pgn: false,
            confirmed_moves_san: None,
        };
        assert!(validate_confirmation(&payload, &unconfirmed).is_err());
    }

    #[test]
    fn ts_bindings_match_generated_directory_byte_for_byte() {
        let tmp = TestTempDir::new("ts-rs");
        let cfg = ts_rs::Config::new()
            .with_out_dir(&tmp.0)
            .with_large_int("number");

        // Shell, DB, settings, backup
        ErrorCode::export_all(&cfg).expect("ErrorCode");
        AppError::export_all(&cfg).expect("AppError");
        PowerSource::export_all(&cfg).expect("PowerSource");
        PowerStatus::export_all(&cfg).expect("PowerStatus");
        PlatformInfo::export_all(&cfg).expect("PlatformInfo");
        AppInfo::export_all(&cfg).expect("AppInfo");
        AppHealth::export_all(&cfg).expect("AppHealth");
        LicenceEntry::export_all(&cfg).expect("LicenceEntry");
        LicencesBundle::export_all(&cfg).expect("LicencesBundle");
        SingleInstanceEvent::export_all(&cfg).expect("SingleInstanceEvent");
        StartupRecoverySummary::export_all(&cfg).expect("StartupRecoverySummary");
        BackupReminderStatus::export_all(&cfg).expect("BackupReminderStatus");
        DbStatusDto::export_all(&cfg).expect("DbStatusDto");
        DbIntegrityReport::export_all(&cfg).expect("DbIntegrityReport");
        ThemeSetting::export_all(&cfg).expect("ThemeSetting");
        AppSettingsDto::export_all(&cfg).expect("AppSettingsDto");
        SettingEntryDto::export_all(&cfg).expect("SettingEntryDto");
        BackupKind::export_all(&cfg).expect("BackupKind");
        BackupManifest::export_all(&cfg).expect("BackupManifest");
        BackupListEntry::export_all(&cfg).expect("BackupListEntry");

        // Chess & PGN
        PositionStatus::export_all(&cfg).expect("PositionStatus");
        OpeningMatch::export_all(&cfg).expect("OpeningMatch");
        FenValidationDto::export_all(&cfg).expect("FenValidationDto");
        LegalMovesDto::export_all(&cfg).expect("LegalMovesDto");
        ApplyMoveResultDto::export_all(&cfg).expect("ApplyMoveResultDto");
        MaterialPhaseDto::export_all(&cfg).expect("MaterialPhaseDto");
        ImportBatchDto::export_all(&cfg).expect("ImportBatchDto");
        ImportOptions::export_all(&cfg).expect("ImportOptions");
        ImportBatchReport::export_all(&cfg).expect("ImportBatchReport");
        ImportManualMovesRequest::export_all(&cfg).expect("ImportManualMovesRequest");
        ImportManualMovesResultDto::export_all(&cfg).expect("ImportManualMovesResultDto");
        ExportMode::export_all(&cfg).expect("ExportMode");
        ExportPgnResultDto::export_all(&cfg).expect("ExportPgnResultDto");
        Identity::export_all(&cfg).expect("Identity");

        // Engine & analysis
        crate::engine::ScoreValue::export_all(&cfg).expect("ScoreValue");
        EngineInfo::export_all(&cfg).expect("EngineInfo");
        SearchResult::export_all(&cfg).expect("SearchResult");
        EngineStatusDto::export_all(&cfg).expect("EngineStatusDto");
        EngineStartRequest::export_all(&cfg).expect("EngineStartRequest");
        EngineReconfigureRequest::export_all(&cfg).expect("EngineReconfigureRequest");
        AnalyzePositionRequest::export_all(&cfg).expect("AnalyzePositionRequest");
        EngineUpdateEvent::export_all(&cfg).expect("EngineUpdateEvent");
        AnalysisJob::export_all(&cfg).expect("AnalysisJob");
        QueueSummary::export_all(&cfg).expect("QueueSummary");
        BatchEnqueueResult::export_all(&cfg).expect("BatchEnqueueResult");
        AnalysisProgress::export_all(&cfg).expect("AnalysisProgress");
        PipelineRunSummary::export_all(&cfg).expect("PipelineRunSummary");
        ReclassifySummary::export_all(&cfg).expect("ReclassifySummary");
        AnalysisCacheStatsDto::export_all(&cfg).expect("AnalysisCacheStatsDto");
        AnalysisCacheClearResultDto::export_all(&cfg).expect("AnalysisCacheClearResultDto");
        RunNextAnalysisRequest::export_all(&cfg).expect("RunNextAnalysisRequest");
        RunNextAnalysisResultDto::export_all(&cfg).expect("RunNextAnalysisResultDto");

        // Library, annotations, .clbackup
        GameQuery::export_all(&cfg).expect("GameQuery");
        GamePage::export_all(&cfg).expect("GamePage");
        GameDetail::export_all(&cfg).expect("GameDetail");
        BulkActionResult::export_all(&cfg).expect("BulkActionResult");
        ExportJsonResultDto::export_all(&cfg).expect("ExportJsonResultDto");
        Note::export_all(&cfg).expect("Note");
        Bookmark::export_all(&cfg).expect("Bookmark");
        UserVariation::export_all(&cfg).expect("UserVariation");
        JournalEntry::export_all(&cfg).expect("JournalEntry");
        GameTag::export_all(&cfg).expect("GameTag");
        SaveNoteRequest::export_all(&cfg).expect("SaveNoteRequest");
        SaveBookmarkRequest::export_all(&cfg).expect("SaveBookmarkRequest");
        SaveVariationRequest::export_all(&cfg).expect("SaveVariationRequest");
        SaveJournalRequest::export_all(&cfg).expect("SaveJournalRequest");
        ClbackupCreateRequest::export_all(&cfg).expect("ClbackupCreateRequest");
        ClbackupVerifyDto::export_all(&cfg).expect("ClbackupVerifyDto");
        ClbackupRestoreDto::export_all(&cfg).expect("ClbackupRestoreDto");

        // Stats, patterns, repertoire, puzzles
        StatsFilter::export_all(&cfg).expect("StatsFilter");
        ProgressWindow::export_all(&cfg).expect("ProgressWindow");
        DashboardStats::export_all(&cfg).expect("DashboardStats");
        ProgressReport::export_all(&cfg).expect("ProgressReport");
        SwingGraph::export_all(&cfg).expect("SwingGraph");
        MaterialChart::export_all(&cfg).expect("MaterialChart");
        TimeTroubleRequest::export_all(&cfg).expect("TimeTroubleRequest");
        TimeTroubleReport::export_all(&cfg).expect("TimeTroubleReport");
        OpeningStatsReport::export_all(&cfg).expect("OpeningStatsReport");
        OpponentAnalysis::export_all(&cfg).expect("OpponentAnalysis");
        GameComparison::export_all(&cfg).expect("GameComparison");
        TrainingCalendar::export_all(&cfg).expect("TrainingCalendar");
        PatternsConfig::export_all(&cfg).expect("PatternsConfig");
        PatternsReport::export_all(&cfg).expect("PatternsReport");
        ColorSide::export_all(&cfg).expect("ColorSide");
        Repertoire::export_all(&cfg).expect("Repertoire");
        RepertoireImportRequest::export_all(&cfg).expect("RepertoireImportRequest");
        RepertoireImportReportDto::export_all(&cfg).expect("RepertoireImportReportDto");
        RepertoireTreeNode::export_all(&cfg).expect("RepertoireTreeNode");
        PlayRepertoireMoveRequest::export_all(&cfg).expect("PlayRepertoireMoveRequest");
        PlayedRepertoireMove::export_all(&cfg).expect("PlayedRepertoireMove");
        GameRepertoireComparison::export_all(&cfg).expect("GameRepertoireComparison");
        RepertoireStats::export_all(&cfg).expect("RepertoireStats");
        PuzzleStatus::export_all(&cfg).expect("PuzzleStatus");
        PuzzleRecord::export_all(&cfg).expect("PuzzleRecord");
        QueuedPuzzle::export_all(&cfg).expect("QueuedPuzzle");
        RecordPuzzleAttemptRequest::export_all(&cfg).expect("RecordPuzzleAttemptRequest");
        AttemptResult::export_all(&cfg).expect("AttemptResult");
        PuzzleStats::export_all(&cfg).expect("PuzzleStats");

        // Tablebase & vision
        TablebaseStatus::export_all(&cfg).expect("TablebaseStatus");
        TablebaseProbeOutcome::export_all(&cfg).expect("TablebaseProbeOutcome");
        TablebaseBestMovesOutcome::export_all(&cfg).expect("TablebaseBestMovesOutcome");
        TablebaseGuidanceDto::export_all(&cfg).expect("TablebaseGuidanceDto");
        TrainedDataDto::export_all(&cfg).expect("TrainedDataDto");
        CalibrationResultDto::export_all(&cfg).expect("CalibrationResultDto");
        ReconstructMovesRequest::export_all(&cfg).expect("ReconstructMovesRequest");
        ReconstructionResult::export_all(&cfg).expect("ReconstructionResult");
        MoveFragment::export_all(&cfg).expect("MoveFragment");
        MergedMoveList::export_all(&cfg).expect("MergedMoveList");
        VerificationPayload::export_all(&cfg).expect("VerificationPayload");
        VisionConfirmSaveRequest::export_all(&cfg).expect("VisionConfirmSaveRequest");
        VisionSaveResultDto::export_all(&cfg).expect("VisionSaveResultDto");

        let mut expected_files: Vec<String> = fs::read_dir(&tmp.0)
            .expect("read generated temp dir")
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.ends_with(".ts"))
            .collect();
        expected_files.sort();
        assert!(expected_files.len() >= 100);

        let target_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("lib")
            .join("generated");

        if std::env::var("CHESSLAB_UPDATE_TS_BINDINGS").as_deref() == Ok("1") {
            fs::create_dir_all(&target_dir).expect("create src/lib/generated");
            if let Ok(entries) = fs::read_dir(&target_dir) {
                for entry in entries.filter_map(Result::ok) {
                    let name = entry.file_name();
                    let name_str = name.to_string_lossy();
                    if name_str.ends_with(".ts")
                        && !expected_files.iter().any(|e| e == name_str.as_ref())
                    {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
            for name in &expected_files {
                let bytes = fs::read(tmp.0.join(name)).expect("read generated binding");
                fs::write(target_dir.join(name), bytes).expect("write binding to repo");
            }
        }

        let mut actual_files: Vec<String> = fs::read_dir(&target_dir)
            .expect("read src/lib/generated; run with CHESSLAB_UPDATE_TS_BINDINGS=1 to generate")
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.ends_with(".ts"))
            .collect();
        actual_files.sort();
        assert_eq!(
            actual_files, expected_files,
            "TypeScript binding file set drift detected; regenerate with CHESSLAB_UPDATE_TS_BINDINGS=1"
        );

        for name in &expected_files {
            let expected = fs::read(tmp.0.join(name)).expect("read temp binding");
            let actual = fs::read(target_dir.join(name)).expect("read repo binding");
            assert_eq!(
                actual, expected,
                "TypeScript binding drift detected for {name}; regenerate with CHESSLAB_UPDATE_TS_BINDINGS=1"
            );
        }
    }
}
