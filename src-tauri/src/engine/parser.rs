// SPDX-License-Identifier: GPL-3.0-or-later

//! Tolerant UCI protocol line parser and MultiPV exact-line collector (`docs/SPEC.md` Part 4.3).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use shakmaty::Color;
use ts_rs::TS;

use crate::engine::score::{UciScore, Wdl};
use crate::engine::types::PvLine;

/// Metadata advertised by a UCI engine `option name ...` line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EngineOption {
    pub name: String,
    pub option_type: String,
    pub default: Option<String>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub vars: Vec<String>,
}

/// Parsed fields of a UCI `info` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawInfo {
    pub depth: Option<u32>,
    pub seldepth: Option<u32>,
    /// 1-based MultiPV index (defaults to 1 when omitted by engine).
    pub multipv: usize,
    pub score: Option<UciScore>,
    /// True when the line carries `lowerbound` or `upperbound` (excluded from exact PV output).
    pub is_bound: bool,
    pub wdl: Option<Wdl>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    pub hashfull: Option<u32>,
    pub tbhits: Option<u64>,
    pub time_ms: Option<u64>,
    pub pv: Vec<String>,
    pub raw_string: Option<String>,
    pub is_critical_error: bool,
}

impl Default for RawInfo {
    fn default() -> Self {
        Self {
            depth: None,
            seldepth: None,
            multipv: 1,
            score: None,
            is_bound: false,
            wdl: None,
            nodes: None,
            nps: None,
            hashfull: None,
            tbhits: None,
            time_ms: None,
            pv: Vec::new(),
            raw_string: None,
            is_critical_error: false,
        }
    }
}

/// Parsed UCI output message. Unrecognized lines become [`UciMessage::Unknown`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UciMessage {
    IdName(String),
    IdAuthor(String),
    Option(EngineOption),
    UciOk,
    ReadyOk,
    Info(RawInfo),
    BestMove {
        bestmove: Option<String>,
        ponder: Option<String>,
    },
    Unknown(String),
}

/// Tolerantly parses one stdout line from a UCI engine without panicking.
#[must_use]
pub fn parse_uci_line(line: &str) -> UciMessage {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return UciMessage::Unknown(String::new());
    }

    if let Some(rest) = trimmed.strip_prefix("id name")
        && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        return UciMessage::IdName(rest.trim().to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("id author")
        && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        return UciMessage::IdAuthor(rest.trim().to_string());
    }
    if trimmed == "uciok" {
        return UciMessage::UciOk;
    }
    if trimmed == "readyok" {
        return UciMessage::ReadyOk;
    }
    if let Some(rest) = trimmed.strip_prefix("option")
        && rest.starts_with(char::is_whitespace)
    {
        if let Some(option) = parse_option(rest) {
            return UciMessage::Option(option);
        }
        return UciMessage::Unknown(trimmed.to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("bestmove")
        && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        return parse_bestmove(rest);
    }
    if let Some(rest) = trimmed.strip_prefix("info")
        && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        return UciMessage::Info(parse_info(rest));
    }

    UciMessage::Unknown(trimmed.to_string())
}

fn parse_bestmove(rest: &str) -> UciMessage {
    let mut tokens = rest.split_whitespace();
    let bestmove = tokens.next().and_then(|tok| {
        if tok.eq_ignore_ascii_case("(none)") || tok == "0000" {
            None
        } else {
            Some(tok.to_ascii_lowercase())
        }
    });

    let mut ponder = None;
    while let Some(tok) = tokens.next() {
        if tok == "ponder" {
            ponder = tokens.next().and_then(|p| {
                if p.eq_ignore_ascii_case("(none)") || p == "0000" {
                    None
                } else {
                    Some(p.to_ascii_lowercase())
                }
            });
            break;
        }
    }

    UciMessage::BestMove { bestmove, ponder }
}

