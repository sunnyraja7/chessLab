// SPDX-License-Identifier: GPL-3.0-or-later

//! PGN repertoire importer built on `pgn-reader` and `shakmaty`.
//!
//! Parses main lines and nested recursive variations (RAVs), normalizes every
//! node to its 4-field `position_key` so transpositions merge cleanly, reads
//! comments and NAGs (`$1` / `$3` for preferred moves), and recovers per game
//! when an individual game contains malformed tags, illegal moves, or
//! excessive nesting.

use std::io::Cursor;
use std::ops::ControlFlow;
use std::str;

use pgn_reader::reader::ReaderBuilder;
use pgn_reader::{Nag, RawComment, RawTag, SanPlus as PgnSanPlus, Skip, Visitor};
use rusqlite::Connection;
use shakmaty::uci::UciMove;
use shakmaty::{Chess, Position};

use super::{
    ColorSide, MoveUpsert, canonical_fen_of, get_repertoire, merge_notes, parse_position,
    position_key_of, upsert_repertoire_move_row,
};
use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult, ErrorCode};

/// Default maximum nesting depth for PGN recursive variations.
pub const DEFAULT_MAX_VARIATION_DEPTH: usize = 256;

/// Default maximum input size accepted for a single repertoire PGN import (10 MiB).
pub const DEFAULT_MAX_PGN_BYTES: usize = 10 * 1024 * 1024;

/// Maximum buffered comment size per comment node (64 KiB).
const MAX_COMMENT_BYTES: usize = 64 * 1024;

/// Options controlling repertoire PGN import.
#[derive(Debug, Clone)]
pub struct RepertoireImportOptions {
    /// Optional 0-based game index to import exclusively.
    pub game_index: Option<usize>,
    /// Optional owner tag name used to skip games belonging to the opposite color.
    pub owner_name_filter: Option<String>,
    /// When `true`, moves on the main line played by the repertoire owner default to preferred.
    pub mark_mainline_owner_preferred: bool,
    /// When `true`, moves carrying `$1` (`!`) or `$3` (`!!`) are marked preferred.
    pub mark_good_nags_preferred: bool,
    /// Maximum allowed RAV nesting depth.
    pub max_variation_depth: usize,
    /// Maximum allowed PGN payload size in bytes.
    pub max_pgn_bytes: usize,
}

impl Default for RepertoireImportOptions {
    fn default() -> Self {
        Self {
            game_index: None,
            owner_name_filter: None,
            mark_mainline_owner_preferred: true,
            mark_good_nags_preferred: true,
            max_variation_depth: DEFAULT_MAX_VARIATION_DEPTH,
            max_pgn_bytes: DEFAULT_MAX_PGN_BYTES,
        }
    }
}

/// Non-fatal per-game error encountered during repertoire PGN import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepertoireImportError {
    pub game_number: usize,
    pub reason: String,
}

/// Summary of a completed repertoire PGN import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepertoireImportReport {
    pub games_found: usize,
    pub games_imported: usize,
    pub games_skipped: usize,
    pub moves_processed: usize,
    pub errors: Vec<RepertoireImportError>,
}

#[derive(Debug, Clone)]
struct CollectedMove {
    position_key: String,
    fen: String,
    uci: String,
    san: String,
    is_preferred: bool,
    note: Option<String>,
}

#[derive(Debug, Clone)]
struct Frame {
    /// Position before the most recent move played in this frame (branch point for `(`).
    parent_pos: Chess,
    /// Current position after the most recent move played in this frame.
    current_pos: Chess,
    /// Index in `moves` of the last move played in this frame (for trailing comments/NAGs).
    last_move_idx: Option<usize>,
    is_mainline: bool,
}

struct RepertoireTags {
    white: Option<String>,
    black: Option<String>,
    fen: Option<String>,
    setup: Option<String>,
    variant: Option<String>,
}

impl RepertoireTags {
    fn empty() -> Self {
        Self {
            white: None,
            black: None,
            fen: None,
            setup: None,
            variant: None,
        }
    }
}

