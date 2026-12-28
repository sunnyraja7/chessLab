// SPDX-License-Identifier: GPL-3.0-or-later

//! Mistake-to-puzzle extraction, validation, SM-2 spaced repetition, interactive
//! attempt recording, first-try statistics, and recycle-bin lifecycle
//! (`docs/SPEC.md` Parts 3.7, 3.8 F3, 10, 11; `docs/DECISIONS.md` ADR-013).

pub mod date;
pub mod scheduler;
pub mod validate;

use std::time::SystemTime;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::format_utc_rfc3339;

pub use self::date::{IsoDate, today_utc_date, utc_date_from_system_time};
pub use self::scheduler::{
    AttemptOutcome, CLEAN_EASE_DELTA, DEFAULT_DAILY_NEW_LIMIT, DEFAULT_EASE, FAIL_EASE_DELTA,
    MAX_EASE, MIN_EASE, OrderedQueueEntry, QueueBucket, QueueCandidate, Sm2State, Sm2Update,
    apply_sm2, order_queue,
};
pub use self::validate::{
    ACCEPTED_MOVE_TOLERANCE, AcceptedJson, AcceptedPosition, CANDIDATE_MIN_LOSS, CandidateMove,
    DEFAULT_MAX_VERIFICATION_NODES, DifficultyInputs, MAX_ACCEPTED_MOVES, MAX_SOLVER_MOVES,
    REJECT_NON_ACCEPTED_GAP, SearchLine, SolutionJson, ValidatedPuzzle, ValidationDecision,
    ValidationRejectReason, adjust_difficulty_for_owner_rate, compute_difficulty,
    expected_score_cp, expected_score_mate, extend_puzzle_line, extract_candidates_from_db,
    is_puzzle_candidate, is_quiet_move, serialize_accepted_json, serialize_solution_json,
    validate_search_lines, verification_node_budget, verification_node_budget_with_cap,
};

/// `activity_log.kind` written whenever an interactive puzzle attempt is recorded.
pub const ACTIVITY_KIND_PUZZLE_ATTEMPT: &str = "puzzle_attempt";

/// Lifecycle status matching `puzzles.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PuzzleStatus {
    Active,
    Suspended,
    Invalid,
}

impl PuzzleStatus {
    /// Returns the SQLite wire value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Invalid => "invalid",
        }
    }

    /// Parses `"active"`, `"suspended"`, or `"invalid"`.
    pub fn parse(raw: &str) -> AppResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "active" => Ok(Self::Active),
            "suspended" => Ok(Self::Suspended),
            "invalid" => Ok(Self::Invalid),
            other => Err(AppError::invalid_input(
                "Invalid puzzle status.",
                Some(format!("status={other}")),
            )),
        }
    }
}

/// Full puzzle record persisted in `puzzles`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PuzzleRecord {
    pub id: i64,
    pub fen: String,
    pub side: String,
    pub solution_json: String,
    pub accepted_json: String,
    pub explanation_json: Option<String>,
    pub themes: Option<String>,
    pub difficulty: Option<u8>,
    pub source_game_id: Option<i64>,
    pub source_ply: Option<i64>,
    pub status: PuzzleStatus,
    pub sm2: Sm2State,
    pub created_at: String,
}

/// Metadata passed when inserting a newly validated puzzle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPuzzleInput {
    pub fen: String,
    pub side: String,
    pub solution_moves_uci: Vec<String>,
    pub root_accepted_uci: Vec<String>,
    pub accepted_by_solver_ply: Vec<Vec<String>>,
    pub explanation_json: Option<String>,
    pub themes: Option<String>,
    pub difficulty: Option<u8>,
    pub source_game_id: Option<i64>,
    pub source_ply: Option<i64>,
    /// Optional initial due date; `None` defaults to `today_utc_date()` (new puzzles due today).
    pub due_date: Option<IsoDate>,
}

/// Input recorded from an interactive puzzle attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttemptInput {
    pub puzzle_id: i64,
    /// `true` when the solver completed the solution line without failing first.
    pub solved: bool,
    /// `true` when the solver requested a hint during this attempt.
    pub used_hint: bool,
    /// `true` when the solver clicked "Show solution" (always counts as fail, Part 10).
    pub showed_solution: bool,
    pub duration_ms: Option<i64>,
}

