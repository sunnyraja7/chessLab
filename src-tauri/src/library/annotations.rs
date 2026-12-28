// SPDX-License-Identifier: GPL-3.0-or-later

//! Full CRUD for notes (A), bookmarks (B), `shakmaty`-validated user variations (M),
//! journal entries (E), player identities (Part 3.1), and `game_tags`.

use std::time::SystemTime;

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::chess::{apply_uci, parse_fen_strict, validate_fen};
use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::format_utc_rfc3339;

use super::query::escape_like_literal;

/// Move or position note (`notes` table, Feature A).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Note {
    pub id: i64,
    pub game_id: Option<i64>,
    pub ply: Option<i64>,
    pub fen: Option<String>,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Critical position bookmark (`bookmarks` table, Feature B).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Bookmark {
    pub id: i64,
    pub game_id: Option<i64>,
    pub ply: Option<i64>,
    pub fen: String,
    pub title: Option<String>,
    pub created_at: String,
}

/// Origin of a saved custom variation (`user_variations.origin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum VariationOrigin {
    User,
    Engine,
}

impl VariationOrigin {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Engine => "engine",
        }
    }

    pub fn from_db_str(raw: &str) -> AppResult<Self> {
        match raw {
            "user" => Ok(Self::User),
            "engine" => Ok(Self::Engine),
            other => Err(AppError::internal(
                "Stored variation origin is invalid.",
                Some(format!("origin={other:?}")),
            )),
        }
    }
}

/// Saved custom user or engine variation (`user_variations` table, Feature M).
///
/// `moves_uci` is stored in SQLite as a canonical JSON array of lowercase UCI strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UserVariation {
    pub id: i64,
    pub game_id: i64,
    pub from_ply: i64,
    pub moves_uci: Vec<String>,
    pub comment: Option<String>,
    pub origin: VariationOrigin,
    pub created_at: String,
}

/// Chess journal entry (`journal_entries` table, Feature E).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct JournalEntry {
    pub id: i64,
    pub game_id: Option<i64>,
    pub body: String,
    pub created_at: String,
}

/// Owner platform identity (`identities` table, Part 3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Identity {
    pub id: i64,
    pub platform: String,
    pub username: String,
}

/// Key/value metadata tag attached to a game (`game_tags` table).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GameTag {
    pub game_id: i64,
    pub name: String,
    pub value: String,
}

