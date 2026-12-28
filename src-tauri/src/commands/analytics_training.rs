// SPDX-License-Identifier: GPL-3.0-or-later

//! Statistics, F2 blunder patterns, F4/F5/F7 charts, game comparison, training calendar,
//! F1 opening repertoires, and F3 puzzles IPC commands.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{AppError, AppResult};
use crate::patterns::{PatternsConfig, PatternsReport, patterns_report as compute_patterns_report};
use crate::puzzles::{
    AttemptInput, AttemptResult, DEFAULT_DAILY_NEW_LIMIT, IsoDate, PuzzleRecord, PuzzleStats,
    PuzzleStatus, QueuedPuzzle, get_daily_queue, get_puzzle, list_puzzles, puzzle_stats,
    record_attempt, today_utc_date,
};
use crate::repertoire::{
    ColorSide, GameRepertoireComparison, PlayedRepertoireMove, Repertoire, RepertoireImportOptions,
    RepertoireStats, RepertoireTreeNode, STARTPOS_FEN, compare_game_with_repertoire,
    create_repertoire, delete_repertoire, delete_repertoire_move, get_repertoire_tree,
    import_repertoire_pgn, list_repertoires, play_repertoire_move, rename_repertoire,
    repertoire_stats as compute_repertoire_stats, set_move_note, set_move_preferred,
};
use crate::stats::{
    DashboardStats, GameComparison, MaterialChart, OpeningStatsReport, OpponentAnalysis,
    ProgressReport, ProgressWindow, StatsFilter, SwingGraph, TimeTroubleConfig, TimeTroubleReport,
    TimeTroubleScope, TrainingCalendar, compare_two_games, dashboard_stats, material_chart,
    opening_stats, opponent_analysis, progress_report, swing_graph, time_trouble_report,
    training_calendar,
};

use super::{AppState, require_db};

/// Request payload for `stats_time_trouble` (supports either one game or a filtered set).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct TimeTroubleRequest {
    pub game_id: Option<i64>,
    pub filters: Option<StatsFilter>,
    pub config: Option<TimeTroubleConfig>,
}

/// Request payload for `repertoire_import_pgn`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RepertoireImportRequest {
    pub repertoire_id: i64,
    pub pgn_text: String,
    pub game_index: Option<usize>,
    pub owner_name_filter: Option<String>,
    pub mark_mainline_owner_preferred: Option<bool>,
    pub mark_good_nags_preferred: Option<bool>,
}

/// Single per-game error entry inside `RepertoireImportReportDto`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RepertoireImportErrorDto {
    pub game_number: usize,
    pub reason: String,
}

/// Summary returned by `repertoire_import_pgn`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RepertoireImportReportDto {
    pub games_found: usize,
    pub games_imported: usize,
    pub games_skipped: usize,
    pub moves_processed: usize,
    pub errors: Vec<RepertoireImportErrorDto>,
}

/// Request payload for `repertoire_play_move`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PlayRepertoireMoveRequest {
    pub repertoire_id: i64,
    pub fen_before: Option<String>,
    pub move_str: String,
    pub is_preferred: Option<bool>,
    pub note: Option<String>,
}

/// Request payload for `puzzles_record_attempt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RecordPuzzleAttemptRequest {
    pub puzzle_id: i64,
    pub solved: bool,
    pub used_hint: bool,
    pub showed_solution: bool,
    pub duration_ms: Option<i64>,
    /// Optional ISO `YYYY-MM-DD` override for deterministic testing; defaults to UTC today.
    pub today_iso: Option<String>,
}

fn parse_optional_iso_date(raw: Option<&str>) -> AppResult<IsoDate> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(today_utc_date()),
        Some(text) => IsoDate::parse(text).map_err(|_| {
            AppError::invalid_input(
                "Date must use YYYY-MM-DD format.",
                Some(format!("date={text}")),
            )
        }),
    }
}

#[tauri::command]
pub fn stats_dashboard(
    state: tauri::State<'_, AppState>,
    filters: Option<StatsFilter>,
) -> AppResult<DashboardStats> {
    let db = require_db(&state)?;
    let f = filters.unwrap_or_default();
    db.read(|conn| dashboard_stats(conn, &f))
}

#[tauri::command]
pub fn stats_progress(
    state: tauri::State<'_, AppState>,
    window: Option<ProgressWindow>,
    filters: Option<StatsFilter>,
) -> AppResult<ProgressReport> {
    let db = require_db(&state)?;
    let w = window.unwrap_or(ProgressWindow::LastGames(20));
    let f = filters.unwrap_or_default();
    db.read(|conn| progress_report(conn, w, &f))
}

