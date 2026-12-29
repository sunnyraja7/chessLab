// SPDX-License-Identifier: GPL-3.0-or-later

//! Transaction-per-game SQLite PGN importer with duplicate detection, soft-delete
//! restore prompt, clock/comment merging, version linking, and identity matching.

use std::io::{Cursor, Read};
use std::path::Path;
use std::time::SystemTime;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::chess::OpeningBook;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::format_utc_rfc3339;

use super::hash::compute_content_hash;
use super::parser::PgnStreamParser;
use super::tags::compute_time_spent_ms;
use super::types::{
    DetectedEncoding, GameOutcome, GameParseFailure, ImportLimits, MoveColor, ParsedGame,
};

/// Action taken when an incoming game shares `identity_hash` with an existing active
/// game but has a different `content_hash` (clocks, comments, NAGs, or variations differ).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ContentConflictPolicy {
    /// Leave the database unchanged and report `ContentConflictNeedsDecision`.
    #[default]
    Prompt,
    KeepExisting,
    MergeClocksComments,
    SeparateVersion,
}

/// Action taken when an incoming game shares only `moves_hash` with an existing active game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PossibleDuplicatePolicy {
    #[default]
    Prompt,
    Skip,
    ImportAnyway,
}

/// Action taken when an incoming game exactly matches a soft-deleted row (`deleted_at IS NOT NULL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SoftDeletedPolicy {
    #[default]
    Prompt,
    Restore,
    Skip,
}

/// Options controlling batch import behavior and duplicate policies.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ImportOptions {
    pub source: String,
    pub file_name: Option<String>,
    pub limits: ImportLimits,
    pub content_conflict: ContentConflictPolicy,
    pub possible_duplicate: PossibleDuplicatePolicy,
    pub soft_deleted: SoftDeletedPolicy,
    /// Optional fallback owner colour (`"white"` or `"black"`) when no identity matches.
    pub fallback_user_color: Option<String>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            source: "file".to_owned(),
            file_name: None,
            limits: ImportLimits::default(),
            content_conflict: ContentConflictPolicy::Prompt,
            possible_duplicate: PossibleDuplicatePolicy::Prompt,
            soft_deleted: SoftDeletedPolicy::Prompt,
            fallback_user_color: None,
        }
    }
}

/// Per-game outcome recorded during a database import batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ImportItemOutcome {
    Imported {
        game_number: usize,
        game_id: i64,
        user_color: Option<String>,
    },
    ExactDuplicateSkipped {
        game_number: usize,
        existing_game_id: i64,
    },
    SoftDeletedNeedsRestore {
        game_number: usize,
        existing_game_id: i64,
        deleted_at: String,
    },
    Restored {
        game_number: usize,
        game_id: i64,
    },
    ContentConflictNeedsDecision {
        game_number: usize,
        existing_game_id: i64,
    },
    KeptExisting {
        game_number: usize,
        existing_game_id: i64,
    },
    MergedIntoExisting {
        game_number: usize,
        existing_game_id: i64,
        clocks_added: usize,
        comments_added: usize,
    },
    ImportedSeparateVersion {
        game_number: usize,
        game_id: i64,
        version_group_id: String,
    },
    PossibleDuplicateNeedsDecision {
        game_number: usize,
        existing_game_ids: Vec<i64>,
    },
    UnsupportedVariant {
        game_number: usize,
        variant: String,
    },
    Failed {
        game_number: usize,
        failure: GameParseFailure,
    },
}

/// Summary report persisted to `import_batches` and returned to callers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ImportBatchReport {
    pub batch_id: i64,
    pub encoding: DetectedEncoding,
    pub found: usize,
    pub imported: usize,
    pub exact_duplicates: usize,
    pub restored: usize,
    pub possible_variants: usize,
    pub unsupported_variants: usize,
    pub failed: usize,
    pub items: Vec<ImportItemOutcome>,
    pub truncated_by_limit: bool,
    pub limit_error: Option<String>,
}

#[derive(Debug, Clone)]
struct IdentityRow {
    platform: String,
    username_lower: String,
}

