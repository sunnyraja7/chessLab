// SPDX-License-Identifier: GPL-3.0-or-later

//! Chess.com PubAPI fetcher using JSON monthly archives (`rules == "chess"`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::header::{ACCEPT, ETAG, IF_NONE_MATCH, RETRY_AFTER, USER_AGENT};
use reqwest::{Client, StatusCode};
use serde::Deserialize;

use crate::error::{AppError, AppResult, ErrorCode};
use crate::pgn::normalize_result;

use super::{
    CHESSCOM_FRESHNESS_NOTE, EtagCache, EtagCacheEntry, FETCH_USER_AGENT, FetchGamesRequest,
    FetchGamesResult, FetchPlatform, FetchProgress, FetchedGamePreview, date_in_range,
    detect_my_color, ensure_body_within_limit, extract_pgn_tag, fetch_cancelled_error,
    http_status_error, map_reqwest_error, parse_iso_date, rate_limit_error, sleep_cancellable,
    time_class_matches_filter, unix_secs_to_iso_date, unknown_user_error, validate_allowed_url,
    validate_username,
};

const CHESSCOM_HOST: &str = "api.chess.com";
const CHESSCOM_LABEL: &str = "Chess.com";
const MAX_RATE_LIMIT_RETRIES: u32 = 3;
const MAX_RETRY_AFTER_SECS: u64 = 60;

