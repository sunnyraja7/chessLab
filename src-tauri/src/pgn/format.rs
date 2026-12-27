// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic iterative PGN normalization and database export helpers.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{AppError, AppResult, ErrorCode};

use super::tags::normalize_result;
use super::types::{ExportMode, MoveColor, ParsedMove};

const STR_ORDER: [&str; 7] = ["Event", "Site", "Date", "Round", "White", "Black", "Result"];

/// Escapes backslash and double-quote characters for a PGN header tag value.
#[must_use]
pub fn escape_tag_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

/// Formats a normalized PGN string from tags, optional leading comment, validated move
/// tree (including comments, NAGs, clocks, foreign evals, and nested RAVs), and result.
///
/// Implemented iteratively so deeply nested variations cannot overflow the call stack.
#[must_use]
pub fn format_normalized_pgn(
    tags: &[(String, String)],
    result: &str,
    leading_comment: Option<&str>,
    moves: &[ParsedMove],
) -> String {
    let mut out = String::new();
    let canonical_result = normalize_result(Some(result));

    // Emit the Seven Tag Roster first, preserving canonical order.
    for key in STR_ORDER {
        let value = if key == "Result" {
            canonical_result.to_owned()
        } else {
            tags.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map_or_else(|| "?".to_owned(), |(_, v)| v.clone())
        };
        out.push('[');
        out.push_str(key);
        out.push_str(" \"");
        out.push_str(&escape_tag_value(&value));
        out.push_str("\"]\n");
    }

    // Emit remaining non-STR tags sorted by tag name for deterministic content hashing.
    let mut extras: Vec<(&str, &str)> = tags
        .iter()
        .filter(|(k, _)| !STR_ORDER.iter().any(|s| s.eq_ignore_ascii_case(k)))
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    extras.sort_unstable_by(|a, b| a.0.cmp(b.0).then_with(|| a.1.cmp(b.1)));
    for (k, v) in extras {
        out.push('[');
        out.push_str(k);
        out.push_str(" \"");
        out.push_str(&escape_tag_value(v));
        out.push_str("\"]\n");
    }

    out.push('\n');
    let movetext = format_movetext_iterative(leading_comment, moves, Some(canonical_result));
    out.push_str(&movetext);
    out
}

/// Formats movetext (without headers) iteratively for both games and manual move lists.
#[must_use]
pub fn format_movetext_iterative(
    leading_comment: Option<&str>,
    moves: &[ParsedMove],
    result: Option<&str>,
) -> String {
    format_movetext_with_parens(leading_comment, moves, result)
}

fn format_movetext_with_parens(
    leading_comment: Option<&str>,
    moves: &[ParsedMove],
    result: Option<&str>,
) -> String {
    enum Step<'a> {
        OpenParen,
        CloseParen,
        Move {
            slice: &'a [ParsedMove],
            index: usize,
            need_move_num: bool,
            is_variation: bool,
        },
    }

    let mut out = String::new();
    let mut need_space = false;
    let mut suppress_space_after_open = false;

    let push_token = |out: &mut String, need_space: &mut bool, suppress: &mut bool, token: &str| {
        if *need_space && !*suppress {
            out.push(' ');
        }
        out.push_str(token);
        *need_space = true;
        *suppress = false;
    };

    if let Some(comment) = leading_comment.map(str::trim).filter(|s| !s.is_empty()) {
        push_token(
            &mut out,
            &mut need_space,
            &mut suppress_space_after_open,
            &format_comment(comment),
        );
    }

    if !moves.is_empty() {
        let mut stack = vec![Step::Move {
            slice: moves,
            index: 0,
            need_move_num: true,
            is_variation: false,
        }];

        while let Some(step) = stack.pop() {
            match step {
                Step::OpenParen => {
                    if need_space && !suppress_space_after_open {
                        out.push(' ');
                    }
                    out.push('(');
                    need_space = false;
                    suppress_space_after_open = true;
                }
                Step::CloseParen => {
                    out.push(')');
                    need_space = true;
                    suppress_space_after_open = false;
                }
                Step::Move {
                    slice,
                    index,
                    need_move_num,
                    is_variation,
                } => {
                    let Some(mv) = slice.get(index) else {
                        continue;
                    };

                    if is_variation
                        && index == 0
                        && let Some(comment) = mv
                            .leading_comment
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                    {
                        push_token(
                            &mut out,
                            &mut need_space,
                            &mut suppress_space_after_open,
                            &format_comment(comment),
                        );
                    }

                    match mv.color {
                        MoveColor::White => {
                            let num = format!("{}.", mv.move_number);
                            push_token(
                                &mut out,
                                &mut need_space,
                                &mut suppress_space_after_open,
                                &num,
                            );
                        }
                        MoveColor::Black if need_move_num || index == 0 => {
                            let num = format!("{}...", mv.move_number);
                            push_token(
                                &mut out,
                                &mut need_space,
                                &mut suppress_space_after_open,
                                &num,
                            );
                        }
                        MoveColor::Black => {}
                    }

                    push_token(
                        &mut out,
                        &mut need_space,
                        &mut suppress_space_after_open,
                        &mv.san,
                    );

                    for nag in &mv.nags {
                        let nag_str = format!("${nag}");
                        push_token(
                            &mut out,
                            &mut need_space,
                            &mut suppress_space_after_open,
                            &nag_str,
                        );
                    }

                    let mut wrote_annotation = false;
                    if let Some(comment) = mv
                        .comment
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        push_token(
                            &mut out,
                            &mut need_space,
                            &mut suppress_space_after_open,
                            &format_comment(comment),
                        );
                        wrote_annotation = true;
                    }

                    let has_vars = mv.variations.iter().any(|v| !v.is_empty());
                    if has_vars {
                        wrote_annotation = true;
                    }

                    if index + 1 < slice.len() {
                        stack.push(Step::Move {
                            slice,
                            index: index + 1,
                            need_move_num: wrote_annotation,
                            is_variation,
                        });
                    }

                    for var in mv.variations.iter().rev() {
                        if var.is_empty() {
                            continue;
                        }
                        stack.push(Step::CloseParen);
                        stack.push(Step::Move {
                            slice: var,
                            index: 0,
                            need_move_num: true,
                            is_variation: true,
                        });
                        stack.push(Step::OpenParen);
                    }
                }
            }
        }
    }

    if let Some(res) = result {
        push_token(
            &mut out,
            &mut need_space,
            &mut suppress_space_after_open,
            res,
        );
    }

    out
}

