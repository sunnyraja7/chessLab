// SPDX-License-Identifier: GPL-3.0-or-later

//! Personal opening repertoire management (`docs/SPEC.md` Part 3.8 F1).
//!
//! Stores separate White and Black repertoires keyed by canonical 4-field
//! `position_key` (pieces, side to move, castling rights, legal en passant
//! square; no move counters) so transpositions automatically join.

pub mod import;
pub mod stats;

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::time::SystemTime;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use shakmaty::fen::{Epd, Fen};
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Move, Position};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::format_utc_rfc3339;

pub use self::import::{
    DEFAULT_MAX_PGN_BYTES, DEFAULT_MAX_VARIATION_DEPTH, RepertoireImportError,
    RepertoireImportOptions, RepertoireImportReport, import_repertoire_pgn,
};
pub use self::stats::{
    DeviationBy, DeviationCount, GameRepertoireComparison, RepertoireLineStats, RepertoireStats,
    VariationCount, WEAK_LINE_MAX_SCORE_PCT, WEAK_LINE_MIN_GAMES, compare_game_with_repertoire,
    record_game_deviation, repertoire_stats, repertoire_stats_with_thresholds,
};

/// Standard chess starting FEN.
pub const STARTPOS_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// Repertoire owner side matching `repertoires.color` and `games.user_color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ColorSide {
    White,
    Black,
}

impl ColorSide {
    /// Returns the SQLite wire value (`"white"` or `"black"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::White => "white",
            Self::Black => "black",
        }
    }

    /// Parses `"white"` or `"black"` (case-insensitive).
    pub fn parse(raw: &str) -> AppResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "white" => Ok(Self::White),
            "black" => Ok(Self::Black),
            other => Err(AppError::invalid_input(
                "Color must be \"white\" or \"black\".",
                Some(format!("color={other}")),
            )),
        }
    }

    /// Converts from a `shakmaty::Color`.
    #[must_use]
    pub const fn from_shakmaty(color: Color) -> Self {
        match color {
            Color::White => Self::White,
            Color::Black => Self::Black,
        }
    }
}

/// A saved opening repertoire header row from `repertoires`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Repertoire {
    pub id: i64,
    pub name: String,
    pub color: ColorSide,
    pub created_at: String,
}

/// A single position-keyed repertoire move row from `repertoire_moves`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RepertoireMove {
    pub id: i64,
    pub repertoire_id: i64,
    pub position_key: String,
    pub fen: String,
    pub uci: String,
    pub san: String,
    pub is_preferred: bool,
    pub note: Option<String>,
}

/// Result of playing a move onto a repertoire tree, including the resulting position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PlayedRepertoireMove {
    pub mv: RepertoireMove,
    pub resulting_fen: String,
    pub resulting_position_key: String,
}

/// A cycle-safe expanded repertoire tree node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RepertoireTreeNode {
    pub position_key: String,
    pub fen: String,
    /// `true` when this position already appeared on the current ancestor path (transposition cycle).
    pub is_cycle: bool,
    pub edges: Vec<RepertoireTreeEdge>,
}

/// An outgoing repertoire move edge inside [`RepertoireTreeNode`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RepertoireTreeEdge {
    pub mv: RepertoireMove,
    pub child: RepertoireTreeNode,
}

/// Parses a standard chess FEN strictly using `shakmaty`.
pub fn parse_position(fen: &str) -> AppResult<Chess> {
    let parsed: Fen = fen.trim().parse().map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::InvalidFen,
            "The provided FEN string could not be parsed.",
            Some(format!("fen={fen}: {err}")),
        )
    })?;
    parsed
        .into_position::<Chess>(CastlingMode::Standard)
        .map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::InvalidFen,
                "The provided FEN position is illegal in standard chess.",
                Some(format!("fen={fen}: {err}")),
            )
        })
}

