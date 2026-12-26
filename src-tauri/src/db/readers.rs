// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded read-only SQLite connection pool (`OpenFlags` omits `SQLITE_OPEN_URI`).

use std::path::Path;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::db::error::map_rusqlite_error;
use crate::error::{AppError, AppResult};

/// Opens a single read-only SQLite connection with required per-connection pragmas.
/// Explicitly omits `SQLITE_OPEN_URI` so `#` and `?` in filesystem paths stay literal.
pub fn open_read_only_connection(db_path: &Path, busy_timeout_ms: u64) -> AppResult<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let conn = Connection::open_with_flags(db_path, flags)
        .map_err(|err| map_rusqlite_error(err, "open read-only SQLite connection"))?;
    conn.busy_timeout(Duration::from_millis(busy_timeout_ms))
        .map_err(|err| map_rusqlite_error(err, "configure reader busy_timeout"))?;
    let timeout_i64 = i64::try_from(busy_timeout_ms).unwrap_or(5_000);
    conn.pragma_update(None, "busy_timeout", timeout_i64)
        .map_err(|err| map_rusqlite_error(err, "configure reader PRAGMA busy_timeout"))?;
    conn.pragma_update(None, "foreign_keys", "ON")
        .map_err(|err| map_rusqlite_error(err, "configure reader PRAGMA foreign_keys"))?;
    Ok(conn)
}

/// Fixed-size pool of read-only SQLite connections.
pub struct ReaderPool {
    pool_size: usize,
    connections: Mutex<Vec<Connection>>,
    available: Condvar,
}

impl ReaderPool {
    pub fn open(db_path: &Path, pool_size: usize, busy_timeout_ms: u64) -> AppResult<Self> {
        let actual_size = pool_size.max(1);
        let mut conns = Vec::with_capacity(actual_size);
        for _ in 0..actual_size {
            conns.push(open_read_only_connection(db_path, busy_timeout_ms)?);
        }
        Ok(Self {
            pool_size: actual_size,
            connections: Mutex::new(conns),
            available: Condvar::new(),
        })
    }

    #[must_use]
    pub const fn size(&self) -> usize {
        self.pool_size
    }

    /// Checks out a read-only connection, waiting briefly if all slots are busy.
    pub fn checkout(&self) -> AppResult<ReaderGuard<'_>> {
        let mut guard = self.connections.lock().map_err(|_| {
            AppError::internal(
                "Database reader pool became unavailable.",
                Some("reader pool mutex poisoned"),
            )
        })?;
        while guard.is_empty() {
            let (next_guard, timeout) = self
                .available
                .wait_timeout(guard, Duration::from_secs(5))
                .map_err(|_| {
                    AppError::internal(
                        "Database reader pool wait failed.",
                        Some("reader pool condvar poisoned"),
                    )
                })?;
            guard = next_guard;
            if timeout.timed_out() && guard.is_empty() {
                return Err(AppError::with_default_recovery(
                    crate::error::ErrorCode::DatabaseLocked,
                    "All database reader connections are currently busy.",
                    Some("reader pool checkout timeout"),
                ));
            }
        }
        let conn = guard.pop().ok_or_else(|| {
            AppError::internal(
                "Database reader pool became empty unexpectedly.",
                None::<String>,
            )
        })?;
        Ok(ReaderGuard {
            pool: self,
            conn: Some(conn),
        })
    }

    fn return_conn(&self, conn: Connection) {
        if let Ok(mut guard) = self.connections.lock() {
            guard.push(conn);
            self.available.notify_one();
        }
    }
}

/// RAII handle returning a checked-out read-only connection to [`ReaderPool`].
pub struct ReaderGuard<'a> {
    pool: &'a ReaderPool,
    conn: Option<Connection>,
}

impl std::ops::Deref for ReaderGuard<'_> {
    type Target = Connection;

    fn deref(&self) -> &Self::Target {
        // `conn` is always `Some` until `Drop`.
        self.conn
            .as_ref()
            .expect("ReaderGuard connection already returned")
    }
}

impl Drop for ReaderGuard<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.return_conn(conn);
        }
    }
}