#[tauri::command]
pub fn stats_swing_graph(
    state: tauri::State<'_, AppState>,
    game_id: i64,
    run_id: Option<i64>,
) -> AppResult<SwingGraph> {
    let db = require_db(&state)?;
    db.read(|conn| swing_graph(conn, game_id, run_id))
}

#[tauri::command]
pub fn stats_material_chart(
    state: tauri::State<'_, AppState>,
    game_id: i64,
) -> AppResult<MaterialChart> {
    let db = require_db(&state)?;
    db.read(|conn| material_chart(conn, game_id))
}

#[tauri::command]
pub fn stats_time_trouble(
    state: tauri::State<'_, AppState>,
    request: Option<TimeTroubleRequest>,
) -> AppResult<TimeTroubleReport> {
    let db = require_db(&state)?;
    let req = request.unwrap_or_default();
    let scope = match req.game_id {
        Some(gid) => TimeTroubleScope::Game(gid),
        None => TimeTroubleScope::Filtered(req.filters.unwrap_or_default()),
    };
    let cfg = req.config.unwrap_or_default();
    db.read(|conn| time_trouble_report(conn, &scope, &cfg))
}

#[tauri::command]
pub fn stats_openings(
    state: tauri::State<'_, AppState>,
    filters: Option<StatsFilter>,
) -> AppResult<OpeningStatsReport> {
    let db = require_db(&state)?;
    let f = filters.unwrap_or_default();
    db.read(|conn| opening_stats(conn, &f))
}

#[tauri::command]
pub fn stats_opponent(
    state: tauri::State<'_, AppState>,
    opponent_name: String,
) -> AppResult<OpponentAnalysis> {
    let db = require_db(&state)?;
    db.read(|conn| opponent_analysis(conn, &opponent_name))
}

#[tauri::command]
pub fn stats_compare_games(
    state: tauri::State<'_, AppState>,
    game_a_id: i64,
    game_b_id: i64,
) -> AppResult<GameComparison> {
    let db = require_db(&state)?;
    db.read(|conn| compare_two_games(conn, game_a_id, game_b_id))
}

#[tauri::command]
pub fn stats_training_calendar(
    state: tauri::State<'_, AppState>,
    from_date: String,
    to_date: String,
) -> AppResult<TrainingCalendar> {
    let db = require_db(&state)?;
    db.read(|conn| training_calendar(conn, &from_date, &to_date))
}

#[tauri::command]
pub fn patterns_report(
    state: tauri::State<'_, AppState>,
    filters: Option<StatsFilter>,
    config: Option<PatternsConfig>,
) -> AppResult<PatternsReport> {
    let db = require_db(&state)?;
    let f = filters.unwrap_or_default();
    let cfg = config.unwrap_or_default();
    db.read(|conn| compute_patterns_report(conn, &f, &cfg))
}

#[tauri::command]
pub fn repertoire_list(
    state: tauri::State<'_, AppState>,
    color: Option<ColorSide>,
) -> AppResult<Vec<Repertoire>> {
    let db = require_db(&state)?;
    db.read(|conn| list_repertoires(conn, color))
}

#[tauri::command]
pub fn repertoire_create(
    state: tauri::State<'_, AppState>,
    name: String,
    color: ColorSide,
) -> AppResult<Repertoire> {
    let db = require_db(&state)?;
    db.write(move |conn| create_repertoire(conn, &name, color))
}

#[tauri::command]
pub fn repertoire_rename(
    state: tauri::State<'_, AppState>,
    repertoire_id: i64,
    new_name: String,
) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| rename_repertoire(conn, repertoire_id, &new_name))
}

#[tauri::command]
pub fn repertoire_delete(state: tauri::State<'_, AppState>, repertoire_id: i64) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| delete_repertoire(conn, repertoire_id))
}

#[tauri::command]
pub fn repertoire_import_pgn(
    state: tauri::State<'_, AppState>,
    request: RepertoireImportRequest,
) -> AppResult<RepertoireImportReportDto> {
    let db = require_db(&state)?;
    let opts = RepertoireImportOptions {
        game_index: request.game_index,
        owner_name_filter: request.owner_name_filter,
        mark_mainline_owner_preferred: request.mark_mainline_owner_preferred.unwrap_or(true),
        mark_good_nags_preferred: request.mark_good_nags_preferred.unwrap_or(true),
        ..RepertoireImportOptions::default()
    };
    let report = db.write(move |conn| {
        import_repertoire_pgn(conn, request.repertoire_id, &request.pgn_text, &opts)
    })?;
    Ok(RepertoireImportReportDto {
        games_found: report.games_found,
        games_imported: report.games_imported,
        games_skipped: report.games_skipped,
        moves_processed: report.moves_processed,
        errors: report
            .errors
            .into_iter()
            .map(|e| RepertoireImportErrorDto {
                game_number: e.game_number,
                reason: e.reason,
            })
            .collect(),
    })
}

