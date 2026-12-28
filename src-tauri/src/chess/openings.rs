// SPDX-License-Identifier: GPL-3.0-or-later

//! CC0 `lichess-org/chess-openings` loader and transposition-aware lookup.
//!
//! Reads `{a,b,c,d,e}.tsv` (`eco\tname\tpgn`), validates every move with `shakmaty`,
//! indexes entries by canonical 4-field `position_key`, and reports the deepest
//! matching ECO code and opening name along a move sequence (`docs/SPEC.md` Part 6.2).

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use shakmaty::{Chess, Move};
use ts_rs::TS;

use super::error::ChessError;
use super::fen::position_key;
use super::position::{apply_move, parse_san_move, parse_uci_move};

/// Standard ECO volume filenames bundled in `src-tauri/resources/openings/`.
pub const OPENING_TSV_FILES: [&str; 5] = ["a.tsv", "b.tsv", "c.tsv", "d.tsv", "e.tsv"];

/// Single indexed opening line from the ECO TSV dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpeningEntry {
    pub eco: String,
    pub name: String,
    pub pgn: String,
    pub ply_count: usize,
    pub position_key: String,
}

/// Deepest matching opening found along a game's move sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct OpeningMatch {
    pub eco: String,
    pub name: String,
    pub ply: usize,
    pub position_key: String,
}

/// Position-keyed lookup table built from `lichess-org/chess-openings` TSV files.
#[derive(Debug, Clone, Default)]
pub struct OpeningBook {
    entries: HashMap<String, OpeningEntry>,
    rows_loaded: usize,
}

impl OpeningBook {
    /// Loads `a.tsv` through `e.tsv` from `dir` in deterministic order.
    pub fn from_dir(dir: &Path) -> Result<Self, ChessError> {
        let mut owned: Vec<(String, String)> = Vec::with_capacity(OPENING_TSV_FILES.len());
        for filename in OPENING_TSV_FILES {
            let path = dir.join(filename);
            let content = fs::read_to_string(&path).map_err(|err| ChessError::OpeningBookIo {
                path: path.display().to_string(),
                reason: err.to_string(),
            })?;
            owned.push((filename.to_string(), content));
        }
        let borrowed: Vec<(&str, &str)> = owned
            .iter()
            .map(|(name, content)| (name.as_str(), content.as_str()))
            .collect();
        Self::from_tsv_sources(&borrowed)
    }

    /// Parses one or more `(label, tsv_content)` sources into an `OpeningBook`.
    ///
    /// If two entries transpose to the same canonical `position_key`, the first
    /// entry encountered in source order is retained for deterministic naming.
    pub fn from_tsv_sources(sources: &[(&str, &str)]) -> Result<Self, ChessError> {
        let mut entries: HashMap<String, OpeningEntry> = HashMap::new();
        let mut rows_loaded = 0usize;

        for (label, content) in sources {
            let stripped = content.strip_prefix('\u{feff}').unwrap_or(content);
            for (idx, raw_line) in stripped.lines().enumerate() {
                let line_num = idx + 1;
                let line = raw_line.trim_end_matches('\r');
                if line.trim().is_empty() {
                    continue;
                }
                if idx == 0 && line == "eco\tname\tpgn" {
                    continue;
                }

                let mut cols = line.split('\t');
                let (Some(eco), Some(name), Some(pgn), None) =
                    (cols.next(), cols.next(), cols.next(), cols.next())
                else {
                    return Err(ChessError::OpeningBookFormat {
                        file: (*label).to_string(),
                        line: line_num,
                        reason: "expected exactly 3 tab-separated columns (eco, name, pgn)"
                            .to_string(),
                    });
                };

                let eco = eco.trim();
                let name = name.trim();
                let pgn = pgn.trim();
                if eco.is_empty() || name.is_empty() || pgn.is_empty() {
                    return Err(ChessError::OpeningBookFormat {
                        file: (*label).to_string(),
                        line: line_num,
                        reason: "eco, name, and pgn columns must be non-empty".to_string(),
                    });
                }

                let (pos, ply_count) =
                    replay_tsv_pgn(pgn).map_err(|reason| ChessError::OpeningBookFormat {
                        file: (*label).to_string(),
                        line: line_num,
                        reason,
                    })?;

                let key = position_key(&pos);
                rows_loaded += 1;
                entries.entry(key.clone()).or_insert_with(|| OpeningEntry {
                    eco: eco.to_string(),
                    name: name.to_string(),
                    pgn: pgn.to_string(),
                    ply_count,
                    position_key: key,
                });
            }
        }

        Ok(Self {
            entries,
            rows_loaded,
        })
    }