struct RepertoireMovetext {
    frames: Vec<Frame>,
    moves: Vec<CollectedMove>,
    pending_comment: String,
    error: Option<String>,
    skipped: bool,
}

struct GameOutcome {
    moves: Vec<CollectedMove>,
    error: Option<String>,
    skipped: bool,
}

struct RepertoireVisitor {
    repertoire_color: ColorSide,
    mark_mainline_owner_preferred: bool,
    mark_good_nags_preferred: bool,
    max_variation_depth: usize,
    owner_name_filter: Option<String>,
    target_game_index: Option<usize>,
    current_game_index: usize,
}

impl Visitor for RepertoireVisitor {
    type Tags = RepertoireTags;
    type Movetext = RepertoireMovetext;
    type Output = GameOutcome;

    fn begin_tags(&mut self) -> ControlFlow<Self::Output, Self::Tags> {
        ControlFlow::Continue(RepertoireTags::empty())
    }

    fn tag(
        &mut self,
        tags: &mut Self::Tags,
        name: &[u8],
        value: RawTag<'_>,
    ) -> ControlFlow<Self::Output> {
        let decoded = value.decode_utf8_lossy().trim().to_string();
        if name.eq_ignore_ascii_case(b"White") {
            tags.white = Some(decoded);
        } else if name.eq_ignore_ascii_case(b"Black") {
            tags.black = Some(decoded);
        } else if name.eq_ignore_ascii_case(b"FEN") {
            tags.fen = Some(decoded);
        } else if name.eq_ignore_ascii_case(b"SetUp") {
            tags.setup = Some(decoded);
        } else if name.eq_ignore_ascii_case(b"Variant") {
            tags.variant = Some(decoded);
        }
        ControlFlow::Continue(())
    }

    fn begin_movetext(&mut self, tags: Self::Tags) -> ControlFlow<Self::Output, Self::Movetext> {
        let idx = self.current_game_index;
        self.current_game_index = self.current_game_index.saturating_add(1);

        if let Some(target) = self.target_game_index
            && idx != target
        {
            return ControlFlow::Break(GameOutcome {
                moves: Vec::new(),
                error: None,
                skipped: true,
            });
        }

        if let Some(ref variant) = tags.variant {
            let trimmed = variant.trim();
            if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("standard") {
                return ControlFlow::Break(GameOutcome {
                    moves: Vec::new(),
                    error: Some(format!("Unsupported chess variant: {trimmed}")),
                    skipped: true,
                });
            }
        }

        if let Some(ref owner) = self.owner_name_filter {
            let owner_lower = owner.trim().to_ascii_lowercase();
            if !owner_lower.is_empty() {
                let white_match = tags
                    .white
                    .as_deref()
                    .is_some_and(|w| w.trim().to_ascii_lowercase() == owner_lower);
                let black_match = tags
                    .black
                    .as_deref()
                    .is_some_and(|b| b.trim().to_ascii_lowercase() == owner_lower);
                let matches_color = match self.repertoire_color {
                    ColorSide::White => white_match,
                    ColorSide::Black => black_match,
                };
                if !matches_color && (white_match || black_match) {
                    return ControlFlow::Break(GameOutcome {
                        moves: Vec::new(),
                        error: None,
                        skipped: true,
                    });
                }
            }
        }

        let start_pos = if let Some(ref fen) = tags.fen {
            let _ = &tags.setup;
            match parse_position(fen) {
                Ok(pos) => pos,
                Err(err) => {
                    return ControlFlow::Break(GameOutcome {
                        moves: Vec::new(),
                        error: Some(format!("Invalid starting FEN: {}", err.message)),
                        skipped: false,
                    });
                }
            }
        } else {
            Chess::default()
        };

        ControlFlow::Continue(RepertoireMovetext {
            frames: vec![Frame {
                parent_pos: start_pos.clone(),
                current_pos: start_pos,
                last_move_idx: None,
                is_mainline: true,
            }],
            moves: Vec::new(),
            pending_comment: String::new(),
            error: None,
            skipped: false,
        })
    }

