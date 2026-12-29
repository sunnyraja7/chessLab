// SPDX-License-Identifier: GPL-3.0-or-later

//! Stockfish 19 engine lifecycle, interactive search, persistent analysis queue,
//! throttled 4 Hz event emitters, cache management, and zero-engine reclassification IPC commands.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::Emitter;
use ts_rs::TS;

use crate::analysis::{
    AnalysisJob, AnalysisProgress, BatchEnqueueResult, CacheReuseMode, JobStatus, PipelineOptions,
    PipelineRunSummary, ProgressEmitter, QueueSummary, ReclassifySummary, cancel_job,
    clear_all_engine_evals, clear_finished_jobs, clear_queue_jobs, clear_unreferenced_engine_evals,
    engine_eval_count, enqueue_batch, enqueue_game, get_job, list_queue_jobs, pause_job,
    queue_summary, reclassify_run, resume_job, retry_job, run_next_queued_job, update_job_priority,
};
use crate::classify::ClassificationConfig;
use crate::db::settings::{KEY_ENGINE_HASH_MB, KEY_ENGINE_THREADS, KEY_SYZYGY_PATH, get_setting};
use crate::engine::config::{
    DEFAULT_FALLBACK_RAM_MB, MAX_SAFE_DESKTOP_HASH_MB, clamp_safe_hash_mb, clamp_safe_threads,
    default_hash_mb, default_threads,
};
use crate::engine::{
    AnalysisProfile, EngineConfig, EngineEvent, EngineHandle, EngineInfo, EngineOptions,
    EngineState, JobPriority, PvLine, SearchOutcome, SearchRequest, SearchResult,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::tablebase::TablebaseStatus;

use super::{AppState, require_db, validate_existing_file_path};

pub const ENGINE_UPDATE_EVENT: &str = "chesslab://engine-update";
pub const ANALYSIS_PROGRESS_EVENT: &str = "chesslab://analysis-progress";
const ENGINE_EVENT_THROTTLE: Duration = Duration::from_millis(250);

/// Current engine actor status and handshake metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EngineStatusDto {
    pub state: EngineState,
    pub binary_path: Option<String>,
    pub binary_exists: bool,
    pub info: Option<EngineInfo>,
}

/// Request payload for `engine_start`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EngineStartRequest {
    pub binary_path: Option<String>,
    pub threads: Option<u32>,
    pub hash_mb: Option<u32>,
    pub syzygy_path: Option<String>,
}

/// Request payload for `engine_reconfigure`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EngineReconfigureRequest {
    pub threads: Option<u32>,
    pub hash_mb: Option<u32>,
    pub syzygy_path: Option<String>,
    pub show_wdl: Option<bool>,
}

/// Request payload for interactive `engine_analyze_position`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AnalyzePositionRequest {
    pub start_fen: Option<String>,
    #[serde(default)]
    pub history_uci: Vec<String>,
    #[serde(default)]
    pub searchmoves: Vec<String>,
    pub profile: Option<AnalysisProfile>,
    pub priority: Option<JobPriority>,
    pub game_key: Option<String>,
    pub force_new_game: Option<bool>,
    pub timeout_ms: Option<u64>,
}

/// Throttled payload emitted on `chesslab://engine-update` (≤4 Hz for progress updates).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EngineUpdateEvent {
    StateChanged {
        state: EngineState,
        reason: Option<String>,
    },
    SearchProgress {
        generation: u64,
        position_key: String,
        depth: u32,
        seldepth: Option<u32>,
        nodes: u64,
        nps: u64,
        time_ms: u64,
        lines: Vec<PvLine>,
    },
    SearchCompleted {
        generation: u64,
        position_key: String,
        result: Box<SearchResult>,
    },
    SearchCancelled {
        generation: u64,
        position_key: String,
    },
    Warning {
        message: String,
    },
    QueueHalted {
        error: AppError,
    },
}

/// Summary of `engine_evals` cache rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AnalysisCacheStatsDto {
    pub cached_eval_count: u64,
}

/// Result of `analysis_cache_clear`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AnalysisCacheClearResultDto {
    pub removed_count: u64,
    pub remaining_count: u64,
    pub cleared_all: bool,
}

/// Optional options for `analysis_run_next`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RunNextAnalysisRequest {
    pub repertoire_id: Option<i64>,
    pub auto_match_repertoire: Option<bool>,
    pub extract_puzzles: Option<bool>,
    pub cache_reuse: Option<CacheReuseMode>,
}

