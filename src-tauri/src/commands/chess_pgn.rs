// SPDX-License-Identifier: GPL-3.0-or-later

//! Chess rules explorer, player identity management, PGN/manual imports, and PGN export IPC commands.

use std::path::Path;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::chess::{
    OpeningMatch, PositionStatus, STARTING_FEN, apply_san, apply_uci, board_material_points,
    board_phase_points, legal_moves_san, legal_moves_uci, parse_fen_strict, position_status,
};
use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::library::{
    Identity, IdentityRematchSummary, create_identity, delete_identity, list_identities,
    rematch_all_games_and_sync_puzzles, update_identity,
};
use crate::pgn::{
    ExportMode, ImportBatchReport, ImportOptions, ManualMovesResult,
    import_pgn_bytes_into_db_with_book, import_pgn_file_into_db_with_book, parse_san_move_list,
    parse_uci_move_list,
};

use super::{AppState, require_db, validate_existing_file_path};

/// Result of validating a FEN string via `explorer_validate_fen`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FenValidationDto {
    pub valid: bool,
    pub status: Option<PositionStatus>,
    pub error: Option<String>,
}

/// Legal moves list in both UCI and SAN notations for a position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct LegalMovesDto {
    pub fen: String,
    pub uci: Vec<String>,
    pub san: Vec<String>,
}

/// Result of applying a legal UCI or SAN move to a FEN position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ApplyMoveResultDto {
    pub uci: String,
    pub san: String,
    pub status: PositionStatus,
}

/// Distinct material balance (P=1,N=3,B=3,R=5,Q=9) and game-phase points (0..=24).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MaterialPhaseDto {
    pub material_white: u32,
    pub material_black: u32,
    pub material_balance_white: i32,
    pub phase_points: u8,
    pub max_phase_points: u8,
    pub opening_match: Option<OpeningMatch>,
}

/// Persisted import batch history row from `import_batches`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ImportBatchDto {
    pub id: i64,
    pub source: String,
    pub file_name: Option<String>,
    pub created_at: String,
    pub found: Option<i64>,
    pub imported: Option<i64>,
    pub duplicates: Option<i64>,
    pub possible_variants: i64,
    pub unsupported_variants: i64,
    pub failed: Option<i64>,
    pub errors_json: Option<String>,
}

/// Input options for importing manual SAN or UCI move lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ImportManualMovesRequest {
    pub start_fen: Option<String>,
    pub moves_text: String,
    /// `"san"` (default) or `"uci"`.
    pub notation: String,
    pub white: Option<String>,
    pub black: Option<String>,
    pub result: Option<String>,
    pub played_date: Option<String>,
    pub fallback_user_color: Option<String>,
}

/// Output of `import_manual_moves`, containing both validation and DB import summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ImportManualMovesResultDto {
    pub parsed: ManualMovesResult,
    pub import_report: ImportBatchReport,
}

/// Output of `pgn_export_collection`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ExportPgnResultDto {
    pub pgn: String,
    pub game_count: usize,
    pub written_path: Option<String>,
}

fn map_chess_err(err: impl std::fmt::Display, code: ErrorCode) -> AppError {
    AppError::with_default_recovery(code, err.to_string(), None::<String>)
}

pub fn build_explorer_validate_fen(fen: &str) -> FenValidationDto {
    match parse_fen_strict(fen) {
        Ok(pos) => FenValidationDto {
            valid: true,
            status: Some(position_status(&pos, 0)),
            error: None,
        },
        Err(err) => FenValidationDto {
            valid: false,
            status: None,
            error: Some(err.to_string()),
        },
    }
}

pub fn build_explorer_legal_moves(fen: &str) -> AppResult<LegalMovesDto> {
    let pos = parse_fen_strict(fen).map_err(|err| map_chess_err(err, ErrorCode::InvalidFen))?;
    Ok(LegalMovesDto {
        fen: fen.trim().to_string(),
        uci: legal_moves_uci(&pos),
        san: legal_moves_san(&pos),
    })
}

