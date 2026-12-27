// SPDX-License-Identifier: GPL-3.0-or-later

//! Streaming PGN parser built on `pgn-reader = "0.29.2"` and `shakmaty = "0.30.3"`.

use std::fs::File;
use std::io::{Cursor, Read};
use std::ops::ControlFlow;
use std::path::Path;

use pgn_reader::{Nag, Outcome, RawComment, RawTag, Reader, SanPlus, Skip, Visitor};
use shakmaty::fen::{Epd, Fen};
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Position};

use crate::error::{AppError, AppResult, ErrorCode};

use super::encoding::{decode_game_slice, merge_batch_encoding};
use super::format::format_normalized_pgn;
use super::hash::compute_game_hashes;
use super::splitter::{GameSplitter, SplitGame, SplitterLimitError};
use super::tags::{
    clean_tag_value, compute_time_spent_ms, detect_platform, merge_comment_fragment,
    normalize_result, parse_clock_ms, parse_elo, parse_foreign_eval, parse_pgn_date,
    parse_time_control, parse_utc_time, unsupported_variant_name,
};
use super::types::{
    BatchParseResult, DetectedEncoding, GameOutcome, GameParseFailure, ImportLimits, MoveColor,
    ParsedGame, ParsedMove, TimeControl, UnsupportedVariantGame,
};

/// Computes standard material points (`P=1, N=3, B=3, R=5, Q=9`) for a position.
#[must_use]
pub fn material_points(pos: &Chess) -> (i32, i32) {
    let mat = pos.board().material();
    let score = |side: shakmaty::ByRole<u8>| -> i32 {
        i32::from(side.pawn)
            + i32::from(side.knight) * 3
            + i32::from(side.bishop) * 3
            + i32::from(side.rook) * 5
            + i32::from(side.queen) * 9
    };
    (score(mat.white), score(mat.black))
}

