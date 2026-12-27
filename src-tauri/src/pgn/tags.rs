// SPDX-License-Identifier: GPL-3.0-or-later

//! Tag, date, UTC time, time control, platform, `[%clk]`, `[%eval]`, and variant parsing.

use super::types::TimeControl;

const MAX_NON_DAILY_SPENT_MS: i64 = 24 * 3_600 * 1_000;

/// Normalizes a PGN date (`YYYY.MM.DD` or `YYYY-MM-DD`) to ISO `YYYY-MM-DD`.
/// Returns `None` for missing, unknown (`????.??.??`), partial (`2026.??.??`),
/// or calendar-invalid dates.
#[must_use]
pub fn parse_pgn_date(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() != 10 {
        return None;
    }
    let sep = bytes[4];
    if (sep != b'.' && sep != b'-') || bytes[7] != sep {
        return None;
    }
    let year_str = trimmed.get(0..4)?;
    let month_str = trimmed.get(5..7)?;
    let day_str = trimmed.get(8..10)?;
    if !year_str.bytes().all(|b| b.is_ascii_digit())
        || !month_str.bytes().all(|b| b.is_ascii_digit())
        || !day_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let year: u32 = year_str.parse().ok()?;
    let month: u32 = month_str.parse().ok()?;
    let day: u32 = day_str.parse().ok()?;
    if year == 0 || !(1..=12).contains(&month) {
        return None;
    }
    let max_day = days_in_month(year, month);
    if !(1..=max_day).contains(&day) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

const fn is_leap_year(year: u32) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

const fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Validates and normalizes a UTC time tag (`HH:MM:SS`).
#[must_use]
pub fn parse_utc_time(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let mut parts = trimmed.split(':');
    let hour_str = parts.next()?;
    let min_str = parts.next()?;
    let sec_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if hour_str.len() != 2
        || min_str.len() != 2
        || sec_str.len() != 2
        || !hour_str.bytes().all(|b| b.is_ascii_digit())
        || !min_str.bytes().all(|b| b.is_ascii_digit())
        || !sec_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let hour: u32 = hour_str.parse().ok()?;
    let min: u32 = min_str.parse().ok()?;
    let sec: u32 = sec_str.parse().ok()?;
    if hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    Some(format!("{hour:02}:{min:02}:{sec:02}"))
}

/// Parses a player rating tag (`WhiteElo` / `BlackElo`), rejecting `?`, `-`, and non-positive values.
#[must_use]
pub fn parse_elo(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let val: i64 = trimmed.parse().ok()?;
    if val > 0 { Some(val) } else { None }
}

/// Parses a PGN `[TimeControl]` value into base time, increment, and daily/correspondence flag.
#[must_use]
pub fn parse_time_control(raw: &str) -> TimeControl {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "-" || trimmed == "?" {
        return TimeControl {
            raw: trimmed.to_owned(),
            base_seconds: None,
            increment_seconds: None,
            is_daily: false,
        };
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower == "daily" || lower == "correspondence" || lower == "unlimited" {
        let is_daily = lower != "unlimited";
        return TimeControl {
            raw: trimmed.to_owned(),
            base_seconds: None,
            increment_seconds: None,
            is_daily,
        };
    }

    // Handle multi-stage controls by inspecting the opening stage before `:`.
    let stage = trimmed.split(':').next().unwrap_or(trimmed).trim();

    if let Some((moves_s, secs_s)) = stage.split_once('/') {
        let moves = moves_s.trim().parse::<i64>().ok();
        let secs = secs_s
            .trim()
            .split('+')
            .next()
            .and_then(|s| s.parse::<i64>().ok());
        let inc = secs_s
            .trim()
            .split_once('+')
            .and_then(|(_, i)| i.trim().parse::<i64>().ok())
            .unwrap_or(0);
        if let (Some(m), Some(s)) = (moves, secs)
            && m > 0
            && s > 0
        {
            // Chess.com/Lichess daily/correspondence controls are formatted as `1/86400`, `1/172800`, etc.
            if m == 1 && s >= 43_200 {
                return TimeControl {
                    raw: trimmed.to_owned(),
                    base_seconds: None,
                    increment_seconds: None,
                    is_daily: true,
                };
            }
            return TimeControl {
                raw: trimmed.to_owned(),
                base_seconds: Some(s),
                increment_seconds: Some(inc.max(0)),
                is_daily: false,
            };
        }
        return TimeControl {
            raw: trimmed.to_owned(),
            base_seconds: None,
            increment_seconds: None,
            is_daily: false,
        };
    }

    if let Some((base_s, inc_s)) = stage.split_once('+') {
        let base = base_s.trim().parse::<i64>().ok().filter(|&v| v >= 0);
        let inc = inc_s.trim().parse::<i64>().ok().filter(|&v| v >= 0);
        return TimeControl {
            raw: trimmed.to_owned(),
            base_seconds: base,
            increment_seconds: inc,
            is_daily: false,
        };
    }

    if let Ok(base) = stage.parse::<i64>()
        && base >= 0
    {
        return TimeControl {
            raw: trimmed.to_owned(),
            base_seconds: Some(base),
            increment_seconds: Some(0),
            is_daily: false,
        };
    }

    TimeControl {
        raw: trimmed.to_owned(),
        base_seconds: None,
        increment_seconds: None,
        is_daily: false,
    }
}

/// Returns `Some(variant_name)` when `[Variant]` specifies an unsupported non-standard variant.
#[must_use]
pub fn unsupported_variant_name(variant_tag: Option<&str>) -> Option<String> {
    let trimmed = variant_tag?.trim();
    if trimmed.is_empty() || trimmed == "?" || trimmed.eq_ignore_ascii_case("standard") {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Normalizes a PGN `[Result]` or movetext outcome string to one of the four SQLite-allowed values.
#[must_use]
pub fn normalize_result(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim) {
        Some("1-0") => "1-0",
        Some("0-1") => "0-1",
        Some("1/2-1/2") | Some("½-½") => "1/2-1/2",
        _ => "*",
    }
}

/// Normalizes optional metadata strings, turning empty values or `"?"` into `None`.
#[must_use]
pub fn clean_tag_value(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed == "?" {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Detects the source platform (`"chess.com"`, `"lichess"`, or `None`) from headers.
#[must_use]
pub fn detect_platform(
    site: Option<&str>,
    link: Option<&str>,
    tags: &[(String, String)],
) -> Option<String> {
    for candidate in [link, site].into_iter().flatten() {
        let lower = candidate.to_ascii_lowercase();
        if lower.contains("chess.com") {
            return Some("chess.com".to_owned());
        }
        if lower.contains("lichess.org") || lower.contains("lichess") {
            return Some("lichess".to_owned());
        }
    }
    if let Some((_, eco_url)) = tags.iter().find(|(k, _)| k.eq_ignore_ascii_case("ECOUrl"))
        && eco_url.to_ascii_lowercase().contains("chess.com")
    {
        return Some("chess.com".to_owned());
    }
    None
}

/// Extracts `[%clk ...]` remaining clock time in milliseconds from a PGN comment.
#[must_use]
pub fn parse_clock_ms(comment: &str) -> Option<i64> {
    let inner = extract_command_payload(comment, "%clk")?;
    parse_clock_duration_ms(inner)
}

/// Extracts `[%eval ...]` foreign evaluation text from a PGN comment.
///
/// The returned value is strictly foreign metadata and must never be treated as
/// ChessLab's own Stockfish analysis.
#[must_use]
pub fn parse_foreign_eval(comment: &str) -> Option<String> {
    let inner = extract_command_payload(comment, "%eval")?;
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Computes `time_spent_ms` per `docs/SPEC.md` Part 3.8 (F7):
/// `spent = previous_own_clock - current_clock + increment` (first move uses `base`).
/// Daily/correspondence controls and negative or nonsensical durations return `None`.
#[must_use]
pub fn compute_time_spent_ms(
    prev_own_clock_ms: Option<i64>,
    curr_clock_ms: i64,
    time_control: Option<&TimeControl>,
) -> Option<i64> {
    if curr_clock_ms < 0 {
        return None;
    }
    if time_control.is_some_and(|tc| tc.is_daily) {
        return None;
    }
    let inc_ms = time_control
        .and_then(|tc| tc.increment_seconds)
        .unwrap_or(0)
        .checked_mul(1_000)?;
    let reference_prev_ms = prev_own_clock_ms.or_else(|| {
        time_control
            .and_then(|tc| tc.base_seconds)
            .and_then(|s| s.checked_mul(1_000))
    })?;
    let spent = reference_prev_ms
        .checked_sub(curr_clock_ms)?
        .checked_add(inc_ms)?;
    if !(0..=MAX_NON_DAILY_SPENT_MS).contains(&spent) {
        return None;
    }
    Some(spent)
}

fn extract_command_payload<'a>(comment: &'a str, tag: &str) -> Option<&'a str> {
    let mut search = comment;
    while let Some(start) = search.find('[') {
        let after_bracket = &search[start + 1..];
        let end = after_bracket.find(']')?;
        let inside = after_bracket[..end].trim();
        if let Some(rest) = inside.strip_prefix(tag)
            && (rest.is_empty() || rest.starts_with(char::is_whitespace))
        {
            let payload = rest.trim();
            if !payload.is_empty() {
                return Some(payload);
            }
        }
        search = &after_bracket[end + 1..];
    }
    None
}

fn parse_clock_duration_ms(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }
    let (main, frac_ms) = if let Some((l, r)) = trimmed.split_once('.') {
        let frac = parse_fractional_ms(r)?;
        (l, frac)
    } else {
        (trimmed, 0i64)
    };

    let parts: Vec<&str> = main.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [h, m, s] => (parse_uint(h)?, parse_uint(m)?, parse_uint(s)?),
        [m, s] => (0i64, parse_uint(m)?, parse_uint(s)?),
        _ => return None,
    };

    if minutes >= 60 || seconds >= 60 {
        return None;
    }

    let total_secs = hours
        .checked_mul(3_600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?;
    total_secs.checked_mul(1_000)?.checked_add(frac_ms)
}

fn parse_uint(raw: &str) -> Option<i64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<i64>().ok()
}

fn parse_fractional_ms(raw: &str) -> Option<i64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut digits = raw.bytes();
    let d0 = i64::from(digits.next().unwrap_or(b'0') - b'0');
    let d1 = i64::from(digits.next().unwrap_or(b'0') - b'0');
    let d2 = i64::from(digits.next().unwrap_or(b'0') - b'0');
    Some(d0 * 100 + d1 * 10 + d2)
}

/// Joins two optional comment fragments with a single space while preserving non-empty text.
#[must_use]
pub(crate) fn merge_comment_fragment(existing: Option<String>, addition: &str) -> Option<String> {
    let trimmed = addition.trim();
    if trimmed.is_empty() {
        return existing;
    }
    match existing {
        Some(mut cur) if !cur.is_empty() => {
            cur.push(' ');
            cur.push_str(trimmed);
            Some(cur)
        }
        _ => Some(trimmed.to_owned()),
    }
}
