// SPDX-License-Identifier: GPL-3.0-or-later

//! Stockfish 19 single-child UCI engine actor (`docs/SPEC.md` Parts 4.1–4.8, 5.1; ADR-003, ADR-011).

pub mod actor;
pub mod cache_key;
pub mod config;
pub mod parser;
pub mod score;
pub mod spawn;
pub mod types;
pub mod validation;

pub use actor::{EngineHandle, SearchTicket};
pub use cache_key::{
    CacheKeyInput, canonical_fen_4field, compute_cache_key, hash_position_history,
    split_engine_identity,
};
pub use config::{
    AnalysisProfile, DEEP_MULTIPV, DEEP_NODES, DEFAULT_CRASH_WINDOW, DEFAULT_MAX_CRASHES_IN_WINDOW,
    DEFAULT_MAX_JOB_ATTEMPTS, DEFAULT_READY_TIMEOUT, DEFAULT_SEARCH_TIMEOUT,
    DEFAULT_SHUTDOWN_GRACE_TIMEOUT, DEFAULT_STDERR_TAIL_LINES, DEFAULT_STOP_GRACE_TIMEOUT,
    DEFAULT_UCI_TIMEOUT, EngineConfig, EngineOptions, MAX_CUSTOM_MULTIPV, MAXIMUM_MULTIPV,
    MAXIMUM_NODES, MIN_CUSTOM_MULTIPV, QUICK_MULTIPV, QUICK_NODES, SearchLimit,
    compute_binary_sha256, default_hash_mb, default_threads,
};
pub use parser::{EngineOption, InfoCollector, RawInfo, UciMessage, parse_uci_line};
pub use score::{MoverScore, ScoreValue, UciScore, Wdl, WhiteScore};
pub use spawn::{CREATE_NO_WINDOW_FLAG, ProcessGuard, SpawnedEngine, spawn_engine};
pub use types::{
    EngineEvent, EngineInfo, EngineState, JobPriority, PvLine, SearchOutcome, SearchRequest,
    SearchResult,
};
pub use validation::{ValidatedPosition, validate_bestmove, validate_pv_moves};
