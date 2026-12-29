// SPDX-License-Identifier: GPL-3.0-or-later

//! Online game fetcher for Chess.com and Lichess (`api.chess.com` and `lichess.org` only).
//!
//! All requests are strictly serial (one at a time), carry a descriptive `User-Agent`,
//! enforce an HTTPS host allowlist (including across redirects), and honour cancellation.

pub mod chesscom;
pub mod lichess;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::header::USER_AGENT;
use reqwest::{Client, redirect::Policy};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::pgn::{ImportLimits, parse_pgn_str};

/// Strictly allowed external HTTPS hosts for online game fetching.
pub const ALLOWED_HOSTS: [&str; 2] = ["api.chess.com", "lichess.org"];

/// Descriptive User-Agent required by Chess.com PubAPI guidelines.
pub const FETCH_USER_AGENT: &str =
    "CHESSLAB/0.1.0 (local-first desktop chess coach; https://github.com/sunnyraja7/chessLab)";

/// Upper bound on downloaded response payload size (64 MiB).
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

/// Freshness notice shown for Chess.com game fetches.
pub const CHESSCOM_FRESHNESS_NOTE: &str =
    "New Chess.com games can take a few hours to appear.";

/// Maximum HTTP redirects followed per request.
const MAX_REDIRECT_HOPS: usize = 5;

/// Sleep slice used to stay responsive to cancellation during backoff waits.
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Supported online chess platforms for fetching games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum FetchPlatform {
    ChessCom,
    Lichess,
}

impl FetchPlatform {
    /// Canonical platform label matching `games.platform` in SQLite.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ChessCom => "chess.com",
            Self::Lichess => "lichess",
        }
    }

    /// Maps an `identities.platform` string into a supported fetch platform.
    #[must_use]
    pub fn from_identity_platform(raw: &str) -> Option<Self> {
        let lower = raw.trim().to_ascii_lowercase();
        match lower.as_str() {
            "chess.com" | "chesscom" | "chess_com" => Some(Self::ChessCom),
            "lichess" | "lichess.org" => Some(Self::Lichess),
            _ => None,
        }
    }
}

/// Request parameters for fetching a user's games from Chess.com or Lichess.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FetchGamesRequest {
    pub platform: FetchPlatform,
    pub username: String,
    /// Optional inclusive start date in ISO `YYYY-MM-DD` format.
    pub since_date: Option<String>,
    /// Optional inclusive end date in ISO `YYYY-MM-DD` format.
    pub until_date: Option<String>,
    /// Optional filter: `"all"`, `"bullet"`, `"blitz"`, `"rapid"`, `"classical"`, or `"daily"`.
    pub time_control_filter: Option<String>,
}

/// Lightweight preview of a single fetched game shown before importing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FetchedGamePreview {
    pub id: String,
    pub platform: FetchPlatform,
    pub url: String,
    pub played_date: Option<String>,
    pub opponent: String,
    /// `"white"`, `"black"`, or `"unknown"`.
    pub my_color: String,
    /// Normalized PGN result: `"1-0"`, `"0-1"`, `"1/2-1/2"`, or `"*"`.
    pub result: String,
    pub time_control: String,
    pub time_class: String,
    pub pgn: String,
    pub already_imported: bool,
}

/// Aggregated result returned from a Chess.com or Lichess fetch run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FetchGamesResult {
    pub games: Vec<FetchedGamePreview>,
    pub variants_skipped: usize,
    pub total_found: usize,
    pub warning_message: Option<String>,
}

/// Progress snapshot emitted during serial archive/stream fetching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FetchProgress {
    pub platform: FetchPlatform,
    pub stage: String,
    pub current: usize,
    pub total: usize,
    pub games_found: usize,
}

/// Cached ETag response body keyed by exact request URL.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EtagCacheEntry {
    pub etag: String,
    pub body: String,
}

/// In-memory ETag / `If-None-Match` cache for conditional GET requests.
pub type EtagCache = HashMap<String, EtagCacheEntry>;

