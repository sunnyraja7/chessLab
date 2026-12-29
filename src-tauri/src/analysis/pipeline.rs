// SPDX-License-Identifier: GPL-3.0-or-later

//! Full game analysis pipeline runner and zero-engine reclassification
//! (`docs/SPEC.md` Parts 5.3–5.8, 7, 10, 13; `docs/DECISIONS.md` ADR-013).

use std::collections::HashSet;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Move, Position};
use ts_rs::TS;

use crate::analysis::cache::{
    CacheReuseMode, build_cache_key_for_position, canonical_full_fen, lookup_eval_with_policy,
    store_completed_eval,
};
use crate::analysis::progress::{
    AnalysisProgress, ProgressEmitter, ProgressStage, ThrottledProgressEmitter,
    compute_measured_eta_seconds,
};
use crate::analysis::queue::{
    JobStatus, claim_next_job, fail_job, format_error_with_recovery, get_job, mark_job_running,
    requeue_job_after_cancel, sync_game_analysis_status, update_job_progress,
};
use crate::chess::{OpeningBook, STARTING_FEN, position_key};
use crate::classify::{
    ClassificationConfig, ClassificationInput, ClassificationResult, EvalScore, MoveClassification,
    MoverEval, SacrificeInfo, TerminalOutcome, WhiteEval, classify_move, compute_loss, eval_band,
    expected_score, expected_score_white, game_accuracy,
};
use crate::db::Database;
use crate::db::error::map_rusqlite_error;
use crate::engine::score::ScoreValue as EngineScoreValue;
use crate::engine::{
    AnalysisProfile, EngineHandle, EngineInfo, JobPriority, PvLine, SearchLimit, SearchOutcome,
    SearchRequest, SearchResult, ValidatedPosition,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::explain::{
    ExplanationInput, MotifConfidence as ExplainConfidence, MotifDirection as ExplainDirection,
    MotifInput, generate_explanation,
};
use crate::logging::format_utc_rfc3339;
use crate::motifs::{
    MAX_PV_PLIES, MotifAnalysisInput, MotifConfidence, MotifDirection, MotifEval, MotifRecord,
    MotifTag, analyze_move_pair, evaluate_pv, is_real_sacrifice, parse_pv_moves,
};
use crate::phase::{GamePhase, advance_phase, detect_position_phase};
use crate::puzzles::{
    self, DEFAULT_MAX_VERIFICATION_NODES, DifficultyInputs, MAX_SOLVER_MOVES, NewPuzzleInput,
    SearchLine as PuzzleSearchLine, ValidationDecision, compute_difficulty,
    extract_candidates_from_db, insert_puzzle, validate_search_lines,
    verification_node_budget_with_cap,
};
use crate::repertoire::{
    ColorSide, compare_game_with_repertoire, list_repertoires, record_game_deviation,
};

/// Minimum absolute White expected-score swing flagging a move as critical (`docs/SPEC.md` Part 3.8 F4).
pub const CRITICAL_SWING_THRESHOLD: f64 = 0.20;

const SIGNAL_CONTINUE: u8 = 0;
const SIGNAL_PAUSE: u8 = 1;
const SIGNAL_CANCEL: u8 = 2;

/// Lock-free cooperative pause/cancel signal checked cleanly between plies.
#[derive(Debug, Clone, Default)]
pub struct PipelineControl {
    signal: Arc<AtomicU8>,
}

/// Signal observed by the pipeline runner between plies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineSignal {
    Continue,
    Pause,
    Cancel,
}

impl PipelineControl {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn request_pause(&self) {
        self.signal.store(SIGNAL_PAUSE, Ordering::SeqCst);
    }

    pub fn request_cancel(&self) {
        self.signal.store(SIGNAL_CANCEL, Ordering::SeqCst);
    }

    pub fn reset(&self) {
        self.signal.store(SIGNAL_CONTINUE, Ordering::SeqCst);
    }

    #[must_use]
    pub fn signal(&self) -> PipelineSignal {
        match self.signal.load(Ordering::SeqCst) {
            SIGNAL_PAUSE => PipelineSignal::Pause,
            SIGNAL_CANCEL => PipelineSignal::Cancel,
            _ => PipelineSignal::Continue,
        }
    }
}

/// Runtime options controlling a game analysis run.
#[derive(Clone)]
pub struct PipelineOptions {
    pub classification_config: ClassificationConfig,
    pub opening_book: Option<Arc<OpeningBook>>,
    /// Explicit repertoire ID to compare against if its color matches `games.user_color`.
    pub repertoire_id: Option<i64>,
    /// When `repertoire_id` is `None`, automatically compare with the first color-matched repertoire.
    pub auto_match_repertoire: bool,
    pub extract_puzzles: bool,
    /// Upper cap on 4× puzzle and brilliant verification node budgets (`ADR-013` #7).
    pub max_verification_nodes: u64,
    pub tb_set: Option<String>,
    pub cache_reuse: CacheReuseMode,
    pub search_priority: JobPriority,
    pub search_timeout: Option<Duration>,
}

impl Default for PipelineOptions {
    fn default() -> Self {
        Self {
            classification_config: ClassificationConfig::default(),
            opening_book: None,
            repertoire_id: None,
            auto_match_repertoire: true,
            extract_puzzles: true,
            max_verification_nodes: DEFAULT_MAX_VERIFICATION_NODES,
            tb_set: None,
            cache_reuse: CacheReuseMode::ExactOnly,
            search_priority: JobPriority::Batch,
            search_timeout: None,
        }
    }
}

/// Final outcome returned by [`run_analysis_job`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PipelineOutcome {
    Completed,
    Paused,
    Cancelled,
    Requeued,
}

/// Summary returned after running, pausing, or cancelling one game analysis job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct PipelineRunSummary {
    pub job_id: i64,
    pub run_id: i64,
    pub game_id: i64,
    pub outcome: PipelineOutcome,
    pub processed_plies: usize,
    pub total_plies: usize,
    pub cache_hits: usize,
    pub engine_searches: usize,
    pub brilliant_verifications: usize,
    pub puzzles_created: usize,
    pub repertoire_compared: bool,
    pub white_accuracy: Option<f64>,
    pub black_accuracy: Option<f64>,
    pub white_acpl: Option<f64>,
    pub black_acpl: Option<f64>,
}

/// Summary returned by [`reclassify_run`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ReclassifySummary {
    pub run_id: i64,
    pub game_id: i64,
    pub classifier_version: u32,
    pub moves_reclassified: usize,
    pub white_accuracy: Option<f64>,
    pub black_accuracy: Option<f64>,
    pub white_acpl: Option<f64>,
    pub black_acpl: Option<f64>,
}

/// Snapshotted engine lines and metadata stored inside `move_analysis.alternatives_json`
/// so clearing `engine_evals` never loses review data and [`reclassify_run`] works without Stockfish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoveAlternativesSnapshot {
    pub lines: Vec<PvLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_line: Option<PvLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reused_cache_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_reused_cache_label: Option<String>,
    #[serde(default)]
    pub was_in_book: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verified_4x: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best_non_sac_expected_score: Option<f64>,
}

#[derive(Debug, Clone)]
struct GameMeta {
    id: i64,
    start_fen: String,
    user_color: Option<String>,
}

#[derive(Debug, Clone)]
struct StoredMove {
    ply: u32,
    san: String,
    uci: String,
}

#[derive(Debug, Clone)]
struct ReplayStep {
    ply: u32,
    san: String,
    uci: String,
    pos_before: Chess,
    pos_after: Chess,
    history_before: Vec<String>,
    mv: Move,
    is_obvious_recapture: bool,
    is_only_legal_check_evasion: bool,
}

#[derive(Debug, Clone)]
struct RunSettingsPayload {
    profile: AnalysisProfile,
    classifier_version: u32,
    classification_config: ClassificationConfig,
    tb_set: Option<String>,
    max_verification_nodes: u64,
    cache_reuse: CacheReuseMode,
}

#[derive(Debug, Clone)]
struct EvalFetch {
    cache_key: String,
    lines: Vec<PvLine>,
    depth: u32,
    nodes: u64,
    nps: u64,
    cache_hit: bool,
    reused_label: Option<String>,
}

#[derive(Debug, Clone)]
struct ResumeState {
    all_previous_moves_book: bool,
    current_phase: GamePhase,
    opponent_prev_loss: Option<f64>,
}

#[derive(Debug, Clone)]
struct RunMetrics {
    white_accuracy: Option<f64>,
    black_accuracy: Option<f64>,
    white_acpl: Option<f64>,
    black_acpl: Option<f64>,
}

#[derive(Debug, Clone)]
struct MoveAnalysisInsert {
    run_id: i64,
    ply: u32,
    eval_before_key: Option<String>,
    eval_played_key: Option<String>,
    before_cp_white: Option<i32>,
    before_mate_white: Option<i32>,
    after_cp_white: Option<i32>,
    after_mate_white: Option<i32>,
    best_uci: Option<String>,
    loss: f64,
    cpl: i32,
    move_accuracy: Option<f64>,
    classification: String,
    phase: String,
    is_critical: bool,
    depth: u32,
    nodes: u64,
    alternatives_json: String,
    tags_json: String,
    explanation_json: Option<String>,
}

/// Claims the highest-priority queued job and executes it through [`run_analysis_job`].
/// Returns `Ok(None)` when no queued job exists.
pub async fn run_next_queued_job<E: ProgressEmitter>(
    db: Arc<Database>,
    engine: &EngineHandle,
    options: &PipelineOptions,
    control: &PipelineControl,
    emitter: &mut E,
) -> AppResult<Option<PipelineRunSummary>> {
    let claimed = db.write(claim_next_job)?;
    let Some(job) = claimed else {
        return Ok(None);
    };
    let summary = run_analysis_job(db, engine, job.id, options, control, emitter).await?;
    Ok(Some(summary))
}

