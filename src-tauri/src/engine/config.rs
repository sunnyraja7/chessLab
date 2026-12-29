// SPDX-License-Identifier: GPL-3.0-or-later

//! Analysis profiles, search limits, hardware defaults, and engine configuration (`docs/SPEC.md` Part 4.7).

use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::error::{AppError, AppResult, ErrorCode};

const HASH_CHUNK_BYTES: usize = 64 * 1024;

pub const QUICK_NODES: u64 = 300_000;
pub const QUICK_MULTIPV: u8 = 2;

pub const DEEP_NODES: u64 = 2_000_000;
pub const DEEP_MULTIPV: u8 = 3;

pub const MAXIMUM_NODES: u64 = 12_000_000;
pub const MAXIMUM_MULTIPV: u8 = 4;

pub const MIN_CUSTOM_MULTIPV: u8 = 1;
pub const MAX_CUSTOM_MULTIPV: u8 = 8;

pub const DEFAULT_UCI_TIMEOUT: Duration = Duration::from_secs(10);
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(60);
pub const DEFAULT_STOP_GRACE_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_SHUTDOWN_GRACE_TIMEOUT: Duration = Duration::from_secs(2);
pub const DEFAULT_SEARCH_TIMEOUT: Duration = Duration::from_secs(120);
pub const DEFAULT_SEARCH_STALL_TIMEOUT: Duration = Duration::from_secs(90);
pub const DEFAULT_FALLBACK_RAM_MB: u64 = 4_096;
pub const MAX_SAFE_DESKTOP_HASH_MB: u32 = 2_048;
pub const DEFAULT_CRASH_WINDOW: Duration = Duration::from_secs(300);
pub const DEFAULT_MAX_CRASHES_IN_WINDOW: usize = 3;
pub const DEFAULT_MAX_JOB_ATTEMPTS: usize = 2;
pub const DEFAULT_STDERR_TAIL_LINES: usize = 50;

/// Search termination limit sent to the UCI `go` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum SearchLimit {
    Nodes(u64),
    Depth(u32),
    MovetimeMs(u64),
    Infinite,
}

impl SearchLimit {
    /// Validates that non-infinite limits are strictly positive.
    pub fn validate(self) -> AppResult<()> {
        match self {
            Self::Nodes(0) => Err(AppError::invalid_input(
                "Node limit must be greater than zero.",
                None::<String>,
            )),
            Self::Depth(0) => Err(AppError::invalid_input(
                "Depth limit must be greater than zero.",
                None::<String>,
            )),
            Self::MovetimeMs(0) => Err(AppError::invalid_input(
                "Move time limit must be greater than zero.",
                None::<String>,
            )),
            Self::Nodes(_) | Self::Depth(_) | Self::MovetimeMs(_) | Self::Infinite => Ok(()),
        }
    }

    /// Formats the UCI limit arguments (excluding `go` and `searchmoves`).
    #[must_use]
    pub fn as_uci_args(self) -> String {
        match self {
            Self::Nodes(nodes) => format!("nodes {nodes}"),
            Self::Depth(depth) => format!("depth {depth}"),
            Self::MovetimeMs(ms) => format!("movetime {ms}"),
            Self::Infinite => "infinite".to_string(),
        }
    }

    #[must_use]
    pub const fn limit_type_str(self) -> &'static str {
        match self {
            Self::Nodes(_) => "nodes",
            Self::Depth(_) => "depth",
            Self::MovetimeMs(_) => "movetime",
            Self::Infinite => "infinite",
        }
    }

    #[must_use]
    pub const fn limit_value(self) -> u64 {
        match self {
            Self::Nodes(nodes) => nodes,
            Self::Depth(depth) => depth as u64,
            Self::MovetimeMs(ms) => ms,
            Self::Infinite => 0,
        }
    }
}

/// Built-in and custom engine analysis profiles (`docs/SPEC.md` Part 4.7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(tag = "profile", rename_all = "snake_case")]
pub enum AnalysisProfile {
    Quick,
    #[default]
    Deep,
    Maximum,
    Custom {
        limit: SearchLimit,
        multipv: u8,
    },
}

impl AnalysisProfile {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Deep => "deep",
            Self::Maximum => "maximum",
            Self::Custom { .. } => "custom",
        }
    }

    #[must_use]
    pub const fn limit(self) -> SearchLimit {
        match self {
            Self::Quick => SearchLimit::Nodes(QUICK_NODES),
            Self::Deep => SearchLimit::Nodes(DEEP_NODES),
            Self::Maximum => SearchLimit::Nodes(MAXIMUM_NODES),
            Self::Custom { limit, .. } => limit,
        }
    }

    #[must_use]
    pub const fn multipv(self) -> u8 {
        match self {
            Self::Quick => QUICK_MULTIPV,
            Self::Deep => DEEP_MULTIPV,
            Self::Maximum => MAXIMUM_MULTIPV,
            Self::Custom { multipv, .. } => multipv,
        }
    }

    /// Validates profile invariants (`Custom` MultiPV in `1..=8`, positive limit).
    pub fn validate(self) -> AppResult<()> {
        if let Self::Custom { limit, multipv } = self {
            limit.validate()?;
            if !(MIN_CUSTOM_MULTIPV..=MAX_CUSTOM_MULTIPV).contains(&multipv) {
                return Err(AppError::invalid_input(
                    format!(
                        "Custom MultiPV must be between {MIN_CUSTOM_MULTIPV} and {MAX_CUSTOM_MULTIPV}."
                    ),
                    Some(format!("received multipv={multipv}")),
                ));
            }
        }
        Ok(())
    }
}