/// Computes the canonical 4-field transposition key (pieces, side, castling, legal EP square).
#[must_use]
pub fn position_key_of(pos: &Chess) -> String {
    Epd::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Formats a canonical 6-field FEN using legal en passant encoding.
#[must_use]
pub fn canonical_fen_of(pos: &Chess) -> String {
    Fen::from_position(pos, EnPassantMode::Legal).to_string()
}

/// Parses either a UCI move or a SAN move legally against `pos`.
pub fn parse_move_for_position(pos: &Chess, move_str: &str) -> AppResult<Move> {
    let trimmed = move_str.trim();
    if trimmed.is_empty() {
        return Err(AppError::with_default_recovery(
            ErrorCode::PgnIllegalMove,
            "Move cannot be empty.",
            None::<String>,
        ));
    }

    if let Ok(uci) = UciMove::from_str(trimmed)
        && let Ok(mv) = uci.to_move(pos)
    {
        return Ok(mv);
    }

    let san = SanPlus::from_ascii(trimmed.as_bytes()).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::PgnIllegalMove,
            "Move notation is neither valid UCI nor valid SAN.",
            Some(format!("move={trimmed}: {err}")),
        )
    })?;
    san.san.to_move(pos).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::PgnIllegalMove,
            "Move is illegal in the given position.",
            Some(format!("move={trimmed}: {err}")),
        )
    })
}

/// Creates a new White or Black repertoire.
pub fn create_repertoire(conn: &Connection, name: &str, color: ColorSide) -> AppResult<Repertoire> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input(
            "Repertoire name cannot be empty.",
            None::<String>,
        ));
    }
    let created_at = format_utc_rfc3339(SystemTime::now());
    conn.execute(
        "INSERT INTO repertoires (name, color, created_at) VALUES (?1, ?2, ?3);",
        params![trimmed, color.as_str(), &created_at],
    )
    .map_err(|err| map_rusqlite_error(err, "create repertoire"))?;
    let id = conn.last_insert_rowid();
    Ok(Repertoire {
        id,
        name: trimmed.to_string(),
        color,
        created_at,
    })
}

/// Fetches a single repertoire by ID.
pub fn get_repertoire(conn: &Connection, repertoire_id: i64) -> AppResult<Repertoire> {
    let row = conn
        .query_row(
            "SELECT id, name, color, created_at FROM repertoires WHERE id = ?1;",
            params![repertoire_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "get repertoire"))?
        .ok_or_else(|| {
            AppError::not_found(
                "Repertoire not found.",
                Some(format!("repertoire_id={repertoire_id}")),
            )
        })?;
    Ok(Repertoire {
        id: row.0,
        name: row.1,
        color: ColorSide::parse(&row.2)?,
        created_at: row.3,
    })
}

/// Lists repertoires, optionally filtered to one color, ordered by creation time and ID.
pub fn list_repertoires(conn: &Connection, color: Option<ColorSide>) -> AppResult<Vec<Repertoire>> {
    let raw_rows: Vec<(i64, String, String, String)> = match color {
        Some(c) => {
            let mut stmt = conn
                .prepare(
                    "SELECT id, name, color, created_at FROM repertoires \
                     WHERE color = ?1 ORDER BY created_at ASC, id ASC;",
                )
                .map_err(|err| map_rusqlite_error(err, "prepare list repertoires by color"))?;
            let iter = stmt
                .query_map(params![c.as_str()], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .map_err(|err| map_rusqlite_error(err, "query list repertoires by color"))?;
            iter.collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read repertoire row"))?
        }
        None => {
            let mut stmt = conn
                .prepare(
                    "SELECT id, name, color, created_at FROM repertoires \
                     ORDER BY color ASC, created_at ASC, id ASC;",
                )
                .map_err(|err| map_rusqlite_error(err, "prepare list repertoires"))?;
            let iter = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .map_err(|err| map_rusqlite_error(err, "query list repertoires"))?;
            iter.collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read repertoire row"))?
        }
    };

    raw_rows
        .into_iter()
        .map(|(id, name, color_str, created_at)| {
            Ok(Repertoire {
                id,
                name,
                color: ColorSide::parse(&color_str)?,
                created_at,
            })
        })
        .collect()
}

/// Renames an existing repertoire.
pub fn rename_repertoire(conn: &Connection, repertoire_id: i64, new_name: &str) -> AppResult<()> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input(
            "Repertoire name cannot be empty.",
            None::<String>,
        ));
    }
    let changed = conn
        .execute(
            "UPDATE repertoires SET name = ?1 WHERE id = ?2;",
            params![trimmed, repertoire_id],
        )
        .map_err(|err| map_rusqlite_error(err, "rename repertoire"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Repertoire not found.",
            Some(format!("repertoire_id={repertoire_id}")),
        ));
    }
    Ok(())
}