/// Runs (or resumes from `next_ply`) a single persistent analysis job using `engine`.
///
/// Progress updates passed to `emitter` are automatically throttled to at most 4 Hz
/// (`>= 250 ms` between `Running` emits), while lifecycle transitions always flush immediately.
pub async fn run_analysis_job<E: ProgressEmitter>(
    db: Arc<Database>,
    engine: &EngineHandle,
    job_id: i64,
    options: &PipelineOptions,
    control: &PipelineControl,
    emitter: &mut E,
) -> AppResult<PipelineRunSummary> {
    options.classification_config.validate().map_err(|msg| {
        AppError::settings_invalid_value("Invalid classification configuration.", Some(msg))
    })?;

    let mut throttled = ThrottledProgressEmitter::new(emitter);
    let run_started_at = Instant::now();

    let (job, profile, game_meta, stored_moves) = db.write(move |conn| {
        let job = mark_job_running(conn, job_id)?;
        let profile = job.parse_profile()?;
        let (meta, moves) = load_game_and_moves(conn, job.game_id)?;
        Ok((job, profile, meta, moves))
    })?;
    let profile_label = profile.label().to_string();

    let mut engine_info = match engine.start().await {
        Ok(info) => info,
        Err(err) => {
            let err_msg = format_error_with_recovery(&err);
            let db_msg = err_msg.clone();
            let _ = db.write(move |conn| {
                let _ = fail_job(conn, job_id, &db_msg);
                Ok(())
            });
            let total = stored_moves.len();
            throttled.emit(AnalysisProgress {
                job_id,
                run_id: None,
                game_id: game_meta.id,
                stage: ProgressStage::Failed,
                profile_label: profile_label.clone(),
                done_plies: job.next_ply,
                total_plies: total,
                position_index: starting_position_index(job.next_ply, total),
                current_ply: None,
                depth: 0,
                nodes: 0,
                nps: 0,
                elapsed_ms: elapsed_ms_since(run_started_at),
                eta_seconds: None,
                cache_hit: false,
                message: Some(err_msg),
            });
            return Err(err);
        }
    };

    let (start_fen_opt, start_pos, steps) = match replay_game(&game_meta.start_fen, &stored_moves) {
        Ok(replayed) => replayed,
        Err(err) => {
            let err_msg = format_error_with_recovery(&err);
            let db_msg = err_msg.clone();
            let _ = db.write(move |conn| {
                let _ = fail_job(conn, job_id, &db_msg);
                Ok(())
            });
            let total = stored_moves.len();
            throttled.emit(AnalysisProgress {
                job_id,
                run_id: None,
                game_id: game_meta.id,
                stage: ProgressStage::Failed,
                profile_label: profile_label.clone(),
                done_plies: job.next_ply,
                total_plies: total,
                position_index: starting_position_index(job.next_ply, total),
                current_ply: None,
                depth: 0,
                nodes: 0,
                nps: 0,
                elapsed_ms: elapsed_ms_since(run_started_at),
                eta_seconds: None,
                cache_hit: false,
                message: Some(err_msg),
            });
            return Err(err);
        }
    };

    let total_plies = steps.len();
    let settings_payload = RunSettingsPayload {
        profile,
        classifier_version: options.classification_config.classifier_version,
        classification_config: options.classification_config.clone(),
        tb_set: options.tb_set.clone(),
        max_verification_nodes: options.max_verification_nodes,
        cache_reuse: options.cache_reuse,
    };
    let settings_json = serialize_run_settings(&settings_payload)?;
    let engine_name_owned = engine_info.id_name.clone();
    let run_profile_label = profile_label.clone();
    let classifier_version = options.classification_config.classifier_version;
    let resume_from = job.next_ply.min(total_plies);
    let game_id = game_meta.id;
    let rep_id_opt = options.repertoire_id;
    let auto_match_rep = options.auto_match_repertoire;
    let user_color_opt = game_meta.user_color.clone();

    let (run_id, rep_keys, matched_repertoire_id) = db.write(move |conn| {
        let run_id = open_or_resume_run(
            conn,
            game_id,
            &run_profile_label,
            &settings_json,
            &engine_name_owned,
            classifier_version,
            resume_from,
        )?;
        let (matched_id, keys) = load_matching_repertoire_keys(
            conn,
            user_color_opt.as_deref(),
            rep_id_opt,
            auto_match_rep,
        )?;
        Ok((run_id, keys, matched_id))
    })?;

    throttled.emit(AnalysisProgress {
        job_id,
        run_id: Some(run_id),
        game_id,
        stage: ProgressStage::Starting,
        profile_label: profile_label.clone(),
        done_plies: resume_from,
        total_plies,
        position_index: starting_position_index(resume_from, total_plies),
        current_ply: (resume_from < total_plies).then(|| steps[resume_from].ply),
        depth: 0,
        nodes: 0,
        nps: 0,
        elapsed_ms: elapsed_ms_since(run_started_at),
        eta_seconds: None,
        cache_hit: false,
        message: Some(if resume_from > 0 {
            format!("Resuming analysis at ply {}.", resume_from + 1)
        } else {
            "Starting analysis.".to_string()
        }),
    });

    let start_in_book = options
        .opening_book
        .as_ref()
        .is_some_and(|book| book.lookup_position(&start_pos).is_some())
        || rep_keys.contains(&position_key(&start_pos));
    let initial_phase = detect_position_phase(start_pos.board(), !start_in_book);

    let mut resume_state = if resume_from > 0 {
        let start_is_white = start_pos.turn() == Color::White;
        db.read(move |conn| {
            load_resume_state(conn, run_id, resume_from, initial_phase, start_is_white)
        })?
    } else {
        ResumeState {
            all_previous_moves_book: true,
            current_phase: initial_phase,
            opponent_prev_loss: None,
        }
    };

    let game_key = format!("game-{game_id}-run-{run_id}");
    let mut cache_hits = 0usize;
    let mut engine_searches = 0usize;
    let mut brilliant_verifications = 0usize;
    let mut processed_plies = resume_from;
    let mut session_completed_plies = 0usize;

    for idx in resume_from..total_plies {
        match control.signal() {
            PipelineSignal::Pause => {
                let done = processed_plies;
                db.write(move |conn| pause_run_and_job(conn, job_id, run_id, game_id, done))?;
                throttled.emit(AnalysisProgress {
                    job_id,
                    run_id: Some(run_id),
                    game_id,
                    stage: ProgressStage::Paused,
                    profile_label: profile_label.clone(),
                    done_plies: done,
                    total_plies,
                    position_index: starting_position_index(done, total_plies),
                    current_ply: Some(steps[idx].ply),
                    depth: 0,
                    nodes: 0,
                    nps: 0,
                    elapsed_ms: elapsed_ms_since(run_started_at),
                    eta_seconds: None,
                    cache_hit: false,
                    message: Some("Analysis paused.".to_string()),
                });
                return Ok(PipelineRunSummary {
                    job_id,
                    run_id,
                    game_id,
                    outcome: PipelineOutcome::Paused,
                    processed_plies: done,
                    total_plies,
                    cache_hits,
                    engine_searches,
                    brilliant_verifications,
                    puzzles_created: 0,
                    repertoire_compared: false,
                    white_accuracy: None,
                    black_accuracy: None,
                    white_acpl: None,
                    black_acpl: None,
                });
            }
            PipelineSignal::Cancel => {
                let done = processed_plies;
                db.write(move |conn| cancel_run_and_job(conn, job_id, run_id, game_id))?;
                throttled.emit(AnalysisProgress {
                    job_id,
                    run_id: Some(run_id),
                    game_id,
                    stage: ProgressStage::Cancelled,
                    profile_label: profile_label.clone(),
                    done_plies: done,
                    total_plies,
                    position_index: starting_position_index(done, total_plies),
                    current_ply: Some(steps[idx].ply),
                    depth: 0,
                    nodes: 0,
                    nps: 0,
                    elapsed_ms: elapsed_ms_since(run_started_at),
                    eta_seconds: None,
                    cache_hit: false,
                    message: Some("Analysis cancelled.".to_string()),
                });
                return Ok(PipelineRunSummary {
                    job_id,
                    run_id,
                    game_id,
                    outcome: PipelineOutcome::Cancelled,
                    processed_plies: done,
                    total_plies,
                    cache_hits,
                    engine_searches,
                    brilliant_verifications,
                    puzzles_created: 0,
                    repertoire_compared: false,
                    white_accuracy: None,
                    black_accuracy: None,
                    white_acpl: None,
                    black_acpl: None,
                });
            }
            PipelineSignal::Continue => {}
        }

        let step = &steps[idx];
        let mover = step.pos_before.turn();
        let ply_is_white = mover == Color::White;

        let eval_before = match fetch_position_with_restart_retry(
            &db,
            engine,
            &mut engine_info,
            start_fen_opt.as_deref(),
            &step.history_before,
            &[],
            profile,
            &game_key,
            idx == resume_from,
            options,
            control,
        )
        .await
        {
            Ok(FetchOutcome::Eval(fetch)) => fetch,
            Ok(FetchOutcome::Cancelled) => {
                let outcome = handle_search_cancelled(
                    &db,
                    control,
                    &mut throttled,
                    job_id,
                    run_id,
                    game_id,
                    &profile_label,
                    processed_plies,
                    total_plies,
                    Some(step.ply),
                    elapsed_ms_since(run_started_at),
                );
                return Ok(PipelineRunSummary {
                    job_id,
                    run_id,
                    game_id,
                    outcome,
                    processed_plies,
                    total_plies,
                    cache_hits,
                    engine_searches,
                    brilliant_verifications,
                    puzzles_created: 0,
                    repertoire_compared: false,
                    white_accuracy: None,
                    black_accuracy: None,
                    white_acpl: None,
                    black_acpl: None,
                });
            }
            Err(err) if control.signal() != PipelineSignal::Continue => {
                let outcome = handle_search_cancelled(
                    &db,
                    control,
                    &mut throttled,
                    job_id,
                    run_id,
                    game_id,
                    &profile_label,
                    processed_plies,
                    total_plies,
                    Some(step.ply),
                    elapsed_ms_since(run_started_at),
                );
                return Ok(PipelineRunSummary {
                    job_id,
                    run_id,
                    game_id,
                    outcome,
                    processed_plies,
                    total_plies,
                    cache_hits,
                    engine_searches,
                    brilliant_verifications,
                    puzzles_created: 0,
                    repertoire_compared: false,
                    white_accuracy: None,
                    black_accuracy: None,
                    white_acpl: None,
                    black_acpl: None,
                });
            }
            Err(err) if err.code == ErrorCode::EngineMissing => {
                let err_msg = format_error_with_recovery(&err);
                record_pipeline_failure(&db, job_id, run_id, game_id, processed_plies, &err).await;
                throttled.emit(AnalysisProgress {
                    job_id,
                    run_id: Some(run_id),
                    game_id,
                    stage: ProgressStage::Failed,
                    profile_label: profile_label.clone(),
                    done_plies: processed_plies,
                    total_plies,
                    position_index: starting_position_index(processed_plies, total_plies),
                    current_ply: Some(step.ply),
                    depth: 0,
                    nodes: 0,
                    nps: 0,
                    elapsed_ms: elapsed_ms_since(run_started_at),
                    eta_seconds: None,
                    cache_hit: false,
                    message: Some(err_msg),
                });
                return Err(err);
            }
            Err(err) => {
                let reason = format_error_with_recovery(&err);
                let phase = advance_phase(
                    resume_state.current_phase,
                    step.pos_after.board(),
                    !resume_state.all_previous_moves_book,
                );
                resume_state.current_phase = phase;
                resume_state.all_previous_moves_book = false;
                resume_state.opponent_prev_loss = None;
                let next_ply_done = idx + 1;
                record_skipped_error_ply(
                    &db,
                    job_id,
                    run_id,
                    step.ply,
                    phase,
                    next_ply_done,
                    &reason,
                )?;
                processed_plies = next_ply_done;
                session_completed_plies += 1;
                let elapsed_ms = elapsed_ms_since(run_started_at);
                let remaining = total_plies.saturating_sub(processed_plies);
                let eta_seconds = compute_measured_eta_seconds(
                    session_completed_plies,
                    session_completed_plies.saturating_add(remaining),
                    elapsed_ms,
                );
                throttled.emit(AnalysisProgress {
                    job_id,
                    run_id: Some(run_id),
                    game_id,
                    stage: ProgressStage::Running,
                    profile_label: profile_label.clone(),
                    done_plies: processed_plies,
                    total_plies,
                    position_index: processed_plies.min(total_plies),
                    current_ply: Some(step.ply),
                    depth: 0,
                    nodes: 0,
                    nps: 0,
                    elapsed_ms,
                    eta_seconds,
                    cache_hit: false,
                    message: Some(format!(
                        "Skipped ply {} after engine restart retry: {reason}",
                        step.ply
                    )),
                });
                continue;
            }
        };

        if eval_before.cache_hit {
            cache_hits += 1;
        } else {
            engine_searches += 1;
        }

        // Part 5.3: update the previous ply's graph evaluation from the current position's PV1
        // without altering its loss, CPL, accuracy, or classification.
        if idx > 0
            && let Some(prev_top) = eval_before.lines.first()
        {
            let prev_ply = steps[idx - 1].ply;
            let prev_is_white = steps[idx - 1].pos_before.turn() == Color::White;
            let (after_cp, after_mate) =
                white_score_to_cols(engine_white_to_classify(prev_top.score_white));
            let prev_cfg = options.classification_config.clone();
            let _ = db.write(move |conn| {
                update_previous_after_eval(
                    conn,
                    run_id,
                    prev_ply,
                    prev_is_white,
                    after_cp,
                    after_mate,
                    &prev_cfg,
                )
            });
        }

        let Some(best_line) = eval_before.lines.first() else {
            let reason = format!(
                "Engine returned no PV lines for ply {} after restart retry. \
                 Next step: Continuing with the remaining moves.",
                step.ply
            );
            let phase = advance_phase(
                resume_state.current_phase,
                step.pos_after.board(),
                !resume_state.all_previous_moves_book,
            );
            resume_state.current_phase = phase;
            resume_state.all_previous_moves_book = false;
            resume_state.opponent_prev_loss = None;
            let next_ply_done = idx + 1;
            record_skipped_error_ply(
                &db,
                job_id,
                run_id,
                step.ply,
                phase,
                next_ply_done,
                &reason,
            )?;
            processed_plies = next_ply_done;
            session_completed_plies += 1;
            let elapsed_ms = elapsed_ms_since(run_started_at);
            let remaining = total_plies.saturating_sub(processed_plies);
            let eta_seconds = compute_measured_eta_seconds(
                session_completed_plies,
                session_completed_plies.saturating_add(remaining),
                elapsed_ms,
            );
            throttled.emit(AnalysisProgress {
                job_id,
                run_id: Some(run_id),
                game_id,
                stage: ProgressStage::Running,
                profile_label: profile_label.clone(),
                done_plies: processed_plies,
                total_plies,
                position_index: processed_plies.min(total_plies),
                current_ply: Some(step.ply),
                depth: eval_before.depth,
                nodes: eval_before.nodes,
                nps: eval_before.nps,
                elapsed_ms,
                eta_seconds,
                cache_hit: eval_before.cache_hit,
                message: Some(reason),
            });
            continue;
        };

        let played_terminal = detect_played_terminal(&step.pos_after);
        let in_multipv = eval_before.lines.iter().find(|line| {
            line.pv_uci
                .first()
                .is_some_and(|m| m.eq_ignore_ascii_case(&step.uci))
        });

        let mut played_eval_key: Option<String> = None;
        let mut played_line_snapshot: Option<PvLine> = None;
        let mut played_reused_label: Option<String> = None;

        let (played_eval_white, played_pv_uci) = if let Some(line) = in_multipv {
            played_eval_key = Some(eval_before.cache_key.clone());
            (
                engine_white_to_classify(line.score_white),
                line.pv_uci.clone(),
            )
        } else if let Some(terminal) = played_terminal {
            let white_eval = terminal_to_white_eval(terminal, mover);
            (white_eval, vec![step.uci.clone()])
        } else {
            let searchmoves_profile = AnalysisProfile::Custom {
                limit: profile.limit(),
                multipv: 1,
            };
            let sm_fetch = match fetch_position_with_restart_retry(
                &db,
                engine,
                &mut engine_info,
                start_fen_opt.as_deref(),
                &step.history_before,
                std::slice::from_ref(&step.uci),
                searchmoves_profile,
                &game_key,
                false,
                options,
                control,
            )
            .await
            {
                Ok(FetchOutcome::Eval(fetch)) => fetch,
                Ok(FetchOutcome::Cancelled) => {
                    let outcome = handle_search_cancelled(
                        &db,
                        control,
                        &mut throttled,
                        job_id,
                        run_id,
                        game_id,
                        &profile_label,
                        processed_plies,
                        total_plies,
                        Some(step.ply),
                        elapsed_ms_since(run_started_at),
                    );
                    return Ok(PipelineRunSummary {
                        job_id,
                        run_id,
                        game_id,
                        outcome,
                        processed_plies,
                        total_plies,
                        cache_hits,
                        engine_searches,
                        brilliant_verifications,
                        puzzles_created: 0,
                        repertoire_compared: false,
                        white_accuracy: None,
                        black_accuracy: None,
                        white_acpl: None,
                        black_acpl: None,
                    });
                }
                Err(_) if control.signal() != PipelineSignal::Continue => {
                    let outcome = handle_search_cancelled(
                        &db,
                        control,
                        &mut throttled,
                        job_id,
                        run_id,
                        game_id,
                        &profile_label,
                        processed_plies,
                        total_plies,
                        Some(step.ply),
                        elapsed_ms_since(run_started_at),
                    );
                    return Ok(PipelineRunSummary {
                        job_id,
                        run_id,
                        game_id,
                        outcome,
                        processed_plies,
                        total_plies,
                        cache_hits,
                        engine_searches,
                        brilliant_verifications,
                        puzzles_created: 0,
                        repertoire_compared: false,
                        white_accuracy: None,
                        black_accuracy: None,
                        white_acpl: None,
                        black_acpl: None,
                    });
                }
                Err(err) if err.code == ErrorCode::EngineMissing => {
                    let err_msg = format_error_with_recovery(&err);
                    record_pipeline_failure(&db, job_id, run_id, game_id, processed_plies, &err)
                        .await;
                    throttled.emit(AnalysisProgress {
                        job_id,
                        run_id: Some(run_id),
                        game_id,
                        stage: ProgressStage::Failed,
                        profile_label: profile_label.clone(),
                        done_plies: processed_plies,
                        total_plies,
                        position_index: starting_position_index(processed_plies, total_plies),
                        current_ply: Some(step.ply),
                        depth: 0,
                        nodes: 0,
                        nps: 0,
                        elapsed_ms: elapsed_ms_since(run_started_at),
                        eta_seconds: None,
                        cache_hit: false,
                        message: Some(err_msg),
                    });
                    return Err(err);
                }
                Err(err) => {
                    let reason = format_error_with_recovery(&err);
                    let phase = advance_phase(
                        resume_state.current_phase,
                        step.pos_after.board(),
                        !resume_state.all_previous_moves_book,
                    );
                    resume_state.current_phase = phase;
                    resume_state.all_previous_moves_book = false;
                    resume_state.opponent_prev_loss = None;
                    let next_ply_done = idx + 1;
                    record_skipped_error_ply(
                        &db,
                        job_id,
                        run_id,
                        step.ply,
                        phase,
                        next_ply_done,
                        &reason,
                    )?;
                    processed_plies = next_ply_done;
                    session_completed_plies += 1;
                    let elapsed_ms = elapsed_ms_since(run_started_at);
                    let remaining = total_plies.saturating_sub(processed_plies);
                    let eta_seconds = compute_measured_eta_seconds(
                        session_completed_plies,
                        session_completed_plies.saturating_add(remaining),
                        elapsed_ms,
                    );
                    throttled.emit(AnalysisProgress {
                        job_id,
                        run_id: Some(run_id),
                        game_id,
                        stage: ProgressStage::Running,
                        profile_label: profile_label.clone(),
                        done_plies: processed_plies,
                        total_plies,
                        position_index: processed_plies.min(total_plies),
                        current_ply: Some(step.ply),
                        depth: 0,
                        nodes: 0,
                        nps: 0,
                        elapsed_ms,
                        eta_seconds,
                        cache_hit: false,
                        message: Some(format!(
                            "Skipped ply {} after searchmoves restart retry: {reason}",
                            step.ply
                        )),
                    });
                    continue;
                }
            };
            if sm_fetch.cache_hit {
                cache_hits += 1;
            } else {
                engine_searches += 1;
            }
            let Some(sm_line) = sm_fetch.lines.first().cloned() else {
                let reason = format!(
                    "Engine returned no line for ply {} ({}) after restart retry. \
                     Next step: Continuing with the remaining moves.",
                    step.ply, step.uci
                );
                let phase = advance_phase(
                    resume_state.current_phase,
                    step.pos_after.board(),
                    !resume_state.all_previous_moves_book,
                );
                resume_state.current_phase = phase;
                resume_state.all_previous_moves_book = false;
                resume_state.opponent_prev_loss = None;
                let next_ply_done = idx + 1;
                record_skipped_error_ply(
                    &db,
                    job_id,
                    run_id,
                    step.ply,
                    phase,
                    next_ply_done,
                    &reason,
                )?;
                processed_plies = next_ply_done;
                session_completed_plies += 1;
                let elapsed_ms = elapsed_ms_since(run_started_at);
                let remaining = total_plies.saturating_sub(processed_plies);
                let eta_seconds = compute_measured_eta_seconds(
                    session_completed_plies,
                    session_completed_plies.saturating_add(remaining),
                    elapsed_ms,
                );
                throttled.emit(AnalysisProgress {
                    job_id,
                    run_id: Some(run_id),
                    game_id,
                    stage: ProgressStage::Running,
                    profile_label: profile_label.clone(),
                    done_plies: processed_plies,
                    total_plies,
                    position_index: processed_plies.min(total_plies),
                    current_ply: Some(step.ply),
                    depth: sm_fetch.depth,
                    nodes: sm_fetch.nodes,
                    nps: sm_fetch.nps,
                    elapsed_ms,
                    eta_seconds,
                    cache_hit: sm_fetch.cache_hit,
                    message: Some(reason),
                });
                continue;
            };
            played_eval_key = Some(sm_fetch.cache_key);
            played_reused_label = sm_fetch.reused_label;
            let white_eval = engine_white_to_classify(sm_line.score_white);
            let pv = sm_line.pv_uci.clone();
            played_line_snapshot = Some(sm_line);
            (white_eval, pv)
        };

        let raw_best_white = engine_white_to_classify(best_line.score_white);
        let raw_best_mover = raw_best_white.to_mover(mover);
        let raw_played_mover = played_eval_white.to_mover(mover);
        let (eff_best_uci, eff_best_pv_uci) =
            if played_terminal.is_none() && raw_played_mover.is_better_than(raw_best_mover) {
                (step.uci.clone(), played_pv_uci.clone())
            } else {
                (
                    best_line
                        .pv_uci
                        .first()
                        .cloned()
                        .unwrap_or_else(|| step.uci.clone()),
                    best_line.pv_uci.clone(),
                )
            };

        let second_eval = eval_before
            .lines
            .iter()
            .skip(1)
            .find(|line| {
                line.pv_uci
                    .first()
                    .is_some_and(|m| !m.eq_ignore_ascii_case(&eff_best_uci))
            })
            .map(|line| engine_white_to_classify(line.score_white).to_mover(mover));

        let is_in_book = options
            .opening_book
            .as_ref()
            .is_some_and(|book| book.lookup_position(&step.pos_after).is_some())
            || rep_keys.contains(&position_key(&step.pos_after));

        let played_pv_moves = parse_pv_moves(&step.pos_before, &played_pv_uci, MAX_PV_PLIES);
        let sac_analysis = is_real_sacrifice(
            &step.pos_before,
            step.mv,
            (!played_pv_moves.is_empty()).then_some(played_pv_moves.as_slice()),
        );
        let prelim_loss = compute_loss(raw_best_mover, raw_played_mover);
        let prelim_expected_played = expected_score(raw_played_mover);

        let mut best_non_sac_expected_score: Option<f64> = None;
        let mut verified_4x: Option<bool> = None;
        let mut trivially_regained = sac_analysis.regained_next_move.unwrap_or(false);

        let cfg = &options.classification_config;
        let sac_eligible_pre_4x = prelim_loss <= cfg.brilliant_max_loss + 1e-12
            && sac_analysis.is_real_sacrifice
            && sac_analysis.max_net_opponent_gain >= cfg.brilliant_min_sacrifice_points
            && !trivially_regained
            && prelim_expected_played >= cfg.brilliant_min_expected_score - 1e-12;

        if sac_eligible_pre_4x {
            let mut sac_first_moves: HashSet<String> = HashSet::new();
            for line in &eval_before.lines {
                let Some(first_uci) = line.pv_uci.first() else {
                    continue;
                };
                let line_moves = parse_pv_moves(&step.pos_before, &line.pv_uci, MAX_PV_PLIES);
                let Some(&first_mv) = line_moves.first() else {
                    continue;
                };
                let alt_sac = is_real_sacrifice(&step.pos_before, first_mv, Some(&line_moves));
                if alt_sac.is_real_sacrifice {
                    sac_first_moves.insert(first_uci.to_ascii_lowercase());
                } else {
                    let alt_e =
                        expected_score(engine_white_to_classify(line.score_white).to_mover(mover));
                    best_non_sac_expected_score =
                        Some(best_non_sac_expected_score.map_or(alt_e, |prev| prev.max(alt_e)));
                }
            }

            // ADR-013 #7: if all returned MultiPV lines are sacrifices, run one extra search
            // restricting searchmoves to non-sacrificing legal moves.
            if best_non_sac_expected_score.is_none() {
                let excluded_candidates: Vec<String> = step
                    .pos_before
                    .legal_moves()
                    .into_iter()
                    .map(|m| m.to_uci(CastlingMode::Standard).to_string())
                    .filter(|uci| !sac_first_moves.contains(&uci.to_ascii_lowercase()))
                    .collect();
                if !excluded_candidates.is_empty() {
                    let alt_profile = AnalysisProfile::Custom {
                        limit: profile.limit(),
                        multipv: 1,
                    };
                    if let Ok(alt_fetch) = fetch_or_search(
                        &db,
                        engine,
                        &engine_info,
                        start_fen_opt.as_deref(),
                        &step.history_before,
                        &excluded_candidates,
                        alt_profile,
                        &game_key,
                        false,
                        options,
                    )
                    .await
                    {
                        if alt_fetch.cache_hit {
                            cache_hits += 1;
                        } else {
                            engine_searches += 1;
                        }
                        if let Some(alt_line) = alt_fetch.lines.first() {
                            best_non_sac_expected_score = Some(expected_score(
                                engine_white_to_classify(alt_line.score_white).to_mover(mover),
                            ));
                        }
                    }
                }
            }

            if best_non_sac_expected_score
                .is_some_and(|e| e < cfg.brilliant_max_non_sac_expected_score - 1e-12)
            {
                let verify_profile =
                    verification_profile_for_brilliant(profile, options.max_verification_nodes);
                brilliant_verifications += 1;
                if let Ok(v_fetch) = fetch_or_search(
                    &db,
                    engine,
                    &engine_info,
                    start_fen_opt.as_deref(),
                    &step.history_before,
                    &[],
                    verify_profile,
                    &game_key,
                    false,
                    options,
                )
                .await
                {
                    if v_fetch.cache_hit {
                        cache_hits += 1;
                    } else {
                        engine_searches += 1;
                    }
                    if let Some(v_best_line) = v_fetch.lines.first() {
                        let v_best_mover =
                            engine_white_to_classify(v_best_line.score_white).to_mover(mover);
                        let v_played_opt = v_fetch.lines.iter().find(|line| {
                            line.pv_uci
                                .first()
                                .is_some_and(|m| m.eq_ignore_ascii_case(&step.uci))
                        });
                        let v_played_line = match v_played_opt {
                            Some(line) => Some(line.clone()),
                            None => {
                                let v_sm_profile = AnalysisProfile::Custom {
                                    limit: verify_profile.limit(),
                                    multipv: 1,
                                };
                                fetch_or_search(
                                    &db,
                                    engine,
                                    &engine_info,
                                    start_fen_opt.as_deref(),
                                    &step.history_before,
                                    std::slice::from_ref(&step.uci),
                                    v_sm_profile,
                                    &game_key,
                                    false,
                                    options,
                                )
                                .await
                                .ok()
                                .and_then(|f| {
                                    if f.cache_hit {
                                        cache_hits += 1;
                                    } else {
                                        engine_searches += 1;
                                    }
                                    f.lines.into_iter().next()
                                })
                            }
                        };

                        if let Some(vp_line) = v_played_line {
                            let vp_moves =
                                parse_pv_moves(&step.pos_before, &vp_line.pv_uci, MAX_PV_PLIES);
                            let v_sac = is_real_sacrifice(
                                &step.pos_before,
                                step.mv,
                                (!vp_moves.is_empty()).then_some(vp_moves.as_slice()),
                            );
                            if v_sac.regained_next_move == Some(true) {
                                trivially_regained = true;
                            }
                            let v_played_mover =
                                engine_white_to_classify(vp_line.score_white).to_mover(mover);
                            let v_loss = compute_loss(v_best_mover, v_played_mover);
                            let v_exp = expected_score(v_played_mover);
                            verified_4x = Some(
                                v_loss <= cfg.brilliant_max_loss + 1e-12
                                    && v_exp >= cfg.brilliant_min_expected_score - 1e-12
                                    && !trivially_regained,
                            );
                        }
                    }
                }
            }
        }

        let sacrifice_info = SacrificeInfo {
            is_real_sacrifice: sac_analysis.is_real_sacrifice,
            net_loss_points: sac_analysis.max_net_opponent_gain,
            trivially_regained_next_move: trivially_regained,
            best_non_sac_expected_score,
            verified_4x: verified_4x.unwrap_or(false),
        };

        let class_input = ClassificationInput {
            best_uci: eff_best_uci.clone(),
            played_uci: step.uci.clone(),
            best_eval: raw_best_mover,
            played_eval: raw_played_mover,
            second_eval,
            played_terminal,
            legal_move_count: step.pos_before.legal_moves().len(),
            is_in_book,
            all_previous_moves_book: resume_state.all_previous_moves_book,
            opponent_prev_loss: resume_state.opponent_prev_loss,
            is_obvious_recapture: step.is_obvious_recapture,
            is_only_legal_check_evasion: step.is_only_legal_check_evasion,
            sacrifice: sacrifice_info,
        };
        let class_result = classify_move(&class_input, cfg);

        let stayed_in_book = class_result.classification == MoveClassification::Book;
        if !stayed_in_book {
            resume_state.all_previous_moves_book = false;
        }
        let phase = advance_phase(
            resume_state.current_phase,
            step.pos_after.board(),
            !resume_state.all_previous_moves_book,
        );
        resume_state.current_phase = phase;
        resume_state.opponent_prev_loss = Some(class_result.loss);

        let motif_records = analyze_motifs_for_move(
            &step.pos_before,
            &step.uci,
            &eff_best_uci,
            &played_pv_uci,
            &eff_best_pv_uci,
            &class_result,
        );

        let explanation_json = build_explanation_json(
            step,
            &eff_best_uci,
            &played_pv_uci,
            &eff_best_pv_uci,
            &class_result,
            &motif_records,
            Some(phase),
        )?;

        let (before_cp_white, before_mate_white) = white_score_to_cols(raw_best_white);
        let (after_cp_white, after_mate_white) = white_score_to_cols(played_eval_white);
        let is_critical = compute_is_critical(
            before_cp_white,
            before_mate_white,
            after_cp_white,
            after_mate_white,
            ply_is_white,
            cfg,
        );

        let alternatives_snapshot = MoveAlternativesSnapshot {
            lines: eval_before.lines.clone(),
            played_line: played_line_snapshot,
            reused_cache_label: eval_before.reused_label.clone(),
            played_reused_cache_label: played_reused_label,
            was_in_book: is_in_book,
            verified_4x,
            best_non_sac_expected_score,
        };
        let alternatives_json = serde_json::to_string(&alternatives_snapshot).map_err(|err| {
            AppError::internal(
                "Failed to serialize move alternatives snapshot.",
                Some(err.to_string()),
            )
        })?;
        let tag_strings: Vec<&'static str> = class_result.tags.iter().map(|t| t.as_str()).collect();
        let tags_json = serde_json::to_string(&tag_strings).map_err(|err| {
            AppError::internal("Failed to serialize move tags.", Some(err.to_string()))
        })?;

        let ma_row = MoveAnalysisInsert {
            run_id,
            ply: step.ply,
            eval_before_key: Some(eval_before.cache_key.clone()),
            eval_played_key: played_eval_key,
            before_cp_white,
            before_mate_white,
            after_cp_white,
            after_mate_white,
            best_uci: Some(eff_best_uci),
            loss: class_result.loss,
            cpl: class_result.cpl,
            move_accuracy: class_result.move_accuracy,
            classification: class_result.classification.as_str().to_string(),
            phase: phase.as_str().to_string(),
            is_critical,
            depth: eval_before.depth,
            nodes: eval_before.nodes,
            alternatives_json,
            tags_json,
            explanation_json,
        };

        let next_ply_done = idx + 1;
        let motifs_to_save = motif_records;
        db.write(move |conn| {
            persist_move_analysis_and_progress(
                conn,
                job_id,
                next_ply_done,
                &ma_row,
                &motifs_to_save,
            )
        })?;
        processed_plies = next_ply_done;
        session_completed_plies += 1;
        let elapsed_ms = elapsed_ms_since(run_started_at);
        let remaining = total_plies.saturating_sub(processed_plies);
        let eta_seconds = compute_measured_eta_seconds(
            session_completed_plies,
            session_completed_plies.saturating_add(remaining),
            elapsed_ms,
        );

        throttled.emit(AnalysisProgress {
            job_id,
            run_id: Some(run_id),
            game_id,
            stage: ProgressStage::Running,
            profile_label: profile_label.clone(),
            done_plies: processed_plies,
            total_plies,
            position_index: processed_plies.min(total_plies),
            current_ply: Some(step.ply),
            depth: eval_before.depth,
            nodes: eval_before.nodes,
            nps: eval_before.nps,
            elapsed_ms,
            eta_seconds,
            cache_hit: eval_before.cache_hit,
            message: None,
        });
    }

    // Check pause/cancel before finalizing the run.
    match control.signal() {
        PipelineSignal::Pause => {
            db.write(move |conn| {
                pause_run_and_job(conn, job_id, run_id, game_id, processed_plies)
            })?;
            throttled.emit(AnalysisProgress {
                job_id,
                run_id: Some(run_id),
                game_id,
                stage: ProgressStage::Paused,
                profile_label: profile_label.clone(),
                done_plies: processed_plies,
                total_plies,
                position_index: processed_plies.min(total_plies),
                current_ply: None,
                depth: 0,
                nodes: 0,
                nps: 0,
                elapsed_ms: elapsed_ms_since(run_started_at),
                eta_seconds: None,
                cache_hit: false,
                message: Some("Analysis paused.".to_string()),
            });
            return Ok(PipelineRunSummary {
                job_id,
                run_id,
                game_id,
                outcome: PipelineOutcome::Paused,
                processed_plies,
                total_plies,
                cache_hits,
                engine_searches,
                brilliant_verifications,
                puzzles_created: 0,
                repertoire_compared: false,
                white_accuracy: None,
                black_accuracy: None,
                white_acpl: None,
                black_acpl: None,
            });
        }
        PipelineSignal::Cancel => {
            db.write(move |conn| cancel_run_and_job(conn, job_id, run_id, game_id))?;
            throttled.emit(AnalysisProgress {
                job_id,
                run_id: Some(run_id),
                game_id,
                stage: ProgressStage::Cancelled,
                profile_label: profile_label.clone(),
                done_plies: processed_plies,
                total_plies,
                position_index: processed_plies.min(total_plies),
                current_ply: None,
                depth: 0,
                nodes: 0,
                nps: 0,
                elapsed_ms: elapsed_ms_since(run_started_at),
                eta_seconds: None,
                cache_hit: false,
                message: Some("Analysis cancelled.".to_string()),
            });
            return Ok(PipelineRunSummary {
                job_id,
                run_id,
                game_id,
                outcome: PipelineOutcome::Cancelled,
                processed_plies,
                total_plies,
                cache_hits,
                engine_searches,
                brilliant_verifications,
                puzzles_created: 0,
                repertoire_compared: false,
                white_accuracy: None,
                black_accuracy: None,
                white_acpl: None,
                black_acpl: None,
            });
        }
        PipelineSignal::Continue => {}
    }

    // Complete run, optional repertoire comparison, and swap games.current_run_id in ONE transaction.
    let start_is_white = start_pos.turn() == Color::White;
    let (metrics, repertoire_compared) = db.write(move |conn| {
        finalize_run_transaction(
            conn,
            job_id,
            run_id,
            game_id,
            total_plies,
            start_is_white,
            matched_repertoire_id,
        )
    })?;

    // Optional puzzle extraction & 4× MultiPV-3 verification (runs after current_run_id swap
    // so `puzzles::extract_candidates_from_db` sees the newly completed current run, ADR-013 #7).
    let puzzles_created = if options.extract_puzzles && control.signal() == PipelineSignal::Continue
    {
        extract_and_validate_puzzles(
            &db,
            engine,
            &engine_info,
            game_id,
            run_id,
            profile,
            options,
            control,
            &mut cache_hits,
            &mut engine_searches,
        )
        .await
    } else {
        0
    };

    throttled.emit(AnalysisProgress {
        job_id,
        run_id: Some(run_id),
        game_id,
        stage: ProgressStage::Completed,
        profile_label,
        done_plies: total_plies,
        total_plies,
        position_index: total_plies,
        current_ply: None,
        depth: 0,
        nodes: 0,
        nps: 0,
        elapsed_ms: elapsed_ms_since(run_started_at),
        eta_seconds: None,
        cache_hit: false,
        message: Some("Analysis complete.".to_string()),
    });

    Ok(PipelineRunSummary {
        job_id,
        run_id,
        game_id,
        outcome: PipelineOutcome::Completed,
        processed_plies: total_plies,
        total_plies,
        cache_hits,
        engine_searches,
        brilliant_verifications,
        puzzles_created,
        repertoire_compared,
        white_accuracy: metrics.white_accuracy,
        black_accuracy: metrics.black_accuracy,
        white_acpl: metrics.white_acpl,
        black_acpl: metrics.black_acpl,
    })
}