#[derive(Debug, Serialize)]
struct BatchErrorEntry {
    game_number: usize,
    move_number: Option<u32>,
    offending_token: Option<String>,
    reason: String,
    code: String,
}

/// Imports a PGN file into SQLite using one transaction per game.
pub fn import_pgn_file_into_db(
    conn: &mut Connection,
    path: &Path,
    options: &ImportOptions,
) -> AppResult<ImportBatchReport> {
    import_pgn_file_into_db_with_book(conn, path, options, None)
}

/// Imports a PGN file into SQLite, resolving missing opening names via `opening_book`.
pub fn import_pgn_file_into_db_with_book(
    conn: &mut Connection,
    path: &Path,
    options: &ImportOptions,
    opening_book: Option<&OpeningBook>,
) -> AppResult<ImportBatchReport> {
    let file = std::fs::File::open(path).map_err(AppError::from)?;
    import_pgn_reader_into_db_with_book(conn, file, options, opening_book)
}

/// Imports PGN bytes into SQLite using one transaction per game.
pub fn import_pgn_bytes_into_db(
    conn: &mut Connection,
    bytes: &[u8],
    options: &ImportOptions,
) -> AppResult<ImportBatchReport> {
    import_pgn_bytes_into_db_with_book(conn, bytes, options, None)
}

/// Imports PGN bytes into SQLite, resolving missing opening names via `opening_book`.
pub fn import_pgn_bytes_into_db_with_book(
    conn: &mut Connection,
    bytes: &[u8],
    options: &ImportOptions,
    opening_book: Option<&OpeningBook>,
) -> AppResult<ImportBatchReport> {
    import_pgn_reader_into_db_with_book(conn, Cursor::new(bytes), options, opening_book)
}

/// Streams games from any `std::io::Read` and imports each game in its own SQLite transaction.
/// One malformed or failing game never aborts the batch.
pub fn import_pgn_reader_into_db<R: Read>(
    conn: &mut Connection,
    reader: R,
    options: &ImportOptions,
) -> AppResult<ImportBatchReport> {
    import_pgn_reader_into_db_with_book(conn, reader, options, None)
}

