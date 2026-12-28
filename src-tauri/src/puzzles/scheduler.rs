// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact SM-2 variant spaced-repetition scheduler (`docs/SPEC.md` Part 10).
//!
//! Rules:
//! - New puzzles are due today (`ease = 2.5`, `interval_days = 0`, `repetitions = 0`, `lapses = 0`).
//! - Fail (wrong first move or "Show solution"): `interval_days = 0` (repeat this session
//!   and due tomorrow), `repetitions = 0`, `lapses += 1`, `ease = max(1.3, ease - 0.2)`.
//! - Success with hint: `interval_days = max(1, round(interval * 1.2))`.
//! - Clean success: intervals `1`, `3`, then `round(interval * ease)`;
//!   `ease = min(2.8, ease + 0.05)`.
//! - Queue order: overdue (most lapses first) -> due -> new (default 10/day).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::date::IsoDate;

/// Default starting SM-2 ease factor.
pub const DEFAULT_EASE: f64 = 2.5;

/// Minimum allowed SM-2 ease factor (Part 10).
pub const MIN_EASE: f64 = 1.3;

/// Maximum allowed SM-2 ease factor (Part 10).
pub const MAX_EASE: f64 = 2.8;

/// Ease decrement on a failed attempt (Part 10).
pub const FAIL_EASE_DELTA: f64 = 0.2;

/// Ease increment on a clean solve (Part 10).
pub const CLEAN_EASE_DELTA: f64 = 0.05;

/// Default maximum number of new puzzles queued per day (Part 10).
pub const DEFAULT_DAILY_NEW_LIMIT: usize = 10;

/// Stored SM-2 scheduling state for a puzzle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Sm2State {
    pub ease: f64,
    pub interval_days: u32,
    pub repetitions: u32,
    pub lapses: u32,
    /// `YYYY-MM-DD` due date, or `None` for a newly created puzzle (due today).
    pub due_date: Option<String>,
}

impl Default for Sm2State {
    fn default() -> Self {
        Self {
            ease: DEFAULT_EASE,
            interval_days: 0,
            repetitions: 0,
            lapses: 0,
            due_date: None,
        }
    }
}

/// Effective outcome of an interactive puzzle attempt under Part 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AttemptOutcome {
    /// Failed attempt (wrong move on first try or "Show solution").
    Fail,
    /// Solved with a hint.
    HintSuccess,
    /// Solved cleanly without a hint or wrong first move.
    CleanSuccess,
}

impl AttemptOutcome {
    /// Classifies raw interactive attempt flags (`showed_solution` always counts as fail).
    #[must_use]
    pub const fn from_flags(solved: bool, used_hint: bool, showed_solution: bool) -> Self {
        if showed_solution || !solved {
            Self::Fail
        } else if used_hint {
            Self::HintSuccess
        } else {
            Self::CleanSuccess
        }
    }
}

/// Resulting SM-2 update produced by [`apply_sm2`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sm2Update {
    pub next_state: Sm2State,
    /// `true` on fail so the UI repeats this puzzle in the current session.
    pub repeat_this_session: bool,
}

/// Queue priority bucket under Part 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum QueueBucket {
    Overdue,
    Due,
    New,
}

/// Lightweight scheduling metadata used by [`order_queue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueCandidate {
    pub id: i64,
    pub due_date: Option<String>,
    pub repetitions: u32,
    pub lapses: u32,
    pub interval_days: u32,
    pub attempt_count: u64,
    pub created_at: String,
}

/// An ordered entry emitted by [`order_queue`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderedQueueEntry {
    pub puzzle_id: i64,
    pub bucket: QueueBucket,
}