/// Reclassifies an existing `analysis_runs` row strictly from snapshotted evaluations inside
/// `move_analysis` without invoking Stockfish or requiring `engine_evals` rows to still exist.
pub fn reclassify_run(
    conn: &mut Connection,
    run_id: i64,
    new_config: &ClassificationConfig,
) -> AppResult<ReclassifySummary> {
    new_config.validate().map_err(|msg| {
        AppError::settings_invalid_value("Invalid classification configuration.", Some(msg))
    })?;

    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin reclassify run tx"))?;

    let (game_id, existing_settings_json): (i64, String) = tx
        .query_row(
            "SELECT game_id, settings_json FROM analysis_runs WHERE id = ?1;",
            params![run_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load analysis run for reclassify"))?
        .ok_or_else(|| {
            AppError::not_found("Analysis run not found.", Some(format!("run_id={run_id}")))
        })?;

    let (game_meta, stored_moves) = load_game_and_moves(&tx, game_id)?;
    let (_, start_pos, steps) = replay_game(&game_meta.start_fen, &stored_moves)?;
    let start_is_white = start_pos.turn() == Color::White;

    struct ExistingMaRow {
        ply: u32,
        before_cp_white: Option<i32>,
        before_mate_white: Option<i32>,
        after_cp_white: Option<i32>,
        after_mate_white: Option<i32>,
        best_uci: Option<String>,
        classification: Option<String>,
        phase: Option<String>,
        alternatives_json: Option<String>,
        tags_json: Option<String>,
    }

    let existing_rows: Vec<ExistingMaRow> = {
        let mut stmt = tx
            .prepare(
                "SELECT ply, before_cp_white, before_mate_white, after_cp_white, after_mate_white, \
                        best_uci, classification, phase, alternatives_json, tags_json \
                 FROM move_analysis \
                 WHERE run_id = ?1 \
                 ORDER BY ply ASC;",
            )
            .map_err(|err| map_rusqlite_error(err, "prepare load move_analysis for reclassify"))?;
        stmt.query_map(params![run_id], |row| {
            Ok(ExistingMaRow {
                ply: u32::try_from(row.get::<_, i64>(0)?.max(0)).unwrap_or(0),
                before_cp_white: row.get(1)?,
                before_mate_white: row.get(2)?,
                after_cp_white: row.get(3)?,
                after_mate_white: row.get(4)?,
                best_uci: row.get(5)?,
                classification: row.get(6)?,
                phase: row.get(7)?,
                alternatives_json: row.get(8)?,
                tags_json: row.get(9)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query move_analysis for reclassify"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read move_analysis row for reclassify"))?
    };

    let mut all_previous_moves_book = true;
    let mut opponent_prev_loss: Option<f64> = None;
    let mut moves_reclassified = 0usize;

    for row in &existing_rows {
        if row.classification.as_deref() == Some("skipped") {
            all_previous_moves_book = false;
            opponent_prev_loss = None;
            continue;
        }
        let Some(step) = steps.iter().find(|s| s.ply == row.ply) else {
            continue;
        };
        let mover = step.pos_before.turn();
        let ply_is_white = mover == Color::White;

        let snapshot = parse_alternatives_snapshot(row.alternatives_json.as_deref());
        let played_terminal = detect_played_terminal(&step.pos_after);

        let best_line = snapshot.lines.first();
        let raw_best_white = best_line
            .map(|l| engine_white_to_classify(l.score_white))
            .or_else(|| cols_to_white_eval(row.before_cp_white, row.before_mate_white))
            .unwrap_or_else(|| WhiteEval::cp(0));

        let played_line_opt = snapshot
            .lines
            .iter()
            .find(|l| {
                l.pv_uci
                    .first()
                    .is_some_and(|m| m.eq_ignore_ascii_case(&step.uci))
            })
            .or(snapshot.played_line.as_ref());

        let (played_white, played_pv_uci) = if let Some(line) = played_line_opt {
            (
                engine_white_to_classify(line.score_white),
                line.pv_uci.clone(),
            )
        } else if let Some(terminal) = played_terminal {
            (
                terminal_to_white_eval(terminal, mover),
                vec![step.uci.clone()],
            )
        } else if let Some(after_eval) =
            cols_to_white_eval(row.after_cp_white, row.after_mate_white)
        {
            (after_eval, vec![step.uci.clone()])
        } else {
            (raw_best_white, vec![step.uci.clone()])
        };

        let raw_best_mover = raw_best_white.to_mover(mover);
        let raw_played_mover = played_white.to_mover(mover);

        let best_pv_uci = best_line
            .map(|l| l.pv_uci.clone())
            .filter(|pv| !pv.is_empty())
            .or_else(|| row.best_uci.clone().map(|u| vec![u]))
            .unwrap_or_else(|| vec![step.uci.clone()]);
        let eff_best_uci =
            if played_terminal.is_none() && raw_played_mover.is_better_than(raw_best_mover) {
                step.uci.clone()
            } else {
                best_pv_uci
                    .first()
                    .cloned()
                    .or_else(|| row.best_uci.clone())
                    .unwrap_or_else(|| step.uci.clone())
            };

        let second_eval = snapshot
            .lines
            .iter()
            .skip(1)
            .find(|line| {
                line.pv_uci
                    .first()
                    .is_some_and(|m| !m.eq_ignore_ascii_case(&eff_best_uci))
            })
            .map(|line| engine_white_to_classify(line.score_white).to_mover(mover));

        let played_pv_moves = parse_pv_moves(&step.pos_before, &played_pv_uci, MAX_PV_PLIES);
        let sac_analysis = is_real_sacrifice(
            &step.pos_before,
            step.mv,
            (!played_pv_moves.is_empty()).then_some(played_pv_moves.as_slice()),
        );
        let sacrifice_info = SacrificeInfo {
            is_real_sacrifice: sac_analysis.is_real_sacrifice,
            net_loss_points: sac_analysis.max_net_opponent_gain,
            trivially_regained_next_move: sac_analysis.regained_next_move.unwrap_or(false),
            best_non_sac_expected_score: snapshot.best_non_sac_expected_score,
            verified_4x: snapshot.verified_4x.unwrap_or(false),
        };

        let class_input = ClassificationInput {
            best_uci: eff_best_uci.clone(),
            played_uci: step.uci.clone(),
            best_eval: raw_best_mover,
            played_eval: raw_played_mover,
            second_eval,
            played_terminal,
            legal_move_count: step.pos_before.legal_moves().len(),
            is_in_book: snapshot.was_in_book,
            all_previous_moves_book,
            opponent_prev_loss,
            is_obvious_recapture: step.is_obvious_recapture,
            is_only_legal_check_evasion: step.is_only_legal_check_evasion,
            sacrifice: sacrifice_info,
        };
        let class_result = classify_move(&class_input, new_config);

        if class_result.classification != MoveClassification::Book {
            all_previous_moves_book = false;
        }
        opponent_prev_loss = Some(class_result.loss);

        let is_critical = compute_is_critical(
            row.before_cp_white,
            row.before_mate_white,
            row.after_cp_white,
            row.after_mate_white,
            ply_is_white,
            new_config,
        );

        let stored_motifs = load_stored_motifs_for_ply(&tx, run_id, row.ply)?;
        let phase_opt = row.phase.as_deref().and_then(parse_phase_str);
        let explanation_json = build_explanation_json(
            step,
            &eff_best_uci,
            &played_pv_uci,
            &best_pv_uci,
            &class_result,
            &stored_motifs,
            phase_opt,
        )?;

        let mut tag_strings: Vec<&'static str> =
            class_result.tags.iter().map(|t| t.as_str()).collect();
        if tag_strings.is_empty()
            && let Some(prev_tags) = &row.tags_json
            && let Ok(parsed) = serde_json::from_str::<Vec<String>>(prev_tags)
            && parsed.iter().any(|t| t == "forced")
            && class_result.classification == MoveClassification::Forced
        {
            tag_strings.push("forced");
        }
        let tags_json = serde_json::to_string(&tag_strings).map_err(|err| {
            AppError::internal(
                "Failed to serialize reclassified tags.",
                Some(err.to_string()),
            )
        })?;

        tx.execute(
            "UPDATE move_analysis \
             SET loss = ?1, cpl = ?2, move_accuracy = ?3, classification = ?4, \
                 is_critical = ?5, tags_json = ?6, explanation_json = ?7 \
             WHERE run_id = ?8 AND ply = ?9;",
            params![
                class_result.loss,
                class_result.cpl,
                class_result.move_accuracy,
                class_result.classification.as_str(),
                i64::from(is_critical),
                &tags_json,
                explanation_json.as_deref(),
                run_id,
                i64::from(row.ply),
            ],
        )
        .map_err(|err| map_rusqlite_error(err, "update reclassified move_analysis"))?;
        moves_reclassified += 1;
    }

    let metrics = compute_run_metrics(&tx, run_id, start_is_white)?;
    let updated_settings = update_settings_classifier_version(&existing_settings_json, new_config);

    tx.execute(
        "UPDATE analysis_runs \
         SET classifier_version = ?1, settings_json = ?2, \
             white_accuracy = ?3, black_accuracy = ?4, \
             white_acpl = ?5, black_acpl = ?6 \
         WHERE id = ?7;",
        params![
            i64::from(new_config.classifier_version),
            &updated_settings,
            metrics.white_accuracy,
            metrics.black_accuracy,
            metrics.white_acpl,
            metrics.black_acpl,
            run_id,
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "update reclassified analysis_runs"))?;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit reclassify run tx"))?;

    Ok(ReclassifySummary {
        run_id,
        game_id,
        classifier_version: new_config.classifier_version,
        moves_reclassified,
        white_accuracy: metrics.white_accuracy,
        black_accuracy: metrics.black_accuracy,
        white_acpl: metrics.white_acpl,
        black_acpl: metrics.black_acpl,
    })
}

fn elapsed_ms_since(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn starting_position_index(done_plies: usize, total_plies: usize) -> usize {
    if total_plies == 0 {
        0
    } else {
        done_plies.saturating_add(1).min(total_plies)
    }
}

fn record_skipped_error_ply(
    db: &Arc<Database>,
    job_id: i64,
    run_id: i64,
    ply: u32,
    phase: GamePhase,
    next_ply_done: usize,
    reason: &str,
) -> AppResult<()> {
    let alternatives_json = serde_json::json!({
        "lines": [],
        "skipped_error": reason,
    })
    .to_string();
    let tags_json = serde_json::json!(["skipped_error"]).to_string();
    let ma_row = MoveAnalysisInsert {
        run_id,
        ply,
        eval_before_key: None,
        eval_played_key: None,
        before_cp_white: None,
        before_mate_white: None,
        after_cp_white: None,
        after_mate_white: None,
        best_uci: None,
        loss: 0.0,
        cpl: 0,
        move_accuracy: None,
        classification: "skipped".to_string(),
        phase: phase.as_str().to_string(),
        is_critical: false,
        depth: 0,
        nodes: 0,
        alternatives_json,
        tags_json,
        explanation_json: None,
    };
    db.write(move |conn| {
        persist_move_analysis_and_progress(conn, job_id, next_ply_done, &ma_row, &[])
    })
}

#[allow(clippy::too_many_arguments)]
async fn fetch_position_with_restart_retry(
    db: &Arc<Database>,
    engine: &EngineHandle,
    engine_info: &mut EngineInfo,
    start_fen: Option<&str>,
    history_uci: &[String],
    searchmoves: &[String],
    profile: AnalysisProfile,
    game_key: &str,
    force_new_game: bool,
    options: &PipelineOptions,
    control: &PipelineControl,
) -> AppResult<FetchOutcome> {
    let first = fetch_or_search_cancellable(
        db,
        engine,
        engine_info,
        start_fen,
        history_uci,
        searchmoves,
        profile,
        game_key,
        force_new_game,
        options,
    )
    .await;

    match first {
        Ok(FetchOutcome::Eval(ref fetch)) if !fetch.lines.is_empty() => first,
        Ok(FetchOutcome::Cancelled) => Ok(FetchOutcome::Cancelled),
        Err(err) if err.code == ErrorCode::EngineMissing => Err(err),
        Ok(FetchOutcome::Eval(_)) | Err(_) => {
            if control.signal() != PipelineSignal::Continue {
                return Ok(FetchOutcome::Cancelled);
            }
            if let Ok(restarted_info) = engine.restart().await {
                *engine_info = restarted_info;
            }
            if control.signal() != PipelineSignal::Continue {
                return Ok(FetchOutcome::Cancelled);
            }
            fetch_or_search_cancellable(
                db,
                engine,
                engine_info,
                start_fen,
                history_uci,
                searchmoves,
                profile,
                game_key,
                true,
                options,
            )
            .await
        }
    }
}

enum FetchOutcome {
    Eval(EvalFetch),
    Cancelled,
}

#[allow(clippy::too_many_arguments)]
fn handle_search_cancelled<E: ProgressEmitter>(
    db: &Arc<Database>,
    control: &PipelineControl,
    throttled: &mut ThrottledProgressEmitter<'_, E>,
    job_id: i64,
    run_id: i64,
    game_id: i64,
    profile_label: &str,
    processed_plies: usize,
    total_plies: usize,
    current_ply: Option<u32>,
    elapsed_ms: u64,
) -> PipelineOutcome {
    match control.signal() {
        PipelineSignal::Pause => {
            let _ = db.write(move |conn| {
                pause_run_and_job(conn, job_id, run_id, game_id, processed_plies)
            });
            throttled.emit(AnalysisProgress {
                job_id,
                run_id: Some(run_id),
                game_id,
                stage: ProgressStage::Paused,
                profile_label: profile_label.to_string(),
                done_plies: processed_plies,
                total_plies,
                position_index: starting_position_index(processed_plies, total_plies),
                current_ply,
                depth: 0,
                nodes: 0,
                nps: 0,
                elapsed_ms,
                eta_seconds: None,
                cache_hit: false,
                message: Some("Analysis paused.".to_string()),
            });
            PipelineOutcome::Paused
        }
        PipelineSignal::Cancel => {
            let _ = db.write(move |conn| cancel_run_and_job(conn, job_id, run_id, game_id));
            throttled.emit(AnalysisProgress {
                job_id,
                run_id: Some(run_id),
                game_id,
                stage: ProgressStage::Cancelled,
                profile_label: profile_label.to_string(),
                done_plies: processed_plies,
                total_plies,
                position_index: starting_position_index(processed_plies, total_plies),
                current_ply,
                depth: 0,
                nodes: 0,
                nps: 0,
                elapsed_ms,
                eta_seconds: None,
                cache_hit: false,
                message: Some("Analysis cancelled.".to_string()),
            });
            PipelineOutcome::Cancelled
        }
        PipelineSignal::Continue => {
            // Engine search was cancelled or preempted externally: requeue cleanly,
            // preserving `next_ply` instead of marking the job failed.
            let _ = db.write(move |conn| {
                requeue_job_after_cancel(conn, job_id, processed_plies).map(|_| ())
            });
            throttled.emit(AnalysisProgress {
                job_id,
                run_id: Some(run_id),
                game_id,
                stage: ProgressStage::Paused,
                profile_label: profile_label.to_string(),
                done_plies: processed_plies,
                total_plies,
                position_index: starting_position_index(processed_plies, total_plies),
                current_ply,
                depth: 0,
                nodes: 0,
                nps: 0,
                elapsed_ms,
                eta_seconds: None,
                cache_hit: false,
                message: Some(
                    "Analysis requeued after engine cancellation or preemption.".to_string(),
                ),
            });
            PipelineOutcome::Requeued
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn fetch_or_search(
    db: &Arc<Database>,
    engine: &EngineHandle,
    engine_info: &EngineInfo,
    start_fen: Option<&str>,
    history_uci: &[String],
    searchmoves: &[String],
    profile: AnalysisProfile,
    game_key: &str,
    force_new_game: bool,
    options: &PipelineOptions,
) -> AppResult<EvalFetch> {
    match fetch_or_search_cancellable(
        db,
        engine,
        engine_info,
        start_fen,
        history_uci,
        searchmoves,
        profile,
        game_key,
        force_new_game,
        options,
    )
    .await?
    {
        FetchOutcome::Eval(fetch) => Ok(fetch),
        FetchOutcome::Cancelled => Err(AppError::invalid_input(
            "The engine search was cancelled before finishing.",
            None::<String>,
        )),
    }
}

#[allow(clippy::too_many_arguments)]
async fn fetch_or_search_cancellable(
    db: &Arc<Database>,
    engine: &EngineHandle,
    engine_info: &EngineInfo,
    start_fen: Option<&str>,
    history_uci: &[String],
    searchmoves: &[String],
    profile: AnalysisProfile,
    game_key: &str,
    force_new_game: bool,
    options: &PipelineOptions,
) -> AppResult<FetchOutcome> {
    let validated = ValidatedPosition::validate(start_fen, history_uci, searchmoves)?;
    let full_fen = canonical_full_fen(&validated);
    let (cache_input, exact_key) =
        build_cache_key_for_position(&validated, engine_info, profile, options.tb_set.as_deref());

    let lookup_input = cache_input.clone();
    let full_fen_lookup = full_fen.clone();
    let reuse_mode = options.cache_reuse;
    if let Some(hit) = db.read(move |conn| {
        lookup_eval_with_policy(conn, &full_fen_lookup, &lookup_input, reuse_mode)
    })? {
        return Ok(FetchOutcome::Eval(EvalFetch {
            cache_key: hit.eval.cache_key,
            depth: hit.eval.depth.unwrap_or(0),
            nodes: hit.eval.nodes.unwrap_or(0),
            nps: 0,
            lines: hit.eval.lines,
            cache_hit: true,
            reused_label: hit.reused_settings_label,
        }));
    }

    let mut req = SearchRequest::new(
        start_fen.map(ToOwned::to_owned),
        history_uci.to_vec(),
        profile,
        options.search_priority,
    )
    .with_searchmoves(searchmoves.to_vec())
    .with_game_key(game_key.to_string())
    .with_force_new_game(force_new_game);
    if let Some(tb) = &options.tb_set {
        req = req.with_tb_set(tb.clone());
    }
    if let Some(timeout) = options.search_timeout {
        req = req.with_timeout(timeout);
    }

    let ticket = engine.submit(req).await?;
    let result: SearchResult = match ticket.wait().await? {
        SearchOutcome::Completed(r) => *r,
        SearchOutcome::Cancelled => return Ok(FetchOutcome::Cancelled),
    };
    let store_input = cache_input;
    let store_fen = full_fen;
    let result_for_store = result.clone();
    let stored_key = if !result.is_terminal && !result.lines.is_empty() {
        db.write(move |conn| {
            store_completed_eval(conn, &store_fen, &store_input, &result_for_store)
        })?
    } else {
        exact_key
    };

    Ok(FetchOutcome::Eval(EvalFetch {
        cache_key: stored_key,
        lines: result.lines,
        depth: result.depth,
        nodes: result.nodes,
        nps: result.nps,
        cache_hit: false,
        reused_label: None,
    }))
}

#[allow(clippy::too_many_arguments)]
async fn extract_and_validate_puzzles(
    db: &Arc<Database>,
    engine: &EngineHandle,
    engine_info: &EngineInfo,
    game_id: i64,
    run_id: i64,
    base_profile: AnalysisProfile,
    options: &PipelineOptions,
    control: &PipelineControl,
    cache_hits: &mut usize,
    engine_searches: &mut usize,
) -> usize {
    let candidates = match db.read(move |conn| extract_candidates_from_db(conn, game_id)) {
        Ok(list) => list,
        Err(_) => return 0,
    };
    if candidates.is_empty() {
        return 0;
    }

    let base_nodes = match base_profile.limit() {
        SearchLimit::Nodes(n) => n,
        SearchLimit::Depth(_) => 300_000,
        SearchLimit::MovetimeMs(_) | SearchLimit::Infinite => 300_000,
    };
    let verify_budget =
        verification_node_budget_with_cap(base_nodes, options.max_verification_nodes);
    let verify_profile = AnalysisProfile::Custom {
        limit: SearchLimit::Nodes(verify_budget),
        multipv: 3,
    };
    let game_key = format!("puzzle-verify-{game_id}-{run_id}");
    let mut created = 0usize;

    for cand in candidates {
        if control.signal() != PipelineSignal::Continue {
            break;
        }
        let Ok(validated) = extend_puzzle_line_async(
            db,
            engine,
            engine_info,
            &cand.fen_before,
            verify_profile,
            &game_key,
            options,
            cache_hits,
            engine_searches,
        )
        .await
        else {
            continue;
        };

        let ply_u32 = u32::try_from(cand.ply.max(0)).unwrap_or(0);
        let (explanation_json, themes_str, was_top_move) = db
            .read(move |conn| {
                let (exp, best_uci): (Option<String>, Option<String>) = conn
                    .query_row(
                        "SELECT explanation_json, best_uci FROM move_analysis \
                         WHERE run_id = ?1 AND ply = ?2;",
                        params![run_id, i64::from(ply_u32)],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(|err| map_rusqlite_error(err, "load move_analysis for puzzle"))?
                    .unwrap_or((None, None));
                let mut stmt = conn
                    .prepare(
                        "SELECT DISTINCT tag FROM motifs \
                         WHERE run_id = ?1 AND ply = ?2 AND LOWER(confidence) = 'confirmed' \
                         ORDER BY tag ASC;",
                    )
                    .map_err(|err| map_rusqlite_error(err, "prepare puzzle themes query"))?;
                let tags: Vec<String> = stmt
                    .query_map(params![run_id, i64::from(ply_u32)], |r| r.get(0))
                    .map_err(|err| map_rusqlite_error(err, "query puzzle themes"))?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|err| map_rusqlite_error(err, "read puzzle theme"))?;
                let themes = (!tags.is_empty()).then(|| tags.join(","));
                Ok((exp, themes, best_uci))
            })
            .unwrap_or((None, None, None));

        let key_move = validated.solution_moves_uci.first().map(String::as_str);
        let first_appeared_nodes =
            if key_move.is_some() && was_top_move.as_deref().is_some_and(|b| Some(b) == key_move) {
                base_nodes
            } else {
                verify_budget
            };
        let difficulty = compute_difficulty(DifficultyInputs {
            solution_len: validated.solver_move_count,
            is_quiet_key_move: validated.is_quiet_key_move,
            first_appeared_nodes,
        });

        let input = NewPuzzleInput {
            fen: validated.fen,
            side: validated.side,
            solution_moves_uci: validated.solution_moves_uci,
            root_accepted_uci: validated.root_accepted_uci,
            accepted_by_solver_ply: validated.accepted_by_solver_ply,
            explanation_json,
            themes: themes_str,
            difficulty: Some(difficulty),
            source_game_id: Some(cand.game_id),
            source_ply: Some(cand.ply),
            due_date: None,
        };

        if db.write(move |conn| insert_puzzle(conn, &input)).is_ok() {
            created += 1;
        }
    }

    created
}

#[allow(clippy::too_many_arguments)]
async fn extend_puzzle_line_async(
    db: &Arc<Database>,
    engine: &EngineHandle,
    engine_info: &EngineInfo,
    start_fen: &str,
    verify_profile: AnalysisProfile,
    game_key: &str,
    options: &PipelineOptions,
    cache_hits: &mut usize,
    engine_searches: &mut usize,
) -> Result<puzzles::ValidatedPuzzle, ()> {
    let parsed: Fen = start_fen.trim().parse().map_err(|_| ())?;
    let start_pos: Chess = parsed
        .into_position(CastlingMode::Standard)
        .map_err(|_| ())?;
    if start_pos.legal_moves().len() < 2 {
        return Err(());
    }

    let canonical_start_fen = Fen::from_position(&start_pos, EnPassantMode::Legal).to_string();
    let side = match start_pos.turn() {
        Color::White => "white",
        Color::Black => "black",
    }
    .to_string();

    let root_fetch = fetch_or_search(
        db,
        engine,
        engine_info,
        Some(&canonical_start_fen),
        &[],
        &[],
        verify_profile,
        game_key,
        false,
        options,
    )
    .await
    .map_err(|_| ())?;
    if root_fetch.cache_hit {
        *cache_hits += 1;
    } else {
        *engine_searches += 1;
    }
    let root_lines: Vec<PuzzleSearchLine> = root_fetch
        .lines
        .iter()
        .map(|l| pv_line_to_puzzle_line(l, start_pos.turn()))
        .collect();
    let ValidationDecision::Accepted(root_acc) = validate_search_lines(&root_lines) else {
        return Err(());
    };

    let root_mv = UciMove::from_str(&root_acc.best_uci)
        .ok()
        .and_then(|u| u.to_move(&start_pos).ok())
        .ok_or(())?;
    let mut pos = start_pos;
    pos.play_unchecked(root_mv);
    let is_quiet_key_move = !root_mv.is_capture() && !pos.is_check();

    let mut solution_moves_uci = vec![UciMove::from_standard(root_mv).to_string()];
    let mut accepted_by_solver_ply = vec![root_acc.accepted_uci.clone()];
    let mut solver_move_count = 1usize;

    while solver_move_count < MAX_SOLVER_MOVES {
        if pos.is_game_over() {
            break;
        }
        let opp_fen = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
        let Ok(opp_fetch) = fetch_or_search(
            db,
            engine,
            engine_info,
            Some(&opp_fen),
            &[],
            &[],
            verify_profile,
            game_key,
            false,
            options,
        )
        .await
        else {
            break;
        };
        if opp_fetch.cache_hit {
            *cache_hits += 1;
        } else {
            *engine_searches += 1;
        }
        let Some(opp_best_uci) = opp_fetch.lines.first().and_then(|l| l.pv_uci.first()) else {
            break;
        };
        let Some(opp_mv) = UciMove::from_str(opp_best_uci)
            .ok()
            .and_then(|u| u.to_move(&pos).ok())
        else {
            break;
        };
        let mut after_opp = pos.clone();
        after_opp.play_unchecked(opp_mv);
        if after_opp.is_game_over() || after_opp.legal_moves().len() < 2 {
            break;
        }

        let next_fen = Fen::from_position(&after_opp, EnPassantMode::Legal).to_string();
        let Ok(next_fetch) = fetch_or_search(
            db,
            engine,
            engine_info,
            Some(&next_fen),
            &[],
            &[],
            verify_profile,
            game_key,
            false,
            options,
        )
        .await
        else {
            break;
        };
        if next_fetch.cache_hit {
            *cache_hits += 1;
        } else {
            *engine_searches += 1;
        }
        let next_lines: Vec<PuzzleSearchLine> = next_fetch
            .lines
            .iter()
            .map(|l| pv_line_to_puzzle_line(l, after_opp.turn()))
            .collect();
        let ValidationDecision::Accepted(next_acc) = validate_search_lines(&next_lines) else {
            break;
        };
        let Some(next_mv) = UciMove::from_str(&next_acc.best_uci)
            .ok()
            .and_then(|u| u.to_move(&after_opp).ok())
        else {
            break;
        };

        solution_moves_uci.push(UciMove::from_standard(opp_mv).to_string());
        solution_moves_uci.push(UciMove::from_standard(next_mv).to_string());
        accepted_by_solver_ply.push(next_acc.accepted_uci);
        solver_move_count += 1;

        after_opp.play_unchecked(next_mv);
        pos = after_opp;
    }

    Ok(puzzles::ValidatedPuzzle {
        fen: canonical_start_fen,
        side,
        solution_moves_uci,
        accepted_by_solver_ply,
        root_accepted_uci: root_acc.accepted_uci,
        solver_move_count,
        is_quiet_key_move,
    })
}

fn verification_profile_for_brilliant(
    base_profile: AnalysisProfile,
    max_verification_nodes: u64,
) -> AnalysisProfile {
    let limit = match base_profile.limit() {
        SearchLimit::Nodes(n) => {
            SearchLimit::Nodes(verification_node_budget_with_cap(n, max_verification_nodes))
        }
        SearchLimit::Depth(d) => SearchLimit::Depth(d.saturating_add(2)),
        SearchLimit::MovetimeMs(ms) => SearchLimit::MovetimeMs(ms.saturating_mul(4).min(60_000)),
        SearchLimit::Infinite => SearchLimit::Nodes(verification_node_budget_with_cap(
            300_000,
            max_verification_nodes,
        )),
    };
    AnalysisProfile::Custom { limit, multipv: 2 }
}

fn load_game_and_moves(conn: &Connection, game_id: i64) -> AppResult<(GameMeta, Vec<StoredMove>)> {
    let meta = conn
        .query_row(
            "SELECT id, start_fen, user_color FROM games WHERE id = ?1 AND deleted_at IS NULL;",
            params![game_id],
            |row| {
                Ok(GameMeta {
                    id: row.get(0)?,
                    start_fen: row.get(1)?,
                    user_color: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "load game metadata for analysis"))?
        .ok_or_else(|| {
            AppError::not_found(
                "Game not found or is in the recycle bin.",
                Some(format!("game_id={game_id}")),
            )
        })?;

    let mut stmt = conn
        .prepare("SELECT ply, san, uci FROM moves WHERE game_id = ?1 ORDER BY ply ASC;")
        .map_err(|err| map_rusqlite_error(err, "prepare load game moves"))?;
    let moves: Vec<StoredMove> = stmt
        .query_map(params![game_id], |row| {
            Ok(StoredMove {
                ply: u32::try_from(row.get::<_, i64>(0)?.max(0)).unwrap_or(0),
                san: row.get(1)?,
                uci: row.get(2)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "query game moves"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read game move row"))?;

    Ok((meta, moves))
}

fn replay_game(
    start_fen: &str,
    moves: &[StoredMove],
) -> AppResult<(Option<String>, Chess, Vec<ReplayStep>)> {
    let trimmed = start_fen.trim();
    let parsed: Fen = trimmed.parse().map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::InvalidFen,
            "Game start FEN could not be parsed.",
            Some(format!("fen={trimmed}: {err}")),
        )
    })?;
    let start_pos: Chess = parsed
        .into_position(CastlingMode::Standard)
        .map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::InvalidFen,
                "Game start FEN is illegal.",
                Some(format!("fen={trimmed}: {err}")),
            )
        })?;
    let canonical_start = Fen::from_position(&start_pos, EnPassantMode::Legal).to_string();
    let start_fen_opt = if canonical_start == STARTING_FEN {
        None
    } else {
        Some(canonical_start)
    };

    let mut pos = start_pos.clone();
    let mut history_uci = Vec::with_capacity(moves.len());
    let mut steps = Vec::with_capacity(moves.len());
    let mut prev_capture_dest = None;

    for mv_row in moves {
        let uci_move = UciMove::from_ascii(mv_row.uci.trim().as_bytes()).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::PgnIllegalMove,
                "Stored game move has invalid UCI syntax.",
                Some(format!("ply={} uci={}: {err}", mv_row.ply, mv_row.uci)),
            )
        })?;
        let legal_mv = uci_move.to_move(&pos).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::PgnIllegalMove,
                "Stored game move is illegal in the game position.",
                Some(format!("ply={} uci={}: {err}", mv_row.ply, mv_row.uci)),
            )
        })?;

        let is_obvious_recapture =
            legal_mv.is_capture() && prev_capture_dest == Some(legal_mv.to());
        let is_only_legal_check_evasion = pos.is_check() && pos.legal_moves().len() == 1;

        let pos_before = pos.clone();
        let history_before = history_uci.clone();
        let canonical_uci = legal_mv.to_uci(CastlingMode::Standard).to_string();
        pos.play_unchecked(legal_mv);
        prev_capture_dest = legal_mv.is_capture().then(|| legal_mv.to());
        history_uci.push(canonical_uci.clone());

        steps.push(ReplayStep {
            ply: mv_row.ply,
            san: mv_row.san.clone(),
            uci: canonical_uci,
            pos_before,
            pos_after: pos.clone(),
            history_before,
            mv: legal_mv,
            is_obvious_recapture,
            is_only_legal_check_evasion,
        });
    }

    Ok((start_fen_opt, start_pos, steps))
}

fn open_or_resume_run(
    conn: &Connection,
    game_id: i64,
    profile_label: &str,
    settings_json: &str,
    engine_name: &str,
    classifier_version: u32,
    resume_from: usize,
) -> AppResult<i64> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    if resume_from > 0 {
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM analysis_runs \
                 WHERE game_id = ?1 AND status IN ('paused', 'partial', 'running') AND profile = ?2 \
                 ORDER BY id DESC LIMIT 1;",
                params![game_id, profile_label],
                |r| r.get(0),
            )
            .optional()
            .map_err(|err| map_rusqlite_error(err, "lookup resumable analysis_run"))?;
        if let Some(run_id) = existing {
            conn.execute(
                "UPDATE analysis_runs SET status = 'running', engine_name = ?1 WHERE id = ?2;",
                params![engine_name, run_id],
            )
            .map_err(|err| map_rusqlite_error(err, "mark resumed analysis_run running"))?;
            return Ok(run_id);
        }
    }

    conn.execute(
        "INSERT INTO analysis_runs ( \
           game_id, profile, settings_json, engine_name, classifier_version, \
           status, started_at, finished_at \
         ) VALUES (?1, ?2, ?3, ?4, ?5, 'running', ?6, NULL);",
        params![
            game_id,
            profile_label,
            settings_json,
            engine_name,
            i64::from(classifier_version),
            &now_ts,
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "insert analysis_run"))?;
    Ok(conn.last_insert_rowid())
}

