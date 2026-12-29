// SPDX-License-Identifier: GPL-3.0-or-later

//! Single-child UCI engine actor (`docs/SPEC.md` Parts 4.2–4.6).
//!
//! One `tokio` task owns the sole engine child process. All requests, cancellations,
//! preemptions, option updates, and shutdowns flow through its bounded command channel.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::engine::cache_key::{CacheKeyInput, compute_cache_key, split_engine_identity};
use crate::engine::config::{EngineConfig, EngineOptions, SearchLimit, compute_binary_sha256};
use crate::engine::parser::{EngineOption, InfoCollector, UciMessage, parse_uci_line};
use crate::engine::spawn::{ProcessGuard, force_kill_and_reap, spawn_engine};
use crate::engine::types::{
    EngineEvent, EngineInfo, EngineState, JobPriority, SearchOutcome, SearchRequest, SearchResult,
};
use crate::engine::validation::{ValidatedPosition, validate_bestmove, validate_pv_moves};
use crate::error::{AppError, AppResult, ErrorCode};

const CMD_CHANNEL_CAPACITY: usize = 128;
const EVENT_CHANNEL_CAPACITY: usize = 256;
const STDOUT_CHANNEL_CAPACITY: usize = 1024;
const MAX_STDERR_LINE_BYTES: usize = 1024;

/// Cloneable handle to the single background UCI engine actor task.
#[derive(Clone)]
pub struct EngineHandle {
    cmd_tx: mpsc::Sender<ActorCommand>,
    event_tx: broadcast::Sender<EngineEvent>,
    state_rx: watch::Receiver<EngineState>,
}

/// Handle returned by [`EngineHandle::submit`] for awaiting or cancelling one caller's search.
pub struct SearchTicket {
    pub generation: u64,
    pub ticket_id: u64,
    pub merged: bool,
    pub position_key: String,
    rx: oneshot::Receiver<AppResult<SearchOutcome>>,
}

impl SearchTicket {
    /// Awaits completion, cancellation, or failure of this search request.
    pub async fn wait(self) -> AppResult<SearchOutcome> {
        self.rx.await.map_err(|_| {
            AppError::with_default_recovery(
                ErrorCode::EngineCrash,
                "The chess engine actor stopped before completing the request.",
                None::<String>,
            )
        })?
    }
}

impl EngineHandle {
    /// Spawns the engine actor task in [`EngineState::Stopped`].
    ///
    /// The child executable is launched lazily on first [`Self::start`] or [`Self::submit`].
    #[must_use]
    pub fn spawn(config: EngineConfig) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel(CMD_CHANNEL_CAPACITY);
        let (event_tx, _) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let (state_tx, state_rx) = watch::channel(EngineState::Stopped);

        let actor = EngineActor::new(config, cmd_rx, event_tx.clone(), state_tx);
        tokio::spawn(actor.run());

        Self {
            cmd_tx,
            event_tx,
            state_rx,
        }
    }

    /// Returns the latest actor state without awaiting the actor loop.
    #[must_use]
    pub fn state(&self) -> EngineState {
        *self.state_rx.borrow()
    }

    /// Subscribes to lifecycle, progress, completion, warning, and halt events.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.event_tx.subscribe()
    }

    /// Starts the engine binary (if stopped) and performs the UCI handshake.
    pub async fn start(&self) -> AppResult<EngineInfo> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::Start { reply: reply_tx })
            .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Clears any halted queue state, restarts the child process, and runs handshake.
    pub async fn restart(&self) -> AppResult<EngineInfo> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::Restart { reply: reply_tx })
            .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Returns handshake metadata if an engine session is currently alive.
    pub async fn info(&self) -> Option<EngineInfo> {
        let (reply_tx, reply_rx) = oneshot::channel();
        if self
            .send_cmd(ActorCommand::GetInfo { reply: reply_tx })
            .await
            .is_err()
        {
            return None;
        }
        reply_rx.await.ok().flatten()
    }

    /// Returns the actor's current effective runtime options (including pending updates).
    pub async fn current_options(&self) -> AppResult<EngineOptions> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::GetOptions { reply: reply_tx })
            .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())
    }

    /// Validates `request` strictly with `shakmaty` and queues it on the actor.
    pub async fn submit(&self, request: SearchRequest) -> AppResult<SearchTicket> {
        request.profile.validate()?;
        let validated = ValidatedPosition::validate(
            request.start_fen.as_deref(),
            &request.history_uci,
            &request.searchmoves,
        )?;
        let position_key = validated.position_key.clone();

        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::Submit {
            request,
            validated: Box::new(validated),
            reply: reply_tx,
        })
        .await?;

        let ack = reply_rx.await.map_err(|_| actor_stopped_error())??;
        Ok(SearchTicket {
            generation: ack.generation,
            ticket_id: ack.ticket_id,
            merged: ack.merged,
            position_key,
            rx: ack.outcome_rx,
        })
    }

    /// Convenience helper that submits `request` and awaits completion.
    pub async fn search(&self, request: SearchRequest) -> AppResult<SearchResult> {
        let ticket = self.submit(request).await?;
        match ticket.wait().await? {
            SearchOutcome::Completed(result) => Ok(*result),
            SearchOutcome::Cancelled => Err(AppError::invalid_input(
                "The engine search was cancelled before finishing.",
                None::<String>,
            )),
        }
    }

    /// Cancels a job by its `generation` (draining stdout through `bestmove` if active).
    /// Returns `true` if a matching active or queued job was found.
    pub async fn cancel(&self, generation: u64) -> AppResult<bool> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::CancelGeneration {
            generation,
            reply: reply_tx,
        })
        .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Cancels a single caller ticket without aborting merged callers sharing the job.
    pub async fn cancel_ticket(&self, ticket_id: u64) -> AppResult<bool> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::CancelTicket {
            ticket_id,
            reply: reply_tx,
        })
        .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Cancels only interactive searches/waiters without aborting background batch jobs.
    pub async fn cancel_interactive(&self) -> AppResult<usize> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::CancelInteractive { reply: reply_tx })
            .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Cancels active and queued batch searches/waiters promptly without shutting down.
    pub async fn cancel_batch(&self) -> AppResult<usize> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::CancelBatch { reply: reply_tx })
            .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Cancels the active search (if any) and all queued jobs.
    pub async fn cancel_all(&self) -> AppResult<()> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::CancelAll { reply: reply_tx })
            .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Updates engine runtime options (`Threads`, `Hash`, `SyzygyPath`, `UCI_ShowWDL`).
    pub async fn reconfigure(&self, options: EngineOptions) -> AppResult<()> {
        options.validate()?;
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::Reconfigure {
            options,
            reply: reply_tx,
        })
        .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Atomically merges partial option updates into the actor's current options.
    /// `syzygy_path`: `None` leaves it unchanged, `Some(None)` clears it, `Some(Some(p))` sets it.
    pub async fn reconfigure_partial(
        &self,
        threads: Option<u32>,
        hash_mb: Option<u32>,
        syzygy_path: Option<Option<PathBuf>>,
        show_wdl: Option<bool>,
    ) -> AppResult<EngineOptions> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.send_cmd(ActorCommand::ReconfigurePartial {
            threads,
            hash_mb,
            syzygy_path,
            show_wdl,
            reply: reply_tx,
        })
        .await?;
        reply_rx.await.map_err(|_| actor_stopped_error())?
    }

    /// Gracefully stops the engine (`stop`, `quit`, 2s wait, then kill) and terminates the actor.
    pub async fn shutdown(&self) -> AppResult<()> {
        let (reply_tx, reply_rx) = oneshot::channel();
        if self
            .send_cmd(ActorCommand::Shutdown { reply: reply_tx })
            .await
            .is_err()
        {
            return Ok(());
        }
        let _ = reply_rx.await;
        Ok(())
    }

    async fn send_cmd(&self, cmd: ActorCommand) -> AppResult<()> {
        self.cmd_tx
            .send(cmd)
            .await
            .map_err(|_| actor_stopped_error())
    }
}

fn actor_stopped_error() -> AppError {
    AppError::with_default_recovery(
        ErrorCode::EngineCrash,
        "The chess engine actor is no longer running.",
        None::<String>,
    )
}