/// Returns the canonical 4-field position key (pieces, side, castling, legal EP square only).
#[must_use]
pub fn canonical_position_key(pos: &Chess) -> String {
    Epd::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Returns the full 6-field FEN using legal en passant notation.
#[must_use]
pub fn canonical_fen(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Streaming iterator yielding one validated [`GameOutcome`] per game block.
pub struct PgnStreamParser<R: Read> {
    splitter: GameSplitter<R>,
    limits: ImportLimits,
    encoding_used: DetectedEncoding,
    finished: bool,
}

impl<R: Read> PgnStreamParser<R> {
    pub fn new(reader: R, limits: ImportLimits) -> Self {
        Self {
            splitter: GameSplitter::new(reader, limits.clone()),
            limits,
            encoding_used: DetectedEncoding::Utf8,
            finished: false,
        }
    }

    #[must_use]
    pub const fn encoding_used(&self) -> DetectedEncoding {
        self.encoding_used
    }

    /// Reads and parses the next game from the stream.
    /// Returns `Ok(None)` cleanly at EOF.
    pub fn next_outcome(&mut self) -> AppResult<Option<GameOutcome>> {
        if self.finished {
            return Ok(None);
        }
        match self.splitter.next_game() {
            Ok(Some(split)) => {
                let outcome = parse_split_game(split, self.splitter.stream_had_bom(), &self.limits);
                let enc = match &outcome {
                    GameOutcome::Parsed(g) => g.encoding,
                    GameOutcome::UnsupportedVariant(v) => v.encoding,
                    GameOutcome::Failed(f) => f.encoding,
                };
                self.encoding_used = merge_batch_encoding(self.encoding_used, enc);
                Ok(Some(outcome))
            }
            Ok(None) => {
                self.finished = true;
                Ok(None)
            }
            Err(SplitterLimitError::Io(msg)) => {
                self.finished = true;
                Err(AppError::io("Failed while reading PGN stream.", Some(msg)))
            }
            Err(SplitterLimitError::MaxFileBytes { limit }) => {
                self.finished = true;
                Err(AppError::with_default_recovery(
                    ErrorCode::PgnMalformed,
                    "PGN file exceeds the maximum supported size limit.",
                    Some(format!("max_file_bytes={limit}")),
                ))
            }
            Err(SplitterLimitError::MaxGames { limit }) => {
                self.finished = true;
                Err(AppError::with_default_recovery(
                    ErrorCode::PgnMalformed,
                    "PGN batch exceeds the maximum supported game count.",
                    Some(format!("max_games_per_batch={limit}")),
                ))
            }
        }
    }
}

/// Parses an entire PGN stream into a [`BatchParseResult`].
/// Individual broken games are recorded in `failed` without aborting the batch.
pub fn parse_pgn_reader<R: Read>(reader: R, limits: &ImportLimits) -> AppResult<BatchParseResult> {
    let mut stream = PgnStreamParser::new(reader, limits.clone());
    let mut result = BatchParseResult {
        found: 0,
        encoding_used: DetectedEncoding::Utf8,
        games: Vec::new(),
        unsupported_variants: Vec::new(),
        failed: Vec::new(),
        truncated_by_limit: false,
        limit_error: None,
    };

    loop {
        match stream.next_outcome() {
            Ok(Some(outcome)) => {
                result.found += 1;
                match outcome {
                    GameOutcome::Parsed(game) => result.games.push(*game),
                    GameOutcome::UnsupportedVariant(v) => result.unsupported_variants.push(v),
                    GameOutcome::Failed(f) => result.failed.push(f),
                }
            }
            Ok(None) => break,
            Err(err) => {
                if result.found == 0 {
                    return Err(err);
                }
                result.truncated_by_limit = true;
                result.limit_error = Some(err.message);
                break;
            }
        }
    }

    result.encoding_used = stream.encoding_used();
    Ok(result)
}

/// Parses PGN bytes from memory (UTF-8 with/without BOM or Windows-1252 fallback).
pub fn parse_pgn_bytes(bytes: &[u8], limits: &ImportLimits) -> AppResult<BatchParseResult> {
    parse_pgn_reader(Cursor::new(bytes), limits)
}

/// Parses a UTF-8 PGN string.
pub fn parse_pgn_str(text: &str, limits: &ImportLimits) -> AppResult<BatchParseResult> {
    parse_pgn_bytes(text.as_bytes(), limits)
}

/// Opens and streams a PGN file from disk.
pub fn parse_pgn_file(path: &Path, limits: &ImportLimits) -> AppResult<BatchParseResult> {
    let file = File::open(path).map_err(AppError::from)?;
    parse_pgn_reader(file, limits)
}

fn parse_split_game(split: SplitGame, stream_had_bom: bool, limits: &ImportLimits) -> GameOutcome {
    let game_number = split.game_number;
    let (original_pgn, encoding) =
        decode_game_slice(&split.raw_bytes, stream_had_bom, game_number == 1);

    let fail = |code: ErrorCode,
                move_number: Option<u32>,
                offending_token: Option<String>,
                reason: String| {
        GameOutcome::Failed(GameParseFailure {
            game_number,
            move_number,
            offending_token,
            reason,
            code,
            original_pgn: original_pgn.clone(),
            encoding,
        })
    };

    if split.exceeded_game_size {
        return fail(
            ErrorCode::PgnMalformed,
            None,
            None,
            format!(
                "game exceeds maximum supported size of {} bytes",
                limits.max_game_bytes
            ),
        );
    }

    if split.had_unclosed_comment_resync {
        return fail(
            ErrorCode::PgnMalformed,
            estimate_last_move_number(&original_pgn),
            Some("{".to_owned()),
            "unclosed brace comment before next game header".to_owned(),
        );
    }

    // Phase 1: extract headers & validate variant/FEN via pgn-reader first so
    // unsupported variants skip before strict standard-chess movetext lexing.
    let mut header_visitor = HeaderOnlyVisitor { tags: Vec::new() };
    let mut header_reader = Reader::build(Cursor::new(original_pgn.as_bytes()))
        .set_supported_tag_line_length(limits.max_tag_line_bytes)
        .set_supported_comment_length(limits.max_comment_bytes)
        .finish();

    let tags = match header_reader.read_game(&mut header_visitor) {
        Ok(Some(t)) => t,
        Ok(None) => {
            return fail(
                ErrorCode::PgnMalformed,
                None,
                None,
                "empty game block".to_owned(),
            );
        }
        Err(err) => {
            return fail(
                ErrorCode::PgnMalformed,
                None,
                None,
                format!("malformed header section: {err}"),
            );
        }
    };

    let find_tag = |name: &str| -> Option<&str> {
        tags.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };

    if let Some(variant) = unsupported_variant_name(find_tag("Variant")) {
        return GameOutcome::UnsupportedVariant(UnsupportedVariantGame {
            game_number,
            variant,
            original_pgn,
            encoding,
        });
    }

    // Resolve and strictly validate starting position from SetUp/FEN.
    let setup_flag = find_tag("SetUp").map(str::trim);
    let fen_tag = find_tag("FEN").map(str::trim);
    let start_pos = match (setup_flag, fen_tag) {
        (_, Some(raw_fen)) => match parse_start_fen(raw_fen) {
            Ok(pos) => pos,
            Err(reason) => {
                return fail(
                    ErrorCode::InvalidFen,
                    None,
                    Some(raw_fen.to_owned()),
                    reason,
                );
            }
        },
        (Some("1"), None) => {
            return fail(
                ErrorCode::InvalidFen,
                None,
                Some("SetUp \"1\"".to_owned()),
                "SetUp \"1\" tag present without a FEN tag".to_owned(),
            );
        }
        _ => Chess::default(),
    };

    // Phase 2: strict movetext lexical pre-scan to catch errors that `pgn-reader`
    // would otherwise skip silently (unrecognized tokens, duplicate move numbers
    // like `3. 3...`, unbalanced parens, unclosed comments).
    let movetext_bytes = skip_header_section(original_pgn.as_bytes());
    if let Err(scan_err) = prescan_movetext(movetext_bytes, &start_pos, limits) {
        return fail(
            scan_err.code,
            scan_err.move_number,
            scan_err.offending_token,
            scan_err.reason,
        );
    }

    // Phase 3: full streaming parse with `pgn-reader` + per-move `shakmaty` legality validation.
    let time_control = find_tag("TimeControl").map(parse_time_control);
    let mut visitor = GameVisitor {
        limits: limits.clone(),
        start_pos: start_pos.clone(),
        time_control: time_control.clone(),
        game_number,
        original_pgn: original_pgn.clone(),
        encoding,
    };

    let mut reader = Reader::build(Cursor::new(original_pgn.as_bytes()))
        .set_supported_tag_line_length(limits.max_tag_line_bytes)
        .set_supported_comment_length(limits.max_comment_bytes)
        .finish();

    match reader.read_game(&mut visitor) {
        Ok(Some(outcome)) => outcome,
        Ok(None) => fail(
            ErrorCode::PgnMalformed,
            None,
            None,
            "unexpected end of game".to_owned(),
        ),
        Err(err) => fail(
            ErrorCode::PgnMalformed,
            estimate_last_move_number(&original_pgn),
            None,
            format!("PGNSyntaxError: {err}"),
        ),
    }
}

fn parse_start_fen(raw_fen: &str) -> Result<Chess, String> {
    let fen =
        Fen::from_ascii(raw_fen.as_bytes()).map_err(|e| format!("invalid FEN syntax: {e}"))?;
    fen.into_position::<Chess>(CastlingMode::Standard)
        .map_err(|e| format!("illegal starting FEN position: {e}"))
}

struct HeaderOnlyVisitor {
    tags: Vec<(String, String)>,
}

impl Visitor for HeaderOnlyVisitor {
    type Tags = Vec<(String, String)>;
    type Movetext = Vec<(String, String)>;
    type Output = Vec<(String, String)>;

    fn begin_tags(&mut self) -> ControlFlow<Self::Output, Self::Tags> {
        ControlFlow::Continue(std::mem::take(&mut self.tags))
    }

    fn tag(
        &mut self,
        tags: &mut Self::Tags,
        name: &[u8],
        value: RawTag<'_>,
    ) -> ControlFlow<Self::Output> {
        let name_str = String::from_utf8_lossy(name).trim().to_owned();
        let val_str = value.decode_utf8_lossy().into_owned();
        if !name_str.is_empty() {
            tags.push((name_str, val_str));
        }
        ControlFlow::Continue(())
    }

    fn begin_movetext(&mut self, tags: Self::Tags) -> ControlFlow<Self::Output, Self::Movetext> {
        // Stop right after headers so unsupported variants skip movetext completely.
        ControlFlow::Break(tags)
    }

    fn end_game(&mut self, movetext: Self::Movetext) -> Self::Output {
        movetext
    }
}

struct ScanError {
    code: ErrorCode,
    move_number: Option<u32>,
    offending_token: Option<String>,
    reason: String,
}

fn skip_header_section(bytes: &[u8]) -> &[u8] {
    let mut pos = 0usize;
    while pos < bytes.len() {
        let line_end = bytes[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |i| pos + i + 1);
        let line = &bytes[pos..line_end];
        let trimmed = line.trim_ascii();
        if trimmed.is_empty()
            || trimmed.starts_with(b"%")
            || super::splitter::is_pgn_tag_line(trimmed)
        {
            pos = line_end;
            continue;
        }
        break;
    }
    &bytes[pos..]
}

fn prescan_movetext(
    bytes: &[u8],
    start_pos: &Chess,
    limits: &ImportLimits,
) -> Result<(), ScanError> {
    let mut i = 0usize;
    let mut paren_depth = 0usize;
    let mut last_move_num_token: Option<(u32, String)> = None;
    let mut current_move_num = start_pos.fullmoves().get();
    let mut pending_move_num_from_token: Option<u32> = None;

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => {
                i += 1;
            }
            b'{' => {
                let start = i;
                i += 1;
                let mut closed = false;
                while i < bytes.len() {
                    if bytes[i] == b'}' {
                        i += 1;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    return Err(ScanError {
                        code: ErrorCode::PgnMalformed,
                        move_number: Some(current_move_num),
                        offending_token: Some("{".to_owned()),
                        reason: "unclosed brace comment".to_owned(),
                    });
                }
                if i - start > limits.max_comment_bytes * 4 {
                    return Err(ScanError {
                        code: ErrorCode::PgnMalformed,
                        move_number: Some(current_move_num),
                        offending_token: Some("{...}".to_owned()),
                        reason: "comment exceeds maximum supported length".to_owned(),
                    });
                }
            }
            b';' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'%' if i == 0 || bytes[i - 1] == b'\n' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' => {
                paren_depth += 1;
                if paren_depth > limits.max_variation_depth {
                    return Err(ScanError {
                        code: ErrorCode::PgnMalformed,
                        move_number: Some(current_move_num),
                        offending_token: Some("(".to_owned()),
                        reason: format!(
                            "variation nesting depth exceeds maximum limit of {}",
                            limits.max_variation_depth
                        ),
                    });
                }
                last_move_num_token = None;
                pending_move_num_from_token = None;
                i += 1;
            }
            b')' => {
                if paren_depth == 0 {
                    return Err(ScanError {
                        code: ErrorCode::PgnMalformed,
                        move_number: Some(current_move_num),
                        offending_token: Some(")".to_owned()),
                        reason: "unmatched closing variation parenthesis".to_owned(),
                    });
                }
                paren_depth -= 1;
                last_move_num_token = None;
                pending_move_num_from_token = None;
                i += 1;
            }
            b'.' => {
                i += 1;
            }
            _ => {
                let start = i;
                while i < bytes.len()
                    && !matches!(
                        bytes[i],
                        b' ' | b'\t' | b'\r' | b'\n' | b'{' | b'}' | b'(' | b')' | b';'
                    )
                {
                    i += 1;
                }
                let raw_tok = &bytes[start..i];
                let tok_str = String::from_utf8_lossy(raw_tok).into_owned();

                if is_outcome_token(raw_tok) || is_standalone_nag_token(raw_tok) {
                    last_move_num_token = None;
                    continue;
                }

                // Move number alone (e.g. `1.`, `1...`, `12`) or glued to a move (`1.e4`).
                if raw_tok[0].is_ascii_digit() {
                    let digit_end = raw_tok.iter().take_while(|c| c.is_ascii_digit()).count();
                    let num_val = std::str::from_utf8(&raw_tok[..digit_end])
                        .ok()
                        .and_then(|s| s.parse::<u32>().ok());
                    let after_digits = &raw_tok[digit_end..];
                    let dot_end = after_digits.iter().take_while(|c| **c == b'.').count();
                    let rest = &after_digits[dot_end..];

                    if rest.is_empty() {
                        if let Some((prev_num, prev_tok)) = &last_move_num_token {
                            return Err(ScanError {
                                code: ErrorCode::PgnMalformed,
                                move_number: Some(*prev_num),
                                offending_token: Some(tok_str),
                                reason: format!(
                                    "missing move token between '{prev_tok}' and next move number"
                                ),
                            });
                        }
                        if let Some(n) = num_val {
                            current_move_num = n;
                            pending_move_num_from_token = Some(n);
                            last_move_num_token = Some((n, tok_str));
                        }
                        continue;
                    }

                    // Glued move token like `1.e4` or `1...Nf6`.
                    if dot_end > 0 && is_valid_san_or_zero_castle(rest) {
                        if let Some(n) = num_val {
                            current_move_num = n;
                        }
                        last_move_num_token = None;
                        pending_move_num_from_token = None;
                        continue;
                    }

                    // Zero-castling (`0-0`, `0-0-0`, with optional `+/ #` and `!?`).
                    if is_valid_san_or_zero_castle(raw_tok) {
                        last_move_num_token = None;
                        if let Some(n) = pending_move_num_from_token.take() {
                            current_move_num = n;
                        }
                        continue;
                    }

                    return Err(ScanError {
                        code: ErrorCode::PgnMalformed,
                        move_number: Some(current_move_num),
                        offending_token: Some(tok_str),
                        reason: "unrecognized token in movetext".to_owned(),
                    });
                }

                if is_valid_san_or_zero_castle(raw_tok) {
                    last_move_num_token = None;
                    if let Some(n) = pending_move_num_from_token.take() {
                        current_move_num = n;
                    }
                    continue;
                }

                return Err(ScanError {
                    code: ErrorCode::PgnMalformed,
                    move_number: Some(current_move_num),
                    offending_token: Some(tok_str),
                    reason: "unrecognized token in movetext".to_owned(),
                });
            }
        }
    }

    if paren_depth != 0 {
        return Err(ScanError {
            code: ErrorCode::PgnMalformed,
            move_number: Some(current_move_num),
            offending_token: Some("(".to_owned()),
            reason: format!("unclosed variation parenthesis ({paren_depth} unclosed)"),
        });
    }

    Ok(())
}

