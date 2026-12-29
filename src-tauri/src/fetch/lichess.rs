// SPDX-License-Identifier: GPL-3.0-or-later

//! Lichess API game fetcher streaming `application/x-chess-pgn`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use reqwest::header::{ACCEPT, USER_AGENT};
use reqwest::{Client, StatusCode};

use crate::error::{AppError, AppResult, ErrorCode};
use crate::pgn::{normalize_result, parse_pgn_date, unsupported_variant_name};

use super::{
    FETCH_USER_AGENT, FetchGamesRequest, FetchGamesResult, FetchPlatform, FetchProgress,
    FetchedGamePreview, date_in_range, detect_my_color, ensure_body_within_limit,
    extract_pgn_tag, fetch_cancelled_error, http_status_error, iso_date_to_unix_ms_end,
    iso_date_to_unix_ms_start, map_reqwest_error, rate_limit_error, sleep_cancellable,
    time_class_matches_filter, unknown_user_error, validate_allowed_url, validate_username,
};

const LICHESS_HOST: &str = "lichess.org";
const LICHESS_LABEL: &str = "Lichess";
const LICHESS_RATE_LIMIT_WAIT_SECS: u64 = 60;

/// Maps UI time-control filter names to Lichess `perfType` query values.
#[must_use]
pub fn map_perf_type_csv(filter: Option<&str>) -> Option<String> {
    let raw = filter?.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("all") {
        return None;
    }
    let mut mapped = Vec::new();
    for token in raw.split(',') {
        match token.trim().to_ascii_lowercase().as_str() {
            "bullet" => mapped.push("bullet"),
            "ultrabullet" => mapped.push("ultraBullet"),
            "blitz" => mapped.push("blitz"),
            "rapid" => mapped.push("rapid"),
            "classical" => mapped.push("classical"),
            "daily" | "correspondence" => mapped.push("correspondence"),
            _ => {}
        }
    }
    if mapped.is_empty() {
        None
    } else {
        Some(mapped.join(","))
    }
}

/// Builds the Lichess streamed PGN API URL with millisecond `since`/`until` bounds.
pub fn build_lichess_games_url(request: &FetchGamesRequest) -> AppResult<String> {
    let username = validate_username(&request.username)?;
    let mut url = format!(
        "https://lichess.org/api/games/user/{username}?clocks=true&opening=true&evals=false"
    );

    if let Some(since_ms) = request
        .since_date
        .as_deref()
        .and_then(iso_date_to_unix_ms_start)
    {
        url.push_str(&format!("&since={since_ms}"));
    }
    if let Some(until_ms) = request
        .until_date
        .as_deref()
        .and_then(iso_date_to_unix_ms_end)
    {
        url.push_str(&format!("&until={until_ms}"));
    }
    if let Some(perf_csv) = map_perf_type_csv(request.time_control_filter.as_deref()) {
        url.push_str(&format!("&perfType={perf_csv}"));
    }

    validate_allowed_url(&url)?;
    Ok(url)
}

/// Splits a multi-game Lichess PGN stream into individual game blocks.
#[must_use]
pub fn split_pgn_games(pgn_text: &str) -> Vec<String> {
    let mut games = Vec::new();
    let mut current = String::new();
    let mut in_brace_comment = false;
    let mut saw_blank = false;

    for line in pgn_text.split_inclusive('\n') {
        let trimmed = line.trim();
        let starts_event = !in_brace_comment
            && trimmed.starts_with('[')
            && trimmed
                .as_bytes()
                .get(1..6)
                .is_some_and(|s| s.eq_ignore_ascii_case(b"event"))
            && trimmed
                .as_bytes()
                .get(6)
                .is_some_and(|b| *b == b' ' || *b == b'\t');

        if starts_event && !current.trim().is_empty() && saw_blank {
            games.push(current.trim().to_owned());
            current.clear();
            saw_blank = false;
        }

        if trimmed.is_empty() {
            if !current.trim().is_empty() {
                saw_blank = true;
            }
        } else {
            saw_blank = false;
            for ch in trimmed.chars() {
                if in_brace_comment {
                    if ch == '}' {
                        in_brace_comment = false;
                    }
                } else if ch == '{' {
                    in_brace_comment = true;
                } else if ch == ';' {
                    break;
                }
            }
        }

        current.push_str(line);
    }

    if !current.trim().is_empty() {
        games.push(current.trim().to_owned());
    }

    games
}

