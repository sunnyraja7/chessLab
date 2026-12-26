// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed application error model (`docs/SPEC.md` Part 16).
//!
//! Every command and backend module converts failures into [`AppError`] so the UI
//! always receives a stable machine code, a plain user-facing message (without
//! raw stack traces), optional diagnostic detail, and a concrete recovery step.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

const MAX_USER_MESSAGE_CHARS: usize = 240;
pub const REDACTED_DETAIL: &str = "[diagnostic detail redacted]";

/// Stable machine-readable error categories exported to TypeScript via `ts-rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    PgnMalformed,
    PgnIllegalMove,
    InvalidFen,
    EngineMissing,
    EngineCrash,
    EngineTimeout,
    EngineProtocolFault,
    DiskFull,
    StorageReadOnly,
    DatabaseReadOnly,
    DatabaseLocked,
    DatabaseCorrupt,
    MigrationFailed,
    MigrationDowngrade,
    ImageUnreadable,
    OcrFailed,
    TablebaseInvalid,
    BackupFailed,
    BackupVerifyFailed,
    BackupPathInvalid,
    RestoreFailed,
    SettingsInvalidKey,
    SettingsInvalidValue,
    SecondInstance,
    PathInvalid,
    LoggingFailed,
    PlatformError,
    LicenceReadFailed,
    IpcUnavailable,
    NotFound,
    InvalidInput,
    Io,
    Internal,
}