fn is_outcome_token(tok: &[u8]) -> bool {
    matches!(tok, b"1-0" | b"0-1" | b"1/2-1/2" | b"*")
        || tok == "½-½".as_bytes()
        || tok == "1–0".as_bytes()
        || tok == "0–1".as_bytes()
        || tok == "1—0".as_bytes()
        || tok == "0—1".as_bytes()
}

fn is_standalone_nag_token(tok: &[u8]) -> bool {
    if matches!(tok, b"!" | b"!!" | b"!?" | b"?" | b"?!" | b"??") {
        return true;
    }
    if tok.len() >= 2 && tok[0] == b'$' {
        return std::str::from_utf8(&tok[1..])
            .ok()
            .and_then(|s| s.parse::<u8>().ok())
            .is_some();
    }
    false
}

fn is_valid_san_or_zero_castle(tok: &[u8]) -> bool {
    // Strip optional trailing `!`/`?` NAG glyph suffixes attached directly to SAN.
    let core_len = tok
        .iter()
        .rposition(|&b| b != b'!' && b != b'?')
        .map_or(0, |idx| idx + 1);
    let core = &tok[..core_len];
    let suffix_nags = &tok[core_len..];
    if !suffix_nags.is_empty() && !is_standalone_nag_token(suffix_nags) {
        return false;
    }
    if core.is_empty() {
        return false;
    }

    // Support `0-0` / `0-0-0` castling notation (including optional `+`/`#`).
    let castle_core = core
        .strip_suffix(b"+")
        .or_else(|| core.strip_suffix(b"#"))
        .unwrap_or(core);
    if matches!(castle_core, b"0-0" | b"0-0-0" | b"O-O" | b"O-O-O")
        || castle_core == "0–0".as_bytes()
        || castle_core == "0–0–0".as_bytes()
        || castle_core == "0—0".as_bytes()
        || castle_core == "0—0—0".as_bytes()
    {
        return true;
    }

    // Standard SAN accepted by shakmaty (also handle trailing `$N` glued? rare; not standard).
    matches!(SanPlus::from_ascii_prefix(core), Ok((_, consumed)) if consumed == core.len())
}