#[tauri::command]
pub fn repertoire_tree(
    state: tauri::State<'_, AppState>,
    repertoire_id: i64,
    root_fen: Option<String>,
    max_depth: Option<usize>,
) -> AppResult<RepertoireTreeNode> {
    let db = require_db(&state)?;
    let root = root_fen.unwrap_or_else(|| STARTPOS_FEN.to_string());
    let depth = max_depth.unwrap_or(16).min(64);
    db.read(|conn| get_repertoire_tree(conn, repertoire_id, &root, depth))
}

#[tauri::command]
pub fn repertoire_play_move(
    state: tauri::State<'_, AppState>,
    request: PlayRepertoireMoveRequest,
) -> AppResult<PlayedRepertoireMove> {
    let db = require_db(&state)?;
    let fen = request
        .fen_before
        .unwrap_or_else(|| STARTPOS_FEN.to_string());
    let preferred = request.is_preferred.unwrap_or(false);
    db.write(move |conn| {
        play_repertoire_move(
            conn,
            request.repertoire_id,
            &fen,
            &request.move_str,
            preferred,
            request.note.as_deref(),
        )
    })
}

#[tauri::command]
pub fn repertoire_set_preferred(
    state: tauri::State<'_, AppState>,
    move_id: i64,
    is_preferred: bool,
) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| set_move_preferred(conn, move_id, is_preferred))
}

#[tauri::command]
pub fn repertoire_set_note(
    state: tauri::State<'_, AppState>,
    move_id: i64,
    note: Option<String>,
) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| set_move_note(conn, move_id, note.as_deref()))
}

#[tauri::command]
pub fn repertoire_delete_move(state: tauri::State<'_, AppState>, move_id: i64) -> AppResult<()> {
    let db = require_db(&state)?;
    db.write(move |conn| delete_repertoire_move(conn, move_id))
}

#[tauri::command]
pub fn repertoire_compare_game(
    state: tauri::State<'_, AppState>,
    game_id: i64,
    repertoire_id: i64,
) -> AppResult<GameRepertoireComparison> {
    let db = require_db(&state)?;
    db.read(|conn| compare_game_with_repertoire(conn, game_id, repertoire_id))
}

#[tauri::command]
pub fn repertoire_stats(
    state: tauri::State<'_, AppState>,
    repertoire_id: i64,
) -> AppResult<RepertoireStats> {
    let db = require_db(&state)?;
    db.read(|conn| compute_repertoire_stats(conn, repertoire_id))
}

#[tauri::command]
pub fn puzzles_list(
    state: tauri::State<'_, AppState>,
    status: Option<PuzzleStatus>,
) -> AppResult<Vec<PuzzleRecord>> {
    let db = require_db(&state)?;
    db.read(|conn| list_puzzles(conn, status))
}

#[tauri::command]
pub fn puzzles_daily_queue(
    state: tauri::State<'_, AppState>,
    today_iso: Option<String>,
    new_limit: Option<usize>,
) -> AppResult<Vec<QueuedPuzzle>> {
    let today = parse_optional_iso_date(today_iso.as_deref())?;
    let limit = new_limit.unwrap_or(DEFAULT_DAILY_NEW_LIMIT);
    let db = require_db(&state)?;
    db.read(|conn| get_daily_queue(conn, today, limit))
}

#[tauri::command]
pub fn puzzles_record_attempt(
    state: tauri::State<'_, AppState>,
    request: RecordPuzzleAttemptRequest,
) -> AppResult<AttemptResult> {
    let today = parse_optional_iso_date(request.today_iso.as_deref())?;
    let db = require_db(&state)?;
    db.write(move |conn| {
        record_attempt(
            conn,
            AttemptInput {
                puzzle_id: request.puzzle_id,
                solved: request.solved,
                used_hint: request.used_hint,
                showed_solution: request.showed_solution,
                duration_ms: request.duration_ms,
            },
            today,
            None,
        )
    })
}

#[tauri::command]
pub fn puzzles_stats(state: tauri::State<'_, AppState>) -> AppResult<PuzzleStats> {
    let db = require_db(&state)?;
    db.read(puzzle_stats)
}

#[tauri::command]
pub fn puzzles_get(state: tauri::State<'_, AppState>, puzzle_id: i64) -> AppResult<PuzzleRecord> {
    let db = require_db(&state)?;
    db.read(|conn| get_puzzle(conn, puzzle_id))
}
