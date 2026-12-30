// SPDX-License-Identifier: GPL-3.0-or-later

//! Persistent SQLite analysis queue (`analysis_jobs`) with priority, pause/resume
//! at position granularity, cancellation, retry tracking, and startup recovery
//! (`docs/SPEC.md` Parts 3.9 K–L, 4.8, 6.2–6.3; `docs/DECISIONS.md` ADR-013).

use std::time::SystemTime;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::engine::AnalysisProfile;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::logging::format_utc_rfc3339;

/// Persistent lifecycle states matching `analysis_jobs.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

impl JobStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn parse(raw: &str) -> AppResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "paused" => Ok(Self::Paused),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            other => Err(AppError::internal(
                "Invalid analysis job status stored in database.",
                Some(format!("status={other}")),
            )),
        }
    }

    /// Returns `true` if this status participates in the `one_active_job` partial unique index.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running | Self::Paused)
    }
}

/// Row from `analysis_jobs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AnalysisJob {
    pub id: i64,
    pub game_id: i64,
    pub profile_json: String,
    pub priority: i32,
    pub status: JobStatus,
    /// 0-based index into the game's ordered `moves` list (`0` = next move is ply 1).
    pub next_ply: usize,
    pub attempts: u32,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl AnalysisJob {
    /// Parses and validates `profile_json` into an [`AnalysisProfile`].
    pub fn parse_profile(&self) -> AppResult<AnalysisProfile> {
        let profile: AnalysisProfile = serde_json::from_str(&self.profile_json).map_err(|err| {
            AppError::invalid_input(
                "Stored analysis job profile could not be parsed.",
                Some(format!("job_id={}: {err}", self.id)),
            )
        })?;
        profile.validate()?;
        Ok(profile)
    }
}

/// Aggregate job counts across all queue statuses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct QueueSummary {
    pub queued: u64,
    pub running: u64,
    pub paused: u64,
    pub done: u64,
    pub failed: u64,
    pub cancelled: u64,
    pub total: u64,
}

/// Outcome of batch-enqueueing multiple game IDs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BatchEnqueueResult {
    pub enqueued: Vec<AnalysisJob>,
    pub skipped_active: Vec<i64>,
    pub failed: Vec<BatchEnqueueFailure>,
}

/// Single failed entry inside [`BatchEnqueueResult`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BatchEnqueueFailure {
    pub game_id: i64,
    pub error: AppError,
}

/// Row transition counts produced by [`recover_interrupted_jobs`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoverySummary {
    pub jobs_requeued: u64,
    pub runs_marked_partial: u64,
    pub games_status_synced: u64,
}

/// Enqueues a single non-deleted game for analysis, respecting the `one_active_job` partial index.
///
/// Keeps `games.analysis_status = 'complete'` when the game already has a complete current run
/// (`ADR-013` #5); otherwise sets it to `'queued'`.
pub fn enqueue_game(
    conn: &mut Connection,
    game_id: i64,
    profile: AnalysisProfile,
    priority: i32,
) -> AppResult<AnalysisJob> {
    profile.validate()?;
    let profile_json = serde_json::to_string(&profile).map_err(|err| {
        AppError::internal(
            "Failed to serialize analysis profile.",
            Some(err.to_string()),
        )
    })?;
    let now_ts = format_utc_rfc3339(SystemTime::now());

    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin enqueue game transaction"))?;

    let game_exists: Option<Option<String>> = tx
        .query_row(
            "SELECT deleted_at FROM games WHERE id = ?1;",
            params![game_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "check game exists for enqueue"))?;

    match game_exists {
        None => {
            return Err(AppError::not_found(
                "Game not found.",
                Some(format!("game_id={game_id}")),
            ));
        }
        Some(Some(_)) => {
            return Err(AppError::invalid_input(
                "Cannot enqueue a game that is in the recycle bin.",
                Some(format!("game_id={game_id}")),
            ));
        }
        Some(None) => {}
    }

    let insert_result = tx.execute(
        "INSERT INTO analysis_jobs ( \
           game_id, profile_json, priority, status, next_ply, attempts, last_error, created_at, updated_at \
         ) VALUES (?1, ?2, ?3, 'queued', 0, 0, NULL, ?4, ?4);",
        params![game_id, &profile_json, priority, &now_ts],
    );

    if let Err(err) = insert_result {
        if let rusqlite::Error::SqliteFailure(ffi_err, _) = &err
            && ffi_err.code == rusqlite::ffi::ErrorCode::ConstraintViolation
        {
            return Err(AppError::with_default_recovery(
                ErrorCode::InvalidInput,
                "An analysis job is already active for this game.",
                Some(format!("game_id={game_id}")),
            ));
        }
        return Err(map_rusqlite_error(err, "insert analysis job"));
    }

    let job_id = tx.last_insert_rowid();
    sync_game_analysis_status(&tx, game_id, &now_ts)?;
    let job = get_job(&tx, job_id)?;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit enqueue game transaction"))?;
    Ok(job)
}