pub fn build_explorer_apply_move(fen: &str, mv_str: &str) -> AppResult<ApplyMoveResultDto> {
    let pos = parse_fen_strict(fen).map_err(|err| map_chess_err(err, ErrorCode::InvalidFen))?;
    let trimmed = mv_str.trim();
    if trimmed.is_empty() {
        return Err(AppError::with_default_recovery(
            ErrorCode::PgnIllegalMove,
            "Move notation cannot be empty.",
            None::<String>,
        ));
    }

    let (next_pos, uci, san) = match apply_uci(&pos, trimmed) {
        Ok((next, mv)) => {
            let san_str = crate::chess::format_san(&pos, mv)
                .map_err(|err| map_chess_err(err, ErrorCode::PgnIllegalMove))?;
            (next, crate::chess::format_uci(mv), san_str)
        }
        Err(_) => {
            let (next, mv) = apply_san(&pos, trimmed)
                .map_err(|err| map_chess_err(err, ErrorCode::PgnIllegalMove))?;
            let uci_str = crate::chess::format_uci(mv);
            let san_str = crate::chess::format_san(&pos, mv)
                .map_err(|err| map_chess_err(err, ErrorCode::PgnIllegalMove))?;
            (next, uci_str, san_str)
        }
    };

    Ok(ApplyMoveResultDto {
        uci,
        san,
        status: position_status(&next_pos, 0),
    })
}

pub fn build_explorer_opening_lookup(
    state: &AppState,
    moves_uci: &[String],
    start_fen: Option<&str>,
) -> AppResult<Option<OpeningMatch>> {
    let Some(book) = &state.opening_book else {
        return Ok(None);
    };
    let fen = start_fen.unwrap_or(STARTING_FEN);
    let pos = parse_fen_strict(fen).map_err(|err| map_chess_err(err, ErrorCode::InvalidFen))?;
    if moves_uci.is_empty() {
        let key = crate::chess::position_key(&pos);
        return Ok(book.get(&key).map(|entry| OpeningMatch {
            eco: entry.eco.clone(),
            name: entry.name.clone(),
            ply: entry.ply_count,
            position_key: entry.position_key.clone(),
        }));
    }
    let refs: Vec<&str> = moves_uci.iter().map(String::as_str).collect();
    book.deepest_match_uci(&pos, &refs)
        .map_err(|err| map_chess_err(err, ErrorCode::PgnIllegalMove))
}

pub fn build_explorer_material_phase(state: &AppState, fen: &str) -> AppResult<MaterialPhaseDto> {
    let pos = parse_fen_strict(fen).map_err(|err| map_chess_err(err, ErrorCode::InvalidFen))?;
    let mat_w =
        board_material_points(shakmaty::Position::board(&pos), shakmaty::Color::White).value();
    let mat_b =
        board_material_points(shakmaty::Position::board(&pos), shakmaty::Color::Black).value();
    let phase = board_phase_points(shakmaty::Position::board(&pos)).value();
    let key = crate::chess::position_key(&pos);
    let opening_match = state.opening_book.as_ref().and_then(|book| {
        book.get(&key).map(|entry| OpeningMatch {
            eco: entry.eco.clone(),
            name: entry.name.clone(),
            ply: entry.ply_count,
            position_key: entry.position_key.clone(),
        })
    });

    Ok(MaterialPhaseDto {
        material_white: mat_w,
        material_black: mat_b,
        material_balance_white: i32::try_from(mat_w).unwrap_or(0)
            - i32::try_from(mat_b).unwrap_or(0),
        phase_points: phase,
        max_phase_points: crate::chess::MAX_PHASE_POINTS,
        opening_match,
    })
}

pub fn build_identities_list(state: &AppState) -> AppResult<Vec<Identity>> {
    let db = require_db(state)?;
    db.read(list_identities)
}

pub fn build_identities_add(
    state: &AppState,
    platform: String,
    username: String,
) -> AppResult<Identity> {
    let db = require_db(state)?;
    db.write(move |conn| {
        let identity = create_identity(conn, &platform, &username)?;
        let _ = rematch_all_games_and_sync_puzzles(conn)?;
        Ok(identity)
    })
}

pub fn build_identities_update(
    state: &AppState,
    id: i64,
    platform: String,
    username: String,
) -> AppResult<Identity> {
    let db = require_db(state)?;
    db.write(move |conn| {
        let identity = update_identity(conn, id, &platform, &username)?;
        let _ = rematch_all_games_and_sync_puzzles(conn)?;
        Ok(identity)
    })
}

pub fn build_identities_delete(state: &AppState, id: i64) -> AppResult<()> {
    let db = require_db(state)?;
    db.write(move |conn| {
        delete_identity(conn, id)?;
        let _ = rematch_all_games_and_sync_puzzles(conn)?;
        Ok(())
    })
}

pub fn build_identities_rematch(state: &AppState) -> AppResult<IdentityRematchSummary> {
    let db = require_db(state)?;
    let book = state.opening_book.clone();
    db.write(move |conn| {
        let mut summary = rematch_all_games_and_sync_puzzles(conn)?;
        if let Some(ref b) = book {
            summary.openings_backfilled = crate::library::backfill_missing_opening_names(conn, b)?;
        }
        Ok(summary)
    })
}

