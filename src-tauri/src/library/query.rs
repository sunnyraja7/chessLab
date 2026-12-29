// SPDX-License-Identifier: GPL-3.0-or-later

//! Server-side paginated, filtered, and allowlist-sorted game library queries
//! (`docs/SPEC.md` Parts 3.7, 13, 15.1).
//!
//! All user-supplied filter values are bound exclusively as SQL parameters, and
//! every `ORDER BY` expression comes strictly from a hardcoded enum allowlist.

use std::collections::HashMap;

use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult};

pub const DEFAULT_PAGE_SIZE: u32 = 50;
pub const MAX_PAGE_SIZE: u32 = 500;

/// Strict allowlist of sortable game library columns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum GameSortColumn {
    #[default]
    PlayedDate,
    CreatedAt,
    UpdatedAt,
    DeletedAt,
    White,
    Black,
    WhiteElo,
    BlackElo,
    Result,
    Eco,
    OpeningName,
    Platform,
    TimeControl,
    PlyCount,
    AnalysisStatus,
    Accuracy,
    BlunderCount,
    Id,
}

impl GameSortColumn {
    /// Parses a UI-supplied sort key strictly against the allowlist.
    /// Rejects any unknown token so arbitrary SQL can never enter `ORDER BY`.
    pub fn from_str_strict(raw: &str) -> AppResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "played_date" => Ok(Self::PlayedDate),
            "created_at" => Ok(Self::CreatedAt),
            "updated_at" => Ok(Self::UpdatedAt),
            "deleted_at" => Ok(Self::DeletedAt),
            "white" => Ok(Self::White),
            "black" => Ok(Self::Black),
            "white_elo" => Ok(Self::WhiteElo),
            "black_elo" => Ok(Self::BlackElo),
            "result" => Ok(Self::Result),
            "eco" => Ok(Self::Eco),
            "opening_name" => Ok(Self::OpeningName),
            "platform" => Ok(Self::Platform),
            "time_control" => Ok(Self::TimeControl),
            "ply_count" => Ok(Self::PlyCount),
            "analysis_status" => Ok(Self::AnalysisStatus),
            "accuracy" => Ok(Self::Accuracy),
            "blunder_count" => Ok(Self::BlunderCount),
            "id" => Ok(Self::Id),
            other => Err(AppError::invalid_input(
                "Unsupported sort column.",
                Some(format!("rejected sort_by={other:?}")),
            )),
        }
    }

    /// Returns the hardcoded SQL expression for this sort column (never user input).
    #[must_use]
    pub const fn sql_expr(self) -> &'static str {
        match self {
            Self::PlayedDate => "g.played_date",
            Self::CreatedAt => "g.created_at",
            Self::UpdatedAt => "g.updated_at",
            Self::DeletedAt => "g.deleted_at",
            Self::White => "LOWER(COALESCE(g.white, ''))",
            Self::Black => "LOWER(COALESCE(g.black, ''))",
            Self::WhiteElo => "g.white_elo",
            Self::BlackElo => "g.black_elo",
            Self::Result => "g.result",
            Self::Eco => "UPPER(COALESCE(g.eco, ''))",
            Self::OpeningName => "LOWER(COALESCE(g.opening_name, ''))",
            Self::Platform => "LOWER(COALESCE(g.platform, ''))",
            Self::TimeControl => "g.base_seconds",
            Self::PlyCount => "g.ply_count",
            Self::AnalysisStatus => "g.analysis_status",
            Self::Accuracy => {
                "CASE g.user_color \
                   WHEN 'white' THEN r.white_accuracy \
                   WHEN 'black' THEN r.black_accuracy \
                   ELSE NULL \
                 END"
            }
            Self::BlunderCount => "COALESCE(bc.cnt, 0)",
            Self::Id => "g.id",
        }
    }
}

/// Sort direction allowlist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Asc,
    #[default]
    Desc,
}