fn format_comment(raw: &str) -> String {
    let mut sanitized = String::with_capacity(raw.len() + 2);
    sanitized.push('{');
    for ch in raw.chars() {
        // Prevent embedded closing braces from corrupting the exported PGN.
        if ch == '{' {
            sanitized.push('(');
        } else if ch == '}' {
            sanitized.push(')');
        } else {
            sanitized.push(ch);
        }
    }
    sanitized.push('}');
    sanitized
}

/// Formats a millisecond clock duration as PGN `[%clk H:MM:SS.d]` (or `H:MM:SS` when whole seconds).
#[must_use]
pub fn format_clk_tag(clock_ms: i64) -> String {
    let clamped = clock_ms.max(0);
    let total_secs = clamped / 1_000;
    let ms = clamped % 1_000;
    let hours = total_secs / 3_600;
    let minutes = (total_secs % 3_600) / 60;
    let seconds = total_secs % 60;
    if ms == 0 {
        format!("[%clk {hours}:{minutes:02}:{seconds:02}]")
    } else if ms % 100 == 0 {
        format!("[%clk {hours}:{minutes:02}:{seconds:02}.{}]", ms / 100)
    } else {
        format!("[%clk {hours}:{minutes:02}:{seconds:02}.{ms:03}]")
    }
}

