// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic SHA-256 engine evaluation cache keys (`docs/SPEC.md` Part 4.8).

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shakmaty::{Chess, EnPassantMode, fen::Fen};

use crate::engine::config::AnalysisProfile;

const CACHE_KEY_DOMAIN: &[u8] = b"chesslab-engine-cache-v1\0";
const HISTORY_HASH_DOMAIN: &[u8] = b"chesslab-pos-history-v1\0";

/// Returns the canonical 4-field FEN key (pieces, side, castling, legal EP square).
#[must_use]
pub fn canonical_fen_4field(pos: &Chess) -> String {
    let fen = Fen::from_position(pos, EnPassantMode::Legal).to_string();
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
}

/// Computes the deterministic SHA-256 hash over prior 4-field position keys
/// since the last irreversible move (pawn move, capture, or castling-rights change).
#[must_use]
pub fn hash_position_history(prior_position_keys: &[String]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(HISTORY_HASH_DOMAIN);
    let count = u64::try_from(prior_position_keys.len()).unwrap_or(u64::MAX);
    hasher.update(count.to_be_bytes());
    for key in prior_position_keys {
        update_len_prefixed(&mut hasher, key.as_bytes());
    }
    digest_to_hex(hasher.finalize())
}

/// Canonical inputs hashed into an `engine_evals.cache_key` (Part 4.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheKeyInput {
    pub canonical_fen_4field: String,
    pub halfmove_clock: u32,
    pub prior_history_hash: String,
    pub engine_name: String,
    pub engine_version: String,
    pub binary_sha256: String,
    pub limit_type: String,
    pub limit_value: u64,
    pub multipv: u8,
    pub searchmoves: Vec<String>,
    pub tb_set: Option<String>,
}

impl CacheKeyInput {
    /// Builds a cache key input using canonicalized searchmoves (sorted and deduplicated).
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        canonical_fen_4field: impl Into<String>,
        halfmove_clock: u32,
        prior_history_hash: impl Into<String>,
        engine_name: impl Into<String>,
        engine_version: impl Into<String>,
        binary_sha256: impl Into<String>,
        profile: AnalysisProfile,
        searchmoves: &[String],
        tb_set: Option<&str>,
    ) -> Self {
        let mut normalized_moves: Vec<String> = searchmoves
            .iter()
            .map(|m| m.trim().to_ascii_lowercase())
            .filter(|m| !m.is_empty())
            .collect();
        normalized_moves.sort();
        normalized_moves.dedup();

        let limit = profile.limit();
        Self {
            canonical_fen_4field: canonical_fen_4field.into(),
            halfmove_clock,
            prior_history_hash: prior_history_hash.into(),
            engine_name: engine_name.into(),
            engine_version: engine_version.into(),
            binary_sha256: binary_sha256.into().to_ascii_lowercase(),
            limit_type: limit.limit_type_str().to_string(),
            limit_value: limit.limit_value(),
            multipv: profile.multipv(),
            searchmoves: normalized_moves,
            tb_set: tb_set.map(ToOwned::to_owned),
        }
    }
}

/// Computes the deterministic SHA-256 hex digest for `input`.
///
/// Uses domain separation and big-endian length prefixes for every field so no
/// delimiter collision is possible. `searchmoves` are sorted and deduplicated
/// regardless of input order so equivalent move subsets hit the same key.
#[must_use]
pub fn compute_cache_key(input: &CacheKeyInput) -> String {
    let mut normalized_moves: Vec<String> = input
        .searchmoves
        .iter()
        .map(|m| m.trim().to_ascii_lowercase())
        .filter(|m| !m.is_empty())
        .collect();
    normalized_moves.sort();
    normalized_moves.dedup();

    let mut hasher = Sha256::new();
    hasher.update(CACHE_KEY_DOMAIN);
    update_len_prefixed(&mut hasher, input.canonical_fen_4field.as_bytes());
    hasher.update(input.halfmove_clock.to_be_bytes());
    update_len_prefixed(&mut hasher, input.prior_history_hash.as_bytes());
    update_len_prefixed(&mut hasher, input.engine_name.as_bytes());
    update_len_prefixed(&mut hasher, input.engine_version.as_bytes());
    update_len_prefixed(
        &mut hasher,
        input.binary_sha256.to_ascii_lowercase().as_bytes(),
    );
    update_len_prefixed(&mut hasher, input.limit_type.as_bytes());
    hasher.update(input.limit_value.to_be_bytes());
    hasher.update([input.multipv]);

    let moves_count = u64::try_from(normalized_moves.len()).unwrap_or(u64::MAX);
    hasher.update(moves_count.to_be_bytes());
    for mv in &normalized_moves {
        update_len_prefixed(&mut hasher, mv.as_bytes());
    }

    match &input.tb_set {
        None => hasher.update([0u8]),
        Some(tb) => {
            hasher.update([1u8]);
            update_len_prefixed(&mut hasher, tb.as_bytes());
        }
    }

    digest_to_hex(hasher.finalize())
}

/// Extracts `(engine_name, engine_version)` from a UCI `id name` string.
#[must_use]
pub fn split_engine_identity(id_name: &str) -> (String, String) {
    let trimmed = id_name.trim();
    if trimmed.is_empty() {
        return ("unknown".to_string(), "unknown".to_string());
    }
    let version = trimmed
        .split_whitespace()
        .nth(1)
        .map(str::to_string)
        .unwrap_or_else(|| "unknown".to_string());
    (trimmed.to_string(), version)
}

fn update_len_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    hasher.update(len.to_be_bytes());
    hasher.update(bytes);
}

fn digest_to_hex(digest: impl AsRef<[u8]>) -> String {
    let bytes = digest.as_ref();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}