/// Result of `analysis_run_next`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct RunNextAnalysisResultDto {
    pub ran_job: bool,
    pub summary: Option<PipelineRunSummary>,
}

struct TauriProgressEmitter {
    app: tauri::AppHandle,
}

impl ProgressEmitter for TauriProgressEmitter {
    fn emit(&mut self, event: AnalysisProgress) {
        let _ = self.app.emit(ANALYSIS_PROGRESS_EVENT, event);
    }
}

fn resolve_engine_path(
    state: &AppState,
    override_path: Option<&str>,
) -> AppResult<std::path::PathBuf> {
    if let Some(raw) = override_path.map(str::trim).filter(|s| !s.is_empty()) {
        return validate_existing_file_path(raw, "UCI engine executable");
    }
    if let Some(path) = state.engine_binary_path.as_ref() {
        if path.is_file() {
            return Ok(path.clone());
        }
        return Err(AppError::with_default_recovery(
            ErrorCode::EngineMissing,
            "Bundled Stockfish executable was not found on disk.",
            Some(path.display().to_string()),
        ));
    }
    Err(AppError::with_default_recovery(
        ErrorCode::EngineMissing,
        "No chess engine binary is configured.",
        None::<String>,
    ))
}

fn spawn_engine_forwarder(app: tauri::AppHandle, handle: Arc<EngineHandle>) {
    let mut rx = handle.subscribe();
    tokio::spawn(async move {
        let mut last_progress: Option<Instant> = None;
        loop {
            match rx.recv().await {
                Ok(event) => {
                    let payload = match event {
                        EngineEvent::StateChanged { state, reason } => {
                            EngineUpdateEvent::StateChanged { state, reason }
                        }
                        EngineEvent::SearchProgress {
                            generation,
                            position_key,
                            depth,
                            seldepth,
                            nodes,
                            nps,
                            time_ms,
                            lines,
                        } => {
                            let now = Instant::now();
                            if last_progress.is_some_and(|prev| {
                                now.saturating_duration_since(prev) < ENGINE_EVENT_THROTTLE
                            }) {
                                continue;
                            }
                            last_progress = Some(now);
                            EngineUpdateEvent::SearchProgress {
                                generation,
                                position_key,
                                depth,
                                seldepth,
                                nodes,
                                nps,
                                time_ms,
                                lines,
                            }
                        }
                        EngineEvent::SearchCompleted {
                            generation,
                            position_key,
                            result,
                        } => {
                            last_progress = None;
                            EngineUpdateEvent::SearchCompleted {
                                generation,
                                position_key,
                                result,
                            }
                        }
                        EngineEvent::SearchCancelled {
                            generation,
                            position_key,
                        } => {
                            last_progress = None;
                            EngineUpdateEvent::SearchCancelled {
                                generation,
                                position_key,
                            }
                        }
                        EngineEvent::Warning { message } => EngineUpdateEvent::Warning { message },
                        EngineEvent::QueueHalted { error } => {
                            EngineUpdateEvent::QueueHalted { error }
                        }
                    };
                    let _ = app.emit(ENGINE_UPDATE_EVENT, payload);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn logical_cpu_count() -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(2)
}

fn load_engine_options_from_settings(state: &AppState) -> EngineOptions {
    let logical = logical_cpu_count();
    let mut options = EngineOptions {
        threads: default_threads(logical),
        hash_mb: default_hash_mb(DEFAULT_FALLBACK_RAM_MB),
        syzygy_path: None,
        show_wdl: true,
    };

    let Ok(db) = require_db(state) else {
        return options;
    };
    let loaded = db.read(|conn| {
        let threads = get_setting(conn, KEY_ENGINE_THREADS)
            .ok()
            .and_then(|entry| serde_json::from_str::<u32>(&entry.value_json).ok());
        let hash_mb = get_setting(conn, KEY_ENGINE_HASH_MB)
            .ok()
            .and_then(|entry| serde_json::from_str::<u32>(&entry.value_json).ok());
        let syzygy = get_setting(conn, KEY_SYZYGY_PATH)
            .ok()
            .and_then(|entry| serde_json::from_str::<Option<String>>(&entry.value_json).ok())
            .flatten();
        Ok((threads, hash_mb, syzygy))
    });

    if let Ok((threads_opt, hash_opt, syzygy_opt)) = loaded {
        if let Some(threads) = threads_opt {
            options.threads = clamp_safe_threads(threads, logical);
        }
        if let Some(hash_mb) = hash_opt {
            options.hash_mb = clamp_safe_hash_mb(hash_mb, MAX_SAFE_DESKTOP_HASH_MB);
        }
        if let Some(raw_tb) = syzygy_opt {
            let trimmed = raw_tb.trim();
            if !trimmed.is_empty()
                && let Ok(valid_tb) = super::validate_existing_dir_path(trimmed, "Syzygy path")
            {
                options.syzygy_path = Some(valid_tb);
            }
        }
    }

    options
}

async fn ensure_engine_handle(
    app: &tauri::AppHandle,
    state: &AppState,
    start_req: Option<&EngineStartRequest>,
) -> AppResult<Arc<EngineHandle>> {
    let mut slot = state.engine.lock().await;
    if let Some(existing) = slot.as_ref() {
        return Ok(Arc::clone(existing));
    }
    let binary_path = resolve_engine_path(state, start_req.and_then(|r| r.binary_path.as_deref()))?;
    let logical = logical_cpu_count();
    let mut options = load_engine_options_from_settings(state);
    if let Some(req) = start_req {
        if let Some(threads) = req.threads {
            options.threads = clamp_safe_threads(threads, logical);
        }
        if let Some(hash_mb) = req.hash_mb {
            options.hash_mb = clamp_safe_hash_mb(hash_mb, MAX_SAFE_DESKTOP_HASH_MB);
        }
        if let Some(ref tb_path) = req.syzygy_path {
            let trimmed = tb_path.trim();
            if !trimmed.is_empty() {
                options.syzygy_path =
                    Some(super::validate_existing_dir_path(trimmed, "Syzygy path")?);
            }
        }
    }
    let mut cfg = EngineConfig::new(binary_path);
    cfg.options = options;
    let handle = Arc::new(EngineHandle::spawn(cfg));
    spawn_engine_forwarder(app.clone(), Arc::clone(&handle));
    *slot = Some(Arc::clone(&handle));
    Ok(handle)
}

#[tauri::command]
pub async fn engine_start(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: Option<EngineStartRequest>,
) -> AppResult<EngineInfo> {
    if request
        .as_ref()
        .and_then(|r| r.binary_path.as_deref())
        .is_some()
    {
        // Explicit path override replaces any stopped/existing actor cleanly.
        let previous = state.engine.lock().await.take();
        if let Some(prev) = previous {
            let _ = prev.shutdown().await;
        }
    }
    let handle = ensure_engine_handle(&app, &state, request.as_ref()).await?;
    handle.start().await
}

#[tauri::command]
pub async fn engine_stop(state: tauri::State<'_, AppState>) -> AppResult<()> {
    let handle = state.engine.lock().await.take();
    if let Some(h) = handle {
        // Pause rather than cancel so any in-flight batch analysis job keeps its progress.
        state.pipeline_control.request_pause();
        h.shutdown().await?;
    }
    Ok(())
}

#[tauri::command]
pub async fn engine_status(state: tauri::State<'_, AppState>) -> AppResult<EngineStatusDto> {
    let binary_path = state
        .engine_binary_path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    let binary_exists = state
        .engine_binary_path
        .as_ref()
        .is_some_and(|p| p.is_file());
    let maybe_handle = state.engine.lock().await.clone();
    match maybe_handle {
        Some(h) => Ok(EngineStatusDto {
            state: h.state(),
            binary_path,
            binary_exists,
            info: h.info().await,
        }),
        None => Ok(EngineStatusDto {
            state: EngineState::Stopped,
            binary_path,
            binary_exists,
            info: None,
        }),
    }
}

#[tauri::command]
pub async fn engine_analyze_position(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: AnalyzePositionRequest,
) -> AppResult<SearchResult> {
    let handle = ensure_engine_handle(&app, &state, None).await?;
    let tb_set = state.tablebase.lock().ok().and_then(|guard| {
        guard
            .as_ref()
            .and_then(|(st, _): &(TablebaseStatus, _)| st.tb_set_id.clone())
    });
    let mut search = SearchRequest::new(
        request.start_fen,
        request.history_uci,
        request.profile.unwrap_or(AnalysisProfile::Quick),
        request.priority.unwrap_or(JobPriority::Interactive),
    );
    if !request.searchmoves.is_empty() {
        search = search.with_searchmoves(request.searchmoves);
    }
    if let Some(gk) = request.game_key {
        search = search.with_game_key(gk);
    }
    if let Some(force) = request.force_new_game {
        search = search.with_force_new_game(force);
    }
    if let Some(tb) = tb_set {
        search = search.with_tb_set(tb);
    }
    if let Some(ms) = request.timeout_ms {
        search = search.with_timeout(Duration::from_millis(ms.max(100)));
    }
    let ticket = handle.submit(search).await?;
    match ticket.wait().await? {
        SearchOutcome::Completed(result) => Ok(*result),
        SearchOutcome::Cancelled => Err(AppError::invalid_input(
            "Engine search was cancelled before completion.",
            None::<String>,
        )),
    }
}

#[tauri::command]
pub async fn engine_cancel(
    state: tauri::State<'_, AppState>,
    generation: Option<u64>,
) -> AppResult<bool> {
    let maybe_handle = state.engine.lock().await.clone();
    let Some(h) = maybe_handle else {
        return Ok(false);
    };
    match generation {
        Some(gen_id) => h.cancel(gen_id).await,
        None => Ok(h.cancel_interactive().await? > 0),
    }
}

#[tauri::command]
pub async fn engine_reconfigure(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: EngineReconfigureRequest,
) -> AppResult<()> {
    let handle = ensure_engine_handle(&app, &state, None).await?;
    let logical = logical_cpu_count();
    let threads = request.threads.map(|t| clamp_safe_threads(t, logical));
    let hash_mb = request
        .hash_mb
        .map(|h| clamp_safe_hash_mb(h, MAX_SAFE_DESKTOP_HASH_MB));
    let syzygy_path = match request.syzygy_path {
        None => None,
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Some(None)
            } else {
                Some(Some(super::validate_existing_dir_path(
                    trimmed,
                    "Syzygy path",
                )?))
            }
        }
    };
    let _ = handle
        .reconfigure_partial(threads, hash_mb, syzygy_path, request.show_wdl)
        .await?;
    Ok(())
}

#[tauri::command]
pub fn analysis_enqueue(
    state: tauri::State<'_, AppState>,
    game_id: i64,
    profile: Option<AnalysisProfile>,
    priority: Option<i32>,
) -> AppResult<AnalysisJob> {
    let db = require_db(&state)?;
    let prof = profile.unwrap_or_default();
    let prio = priority.unwrap_or(0);
    db.write(move |conn| enqueue_game(conn, game_id, prof, prio))
}

#[tauri::command]
pub fn analysis_enqueue_batch(
    state: tauri::State<'_, AppState>,
    game_ids: Vec<i64>,
    profile: Option<AnalysisProfile>,
    priority: Option<i32>,
) -> AppResult<BatchEnqueueResult> {
    let db = require_db(&state)?;
    let prof = profile.unwrap_or_default();
    let prio = priority.unwrap_or(0);
    db.write(move |conn| enqueue_batch(conn, &game_ids, prof, prio))
}

#[tauri::command]
pub fn analysis_queue_list(state: tauri::State<'_, AppState>) -> AppResult<Vec<AnalysisJob>> {
    let db = require_db(&state)?;
    db.read(list_queue_jobs)
}

#[tauri::command]
pub fn analysis_queue_summary(state: tauri::State<'_, AppState>) -> AppResult<QueueSummary> {
    let db = require_db(&state)?;
    db.read(queue_summary)
}

#[tauri::command]
pub async fn analysis_pause(
    state: tauri::State<'_, AppState>,
    job_id: i64,
) -> AppResult<AnalysisJob> {
    let db = require_db(&state)?;
    let was_running = db
        .read(move |conn| get_job(conn, job_id))
        .is_ok_and(|job| job.status == JobStatus::Running);
    if was_running {
        state.pipeline_control.request_pause();
    }
    let updated = db.write(move |conn| pause_job(conn, job_id))?;
    if was_running {
        let maybe_handle = state.engine.lock().await.clone();
        if let Some(h) = maybe_handle {
            let _ = h.cancel_batch().await;
        }
    }
    Ok(updated)
}

#[tauri::command]
pub fn analysis_resume(state: tauri::State<'_, AppState>, job_id: i64) -> AppResult<AnalysisJob> {
    state.pipeline_control.reset();
    let db = require_db(&state)?;
    db.write(move |conn| resume_job(conn, job_id))
}

#[tauri::command]
pub async fn analysis_cancel(
    state: tauri::State<'_, AppState>,
    job_id: i64,
) -> AppResult<AnalysisJob> {
    let db = require_db(&state)?;
    let was_running = db
        .read(move |conn| get_job(conn, job_id))
        .is_ok_and(|job| job.status == JobStatus::Running);
    if was_running {
        state.pipeline_control.request_cancel();
    }
    let updated = db.write(move |conn| cancel_job(conn, job_id))?;
    if was_running {
        let maybe_handle = state.engine.lock().await.clone();
        if let Some(h) = maybe_handle {
            let _ = h.cancel_batch().await;
        }
    }
    Ok(updated)
}

#[tauri::command]
pub fn analysis_clear_finished(state: tauri::State<'_, AppState>) -> AppResult<u64> {
    let db = require_db(&state)?;
    db.write(clear_finished_jobs)
}

#[tauri::command]
pub fn analysis_clear_jobs(
    state: tauri::State<'_, AppState>,
    mode: String,
    delete_analysis: Option<bool>,
) -> AppResult<u64> {
    let db = require_db(&state)?;
    let del_analysis = delete_analysis.unwrap_or(false);
    db.write(move |conn| clear_queue_jobs(conn, &mode, del_analysis))
}

#[tauri::command]
pub fn analysis_retry_job(
    state: tauri::State<'_, AppState>,
    job_id: i64,
) -> AppResult<AnalysisJob> {
    let db = require_db(&state)?;
    db.write(move |conn| retry_job(conn, job_id))
}

#[tauri::command]
pub fn analysis_update_priority(
    state: tauri::State<'_, AppState>,
    job_id: i64,
    priority: i32,
) -> AppResult<AnalysisJob> {
    let db = require_db(&state)?;
    db.write(move |conn| update_job_priority(conn, job_id, priority))
}

#[tauri::command]
pub async fn analysis_run_next(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    request: Option<RunNextAnalysisRequest>,
) -> AppResult<RunNextAnalysisResultDto> {
    if state
        .analysis_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(AppError::invalid_input(
            "An analysis job is already running.",
            None::<String>,
        ));
    }
    struct RunningGuard(Arc<std::sync::atomic::AtomicBool>);
    impl Drop for RunningGuard {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let _guard = RunningGuard(Arc::clone(&state.analysis_running));

    state.pipeline_control.reset();
    let db = require_db(&state)?;
    let handle = ensure_engine_handle(&app, &state, None).await?;
    let tb_set = state
        .tablebase
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|(st, _)| st.tb_set_id.clone()));

    let req = request.unwrap_or_default();
    let options = PipelineOptions {
        opening_book: state.opening_book.clone(),
        repertoire_id: req.repertoire_id,
        auto_match_repertoire: req.auto_match_repertoire.unwrap_or(true),
        extract_puzzles: req.extract_puzzles.unwrap_or(true),
        tb_set,
        cache_reuse: req.cache_reuse.unwrap_or(CacheReuseMode::ExactOnly),
        ..PipelineOptions::default()
    };

    let mut emitter = TauriProgressEmitter { app };
    let summary =
        run_next_queued_job(db, &handle, &options, &state.pipeline_control, &mut emitter).await?;
    Ok(RunNextAnalysisResultDto {
        ran_job: summary.is_some(),
        summary,
    })
}

#[tauri::command]
pub fn analysis_reclassify_run(
    state: tauri::State<'_, AppState>,
    run_id: i64,
) -> AppResult<ReclassifySummary> {
    let db = require_db(&state)?;
    let cfg = ClassificationConfig::default();
    db.write(move |conn| reclassify_run(conn, run_id, &cfg))
}

#[tauri::command]
pub fn analysis_cache_stats(state: tauri::State<'_, AppState>) -> AppResult<AnalysisCacheStatsDto> {
    let db = require_db(&state)?;
    let cached_eval_count = db.read(engine_eval_count)?;
    Ok(AnalysisCacheStatsDto { cached_eval_count })
}

#[tauri::command]
pub fn analysis_cache_clear(
    state: tauri::State<'_, AppState>,
    clear_all: Option<bool>,
) -> AppResult<AnalysisCacheClearResultDto> {
    let db = require_db(&state)?;
    let all = clear_all.unwrap_or(false);
    let (removed_count, remaining_count) = db.write(move |conn| {
        let removed = if all {
            clear_all_engine_evals(conn)?
        } else {
            clear_unreferenced_engine_evals(conn)?
        };
        let remaining = engine_eval_count(conn)?;
        Ok((removed, remaining))
    })?;
    Ok(AnalysisCacheClearResultDto {
        removed_count,
        remaining_count,
        cleared_all: all,
    })
}