fn estimate_last_move_number(pgn: &str) -> Option<u32> {
    let body = std::str::from_utf8(skip_header_section(pgn.as_bytes())).ok()?;
    let mut last = None;
    for tok in body.split_whitespace() {
        let digits = tok.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && tok.as_bytes().get(digits) == Some(&b'.') {
            last = tok[..digits].parse::<u32>().ok();
        }
    }
    last
}

struct VariationFrame {
    pos: Chess,
    moves: Vec<ParsedMove>,
    leading_comment: Option<String>,
    /// Position immediately before the last played move in this frame (parent of RAVs on it).
    prev_pos: Option<Chess>,
    /// Ply counter within this line (1-based on each move).
    ply_counter: u32,
}

struct GameState {
    tags: Vec<(String, String)>,
    start_pos: Chess,
    time_control: Option<TimeControl>,
    frames: Vec<VariationFrame>,
    last_mainline_white_clock_ms: Option<i64>,
    last_mainline_black_clock_ms: Option<i64>,
    mainline_outcome: Option<&'static str>,
    comment_accum: Vec<u8>,
}

struct GameVisitor {
    limits: ImportLimits,
    start_pos: Chess,
    time_control: Option<TimeControl>,
    game_number: usize,
    original_pgn: String,
    encoding: DetectedEncoding,
}