    fn san(
        &mut self,
        movetext: &mut Self::Movetext,
        san_plus: PgnSanPlus,
    ) -> ControlFlow<Self::Output> {
        movetext.pending_comment.clear();
        let Some(frame) = movetext.frames.last_mut() else {
            return ControlFlow::Continue(());
        };

        let pos_before = frame.current_pos.clone();
        let mv = match san_plus.san.to_move(&pos_before) {
            Ok(mv) => mv,
            Err(err) => {
                movetext.error = Some(format!("Illegal move '{san_plus}': {err}"));
                return ControlFlow::Break(GameOutcome {
                    moves: Vec::new(),
                    error: movetext.error.clone(),
                    skipped: false,
                });
            }
        };

        let mover_color = ColorSide::from_shakmaty(pos_before.turn());
        let position_key = position_key_of(&pos_before);
        let fen = canonical_fen_of(&pos_before);
        let uci = UciMove::from_standard(mv).to_string();

        let mut pos_after = pos_before.clone();
        let canonical_san =
            PgnSanPlus::from_move_and_play_unchecked(&mut pos_after, mv).to_string();
        let is_preferred = self.mark_mainline_owner_preferred
            && frame.is_mainline
            && mover_color == self.repertoire_color;

        let idx = movetext.moves.len();
        movetext.moves.push(CollectedMove {
            position_key,
            fen,
            uci,
            san: canonical_san,
            is_preferred,
            note: None,
        });
        frame.parent_pos = pos_before;
        frame.current_pos = pos_after;
        frame.last_move_idx = Some(idx);

        ControlFlow::Continue(())
    }

    fn nag(&mut self, movetext: &mut Self::Movetext, nag: Nag) -> ControlFlow<Self::Output> {
        if self.mark_good_nags_preferred
            && (nag == Nag::GOOD_MOVE || nag == Nag::BRILLIANT_MOVE)
            && let Some(frame) = movetext.frames.last()
            && let Some(idx) = frame.last_move_idx
            && let Some(entry) = movetext.moves.get_mut(idx)
        {
            entry.is_preferred = true;
        }
        ControlFlow::Continue(())
    }

    fn partial_comment(
        &mut self,
        movetext: &mut Self::Movetext,
        comment: RawComment<'_>,
    ) -> ControlFlow<Self::Output> {
        let chunk = String::from_utf8_lossy(comment.as_bytes());
        let remaining = MAX_COMMENT_BYTES.saturating_sub(movetext.pending_comment.len());
        if remaining > 0 {
            let take = chunk.len().min(remaining);
            let mut end = take;
            while end > 0 && !chunk.is_char_boundary(end) {
                end -= 1;
            }
            movetext.pending_comment.push_str(&chunk[..end]);
        }
        ControlFlow::Continue(())
    }

    fn comment(
        &mut self,
        movetext: &mut Self::Movetext,
        comment: RawComment<'_>,
    ) -> ControlFlow<Self::Output> {
        let _ = self.partial_comment(movetext, comment);
        let full = std::mem::take(&mut movetext.pending_comment);
        let trimmed = full.trim();
        if !trimmed.is_empty()
            && let Some(frame) = movetext.frames.last()
            && let Some(idx) = frame.last_move_idx
            && let Some(entry) = movetext.moves.get_mut(idx)
        {
            entry.note = merge_notes(entry.note.as_deref(), Some(trimmed));
        }
        ControlFlow::Continue(())
    }

    fn begin_variation(
        &mut self,
        movetext: &mut Self::Movetext,
    ) -> ControlFlow<Self::Output, Skip> {
        movetext.pending_comment.clear();
        if movetext.frames.len() > self.max_variation_depth {
            movetext.error = Some(format!(
                "Variation nesting exceeded maximum depth of {}.",
                self.max_variation_depth
            ));
            return ControlFlow::Continue(Skip(true));
        }
        let Some(outer) = movetext.frames.last() else {
            return ControlFlow::Continue(Skip(true));
        };
        let branch_pos = outer.parent_pos.clone();
        movetext.frames.push(Frame {
            parent_pos: branch_pos.clone(),
            current_pos: branch_pos,
            last_move_idx: None,
            is_mainline: false,
        });
        ControlFlow::Continue(Skip(false))
    }