/// Deletes a repertoire and cascades its `repertoire_moves`.
pub fn delete_repertoire(conn: &Connection, repertoire_id: i64) -> AppResult<()> {
    let changed = conn
        .execute(
            "DELETE FROM repertoires WHERE id = ?1;",
            params![repertoire_id],
        )
        .map_err(|err| map_rusqlite_error(err, "delete repertoire"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Repertoire not found.",
            Some(format!("repertoire_id={repertoire_id}")),
        ));
    }
    Ok(())
}

pub(crate) struct MoveUpsert<'a> {
    pub position_key: &'a str,
    pub fen: &'a str,
    pub uci: &'a str,
    pub san: &'a str,
    pub is_preferred: bool,
    pub note: Option<&'a str>,
}

/// Upserts a validated repertoire move row keyed by `(repertoire_id, position_key, uci)`.
///
/// On conflict: preserves `is_preferred = 1` if either existing or incoming is preferred,
/// and merges distinct non-empty notes without duplicating text.
pub(crate) fn upsert_repertoire_move_row(
    conn: &Connection,
    repertoire_id: i64,
    entry: &MoveUpsert<'_>,
) -> AppResult<RepertoireMove> {
    let cleaned_note = entry.note.map(str::trim).filter(|s| !s.is_empty());

    let existing: Option<(i64, i64, Option<String>)> = conn
        .query_row(
            "SELECT id, is_preferred, note FROM repertoire_moves \
             WHERE repertoire_id = ?1 AND position_key = ?2 AND uci = ?3;",
            params![repertoire_id, entry.position_key, entry.uci],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "query existing repertoire move"))?;

    if let Some((id, old_pref, old_note)) = existing {
        let merged_pref = (old_pref != 0) || entry.is_preferred;
        let merged_note = merge_notes(old_note.as_deref(), cleaned_note);
        conn.execute(
            "UPDATE repertoire_moves \
             SET fen = ?1, san = ?2, is_preferred = ?3, note = ?4 \
             WHERE id = ?5;",
            params![
                entry.fen,
                entry.san,
                i64::from(merged_pref),
                merged_note.as_deref(),
                id
            ],
        )
        .map_err(|err| map_rusqlite_error(err, "update existing repertoire move"))?;
        Ok(RepertoireMove {
            id,
            repertoire_id,
            position_key: entry.position_key.to_string(),
            fen: entry.fen.to_string(),
            uci: entry.uci.to_string(),
            san: entry.san.to_string(),
            is_preferred: merged_pref,
            note: merged_note,
        })
    } else {
        conn.execute(
            "INSERT INTO repertoire_moves \
             (repertoire_id, position_key, fen, uci, san, is_preferred, note) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7);",
            params![
                repertoire_id,
                entry.position_key,
                entry.fen,
                entry.uci,
                entry.san,
                i64::from(entry.is_preferred),
                cleaned_note,
            ],
        )
        .map_err(|err| map_rusqlite_error(err, "insert repertoire move"))?;
        let id = conn.last_insert_rowid();
        Ok(RepertoireMove {
            id,
            repertoire_id,
            position_key: entry.position_key.to_string(),
            fen: entry.fen.to_string(),
            uci: entry.uci.to_string(),
            san: entry.san.to_string(),
            is_preferred: entry.is_preferred,
            note: cleaned_note.map(ToString::to_string),
        })
    }
}

