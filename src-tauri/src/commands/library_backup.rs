// SPDX-License-Identifier: GPL-3.0-or-later

//! Library query/recycle/JSON-export, annotations (notes, bookmarks, variations, journal, tags),
//! and `.clbackup` archive IPC commands.

use std::collections::BTreeMap;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::backup::{
    BackupManifest, ClbackupManifest, ClbackupOptions, ClbackupRestoreLimits, create_clbackup,
    restore_clbackup, verify_clbackup,
};
use crate::db::{APP_MAX_SCHEMA_VERSION, Database};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::library::{
    Bookmark, BulkActionResult, GameDetail, GamePage, GameQuery, GameTag, JournalEntry,
    JsonExportOptions, Note, UserVariation, VariationOrigin, create_bookmark, create_journal_entry,
    create_note, create_user_variation, delete_bookmark, delete_game_tag, delete_journal_entry,
    delete_note, delete_user_variation, export_database_json, list_bookmarks, list_game_tags,
    list_journal_entries, list_notes, list_user_variations, load_game_detail,
    permanent_delete_games_with_snapshot, purge_expired_recycle_bin_with_snapshot, query_games,
    restore_games, set_game_tag, soft_delete_games, update_bookmark_title, update_journal_entry,
    update_note, update_user_variation_comment,
};
use crate::platform;

use super::{
    AppState, DbHandleState, require_db, validate_existing_file_path, validate_output_file_path,
};

/// Summary returned by `library_export_json` (avoids sending unbounded DB payloads over IPC).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ExportJsonResultDto {
    pub format: String,
    pub export_schema_version: u32,
    pub db_schema_version: u32,
    pub app_version: String,
    pub exported_at: String,
    pub row_counts: BTreeMap<String, u64>,
    pub written_path: Option<String>,
    pub byte_length: u64,
    pub json_preview: Option<String>,
}

/// Request payload for `notes_save` (create when `id` is `None`, update otherwise).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveNoteRequest {
    pub id: Option<i64>,
    pub game_id: Option<i64>,
    pub ply: Option<i64>,
    pub fen: Option<String>,
    pub body: String,
}

/// Request payload for `bookmarks_save` (create when `id` is `None`, update title otherwise).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveBookmarkRequest {
    pub id: Option<i64>,
    pub game_id: Option<i64>,
    pub ply: Option<i64>,
    pub fen: String,
    pub title: Option<String>,
}

/// Request payload for `variations_save` (create when `id` is `None`, update comment otherwise).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveVariationRequest {
    pub id: Option<i64>,
    pub game_id: i64,
    pub from_ply: i64,
    pub moves_uci: Vec<String>,
    pub comment: Option<String>,
    pub origin: Option<VariationOrigin>,
}

/// Request payload for `journal_save` (create when `id` is `None`, update otherwise).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SaveJournalRequest {
    pub id: Option<i64>,
    pub game_id: Option<i64>,
    pub body: String,
}

/// Request payload for `clbackup_create`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClbackupCreateRequest {
    pub output_path: String,
    pub include_screenshots: Option<bool>,
    pub include_repertoires: Option<bool>,
}

/// Verification response returned by `clbackup_verify`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClbackupVerifyDto {
    pub manifest: ClbackupManifest,
    pub schema_version: u32,
    pub db_sha256: String,
    pub db_size_bytes: u64,
    pub row_counts: BTreeMap<String, u64>,
    pub entry_count: usize,
}

/// Restore outcome returned by `clbackup_restore`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ClbackupRestoreDto {
    pub manifest: ClbackupManifest,
    pub safety_backup: Option<BackupManifest>,
    pub safety_backup_file_name: Option<String>,
    pub restored_db_path: String,
    pub restored_screenshots_count: usize,
    pub has_repertoires_backup: bool,
    pub warnings: Vec<String>,
    pub db_reopened: bool,
}

#[tauri::command]
pub fn library_query_games(
    state: tauri::State<'_, AppState>,
    query: Option<GameQuery>,
) -> AppResult<GamePage> {
    let db = require_db(&state)?;
    let q = query.unwrap_or_default();
    db.read(|conn| query_games(conn, &q))
}