/// Exports a single stored game from SQLite in the requested [`ExportMode`].
pub fn export_game_pgn(conn: &Connection, game_id: i64, mode: ExportMode) -> AppResult<String> {
    let row: Option<(String, String, String, Option<i64>, String)> = conn
        .query_row(
            "SELECT original_pgn, normalized_pgn, result, current_run_id, start_fen \
             FROM games WHERE id = ?1;",
            params![game_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| {
            AppError::with_default_recovery(
                ErrorCode::Internal,
                "Failed to load game for PGN export.",
                Some(e.to_string()),
            )
        })?;

    let Some((original_pgn, normalized_pgn, result, current_run_id, start_fen)) = row else {
        return Err(AppError::not_found(
            "Game not found for export.",
            Some(format!("game_id={game_id}")),
        ));
    };

    match mode {
        ExportMode::Original => Ok(original_pgn),
        ExportMode::Normalized => Ok(normalized_pgn),
        ExportMode::Annotated => {
            let Some(run_id) = current_run_id else {
                return Ok(normalized_pgn);
            };
            export_annotated_with_run(conn, game_id, run_id, &result, &start_fen)
        }
    }
}

/// Exports multiple stored games separated by a blank line.
pub fn export_games_pgn(
    conn: &Connection,
    game_ids: &[i64],
    mode: ExportMode,
) -> AppResult<String> {
    let mut parts = Vec::with_capacity(game_ids.len());
    for &game_id in game_ids {
        parts.push(export_game_pgn(conn, game_id, mode)?);
    }
    Ok(parts.join("\n\n"))
}

fn export_annotated_with_run(
    conn: &Connection,
    game_id: i64,
    run_id: i64,
    result: &str,
    start_fen: &str,
) -> AppResult<String> {
    let mut tag_stmt = conn
        .prepare("SELECT name, value FROM game_tags WHERE game_id = ?1 ORDER BY name;")
        .map_err(|e| {
            AppError::internal("Failed to query game tags for export.", Some(e.to_string()))
        })?;
    let tags: Vec<(String, String)> = tag_stmt
        .query_map(params![game_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| {
            AppError::internal("Failed to read game tags for export.", Some(e.to_string()))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            AppError::internal(
                "Failed to collect game tags for export.",
                Some(e.to_string()),
            )
        })?;

    let mut move_stmt = conn
        .prepare(
            "SELECT m.ply, m.san, m.uci, m.fen_before, m.position_key, m.clock_after_ms, \
                    m.time_spent_ms, m.comment, m.nags, m.foreign_eval, \
                    m.material_white, m.material_black, \
                    ma.classification, ma.best_uci, ma.after_cp_white, ma.after_mate_white \
             FROM moves m \
             LEFT JOIN move_analysis ma ON ma.run_id = ?2 AND ma.ply = m.ply \
             WHERE m.game_id = ?1 \
             ORDER BY m.ply ASC;",
        )
        .map_err(|e| {
            AppError::internal(
                "Failed to prepare moves for annotated export.",
                Some(e.to_string()),
            )
        })?;

    let start_move_number = start_fen
        .split_whitespace()
        .nth(5)
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1);
    let start_black = start_fen.split_whitespace().nth(1) == Some("b");

    let rows = move_stmt
        .query_map(params![game_id, run_id], |r| {
            Ok((
                r.get::<_, u32>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, i32>(10)?,
                r.get::<_, i32>(11)?,
                r.get::<_, Option<String>>(12)?,
                r.get::<_, Option<String>>(13)?,
                r.get::<_, Option<i64>>(14)?,
                r.get::<_, Option<i64>>(15)?,
            ))
        })
        .map_err(|e| {
            AppError::internal(
                "Failed to query moves for annotated export.",
                Some(e.to_string()),
            )
        })?;

    let mut moves = Vec::new();
    for row_res in rows {
        let (
            ply,
            san,
            uci,
            fen_before,
            position_key,
            clock_after_ms,
            time_spent_ms,
            comment,
            nags_raw,
            foreign_eval,
            material_white,
            material_black,
            classification,
            best_uci,
            after_cp_white,
            after_mate_white,
        ) = row_res.map_err(|e| {
            AppError::internal("Failed to read move row for export.", Some(e.to_string()))
        })?;

        let offset = ply.saturating_sub(1);
        let abs_half = if start_black { offset + 1 } else { offset };
        let move_number = start_move_number + (abs_half / 2);
        let color = if abs_half.is_multiple_of(2) {
            MoveColor::White
        } else {
            MoveColor::Black
        };

        let mut comment_parts = Vec::new();
        if let Some(c) = comment.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            comment_parts.push(c.to_owned());
        } else if let Some(clk) = clock_after_ms {
            comment_parts.push(format_clk_tag(clk));
        }

        if let Some(class) = classification.as_deref().filter(|s| !s.is_empty()) {
            let mut note = format!("ChessLab: {class}");
            if let Some(mate) = after_mate_white {
                note.push_str(&format!(" (mate {mate})"));
            } else if let Some(cp) = after_cp_white {
                let pawns = (cp as f64) / 100.0;
                note.push_str(&format!(" ({pawns:+.2})"));
            }
            if let Some(best) = best_uci.as_deref().filter(|s| !s.is_empty() && *s != uci) {
                note.push_str(&format!(", best {best}"));
            }
            comment_parts.push(note);
        }

        let combined_comment = if comment_parts.is_empty() {
            None
        } else {
            Some(comment_parts.join(" "))
        };

        let nags: Vec<u8> = nags_raw
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<u8>>(s).ok())
            .unwrap_or_default();

        moves.push(ParsedMove {
            ply,
            move_number,
            color,
            san,
            uci,
            fen_before,
            position_key,
            clock_after_ms,
            time_spent_ms,
            comment: combined_comment,
            nags,
            foreign_eval,
            material_white,
            material_black,
            leading_comment: None,
            variations: Vec::new(),
        });
    }

    Ok(format_normalized_pgn(&tags, result, None, &moves))
}