/// Streams games from any `std::io::Read`, resolving missing opening names via `opening_book`.
pub fn import_pgn_reader_into_db_with_book<R: Read>(
    conn: &mut Connection,
    reader: R,
    options: &ImportOptions,
    opening_book: Option<&OpeningBook>,
) -> AppResult<ImportBatchReport> {
    let now = format_utc_rfc3339(SystemTime::now());
    let batch_id = create_import_batch(conn, &options.source, options.file_name.as_deref(), &now)?;
    let identities = load_identities(conn)?;

    let mut stream = PgnStreamParser::new(reader, options.limits.clone());
    let mut report = ImportBatchReport {
        batch_id,
        encoding: DetectedEncoding::Utf8,
        found: 0,
        imported: 0,
        exact_duplicates: 0,
        restored: 0,
        possible_variants: 0,
        unsupported_variants: 0,
        failed: 0,
        items: Vec::new(),
        truncated_by_limit: false,
        limit_error: None,
    };
    let mut error_entries: Vec<BatchErrorEntry> = Vec::new();

    loop {
        let outcome = match stream.next_outcome() {
            Ok(Some(o)) => o,
            Ok(None) => break,
            Err(err) => {
                report.truncated_by_limit = true;
                report.limit_error = Some(err.message.clone());
                error_entries.push(BatchErrorEntry {
                    game_number: report.found + 1,
                    move_number: None,
                    offending_token: None,
                    reason: err.message,
                    code: err.code.as_str().to_owned(),
                });
                break;
            }
        };

        report.found += 1;
        match outcome {
            GameOutcome::UnsupportedVariant(v) => {
                report.unsupported_variants += 1;
                report.items.push(ImportItemOutcome::UnsupportedVariant {
                    game_number: v.game_number,
                    variant: v.variant,
                });
            }
            GameOutcome::Failed(f) => {
                report.failed += 1;
                error_entries.push(BatchErrorEntry {
                    game_number: f.game_number,
                    move_number: f.move_number,
                    offending_token: f.offending_token.clone(),
                    reason: f.reason.clone(),
                    code: f.code.as_str().to_owned(),
                });
                report.items.push(ImportItemOutcome::Failed {
                    game_number: f.game_number,
                    failure: f,
                });
            }
            GameOutcome::Parsed(game) => {
                let item_now = format_utc_rfc3339(SystemTime::now());
                match import_single_game_tx(
                    conn,
                    batch_id,
                    &game,
                    &identities,
                    options,
                    opening_book,
                    &item_now,
                )
                {
                    Ok(item) => {
                        match &item {
                            ImportItemOutcome::Imported { .. }
                            | ImportItemOutcome::ImportedSeparateVersion { .. } => {
                                report.imported += 1;
                            }
                            ImportItemOutcome::ExactDuplicateSkipped { .. } => {
                                report.exact_duplicates += 1;
                            }
                            ImportItemOutcome::Restored { .. } => {
                                report.restored += 1;
                            }
                            ImportItemOutcome::SoftDeletedNeedsRestore { .. }
                            | ImportItemOutcome::ContentConflictNeedsDecision { .. }
                            | ImportItemOutcome::KeptExisting { .. }
                            | ImportItemOutcome::MergedIntoExisting { .. }
                            | ImportItemOutcome::PossibleDuplicateNeedsDecision { .. } => {
                                report.possible_variants += 1;
                            }
                            ImportItemOutcome::UnsupportedVariant { .. } => {
                                report.unsupported_variants += 1;
                            }
                            ImportItemOutcome::Failed { .. } => {
                                report.failed += 1;
                            }
                        }
                        report.items.push(item);
                    }
                    Err(err) => {
                        report.failed += 1;
                        let failure = GameParseFailure {
                            game_number: game.game_number,
                            move_number: None,
                            offending_token: None,
                            reason: err.message.clone(),
                            code: err.code,
                            original_pgn: game.original_pgn.clone(),
                            encoding: game.encoding,
                        };
                        error_entries.push(BatchErrorEntry {
                            game_number: game.game_number,
                            move_number: None,
                            offending_token: None,
                            reason: err.message,
                            code: err.code.as_str().to_owned(),
                        });
                        report.items.push(ImportItemOutcome::Failed {
                            game_number: game.game_number,
                            failure,
                        });
                    }
                }
            }
        }
    }

    report.encoding = stream.encoding_used();
    finalize_import_batch(conn, &report, &error_entries)?;
    Ok(report)
}

/// Resolves the owner's colour (`"white"` / `"black"`) from configured identities.
#[must_use]
pub fn match_user_color(
    game: &ParsedGame,
    identities: &[(String, String)],
    fallback: Option<&str>,
) -> Option<String> {
    let parsed_ids: Vec<IdentityRow> = identities
        .iter()
        .map(|(p, u)| IdentityRow {
            platform: p.trim().to_ascii_lowercase(),
            username_lower: u.trim().to_lowercase(),
        })
        .collect();
    match_user_color_internal(game, &parsed_ids, fallback)
}

fn match_user_color_internal(
    game: &ParsedGame,
    identities: &[IdentityRow],
    fallback: Option<&str>,
) -> Option<String> {
    let matches_side = |player: Option<&str>| -> bool {
        let Some(name) = player
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        identities.iter().any(|id| {
            let platform_ok = match game.platform.as_deref() {
                Some(gp) => id.platform.is_empty() || id.platform == "any" || id.platform == gp,
                None => true,
            };
            platform_ok && id.username_lower == name
        })
    };

    let is_white = matches_side(game.white.as_deref());
    let is_black = matches_side(game.black.as_deref());

    match (is_white, is_black) {
        (true, false) => Some("white".to_owned()),
        (false, true) => Some("black".to_owned()),
        // Both sides match (self-play) or neither matches: stay unknown unless explicitly overridden.
        _ => fallback
            .filter(|c| matches!(*c, "white" | "black"))
            .map(str::to_owned),
    }
}

