// SPDX-License-Identifier: GPL-3.0-or-later

//! Game library query, bulk actions, 30-day recycle bin, annotations (notes,
//! bookmarks, validated user variations, journal, identities, tags), and PGN/JSON
//! exports (`docs/SPEC.md` Parts 3.1, 3.7, 3.9 A/B/E/M, 13, 15.1, 15.2).

pub mod actions;
pub mod annotations;
pub mod export;
pub mod identity_sync;
pub mod query;

pub use self::actions::{
    AnalysisRunSummary, BULK_DELETE_SNAPSHOT_THRESHOLD, BulkActionResult, GameDetail,
    GameMoveEntry, MotifEntry, MoveAnalysisEntry, RECYCLE_BIN_RETENTION_DAYS,
    find_expired_recycle_bin_game_ids, load_game_detail, permanent_delete_games,
    permanent_delete_games_with_snapshot, purge_expired_recycle_bin,
    purge_expired_recycle_bin_with_snapshot, restore_games, should_snapshot_bulk_delete,
    soft_delete_games,
};
pub use self::annotations::{
    Bookmark, GameTag, Identity, JournalEntry, Note, UserVariation, VariationOrigin,
    create_bookmark, create_identity, create_journal_entry, create_note, create_user_variation,
    delete_bookmark, delete_game_tag, delete_identity, delete_journal_entry, delete_note,
    delete_user_variation, get_bookmark, get_journal_entry, get_note, get_user_variation,
    list_bookmarks, list_game_tags, list_identities, list_journal_entries, list_notes,
    list_user_variations, set_game_tag, update_bookmark_title, update_identity,
    update_journal_entry, update_note, update_user_variation_comment,
};
pub use self::export::{
    ActivityLogExportRow, AnalysisJobExportRow, AnalysisRunExportRow, BookmarkExportRow,
    ChesslabJsonExport, DEFAULT_MAX_JSON_IMPORT_BYTES, EngineEvalExportRow, GameExportRow,
    GameTagExportRow, IdentityExportRow, ImportBatchExportRow, JSON_EXPORT_FORMAT_NAME,
    JSON_EXPORT_SCHEMA_VERSION, JournalEntryExportRow, JsonExportOptions, MotifExportRow,
    MoveAnalysisExportRow, MoveExportRow, NoteExportRow, PuzzleAttemptExportRow, PuzzleExportRow,
    RepertoireExportRow, RepertoireMoveExportRow, ScreenshotSessionExportRow, SettingExportRow,
    UserVariationExportRow, export_collection_pgn, export_database_json,
    export_database_json_string, parse_database_json, parse_database_json_with_limit,
};
pub use self::identity_sync::{
    IdentityRematchSummary, LEGACY_CANCELLED_ERROR_MSG, backfill_missing_opening_names,
    create_missing_puzzles_from_stored_analysis, rematch_all_games_and_sync_puzzles,
    requeue_cancelled_failed_jobs, resolve_user_color, startup_backfill_identities_and_puzzles,
};
pub use self::query::{
    DEFAULT_PAGE_SIZE, GameFilter, GameListItem, GamePage, GameQuery, GameSortColumn,
    MAX_PAGE_SIZE, SortDirection, escape_like_literal, query_games,
};
