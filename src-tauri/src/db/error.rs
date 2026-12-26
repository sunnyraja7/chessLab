// SPDX-License-Identifier: GPL-3.0-or-later

//! Mapping helpers from `rusqlite` and `rusqlite_migration` errors into [`AppError`].

use rusqlite::ffi::ErrorCode as SqliteCode;
use rusqlite_migration::MigrationDefinitionError;

use crate::error::{AppError, ErrorCode};

/// Maps a `rusqlite::Error` into a typed [`AppError`] reusing Task 1.1 codes.
#[must_use]
pub fn map_rusqlite_error(err: rusqlite::Error, context: &str) -> AppError {
    let detail = Some(format!("{context}: {err}"));
    match &err {
        rusqlite::Error::SqliteFailure(ffi_err, _) => match ffi_err.code {
            SqliteCode::DiskFull => AppError::with_default_recovery(
                ErrorCode::DiskFull,
                "Disk space is exhausted; database writes have stopped.",
                detail,
            ),
            SqliteCode::ReadOnly => AppError::with_default_recovery(
                ErrorCode::DatabaseReadOnly,
                "The database is read-only and cannot accept writes.",
                detail,
            ),
            SqliteCode::DatabaseBusy | SqliteCode::DatabaseLocked => {
                AppError::with_default_recovery(
                    ErrorCode::DatabaseLocked,
                    "The database is temporarily locked by another operation.",
                    detail,
                )
            }
            SqliteCode::DatabaseCorrupt | SqliteCode::NotADatabase => {
                AppError::with_default_recovery(
                    ErrorCode::DatabaseCorrupt,
                    "The database file is corrupted or not a valid SQLite database.",
                    detail,
                )
            }
            SqliteCode::PermissionDenied => AppError::with_default_recovery(
                ErrorCode::StorageReadOnly,
                "Permission was denied while accessing the database file.",
                detail,
            ),
            SqliteCode::ConstraintViolation => AppError::with_default_recovery(
                ErrorCode::InvalidInput,
                "Database constraint rejected the requested change.",
                detail,
            ),
            SqliteCode::SystemIoFailure | SqliteCode::CannotOpen => {
                AppError::with_default_recovery(
                    ErrorCode::Io,
                    "Could not open or access the local database file.",
                    detail,
                )
            }
            _ => AppError::internal("A local database operation failed.", detail),
        },
        rusqlite::Error::InvalidPath(_) => {
            AppError::path_invalid("The local database path is invalid.", detail)
        }
        _ => AppError::internal("A local database operation failed.", detail),
    }
}

/// Maps a `rusqlite_migration::Error` into a typed [`AppError`].
#[must_use]
pub fn map_migration_error(
    err: rusqlite_migration::Error,
    backup_file_name: Option<&str>,
) -> AppError {
    let backup_note = backup_file_name
        .map(|name| format!(" Pre-migration backup preserved: {name}."))
        .unwrap_or_default();

    match err {
        rusqlite_migration::Error::InvalidUserVersion => AppError::with_default_recovery(
            ErrorCode::DatabaseCorrupt,
            "Database schema version is invalid (negative).",
            Some("PRAGMA user_version must be non-negative"),
        ),
        rusqlite_migration::Error::MigrationDefinition(
            MigrationDefinitionError::DatabaseTooFarAhead,
        ) => AppError::with_default_recovery(
            ErrorCode::MigrationDowngrade,
            "This database was created by a newer CHESSLAB version.",
            Some("database user_version exceeds APP_MAX_SCHEMA_VERSION"),
        ),
        other => AppError::new(
            ErrorCode::MigrationFailed,
            "Database migration failed and was rolled back.",
            Some(other.to_string()),
            format!(
                "Your previous database has been preserved.{backup_note} Check local logs and retry with an updated build or restore the backup."
            ),
        ),
    }
}
