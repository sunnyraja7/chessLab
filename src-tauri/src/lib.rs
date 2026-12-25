// SPDX-License-Identifier: GPL-3.0-or-later

pub mod commands;
pub mod error;
pub mod logging;
pub mod platform;

use std::sync::Arc;

use tauri::{Emitter, Manager};

pub const APP_IDENTIFIER: &str = "app.chesslab.desktop";
pub const SINGLE_INSTANCE_EVENT: &str = "app://single-instance";

fn initialize_app_state() -> commands::AppState {
    match platform::data_dir(None) {
        Ok(dir) => {
            let logs = platform::logs_dir(&dir);
            match logging::AppLogger::new(logging::LoggerConfig::with_defaults(logs)) {
                Ok(logger) => {
                    let logger = Arc::new(logger);
                    let logging_error = logger
                        .log_event(logging::LogLevel::Info, "app", "app_started", None, None)
                        .err()
                        .map(|err| err.message);
                    commands::AppState {
                        data_dir: Some(dir),
                        logger: Some(logger),
                        logging_error,
                    }
                }
                Err(err) => commands::AppState::degraded(Some(dir), err.message),
            }
        }
        Err(err) => commands::AppState::degraded(None, err.message),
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
        .setup(|app| {
            app.manage(initialize_app_state());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::app_health,
            commands::app_platform_info,
            commands::app_get_licences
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