#[tauri::command]
pub fn library_game_detail(
    state: tauri::State<'_, AppState>,
    game_id: i64,
) -> AppResult<GameDetail> {
    let db = require_db(&state)?;
    db.read(|conn| load_game_detail(conn, game_id))
}

#[tauri::command]
pub fn library_soft_delete(
    state: tauri::State<'_, AppState>,
    game_ids: Vec<i64>,
) -> AppResult<BulkActionResult> {
    let db = require_db(&state)?;
    db.write(move |conn| soft_delete_games(conn, &game_ids, SystemTime::now()))
}

#[tauri::command]
pub fn library_restore(
    state: tauri::State<'_, AppState>,
    game_ids: Vec<i64>,
) -> AppResult<BulkActionResult> {
    let db = require_db(&state)?;
    db.write(move |conn| restore_games(conn, &game_ids, SystemTime::now()))
}

#[tauri::command]
pub fn library_permanent_delete(
    state: tauri::State<'_, AppState>,
    game_ids: Vec<i64>,
    delete_puzzles: Option<bool>,
) -> AppResult<BulkActionResult> {
    let db = require_db(&state)?;
    let backups_dir = db.backups_dir().to_path_buf();
    let del_puzzles = delete_puzzles.unwrap_or(false);
    db.write(move |conn| {
        permanent_delete_games_with_snapshot(
            conn,
            &backups_dir,
            &game_ids,
            del_puzzles,
            env!("CARGO_PKG_VERSION"),
            SystemTime::now(),
        )
    })
}

#[tauri::command]
pub fn library_purge_expired(
    state: tauri::State<'_, AppState>,
    delete_puzzles: Option<bool>,
) -> AppResult<BulkActionResult> {
    let db = require_db(&state)?;
    let backups_dir = db.backups_dir().to_path_buf();
    let del_puzzles = delete_puzzles.unwrap_or(false);
    db.write(move |conn| {
        purge_expired_recycle_bin_with_snapshot(
            conn,
            &backups_dir,
            SystemTime::now(),
            del_puzzles,
            env!("CARGO_PKG_VERSION"),
        )
    })
}

#[tauri::command]
pub fn library_export_json(
    state: tauri::State<'_, AppState>,
    output_path: Option<String>,
    include_deleted: Option<bool>,
    include_engine_evals: Option<bool>,
) -> AppResult<ExportJsonResultDto> {
    let db = require_db(&state)?;
    let opts = JsonExportOptions {
        include_deleted: include_deleted.unwrap_or(true),
        include_engine_evals: include_engine_evals.unwrap_or(false),
    };
    let snapshot = db.read(|conn| {
        export_database_json(conn, &opts, env!("CARGO_PKG_VERSION"), SystemTime::now())
    })?;
    let json = serde_json::to_string_pretty(&snapshot).map_err(|err| {
        AppError::internal("Failed to serialize JSON export.", Some(err.to_string()))
    })?;
    let byte_length = u64::try_from(json.len()).unwrap_or(u64::MAX);
    let (written_path, json_preview) = if let Some(raw_path) = output_path {
        let dest = validate_output_file_path(&raw_path, "JSON export path")?;
        std::fs::write(&dest, json.as_bytes()).map_err(AppError::from)?;
        (Some(dest.to_string_lossy().into_owned()), None)
    } else {
        let preview = if json.len() <= 2 * 1024 * 1024 {
            Some(json)
        } else {
            None
        };
        (None, preview)
    };
    Ok(ExportJsonResultDto {
        format: snapshot.format,
        export_schema_version: snapshot.export_schema_version,
        db_schema_version: snapshot.db_schema_version,
        app_version: snapshot.app_version,
        exported_at: snapshot.exported_at,
        row_counts: snapshot.row_counts,
        written_path,
        byte_length,
        json_preview,
    })
}

#[tauri::command]
pub fn notes_list(
    state: tauri::State<'_, AppState>,
    game_id: Option<i64>,
    fen: Option<String>,
) -> AppResult<Vec<Note>> {
    let db = require_db(&state)?;
    db.read(|conn| list_notes(conn, game_id, fen.as_deref()))
}