fn infer_time_class(event_tag: Option<&str>, speed_tag: Option<&str>, tc: &str) -> String {
    for candidate in [speed_tag, event_tag].into_iter().flatten() {
        let lower = candidate.to_ascii_lowercase();
        if lower.contains("ultrabullet") || lower.contains("bullet") {
            return "bullet".to_owned();
        }
        if lower.contains("blitz") {
            return "blitz".to_owned();
        }
        if lower.contains("rapid") {
            return "rapid".to_owned();
        }
        if lower.contains("classical") {
            return "classical".to_owned();
        }
        if lower.contains("correspondence") || lower.contains("daily") {
            return "daily".to_owned();
        }
    }

    let trimmed = tc.trim();
    if trimmed == "-" || trimmed.eq_ignore_ascii_case("correspondence") {
        return "daily".to_owned();
    }
    if let Some((base_str, inc_str)) = trimmed.split_once('+')
        && let (Ok(base), Ok(inc)) = (base_str.trim().parse::<u64>(), inc_str.trim().parse::<u64>())
    {
        let est = base.saturating_add(inc.saturating_mul(40));
        return if est < 180 {
            "bullet"
        } else if est < 480 {
            "blitz"
        } else if est < 1_500 {
            "rapid"
        } else {
            "classical"
        }
        .to_owned();
    }

    "unknown".to_owned()
}

/// Parses a recorded or streamed Lichess PGN payload into preview entries.
#[must_use]
pub fn parse_lichess_pgn_stream(
    pgn_text: &str,
    username: &str,
    since_date: Option<&str>,
    until_date: Option<&str>,
    time_control_filter: Option<&str>,
) -> FetchGamesResult {
    let blocks = split_pgn_games(pgn_text);
    let mut games = Vec::new();
    let mut variants_skipped = 0usize;

    for (idx, block) in blocks.into_iter().enumerate() {
        let variant = extract_pgn_tag(&block, "Variant");
        if unsupported_variant_name(variant.as_deref()).is_some() {
            variants_skipped += 1;
            continue;
        }

        let date_raw = extract_pgn_tag(&block, "UTCDate")
            .or_else(|| extract_pgn_tag(&block, "Date"));
        let played_date = date_raw.as_deref().and_then(parse_pgn_date);
        if !date_in_range(played_date.as_deref(), since_date, until_date) {
            continue;
        }

        let time_control = extract_pgn_tag(&block, "TimeControl").unwrap_or_default();
        let event_tag = extract_pgn_tag(&block, "Event");
        let speed_tag = extract_pgn_tag(&block, "Speed");
        let time_class = infer_time_class(
            event_tag.as_deref(),
            speed_tag.as_deref(),
            &time_control,
        );
        if !time_class_matches_filter(&time_class, time_control_filter) {
            continue;
        }

        let white = extract_pgn_tag(&block, "White").unwrap_or_default();
        let black = extract_pgn_tag(&block, "Black").unwrap_or_default();
        let my_color = detect_my_color(username, &white, &black);
        let opponent = match my_color {
            "white" => black.clone(),
            "black" => white.clone(),
            _ => format!("{white} vs {black}"),
        };
        let result = normalize_result(extract_pgn_tag(&block, "Result").as_deref()).to_owned();
        let site = extract_pgn_tag(&block, "Site").unwrap_or_default();
        let id = if site.is_empty() {
            format!("lichess:{idx}:{white}:{black}")
        } else {
            site.clone()
        };

        games.push(FetchedGamePreview {
            id,
            platform: FetchPlatform::Lichess,
            url: site,
            played_date,
            opponent,
            my_color: my_color.to_owned(),
            result,
            time_control,
            time_class,
            pgn: block,
            already_imported: false,
        });
    }

    games.sort_by(|a, b| b.played_date.cmp(&a.played_date));
    let total_found = games.len();
    let warning_message = if variants_skipped > 0 {
        Some(format!(
            "Skipped {variants_skipped} non-standard variant game(s)."
        ))
    } else {
        None
    };

    FetchGamesResult {
        games,
        variants_skipped,
        total_found,
        warning_message,
    }
}