impl GameVisitor {
    fn fail(
        &self,
        code: ErrorCode,
        move_number: Option<u32>,
        offending_token: Option<String>,
        reason: String,
    ) -> GameOutcome {
        GameOutcome::Failed(GameParseFailure {
            game_number: self.game_number,
            move_number,
            offending_token,
            reason,
            code,
            original_pgn: self.original_pgn.clone(),
            encoding: self.encoding,
        })
    }

    fn apply_comment(&self, state: &mut GameState, raw_bytes: &[u8]) {
        let text = String::from_utf8_lossy(raw_bytes);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let clock_ms = parse_clock_ms(trimmed);
        let foreign_eval = parse_foreign_eval(trimmed);

        let is_mainline = state.frames.len() == 1;
        let Some(frame) = state.frames.last_mut() else {
            return;
        };

        if let Some(last_mv) = frame.moves.last_mut() {
            last_mv.comment = merge_comment_fragment(last_mv.comment.take(), trimmed);
            if let Some(eval_str) = foreign_eval {
                last_mv.foreign_eval = Some(eval_str);
            }
            if let Some(clk) = clock_ms {
                last_mv.clock_after_ms = Some(clk);
                if is_mainline {
                    let prev = match last_mv.color {
                        MoveColor::White => state.last_mainline_white_clock_ms,
                        MoveColor::Black => state.last_mainline_black_clock_ms,
                    };
                    last_mv.time_spent_ms =
                        compute_time_spent_ms(prev, clk, state.time_control.as_ref());
                    match last_mv.color {
                        MoveColor::White => state.last_mainline_white_clock_ms = Some(clk),
                        MoveColor::Black => state.last_mainline_black_clock_ms = Some(clk),
                    }
                }
            }
        } else {
            frame.leading_comment = merge_comment_fragment(frame.leading_comment.take(), trimmed);
        }
    }
}