/// Validates that `raw` is an HTTPS URL pointing exclusively to an allowed host.
///
/// Rejects non-HTTPS schemes, userinfo (`@`), backslashes, non-443 ports, and
/// any host outside [`ALLOWED_HOSTS`].
pub fn validate_allowed_url(raw: &str) -> AppResult<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || b == b'\\')
    {
        return Err(blocked_host_error(raw));
    }

    let Some(after_scheme) = trimmed.strip_prefix("https://") else {
        return Err(blocked_host_error(raw));
    };

    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    if authority.is_empty() || authority.contains('@') || authority.contains('[') {
        return Err(blocked_host_error(raw));
    }

    let host = match authority.split_once(':') {
        Some((h, port)) => {
            if port != "443" {
                return Err(blocked_host_error(raw));
            }
            h
        }
        None => authority,
    };

    let host_lower = host.to_ascii_lowercase();
    if ALLOWED_HOSTS.contains(&host_lower.as_str()) {
        Ok(())
    } else {
        Err(blocked_host_error(raw))
    }
}

fn blocked_host_error(url: &str) -> AppError {
    AppError::new(
        ErrorCode::InvalidInput,
        "Blocked request to an unapproved host.",
        Some(url.to_owned()),
        "CHESSLAB only connects to https://api.chess.com and https://lichess.org.",
    )
}

/// Validates and normalizes a Chess.com or Lichess username.
pub fn validate_username(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_input(
            "Enter a username before fetching games.",
            None::<String>,
        ));
    }
    if trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::invalid_input(
            "Username contains unsupported characters.",
            Some(trimmed.to_owned()),
        ));
    }
    Ok(trimmed.to_ascii_lowercase())
}

/// Builds a shared `reqwest::Client` configured with allowlisted redirects and User-Agent.
pub fn build_http_client() -> AppResult<Client> {
    let redirect_policy = Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECT_HOPS {
            return attempt.error("Too many redirects.");
        }
        match validate_allowed_url(attempt.url().as_str()) {
            Ok(()) => attempt.follow(),
            Err(_) => attempt.error("Redirect to unapproved host blocked."),
        }
    });

    Client::builder()
        .user_agent(FETCH_USER_AGENT)
        .redirect(redirect_policy)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|err| {
            AppError::new(
                ErrorCode::Io,
                "Could not initialize the HTTP client.",
                Some(err.to_string()),
                "Restart CHESSLAB and try fetching again.",
            )
        })
}

/// Returns a standard cancellation error for user-cancelled fetches.
#[must_use]
pub fn fetch_cancelled_error() -> AppError {
    AppError::new(
        ErrorCode::InvalidInput,
        "Game fetch was cancelled.",
        Some("cancelled_by_user"),
        "Start a new fetch whenever you are ready.",
    )
}

/// Maps `reqwest::Error` values into clear, friendly `AppError` messages.
#[must_use]
pub fn map_reqwest_error(err: &reqwest::Error, host: &str) -> AppError {
    if err.is_timeout() {
        return AppError::new(
            ErrorCode::Io,
            format!("Connection to {host} timed out."),
            Some(err.to_string()),
            "Check your internet connection and try again.",
        );
    }
    if err.is_connect() {
        return AppError::new(
            ErrorCode::Io,
            format!("Could not reach {host}. You appear to be offline."),
            Some(err.to_string()),
            "Check your internet connection and retry.",
        );
    }
    if err.is_redirect() {
        return AppError::new(
            ErrorCode::InvalidInput,
            format!("Blocked an unsafe redirect while contacting {host}."),
            Some(err.to_string()),
            "Try again later. CHESSLAB only connects to api.chess.com and lichess.org.",
        );
    }
    AppError::new(
        ErrorCode::Io,
        format!("Failed to download games from {host}."),
        Some(err.to_string()),
        "Check your internet connection and try again.",
    )
}

