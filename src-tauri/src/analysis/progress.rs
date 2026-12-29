// SPDX-License-Identifier: GPL-3.0-or-later

//! Throttled progress reporting for background game analysis (`docs/SPEC.md` Part 13).
//!
//! Limits intermediate `Running` updates to at most 4 Hz (`>= 250 ms` between emits)
//! while always flushing lifecycle transition events immediately.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Minimum interval between consecutive `Running` progress events (4 Hz max).
pub const DEFAULT_PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// Lifecycle stage carried by [`AnalysisProgress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProgressStage {
    Starting,
    Running,
    Paused,
    Cancelled,
    Completed,
    Failed,
}

impl ProgressStage {
    /// Returns `true` for lifecycle transitions that bypass throttling.
    #[must_use]
    pub const fn is_transition(self) -> bool {
        !matches!(self, Self::Running)
    }
}

/// Progress snapshot emitted while analysing a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AnalysisProgress {
    pub job_id: i64,
    pub run_id: Option<i64>,
    pub game_id: i64,
    pub stage: ProgressStage,
    pub profile_label: String,
    pub done_plies: usize,
    pub total_plies: usize,
    /// 1-based position index currently being processed or just completed (`0` when empty).
    pub position_index: usize,
    /// 1-based ply currently being processed, if any.
    pub current_ply: Option<u32>,
    pub depth: u32,
    pub nodes: u64,
    pub nps: u64,
    pub elapsed_ms: u64,
    /// Measured ETA in seconds derived strictly from completed plies; `None` before ply 1 finishes.
    pub eta_seconds: Option<u64>,
    pub cache_hit: bool,
    pub message: Option<String>,
}

/// Computes an ETA in seconds strictly from measured completed-ply durations.
///
/// Returns `None` when zero plies have completed, when no plies remain, or when
/// measured elapsed time is zero. Never invents estimates.
#[must_use]
pub fn compute_measured_eta_seconds(
    completed_plies: usize,
    total_plies: usize,
    measured_elapsed_ms: u64,
) -> Option<u64> {
    if completed_plies == 0 || measured_elapsed_ms == 0 || total_plies <= completed_plies {
        return None;
    }
    let remaining = total_plies.saturating_sub(completed_plies) as u128;
    let elapsed_u128 = u128::from(measured_elapsed_ms);
    let done_u128 = completed_plies as u128;
    let eta_ms = elapsed_u128.saturating_mul(remaining).div_ceil(done_u128);
    let eta_secs = eta_ms.div_ceil(1_000);
    u64::try_from(eta_secs).ok()
}

/// Consumer trait receiving analysis progress events.
pub trait ProgressEmitter: Send {
    fn emit(&mut self, event: AnalysisProgress);
}

impl<E: ProgressEmitter + ?Sized> ProgressEmitter for &mut E {
    fn emit(&mut self, event: AnalysisProgress) {
        (**self).emit(event);
    }
}

/// Silent emitter for headless runs and unit tests that ignore progress updates.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopProgressEmitter;

impl ProgressEmitter for NoopProgressEmitter {
    fn emit(&mut self, _event: AnalysisProgress) {}
}

/// Wraps any [`ProgressEmitter`] and caps `Running` updates to at most 4 Hz.
///
/// Transition stages (`Starting`, `Paused`, `Cancelled`, `Completed`, `Failed`)
/// are always forwarded immediately and reset the throttle timer.
pub struct ThrottledProgressEmitter<E> {
    inner: E,
    min_interval: Duration,
    last_emit: Option<Instant>,
    emitted_count: u64,
    suppressed_count: u64,
}

impl<E: ProgressEmitter> ThrottledProgressEmitter<E> {
    /// Creates a throttled emitter with the default 250 ms (4 Hz) interval.
    #[must_use]
    pub fn new(inner: E) -> Self {
        Self::with_interval(inner, DEFAULT_PROGRESS_INTERVAL)
    }

    /// Creates a throttled emitter with an explicit minimum interval between `Running` emits.
    #[must_use]
    pub fn with_interval(inner: E, min_interval: Duration) -> Self {
        Self {
            inner,
            min_interval,
            last_emit: None,
            emitted_count: 0,
            suppressed_count: 0,
        }
    }

    /// Emits `event` using an explicit monotonic timestamp (useful for deterministic tests).
    /// Returns `true` if the event was forwarded to the inner emitter.
    pub fn emit_at(&mut self, event: AnalysisProgress, now: Instant) -> bool {
        let should_emit = if event.stage.is_transition() || event.message.is_some() {
            true
        } else {
            match self.last_emit {
                None => true,
                Some(prev) => now.saturating_duration_since(prev) >= self.min_interval,
            }
        };

        if should_emit {
            self.last_emit = Some(now);
            self.emitted_count = self.emitted_count.saturating_add(1);
            self.inner.emit(event);
            true
        } else {
            self.suppressed_count = self.suppressed_count.saturating_add(1);
            false
        }
    }

    #[must_use]
    pub const fn min_interval(&self) -> Duration {
        self.min_interval
    }

    #[must_use]
    pub const fn emitted_count(&self) -> u64 {
        self.emitted_count
    }

    #[must_use]
    pub const fn suppressed_count(&self) -> u64 {
        self.suppressed_count
    }

    #[must_use]
    pub fn inner(&self) -> &E {
        &self.inner
    }

    #[must_use]
    pub fn inner_mut(&mut self) -> &mut E {
        &mut self.inner
    }

    #[must_use]
    pub fn into_inner(self) -> E {
        self.inner
    }
}

impl<E: ProgressEmitter> ProgressEmitter for ThrottledProgressEmitter<E> {
    fn emit(&mut self, event: AnalysisProgress) {
        let _ = self.emit_at(event, Instant::now());
    }
}
