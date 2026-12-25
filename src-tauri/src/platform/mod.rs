// SPDX-License-Identifier: GPL-3.0-or-later

//! Cross-platform OS abstractions (`docs/DECISIONS.md` ADR-011).
//!
//! Keeps `ChessLabData` separate from the Tauri bundle identifier directory
//! (`app.chesslab.desktop`), configures child-process spawning and orphan
//! cleanup, queries power/battery status, and resolves the target Stockfish name.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{AppError, AppResult};

/// Dedicated user-data folder name, intentionally separate from `app.chesslab.desktop`.
pub const DATA_DIR_NAME: &str = "ChessLabData";

/// Power supply source reported by the operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PowerSource {
    Ac,
    Battery,
    Unknown,
}

/// Snapshot of system AC/battery state used for optional pause-on-battery (Part 13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PowerStatus {
    pub on_battery: bool,
    pub source: PowerSource,
    pub battery_percent: Option<u8>,
    pub has_battery: bool,
}

impl PowerStatus {
    #[must_use]
    pub const fn unknown() -> Self {
        Self {
            on_battery: false,
            source: PowerSource::Unknown,
            battery_percent: None,
            has_battery: false,
        }
    }
}

/// Non-sensitive platform diagnostics surfaced on the Settings screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PlatformInfo {
    pub os: String,
    pub arch: String,
    pub data_dir: String,
    pub logs_dir: String,
    pub backups_dir: String,
    pub db_path: String,
    pub stockfish_binary_name: String,
    pub power_status: PowerStatus,
}

fn is_whitespace_only(raw: &OsStr) -> bool {
    raw.to_str().is_some_and(|s| s.trim().is_empty())
}

fn has_windows_root(raw: &OsStr) -> bool {
    let Some(s) = raw.to_str() else {
        return Path::new(raw).is_absolute();
    };
    let bytes = s.as_bytes();
    // Drive-letter root: e.g. `C:\...` or `C:/...`
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    // UNC root: `\\server\share` (or `\\?\C:\...`)
    if let Some(rest) = s.strip_prefix(r"\\") {
        let mut parts = rest.split('\\').filter(|p| !p.trim().is_empty());
        return parts.next().is_some() && parts.next().is_some();
    }
    false
}

fn is_platform_absolute(raw: &OsStr, is_windows: bool) -> bool {
    if raw.is_empty() || is_whitespace_only(raw) {
        return false;
    }
    if is_windows {
        has_windows_root(raw)
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            raw.as_bytes().starts_with(b"/")
        }
        #[cfg(not(unix))]
        {
            Path::new(raw).is_absolute()
        }
    }
}

/// Pure testable resolver for the `ChessLabData` directory across platforms.
pub fn resolve_data_dir_from_env(
    override_dir: Option<&Path>,
    local_app_data: Option<&OsStr>,
    xdg_data_home: Option<&OsStr>,
    home: Option<&OsStr>,
    is_windows: bool,
) -> AppResult<PathBuf> {
    if let Some(dir) = override_dir {
        let raw = dir.as_os_str();
        if raw.is_empty() || is_whitespace_only(raw) {
            return Err(AppError::path_invalid(
                "Data directory override cannot be empty or whitespace-only.",
                None::<String>,
            ));
        }
        if !is_platform_absolute(raw, is_windows) {
            return Err(AppError::path_invalid(
                "Data directory override must be an absolute path.",
                None::<String>,
            ));
        }
        return Ok(dir.to_path_buf());
    }

    if is_windows {
        let base = local_app_data
            .filter(|v| is_platform_absolute(v, true))
            .ok_or_else(|| {
                AppError::platform(
                    "Could not locate LOCALAPPDATA for ChessLabData.",
                    Some("LOCALAPPDATA environment variable is missing, empty, or not absolute"),
                )
            })?;
        return Ok(PathBuf::from(base).join(DATA_DIR_NAME));
    }

    if let Some(xdg) = xdg_data_home.filter(|v| is_platform_absolute(v, false)) {
        return Ok(PathBuf::from(xdg).join(DATA_DIR_NAME));
    }

    if let Some(home_dir) = home.filter(|v| is_platform_absolute(v, false)) {
        return Ok(PathBuf::from(home_dir)
            .join(".local")
            .join("share")
            .join(DATA_DIR_NAME));
    }

    Err(AppError::platform(
        "Could not locate a user data directory for ChessLabData.",
        Some("Neither absolute XDG_DATA_HOME nor absolute HOME is set"),
    ))
}

