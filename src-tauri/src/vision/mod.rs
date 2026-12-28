// SPDX-License-Identifier: GPL-3.0-or-later

//! Screenshot board detection, homography warping, 13-class piece recognition
//! (template calibration + optional `tract-onnx` CNN), legal move reconstruction,
//! and multi-screenshot merging (`docs/SPEC.md` Part 8).

pub mod board_detect;
pub mod decode;
pub mod error;
pub mod onnx;
pub mod recognize;
pub mod reconstruct;
pub mod types;

pub use board_detect::{
    DEFAULT_MIN_BOARD_CONFIDENCE, Homography, detect_board, detect_board_with_min_confidence,
    extract_square_crop, extract_square_crops, manual_board_detection, validate_quad, warp_board,
    warp_board_sized,
};
pub use decode::{
    DEFAULT_MAX_DIMENSION, DEFAULT_MAX_FILE_BYTES, DEFAULT_MAX_PIXELS, DecodeLimits, DecodedImage,
    ImageFormatKind, decode_image_bytes, decode_image_bytes_with_limits, decode_image_file,
    decode_image_file_with_limits, detect_magic_format,
};
pub use error::VisionError;
pub use onnx::{OnnxPieceClassifier, OnnxSquarePrediction, softmax_13};
pub use recognize::{
    BoardRecognition, OrientationEstimate, SquareRecognition, TemplateBank, TemplateSource,
    infer_orientation, squares_to_board, squares_to_placement,
};
pub use reconstruct::{
    BeamSearchConfig, BoardComparison, ConfirmedImport, ConflictEntry, MergedMoveList, MergedPly,
    MoveConflict, MoveFragment, MoveGap, OcrPlyCandidates, OcrTokenCandidate, PlyAmbiguity,
    ReconstructedLine, ReconstructedPly, ReconstructionResult, ReconstructionStatus, SquareDiff,
    UserConfirmation, VerificationPayload, build_verification_payload, merge_move_fragments,
    reconstruct_moves, validate_confirmation,
};
pub use types::{
    BoardDetection, BoardPoint, BoardQuad, CANONICAL_BOARD_SIZE, CANONICAL_SQUARE_SIZE,
    DEFAULT_CONFIDENCE_THRESHOLD, DetectionMethod, PieceClass, QUALITY_TARGET_BOARD_DETECT_RATE,
    QUALITY_TARGET_SQUARE_ACCURACY, QualityStatus,
};
