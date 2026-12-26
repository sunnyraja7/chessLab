// SPDX-License-Identifier: GPL-3.0-or-later

//! Local rotating structured logger (`docs/SPEC.md` Parts 13 & 15.1).
//!
//! Logs stay strictly local inside `ChessLabData/logs/` and omit game data or
//! debug details unless the user explicitly enables `debug_logging`.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::error::{AppError, AppResult};

pub const LOG_FILE_NAME: &str = "chesslab.log";
pub const DEFAULT_MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
pub const DEFAULT_MAX_ROTATED_FILES: usize = 5;

/// Log severity levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

impl LogLevel {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }
}

/// Configuration for [`AppLogger`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggerConfig {
    pub logs_dir: PathBuf,
    pub max_file_bytes: u64,
    pub max_rotated_files: usize,
    pub debug_logging: bool,
}

impl LoggerConfig {
    #[must_use]
    pub fn with_defaults(logs_dir: PathBuf) -> Self {
        Self {
            logs_dir,
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_rotated_files: DEFAULT_MAX_ROTATED_FILES,
            debug_logging: false,
        }
    }
}

#[derive(Serialize)]
struct LogRecord<'a> {
    ts: &'a str,
    level: &'a str,
    component: &'a str,
    event: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    entity_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'a str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

struct LoggerState {
    config: LoggerConfig,
    current_size: u64,
    file: Option<File>,
}

/// Thread-safe local rotating file logger.
pub struct AppLogger {
    state: Mutex<LoggerState>,
}

impl AppLogger {
    /// Creates the logs directory if missing and opens the active log file.
    pub fn new(config: LoggerConfig) -> AppResult<Self> {
        if config.max_file_bytes == 0 {
            return Err(AppError::invalid_input(
                "Logger max file size must be greater than zero.",
                None::<String>,
            ));
        }

        fs::create_dir_all(&config.logs_dir).map_err(|err| {
            AppError::logging_failed(
                "Could not create the local logs directory.",
                Some(format!("{}: {err}", config.logs_dir.display())),
            )
        })?;

        let log_path = config.logs_dir.join(LOG_FILE_NAME);
        let file = open_append(&log_path)?;
        let current_size = file.metadata().map(|m| m.len()).unwrap_or(0);

        Ok(Self {
            state: Mutex::new(LoggerState {
                config,
                current_size,
                file: Some(file),
            }),
        })
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.state
            .lock()
            .map(|guard| guard.config.logs_dir.clone())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn current_log_path(&self) -> PathBuf {
        self.logs_dir().join(LOG_FILE_NAME)
    }

    #[must_use]
    pub fn is_debug_logging(&self) -> bool {
        self.state
            .lock()
            .map(|guard| guard.config.debug_logging)
            .unwrap_or(false)
    }

    /// Enables or disables inclusion of `debug_detail` on subsequent log entries.
    pub fn set_debug_logging(&self, enabled: bool) -> AppResult<()> {
        let mut guard = self.lock_state()?;
        guard.config.debug_logging = enabled;
        Ok(())
    }

    /// Writes a structured JSON-lines log event.
    ///
    /// `debug_detail` is omitted unless `debug_logging` is `true` so default logs
    /// never persist game moves, player names, PGNs, or sensitive payloads.
    pub fn log_event(
        &self,
        level: LogLevel,
        component: &str,
        event: &str,
        entity_id: Option<i64>,
        debug_detail: Option<&str>,
    ) -> AppResult<()> {
        let mut guard = self.lock_state()?;
        if level == LogLevel::Debug && !guard.config.debug_logging {
            return Ok(());
        }

        let ts = format_utc_rfc3339(SystemTime::now());
        let safe_component = single_line(component);
        let safe_event = single_line(event);
        let detail = if guard.config.debug_logging {
            debug_detail.map(single_line)
        } else {
            None
        };

        let max_bytes = guard.config.max_file_bytes;
        let line = encode_bounded_line(
            &ts,
            level.as_str(),
            &safe_component,
            &safe_event,
            entity_id,
            detail.as_deref(),
            max_bytes,
        )?;
        let line_len = u64::try_from(line.len()).unwrap_or(u64::MAX);

        if guard.current_size > 0 && guard.current_size.saturating_add(line_len) > max_bytes {
            rotate_locked(&mut guard)?;
        }

        if guard.file.is_none() {
            let log_path = guard.config.logs_dir.join(LOG_FILE_NAME);
            let reopened = open_append(&log_path)?;
            guard.current_size = reopened.metadata().map(|m| m.len()).unwrap_or(0);
            guard.file = Some(reopened);
        }

        let file = guard.file.as_mut().ok_or_else(|| {
            AppError::logging_failed("Local log file handle is unavailable.", None::<String>)
        })?;
        file.write_all(&line).map_err(|err| {
            AppError::logging_failed("Failed to write a local log entry.", Some(err.to_string()))
        })?;
        file.flush().map_err(|err| {
            AppError::logging_failed("Failed to flush the local log file.", Some(err.to_string()))
        })?;
        guard.current_size = guard.current_size.saturating_add(line_len);
        Ok(())
    }

    /// Convenience helper logging an [`AppError`] without exposing `detail` in default mode.
    pub fn log_app_error(&self, component: &str, err: &AppError) -> AppResult<()> {
        self.log_event(
            LogLevel::Error,
            component,
            err.code.as_str(),
            None,
            err.detail.as_deref(),
        )
    }

    /// Flushes the active log file handle.
    pub fn flush(&self) -> AppResult<()> {
        let mut guard = self.lock_state()?;
        if let Some(file) = guard.file.as_mut() {
            file.flush().map_err(|err| {
                AppError::logging_failed(
                    "Failed to flush the local log file.",
                    Some(err.to_string()),
                )
            })?;
        }
        Ok(())
    }

    fn lock_state(&self) -> AppResult<std::sync::MutexGuard<'_, LoggerState>> {
        self.state.lock().map_err(|_| {
            AppError::logging_failed(
                "Local logger state became unavailable.",
                Some("logger mutex poisoned"),
            )
        })
    }
}