/// Outcome persisted by [`record_attempt`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct AttemptResult {
    pub attempt_id: i64,
    pub puzzle_id: i64,
    pub outcome: AttemptOutcome,
    pub next_state: Sm2State,
    pub repeat_this_session: bool,
    pub attempted_at: String,
}

/// An active puzzle bundled with its queue priority bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct QueuedPuzzle {
    pub bucket: QueueBucket,
    pub puzzle: PuzzleRecord,
}

/// Aggregate puzzle statistics matching `docs/SPEC.md` Part 11.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PuzzleStats {
    pub active_puzzles: usize,
    pub suspended_puzzles: usize,
    pub first_tries: usize,
    pub first_try_clean_solves: usize,
    /// `first_try_clean_solves / first_tries * 100`, or `None` when `first_tries == 0` ("—").
    pub success_rate_pct: Option<f64>,
    pub total_attempts: usize,
}

/// Inserts a validated puzzle into `puzzles`, defaulting `due_date` to today (Part 10).
///
/// Uses deterministic compact JSON for `solution_json` and `accepted_json` (`ADR-013`).
/// Returns `Ok(puzzle)` whether inserted fresh or matched against an existing `(fen, solution_json)`.
pub fn insert_puzzle(conn: &Connection, input: &NewPuzzleInput) -> AppResult<PuzzleRecord> {
    let side = input.side.trim().to_ascii_lowercase();
    if side != "white" && side != "black" {
        return Err(AppError::invalid_input(
            "Puzzle side must be \"white\" or \"black\".",
            Some(format!("side={side}")),
        ));
    }
    if let Some(d) = input.difficulty
        && !(1..=5).contains(&d)
    {
        return Err(AppError::invalid_input(
            "Puzzle difficulty must be between 1 and 5.",
            Some(format!("difficulty={d}")),
        ));
    }

    let solution_json = serialize_solution_json(&input.solution_moves_uci)?;
    let accepted_json =
        serialize_accepted_json(&input.root_accepted_uci, &input.accepted_by_solver_ply)?;
    let due_date = input
        .due_date
        .unwrap_or_else(today_utc_date)
        .to_iso_string();
    let created_at = format_utc_rfc3339(SystemTime::now());

    conn.execute(
        "INSERT OR IGNORE INTO puzzles ( \
           fen, side, solution_json, accepted_json, explanation_json, themes, \
           difficulty, source_game_id, source_ply, status, \
           ease, interval_days, repetitions, lapses, due_date, created_at \
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'active', ?10, 0, 0, 0, ?11, ?12);",
        params![
            input.fen.trim(),
            &side,
            &solution_json,
            &accepted_json,
            input.explanation_json.as_deref(),
            input.themes.as_deref(),
            input.difficulty.map(i64::from),
            input.source_game_id,
            input.source_ply,
            DEFAULT_EASE,
            &due_date,
            &created_at,
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "insert puzzle"))?;

    let id: i64 = conn
        .query_row(
            "SELECT id FROM puzzles WHERE fen = ?1 AND solution_json = ?2;",
            params![input.fen.trim(), &solution_json],
            |r| r.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "lookup inserted puzzle"))?;
    get_puzzle(conn, id)
}

/// Loads a single puzzle by ID.
pub fn get_puzzle(conn: &Connection, puzzle_id: i64) -> AppResult<PuzzleRecord> {
    let row = conn
        .query_row(
            "SELECT id, fen, side, solution_json, accepted_json, explanation_json, themes, \
                    difficulty, source_game_id, source_ply, status, \
                    ease, interval_days, repetitions, lapses, due_date, created_at \
             FROM puzzles WHERE id = ?1;",
            params![puzzle_id],
            map_puzzle_row,
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "get puzzle"))?
        .ok_or_else(|| {
            AppError::not_found("Puzzle not found.", Some(format!("puzzle_id={puzzle_id}")))
        })?;
    decode_puzzle_row(row)
}