/// Fetches a user's standard chess games from Lichess as a single serial PGN stream.
///
/// On HTTP `429`, waits a full 60 seconds (cancel-aware) before retrying once.
pub async fn fetch_lichess_games<F>(
    client: &Client,
    request: &FetchGamesRequest,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> AppResult<FetchGamesResult>
where
    F: FnMut(FetchProgress) + Send,
{
    let username = validate_username(&request.username)?;
    let url = build_lichess_games_url(request)?;
    validate_allowed_url(&url)?;

    for attempt in 0..=1u8 {
        if cancel.load(Ordering::Acquire) {
            return Err(fetch_cancelled_error());
        }

        on_progress(FetchProgress {
            platform: FetchPlatform::Lichess,
            stage: if attempt == 0 {
                "Connecting to Lichess...".to_owned()
            } else {
                "Retrying Lichess request...".to_owned()
            },
            current: 0,
            total: 0,
            games_found: 0,
        });

        let mut response = client
            .get(&url)
            .header(USER_AGENT, FETCH_USER_AGENT)
            .header(ACCEPT, "application/x-chess-pgn")
            .send()
            .await
            .map_err(|err| map_reqwest_error(&err, LICHESS_HOST))?;

        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(unknown_user_error(LICHESS_LABEL, &username));
        }

        if status == StatusCode::TOO_MANY_REQUESTS {
            if attempt >= 1 {
                return Err(rate_limit_error(LICHESS_LABEL));
            }
            on_progress(FetchProgress {
                platform: FetchPlatform::Lichess,
                stage: "Lichess rate limit reached — waiting 60s before retry...".to_owned(),
                current: 0,
                total: 0,
                games_found: 0,
            });
            if sleep_cancellable(Duration::from_secs(LICHESS_RATE_LIMIT_WAIT_SECS), cancel).await {
                return Err(fetch_cancelled_error());
            }
            continue;
        }

        if !status.is_success() {
            return Err(http_status_error(LICHESS_LABEL, status.as_u16()));
        }

        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| map_reqwest_error(&err, LICHESS_HOST))?
        {
            if cancel.load(Ordering::Acquire) {
                return Err(fetch_cancelled_error());
            }
            ensure_body_within_limit(bytes.len(), chunk.len())?;
            bytes.extend_from_slice(&chunk);

            let approx_games = bytes.windows(7).filter(|w| *w == b"[Event ").count();
            on_progress(FetchProgress {
                platform: FetchPlatform::Lichess,
                stage: format!("Streaming games ({approx_games} received)..."),
                current: approx_games,
                total: 0,
                games_found: approx_games,
            });
        }

        let text = String::from_utf8(bytes).map_err(|err| {
            AppError::new(
                ErrorCode::Io,
                "Lichess returned invalid UTF-8 PGN data.",
                Some(err.to_string()),
                "Try fetching again later.",
            )
        })?;

        return Ok(parse_lichess_pgn_stream(
            &text,
            &username,
            request.since_date.as_deref(),
            request.until_date.as_deref(),
            request.time_control_filter.as_deref(),
        ));
    }

    Err(rate_limit_error(LICHESS_LABEL))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_LICHESS_PGN: &str = "\
[Event \"Rated Blitz game\"]
[Site \"https://lichess.org/AbCdEf12\"]
[Date \"2026.01.05\"]
[UTCDate \"2026.01.05\"]
[White \"SunnyRaja\"]
[Black \"LichessBot\"]
[Result \"1-0\"]
[TimeControl \"180+0\"]
[Variant \"Standard\"]

1. e4 {[%clk 0:03:00]} e5 {[%clk 0:03:00]} 1-0

[Event \"Rated Crazyhouse game\"]
[Site \"https://lichess.org/VarGame99\"]
[UTCDate \"2026.01.06\"]
[White \"sunnyraja\"]
[Black \"CrazyOpponent\"]
[Result \"0-1\"]
[TimeControl \"180+0\"]
[Variant \"Crazyhouse\"]

1. e4 e5 0-1

[Event \"Rated Rapid game\"]
[Site \"https://lichess.org/RapGame77\"]
[UTCDate \"2026.01.10\"]
[White \"RapidMaster\"]
[Black \"SUNNYRAJA\"]
[Result \"1/2-1/2\"]
[TimeControl \"600+0\"]

1. d4 d5 1/2-1/2
";

    #[test]
    fn builds_lichess_url_with_unix_ms_and_perf_type() {
        let req = FetchGamesRequest {
            platform: FetchPlatform::Lichess,
            username: "DrNykterstein".to_owned(),
            since_date: Some("2026-01-01".to_owned()),
            until_date: Some("2026-01-31".to_owned()),
            time_control_filter: Some("rapid".to_owned()),
        };
        let url = build_lichess_games_url(&req).expect("build url");
        assert!(url.starts_with(
            "https://lichess.org/api/games/user/drnykterstein?clocks=true&opening=true&evals=false"
        ));
        assert!(url.contains("&since=1767225600000"));
        assert!(url.contains("&until=1769903999999"));
        assert!(url.contains("&perfType=rapid"));
    }

    #[test]
    fn parses_streamed_lichess_pgn_and_skips_variants() {
        let res = parse_lichess_pgn_stream(
            SAMPLE_LICHESS_PGN,
            "sunnyraja",
            Some("2026-01-01"),
            Some("2026-01-31"),
            None,
        );

        assert_eq!(res.variants_skipped, 1);
        assert_eq!(res.total_found, 2);
        // Sorted newest first.
        assert_eq!(res.games[0].url, "https://lichess.org/RapGame77");
        assert_eq!(res.games[0].my_color, "black");
        assert_eq!(res.games[0].opponent, "RapidMaster");
        assert_eq!(res.games[0].time_class, "rapid");
        assert_eq!(res.games[0].result, "1/2-1/2");

        assert_eq!(res.games[1].url, "https://lichess.org/AbCdEf12");
        assert_eq!(res.games[1].my_color, "white");
        assert_eq!(res.games[1].opponent, "LichessBot");
        assert_eq!(res.games[1].time_class, "blitz");
        assert_eq!(res.games[1].result, "1-0");
        assert!(
            res.warning_message
                .as_deref()
                .is_some_and(|m| m.contains("1 non-standard variant"))
        );
    }

    #[test]
    fn filters_lichess_stream_by_time_control() {
        let res = parse_lichess_pgn_stream(
            SAMPLE_LICHESS_PGN,
            "sunnyraja",
            None,
            None,
            Some("blitz"),
        );
        assert_eq!(res.total_found, 1);
        assert_eq!(res.games[0].time_class, "blitz");
    }

    #[test]
    fn maps_daily_to_correspondence_perf_type() {
        assert_eq!(
            map_perf_type_csv(Some("daily")).as_deref(),
            Some("correspondence")
        );
        assert_eq!(map_perf_type_csv(Some("all")), None);
        assert_eq!(
            map_perf_type_csv(Some("bullet, blitz")).as_deref(),
            Some("bullet,blitz")
        );
    }
}
