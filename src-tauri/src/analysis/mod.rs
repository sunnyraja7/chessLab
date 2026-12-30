// SPDX-License-Identifier: GPL-3.0-or-later

//! Phase 2.1–2.4 full analysis pipeline, persistent job queue, evaluation cache,
//! throttled progress reporting, and zero-engine reclassification
//! (`docs/SPEC.md` Parts 4.6–4.8, 5.3–5.8, 6.2–6.3, 7, 10, 13; `docs/DECISIONS.md` ADR-013).

pub mod cache;
pub mod pipeline;
pub mod progress;
pub mod queue;

pub use cache::{
    CacheLookupResult, CacheReuseMode, CachedEval, build_cache_key_for_position,
    canonical_full_fen, clear_all_engine_evals, clear_unreferenced_engine_evals, engine_eval_count,
    format_searchmoves_column, lookup_eval, lookup_eval_with_policy, store_completed_eval,
};
pub use pipeline::{
    CRITICAL_SWING_THRESHOLD, MoveAlternativesSnapshot, PipelineControl, PipelineOptions,
    PipelineOutcome, PipelineRunSummary, PipelineSignal, ReclassifySummary, reclassify_run,
    run_analysis_job, run_next_queued_job,
};
pub use progress::{
    AnalysisProgress, DEFAULT_PROGRESS_INTERVAL, NoopProgressEmitter, ProgressEmitter,
    ProgressStage, ThrottledProgressEmitter,
};
pub use queue::{
    AnalysisJob, BatchEnqueueFailure, BatchEnqueueResult, JobStatus, QueueSummary, RecoverySummary,
    cancel_job, claim_next_job, clear_finished_jobs, clear_queue_jobs, delete_job, enqueue_batch,
    enqueue_game, fail_job, get_job, list_queue_jobs, mark_job_running, pause_job, queue_summary,
    recover_interrupted_jobs, requeue_job_after_cancel, resume_job, retry_job, update_job_priority,
    update_job_progress,
};
