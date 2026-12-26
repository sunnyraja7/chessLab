// SPDX-License-Identifier: GPL-3.0-or-later

//! Dedicated single-writer thread backed by a bounded `sync_channel`.

use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::error::{AppError, AppResult, ErrorCode};

type WriteJob = Box<dyn FnOnce(&mut Connection) + Send>;

const SEND_BACKOFF_TIMEOUT: Duration = Duration::from_secs(5);
const SEND_BACKOFF_STEP: Duration = Duration::from_millis(2);

/// Owns the sole read-write SQLite [`Connection`] on a dedicated worker thread.
pub struct WriterHandle {
    sender: Option<SyncSender<WriteJob>>,
    thread: Option<JoinHandle<()>>,
    queue_capacity: usize,
}

impl WriterHandle {
    pub fn spawn(mut conn: Connection, queue_capacity: usize) -> AppResult<Self> {
        let cap = queue_capacity.max(1);
        let (tx, rx) = mpsc::sync_channel::<WriteJob>(cap);
        let handle = thread::Builder::new()
            .name("chesslab-db-writer".to_string())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(&mut conn);
                }
            })
            .map_err(|err| {
                AppError::internal(
                    "Could not start the database writer thread.",
                    Some(err.to_string()),
                )
            })?;
        Ok(Self {
            sender: Some(tx),
            thread: Some(handle),
            queue_capacity: cap,
        })
    }

    #[must_use]
    pub const fn queue_capacity(&self) -> usize {
        self.queue_capacity
    }

    /// Submits a write closure to the bounded channel, retrying briefly on full queue
    /// before failing cleanly with [`ErrorCode::DatabaseLocked`].
    pub fn execute<T, F>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let sender = self.sender.as_ref().ok_or_else(|| {
            AppError::internal(
                "Database writer thread has already shut down.",
                None::<String>,
            )
        })?;
        let (reply_tx, reply_rx) = mpsc::sync_channel::<AppResult<T>>(1);
        let mut job: WriteJob = Box::new(move |conn| {
            let result = f(conn);
            let _ = reply_tx.send(result);
        });

        let deadline = Instant::now() + SEND_BACKOFF_TIMEOUT;
        loop {
            match sender.try_send(job) {
                Ok(()) => break,
                Err(TrySendError::Disconnected(_)) => {
                    return Err(AppError::internal(
                        "Database writer thread disconnected unexpectedly.",
                        None::<String>,
                    ));
                }
                Err(TrySendError::Full(returned)) => {
                    if Instant::now() >= deadline {
                        return Err(AppError::with_default_recovery(
                            ErrorCode::DatabaseLocked,
                            "Database write queue is full; please retry.",
                            Some(format!("queue_capacity={}", self.queue_capacity)),
                        ));
                    }
                    job = returned;
                    thread::sleep(SEND_BACKOFF_STEP);
                }
            }
        }

        reply_rx.recv().map_err(|_| {
            AppError::internal(
                "Database writer dropped the response before completing.",
                None::<String>,
            )
        })?
    }
}

impl Drop for WriterHandle {
    fn drop(&mut self) {
        // Dropping the sender disconnects the channel, allowing queued jobs to drain
        // and waking `rx.recv()` so `join()` never deadlocks even if the queue was full.
        let _ = self.sender.take();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
