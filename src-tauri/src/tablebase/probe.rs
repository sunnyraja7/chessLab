// SPDX-License-Identifier: GPL-3.0-or-later

//! Safe Syzygy WDL/DTZ probing with 50-move rule honesty and castling/range guards.

use std::cmp::Reverse;
use std::fmt;

use serde::{Deserialize, Serialize};
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Position};
use shakmaty_syzygy::{
    AmbiguousWdl, Dtz, Material, MaybeRounded, Metric, ProbeError, SyzygyError, Tablebase, Wdl,
};
use ts_rs::TS;

use crate::error::{AppError, ErrorCode};
use crate::tablebase::EvaluationSource;

/// 5-valued Syzygy WDL evaluation accounting for the 50-move drawing rule.
///
/// Numeric discriminants match both `shakmaty_syzygy::Wdl` and
/// `crate::motifs::MotifEvidence::{tb_wdl_before, tb_wdl_after}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[repr(i8)]
pub enum TablebaseWdl {
    Loss = -2,
    BlessedLoss = -1,
    Draw = 0,
    CursedWin = 1,
    Win = 2,
}

impl TablebaseWdl {
    /// Converts from `shakmaty_syzygy::Wdl`.
    #[must_use]
    pub const fn from_syzygy(wdl: Wdl) -> Self {
        match wdl {
            Wdl::Loss => Self::Loss,
            Wdl::BlessedLoss => Self::BlessedLoss,
            Wdl::Draw => Self::Draw,
            Wdl::CursedWin => Self::CursedWin,
            Wdl::Win => Self::Win,
        }
    }

    /// Converts to `shakmaty_syzygy::Wdl`.
    #[must_use]
    pub const fn to_syzygy(self) -> Wdl {
        match self {
            Self::Loss => Wdl::Loss,
            Self::BlessedLoss => Wdl::BlessedLoss,
            Self::Draw => Wdl::Draw,
            Self::CursedWin => Wdl::CursedWin,
            Self::Win => Wdl::Win,
        }
    }

    /// Converts from the `-2..=2` integer representation stored in motif evidence.
    #[must_use]
    pub const fn from_i8(value: i8) -> Option<Self> {
        match value {
            -2 => Some(Self::Loss),
            -1 => Some(Self::BlessedLoss),
            0 => Some(Self::Draw),
            1 => Some(Self::CursedWin),
            2 => Some(Self::Win),
            _ => None,
        }
    }

    /// Returns the `-2..=2` integer representation (`Loss=-2 .. Win=2`).
    #[must_use]
    pub const fn as_i8(self) -> i8 {
        self as i8
    }

    /// Negates perspective from mover to opponent (and vice versa).
    #[must_use]
    pub const fn negate(self) -> Self {
        match self {
            Self::Loss => Self::Win,
            Self::BlessedLoss => Self::CursedWin,
            Self::Draw => Self::Draw,
            Self::CursedWin => Self::BlessedLoss,
            Self::Win => Self::Loss,
        }
    }

    /// Plain human-readable WDL label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Win => "Win",
            Self::CursedWin => "Cursed win (50-move draw)",
            Self::Draw => "Draw",
            Self::BlessedLoss => "Blessed loss (50-move draw)",
            Self::Loss => "Loss",
        }
    }

    /// Returns `true` when the theoretical result is overridden by the 50-move rule.
    #[must_use]
    pub const fn is_fifty_move_rule_draw(self) -> bool {
        matches!(self, Self::CursedWin | Self::BlessedLoss)
    }
}

impl fmt::Display for TablebaseWdl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Serializable DTZ₅₀′′ value preserving rounding status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct DtzInfo {
    /// Distance in plies to the next capture, pawn move, or checkmate.
    /// Positive = side to move winning; negative = losing; `0` = draw.
    pub plies: i32,
    /// `true` when `shakmaty-syzygy` reports DTZ may be off by 1 ply due to rounding.
    pub rounded: bool,
}

impl DtzInfo {
    /// Constructs [`DtzInfo`] from `shakmaty_syzygy::MaybeRounded<Dtz>`.
    #[must_use]
    pub fn from_maybe_rounded(value: MaybeRounded<Dtz>) -> Self {
        match value {
            MaybeRounded::Precise(dtz) => Self {
                plies: dtz.0,
                rounded: false,
            },
            MaybeRounded::Rounded(dtz) => Self {
                plies: dtz.0,
                rounded: true,
            },
        }
    }

