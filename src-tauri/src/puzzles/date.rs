// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure-Rust ISO-8601 calendar date (`YYYY-MM-DD`) helpers for SM-2 scheduling.
//!
//! Uses Howard Hinnant's civil/days algorithms so no extra date crate is required.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{AppError, AppResult};

/// Proleptic Gregorian calendar date with year, month (`1..=12`), and day (`1..=31`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IsoDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl IsoDate {
    /// Constructs a validated calendar date, rejecting impossible dates such as Feb 30.
    pub fn from_ymd(year: i32, month: u8, day: u8) -> AppResult<Self> {
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return Err(AppError::invalid_input(
                "Invalid calendar date.",
                Some(format!("{year:04}-{month:02}-{day:02}")),
            ));
        }
        let days = days_from_civil(i64::from(year), u32::from(month), u32::from(day));
        if civil_from_days(days) != (i64::from(year), u32::from(month), u32::from(day)) {
            return Err(AppError::invalid_input(
                "Invalid calendar date.",
                Some(format!("{year:04}-{month:02}-{day:02}")),
            ));
        }
        Ok(Self { year, month, day })
    }

    /// Parses a strict `YYYY-MM-DD` string.
    pub fn parse(raw: &str) -> AppResult<Self> {
        let trimmed = raw.trim();
        let bytes = trimmed.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return Err(AppError::invalid_input(
                "Date must use YYYY-MM-DD format.",
                Some(format!("date={trimmed}")),
            ));
        }
        let year: i32 = parse_ascii_int(&trimmed[0..4])?;
        let month: u8 = parse_ascii_int(&trimmed[5..7])?;
        let day: u8 = parse_ascii_int(&trimmed[8..10])?;
        Self::from_ymd(year, month, day)
    }

    /// Returns the number of days since `1970-01-01`.
    #[must_use]
    pub fn days_since_epoch(self) -> i64 {
        days_from_civil(
            i64::from(self.year),
            u32::from(self.month),
            u32::from(self.day),
        )
    }

    /// Reconstructs an [`IsoDate`] from days since `1970-01-01`.
    #[must_use]
    pub fn from_days_since_epoch(days: i64) -> Self {
        let (y, m, d) = civil_from_days(days);
        Self {
            year: i32::try_from(y).unwrap_or(9999),
            month: u8::try_from(m).unwrap_or(1),
            day: u8::try_from(d).unwrap_or(1),
        }
    }

    /// Adds signed `delta_days` to this calendar date.
    #[must_use]
    pub fn add_days(self, delta_days: i64) -> Self {
        Self::from_days_since_epoch(self.days_since_epoch().saturating_add(delta_days))
    }

    /// Returns signed `self - other` in calendar days.
    #[must_use]
    pub fn days_after(self, other: Self) -> i64 {
        self.days_since_epoch()
            .saturating_sub(other.days_since_epoch())
    }

    /// Formats as canonical `YYYY-MM-DD`.
    #[must_use]
    pub fn to_iso_string(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl fmt::Display for IsoDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Returns the UTC calendar date for `time`.
#[must_use]
pub fn utc_date_from_system_time(time: SystemTime) -> IsoDate {
    let total_secs = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = i64::try_from(total_secs / 86_400).unwrap_or(0);
    IsoDate::from_days_since_epoch(days)
}

/// Returns today's UTC calendar date.
#[must_use]
pub fn today_utc_date() -> IsoDate {
    utc_date_from_system_time(SystemTime::now())
}

fn parse_ascii_int<T: std::str::FromStr>(segment: &str) -> AppResult<T> {
    if segment.is_empty() || !segment.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::invalid_input(
            "Date contains non-digit characters.",
            Some(format!("segment={segment}")),
        ));
    }
    segment.parse::<T>().map_err(|_| {
        AppError::invalid_input(
            "Date component is out of range.",
            Some(format!("segment={segment}")),
        )
    })
}

/// Howard Hinnant's civil-from-days algorithm (days since `1970-01-01`).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// Howard Hinnant's days-from-civil algorithm (days since `1970-01-01`).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