impl SortDirection {
    pub fn from_str_strict(raw: &str) -> AppResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "asc" => Ok(Self::Asc),
            "desc" => Ok(Self::Desc),
            other => Err(AppError::invalid_input(
                "Unsupported sort direction.",
                Some(format!("rejected sort_dir={other:?}")),
            )),
        }
    }

    #[must_use]
    pub const fn sql_keyword(self) -> &'static str {
        match self {
            Self::Asc => "ASC",
            Self::Desc => "DESC",
        }
    }
}

/// Library filter criteria. Every populated field narrows the query via AND.
///
/// - `has_blunders: Some(true)` matches games whose `current_run_id` has at least
///   one `'blunder'` row in `move_analysis`.
/// - `has_blunders: Some(false)` matches games with no `'blunder'` rows in their
///   current run (including unanalysed games with `current_run_id IS NULL`).
/// - Recycle-bin visibility: if `deleted_only` is `true`, only soft-deleted rows
///   are returned; else if `include_deleted` is `true`, both active and deleted
///   rows are returned; otherwise only active (`deleted_at IS NULL`) rows appear.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GameFilter {
    /// Substring search across `white`, `black`, `opening_name`, `eco`, and linked `notes.body`.
    pub search: Option<String>,
    /// Inclusive lower bound on `played_date` (ISO `YYYY-MM-DD`).
    pub date_from: Option<String>,
    /// Inclusive upper bound on `played_date` (ISO `YYYY-MM-DD`).
    pub date_to: Option<String>,
    /// Matches ECO code or opening name substring.
    pub opening: Option<String>,
    /// Exact ECO match when length is 3+, or escaped prefix match when shorter (e.g. `"B"`).
    pub eco: Option<String>,
    /// Exact game result (`"1-0"`, `"0-1"`, `"1/2-1/2"`, or `"*"`).
    pub result: Option<String>,
    /// Owner colour (`"white"`, `"black"`, or `"unknown"` for `user_color IS NULL`).
    pub color: Option<String>,
    /// Case-insensitive platform filter.
    pub platform: Option<String>,
    /// Case-insensitive time control string filter (e.g. `"600+0"`).
    pub time_control: Option<String>,
    /// Filter by presence of blunders in `current_run_id`.
    pub has_blunders: Option<bool>,
    /// Exact `analysis_status` (`"none"`, `"queued"`, `"partial"`, `"complete"`, `"failed"`).
    pub analysis_status: Option<String>,
    /// Matches `game_tags` by `name=value` or by tag `name`/`value` (case-insensitive).
    pub tag: Option<String>,
    /// Include soft-deleted games alongside active games (ignored when `deleted_only` is `true`).
    #[serde(default)]
    pub include_deleted: bool,
    /// Show only soft-deleted games (recycle-bin view).
    #[serde(default)]
    pub deleted_only: bool,
    /// When `true`, excludes non-primary game versions (`is_primary = 0`).
    #[serde(default)]
    pub primary_only: bool,
}

/// Paginated, sorted, and filtered library query request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GameQuery {
    #[serde(default)]
    pub filter: GameFilter,
    #[serde(default)]
    pub sort_by: GameSortColumn,
    #[serde(default)]
    pub sort_dir: SortDirection,
    /// 1-based page number (values `< 1` clamp to `1`).
    #[serde(default = "default_page")]
    pub page: u32,
    /// Rows per page (`1..=500`, defaults to `50`).
    #[serde(default = "default_page_size")]
    pub page_size: u32,
}

const fn default_page() -> u32 {
    1
}

const fn default_page_size() -> u32 {
    DEFAULT_PAGE_SIZE
}

impl Default for GameQuery {
    fn default() -> Self {
        Self {
            filter: GameFilter::default(),
            sort_by: GameSortColumn::default(),
            sort_dir: SortDirection::default(),
            page: 1,
            page_size: DEFAULT_PAGE_SIZE,
        }
    }
}