/// Computes the default thread count: `clamp(logical_cpus / 2, 1, logical_cpus - 1)`.
#[must_use]
pub fn default_threads(logical_cpus: usize) -> u32 {
    if logical_cpus <= 1 {
        return 1;
    }
    let half = logical_cpus / 2;
    let max_allowed = logical_cpus.saturating_sub(1);
    let clamped = half.clamp(1, max_allowed);
    u32::try_from(clamped).unwrap_or(u32::MAX)
}

/// Computes the default hash size in MB: `clamp(total_ram_mb / 16, 64, 1024)`.
#[must_use]
pub fn default_hash_mb(total_ram_mb: u64) -> u32 {
    let sixteenth = total_ram_mb / 16;
    let clamped = sixteenth.clamp(64, 1024);
    u32::try_from(clamped).unwrap_or(1024)
}

/// Clamps requested engine threads to keep at least one logical CPU free for the UI
/// on multi-core machines (`1..=max(1, logical_cpus - 1)`).
#[must_use]
pub fn clamp_safe_threads(requested: u32, logical_cpus: usize) -> u32 {
    if logical_cpus <= 1 {
        return 1;
    }
    let max_allowed = u32::try_from(logical_cpus.saturating_sub(1)).unwrap_or(u32::MAX);
    requested.clamp(1, max_allowed.max(1))
}

/// Clamps requested hash size in MB to a safe desktop range (`16..=max_mb`, or `1..=max_mb`
/// when `max_mb < 16`) so accidental large values cannot exhaust system memory.
#[must_use]
pub fn clamp_safe_hash_mb(requested: u32, max_mb: u32) -> u32 {
    let upper = max_mb.max(1);
    let lower = 16.min(upper);
    requested.clamp(lower, upper)
}

/// Runtime UCI engine options configurable from Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineOptions {
    pub threads: u32,
    pub hash_mb: u32,
    pub syzygy_path: Option<PathBuf>,
    pub show_wdl: bool,
}

impl Default for EngineOptions {
    fn default() -> Self {
        let logical = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(2);
        Self {
            threads: default_threads(logical),
            hash_mb: 64,
            syzygy_path: None,
            show_wdl: true,
        }
    }
}

impl EngineOptions {
    /// Validates thread/hash bounds and rejects control characters in `syzygy_path`.
    pub fn validate(&self) -> AppResult<()> {
        if self.threads == 0 {
            return Err(AppError::invalid_input(
                "Engine Threads must be at least 1.",
                None::<String>,
            ));
        }
        if self.hash_mb == 0 {
            return Err(AppError::invalid_input(
                "Engine Hash (MB) must be at least 1.",
                None::<String>,
            ));
        }
        if let Some(path) = &self.syzygy_path {
            let text = path.to_string_lossy();
            if text.contains('\n') || text.contains('\r') || text.contains('\0') {
                return Err(AppError::path_invalid(
                    "Syzygy path cannot contain newline or NUL characters.",
                    None::<String>,
                ));
            }
        }
        Ok(())
    }
}

/// Actor startup, timeout, and resilience settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    pub executable_path: PathBuf,
    pub options: EngineOptions,
    pub expected_sha256: Option<String>,
    pub uci_timeout: Duration,
    pub ready_timeout: Duration,
    pub stop_grace_timeout: Duration,
    pub shutdown_grace_timeout: Duration,
    /// Legacy alias kept for compatibility; only per-request `timeout` enforces a wall-clock cap.
    pub search_timeout: Duration,
    /// Maximum allowed silence (no stdout line) during a search before stall recovery triggers.
    pub search_stall_timeout: Duration,
    pub crash_window: Duration,
    pub max_crashes_in_window: usize,
    pub max_job_attempts: usize,
    pub stderr_tail_lines: usize,
}

impl EngineConfig {
    #[must_use]
    pub fn new(executable_path: impl Into<PathBuf>) -> Self {
        Self {
            executable_path: executable_path.into(),
            options: EngineOptions::default(),
            expected_sha256: None,
            uci_timeout: DEFAULT_UCI_TIMEOUT,
            ready_timeout: DEFAULT_READY_TIMEOUT,
            stop_grace_timeout: DEFAULT_STOP_GRACE_TIMEOUT,
            shutdown_grace_timeout: DEFAULT_SHUTDOWN_GRACE_TIMEOUT,
            search_timeout: DEFAULT_SEARCH_TIMEOUT,
            search_stall_timeout: DEFAULT_SEARCH_STALL_TIMEOUT,
            crash_window: DEFAULT_CRASH_WINDOW,
            max_crashes_in_window: DEFAULT_MAX_CRASHES_IN_WINDOW,
            max_job_attempts: DEFAULT_MAX_JOB_ATTEMPTS,
            stderr_tail_lines: DEFAULT_STDERR_TAIL_LINES,
        }
    }
}

/// Streams a binary file in 64 KiB chunks to compute its lowercase SHA-256 hex digest.
pub fn compute_binary_sha256(path: &Path) -> AppResult<String> {
    let mut file = File::open(path).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::EngineMissing,
            format!(
                "Could not read chess engine binary at '{}'.",
                path.display()
            ),
            Some(err.to_string()),
        )
    })?;

    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_CHUNK_BYTES];
    loop {
        let read = file.read(&mut buf).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::EngineMissing,
                format!(
                    "Failed reading chess engine binary at '{}'.",
                    path.display()
                ),
                Some(err.to_string()),
            )
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }

    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}