/// Maps an HTTP `429 Too Many Requests` error into a friendly retryable message.
#[must_use]
pub fn rate_limit_error(platform_label: &str) -> AppError {
    AppError::new(
        ErrorCode::Io,
        format!("{platform_label} rate-limited this request. Please wait a minute and try again."),
        Some("http_429"),
        "Wait about 60 seconds before fetching again.",
    )
}

/// Maps an HTTP `404 Not Found` error into a friendly unknown-user message.
#[must_use]
pub fn unknown_user_error(platform_label: &str, username: &str) -> AppError {
    AppError::new(
        ErrorCode::NotFound,
        format!("{platform_label} user '{username}' was not found."),
        Some("http_404"),
        "Double-check the spelling of the username and try again.",
    )
}

/// Maps an unexpected non-2xx HTTP status into a friendly error.
#[must_use]
pub fn http_status_error(platform_label: &str, status_code: u16) -> AppError {
    AppError::new(
        ErrorCode::Io,
        format!("{platform_label} returned an unexpected error (HTTP {status_code})."),
        Some(format!("http_{status_code}")),
        "Try again in a moment.",
    )
}

/// Sleeps for `duration` while polling `cancel`; returns `true` if cancelled early.
pub async fn sleep_cancellable(duration: Duration, cancel: &AtomicBool) -> bool {
    let deadline = tokio::time::Instant::now() + duration;
    loop {
        if cancel.load(Ordering::Acquire) {
            return true;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return false;
        }
        let remaining = deadline.saturating_duration_since(now);
        tokio::time::sleep(remaining.min(CANCEL_POLL_INTERVAL)).await;
    }
}

/// Ensures `buf` stays within [`MAX_BODY_BYTES`] when reading streamed chunks.
pub fn ensure_body_within_limit(current_len: usize, incoming_len: usize) -> AppResult<()> {
    if current_len.saturating_add(incoming_len) > MAX_BODY_BYTES {
        return Err(AppError::new(
            ErrorCode::Io,
            "Response from the chess server exceeded the maximum safe size limit.",
            Some(format!("max_body_bytes={MAX_BODY_BYTES}")),
            "Choose a shorter date range and fetch again.",
        ));
    }
    Ok(())
}

/// Builds a `User-Agent` header value reference helper check.
#[must_use]
pub fn user_agent_header() -> (&'static str, &'static str) {
    (USER_AGENT.as_str(), FETCH_USER_AGENT)
}

/// Parses an ISO date (`YYYY-MM-DD`) into `(year, month, day)`.
#[must_use]
pub fn parse_iso_date(raw: &str) -> Option<(i32, u32, u32)> {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i32 = trimmed.get(0..4)?.parse().ok()?;
    let month: u32 = trimmed.get(5..7)?.parse().ok()?;
    let day: u32 = trimmed.get(8..10)?.parse().ok()?;
    if year < 1970 || !(1..=12).contains(&month) {
        return None;
    }
    let max_day = days_in_month(year, month);
    if !(1..=max_day).contains(&day) {
        return None;
    }
    Some((year, month, day))
}