impl Visitor for GameVisitor {
    type Tags = Vec<(String, String)>;
    type Movetext = GameState;
    type Output = GameOutcome;

    fn begin_tags(&mut self) -> ControlFlow<Self::Output, Self::Tags> {
        ControlFlow::Continue(Vec::new())
    }

    fn tag(
        &mut self,
        tags: &mut Self::Tags,
        name: &[u8],
        value: RawTag<'_>,
    ) -> ControlFlow<Self::Output> {
        let name_str = String::from_utf8_lossy(name).trim().to_owned();
        let val_str = value.decode_utf8_lossy().into_owned();
        if !name_str.is_empty() {
            tags.push((name_str, val_str));
        }
        ControlFlow::Continue(())
    }

    fn begin_movetext(&mut self, tags: Self::Tags) -> ControlFlow<Self::Output, Self::Movetext> {
        let root = VariationFrame {
            pos: self.start_pos.clone(),
            moves: Vec::new(),
            leading_comment: None,
            prev_pos: None,
            ply_counter: 0,
        };
        ControlFlow::Continue(GameState {
            tags,
            start_pos: self.start_pos.clone(),
            time_control: self.time_control.clone(),
            frames: vec![root],
            last_mainline_white_clock_ms: None,
            last_mainline_black_clock_ms: None,
            mainline_outcome: None,
            comment_accum: Vec::new(),
        })
    }

