// SPDX-License-Identifier: GPL-3.0-or-later

//! Manual SAN and UCI move list parsers (`docs/SPEC.md` Part 3.4).

use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, Position};

use crate::error::{AppError, AppResult, ErrorCode};

use super::format::format_movetext_iterative;
use super::hash::compute_moves_hash;
use super::parser::{canonical_fen, canonical_position_key, material_points};
use super::types::{ManualMovesResult, MoveColor, ParsedMove};

/// Parses and strictly validates a space-separated SAN move list from an optional start FEN.
///
/// Optional move numbers (`1.`, `1...`, `12.e4`) and a trailing result token
/// (`1-0`, `0-1`, `1/2-1/2`, `*`) are accepted. Moves are never auto-repaired.
pub fn parse_san_move_list(
    moves_text: &str,
    start_fen: Option<&str>,
) -> AppResult<ManualMovesResult> {
    let mut pos = resolve_start_position(start_fen)?;
    let normalized_start = canonical_fen(&pos);
    let mut moves = Vec::new();
    let mut uci_line = Vec::new();
    let mut san_line = Vec::new();
    let mut ply = 0u32;

    for raw in moves_text.split_whitespace() {
        if matches!(raw, "1-0" | "0-1" | "1/2-1/2" | "½-½" | "*") {
            break;
        }
        let cleaned = strip_move_number_prefix(raw);
        if cleaned.is_empty() {
            continue;
        }
        let token = strip_trailing_nag_glyphs(cleaned);
        let move_num = pos.fullmoves().get();

        let san_plus = parse_san_token_with_zero_castle(token).map_err(|_| {
            AppError::with_default_recovery(
                ErrorCode::PgnMalformed,
                format!("Invalid SAN move token '{token}' at move {move_num}."),
                Some(format!("move_number={move_num} token={token}")),
            )
        })?;

        let mv = san_plus.san.to_move(&pos).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::PgnIllegalMove,
                format!("Illegal move '{token}' at move {move_num}."),
                Some(format!("move_number={move_num} token={token} reason={err}")),
            )
        })?;

        ply += 1;
        push_validated_move(&mut pos, mv, ply, &mut moves, &mut uci_line, &mut san_line);
    }

    let final_fen = canonical_fen(&pos);
    let moves_hash = compute_moves_hash(&normalized_start, &uci_line);
    let normalized_pgn = format_movetext_iterative(None, &moves, Some("*"));

    Ok(ManualMovesResult {
        start_fen: normalized_start,
        final_fen,
        moves,
        uci_line,
        san_line,
        moves_hash,
        normalized_pgn,
    })
}

/// Parses and strictly validates a space-separated UCI move list (e.g. `e2e4 e7e5 g1f3`)
/// from an optional start FEN. Moves are never auto-repaired.
pub fn parse_uci_move_list(
    moves_text: &str,
    start_fen: Option<&str>,
) -> AppResult<ManualMovesResult> {
    let mut pos = resolve_start_position(start_fen)?;
    let normalized_start = canonical_fen(&pos);
    let mut moves = Vec::new();
    let mut uci_line = Vec::new();
    let mut san_line = Vec::new();
    let mut ply = 0u32;

    for token in moves_text.split_whitespace() {
        let move_num = pos.fullmoves().get();
        let uci: UciMove = token.parse().map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::PgnMalformed,
                format!("Invalid UCI move token '{token}' at move {move_num}."),
                Some(format!("move_number={move_num} token={token} reason={err}")),
            )
        })?;

        let mv = uci.to_move(&pos).map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::PgnIllegalMove,
                format!("Illegal UCI move '{token}' at move {move_num}."),
                Some(format!("move_number={move_num} token={token} reason={err}")),
            )
        })?;

        ply += 1;
        push_validated_move(&mut pos, mv, ply, &mut moves, &mut uci_line, &mut san_line);
    }

    let final_fen = canonical_fen(&pos);
    let moves_hash = compute_moves_hash(&normalized_start, &uci_line);
    let normalized_pgn = format_movetext_iterative(None, &moves, Some("*"));

    Ok(ManualMovesResult {
        start_fen: normalized_start,
        final_fen,
        moves,
        uci_line,
        san_line,
        moves_hash,
        normalized_pgn,
    })
}

fn resolve_start_position(start_fen: Option<&str>) -> AppResult<Chess> {
    let Some(raw) = start_fen.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(Chess::default());
    };
    let fen = Fen::from_ascii(raw.as_bytes()).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::InvalidFen,
            "The provided starting FEN is malformed.",
            Some(err.to_string()),
        )
    })?;
    fen.into_position::<Chess>(CastlingMode::Standard)
        .map_err(|err| {
            AppError::with_default_recovery(
                ErrorCode::InvalidFen,
                "The provided starting FEN is illegal.",
                Some(err.to_string()),
            )
        })
}

fn strip_move_number_prefix(token: &str) -> &str {
    let digits = token.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return token;
    }
    let after_digits = &token[digits..];
    let dots = after_digits.bytes().take_while(|&b| b == b'.').count();
    if dots == 0 {
        // Might be `0-0` / `0-0-0`, keep verbatim.
        return token;
    }
    &after_digits[dots..]
}

fn strip_trailing_nag_glyphs(token: &str) -> &str {
    token.trim_end_matches(['!', '?'])
}

fn parse_san_token_with_zero_castle(token: &str) -> Result<SanPlus, ()> {
    let normalized = match token {
        "0-0" => "O-O",
        "0-0+" => "O-O+",
        "0-0#" => "O-O#",
        "0-0-0" => "O-O-O",
        "0-0-0+" => "O-O-O+",
        "0-0-0#" => "O-O-O#",
        other => other,
    };
    SanPlus::from_ascii(normalized.as_bytes()).map_err(|_| ())
}

fn push_validated_move(
    pos: &mut Chess,
    mv: shakmaty::Move,
    ply: u32,
    moves: &mut Vec<ParsedMove>,
    uci_line: &mut Vec<String>,
    san_line: &mut Vec<String>,
) {
    let move_number = pos.fullmoves().get();
    let color = match pos.turn() {
        Color::White => MoveColor::White,
        Color::Black => MoveColor::Black,
    };
    let fen_before = canonical_fen(pos);
    let position_key = canonical_position_key(pos);
    let uci = UciMove::from_move(mv, CastlingMode::Standard).to_string();
    let san = SanPlus::from_move_and_play_unchecked(pos, mv).to_string();
    let (material_white, material_black) = material_points(pos);

    uci_line.push(uci.clone());
    san_line.push(san.clone());
    moves.push(ParsedMove {
        ply,
        move_number,
        color,
        san,
        uci,
        fen_before,
        position_key,
        clock_after_ms: None,
        time_spent_ms: None,
        comment: None,
        nags: Vec::new(),
        foreign_eval: None,
        material_white,
        material_black,
        leading_comment: None,
        variations: Vec::new(),
    });
}
