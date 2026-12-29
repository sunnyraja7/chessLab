// SPDX-License-Identifier: GPL-3.0-or-later

//! Streaming PGN parser, validator, manual move parser, exporter, and SQLite importer.

pub mod db_import;
pub mod encoding;
pub mod format;
pub mod hash;
pub mod manual;
pub mod parser;
mod splitter;
pub mod tags;
pub mod types;

pub use db_import::{
    ContentConflictPolicy, ImportBatchReport, ImportItemOutcome, ImportOptions,
    PossibleDuplicatePolicy, SoftDeletedPolicy, import_pgn_bytes_into_db,
    import_pgn_bytes_into_db_with_book, import_pgn_file_into_db,
    import_pgn_file_into_db_with_book, import_pgn_reader_into_db,
    import_pgn_reader_into_db_with_book, match_user_color,
};
pub use encoding::{UTF8_BOM, decode_pgn_bytes, strip_utf8_bom};
pub use format::{
    escape_tag_value, export_game_pgn, export_games_pgn, format_clk_tag, format_movetext_iterative,
    format_normalized_pgn,
};
pub use hash::{
    compute_content_hash, compute_game_hashes, compute_identity_hash, compute_moves_hash,
};
pub use manual::{parse_san_move_list, parse_uci_move_list};
pub use parser::{
    PgnStreamParser, canonical_fen, canonical_position_key, material_points, parse_pgn_bytes,
    parse_pgn_file, parse_pgn_reader, parse_pgn_str,
};
pub use tags::{
    clean_tag_value, compute_time_spent_ms, detect_platform, normalize_result, parse_clock_ms,
    parse_elo, parse_foreign_eval, parse_pgn_date, parse_time_control, parse_utc_time,
    unsupported_variant_name,
};
pub use types::{
    BatchParseResult, DEFAULT_MAX_COMMENT_BYTES, DEFAULT_MAX_FILE_BYTES, DEFAULT_MAX_GAME_BYTES,
    DEFAULT_MAX_GAMES_PER_BATCH, DEFAULT_MAX_PLIES_PER_GAME, DEFAULT_MAX_TAG_LINE_BYTES,
    DEFAULT_MAX_VARIATION_DEPTH, DetectedEncoding, ExportMode, GameHashes, GameOutcome,
    GameParseFailure, ImportLimits, ManualMovesResult, MoveColor, ParsedGame, ParsedMove,
    TimeControl, UnsupportedVariantGame,
};
