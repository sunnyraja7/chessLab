// SPDX-License-Identifier: GPL-3.0-or-later

//! Local Syzygy tablebase scanning/probing and offline screenshot vision/OCR IPC commands.
//!
//! `vision_confirm_and_save` strictly enforces explicit user confirmation, orientation confirmation,
//! low-confidence square resolution, and `shakmaty` legality — screenshots are NEVER auto-saved.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::chess::{STARTING_FEN, parse_fen_strict};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::pgn::{ImportBatchReport, ImportOptions, import_pgn_bytes_into_db, parse_san_move_list};
use crate::tablebase::{
    AUTO_DOWNLOAD_ENABLED, SYZYGY_GUIDANCE_SUMMARY, SYZYGY_MANUAL_DOWNLOAD_NOTE,
    SYZYGY_SIZE_GUIDANCE, TablebaseBestMovesOutcome, TablebaseProbeOutcome, TablebaseStatus,
    load_tablebase_from_dir, probe_best_moves, probe_position, scan_tablebase_dir,
};
use crate::vision::{
    BeamSearchConfig, BoardDetection, BoardQuad, BoardRecognition, ConfirmedImport,
    DEFAULT_CONFIDENCE_THRESHOLD, MergedMoveList, MoveFragment, OcrPlyCandidates, QualityStatus,
    ReconstructionResult, TemplateBank, TemplateSource, UserConfirmation, VerificationPayload,
    build_verification_payload, decode_image_file, detect_board, manual_board_detection,
    merge_move_fragments, reconstruct_moves, validate_confirmation, warp_board,
};

use super::{AppState, require_db, validate_existing_dir_path, validate_existing_file_path};

/// Single disk-size guidance entry exposed to Settings UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TablebaseSizeGuidanceDto {
    pub piece_range: String,
    pub approximate_size: String,
    pub practical_for_home: bool,
    pub note: String,
}

/// Complete Syzygy disk-size and manual-only policy guidance payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TablebaseGuidanceDto {
    pub auto_download_enabled: bool,
    pub manual_download_note: String,
    pub summary: String,
    pub entries: Vec<TablebaseSizeGuidanceDto>,
}

/// Base64-encoded uncompressed `eng.traineddata` payload loaded strictly from local disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TrainedDataDto {
    pub file_name: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub data_base64: String,
}

/// Result of calibrating the theme `TemplateBank` from a starting-position screenshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct CalibrationResultDto {
    pub template_source: TemplateSource,
    pub board_detection: BoardDetection,
    pub recognition: BoardRecognition,
}

/// Request payload for `vision_reconstruct_moves`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReconstructMovesRequest {
    pub plies: Vec<OcrPlyCandidates>,
    pub expected_board_key_or_placement: Option<String>,
    pub config: Option<BeamSearchConfig>,
}

/// Explicit confirmation request for `vision_confirm_and_save`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct VisionConfirmSaveRequest {
    pub payload: VerificationPayload,
    pub confirmation: UserConfirmation,
    pub white: Option<String>,
    pub black: Option<String>,
    pub result: Option<String>,
    pub played_date: Option<String>,
    pub fallback_user_color: Option<String>,
}

/// Outcome of `vision_confirm_and_save` after passing every legality & confirmation gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct VisionSaveResultDto {
    pub confirmed: ConfirmedImport,
    pub import_report: ImportBatchReport,
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 {
            u32::from(chunk[1])
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            u32::from(chunk[2])
        } else {
            0
        };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn map_vision_err(err: crate::vision::VisionError) -> AppError {
    AppError::with_default_recovery(ErrorCode::ImageUnreadable, err.to_string(), None::<String>)
}

#[tauri::command]
pub fn tablebase_scan(
    state: tauri::State<'_, AppState>,
    dir_path: String,
) -> AppResult<TablebaseStatus> {
    let canonical = validate_existing_dir_path(&dir_path, "Syzygy tablebase directory")?;
    let status = scan_tablebase_dir(&canonical)?;
    let mut guard = state
        .tablebase
        .lock()
        .map_err(|_| AppError::internal("Tablebase lock poisoned.", None::<String>))?;
    if status.enabled {
        let (loaded_status, tb) = load_tablebase_from_dir(&canonical)?;
        *guard = Some((loaded_status.clone(), tb));
        Ok(loaded_status)
    } else {
        *guard = None;
        Ok(status)
    }
}

#[tauri::command]
pub fn tablebase_probe(
    state: tauri::State<'_, AppState>,
    fen: String,
) -> AppResult<TablebaseProbeOutcome> {
    let pos = parse_fen_strict(&fen).map_err(|err| {
        AppError::with_default_recovery(ErrorCode::InvalidFen, err.to_string(), None::<String>)
    })?;
    let guard = state
        .tablebase
        .lock()
        .map_err(|_| AppError::internal("Tablebase lock poisoned.", None::<String>))?;
    let Some((_status, tb)) = guard.as_ref() else {
        return Err(AppError::with_default_recovery(
            ErrorCode::TablebaseInvalid,
            "No Syzygy tablebase folder is currently loaded.",
            None::<String>,
        ));
    };
    Ok(probe_position(tb, &pos))
}