/// Enqueues multiple games in one call without letting active duplicates or bad IDs abort the batch.
pub fn enqueue_batch(
    conn: &mut Connection,
    game_ids: &[i64],
    profile: AnalysisProfile,
    priority: i32,
) -> AppResult<BatchEnqueueResult> {
    profile.validate()?;
    let mut result = BatchEnqueueResult::default();

    for &game_id in game_ids {
        match enqueue_game(conn, game_id, profile, priority) {
            Ok(job) => result.enqueued.push(job),
            Err(err)
                if err.code == ErrorCode::InvalidInput
                    && err.message.contains("already active") =>
            {
                result.skipped_active.push(game_id);
            }
            Err(err) => result.failed.push(BatchEnqueueFailure {
                game_id,
                error: err,
            }),
        }
    }

    Ok(result)
}

/// Fetches a single job by ID.
pub fn get_job(conn: &Connection, job_id: i64) -> AppResult<AnalysisJob> {
    let row = conn
        .query_row(
            "SELECT id, game_id, profile_json, priority, status, next_ply, attempts, \
                    last_error, created_at, updated_at \
             FROM analysis_jobs WHERE id = ?1;",
            params![job_id],
            map_job_row,
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "get analysis job"))?
        .ok_or_else(|| {
            AppError::not_found("Analysis job not found.", Some(format!("job_id={job_id}")))
        })?;
    decode_job_row(row)
}

/// Lists all jobs ordered by lifecycle priority (`running`, `queued`, `paused`, `failed`,
/// `done`, `cancelled`), then `priority DESC`, `created_at ASC`, `id ASC`.
pub fn list_queue_jobs(conn: &Connection) -> AppResult<Vec<AnalysisJob>> {
    let mut stmt = conn
        .prepare(
            "SELECT id, game_id, profile_json, priority, status, next_ply, attempts, \
                    last_error, created_at, updated_at \
             FROM analysis_jobs \
             ORDER BY CASE status \
                        WHEN 'running' THEN 0 \
                        WHEN 'queued' THEN 1 \
                        WHEN 'paused' THEN 2 \
                        WHEN 'failed' THEN 3 \
                        WHEN 'done' THEN 4 \
                        WHEN 'cancelled' THEN 5 \
                        ELSE 6 \
                      END ASC, \
                      priority DESC, created_at ASC, id ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare list analysis jobs"))?;

    let raw_rows: Vec<RawJobRow> = stmt
        .query_map([], map_job_row)
        .map_err(|err| map_rusqlite_error(err, "query list analysis jobs"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read analysis job row"))?;

    raw_rows.into_iter().map(decode_job_row).collect()
}

/// Returns per-status job counts across `analysis_jobs`.
pub fn queue_summary(conn: &Connection) -> AppResult<QueueSummary> {
    let mut stmt = conn
        .prepare("SELECT status, COUNT(*) FROM analysis_jobs GROUP BY status;")
        .map_err(|err| map_rusqlite_error(err, "prepare queue summary query"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|err| map_rusqlite_error(err, "query queue summary"))?;

    let mut summary = QueueSummary::default();
    for row in rows {
        let (status_raw, count_i64) =
            row.map_err(|err| map_rusqlite_error(err, "read queue summary row"))?;
        let count = u64::try_from(count_i64.max(0)).unwrap_or(0);
        match JobStatus::parse(&status_raw)? {
            JobStatus::Queued => summary.queued = count,
            JobStatus::Running => summary.running = count,
            JobStatus::Paused => summary.paused = count,
            JobStatus::Done => summary.done = count,
            JobStatus::Failed => summary.failed = count,
            JobStatus::Cancelled => summary.cancelled = count,
        }
        summary.total = summary.total.saturating_add(count);
    }

    Ok(summary)
}

/// Updates priority for a queued, running, or paused job (higher runs sooner).
pub fn update_job_priority(
    conn: &Connection,
    job_id: i64,
    priority: i32,
) -> AppResult<AnalysisJob> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let changed = conn
        .execute(
            "UPDATE analysis_jobs SET priority = ?1, updated_at = ?2 WHERE id = ?3;",
            params![priority, &now_ts, job_id],
        )
        .map_err(|err| map_rusqlite_error(err, "update analysis job priority"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Analysis job not found.",
            Some(format!("job_id={job_id}")),
        ));
    }
    get_job(conn, job_id)
}