impl ErrorCode {
    /// Returns the canonical `SCREAMING_SNAKE_CASE` code string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PgnMalformed => "PGN_MALFORMED",
            Self::PgnIllegalMove => "PGN_ILLEGAL_MOVE",
            Self::InvalidFen => "INVALID_FEN",
            Self::EngineMissing => "ENGINE_MISSING",
            Self::EngineCrash => "ENGINE_CRASH",
            Self::EngineTimeout => "ENGINE_TIMEOUT",
            Self::EngineProtocolFault => "ENGINE_PROTOCOL_FAULT",
            Self::DiskFull => "DISK_FULL",
            Self::StorageReadOnly => "STORAGE_READ_ONLY",
            Self::DatabaseReadOnly => "DATABASE_READ_ONLY",
            Self::DatabaseLocked => "DATABASE_LOCKED",
            Self::DatabaseCorrupt => "DATABASE_CORRUPT",
            Self::MigrationFailed => "MIGRATION_FAILED",
            Self::MigrationDowngrade => "MIGRATION_DOWNGRADE",
            Self::ImageUnreadable => "IMAGE_UNREADABLE",
            Self::OcrFailed => "OCR_FAILED",
            Self::TablebaseInvalid => "TABLEBASE_INVALID",
            Self::BackupFailed => "BACKUP_FAILED",
            Self::BackupVerifyFailed => "BACKUP_VERIFY_FAILED",
            Self::BackupPathInvalid => "BACKUP_PATH_INVALID",
            Self::RestoreFailed => "RESTORE_FAILED",
            Self::SettingsInvalidKey => "SETTINGS_INVALID_KEY",
            Self::SettingsInvalidValue => "SETTINGS_INVALID_VALUE",
            Self::SecondInstance => "SECOND_INSTANCE",
            Self::PathInvalid => "PATH_INVALID",
            Self::LoggingFailed => "LOGGING_FAILED",
            Self::PlatformError => "PLATFORM_ERROR",
            Self::LicenceReadFailed => "LICENCE_READ_FAILED",
            Self::IpcUnavailable => "IPC_UNAVAILABLE",
            Self::NotFound => "NOT_FOUND",
            Self::InvalidInput => "INVALID_INPUT",
            Self::Io => "IO",
            Self::Internal => "INTERNAL",
        }
    }

    /// Default actionable recovery guidance aligned with `docs/SPEC.md` Part 16.
    #[must_use]
    pub const fn default_recovery(self) -> &'static str {
        match self {
            Self::PgnMalformed | Self::PgnIllegalMove | Self::InvalidFen => {
                "Inspect the reported game, move, or FEN field and fix or skip it; other valid games can still be imported."
            }
            Self::EngineMissing => {
                "Verify the bundled Stockfish binary or select a valid engine path in Settings. Non-engine features remain usable."
            }
            Self::EngineCrash | Self::EngineTimeout | Self::EngineProtocolFault => {
                "Restart analysis or lower engine depth/threads in Settings. Your saved games and existing reviews remain usable."
            }
            Self::DiskFull => {
                "Writes have stopped to protect your data. Free disk space on the ChessLabData drive and try again."
            }
            Self::StorageReadOnly => {
                "Check write permissions on the ChessLabData folder and try again."
            }
            Self::DatabaseReadOnly | Self::DatabaseLocked => {
                "Close any other process locking ChessLabData, check folder permissions, and retry."
            }
            Self::DatabaseCorrupt => {
                "Open recovery options to restore a verified backup. The original database file has been left untouched."
            }
            Self::MigrationFailed => {
                "Your previous database has been preserved. Check local logs and restore the pre-migration backup if needed."
            }
            Self::MigrationDowngrade => {
                "This database was created by a newer CHESSLAB version. Install the newer version to open it safely."
            }
            Self::ImageUnreadable | Self::OcrFailed => {
                "Use manual square correction or manual board setup to enter the position."
            }
            Self::TablebaseInvalid => {
                "Tablebase probing has been disabled for the invalid file. Select a valid Syzygy folder in Settings."
            }
            Self::BackupFailed => {
                "Your existing data is untouched. Check available disk space and folder permissions, then retry the backup."
            }
            Self::BackupVerifyFailed => {
                "The temporary backup did not pass verification and was discarded. Your live database is untouched; run an integrity check and retry."
            }
            Self::BackupPathInvalid => {
                "Choose a backup filename stored directly inside ChessLabData/backups without path separators or symlinks."
            }
            Self::RestoreFailed => {
                "Your previous data is untouched. Choose a verified backup archive and retry."
            }
            Self::SettingsInvalidKey => {
                "Use a supported CHESSLAB setting key and refresh the Settings screen."
            }
            Self::SettingsInvalidValue => {
                "Provide a valid value for this setting or reset the corrupted setting entry."
            }
            Self::SecondInstance => "Switch to the already-open CHESSLAB window.",
            Self::PathInvalid => {
                "Choose a valid local path inside your user folders or ChessLabData."
            }
            Self::LoggingFailed => {
                "Check write permissions and disk space for the ChessLabData logs folder. The app can still run without file logging."
            }
            Self::PlatformError => {
                "Check system permissions and restart CHESSLAB. See Settings diagnostics for details."
            }
            Self::LicenceReadFailed => {
                "Reinstall CHESSLAB or inspect the LICENSE and THIRD_PARTY_NOTICES.md files in the installation folder."
            }
            Self::IpcUnavailable => {
                "Run CHESSLAB as the desktop application so frontend commands can reach the local Rust core."
            }
            Self::NotFound => "Confirm the requested item still exists and refresh the screen.",
            Self::InvalidInput => "Check the entered values and try again.",
            Self::Io => "Check local file permissions and available disk space, then try again.",
            Self::Internal => {
                "Retry the screen or restart CHESSLAB. Check local logs if the problem persists."
            }
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Unified typed error contract returned across Tauri IPC commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error, TS)]
#[error("{message}")]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    pub detail: Option<String>,
    pub recovery: String,
}

impl AppError {
    /// Constructs a typed error while ensuring UI-facing fields never expose raw stack traces.
    #[must_use]
    pub fn new(
        code: ErrorCode,
        message: impl Into<String>,
        detail: Option<impl Into<String>>,
        recovery: impl Into<String>,
    ) -> Self {
        let raw_message = message.into();
        let safe_message = sanitize_user_message(&raw_message, "An unexpected error occurred.");
        let safe_recovery = sanitize_user_message(&recovery.into(), code.default_recovery());
        let safe_detail = detail.and_then(|d| sanitize_detail(&d.into()));
        Self {
            code,
            message: safe_message,
            detail: safe_detail,
            recovery: safe_recovery,
        }
    }