    /// Returns the unsigned distance in plies (saturating safely for `i32::MIN`).
    #[must_use]
    pub const fn abs_plies(self) -> u32 {
        self.plies.unsigned_abs()
    }
}

impl fmt::Display for DtzInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rounded {
            write!(f, "DTZ {:+} plies (rounded)", self.plies)
        } else {
            write!(f, "DTZ {:+} plies", self.plies)
        }
    }
}

/// Produces an honest 50-move rule explanation for cursed wins, blessed losses, or DTZ rounding.
#[must_use]
pub fn explain_fifty_move_rule(
    wdl: TablebaseWdl,
    dtz: Option<DtzInfo>,
    halfmove_clock: u32,
    ambiguous: bool,
) -> Option<String> {
    let remaining = 100u32.saturating_sub(halfmove_clock);
    match wdl {
        TablebaseWdl::CursedWin => {
            let detail = match dtz {
                Some(info) if info.rounded => format!(
                    "DTZ is {:+} plies (rounded) with {remaining} halfmove(s) left before a 50-move claim.",
                    info.plies
                ),
                Some(info) => format!(
                    "DTZ is {:+} plies with {remaining} halfmove(s) left before a 50-move claim.",
                    info.plies
                ),
                None => format!(
                    "DTZ is unavailable, so the exact distance is unknown ({remaining} halfmove(s) left on the 50-move clock)."
                ),
            };
            Some(format!(
                "Cursed win: theoretically winning, but drawn under the 50-move rule against best defence. {detail}"
            ))
        }
        TablebaseWdl::BlessedLoss => {
            let detail = match dtz {
                Some(info) if info.rounded => format!(
                    "DTZ is {:+} plies (rounded) with {remaining} halfmove(s) left before a 50-move claim.",
                    info.plies
                ),
                Some(info) => format!(
                    "DTZ is {:+} plies with {remaining} halfmove(s) left before a 50-move claim.",
                    info.plies
                ),
                None => format!(
                    "DTZ is unavailable, so the exact distance is unknown ({remaining} halfmove(s) left on the 50-move clock)."
                ),
            };
            Some(format!(
                "Blessed loss: theoretically losing, but can be saved as a draw under the 50-move rule with accurate defence. {detail}"
            ))
        }
        TablebaseWdl::Win if ambiguous => Some(format!(
            "Winning position, but DTZ rounding leaves it ambiguous whether a zeroing move or mate arrives within the remaining {remaining} halfmove(s) of the 50-move rule."
        )),
        TablebaseWdl::Loss if ambiguous => Some(format!(
            "Losing position, but DTZ rounding leaves it ambiguous whether best defence can reach the remaining {remaining} halfmove(s) for a 50-move draw."
        )),
        TablebaseWdl::Win | TablebaseWdl::Loss | TablebaseWdl::Draw => None,
    }
}

/// Resolves WDL accounting for `halfmove_clock` and DTZ rounding via `AmbiguousWdl`.
///
/// Returns `(effective_wdl, fifty_move_ambiguous, explanation)`.
#[must_use]
pub fn resolve_wdl_with_fifty_move_rule(
    wdl_after_zeroing: Wdl,
    dtz: Option<MaybeRounded<Dtz>>,
    halfmove_clock: u32,
) -> (TablebaseWdl, bool, Option<String>) {
    let Some(maybe_dtz) = dtz else {
        let wdl = TablebaseWdl::from_syzygy(wdl_after_zeroing);
        let explanation = explain_fifty_move_rule(wdl, None, halfmove_clock, false);
        return (wdl, false, explanation);
    };

    let info = DtzInfo::from_maybe_rounded(maybe_dtz);
    let ambiguous_wdl = AmbiguousWdl::from_dtz_and_halfmoves(maybe_dtz, halfmove_clock);
    let ambiguous = ambiguous_wdl.is_ambiguous();
    let effective = TablebaseWdl::from_syzygy(ambiguous_wdl.after_zeroing());
    let explanation = explain_fifty_move_rule(effective, Some(info), halfmove_clock, ambiguous);
    (effective, ambiguous, explanation)
}