/// Lists puzzles, optionally filtered by status.
pub fn list_puzzles(
    conn: &Connection,
    status: Option<PuzzleStatus>,
) -> AppResult<Vec<PuzzleRecord>> {
    let raw_rows: Vec<RawPuzzleRow> = match status {
        Some(s) => {
            let mut stmt = conn
                .prepare(
                    "SELECT id, fen, side, solution_json, accepted_json, explanation_json, themes, \
                            difficulty, source_game_id, source_ply, status, \
                            ease, interval_days, repetitions, lapses, due_date, created_at \
                     FROM puzzles WHERE status = ?1 ORDER BY created_at ASC, id ASC;",
                )
                .map_err(|err| map_rusqlite_error(err, "prepare list puzzles by status"))?;
            let iter = stmt
                .query_map(params![s.as_str()], map_puzzle_row)
                .map_err(|err| map_rusqlite_error(err, "query list puzzles by status"))?;
            iter.collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read puzzle row"))?
        }
        None => {
            let mut stmt = conn
                .prepare(
                    "SELECT id, fen, side, solution_json, accepted_json, explanation_json, themes, \
                            difficulty, source_game_id, source_ply, status, \
                            ease, interval_days, repetitions, lapses, due_date, created_at \
                     FROM puzzles ORDER BY created_at ASC, id ASC;",
                )
                .map_err(|err| map_rusqlite_error(err, "prepare list puzzles"))?;
            let iter = stmt
                .query_map([], map_puzzle_row)
                .map_err(|err| map_rusqlite_error(err, "query list puzzles"))?;
            iter.collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read puzzle row"))?
        }
    };

    raw_rows.into_iter().map(decode_puzzle_row).collect()
}