    /// Constructs a typed error using the canonical recovery step for `code`.
    #[must_use]
    pub fn with_default_recovery(
        code: ErrorCode,
        message: impl Into<String>,
        detail: Option<impl Into<String>>,
    ) -> Self {
        Self::new(code, message, detail, code.default_recovery())
    }

    #[must_use]
    pub fn io(message: impl Into<String>, detail: Option<impl Into<String>>) -> Self {
        Self::with_default_recovery(ErrorCode::Io, message, detail)
    }

    #[must_use]
    pub fn invalid_input(message: impl Into<String>, detail: Option<impl Into<String>>) -> Self {
        Self::with_default_recovery(ErrorCode::InvalidInput, message, detail)
    }

    #[must_use]
    pub fn path_invalid(message: impl Into<String>, detail: Option<impl Into<String>>) -> Self {
        Self::with_default_recovery(ErrorCode::PathInvalid, message, detail)
    }

    #[must_use]
    pub fn not_found(message: impl Into<String>, detail: Option<impl Into<String>>) -> Self {
        Self::with_default_recovery(ErrorCode::NotFound, message, detail)
    }

    #[must_use]
    pub fn logging_failed(message: impl Into<String>, detail: Option<impl Into<String>>) -> Self {
        Self::with_default_recovery(ErrorCode::LoggingFailed, message, detail)
    }

    #[must_use]
    pub fn platform(message: impl Into<String>, detail: Option<impl Into<String>>) -> Self {
        Self::with_default_recovery(ErrorCode::PlatformError, message, detail)
    }

    #[must_use]
    pub fn licence_read_failed(
        message: impl Into<String>,
        detail: Option<impl Into<String>>,
    ) -> Self {
        Self::with_default_recovery(ErrorCode::LicenceReadFailed, message, detail)
    }

    #[must_use]
    pub fn backup_failed(message: impl Into<String>, detail: Option<impl Into<String>>) -> Self {
        Self::with_default_recovery(ErrorCode::BackupFailed, message, detail)
    }

    #[must_use]
    pub fn backup_verify_failed(
        message: impl Into<String>,
        detail: Option<impl Into<String>>,
    ) -> Self {
        Self::with_default_recovery(ErrorCode::BackupVerifyFailed, message, detail)
    }

    #[must_use]
    pub fn backup_path_invalid(
        message: impl Into<String>,
        detail: Option<impl Into<String>>,
    ) -> Self {
        Self::with_default_recovery(ErrorCode::BackupPathInvalid, message, detail)
    }

    #[must_use]
    pub fn settings_invalid_key(
        message: impl Into<String>,
        detail: Option<impl Into<String>>,
    ) -> Self {
        Self::with_default_recovery(ErrorCode::SettingsInvalidKey, message, detail)
    }

    #[must_use]
    pub fn settings_invalid_value(
        message: impl Into<String>,
        detail: Option<impl Into<String>>,
    ) -> Self {
        Self::with_default_recovery(ErrorCode::SettingsInvalidValue, message, detail)
    }

    #[must_use]
    pub fn internal(message: impl Into<String>, detail: Option<impl Into<String>>) -> Self {
        Self::with_default_recovery(ErrorCode::Internal, message, detail)
    }
}

/// Convenience alias for CHESSLAB backend operations.
pub type AppResult<T> = Result<T, AppError>;

fn is_stack_frame_line(line: &str) -> bool {
    let trimmed_start = line.trim_start();
    if trimmed_start.len() == line.len() {
        return false;
    }
    let lower = trimmed_start.to_ascii_lowercase();
    if lower.starts_with("at ") || lower.starts_with("at\t") {
        return true;
    }
    if lower.starts_with("file \"") && lower.contains("\", line ") {
        return true;
    }
    let digit_count = trimmed_start.bytes().take_while(u8::is_ascii_digit).count();
    digit_count > 0 && trimmed_start.as_bytes().get(digit_count) == Some(&b':')
}