fn open_append(path: &Path) -> AppResult<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|err| {
            AppError::logging_failed(
                "Could not open the local log file for writing.",
                Some(format!("{}: {err}", path.display())),
            )
        })
}

fn open_fresh(path: &Path) -> AppResult<File> {
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(|err| {
            AppError::logging_failed(
                "Could not recreate the local log file during rotation.",
                Some(format!("{}: {err}", path.display())),
            )
        })
}

fn rotated_path(dir: &Path, index: usize) -> PathBuf {
    dir.join(format!("{LOG_FILE_NAME}.{index}"))
}

fn rotate_locked(state: &mut LoggerState) -> AppResult<()> {
    // Drop open handle before renaming (required on Windows).
    state.file = None;

    let active_path = state.config.logs_dir.join(LOG_FILE_NAME);
    let max_rotated = state.config.max_rotated_files;

    if max_rotated == 0 {
        if active_path.exists() {
            fs::remove_file(&active_path).map_err(|err| {
                AppError::logging_failed(
                    "Could not remove the active log file during rotation.",
                    Some(format!("{}: {err}", active_path.display())),
                )
            })?;
        }
    } else {
        let oldest = rotated_path(&state.config.logs_dir, max_rotated);
        if oldest.exists() {
            fs::remove_file(&oldest).map_err(|err| {
                AppError::logging_failed(
                    "Could not prune the oldest rotated log file.",
                    Some(format!("{}: {err}", oldest.display())),
                )
            })?;
        }

        for idx in (1..max_rotated).rev() {
            let src = rotated_path(&state.config.logs_dir, idx);
            let dst = rotated_path(&state.config.logs_dir, idx + 1);
            if src.exists() {
                fs::rename(&src, &dst).map_err(|err| {
                    AppError::logging_failed(
                        "Could not shift rotated log files.",
                        Some(format!("{} -> {}: {err}", src.display(), dst.display())),
                    )
                })?;
            }
        }

        if active_path.exists() {
            let first = rotated_path(&state.config.logs_dir, 1);
            fs::rename(&active_path, &first).map_err(|err| {
                AppError::logging_failed(
                    "Could not rotate the active log file.",
                    Some(format!(
                        "{} -> {}: {err}",
                        active_path.display(),
                        first.display()
                    )),
                )
            })?;
        }
    }

    state.file = Some(open_fresh(&active_path)?);
    state.current_size = 0;
    Ok(())
}

