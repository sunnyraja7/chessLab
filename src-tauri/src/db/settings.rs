// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed allowlisted settings repository stored as JSON values in `settings`.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::classify::ClassificationConfig;
use crate::db::error::map_rusqlite_error;
use crate::engine::config::AnalysisProfile;
use crate::error::{AppError, AppResult};
use crate::logging::parse_utc_rfc3339_secs;
use crate::stats::time_trouble::TimeTroubleConfig;

pub const KEY_THEME: &str = "theme";
pub const KEY_LAST_BACKUP_AT: &str = "last_backup_at";
pub const KEY_GAMES_SINCE_BACKUP: &str = "games_since_backup";
pub const KEY_PAUSE_ON_BATTERY: &str = "pause_on_battery";
pub const KEY_ENGINE_PROFILE: &str = "engine_profile";
pub const KEY_ENGINE_THREADS: &str = "engine_threads";
pub const KEY_ENGINE_HASH_MB: &str = "engine_hash_mb";
pub const KEY_ENGINE_CUSTOM_PATH: &str = "engine_custom_path";
pub const KEY_SYZYGY_PATH: &str = "syzygy_path";
pub const KEY_CLASSIFICATION_CONFIG: &str = "classification_config";
pub const KEY_TIME_TROUBLE_CONFIG: &str = "time_trouble_config";

pub const MIN_ENGINE_THREADS: u32 = 1;
pub const MAX_ENGINE_THREADS: u32 = 256;
pub const MIN_ENGINE_HASH_MB: u32 = 1;
pub const MAX_ENGINE_HASH_MB: u32 = 65_536;
pub const MAX_SETTING_PATH_BYTES: usize = 4_096;

pub const ALLOWED_KEYS: &[&str] = &[
    KEY_THEME,
    KEY_LAST_BACKUP_AT,
    KEY_GAMES_SINCE_BACKUP,
    KEY_PAUSE_ON_BATTERY,
    KEY_ENGINE_PROFILE,
    KEY_ENGINE_THREADS,
    KEY_ENGINE_HASH_MB,
    KEY_ENGINE_CUSTOM_PATH,
    KEY_SYZYGY_PATH,
    KEY_CLASSIFICATION_CONFIG,
    KEY_TIME_TROUBLE_CONFIG,
];

/// Supported UI theme modes (`docs/SPEC.md` Part 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSetting {
    Dark,
    Light,
}

/// Typed snapshot of all supported Phase 1.2 settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AppSettingsDto {
    pub theme: ThemeSetting,
    pub last_backup_at: Option<String>,
    pub games_since_backup: u64,
    pub pause_on_battery: bool,
}

impl Default for AppSettingsDto {
    fn default() -> Self {
        Self {
            theme: ThemeSetting::Dark,
            last_backup_at: None,
            games_since_backup: 0,
            pause_on_battery: false,
        }
    }
}

/// Single JSON-encoded setting entry returned by `settings_get` / `settings_set`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SettingEntryDto {
    pub key: String,
    pub value_json: String,
}

pub fn ensure_allowed_key(key: &str) -> AppResult<()> {
    if ALLOWED_KEYS.contains(&key) {
        Ok(())
    } else {
        Err(AppError::settings_invalid_key(
            "Unknown setting key.",
            Some(format!("key={key}")),
        ))
    }
}

fn validate_optional_path(raw_json: &str, label: &str) -> AppResult<String> {
    let parsed: Option<String> = serde_json::from_str(raw_json).map_err(|err| {
        AppError::settings_invalid_value(
            format!("{label} must be null or a string path."),
            Some(err.to_string()),
        )
    })?;
    if let Some(ref path) = parsed {
        if path.trim().is_empty() {
            return Err(AppError::settings_invalid_value(
                format!("{label} must not be empty; use null to clear it."),
                None::<String>,
            ));
        }
        if path.len() > MAX_SETTING_PATH_BYTES {
            return Err(AppError::settings_invalid_value(
                format!("{label} exceeds maximum length of {MAX_SETTING_PATH_BYTES} bytes."),
                Some(format!("len={}", path.len())),
            ));
        }
        if path.contains('\0') || path.contains('\n') || path.contains('\r') {
            return Err(AppError::settings_invalid_value(
                format!("{label} cannot contain NUL or newline characters."),
                None::<String>,
            ));
        }
    }
    serde_json::to_string(&parsed).map_err(|err| {
        AppError::settings_invalid_value(
            format!("Failed to serialize {label}."),
            Some(err.to_string()),
        )
    })
}