const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Converts civil date `(year, month, day)` to days since `1970-01-01`
/// (Howard Hinnant's algorithm).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts days since `1970-01-01` to civil date `(year, month, day)`.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (
        i32::try_from(year).unwrap_or(1970),
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// Converts Unix timestamp in seconds to ISO `YYYY-MM-DD` (UTC).
#[must_use]
pub fn unix_secs_to_iso_date(secs: i64) -> Option<String> {
    if secs < 0 {
        return None;
    }
    let days = secs.div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// Converts ISO `YYYY-MM-DD` to Unix timestamp in milliseconds at `00:00:00.000 UTC`.
#[must_use]
pub fn iso_date_to_unix_ms_start(raw: &str) -> Option<i64> {
    let (year, month, day) = parse_iso_date(raw)?;
    let days = days_from_civil(year, month, day);
    days.checked_mul(86_400)?.checked_mul(1_000)
}

/// Converts ISO `YYYY-MM-DD` to Unix timestamp in milliseconds at `23:59:59.999 UTC`.
#[must_use]
pub fn iso_date_to_unix_ms_end(raw: &str) -> Option<i64> {
    iso_date_to_unix_ms_start(raw)?.checked_add(86_399_999)
}

/// Returns `true` when `played` (ISO `YYYY-MM-DD`) falls within `[since, until]` inclusive.
#[must_use]
pub fn date_in_range(played: Option<&str>, since: Option<&str>, until: Option<&str>) -> bool {
    let since_clean = since.map(str::trim).filter(|s| !s.is_empty());
    let until_clean = until.map(str::trim).filter(|s| !s.is_empty());
    if since_clean.is_none() && until_clean.is_none() {
        return true;
    }
    let Some(date) = played else {
        return false;
    };
    if let Some(s) = since_clean
        && date < s
    {
        return false;
    }
    if let Some(u) = until_clean
        && date > u
    {
        return false;
    }
    true
}

/// Returns `true` when a game's `time_class` matches the requested filter.
#[must_use]
pub fn time_class_matches_filter(time_class: &str, filter: Option<&str>) -> bool {
    let Some(raw) = filter else {
        return true;
    };
    let norm = raw.trim().to_ascii_lowercase();
    if norm.is_empty() || norm == "all" {
        return true;
    }
    let game_class = time_class.trim().to_ascii_lowercase();
    if norm == "daily" || norm == "correspondence" {
        return game_class == "daily" || game_class == "correspondence";
    }
    game_class == norm
}

/// Determines the owner's colour (`"white"`, `"black"`, or `"unknown"`) case-insensitively.
#[must_use]
pub fn detect_my_color(username: &str, white: &str, black: &str) -> &'static str {
    let target = username.trim();
    if target.eq_ignore_ascii_case(white.trim()) {
        "white"
    } else if target.eq_ignore_ascii_case(black.trim()) {
        "black"
    } else {
        "unknown"
    }
}

/// Extracts a PGN header tag value (`[Name "value"]`) without full movetext parsing.
#[must_use]
pub fn extract_pgn_tag(pgn: &str, tag_name: &str) -> Option<String> {
    for line in pgn.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            // Headers precede the first blank line in valid PGN.
            continue;
        }
        if !trimmed.starts_with('[') {
            break;
        }
        let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
            continue;
        };
        let mut parts = inner.splitn(2, char::is_whitespace);
        let name = parts.next()?.trim();
        if !name.eq_ignore_ascii_case(tag_name) {
            continue;
        }
        let rest = parts.next()?.trim();
        let unquoted = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"'))?;
        let unescaped = unquoted.replace("\\\"", "\"").replace("\\\\", "\\");
        return Some(unescaped);
    }
    None
}

/// Marks fetched previews whose game already exists in the local SQLite database.
///
/// Checks active (non-deleted) rows first by `site_link`, then by canonical PGN
/// `identity_hash` when `site_link` is absent or unmatched.
pub fn check_already_imported(
    conn: &Connection,
    games: &mut [FetchedGamePreview],
) -> AppResult<usize> {
    let mut by_site_stmt = conn
        .prepare_cached("SELECT 1 FROM games WHERE deleted_at IS NULL AND site_link = ?1 LIMIT 1")
        .map_err(|err| map_rusqlite_error(err, "prepare site_link duplicate check"))?;
    let mut by_identity_stmt = conn
        .prepare_cached(
            "SELECT 1 FROM games WHERE deleted_at IS NULL AND identity_hash = ?1 LIMIT 1",
        )
        .map_err(|err| map_rusqlite_error(err, "prepare identity_hash duplicate check"))?;

    let limits = ImportLimits::default();
    let mut matched = 0usize;

    for game in games.iter_mut() {
        game.already_imported = false;

        if !game.url.trim().is_empty() {
            let found: Option<i64> = by_site_stmt
                .query_row([game.url.trim()], |row| row.get(0))
                .optional()
                .map_err(|err| map_rusqlite_error(err, "query site_link duplicate check"))?;
            if found.is_some() {
                game.already_imported = true;
                matched += 1;
                continue;
            }
        }

        if !game.pgn.trim().is_empty()
            && let Ok(batch) = parse_pgn_str(&game.pgn, &limits)
            && let Some(parsed) = batch.games.first()
        {
            let found: Option<i64> = by_identity_stmt
                .query_row([parsed.hashes.identity_hash.as_str()], |row| row.get(0))
                .optional()
                .map_err(|err| map_rusqlite_error(err, "query identity_hash duplicate check"))?;
            if found.is_some() {
                game.already_imported = true;
                matched += 1;
            }
        }
    }

    Ok(matched)
}