/// Resolves the Windows `%LOCALAPPDATA%\ChessLabData` path (pure helper for unit tests).
pub fn resolve_windows_data_dir(
    override_dir: Option<&Path>,
    local_app_data: Option<&OsStr>,
) -> AppResult<PathBuf> {
    resolve_data_dir_from_env(override_dir, local_app_data, None, None, true)
}

/// Resolves the Unix `$XDG_DATA_HOME/ChessLabData` or `$HOME/.local/share/ChessLabData` path.
pub fn resolve_unix_data_dir(
    override_dir: Option<&Path>,
    xdg_data_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> AppResult<PathBuf> {
    resolve_data_dir_from_env(override_dir, None, xdg_data_home, home, false)
}

/// Resolves the active `ChessLabData` directory from runtime environment variables.
pub fn data_dir(override_dir: Option<&Path>) -> AppResult<PathBuf> {
    let local_app_data = std::env::var_os("LOCALAPPDATA");
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME");
    let home = std::env::var_os("HOME");
    resolve_data_dir_from_env(
        override_dir,
        local_app_data.as_deref(),
        xdg_data_home.as_deref(),
        home.as_deref(),
        cfg!(windows),
    )
}

#[must_use]
pub fn logs_dir(base: &Path) -> PathBuf {
    base.join("logs")
}

#[must_use]
pub fn backups_dir(base: &Path) -> PathBuf {
    base.join("backups")
}

#[must_use]
pub fn db_path(base: &Path) -> PathBuf {
    base.join("chesslab.db")
}

#[must_use]
pub fn screenshots_dir(base: &Path) -> PathBuf {
    base.join("screenshots")
}

/// Target-conditional Stockfish 19 binary filename.
#[must_use]
pub const fn stockfish_binary_name() -> &'static str {
    if cfg!(windows) {
        "stockfish-windows-x86-64-universal.exe"
    } else {
        "stockfish-linux-x86-64-universal"
    }
}

/// Creation flags applied to spawned child processes (`CREATE_NO_WINDOW` on Windows).
#[cfg(windows)]
pub const CHILD_CREATION_FLAGS: u32 = windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[cfg(not(windows))]
pub const CHILD_CREATION_FLAGS: u32 = 0;

/// Configures a `std::process::Command` so console windows stay hidden on Windows.
pub fn configure_child_command(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CHILD_CREATION_FLAGS);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Configures a `tokio::process::Command` so console windows stay hidden on Windows.
pub fn configure_tokio_command(cmd: &mut tokio::process::Command) {
    configure_child_command(cmd.as_std_mut());
}

// ---------------------------------------------------------------------------
// Orphan prevention: Windows Job Object (UNVERIFIED runtime on Linux dev VM)
// ---------------------------------------------------------------------------