enum ActorCommand {
    Start {
        reply: oneshot::Sender<AppResult<EngineInfo>>,
    },
    Restart {
        reply: oneshot::Sender<AppResult<EngineInfo>>,
    },
    GetInfo {
        reply: oneshot::Sender<Option<EngineInfo>>,
    },
    GetOptions {
        reply: oneshot::Sender<EngineOptions>,
    },
    Submit {
        request: SearchRequest,
        validated: Box<ValidatedPosition>,
        reply: oneshot::Sender<AppResult<SubmitAck>>,
    },
    CancelGeneration {
        generation: u64,
        reply: oneshot::Sender<AppResult<bool>>,
    },
    CancelTicket {
        ticket_id: u64,
        reply: oneshot::Sender<AppResult<bool>>,
    },
    CancelInteractive {
        reply: oneshot::Sender<AppResult<usize>>,
    },
    CancelBatch {
        reply: oneshot::Sender<AppResult<usize>>,
    },
    CancelAll {
        reply: oneshot::Sender<AppResult<()>>,
    },
    Reconfigure {
        options: EngineOptions,
        reply: oneshot::Sender<AppResult<()>>,
    },
    ReconfigurePartial {
        threads: Option<u32>,
        hash_mb: Option<u32>,
        syzygy_path: Option<Option<PathBuf>>,
        show_wdl: Option<bool>,
        reply: oneshot::Sender<AppResult<EngineOptions>>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

struct SubmitAck {
    generation: u64,
    ticket_id: u64,
    merged: bool,
    outcome_rx: oneshot::Receiver<AppResult<SearchOutcome>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JobDedupKey {
    position_key: String,
    halfmove_clock: u32,
    prior_history_hash: String,
    limit: SearchLimit,
    multipv: u8,
    searchmoves: Vec<String>,
    tb_set: Option<String>,
}

impl JobDedupKey {
    fn from_job(request: &SearchRequest, validated: &ValidatedPosition) -> Self {
        Self {
            position_key: validated.position_key.clone(),
            halfmove_clock: validated.halfmove_clock,
            prior_history_hash: validated.prior_history_hash.clone(),
            limit: request.profile.limit(),
            multipv: request.profile.multipv(),
            searchmoves: validated.searchmoves.clone(),
            tb_set: request.tb_set.clone(),
        }
    }
}

struct Waiter {
    ticket_id: u64,
    priority: JobPriority,
    tx: oneshot::Sender<AppResult<SearchOutcome>>,
}

struct QueuedJob {
    generation: u64,
    request: SearchRequest,
    validated: Box<ValidatedPosition>,
    dedup_key: JobDedupKey,
    waiters: Vec<Waiter>,
    attempts: usize,
    has_batch_waiter: bool,
}

impl QueuedJob {
    fn cancel_all(self) {
        for waiter in self.waiters {
            let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
        }
    }

    fn fail_all(self, err: &AppError) {
        for waiter in self.waiters {
            let _ = waiter.tx.send(Err(err.clone()));
        }
    }

    fn complete_all(self, result: &SearchResult) {
        for waiter in self.waiters {
            let _ = waiter
                .tx
                .send(Ok(SearchOutcome::Completed(Box::new(result.clone()))));
        }
    }

    fn remove_ticket(&mut self, ticket_id: u64) -> Option<Waiter> {
        let pos = self.waiters.iter().position(|w| w.ticket_id == ticket_id)?;
        Some(self.waiters.remove(pos))
    }
}

enum StdoutMsg {
    Line(String),
    Eof,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AppliedOptions {
    threads: Option<u32>,
    hash_mb: Option<u32>,
    multipv: Option<u8>,
    syzygy_path: Option<PathBuf>,
    syzygy_initialized: bool,
    show_wdl: Option<bool>,
}

impl AppliedOptions {
    const fn empty() -> Self {
        Self {
            threads: None,
            hash_mb: None,
            multipv: None,
            syzygy_path: None,
            syzygy_initialized: false,
            show_wdl: None,
        }
    }
}

struct EngineSession {
    child: Child,
    stdin: ChildStdin,
    guard: ProcessGuard,
    stdout_rx: mpsc::Receiver<StdoutMsg>,
    stdout_task: JoinHandle<()>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    stderr_task: JoinHandle<()>,
    info: EngineInfo,
    applied: AppliedOptions,
    last_game_key: Option<String>,
    last_critical_error: Option<String>,
}

impl EngineSession {
    async fn write_command(&mut self, cmd: &str) -> AppResult<()> {
        self.stdin
            .write_all(cmd.as_bytes())
            .await
            .map_err(|err| self.io_crash_error("Failed writing command to chess engine.", err))?;
        self.stdin
            .write_all(b"\n")
            .await
            .map_err(|err| self.io_crash_error("Failed terminating engine command line.", err))?;
        self.stdin
            .flush()
            .await
            .map_err(|err| self.io_crash_error("Failed flushing command to chess engine.", err))?;
        Ok(())
    }

    fn stderr_snapshot(&self) -> Option<String> {
        let guard = self.stderr_tail.lock().ok()?;
        if guard.is_empty() {
            return self.last_critical_error.clone();
        }
        let joined = guard.iter().cloned().collect::<Vec<_>>().join(" | ");
        if let Some(crit) = &self.last_critical_error {
            Some(format!("{crit}; stderr: {joined}"))
        } else {
            Some(joined)
        }
    }

    fn io_crash_error(&self, message: &str, err: std::io::Error) -> AppError {
        let detail = match self.stderr_snapshot() {
            Some(stderr) => format!("{err}; {stderr}"),
            None => err.to_string(),
        };
        AppError::with_default_recovery(ErrorCode::EngineCrash, message, Some(detail))
    }

    async fn force_kill(mut self) {
        force_kill_and_reap(&mut self.child, &mut self.guard, Duration::from_secs(2)).await;
        self.stdout_task.abort();
        self.stderr_task.abort();
    }

    async fn graceful_shutdown(mut self, was_searching: bool, grace: Duration) {
        if was_searching {
            let _ = self.stdin.write_all(b"stop\n").await;
        }
        let _ = self.stdin.write_all(b"quit\n").await;
        let _ = self.stdin.flush().await;

        let exited = tokio::time::timeout(grace, self.child.wait()).await;
        match exited {
            Ok(Ok(_)) => {
                self.guard.disarm();
            }
            _ => {
                force_kill_and_reap(&mut self.child, &mut self.guard, Duration::from_secs(2)).await;
            }
        }
        self.stdout_task.abort();
        self.stderr_task.abort();
    }
}

enum StopOutcome {
    /// Received `bestmove` and `readyok` cleanly.
    Clean,
    /// Drain timed out, hit EOF, or `isready` failed; caller must kill and restart.
    NeedsRestart { reason: String, is_crash: bool },
    /// Shutdown command was received while draining.
    ShutdownRequested,
}

enum TimeoutReason {
    /// No stdout line arrived within the resettable silence watchdog window.
    Stall { timeout: Duration },
    /// An explicit per-request wall-clock deadline expired.
    Hard { timeout: Duration },
}

enum SearchLoopExit {
    CompletedInline,
    PreemptedByInteractive {
        job: Box<QueuedJob>,
    },
    Cancelled {
        job: Box<QueuedJob>,
    },
    TimedOut {
        job: Box<QueuedJob>,
        reason: TimeoutReason,
    },
    ProtocolFault {
        job: Box<QueuedJob>,
        error: AppError,
    },
    Crashed {
        job: Box<QueuedJob>,
        error: AppError,
    },
    ShutdownRequested {
        job: Box<QueuedJob>,
    },
}

struct EngineActor {
    config: EngineConfig,
    cmd_rx: mpsc::Receiver<ActorCommand>,
    event_tx: broadcast::Sender<EngineEvent>,
    state_tx: watch::Sender<EngineState>,
    state: EngineState,
    session: Option<EngineSession>,
    interactive_queue: VecDeque<QueuedJob>,
    batch_queue: VecDeque<QueuedJob>,
    crash_timestamps: VecDeque<Instant>,
    halted_error: Option<AppError>,
    next_generation: u64,
    next_ticket_id: u64,
    shutdown_reply: Option<oneshot::Sender<()>>,
    shutting_down: bool,
    pending_options: Option<EngineOptions>,
}

impl EngineActor {
    fn new(
        config: EngineConfig,
        cmd_rx: mpsc::Receiver<ActorCommand>,
        event_tx: broadcast::Sender<EngineEvent>,
        state_tx: watch::Sender<EngineState>,
    ) -> Self {
        Self {
            config,
            cmd_rx,
            event_tx,
            state_tx,
            state: EngineState::Stopped,
            session: None,
            interactive_queue: VecDeque::new(),
            batch_queue: VecDeque::new(),
            crash_timestamps: VecDeque::new(),
            halted_error: None,
            next_generation: 1,
            next_ticket_id: 1,
            shutdown_reply: None,
            shutting_down: false,
            pending_options: None,
        }
    }

    async fn run(mut self) {
        while !self.shutting_down {
            if let Some(job) = self.pop_next_job() {
                self.process_job(job).await;
                continue;
            }

            let Some(cmd) = self.cmd_rx.recv().await else {
                // All handles dropped: perform graceful shutdown so no orphan survives.
                self.shutting_down = true;
                break;
            };
            self.handle_idle_command(cmd).await;
        }

        self.shutdown_cleanup().await;
    }

    fn set_state(&mut self, next: EngineState, reason: Option<String>) {
        if self.state != next || reason.is_some() {
            self.state = next;
            let _ = self.state_tx.send(next);
            let _ = self.event_tx.send(EngineEvent::StateChanged {
                state: next,
                reason,
            });
        }
    }

    fn emit_warning(&self, message: impl Into<String>) {
        let _ = self.event_tx.send(EngineEvent::Warning {
            message: message.into(),
        });
    }

    fn alloc_generation(&mut self) -> u64 {
        let id = self.next_generation;
        self.next_generation = self.next_generation.saturating_add(1);
        id
    }

    fn alloc_ticket_id(&mut self) -> u64 {
        let id = self.next_ticket_id;
        self.next_ticket_id = self.next_ticket_id.saturating_add(1);
        id
    }

    fn pop_next_job(&mut self) -> Option<QueuedJob> {
        if self.halted_error.is_some() || self.shutting_down {
            return None;
        }
        self.interactive_queue
            .pop_front()
            .or_else(|| self.batch_queue.pop_front())
    }

    fn enqueue_job(&mut self, job: QueuedJob) {
        match job.request.priority {
            JobPriority::Interactive => self.interactive_queue.push_back(job),
            JobPriority::Batch => self.batch_queue.push_back(job),
        }
    }

    fn enqueue_retry_front(&mut self, job: QueuedJob) {
        match job.request.priority {
            JobPriority::Interactive => self.interactive_queue.push_front(job),
            JobPriority::Batch => self.batch_queue.push_front(job),
        }
    }

    fn fail_all_queued(&mut self, err: &AppError) {
        while let Some(job) = self.interactive_queue.pop_front() {
            job.fail_all(err);
        }
        while let Some(job) = self.batch_queue.pop_front() {
            job.fail_all(err);
        }
    }

    fn cancel_all_queued(&mut self) {
        while let Some(job) = self.interactive_queue.pop_front() {
            let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                generation: job.generation,
                position_key: job.validated.position_key.clone(),
            });
            job.cancel_all();
        }
        while let Some(job) = self.batch_queue.pop_front() {
            let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                generation: job.generation,
                position_key: job.validated.position_key.clone(),
            });
            job.cancel_all();
        }
    }