pub fn build_import_pgn_text(
    state: &AppState,
    pgn_text: String,
    options: Option<ImportOptions>,
) -> AppResult<ImportBatchReport> {
    let db = require_db(state)?;
    let book = state.opening_book.clone();
    let opts = options.unwrap_or_else(|| ImportOptions {
        source: "paste".to_string(),
        ..ImportOptions::default()
    });
    db.write(move |conn| {
        import_pgn_bytes_into_db_with_book(conn, pgn_text.as_bytes(), &opts, book.as_deref())
    })
}

pub fn build_import_pgn_file(
    state: &AppState,
    file_path: String,
    options: Option<ImportOptions>,
) -> AppResult<ImportBatchReport> {
    let canonical = validate_existing_file_path(&file_path, "PGN file")?;
    let file_name = canonical
        .file_name()
        .and_then(|n| n| n.to_str())
        .map(ToString::to_string);
    let mut opts = options.unwrap_or_default();
    if opts.file_name.is_none() {
        opts.file_name = file_name;
    }
    let db = require_db(state)?;
    let book = state.opening_book.clone();
    db.write(move |conn| {
        import_pgn_file_into_db_with_book(conn, &canonical, &opts, book.as_deref())
    })
}

pub fn build_import_manual_moves(
    state: &AppState,
    req: ImportManualMovesRequest,
) -> AppResult<ImportManualMovesResultDto> {
    let start_fen = req.start_fen.as_deref().unwrap_or(STARTING_FEN).trim();
    let notation = req.notation.trim().to_ascii_lowercase();
    let parsed = match notation.as_str() {
        "uci" => parse_uci_move_list(&req.moves_text, Some(start_fen))?,
        "san" | "" => parse_san_move_list(&req.moves_text, Some(start_fen))?,
        other => {
            return Err(AppError::invalid_input(
                "Notation must be \"san\" or \"uci\".",
                Some(format!("notation={other}")),
            ));
        }
    };

    let mut pgn_buf = String::new();
    let white = req
        .white
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("White");
    let black = req
        .black
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Black");
    let result = req
        .result
        .as_deref()
        .map(str::trim)
        .filter(|s| matches!(*s, "1-0" | "0-1" | "1/2-1/2" | "*"))
        .unwrap_or("*");
    pgn_buf.push_str(&format!(
        "[White \"{}\"]\n",
        crate::pgn::escape_tag_value(white)
    ));
    pgn_buf.push_str(&format!(
        "[Black \"{}\"]\n",
        crate::pgn::escape_tag_value(black)
    ));
    if let Some(date) = req
        .played_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        pgn_buf.push_str(&format!(
            "[Date \"{}\"]\n",
            crate::pgn::escape_tag_value(date)
        ));
    }
    pgn_buf.push_str(&format!("[Result \"{result}\"]\n"));
    if start_fen != STARTING_FEN {
        pgn_buf.push_str("[SetUp \"1\"]\n");
        pgn_buf.push_str(&format!(
            "[FEN \"{}\"]\n",
            crate::pgn::escape_tag_value(start_fen)
        ));
    }
    pgn_buf.push('\n');
    pgn_buf.push_str(&parsed.normalized_pgn);
    if !pgn_buf.trim_end().ends_with(result) {
        pgn_buf.push(' ');
        pgn_buf.push_str(result);
    }
    pgn_buf.push('\n');

    let opts = ImportOptions {
        source: "manual".to_string(),
        fallback_user_color: req.fallback_user_color,
        ..ImportOptions::default()
    };
    let db = require_db(state)?;
    let book = state.opening_book.clone();
    let report = db.write(move |conn| {
        import_pgn_bytes_into_db_with_book(conn, pgn_buf.as_bytes(), &opts, book.as_deref())
    })?;
    Ok(ImportManualMovesResultDto {
        parsed,
        import_report: report,
    })
}

pub fn build_import_batches_list(state: &AppState) -> AppResult<Vec<ImportBatchDto>> {
    let db = require_db(state)?;
    db.read(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT id, source, file_name, created_at, found, imported, duplicates, \
                        possible_variants, unsupported_variants, failed, errors_json \
                 FROM import_batches ORDER BY created_at DESC, id DESC LIMIT 200;",
            )
            .map_err(|err| map_rusqlite_error(err, "list import batches"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ImportBatchDto {
                    id: r.get(0)?,
                    source: r.get(1)?,
                    file_name: r.get(2)?,
                    created_at: r.get(3)?,
                    found: r.get(4)?,
                    imported: r.get(5)?,
                    duplicates: r.get(6)?,
                    possible_variants: r.get(7)?,
                    unsupported_variants: r.get(8)?,
                    failed: r.get(9)?,
                    errors_json: r.get(10)?,
                })
            })
            .map_err(|err| map_rusqlite_error(err, "query import batches"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read import batch row"))?;
        Ok(rows)
    })
}

