// SPDX-License-Identifier: GPL-3.0-or-later

//! Cross-platform UCI engine child spawn and orphan-proof cleanup (`docs/SPEC.md` Part 4.2, ADR-011).
//!
//! - Windows: applies `CREATE_NO_WINDOW` (`0x0800_0000`) and attaches the child to a
//!   `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` Job Object via `crate::platform::ChildJob`.
//! - Unix: places the child in its own process group (`process_group(0)` plus
//!   `PR_SET_PDEATHSIG = SIGTERM` on Linux) and guarantees `killpg(SIGKILL)` cleanup
//!   on force-kill or guard drop unless already cleanly reaped.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};

use crate::error::{AppError, AppResult, ErrorCode};
use crate::platform;

/// Windows `CREATE_NO_WINDOW` flag applied to engine child spawns (`0x0800_0000`).
pub const CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;

/// Guard owning platform orphan-prevention handles until the child is confirmed reaped.
pub struct ProcessGuard {
    #[cfg(windows)]
    _job: platform::ChildJob,
    #[cfg(unix)]
    pgid: Option<i32>,
    #[cfg(unix)]
    disarmed: bool,
}

impl ProcessGuard {
    /// Marks the child as reaped so dropping this guard will never signal a recycled PID.
    pub fn disarm(&mut self) {
        #[cfg(unix)]
        {
            self.disarmed = true;
        }
    }

    /// Returns the Unix process group ID while armed, if available.
    #[cfg(unix)]
    #[must_use]
    pub const fn active_pgid(&self) -> Option<i32> {
        if self.disarmed { None } else { self.pgid }
    }
}

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            if !self.disarmed
                && let Some(pgid) = self.pgid
            {
                let _ = platform::terminate_process_group(pgid, platform::SIGKILL);
            }
        }
        // On Windows, dropping `_job` closes the Job Object handle, triggering
        // `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` inside the kernel automatically.
    }
}

/// Spawned engine child process with piped stdio and platform orphan-cleanup guard.
pub struct SpawnedEngine {
    pub child: Child,
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub stderr: ChildStderr,
    pub pid: Option<u32>,
    pub guard: ProcessGuard,
}

/// Spawns `executable` with hidden console (Windows), piped stdio, and orphan protection.
pub fn spawn_engine(executable: &Path) -> AppResult<SpawnedEngine> {
    let metadata = std::fs::metadata(executable).map_err(|err| {
        AppError::with_default_recovery(
            ErrorCode::EngineMissing,
            format!(
                "Chess engine executable was not found at '{}'.",
                executable.display()
            ),
            Some(format!("metadata failed: {err}")),
        )
    })?;
    if !metadata.is_file() {
        return Err(AppError::with_default_recovery(
            ErrorCode::EngineMissing,
            format!(
                "Chess engine path '{}' is not a file.",
                executable.display()
            ),
            None::<String>,
        ));
    }

    let mut cmd = Command::new(executable);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    // Apply `CREATE_NO_WINDOW` (0x0800_0000) on Windows via `crate::platform`.
    platform::configure_tokio_command(&mut cmd);

    #[cfg(unix)]
    platform::prepare_tokio_unix_child(&mut cmd);

    let mut child = cmd.spawn().map_err(|err| {
        let message = match err.kind() {
            std::io::ErrorKind::NotFound => format!(
                "Chess engine executable was not found at '{}'.",
                executable.display()
            ),
            std::io::ErrorKind::PermissionDenied => format!(
                "Chess engine executable at '{}' is blocked or not executable.",
                executable.display()
            ),
            _ => format!(
                "Failed to launch chess engine at '{}'.",
                executable.display()
            ),
        };
        AppError::with_default_recovery(ErrorCode::EngineMissing, message, Some(err.to_string()))
    })?;

    let pid = child.id();

    #[cfg(windows)]
    let guard = {
        let job = platform::ChildJob::new_kill_on_close().map_err(|err| {
            let _ = child.start_kill();
            err
        })?;
        let Some(raw_handle) = child.raw_handle() else {
            let _ = child.start_kill();
            return Err(AppError::platform(
                "Engine process handle was unavailable for job object assignment.",
                None::<String>,
            ));
        };
        // SAFETY: `child` has not been waited on and remains alive for this call.
        if let Err(err) = unsafe { job.assign_raw_handle(raw_handle) } {
            let _ = child.start_kill();
            return Err(err);
        }
        ProcessGuard { _job: job }
    };

    #[cfg(unix)]
    let guard = {
        let pgid = pid.and_then(|p| i32::try_from(p).ok()).filter(|&p| p > 0);
        ProcessGuard {
            pgid,
            disarmed: false,
        }
    };

    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.start_kill();
        return Err(AppError::with_default_recovery(
            ErrorCode::EngineCrash,
            "Failed to open stdin/stdout/stderr pipes to the chess engine.",
            None::<String>,
        ));
    };

    Ok(SpawnedEngine {
        child,
        stdin,
        stdout,
        stderr,
        pid,
        guard,
    })
}

/// Force-kills the engine process (and its Unix process group) and reaps it cleanly.
pub async fn force_kill_and_reap(child: &mut Child, guard: &mut ProcessGuard, wait_cap: Duration) {
    #[cfg(unix)]
    if let Some(pgid) = guard.active_pgid() {
        let _ = platform::terminate_process_group(pgid, platform::SIGKILL);
    }

    let _ = child.start_kill();
    let _ = tokio::time::timeout(wait_cap, child.wait()).await;
    guard.disarm();
}