/// Atomically claims the highest-priority `queued` job (`priority DESC, created_at ASC, id ASC`),
/// transitioning it to `running` and incrementing `attempts`.
pub fn claim_next_job(conn: &mut Connection) -> AppResult<Option<AnalysisJob>> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin claim next job tx"))?;

    let next_id: Option<i64> = tx
        .query_row(
            "SELECT id FROM analysis_jobs \
             WHERE status = 'queued' \
             ORDER BY priority DESC, created_at ASC, id ASC \
             LIMIT 1;",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "select next queued job"))?;

    let Some(job_id) = next_id else {
        tx.commit()
            .map_err(|err| map_rusqlite_error(err, "commit empty claim next job tx"))?;
        return Ok(None);
    };

    tx.execute(
        "UPDATE analysis_jobs \
         SET status = 'running', attempts = attempts + 1, updated_at = ?1 \
         WHERE id = ?2 AND status = 'queued';",
        params![&now_ts, job_id],
    )
    .map_err(|err| map_rusqlite_error(err, "mark claimed job running"))?;

    let job = get_job(&tx, job_id)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit claim next job tx"))?;
    Ok(Some(job))
}

/// Transitions a `queued` or `paused` job directly to `running` and increments `attempts`.
pub fn mark_job_running(conn: &Connection, job_id: i64) -> AppResult<AnalysisJob> {
    let job = get_job(conn, job_id)?;
    if job.status == JobStatus::Running {
        return Ok(job);
    }
    if !matches!(job.status, JobStatus::Queued | JobStatus::Paused) {
        return Err(AppError::invalid_input(
            "Only queued or paused jobs can be started.",
            Some(format!("job_id={job_id} status={}", job.status.as_str())),
        ));
    }
    let now_ts = format_utc_rfc3339(SystemTime::now());
    conn.execute(
        "UPDATE analysis_jobs \
         SET status = 'running', attempts = attempts + 1, updated_at = ?1 \
         WHERE id = ?2;",
        params![&now_ts, job_id],
    )
    .map_err(|err| map_rusqlite_error(err, "mark job running"))?;
    get_job(conn, job_id)
}

/// Updates the position-granularity resume cursor (`next_ply`) for a job.
pub fn update_job_progress(conn: &Connection, job_id: i64, next_ply: usize) -> AppResult<()> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let next_ply_i64 = i64::try_from(next_ply).unwrap_or(i64::MAX);
    let changed = conn
        .execute(
            "UPDATE analysis_jobs SET next_ply = ?1, updated_at = ?2 WHERE id = ?3;",
            params![next_ply_i64, &now_ts, job_id],
        )
        .map_err(|err| map_rusqlite_error(err, "update job next_ply"))?;
    if changed == 0 {
        return Err(AppError::not_found(
            "Analysis job not found.",
            Some(format!("job_id={job_id}")),
        ));
    }
    Ok(())
}