#[cfg(windows)]
pub struct ChildJob(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
// SAFETY: A Windows Job Object handle is kernel-managed and safe to transfer/share
// for process assignment and deterministic closure in `Drop`.
unsafe impl Send for ChildJob {}

#[cfg(windows)]
unsafe impl Sync for ChildJob {}

#[cfg(windows)]
impl ChildJob {
    /// Creates an anonymous Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    pub fn new_kill_on_close() -> AppResult<Self> {
        use std::ptr;
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        // SAFETY: Passing null security attributes and null name creates an anonymous Job Object.
        // `CreateJobObjectW` returns NULL (not INVALID_HANDLE_VALUE) on failure.
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            let err = unsafe { GetLastError() };
            return Err(AppError::platform(
                "Could not create process cleanup job object.",
                Some(format!("CreateJobObjectW failed with Win32 error {err}")),
            ));
        }

        let job = Self(handle);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let info_len = u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|_| {
            AppError::platform(
                "Process cleanup job configuration size overflow.",
                None::<String>,
            )
        })?;

        // SAFETY: `job.0` is valid and `info` is initialized for `info_len` bytes.
        let ok = unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                info_len,
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(AppError::platform(
                "Could not configure process cleanup job object.",
                Some(format!(
                    "SetInformationJobObject failed with Win32 error {err}"
                )),
            ));
        }

        Ok(job)
    }

    /// Assigns a spawned `std::process::Child` to this kill-on-close Job Object.
    pub fn assign_child(&self, child: &std::process::Child) -> AppResult<()> {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: `child` is borrowed alive for the duration of this call, so its raw handle
        // is a valid open process handle.
        unsafe { self.assign_raw_handle(child.as_raw_handle()) }
    }

    /// Assigns an open process handle (e.g. from `tokio::process::Child::raw_handle`) to this job.
    ///
    /// # Safety
    /// `process_handle` must be a valid, open Windows process handle with permission to assign
    /// to a Job Object for the duration of this call.
    pub unsafe fn assign_raw_handle(
        &self,
        process_handle: std::os::windows::io::RawHandle,
    ) -> AppResult<()> {
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;

        // SAFETY: `self.0` is owned by `self` and the caller guarantees `process_handle` is a
        // valid open process handle.
        let ok = unsafe { AssignProcessToJobObject(self.0, process_handle) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(AppError::platform(
                "Could not attach engine process to cleanup job object.",
                Some(format!(
                    "AssignProcessToJobObject failed with Win32 error {err}"
                )),
            ));
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for ChildJob {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is uniquely owned by this `ChildJob` and closed once on drop.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Orphan prevention: Unix process groups + Linux PR_SET_PDEATHSIG
// ---------------------------------------------------------------------------

#[cfg(unix)]
pub const SIGTERM: i32 = libc::SIGTERM;

#[cfg(unix)]
pub const SIGKILL: i32 = libc::SIGKILL;

/// Places a Unix child into its own process group (`process_group(0)`) and, on Linux,
/// sets `PR_SET_PDEATHSIG = SIGTERM` as defense-in-depth alongside explicit `killpg` cleanup.
///
/// Note: On Linux, `PR_SET_PDEATHSIG` fires when the spawning *thread* exits, so callers
/// that spawn from short-lived threads should still rely on `terminate_process_group`.
#[cfg(unix)]
pub fn prepare_unix_child(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;

    cmd.process_group(0);

    #[cfg(target_os = "linux")]
    {
        // SAFETY: `getpid` is safe and called in the parent before fork.
        let expected_parent_pid = unsafe { libc::getpid() };

        // SAFETY: Only async-signal-safe libc calls (`prctl`, `getppid`, `raise`) execute
        // between fork and exec; no allocations, locks, or Rust formatting occur.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM as libc::c_ulong) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != expected_parent_pid {
                    libc::raise(libc::SIGTERM);
                }
                Ok(())
            });
        }
    }
}

/// Applies [`prepare_unix_child`] to a `tokio::process::Command`.
#[cfg(unix)]
pub fn prepare_tokio_unix_child(cmd: &mut tokio::process::Command) {
    prepare_unix_child(cmd.as_std_mut());
}

/// Sends `sig` to the entire Unix process group `pgid`.
///
/// Rejects `pgid <= 0` so callers can never accidentally signal their own group (`0`)
/// or every process owned by the user (`-1`).
#[cfg(unix)]
pub fn terminate_process_group(pgid: i32, sig: i32) -> AppResult<()> {
    if pgid <= 0 {
        return Err(AppError::invalid_input(
            "Refusing to terminate an invalid process group.",
            Some(format!("pgid={pgid}")),
        ));
    }

    // SAFETY: `pgid` is strictly positive; `killpg` delivers `sig` to that group only.
    let rc = unsafe { libc::killpg(pgid, sig) };
    if rc == 0 {
        return Ok(());
    }

    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::ESRCH) {
        return Ok(());
    }

    Err(AppError::platform(
        "Failed to terminate engine process group.",
        Some(format!("killpg({pgid}, {sig}) failed: {err}")),
    ))
}