fn load_matching_repertoire_keys(
    conn: &Connection,
    user_color: Option<&str>,
    explicit_rep_id: Option<i64>,
    auto_match: bool,
) -> AppResult<(Option<i64>, HashSet<String>)> {
    let Some(color_str) = user_color else {
        return Ok((None, HashSet::new()));
    };
    let Ok(owner_color) = ColorSide::parse(color_str) else {
        return Ok((None, HashSet::new()));
    };

    let matched_id = if let Some(rep_id) = explicit_rep_id {
        let rep_color: Option<String> = conn
            .query_row(
                "SELECT color FROM repertoires WHERE id = ?1;",
                params![rep_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|err| map_rusqlite_error(err, "lookup explicit repertoire color"))?;
        rep_color
            .and_then(|c| ColorSide::parse(&c).ok())
            .filter(|&c| c == owner_color)
            .map(|_| rep_id)
    } else if auto_match {
        list_repertoires(conn, Some(owner_color))?
            .into_iter()
            .next()
            .map(|r| r.id)
    } else {
        None
    };

    let Some(rep_id) = matched_id else {
        return Ok((None, HashSet::new()));
    };

    let mut stmt = conn
        .prepare("SELECT DISTINCT position_key FROM repertoire_moves WHERE repertoire_id = ?1;")
        .map_err(|err| map_rusqlite_error(err, "prepare repertoire keys query"))?;
    let keys: HashSet<String> = stmt
        .query_map(params![rep_id], |r| r.get::<_, String>(0))
        .map_err(|err| map_rusqlite_error(err, "query repertoire keys"))?
        .collect::<Result<HashSet<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read repertoire position_key"))?;

    Ok((Some(rep_id), keys))
}

fn load_resume_state(
    conn: &Connection,
    run_id: i64,
    resume_from: usize,
    initial_phase: GamePhase,
    _start_is_white: bool,
) -> AppResult<ResumeState> {
    let mut stmt = conn
        .prepare(
            "SELECT classification, phase, loss FROM move_analysis \
             WHERE run_id = ?1 AND ply <= ?2 \
             ORDER BY ply ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare load resume state"))?;
    let rows: Vec<(Option<String>, Option<String>, Option<f64>)> = stmt
        .query_map(
            params![run_id, i64::try_from(resume_from).unwrap_or(0)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|err| map_rusqlite_error(err, "query resume state"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read resume state row"))?;

    let mut all_book = true;
    let mut phase = initial_phase;
    let mut prev_loss = None;
    for (class_opt, phase_opt, loss_opt) in rows {
        if class_opt.as_deref() != Some("book") {
            all_book = false;
        }
        if let Some(p) = phase_opt.as_deref().and_then(parse_phase_str) {
            phase = phase.max(p);
        }
        prev_loss = loss_opt;
    }

    Ok(ResumeState {
        all_previous_moves_book: all_book,
        current_phase: phase,
        opponent_prev_loss: prev_loss,
    })
}

fn persist_move_analysis_and_progress(
    conn: &mut Connection,
    job_id: i64,
    next_ply: usize,
    ma: &MoveAnalysisInsert,
    motifs: &[MotifRecord],
) -> AppResult<()> {
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin persist move_analysis tx"))?;

    tx.execute(
        "INSERT INTO move_analysis ( \
           run_id, ply, eval_before_key, eval_played_key, \
           before_cp_white, before_mate_white, after_cp_white, after_mate_white, \
           best_uci, loss, cpl, move_accuracy, classification, phase, is_critical, \
           depth, nodes, alternatives_json, tags_json, explanation_json \
         ) VALUES ( \
           ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, \
           ?16, ?17, ?18, ?19, ?20 \
         ) ON CONFLICT(run_id, ply) DO UPDATE SET \
           eval_before_key = excluded.eval_before_key, \
           eval_played_key = excluded.eval_played_key, \
           before_cp_white = excluded.before_cp_white, \
           before_mate_white = excluded.before_mate_white, \
           after_cp_white = excluded.after_cp_white, \
           after_mate_white = excluded.after_mate_white, \
           best_uci = excluded.best_uci, \
           loss = excluded.loss, \
           cpl = excluded.cpl, \
           move_accuracy = excluded.move_accuracy, \
           classification = excluded.classification, \
           phase = excluded.phase, \
           is_critical = excluded.is_critical, \
           depth = excluded.depth, \
           nodes = excluded.nodes, \
           alternatives_json = excluded.alternatives_json, \
           tags_json = excluded.tags_json, \
           explanation_json = excluded.explanation_json;",
        params![
            ma.run_id,
            i64::from(ma.ply),
            ma.eval_before_key.as_deref(),
            ma.eval_played_key.as_deref(),
            ma.before_cp_white,
            ma.before_mate_white,
            ma.after_cp_white,
            ma.after_mate_white,
            ma.best_uci.as_deref(),
            ma.loss,
            ma.cpl,
            ma.move_accuracy,
            &ma.classification,
            &ma.phase,
            i64::from(ma.is_critical),
            i64::from(ma.depth),
            i64::try_from(ma.nodes).unwrap_or(i64::MAX),
            &ma.alternatives_json,
            &ma.tags_json,
            ma.explanation_json.as_deref(),
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "upsert move_analysis row"))?;

    tx.execute(
        "DELETE FROM motifs WHERE run_id = ?1 AND ply = ?2;",
        params![ma.run_id, i64::from(ma.ply)],
    )
    .map_err(|err| map_rusqlite_error(err, "clear old motifs for ply"))?;

    for rec in motifs {
        let dir_str = rec.direction.map(|d| match d {
            MotifDirection::Allowed => "allowed",
            MotifDirection::Missed => "missed",
        });
        let conf_str = match rec.confidence {
            MotifConfidence::Confirmed => "confirmed",
            MotifConfidence::Possible => "possible",
        };
        let evidence_json = rec.evidence_json().map_err(|err| {
            AppError::internal("Failed to serialize motif evidence.", Some(err.to_string()))
        })?;
        tx.execute(
            "INSERT INTO motifs (run_id, ply, tag, direction, confidence, evidence_json) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6);",
            params![
                ma.run_id,
                i64::from(ma.ply),
                rec.tag.as_str(),
                dir_str,
                conf_str,
                &evidence_json,
            ],
        )
        .map_err(|err| map_rusqlite_error(err, "insert motif row"))?;
    }

    update_job_progress(&tx, job_id, next_ply)?;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit persist move_analysis tx"))?;
    Ok(())
}

fn update_previous_after_eval(
    conn: &mut Connection,
    run_id: i64,
    prev_ply: u32,
    prev_is_white: bool,
    after_cp_white: Option<i32>,
    after_mate_white: Option<i32>,
    cfg: &ClassificationConfig,
) -> AppResult<()> {
    let before: Option<(Option<i32>, Option<i32>)> = conn
        .query_row(
            "SELECT before_cp_white, before_mate_white FROM move_analysis \
             WHERE run_id = ?1 AND ply = ?2;",
            params![run_id, i64::from(prev_ply)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|err| map_rusqlite_error(err, "read previous move_analysis before eval"))?;
    let Some((before_cp, before_mate)) = before else {
        return Ok(());
    };
    let is_critical = compute_is_critical(
        before_cp,
        before_mate,
        after_cp_white,
        after_mate_white,
        prev_is_white,
        cfg,
    );
    conn.execute(
        "UPDATE move_analysis \
         SET after_cp_white = ?1, after_mate_white = ?2, is_critical = ?3 \
         WHERE run_id = ?4 AND ply = ?5;",
        params![
            after_cp_white,
            after_mate_white,
            i64::from(is_critical),
            run_id,
            i64::from(prev_ply),
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "update previous move_analysis after eval"))?;
    Ok(())
}

fn pause_run_and_job(
    conn: &mut Connection,
    job_id: i64,
    run_id: i64,
    game_id: i64,
    next_ply: usize,
) -> AppResult<()> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin pause run and job tx"))?;
    tx.execute(
        "UPDATE analysis_runs SET status = 'paused' WHERE id = ?1;",
        params![run_id],
    )
    .map_err(|err| map_rusqlite_error(err, "mark run paused"))?;
    tx.execute(
        "UPDATE analysis_jobs SET status = 'paused', next_ply = ?1, updated_at = ?2 WHERE id = ?3;",
        params![i64::try_from(next_ply).unwrap_or(i64::MAX), &now_ts, job_id],
    )
    .map_err(|err| map_rusqlite_error(err, "mark job paused"))?;
    sync_game_analysis_status(&tx, game_id, &now_ts)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit pause run and job tx"))?;
    Ok(())
}

fn cancel_run_and_job(
    conn: &mut Connection,
    job_id: i64,
    run_id: i64,
    game_id: i64,
) -> AppResult<()> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin cancel run and job tx"))?;
    tx.execute(
        "UPDATE analysis_runs SET status = 'partial' WHERE id = ?1;",
        params![run_id],
    )
    .map_err(|err| map_rusqlite_error(err, "mark cancelled run partial"))?;
    tx.execute(
        "UPDATE analysis_jobs SET status = 'cancelled', updated_at = ?1 WHERE id = ?2;",
        params![&now_ts, job_id],
    )
    .map_err(|err| map_rusqlite_error(err, "mark job cancelled"))?;
    sync_game_analysis_status(&tx, game_id, &now_ts)?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit cancel run and job tx"))?;
    Ok(())
}

async fn record_pipeline_failure(
    db: &Arc<Database>,
    job_id: i64,
    run_id: i64,
    game_id: i64,
    done_plies: usize,
    err: &AppError,
) {
    let err_msg = format_error_with_recovery(err);
    let _ = db.write(move |conn| {
        let now_ts = format_utc_rfc3339(SystemTime::now());
        let tx = conn
            .transaction()
            .map_err(|e| map_rusqlite_error(e, "begin record pipeline failure tx"))?;
        let run_status = if done_plies > 0 { "partial" } else { "failed" };
        tx.execute(
            "UPDATE analysis_runs SET status = ?1 WHERE id = ?2;",
            params![run_status, run_id],
        )
        .map_err(|e| map_rusqlite_error(e, "update run status on failure"))?;
        let job = get_job(&tx, job_id)?;
        let attempts = if job.status == JobStatus::Running {
            job.attempts
        } else {
            job.attempts.saturating_add(1)
        };
        tx.execute(
            "UPDATE analysis_jobs \
             SET status = 'failed', next_ply = ?1, attempts = ?2, last_error = ?3, updated_at = ?4 \
             WHERE id = ?5;",
            params![
                i64::try_from(done_plies).unwrap_or(i64::MAX),
                i64::from(attempts),
                &err_msg,
                &now_ts,
                job_id,
            ],
        )
        .map_err(|e| map_rusqlite_error(e, "mark job failed on pipeline error"))?;
        sync_game_analysis_status(&tx, game_id, &now_ts)?;
        tx.commit()
            .map_err(|e| map_rusqlite_error(e, "commit record pipeline failure tx"))?;
        Ok(())
    });
}

fn finalize_run_transaction(
    conn: &mut Connection,
    job_id: i64,
    run_id: i64,
    game_id: i64,
    total_plies: usize,
    start_is_white: bool,
    matched_repertoire_id: Option<i64>,
) -> AppResult<(RunMetrics, bool)> {
    let now_ts = format_utc_rfc3339(SystemTime::now());
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin finalize analysis run tx"))?;

    let metrics = compute_run_metrics(&tx, run_id, start_is_white)?;

    let mut repertoire_compared = false;
    if let Some(rep_id) = matched_repertoire_id
        && let Ok(comparison) = compare_game_with_repertoire(&tx, game_id, rep_id)
    {
        record_game_deviation(&tx, run_id, &comparison)?;
        repertoire_compared = true;
    }

    tx.execute(
        "UPDATE analysis_runs \
         SET status = 'complete', \
             white_accuracy = ?1, black_accuracy = ?2, \
             white_acpl = ?3, black_acpl = ?4, \
             finished_at = ?5 \
         WHERE id = ?6;",
        params![
            metrics.white_accuracy,
            metrics.black_accuracy,
            metrics.white_acpl,
            metrics.black_acpl,
            &now_ts,
            run_id,
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "mark analysis_run complete"))?;

    tx.execute(
        "UPDATE games SET current_run_id = ?1, analysis_status = 'complete', updated_at = ?2 \
         WHERE id = ?3;",
        params![run_id, &now_ts, game_id],
    )
    .map_err(|err| map_rusqlite_error(err, "update games.current_run_id"))?;

    tx.execute(
        "UPDATE analysis_jobs SET status = 'done', next_ply = ?1, last_error = NULL, updated_at = ?2 \
         WHERE id = ?3;",
        params![
            i64::try_from(total_plies).unwrap_or(i64::MAX),
            &now_ts,
            job_id,
        ],
    )
    .map_err(|err| map_rusqlite_error(err, "mark analysis_job done"))?;

    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit finalize analysis run tx"))?;

    Ok((metrics, repertoire_compared))
}

fn compute_run_metrics(
    conn: &Connection,
    run_id: i64,
    start_is_white: bool,
) -> AppResult<RunMetrics> {
    let mut stmt = conn
        .prepare(
            "SELECT ply, classification, move_accuracy, cpl \
             FROM move_analysis \
             WHERE run_id = ?1 \
             ORDER BY ply ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare compute run metrics"))?;
    let rows = stmt
        .query_map(params![run_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<f64>>(2)?,
                r.get::<_, Option<i32>>(3)?,
            ))
        })
        .map_err(|err| map_rusqlite_error(err, "query run metrics"))?;

    let mut white_accs = Vec::new();
    let mut black_accs = Vec::new();
    let mut white_cpl_sum = 0i64;
    let mut white_cpl_count = 0usize;
    let mut black_cpl_sum = 0i64;
    let mut black_cpl_count = 0usize;

    for row in rows {
        let (ply, class_opt, acc_opt, cpl_opt) =
            row.map_err(|err| map_rusqlite_error(err, "read run metrics row"))?;
        if matches!(class_opt.as_deref(), Some("book" | "forced" | "skipped")) {
            continue;
        }
        let ply_is_white = (ply % 2 == 1) == start_is_white;
        if let Some(acc) = acc_opt {
            if ply_is_white {
                white_accs.push(acc);
            } else {
                black_accs.push(acc);
            }
        }
        if let Some(cpl) = cpl_opt {
            if ply_is_white {
                white_cpl_sum += i64::from(cpl);
                white_cpl_count += 1;
            } else {
                black_cpl_sum += i64::from(cpl);
                black_cpl_count += 1;
            }
        }
    }

    Ok(RunMetrics {
        white_accuracy: game_accuracy(&white_accs),
        black_accuracy: game_accuracy(&black_accs),
        white_acpl: (white_cpl_count > 0).then(|| white_cpl_sum as f64 / white_cpl_count as f64),
        black_acpl: (black_cpl_count > 0).then(|| black_cpl_sum as f64 / black_cpl_count as f64),
    })
}

