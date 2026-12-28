// SPDX-License-Identifier: GPL-3.0-or-later

//! Public state machine, request, result, and event types for the UCI engine actor.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::engine::config::AnalysisProfile;
use crate::engine::parser::EngineOption;
use crate::engine::score::{Wdl, WhiteScore};
use crate::error::AppError;

/// Engine actor lifecycle state (`docs/SPEC.md` Part 4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EngineState {
    Stopped,
    Starting,
    Idle,
    Configuring,
    Searching,
    Stopping,
    Failed,
}

/// Queue scheduling priority (`docs/SPEC.md` Part 4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum JobPriority {
    /// Interactive analysis board requests preempt batch jobs immediately.
    Interactive,
    /// Background game/batch analysis jobs yield to interactive requests.
    Batch,
}

/// Metadata collected during the UCI handshake (`uci` -> `uciok`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EngineInfo {
    pub id_name: String,
    pub engine_version: String,
    pub id_author: Option<String>,
    pub binary_sha256: String,
    pub options: Vec<EngineOption>,
    pub has_threads: bool,
    pub has_hash: bool,
    pub has_multipv: bool,
    pub has_syzygy_path: bool,
    pub has_show_wdl: bool,
}

/// One exact, validated MultiPV line stored in White perspective.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PvLine {
    pub multipv: usize,
    pub depth: u32,
    pub seldepth: Option<u32>,
    pub score_white: WhiteScore,
    pub wdl_white: Option<Wdl>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    pub time_ms: Option<u64>,
    pub tbhits: Option<u64>,
    pub pv_uci: Vec<String>,
}

/// Search request submitted to [`crate::engine::EngineHandle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    /// `None` means standard `startpos`.
    pub start_fen: Option<String>,
    /// Legal UCI move list from `start_fen`/`startpos` so repetitions are preserved.
    pub history_uci: Vec<String>,
    /// Optional subset of legal UCI moves to search.
    pub searchmoves: Vec<String>,
    pub profile: AnalysisProfile,
    pub priority: JobPriority,
    /// Optional logical game identifier; changing it sends `ucinewgame` + `isready`.
    pub game_key: Option<String>,
    /// Forces `ucinewgame` + `isready` before this search.
    pub force_new_game: bool,
    /// Optional Syzygy tablebase set identifier included in the cache key.
    pub tb_set: Option<String>,
    /// Optional per-job search timeout override.
    pub timeout: Option<Duration>,
}

impl SearchRequest {
    #[must_use]
    pub fn new(
        start_fen: Option<String>,
        history_uci: Vec<String>,
        profile: AnalysisProfile,
        priority: JobPriority,
    ) -> Self {
        Self {
            start_fen,
            history_uci,
            searchmoves: Vec::new(),
            profile,
            priority,
            game_key: None,
            force_new_game: false,
            tb_set: None,
            timeout: None,
        }
    }

    #[must_use]
    pub fn with_searchmoves(mut self, searchmoves: Vec<String>) -> Self {
        self.searchmoves = searchmoves;
        self
    }

    #[must_use]
    pub fn with_game_key(mut self, game_key: impl Into<String>) -> Self {
        self.game_key = Some(game_key.into());
        self
    }

    #[must_use]
    pub fn with_force_new_game(mut self, force_new_game: bool) -> Self {
        self.force_new_game = force_new_game;
        self
    }

    #[must_use]
    pub fn with_tb_set(mut self, tb_set: impl Into<String>) -> Self {
        self.tb_set = Some(tb_set.into());
        self
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

/// Completed search output with White-perspective lines and full telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SearchResult {
    pub generation: u64,
    pub position_key: String,
    pub cache_key: String,
    pub engine_name: String,
    pub engine_version: String,
    pub engine_sha256: String,
    pub bestmove: Option<String>,
    pub ponder: Option<String>,
    pub lines: Vec<PvLine>,
    /// Populated for terminal `depth 0` reports (e.g. stalemate `cp 0`, checkmate `mate 0`).
    pub terminal_score_white: Option<WhiteScore>,
    pub depth: u32,
    pub seldepth: Option<u32>,
    pub nodes: u64,
    pub nps: u64,
    pub tbhits: u64,
    pub time_ms: u64,
    pub is_terminal: bool,
    pub threads: u32,
    pub hash_mb: u32,
}

/// Outcome delivered to the caller awaiting a [`crate::engine::SearchTicket`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchOutcome {
    Completed(Box<SearchResult>),
    Cancelled,
}

/// Events broadcast by the engine actor; all search events carry `generation` and `position_key`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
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