    async fn shutdown_cleanup(&mut self) {
        self.cancel_all_queued();
        if let Some(session) = self.session.take() {
            let was_searching =
                matches!(self.state, EngineState::Searching | EngineState::Stopping);
            session
                .graceful_shutdown(was_searching, self.config.shutdown_grace_timeout)
                .await;
        }
        self.set_state(EngineState::Stopped, None);
        if let Some(reply) = self.shutdown_reply.take() {
            let _ = reply.send(());
        }
    }

    async fn handle_idle_command(&mut self, cmd: ActorCommand) {
        match cmd {
            ActorCommand::Start { reply } => {
                if let Some(err) = &self.halted_error {
                    let _ = reply.send(Err(err.clone()));
                    return;
                }
                if let Some(session) = &self.session {
                    let _ = reply.send(Ok(session.info.clone()));
                    return;
                }
                let res = self.ensure_session_started().await;
                let _ = reply.send(res);
            }
            ActorCommand::Restart { reply } => {
                self.halted_error = None;
                self.crash_timestamps.clear();
                if let Some(session) = self.session.take() {
                    session
                        .graceful_shutdown(false, self.config.shutdown_grace_timeout)
                        .await;
                }
                let res = self.ensure_session_started().await;
                let _ = reply.send(res);
            }
            ActorCommand::GetInfo { reply } => {
                let info = self.session.as_ref().map(|s| s.info.clone());
                let _ = reply.send(info);
            }
            ActorCommand::GetOptions { reply } => {
                let _ = reply.send(self.effective_options());
            }
            ActorCommand::Submit {
                request,
                validated,
                reply,
            } => {
                let _ = reply.send(self.handle_submit_queued(request, validated));
            }
            ActorCommand::CancelGeneration { generation, reply } => {
                let found = self.cancel_queued_generation(generation);
                let _ = reply.send(Ok(found));
            }
            ActorCommand::CancelTicket { ticket_id, reply } => {
                let found = self.cancel_queued_ticket(ticket_id);
                let _ = reply.send(Ok(found));
            }
            ActorCommand::CancelInteractive { reply } => {
                let count = self.cancel_queued_interactive();
                let _ = reply.send(Ok(count));
            }
            ActorCommand::CancelBatch { reply } => {
                let count = self.cancel_queued_batch();
                let _ = reply.send(Ok(count));
            }
            ActorCommand::CancelAll { reply } => {
                self.cancel_all_queued();
                let _ = reply.send(Ok(()));
            }
            ActorCommand::Reconfigure { options, reply } => {
                self.config.options = options.clone();
                if self.session.is_some() {
                    self.pending_options = None;
                    let res = self.configure_session(None, false, None).await;
                    let _ = reply.send(res);
                } else {
                    self.pending_options = Some(options);
                    let _ = reply.send(Ok(()));
                }
            }
            ActorCommand::ReconfigurePartial {
                threads,
                hash_mb,
                syzygy_path,
                show_wdl,
                reply,
            } => {
                let merged = match self.merge_options(threads, hash_mb, syzygy_path, show_wdl) {
                    Ok(opts) => opts,
                    Err(err) => {
                        let _ = reply.send(Err(err));
                        return;
                    }
                };
                self.config.options = merged.clone();
                if self.session.is_some() {
                    self.pending_options = None;
                    let res = self.configure_session(None, false, None).await;
                    let _ = reply.send(res.map(|()| merged));
                } else {
                    self.pending_options = Some(merged.clone());
                    let _ = reply.send(Ok(merged));
                }
            }
            ActorCommand::Shutdown { reply } => {
                self.shutting_down = true;
                self.shutdown_reply = Some(reply);
            }
        }
    }

    fn handle_submit_queued(
        &mut self,
        request: SearchRequest,
        validated: Box<ValidatedPosition>,
    ) -> AppResult<SubmitAck> {
        if let Some(err) = &self.halted_error {
            return Err(err.clone());
        }
        let dedup_key = JobDedupKey::from_job(&request, &validated);
        let (outcome_tx, outcome_rx) = oneshot::channel();
        let ticket_id = self.alloc_ticket_id();

        // Merge with an identical queued interactive request first.
        if let Some(existing) = self
            .interactive_queue
            .iter_mut()
            .find(|job| job.dedup_key == dedup_key)
        {
            if request.priority == JobPriority::Batch {
                existing.has_batch_waiter = true;
            }
            existing.waiters.push(Waiter {
                ticket_id,
                priority: request.priority,
                tx: outcome_tx,
            });
            return Ok(SubmitAck {
                generation: existing.generation,
                ticket_id,
                merged: true,
                outcome_rx,
            });
        }

        // Merge with an identical queued batch request (promoting to Interactive if needed).
        if let Some(idx) = self
            .batch_queue
            .iter()
            .position(|job| job.dedup_key == dedup_key)
        {
            if request.priority == JobPriority::Interactive {
                if let Some(mut promoted) = self.batch_queue.remove(idx) {
                    let generation = promoted.generation;
                    promoted.request.priority = JobPriority::Interactive;
                    promoted.has_batch_waiter = true;
                    promoted.waiters.push(Waiter {
                        ticket_id,
                        priority: request.priority,
                        tx: outcome_tx,
                    });
                    self.interactive_queue.push_back(promoted);
                    return Ok(SubmitAck {
                        generation,
                        ticket_id,
                        merged: true,
                        outcome_rx,
                    });
                }
            } else if let Some(existing) = self.batch_queue.get_mut(idx) {
                existing.has_batch_waiter = true;
                existing.waiters.push(Waiter {
                    ticket_id,
                    priority: request.priority,
                    tx: outcome_tx,
                });
                return Ok(SubmitAck {
                    generation: existing.generation,
                    ticket_id,
                    merged: true,
                    outcome_rx,
                });
            }
        }

        let generation = self.alloc_generation();
        let is_batch = request.priority == JobPriority::Batch;
        let job = QueuedJob {
            generation,
            request,
            validated,
            dedup_key,
            waiters: vec![Waiter {
                ticket_id,
                priority: if is_batch {
                    JobPriority::Batch
                } else {
                    JobPriority::Interactive
                },
                tx: outcome_tx,
            }],
            attempts: 0,
            has_batch_waiter: is_batch,
        };
        self.enqueue_job(job);

        Ok(SubmitAck {
            generation,
            ticket_id,
            merged: false,
            outcome_rx,
        })
    }

    fn effective_options(&self) -> EngineOptions {
        self.pending_options
            .clone()
            .unwrap_or_else(|| self.config.options.clone())
    }

    fn merge_options(
        &self,
        threads: Option<u32>,
        hash_mb: Option<u32>,
        syzygy_path: Option<Option<PathBuf>>,
        show_wdl: Option<bool>,
    ) -> AppResult<EngineOptions> {
        let mut merged = self.effective_options();
        if let Some(t) = threads {
            merged.threads = t;
        }
        if let Some(h) = hash_mb {
            merged.hash_mb = h;
        }
        if let Some(tb) = syzygy_path {
            merged.syzygy_path = tb;
        }
        if let Some(wdl) = show_wdl {
            merged.show_wdl = wdl;
        }
        merged.validate()?;
        Ok(merged)
    }