fn analyze_motifs_for_move(
    pos_before: &Chess,
    played_uci: &str,
    best_uci: &str,
    played_pv_uci: &[String],
    best_pv_uci: &[String],
    class_result: &ClassificationResult,
) -> Vec<MotifRecord> {
    let fen = Fen::from_position(pos_before, EnPassantMode::Legal).to_string();
    let input = MotifAnalysisInput {
        fen,
        played_move_uci: played_uci.to_string(),
        best_move_uci: best_uci.to_string(),
        played_pv_uci: played_pv_uci.to_vec(),
        best_pv_uci: best_pv_uci.to_vec(),
        best_eval: Some(mover_eval_to_motif_eval(class_result.best_eval)),
        played_eval: Some(mover_eval_to_motif_eval(class_result.played_eval)),
        loss: Some(class_result.loss),
        tb_wdl_before: None,
        tb_wdl_after: None,
        max_pv_plies: MAX_PV_PLIES,
    };
    analyze_move_pair(&input).unwrap_or_default()
}

fn build_explanation_json(
    step: &ReplayStep,
    best_uci: &str,
    played_pv_uci: &[String],
    best_pv_uci: &[String],
    class_result: &ClassificationResult,
    motifs: &[MotifRecord],
    phase: Option<GamePhase>,
) -> AppResult<Option<String>> {
    if !class_result.classification.is_error() {
        return Ok(None);
    }

    let mover = step.pos_before.turn();
    let move_number = step.pos_before.fullmoves().get();
    let best_san = UciMove::from_str(best_uci)
        .ok()
        .and_then(|u| u.to_move(&step.pos_before).ok())
        .map(|mv| {
            let mut copy = step.pos_before.clone();
            SanPlus::from_move_and_play_unchecked(&mut copy, mv).to_string()
        })
        .unwrap_or_else(|| best_uci.to_string());

    let best_pv_moves = parse_pv_moves(&step.pos_before, best_pv_uci, MAX_PV_PLIES);
    let best_pv_san = format_pv_to_san(&step.pos_before, &best_pv_moves);

    let played_pv_moves = parse_pv_moves(&step.pos_before, played_pv_uci, MAX_PV_PLIES);
    let played_outcome = if !played_pv_moves.is_empty() {
        Some(evaluate_pv(
            &step.pos_before,
            &played_pv_moves,
            MAX_PV_PLIES,
        ))
    } else {
        None
    };
    let opponent_pv_san = played_outcome
        .as_ref()
        .map(|o| o.pv_san.iter().skip(1).cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    let material_delta_points = played_outcome.as_ref().map(|o| o.quiet_material_delta);

    let motif_inputs: Vec<MotifInput> = motifs
        .iter()
        .map(|m| MotifInput {
            tag: m.tag.as_str().to_string(),
            confidence: match m.confidence {
                MotifConfidence::Confirmed => ExplainConfidence::Confirmed,
                MotifConfidence::Possible => ExplainConfidence::Possible,
            },
            direction: m.direction.map(|d| match d {
                MotifDirection::Allowed => ExplainDirection::Allowed,
                MotifDirection::Missed => ExplainDirection::Missed,
            }),
            squares: m.evidence.squares.clone(),
            pieces: m.evidence.pieces.clone(),
            material_delta_points: Some(m.evidence.material_delta),
            pv_san: m.evidence.pv_san.clone(),
        })
        .collect();

    let exp_input = ExplanationInput {
        move_number,
        mover,
        played_san: step.san.clone(),
        best_san,
        classification: class_result.classification,
        move_tags: class_result.tags.clone(),
        expected_best: class_result.expected_best,
        expected_played: class_result.expected_played,
        best_eval: class_result.best_eval,
        played_eval: class_result.played_eval,
        cpl: class_result.cpl,
        material_delta_points,
        opponent_pv_san,
        best_pv_san,
        motifs: motif_inputs,
        phase,
    };

    let Some(exp) = generate_explanation(&exp_input) else {
        return Ok(None);
    };
    let json = serde_json::to_string(&exp).map_err(|err| {
        AppError::internal(
            "Failed to serialize move explanation.",
            Some(err.to_string()),
        )
    })?;
    Ok(Some(json))
}

fn load_stored_motifs_for_ply(
    conn: &Connection,
    run_id: i64,
    ply: u32,
) -> AppResult<Vec<MotifRecord>> {
    let mut stmt = conn
        .prepare(
            "SELECT tag, direction, confidence, evidence_json \
             FROM motifs WHERE run_id = ?1 AND ply = ?2 ORDER BY id ASC;",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare load motifs for reclassify"))?;
    let rows = stmt
        .query_map(params![run_id, i64::from(ply)], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(|err| map_rusqlite_error(err, "query motifs for reclassify"))?;

    let mut out = Vec::new();
    for row in rows {
        let (tag_str, dir_str, conf_str, ev_json) =
            row.map_err(|err| map_rusqlite_error(err, "read motif row for reclassify"))?;
        let Ok(tag) = serde_json::from_str::<MotifTag>(&format!("\"{tag_str}\"")) else {
            continue;
        };
        let direction = match dir_str.as_deref() {
            Some("allowed") => Some(MotifDirection::Allowed),
            Some("missed") => Some(MotifDirection::Missed),
            _ => None,
        };
        let confidence = match conf_str.as_str() {
            "confirmed" => MotifConfidence::Confirmed,
            _ => MotifConfidence::Possible,
        };
        let Ok(evidence) = serde_json::from_str(&ev_json) else {
            continue;
        };
        out.push(MotifRecord {
            tag,
            direction,
            confidence,
            evidence,
        });
    }
    Ok(out)
}

fn parse_alternatives_snapshot(raw: Option<&str>) -> MoveAlternativesSnapshot {
    let Some(json) = raw else {
        return MoveAlternativesSnapshot {
            lines: Vec::new(),
            played_line: None,
            reused_cache_label: None,
            played_reused_cache_label: None,
            was_in_book: false,
            verified_4x: None,
            best_non_sac_expected_score: None,
        };
    };
    if let Ok(snap) = serde_json::from_str::<MoveAlternativesSnapshot>(json) {
        return snap;
    }
    if let Ok(lines) = serde_json::from_str::<Vec<PvLine>>(json) {
        return MoveAlternativesSnapshot {
            lines,
            played_line: None,
            reused_cache_label: None,
            played_reused_cache_label: None,
            was_in_book: false,
            verified_4x: None,
            best_non_sac_expected_score: None,
        };
    }
    MoveAlternativesSnapshot {
        lines: Vec::new(),
        played_line: None,
        reused_cache_label: None,
        played_reused_cache_label: None,
        was_in_book: false,
        verified_4x: None,
        best_non_sac_expected_score: None,
    }
}

fn serialize_run_settings(payload: &RunSettingsPayload) -> AppResult<String> {
    let value = serde_json::json!({
        "profile": payload.profile,
        "classifier_version": payload.classifier_version,
        "classification_config": payload.classification_config,
        "tb_set": payload.tb_set,
        "max_verification_nodes": payload.max_verification_nodes,
        "cache_reuse": payload.cache_reuse,
    });
    serde_json::to_string(&value).map_err(|err| {
        AppError::internal("Failed to serialize run settings.", Some(err.to_string()))
    })
}

fn update_settings_classifier_version(existing_json: &str, cfg: &ClassificationConfig) -> String {
    let mut val = serde_json::from_str::<serde_json::Value>(existing_json)
        .unwrap_or_else(|_| serde_json::json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert(
            "classifier_version".to_string(),
            serde_json::json!(cfg.classifier_version),
        );
        if let Ok(cfg_val) = serde_json::to_value(cfg) {
            obj.insert("classification_config".to_string(), cfg_val);
        }
    }
    serde_json::to_string(&val).unwrap_or_else(|_| existing_json.to_string())
}

fn detect_played_terminal(pos_after: &Chess) -> Option<TerminalOutcome> {
    if pos_after.is_checkmate() {
        Some(TerminalOutcome::DeliveredCheckmate)
    } else if pos_after.is_stalemate() {
        Some(TerminalOutcome::Stalemate)
    } else if pos_after.is_insufficient_material() {
        Some(TerminalOutcome::DeadDraw)
    } else {
        None
    }
}

fn terminal_to_white_eval(outcome: TerminalOutcome, mover: Color) -> WhiteEval {
    match outcome {
        TerminalOutcome::DeliveredCheckmate => WhiteEval::mate(0),
        TerminalOutcome::Checkmated => MoverEval::mate(0).to_white(mover),
        TerminalOutcome::Stalemate | TerminalOutcome::DeadDraw => WhiteEval::cp(0),
    }
}

fn engine_white_to_classify(score: crate::engine::WhiteScore) -> WhiteEval {
    match score.value() {
        EngineScoreValue::Cp(cp) => WhiteEval::cp(cp),
        EngineScoreValue::Mate(m) => WhiteEval::mate(m),
    }
}

fn cols_to_white_eval(cp: Option<i32>, mate: Option<i32>) -> Option<WhiteEval> {
    if let Some(m) = mate {
        Some(WhiteEval::mate(m))
    } else {
        cp.map(WhiteEval::cp)
    }
}

fn white_score_to_cols(eval: WhiteEval) -> (Option<i32>, Option<i32>) {
    match eval.score() {
        EvalScore::Cp(cp) => (Some(cp), None),
        EvalScore::Mate(m) => (None, Some(m)),
    }
}

fn mover_eval_to_motif_eval(eval: MoverEval) -> MotifEval {
    match eval.score() {
        EvalScore::Cp(cp) => MotifEval {
            cp: Some(cp),
            mate: None,
        },
        EvalScore::Mate(m) => MotifEval {
            cp: None,
            mate: Some(m),
        },
    }
}

fn pv_line_to_puzzle_line(line: &PvLine, side_to_move: Color) -> PuzzleSearchLine {
    let mover = line.score_white.into_mover(side_to_move);
    match mover.value() {
        EngineScoreValue::Cp(cp) => PuzzleSearchLine {
            pv_uci: line.pv_uci.clone(),
            cp: Some(cp),
            mate: None,
        },
        EngineScoreValue::Mate(m) => PuzzleSearchLine {
            pv_uci: line.pv_uci.clone(),
            cp: None,
            mate: Some(m),
        },
    }
}

fn compute_is_critical(
    before_cp: Option<i32>,
    before_mate: Option<i32>,
    after_cp: Option<i32>,
    after_mate: Option<i32>,
    ply_is_white: bool,
    cfg: &ClassificationConfig,
) -> bool {
    let before_e = eval_cols_to_white_expected(before_cp, before_mate, ply_is_white, false);
    let after_e = eval_cols_to_white_expected(after_cp, after_mate, ply_is_white, true);
    let (Some(b), Some(a)) = (before_e, after_e) else {
        return false;
    };
    (a - b).abs() >= CRITICAL_SWING_THRESHOLD || eval_band(b, cfg) != eval_band(a, cfg)
}

fn eval_cols_to_white_expected(
    cp: Option<i32>,
    mate: Option<i32>,
    ply_is_white: bool,
    is_after: bool,
) -> Option<f64> {
    if let Some(m) = mate {
        return Some(if m > 0 {
            1.0
        } else if m < 0 {
            0.0
        } else if is_after {
            if ply_is_white { 1.0 } else { 0.0 }
        } else if ply_is_white {
            0.0
        } else {
            1.0
        });
    }
    cp.map(|c| expected_score_white(WhiteEval::cp(c)))
}

fn parse_phase_str(raw: &str) -> Option<GamePhase> {
    match raw {
        "opening" => Some(GamePhase::Opening),
        "middlegame" => Some(GamePhase::Middlegame),
        "endgame" => Some(GamePhase::Endgame),
        _ => None,
    }
}

fn format_pv_to_san(pos: &Chess, moves: &[Move]) -> Vec<String> {
    let mut cur = pos.clone();
    let mut out = Vec::with_capacity(moves.len());
    for &mv in moves {
        if !cur.is_legal(mv) {
            break;
        }
        out.push(SanPlus::from_move_and_play_unchecked(&mut cur, mv).to_string());
    }
    out
}
