// SPDX-License-Identifier: GPL-3.0-or-later

//! Strict `shakmaty` validation before sending UCI positions and after receiving PVs.
//!
//! Stockfish 19 exits immediately after printing `info string CRITICAL ERROR`
//! on invalid FENs or illegal move lists (ADR-003). Validating every input and
//! output with `shakmaty` keeps malformed data away from the engine and catches
//! engine protocol faults immediately (Part 4.4).

use shakmaty::{CastlingMode, Chess, Color, EnPassantMode, Position, fen::Fen, uci::UciMove};

use crate::engine::cache_key::{canonical_fen_4field, hash_position_history};
use crate::error::{AppError, AppResult, ErrorCode};

/// Fully validated search position ready to serialize into a UCI `position` command.
#[derive(Debug, Clone)]
pub struct ValidatedPosition {
    /// `None` represents standard `startpos`; `Some` holds a canonical 6-field FEN.
    pub start_fen: Option<String>,
    pub start_pos: Chess,
    pub history_uci: Vec<String>,
    pub current_pos: Chess,
    /// Canonicalized (lowercase, sorted, deduplicated) legal `searchmoves`.
    pub searchmoves: Vec<String>,
    /// Canonical 4-field FEN key with legal en passant square only.
    pub position_key: String,
    pub halfmove_clock: u32,
    pub prior_history_hash: String,
}

impl ValidatedPosition {
    /// Validates `start_fen`, `history_uci`, and `searchmoves` strictly with `shakmaty`.
    pub fn validate(
        start_fen: Option<&str>,
        history_uci: &[String],
        searchmoves: &[String],
    ) -> AppResult<Self> {
        let (canonical_start_fen, start_pos) = match start_fen {
            None => (None, Chess::default()),
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err(AppError::with_default_recovery(
                        ErrorCode::InvalidFen,
                        "FEN string cannot be empty.",
                        None::<String>,
                    ));
                }
                if trimmed.contains(['\n', '\r', '\0']) {
                    return Err(AppError::with_default_recovery(
                        ErrorCode::InvalidFen,
                        "FEN string contains invalid control characters.",
                        None::<String>,
                    ));
                }
                let parsed = Fen::from_ascii(trimmed.as_bytes()).map_err(|err| {
                    AppError::with_default_recovery(
                        ErrorCode::InvalidFen,
                        "FEN string could not be parsed.",
                        Some(format!("fen='{trimmed}': {err}")),
                    )
                })?;
                let pos = parsed
                    .into_position::<Chess>(CastlingMode::Standard)
                    .map_err(|err| {
                        AppError::with_default_recovery(
                            ErrorCode::InvalidFen,
                            "FEN does not represent a legal chess position.",
                            Some(format!("fen='{trimmed}': {err}")),
                        )
                    })?;
                let canonical = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
                (Some(canonical), pos)
            }
        };

        let mut pos = start_pos.clone();
        let mut normalized_history = Vec::with_capacity(history_uci.len());
        let mut prior_keys_since_irreversible: Vec<String> = Vec::new();

        for (idx, raw_move) in history_uci.iter().enumerate() {
            let token = raw_move.trim();
            if token.is_empty() || token.contains(['\n', '\r', '\0', ' ', '\t']) {
                return Err(AppError::invalid_input(
                    format!("Move history entry {idx} is not a valid UCI move token."),
                    Some(format!("token={raw_move:?}")),
                ));
            }
            let uci_move = UciMove::from_ascii(token.as_bytes()).map_err(|err| {
                AppError::invalid_input(
                    format!("Move history entry {idx} ('{token}') is not valid UCI syntax."),
                    Some(err.to_string()),
                )
            })?;
            let legal_move = uci_move.to_move(&pos).map_err(|err| {
                AppError::invalid_input(
                    format!("Move history entry {idx} ('{token}') is illegal in that position."),
                    Some(err.to_string()),
                )
            })?;

            let prev_key = canonical_fen_4field(&pos);
            let prev_castling = pos.castles().castling_rights();
            let is_zeroing = legal_move.is_zeroing();
            pos.play_unchecked(legal_move);
            let castling_changed = pos.castles().castling_rights() != prev_castling;

            if is_zeroing || castling_changed {
                prior_keys_since_irreversible.clear();
            } else {
                prior_keys_since_irreversible.push(prev_key);
            }

            normalized_history.push(legal_move.to_uci(CastlingMode::Standard).to_string());
        }

        let mut normalized_searchmoves = Vec::with_capacity(searchmoves.len());
        for (idx, raw_move) in searchmoves.iter().enumerate() {
            let token = raw_move.trim();
            if token.is_empty() || token.contains(['\n', '\r', '\0', ' ', '\t']) {
                return Err(AppError::invalid_input(
                    format!("searchmoves entry {idx} is not a valid UCI move token."),
                    Some(format!("token={raw_move:?}")),
                ));
            }
            let uci_move = UciMove::from_ascii(token.as_bytes()).map_err(|err| {
                AppError::invalid_input(
                    format!("searchmoves entry {idx} ('{token}') is not valid UCI syntax."),
                    Some(err.to_string()),
                )
            })?;
            let legal_move = uci_move.to_move(&pos).map_err(|err| {
                AppError::invalid_input(
                    format!("searchmoves entry {idx} ('{token}') is illegal in this position."),
                    Some(err.to_string()),
                )
            })?;
            normalized_searchmoves.push(legal_move.to_uci(CastlingMode::Standard).to_string());
        }
        normalized_searchmoves.sort();
        normalized_searchmoves.dedup();

        let position_key = canonical_fen_4field(&pos);
        let halfmove_clock = pos.halfmoves();
        let prior_history_hash = hash_position_history(&prior_keys_since_irreversible);

        Ok(Self {
            start_fen: canonical_start_fen,
            start_pos,
            history_uci: normalized_history,
            current_pos: pos,
            searchmoves: normalized_searchmoves,
            position_key,
            halfmove_clock,
            prior_history_hash,
        })
    }

    #[must_use]
    pub fn side_to_move(&self) -> Color {
        self.current_pos.turn()
    }

    #[must_use]
    pub fn is_terminal(&self) -> bool {
        self.current_pos.is_game_over()
    }

    #[must_use]
    pub fn legal_move_count(&self) -> usize {
        self.current_pos.legal_moves().len()
    }

    /// Expected maximum number of distinct MultiPV lines that can be returned.
    #[must_use]
    pub fn expected_multipv_lines(&self, requested_multipv: u8) -> usize {
        let cap = if self.searchmoves.is_empty() {
            self.legal_move_count()
        } else {
            self.searchmoves.len()
        };
        usize::from(requested_multipv).min(cap)
    }

    /// Serializes the validated UCI `position` command.
    #[must_use]
    pub fn position_command(&self) -> String {
        let mut cmd = match &self.start_fen {
            None => "position startpos".to_string(),
            Some(fen) => format!("position fen {fen}"),
        };
        if !self.history_uci.is_empty() {
            cmd.push_str(" moves ");
            cmd.push_str(&self.history_uci.join(" "));
        }
        cmd
    }
}

