// SPDX-License-Identifier: GPL-3.0-or-later

pub mod analysis;
pub mod backup;
pub mod chess;
pub mod classify;
pub mod commands;
pub mod db;
pub mod engine;
pub mod error;
pub mod explain;
pub mod library;
pub mod logging;
pub mod motifs;
pub mod patterns;
pub mod pgn;
pub mod phase;
pub mod platform;
pub mod puzzles;
pub mod repertoire;
pub mod stats;
pub mod tablebase;
pub mod vision;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::{Emitter, Manager};

pub const APP_IDENTIFIER: &str = "app.chesslab.desktop";
pub const SINGLE_INSTANCE_EVENT: &str = "app://single-instance";

fn engine_binary_name() -> &'static str {
    if cfg!(windows) {
        "stockfish-windows-x86-64-universal.exe"
    } else {
        "stockfish-linux-x86-64-universal"
    }
}

fn resolve_resource_path(resource_dir: Option<&Path>, relative: &str) -> Option<PathBuf> {
    if let Some(dir) = resource_dir {
        let candidate = dir.join(relative);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    let dev_candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join(relative);
    if dev_candidate.exists() {
        Some(dev_candidate)
    } else {
        None
    }
}

fn initialize_app_state(resource_dir: Option<&Path>) -> commands::AppState {
    let engine_rel = format!("engine/{}", engine_binary_name());
    let engine_binary_path = resolve_resource_path(resource_dir, &engine_rel);
    let opening_book = resolve_resource_path(resource_dir, "openings")
        .and_then(|dir| chess::OpeningBook::from_dir(&dir).ok())
        .map(Arc::new);
    let ocr_traineddata_path = resolve_resource_path(resource_dir, "ocr/eng.traineddata");

    match platform::data_dir(None) {
        Ok(dir) => {
            let logs = platform::logs_dir(&dir);
            let (logger, logging_error) =
                match logging::AppLogger::new(logging::LoggerConfig::with_defaults(logs)) {
                    Ok(logger) => {
                        let logger = Arc::new(logger);
                        let start_err = logger
                            .log_event(logging::LogLevel::Info, "app", "app_started", None, None)
                            .err()
                            .map(|err| err.message);
                        (Some(logger), start_err)
                    }
                    Err(err) => (None, Some(err.message)),
                };

            let db_state = match db::Database::open(&dir) {
                Ok(database) => {
                    // Safe, idempotent startup repairs:
                    // 1. Requeue jobs left failed solely by the legacy cancellation error string.
                    // 2. Backfill missing opening names from the bundled CC0 opening book.
                    // 3. Fill NULL user_color where identities already match & create missing puzzles.
                    let book_for_backfill = opening_book.clone();
                    let _ = database.write(move |conn| {
                        let requeued = library::requeue_cancelled_failed_jobs(conn)?;
                        let openings = if let Some(ref b) = book_for_backfill {
                            library::backfill_missing_opening_names(conn, b)?
                        } else {
                            0
                        };
                        let sync = library::startup_backfill_identities_and_puzzles(conn)?;
                        Ok((requeued, openings, sync))
                    });
                    if let Some(log) = &logger {
                        let recovery = database.startup_recovery();
                        if recovery.jobs_requeued > 0
                            || recovery.runs_marked_partial > 0
                            || recovery.games_status_synced > 0
                        {
                            let _ = log.log_event(
                                logging::LogLevel::Info,
                                "db",
                                "startup_recovery_completed",
                                None,
                                Some(&format!(
                                    "jobs={} runs={} games={}",
                                    recovery.jobs_requeued,
                                    recovery.runs_marked_partial,
                                    recovery.games_status_synced
                                )),
                            );
                        } else {
                            let _ = log.log_event(
                                logging::LogLevel::Info,
                                "db",
                                "db_opened",
                                None,
                                None,
                            );
                        }
                    }
                    commands::DbHandleState::Ready(Arc::new(database))
                }
                Err(err) => {
                    if let Some(log) = &logger {
                        let _ = log.log_app_error("db", &err);
                    }
                    commands::DbHandleState::Unavailable(err)
                }
            };

            commands::AppState::new(
                Some(dir),
                logger,
                logging_error,
                db_state,
                engine_binary_path,
                opening_book,
                ocr_traineddata_path,
            )
        }
        Err(err) => {
            let msg = err.message.clone();
            commands::AppState::new(
                None,
                None,
                Some(msg),
                commands::DbHandleState::Unavailable(err),
                engine_binary_path,
                opening_book,
                ocr_traineddata_path,
            )
        }
    }
}

pub fn run() {
    tauri::Builder::default()
        // Per tauri-plugin-single-instance contract, register this plugin FIRST.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let logger = app
                .try_state::<commands::AppState>()
                .and_then(|state| state.logger.clone());

            if let Some(window) = app.get_webview_window("main") {
                if let Err(err) = window.unminimize()
                    && let Some(log) = &logger
                {
                    let _ = log.log_event(
                        logging::LogLevel::Warn,
                        "app",
                        "window_unminimize_failed",
                        None,
                        Some(&err.to_string()),
                    );
                }
                if let Err(err) = window.show()
                    && let Some(log) = &logger
                {
                    let _ = log.log_event(
                        logging::LogLevel::Warn,
                        "app",
                        "window_show_failed",
                        None,
                        Some(&err.to_string()),
                    );
                }
                if let Err(err) = window.set_focus()
                    && let Some(log) = &logger
                {
                    let _ = log.log_event(
                        logging::LogLevel::Warn,
                        "app",
                        "window_focus_failed",
                        None,
                        Some(&err.to_string()),
                    );
                }
            }

            let payload = commands::SingleInstanceEvent {
                focus_requested: true,
                arg_count: argv.len(),
            };
            if let Err(err) = app.emit(SINGLE_INSTANCE_EVENT, payload)
                && let Some(log) = &logger
            {
                let _ = log.log_event(
                    logging::LogLevel::Warn,
                    "app",
                    "single_instance_emit_failed",
                    None,
                    Some(&err.to_string()),
                );
            }

            if let Some(log) = &logger {
                let _ = log.log_event(
                    logging::LogLevel::Info,
                    "app",
                    "second_instance_focused",
                    None,
                    None,
                );
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let resource_dir = app.path().resource_dir().ok();
            app.manage(initialize_app_state(resource_dir.as_deref()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Shell, DB, settings, backups (11)
            commands::app_info,
            commands::app_health,
            commands::app_platform_info,
            commands::app_get_licences,
            commands::db_status,
            commands::db_integrity_check,
            commands::settings_get,
            commands::settings_set,
            commands::settings_get_all,
            commands::backup_create,
            commands::backup_list,
            // Chess explorer, identities, PGN/manual imports, PGN export (13)
            commands::chess_pgn::explorer_validate_fen,
            commands::chess_pgn::explorer_legal_moves,
            commands::chess_pgn::explorer_apply_move,
            commands::chess_pgn::explorer_opening_lookup,
            commands::chess_pgn::explorer_material_phase,
            commands::chess_pgn::identities_list,
            commands::chess_pgn::identities_add,
            commands::chess_pgn::identities_update,
            commands::chess_pgn::identities_delete,
            commands::chess_pgn::identities_rematch,
            commands::chess_pgn::import_pgn_text,
            commands::chess_pgn::import_pgn_file,
            commands::chess_pgn::import_manual_moves,
            commands::chess_pgn::import_batches_list,
            commands::chess_pgn::pgn_export_collection,
            // Engine & analysis pipeline/queue/cache/reclassify (18)
            commands::engine_analysis::engine_start,
            commands::engine_analysis::engine_stop,
            commands::engine_analysis::engine_status,
            commands::engine_analysis::engine_analyze_position,
            commands::engine_analysis::engine_cancel,
            commands::engine_analysis::engine_reconfigure,
            commands::engine_analysis::analysis_enqueue,
            commands::engine_analysis::analysis_enqueue_batch,
            commands::engine_analysis::analysis_queue_list,
            commands::engine_analysis::analysis_queue_summary,
            commands::engine_analysis::analysis_pause,
            commands::engine_analysis::analysis_resume,
            commands::engine_analysis::analysis_cancel,
            commands::engine_analysis::analysis_retry_job,
            commands::engine_analysis::analysis_update_priority,
            commands::engine_analysis::analysis_run_next,
            commands::engine_analysis::analysis_reclassify_run,
            commands::engine_analysis::analysis_cache_stats,
            commands::engine_analysis::analysis_cache_clear,
            // Library, recycle bin, JSON export, annotations, tags, .clbackup (25)
            commands::library_backup::library_query_games,
            commands::library_backup::library_game_detail,
            commands::library_backup::library_soft_delete,
            commands::library_backup::library_restore,
            commands::library_backup::library_permanent_delete,
            commands::library_backup::library_purge_expired,
            commands::library_backup::library_export_json,
            commands::library_backup::notes_list,
            commands::library_backup::notes_save,
            commands::library_backup::notes_delete,
            commands::library_backup::bookmarks_list,
            commands::library_backup::bookmarks_save,
            commands::library_backup::bookmarks_delete,
            commands::library_backup::variations_list,
            commands::library_backup::variations_save,
            commands::library_backup::variations_delete,
            commands::library_backup::journal_list,
            commands::library_backup::journal_save,
            commands::library_backup::journal_delete,
            commands::library_backup::tags_list,
            commands::library_backup::tags_set,
            commands::library_backup::tags_delete,
            commands::library_backup::clbackup_create,
            commands::library_backup::clbackup_verify,
            commands::library_backup::clbackup_restore,
            // Stats, patterns, repertoire, puzzles (27)
            commands::analytics_training::stats_dashboard,
            commands::analytics_training::stats_progress,
            commands::analytics_training::stats_swing_graph,
            commands::analytics_training::stats_material_chart,
            commands::analytics_training::stats_time_trouble,
            commands::analytics_training::stats_openings,
            commands::analytics_training::stats_opponent,
            commands::analytics_training::stats_compare_games,
            commands::analytics_training::stats_training_calendar,
            commands::analytics_training::patterns_report,
            commands::analytics_training::repertoire_list,
            commands::analytics_training::repertoire_create,
            commands::analytics_training::repertoire_rename,
            commands::analytics_training::repertoire_delete,
            commands::analytics_training::repertoire_import_pgn,
            commands::analytics_training::repertoire_tree,
            commands::analytics_training::repertoire_play_move,
            commands::analytics_training::repertoire_set_preferred,
            commands::analytics_training::repertoire_set_note,
            commands::analytics_training::repertoire_delete_move,
            commands::analytics_training::repertoire_compare_game,
            commands::analytics_training::repertoire_stats,
            commands::analytics_training::puzzles_list,
            commands::analytics_training::puzzles_daily_queue,
            commands::analytics_training::puzzles_record_attempt,
            commands::analytics_training::puzzles_stats,
            commands::analytics_training::puzzles_get,
            // Tablebase & vision/OCR (11)
            commands::tablebase_vision::tablebase_scan,
            commands::tablebase_vision::tablebase_probe,
            commands::tablebase_vision::tablebase_best_moves,
            commands::tablebase_vision::tablebase_guidance,
            commands::tablebase_vision::vision_load_traineddata,
            commands::tablebase_vision::vision_detect_and_recognize,
            commands::tablebase_vision::vision_calibrate_startpos,
            commands::tablebase_vision::vision_manual_warp_recognize,
            commands::tablebase_vision::vision_reconstruct_moves,
            commands::tablebase_vision::vision_merge_fragments,
            commands::tablebase_vision::vision_confirm_and_save,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CHESSLAB");
}

#[cfg(test)]
mod tests {
    use super::APP_IDENTIFIER;

    #[test]
    fn bundle_identifier_is_fixed() {
        assert_eq!(APP_IDENTIFIER, "app.chesslab.desktop");
    }
}