    /// Number of unique canonical positions indexed in the book.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true if no opening positions are indexed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Total number of TSV rows parsed (including rows that transpose to an existing key).
    #[must_use]
    pub fn rows_loaded(&self) -> usize {
        self.rows_loaded
    }

    /// Looks up an opening entry by canonical 4-field `position_key`.
    #[must_use]
    pub fn get(&self, position_key: &str) -> Option<&OpeningEntry> {
        self.entries.get(position_key)
    }

    /// Looks up an opening entry directly for a chess position.
    #[must_use]
    pub fn lookup_position(&self, pos: &Chess) -> Option<&OpeningEntry> {
        self.entries.get(&position_key(pos))
    }

    /// Returns the deepest opening match across an iterator of `(ply, position)` pairs.
    #[must_use]
    pub fn deepest_match_positions<'a>(
        &self,
        positions: impl IntoIterator<Item = (usize, &'a Chess)>,
    ) -> Option<OpeningMatch> {
        let mut best: Option<OpeningMatch> = None;
        for (ply, pos) in positions {
            let key = position_key(pos);
            if let Some(entry) = self.entries.get(&key) {
                let should_replace = best.as_ref().is_none_or(|prev| ply >= prev.ply);
                if should_replace {
                    best = Some(OpeningMatch {
                        eco: entry.eco.clone(),
                        name: entry.name.clone(),
                        ply,
                        position_key: key,
                    });
                }
            }
        }
        best
    }

    /// Replays validated `Move` values from `start` and returns the deepest book hit.
    pub fn deepest_match_moves(
        &self,
        start: &Chess,
        moves: &[Move],
    ) -> Result<Option<OpeningMatch>, ChessError> {
        let mut pos = start.clone();
        let mut best = self.match_at_ply(&pos, 0);

        for (idx, &m) in moves.iter().enumerate() {
            pos = apply_move(&pos, m)?;
            if let Some(found) = self.match_at_ply(&pos, idx + 1) {
                best = Some(found);
            }
        }

        Ok(best)
    }

    /// Replays UCI move strings from `start` and returns the deepest book hit.
    pub fn deepest_match_uci(
        &self,
        start: &Chess,
        moves_uci: &[&str],
    ) -> Result<Option<OpeningMatch>, ChessError> {
        let mut pos = start.clone();
        let mut best = self.match_at_ply(&pos, 0);

        for (idx, uci) in moves_uci.iter().enumerate() {
            let m = parse_uci_move(&pos, uci)?;
            pos = apply_move(&pos, m)?;
            if let Some(found) = self.match_at_ply(&pos, idx + 1) {
                best = Some(found);
            }
        }

        Ok(best)
    }

    /// Replays SAN move strings from `start` and returns the deepest book hit.
    pub fn deepest_match_san(
        &self,
        start: &Chess,
        moves_san: &[&str],
    ) -> Result<Option<OpeningMatch>, ChessError> {
        let mut pos = start.clone();
        let mut best = self.match_at_ply(&pos, 0);

        for (idx, san) in moves_san.iter().enumerate() {
            let m = parse_san_move(&pos, san)?;
            pos = apply_move(&pos, m)?;
            if let Some(found) = self.match_at_ply(&pos, idx + 1) {
                best = Some(found);
            }
        }

        Ok(best)
    }

    fn match_at_ply(&self, pos: &Chess, ply: usize) -> Option<OpeningMatch> {
        let key = position_key(pos);
        self.entries.get(&key).map(|entry| OpeningMatch {
            eco: entry.eco.clone(),
            name: entry.name.clone(),
            ply,
            position_key: key,
        })
    }
}

fn replay_tsv_pgn(pgn: &str) -> Result<(Chess, usize), String> {
    let mut pos = Chess::default();
    let mut ply_count = 0usize;

    for token in pgn.split_whitespace() {
        if is_move_number_token(token) {
            continue;
        }
        let m = parse_san_move(&pos, token).map_err(|err| format!("token '{token}': {err}"))?;
        pos = apply_move(&pos, m).map_err(|err| format!("token '{token}': {err}"))?;
        ply_count += 1;
    }

    if ply_count == 0 {
        return Err("opening line contains no moves".to_string());
    }

    Ok((pos, ply_count))
}

fn is_move_number_token(token: &str) -> bool {
    let Some(dot_pos) = token.find('.') else {
        return false;
    };
    if dot_pos == 0 {
        return false;
    }
    let (digits, dots) = token.split_at(dot_pos);
    digits.bytes().all(|b| b.is_ascii_digit()) && dots.bytes().all(|b| b == b'.')
}
