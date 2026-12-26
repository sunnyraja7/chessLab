// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed Tauri IPC command layer for the Phase 1.1 desktop shell.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::backup::{self, BackupKind, BackupListEntry, BackupManifest};
use crate::db::settings::{AppSettingsDto, SettingEntryDto};
use crate::db::{self, Database, DbIntegrityReport, DbStatusDto};
use crate::error::{AppError, AppResult};
use crate::logging::{AppLogger, LogLevel};
use crate::platform::{self, PlatformInfo};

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

/// Managed runtime state shared across IPC commands.
pub struct AppState {
    pub data_dir: Option<PathBuf>,
    pub logger: Option<Arc<AppLogger>>,
    pub logging_error: Option<String>,
    pub db: DbHandleState,
}

impl AppState {
    #[must_use]
    pub fn degraded(data_dir: Option<PathBuf>, logging_error: String, db_error: AppError) -> Self {
        Self {
            data_dir,
            logger: None,
            logging_error: Some(logging_error),
            db: DbHandleState::Unavailable(db_error),
        }
    }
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
    let (db_ready, db_status, db_error) = match &state.db {
        DbHandleState::Ready(_) => (true, "ready".to_string(), None),
        DbHandleState::Unavailable(err) => (
            false,
            db::classify_db_error_state(err.code).to_string(),
            Some(err.message.clone()),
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

fn require_db(state: &AppState) -> AppResult<&Arc<Database>> {
    match &state.db {
        DbHandleState::Ready(db) => Ok(db),
        DbHandleState::Unavailable(err) => Err(err.clone()),
    }
}

#[must_use]
pub fn build_db_status(state: &AppState) -> DbStatusDto {
    match &state.db {
        DbHandleState::Ready(db) => db
            .status()
            .unwrap_or_else(|err| db::unavailable_status(state.data_dir.as_deref(), err)),
        DbHandleState::Unavailable(err) => {
            db::unavailable_status(state.data_dir.as_deref(), err.clone())
        }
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
    match &state.db {
        DbHandleState::Ready(db) => db.list_backups(),
        DbHandleState::Unavailable(_) => {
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
    use crate::backup::BackupReminderStatus;
    use crate::db::StartupRecoverySummary;
    use crate::db::settings::ThemeSetting;
    use crate::error::ErrorCode;
    use crate::platform::{PowerSource, PowerStatus};
    use std::fs;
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
        let logger = AppLogger::new(crate::logging::LoggerConfig::with_defaults(
            tmp.0.join("logs"),
        ))
        .expect("logger");
        let db = Arc::new(Database::open(&tmp.0).expect("open db"));
        let ok_state = AppState {
            data_dir: Some(tmp.0.clone()),
            logger: Some(Arc::new(logger)),
            logging_error: None,
            db: DbHandleState::Ready(Arc::clone(&db)),
        };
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

        let write_err_state = AppState {
            data_dir: Some(tmp.0.clone()),
            logger: ok_state.logger,
            logging_error: Some("Disk full".to_string()),
            db: DbHandleState::Ready(db),
        };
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

        let gpl = bundle
            .entries
            .iter()
            .find(|e| e.id == "chesslab-gpl3")
            .expect("GPL entry");
        assert!(gpl.text.contains("GNU GENERAL PUBLIC LICENSE"));

        let notices = bundle
            .entries
            .iter()
            .find(|e| e.id == "third-party-notices")
            .expect("notices entry");
        assert!(notices.text.contains("Third-Party Notices"));

        let inter = bundle
            .entries
            .iter()
            .find(|e| e.id == "font-inter")
            .expect("Inter OFL");
        assert!(inter.text.contains("SIL OPEN FONT LICENSE"));

        let jb = bundle
            .entries
            .iter()
            .find(|e| e.id == "font-jetbrains-mono")
            .expect("JetBrains Mono OFL");
        assert!(jb.text.contains("SIL OPEN FONT LICENSE"));
    }

    #[test]
    fn ts_bindings_match_generated_directory_byte_for_byte() {
        let tmp = TestTempDir::new("ts-rs");
        let cfg = ts_rs::Config::new()
            .with_out_dir(&tmp.0)
            .with_large_int("number");

        ErrorCode::export(&cfg).expect("export ErrorCode");
        AppError::export(&cfg).expect("export AppError");
        PowerSource::export(&cfg).expect("export PowerSource");
        PowerStatus::export(&cfg).expect("export PowerStatus");
        PlatformInfo::export(&cfg).expect("export PlatformInfo");
        AppInfo::export(&cfg).expect("export AppInfo");
        AppHealth::export(&cfg).expect("export AppHealth");
        LicenceEntry::export(&cfg).expect("export LicenceEntry");
        LicencesBundle::export(&cfg).expect("export LicencesBundle");
        SingleInstanceEvent::export(&cfg).expect("export SingleInstanceEvent");
        StartupRecoverySummary::export(&cfg).expect("export StartupRecoverySummary");
        BackupReminderStatus::export(&cfg).expect("export BackupReminderStatus");
        DbStatusDto::export(&cfg).expect("export DbStatusDto");
        DbIntegrityReport::export(&cfg).expect("export DbIntegrityReport");
        ThemeSetting::export(&cfg).expect("export ThemeSetting");
        AppSettingsDto::export(&cfg).expect("export AppSettingsDto");
        SettingEntryDto::export(&cfg).expect("export SettingEntryDto");
        BackupKind::export(&cfg).expect("export BackupKind");
        BackupManifest::export(&cfg).expect("export BackupManifest");
        BackupListEntry::export(&cfg).expect("export BackupListEntry");

        let expected_files = [
            "AppError.ts",
            "AppHealth.ts",
            "AppInfo.ts",
            "AppSettingsDto.ts",
            "BackupKind.ts",
            "BackupListEntry.ts",
            "BackupManifest.ts",
            "BackupReminderStatus.ts",
            "DbIntegrityReport.ts",
            "DbStatusDto.ts",
            "ErrorCode.ts",
            "LicenceEntry.ts",
            "LicencesBundle.ts",
            "PlatformInfo.ts",
            "PowerSource.ts",
            "PowerStatus.ts",
            "SettingEntryDto.ts",
            "SingleInstanceEvent.ts",
            "StartupRecoverySummary.ts",
            "ThemeSetting.ts",
        ];

        let target_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("lib")
            .join("generated");

        if std::env::var("CHESSLAB_UPDATE_TS_BINDINGS").as_deref() == Ok("1") {
            fs::create_dir_all(&target_dir).expect("create src/lib/generated");
            for name in expected_files {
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
        assert_eq!(actual_files, expected_files);

        for name in expected_files {
            let expected = fs::read(tmp.0.join(name)).expect("read temp binding");
            let actual = fs::read(target_dir.join(name)).expect("read repo binding");
            assert_eq!(
                actual, expected,
                "TypeScript binding drift detected for {name}; regenerate with CHESSLAB_UPDATE_TS_BINDINGS=1"
            );
        }
    }
}