/// Pauses a `queued` or `running` job, preserving `next_ply` for resumption.
pub fn pause_job(conn: &mut Connection, job_id: i64) -> AppResult<AnalysisJob> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin pause job tx"))?;
    let job = get_job(&tx, job_id)?;

    match job.status {
        JobStatus::Paused => {
            tx.commit()
                .map_err(|err| map_rusqlite_error(err, "commit noop pause job tx"))?;
            return Ok(job);
        }
        JobStatus::Queued | JobStatus::Running => {}
        other => {
            return Err(AppError::invalid_input(
                "Only queued or running jobs can be paused.",
                Some(format!("job_id={job_id} status={}", other.as_str())),
            ));
        }
    }

    tx.execute(
        "UPDATE analysis_jobs SET status = 'paused', updated_at = ?1 WHERE id = ?2;",
        params![&now_ts, job_id],
    )
    .map_err(|err| map_rusqlite_error(err, "pause analysis job"))?;

    if job.status == JobStatus::Running {
        tx.execute(
            "UPDATE analysis_runs SET status = 'paused' WHERE game_id = ?1 AND status = 'running';",
            params![job.game_id],
        )
        .map_err(|err| map_rusqlite_error(err, "pause running analysis run"))?;
    }

    sync_game_analysis_status(&tx, job.game_id, &now_ts)?;
    let updated = get_job(&tx, job_id)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit pause job tx"))?;
    Ok(updated)
}

/// Resumes a `paused` job back to `queued`, preserving its `next_ply` cursor.
pub fn resume_job(conn: &mut Connection, job_id: i64) -> AppResult<AnalysisJob> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin resume job tx"))?;
    let job = get_job(&tx, job_id)?;

    if job.status != JobStatus::Paused {
        return Err(AppError::invalid_input(
            "Only paused jobs can be resumed.",
            Some(format!("job_id={job_id} status={}", job.status.as_str())),
        ));
    }

    tx.execute(
        "UPDATE analysis_jobs SET status = 'queued', updated_at = ?1 WHERE id = ?2;",
        params![&now_ts, job_id],
    )
    .map_err(|err| map_rusqlite_error(err, "resume analysis job"))?;

    sync_game_analysis_status(&tx, job.game_id, &now_ts)?;
    let updated = get_job(&tx, job_id)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit resume job tx"))?;
    Ok(updated)
}

/// Cancels a `queued`, `running`, or `paused` job and syncs any in-flight run to `partial`.
pub fn cancel_job(conn: &mut Connection, job_id: i64) -> AppResult<AnalysisJob> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin cancel job tx"))?;
    let job = get_job(&tx, job_id)?;

    if !job.status.is_active() {
        return Err(AppError::invalid_input(
            "Only queued, running, or paused jobs can be cancelled.",
            Some(format!("job_id={job_id} status={}", job.status.as_str())),
        ));
    }

    tx.execute(
        "UPDATE analysis_jobs SET status = 'cancelled', updated_at = ?1 WHERE id = ?2;",
        params![&now_ts, job_id],
    )
    .map_err(|err| map_rusqlite_error(err, "cancel analysis job"))?;

    tx.execute(
        "UPDATE analysis_runs SET status = 'partial' \
         WHERE game_id = ?1 AND status IN ('running', 'paused');",
        params![job.game_id],
    )
    .map_err(|err| map_rusqlite_error(err, "mark interrupted run partial on cancel"))?;

    sync_game_analysis_status(&tx, job.game_id, &now_ts)?;
    let updated = get_job(&tx, job_id)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit cancel job tx"))?;
    Ok(updated)
}

/// Marks a job `failed` with an error message (preserving `next_ply` and `attempts`).
/// If `attempts` has not yet been incremented for this failure (`attempts == 0`), increments it.
pub fn fail_job(conn: &mut Connection, job_id: i64, error_message: &str) -> AppResult<AnalysisJob> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin fail job tx"))?;
    let job = get_job(&tx, job_id)?;
    let next_attempts = if job.status == JobStatus::Running {
        job.attempts
    } else {
        job.attempts.saturating_add(1)
    };

    tx.execute(
        "UPDATE analysis_jobs \
         SET status = 'failed', attempts = ?1, last_error = ?2, updated_at = ?3 \
         WHERE id = ?4;",
        params![
            i64::from(next_attempts),
            error_message.trim(),
            &now_ts,
            job_id
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "mark job failed"))?;

    sync_game_analysis_status(&tx, job.game_id, &now_ts)?;
    let updated = get_job(&tx, job_id)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit fail job tx"))?;
    Ok(updated)
}

