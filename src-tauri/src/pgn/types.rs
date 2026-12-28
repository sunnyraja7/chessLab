// SPDX-License-Identifier: GPL-3.0-or-later

//! Core types, limits, and result DTOs for the streaming PGN importer.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::ErrorCode;

/// Default maximum total PGN input size accepted in a single import stream (100 MiB).
pub const DEFAULT_MAX_FILE_BYTES: usize = 100 * 1024 * 1024;
/// Default maximum byte length for a single game block (1 MiB).
pub const DEFAULT_MAX_GAME_BYTES: usize = 1024 * 1024;
/// Default maximum number of games processed from one stream.
pub const DEFAULT_MAX_GAMES_PER_BATCH: usize = 100_000;
/// Default maximum recursive variation (RAV) nesting depth.
pub const DEFAULT_MAX_VARIATION_DEPTH: usize = 256;
/// Default maximum supported tag line length passed to `pgn-reader`.
pub const DEFAULT_MAX_TAG_LINE_BYTES: usize = 8_192;
/// Default maximum supported comment chunk length passed to `pgn-reader`.
pub const DEFAULT_MAX_COMMENT_BYTES: usize = 65_536;
/// Default maximum number of mainline plies accepted for a single game.
pub const DEFAULT_MAX_PLIES_PER_GAME: usize = 1_000;

/// Character encoding detected while decoding PGN bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum DetectedEncoding {
    Utf8,
    Utf8Bom,
    Windows1252,
}

impl DetectedEncoding {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf8Bom => "utf-8-bom",
            Self::Windows1252 => "windows-1252",
        }
    }
}

impl fmt::Display for DetectedEncoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Side to move for a parsed PGN move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum MoveColor {
    White,
    Black,
}

impl MoveColor {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::White => "white",
            Self::Black => "black",
        }
    }
}

/// Configurable DoS and memory safety limits (`docs/SPEC.md` Part 15.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ImportLimits {
    pub max_file_bytes: usize,
    pub max_game_bytes: usize,
    pub max_games_per_batch: usize,
    pub max_variation_depth: usize,
    pub max_tag_line_bytes: usize,
    pub max_comment_bytes: usize,
    pub max_plies_per_game: usize,
}

impl Default for ImportLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_game_bytes: DEFAULT_MAX_GAME_BYTES,
            max_games_per_batch: DEFAULT_MAX_GAMES_PER_BATCH,
            max_variation_depth: DEFAULT_MAX_VARIATION_DEPTH,
            max_tag_line_bytes: DEFAULT_MAX_TAG_LINE_BYTES,
            max_comment_bytes: DEFAULT_MAX_COMMENT_BYTES,
            max_plies_per_game: DEFAULT_MAX_PLIES_PER_GAME,
        }
    }
}

/// Parsed PGN `[TimeControl]` metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TimeControl {
    pub raw: String,
    pub base_seconds: Option<i64>,
    pub increment_seconds: Option<i64>,
    pub is_daily: bool,
}

/// A validated move in a game mainline or recursive variation (RAV).
///
/// Material totals (`material_white`, `material_black`) use standard values
/// (`P=1, N=3, B=3, R=5, Q=9`) measured **after** this move is played.
/// Variations attached to a move are alternative continuations starting from
/// this move's `fen_before` position (matching PGN RAV semantics).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ParsedMove {
    /// 1-based ply index along this line (mainline ply matches `moves.ply` in SQLite).
    pub ply: u32,
    pub move_number: u32,
    pub color: MoveColor,
    pub san: String,
    pub uci: String,
    pub fen_before: String,
    /// Canonical 4-field position key (pieces, side, castling, legal EP square only).
    pub position_key: String,
    pub clock_after_ms: Option<i64>,
    pub time_spent_ms: Option<i64>,
    /// Comment text attached to this move (excluding surrounding braces).
    pub comment: Option<String>,
    /// Numeric annotation glyphs (e.g. `1` for `!`, `4` for `??`).
    pub nags: Vec<u8>,
    /// Foreign `[%eval ...]` string extracted from the move comment.
    /// Stored strictly separately and never treated as ChessLab engine analysis.
    pub foreign_eval: Option<String>,
    pub material_white: i32,
    pub material_black: i32,
    /// Optional comment appearing before the first move of a variation.
    pub leading_comment: Option<String>,
    /// Alternative variations branching from `fen_before`.
    pub variations: Vec<Vec<ParsedMove>>,
}