fn parse_option(rest: &str) -> Option<EngineOption> {
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.first().copied() != Some("name") {
        return None;
    }

    let mut idx = 1;
    let mut name_parts = Vec::new();
    while idx < tokens.len() && tokens[idx] != "type" {
        name_parts.push(tokens[idx]);
        idx += 1;
    }
    if name_parts.is_empty() || idx >= tokens.len() || tokens[idx] != "type" {
        return None;
    }
    idx += 1;
    let option_type = (*tokens.get(idx)?).to_string();
    idx += 1;

    let mut default_parts: Option<Vec<&str>> = None;
    let mut min = None;
    let mut max = None;
    let mut vars = Vec::new();

    while idx < tokens.len() {
        match tokens[idx] {
            "default" => {
                idx += 1;
                let mut parts = Vec::new();
                while idx < tokens.len() && !matches!(tokens[idx], "min" | "max" | "var") {
                    parts.push(tokens[idx]);
                    idx += 1;
                }
                default_parts = Some(parts);
            }
            "min" => {
                idx += 1;
                if let Some(tok) = tokens.get(idx) {
                    min = tok.parse::<i64>().ok();
                    idx += 1;
                }
            }
            "max" => {
                idx += 1;
                if let Some(tok) = tokens.get(idx) {
                    max = tok.parse::<i64>().ok();
                    idx += 1;
                }
            }
            "var" => {
                idx += 1;
                let mut parts = Vec::new();
                while idx < tokens.len() && !matches!(tokens[idx], "min" | "max" | "var") {
                    parts.push(tokens[idx]);
                    idx += 1;
                }
                if !parts.is_empty() {
                    vars.push(parts.join(" "));
                }
            }
            _ => {
                idx += 1;
            }
        }
    }

    let default = default_parts.map(|parts| parts.join(" "));
    Some(EngineOption {
        name: name_parts.join(" "),
        option_type,
        default,
        min,
        max,
        vars,
    })
}