// ---------------------------------------------------------------------------
// Power status (AC / Battery)
// ---------------------------------------------------------------------------

#[cfg(windows)]
pub fn query_power_status() -> PowerStatus {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    // `windows-sys 0.101.0` does not export AC_LINE_* / BATTERY_FLAG_* constants.
    const AC_LINE_OFFLINE: u8 = 0;
    const AC_LINE_ONLINE: u8 = 1;
    const BATTERY_FLAG_NO_SYSTEM_BATTERY: u8 = 128;
    const BATTERY_FLAG_UNKNOWN: u8 = 255;

    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` points to a valid writable SYSTEM_POWER_STATUS struct.
    let ok = unsafe { GetSystemPowerStatus(&mut status) };
    if ok == 0 {
        return PowerStatus::unknown();
    }

    let has_battery = status.BatteryFlag != BATTERY_FLAG_UNKNOWN
        && (status.BatteryFlag & BATTERY_FLAG_NO_SYSTEM_BATTERY) == 0;
    let battery_percent = if has_battery && status.BatteryLifePercent <= 100 {
        Some(status.BatteryLifePercent)
    } else {
        None
    };

    let (source, on_battery) = match status.ACLineStatus {
        AC_LINE_ONLINE => (PowerSource::Ac, false),
        AC_LINE_OFFLINE => (PowerSource::Battery, true),
        _ => (PowerSource::Unknown, false),
    };

    PowerStatus {
        on_battery,
        source,
        battery_percent,
        has_battery,
    }
}

/// Pure testable parser for a Linux `/sys/class/power_supply`-shaped directory.
#[cfg(any(target_os = "linux", test))]
pub fn parse_linux_power_supply(dir: &Path) -> PowerStatus {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return PowerStatus::unknown();
    };

    let mut entries: Vec<PathBuf> = read_dir
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();

    let mut any_mains_online = false;
    let mut saw_mains_offline = false;
    let mut has_battery = false;
    let mut any_battery_discharging = false;
    let mut any_battery_charging = false;
    let mut discharging_battery_percent: Option<u8> = None;
    let mut fallback_battery_percent: Option<u8> = None;

    for entry in entries {
        if !entry.is_dir() {
            continue;
        }
        let Some(kind) = read_trimmed_lower(&entry.join("type")) else {
            continue;
        };

        match kind.as_str() {
            "mains" | "usb" | "usb_pd" | "usb_c" => {
                if let Some(online) = read_trimmed_lower(&entry.join("online")) {
                    if online == "1" {
                        any_mains_online = true;
                    } else if online == "0" {
                        saw_mains_offline = true;
                    }
                }
            }
            "battery" => {
                // Skip peripheral device batteries (e.g. wireless mice/keyboards).
                if matches!(
                    read_trimmed_lower(&entry.join("scope")).as_deref(),
                    Some("device")
                ) {
                    continue;
                }
                if matches!(
                    read_trimmed_lower(&entry.join("present")).as_deref(),
                    Some("0")
                ) {
                    continue;
                }

                has_battery = true;
                let status = read_trimmed_lower(&entry.join("status"));
                let is_discharging = status.as_deref() == Some("discharging");
                if is_discharging {
                    any_battery_discharging = true;
                } else if matches!(status.as_deref(), Some("charging" | "full")) {
                    any_battery_charging = true;
                }

                let parsed_pct = read_trimmed_lower(&entry.join("capacity"))
                    .and_then(|raw_cap| raw_cap.parse::<u8>().ok())
                    .filter(|&pct| pct <= 100);
                if let Some(pct) = parsed_pct {
                    if is_discharging && discharging_battery_percent.is_none() {
                        discharging_battery_percent = Some(pct);
                    }
                    if fallback_battery_percent.is_none() {
                        fallback_battery_percent = Some(pct);
                    }
                }
            }
            _ => {}
        }
    }

    let (source, on_battery) = if any_mains_online {
        (PowerSource::Ac, false)
    } else if any_battery_discharging {
        (PowerSource::Battery, true)
    } else if has_battery && any_battery_charging {
        (PowerSource::Ac, false)
    } else if has_battery && saw_mains_offline {
        (PowerSource::Battery, true)
    } else {
        (PowerSource::Unknown, false)
    };

    PowerStatus {
        on_battery,
        source,
        battery_percent: discharging_battery_percent.or(fallback_battery_percent),
        has_battery,
    }
}

#[cfg(any(target_os = "linux", test))]
fn read_trimmed_lower(path: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

#[cfg(target_os = "linux")]
pub fn query_power_status() -> PowerStatus {
    parse_linux_power_supply(Path::new("/sys/class/power_supply"))
}

#[cfg(all(not(windows), not(target_os = "linux")))]
pub fn query_power_status() -> PowerStatus {
    PowerStatus::unknown()
}

/// Collects platform diagnostics for the Settings screen.
pub fn platform_info(override_dir: Option<&Path>) -> AppResult<PlatformInfo> {
    let resolved = data_dir(override_dir)?;
    Ok(PlatformInfo {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        data_dir: resolved.to_string_lossy().into_owned(),
        logs_dir: logs_dir(&resolved).to_string_lossy().into_owned(),
        backups_dir: backups_dir(&resolved).to_string_lossy().into_owned(),
        db_path: db_path(&resolved).to_string_lossy().into_owned(),
        stockfish_binary_name: stockfish_binary_name().to_string(),
        power_status: query_power_status(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;
    use std::ffi::OsString;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TestTempDir(PathBuf);

    impl TestTempDir {
        fn new(label: &str) -> Self {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "chesslab-platform-{label}-{}-{seq}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TestTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn data_dir_windows_uses_local_app_data_and_separate_folder() {
        let base = OsString::from(r"C:\Users\Alice Smith\AppData\Local");
        let resolved = resolve_windows_data_dir(None, Some(&base)).expect("windows path");
        assert!(resolved.to_string_lossy().ends_with("ChessLabData"));
        assert!(!resolved.to_string_lossy().contains("app.chesslab.desktop"));

        let missing = resolve_windows_data_dir(None, None);
        assert!(missing.is_err());
        assert_eq!(missing.expect_err("err").code, ErrorCode::PlatformError);
    }

    #[test]
    fn data_dir_unix_prefers_absolute_xdg_then_home_and_supports_spaces_and_unicode() {
        let xdg = OsString::from("/home/josé user/my data");
        let home = OsString::from("/home/josé user");
        let resolved = resolve_unix_data_dir(None, Some(&xdg), Some(&home)).expect("unix xdg path");
        assert_eq!(
            resolved,
            PathBuf::from("/home/josé user/my data/ChessLabData")
        );

        let relative_xdg = OsString::from("relative/data");
        let fallback =
            resolve_unix_data_dir(None, Some(&relative_xdg), Some(&home)).expect("fallback");
        assert_eq!(
            fallback,
            PathBuf::from("/home/josé user/.local/share/ChessLabData")
        );

        let override_dir = PathBuf::from("/tmp/CHESSLAB тест dir");
        let overridden =
            resolve_unix_data_dir(Some(&override_dir), Some(&xdg), Some(&home)).expect("override");
        assert_eq!(overridden, override_dir);

        let empty_override = resolve_unix_data_dir(Some(Path::new("")), None, Some(&home));
        assert_eq!(
            empty_override.expect_err("empty override").code,
            ErrorCode::PathInvalid
        );

        let missing = resolve_unix_data_dir(None, None, None);
        assert_eq!(
            missing.expect_err("missing env").code,
            ErrorCode::PlatformError
        );
    }

    #[test]
    fn data_dir_rejects_whitespace_and_relative_override_home_and_local_app_data() {
        let home = OsString::from("/home/tester");

        for bad_override in ["", "   ", "rel/override"] {
            let err = resolve_unix_data_dir(Some(Path::new(bad_override)), None, Some(&home))
                .expect_err("invalid unix override");
            assert_eq!(
                err.code,
                ErrorCode::PathInvalid,
                "override={bad_override:?}"
            );
        }

        for bad_win_override in ["   ", r"relative\path", r"\\server"] {
            let err = resolve_windows_data_dir(Some(Path::new(bad_win_override)), None)
                .expect_err("invalid win override");
            assert_eq!(
                err.code,
                ErrorCode::PathInvalid,
                "win_override={bad_win_override:?}"
            );
        }

        let ws_home = OsString::from("   ");
        let rel_home = OsString::from("rel/home");
        let ws_xdg = OsString::from("   ");
        assert_eq!(
            resolve_unix_data_dir(None, Some(&ws_xdg), Some(&ws_home))
                .expect_err("ws home")
                .code,
            ErrorCode::PlatformError
        );
        assert_eq!(
            resolve_unix_data_dir(None, None, Some(&rel_home))
                .expect_err("rel home")
                .code,
            ErrorCode::PlatformError
        );
        assert_eq!(
            resolve_unix_data_dir(None, Some(&ws_xdg), Some(&home)).expect("fallback to home"),
            PathBuf::from("/home/tester/.local/share/ChessLabData")
        );

        let win_ws = OsString::from("   ");
        let win_rel = OsString::from(r"relative\path");
        assert_eq!(
            resolve_windows_data_dir(None, Some(&win_ws))
                .expect_err("win ws localappdata")
                .code,
            ErrorCode::PlatformError
        );
        assert_eq!(
            resolve_windows_data_dir(None, Some(&win_rel))
                .expect_err("win rel localappdata")
                .code,
            ErrorCode::PlatformError
        );

        let unc = OsString::from(r"\\server\share\LocalData");
        assert_eq!(
            resolve_windows_data_dir(None, Some(&unc)).expect("unc path"),
            PathBuf::from(r"\\server\share\LocalData").join(DATA_DIR_NAME)
        );
        let fwd_drive = OsString::from("C:/Users/Alice/AppData/Local");
        assert_eq!(
            resolve_windows_data_dir(None, Some(&fwd_drive)).expect("forward slash drive"),
            PathBuf::from("C:/Users/Alice/AppData/Local").join(DATA_DIR_NAME)
        );
    }

    #[test]
    fn subdir_helpers_append_expected_names() {
        let base = Path::new("/tmp/ChessLabData");
        assert_eq!(logs_dir(base), PathBuf::from("/tmp/ChessLabData/logs"));
        assert_eq!(
            backups_dir(base),
            PathBuf::from("/tmp/ChessLabData/backups")
        );
        assert_eq!(
            db_path(base),
            PathBuf::from("/tmp/ChessLabData/chesslab.db")
        );
        assert_eq!(
            screenshots_dir(base),
            PathBuf::from("/tmp/ChessLabData/screenshots")
        );
    }

    #[test]
    fn spawn_flags_and_stockfish_name_match_target() {
        #[cfg(windows)]
        {
            assert_eq!(CHILD_CREATION_FLAGS, 0x0800_0000);
            assert_eq!(
                stockfish_binary_name(),
                "stockfish-windows-x86-64-universal.exe"
            );
        }
        #[cfg(not(windows))]
        {
            assert_eq!(CHILD_CREATION_FLAGS, 0);
            assert_eq!(stockfish_binary_name(), "stockfish-linux-x86-64-universal");
        }
    }

    #[test]
    fn parse_linux_power_supply_handles_ac_battery_none_peripheral_and_malformed() {
        // AC online with battery charging
        let ac_dir = TestTempDir::new("ac");
        std::fs::create_dir_all(ac_dir.0.join("AC0")).expect("AC0");
        std::fs::write(ac_dir.0.join("AC0/type"), "Mains\n").expect("type");
        std::fs::write(ac_dir.0.join("AC0/online"), "1\n").expect("online");
        std::fs::create_dir_all(ac_dir.0.join("BAT0")).expect("BAT0");
        std::fs::write(ac_dir.0.join("BAT0/type"), "Battery\n").expect("type");
        std::fs::write(ac_dir.0.join("BAT0/status"), "Charging\n").expect("status");
        std::fs::write(ac_dir.0.join("BAT0/capacity"), "82\n").expect("capacity");
        assert_eq!(
            parse_linux_power_supply(&ac_dir.0),
            PowerStatus {
                on_battery: false,
                source: PowerSource::Ac,
                battery_percent: Some(82),
                has_battery: true,
            }
        );

        // On battery (discharging, mains offline)
        let bat_dir = TestTempDir::new("bat");
        std::fs::create_dir_all(bat_dir.0.join("USB0")).expect("USB0");
        std::fs::write(bat_dir.0.join("USB0/type"), "USB\n").expect("type");
        std::fs::write(bat_dir.0.join("USB0/online"), "0\n").expect("online");
        std::fs::create_dir_all(bat_dir.0.join("BAT0")).expect("BAT0");
        std::fs::write(bat_dir.0.join("BAT0/type"), "Battery\n").expect("type");
        std::fs::write(bat_dir.0.join("BAT0/status"), "Discharging\n").expect("status");
        std::fs::write(bat_dir.0.join("BAT0/capacity"), "47\n").expect("capacity");
        assert_eq!(
            parse_linux_power_supply(&bat_dir.0),
            PowerStatus {
                on_battery: true,
                source: PowerSource::Battery,
                battery_percent: Some(47),
                has_battery: true,
            }
        );

        // No power supplies / empty dir
        let empty_dir = TestTempDir::new("empty");
        assert_eq!(
            parse_linux_power_supply(&empty_dir.0),
            PowerStatus::unknown()
        );

        // Missing directory
        assert_eq!(
            parse_linux_power_supply(&empty_dir.0.join("nonexistent")),
            PowerStatus::unknown()
        );

        // Malformed capacity + peripheral device battery ignored
        let odd_dir = TestTempDir::new("odd");
        std::fs::create_dir_all(odd_dir.0.join("hidpp_battery_0")).expect("hid");
        std::fs::write(odd_dir.0.join("hidpp_battery_0/type"), "Battery\n").expect("type");
        std::fs::write(odd_dir.0.join("hidpp_battery_0/scope"), "Device\n").expect("scope");
        std::fs::write(odd_dir.0.join("hidpp_battery_0/status"), "Discharging\n").expect("status");
        std::fs::write(odd_dir.0.join("hidpp_battery_0/capacity"), "999\n").expect("cap");
        assert_eq!(parse_linux_power_supply(&odd_dir.0), PowerStatus::unknown());

        let bad_cap_dir = TestTempDir::new("badcap");
        std::fs::create_dir_all(bad_cap_dir.0.join("BAT0")).expect("BAT0");
        std::fs::write(bad_cap_dir.0.join("BAT0/type"), "Battery\n").expect("type");
        std::fs::write(bad_cap_dir.0.join("BAT0/status"), "Discharging\n").expect("status");
        std::fs::write(bad_cap_dir.0.join("BAT0/capacity"), "not-a-number\n").expect("cap");
        assert_eq!(
            parse_linux_power_supply(&bad_cap_dir.0),
            PowerStatus {
                on_battery: true,
                source: PowerSource::Battery,
                battery_percent: None,
                has_battery: true,
            }
        );

        // Unplugged USB supply alongside a charging battery reports AC (not false battery pause).
        let charging_dir = TestTempDir::new("usb_offline_charging");
        std::fs::create_dir_all(charging_dir.0.join("USB0")).expect("USB0");
        std::fs::write(charging_dir.0.join("USB0/type"), "USB_PD\n").expect("type");
        std::fs::write(charging_dir.0.join("USB0/online"), "0\n").expect("online");
        std::fs::create_dir_all(charging_dir.0.join("BAT0")).expect("BAT0");
        std::fs::write(charging_dir.0.join("BAT0/type"), "Battery\n").expect("type");
        std::fs::write(charging_dir.0.join("BAT0/status"), "Charging\n").expect("status");
        std::fs::write(charging_dir.0.join("BAT0/capacity"), "64\n").expect("capacity");
        assert_eq!(
            parse_linux_power_supply(&charging_dir.0),
            PowerStatus {
                on_battery: false,
                source: PowerSource::Ac,
                battery_percent: Some(64),
                has_battery: true,
            }
        );

        // Multiple batteries: prefer the discharging battery's percent.
        let multi_bat = TestTempDir::new("multi_bat");
        std::fs::create_dir_all(multi_bat.0.join("BAT0")).expect("BAT0");
        std::fs::write(multi_bat.0.join("BAT0/type"), "Battery\n").expect("type");
        std::fs::write(multi_bat.0.join("BAT0/status"), "Charging\n").expect("status");
        std::fs::write(multi_bat.0.join("BAT0/capacity"), "80\n").expect("capacity");
        std::fs::create_dir_all(multi_bat.0.join("BAT1")).expect("BAT1");
        std::fs::write(multi_bat.0.join("BAT1/type"), "Battery\n").expect("type");
        std::fs::write(multi_bat.0.join("BAT1/status"), "Discharging\n").expect("status");
        std::fs::write(multi_bat.0.join("BAT1/capacity"), "30\n").expect("capacity");
        assert_eq!(
            parse_linux_power_supply(&multi_bat.0),
            PowerStatus {
                on_battery: true,
                source: PowerSource::Battery,
                battery_percent: Some(30),
                has_battery: true,
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn terminate_process_group_rejects_non_positive_pgid() {
        let zero = terminate_process_group(0, SIGTERM);
        assert_eq!(zero.expect_err("pgid 0").code, ErrorCode::InvalidInput);

        let neg = terminate_process_group(-1, SIGTERM);
        assert_eq!(neg.expect_err("pgid -1").code, ErrorCode::InvalidInput);

        let neg_any = terminate_process_group(-42, SIGKILL);
        assert_eq!(neg_any.expect_err("pgid -42").code, ErrorCode::InvalidInput);
    }

    #[cfg(unix)]
    #[test]
    fn prepare_unix_child_isolates_and_terminates_process_group() {
        let mut cmd = std::process::Command::new("sleep");
        cmd.arg("30");
        configure_child_command(&mut cmd);
        prepare_unix_child(&mut cmd);

        let mut child = cmd.spawn().expect("spawn sleep child");
        let child_pid = i32::try_from(child.id()).expect("pid fits i32");

        // SAFETY: `getpgid` reads the process group ID of our spawned child.
        let child_pgid = unsafe { libc::getpgid(child_pid) };
        let own_pgid = unsafe { libc::getpgid(0) };
        assert_eq!(
            child_pgid, child_pid,
            "child should lead its own process group"
        );
        assert_ne!(
            child_pgid, own_pgid,
            "child must not share test runner pgid"
        );

        terminate_process_group(child_pgid, SIGTERM).expect("terminate child process group");
        let status = child.wait().expect("wait child");
        assert!(!status.success(), "terminated child should not exit 0");

        // Second terminate against exited process group succeeds cleanly (ESRCH).
        terminate_process_group(child_pgid, SIGTERM).expect("idempotent terminate");
    }

    #[test]
    fn platform_info_uses_override_dir() {
        let tmp = TestTempDir::new("info");
        let info = platform_info(Some(&tmp.0)).expect("platform info");
        assert_eq!(info.data_dir, tmp.0.to_string_lossy());
        assert_eq!(info.logs_dir, tmp.0.join("logs").to_string_lossy());
        assert_eq!(info.db_path, tmp.0.join("chesslab.db").to_string_lossy());
    }
}
