// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure-`std` ISO-8601 (`YYYY-MM-DD`) date parsing and civil-day arithmetic.
//!
//! Uses Howard Hinnant's branch-light civil calendar algorithms so CHESSLAB
//! avoids adding date/time crates solely for progress windows and calendars.

use std::time::{SystemTime, UNIX_EPOCH};

const SECONDS_PER_DAY: i64 = 86_400;

/// Returns `true` if `year` is a proleptic Gregorian leap year.
#[must_use]
pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Returns the number of days in `month` (`1..=12`) for `year`.
#[must_use]
pub const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Strictly parses an ISO-8601 date string (`YYYY-MM-DD`).
#[must_use]
pub fn parse_iso_date(raw: &str) -> Option<(i32, u32, u32)> {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return None;
    }

    let year: i32 = raw[..4].parse().ok()?;
    let month: u32 = raw[5..7].parse().ok()?;
    let day: u32 = raw[8..10].parse().ok()?;

    if year < 1 || !(1..=12).contains(&month) {
        return None;
    }
    let max_day = days_in_month(year, month);
    if day < 1 || day > max_day {
        return None;
    }
    Some((year, month, day))
}

/// Returns `true` when `raw` is a valid `YYYY-MM-DD` date.
#[must_use]
pub fn is_valid_iso_date(raw: &str) -> bool {
    parse_iso_date(raw).is_some()
}

/// Converts a Gregorian `(year, month, day)` triple to days since `1970-01-01`.
#[must_use]
pub fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts days since `1970-01-01` back to a Gregorian `(year, month, day)` triple.
#[must_use]
pub fn civil_from_days(days_since_epoch: i64) -> (i32, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let adjusted_y = y + i64::from(m <= 2);
    (adjusted_y as i32, m as u32, d as u32)
}

/// Formats `(year, month, day)` as zero-padded `YYYY-MM-DD`.
#[must_use]
pub fn format_iso_date(year: i32, month: u32, day: u32) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

/// Shifts a valid `YYYY-MM-DD` string by `delta_days`.
#[must_use]
pub fn shift_iso_date(raw: &str, delta_days: i64) -> Option<String> {
    let (y, m, d) = parse_iso_date(raw)?;
    let days = days_from_civil(y, m, d).checked_add(delta_days)?;
    let (ny, nm, nd) = civil_from_days(days);
    if !(1..=9999).contains(&ny) {
        return None;
    }
    Some(format_iso_date(ny, nm, nd))
}

/// Returns the current UTC calendar date as `YYYY-MM-DD`.
#[must_use]
pub fn today_utc_iso_date() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let days = secs.div_euclid(SECONDS_PER_DAY);
    let (y, m, d) = civil_from_days(days);
    format_iso_date(y, m, d)
}

/// Extracts a valid `YYYY-MM-DD` prefix from a date or RFC 3339 timestamp.
#[must_use]
pub fn extract_iso_date_prefix(raw: &str) -> Option<&str> {
    let prefix = raw.get(..10)?;
    if is_valid_iso_date(prefix) {
        Some(prefix)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_roundtrip_and_shift_match_calendar_boundaries() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(
            shift_iso_date("2026-12-26", -29).as_deref(),
            Some("2026-11-27")
        );
        assert_eq!(
            shift_iso_date("2026-12-26", -89).as_deref(),
            Some("2026-09-28")
        );
        assert_eq!(
            shift_iso_date("2026-09-27", -89).as_deref(),
            Some("2026-06-30")
        );
        assert_eq!(
            shift_iso_date("2024-03-01", -1).as_deref(),
            Some("2024-02-29")
        );
        assert_eq!(
            shift_iso_date("2025-03-01", -1).as_deref(),
            Some("2025-02-28")
        );
        assert!(!is_valid_iso_date("2025-02-29"));
        assert!(!is_valid_iso_date("2026.12.26"));
        assert!(!is_valid_iso_date("2026-13-01"));
    }
}