/// Returns `true` when `raw` looks like a Rust, JS, Java, or Python stack trace or panic frame.
#[must_use]
pub fn contains_stack_trace(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("stack backtrace:")
        || lower.contains("rust_backtrace")
        || lower.contains("panicked at ")
        || lower.contains("traceback (most recent call last):")
    {
        return true;
    }
    raw.split(['\n', '\r', '\u{2028}', '\u{2029}'])
        .any(is_stack_frame_line)
}

/// Redacts raw stack traces from optional diagnostic detail strings.
#[must_use]
pub fn sanitize_detail(raw: &str) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }
    if contains_stack_trace(raw) {
        return Some(REDACTED_DETAIL.to_string());
    }
    Some(raw.to_string())
}

/// Strips multi-line stack traces and caps user-facing messages on UTF-8 boundaries.
#[must_use]
pub fn sanitize_user_message(raw: &str, fallback: &str) -> String {
    if contains_stack_trace(raw) {
        return fallback.to_string();
    }

    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return fallback.to_string();
    }

    if collapsed.chars().count() <= MAX_USER_MESSAGE_CHARS {
        return collapsed;
    }

    let mut out = String::new();
    for ch in collapsed
        .chars()
        .take(MAX_USER_MESSAGE_CHARS.saturating_sub(1))
    {
        out.push(ch);
    }
    out.push('…');
    out
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        let detail = Some(err.to_string());
        match err.raw_os_error() {
            // Unix ENOSPC (28) / Windows ERROR_DISK_FULL (112)
            Some(28) | Some(112) => Self::with_default_recovery(
                ErrorCode::DiskFull,
                "Disk space is exhausted; writes have stopped.",
                detail,
            ),
            // Unix EROFS (30) / Windows ERROR_WRITE_PROTECT (19)
            Some(30) | Some(19) => Self::with_default_recovery(
                ErrorCode::StorageReadOnly,
                "The storage location is read-only; writes have stopped.",
                detail,
            ),
            _ => match err.kind() {
                std::io::ErrorKind::StorageFull => Self::with_default_recovery(
                    ErrorCode::DiskFull,
                    "Disk space is exhausted; writes have stopped.",
                    detail,
                ),
                std::io::ErrorKind::ReadOnlyFilesystem => Self::with_default_recovery(
                    ErrorCode::StorageReadOnly,
                    "The storage location is read-only; writes have stopped.",
                    detail,
                ),
                std::io::ErrorKind::NotFound => Self::with_default_recovery(
                    ErrorCode::NotFound,
                    "The requested file or folder was not found.",
                    detail,
                ),
                std::io::ErrorKind::PermissionDenied => Self::with_default_recovery(
                    ErrorCode::StorageReadOnly,
                    "Permission was denied while accessing local storage.",
                    detail,
                ),
                _ => Self::with_default_recovery(
                    ErrorCode::Io,
                    "A local file operation failed.",
                    detail,
                ),
            },
        }
    }
}

impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        let summary = err.to_string();
        Self::internal(
            sanitize_user_message(&summary, "An unexpected internal error occurred."),
            Some(summary),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_code_serializes_screaming_snake_case() {
        let json = serde_json::to_string(&ErrorCode::PgnIllegalMove).expect("serialize code");
        assert_eq!(json, "\"PGN_ILLEGAL_MOVE\"");

        let decoded: ErrorCode = serde_json::from_str("\"DISK_FULL\"").expect("deserialize code");
        assert_eq!(decoded, ErrorCode::DiskFull);
        assert_eq!(
            ErrorCode::LicenceReadFailed.to_string(),
            "LICENCE_READ_FAILED"
        );
    }

    #[test]
    fn app_error_roundtrips_json_and_display_excludes_detail() {
        let err = AppError::new(
            ErrorCode::EngineMissing,
            "Stockfish executable could not be found.",
            Some("expected at /opt/engine/stockfish"),
            "Check engine path in Settings.",
        );

        assert_eq!(err.to_string(), "Stockfish executable could not be found.");
        assert!(!err.to_string().contains("/opt/engine"));

        let json = serde_json::to_string(&err).expect("serialize AppError");
        let parsed: AppError = serde_json::from_str(&json).expect("deserialize AppError");
        assert_eq!(parsed, err);
    }

    #[test]
    fn sanitize_strips_stack_traces_and_truncates_utf8_safely() {
        let trace = "oops\nstack backtrace:\n   0: std::panicking::begin_panic";
        assert_eq!(
            sanitize_user_message(trace, "Safe fallback."),
            "Safe fallback."
        );

        let js_trace = "Boom\n    at render (App.tsx:12:4)";
        assert_eq!(
            sanitize_user_message(js_trace, "Safe fallback."),
            "Safe fallback."
        );

        let long_utf8 = "é".repeat(300);
        let truncated = sanitize_user_message(&long_utf8, "fallback");
        assert_eq!(truncated.chars().count(), MAX_USER_MESSAGE_CHARS);
        assert!(truncated.ends_with('…'));
    }

    #[test]
    fn from_io_error_classifies_common_os_failures() {
        let disk_full = AppError::from(std::io::Error::from_raw_os_error(28));
        assert_eq!(disk_full.code, ErrorCode::DiskFull);

        let read_only = AppError::from(std::io::Error::from_raw_os_error(30));
        assert_eq!(read_only.code, ErrorCode::StorageReadOnly);

        let not_found =
            AppError::from(std::io::Error::new(std::io::ErrorKind::NotFound, "missing"));
        assert_eq!(not_found.code, ErrorCode::NotFound);

        let denied = AppError::from(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "denied",
        ));
        assert_eq!(denied.code, ErrorCode::StorageReadOnly);

        let storage_full = AppError::from(std::io::Error::new(
            std::io::ErrorKind::StorageFull,
            "no space left",
        ));
        assert_eq!(storage_full.code, ErrorCode::DiskFull);

        let ro_fs = AppError::from(std::io::Error::new(
            std::io::ErrorKind::ReadOnlyFilesystem,
            "read-only fs",
        ));
        assert_eq!(ro_fs.code, ErrorCode::StorageReadOnly);
    }

    #[test]
    fn sanitize_redacts_common_trace_formats_in_message_and_detail() {
        let trace_samples = [
            "Err\n\tat foo (bar.js:1:2)",
            "Err\n\t at foo (bar.js:1:2)",
            "Err\n  at foo (bar.js:1:2)",
            "Err\n  0: rust_begin_unwind",
            "Error!\nstack backtrace:\n   0: std::panicking::foo",
            "panicked at src/main.rs:10:5: boom",
            "Traceback (most recent call last): File \"a.py\", line 1",
            "Failure\n  File \"app.py\", line 12, in run",
        ];

        for sample in trace_samples {
            assert_eq!(
                sanitize_user_message(sample, "Safe fallback."),
                "Safe fallback.",
                "sample={sample:?}"
            );
            let err = AppError::new(ErrorCode::Internal, sample, Some(sample), "Retry.");
            assert_eq!(
                err.message, "An unexpected error occurred.",
                "sample={sample:?}"
            );
            assert_eq!(
                err.detail.as_deref(),
                Some(REDACTED_DETAIL),
                "sample={sample:?}"
            );
        }

        // Concise non-trace detail remains intact.
        let safe_err = AppError::new(
            ErrorCode::EngineMissing,
            "Stockfish missing.",
            Some("expected at /opt/engine/stockfish"),
            "Check Settings.",
        );
        assert_eq!(
            safe_err.detail.as_deref(),
            Some("expected at /opt/engine/stockfish")
        );
    }

    #[test]
    fn from_anyhow_error_does_not_leak_backtrace_in_message_or_detail() {
        let raw = anyhow::anyhow!("panicked at src/main.rs:10:5: boom");
        let err = AppError::from(raw);
        assert_eq!(err.code, ErrorCode::Internal);
        assert_eq!(err.message, "An unexpected internal error occurred.");
        assert_eq!(err.detail.as_deref(), Some(REDACTED_DETAIL));

        let backtrace = anyhow::anyhow!("Error!\nstack backtrace:\n   0: std::panicking::foo");
        let bt_err = AppError::from(backtrace);
        assert_eq!(bt_err.message, "An unexpected internal error occurred.");
        assert_eq!(bt_err.detail.as_deref(), Some(REDACTED_DETAIL));
    }
}
