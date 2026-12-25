// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed Tauri IPC command layer for the Phase 1.1 desktop shell.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{AppError, AppResult};
use crate::logging::AppLogger;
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

/// Startup health diagnostics surfaced in Settings (never hides logging init failure).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppHealth {
    pub status: String,
    pub logging_ready: bool,
    pub logging_error: Option<String>,
    pub data_dir: Option<String>,
    pub debug_logging: bool,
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

/// Managed runtime state shared across IPC commands.
pub struct AppState {
    pub data_dir: Option<PathBuf>,
    pub logger: Option<Arc<AppLogger>>,
    pub logging_error: Option<String>,
}

impl AppState {
    #[must_use]
    pub fn degraded(data_dir: Option<PathBuf>, logging_error: String) -> Self {
        Self {
            data_dir,
            logger: None,
            logging_error: Some(logging_error),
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
    let status = if logging_ready { "ok" } else { "degraded" }.to_string();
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

#[cfg(test)]
mod tests {
    use super::*;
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
        let ok_state = AppState {
            data_dir: Some(tmp.0.clone()),
            logger: Some(Arc::new(logger)),
            logging_error: None,
        };
        let ok_health = build_app_health(&ok_state);
        assert_eq!(ok_health.status, "ok");
        assert!(ok_health.logging_ready);
        assert_eq!(ok_health.logging_error, None);
        assert!(!ok_health.debug_logging);

        let degraded = AppState::degraded(None, "Permission denied".to_string());
        let degraded_health = build_app_health(&degraded);
        assert_eq!(degraded_health.status, "degraded");
        assert!(!degraded_health.logging_ready);
        assert_eq!(
            degraded_health.logging_error.as_deref(),
            Some("Permission denied")
        );

        let write_err_state = AppState {
            data_dir: Some(tmp.0.clone()),
            logger: ok_state.logger,
            logging_error: Some("Disk full".to_string()),
        };
        let write_err_health = build_app_health(&write_err_state);
        assert_eq!(write_err_health.status, "degraded");
        assert!(!write_err_health.logging_ready);
        assert_eq!(write_err_health.logging_error.as_deref(), Some("Disk full"));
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

        let expected_files = [
            "AppError.ts",
            "AppHealth.ts",
            "AppInfo.ts",
            "ErrorCode.ts",
            "LicenceEntry.ts",
            "LicencesBundle.ts",
            "PlatformInfo.ts",
            "PowerSource.ts",
            "PowerStatus.ts",
            "SingleInstanceEvent.ts",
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