/// Advances `state` according to CHESSLAB's exact SM-2 variant (`docs/SPEC.md` Part 10).
#[must_use]
pub fn apply_sm2(state: &Sm2State, outcome: AttemptOutcome, today: IsoDate) -> Sm2Update {
    let clamped_ease = if state.ease.is_finite() {
        state.ease.clamp(MIN_EASE, MAX_EASE)
    } else {
        DEFAULT_EASE
    };

    match outcome {
        AttemptOutcome::Fail => {
            let next_ease = (clamped_ease - FAIL_EASE_DELTA).max(MIN_EASE);
            let due_tomorrow = today.add_days(1).to_iso_string();
            Sm2Update {
                next_state: Sm2State {
                    ease: next_ease,
                    interval_days: 0,
                    repetitions: 0,
                    lapses: state.lapses.saturating_add(1),
                    due_date: Some(due_tomorrow),
                },
                repeat_this_session: true,
            }
        }
        AttemptOutcome::HintSuccess => {
            let raw = (f64::from(state.interval_days) * 1.2).round();
            let next_interval = raw.max(1.0) as u32;
            let next_due = today.add_days(i64::from(next_interval)).to_iso_string();
            Sm2Update {
                next_state: Sm2State {
                    ease: clamped_ease,
                    interval_days: next_interval,
                    repetitions: state.repetitions,
                    lapses: state.lapses,
                    due_date: Some(next_due),
                },
                repeat_this_session: false,
            }
        }
        AttemptOutcome::CleanSuccess => {
            let next_interval = match state.repetitions {
                0 => 1,
                1 => 3,
                _ => {
                    let raw = (f64::from(state.interval_days) * clamped_ease).round();
                    raw.max(1.0) as u32
                }
            };
            let next_ease = (clamped_ease + CLEAN_EASE_DELTA).min(MAX_EASE);
            let next_due = today.add_days(i64::from(next_interval)).to_iso_string();
            Sm2Update {
                next_state: Sm2State {
                    ease: next_ease,
                    interval_days: next_interval,
                    repetitions: state.repetitions.saturating_add(1),
                    lapses: state.lapses,
                    due_date: Some(next_due),
                },
                repeat_this_session: false,
            }
        }
    }
}

/// Orders active puzzle candidates into today's training queue (Part 10):
/// 1. Overdue (`due_date < today`), most lapses first, then oldest due date.
/// 2. Due (`due_date == today` and already attempted), most lapses first.
/// 3. New (`due_date IS NULL` or unattempted with `due_date == today`), capped at `new_limit`.
///
/// Puzzles with `due_date > today` are excluded.
#[must_use]
pub fn order_queue(
    candidates: &[QueueCandidate],
    today: IsoDate,
    new_limit: usize,
) -> Vec<OrderedQueueEntry> {
    let mut overdue: Vec<&QueueCandidate> = Vec::new();
    let mut due: Vec<&QueueCandidate> = Vec::new();
    let mut new_items: Vec<&QueueCandidate> = Vec::new();

    for item in candidates {
        let Some(ref raw_due) = item.due_date else {
            new_items.push(item);
            continue;
        };
        let Ok(due_date) = IsoDate::parse(raw_due) else {
            // Treat malformed/empty due_date safely as new (due today).
            new_items.push(item);
            continue;
        };

        let is_unseen = item.attempt_count == 0
            && item.repetitions == 0
            && item.lapses == 0
            && item.interval_days == 0;

        if due_date < today {
            overdue.push(item);
        } else if due_date == today {
            if is_unseen {
                new_items.push(item);
            } else {
                due.push(item);
            }
        }
        // due_date > today -> scheduled in the future, skip today.
    }

    overdue.sort_by(|a, b| {
        b.lapses
            .cmp(&a.lapses)
            .then_with(|| a.due_date.cmp(&b.due_date))
            .then_with(|| a.id.cmp(&b.id))
    });
    due.sort_by(|a, b| {
        b.lapses
            .cmp(&a.lapses)
            .then_with(|| a.created_at.cmp(&b.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    new_items.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut out = Vec::with_capacity(overdue.len() + due.len() + new_items.len().min(new_limit));
    for item in overdue {
        out.push(OrderedQueueEntry {
            puzzle_id: item.id,
            bucket: QueueBucket::Overdue,
        });
    }
    for item in due {
        out.push(OrderedQueueEntry {
            puzzle_id: item.id,
            bucket: QueueBucket::Due,
        });
    }
    for item in new_items.into_iter().take(new_limit) {
        out.push(OrderedQueueEntry {
            puzzle_id: item.id,
            bucket: QueueBucket::New,
        });
    }
    out
}