    fn end_variation(&mut self, movetext: &mut Self::Movetext) -> ControlFlow<Self::Output> {
        movetext.pending_comment.clear();
        // Never pop the root main-line frame, even on unmatched closing parentheses.
        if movetext.frames.len() > 1 {
            let _ = movetext.frames.pop();
        }
        ControlFlow::Continue(())
    }

    fn end_game(&mut self, movetext: Self::Movetext) -> Self::Output {
        GameOutcome {
            moves: movetext.moves,
            error: movetext.error,
            skipped: movetext.skipped,
        }
    }
}

/// Imports one or more repertoire games (with nested variations, comments, and NAGs)
/// into `repertoire_id` inside per-game transactions.
///
/// Transposing move orders automatically share the same 4-field `position_key`
/// rows for their continuation moves.
pub fn import_repertoire_pgn(
    conn: &mut Connection,
    repertoire_id: i64,
    pgn_text: &str,
    options: &RepertoireImportOptions,
) -> AppResult<RepertoireImportReport> {
    if pgn_text.len() > options.max_pgn_bytes {
        return Err(AppError::with_default_recovery(
            ErrorCode::InvalidInput,
            "Repertoire PGN exceeds the configured maximum size.",
            Some(format!(
                "bytes={} > max={}",
                pgn_text.len(),
                options.max_pgn_bytes
            )),
        ));
    }

    let repertoire = get_repertoire(conn, repertoire_id)?;
    let stripped = pgn_text.strip_prefix('\u{feff}').unwrap_or(pgn_text);

    let mut reader = ReaderBuilder::new(Cursor::new(stripped.as_bytes()))
        .set_supported_tag_line_length(4096)
        .set_supported_comment_length(MAX_COMMENT_BYTES)
        .finish();

    let mut visitor = RepertoireVisitor {
        repertoire_color: repertoire.color,
        mark_mainline_owner_preferred: options.mark_mainline_owner_preferred,
        mark_good_nags_preferred: options.mark_good_nags_preferred,
        max_variation_depth: options.max_variation_depth,
        owner_name_filter: options.owner_name_filter.clone(),
        target_game_index: options.game_index,
        current_game_index: 0,
    };

    let mut report = RepertoireImportReport {
        games_found: 0,
        games_imported: 0,
        games_skipped: 0,
        moves_processed: 0,
        errors: Vec::new(),
    };

    loop {
        match reader.read_game(&mut visitor) {
            Ok(Some(outcome)) => {
                report.games_found = report.games_found.saturating_add(1);
                let game_number = report.games_found;

                if let Some(reason) = outcome.error {
                    report.errors.push(RepertoireImportError {
                        game_number,
                        reason,
                    });
                    if outcome.skipped {
                        report.games_skipped = report.games_skipped.saturating_add(1);
                    }
                    continue;
                }

                if outcome.skipped {
                    report.games_skipped = report.games_skipped.saturating_add(1);
                    continue;
                }

                let tx = conn
                    .transaction()
                    .map_err(|err| map_rusqlite_error(err, "begin repertoire import tx"))?;
                for mv in &outcome.moves {
                    let _ = upsert_repertoire_move_row(
                        &tx,
                        repertoire_id,
                        &MoveUpsert {
                            position_key: &mv.position_key,
                            fen: &mv.fen,
                            uci: &mv.uci,
                            san: &mv.san,
                            is_preferred: mv.is_preferred,
                            note: mv.note.as_deref(),
                        },
                    )?;
                }
                tx.commit()
                    .map_err(|err| map_rusqlite_error(err, "commit repertoire import tx"))?;

                report.moves_processed = report.moves_processed.saturating_add(outcome.moves.len());
                report.games_imported = report.games_imported.saturating_add(1);
            }
            Ok(None) => break,
            Err(io_err) => {
                let game_number = report.games_found.saturating_add(1);
                report.errors.push(RepertoireImportError {
                    game_number,
                    reason: format!("PGN stream error: {io_err}"),
                });
                break;
            }
        }
    }

    Ok(report)
}