/// Compact game summary row returned inside [`GamePage`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GameListItem {
    pub id: i64,
    pub uuid: String,
    pub white: Option<String>,
    pub black: Option<String>,
    pub white_elo: Option<i64>,
    pub black_elo: Option<i64>,
    pub played_date: Option<String>,
    pub utc_time: Option<String>,
    pub result: String,
    pub user_color: Option<String>,
    pub platform: Option<String>,
    pub time_control: Option<String>,
    pub base_seconds: Option<i64>,
    pub increment_seconds: Option<i64>,
    pub eco: Option<String>,
    pub opening_name: Option<String>,
    pub ply_count: i64,
    pub analysis_status: String,
    pub current_run_id: Option<i64>,
    pub owner_accuracy: Option<f64>,
    pub owner_acpl: Option<f64>,
    pub white_accuracy: Option<f64>,
    pub black_accuracy: Option<f64>,
    pub blunder_count: i64,
    pub note_count: i64,
    pub has_bookmarks: bool,
    pub version_group_id: Option<String>,
    pub is_primary: bool,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

/// Paginated game library response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct GamePage {
    pub items: Vec<GameListItem>,
    pub total: u64,
    pub page: u32,
    pub page_size: u32,
}

/// Escapes SQL `LIKE` wildcards (`\`, `%`, `_`) so user text matches literally
/// when paired with `ESCAPE '\'`.
#[must_use]
pub fn escape_like_literal(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn like_contains_pattern(raw: &str) -> String {
    format!("%{}%", escape_like_literal(raw))
}

fn push_param(params: &mut Vec<Value>, value: Value) -> usize {
    params.push(value);
    params.len()
}

fn trimmed_non_empty(opt: &Option<String>) -> Option<&str> {
    opt.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn build_where_clause(filter: &GameFilter) -> (String, Vec<Value>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    if filter.deleted_only {
        clauses.push("g.deleted_at IS NOT NULL".to_string());
    } else if !filter.include_deleted {
        clauses.push("g.deleted_at IS NULL".to_string());
    }

    if filter.primary_only {
        clauses.push("g.is_primary = 1".to_string());
    }

    if let Some(search) = trimmed_non_empty(&filter.search) {
        let p = push_param(&mut params, Value::Text(like_contains_pattern(search)));
        clauses.push(format!(
            "(LOWER(COALESCE(g.white, '')) LIKE LOWER(?{p}) ESCAPE '\\' \
              OR LOWER(COALESCE(g.black, '')) LIKE LOWER(?{p}) ESCAPE '\\' \
              OR LOWER(COALESCE(g.opening_name, '')) LIKE LOWER(?{p}) ESCAPE '\\' \
              OR LOWER(COALESCE(g.eco, '')) LIKE LOWER(?{p}) ESCAPE '\\' \
              OR EXISTS ( \
                SELECT 1 FROM notes n \
                WHERE n.game_id = g.id AND LOWER(n.body) LIKE LOWER(?{p}) ESCAPE '\\' \
              ))"
        ));
    }

    if let Some(date_from) = trimmed_non_empty(&filter.date_from) {
        let p = push_param(&mut params, Value::Text(date_from.to_string()));
        clauses.push(format!("g.played_date >= ?{p}"));
    }

    if let Some(date_to) = trimmed_non_empty(&filter.date_to) {
        let p = push_param(&mut params, Value::Text(date_to.to_string()));
        clauses.push(format!("g.played_date <= ?{p}"));
    }

    if let Some(opening) = trimmed_non_empty(&filter.opening) {
        let p_exact = push_param(&mut params, Value::Text(opening.to_string()));
        let p_like = push_param(&mut params, Value::Text(like_contains_pattern(opening)));
        clauses.push(format!(
            "(UPPER(COALESCE(g.eco, '')) = UPPER(?{p_exact}) \
              OR LOWER(COALESCE(g.opening_name, '')) LIKE LOWER(?{p_like}) ESCAPE '\\')"
        ));
    }

    if let Some(eco) = trimmed_non_empty(&filter.eco) {
        if eco.chars().count() < 3 {
            let prefix = format!("{}%", escape_like_literal(eco));
            let p = push_param(&mut params, Value::Text(prefix));
            clauses.push(format!(
                "UPPER(COALESCE(g.eco, '')) LIKE UPPER(?{p}) ESCAPE '\\'"
            ));
        } else {
            let p = push_param(&mut params, Value::Text(eco.to_string()));
            clauses.push(format!("UPPER(COALESCE(g.eco, '')) = UPPER(?{p})"));
        }
    }

    if let Some(result) = trimmed_non_empty(&filter.result) {
        let p = push_param(&mut params, Value::Text(result.to_string()));
        clauses.push(format!("g.result = ?{p}"));
    }

    if let Some(color) = trimmed_non_empty(&filter.color) {
        let lower = color.to_ascii_lowercase();
        if lower == "unknown" {
            clauses.push("g.user_color IS NULL".to_string());
        } else {
            let p = push_param(&mut params, Value::Text(lower));
            clauses.push(format!("LOWER(COALESCE(g.user_color, '')) = ?{p}"));
        }
    }

    if let Some(platform) = trimmed_non_empty(&filter.platform) {
        let p = push_param(&mut params, Value::Text(platform.to_string()));
        clauses.push(format!(
            "LOWER(TRIM(COALESCE(g.platform, ''))) = LOWER(TRIM(?{p}))"
        ));
    }

    if let Some(time_control) = trimmed_non_empty(&filter.time_control) {
        let p = push_param(&mut params, Value::Text(time_control.to_string()));
        clauses.push(format!(
            "LOWER(TRIM(COALESCE(g.time_control, ''))) = LOWER(TRIM(?{p}))"
        ));
    }

    if let Some(has_blunders) = filter.has_blunders {
        if has_blunders {
            clauses.push(
                "g.current_run_id IN ( \
                   SELECT DISTINCT run_id FROM move_analysis \
                   WHERE classification = 'blunder' \
                 )"
                .to_string(),
            );
        } else {
            clauses.push(
                "(g.current_run_id IS NULL OR g.current_run_id NOT IN ( \
                   SELECT DISTINCT run_id FROM move_analysis \
                   WHERE classification = 'blunder' AND run_id IS NOT NULL \
                 ))"
                .to_string(),
            );
        }
    }

    if let Some(analysis_status) = trimmed_non_empty(&filter.analysis_status) {
        let p = push_param(
            &mut params,
            Value::Text(analysis_status.to_ascii_lowercase()),
        );
        clauses.push(format!("LOWER(g.analysis_status) = ?{p}"));
    }

    if let Some(tag) = trimmed_non_empty(&filter.tag) {
        if let Some((name, value)) = tag.split_once('=') {
            let p_name = push_param(&mut params, Value::Text(name.trim().to_string()));
            let p_value = push_param(&mut params, Value::Text(value.trim().to_string()));
            clauses.push(format!(
                "EXISTS ( \
                   SELECT 1 FROM game_tags gt \
                   WHERE gt.game_id = g.id \
                     AND LOWER(gt.name) = LOWER(?{p_name}) \
                     AND LOWER(gt.value) = LOWER(?{p_value}) \
                 )"
            ));
        } else {
            let p = push_param(&mut params, Value::Text(tag.to_string()));
            clauses.push(format!(
                "EXISTS ( \
                   SELECT 1 FROM game_tags gt \
                   WHERE gt.game_id = g.id \
                     AND (LOWER(gt.name) = LOWER(?{p}) OR LOWER(gt.value) = LOWER(?{p})) \
                 )"
            ));
        }
    }

    if clauses.is_empty() {
        (String::new(), params)
    } else {
        (format!(" WHERE {}", clauses.join(" AND ")), params)
    }
}

/// Executes a server-side paginated, filtered, and allowlist-sorted game query.
pub fn query_games(conn: &Connection, query: &GameQuery) -> AppResult<GamePage> {
    let page = query.page.max(1);
    let page_size = query.page_size.clamp(1, MAX_PAGE_SIZE);
    let offset = u64::from(page - 1).saturating_mul(u64::from(page_size));
    let offset_i64 = i64::try_from(offset).unwrap_or(i64::MAX);
    let limit_i64 = i64::from(page_size);

    let (where_sql, filter_params) = build_where_clause(&query.filter);

    let count_sql = format!("SELECT COUNT(*) FROM games g{where_sql};");
    let total_i64: i64 = conn
        .query_row(&count_sql, params_from_iter(filter_params.iter()), |row| {
            row.get(0)
        })
        .map_err(|err| map_rusqlite_error(err, "count filtered library games"))?;
    let total = u64::try_from(total_i64.max(0)).unwrap_or(0);

    if total == 0 || offset >= total {
        return Ok(GamePage {
            items: Vec::new(),
            total,
            page,
            page_size,
        });
    }

    let needs_blunder_join = query.sort_by == GameSortColumn::BlunderCount;
    let blunder_join = if needs_blunder_join {
        " LEFT JOIN ( \
            SELECT run_id, COUNT(*) AS cnt \
            FROM move_analysis \
            WHERE classification = 'blunder' \
            GROUP BY run_id \
          ) bc ON bc.run_id = g.current_run_id"
    } else {
        ""
    };

    let mut page_params = filter_params;
    let p_limit = push_param(&mut page_params, Value::Integer(limit_i64));
    let p_offset = push_param(&mut page_params, Value::Integer(offset_i64));

    let sort_expr = query.sort_by.sql_expr();
    let sort_dir = query.sort_dir.sql_keyword();
    let order_sql = if query.sort_by == GameSortColumn::Id {
        format!("ORDER BY {sort_expr} {sort_dir}")
    } else {
        format!("ORDER BY {sort_expr} {sort_dir}, g.id DESC")
    };

    let select_sql = format!(
        "SELECT g.id, g.uuid, g.white, g.black, g.white_elo, g.black_elo, \
                g.played_date, g.utc_time, g.result, g.user_color, g.platform, \
                g.time_control, g.base_seconds, g.increment_seconds, g.eco, \
                g.opening_name, g.ply_count, g.analysis_status, g.current_run_id, \
                CASE g.user_color \
                  WHEN 'white' THEN r.white_accuracy \
                  WHEN 'black' THEN r.black_accuracy \
                  ELSE NULL \
                END AS owner_accuracy, \
                CASE g.user_color \
                  WHEN 'white' THEN r.white_acpl \
                  WHEN 'black' THEN r.black_acpl \
                  ELSE NULL \
                END AS owner_acpl, \
                r.white_accuracy, r.black_accuracy, \
                g.version_group_id, g.is_primary, g.created_at, g.updated_at, g.deleted_at \
         FROM games g \
         LEFT JOIN analysis_runs r ON r.id = g.current_run_id{blunder_join}{where_sql} \
         {order_sql} \
         LIMIT ?{p_limit} OFFSET ?{p_offset};"
    );

    let mut stmt = conn
        .prepare(&select_sql)
        .map_err(|err| map_rusqlite_error(err, "prepare library game query"))?;
    let mut items: Vec<GameListItem> = stmt
        .query_map(params_from_iter(page_params.iter()), |row| {
            Ok(GameListItem {
                id: row.get(0)?,
                uuid: row.get(1)?,
                white: row.get(2)?,
                black: row.get(3)?,
                white_elo: row.get(4)?,
                black_elo: row.get(5)?,
                played_date: row.get(6)?,
                utc_time: row.get(7)?,
                result: row.get(8)?,
                user_color: row.get(9)?,
                platform: row.get(10)?,
                time_control: row.get(11)?,
                base_seconds: row.get(12)?,
                increment_seconds: row.get(13)?,
                eco: row.get(14)?,
                opening_name: row.get(15)?,
                ply_count: row.get(16)?,
                analysis_status: row.get(17)?,
                current_run_id: row.get(18)?,
                owner_accuracy: row.get(19)?,
                owner_acpl: row.get(20)?,
                white_accuracy: row.get(21)?,
                black_accuracy: row.get(22)?,
                blunder_count: 0,
                note_count: 0,
                has_bookmarks: false,
                version_group_id: row.get(23)?,
                is_primary: row.get::<_, i64>(24)? != 0,
                created_at: row.get(25)?,
                updated_at: row.get(26)?,
                deleted_at: row.get(27)?,
            })
        })
        .map_err(|err| map_rusqlite_error(err, "execute library game query"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read library game query row"))?;

    enrich_page_counts(conn, &mut items)?;

    Ok(GamePage {
        items,
        total,
        page,
        page_size,
    })
}

/// Fetches per-row blunder, note, and bookmark indicators only for the returned page.
fn enrich_page_counts(conn: &Connection, items: &mut [GameListItem]) -> AppResult<()> {
    if items.is_empty() {
        return Ok(());
    }

    let game_ids: Vec<Value> = items.iter().map(|i| Value::Integer(i.id)).collect();
    let game_placeholders = numbered_placeholders(game_ids.len());

    let note_sql = format!(
        "SELECT game_id, COUNT(*) FROM notes WHERE game_id IN ({game_placeholders}) GROUP BY game_id;"
    );
    let mut note_stmt = conn
        .prepare(&note_sql)
        .map_err(|err| map_rusqlite_error(err, "prepare page note counts"))?;
    let note_counts: HashMap<i64, i64> = note_stmt
        .query_map(params_from_iter(game_ids.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|err| map_rusqlite_error(err, "query page note counts"))?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read page note counts"))?;

    let bm_sql =
        format!("SELECT DISTINCT game_id FROM bookmarks WHERE game_id IN ({game_placeholders});");
    let mut bm_stmt = conn
        .prepare(&bm_sql)
        .map_err(|err| map_rusqlite_error(err, "prepare page bookmark flags"))?;
    let bookmarked_ids: HashMap<i64, bool> = bm_stmt
        .query_map(params_from_iter(game_ids.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, true))
        })
        .map_err(|err| map_rusqlite_error(err, "query page bookmark flags"))?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(|err| map_rusqlite_error(err, "read page bookmark flags"))?;

    let run_ids: Vec<Value> = items
        .iter()
        .filter_map(|i| i.current_run_id)
        .map(Value::Integer)
        .collect();
    let blunder_counts: HashMap<i64, i64> = if run_ids.is_empty() {
        HashMap::new()
    } else {
        let run_placeholders = numbered_placeholders(run_ids.len());
        let blunder_sql = format!(
            "SELECT run_id, COUNT(*) FROM move_analysis \
             WHERE run_id IN ({run_placeholders}) AND classification = 'blunder' \
             GROUP BY run_id;"
        );
        let mut blunder_stmt = conn
            .prepare(&blunder_sql)
            .map_err(|err| map_rusqlite_error(err, "prepare page blunder counts"))?;
        blunder_stmt
            .query_map(params_from_iter(run_ids.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|err| map_rusqlite_error(err, "query page blunder counts"))?
            .collect::<Result<HashMap<_, _>, _>>()
            .map_err(|err| map_rusqlite_error(err, "read page blunder counts"))?
    };

    for item in items {
        item.note_count = note_counts.get(&item.id).copied().unwrap_or(0);
        item.has_bookmarks = bookmarked_ids.get(&item.id).copied().unwrap_or(false);
        item.blunder_count = item
            .current_run_id
            .and_then(|run_id| blunder_counts.get(&run_id).copied())
            .unwrap_or(0);
    }

    Ok(())
}

pub(crate) fn numbered_placeholders(count: usize) -> String {
    let mut out = String::new();
    for i in 0..count {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('?');
        out.push_str(&(i + 1).to_string());
    }
    out
}
