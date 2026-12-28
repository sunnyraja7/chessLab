// SPDX-License-Identifier: GPL-3.0-or-later

//! Local Syzygy endgame tablebase scanning and probing (`docs/SPEC.md` Parts 3.8 F6, 4.3, 4.8, 16).
//!
//! CHESSLAB never downloads tablebases automatically. Users point Settings to a local
//! folder; [`scan_tablebase_dir`] validates the directory and table files, reports which
//! piece-count sets (3–7) and DTZ files exist, disables tablebases gracefully when any
//! table file is invalid or unreadable (naming the bad file), and emits a deterministic
//! `tb_set_id` for engine cache keys (`crate::engine::cache_key`).
//!
//! [`probe_position`] and [`probe_best_moves`] wrap `shakmaty-syzygy`, refuse positions
//! with castling rights or more pieces than the loaded set, expose honest 50-move rule
//! explanations for cursed wins and blessed losses, and label outputs via
//! [`EvaluationSource`] (`"Tablebase (exact)"` vs `"Engine estimate"`).

pub mod probe;
pub mod scan;

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use probe::{
    DtzInfo, TablebaseBestMovesOutcome, TablebaseMoveCandidate, TablebaseProbeOutcome,
    TablebaseProbeResult, TablebaseWdl, explain_fifty_move_rule, probe_best_moves, probe_position,
    resolve_wdl_with_fifty_move_rule,
};
pub use scan::{
    DtzAvailability, InvalidTableFile, ParsedTableFile, PieceCountSet, TableFileKind,
    TablebaseStatus, ValidTableFile, classify_table_filename, compute_tb_set_id,
    load_tablebase_from_dir, scan_tablebase_dir, validate_tablebase_dir,
};

/// Automatic tablebase downloads are strictly forbidden (`docs/SPEC.md` Part 3.8 F6).
pub const AUTO_DOWNLOAD_ENABLED: bool = false;

/// Minimum piece count stored in Syzygy tablebase files.
pub const MIN_TABLE_PIECES: usize = 3;

/// Maximum piece count supported for standard chess Syzygy tables (`shakmaty_syzygy::Syzygy::MAX_PIECES`).
pub const MAX_TABLE_PIECES: usize = <shakmaty::Chess as shakmaty_syzygy::Syzygy>::MAX_PIECES;

/// Standard chess WDL table file extension.
pub const WDL_EXTENSION: &str = "rtbw";

/// Standard chess DTZ table file extension.
pub const DTZ_EXTENSION: &str = "rtbz";

/// Honest UI label for exact Syzygy tablebase results (`docs/SPEC.md` Part 3.8 F6).
pub const LABEL_TABLEBASE_EXACT: &str = "Tablebase (exact)";

/// Honest UI label for Stockfish search estimates (`docs/SPEC.md` Part 3.8 F6).
pub const LABEL_ENGINE_ESTIMATE: &str = "Engine estimate";

/// Exact Part 3.8 F6 guidance text for the 3–5 piece set.
pub const SYZYGY_3_5_GUIDANCE: &str = "The 3–5 piece set is about 1 GB.";

/// Exact Part 3.8 F6 guidance text for the 6 piece set.
pub const SYZYGY_6_GUIDANCE: &str = "The 6 piece set is roughly 150 GB.";

/// Exact Part 3.8 F6 guidance text for the 7 piece set.
pub const SYZYGY_7_GUIDANCE: &str =
    "The 7 piece set is many terabytes and impractical for home use.";

/// Exact Part 3.8 F6 policy note stating zero automatic downloads.
pub const SYZYGY_MANUAL_DOWNLOAD_NOTE: &str = "Nothing is downloaded automatically. Point CHESSLAB to a local folder containing Syzygy .rtbw and .rtbz files.";

/// Combined guidance string summarizing disk requirements and manual-only setup.
pub const SYZYGY_GUIDANCE_SUMMARY: &str = "Nothing is downloaded automatically. The 3–5 piece set is about 1 GB; the 6 piece set is roughly 150 GB; 7 piece is many terabytes and impractical for home use.";

/// Structured size and practicality guidance entry for Settings UI display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TablebaseSizeGuidance {
    pub piece_range: &'static str,
    pub approximate_size: &'static str,
    pub practical_for_home: bool,
    pub note: &'static str,
}

/// Canonical Part 3.8 F6 guidance entries ordered by piece count.
pub const SYZYGY_SIZE_GUIDANCE: [TablebaseSizeGuidance; 3] = [
    TablebaseSizeGuidance {
        piece_range: "3–5 pieces",
        approximate_size: "about 1 GB",
        practical_for_home: true,
        note: SYZYGY_3_5_GUIDANCE,
    },
    TablebaseSizeGuidance {
        piece_range: "6 pieces",
        approximate_size: "roughly 150 GB",
        practical_for_home: true,
        note: SYZYGY_6_GUIDANCE,
    },
    TablebaseSizeGuidance {
        piece_range: "7 pieces",
        approximate_size: "many terabytes",
        practical_for_home: false,
        note: SYZYGY_7_GUIDANCE,
    },
];

/// Provenance tag distinguishing exact tablebase probes from engine estimates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EvaluationSource {
    TablebaseExact,
    EngineEstimate,
}

impl EvaluationSource {
    /// Returns the exact user-facing label mandated by `docs/SPEC.md` Part 3.8 F6.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TablebaseExact => LABEL_TABLEBASE_EXACT,
            Self::EngineEstimate => LABEL_ENGINE_ESTIMATE,
        }
    }

    /// Returns `true` only when the result comes from an exact Syzygy tablebase probe.
    #[must_use]
    pub const fn is_exact(self) -> bool {
        matches!(self, Self::TablebaseExact)
    }
}

impl fmt::Display for EvaluationSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}