    fn san(&mut self, state: &mut Self::Movetext, san_plus: SanPlus) -> ControlFlow<Self::Output> {
        let is_mainline = state.frames.len() == 1;
        let Some(frame) = state.frames.last_mut() else {
            return ControlFlow::Break(self.fail(
                ErrorCode::PgnMalformed,
                None,
                Some(san_plus.to_string()),
                "internal parser frame missing".to_owned(),
            ));
        };

        if is_mainline && frame.moves.len() >= self.limits.max_plies_per_game {
            return ControlFlow::Break(self.fail(
                ErrorCode::PgnMalformed,
                Some(frame.pos.fullmoves().get()),
                Some(san_plus.to_string()),
                format!(
                    "game exceeds maximum supported ply count of {}",
                    self.limits.max_plies_per_game
                ),
            ));
        }

        let move_num = frame.pos.fullmoves().get();
        let mv = match san_plus.san.to_move(&frame.pos) {
            Ok(m) => m,
            Err(err) => {
                return ControlFlow::Break(self.fail(
                    ErrorCode::PgnIllegalMove,
                    Some(move_num),
                    Some(san_plus.to_string()),
                    format!("illegal move: {err}"),
                ));
            }
        };

        let color = match frame.pos.turn() {
            Color::White => MoveColor::White,
            Color::Black => MoveColor::Black,
        };
        let fen_before = canonical_fen(&frame.pos);
        let position_key = canonical_position_key(&frame.pos);
        let uci = UciMove::from_move(mv, CastlingMode::Standard).to_string();

        let prev_pos = frame.pos.clone();
        let canonical_san = SanPlus::from_move_and_play_unchecked(&mut frame.pos, mv).to_string();
        let (material_white, material_black) = material_points(&frame.pos);
        frame.prev_pos = Some(prev_pos);
        frame.ply_counter += 1;

        let leading_comment = if frame.moves.is_empty() && !is_mainline {
            frame.leading_comment.take()
        } else {
            None
        };

        frame.moves.push(ParsedMove {
            ply: frame.ply_counter,
            move_number: move_num,
            color,
            san: canonical_san,
            uci,
            fen_before,
            position_key,
            clock_after_ms: None,
            time_spent_ms: None,
            comment: None,
            nags: Vec::new(),
            foreign_eval: None,
            material_white,
            material_black,
            leading_comment,
            variations: Vec::new(),
        });

        ControlFlow::Continue(())
    }

    fn nag(&mut self, state: &mut Self::Movetext, nag: Nag) -> ControlFlow<Self::Output> {
        if let Some(frame) = state.frames.last_mut()
            && let Some(last_mv) = frame.moves.last_mut()
            && !last_mv.nags.contains(&nag.0)
        {
            last_mv.nags.push(nag.0);
        }
        ControlFlow::Continue(())
    }

    fn partial_comment(
        &mut self,
        state: &mut Self::Movetext,
        comment: RawComment<'_>,
    ) -> ControlFlow<Self::Output> {
        let cap = self.limits.max_comment_bytes.saturating_mul(4);
        let room = cap.saturating_sub(state.comment_accum.len());
        let slice = comment.as_bytes();
        let take = slice.len().min(room);
        state.comment_accum.extend_from_slice(&slice[..take]);
        ControlFlow::Continue(())
    }

    fn comment(
        &mut self,
        state: &mut Self::Movetext,
        comment: RawComment<'_>,
    ) -> ControlFlow<Self::Output> {
        if state.comment_accum.is_empty() {
            self.apply_comment(state, comment.as_bytes());
        } else {
            let mut full = std::mem::take(&mut state.comment_accum);
            let cap = self.limits.max_comment_bytes.saturating_mul(4);
            let room = cap.saturating_sub(full.len());
            let slice = comment.as_bytes();
            let take = slice.len().min(room);
            full.extend_from_slice(&slice[..take]);
            self.apply_comment(state, &full);
        }
        ControlFlow::Continue(())
    }

    fn begin_variation(&mut self, state: &mut Self::Movetext) -> ControlFlow<Self::Output, Skip> {
        // Depth 1 = first nested variation inside mainline (`state.frames.len()` == 1).
        if state.frames.len() > self.limits.max_variation_depth {
            let move_num = state.frames.last().map(|f| f.pos.fullmoves().get());
            return ControlFlow::Break(self.fail(
                ErrorCode::PgnMalformed,
                move_num,
                Some("(".to_owned()),
                format!(
                    "variation nesting depth exceeds maximum limit of {}",
                    self.limits.max_variation_depth
                ),
            ));
        }

        let Some(parent) = state.frames.last() else {
            return ControlFlow::Continue(Skip(true));
        };
        let branch_pos = parent
            .prev_pos
            .clone()
            .unwrap_or_else(|| parent.pos.clone());
        state.frames.push(VariationFrame {
            pos: branch_pos,
            moves: Vec::new(),
            leading_comment: None,
            prev_pos: None,
            ply_counter: 0,
        });
        ControlFlow::Continue(Skip(false))
    }