fn parse_info(rest: &str) -> RawInfo {
    let trimmed = rest.trim_start();
    if let Some(after_string) = trimmed.strip_prefix("string")
        && (after_string.is_empty() || after_string.starts_with(char::is_whitespace))
    {
        let msg = after_string.trim().to_string();
        let is_critical_error = msg.to_ascii_uppercase().contains("CRITICAL ERROR");
        return RawInfo {
            raw_string: Some(msg),
            is_critical_error,
            ..RawInfo::default()
        };
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let mut info = RawInfo::default();
    let mut idx = 0;

    while idx < tokens.len() {
        match tokens[idx] {
            "depth" => {
                info.depth = tokens.get(idx + 1).and_then(|t| t.parse::<u32>().ok());
                idx += 2;
            }
            "seldepth" => {
                info.seldepth = tokens.get(idx + 1).and_then(|t| t.parse::<u32>().ok());
                idx += 2;
            }
            "multipv" => {
                if let Some(v) = tokens.get(idx + 1).and_then(|t| t.parse::<usize>().ok())
                    && v >= 1
                {
                    info.multipv = v;
                }
                idx += 2;
            }
            "score" => {
                idx += 1;
                if let (Some(kind), Some(raw_val)) = (tokens.get(idx), tokens.get(idx + 1)) {
                    match (*kind, raw_val.parse::<i32>()) {
                        ("cp", Ok(cp)) => info.score = Some(UciScore::cp(cp)),
                        ("mate", Ok(m)) => info.score = Some(UciScore::mate(m)),
                        _ => {}
                    }
                    idx += 2;
                }
                while let Some(&flag) = tokens.get(idx) {
                    if flag == "lowerbound" || flag == "upperbound" {
                        info.is_bound = true;
                        idx += 1;
                    } else {
                        break;
                    }
                }
            }
            "lowerbound" | "upperbound" => {
                info.is_bound = true;
                idx += 1;
            }
            "wdl" => {
                if let (Some(w), Some(d), Some(l)) = (
                    tokens.get(idx + 1).and_then(|t| t.parse::<u32>().ok()),
                    tokens.get(idx + 2).and_then(|t| t.parse::<u32>().ok()),
                    tokens.get(idx + 3).and_then(|t| t.parse::<u32>().ok()),
                ) {
                    info.wdl = Some(Wdl {
                        win: w,
                        draw: d,
                        loss: l,
                    });
                }
                idx += 4;
            }
            "nodes" => {
                info.nodes = tokens.get(idx + 1).and_then(|t| t.parse::<u64>().ok());
                idx += 2;
            }
            "nps" => {
                info.nps = tokens.get(idx + 1).and_then(|t| t.parse::<u64>().ok());
                idx += 2;
            }
            "hashfull" => {
                info.hashfull = tokens.get(idx + 1).and_then(|t| t.parse::<u32>().ok());
                idx += 2;
            }
            "tbhits" => {
                info.tbhits = tokens.get(idx + 1).and_then(|t| t.parse::<u64>().ok());
                idx += 2;
            }
            "time" => {
                info.time_ms = tokens.get(idx + 1).and_then(|t| t.parse::<u64>().ok());
                idx += 2;
            }
            "string" => {
                let msg = tokens[idx + 1..].join(" ");
                info.is_critical_error = msg.to_ascii_uppercase().contains("CRITICAL ERROR");
                info.raw_string = Some(msg);
                break;
            }
            "pv" => {
                info.pv = tokens[idx + 1..]
                    .iter()
                    .map(|m| (*m).to_ascii_lowercase())
                    .collect();
                break;
            }
            _ => {
                idx += 1;
            }
        }
    }

    info
}

/// Collects exact (non-bound) MultiPV lines across search iterations.
///
/// Bound lines (`lowerbound`/`upperbound`) never enter the PV table. At search
/// completion, [`InfoCollector::finalize_lines`] selects the deepest **complete**
/// iteration containing all `expected_lines` MultiPV entries, falling back to
/// the deepest exact line seen per index if no iteration reached `expected_lines`.
#[derive(Debug, Clone)]
pub struct InfoCollector {
    side_to_move: Color,
    expected_lines: usize,
    /// `depth -> (multipv_index -> PvLine)` for exact non-bound lines with non-empty PV.
    by_depth: BTreeMap<u32, BTreeMap<usize, PvLine>>,
    /// Fallback tracking deepest exact line per `multipv` index.
    best_per_index: BTreeMap<usize, PvLine>,
    /// Terminal score (e.g., `info depth 0 score cp 0` or `mate 0` with no PV).
    pub terminal_score_white: Option<crate::engine::score::WhiteScore>,
    pub max_depth: u32,
    pub max_seldepth: Option<u32>,
    pub max_nodes: u64,
    pub last_nps: u64,
    pub max_tbhits: u64,
    pub max_time_ms: u64,
}

impl InfoCollector {
    #[must_use]
    pub fn new(side_to_move: Color, expected_lines: usize) -> Self {
        Self {
            side_to_move,
            expected_lines,
            by_depth: BTreeMap::new(),
            best_per_index: BTreeMap::new(),
            terminal_score_white: None,
            max_depth: 0,
            max_seldepth: None,
            max_nodes: 0,
            last_nps: 0,
            max_tbhits: 0,
            max_time_ms: 0,
        }
    }

    /// Ingests a parsed `RawInfo`. Returns `Some(PvLine)` when an exact PV line is accepted.
    pub fn record(&mut self, info: &RawInfo) -> Option<PvLine> {
        if let Some(nodes) = info.nodes {
            self.max_nodes = self.max_nodes.max(nodes);
        }
        if let Some(nps) = info.nps
            && nps > 0
        {
            self.last_nps = nps;
        }
        if let Some(tbhits) = info.tbhits {
            self.max_tbhits = self.max_tbhits.max(tbhits);
        }
        if let Some(time_ms) = info.time_ms {
            self.max_time_ms = self.max_time_ms.max(time_ms);
        }
        if let Some(seldepth) = info.seldepth {
            self.max_seldepth = Some(self.max_seldepth.map_or(seldepth, |cur| cur.max(seldepth)));
        }

        if info.is_bound {
            return None;
        }

        let score = info.score?;
        let depth = info.depth.unwrap_or(0);
        let score_white = score.into_white(self.side_to_move);

        if info.pv.is_empty() {
            if depth == 0 {
                self.terminal_score_white = Some(score_white);
            }
            return None;
        }

        if info.multipv == 0 {
            return None;
        }

        self.max_depth = self.max_depth.max(depth);
        let line = PvLine {
            multipv: info.multipv,
            depth,
            seldepth: info.seldepth,
            score_white,
            wdl_white: info.wdl.map(|wdl| wdl.into_white(self.side_to_move)),
            nodes: info.nodes,
            nps: info.nps,
            time_ms: info.time_ms,
            tbhits: info.tbhits,
            pv_uci: info.pv.clone(),
        };

        self.by_depth
            .entry(depth)
            .or_default()
            .insert(info.multipv, line.clone());

        let replace = self
            .best_per_index
            .get(&info.multipv)
            .is_none_or(|existing| depth >= existing.depth);
        if replace {
            self.best_per_index.insert(info.multipv, line.clone());
        }

        Some(line)
    }

    /// Returns exact PV lines from the deepest complete iteration, sorted by `multipv`.
    #[must_use]
    pub fn finalize_lines(&self) -> Vec<PvLine> {
        if self.expected_lines > 0 {
            for lines_at_depth in self.by_depth.values().rev() {
                if (1..=self.expected_lines).all(|idx| lines_at_depth.contains_key(&idx)) {
                    return (1..=self.expected_lines)
                        .filter_map(|idx| lines_at_depth.get(&idx).cloned())
                        .collect();
                }
            }
        }
        self.best_per_index.values().cloned().collect()
    }
}