fn create_import_batch(
    conn: &Connection,
    source: &str,
    file_name: Option<&str>,
    created_at: &str,
) -> AppResult<i64> {
    conn.execute(
        "INSERT INTO import_batches (source, file_name, created_at) VALUES (?1, ?2, ?3);",
        params![source, file_name, created_at],
    )
    .map_err(|e| {
        AppError::with_default_recovery(
            ErrorCode::Internal,
            "Failed to create import batch record.",
            Some(e.to_string()),
        )
    })?;
    Ok(conn.last_insert_rowid())
}

fn finalize_import_batch(
    conn: &Connection,
    report: &ImportBatchReport,
    errors: &[BatchErrorEntry],
) -> AppResult<()> {
    let errors_json = if errors.is_empty() {
        None
    } else {
        serde_json::to_string(errors).ok()
    };
    conn.execute(
        "UPDATE import_batches \
         SET found = ?1, imported = ?2, duplicates = ?3, possible_variants = ?4, \
             unsupported_variants = ?5, failed = ?6, errors_json = ?7 \
         WHERE id = ?8;",
        params![
            report.found as i64,
            report.imported as i64,
            report.exact_duplicates as i64,
            report.possible_variants as i64,
            report.unsupported_variants as i64,
            report.failed as i64,
            errors_json,
            report.batch_id,
        ],
    )
    .map_err(|e| {
        AppError::with_default_recovery(
            ErrorCode::Internal,
            "Failed to update import batch summary.",
            Some(e.to_string()),
        )
    })?;
    Ok(())
}

fn load_identities(conn: &Connection) -> AppResult<Vec<IdentityRow>> {
    let mut stmt = conn
        .prepare("SELECT platform, username FROM identities;")
        .map_err(|e| {
            AppError::internal("Failed to query player identities.", Some(e.to_string()))
        })?;
    let rows = stmt
        .query_map([], |r| {
            Ok(IdentityRow {
                platform: r.get::<_, String>(0)?.trim().to_ascii_lowercase(),
                username_lower: r.get::<_, String>(1)?.trim().to_lowercase(),
            })
        })
        .map_err(|e| AppError::internal("Failed to read player identities.", Some(e.to_string())))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            AppError::internal("Failed to collect player identities.", Some(e.to_string()))
        })?;
    Ok(rows)
}

