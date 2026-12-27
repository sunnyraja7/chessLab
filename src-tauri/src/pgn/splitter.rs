// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded streaming PGN game splitter with unclosed-comment resynchronization.

use std::io::{BufRead, BufReader, Read};

use super::encoding::UTF8_BOM;
use super::types::ImportLimits;

/// One raw game chunk extracted from a PGN byte stream.
#[derive(Debug, Clone)]
pub(crate) struct SplitGame {
    pub game_number: usize,
    pub raw_bytes: Vec<u8>,
    pub exceeded_game_size: bool,
    pub had_unclosed_comment_resync: bool,
}

/// Error returned when a stream-level bound (`max_file_bytes`, `max_games_per_batch`, or I/O) triggers.
#[derive(Debug, Clone)]
pub(crate) enum SplitterLimitError {
    Io(String),
    MaxFileBytes { limit: usize },
    MaxGames { limit: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitPhase {
    Empty,
    InTags,
    AfterTagsBlank,
    InMovetext,
}

/// Streams individual PGN games from any `std::io::Read` while bounding memory
/// and recovering from unclosed `{ ... }` comments at `[Event "..."]` boundaries.
pub(crate) struct GameSplitter<R: Read> {
    reader: BufReader<R>,
    limits: ImportLimits,
    stream_started: bool,
    stream_had_bom: bool,
    bytes_read: usize,
    games_emitted: usize,
    eof: bool,
    pending_line: Option<Vec<u8>>,
    line_buf: Vec<u8>,
    limit_tripped: bool,
}

impl<R: Read> GameSplitter<R> {
    pub(crate) fn new(reader: R, limits: ImportLimits) -> Self {
        Self {
            reader: BufReader::with_capacity(16 * 1024, reader),
            limits,
            stream_started: false,
            stream_had_bom: false,
            bytes_read: 0,
            games_emitted: 0,
            eof: false,
            pending_line: None,
            line_buf: Vec::with_capacity(256),
            limit_tripped: false,
        }
    }

    pub(crate) const fn stream_had_bom(&self) -> bool {
        self.stream_had_bom
    }

    fn read_next_line(&mut self) -> Result<Option<Vec<u8>>, SplitterLimitError> {
        if let Some(line) = self.pending_line.take() {
            return Ok(Some(line));
        }
        if self.eof {
            return Ok(None);
        }

        // Read bounded line chunks so a single multi-gigabyte line without `\n` cannot OOM.
        let line_cap = self
            .limits
            .max_game_bytes
            .saturating_add(16)
            .min(self.limits.max_file_bytes.saturating_add(16));
        self.line_buf.clear();
        let mut read_any = false;
        loop {
            let available = self
                .reader
                .fill_buf()
                .map_err(|e| SplitterLimitError::Io(e.to_string()))?;
            if available.is_empty() {
                self.eof = true;
                break;
            }
            let newline_pos = available.iter().position(|&b| b == b'\n');
            let take = newline_pos.map_or(available.len(), |i| i + 1);
            let new_total = self.bytes_read.saturating_add(take);
            if new_total > self.limits.max_file_bytes {
                self.limit_tripped = true;
                return Err(SplitterLimitError::MaxFileBytes {
                    limit: self.limits.max_file_bytes,
                });
            }
            self.bytes_read = new_total;

            let room = line_cap.saturating_sub(self.line_buf.len());
            let copy_len = take.min(room);
            self.line_buf.extend_from_slice(&available[..copy_len]);
            self.reader.consume(take);
            read_any = true;

            if newline_pos.is_some() {
                break;
            }
            if self.line_buf.len() >= line_cap {
                // Drain remaining bytes of this oversized line up to `\n` without allocating.
                loop {
                    let tail = self
                        .reader
                        .fill_buf()
                        .map_err(|e| SplitterLimitError::Io(e.to_string()))?;
                    if tail.is_empty() {
                        self.eof = true;
                        break;
                    }
                    let nl = tail.iter().position(|&b| b == b'\n');
                    let skip = nl.map_or(tail.len(), |i| i + 1);
                    let updated = self.bytes_read.saturating_add(skip);
                    if updated > self.limits.max_file_bytes {
                        self.limit_tripped = true;
                        return Err(SplitterLimitError::MaxFileBytes {
                            limit: self.limits.max_file_bytes,
                        });
                    }
                    self.bytes_read = updated;
                    self.reader.consume(skip);
                    if nl.is_some() {
                        break;
                    }
                }
                break;
            }
        }

        if !read_any && self.line_buf.is_empty() {
            return Ok(None);
        }

        let mut out = std::mem::take(&mut self.line_buf);
        if !self.stream_started {
            self.stream_started = true;
            if out.starts_with(UTF8_BOM) {
                self.stream_had_bom = true;
                out.drain(0..UTF8_BOM.len());
            }
        }
        Ok(Some(out))
    }

    pub(crate) fn next_game(&mut self) -> Result<Option<SplitGame>, SplitterLimitError> {
        if self.limit_tripped {
            return Ok(None);
        }

        let mut raw_bytes: Vec<u8> = Vec::new();
        let mut phase = SplitPhase::Empty;
        let mut in_brace_comment = false;
        let mut exceeded_game_size = false;
        let mut had_unclosed_comment_resync = false;
        let mut saw_blank_in_comment = false;

        while let Some(line) = self.read_next_line()? {
            let trimmed = trim_ascii_whitespace(&line);
            let is_blank = trimmed.is_empty();
            let is_escape = trimmed.starts_with(b"%");
            let is_tag_line = is_pgn_tag_line(trimmed);
            let is_event_line = is_event_tag_line(trimmed);

            match phase {
                SplitPhase::Empty => {
                    if is_blank || is_escape {
                        continue;
                    }
                    if self.games_emitted >= self.limits.max_games_per_batch {
                        self.limit_tripped = true;
                        return Err(SplitterLimitError::MaxGames {
                            limit: self.limits.max_games_per_batch,
                        });
                    }
                    phase = if is_tag_line {
                        SplitPhase::InTags
                    } else {
                        SplitPhase::InMovetext
                    };
                    if phase == SplitPhase::InMovetext {
                        update_comment_state(trimmed, &mut in_brace_comment);
                    }
                    append_game_line(
                        &mut raw_bytes,
                        &line,
                        self.limits.max_game_bytes,
                        &mut exceeded_game_size,
                    );
                }
                SplitPhase::InTags => {
                    if is_blank {
                        phase = SplitPhase::AfterTagsBlank;
                        append_game_line(
                            &mut raw_bytes,
                            &line,
                            self.limits.max_game_bytes,
                            &mut exceeded_game_size,
                        );
                    } else if is_tag_line || is_escape {
                        append_game_line(
                            &mut raw_bytes,
                            &line,
                            self.limits.max_game_bytes,
                            &mut exceeded_game_size,
                        );
                    } else {
                        phase = SplitPhase::InMovetext;
                        update_comment_state(trimmed, &mut in_brace_comment);
                        append_game_line(
                            &mut raw_bytes,
                            &line,
                            self.limits.max_game_bytes,
                            &mut exceeded_game_size,
                        );
                    }
                }
                SplitPhase::AfterTagsBlank => {
                    if is_blank || is_escape {
                        append_game_line(
                            &mut raw_bytes,
                            &line,
                            self.limits.max_game_bytes,
                            &mut exceeded_game_size,
                        );
                    } else if is_tag_line {
                        // Previous game had only headers (no movetext) and a new game starts.
                        self.pending_line = Some(line);
                        break;
                    } else {
                        phase = SplitPhase::InMovetext;
                        update_comment_state(trimmed, &mut in_brace_comment);
                        append_game_line(
                            &mut raw_bytes,
                            &line,
                            self.limits.max_game_bytes,
                            &mut exceeded_game_size,
                        );
                    }
                }
                SplitPhase::InMovetext => {
                    if in_brace_comment {
                        if is_blank {
                            saw_blank_in_comment = true;
                            append_game_line(
                                &mut raw_bytes,
                                &line,
                                self.limits.max_game_bytes,
                                &mut exceeded_game_size,
                            );
                            continue;
                        }
                        if is_event_line || (saw_blank_in_comment && is_tag_line) {
                            // Recover from an unclosed `{` comment at the next game header.
                            had_unclosed_comment_resync = true;
                            self.pending_line = Some(line);
                            break;
                        }
                        saw_blank_in_comment = false;
                        update_comment_state(trimmed, &mut in_brace_comment);
                        append_game_line(
                            &mut raw_bytes,
                            &line,
                            self.limits.max_game_bytes,
                            &mut exceeded_game_size,
                        );
                    } else if is_tag_line {
                        // New game header begins outside of comments.
                        self.pending_line = Some(line);
                        break;
                    } else {
                        update_comment_state(trimmed, &mut in_brace_comment);
                        append_game_line(
                            &mut raw_bytes,
                            &line,
                            self.limits.max_game_bytes,
                            &mut exceeded_game_size,
                        );
                    }
                }
            }
        }

        if phase == SplitPhase::Empty {
            return Ok(None);
        }

        trim_trailing_blank_lines(&mut raw_bytes);
        self.games_emitted += 1;
        Ok(Some(SplitGame {
            game_number: self.games_emitted,
            raw_bytes,
            exceeded_game_size,
            had_unclosed_comment_resync,
        }))
    }
}

fn append_game_line(buf: &mut Vec<u8>, line: &[u8], max_game_bytes: usize, exceeded: &mut bool) {
    if *exceeded {
        return;
    }
    if buf.len().saturating_add(line.len()) > max_game_bytes {
        *exceeded = true;
        // Keep a bounded prefix for diagnostic display.
        let room = max_game_bytes.saturating_sub(buf.len());
        buf.extend_from_slice(&line[..room]);
        return;
    }
    buf.extend_from_slice(line);
}

fn trim_ascii_whitespace(mut bytes: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = bytes.split_first() {
        if first.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((&last, rest)) = bytes.split_last() {
        if last.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

/// Checks whether a trimmed line matches a PGN header tag pair `[Name "value"]`.
pub(crate) fn is_pgn_tag_line(trimmed: &[u8]) -> bool {
    if trimmed.len() < 6 || trimmed[0] != b'[' || trimmed[trimmed.len() - 1] != b']' {
        return false;
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let name_len = inner
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
        .count();
    if name_len == 0 || !inner[0].is_ascii_alphabetic() {
        return false;
    }
    let mut rest = &inner[name_len..];
    while let Some((&b, tail)) = rest.split_first() {
        if b == b' ' || b == b'\t' {
            rest = tail;
        } else {
            break;
        }
    }
    if !rest.starts_with(b"\"") {
        return false;
    }
    rest = &rest[1..];
    let mut escaped = false;
    let mut found_end = false;
    for (idx, &b) in rest.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            continue;
        }
        if b == b'"' {
            let tail = trim_ascii_whitespace(&rest[idx + 1..]);
            found_end = tail.is_empty();
            break;
        }
    }
    found_end
}

fn is_event_tag_line(trimmed: &[u8]) -> bool {
    if !is_pgn_tag_line(trimmed) {
        return false;
    }
    let rest = &trimmed[1..];
    rest.len() >= 6
        && rest[..5].eq_ignore_ascii_case(b"event")
        && (rest[5] == b' ' || rest[5] == b'\t' || rest[5] == b'"')
}

fn update_comment_state(line: &[u8], in_brace_comment: &mut bool) {
    for &b in line {
        if *in_brace_comment {
            if b == b'}' {
                *in_brace_comment = false;
            }
        } else {
            match b {
                b'{' => *in_brace_comment = true,
                // `;` starts a line comment when outside `{ ... }`.
                b';' => break,
                _ => {}
            }
        }
    }
}

/// Removes trailing inter-game blank lines while preserving the game's own bytes
/// (including CRLF/LF on its final content line).
fn trim_trailing_blank_lines(raw: &mut Vec<u8>) {
    loop {
        let len = raw.len();
        if len == 0 {
            break;
        }
        let line_end_no_nl = if raw.ends_with(b"\r\n") {
            len - 2
        } else if raw.ends_with(b"\n") {
            len - 1
        } else {
            break;
        };
        let prev_nl = raw[..line_end_no_nl]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |i| i + 1);
        let tail = &raw[prev_nl..line_end_no_nl];
        if tail.iter().all(|b| b.is_ascii_whitespace()) {
            raw.truncate(prev_nl);
        } else {
            break;
        }
    }
}