fn require_non_empty_trimmed(raw: &str, field: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input(
            format!("{field} cannot be empty."),
            None::<String>,
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_optional_fen(fen: Option<&str>) -> AppResult<Option<String>> {
    match fen.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(raw) => {
            validate_fen(raw).map_err(|err| {
                AppError::with_default_recovery(
                    ErrorCode::InvalidFen,
                    "The supplied FEN position is invalid.",
                    Some(err.to_string()),
                )
            })?;
            Ok(Some(raw.to_string()))
        }
    }
}

fn validate_optional_ply(ply: Option<i64>) -> AppResult<()> {
    if let Some(p) = ply
        && p < 0
    {
        return Err(AppError::invalid_input(
            "Move ply cannot be negative.",
            Some(format!("ply={p}")),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Notes (Feature A)
// ---------------------------------------------------------------------------

pub fn create_note(
    conn: &Connection,
    game_id: Option<i64>,
    ply: Option<i64>,
    fen: Option<&str>,
    body: &str,
    now: SystemTime,
) -> AppResult<Note> {
    let clean_body = require_non_empty_trimmed(body, "Note body")?;
    validate_optional_ply(ply)?;
    let clean_fen = validate_optional_fen(fen)?;
    let ts = format_utc_rfc3339(now);

    conn.execute(
        "INSERT INTO notes (game_id, ply, fen, body, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?5);",
        params![game_id, ply, clean_fen, clean_body, ts],
    )
    .map_err(|err| map_rusqlite_error(err, "create note"))?;
    let id = conn.last_insert_rowid();

    Ok(Note {
        id,
        game_id,
        ply,
        fen: clean_fen,
        body: clean_body,
        created_at: ts.clone(),
        updated_at: ts,
    })
}

pub fn get_note(conn: &Connection, id: i64) -> AppResult<Note> {
    conn.query_row(
        "SELECT id, game_id, ply, fen, body, created_at, updated_at FROM notes WHERE id = ?1;",
        params![id],
        |r| {
            Ok(Note {
                id: r.get(0)?,
                game_id: r.get(1)?,
                ply: r.get(2)?,
                fen: r.get(3)?,
                body: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        },
    )
    .optional()
    .map_err(|err| map_rusqlite_error(err, "get note"))?
    .ok_or_else(|| AppError::not_found("Note not found.", Some(format!("note_id={id}"))))
}

pub fn list_notes(
    conn: &Connection,
    game_id: Option<i64>,
    fen: Option<&str>,
) -> AppResult<Vec<Note>> {
    let mut clauses = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    if let Some(gid) = game_id {
        params.push(Value::Integer(gid));
        clauses.push(format!("game_id = ?{}", params.len()));
    }
    if let Some(raw_fen) = fen.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(Value::Text(raw_fen.to_string()));
        clauses.push(format!("fen = ?{}", params.len()));
    }

    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT id, game_id, ply, fen, body, created_at, updated_at \
         FROM notes{where_sql} ORDER BY COALESCE(ply, 0) ASC, id ASC;"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| map_rusqlite_error(err, "prepare list notes"))?;
    let rows = stmt
        .query_map(params_from_iter(params.iter()), |r| {
            Ok(Note {
                id: r.get(0)?,
                game_id: r.get(1)?,
                ply: r.get(2)?,
                fen: r.get(3)?,
                body: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query notes"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read note row"))?;
    Ok(rows)
}

pub fn update_note(conn: &Connection, id: i64, body: &str, now: SystemTime) -> AppResult<Note> {
    let clean_body = require_non_empty_trimmed(body, "Note body")?;
    let ts = format_utc_rfc3339(now);
    let changed = conn
        .execute(
            "UPDATE notes SET body = ?1, updated_at = ?2 WHERE id = ?3;",
            params![clean_body, ts, id],
        )
        .map_err(|err| map_rusqlite_error(err, "update note"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Note not found.",
            Some(format!("note_id={id}")),
        ));
    }
    get_note(conn, id)
}

pub fn delete_note(conn: &Connection, id: i64) -> AppResult<()> {
    let changed = conn
        .execute("DELETE FROM notes WHERE id = ?1;", params![id])
        .map_err(|err| map_rusqlite_error(err, "delete note"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Note not found.",
            Some(format!("note_id={id}")),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Bookmarks (Feature B)
// ---------------------------------------------------------------------------

pub fn create_bookmark(
    conn: &Connection,
    game_id: Option<i64>,
    ply: Option<i64>,
    fen: &str,
    title: Option<&str>,
    now: SystemTime,
) -> AppResult<Bookmark> {
    validate_optional_ply(ply)?;
    let clean_fen = validate_optional_fen(Some(fen))?.ok_or_else(|| {
        AppError::with_default_recovery(
            ErrorCode::InvalidFen,
            "Bookmark FEN cannot be empty.",
            None::<String>,
        )
    })?;
    let clean_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let ts = format_utc_rfc3339(now);

    conn.execute(
        "INSERT INTO bookmarks (game_id, ply, fen, title, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5);",
        params![game_id, ply, clean_fen, clean_title, ts],
    )
    .map_err(|err| map_rusqlite_error(err, "create bookmark"))?;
    let id = conn.last_insert_rowid();

    Ok(Bookmark {
        id,
        game_id,
        ply,
        fen: clean_fen,
        title: clean_title,
        created_at: ts,
    })
}

pub fn get_bookmark(conn: &Connection, id: i64) -> AppResult<Bookmark> {
    conn.query_row(
        "SELECT id, game_id, ply, fen, title, created_at FROM bookmarks WHERE id = ?1;",
        params![id],
        |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                game_id: r.get(1)?,
                ply: r.get(2)?,
                fen: r.get(3)?,
                title: r.get(4)?,
                created_at: r.get(5)?,
            })
        },
    )
    .optional()
    .map_err(|err| map_rusqlite_error(err, "get bookmark"))?
    .ok_or_else(|| AppError::not_found("Bookmark not found.", Some(format!("bookmark_id={id}"))))
}

pub fn list_bookmarks(
    conn: &Connection,
    game_id: Option<i64>,
    search: Option<&str>,
) -> AppResult<Vec<Bookmark>> {
    let mut clauses = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    if let Some(gid) = game_id {
        params.push(Value::Integer(gid));
        clauses.push(format!("game_id = ?{}", params.len()));
    }
    if let Some(term) = search.map(str::trim).filter(|s| !s.is_empty()) {
        let pattern = format!("%{}%", escape_like_literal(term));
        params.push(Value::Text(pattern));
        let p = params.len();
        clauses.push(format!(
            "(LOWER(COALESCE(title, '')) LIKE LOWER(?{p}) ESCAPE '\\' \
              OR LOWER(fen) LIKE LOWER(?{p}) ESCAPE '\\')"
        ));
    }

    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT id, game_id, ply, fen, title, created_at \
         FROM bookmarks{where_sql} ORDER BY COALESCE(ply, 0) ASC, id ASC;"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| map_rusqlite_error(err, "prepare list bookmarks"))?;
    let rows = stmt
        .query_map(params_from_iter(params.iter()), |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                game_id: r.get(1)?,
                ply: r.get(2)?,
                fen: r.get(3)?,
                title: r.get(4)?,
                created_at: r.get(5)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query bookmarks"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read bookmark row"))?;
    Ok(rows)
}

pub fn update_bookmark_title(
    conn: &Connection,
    id: i64,
    title: Option<&str>,
) -> AppResult<Bookmark> {
    let clean_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let changed = conn
        .execute(
            "UPDATE bookmarks SET title = ?1 WHERE id = ?2;",
            params![clean_title, id],
        )
        .map_err(|err| map_rusqlite_error(err, "update bookmark"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Bookmark not found.",
            Some(format!("bookmark_id={id}")),
        ));
    }
    get_bookmark(conn, id)
}

pub fn delete_bookmark(conn: &Connection, id: i64) -> AppResult<()> {
    let changed = conn
        .execute("DELETE FROM bookmarks WHERE id = ?1;", params![id])
        .map_err(|err| map_rusqlite_error(err, "delete bookmark"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Bookmark not found.",
            Some(format!("bookmark_id={id}")),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// User variations (Feature M — validated with shakmaty)
// ---------------------------------------------------------------------------

fn decode_moves_uci(raw: &str) -> Vec<String> {
    if let Ok(parsed) = serde_json::from_str::<Vec<String>>(raw) {
        return parsed;
    }
    raw.split_whitespace().map(ToString::to_string).collect()
}

fn load_position_after_ply(
    conn: &Connection,
    game_id: i64,
    from_ply: i64,
) -> AppResult<shakmaty::Chess> {
    if from_ply < 0 {
        return Err(AppError::invalid_input(
            "Variation branch ply cannot be negative.",
            Some(format!("from_ply={from_ply}")),
        ));
    }

    let start_fen: Option<String> = conn
        .query_row(
            "SELECT start_fen FROM games WHERE id = ?1;",
            params![game_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load game start_fen for variation"))?;
    let Some(start_fen) = start_fen else {
        return Err(AppError::not_found(
            "Game not found for variation.",
            Some(format!("game_id={game_id}")),
        ));
    };

    if from_ply == 0 {
        return parse_fen_strict(&start_fen).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::InvalidFen,
                "Stored game starting FEN is invalid.",
                Some(err.to_string()),
            )
        });
    }

    let move_row: Option<(String, String)> = conn
        .query_row(
            "SELECT fen_before, uci FROM moves WHERE game_id = ?1 AND ply = ?2;",
            params![game_id, from_ply],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load branch ply for variation"))?;

    let Some((fen_before, uci)) = move_row else {
        return Err(AppError::invalid_input(
            "Variation branch ply does not exist in this game.",
            Some(format!("game_id={game_id}, from_ply={from_ply}")),
        ));
    };

    let base_pos = parse_fen_strict(&fen_before).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::InvalidFen,
            "Stored position FEN before variation branch is invalid.",
            Some(err.to_string()),
        )
    })?;
    let (after_pos, _mv) = apply_uci(&base_pos, &uci).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::PgnIllegalMove,
            "Stored mainline move at branch ply is illegal.",
            Some(err.to_string()),
        )
    })?;
    Ok(after_pos)
}

/// Validates every UCI move in `moves_uci` sequentially with `shakmaty` starting
/// after `from_ply` of `game_id`, then stores the variation cleanly without
/// modifying the immutable original game.
pub fn create_user_variation(
    conn: &Connection,
    game_id: i64,
    from_ply: i64,
    moves_uci: &[String],
    comment: Option<&str>,
    origin: VariationOrigin,
    now: SystemTime,
) -> AppResult<UserVariation> {
    if moves_uci.is_empty() {
        return Err(AppError::invalid_input(
            "A saved variation must contain at least one move.",
            None::<String>,
        ));
    }

    let mut pos = load_position_after_ply(conn, game_id, from_ply)?;
    let mut normalized_moves = Vec::with_capacity(moves_uci.len());
    for (idx, raw_uci) in moves_uci.iter().enumerate() {
        let token = raw_uci.trim();
        let (next_pos, _mv) = apply_uci(&pos, token).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::PgnIllegalMove,
                format!(
                    "Variation move #{} ({token}) is illegal or malformed.",
                    idx + 1
                ),
                Some(err.to_string()),
            )
        })?;
        normalized_moves.push(token.to_ascii_lowercase());
        pos = next_pos;
    }

    let encoded = serde_json::to_string(&normalized_moves).map_err(|err| {
        AppError::internal(
            "Failed to serialize variation moves.",
            Some(err.to_string()),
        )
    })?;
    let clean_comment = comment
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let ts = format_utc_rfc3339(now);

    conn.execute(
        "INSERT INTO user_variations (game_id, from_ply, moves_uci, comment, origin, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6);",
        params![
            game_id,
            from_ply,
            encoded,
            clean_comment,
            origin.as_str(),
            ts
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "create user variation"))?;
    let id = conn.last_insert_rowid();

    Ok(UserVariation {
        id,
        game_id,
        from_ply,
        moves_uci: normalized_moves,
        comment: clean_comment,
        origin,
        created_at: ts,
    })
}