#[allow(clippy::too_many_arguments)]
fn import_single_game_tx(
    conn: &mut Connection,
    batch_id: i64,
    game: &ParsedGame,
    identities: &[IdentityRow],
    options: &ImportOptions,
    opening_book: Option<&OpeningBook>,
    now: &str,
) -> AppResult<ImportItemOutcome> {
    let tx = conn.transaction().map_err(|e| {
        AppError::internal(
            "Failed to start game import transaction.",
            Some(e.to_string()),
        )
    })?;

    // 1. Exact duplicate lookup MUST include soft-deleted rows (ADR-013 #3).
    let exact: Option<(i64, Option<String>)> = tx
        .query_row(
            "SELECT id, deleted_at FROM games WHERE identity_hash = ?1 AND content_hash = ?2;",
            params![&game.hashes.identity_hash, &game.hashes.content_hash],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| {
            AppError::internal("Failed to check exact duplicate game.", Some(e.to_string()))
        })?;

    if let Some((existing_id, deleted_at)) = exact {
        return match deleted_at {
            Some(ts) => match options.soft_deleted {
                SoftDeletedPolicy::Prompt => {
                    tx.commit().map_err(|e| {
                        AppError::internal("Failed to commit lookup.", Some(e.to_string()))
                    })?;
                    Ok(ImportItemOutcome::SoftDeletedNeedsRestore {
                        game_number: game.game_number,
                        existing_game_id: existing_id,
                        deleted_at: ts,
                    })
                }
                SoftDeletedPolicy::Restore => {
                    tx.execute(
                        "UPDATE games SET deleted_at = NULL, updated_at = ?1 WHERE id = ?2;",
                        params![now, existing_id],
                    )
                    .map_err(|e| {
                        AppError::internal(
                            "Failed to restore soft-deleted game.",
                            Some(e.to_string()),
                        )
                    })?;
                    // Reactivate puzzles suspended when the game was recycled.
                    tx.execute(
                        "UPDATE puzzles SET status = 'active' \
                         WHERE source_game_id = ?1 AND status = 'suspended';",
                        params![existing_id],
                    )
                    .map_err(|e| {
                        AppError::internal(
                            "Failed to reactivate puzzles for restored game.",
                            Some(e.to_string()),
                        )
                    })?;
                    tx.commit().map_err(|e| {
                        AppError::internal("Failed to commit restore.", Some(e.to_string()))
                    })?;
                    Ok(ImportItemOutcome::Restored {
                        game_number: game.game_number,
                        game_id: existing_id,
                    })
                }
                SoftDeletedPolicy::Skip => {
                    tx.commit().map_err(|e| {
                        AppError::internal("Failed to commit skip.", Some(e.to_string()))
                    })?;
                    Ok(ImportItemOutcome::ExactDuplicateSkipped {
                        game_number: game.game_number,
                        existing_game_id: existing_id,
                    })
                }
            },
            None => {
                tx.commit().map_err(|e| {
                    AppError::internal("Failed to commit duplicate check.", Some(e.to_string()))
                })?;
                Ok(ImportItemOutcome::ExactDuplicateSkipped {
                    game_number: game.game_number,
                    existing_game_id: existing_id,
                })
            }
        };
    }

    // 2. Same `identity_hash`, different `content_hash` (annotations/variations/clocks differ).
    let same_identity: Option<(i64, Option<String>)> = tx
        .query_row(
            "SELECT id, version_group_id FROM games \
             WHERE identity_hash = ?1 AND deleted_at IS NULL \
             ORDER BY is_primary DESC, id ASC LIMIT 1;",
            params![&game.hashes.identity_hash],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| {
            AppError::internal(
                "Failed to check same-identity duplicate game.",
                Some(e.to_string()),
            )
        })?;

    if let Some((existing_id, existing_group_id)) = same_identity {
        return match options.content_conflict {
            ContentConflictPolicy::Prompt => {
                tx.commit().ok();
                Ok(ImportItemOutcome::ContentConflictNeedsDecision {
                    game_number: game.game_number,
                    existing_game_id: existing_id,
                })
            }
            ContentConflictPolicy::KeepExisting => {
                tx.commit().ok();
                Ok(ImportItemOutcome::KeptExisting {
                    game_number: game.game_number,
                    existing_game_id: existing_id,
                })
            }
            ContentConflictPolicy::MergeClocksComments => {
                let (clocks_added, comments_added) =
                    merge_clocks_and_comments(&tx, existing_id, game, now)?;
                tx.commit().map_err(|e| {
                    AppError::internal(
                        "Failed to commit merged clocks/comments.",
                        Some(e.to_string()),
                    )
                })?;
                Ok(ImportItemOutcome::MergedIntoExisting {
                    game_number: game.game_number,
                    existing_game_id: existing_id,
                    clocks_added,
                    comments_added,
                })
            }
            ContentConflictPolicy::SeparateVersion => {
                let group_id = existing_group_id.unwrap_or_else(|| Uuid::new_v4().to_string());
                tx.execute(
                    "UPDATE games SET version_group_id = ?1, updated_at = ?2 WHERE id = ?3;",
                    params![&group_id, now, existing_id],
                )
                .map_err(|e| {
                    AppError::internal(
                        "Failed to link existing game version group.",
                        Some(e.to_string()),
                    )
                })?;
                let user_color = match_user_color_internal(
                    game,
                    identities,
                    options.fallback_user_color.as_deref(),
                );
                let new_id = insert_game_rows(
                    &tx,
                    batch_id,
                    game,
                    &options.source,
                    user_color.as_deref(),
                    Some(&group_id),
                    false,
                    opening_book,
                    now,
                )?;
                tx.commit().map_err(|e| {
                    AppError::internal("Failed to commit separate version.", Some(e.to_string()))
                })?;
                Ok(ImportItemOutcome::ImportedSeparateVersion {
                    game_number: game.game_number,
                    game_id: new_id,
                    version_group_id: group_id,
                })
            }
        };
    }

    // 3. Possible duplicate (`moves_hash` only, different players/date/site).
    let mut stmt = tx
        .prepare(
            "SELECT id FROM games WHERE moves_hash = ?1 AND deleted_at IS NULL ORDER BY id ASC;",
        )
        .map_err(|e| {
            AppError::internal(
                "Failed to check moves_hash duplicates.",
                Some(e.to_string()),
            )
        })?;
    let matching_ids: Vec<i64> = stmt
        .query_map(params![&game.hashes.moves_hash], |r| r.get(0))
        .map_err(|e| {
            AppError::internal("Failed to read moves_hash duplicates.", Some(e.to_string()))
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            AppError::internal(
                "Failed to collect moves_hash duplicates.",
                Some(e.to_string()),
            )
        })?;
    drop(stmt);

    if !matching_ids.is_empty()
        && matches!(
            options.possible_duplicate,
            PossibleDuplicatePolicy::Prompt | PossibleDuplicatePolicy::Skip
        )
    {
        tx.commit().ok();
        return Ok(ImportItemOutcome::PossibleDuplicateNeedsDecision {
            game_number: game.game_number,
            existing_game_ids: matching_ids,
        });
    }

    // 4. Insert new game atomically.
    let user_color =
        match_user_color_internal(game, identities, options.fallback_user_color.as_deref());
    let game_id = insert_game_rows(
        &tx,
        batch_id,
        game,
        &options.source,
        user_color.as_deref(),
        None,
        true,
        opening_book,
        now,
    )?;

    tx.commit()
        .map_err(|e| AppError::internal("Failed to commit imported game.", Some(e.to_string())))?;

    Ok(ImportItemOutcome::Imported {
        game_number: game.game_number,
        game_id,
        user_color,
    })
}