fn single_line(input: &str) -> String {
    input.replace(['\r', '\n'], " ")
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    input.chars().take(max_chars).collect()
}

fn serialize_record(record: &LogRecord<'_>) -> AppResult<Vec<u8>> {
    let json = serde_json::to_string(record).map_err(|err| {
        AppError::logging_failed("Failed to encode log record.", Some(err.to_string()))
    })?;
    let mut escaped = String::with_capacity(json.len() + 1);
    for ch in json.chars() {
        match ch {
            '\u{2028}' => escaped.push_str("\\u2028"),
            '\u{2029}' => escaped.push_str("\\u2029"),
            '\u{0085}' => escaped.push_str("\\u0085"),
            other => escaped.push(other),
        }
    }
    escaped.push('\n');
    Ok(escaped.into_bytes())
}

fn max_prefix_that_fits(
    input: &str,
    max_bytes: u64,
    encode: impl Fn(&str) -> AppResult<Vec<u8>>,
) -> AppResult<Option<Vec<u8>>> {
    let empty = encode("")?;
    if u64::try_from(empty.len()).unwrap_or(u64::MAX) > max_bytes {
        return Ok(None);
    }
    let mut lo = 0usize;
    let mut hi = input.chars().count();
    let mut best = empty;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let candidate = truncate_chars(input, mid);
        let encoded = encode(&candidate)?;
        if u64::try_from(encoded.len()).unwrap_or(u64::MAX) <= max_bytes {
            best = encoded;
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Ok(Some(best))
}

/// Encodes a JSON line while bounding oversized single entries safely without looping.
fn encode_bounded_line(
    ts: &str,
    level: &str,
    component: &str,
    event: &str,
    entity_id: Option<i64>,
    detail: Option<&str>,
    max_bytes: u64,
) -> AppResult<Vec<u8>> {
    let full = serialize_record(&LogRecord {
        ts,
        level,
        component,
        event,
        entity_id,
        detail,
        truncated: false,
    })?;
    if u64::try_from(full.len()).unwrap_or(u64::MAX) <= max_bytes {
        return Ok(full);
    }

    if let Some(raw_detail) = detail
        && let Some(encoded) = max_prefix_that_fits(raw_detail, max_bytes, |d| {
            serialize_record(&LogRecord {
                ts,
                level,
                component,
                event,
                entity_id,
                detail: if d.is_empty() { None } else { Some(d) },
                truncated: true,
            })
        })?
    {
        return Ok(encoded);
    }

    if let Some(encoded) = max_prefix_that_fits(event, max_bytes, |ev| {
        serialize_record(&LogRecord {
            ts,
            level,
            component,
            event: ev,
            entity_id,
            detail: None,
            truncated: true,
        })
    })? {
        return Ok(encoded);
    }

    if let Some(encoded) = max_prefix_that_fits(component, max_bytes, |comp| {
        serialize_record(&LogRecord {
            ts,
            level,
            component: comp,
            event: "",
            entity_id,
            detail: None,
            truncated: true,
        })
    })? {
        return Ok(encoded);
    }

    serialize_record(&LogRecord {
        ts,
        level,
        component: "",
        event: "",
        entity_id: None,
        detail: None,
        truncated: true,
    })
}

/// Formats a [`SystemTime`] as UTC RFC 3339 (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
#[must_use]
pub fn format_utc_rfc3339(time: SystemTime) -> String {
    let duration = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_secs = duration.as_secs();
    let millis = duration.subsec_millis();

    let days = i64::try_from(total_secs / 86_400).unwrap_or(0);
    let secs_of_day = total_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Formats a [`SystemTime`] as a filename-safe UTC timestamp (`YYYYMMDDTHHMMSSmmmZ`).
#[must_use]
pub fn format_utc_compact(time: SystemTime) -> String {
    let duration = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_secs = duration.as_secs();
    let millis = duration.subsec_millis();

    let days = i64::try_from(total_secs / 86_400).unwrap_or(0);
    let secs_of_day = total_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    let (year, month, day) = civil_from_days(days);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}{millis:03}Z")
}

/// Parses a UTC RFC 3339 timestamp (`YYYY-MM-DDTHH:MM:SSZ` or with fractional seconds)
/// into whole Unix seconds. Rejects invalid calendar dates and non-UTC offsets.
#[must_use]
pub fn parse_utc_rfc3339_secs(raw: &str) -> Option<i64> {
    let bytes = raw.as_bytes();
    if bytes.len() < 20 || !raw.ends_with('Z') {
        return None;
    }
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || (bytes[10] != b'T' && bytes[10] != b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }

    let year: i64 = parse_ascii_digits(&raw[0..4])?;
    let month: u32 = u32::try_from(parse_ascii_digits(&raw[5..7])?).ok()?;
    let day: u32 = u32::try_from(parse_ascii_digits(&raw[8..10])?).ok()?;
    let hour: i64 = parse_ascii_digits(&raw[11..13])?;
    let minute: i64 = parse_ascii_digits(&raw[14..16])?;
    let second: i64 = parse_ascii_digits(&raw[17..19])?;

    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
    {
        return None;
    }

    let tail = &raw[19..raw.len() - 1];
    if !tail.is_empty() {
        let frac = tail.strip_prefix('.')?;
        if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }

    let days = days_from_civil(year, month, day);
    // Reject impossible calendar dates like Feb 30 or Apr 31 via round-trip check.
    if civil_from_days(days) != (year, month, day) {
        return None;
    }

    let secs = days
        .checked_mul(86_400)?
        .checked_add(hour * 3_600 + minute * 60 + second)?;
    Some(secs)
}

fn parse_ascii_digits(segment: &str) -> Option<i64> {
    if segment.is_empty() || !segment.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    segment.parse::<i64>().ok()
}

/// Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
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

/// Howard Hinnant's inverse days-from-civil algorithm (days since 1970-01-01).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let m = i64::from(month);
    let d = i64::from(day);
    let y = if m <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TestTempDir(PathBuf);

    impl TestTempDir {
        fn new(label: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("chesslab-log-{label}-{}-{seq}", std::process::id()));
            Self(dir)
        }
    }

    impl Drop for TestTempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn utc_rfc3339_formats_epoch_leap_day_and_regular_date() {
        assert_eq!(format_utc_rfc3339(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");

        // 2024-02-29T12:34:56.789Z = 1709210096.789
        let leap = UNIX_EPOCH + Duration::from_millis(1_709_210_096_789);
        assert_eq!(format_utc_rfc3339(leap), "2024-02-29T12:34:56.789Z");

        // 2026-12-25T00:00:00.000Z = 1798156800
        let dec = UNIX_EPOCH + Duration::from_secs(1_798_156_800);
        assert_eq!(format_utc_rfc3339(dec), "2026-12-25T00:00:00.000Z");
        assert_eq!(format_utc_compact(dec), "20261225T000000000Z");

        assert_eq!(parse_utc_rfc3339_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_utc_rfc3339_secs("2024-02-29T12:34:56.789Z"),
            Some(1_709_210_096)
        );
        assert_eq!(
            parse_utc_rfc3339_secs("2026-12-25T00:00:00.000Z"),
            Some(1_798_156_800)
        );
        // Reject impossible dates and non-UTC formats.
        assert_eq!(parse_utc_rfc3339_secs("2025-02-29T00:00:00Z"), None);
        assert_eq!(parse_utc_rfc3339_secs("2026-04-31T00:00:00Z"), None);
        assert_eq!(parse_utc_rfc3339_secs("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_utc_rfc3339_secs("2026-12-25T00:00:00+02:00"), None);
        assert_eq!(parse_utc_rfc3339_secs("2026-12-25T00:00:00.Z"), None);
        assert_eq!(parse_utc_rfc3339_secs("not-a-timestamp"), None);
    }

    #[test]
    fn redaction_omits_debug_detail_by_default_and_toggles_at_runtime() {
        let tmp = TestTempDir::new("redact");
        let logger = AppLogger::new(LoggerConfig {
            logs_dir: tmp.0.clone(),
            max_file_bytes: 64 * 1024,
            max_rotated_files: 3,
            debug_logging: false,
        })
        .expect("logger init");

        logger
            .log_event(
                LogLevel::Info,
                "import",
                "game_imported",
                Some(42),
                Some("1. e4 e5 2. Nf3 Nc6 Alice vs Bob"),
            )
            .expect("write info");
        logger
            .log_event(
                LogLevel::Debug,
                "engine",
                "uci_line",
                Some(42),
                Some("info depth 20 pv e2e4"),
            )
            .expect("skip debug");

        let default_content = fs::read_to_string(logger.current_log_path()).expect("read log");
        assert!(default_content.contains("\"entity_id\":42"));
        assert!(default_content.contains("game_imported"));
        assert!(!default_content.contains("e4 e5"));
        assert!(!default_content.contains("Alice"));
        assert!(!default_content.contains("uci_line"));

        logger.set_debug_logging(true).expect("enable debug");
        assert!(logger.is_debug_logging());
        logger
            .log_event(
                LogLevel::Debug,
                "engine",
                "uci_line",
                Some(42),
                Some("info depth 20 pv e2e4"),
            )
            .expect("write debug");

        let updated = fs::read_to_string(logger.current_log_path()).expect("read log");
        assert!(updated.contains("info depth 20 pv e2e4"));
    }

    #[test]
    fn rotation_caps_file_size_and_prunes_oldest_rotated_files() {
        let tmp = TestTempDir::new("rotate");
        let logger = AppLogger::new(LoggerConfig {
            logs_dir: tmp.0.clone(),
            max_file_bytes: 220,
            max_rotated_files: 2,
            debug_logging: false,
        })
        .expect("logger init");

        for i in 0..10 {
            logger
                .log_event(
                    LogLevel::Info,
                    "queue",
                    "analysis_tick_event_name",
                    Some(i),
                    None,
                )
                .expect("log tick");
        }

        assert!(logger.current_log_path().exists());
        assert!(rotated_path(&tmp.0, 1).exists());
        assert!(rotated_path(&tmp.0, 2).exists());
        assert!(!rotated_path(&tmp.0, 3).exists());

        for path in [
            logger.current_log_path(),
            rotated_path(&tmp.0, 1),
            rotated_path(&tmp.0, 2),
        ] {
            let size = fs::metadata(&path).expect("metadata").len();
            assert!(size <= 220, "{} exceeded 220 bytes: {size}", path.display());
        }
    }

    #[test]
    fn oversized_single_entry_is_truncated_safely_without_error() {
        let tmp = TestTempDir::new("oversized");
        let logger = AppLogger::new(LoggerConfig {
            logs_dir: tmp.0.clone(),
            max_file_bytes: 200,
            max_rotated_files: 1,
            debug_logging: true,
        })
        .expect("logger init");

        let huge = "x".repeat(5_000);
        logger
            .log_event(LogLevel::Warn, "test", "oversized_event", None, Some(&huge))
            .expect("log oversized");

        let content = fs::read_to_string(logger.current_log_path()).expect("read log");
        let parsed: serde_json::Value =
            serde_json::from_str(content.trim()).expect("valid JSON line");
        assert_eq!(parsed["truncated"], true);
        assert!(content.len() <= 200);
    }

    #[test]
    fn rejects_zero_max_file_bytes_and_reports_invalid_dir_error() {
        let tmp = TestTempDir::new("badcfg");
        let zero = AppLogger::new(LoggerConfig {
            logs_dir: tmp.0.clone(),
            max_file_bytes: 0,
            max_rotated_files: 1,
            debug_logging: false,
        });
        assert!(zero.is_err());

        // Creating a logs dir beneath a regular file must return LoggingFailed.
        fs::create_dir_all(&tmp.0).expect("mkdir");
        let blocking_file = tmp.0.join("not-a-dir");
        fs::write(&blocking_file, "block").expect("write file");
        let blocked = AppLogger::new(LoggerConfig::with_defaults(blocking_file.join("logs")));
        assert!(blocked.is_err());
        assert_eq!(
            blocked.err().expect("err").code,
            crate::error::ErrorCode::LoggingFailed
        );
    }

    #[test]
    fn bounds_oversized_component_borderline_size_and_tiny_limit_safely() {
        let tmp_comp = TestTempDir::new("hugecomp");
        let logger = AppLogger::new(LoggerConfig {
            logs_dir: tmp_comp.0.clone(),
            max_file_bytes: 200,
            max_rotated_files: 1,
            debug_logging: false,
        })
        .expect("logger init");

        let huge_component = "c".repeat(500);
        logger
            .log_event(LogLevel::Info, &huge_component, "evt", Some(7), None)
            .expect("log huge component");
        let content = fs::read_to_string(logger.current_log_path()).expect("read log");
        assert!(
            content.len() <= 200,
            "expected <= 200 bytes, got {}: {content}",
            content.len()
        );
        let parsed: serde_json::Value =
            serde_json::from_str(content.trim()).expect("valid JSON line");
        assert_eq!(parsed["truncated"], true);

        let tmp_border = TestTempDir::new("border100");
        let border_logger = AppLogger::new(LoggerConfig {
            logs_dir: tmp_border.0.clone(),
            max_file_bytes: 100,
            max_rotated_files: 1,
            debug_logging: false,
        })
        .expect("border logger");
        border_logger
            .log_event(LogLevel::Info, "c", "event_name!", Some(1), None)
            .expect("borderline entry");
        let border_content = fs::read_to_string(border_logger.current_log_path()).expect("read");
        assert!(
            border_content.len() <= 100,
            "expected <= 100 bytes, got {}: {border_content}",
            border_content.len()
        );
        let border_parsed: serde_json::Value =
            serde_json::from_str(border_content.trim()).expect("valid border JSON");
        assert_eq!(border_parsed["truncated"], true);

        let tmp_tiny = TestTempDir::new("tiny1");
        let tiny_logger = AppLogger::new(LoggerConfig {
            logs_dir: tmp_tiny.0.clone(),
            max_file_bytes: 1,
            max_rotated_files: 0,
            debug_logging: false,
        })
        .expect("tiny logger");
        tiny_logger
            .log_event(LogLevel::Info, "c", "e", Some(1), None)
            .expect("tiny entry must not panic");
        let tiny_content = fs::read_to_string(tiny_logger.current_log_path()).expect("read");
        let tiny_parsed: serde_json::Value =
            serde_json::from_str(tiny_content.trim()).expect("valid tiny JSON");
        assert_eq!(tiny_parsed["truncated"], true);
    }

    #[test]
    fn escapes_unicode_line_separators_in_jsonl() {
        let tmp = TestTempDir::new("unisep");
        let logger = AppLogger::new(LoggerConfig {
            logs_dir: tmp.0.clone(),
            max_file_bytes: 4096,
            max_rotated_files: 1,
            debug_logging: true,
        })
        .expect("logger init");

        let detail = "a\u{2028}b\u{2029}c\u{0085}d";
        logger
            .log_event(LogLevel::Info, "test", "sep", None, Some(detail))
            .expect("log unicode separators");
        let raw = fs::read_to_string(logger.current_log_path()).expect("read log");
        assert!(!raw.contains('\u{2028}'));
        assert!(!raw.contains('\u{2029}'));
        assert!(!raw.contains('\u{0085}'));
        assert!(raw.contains("\\u2028"));
        assert!(raw.contains("\\u2029"));
        assert!(raw.contains("\\u0085"));
        let parsed: serde_json::Value = serde_json::from_str(raw.trim()).expect("valid JSON");
        assert_eq!(parsed["detail"], detail);
    }
}