#[tauri::command]
pub fn tablebase_best_moves(
    state: tauri::State<'_, AppState>,
    fen: String,
) -> AppResult<TablebaseBestMovesOutcome> {
    let pos = parse_fen_strict(&fen).map_err(|err| {
        AppError::with_default_recovery(ErrorCode::InvalidFen, err.to_string(), None::<String>)
    })?;
    let guard = state
        .tablebase
        .lock()
        .map_err(|_| AppError::internal("Tablebase lock poisoned.", None::<String>))?;
    let Some((_status, tb)) = guard.as_ref() else {
        return Err(AppError::with_default_recovery(
            ErrorCode::TablebaseInvalid,
            "No Syzygy tablebase folder is currently loaded.",
            None::<String>,
        ));
    };
    Ok(probe_best_moves(tb, &pos))
}

#[tauri::command]
pub fn tablebase_guidance() -> TablebaseGuidanceDto {
    TablebaseGuidanceDto {
        auto_download_enabled: AUTO_DOWNLOAD_ENABLED,
        manual_download_note: SYZYGY_MANUAL_DOWNLOAD_NOTE.to_string(),
        summary: SYZYGY_GUIDANCE_SUMMARY.to_string(),
        entries: SYZYGY_SIZE_GUIDANCE
            .iter()
            .map(|e| TablebaseSizeGuidanceDto {
                piece_range: e.piece_range.to_string(),
                approximate_size: e.approximate_size.to_string(),
                practical_for_home: e.practical_for_home,
                note: e.note.to_string(),
            })
            .collect(),
    }
}

#[tauri::command]
pub fn vision_load_traineddata(state: tauri::State<'_, AppState>) -> AppResult<TrainedDataDto> {
    let Some(path) = state.ocr_traineddata_path.as_ref() else {
        return Err(AppError::with_default_recovery(
            ErrorCode::OcrFailed,
            "Local Tesseract eng.traineddata path is not configured.",
            None::<String>,
        ));
    };
    let raw_str = path.to_string_lossy().into_owned();
    let canonical = validate_existing_file_path(&raw_str, "OCR traineddata")?;
    let bytes = std::fs::read(&canonical).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::OcrFailed,
            "Could not read local OCR traineddata file.",
            Some(err.to_string()),
        )
    })?;
    if bytes.is_empty() {
        return Err(AppError::with_default_recovery(
            ErrorCode::OcrFailed,
            "Local OCR traineddata file is empty.",
            None::<String>,
        ));
    }
    let file_name = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("eng.traineddata")
        .to_string();
    let size_bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    Ok(TrainedDataDto {
        file_name,
        size_bytes,
        sha256: sha256_hex(&bytes),
        data_base64: encode_base64(&bytes),
    })
}

#[tauri::command]
pub fn vision_detect_and_recognize(
    state: tauri::State<'_, AppState>,
    image_path: String,
    confidence_threshold: Option<f64>,
) -> AppResult<VerificationPayload> {
    let canonical = validate_existing_file_path(&image_path, "Screenshot image")?;
    let decoded = decode_image_file(&canonical).map_err(map_vision_err)?;
    let detection = detect_board(&decoded.image).map_err(map_vision_err)?;
    let warped = warp_board(&decoded.image, &detection.quad).map_err(map_vision_err)?;
    let threshold = confidence_threshold.unwrap_or(DEFAULT_CONFIDENCE_THRESHOLD);
    let recognition = {
        let guard = state
            .template_bank
            .lock()
            .map_err(|_| AppError::internal("Template bank lock poisoned.", None::<String>))?;
        let bank = guard
            .as_ref()
            .cloned()
            .unwrap_or_else(TemplateBank::from_default_cburnett);
        bank.recognize_board(&warped, Some(threshold))
            .map_err(map_vision_err)?
    };
    Ok(build_verification_payload(
        Some(detection),
        Some(recognition),
        None,
        None,
        QualityStatus::Experimental,
    ))
}