/// Re-queues a job after an engine cancellation or preemption without marking
/// it failed, preserving `next_ply` and clearing `last_error`.
/// If the user explicitly paused or cancelled the job in SQLite, that status is kept.
pub fn requeue_job_after_cancel(
    conn: &mut Connection,
    job_id: i64,
    next_ply: usize,
) -> AppResult<AnalysisJob> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin requeue cancelled job tx"))?;
    let job = get_job(&tx, job_id)?;

    if job.status == JobStatus::Running {
        let next_attempts = job.attempts.saturating_sub(1);
        tx.execute(
            "UPDATE analysis_jobs \
             SET status = 'queued', next_ply = ?1, attempts = ?2, last_error = NULL, updated_at = ?3 \
             WHERE id = ?4;",
            params![
                i64::try_from(next_ply).unwrap_or(i64::MAX),
                i64::from(next_attempts),
                &now_ts,
                job_id,
            ],
        )
        .map_err(|err| map_rusqlite_error(err, "requeue job after engine cancellation"))?;
        tx.execute(
            "UPDATE analysis_runs SET status = 'partial' \
             WHERE game_id = ?1 AND status = 'running';",
            params![job.game_id],
        )
        .map_err(|err| map_rusqlite_error(err, "mark run partial on requeue"))?;
        sync_game_analysis_status(&tx, job.game_id, &now_ts)?;
    }

    let updated = get_job(&tx, job_id)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit requeue cancelled job tx"))?;
    Ok(updated)
}

/// Formats a job failure message with both its reason and actionable recovery step.
#[must_use]
pub fn format_error_with_recovery(err: &AppError) -> String {
    let msg = err.message.trim();
    let rec = err.recovery.trim();
    if rec.is_empty() || msg.contains(rec) {
        msg.to_string()
    } else {
        format!("{msg} Next step: {rec}")
    }
}

/// Re-queues a `failed` job preserving `next_ply` and cumulative `attempts`,
/// while clearing `last_error` so resumed progress starts with a clean status.
/// Respects `one_active_job` if another active job already exists for the game.
pub fn retry_job(conn: &mut Connection, job_id: i64) -> AppResult<AnalysisJob> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin retry job tx"))?;
    let job = get_job(&tx, job_id)?;

    if job.status != JobStatus::Failed {
        return Err(AppError::invalid_input(
            "Only failed jobs can be retried.",
            Some(format!("job_id={job_id} status={}", job.status.as_str())),
        ));
    }

    let update_res = tx.execute(
        "UPDATE analysis_jobs \
         SET status = 'queued', last_error = NULL, updated_at = ?1 \
         WHERE id = ?2;",
        params![&now_ts, job_id],
    );
    if let Err(err) = update_res {
        if let rusqlite::Error::SqliteFailure(ffi_err, _) = &err
            && ffi_err.code == rusqlite::ffi::ErrorCode::ConstraintViolation
        {
            return Err(AppError::with_default_recovery(
                ErrorCode::InvalidInput,
                "Another analysis job is already active for this game.",
                Some(format!("game_id={}", job.game_id)),
            ));
        }
        return Err(map_rusqlite_error(err, "retry failed analysis job"));
    }

    sync_game_analysis_status(&tx, job.game_id, &now_ts)?;
    let updated = get_job(&tx, job_id)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit retry job tx"))?;
    Ok(updated)
}

/// Deletes a job row and re-syncs the parent game's `analysis_status`.
pub fn delete_job(conn: &mut Connection, job_id: i64) -> AppResult<()> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin delete job tx"))?;
    let job = get_job(&tx, job_id)?;

    tx.execute("DELETE FROM analysis_jobs WHERE id = ?1;", params![job_id])
        .map_err(|err| map_rusqlite_error(err, "delete analysis job"))?;

    sync_game_analysis_status(&tx, job.game_id, &now_ts)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit delete job tx"))?;
    Ok(())
}