/// Returns today's ordered puzzle queue of active puzzles:
/// overdue (most lapses first) -> due -> new (capped at `new_limit`, default 10).
pub fn get_daily_queue(
    conn: &Connection,
    today: IsoDate,
    new_limit: usize,
) -> AppResult<Vec<QueuedPuzzle>> {
    let mut stmt = conn
        .prepare(
            "SELECT p.id, p.due_date, p.repetitions, p.lapses, p.interval_days, \
                    COUNT(a.id), p.created_at \
             FROM puzzles p \
             LEFT JOIN puzzle_attempts a ON a.puzzle_id = p.id \
             WHERE p.status = 'active' \
             GROUP BY p.id;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare daily puzzle queue query"))?;

    let candidates: Vec<QueueCandidate> = stmt
        .query_map([], |r| {
            Ok(QueueCandidate {
                id: r.get(0)?,
                due_date: r.get(1)?,
                repetitions: u32::try_from(r.get::<_, i64>(2)?.max(0)).unwrap_or(0),
                lapses: u32::try_from(r.get::<_, i64>(3)?.max(0)).unwrap_or(0),
                interval_days: u32::try_from(r.get::<_, i64>(4)?.max(0)).unwrap_or(0),
                attempt_count: u64::try_from(r.get::<_, i64>(5)?.max(0)).unwrap_or(0),
                created_at: r.get(6)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query daily puzzle queue"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read queue candidate row"))?;

    let ordered = order_queue(&candidates, today, new_limit);
    let mut out = Vec::with_capacity(ordered.len());
    for entry in ordered {
        let puzzle = get_puzzle(conn, entry.puzzle_id)?;
        out.push(QueuedPuzzle {
            bucket: entry.bucket,
            puzzle,
        });
    }
    Ok(out)
}

/// Records an interactive attempt atomically:
/// - rejects attempts on non-active (suspended/invalid) puzzles,
/// - treats `"Show solution"` as a fail,
/// - writes `puzzle_attempts` and `activity_log`,
/// - updates the puzzle's SM-2 scheduling columns.
pub fn record_attempt(
    conn: &mut Connection,
    input: AttemptInput,
    today: IsoDate,
    attempted_at_override: Option<&str>,
) -> AppResult<AttemptResult> {
    let attempted_at = match attempted_at_override {
        Some(ts) => ts.to_string(),
        None => format_utc_rfc3339(SystemTime::now()),
    };

    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin puzzle attempt tx"))?;

    let puzzle = get_puzzle(&tx, input.puzzle_id)?;
    if puzzle.status != PuzzleStatus::Active {
        return Err(AppError::with_default_recovery(
            ErrorCode::InvalidInput,
            "Cannot record an attempt for a suspended or invalid puzzle.",
            Some(format!(
                "puzzle_id={} status={}",
                puzzle.id,
                puzzle.status.as_str()
            )),
        ));
    }

    let outcome = AttemptOutcome::from_flags(input.solved, input.used_hint, input.showed_solution);
    let stored_solved = i64::from(outcome != AttemptOutcome::Fail);
    let stored_used_hint = i64::from(input.used_hint);
    let duration_ms = input.duration_ms.filter(|&d| d >= 0);

    let update = apply_sm2(&puzzle.sm2, outcome, today);

    tx.execute(
        "INSERT INTO puzzle_attempts (puzzle_id, solved, used_hint, duration_ms, attempted_at) \
         VALUES (?1, ?2, ?3, ?4, ?5);",
        params![
            puzzle.id,
            stored_solved,
            stored_used_hint,
            duration_ms,
            &attempted_at
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "insert puzzle_attempts"))?;
    let attempt_id = tx.last_insert_rowid();

    tx.execute(
        "UPDATE puzzles \
         SET ease = ?1, interval_days = ?2, repetitions = ?3, lapses = ?4, due_date = ?5 \
         WHERE id = ?6;",
        params![
            update.next_state.ease,
            i64::from(update.next_state.interval_days),
            i64::from(update.next_state.repetitions),
            i64::from(update.next_state.lapses),
            update.next_state.due_date.as_deref(),
            puzzle.id,
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "update puzzle SM-2 state"))?;

    tx.execute(
        "INSERT INTO activity_log (kind, ref_id, at) VALUES (?1, ?2, ?3);",
        params![ACTIVITY_KIND_PUZZLE_ATTEMPT, puzzle.id, &attempted_at],
    )
    .map_err(|err| map_rusqlite_error(err, "insert puzzle activity_log"))?;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit puzzle attempt tx"))?;

    Ok(AttemptResult {
        attempt_id,
        puzzle_id: puzzle.id,
        outcome,
        next_state: update.next_state,
        repeat_this_session: update.repeat_this_session,
        attempted_at,
    })
}

/// Computes Part 11 puzzle statistics across active puzzles.
///
/// Success rate is strictly `first-try clean solves / first tries * 100`
/// (excluding suspended/invalid puzzles from recycled games, Part 3.7).
pub fn puzzle_stats(conn: &Connection) -> AppResult<PuzzleStats> {
    let active_i64: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM puzzles WHERE status = 'active';",
            [],
            |r| r.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "count active puzzles"))?;
    let suspended_i64: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM puzzles WHERE status = 'suspended';",
            [],
            |r| r.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "count suspended puzzles"))?;
    let total_attempts_i64: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM puzzle_attempts a \
             JOIN puzzles p ON p.id = a.puzzle_id \
             WHERE p.status = 'active';",
            [],
            |r| r.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "count active puzzle attempts"))?;

    // Earliest attempt per active puzzle ordered by (attempted_at ASC, id ASC).
    let (first_tries_i64, clean_i64): (i64, i64) = conn
        .query_row(
            "WITH ranked AS ( \
               SELECT a.puzzle_id, a.solved, a.used_hint, \
                      ROW_NUMBER() OVER ( \
                        PARTITION BY a.puzzle_id ORDER BY a.attempted_at ASC, a.id ASC \
                      ) AS rn \
               FROM puzzle_attempts a \
               JOIN puzzles p ON p.id = a.puzzle_id \
               WHERE p.status = 'active' \
             ) \
             SELECT COUNT(*), \
                    COALESCE(SUM(CASE WHEN solved = 1 AND used_hint = 0 THEN 1 ELSE 0 END), 0) \
             FROM ranked WHERE rn = 1;",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|err| map_rusqlite_error(err, "compute first-try puzzle success rate"))?;

    let first_tries = usize::try_from(first_tries_i64.max(0)).unwrap_or(0);
    let first_try_clean_solves = usize::try_from(clean_i64.max(0)).unwrap_or(0);
    let success_rate_pct =
        (first_tries > 0).then_some(first_try_clean_solves as f64 / first_tries as f64 * 100.0);

    Ok(PuzzleStats {
        active_puzzles: usize::try_from(active_i64.max(0)).unwrap_or(0),
        suspended_puzzles: usize::try_from(suspended_i64.max(0)).unwrap_or(0),
        first_tries,
        first_try_clean_solves,
        success_rate_pct,
        total_attempts: usize::try_from(total_attempts_i64.max(0)).unwrap_or(0),
    })
}