pub fn get_user_variation(conn: &Connection, id: i64) -> AppResult<UserVariation> {
    let row = conn
        .query_row(
            "SELECT id, game_id, from_ply, moves_uci, comment, origin, created_at \
             FROM user_variations WHERE id = ?1;",
            params![id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "get user variation"))?;

    let Some((id, game_id, from_ply, moves_raw, comment, origin_raw, created_at)) = row else {
        return Err(AppError::not_found(
            "Saved variation not found.",
            Some(format!("variation_id={id}")),
        ));
    };

    Ok(UserVariation {
        id,
        game_id,
        from_ply,
        moves_uci: decode_moves_uci(&moves_raw),
        comment,
        origin: VariationOrigin::from_db_str(&origin_raw)?,
        created_at,
    })
}

pub fn list_user_variations(
    conn: &Connection,
    game_id: i64,
    from_ply: Option<i64>,
) -> AppResult<Vec<UserVariation>> {
    let mut params = vec![Value::Integer(game_id)];
    let ply_clause = if let Some(ply) = from_ply {
        params.push(Value::Integer(ply));
        format!(" AND from_ply = ?{}", params.len())
    } else {
        String::new()
    };

    let sql = format!(
        "SELECT id, game_id, from_ply, moves_uci, comment, origin, created_at \
         FROM user_variations WHERE game_id = ?1{ply_clause} ORDER BY from_ply ASC, id ASC;"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| map_rusqlite_error(err, "prepare list user variations"))?;
    let raw_rows = stmt
        .query_map(params_from_iter(params.iter()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        })
        .map_err(|err| map_rusqlite_error(err, "query user variations"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read user variation row"))?;

    let mut out = Vec::with_capacity(raw_rows.len());
    for (id, game_id, from_ply, moves_raw, comment, origin_raw, created_at) in raw_rows {
        out.push(UserVariation {
            id,
            game_id,
            from_ply,
            moves_uci: decode_moves_uci(&moves_raw),
            comment,
            origin: VariationOrigin::from_db_str(&origin_raw)?,
            created_at,
        });
    }
    Ok(out)
}

pub fn update_user_variation_comment(
    conn: &Connection,
    id: i64,
    comment: Option<&str>,
) -> AppResult<UserVariation> {
    let clean_comment = comment
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let changed = conn
        .execute(
            "UPDATE user_variations SET comment = ?1 WHERE id = ?2;",
            params![clean_comment, id],
        )
        .map_err(|err| map_rusqlite_error(err, "update user variation comment"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Saved variation not found.",
            Some(format!("variation_id={id}")),
        ));
    }
    get_user_variation(conn, id)
}

pub fn delete_user_variation(conn: &Connection, id: i64) -> AppResult<()> {
    let changed = conn
        .execute("DELETE FROM user_variations WHERE id = ?1;", params![id])
        .map_err(|err| map_rusqlite_error(err, "delete user variation"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Saved variation not found.",
            Some(format!("variation_id={id}")),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Journal entries (Feature E)
// ---------------------------------------------------------------------------

pub fn create_journal_entry(
    conn: &Connection,
    game_id: Option<i64>,
    body: &str,
    now: SystemTime,
) -> AppResult<JournalEntry> {
    let clean_body = require_non_empty_trimmed(body, "Journal entry body")?;
    let ts = format_utc_rfc3339(now);

    conn.execute(
        "INSERT INTO journal_entries (game_id, body, created_at) VALUES (?1, ?2, ?3);",
        params![game_id, clean_body, ts],
    )
    .map_err(|err| map_rusqlite_error(err, "create journal entry"))?;
    let id = conn.last_insert_rowid();

    Ok(JournalEntry {
        id,
        game_id,
        body: clean_body,
        created_at: ts,
    })
}

pub fn get_journal_entry(conn: &Connection, id: i64) -> AppResult<JournalEntry> {
    conn.query_row(
        "SELECT id, game_id, body, created_at FROM journal_entries WHERE id = ?1;",
        params![id],
        |r| {
            Ok(JournalEntry {
                id: r.get(0)?,
                game_id: r.get(1)?,
                body: r.get(2)?,
                created_at: r.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|err| map_rusqlite_error(err, "get journal entry"))?
    .ok_or_else(|| {
        AppError::not_found(
            "Journal entry not found.",
            Some(format!("journal_entry_id={id}")),
        )
    })
}

pub fn list_journal_entries(
    conn: &Connection,
    game_id: Option<i64>,
    date_from: Option<&str>,
    date_to: Option<&str>,
    search: Option<&str>,
) -> AppResult<Vec<JournalEntry>> {
    let mut clauses = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    if let Some(gid) = game_id {
        params.push(Value::Integer(gid));
        clauses.push(format!("game_id = ?{}", params.len()));
    }
    if let Some(from) = date_from.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(Value::Text(from.to_string()));
        clauses.push(format!("substr(created_at, 1, 10) >= ?{}", params.len()));
    }
    if let Some(to) = date_to.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(Value::Text(to.to_string()));
        clauses.push(format!("substr(created_at, 1, 10) <= ?{}", params.len()));
    }
    if let Some(term) = search.map(str::trim).filter(|s| !s.is_empty()) {
        let pattern = format!("%{}%", escape_like_literal(term));
        params.push(Value::Text(pattern));
        clauses.push(format!(
            "LOWER(body) LIKE LOWER(?{}) ESCAPE '\\'",
            params.len()
        ));
    }

    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT id, game_id, body, created_at FROM journal_entries{where_sql} \
         ORDER BY created_at DESC, id DESC;"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|err| map_rusqlite_error(err, "prepare list journal entries"))?;
    let rows = stmt
        .query_map(params_from_iter(params.iter()), |r| {
            Ok(JournalEntry {
                id: r.get(0)?,
                game_id: r.get(1)?,
                body: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query journal entries"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read journal entry row"))?;
    Ok(rows)
}

pub fn update_journal_entry(conn: &Connection, id: i64, body: &str) -> AppResult<JournalEntry> {
    let clean_body = require_non_empty_trimmed(body, "Journal entry body")?;
    let changed = conn
        .execute(
            "UPDATE journal_entries SET body = ?1 WHERE id = ?2;",
            params![clean_body, id],
        )
        .map_err(|err| map_rusqlite_error(err, "update journal entry"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Journal entry not found.",
            Some(format!("journal_entry_id={id}")),
        ));
    }
    get_journal_entry(conn, id)
}

pub fn delete_journal_entry(conn: &Connection, id: i64) -> AppResult<()> {
    let changed = conn
        .execute("DELETE FROM journal_entries WHERE id = ?1;", params![id])
        .map_err(|err| map_rusqlite_error(err, "delete journal entry"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Journal entry not found.",
            Some(format!("journal_entry_id={id}")),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Identities (Part 3.1)
// ---------------------------------------------------------------------------

pub fn create_identity(conn: &Connection, platform: &str, username: &str) -> AppResult<Identity> {
    let clean_platform = require_non_empty_trimmed(platform, "Platform")?.to_ascii_lowercase();
    let clean_username = require_non_empty_trimmed(username, "Username")?;

    conn.execute(
        "INSERT INTO identities (platform, username) VALUES (?1, ?2);",
        params![clean_platform, clean_username],
    )
    .map_err(|err| map_rusqlite_error(err, "create identity"))?;
    let id = conn.last_insert_rowid();

    Ok(Identity {
        id,
        platform: clean_platform,
        username: clean_username,
    })
}

pub fn list_identities(conn: &Connection) -> AppResult<Vec<Identity>> {
    let mut stmt = conn
        .prepare("SELECT id, platform, username FROM identities ORDER BY platform ASC, username COLLATE NOCASE ASC;")
        .map_err(|err| map_rusqlite_error(err, "prepare list identities"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Identity {
                id: r.get(0)?,
                platform: r.get(1)?,
                username: r.get(2)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query identities"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read identity row"))?;
    Ok(rows)
}

pub fn update_identity(
    conn: &Connection,
    id: i64,
    platform: &str,
    username: &str,
) -> AppResult<Identity> {
    let clean_platform = require_non_empty_trimmed(platform, "Platform")?.to_ascii_lowercase();
    let clean_username = require_non_empty_trimmed(username, "Username")?;

    let changed = conn
        .execute(
            "UPDATE identities SET platform = ?1, username = ?2 WHERE id = ?3;",
            params![clean_platform, clean_username, id],
        )
        .map_err(|err| map_rusqlite_error(err, "update identity"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Identity not found.",
            Some(format!("identity_id={id}")),
        ));
    }

    Ok(Identity {
        id,
        platform: clean_platform,
        username: clean_username,
    })
}

pub fn delete_identity(conn: &Connection, id: i64) -> AppResult<()> {
    let changed = conn
        .execute("DELETE FROM identities WHERE id = ?1;", params![id])
        .map_err(|err| map_rusqlite_error(err, "delete identity"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Identity not found.",
            Some(format!("identity_id={id}")),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Game tags (`game_tags`)
// ---------------------------------------------------------------------------

pub fn set_game_tag(
    conn: &Connection,
    game_id: i64,
    name: &str,
    value: &str,
) -> AppResult<GameTag> {
    let clean_name = require_non_empty_trimmed(name, "Tag name")?;
    let clean_value = value.trim().to_string();

    conn.execute(
        "INSERT INTO game_tags (game_id, name, value) VALUES (?1, ?2, ?3) \
         ON CONFLICT(game_id, name) DO UPDATE SET value = excluded.value;",
        params![game_id, clean_name, clean_value],
    )
    .map_err(|err| map_rusqlite_error(err, "set game tag"))?;

    Ok(GameTag {
        game_id,
        name: clean_name,
        value: clean_value,
    })
}

pub fn list_game_tags(conn: &Connection, game_id: i64) -> AppResult<Vec<GameTag>> {
    let mut stmt = conn
        .prepare("SELECT game_id, name, value FROM game_tags WHERE game_id = ?1 ORDER BY name ASC;")
        .map_err(|err| map_rusqlite_error(err, "prepare list game tags"))?;
    let rows = stmt
        .query_map(params![game_id], |r| {
            Ok(GameTag {
                game_id: r.get(0)?,
                name: r.get(1)?,
                value: r.get(2)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query game tags"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read game tag row"))?;
    Ok(rows)
}

pub fn delete_game_tag(conn: &Connection, game_id: i64, name: &str) -> AppResult<()> {
    let clean_name = require_non_empty_trimmed(name, "Tag name")?;
    let changed = conn
        .execute(
            "DELETE FROM game_tags WHERE game_id = ?1 AND name = ?2;",
            params![game_id, clean_name],
        )
        .map_err(|err| map_rusqlite_error(err, "delete game tag"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Game tag not found.",
            Some(format!("game_id={game_id}, name={clean_name:?}")),
        ));
    }
    Ok(())
}