    fn cancel_queued_interactive(&mut self) -> usize {
        let mut cancelled = 0usize;
        while let Some(mut job) = self.interactive_queue.pop_front() {
            let has_batch = job
                .waiters
                .iter()
                .any(|w| w.priority == JobPriority::Batch);
            if job.has_batch_waiter && has_batch {
                let mut remaining = Vec::with_capacity(job.waiters.len());
                for waiter in job.waiters {
                    if waiter.priority == JobPriority::Interactive {
                        let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                        cancelled += 1;
                    } else {
                        remaining.push(waiter);
                    }
                }
                job.waiters = remaining;
                job.request.priority = JobPriority::Batch;
                self.batch_queue.push_back(job);
            } else {
                let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                    generation: job.generation,
                    position_key: job.validated.position_key.clone(),
                });
                cancelled += job.waiters.len().max(1);
                job.cancel_all();
            }
        }
        for job in &mut self.batch_queue {
            let old = std::mem::take(&mut job.waiters);
            let mut remaining = Vec::with_capacity(old.len());
            for waiter in old {
                if waiter.priority == JobPriority::Interactive {
                    let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                    cancelled += 1;
                } else {
                    remaining.push(waiter);
                }
            }
            job.waiters = remaining;
        }
        self.batch_queue.retain(|j| !j.waiters.is_empty());
        cancelled
    }

    fn cancel_queued_batch(&mut self) -> usize {
        let mut cancelled = 0usize;
        while let Some(mut job) = self.batch_queue.pop_front() {
            let has_interactive = job
                .waiters
                .iter()
                .any(|w| w.priority == JobPriority::Interactive);
            if has_interactive {
                let mut remaining = Vec::with_capacity(job.waiters.len());
                for waiter in job.waiters {
                    if waiter.priority == JobPriority::Batch {
                        let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                        cancelled += 1;
                    } else {
                        remaining.push(waiter);
                    }
                }
                job.waiters = remaining;
                job.has_batch_waiter = false;
                job.request.priority = JobPriority::Interactive;
                self.interactive_queue.push_back(job);
            } else {
                let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                    generation: job.generation,
                    position_key: job.validated.position_key.clone(),
                });
                cancelled += job.waiters.len().max(1);
                job.cancel_all();
            }
        }
        for job in &mut self.interactive_queue {
            let old = std::mem::take(&mut job.waiters);
            let mut remaining = Vec::with_capacity(old.len());
            for waiter in old {
                if waiter.priority == JobPriority::Batch {
                    let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                    cancelled += 1;
                } else {
                    remaining.push(waiter);
                }
            }
            job.waiters = remaining;
            job.has_batch_waiter = false;
        }
        self.interactive_queue.retain(|j| !j.waiters.is_empty());
        cancelled
    }

    fn cancel_queued_generation(&mut self, generation: u64) -> bool {
        if let Some(idx) = self
            .interactive_queue
            .iter()
            .position(|j| j.generation == generation)
            && let Some(job) = self.interactive_queue.remove(idx)
        {
            let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                generation: job.generation,
                position_key: job.validated.position_key.clone(),
            });
            job.cancel_all();
            return true;
        }
        if let Some(idx) = self
            .batch_queue
            .iter()
            .position(|j| j.generation == generation)
            && let Some(job) = self.batch_queue.remove(idx)
        {
            let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                generation: job.generation,
                position_key: job.validated.position_key.clone(),
            });
            job.cancel_all();
            return true;
        }
        false
    }

    fn cancel_queued_ticket(&mut self, ticket_id: u64) -> bool {
        for queue in [&mut self.interactive_queue, &mut self.batch_queue] {
            if let Some(idx) = queue
                .iter()
                .position(|j| j.waiters.iter().any(|w| w.ticket_id == ticket_id))
            {
                if let Some(waiter) = queue[idx].remove_ticket(ticket_id) {
                    let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                }
                if queue[idx].waiters.is_empty()
                    && let Some(empty_job) = queue.remove(idx)
                {
                    let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                        generation: empty_job.generation,
                        position_key: empty_job.validated.position_key.clone(),
                    });
                }
                return true;
            }
        }
        false
    }

    async fn ensure_session_started(&mut self) -> AppResult<EngineInfo> {
        if let Some(session) = &self.session {
            return Ok(session.info.clone());
        }
        if let Some(pending) = self.pending_options.take() {
            self.config.options = pending;
        }

        self.set_state(EngineState::Starting, None);

        let exe_path = self.config.executable_path.clone();
        let sha_path = exe_path.clone();
        let binary_sha256 = tokio::task::spawn_blocking(move || compute_binary_sha256(&sha_path))
            .await
            .map_err(|err| {
                AppError::with_default_recovery(
                    ErrorCode::EngineMissing,
                    "Failed while computing chess engine binary checksum.",
                    Some(err.to_string()),
                )
            })?;
        let binary_sha256 = match binary_sha256 {
            Ok(hash) => hash,
            Err(err) => {
                self.set_state(EngineState::Failed, Some(err.message.clone()));
                return Err(err);
            }
        };

        if let Some(expected) = &self.config.expected_sha256 {
            let expected_lower = expected.trim().to_ascii_lowercase();
            if binary_sha256 != expected_lower {
                let err = AppError::with_default_recovery(
                    ErrorCode::EngineMissing,
                    "Chess engine binary checksum did not match the expected manifest hash.",
                    Some(format!(
                        "path='{}' expected={expected_lower} actual={binary_sha256}",
                        exe_path.display()
                    )),
                );
                self.set_state(EngineState::Failed, Some(err.message.clone()));
                return Err(err);
            }
        }

        let spawned = match spawn_engine(&exe_path) {
            Ok(s) => s,
            Err(err) => {
                self.set_state(EngineState::Failed, Some(err.message.clone()));
                return Err(err);
            }
        };

        let (stdout_tx, stdout_rx) = mpsc::channel(STDOUT_CHANNEL_CAPACITY);
        let stdout = spawned.stdout;
        let stdout_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) => {
                        let _ = stdout_tx.send(StdoutMsg::Eof).await;
                        break;
                    }
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf)
                            .trim_end_matches(['\r', '\n'])
                            .to_string();
                        if stdout_tx.send(StdoutMsg::Line(line)).await.is_err() {
                            break;
                        }
                    }
                    Err(_) => {
                        let _ = stdout_tx.send(StdoutMsg::Eof).await;
                        break;
                    }
                }
            }
        });

        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
        let stderr_tail_writer = Arc::clone(&stderr_tail);
        let stderr_cap = self.config.stderr_tail_lines;
        let stderr = spawned.stderr;
        let stderr_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let end = buf.len().min(MAX_STDERR_LINE_BYTES);
                        let line = String::from_utf8_lossy(&buf[..end])
                            .trim_end_matches(['\r', '\n'])
                            .to_string();
                        if !line.is_empty()
                            && stderr_cap > 0
                            && let Ok(mut tail) = stderr_tail_writer.lock()
                        {
                            if tail.len() >= stderr_cap {
                                tail.pop_front();
                            }
                            tail.push_back(line);
                        }
                    }
                }
            }
        });

        let mut session = EngineSession {
            child: spawned.child,
            stdin: spawned.stdin,
            guard: spawned.guard,
            stdout_rx,
            stdout_task,
            stderr_tail,
            stderr_task,
            info: EngineInfo {
                id_name: "unknown".to_string(),
                engine_version: "unknown".to_string(),
                id_author: None,
                binary_sha256,
                options: Vec::new(),
                has_threads: false,
                has_hash: false,
                has_multipv: false,
                has_syzygy_path: false,
                has_show_wdl: false,
            },
            applied: AppliedOptions::empty(),
            last_game_key: None,
            last_critical_error: None,
        };

        if let Err(err) = session.write_command("uci").await {
            session.force_kill().await;
            self.set_state(EngineState::Failed, Some(err.message.clone()));
            return Err(err);
        }

        let uci_deadline = Instant::now() + self.config.uci_timeout;
        let mut id_name = String::new();
        let mut id_author = None;
        let mut options = Vec::new();

        loop {
            let msg = match tokio::time::timeout_at(uci_deadline, session.stdout_rx.recv()).await {
                Ok(Some(StdoutMsg::Eof)) | Ok(None) => {
                    let detail = session.stderr_snapshot();
                    session.force_kill().await;
                    let err = AppError::with_default_recovery(
                        ErrorCode::EngineCrash,
                        "Chess engine exited during UCI handshake.",
                        detail,
                    );
                    self.set_state(EngineState::Failed, Some(err.message.clone()));
                    return Err(err);
                }
                Ok(Some(msg)) => msg,
                Err(_) => {
                    session.force_kill().await;
                    let err = AppError::with_default_recovery(
                        ErrorCode::EngineTimeout,
                        "Timed out waiting for 'uciok' from the chess engine.",
                        Some(format!("timeout={}s", self.config.uci_timeout.as_secs())),
                    );
                    self.set_state(EngineState::Failed, Some(err.message.clone()));
                    return Err(err);
                }
            };

            if let StdoutMsg::Line(line) = msg {
                match parse_uci_line(&line) {
                    UciMessage::IdName(name) => id_name = name,
                    UciMessage::IdAuthor(author) => id_author = Some(author),
                    UciMessage::Option(opt) => options.push(opt),
                    UciMessage::UciOk => break,
                    UciMessage::Info(raw) if raw.is_critical_error => {
                        session.last_critical_error = raw.raw_string;
                    }
                    _ => {}
                }
            }
        }

        let (canonical_name, engine_version) = split_engine_identity(&id_name);
        session.info.id_name = canonical_name;
        session.info.engine_version = engine_version;
        session.info.id_author = id_author;
        session.info.has_threads = options
            .iter()
            .any(|o| o.name.eq_ignore_ascii_case("Threads"));
        session.info.has_hash = options.iter().any(|o| o.name.eq_ignore_ascii_case("Hash"));
        session.info.has_multipv = options
            .iter()
            .any(|o| o.name.eq_ignore_ascii_case("MultiPV"));
        session.info.has_syzygy_path = options
            .iter()
            .any(|o| o.name.eq_ignore_ascii_case("SyzygyPath"));
        session.info.has_show_wdl = options
            .iter()
            .any(|o| o.name.eq_ignore_ascii_case("UCI_ShowWDL"));
        session.info.options = options;

        let info = session.info.clone();
        self.session = Some(session);

        if let Err(err) = self.configure_session(None, false, None).await {
            if let Some(dead) = self.session.take() {
                dead.force_kill().await;
            }
            self.set_state(EngineState::Failed, Some(err.message.clone()));
            return Err(err);
        }

        Ok(info)
    }

    async fn configure_session(
        &mut self,
        requested_multipv: Option<u8>,
        force_new_game: bool,
        game_key: Option<&str>,
    ) -> AppResult<()> {
        if let Some(pending) = self.pending_options.take() {
            self.config.options = pending;
        }
        let target_options = self.config.options.clone();
        let ready_timeout = self.config.ready_timeout;

        let mut warnings = Vec::new();
        let mut need_isready = false;

        let Some(session) = self.session.as_mut() else {
            return Err(AppError::with_default_recovery(
                ErrorCode::EngineCrash,
                "Engine session is not running.",
                None::<String>,
            ));
        };

        // Determine commands to send before moving into Configuring state.
        let mut cmds = Vec::new();
        let mut next_applied = session.applied.clone();

        if session.info.has_threads {
            let clamped = clamp_spin_option(
                &session.info.options,
                "Threads",
                i64::from(target_options.threads),
                &mut warnings,
            );
            let value = u32::try_from(clamped.max(1)).unwrap_or(1);
            if session.applied.threads != Some(value) {
                cmds.push(format!("setoption name Threads value {value}"));
                next_applied.threads = Some(value);
                need_isready = true;
            }
        }

        if session.info.has_hash {
            let clamped = clamp_spin_option(
                &session.info.options,
                "Hash",
                i64::from(target_options.hash_mb),
                &mut warnings,
            );
            let value = u32::try_from(clamped.max(1)).unwrap_or(64);
            if session.applied.hash_mb != Some(value) {
                cmds.push(format!("setoption name Hash value {value}"));
                next_applied.hash_mb = Some(value);
                need_isready = true;
            }
        }

        if session.info.has_multipv
            && let Some(mpv) = requested_multipv
        {
            let clamped = clamp_spin_option(
                &session.info.options,
                "MultiPV",
                i64::from(mpv),
                &mut warnings,
            );
            let value = u8::try_from(clamped.clamp(1, 255)).unwrap_or(1);
            if session.applied.multipv != Some(value) {
                cmds.push(format!("setoption name MultiPV value {value}"));
                next_applied.multipv = Some(value);
                need_isready = true;
            }
        }

        if session.info.has_syzygy_path
            && (!session.applied.syzygy_initialized
                || session.applied.syzygy_path != target_options.syzygy_path)
        {
            if let Some(path) = &target_options.syzygy_path {
                cmds.push(format!(
                    "setoption name SyzygyPath value {}",
                    path.display()
                ));
                need_isready = true;
            } else if session.applied.syzygy_path.is_some() {
                cmds.push("setoption name SyzygyPath value <empty>".to_string());
                need_isready = true;
            }
            next_applied.syzygy_path = target_options.syzygy_path.clone();
            next_applied.syzygy_initialized = true;
        }

        if session.info.has_show_wdl && session.applied.show_wdl != Some(target_options.show_wdl) {
            let value = if target_options.show_wdl {
                "true"
            } else {
                "false"
            };
            cmds.push(format!("setoption name UCI_ShowWDL value {value}"));
            next_applied.show_wdl = Some(target_options.show_wdl);
            need_isready = true;
        }

        let new_game_needed =
            force_new_game || (game_key.is_some() && session.last_game_key.as_deref() != game_key);
        if new_game_needed {
            cmds.push("ucinewgame".to_string());
            need_isready = true;
        }

        if !session.applied.syzygy_initialized && !session.info.has_syzygy_path {
            next_applied.syzygy_initialized = true;
        }

        // Always confirm `isready` when no options were previously applied (fresh session).
        let is_initial = session.applied.threads.is_none()
            && session.applied.hash_mb.is_none()
            && session.applied.show_wdl.is_none();
        if is_initial {
            need_isready = true;
        }

        for warning in warnings {
            let _ = self
                .event_tx
                .send(EngineEvent::Warning { message: warning });
        }

        if !need_isready && cmds.is_empty() {
            if self.state != EngineState::Idle {
                self.set_state(EngineState::Idle, None);
            }
            return Ok(());
        }

        self.set_state(EngineState::Configuring, None);

        let Some(session) = self.session.as_mut() else {
            return Err(AppError::with_default_recovery(
                ErrorCode::EngineCrash,
                "Engine session vanished during configuration.",
                None::<String>,
            ));
        };

        for cmd in &cmds {
            session.write_command(cmd).await?;
        }
        session.write_command("isready").await?;

        let deadline = Instant::now() + ready_timeout;
        loop {
            let msg = match tokio::time::timeout_at(deadline, session.stdout_rx.recv()).await {
                Ok(Some(StdoutMsg::Eof)) | Ok(None) => {
                    return Err(AppError::with_default_recovery(
                        ErrorCode::EngineCrash,
                        "Chess engine exited while waiting for 'readyok'.",
                        session.stderr_snapshot(),
                    ));
                }
                Ok(Some(msg)) => msg,
                Err(_) => {
                    return Err(AppError::with_default_recovery(
                        ErrorCode::EngineTimeout,
                        "Timed out waiting for 'readyok' from the chess engine.",
                        Some(format!("timeout={}s", ready_timeout.as_secs())),
                    ));
                }
            };

            if let StdoutMsg::Line(line) = msg {
                match parse_uci_line(&line) {
                    UciMessage::ReadyOk => break,
                    UciMessage::Info(raw) if raw.is_critical_error => {
                        session.last_critical_error = raw.raw_string;
                    }
                    _ => {}
                }
            }
        }

        session.applied = next_applied;
        if let Some(key) = game_key {
            session.last_game_key = Some(key.to_string());
        } else if force_new_game {
            session.last_game_key = None;
        }

        self.set_state(EngineState::Idle, None);
        Ok(())
    }

    async fn process_job(&mut self, mut job: QueuedJob) {
        job.attempts = job.attempts.saturating_add(1);

        if let Err(err) = self.ensure_session_started().await {
            if err.code == ErrorCode::EngineMissing {
                job.fail_all(&err);
                self.fail_all_queued(&err);
                return;
            }
            self.handle_crash_or_fault(job, err, true).await;
            return;
        }

        let requested_multipv = job.request.profile.multipv();
        let force_new_game = job.request.force_new_game;
        let game_key = job.request.game_key.clone();

        if let Err(err) = self
            .configure_session(Some(requested_multipv), force_new_game, game_key.as_deref())
            .await
        {
            self.kill_session().await;
            self.handle_crash_or_fault(job, err, true).await;
            return;
        }

        let position_cmd = job.validated.position_command();
        let mut go_cmd = format!("go {}", job.request.profile.limit().as_uci_args());
        if !job.validated.searchmoves.is_empty() {
            go_cmd.push_str(" searchmoves ");
            go_cmd.push_str(&job.validated.searchmoves.join(" "));
        }

        let stall_timeout = self.config.search_stall_timeout;
        let hard_timeout = job.request.timeout;
        let expected_lines = job.validated.expected_multipv_lines(requested_multipv);
        let mut collector = InfoCollector::new(job.validated.side_to_move(), expected_lines);

        self.set_state(EngineState::Searching, None);
        if let Some(session) = self.session.as_mut() {
            if let Err(err) = session.write_command(&position_cmd).await {
                self.kill_session().await;
                self.handle_crash_or_fault(job, err, true).await;
                return;
            }
            if let Err(err) = session.write_command(&go_cmd).await {
                self.kill_session().await;
                self.handle_crash_or_fault(job, err, true).await;
                return;
            }
        } else {
            let err = AppError::with_default_recovery(
                ErrorCode::EngineCrash,
                "Chess engine session stopped unexpectedly before search.",
                None::<String>,
            );
            self.handle_crash_or_fault(job, err, true).await;
            return;
        }

        let exit = self
            .run_active_search_loop(job, stall_timeout, hard_timeout, &mut collector)
            .await;
        match exit {
            SearchLoopExit::CompletedInline => {}
            SearchLoopExit::PreemptedByInteractive { mut job } => {
                // Preemption is not a failure; preserve the job's crash-retry budget.
                job.attempts = job.attempts.saturating_sub(1);
                let outcome = self.stop_and_drain().await;
                match outcome {
                    StopOutcome::Clean => {
                        self.enqueue_retry_front(*job);
                        self.set_state(EngineState::Idle, None);
                    }
                    StopOutcome::NeedsRestart { reason, is_crash } => {
                        self.emit_warning(format!(
                            "Engine required restart after preempting batch search: {reason}"
                        ));
                        self.kill_session().await;
                        if is_crash {
                            self.record_crash();
                        }
                        if self.should_halt() {
                            self.halt_queue(Some(*job), reason);
                        } else {
                            self.enqueue_retry_front(*job);
                            self.set_state(EngineState::Stopped, Some(reason));
                        }
                    }
                    StopOutcome::ShutdownRequested => {
                        self.enqueue_retry_front(*job);
                    }
                }
            }
            SearchLoopExit::Cancelled { job } => {
                let outcome = self.stop_and_drain().await;
                let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                    generation: job.generation,
                    position_key: job.validated.position_key.clone(),
                });
                job.cancel_all();
                match outcome {
                    StopOutcome::Clean => self.set_state(EngineState::Idle, None),
                    StopOutcome::NeedsRestart { reason, is_crash } => {
                        self.emit_warning(format!(
                            "Engine required restart after cancelling search: {reason}"
                        ));
                        self.kill_session().await;
                        if is_crash {
                            self.record_crash();
                        }
                        if self.should_halt() {
                            self.halt_queue(None, reason);
                        } else {
                            self.set_state(EngineState::Stopped, Some(reason));
                        }
                    }
                    StopOutcome::ShutdownRequested => {}
                }
            }
            SearchLoopExit::TimedOut { job, reason } => {
                let (msg, detail, is_stall) = match reason {
                    TimeoutReason::Stall { timeout } => (
                        "Chess engine stopped producing output during search.",
                        format!("stall_timeout_ms={}", timeout.as_millis()),
                        true,
                    ),
                    TimeoutReason::Hard { timeout } => (
                        "Chess engine search exceeded its time limit.",
                        format!("timeout_ms={}", timeout.as_millis()),
                        false,
                    ),
                };
                let err = AppError::with_default_recovery(
                    ErrorCode::EngineTimeout,
                    msg,
                    Some(detail),
                );
                let outcome = self.stop_and_drain().await;
                match outcome {
                    StopOutcome::Clean => {
                        if is_stall {
                            self.kill_session().await;
                            self.handle_crash_or_fault(*job, err, true).await;
                        } else {
                            self.set_state(EngineState::Idle, None);
                            job.fail_all(&err);
                        }
                    }
                    StopOutcome::NeedsRestart {
                        reason: stop_reason,
                        ..
                    } => {
                        self.emit_warning(format!(
                            "Engine did not stop within grace period; killed and restarted: {stop_reason}"
                        ));
                        self.kill_session().await;
                        if is_stall {
                            self.handle_crash_or_fault(*job, err, true).await;
                        } else {
                            if !self.shutting_down {
                                let _ = self.ensure_session_started().await;
                            }
                            job.fail_all(&err);
                        }
                    }
                    StopOutcome::ShutdownRequested => {
                        if is_stall {
                            self.enqueue_retry_front(*job);
                        } else {
                            job.fail_all(&err);
                        }
                    }
                }
            }
            SearchLoopExit::ProtocolFault { job, error }
            | SearchLoopExit::Crashed { job, error } => {
                self.kill_session().await;
                self.handle_crash_or_fault(*job, error, true).await;
            }
            SearchLoopExit::ShutdownRequested { job } => {
                let _ = self.event_tx.send(EngineEvent::SearchCancelled {
                    generation: job.generation,
                    position_key: job.validated.position_key.clone(),
                });
                job.cancel_all();
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    async fn run_active_search_loop(
        &mut self,
        mut job: QueuedJob,
        stall_timeout: Duration,
        hard_timeout: Option<Duration>,
        collector: &mut InfoCollector,
    ) -> SearchLoopExit {
        let active_generation = job.generation;
        let active_pos_key = job.validated.position_key.clone();

        // Resettable silence watchdog: fires only when Stockfish produces zero output.
        let stall_sleep = tokio::time::sleep(stall_timeout);
        tokio::pin!(stall_sleep);
        let hard_deadline = hard_timeout.map(|d| Instant::now() + d);

        loop {
            let Some(session) = self.session.as_mut() else {
                return SearchLoopExit::Crashed {
                    job: Box::new(job),
                    error: AppError::with_default_recovery(
                        ErrorCode::EngineCrash,
                        "Engine session stopped unexpectedly.",
                        None::<String>,
                    ),
                };
            };

            let mut critical_warning: Option<(String, Option<String>)> = None;
            let mut completed: Option<(Option<String>, Option<String>)> = None;
            let mut progress_event: Option<EngineEvent> = None;
            let mut fault_error: Option<AppError> = None;
            let mut crash_error: Option<AppError> = None;
            let mut incoming_cmd: Option<Option<ActorCommand>> = None;
            let mut timeout_reason: Option<TimeoutReason> = None;

            tokio::select! {
                () = &mut stall_sleep => {
                    timeout_reason = Some(TimeoutReason::Stall {
                        timeout: stall_timeout,
                    });
                }
                () = async {
                    match hard_deadline {
                        Some(dl) => tokio::time::sleep_until(dl).await,
                        None => std::future::pending::<()>().await,
                    }
                } => {
                    timeout_reason = Some(TimeoutReason::Hard {
                        timeout: hard_timeout.unwrap_or(stall_timeout),
                    });
                }
                stdout_msg = session.stdout_rx.recv() => {
                    match stdout_msg {
                        Some(StdoutMsg::Line(line)) => {
                            stall_sleep.as_mut().reset(Instant::now() + stall_timeout);
                            match parse_uci_line(&line) {
                                UciMessage::Info(raw) => {
                                    if raw.is_critical_error {
                                        let msg = raw.raw_string.clone().unwrap_or_default();
                                        session.last_critical_error = raw.raw_string;
                                        critical_warning = Some((msg, session.stderr_snapshot()));
                                    } else if let Some(accepted_line) = collector.record(&raw) {
                                        if let Err(err) = validate_pv_moves(
                                            &job.validated.current_pos,
                                            &accepted_line.pv_uci,
                                        ) {
                                            fault_error = Some(err);
                                        } else {
                                            progress_event = Some(EngineEvent::SearchProgress {
                                                generation: active_generation,
                                                position_key: active_pos_key.clone(),
                                                depth: collector.max_depth,
                                                seldepth: collector.max_seldepth,
                                                nodes: collector.max_nodes,
                                                nps: collector.last_nps,
                                                time_ms: collector.max_time_ms,
                                                lines: collector.finalize_lines(),
                                            });
                                        }
                                    }
                                }
                                UciMessage::BestMove { bestmove, ponder } => {
                                    completed = Some((bestmove, ponder));
                                }
                                _ => {}
                            }
                        }
                        Some(StdoutMsg::Eof) | None => {
                            crash_error = Some(AppError::with_default_recovery(
                                ErrorCode::EngineCrash,
                                "Chess engine exited unexpectedly during search.",
                                session.stderr_snapshot(),
                            ));
                        }
                    }
                }
                maybe_cmd = self.cmd_rx.recv() => {
                    incoming_cmd = Some(maybe_cmd);
                }
            }

            if let Some(reason) = timeout_reason {
                return SearchLoopExit::TimedOut {
                    job: Box::new(job),
                    reason,
                };
            }
            if let Some((msg, detail)) = critical_warning {
                self.emit_warning(format!("Engine reported CRITICAL ERROR: {msg}"));
                return SearchLoopExit::ProtocolFault {
                    job: Box::new(job),
                    error: AppError::with_default_recovery(
                        ErrorCode::EngineProtocolFault,
                        "Chess engine reported a critical protocol error.",
                        detail,
                    ),
                };
            }
            if let Some(error) = fault_error {
                return SearchLoopExit::ProtocolFault {
                    job: Box::new(job),
                    error,
                };
            }
            if let Some(event) = progress_event {
                let _ = self.event_tx.send(event);
                continue;
            }
            if let Some(error) = crash_error {
                return SearchLoopExit::Crashed {
                    job: Box::new(job),
                    error,
                };
            }
            if let Some((bestmove, ponder)) = completed {
                if let Err(err) = validate_bestmove(
                    &job.validated.current_pos,
                    bestmove.as_deref(),
                    &job.validated.searchmoves,
                ) {
                    return SearchLoopExit::ProtocolFault {
                        job: Box::new(job),
                        error: err,
                    };
                }
                let lines = collector.finalize_lines();
                for line in &lines {
                    if let Err(err) = validate_pv_moves(&job.validated.current_pos, &line.pv_uci) {
                        return SearchLoopExit::ProtocolFault {
                            job: Box::new(job),
                            error: err,
                        };
                    }
                }
                let result = self.build_search_result(&job, bestmove, ponder, lines, collector);
                let _ = self.event_tx.send(EngineEvent::SearchCompleted {
                    generation: active_generation,
                    position_key: active_pos_key,
                    result: Box::new(result.clone()),
                });
                job.complete_all(&result);
                self.set_state(EngineState::Idle, None);
                return SearchLoopExit::CompletedInline;
            }

            if let Some(maybe_cmd) = incoming_cmd {
                let Some(cmd) = maybe_cmd else {
                    self.shutting_down = true;
                    return SearchLoopExit::ShutdownRequested { job: Box::new(job) };
                };
                match cmd {
                    ActorCommand::Start { reply } => {
                        let res = self
                            .session
                            .as_ref()
                            .map(|s| s.info.clone())
                            .ok_or_else(actor_stopped_error);
                        let _ = reply.send(res);
                    }
                    ActorCommand::Restart { reply } => {
                        let _ = reply.send(Err(AppError::invalid_input(
                            "Cannot restart while a search is running; cancel active searches first.",
                            None::<String>,
                        )));
                    }
                    ActorCommand::GetInfo { reply } => {
                        let _ = reply.send(self.session.as_ref().map(|s| s.info.clone()));
                    }
                    ActorCommand::GetOptions { reply } => {
                        let _ = reply.send(self.effective_options());
                    }
                    ActorCommand::Submit {
                        request,
                        validated,
                        reply,
                    } => {
                        let incoming_dedup = JobDedupKey::from_job(&request, &validated);
                        if incoming_dedup == job.dedup_key {
                            let (tx, rx) = oneshot::channel();
                            let ticket_id = self.alloc_ticket_id();
                            if request.priority == JobPriority::Batch {
                                job.has_batch_waiter = true;
                            }
                            job.waiters.push(Waiter {
                                ticket_id,
                                priority: request.priority,
                                tx,
                            });
                            if request.priority == JobPriority::Interactive {
                                job.request.priority = JobPriority::Interactive;
                            }
                            let _ = reply.send(Ok(SubmitAck {
                                generation: job.generation,
                                ticket_id,
                                merged: true,
                                outcome_rx: rx,
                            }));
                        } else {
                            let incoming_priority = request.priority;
                            let ack = self.handle_submit_queued(request, validated);
                            let _ = reply.send(ack);
                            if incoming_priority == JobPriority::Interactive {
                                if job.request.priority == JobPriority::Batch
                                    || job.has_batch_waiter
                                {
                                    // Preserve batch waiter(s) by requeueing instead of cancelling them.
                                    job.request.priority = JobPriority::Batch;
                                    let mut remaining = Vec::with_capacity(job.waiters.len());
                                    for waiter in job.waiters {
                                        if waiter.priority == JobPriority::Interactive {
                                            let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                                        } else {
                                            remaining.push(waiter);
                                        }
                                    }
                                    job.waiters = remaining;
                                    return SearchLoopExit::PreemptedByInteractive {
                                        job: Box::new(job),
                                    };
                                }
                                return SearchLoopExit::Cancelled { job: Box::new(job) };
                            }
                        }
                    }
                    ActorCommand::CancelGeneration { generation, reply } => {
                        if generation == job.generation {
                            let _ = reply.send(Ok(true));
                            // If a merged interactive caller cancels a shared generation that still
                            // has batch waiters, only cancel the interactive waiters so background
                            // analysis continues uninterrupted.
                            if job.has_batch_waiter
                                && job
                                    .waiters
                                    .iter()
                                    .any(|w| w.priority == JobPriority::Interactive)
                                && job.waiters.iter().any(|w| w.priority == JobPriority::Batch)
                            {
                                let mut remaining = Vec::with_capacity(job.waiters.len());
                                for waiter in job.waiters {
                                    if waiter.priority == JobPriority::Interactive {
                                        let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                                    } else {
                                        remaining.push(waiter);
                                    }
                                }
                                job.waiters = remaining;
                                job.request.priority = JobPriority::Batch;
                                continue;
                            }
                            return SearchLoopExit::Cancelled { job: Box::new(job) };
                        }
                        let found = self.cancel_queued_generation(generation);
                        let _ = reply.send(Ok(found));
                    }
                    ActorCommand::CancelTicket { ticket_id, reply } => {
                        if let Some(waiter) = job.remove_ticket(ticket_id) {
                            let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                            let _ = reply.send(Ok(true));
                            if job.waiters.is_empty() {
                                return SearchLoopExit::Cancelled { job: Box::new(job) };
                            }
                        } else {
                            let found = self.cancel_queued_ticket(ticket_id);
                            let _ = reply.send(Ok(found));
                        }
                    }
                    ActorCommand::CancelInteractive { reply } => {
                        let mut count = self.cancel_queued_interactive();
                        let has_interactive = job
                            .waiters
                            .iter()
                            .any(|w| w.priority == JobPriority::Interactive);
                        let has_batch = job.has_batch_waiter
                            || job.request.priority == JobPriority::Batch
                            || job
                                .waiters
                                .iter()
                                .any(|w| w.priority == JobPriority::Batch);
                        if has_interactive {
                            if has_batch {
                                let mut remaining = Vec::with_capacity(job.waiters.len());
                                for waiter in job.waiters {
                                    if waiter.priority == JobPriority::Interactive {
                                        let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                                        count += 1;
                                    } else {
                                        remaining.push(waiter);
                                    }
                                }
                                job.waiters = remaining;
                                if !job.waiters.is_empty() {
                                    job.request.priority = JobPriority::Batch;
                                    let _ = reply.send(Ok(count));
                                    continue;
                                }
                                let _ = reply.send(Ok(count));
                                return SearchLoopExit::Cancelled { job: Box::new(job) };
                            }
                            count += job.waiters.len().max(1);
                            let _ = reply.send(Ok(count));
                            return SearchLoopExit::Cancelled { job: Box::new(job) };
                        }
                        let _ = reply.send(Ok(count));
                    }
                    ActorCommand::CancelBatch { reply } => {
                        let mut count = self.cancel_queued_batch();
                        let has_batch = job.has_batch_waiter
                            || job.request.priority == JobPriority::Batch
                            || job
                                .waiters
                                .iter()
                                .any(|w| w.priority == JobPriority::Batch);
                        let has_interactive = job
                            .waiters
                            .iter()
                            .any(|w| w.priority == JobPriority::Interactive);
                        if has_batch {
                            if has_interactive {
                                let mut remaining = Vec::with_capacity(job.waiters.len());
                                for waiter in job.waiters {
                                    if waiter.priority == JobPriority::Batch {
                                        let _ = waiter.tx.send(Ok(SearchOutcome::Cancelled));
                                        count += 1;
                                    } else {
                                        remaining.push(waiter);
                                    }
                                }
                                job.waiters = remaining;
                                job.has_batch_waiter = false;
                                job.request.priority = JobPriority::Interactive;
                                let _ = reply.send(Ok(count));
                                continue;
                            }
                            count += job.waiters.len().max(1);
                            let _ = reply.send(Ok(count));
                            return SearchLoopExit::Cancelled { job: Box::new(job) };
                        }
                        let _ = reply.send(Ok(count));
                    }
                    ActorCommand::CancelAll { reply } => {
                        self.cancel_all_queued();
                        let _ = reply.send(Ok(()));
                        return SearchLoopExit::Cancelled { job: Box::new(job) };
                    }
                    ActorCommand::Reconfigure { options, reply } => {
                        self.pending_options = Some(options);
                        let _ = reply.send(Ok(()));
                    }
                    ActorCommand::ReconfigurePartial {
                        threads,
                        hash_mb,
                        syzygy_path,
                        show_wdl,
                        reply,
                    } => {
                        let res = self.merge_options(threads, hash_mb, syzygy_path, show_wdl);
                        if let Ok(ref merged) = res {
                            self.pending_options = Some(merged.clone());
                        }
                        let _ = reply.send(res);
                    }
                    ActorCommand::Shutdown { reply } => {
                        self.shutting_down = true;
                        self.shutdown_reply = Some(reply);
                        return SearchLoopExit::ShutdownRequested { job: Box::new(job) };
                    }
                }
            }
        }
    }

    /// Sends `stop`, drains every stdout line until `bestmove` (discarding all output),
    /// and confirms readiness with `isready`/`readyok` before any subsequent job starts.
    async fn stop_and_drain(&mut self) -> StopOutcome {
        self.set_state(EngineState::Stopping, None);

        let stop_grace = self.config.stop_grace_timeout;
        let ready_timeout = self.config.ready_timeout;

        {
            let Some(session) = self.session.as_mut() else {
                return StopOutcome::NeedsRestart {
                    reason: "engine session disappeared before stop".to_string(),
                    is_crash: true,
                };
            };
            if let Err(err) = session.write_command("stop").await {
                return StopOutcome::NeedsRestart {
                    reason: err.message,
                    is_crash: true,
                };
            }
        }

        let stop_deadline = Instant::now() + stop_grace;
        let sleep = tokio::time::sleep_until(stop_deadline);
        tokio::pin!(sleep);

        loop {
            let Some(session) = self.session.as_mut() else {
                return StopOutcome::NeedsRestart {
                    reason: "engine session disappeared while draining stop".to_string(),
                    is_crash: true,
                };
            };

            let mut timed_out = false;
            let mut saw_bestmove = false;
            let mut eof = false;
            let mut incoming_cmd: Option<Option<ActorCommand>> = None;

            tokio::select! {
                () = &mut sleep => {
                    timed_out = true;
                }
                msg = session.stdout_rx.recv() => {
                    match msg {
                        Some(StdoutMsg::Line(line)) => {
                            if matches!(parse_uci_line(&line), UciMessage::BestMove { .. }) {
                                saw_bestmove = true;
                            }
                        }
                        Some(StdoutMsg::Eof) | None => {
                            eof = true;
                        }
                    }
                }
                maybe_cmd = self.cmd_rx.recv() => {
                    incoming_cmd = Some(maybe_cmd);
                }
            }

            if timed_out {
                return StopOutcome::NeedsRestart {
                    reason: format!(
                        "timed out waiting for bestmove after stop ({}ms)",
                        stop_grace.as_millis()
                    ),
                    is_crash: false,
                };
            }
            if eof {
                return StopOutcome::NeedsRestart {
                    reason: "engine exited while draining stopped search".to_string(),
                    is_crash: true,
                };
            }
            if saw_bestmove {
                break;
            }
            if let Some(maybe_cmd) = incoming_cmd
                && self.handle_draining_command(maybe_cmd)
            {
                return StopOutcome::ShutdownRequested;
            }
        }

        // Confirm synchronization via `isready` -> `readyok` before launching the next job.
        {
            let Some(session) = self.session.as_mut() else {
                return StopOutcome::NeedsRestart {
                    reason: "engine session disappeared before isready".to_string(),
                    is_crash: true,
                };
            };
            if let Err(err) = session.write_command("isready").await {
                return StopOutcome::NeedsRestart {
                    reason: err.message,
                    is_crash: true,
                };
            }
        }

        let ready_deadline = Instant::now() + ready_timeout;
        let ready_sleep = tokio::time::sleep_until(ready_deadline);
        tokio::pin!(ready_sleep);

        loop {
            let Some(session) = self.session.as_mut() else {
                return StopOutcome::NeedsRestart {
                    reason: "engine session disappeared waiting for readyok".to_string(),
                    is_crash: true,
                };
            };

            let mut timed_out = false;
            let mut saw_readyok = false;
            let mut eof = false;
            let mut incoming_cmd: Option<Option<ActorCommand>> = None;

            tokio::select! {
                () = &mut ready_sleep => {
                    timed_out = true;
                }
                msg = session.stdout_rx.recv() => {
                    match msg {
                        Some(StdoutMsg::Line(line)) => {
                            if matches!(parse_uci_line(&line), UciMessage::ReadyOk) {
                                saw_readyok = true;
                            }
                        }
                        Some(StdoutMsg::Eof) | None => {
                            eof = true;
                        }
                    }
                }
                maybe_cmd = self.cmd_rx.recv() => {
                    incoming_cmd = Some(maybe_cmd);
                }
            }

            if timed_out {
                return StopOutcome::NeedsRestart {
                    reason: format!(
                        "timed out waiting for readyok after stop ({}s)",
                        ready_timeout.as_secs()
                    ),
                    is_crash: false,
                };
            }
            if eof {
                return StopOutcome::NeedsRestart {
                    reason: "engine exited while waiting for readyok after stop".to_string(),
                    is_crash: true,
                };
            }
            if saw_readyok {
                return StopOutcome::Clean;
            }
            if let Some(maybe_cmd) = incoming_cmd
                && self.handle_draining_command(maybe_cmd)
            {
                return StopOutcome::ShutdownRequested;
            }
        }
    }

    /// Processes commands arriving while draining `stop` without dropping callers.
    /// Returns `true` when shutdown was requested.
    fn handle_draining_command(&mut self, maybe_cmd: Option<ActorCommand>) -> bool {
        let Some(cmd) = maybe_cmd else {
            self.shutting_down = true;
            return true;
        };
        match cmd {
            ActorCommand::Start { reply } => {
                let res = self
                    .session
                    .as_ref()
                    .map(|s| s.info.clone())
                    .ok_or_else(actor_stopped_error);
                let _ = reply.send(res);
            }
            ActorCommand::Restart { reply } => {
                let _ = reply.send(Err(AppError::invalid_input(
                    "Engine is currently stopping; retry restart shortly.",
                    None::<String>,
                )));
            }
            ActorCommand::GetInfo { reply } => {
                let _ = reply.send(self.session.as_ref().map(|s| s.info.clone()));
            }
            ActorCommand::GetOptions { reply } => {
                let _ = reply.send(self.effective_options());
            }
            ActorCommand::Submit {
                request,
                validated,
                reply,
            } => {
                let ack = self.handle_submit_queued(request, validated);
                let _ = reply.send(ack);
            }
            ActorCommand::CancelGeneration { generation, reply } => {
                let found = self.cancel_queued_generation(generation);
                let _ = reply.send(Ok(found));
            }
            ActorCommand::CancelTicket { ticket_id, reply } => {
                let found = self.cancel_queued_ticket(ticket_id);
                let _ = reply.send(Ok(found));
            }
            ActorCommand::CancelInteractive { reply } => {
                let count = self.cancel_queued_interactive();
                let _ = reply.send(Ok(count));
            }
            ActorCommand::CancelBatch { reply } => {
                let count = self.cancel_queued_batch();
                let _ = reply.send(Ok(count));
            }
            ActorCommand::CancelAll { reply } => {
                self.cancel_all_queued();
                let _ = reply.send(Ok(()));
            }
            ActorCommand::Reconfigure { options, reply } => {
                self.pending_options = Some(options);
                let _ = reply.send(Ok(()));
            }
            ActorCommand::ReconfigurePartial {
                threads,
                hash_mb,
                syzygy_path,
                show_wdl,
                reply,
            } => {
                let res = self.merge_options(threads, hash_mb, syzygy_path, show_wdl);
                if let Ok(ref merged) = res {
                    self.pending_options = Some(merged.clone());
                }
                let _ = reply.send(res);
            }
            ActorCommand::Shutdown { reply } => {
                self.shutting_down = true;
                self.shutdown_reply = Some(reply);
                return true;
            }
        }
        false
    }

    fn build_search_result(
        &self,
        job: &QueuedJob,
        bestmove: Option<String>,
        ponder: Option<String>,
        lines: Vec<crate::engine::types::PvLine>,
        collector: &InfoCollector,
    ) -> SearchResult {
        let (engine_name, engine_version, engine_sha256, threads, hash_mb) = match &self.session {
            Some(s) => (
                s.info.id_name.clone(),
                s.info.engine_version.clone(),
                s.info.binary_sha256.clone(),
                s.applied.threads.unwrap_or(self.config.options.threads),
                s.applied.hash_mb.unwrap_or(self.config.options.hash_mb),
            ),
            None => (
                "unknown".to_string(),
                "unknown".to_string(),
                String::new(),
                self.config.options.threads,
                self.config.options.hash_mb,
            ),
        };

        let cache_input = CacheKeyInput::from_parts(
            &job.validated.position_key,
            job.validated.halfmove_clock,
            &job.validated.prior_history_hash,
            &engine_name,
            &engine_version,
            &engine_sha256,
            job.request.profile,
            &job.validated.searchmoves,
            job.request.tb_set.as_deref(),
        );
        let cache_key = compute_cache_key(&cache_input);

        SearchResult {
            generation: job.generation,
            position_key: job.validated.position_key.clone(),
            cache_key,
            engine_name,
            engine_version,
            engine_sha256,
            bestmove,
            ponder,
            lines,
            terminal_score_white: collector.terminal_score_white,
            depth: collector.max_depth,
            seldepth: collector.max_seldepth,
            nodes: collector.max_nodes,
            nps: collector.last_nps,
            tbhits: collector.max_tbhits,
            time_ms: collector.max_time_ms,
            is_terminal: job.validated.is_terminal(),
            threads,
            hash_mb,
        }
    }

    async fn kill_session(&mut self) {
        if let Some(session) = self.session.take() {
            session.force_kill().await;
        }
    }

    fn record_crash(&mut self) {
        let now = Instant::now();
        let cutoff = now.checked_sub(self.config.crash_window);
        if let Some(cutoff) = cutoff {
            while self.crash_timestamps.front().is_some_and(|&ts| ts < cutoff) {
                self.crash_timestamps.pop_front();
            }
        }
        self.crash_timestamps.push_back(now);
    }

    fn should_halt(&self) -> bool {
        self.config.max_crashes_in_window > 0
            && self.crash_timestamps.len() >= self.config.max_crashes_in_window
    }

    fn halt_queue(&mut self, active_job: Option<QueuedJob>, detail: impl Into<String>) {
        let detail_str = detail.into();
        let err = AppError::with_default_recovery(
            ErrorCode::EngineCrash,
            format!(
                "The chess engine crashed {} times within {} seconds; the analysis queue has been halted.",
                self.config.max_crashes_in_window,
                self.config.crash_window.as_secs()
            ),
            if detail_str.is_empty() {
                None
            } else {
                Some(detail_str)
            },
        );
        self.halted_error = Some(err.clone());
        self.set_state(EngineState::Failed, Some(err.message.clone()));
        let _ = self
            .event_tx
            .send(EngineEvent::QueueHalted { error: err.clone() });
        if let Some(job) = active_job {
            job.fail_all(&err);
        }
        self.fail_all_queued(&err);
    }

    async fn handle_crash_or_fault(&mut self, job: QueuedJob, error: AppError, count_crash: bool) {
        if count_crash {
            self.record_crash();
        }
        if let Some(detail) = &error.detail {
            self.emit_warning(format!("{}: {detail}", error.message));
        } else {
            self.emit_warning(error.message.clone());
        }

        if self.should_halt() {
            let detail = error
                .detail
                .clone()
                .unwrap_or_else(|| error.message.clone());
            self.halt_queue(Some(job), detail);
            return;
        }

        self.set_state(EngineState::Stopped, Some(error.message.clone()));
        if job.attempts < self.config.max_job_attempts && !self.shutting_down {
            // Retry the same job once after restarting the engine on the next iteration.
            self.enqueue_retry_front(job);
        } else {
            job.fail_all(&error);
        }
    }
}

fn clamp_spin_option(
    options: &[EngineOption],
    name: &str,
    requested: i64,
    warnings: &mut Vec<String>,
) -> i64 {
    let Some(opt) = options.iter().find(|o| o.name.eq_ignore_ascii_case(name)) else {
        return requested;
    };

    let mut value = requested;
    if let Some(min) = opt.min
        && value < min
    {
        value = min;
    }
    if let Some(max) = opt.max
        && value > max
    {
        value = max;
    }
    if value != requested {
        warnings.push(format!(
            "Clamped engine option {name} from {requested} to {value}."
        ));
    }
    value
}