/// Exact Syzygy probe result for a single legal position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TablebaseProbeResult {
    pub source: EvaluationSource,
    pub source_label: String,
    pub piece_count: usize,
    pub material: String,
    pub wdl: TablebaseWdl,
    pub wdl_after_zeroing: TablebaseWdl,
    pub wdl_label: String,
    pub dtz: Option<DtzInfo>,
    /// `true` when WDL succeeded but DTZ could not be determined (for example missing `.rtbz`).
    pub wdl_only: bool,
    /// `true` when DTZ rounding makes the 50-move boundary ambiguous at the current halfmove clock.
    pub fifty_move_ambiguous: bool,
    pub halfmove_clock: u32,
    pub explanation: Option<String>,
    pub note: Option<String>,
}

/// Outcome of calling [`probe_position`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TablebaseProbeOutcome {
    Found(TablebaseProbeResult),
    SkippedCastlingRights {
        source: EvaluationSource,
        source_label: String,
        reason: String,
    },
    OutOfRange {
        source: EvaluationSource,
        source_label: String,
        piece_count: usize,
        max_pieces: usize,
        reason: String,
    },
    MissingTable {
        source: EvaluationSource,
        source_label: String,
        metric: String,
        material: String,
        reason: String,
    },
    Error {
        source: EvaluationSource,
        source_label: String,
        error: AppError,
    },
}

impl TablebaseProbeOutcome {
    /// Returns [`EvaluationSource::TablebaseExact`] only for [`Self::Found`].
    #[must_use]
    pub const fn source(&self) -> EvaluationSource {
        match self {
            Self::Found(_) => EvaluationSource::TablebaseExact,
            Self::SkippedCastlingRights { .. }
            | Self::OutOfRange { .. }
            | Self::MissingTable { .. }
            | Self::Error { .. } => EvaluationSource::EngineEstimate,
        }
    }

    /// Returns `"Tablebase (exact)"` for hits and `"Engine estimate"` otherwise.
    #[must_use]
    pub const fn source_label(&self) -> &'static str {
        self.source().label()
    }

    /// Returns the probe payload when exact tablebase data was found.
    #[must_use]
    pub const fn found(&self) -> Option<&TablebaseProbeResult> {
        match self {
            Self::Found(result) => Some(result),
            _ => None,
        }
    }

    /// Returns the `-2..=2` WDL value for downstream motif/phase consumers when available.
    #[must_use]
    pub fn wdl_i8(&self) -> Option<i8> {
        self.found().map(|result| result.wdl.as_i8())
    }
}

/// One legal move ranked by exact WDL and DTZ from the side to move's perspective.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TablebaseMoveCandidate {
    pub uci: String,
    pub san: String,
    pub wdl: TablebaseWdl,
    pub wdl_label: String,
    pub dtz: DtzInfo,
    pub zeroing: bool,
    pub immediate_mate: bool,
    pub explanation: Option<String>,
}

/// Outcome of calling [`probe_best_moves`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum TablebaseBestMovesOutcome {
    Found {
        source: EvaluationSource,
        source_label: String,
        moves: Vec<TablebaseMoveCandidate>,
    },
    DtzUnavailable {
        source: EvaluationSource,
        source_label: String,
        wdl_only: bool,
        reason: String,
    },
    SkippedCastlingRights {
        source: EvaluationSource,
        source_label: String,
        reason: String,
    },
    OutOfRange {
        source: EvaluationSource,
        source_label: String,
        piece_count: usize,
        max_pieces: usize,
        reason: String,
    },
    MissingTable {
        source: EvaluationSource,
        source_label: String,
        metric: String,
        material: String,
        reason: String,
    },
    Error {
        source: EvaluationSource,
        source_label: String,
        error: AppError,
    },
}