pub(crate) fn merge_notes(existing: Option<&str>, incoming: Option<&str>) -> Option<String> {
    let old_clean = existing.map(str::trim).filter(|s| !s.is_empty());
    let new_clean = incoming.map(str::trim).filter(|s| !s.is_empty());
    match (old_clean, new_clean) {
        (None, None) => None,
        (Some(o), None) => Some(o.to_string()),
        (None, Some(n)) => Some(n.to_string()),
        (Some(o), Some(n)) => {
            if o.lines().any(|line| line.trim() == n) || o.contains(n) {
                Some(o.to_string())
            } else if n.contains(o) {
                Some(n.to_string())
            } else {
                Some(format!("{o}\n{n}"))
            }
        }
    }
}

/// Validates and adds (or updates) a move on the repertoire tree from `fen_before`.
///
/// Accepts either UCI or SAN move notation. Nodes are keyed by the 4-field
/// `position_key` of `fen_before` so transpositions naturally join.
pub fn play_repertoire_move(
    conn: &Connection,
    repertoire_id: i64,
    fen_before: &str,
    move_str: &str,
    is_preferred: bool,
    note: Option<&str>,
) -> AppResult<PlayedRepertoireMove> {
    let _ = get_repertoire(conn, repertoire_id)?;
    let pos = parse_position(fen_before)?;
    let mv = parse_move_for_position(&pos, move_str)?;
    let position_key = position_key_of(&pos);
    let canonical_fen = canonical_fen_of(&pos);
    let uci = UciMove::from_standard(mv).to_string();

    let mut next_pos = pos;
    let san = SanPlus::from_move_and_play_unchecked(&mut next_pos, mv).to_string();
    let resulting_fen = canonical_fen_of(&next_pos);
    let resulting_position_key = position_key_of(&next_pos);

    let saved = upsert_repertoire_move_row(
        conn,
        repertoire_id,
        &MoveUpsert {
            position_key: &position_key,
            fen: &canonical_fen,
            uci: &uci,
            san: &san,
            is_preferred,
            note,
        },
    )?;

    Ok(PlayedRepertoireMove {
        mv: saved,
        resulting_fen,
        resulting_position_key,
    })
}

/// Marks or unmarks a repertoire move as preferred.
pub fn set_move_preferred(conn: &Connection, move_id: i64, is_preferred: bool) -> AppResult<()> {
    let changed = conn
        .execute(
            "UPDATE repertoire_moves SET is_preferred = ?1 WHERE id = ?2;",
            params![i64::from(is_preferred), move_id],
        )
        .map_err(|err| map_rusqlite_error(err, "update repertoire move preferred flag"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Repertoire move not found.",
            Some(format!("move_id={move_id}")),
        ));
    }
    Ok(())
}

/// Replaces or clears the annotation note stored on a repertoire move.
pub fn set_move_note(conn: &Connection, move_id: i64, note: Option<&str>) -> AppResult<()> {
    let cleaned = note.map(str::trim).filter(|s| !s.is_empty());
    let changed = conn
        .execute(
            "UPDATE repertoire_moves SET note = ?1 WHERE id = ?2;",
            params![cleaned, move_id],
        )
        .map_err(|err| map_rusqlite_error(err, "update repertoire move note"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Repertoire move not found.",
            Some(format!("move_id={move_id}")),
        ));
    }
    Ok(())
}

/// Deletes a single repertoire move edge by ID.
pub fn delete_repertoire_move(conn: &Connection, move_id: i64) -> AppResult<()> {
    let changed = conn
        .execute(
            "DELETE FROM repertoire_moves WHERE id = ?1;",
            params![move_id],
        )
        .map_err(|err| map_rusqlite_error(err, "delete repertoire move"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Repertoire move not found.",
            Some(format!("move_id={move_id}")),
        ));
    }
    Ok(())
}