    fn end_variation(&mut self, state: &mut Self::Movetext) -> ControlFlow<Self::Output> {
        if state.frames.len() <= 1 {
            return ControlFlow::Break(self.fail(
                ErrorCode::PgnMalformed,
                state.frames.last().map(|f| f.pos.fullmoves().get()),
                Some(")".to_owned()),
                "unmatched closing variation parenthesis".to_owned(),
            ));
        }
        if let Some(finished) = state.frames.pop()
            && !finished.moves.is_empty()
            && let Some(parent) = state.frames.last_mut()
            && let Some(last_mv) = parent.moves.last_mut()
        {
            last_mv.variations.push(finished.moves);
        }
        ControlFlow::Continue(())
    }

    fn outcome(
        &mut self,
        state: &mut Self::Movetext,
        outcome: Outcome,
    ) -> ControlFlow<Self::Output> {
        // Only record the game termination when on the mainline, never inside a RAV.
        if state.frames.len() == 1 {
            state.mainline_outcome = Some(match outcome {
                Outcome::Known(shakmaty::KnownOutcome::Decisive {
                    winner: Color::White,
                }) => "1-0",
                Outcome::Known(shakmaty::KnownOutcome::Decisive {
                    winner: Color::Black,
                }) => "0-1",
                Outcome::Known(shakmaty::KnownOutcome::Draw) => "1/2-1/2",
                Outcome::Unknown => "*",
            });
        }
        ControlFlow::Continue(())
    }

    fn end_game(&mut self, mut state: Self::Movetext) -> Self::Output {
        if state.frames.len() > 1 {
            return self.fail(
                ErrorCode::PgnMalformed,
                state.frames.last().map(|f| f.pos.fullmoves().get()),
                Some("(".to_owned()),
                "unclosed variation parenthesis".to_owned(),
            );
        }

        let Some(root) = state.frames.pop() else {
            return self.fail(
                ErrorCode::PgnMalformed,
                None,
                None,
                "internal parser error: missing root frame".to_owned(),
            );
        };

        let find_tag = |name: &str| -> Option<&str> {
            state
                .tags
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        };

        let tag_result = find_tag("Result").map(str::trim);
        let result = match tag_result {
            Some("1-0") | Some("0-1") | Some("1/2-1/2") => normalize_result(tag_result).to_owned(),
            Some("½-½") => "1/2-1/2".to_owned(),
            Some("*") => state.mainline_outcome.unwrap_or("*").to_owned(),
            _ => state.mainline_outcome.unwrap_or("*").to_owned(),
        };

        let white = clean_tag_value(find_tag("White"));
        let black = clean_tag_value(find_tag("Black"));
        let white_elo = find_tag("WhiteElo").and_then(parse_elo);
        let black_elo = find_tag("BlackElo").and_then(parse_elo);

        let played_date = find_tag("Date")
            .and_then(parse_pgn_date)
            .or_else(|| find_tag("UTCDate").and_then(parse_pgn_date));
        let utc_time = find_tag("UTCTime").and_then(parse_utc_time);

        let termination = clean_tag_value(find_tag("Termination"));
        let site = clean_tag_value(find_tag("Site"));
        let link = clean_tag_value(find_tag("Link"));
        let platform = detect_platform(site.as_deref(), link.as_deref(), &state.tags);
        let site_link = link.or(site);

        let eco = clean_tag_value(find_tag("ECO"));
        let opening_name = clean_tag_value(find_tag("Opening"));

        let start_fen = canonical_fen(&state.start_pos);
        let uci_mainline: Vec<String> = root.moves.iter().map(|m| m.uci.clone()).collect();
        let ply_count = root.moves.len();

        let normalized_pgn = format_normalized_pgn(
            &state.tags,
            &result,
            root.leading_comment.as_deref(),
            &root.moves,
        );

        let hashes = compute_game_hashes(
            &start_fen,
            &uci_mainline,
            white.as_deref(),
            black.as_deref(),
            played_date.as_deref(),
            utc_time.as_deref(),
            &result,
            site_link.as_deref(),
            &normalized_pgn,
        );

        GameOutcome::Parsed(Box::new(ParsedGame {
            game_number: self.game_number,
            original_pgn: self.original_pgn.clone(),
            normalized_pgn,
            encoding: self.encoding,
            tags: state.tags,
            start_fen,
            white,
            black,
            white_elo,
            black_elo,
            played_date,
            utc_time,
            result,
            termination,
            platform,
            site_link,
            time_control: state.time_control.clone(),
            eco,
            opening_name,
            leading_comment: root.leading_comment,
            moves: root.moves,
            ply_count,
            hashes,
        }))
    }
}