fn validate_time_trouble_config(cfg: &TimeTroubleConfig) -> Result<(), String> {
    if !cfg.threshold_fraction.is_finite() || !(0.0..=1.0).contains(&cfg.threshold_fraction) {
        return Err("threshold_fraction must be finite and within [0.0, 1.0]".to_string());
    }
    if cfg.threshold_min_ms < 0 {
        return Err("threshold_min_ms must be >= 0".to_string());
    }
    if cfg.very_fast_blunder_ms < 0 {
        return Err("very_fast_blunder_ms must be >= 0".to_string());
    }
    if let Some(ratio) = cfg.long_think_ratio
        && (!ratio.is_finite() || !(0.0..=1.0).contains(&ratio))
    {
        return Err("long_think_ratio must be finite and within [0.0, 1.0]".to_string());
    }
    if let Some(min_ms) = cfg.long_think_min_ms
        && min_ms < 0
    {
        return Err("long_think_min_ms must be >= 0".to_string());
    }
    Ok(())
}

/// Validates and canonicalizes a JSON-encoded setting value against `key`'s strict schema.
pub fn validate_and_canonicalize(key: &str, raw_json: &str) -> AppResult<String> {
    ensure_allowed_key(key)?;
    match key {
        KEY_THEME => {
            let parsed: ThemeSetting = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Theme setting must be \"dark\" or \"light\".",
                    Some(err.to_string()),
                )
            })?;
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize theme setting.",
                    Some(err.to_string()),
                )
            })
        }
        KEY_LAST_BACKUP_AT => {
            let parsed: Option<String> = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Last backup timestamp must be null or a UTC RFC 3339 string.",
                    Some(err.to_string()),
                )
            })?;
            if let Some(ref ts) = parsed
                && parse_utc_rfc3339_secs(ts).is_none()
            {
                return Err(AppError::settings_invalid_value(
                    "Last backup timestamp must be a valid UTC RFC 3339 timestamp.",
                    Some(format!("value={ts}")),
                ));
            }
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize last backup timestamp.",
                    Some(err.to_string()),
                )
            })
        }
        KEY_GAMES_SINCE_BACKUP => {
            let parsed: u64 = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Games since backup must be a non-negative integer.",
                    Some(err.to_string()),
                )
            })?;
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize games since backup count.",
                    Some(err.to_string()),
                )
            })
        }
        KEY_PAUSE_ON_BATTERY => {
            let parsed: bool = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Pause on battery setting must be a boolean.",
                    Some(err.to_string()),
                )
            })?;
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize pause on battery setting.",
                    Some(err.to_string()),
                )
            })
        }
        KEY_ENGINE_PROFILE => {
            let parsed: AnalysisProfile = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Engine profile must be a valid AnalysisProfile JSON object.",
                    Some(err.to_string()),
                )
            })?;
            parsed
                .validate()
                .map_err(|err| AppError::settings_invalid_value(err.message, err.detail))?;
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize engine profile setting.",
                    Some(err.to_string()),
                )
            })
        }
        KEY_ENGINE_THREADS => {
            let parsed: u32 = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Engine threads must be a positive integer.",
                    Some(err.to_string()),
                )
            })?;
            if !(MIN_ENGINE_THREADS..=MAX_ENGINE_THREADS).contains(&parsed) {
                return Err(AppError::settings_invalid_value(
                    format!(
                        "Engine threads must be between {MIN_ENGINE_THREADS} and {MAX_ENGINE_THREADS}."
                    ),
                    Some(format!("value={parsed}")),
                ));
            }
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize engine threads setting.",
                    Some(err.to_string()),
                )
            })
        }
        KEY_ENGINE_HASH_MB => {
            let parsed: u32 = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Engine hash (MB) must be a positive integer.",
                    Some(err.to_string()),
                )
            })?;
            if !(MIN_ENGINE_HASH_MB..=MAX_ENGINE_HASH_MB).contains(&parsed) {
                return Err(AppError::settings_invalid_value(
                    format!(
                        "Engine hash (MB) must be between {MIN_ENGINE_HASH_MB} and {MAX_ENGINE_HASH_MB}."
                    ),
                    Some(format!("value={parsed}")),
                ));
            }
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize engine hash setting.",
                    Some(err.to_string()),
                )
            })
        }
        KEY_ENGINE_CUSTOM_PATH => validate_optional_path(raw_json, "Engine custom path"),
        KEY_SYZYGY_PATH => validate_optional_path(raw_json, "Syzygy path"),
        KEY_CLASSIFICATION_CONFIG => {
            let value: serde_json::Value = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Classification config must be a valid JSON object.",
                    Some(err.to_string()),
                )
            })?;
            if !value.is_object() {
                return Err(AppError::settings_invalid_value(
                    "Classification config must be a JSON object.",
                    None::<String>,
                ));
            }
            let parsed: ClassificationConfig = serde_json::from_value(value).map_err(|err| {
                AppError::settings_invalid_value(
                    "Classification config must be a valid JSON object.",
                    Some(err.to_string()),
                )
            })?;
            parsed.validate().map_err(|msg| {
                AppError::settings_invalid_value(
                    format!("Invalid classification config: {msg}."),
                    Some(msg),
                )
            })?;
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize classification config.",
                    Some(err.to_string()),
                )
            })
        }
        KEY_TIME_TROUBLE_CONFIG => {
            let value: serde_json::Value = serde_json::from_str(raw_json).map_err(|err| {
                AppError::settings_invalid_value(
                    "Time trouble config must be a valid JSON object.",
                    Some(err.to_string()),
                )
            })?;
            if !value.is_object() {
                return Err(AppError::settings_invalid_value(
                    "Time trouble config must be a JSON object.",
                    None::<String>,
                ));
            }
            let parsed: TimeTroubleConfig = serde_json::from_value(value).map_err(|err| {
                AppError::settings_invalid_value(
                    "Time trouble config must be a valid JSON object.",
                    Some(err.to_string()),
                )
            })?;
            validate_time_trouble_config(&parsed).map_err(|msg| {
                AppError::settings_invalid_value(
                    format!("Invalid time trouble config: {msg}."),
                    Some(msg),
                )
            })?;
            serde_json::to_string(&parsed).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize time trouble config.",
                    Some(err.to_string()),
                )
            })
        }
        _ => Err(AppError::settings_invalid_key(
            "Unknown setting key.",
            Some(format!("key={key}")),
        )),
    }
}