#[derive(Debug, Deserialize)]
struct ChessComArchivesResponse {
    #[serde(default)]
    archives: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ChessComMonthlyResponse {
    #[serde(default)]
    games: Vec<ChessComGame>,
}

#[derive(Debug, Deserialize)]
struct ChessComPlayer {
    #[serde(default)]
    username: String,
    result: Option<String>,
    #[allow(dead_code)]
    rating: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ChessComGame {
    url: Option<String>,
    pgn: Option<String>,
    end_time: Option<i64>,
    time_control: Option<String>,
    time_class: Option<String>,
    #[allow(dead_code)]
    rated: Option<bool>,
    rules: Option<String>,
    white: Option<ChessComPlayer>,
    black: Option<ChessComPlayer>,
}

/// Builds the Chess.com archives index URL for a validated username.
pub fn archives_url(username: &str) -> AppResult<String> {
    let lower = validate_username(username)?;
    let url = format!("https://api.chess.com/pub/player/{lower}/games/archives");
    validate_allowed_url(&url)?;
    Ok(url)
}

/// Extracts `(year, month)` from a Chess.com monthly archive URL ending in `/YYYY/MM`.
#[must_use]
pub fn parse_archive_year_month(url: &str) -> Option<(i32, u32)> {
    let trimmed = url.trim().trim_end_matches('/');
    let mut parts = trimmed.rsplit('/');
    let month_str = parts.next()?;
    let year_str = parts.next()?;
    if month_str.len() != 2 || year_str.len() != 4 {
        return None;
    }
    let year: i32 = year_str.parse().ok()?;
    let month: u32 = month_str.parse().ok()?;
    if (1970..=9999).contains(&year) && (1..=12).contains(&month) {
        Some((year, month))
    } else {
        None
    }
}

/// Filters monthly archive URLs to those overlapping `[since_date, until_date]`
/// and orders them newest-month first.
#[must_use]
pub fn filter_archive_urls(
    urls: &[String],
    since_date: Option<&str>,
    until_date: Option<&str>,
) -> Vec<String> {
    let since_ym = since_date.and_then(parse_iso_date).map(|(y, m, _)| (y, m));
    let until_ym = until_date.and_then(parse_iso_date).map(|(y, m, _)| (y, m));

    let mut filtered: Vec<String> = urls
        .iter()
        .filter(|url| {
            if validate_allowed_url(url).is_err() {
                return false;
            }
            let Some(ym) = parse_archive_year_month(url) else {
                return true;
            };
            if let Some(s) = since_ym
                && ym < s
            {
                return false;
            }
            if let Some(u) = until_ym
                && ym > u
            {
                return false;
            }
            true
        })
        .cloned()
        .collect();

    // Fetch newest months first so users see recent games promptly.
    filtered.reverse();
    filtered
}

/// Parses a numeric `Retry-After` header value in seconds, capped politely at 60s.
#[must_use]
pub fn parse_retry_after_secs(header_val: Option<&str>) -> Option<u64> {
    let raw = header_val?.trim();
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secs: u64 = raw.parse().ok()?;
    Some(secs.clamp(1, MAX_RETRY_AFTER_SECS))
}

/// Computes polite exponential backoff seconds (2, 4, 8, 16, 32, capped at 60).
#[must_use]
pub fn backoff_delay_secs(attempt: u32) -> u64 {
    let exp = 1u64.checked_shl(attempt.saturating_add(1)).unwrap_or(60);
    exp.clamp(2, MAX_RETRY_AFTER_SECS)
}

/// Returns `true` when two HTTP ETag tokens match (supporting weak `W/` validators).
#[must_use]
pub fn etag_matches(cached_etag: &str, response_etag: Option<&str>) -> bool {
    let Some(incoming) = response_etag else {
        return false;
    };
    fn normalize(tag: &str) -> &str {
        let trimmed = tag.trim();
        trimmed.strip_prefix("W/").unwrap_or(trimmed).trim()
    }
    let a = normalize(cached_etag);
    let b = normalize(incoming);
    !a.is_empty() && a == b
}

fn derive_result(white_res: Option<&str>, black_res: Option<&str>, pgn: &str) -> &'static str {
    let is_draw = |r: &str| {
        matches!(
            r,
            "agreed"
                | "repetition"
                | "stalemate"
                | "insufficient"
                | "50move"
                | "timevsinsufficient"
        )
    };
    match (
        white_res.map(str::trim).map(str::to_ascii_lowercase),
        black_res.map(str::trim).map(str::to_ascii_lowercase),
    ) {
        (Some(w), _) if w == "win" => "1-0",
        (_, Some(b)) if b == "win" => "0-1",
        (Some(w), Some(b)) if is_draw(&w) || is_draw(&b) => "1/2-1/2",
        _ => normalize_result(extract_pgn_tag(pgn, "Result").as_deref()),
    }
}

/// Parses a single Chess.com monthly games JSON response into preview records.
pub fn parse_chesscom_monthly_json(
    json: &str,
    username: &str,
    since_date: Option<&str>,
    until_date: Option<&str>,
    time_control_filter: Option<&str>,
) -> AppResult<FetchGamesResult> {
    let parsed: ChessComMonthlyResponse = serde_json::from_str(json).map_err(|err| {
        AppError::new(
            ErrorCode::Io,
            "Chess.com returned an unexpected response format.",
            Some(err.to_string()),
            "Try fetching again later.",
        )
    })?;

    let mut games = Vec::new();
    let mut variants_skipped = 0usize;

    for game in parsed.games {
        let rules = game.rules.as_deref().unwrap_or("chess").trim();
        if !rules.eq_ignore_ascii_case("chess") {
            variants_skipped += 1;
            continue;
        }

        let Some(pgn) = game.pgn.filter(|s| !s.trim().is_empty()) else {
            continue;
        };

        let played_date = game.end_time.and_then(unix_secs_to_iso_date);
        if !date_in_range(played_date.as_deref(), since_date, until_date) {
            continue;
        }

        let time_class = game
            .time_class
            .unwrap_or_else(|| "unknown".to_owned())
            .to_ascii_lowercase();
        if !time_class_matches_filter(&time_class, time_control_filter) {
            continue;
        }

        let white = game.white.as_ref();
        let black = game.black.as_ref();
        let white_name = white.map(|p| p.username.as_str()).unwrap_or("");
        let black_name = black.map(|p| p.username.as_str()).unwrap_or("");
        let my_color = detect_my_color(username, white_name, black_name);

        let opponent = match my_color {
            "white" => black_name.to_owned(),
            "black" => white_name.to_owned(),
            _ => format!("{white_name} vs {black_name}"),
        };

        let result = derive_result(
            white.and_then(|p| p.result.as_deref()),
            black.and_then(|p| p.result.as_deref()),
            &pgn,
        );
        let url = game.url.unwrap_or_default();
        let id = if url.is_empty() {
            format!(
                "chesscom:{}:{}:{}",
                game.end_time.unwrap_or(0),
                white_name,
                black_name
            )
        } else {
            url.clone()
        };

        games.push(FetchedGamePreview {
            id,
            platform: FetchPlatform::ChessCom,
            url,
            played_date,
            opponent,
            my_color: my_color.to_owned(),
            result: result.to_owned(),
            time_control: game.time_control.unwrap_or_default(),
            time_class,
            pgn,
            already_imported: false,
        });
    }

    let total_found = games.len();
    Ok(FetchGamesResult {
        games,
        variants_skipped,
        total_found,
        warning_message: Some(CHESSCOM_FRESHNESS_NOTE.to_owned()),
    })
}

async fn read_bounded_text(mut response: reqwest::Response) -> AppResult<String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| map_reqwest_error(&err, CHESSCOM_HOST))?
    {
        ensure_body_within_limit(bytes.len(), chunk.len())?;
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|err| {
        AppError::new(
            ErrorCode::Io,
            "Chess.com returned invalid UTF-8 data.",
            Some(err.to_string()),
            "Try fetching again later.",
        )
    })
}