pub fn build_pgn_export_collection(
    state: &AppState,
    game_ids: Option<Vec<i64>>,
    mode: Option<ExportMode>,
    include_deleted: Option<bool>,
    output_path: Option<String>,
) -> AppResult<ExportPgnResultDto> {
    let db = require_db(state)?;
    let export_mode = mode.unwrap_or(ExportMode::Normalized);
    let inc_deleted = include_deleted.unwrap_or(false);
    let pgn = db.read(|conn| {
        crate::library::export_collection_pgn(conn, game_ids.as_deref(), export_mode, inc_deleted)
    })?;
    let game_count = pgn.matches("[Result \"").count();
    let written_path = if let Some(raw_path) = output_path {
        let dest = super::validate_output_file_path(&raw_path, "PGN export path")?;
        std::fs::write(&dest, pgn.as_bytes()).map_err(AppError::from)?;
        Some(path_to_string(&dest))
    } else {
        None
    };
    Ok(ExportPgnResultDto {
        pgn,
        game_count,
        written_path,
    })
}

fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[tauri::command]
pub fn explorer_validate_fen(fen: String) -> FenValidationDto {
    build_explorer_validate_fen(&fen)
}

#[tauri::command]
pub fn explorer_legal_moves(fen: String) -> AppResult<LegalMovesDto> {
    build_explorer_legal_moves(&fen)
}

#[tauri::command]
pub fn explorer_apply_move(fen: String, move_str: String) -> AppResult<ApplyMoveResultDto> {
    build_explorer_apply_move(&fen, &move_str)
}

#[tauri::command]
pub fn explorer_opening_lookup(
    state: tauri::State<'_, AppState>,
    moves_uci: Vec<String>,
    start_fen: Option<String>,
) -> AppResult<Option<OpeningMatch>> {
    build_explorer_opening_lookup(&state, &moves_uci, start_fen.as_deref())
}

#[tauri::command]
pub fn explorer_material_phase(
    state: tauri::State<'_, AppState>,
    fen: String,
) -> AppResult<MaterialPhaseDto> {
    build_explorer_material_phase(&state, &fen)
}

#[tauri::command]
pub fn identities_list(state: tauri::State<'_, AppState>) -> AppResult<Vec<Identity>> {
    build_identities_list(&state)
}

#[tauri::command]
pub fn identities_add(
    state: tauri::State<'_, AppState>,
    platform: String,
    username: String,
) -> AppResult<Identity> {
    build_identities_add(&state, platform, username)
}

#[tauri::command]
pub fn identities_update(
    state: tauri::State<'_, AppState>,
    id: i64,
    platform: String,
    username: String,
) -> AppResult<Identity> {
    build_identities_update(&state, id, platform, username)
}

#[tauri::command]
pub fn identities_delete(state: tauri::State<'_, AppState>, id: i64) -> AppResult<()> {
    build_identities_delete(&state, id)
}

#[tauri::command]
pub fn identities_rematch(state: tauri::State<'_, AppState>) -> AppResult<IdentityRematchSummary> {
    build_identities_rematch(&state)
}

#[tauri::command]
pub fn import_pgn_text(
    state: tauri::State<'_, AppState>,
    pgn_text: String,
    options: Option<ImportOptions>,
) -> AppResult<ImportBatchReport> {
    build_import_pgn_text(&state, pgn_text, options)
}

#[tauri::command]
pub fn import_pgn_file(
    state: tauri::State<'_, AppState>,
    file_path: String,
    options: Option<ImportOptions>,
) -> AppResult<ImportBatchReport> {
    build_import_pgn_file(&state, file_path, options)
}

#[tauri::command]
pub fn import_manual_moves(
    state: tauri::State<'_, AppState>,
    request: ImportManualMovesRequest,
) -> AppResult<ImportManualMovesResultDto> {
    build_import_manual_moves(&state, request)
}

#[tauri::command]
pub fn import_batches_list(state: tauri::State<'_, AppState>) -> AppResult<Vec<ImportBatchDto>> {
    build_import_batches_list(&state)
}

#[tauri::command]
pub fn pgn_export_collection(
    state: tauri::State<'_, AppState>,
    game_ids: Option<Vec<i64>>,
    mode: Option<ExportMode>,
    include_deleted: Option<bool>,
    output_path: Option<String>,
) -> AppResult<ExportPgnResultDto> {
    build_pgn_export_collection(&state, game_ids, mode, include_deleted, output_path)
}