/// Probes a position with `shakmaty-syzygy` under strict Part 3.8 F6 guards.
///
/// - Positions with any castling rights are **never** probed (`SkippedCastlingRights`).
/// - Positions exceeding `tb.max_pieces()` are **never** probed (`OutOfRange`).
/// - Missing DTZ files return `Found` with `wdl_only: true`, `dtz: None`, and an honest note.
#[must_use]
pub fn probe_position(tb: &Tablebase<Chess>, pos: &Chess) -> TablebaseProbeOutcome {
    if pos.castles().any() {
        return TablebaseProbeOutcome::SkippedCastlingRights {
            source: EvaluationSource::EngineEstimate,
            source_label: EvaluationSource::EngineEstimate.label().to_string(),
            reason: "Syzygy tablebases do not contain positions with castling rights.".to_string(),
        };
    }

    let piece_count = pos.board().occupied().count();
    let max_pieces = tb.max_pieces();
    if piece_count > max_pieces {
        return TablebaseProbeOutcome::OutOfRange {
            source: EvaluationSource::EngineEstimate,
            source_label: EvaluationSource::EngineEstimate.label().to_string(),
            piece_count,
            max_pieces,
            reason: if max_pieces == 0 {
                "No Syzygy tablebases are loaded.".to_string()
            } else {
                format!(
                    "Position has {piece_count} pieces, exceeding loaded {max_pieces}-piece Syzygy tables."
                )
            },
        };
    }

    let material = Material::from_board(pos.board()).to_string();
    let raw_wdl = match tb.probe_wdl_after_zeroing(pos) {
        Ok(wdl) => wdl,
        Err(err) => return map_probe_error(err, piece_count, max_pieces),
    };

    let wdl_after_zeroing = TablebaseWdl::from_syzygy(raw_wdl);
    let halfmove_clock = pos.halfmoves();

    let (maybe_dtz, wdl_only, note) = match tb.probe_dtz(pos) {
        Ok(dtz) => (Some(dtz), false, None),
        Err(SyzygyError::MissingTable { metric, material }) => {
            let note = if metric == Metric::Dtz {
                format!(
                    "DTZ table missing for {material}; only WDL (assuming a fresh 50-move clock) is known."
                )
            } else {
                format!(
                    "Required {metric} table {material} is missing for DTZ lookup; only WDL (assuming a fresh 50-move clock) is known."
                )
            };
            (None, true, Some(note))
        }
        Err(SyzygyError::Castling) => {
            return TablebaseProbeOutcome::SkippedCastlingRights {
                source: EvaluationSource::EngineEstimate,
                source_label: EvaluationSource::EngineEstimate.label().to_string(),
                reason: "Syzygy tablebases do not contain positions with castling rights."
                    .to_string(),
            };
        }
        Err(SyzygyError::TooManyPieces) => {
            return TablebaseProbeOutcome::OutOfRange {
                source: EvaluationSource::EngineEstimate,
                source_label: EvaluationSource::EngineEstimate.label().to_string(),
                piece_count,
                max_pieces,
                reason: format!(
                    "Position has {piece_count} pieces, exceeding loaded {max_pieces}-piece Syzygy tables."
                ),
            };
        }
        Err(SyzygyError::ProbeFailed {
            metric,
            material,
            error,
        }) => {
            return TablebaseProbeOutcome::Error {
                source: EvaluationSource::EngineEstimate,
                source_label: EvaluationSource::EngineEstimate.label().to_string(),
                error: probe_failed_app_error(metric, &material, &error),
            };
        }
    };

    let (wdl, fifty_move_ambiguous, explanation) =
        resolve_wdl_with_fifty_move_rule(raw_wdl, maybe_dtz, halfmove_clock);
    let dtz = maybe_dtz.map(DtzInfo::from_maybe_rounded);

    TablebaseProbeOutcome::Found(TablebaseProbeResult {
        source: EvaluationSource::TablebaseExact,
        source_label: EvaluationSource::TablebaseExact.label().to_string(),
        piece_count,
        material,
        wdl,
        wdl_after_zeroing,
        wdl_label: wdl.label().to_string(),
        dtz,
        wdl_only,
        fifty_move_ambiguous,
        halfmove_clock,
        explanation,
        note,
    })
}