fn default_json_for(key: &str) -> AppResult<String> {
    match key {
        KEY_THEME => Ok("\"dark\"".to_string()),
        KEY_LAST_BACKUP_AT => Ok("null".to_string()),
        KEY_GAMES_SINCE_BACKUP => Ok("0".to_string()),
        KEY_PAUSE_ON_BATTERY => Ok("false".to_string()),
        KEY_ENGINE_PROFILE => serde_json::to_string(&AnalysisProfile::default()).map_err(|err| {
            AppError::settings_invalid_value(
                "Failed to serialize default engine profile.",
                Some(err.to_string()),
            )
        }),
        KEY_ENGINE_THREADS => Ok("2".to_string()),
        KEY_ENGINE_HASH_MB => Ok("256".to_string()),
        KEY_ENGINE_CUSTOM_PATH | KEY_SYZYGY_PATH => Ok("null".to_string()),
        KEY_CLASSIFICATION_CONFIG => serde_json::to_string(&ClassificationConfig::default())
            .map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize default classification config.",
                    Some(err.to_string()),
                )
            }),
        KEY_TIME_TROUBLE_CONFIG => {
            serde_json::to_string(&TimeTroubleConfig::default()).map_err(|err| {
                AppError::settings_invalid_value(
                    "Failed to serialize default time trouble config.",
                    Some(err.to_string()),
                )
            })
        }
        _ => Err(AppError::settings_invalid_key(
            "Unknown setting key.",
            Some(format!("key={key}")),
        )),
    }
}

fn read_stored_raw(conn: &Connection, key: &str) -> AppResult<Option<String>> {
    ensure_allowed_key(key)?;
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1;",
        params![key],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(|err| map_rusqlite_error(err, "read setting"))
}

/// Reads and validates a single setting entry; missing keys return the canonical default.
/// Corrupt stored JSON returns [`crate::error::ErrorCode::SettingsInvalidValue`] without panicking.
pub fn get_setting(conn: &Connection, key: &str) -> AppResult<SettingEntryDto> {
    ensure_allowed_key(key)?;
    let value_json = match read_stored_raw(conn, key)? {
        Some(raw) => validate_and_canonicalize(key, &raw)?,
        None => default_json_for(key)?,
    };
    Ok(SettingEntryDto {
        key: key.to_string(),
        value_json,
    })
}

/// Validates and atomically upserts a single setting entry.
pub fn set_setting(conn: &Connection, key: &str, raw_json: &str) -> AppResult<SettingEntryDto> {
    let canonical = validate_and_canonicalize(key, raw_json)?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value;",
        params![key, &canonical],
    )
    .map_err(|err| map_rusqlite_error(err, "write setting"))?;
    Ok(SettingEntryDto {
        key: key.to_string(),
        value_json: canonical,
    })
}

pub fn get_theme(conn: &Connection) -> AppResult<ThemeSetting> {
    let entry = get_setting(conn, KEY_THEME)?;
    serde_json::from_str(&entry.value_json).map_err(|err| {
        AppError::settings_invalid_value("Stored theme setting is invalid.", Some(err.to_string()))
    })
}