#[tauri::command]
pub fn vision_calibrate_startpos(
    state: tauri::State<'_, AppState>,
    image_path: String,
    manual_quad: Option<BoardQuad>,
) -> AppResult<CalibrationResultDto> {
    let canonical = validate_existing_file_path(&image_path, "Calibration screenshot")?;
    let decoded = decode_image_file(&canonical).map_err(map_vision_err)?;
    let detection = match manual_quad {
        Some(q) => manual_board_detection(q, decoded.image.width(), decoded.image.height())
            .map_err(map_vision_err)?,
        None => detect_board(&decoded.image).map_err(map_vision_err)?,
    };
    let warped = warp_board(&decoded.image, &detection.quad).map_err(map_vision_err)?;
    let bank = TemplateBank::calibrate_from_startpos(&warped).map_err(map_vision_err)?;
    let recognition = bank
        .recognize_board(&warped, Some(DEFAULT_CONFIDENCE_THRESHOLD))
        .map_err(map_vision_err)?;
    let template_source = recognition.template_source;
    let mut guard = state
        .template_bank
        .lock()
        .map_err(|_| AppError::internal("Template bank lock poisoned.", None::<String>))?;
    *guard = Some(bank);
    Ok(CalibrationResultDto {
        template_source,
        board_detection: detection,
        recognition,
    })
}

#[tauri::command]
pub fn vision_manual_warp_recognize(
    state: tauri::State<'_, AppState>,
    image_path: String,
    quad: BoardQuad,
    confidence_threshold: Option<f64>,
) -> AppResult<VerificationPayload> {
    let canonical = validate_existing_file_path(&image_path, "Screenshot image")?;
    let decoded = decode_image_file(&canonical).map_err(map_vision_err)?;
    let detection = manual_board_detection(quad, decoded.image.width(), decoded.image.height())
        .map_err(map_vision_err)?;
    let warped = warp_board(&decoded.image, &detection.quad).map_err(map_vision_err)?;
    let threshold = confidence_threshold.unwrap_or(DEFAULT_CONFIDENCE_THRESHOLD);
    let recognition = {
        let guard = state
            .template_bank
            .lock()
            .map_err(|_| AppError::internal("Template bank lock poisoned.", None::<String>))?;
        let bank = guard
            .as_ref()
            .cloned()
            .unwrap_or_else(TemplateBank::from_default_cburnett);
        bank.recognize_board(&warped, Some(threshold))
            .map_err(map_vision_err)?
    };
    Ok(build_verification_payload(
        Some(detection),
        Some(recognition),
        None,
        None,
        QualityStatus::Experimental,
    ))
}

#[tauri::command]
pub fn vision_reconstruct_moves(
    request: ReconstructMovesRequest,
) -> AppResult<ReconstructionResult> {
    let cfg = request.config.unwrap_or_default();
    reconstruct_moves(
        &request.plies,
        request.expected_board_key_or_placement.as_deref(),
        &cfg,
    )
    .map_err(map_vision_err)
}

#[tauri::command]
pub fn vision_merge_fragments(fragments: Vec<MoveFragment>) -> MergedMoveList {
    merge_move_fragments(&fragments)
}

#[tauri::command]
pub fn vision_confirm_and_save(
    state: tauri::State<'_, AppState>,
    request: VisionConfirmSaveRequest,
) -> AppResult<VisionSaveResultDto> {
    // Enforce explicit user confirmation, orientation review, unknown square review, and legality.
    let confirmed =
        validate_confirmation(&request.payload, &request.confirmation).map_err(map_vision_err)?;

    let white = request
        .white
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("White");
    let black = request
        .black
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Black");
    let result = request
        .result
        .as_deref()
        .map(str::trim)
        .filter(|s| matches!(*s, "1-0" | "0-1" | "1/2-1/2" | "*"))
        .unwrap_or("*");

    let mut pgn_buf = String::new();
    pgn_buf.push_str(&format!(
        "[White \"{}\"]\n",
        crate::pgn::escape_tag_value(white)
    ));
    pgn_buf.push_str(&format!(
        "[Black \"{}\"]\n",
        crate::pgn::escape_tag_value(black)
    ));
    if let Some(date) = request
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

    if confirmed.is_position_only {
        if confirmed.fen != STARTING_FEN {
            pgn_buf.push_str("[SetUp \"1\"]\n");
            pgn_buf.push_str(&format!(
                "[FEN \"{}\"]\n",
                crate::pgn::escape_tag_value(&confirmed.fen)
            ));
        }
        pgn_buf.push('\n');
        pgn_buf.push_str(result);
        pgn_buf.push('\n');
    } else {
        let joined = confirmed.moves_san.join(" ");
        let parsed = parse_san_move_list(&joined, Some(STARTING_FEN))?;
        pgn_buf.push('\n');
        pgn_buf.push_str(&parsed.normalized_pgn);
        if !pgn_buf.trim_end().ends_with(result) {
            pgn_buf.push(' ');
            pgn_buf.push_str(result);
        }
        pgn_buf.push('\n');
    }

    let opts = ImportOptions {
        source: "screenshot".to_string(),
        fallback_user_color: request.fallback_user_color,
        ..ImportOptions::default()
    };
    let db = require_db(&state)?;
    let import_report =
        db.write(move |conn| import_pgn_bytes_into_db(conn, pgn_buf.as_bytes(), &opts))?;

    Ok(VisionSaveResultDto {
        confirmed,
        import_report,
    })
}