#[tauri::command]
pub fn notes_save(state: tauri::State<'_, AppState>, request: SaveNoteRequest) -> AppResult<Note> {
    let db = require_db(&state)?;
    db.write(move |conn| match request.id {
        Some(id) => update_note(conn, id, &request.body, SystemTime::now()),
        None => create_note(
            conn,
            request.game_id,
            request.ply,
            request.fen.as_deref(),
            &request.body,
            SystemTime::now(),
        ),
    })
}

#[tauri::command]
pub fn notes_delete(state: tauri::State<'_, AppState>, id: i64) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| delete_note(conn, id))
}

#[tauri::command]
pub fn bookmarks_list(
    state: tauri::State<'_, AppState>,
    game_id: Option<i64>,
    search: Option<String>,
) -> AppResult<Vec<Bookmark>> {
    let db = require_db(&state)?;
    db.read(|conn| list_bookmarks(conn, game_id, search.as_deref()))
}

#[tauri::command]
pub fn bookmarks_save(
    state: tauri::State<'_, AppState>,
    request: SaveBookmarkRequest,
) -> AppResult<Bookmark> {
    let db = require_db(&state)?;
    db.write(move |conn| match request.id {
        Some(id) => update_bookmark_title(conn, id, request.title.as_deref()),
        None => create_bookmark(
            conn,
            request.game_id,
            request.ply,
            &request.fen,
            request.title.as_deref(),
            SystemTime::now(),
        ),
    })
}

#[tauri::command]
pub fn bookmarks_delete(state: tauri::State<'_, AppState>, id: i64) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| delete_bookmark(conn, id))
}

#[tauri::command]
pub fn variations_list(
    state: tauri::State<'_, AppState>,
    game_id: i64,
    from_ply: Option<i64>,
) -> AppResult<Vec<UserVariation>> {
    let db = require_db(&state)?;
    db.read(|conn| list_user_variations(conn, game_id, from_ply))
}

#[tauri::command]
pub fn variations_save(
    state: tauri::State<'_, AppState>,
    request: SaveVariationRequest,
) -> AppResult<UserVariation> {
    let db = require_db(&state)?;
    db.write(move |conn| match request.id {
        Some(id) => update_user_variation_comment(conn, id, request.comment.as_deref()),
        None => create_user_variation(
            conn,
            request.game_id,
            request.from_ply,
            &request.moves_uci,
            request.comment.as_deref(),
            request.origin.unwrap_or(VariationOrigin::User),
            SystemTime::now(),
        ),
    })
}

#[tauri::command]
pub fn variations_delete(state: tauri::State<'_, AppState>, id: i64) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| delete_user_variation(conn, id))
}

#[tauri::command]
pub fn journal_list(
    state: tauri::State<'_, AppState>,
    game_id: Option<i64>,
    date_from: Option<String>,
    date_to: Option<String>,
    search: Option<String>,
) -> AppResult<Vec<JournalEntry>> {
    let db = require_db(&state)?;
    db.read(|conn| {
        list_journal_entries(
            conn,
            game_id,
            date_from.as_deref(),
            date_to.as_deref(),
            search.as_deref(),
        )
    })
}

#[tauri::command]
pub fn journal_save(
    state: tauri::State<'_, AppState>,
    request: SaveJournalRequest,
) -> AppResult<JournalEntry> {
    let db = require_db(&state)?;
    db.write(move |conn| match request.id {
        Some(id) => update_journal_entry(conn, id, &request.body),
        None => create_journal_entry(conn, request.game_id, &request.body, SystemTime::now()),
    })
}

#[tauri::command]
pub fn journal_delete(state: tauri::State<'_, AppState>, id: i64) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| delete_journal_entry(conn, id))
}

#[tauri::command]
pub fn tags_list(state: tauri::State<'_, AppState>, game_id: i64) -> AppResult<Vec<GameTag>> {
    let db = require_db(&state)?;
    db.read(|conn| list_game_tags(conn, game_id))
}

