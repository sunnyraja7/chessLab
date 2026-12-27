// SPDX-License-Identifier: GPL-3.0-or-later

//! UTF-8 (with optional BOM stripping) to Windows-1252 fallback decoding.

use encoding_rs::WINDOWS_1252;

use super::types::DetectedEncoding;

/// UTF-8 byte order mark (`EF BB BF`).
pub const UTF8_BOM: &[u8; 3] = b"\xef\xbb\xbf";

/// Strips a leading UTF-8 BOM if present, returning the remaining slice and
/// whether a BOM was removed.
#[must_use]
pub fn strip_utf8_bom(bytes: &[u8]) -> (&[u8], bool) {
    if let Some(rest) = bytes.strip_prefix(UTF8_BOM) {
        (rest, true)
    } else {
        (bytes, false)
    }
}

/// Decodes PGN bytes as UTF-8 (stripping a leading BOM if present), falling
/// back to Windows-1252 (`cp1252`) when strict UTF-8 validation fails.
#[must_use]
pub fn decode_pgn_bytes(bytes: &[u8]) -> (String, DetectedEncoding) {
    let (stripped, had_bom) = strip_utf8_bom(bytes);
    if let Ok(text) = std::str::from_utf8(stripped) {
        let encoding = if had_bom {
            DetectedEncoding::Utf8Bom
        } else {
            DetectedEncoding::Utf8
        };
        return (text.to_owned(), encoding);
    }
    let (decoded, _) = WINDOWS_1252.decode_without_bom_handling(stripped);
    (decoded.into_owned(), DetectedEncoding::Windows1252)
}

/// Decodes a single game slice from a stream whose leading BOM (if any) was
/// already stripped by the streaming splitter.
#[must_use]
pub(crate) fn decode_game_slice(
    raw: &[u8],
    stream_had_bom: bool,
    is_first_game: bool,
) -> (String, DetectedEncoding) {
    let (stripped, local_bom) = strip_utf8_bom(raw);
    let had_bom = local_bom || (stream_had_bom && is_first_game);
    if let Ok(text) = std::str::from_utf8(stripped) {
        let encoding = if had_bom {
            DetectedEncoding::Utf8Bom
        } else {
            DetectedEncoding::Utf8
        };
        return (text.to_owned(), encoding);
    }
    let (decoded, _) = WINDOWS_1252.decode_without_bom_handling(stripped);
    (decoded.into_owned(), DetectedEncoding::Windows1252)
}

/// Combines per-game encodings into one summary encoding for a batch.
#[must_use]
pub(crate) const fn merge_batch_encoding(
    current: DetectedEncoding,
    next: DetectedEncoding,
) -> DetectedEncoding {
    match (current, next) {
        (DetectedEncoding::Windows1252, _) | (_, DetectedEncoding::Windows1252) => {
            DetectedEncoding::Windows1252
        }
        (DetectedEncoding::Utf8Bom, _) | (_, DetectedEncoding::Utf8Bom) => {
            DetectedEncoding::Utf8Bom
        }
        (DetectedEncoding::Utf8, DetectedEncoding::Utf8) => DetectedEncoding::Utf8,
    }
}