/// Removes finished (`done`) and/or `cancelled` queue history rows.
/// - `mode`: `"cancelled"` | `"done"` | `"all"`
/// - When `delete_analysis` is `true` and `mode` is `"done"` or `"all"`, also deletes
///   saved `analysis_runs` (cascading `move_analysis`) for those `done` games and resets
///   their `analysis_status` to `'none'` — **never deleting the chess games themselves**.
pub fn clear_queue_jobs(
    conn: &mut Connection,
    mode: &str,
    delete_analysis: bool,
) -> AppResult<u64> {
    let normalized = mode.trim().to_ascii_lowercase();
    let where_clause = match normalized.as_str() {
        "cancelled" => "status = 'cancelled'",
        "done" => "status = 'done'",
        "all" => "status IN ('done', 'cancelled')",
        other => {
            return Err(AppError::invalid_input(
                "Invalid queue clear mode.",
                Some(format!("mode={other}")),
            ));
        }
    };

    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin clear queue jobs tx"))?;

    let affected_games: Vec<i64> = {
        let sql = format!("SELECT DISTINCT game_id FROM analysis_jobs WHERE {where_clause};");
        let mut stmt = tx
            .prepare(&sql)
            .map_err(|err| map_rusqlite_error(err, "select games for clear queue jobs"))?;
        stmt.query_map([], |row| row.get::<_, i64>(0))
            .map_err(|err| map_rusqlite_error(err, "query games for clear queue jobs"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read affected game_id for clear queue"))?
    };

    if delete_analysis && normalized != "cancelled" {
        let done_games: Vec<i64> = {
            let mut stmt = tx
                .prepare("SELECT DISTINCT game_id FROM analysis_jobs WHERE status = 'done';")
                .map_err(|err| map_rusqlite_error(err, "select done games for delete analysis"))?;
            stmt.query_map([], |row| row.get::<_, i64>(0))
                .map_err(|err| map_rusqlite_error(err, "query done games for delete analysis"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|err| map_rusqlite_error(err, "read done game_id for delete analysis"))?
        };
        for gid in done_games {
            tx.execute(
                "UPDATE games SET current_run_id = NULL, analysis_status = 'none', \
                 updated_at = ?1 WHERE id = ?2;",
                params![&now_ts, gid],
            )
            .map_err(|err| map_rusqlite_error(err, "reset game current_run_id"))?;
            tx.execute(
                "DELETE FROM analysis_runs WHERE game_id = ?1;",
                params![gid],
            )
            .map_err(|err| map_rusqlite_error(err, "delete analysis_runs for done game"))?;
        }
    }

    let delete_sql = format!("DELETE FROM analysis_jobs WHERE {where_clause};");
    let removed =
        tx.execute(&delete_sql, [])
            .map_err(|err| map_rusqlite_error(err, "delete cleared analysis jobs"))? as u64;

    for game_id in affected_games {
        sync_game_analysis_status(&tx, game_id, &now_ts)?;
    }

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit clear queue jobs tx"))?;
    Ok(removed)
}

/// Removes finished (`done`) and `cancelled` queue history rows without touching
/// games, analysis runs, move evaluations, or puzzles. Re-syncs parent game status.
pub fn clear_finished_jobs(conn: &mut Connection) -> AppResult<u64> {
    clear_queue_jobs(conn, "all", false)
}

/// Single-transaction recovery for interrupted analysis state (`docs/SPEC.md` Part 6.3, `ADR-013` #5):
/// - `analysis_jobs`: `running` -> `queued` (preserving `next_ply`)
/// - `analysis_runs`: `running` -> `partial` (leaving `finished_at` untouched)
/// - `games.analysis_status` synced for every affected game (keeping existing `complete` runs current).
pub fn recover_interrupted_jobs(conn: &mut Connection) -> AppResult<RecoverySummary> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin recover interrupted jobs tx"))?;

    let affected_games: Vec<i64> = {
        let mut stmt = tx
            .prepare(
                "SELECT DISTINCT game_id FROM analysis_jobs WHERE status = 'running' \
                 UNION \
                 SELECT DISTINCT game_id FROM analysis_runs WHERE status = 'running';",
            )
            .map_err(|err| map_rusqlite_error(err, "select games for job recovery"))?;
        stmt.query_map([], |row| row.get::<_, i64>(0))
            .map_err(|err| map_rusqlite_error(err, "query games for job recovery"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read affected game_id for recovery"))?
    };

    let jobs_requeued =
        tx.execute(
            "UPDATE analysis_jobs SET status = 'queued', updated_at = ?1 WHERE status = 'running';",
            params![&now_ts],
        )
        .map_err(|err| map_rusqlite_error(err, "requeue running analysis_jobs"))? as u64;

    let runs_marked_partial = tx
        .execute(
            "UPDATE analysis_runs SET status = 'partial' WHERE status = 'running';",
            [],
        )
        .map_err(|err| map_rusqlite_error(err, "mark running analysis_runs partial"))?
        as u64;

    let mut games_status_synced = 0u64;
    for game_id in affected_games {
        let changed = sync_game_analysis_status(&tx, game_id, &now_ts)?;
        games_status_synced = games_status_synced.saturating_add(changed);
    }

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit recover interrupted jobs tx"))?;

    Ok(RecoverySummary {
        jobs_requeued,
        runs_marked_partial,
        games_status_synced,
    })
}

/// Synchronizes `games.analysis_status` according to `ADR-013` #5 without touching `current_run_id`.
/// Returns `1` if the row was modified, `0` otherwise.
pub(crate) fn sync_game_analysis_status(
    conn: &Connection,
    game_id: i64,
    now_ts: &str,
) -> AppResult<u64> {
    let has_complete_current: i64 = conn
        .query_row(
            "SELECT EXISTS( \
               SELECT 1 FROM games g \
               JOIN analysis_runs r ON r.id = g.current_run_id AND r.game_id = g.id \
               WHERE g.id = ?1 AND r.status = 'complete' \
             );",
            params![game_id],
            |row| row.get(0),
        )
        .map_err(|err| map_rusqlite_error(err, "check complete current run"))?;

    let target = if has_complete_current != 0 {
        "complete"
    } else {
        let has_active_job: i64 = conn
            .query_row(
                "SELECT EXISTS( \
                   SELECT 1 FROM analysis_jobs \
                   WHERE game_id = ?1 AND status IN ('queued', 'running', 'paused') \
                 );",
                params![game_id],
                |row| row.get(0),
            )
            .map_err(|err| map_rusqlite_error(err, "check active analysis job"))?;
        if has_active_job != 0 {
            "queued"
        } else {
            let has_partial_run: i64 = conn
                .query_row(
                    "SELECT EXISTS( \
                       SELECT 1 FROM analysis_runs \
                       WHERE game_id = ?1 AND status IN ('partial', 'paused') \
                     );",
                    params![game_id],
                    |row| row.get(0),
                )
                .map_err(|err| map_rusqlite_error(err, "check partial analysis run"))?;
            if has_partial_run != 0 {
                "partial"
            } else {
                let latest_job_failed: Option<String> = conn
                    .query_row(
                        "SELECT status FROM analysis_jobs \
                         WHERE game_id = ?1 \
                         ORDER BY updated_at DESC, id DESC \
                         LIMIT 1;",
                        params![game_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|err| map_rusqlite_error(err, "check latest analysis job status"))?;
                let has_failed_run: i64 = conn
                    .query_row(
                        "SELECT EXISTS( \
                           SELECT 1 FROM analysis_runs \
                           WHERE game_id = ?1 AND status = 'failed' \
                         );",
                        params![game_id],
                        |row| row.get(0),
                    )
                    .map_err(|err| map_rusqlite_error(err, "check failed analysis run"))?;
                if latest_job_failed.as_deref() == Some("failed") || has_failed_run != 0 {
                    "failed"
                } else {
                    "none"
                }
            }
        }
    };

    let changed = conn
        .execute(
            "UPDATE games SET analysis_status = ?1, updated_at = ?2 \
             WHERE id = ?3 AND analysis_status != ?1;",
            params![target, now_ts, game_id],
        )
        .map_err(|err| map_rusqlite_error(err, "sync game analysis_status"))?;
    Ok(changed as u64)
}

struct RawJobRow {
    id: i64,
    game_id: i64,
    profile_json: String,
    priority: i32,
    status: String,
    next_ply: i64,
    attempts: i64,
    last_error: Option<String>,
    created_at: String,
    updated_at: String,
}

fn map_job_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawJobRow> {
    Ok(RawJobRow {
        id: row.get(0)?,
        game_id: row.get(1)?,
        profile_json: row.get(2)?,
        priority: row.get(3)?,
        status: row.get(4)?,
        next_ply: row.get(5)?,
        attempts: row.get(6)?,
        last_error: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn decode_job_row(row: RawJobRow) -> AppResult<AnalysisJob> {
    Ok(AnalysisJob {
        id: row.id,
        game_id: row.game_id,
        profile_json: row.profile_json,
        priority: row.priority,
        status: JobStatus::parse(&row.status)?,
        next_ply: usize::try_from(row.next_ply.max(0)).unwrap_or(0),
        attempts: u32::try_from(row.attempts.max(0)).unwrap_or(0),
        last_error: row.last_error,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}
