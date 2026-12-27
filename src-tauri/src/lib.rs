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

use std::sync::Arc;

use tauri::{Emitter, Manager};

pub const APP_IDENTIFIER: &str = "app.chesslab.desktop";
pub const SINGLE_INSTANCE_EVENT: &str = "app://single-instance";

fn initialize_app_state() -> commands::AppState {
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

            commands::AppState {
                data_dir: Some(dir),
                logger,
                logging_error,
                db: db_state,
            }
        }
        Err(err) => {
            let msg = err.message.clone();
            commands::AppState::degraded(None, msg, err)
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
            app.manage(initialize_app_state());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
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
            commands::backup_list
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