async fn get_json_with_etag(
    client: &Client,
    url: &str,
    username: &str,
    etag_cache: &mut EtagCache,
    cancel: &AtomicBool,
) -> AppResult<String> {
    validate_allowed_url(url)?;

    for attempt in 0..=MAX_RATE_LIMIT_RETRIES {
        if cancel.load(Ordering::Acquire) {
            return Err(fetch_cancelled_error());
        }

        let mut req = client
            .get(url)
            .header(USER_AGENT, FETCH_USER_AGENT)
            .header(ACCEPT, "application/json");
        if let Some(cached) = etag_cache.get(url)
            && !cached.etag.is_empty()
        {
            req = req.header(IF_NONE_MATCH, cached.etag.as_str());
        }

        let response = req
            .send()
            .await
            .map_err(|err| map_reqwest_error(&err, CHESSCOM_HOST))?;
        let status = response.status();

        if status == StatusCode::NOT_MODIFIED {
            if let Some(cached) = etag_cache.get(url) {
                return Ok(cached.body.clone());
            }
            return Err(AppError::new(
                ErrorCode::Io,
                "Chess.com returned 304 Not Modified without a cached copy.",
                Some(url.to_owned()),
                "Try fetching again.",
            ));
        }

        if status == StatusCode::NOT_FOUND {
            return Err(unknown_user_error(CHESSCOM_LABEL, username));
        }

        if status == StatusCode::TOO_MANY_REQUESTS {
            if attempt >= MAX_RATE_LIMIT_RETRIES {
                return Err(rate_limit_error(CHESSCOM_LABEL));
            }
            let retry_after = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok());
            let wait_secs =
                parse_retry_after_secs(retry_after).unwrap_or_else(|| backoff_delay_secs(attempt));
            if sleep_cancellable(Duration::from_secs(wait_secs), cancel).await {
                return Err(fetch_cancelled_error());
            }
            continue;
        }

        if !status.is_success() {
            return Err(http_status_error(CHESSCOM_LABEL, status.as_u16()));
        }

        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body = read_bounded_text(response).await?;

        if let Some(etag_value) = etag
            && !etag_value.trim().is_empty()
        {
            etag_cache.insert(
                url.to_owned(),
                EtagCacheEntry {
                    etag: etag_value,
                    body: body.clone(),
                },
            );
        }

        return Ok(body);
    }

    Err(rate_limit_error(CHESSCOM_LABEL))
}