/// Validates that every UCI move in a returned PV is strictly legal from `pos`.
pub fn validate_pv_moves(pos: &Chess, pv_uci: &[String]) -> AppResult<()> {
    let mut cursor = pos.clone();
    for (idx, token) in pv_uci.iter().enumerate() {
        let uci_move = UciMove::from_ascii(token.as_bytes()).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::EngineProtocolFault,
                "Engine returned a malformed PV move.",
                Some(format!("ply={idx} move='{token}': {err}")),
            )
        })?;
        let legal_move = uci_move.to_move(&cursor).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::EngineProtocolFault,
                "Engine returned an illegal PV move.",
                Some(format!("ply={idx} move='{token}': {err}")),
            )
        })?;
        cursor.play_unchecked(legal_move);
    }
    Ok(())
}

/// Validates that a non-`(none)` `bestmove` token is legal in `pos` (and inside
/// `searchmoves` when restricted).
pub fn validate_bestmove(
    pos: &Chess,
    bestmove: Option<&str>,
    allowed_searchmoves: &[String],
) -> AppResult<()> {
    let Some(token) = bestmove else {
        return Ok(());
    };
    let uci_move = UciMove::from_ascii(token.as_bytes()).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::EngineProtocolFault,
            "Engine returned a malformed bestmove.",
            Some(format!("bestmove='{token}': {err}")),
        )
    })?;
    let legal_move = uci_move.to_move(pos).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::EngineProtocolFault,
            "Engine returned an illegal bestmove.",
            Some(format!("bestmove='{token}': {err}")),
        )
    })?;
    if !allowed_searchmoves.is_empty() {
        let canonical = legal_move.to_uci(CastlingMode::Standard).to_string();
        if !allowed_searchmoves.iter().any(|m| m == &canonical) {
            return Err(AppError::with_default_recovery(
                ErrorCode::EngineProtocolFault,
                "Engine returned a bestmove outside the requested searchmoves.",
                Some(format!("bestmove='{canonical}'")),
            ));
        }
    }
    Ok(())
}