impl Drop for ParsedMove {
    fn drop(&mut self) {
        // Iteratively drain nested variations so deeply nested trees cannot
        // overflow the call stack when dropped.
        let mut stack: Vec<ParsedMove> =
            self.variations.drain(..).flat_map(Vec::into_iter).collect();
        while let Some(mut node) = stack.pop() {
            for var in node.variations.drain(..) {
                stack.extend(var);
            }
        }
    }
}

/// SHA-256 deduplication hashes (`docs/SPEC.md` Part 3.3, `ADR-013` #4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameHashes {
    /// `SHA-256(start_fen + "\n" + space-joined UCI mainline)`.
    pub moves_hash: String,
    /// `SHA-256(JSON array [moves_hash, lower(white), lower(black), played_date, utc_time, result, site_link])`.
    pub identity_hash: String,
    /// `SHA-256(normalized_pgn)` including comments, NAGs, clocks, foreign evals, and variations.
    pub content_hash: String,
}

/// Fully validated standard-chess game parsed from a PGN stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedGame {
    pub game_number: usize,
    /// Original game text decoded losslessly to UTF-8 (preserving formatting/line endings).
    pub original_pgn: String,
    /// Canonical normalized PGN generated from validated tags and move tree.
    pub normalized_pgn: String,
    pub encoding: DetectedEncoding,
    pub tags: Vec<(String, String)>,
    pub start_fen: String,
    pub white: Option<String>,
    pub black: Option<String>,
    pub white_elo: Option<i64>,
    pub black_elo: Option<i64>,
    /// Normalized ISO `YYYY-MM-DD`, or `None` for missing/partial dates (e.g. `????.??.??`).
    pub played_date: Option<String>,
    /// Normalized `HH:MM:SS` UTC time, or `None` if missing/invalid.
    pub utc_time: Option<String>,
    /// One of `"1-0"`, `"0-1"`, `"1/2-1/2"`, `"*"`.
    pub result: String,
    pub termination: Option<String>,
    /// Detected platform (`"chess.com"`, `"lichess"`, or `None`).
    pub platform: Option<String>,
    pub site_link: Option<String>,
    pub time_control: Option<TimeControl>,
    pub eco: Option<String>,
    pub opening_name: Option<String>,
    pub leading_comment: Option<String>,
    pub moves: Vec<ParsedMove>,
    pub ply_count: usize,
    pub hashes: GameHashes,
}

/// Detailed error report for a single malformed or illegal game in a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GameParseFailure {
    pub game_number: usize,
    pub move_number: Option<u32>,
    pub offending_token: Option<String>,
    pub reason: String,
    pub code: ErrorCode,
    pub original_pgn: String,
    pub encoding: DetectedEncoding,
}

/// Record for a skipped non-standard chess variant game (`[Variant "..."] != "Standard"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsupportedVariantGame {
    pub game_number: usize,
    pub variant: String,
    pub original_pgn: String,
    pub encoding: DetectedEncoding,
}

/// Streaming parse outcome for a single game block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameOutcome {
    Parsed(Box<ParsedGame>),
    UnsupportedVariant(UnsupportedVariantGame),
    Failed(GameParseFailure),
}

/// Aggregated result of parsing a PGN stream, file, or string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchParseResult {
    pub found: usize,
    pub encoding_used: DetectedEncoding,
    pub games: Vec<ParsedGame>,
    pub unsupported_variants: Vec<UnsupportedVariantGame>,
    pub failed: Vec<GameParseFailure>,
    pub truncated_by_limit: bool,
    pub limit_error: Option<String>,
}

/// Result of validating a manual SAN or UCI move list (`docs/SPEC.md` Part 3.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ManualMovesResult {
    pub start_fen: String,
    pub final_fen: String,
    pub moves: Vec<ParsedMove>,
    pub uci_line: Vec<String>,
    pub san_line: Vec<String>,
    pub moves_hash: String,
    pub normalized_pgn: String,
}

/// Export formatting mode for stored games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ExportMode {
    /// Stored `games.original_pgn` byte-for-byte.
    Original,
    /// Stored `games.normalized_pgn` (includes comments, clocks, NAGs, foreign evals, variations).
    Normalized,
    /// Normalized PGN enriched with ChessLab analysis comments when a current run exists.
    Annotated,
}