/// Probes and ranks all legal moves using exact WDL and DTZ when DTZ tables are available.
///
/// Follows the same strict castling-rights and `max_pieces` refusals as [`probe_position`].
/// If any required DTZ table is missing, returns [`TablebaseBestMovesOutcome::DtzUnavailable`]
/// rather than guessing move rankings.
#[must_use]
pub fn probe_best_moves(tb: &Tablebase<Chess>, pos: &Chess) -> TablebaseBestMovesOutcome {
    if pos.castles().any() {
        return TablebaseBestMovesOutcome::SkippedCastlingRights {
            source: EvaluationSource::EngineEstimate,
            source_label: EvaluationSource::EngineEstimate.label().to_string(),
            reason: "Syzygy tablebases do not contain positions with castling rights.".to_string(),
        };
    }

    let piece_count = pos.board().occupied().count();
    let max_pieces = tb.max_pieces();
    if piece_count > max_pieces {
        return TablebaseBestMovesOutcome::OutOfRange {
            source: EvaluationSource::EngineEstimate,
            source_label: EvaluationSource::EngineEstimate.label().to_string(),
            piece_count,
            max_pieces,
            reason: if max_pieces == 0 {
                "No Syzygy tablebases are loaded.".to_string()
            } else {
                format!(
                    "Position has {piece_count} pieces, exceeding loaded {max_pieces}-piece Syzygy tables."
                )
            },
        };
    }

    let legals = pos.legal_moves();
    let mut candidates = Vec::with_capacity(legals.len());

    for mv in legals {
        let mut after = pos.clone();
        after.play_unchecked(mv);
        let uci = UciMove::from_move(mv, CastlingMode::Standard).to_string();
        let san = SanPlus::from_move(pos.clone(), mv).to_string();
        let zeroing = mv.is_zeroing();

        if after.is_checkmate() {
            let wdl = TablebaseWdl::Win;
            candidates.push(TablebaseMoveCandidate {
                uci,
                san,
                wdl,
                wdl_label: wdl.label().to_string(),
                dtz: DtzInfo {
                    plies: 1,
                    rounded: false,
                },
                zeroing,
                immediate_mate: true,
                explanation: None,
            });
            continue;
        }

        if after.is_stalemate() {
            let wdl = TablebaseWdl::Draw;
            candidates.push(TablebaseMoveCandidate {
                uci,
                san,
                wdl,
                wdl_label: wdl.label().to_string(),
                dtz: DtzInfo {
                    plies: 0,
                    rounded: false,
                },
                zeroing,
                immediate_mate: false,
                explanation: None,
            });
            continue;
        }

        let opp_wdl = match tb.probe_wdl_after_zeroing(&after) {
            Ok(wdl) => wdl,
            Err(SyzygyError::MissingTable { metric, material }) => {
                return TablebaseBestMovesOutcome::MissingTable {
                    source: EvaluationSource::EngineEstimate,
                    source_label: EvaluationSource::EngineEstimate.label().to_string(),
                    metric: metric.to_string(),
                    material: material.to_string(),
                    reason: format!("Required {metric} table {material} is missing."),
                };
            }
            Err(SyzygyError::Castling) => {
                return TablebaseBestMovesOutcome::SkippedCastlingRights {
                    source: EvaluationSource::EngineEstimate,
                    source_label: EvaluationSource::EngineEstimate.label().to_string(),
                    reason: "Syzygy tablebases do not contain positions with castling rights."
                        .to_string(),
                };
            }
            Err(SyzygyError::TooManyPieces) => {
                return TablebaseBestMovesOutcome::OutOfRange {
                    source: EvaluationSource::EngineEstimate,
                    source_label: EvaluationSource::EngineEstimate.label().to_string(),
                    piece_count,
                    max_pieces,
                    reason: format!(
                        "Position has {piece_count} pieces, exceeding loaded {max_pieces}-piece Syzygy tables."
                    ),
                };
            }
            Err(SyzygyError::ProbeFailed {
                metric,
                material,
                error,
            }) => {
                return TablebaseBestMovesOutcome::Error {
                    source: EvaluationSource::EngineEstimate,
                    source_label: EvaluationSource::EngineEstimate.label().to_string(),
                    error: probe_failed_app_error(metric, &material, &error),
                };
            }
        };

        let opp_dtz = match tb.probe_dtz(&after) {
            Ok(dtz) => dtz,
            Err(SyzygyError::MissingTable { metric, material }) => {
                return TablebaseBestMovesOutcome::DtzUnavailable {
                    source: EvaluationSource::EngineEstimate,
                    source_label: EvaluationSource::EngineEstimate.label().to_string(),
                    wdl_only: true,
                    reason: format!(
                        "DTZ ranking unavailable because {metric} table {material} is missing; only WDL is known."
                    ),
                };
            }
            Err(SyzygyError::Castling) => {
                return TablebaseBestMovesOutcome::SkippedCastlingRights {
                    source: EvaluationSource::EngineEstimate,
                    source_label: EvaluationSource::EngineEstimate.label().to_string(),
                    reason: "Syzygy tablebases do not contain positions with castling rights."
                        .to_string(),
                };
            }
            Err(SyzygyError::TooManyPieces) => {
                return TablebaseBestMovesOutcome::OutOfRange {
                    source: EvaluationSource::EngineEstimate,
                    source_label: EvaluationSource::EngineEstimate.label().to_string(),
                    piece_count,
                    max_pieces,
                    reason: format!(
                        "Position has {piece_count} pieces, exceeding loaded {max_pieces}-piece Syzygy tables."
                    ),
                };
            }
            Err(SyzygyError::ProbeFailed {
                metric,
                material,
                error,
            }) => {
                return TablebaseBestMovesOutcome::Error {
                    source: EvaluationSource::EngineEstimate,
                    source_label: EvaluationSource::EngineEstimate.label().to_string(),
                    error: probe_failed_app_error(metric, &material, &error),
                };
            }
        };

        let mover_dtz = DtzInfo::from_maybe_rounded(-opp_dtz);
        let (mover_wdl, _ambiguous, explanation) =
            resolve_wdl_with_fifty_move_rule(-opp_wdl, Some(-opp_dtz), after.halfmoves());

        candidates.push(TablebaseMoveCandidate {
            uci,
            san,
            wdl: mover_wdl,
            wdl_label: mover_wdl.label().to_string(),
            dtz: mover_dtz,
            zeroing,
            immediate_mate: false,
            explanation,
        });
    }

    candidates.sort_by_key(|cand| {
        let zeroing_rank = if cand.wdl > TablebaseWdl::Draw {
            !cand.zeroing
        } else {
            cand.zeroing
        };
        (
            Reverse(cand.wdl),
            Reverse(cand.immediate_mate),
            zeroing_rank,
            cand.dtz.plies,
            cand.uci.clone(),
        )
    });

    TablebaseBestMovesOutcome::Found {
        source: EvaluationSource::TablebaseExact,
        source_label: EvaluationSource::TablebaseExact.label().to_string(),
        moves: candidates,
    }
}