pub fn set_theme(conn: &Connection, theme: ThemeSetting) -> AppResult<ThemeSetting> {
    let json = serde_json::to_string(&theme).map_err(|err| {
        AppError::settings_invalid_value("Failed to encode theme setting.", Some(err.to_string()))
    })?;
    let _ = set_setting(conn, KEY_THEME, &json)?;
    Ok(theme)
}

pub fn get_last_backup_at(conn: &Connection) -> AppResult<Option<String>> {
    let entry = get_setting(conn, KEY_LAST_BACKUP_AT)?;
    serde_json::from_str(&entry.value_json).map_err(|err| {
        AppError::settings_invalid_value(
            "Stored last backup timestamp is invalid.",
            Some(err.to_string()),
        )
    })
}

pub fn set_last_backup_at(conn: &Connection, value: Option<&str>) -> AppResult<()> {
    let json = serde_json::to_string(&value).map_err(|err| {
        AppError::settings_invalid_value(
            "Failed to encode last backup timestamp.",
            Some(err.to_string()),
        )
    })?;
    let _ = set_setting(conn, KEY_LAST_BACKUP_AT, &json)?;
    Ok(())
}

pub fn get_games_since_backup(conn: &Connection) -> AppResult<u64> {
    let entry = get_setting(conn, KEY_GAMES_SINCE_BACKUP)?;
    serde_json::from_str(&entry.value_json).map_err(|err| {
        AppError::settings_invalid_value(
            "Stored games since backup count is invalid.",
            Some(err.to_string()),
        )
    })
}

pub fn set_games_since_backup(conn: &Connection, count: u64) -> AppResult<()> {
    let json = serde_json::to_string(&count).map_err(|err| {
        AppError::settings_invalid_value(
            "Failed to encode games since backup count.",
            Some(err.to_string()),
        )
    })?;
    let _ = set_setting(conn, KEY_GAMES_SINCE_BACKUP, &json)?;
    Ok(())
}

pub fn get_pause_on_battery(conn: &Connection) -> AppResult<bool> {
    let entry = get_setting(conn, KEY_PAUSE_ON_BATTERY)?;
    serde_json::from_str(&entry.value_json).map_err(|err| {
        AppError::settings_invalid_value(
            "Stored pause on battery setting is invalid.",
            Some(err.to_string()),
        )
    })
}

pub fn set_pause_on_battery(conn: &Connection, enabled: bool) -> AppResult<()> {
    let json = serde_json::to_string(&enabled).map_err(|err| {
        AppError::settings_invalid_value(
            "Failed to encode pause on battery setting.",
            Some(err.to_string()),
        )
    })?;
    let _ = set_setting(conn, KEY_PAUSE_ON_BATTERY, &json)?;
    Ok(())
}

/// Reads all supported settings strictly, returning an error if any stored value is corrupt.
pub fn get_all_settings(conn: &Connection) -> AppResult<AppSettingsDto> {
    Ok(AppSettingsDto {
        theme: get_theme(conn)?,
        last_backup_at: get_last_backup_at(conn)?,
        games_since_backup: get_games_since_backup(conn)?,
        pause_on_battery: get_pause_on_battery(conn)?,
    })
}

/// Resilient backup-reminder read that falls back cleanly if reminder settings are corrupt.
pub fn read_backup_reminder_settings_lenient(conn: &Connection) -> (Option<String>, u64, bool) {
    let mut had_corrupt = false;
    let last_backup_at = match get_last_backup_at(conn) {
        Ok(v) => v,
        Err(_) => {
            had_corrupt = true;
            None
        }
    };
    let games_since_backup = match get_games_since_backup(conn) {
        Ok(v) => v,
        Err(_) => {
            had_corrupt = true;
            0
        }
    };
    (last_backup_at, games_since_backup, had_corrupt)
}

/// Resets `games_since_backup = 0` and stores `last_backup_at = created_at` in one transaction.
pub fn record_manual_backup(conn: &mut Connection, created_at: &str) -> AppResult<()> {
    let ts_json = validate_and_canonicalize(
        KEY_LAST_BACKUP_AT,
        &serde_json::to_string(&created_at).map_err(|err| {
            AppError::settings_invalid_value(
                "Failed to encode backup timestamp.",
                Some(err.to_string()),
            )
        })?,
    )?;
    let tx = conn
        .transaction()
        .map_err(|err| map_rusqlite_error(err, "begin manual backup settings transaction"))?;
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value;",
        params![KEY_LAST_BACKUP_AT, &ts_json],
    )
    .map_err(|err| map_rusqlite_error(err, "update last_backup_at"))?;
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, '0') \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value;",
        params![KEY_GAMES_SINCE_BACKUP],
    )
    .map_err(|err| map_rusqlite_error(err, "reset games_since_backup"))?;
    tx.commit()
        .map_err(|err| map_rusqlite_error(err, "commit manual backup settings transaction"))?;
    Ok(())
}