#[allow(clippy::too_many_arguments)]
fn insert_game_rows(
    tx: &Transaction<'_>,
    batch_id: i64,
    game: &ParsedGame,
    import_source: &str,
    user_color: Option<&str>,
    version_group_id: Option<&str>,
    is_primary: bool,
    opening_book: Option<&OpeningBook>,
    now: &str,
) -> AppResult<i64> {
    let game_uuid = Uuid::new_v4().to_string();
    let tc_raw = game.time_control.as_ref().map(|tc| tc.raw.as_str());
    let base_secs = game.time_control.as_ref().and_then(|tc| tc.base_seconds);
    let inc_secs = game
        .time_control
        .as_ref()
        .and_then(|tc| tc.increment_seconds);

    // Resolve missing opening name (and ECO if absent) via the deepest match
    // in the bundled CC0 opening book (docs/SPEC.md Part 6.2).
    let (resolved_eco, resolved_opening_name) = match (
        game.eco.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        game.opening_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        opening_book,
    ) {
        (Some(eco), Some(name), _) => (Some(eco.to_owned()), Some(name.to_owned())),
        (eco_opt, name_opt, Some(book)) => {
            let book_hit = game
                .start_fen
                .parse::<shakmaty::fen::Fen>()
                .ok()
                .and_then(|f| {
                    f.into_position::<shakmaty::Chess>(shakmaty::CastlingMode::Standard)
                        .ok()
                })
                .and_then(|start_pos| {
                    let refs: Vec<&str> = game.moves.iter().map(|m| m.uci.as_str()).collect();
                    book.deepest_match_uci(&start_pos, &refs).ok().flatten()
                });
            let final_eco = eco_opt
                .map(str::to_owned)
                .or_else(|| book_hit.as_ref().map(|h| h.eco.clone()));
            let final_name = name_opt
                .map(str::to_owned)
                .or_else(|| book_hit.map(|h| h.name));
            (final_eco, final_name)
        }
        (eco_opt, name_opt, None) => (eco_opt.map(str::to_owned), name_opt.map(str::to_owned)),
    };

    tx.execute(
        "INSERT INTO games (
           uuid, original_pgn, normalized_pgn, start_fen,
           white, black, white_elo, black_elo,
           played_date, utc_time, result, termination,
           user_color, platform, site_link,
           time_control, base_seconds, increment_seconds,
           eco, opening_name, ply_count,
           import_source, batch_id,
           moves_hash, identity_hash, content_hash,
           version_group_id, is_primary,
           created_at, updated_at
         ) VALUES (
           ?1, ?2, ?3, ?4,
           ?5, ?6, ?7, ?8,
           ?9, ?10, ?11, ?12,
           ?13, ?14, ?15,
           ?16, ?17, ?18,
           ?19, ?20, ?21,
           ?22, ?23,
           ?24, ?25, ?26,
           ?27, ?28,
           ?29, ?29
         );",
        params![
            game_uuid,
            &game.original_pgn,
            &game.normalized_pgn,
            &game.start_fen,
            &game.white,
            &game.black,
            game.white_elo,
            game.black_elo,
            &game.played_date,
            &game.utc_time,
            &game.result,
            &game.termination,
            user_color,
            &game.platform,
            &game.site_link,
            tc_raw,
            base_secs,
            inc_secs,
            &resolved_eco,
            &resolved_opening_name,
            game.ply_count as i64,
            import_source,
            batch_id,
            &game.hashes.moves_hash,
            &game.hashes.identity_hash,
            &game.hashes.content_hash,
            version_group_id,
            i64::from(is_primary),
            now,
        ],
    )
    .map_err(|e| AppError::internal("Failed to insert game row.", Some(e.to_string())))?;

    let game_id = tx.last_insert_rowid();

    {
        let mut tag_stmt = tx
            .prepare("INSERT OR REPLACE INTO game_tags (game_id, name, value) VALUES (?1, ?2, ?3);")
            .map_err(|e| {
                AppError::internal("Failed to prepare game_tags insert.", Some(e.to_string()))
            })?;
        for (name, value) in &game.tags {
            tag_stmt
                .execute(params![game_id, name, value])
                .map_err(|e| {
                    AppError::internal("Failed to insert game tag.", Some(e.to_string()))
                })?;
        }
    }

    {
        let mut move_stmt = tx
            .prepare(
                "INSERT INTO moves (
                   game_id, ply, san, uci, fen_before, position_key,
                   clock_after_ms, time_spent_ms, comment, nags, foreign_eval,
                   material_white, material_black
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13);",
            )
            .map_err(|e| {
                AppError::internal("Failed to prepare moves insert.", Some(e.to_string()))
            })?;

        for mv in &game.moves {
            let nags_json = if mv.nags.is_empty() {
                None
            } else {
                serde_json::to_string(&mv.nags).ok()
            };
            move_stmt
                .execute(params![
                    game_id,
                    mv.ply,
                    &mv.san,
                    &mv.uci,
                    &mv.fen_before,
                    &mv.position_key,
                    mv.clock_after_ms,
                    mv.time_spent_ms,
                    &mv.comment,
                    nags_json,
                    &mv.foreign_eval,
                    mv.material_white,
                    mv.material_black,
                ])
                .map_err(|e| {
                    AppError::internal("Failed to insert move row.", Some(e.to_string()))
                })?;
        }
    }

    Ok(game_id)
}