fn map_probe_error(
    err: SyzygyError,
    piece_count: usize,
    max_pieces: usize,
) -> TablebaseProbeOutcome {
    match err {
        SyzygyError::Castling => TablebaseProbeOutcome::SkippedCastlingRights {
            source: EvaluationSource::EngineEstimate,
            source_label: EvaluationSource::EngineEstimate.label().to_string(),
            reason: "Syzygy tablebases do not contain positions with castling rights.".to_string(),
        },
        SyzygyError::TooManyPieces => TablebaseProbeOutcome::OutOfRange {
            source: EvaluationSource::EngineEstimate,
            source_label: EvaluationSource::EngineEstimate.label().to_string(),
            piece_count,
            max_pieces,
            reason: format!(
                "Position has {piece_count} pieces, exceeding loaded {max_pieces}-piece Syzygy tables."
            ),
        },
        SyzygyError::MissingTable { metric, material } => TablebaseProbeOutcome::MissingTable {
            source: EvaluationSource::EngineEstimate,
            source_label: EvaluationSource::EngineEstimate.label().to_string(),
            metric: metric.to_string(),
            material: material.to_string(),
            reason: format!("Required {metric} table {material} is missing."),
        },
        SyzygyError::ProbeFailed {
            metric,
            material,
            error,
        } => TablebaseProbeOutcome::Error {
            source: EvaluationSource::EngineEstimate,
            source_label: EvaluationSource::EngineEstimate.label().to_string(),
            error: probe_failed_app_error(metric, &material, &error),
        },
    }
}

fn probe_failed_app_error(metric: Metric, material: &Material, error: &ProbeError) -> AppError {
    let ext = match metric {
        Metric::Wdl => crate::tablebase::WDL_EXTENSION,
        Metric::Dtz => crate::tablebase::DTZ_EXTENSION,
    };
    let detail = match error {
        ProbeError::Read { error } => format!("I/O error reading table file: {error}"),
        ProbeError::Magic { magic } => format!("invalid magic header bytes: {magic:02x?}"),
        ProbeError::CorruptedTable { .. } => "corrupted Syzygy table data".to_string(),
    };
    AppError::with_default_recovery(
        ErrorCode::TablebaseInvalid,
        format!("Tablebase disabled while probing {material}.{ext} ({metric})."),
        Some(detail),
    )
}