/// Returns all repertoire moves stored for a given 4-field `position_key`.
///
/// Preferred moves appear first, followed by alphabetical SAN order.
pub fn get_moves_at_position(
    conn: &Connection,
    repertoire_id: i64,
    position_key: &str,
) -> AppResult<Vec<RepertoireMove>> {
    let mut stmt = conn
        .prepare(
            "SELECT id, repertoire_id, position_key, fen, uci, san, is_preferred, note \
             FROM repertoire_moves \
             WHERE repertoire_id = ?1 AND position_key = ?2 \
             ORDER BY is_preferred DESC, san ASC, uci ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare repertoire moves lookup"))?;
    let rows = stmt
        .query_map(params![repertoire_id, position_key.trim()], |r| {
            Ok(RepertoireMove {
                id: r.get(0)?,
                repertoire_id: r.get(1)?,
                position_key: r.get(2)?,
                fen: r.get(3)?,
                uci: r.get(4)?,
                san: r.get(5)?,
                is_preferred: r.get::<_, i64>(6)? != 0,
                note: r.get(7)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query repertoire moves lookup"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read repertoire move row"))?;
    Ok(rows)
}

/// Loads all moves belonging to `repertoire_id` grouped by 4-field `position_key`.
pub(crate) fn load_repertoire_map(
    conn: &Connection,
    repertoire_id: i64,
) -> AppResult<HashMap<String, Vec<RepertoireMove>>> {
    let mut stmt = conn
        .prepare(
            "SELECT id, repertoire_id, position_key, fen, uci, san, is_preferred, note \
             FROM repertoire_moves \
             WHERE repertoire_id = ?1 \
             ORDER BY position_key ASC, is_preferred DESC, san ASC, uci ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare load repertoire map"))?;
    let rows = stmt
        .query_map(params![repertoire_id], |r| {
            Ok(RepertoireMove {
                id: r.get(0)?,
                repertoire_id: r.get(1)?,
                position_key: r.get(2)?,
                fen: r.get(3)?,
                uci: r.get(4)?,
                san: r.get(5)?,
                is_preferred: r.get::<_, i64>(6)? != 0,
                note: r.get(7)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query load repertoire map"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read repertoire map row"))?;

    let mut map: HashMap<String, Vec<RepertoireMove>> = HashMap::new();
    for mv in rows {
        map.entry(mv.position_key.clone()).or_default().push(mv);
    }
    Ok(map)
}

/// Expands the repertoire graph starting from `root_fen` up to `max_depth` plies.
///
/// Tracks visited `position_key`s along each DFS path so transposition cycles
/// never cause infinite recursion, while diamond transpositions still appear
/// under every move order that reaches them.
pub fn get_repertoire_tree(
    conn: &Connection,
    repertoire_id: i64,
    root_fen: &str,
    max_depth: usize,
) -> AppResult<RepertoireTreeNode> {
    let _ = get_repertoire(conn, repertoire_id)?;
    let root_pos = parse_position(root_fen)?;
    let map = load_repertoire_map(conn, repertoire_id)?;
    let mut active_path = HashSet::new();
    Ok(expand_tree_node(
        &root_pos,
        &map,
        max_depth,
        &mut active_path,
    ))
}

fn expand_tree_node(
    pos: &Chess,
    map: &HashMap<String, Vec<RepertoireMove>>,
    remaining_depth: usize,
    active_path: &mut HashSet<String>,
) -> RepertoireTreeNode {
    let key = position_key_of(pos);
    let fen = canonical_fen_of(pos);
    if !active_path.insert(key.clone()) {
        return RepertoireTreeNode {
            position_key: key,
            fen,
            is_cycle: true,
            edges: Vec::new(),
        };
    }

    let mut edges = Vec::new();
    if remaining_depth > 0
        && let Some(moves) = map.get(&key)
    {
        for mv in moves {
            if let Ok(uci) = UciMove::from_str(&mv.uci)
                && let Ok(legal_mv) = uci.to_move(pos)
            {
                let mut next_pos = pos.clone();
                next_pos.play_unchecked(legal_mv);
                let child = expand_tree_node(&next_pos, map, remaining_depth - 1, active_path);
                edges.push(RepertoireTreeEdge {
                    mv: mv.clone(),
                    child,
                });
            }
        }
    }

    active_path.remove(&key);
    RepertoireTreeNode {
        position_key: key,
        fen,
        is_cycle: false,
        edges,
    }
}