#[tauri::command]
pub fn tags_set(
    state: tauri::State<'_, AppState>,
    game_id: i64,
    name: String,
    value: String,
) -> AppResult<GameTag> {
    let db = require_db(&state)?;
    db.write(move |conn| set_game_tag(conn, game_id, &name, &value))
}

#[tauri::command]
pub fn tags_delete(state: tauri::State<'_, AppState>, game_id: i64, name: String) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| delete_game_tag(conn, game_id, &name))
}

#[tauri::command]
pub fn clbackup_create(
    state: tauri::State<'_, AppState>,
    request: ClbackupCreateRequest,
) -> AppResult<ClbackupManifest> {
    let dest = validate_output_file_path(&request.output_path, "Backup archive path")?;
    let db = require_db(&state)?;
    let screenshots_dir = if request.include_screenshots.unwrap_or(false) {
        Some(platform::screenshots_dir(db.data_dir()))
    } else {
        None
    };
    let opts = ClbackupOptions {
        screenshots_dir,
        include_repertoires: request.include_repertoires.unwrap_or(true),
    };
    db.read(|conn| {
        create_clbackup(
            conn,
            &dest,
            &opts,
            env!("CARGO_PKG_VERSION"),
            SystemTime::now(),
        )
    })
}

#[tauri::command]
pub fn clbackup_verify(archive_path: String) -> AppResult<ClbackupVerifyDto> {
    let canonical = validate_existing_file_path(&archive_path, "Backup archive")?;
    let result = verify_clbackup(&canonical, &ClbackupRestoreLimits::default())?;
    Ok(ClbackupVerifyDto {
        manifest: result.manifest,
        schema_version: result.verified_db.schema_version,
        db_sha256: result.verified_db.sha256,
        db_size_bytes: result.verified_db.size_bytes,
        row_counts: result.verified_db.row_counts,
        entry_count: result.entry_count,
    })
}

#[tauri::command]
pub fn clbackup_restore(
    state: tauri::State<'_, AppState>,
    archive_path: String,
) -> AppResult<ClbackupRestoreDto> {
    let canonical = validate_existing_file_path(&archive_path, "Backup archive")?;
    let Some(data_dir) = state.data_dir.clone() else {
        return Err(AppError::with_default_recovery(
            ErrorCode::RestoreFailed,
            "Data directory is unavailable; cannot restore backup.",
            None::<String>,
        ));
    };

    // Temporarily release the managed Database handle so SQLite writer & readers close cleanly.
    let mut guard = state.db.write().map_err(|_| {
        AppError::internal(
            "Database lock poisoned during backup restore.",
            None::<String>,
        )
    })?;
    let previous = std::mem::replace(
        &mut *guard,
        DbHandleState::Unavailable(AppError::with_default_recovery(
            ErrorCode::RestoreFailed,
            "Database is temporarily closed while restoring a backup.",
            None::<String>,
        )),
    );
    drop(previous);

    let max_schema = u32::try_from(APP_MAX_SCHEMA_VERSION).unwrap_or(1);
    let restore_res = restore_clbackup(
        &canonical,
        &data_dir,
        max_schema,
        &ClbackupRestoreLimits::default(),
        env!("CARGO_PKG_VERSION"),
        SystemTime::now(),
    );

    // Always attempt to reopen the live DB so the app never stays stuck closed on error.
    let reopen = Database::open(&data_dir);
    let db_reopened = match reopen {
        Ok(new_db) => {
            *guard = DbHandleState::Ready(std::sync::Arc::new(new_db));
            true
        }
        Err(err) => {
            *guard = DbHandleState::Unavailable(err);
            false
        }
    };

    let result = restore_res?;
    Ok(ClbackupRestoreDto {
        manifest: result.manifest,
        safety_backup: result.safety_backup,
        safety_backup_file_name: result.safety_backup_file_name,
        restored_db_path: result.restored_db_path.to_string_lossy().into_owned(),
        restored_screenshots_count: result.restored_screenshots_count,
        has_repertoires_backup: result.repertoires_json_bytes.is_some(),
        warnings: result.warnings,
        db_reopened,
    })
}