/// Dispatches a fetch request to either Chess.com PubAPI or the Lichess API.
pub async fn fetch_games<F>(
    client: &Client,
    request: &FetchGamesRequest,
    etag_cache: &mut EtagCache,
    cancel: &AtomicBool,
    on_progress: F,
) -> AppResult<FetchGamesResult>
where
    F: FnMut(FetchProgress) + Send,
{
    match request.platform {
        FetchPlatform::ChessCom => {
            chesscom::fetch_chesscom_games(client, request, etag_cache, cancel, on_progress).await
        }
        FetchPlatform::Lichess => {
            lichess::fetch_lichess_games(client, request, cancel, on_progress).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_allowlist_accepts_only_official_https_endpoints() {
        assert!(validate_allowed_url(
            "https://api.chess.com/pub/player/hikaru/games/archives"
        )
        .is_ok());
        assert!(validate_allowed_url("https://api.chess.com:443/pub/player/a/games/2026/01")
            .is_ok());
        assert!(validate_allowed_url("https://lichess.org/api/games/user/drnykterstein").is_ok());

        // Reject HTTP, foreign hosts, subdomains, userinfo, custom ports, and backslashes.
        let rejected = [
            "http://api.chess.com/pub/player/hikaru/games/archives",
            "http://lichess.org/api/games/user/test",
            "https://evil.example/api.chess.com",
            "https://api.chess.com.evil.example/pub",
            "https://sub.lichess.org/api/games/user/test",
            "https://api.chess.com@evil.example/pub",
            "https://api.chess.com:8443/pub/player/a/games/archives",
            "https://api.chess.com\\@evil.example/pub",
            "file:///etc/passwd",
            "",
        ];
        for bad in rejected {
            assert!(
                validate_allowed_url(bad).is_err(),
                "expected rejection for {bad}"
            );
        }
    }

    #[test]
    fn username_validation_lowercases_and_blocks_traversal() {
        assert_eq!(
            validate_username("  Hikaru_123  ").expect("valid username"),
            "hikaru_123"
        );
        assert!(validate_username("").is_err());
        assert!(validate_username("../admin").is_err());
        assert!(validate_username("user?foo=bar").is_err());
        assert!(validate_username("has space").is_err());
    }

    #[test]
    fn date_conversions_and_range_checks_match_utc() {
        assert_eq!(unix_secs_to_iso_date(0).as_deref(), Some("1970-01-01"));
        assert_eq!(
            unix_secs_to_iso_date(1_767_225_600).as_deref(),
            Some("2026-01-01")
        );
        assert_eq!(
            iso_date_to_unix_ms_start("2026-01-01"),
            Some(1_767_225_600_000)
        );
        assert_eq!(
            iso_date_to_unix_ms_end("2026-01-01"),
            Some(1_767_311_999_999)
        );
        assert!(date_in_range(
            Some("2026-02-15"),
            Some("2026-02-01"),
            Some("2026-02-28")
        ));
        assert!(!date_in_range(
            Some("2026-01-31"),
            Some("2026-02-01"),
            Some("2026-02-28")
        ));
        assert!(date_in_range(None, None, None));
        assert!(!date_in_range(None, Some("2026-01-01"), None));
    }

    #[test]
    fn detect_my_color_is_case_insensitive() {
        assert_eq!(detect_my_color("SunnyRaja", "sunnyraja", "bob"), "white");
        assert_eq!(detect_my_color("SUNNYRAJA", "alice", "sunnyraja"), "black");
        assert_eq!(detect_my_color("other", "alice", "bob"), "unknown");
    }

    #[test]
    fn error_mapping_produces_friendly_messages() {
        let not_found = unknown_user_error("Chess.com", "ghost");
        assert_eq!(not_found.code, ErrorCode::NotFound);
        assert!(not_found.message.contains("ghost"));

        let limited = rate_limit_error("Lichess");
        assert!(limited.message.to_lowercase().contains("rate-limited"));
    }

    #[test]
    fn check_already_imported_matches_site_link_and_identity_hash() {
        let conn = Connection::open_in_memory().expect("open memory db");
        conn.execute_batch(
            "CREATE TABLE games (
               id INTEGER PRIMARY KEY,
               site_link TEXT,
               identity_hash TEXT NOT NULL,
               deleted_at TEXT
             );",
        )
        .expect("create games table");

        let sample_pgn = "\
[Event \"Live Chess\"]
[Site \"https://www.chess.com/game/live/12345\"]
[Date \"2026.01.10\"]
[White \"Alice\"]
[Black \"Bob\"]
[Result \"1-0\"]

1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 1-0";
        let parsed = parse_pgn_str(sample_pgn, &ImportLimits::default())
            .expect("parse sample")
            .games
            .into_iter()
            .next()
            .expect("one game");

        conn.execute(
            "INSERT INTO games (site_link, identity_hash, deleted_at) VALUES (?1, ?2, NULL)",
            ["https://www.chess.com/game/live/99999", "deadbeef"],
        )
        .expect("insert site_link row");
        conn.execute(
            "INSERT INTO games (site_link, identity_hash, deleted_at) VALUES (NULL, ?1, NULL)",
            [parsed.hashes.identity_hash.as_str()],
        )
        .expect("insert identity_hash row");

        let mut previews = vec![
            FetchedGamePreview {
                id: "1".to_owned(),
                platform: FetchPlatform::ChessCom,
                url: "https://www.chess.com/game/live/99999".to_owned(),
                played_date: Some("2026-01-01".to_owned()),
                opponent: "Bob".to_owned(),
                my_color: "white".to_owned(),
                result: "1-0".to_owned(),
                time_control: "600".to_owned(),
                time_class: "rapid".to_owned(),
                pgn: String::new(),
                already_imported: false,
            },
            FetchedGamePreview {
                id: "2".to_owned(),
                platform: FetchPlatform::ChessCom,
                url: "https://www.chess.com/game/live/12345".to_owned(),
                played_date: Some("2026-01-10".to_owned()),
                opponent: "Bob".to_owned(),
                my_color: "white".to_owned(),
                result: "1-0".to_owned(),
                time_control: "600".to_owned(),
                time_class: "rapid".to_owned(),
                pgn: sample_pgn.to_owned(),
                already_imported: false,
            },
            FetchedGamePreview {
                id: "3".to_owned(),
                platform: FetchPlatform::ChessCom,
                url: "https://www.chess.com/game/live/77777".to_owned(),
                played_date: Some("2026-01-12".to_owned()),
                opponent: "Carol".to_owned(),
                my_color: "black".to_owned(),
                result: "0-1".to_owned(),
                time_control: "180".to_owned(),
                time_class: "blitz".to_owned(),
                pgn: String::new(),
                already_imported: false,
            },
        ];

        let count = check_already_imported(&conn, &mut previews).expect("check duplicates");
        assert_eq!(count, 2);
        assert!(previews[0].already_imported);
        assert!(previews[1].already_imported);
        assert!(!previews[2].already_imported);
    }
}
