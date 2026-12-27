// SPDX-License-Identifier: GPL-3.0-or-later

//! Canonical SHA-256 deduplication hashes (`docs/SPEC.md` Part 3.3, `ADR-013` #4).

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::types::GameHashes;

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    bytes_to_lower_hex(digest.as_ref())
}

fn bytes_to_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Computes `moves_hash = SHA-256(start_fen + "\n" + space-joined UCI mainline)`.
#[must_use]
pub fn compute_moves_hash(start_fen: &str, uci_mainline: &[String]) -> String {
    let mut canonical = String::with_capacity(start_fen.len() + 1 + uci_mainline.len() * 5);
    canonical.push_str(start_fen);
    canonical.push('\n');
    for (idx, uci) in uci_mainline.iter().enumerate() {
        if idx > 0 {
            canonical.push(' ');
        }
        canonical.push_str(uci);
    }
    sha256_hex(canonical.as_bytes())
}

/// Computes `identity_hash` as SHA-256 over the canonical compact JSON array:
/// `[moves_hash, lower(white), lower(black), played_date, utc_time, result, site_link]`.
///
/// Using JSON array serialization keeps `None` (`null`) distinct from `Some("")`
/// (`""`) and prevents delimiter-injection collisions across fields.
#[must_use]
pub fn compute_identity_hash(
    moves_hash: &str,
    white: Option<&str>,
    black: Option<&str>,
    played_date: Option<&str>,
    utc_time: Option<&str>,
    result: &str,
    site_link: Option<&str>,
) -> String {
    let opt_lower = |s: Option<&str>| -> Value {
        match s {
            Some(v) => Value::String(v.to_lowercase()),
            None => Value::Null,
        }
    };
    let opt_str = |s: Option<&str>| -> Value {
        match s {
            Some(v) => Value::String(v.to_owned()),
            None => Value::Null,
        }
    };

    let arr = Value::Array(vec![
        Value::String(moves_hash.to_owned()),
        opt_lower(white),
        opt_lower(black),
        opt_str(played_date),
        opt_str(utc_time),
        Value::String(result.to_owned()),
        opt_str(site_link),
    ]);

    // Serializing a flat Value::Array of String/Null cannot fail.
    let canonical = serde_json::to_string(&arr).unwrap_or_default();
    sha256_hex(canonical.as_bytes())
}

/// Computes `content_hash = SHA-256(normalized_pgn)`.
#[must_use]
pub fn compute_content_hash(normalized_pgn: &str) -> String {
    sha256_hex(normalized_pgn.as_bytes())
}

/// Computes all three canonical deduplication hashes for a parsed game.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_game_hashes(
    start_fen: &str,
    uci_mainline: &[String],
    white: Option<&str>,
    black: Option<&str>,
    played_date: Option<&str>,
    utc_time: Option<&str>,
    result: &str,
    site_link: Option<&str>,
    normalized_pgn: &str,
) -> GameHashes {
    let moves_hash = compute_moves_hash(start_fen, uci_mainline);
    let identity_hash = compute_identity_hash(
        &moves_hash,
        white,
        black,
        played_date,
        utc_time,
        result,
        site_link,
    );
    let content_hash = compute_content_hash(normalized_pgn);
    GameHashes {
        moves_hash,
        identity_hash,
        content_hash,
    }
}
