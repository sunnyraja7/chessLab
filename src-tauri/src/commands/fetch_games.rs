// SPDX-License-Identifier: GPL-3.0-or-later

//! User-initiated online game fetch commands (Chess.com PubAPI & Lichess API).

use std::sync::atomic::Ordering;

use tauri::{AppHandle, Emitter, State};

use crate::commands::{AppState, require_db};
use crate::error::AppResult;
use crate::fetch::{
    FetchGamesRequest, FetchGamesResult, FetchProgress, build_http_client, check_already_imported,
    fetch_games as run_fetch_games,
};

pub const FETCH_PROGRESS_EVENT: &str = "chesslab://fetch-progress";

/// Fetch games from Chess.com or Lichess strictly on user action and mark duplicates.
#[tauri::command]
pub async fn fetch_games(
    app: AppHandle,
    state: State<'_, AppState>,
    request: FetchGamesRequest,
) -> AppResult<FetchGamesResult> {
    let client = build_http_client()?;
    state.fetch_cancel.store(false, Ordering::SeqCst);

    let mut cache = state.fetch_etag_cache.lock().await;
    let mut result = run_fetch_games(
        &client,
        &request,
        &mut cache,
        &state.fetch_cancel,
        |progress: FetchProgress| {
            let _ = app.emit(FETCH_PROGRESS_EVENT, progress);
        },
    )
    .await?;
    drop(cache);

    if let Ok(db) = require_db(&state) {
        let mut games = result.games;
        let _ = db
            .read(move |conn| {
                let _ = check_already_imported(conn, &mut games)?;
                Ok(games)
            })
            .map(|updated| {
                result.games = updated;
            });
    }

    Ok(result)
}

/// Cancel an active Chess.com or Lichess game fetch cleanly.
#[tauri::command]
pub fn fetch_cancel(state: State<'_, AppState>) -> AppResult<()> {
    state.fetch_cancel.store(true, Ordering::SeqCst);
    Ok(())
}