/// Suspends active puzzles linked to a recycled (soft-deleted) game (Part 3.7).
/// Leaves already-`invalid` puzzles untouched.
pub fn suspend_for_recycled_game(conn: &Connection, game_id: i64) -> AppResult<usize> {
    let changed = conn
        .execute(
            "UPDATE puzzles SET status = 'suspended' \
             WHERE source_game_id = ?1 AND status = 'active';",
            params![game_id],
        )
        .map_err(|err| map_rusqlite_error(err, "suspend puzzles for recycled game"))?;
    Ok(changed)
}

/// Restores suspended puzzles linked to a restored game back to `active` (Part 3.7).
/// Leaves `invalid` puzzles untouched.
pub fn restore_for_game(conn: &Connection, game_id: i64) -> AppResult<usize> {
    let changed = conn
        .execute(
            "UPDATE puzzles SET status = 'active' \
             WHERE source_game_id = ?1 AND status = 'suspended';",
            params![game_id],
        )
        .map_err(|err| map_rusqlite_error(err, "restore puzzles for game"))?;
    Ok(changed)
}

/// Permanently deletes all puzzles (and cascaded `puzzle_attempts`) linked to `game_id` (Part 3.7).
pub fn delete_for_game(conn: &Connection, game_id: i64) -> AppResult<usize> {
    let changed = conn
        .execute(
            "DELETE FROM puzzles WHERE source_game_id = ?1;",
            params![game_id],
        )
        .map_err(|err| map_rusqlite_error(err, "delete puzzles for game"))?;
    Ok(changed)
}

struct RawPuzzleRow {
    id: i64,
    fen: String,
    side: String,
    solution_json: String,
    accepted_json: String,
    explanation_json: Option<String>,
    themes: Option<String>,
    difficulty: Option<i64>,
    source_game_id: Option<i64>,
    source_ply: Option<i64>,
    status: String,
    ease: f64,
    interval_days: i64,
    repetitions: i64,
    lapses: i64,
    due_date: Option<String>,
    created_at: String,
}

fn map_puzzle_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawPuzzleRow> {
    Ok(RawPuzzleRow {
        id: r.get(0)?,
        fen: r.get(1)?,
        side: r.get(2)?,
        solution_json: r.get(3)?,
        accepted_json: r.get(4)?,
        explanation_json: r.get(5)?,
        themes: r.get(6)?,
        difficulty: r.get(7)?,
        source_game_id: r.get(8)?,
        source_ply: r.get(9)?,
        status: r.get(10)?,
        ease: r.get(11)?,
        interval_days: r.get(12)?,
        repetitions: r.get(13)?,
        lapses: r.get(14)?,
        due_date: r.get(15)?,
        created_at: r.get(16)?,
    })
}

fn decode_puzzle_row(row: RawPuzzleRow) -> AppResult<PuzzleRecord> {
    Ok(PuzzleRecord {
        id: row.id,
        fen: row.fen,
        side: row.side,
        solution_json: row.solution_json,
        accepted_json: row.accepted_json,
        explanation_json: row.explanation_json,
        themes: row.themes,
        difficulty: row.difficulty.and_then(|d| u8::try_from(d).ok()),
        source_game_id: row.source_game_id,
        source_ply: row.source_ply,
        status: PuzzleStatus::parse(&row.status)?,
        sm2: Sm2State {
            ease: row.ease,
            interval_days: u32::try_from(row.interval_days.max(0)).unwrap_or(0),
            repetitions: u32::try_from(row.repetitions.max(0)).unwrap_or(0),
            lapses: u32::try_from(row.lapses.max(0)).unwrap_or(0),
            due_date: row.due_date,
        },
        created_at: row.created_at,
    })
}