fn merge_clocks_and_comments(
    tx: &Transaction<'_>,
    existing_game_id: i64,
    incoming: &ParsedGame,
    now: &str,
) -> AppResult<(usize, usize)> {
    let mut clocks_added = 0usize;
    let mut comments_added = 0usize;
    let mut last_white_clk: Option<i64> = None;
    let mut last_black_clk: Option<i64> = None;

    let mut select_stmt = tx
        .prepare(
            "SELECT clock_after_ms, time_spent_ms, comment, nags, foreign_eval \
             FROM moves WHERE game_id = ?1 AND ply = ?2;",
        )
        .map_err(|e| {
            AppError::internal(
                "Failed to prepare existing move lookup.",
                Some(e.to_string()),
            )
        })?;

    let mut update_stmt = tx
        .prepare(
            "UPDATE moves \
             SET clock_after_ms = ?1, time_spent_ms = ?2, comment = ?3, \
                 nags = ?4, foreign_eval = ?5 \
             WHERE game_id = ?6 AND ply = ?7;",
        )
        .map_err(|e| {
            AppError::internal("Failed to prepare move merge update.", Some(e.to_string()))
        })?;

    struct ExistingMoveRow {
        clock_after_ms: Option<i64>,
        time_spent_ms: Option<i64>,
        comment: Option<String>,
        nags: Option<String>,
        foreign_eval: Option<String>,
    }

    for mv in &incoming.moves {
        let existing: Option<ExistingMoveRow> = select_stmt
            .query_row(params![existing_game_id, mv.ply], |r| {
                Ok(ExistingMoveRow {
                    clock_after_ms: r.get(0)?,
                    time_spent_ms: r.get(1)?,
                    comment: r.get(2)?,
                    nags: r.get(3)?,
                    foreign_eval: r.get(4)?,
                })
            })
            .optional()
            .map_err(|e| {
                AppError::internal(
                    "Failed to query existing move for merge.",
                    Some(e.to_string()),
                )
            })?;

        let Some(ExistingMoveRow {
            clock_after_ms: ex_clk,
            time_spent_ms: ex_spent,
            comment: ex_comment,
            nags: ex_nags,
            foreign_eval: ex_foreign_eval,
        }) = existing
        else {
            continue;
        };

        let mut new_clk = ex_clk;
        let mut new_spent = ex_spent;
        if new_clk.is_none()
            && let Some(inc_clk) = mv.clock_after_ms
        {
            new_clk = Some(inc_clk);
            let prev = match mv.color {
                MoveColor::White => last_white_clk,
                MoveColor::Black => last_black_clk,
            };
            new_spent = compute_time_spent_ms(prev, inc_clk, incoming.time_control.as_ref());
            clocks_added += 1;
        }
        if let Some(c) = new_clk {
            match mv.color {
                MoveColor::White => last_white_clk = Some(c),
                MoveColor::Black => last_black_clk = Some(c),
            }
        }

        let new_comment = match (
            ex_comment
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            mv.comment
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            (None, Some(inc)) => {
                comments_added += 1;
                Some(inc.to_owned())
            }
            (Some(ex), Some(inc)) if !ex.contains(inc) => {
                comments_added += 1;
                Some(format!("{ex} | {inc}"))
            }
            _ => ex_comment,
        };

        let mut merged_nags: Vec<u8> = ex_nags
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<u8>>(s).ok())
            .unwrap_or_default();
        for &n in &mv.nags {
            if !merged_nags.contains(&n) {
                merged_nags.push(n);
            }
        }
        let new_nags = if merged_nags.is_empty() {
            None
        } else {
            serde_json::to_string(&merged_nags).ok()
        };

        let new_foreign_eval = ex_foreign_eval.or_else(|| mv.foreign_eval.clone());

        update_stmt
            .execute(params![
                new_clk,
                new_spent,
                new_comment,
                new_nags,
                new_foreign_eval,
                existing_game_id,
                mv.ply,
            ])
            .map_err(|e| {
                AppError::internal("Failed to update merged move.", Some(e.to_string()))
            })?;
    }

    drop(select_stmt);
    drop(update_stmt);

    // Update normalized_pgn/content_hash only if the incoming hash doesn't collide with another row.
    let new_content_hash = compute_content_hash(&incoming.normalized_pgn);
    let collision: Option<i64> = tx
        .query_row(
            "SELECT id FROM games \
             WHERE identity_hash = ?1 AND content_hash = ?2 AND id != ?3;",
            params![
                &incoming.hashes.identity_hash,
                &new_content_hash,
                existing_game_id
            ],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| {
            AppError::internal(
                "Failed to check merge content_hash collision.",
                Some(e.to_string()),
            )
        })?;

    if collision.is_none() && (clocks_added > 0 || comments_added > 0) {
        tx.execute(
            "UPDATE games SET normalized_pgn = ?1, content_hash = ?2, updated_at = ?3 WHERE id = ?4;",
            params![&incoming.normalized_pgn, &new_content_hash, now, existing_game_id],
        )
        .map_err(|e| {
            AppError::internal("Failed to update merged game metadata.", Some(e.to_string()))
        })?;
    } else if clocks_added > 0 || comments_added > 0 {
        tx.execute(
            "UPDATE games SET updated_at = ?1 WHERE id = ?2;",
            params![now, existing_game_id],
        )
        .map_err(|e| {
            AppError::internal(
                "Failed to touch updated_at after merge.",
                Some(e.to_string()),
            )
        })?;
    }

    Ok((clocks_added, comments_added))
}
