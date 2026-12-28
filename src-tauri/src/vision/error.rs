// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed errors for screenshot decoding, board detection, recognition, ONNX inference,
//! and legal move reconstruction.

use thiserror::Error;

use crate::chess::FenError;
use crate::error::{AppError, ErrorCode};

/// Stable error type returned by every operation in `crate::vision`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum VisionError {
    #[error("image exceeds size limit: {actual} bytes (max {limit} bytes)")]
    FileTooLarge { actual: u64, limit: u64 },

    #[error("image exceeds pixel limit: {width}x{height} ({pixels} pixels, max {limit})")]
    ImageDimensionsExceeded {
        width: u32,
        height: u32,
        pixels: u64,
        limit: u64,
    },

    #[error("unsupported or unrecognized image format (expected PNG, JPEG, or WebP)")]
    UnsupportedFormat,

    #[error("empty image payload")]
    EmptyImage,

    #[error("failed to read image '{path}': {reason}")]
    IoError { path: String, reason: String },

    #[error("failed to decode image: {reason}")]
    DecodeFailed { reason: String },

    #[error("no chess board could be detected reliably (best confidence {best_confidence:.3})")]
    BoardNotFound { best_confidence: String },

    #[error("invalid board quadrilateral: {reason}")]
    InvalidQuad { reason: String },

    #[error("homography system is singular or ill-conditioned: {reason}")]
    SingularHomography { reason: String },

    #[error(
        "invalid canonical board dimensions: {width}x{height} (expected {expected}x{expected})"
    )]
    InvalidBoardDimensions {
        width: u32,
        height: u32,
        expected: u32,
    },

    #[error("square index out of range: row={row}, col={col}")]
    SquareOutOfRange { row: usize, col: usize },

    #[error("template calibration failed: {reason}")]
    CalibrationFailed { reason: String },

    #[error("ONNX model is unavailable: {reason}")]
    ModelUnavailable {
        path: Option<String>,
        reason: String,
    },

    #[error("failed to load ONNX model '{path}': {reason}")]
    ModelLoadFailed { path: String, reason: String },

    #[error("ONNX inference failed: {reason}")]
    InferenceFailed { reason: String },

    #[error("invalid OCR reconstruction input: {reason}")]
    InvalidInput { reason: String },

    #[error("cannot confirm import: {reason}")]
    ConfirmationRejected { reason: String },

    #[error("invalid chess position: {0}")]
    InvalidFen(#[from] FenError),
}

impl From<VisionError> for AppError {
    fn from(err: VisionError) -> Self {
        match err {
            VisionError::FileTooLarge { .. }
            | VisionError::ImageDimensionsExceeded { .. }
            | VisionError::UnsupportedFormat
            | VisionError::EmptyImage
            | VisionError::DecodeFailed { .. }
            | VisionError::BoardNotFound { .. }
            | VisionError::InvalidQuad { .. }
            | VisionError::SingularHomography { .. }
            | VisionError::InvalidBoardDimensions { .. }
            | VisionError::SquareOutOfRange { .. }
            | VisionError::CalibrationFailed { .. } => AppError::with_default_recovery(
                ErrorCode::ImageUnreadable,
                err.to_string(),
                None::<String>,
            ),
            VisionError::ModelUnavailable { .. }
            | VisionError::ModelLoadFailed { .. }
            | VisionError::InferenceFailed { .. } => AppError::with_default_recovery(
                ErrorCode::OcrFailed,
                err.to_string(),
                None::<String>,
            ),
            VisionError::IoError { .. } => {
                AppError::with_default_recovery(ErrorCode::Io, err.to_string(), None::<String>)
            }
            VisionError::InvalidInput { .. } | VisionError::ConfirmationRejected { .. } => {
                AppError::with_default_recovery(
                    ErrorCode::InvalidInput,
                    err.to_string(),
                    None::<String>,
                )
            }
            VisionError::InvalidFen(fen_err) => fen_err.into(),
        }
    }
}