/// Fetches a player's standard chess games serially from Chess.com PubAPI.
pub async fn fetch_chesscom_games<F>(
    client: &Client,
    request: &FetchGamesRequest,
    etag_cache: &mut EtagCache,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> AppResult<FetchGamesResult>
where
    F: FnMut(FetchProgress) + Send,
{
    let username = validate_username(&request.username)?;
    let index_url = archives_url(&username)?;

    on_progress(FetchProgress {
        platform: FetchPlatform::ChessCom,
        stage: "Loading monthly archives...".to_owned(),
        current: 0,
        total: 0,
        games_found: 0,
    });

    let index_json = get_json_with_etag(client, &index_url, &username, etag_cache, cancel).await?;
    let index: ChessComArchivesResponse = serde_json::from_str(&index_json).map_err(|err| {
        AppError::new(
            ErrorCode::Io,
            "Chess.com returned an unexpected archives list.",
            Some(err.to_string()),
            "Try fetching again later.",
        )
    })?;

    let monthly_urls = filter_archive_urls(
        &index.archives,
        request.since_date.as_deref(),
        request.until_date.as_deref(),
    );

    let total_months = monthly_urls.len();
    let mut all_games = Vec::new();
    let mut variants_skipped = 0usize;

    for (idx, month_url) in monthly_urls.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err(fetch_cancelled_error());
        }

        on_progress(FetchProgress {
            platform: FetchPlatform::ChessCom,
            stage: format!("Fetching archive {} of {}...", idx + 1, total_months),
            current: idx + 1,
            total: total_months,
            games_found: all_games.len(),
        });

        let month_json =
            get_json_with_etag(client, month_url, &username, etag_cache, cancel).await?;
        let parsed = parse_chesscom_monthly_json(
            &month_json,
            &username,
            request.since_date.as_deref(),
            request.until_date.as_deref(),
            request.time_control_filter.as_deref(),
        )?;
        variants_skipped += parsed.variants_skipped;
        all_games.extend(parsed.games);
    }

    // Sort newest games first.
    all_games.sort_by(|a, b| b.played_date.cmp(&a.played_date));
    let total_found = all_games.len();

    let warning_message = if variants_skipped > 0 {
        Some(format!(
            "{CHESSCOM_FRESHNESS_NOTE} Skipped {variants_skipped} non-standard variant game(s)."
        ))
    } else {
        Some(CHESSCOM_FRESHNESS_NOTE.to_owned())
    };

    Ok(FetchGamesResult {
        games: all_games,
        variants_skipped,
        total_found,
        warning_message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_MONTHLY_JSON: &str = r#"{
      "games": [
        {
          "url": "https://www.chess.com/game/live/1001",
          "pgn": "[Event \"Live Chess\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0",
          "end_time": 1767225600,
          "time_control": "600",
          "time_class": "rapid",
          "rated": true,
          "rules": "chess",
          "white": { "username": "SunnyRaja", "rating": 1450, "result": "win" },
          "black": { "username": "RivalOne", "rating": 1440, "result": "resigned" }
        },
        {
          "url": "https://www.chess.com/game/live/1002",
          "pgn": "[Event \"Live Chess\"]\n[Result \"0-1\"]\n\n1. d4 d5 0-1",
          "end_time": 1767312000,
          "time_control": "180+2",
          "time_class": "blitz",
          "rated": true,
          "rules": "chess",
          "white": { "username": "OtherUser", "rating": 1500, "result": "timeout" },
          "black": { "username": "sunnyraja", "rating": 1490, "result": "win" }
        },
        {
          "url": "https://www.chess.com/game/live/1003",
          "pgn": "[Event \"Live Chess\"]\n[Variant \"Chess960\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0",
          "end_time": 1767398400,
          "time_control": "300",
          "time_class": "blitz",
          "rated": true,
          "rules": "chess960",
          "white": { "username": "sunnyraja", "rating": 1400, "result": "win" },
          "black": { "username": "Opponent960", "rating": 1400, "result": "checkmated" }
        },
        {
          "url": "https://www.chess.com/game/live/1004",
          "pgn": "[Event \"Live Chess\"]\n[Result \"1/2-1/2\"]\n\n1. c4 c5 1/2-1/2",
          "end_time": 1764547200,
          "time_control": "600",
          "time_class": "rapid",
          "rated": false,
          "rules": "chess",
          "white": { "username": "sunnyraja", "rating": 1450, "result": "agreed" },
          "black": { "username": "DrawPal", "rating": 1455, "result": "agreed" }
        }
      ]
    }"#;

    #[test]
    fn parses_chesscom_json_skips_variants_and_detects_color() {
        let res = parse_chesscom_monthly_json(
            SAMPLE_MONTHLY_JSON,
            "SUNNYRAJA",
            Some("2026-01-01"),
            Some("2026-01-31"),
            None,
        )
        .expect("parse chesscom json");

        assert_eq!(res.variants_skipped, 1);
        assert_eq!(res.total_found, 2);
        assert_eq!(res.games[0].opponent, "RivalOne");
        assert_eq!(res.games[0].my_color, "white");
        assert_eq!(res.games[0].result, "1-0");
        assert_eq!(res.games[0].time_class, "rapid");
        assert_eq!(res.games[0].played_date.as_deref(), Some("2026-01-01"));

        assert_eq!(res.games[1].opponent, "OtherUser");
        assert_eq!(res.games[1].my_color, "black");
        assert_eq!(res.games[1].result, "0-1");
        assert_eq!(res.games[1].time_control, "180+2");
        assert_eq!(res.games[1].played_date.as_deref(), Some("2026-01-02"));
        assert!(
            res.warning_message
                .as_deref()
                .is_some_and(|m| m.contains("few hours"))
        );
    }

    #[test]
    fn filters_chesscom_by_time_class() {
        let res = parse_chesscom_monthly_json(
            SAMPLE_MONTHLY_JSON,
            "sunnyraja",
            None,
            None,
            Some("rapid"),
        )
        .expect("parse chesscom rapid");

        assert_eq!(res.total_found, 2);
        assert!(res.games.iter().all(|g| g.time_class == "rapid"));
        assert_eq!(res.games[1].result, "1/2-1/2");
    }

    #[test]
    fn filters_archive_urls_and_rejects_unapproved_hosts() {
        let urls = vec![
            "https://api.chess.com/pub/player/test/games/2025/11".to_owned(),
            "https://api.chess.com/pub/player/test/games/2025/12".to_owned(),
            "https://api.chess.com/pub/player/test/games/2026/01".to_owned(),
            "https://evil.example/pub/player/test/games/2026/01".to_owned(),
        ];
        let picked = filter_archive_urls(&urls, Some("2025-12-10"), Some("2026-01-15"));
        assert_eq!(
            picked,
            vec![
                "https://api.chess.com/pub/player/test/games/2026/01".to_owned(),
                "https://api.chess.com/pub/player/test/games/2025/12".to_owned(),
            ]
        );
    }

    #[test]
    fn retry_after_backoff_and_etag_matching_behave_politely() {
        assert_eq!(parse_retry_after_secs(Some("7")), Some(7));
        assert_eq!(parse_retry_after_secs(Some("999")), Some(60));
        assert_eq!(
            parse_retry_after_secs(Some("Wed, 21 Oct 2026 07:28:00 GMT")),
            None
        );
        assert_eq!(backoff_delay_secs(0), 2);
        assert_eq!(backoff_delay_secs(1), 4);
        assert_eq!(backoff_delay_secs(10), 60);

        assert!(etag_matches("\"abc123\"", Some("\"abc123\"")));
        assert!(etag_matches("W/\"abc123\"", Some("\"abc123\"")));
        assert!(!etag_matches("\"abc123\"", Some("\"xyz789\"")));
        assert!(!etag_matches("\"abc123\"", None));
    }
}
