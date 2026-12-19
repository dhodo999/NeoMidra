// SteaMidra - Steam game setup and manifest tool (SFF)
// Copyright (c) 2025-2026 Midrag (https://github.com/Midrags)
//
// This file is part of SteaMidra.
//
// SteaMidra is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// SteaMidra is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with SteaMidra.  If not, see <https://www.gnu.org/licenses/>.

//! Worker-pool orchestration for the persistent download queue.
//!
//! Port of the queue advancement in `sff/gui/web_bridge.py` combined with the
//! retry loop from `sff/downloads/download_manager.py`. Jobs run through an
//! injected callback so the CLI layer supplies the real download pipeline.

use std::io;
use std::sync::{Arc, Condvar, Mutex};

use crate::download_manager::{progress_percent, retry_backoff_secs};
use crate::download_queue::{DownloadQueue, QueueItem, QueueState};

/// Injected download job: `(app_id, source, progress_cb, cancel_cb)`.
pub type QueueJobFn<'a> = dyn Fn(&str, &str, &(dyn Fn(u64, u64) + Sync), &(dyn Fn() -> bool + Sync)) -> Result<(), String>
    + Sync
    + 'a;

/// Injected progress observer `(app_id, current, total, percent)`.
pub type QueueProgressFn<'a> = dyn Fn(&str, u64, u64, u32) + Sync + 'a;

/// Configuration for [`run_queue_pool`].
pub struct QueuePoolConfig<'a> {
    /// Maximum parallel downloads (clamped to 1..=10 by the queue snapshot).
    pub concurrency: u32,
    /// Retries after the first failed attempt.
    pub max_retries: u32,
    /// Wall-clock timestamp source.
    pub now: &'a (dyn Fn() -> f64 + Sync),
    /// Retry delay hook (seconds).
    pub sleep: &'a (dyn Fn(u32) + Sync),
    /// Diagnostic log sink.
    pub log: &'a (dyn Fn(&str) + Sync),
    /// Progress observer.
    pub on_progress: &'a QueueProgressFn<'a>,
}

/// Counts from one [`run_queue_pool`] sweep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueRunSummary {
    /// Items claimed by workers.
    pub started: usize,
    /// Items that finished successfully.
    pub completed: usize,
    /// Items that failed after retries.
    pub failed: usize,
    /// Items removed after cancellation.
    pub cancelled: usize,
    /// Items returned to queued+paused.
    pub paused: usize,
}

/// Claims the next queued unpaused item when a parallel slot is free.
pub fn claim_next(
    queue: &DownloadQueue,
    concurrency: u32,
    now: f64,
) -> io::Result<Option<QueueItem>> {
    let snapshot = queue.snapshot(concurrency);
    if snapshot.paused {
        return Ok(None);
    }
    let limit = snapshot.concurrency as usize;
    let active = snapshot
        .items
        .iter()
        .filter(|item| item.state == QueueState::Downloading)
        .count();
    if active >= limit {
        return Ok(None);
    }
    let next = snapshot
        .items
        .into_iter()
        .find(|item| item.state == QueueState::Queued && !item.paused);
    let Some(mut item) = next else {
        return Ok(None);
    };
    if !queue.mark_started(&item.id, now)? {
        return Ok(None);
    }
    item.state = QueueState::Downloading;
    item.started_at = Some(now);
    Ok(Some(item))
}

/// Starts queued unpaused items up to the concurrency limit.
pub fn advance_queue(
    queue: &DownloadQueue,
    concurrency: u32,
    now: f64,
) -> io::Result<Vec<QueueItem>> {
    let mut started = Vec::new();
    while let Some(item) = claim_next(queue, concurrency, now)? {
        started.push(item);
    }
    Ok(started)
}

struct Coordinator {
    active: usize,
    stopping: bool,
    error: Option<String>,
}

fn lock_or_inner<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

/// Runs queued downloads with bounded workers until the queue is idle or
/// paused, applying retries and persisting progress/state.
pub fn run_queue_pool(
    queue: Arc<DownloadQueue>,
    job: &QueueJobFn<'_>,
    config: &QueuePoolConfig<'_>,
) -> io::Result<QueueRunSummary> {
    let workers = config.concurrency.clamp(1, 10) as usize;
    let coordinator = Mutex::new(Coordinator {
        active: 0,
        stopping: false,
        error: None,
    });
    let wake = Condvar::new();
    let summary = Mutex::new(QueueRunSummary::default());

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let claimed: QueueItem;
                    {
                        let mut guard = lock_or_inner(&coordinator);
                        loop {
                            if guard.stopping || guard.error.is_some() {
                                return;
                            }
                            match claim_next(&queue, config.concurrency, (config.now)()) {
                                Ok(Some(item)) => {
                                    guard.active += 1;
                                    claimed = item;
                                    break;
                                }
                                Ok(None) => {
                                    if guard.active == 0 {
                                        guard.stopping = true;
                                        wake.notify_all();
                                        return;
                                    }
                                    guard = wake.wait(guard).unwrap_or_else(|err| err.into_inner());
                                }
                                Err(err) => {
                                    guard.error = Some(err.to_string());
                                    guard.stopping = true;
                                    wake.notify_all();
                                    return;
                                }
                            }
                        }
                    }

                    let app_id = claimed.app_id.clone();
                    let source = claimed.source.clone();
                    let mut success = false;
                    let mut error = String::new();
                    for attempt in 0..=config.max_retries {
                        if queue.is_cancelled(&app_id) {
                            break;
                        }
                        let progress_cb = |current: u64, total: u64| {
                            if let Some(pct) = progress_percent(current, total) {
                                let _ = queue.record_progress(&app_id, f64::from(pct));
                                (config.on_progress)(&app_id, current, total, pct);
                            }
                        };
                        let cancel_cb = || queue.is_cancelled(&app_id);
                        match job(&app_id, &source, &progress_cb, &cancel_cb) {
                            Ok(()) => {
                                success = true;
                                break;
                            }
                            Err(err) => {
                                error = err;
                                if queue.is_cancelled(&app_id) {
                                    break;
                                }
                                if attempt < config.max_retries {
                                    (config.log)(&format!(
                                        "Download attempt {}/{} for {} failed: {}",
                                        attempt + 1,
                                        config.max_retries + 1,
                                        claimed.name,
                                        error
                                    ));
                                    (config.sleep)(retry_backoff_secs(attempt));
                                }
                            }
                        }
                    }
                    let was_paused = queue.is_app_paused(&app_id);
                    let was_cancelled = queue.is_cancelled(&app_id);
                    let finish_result = queue.mark_finished(&app_id, success, &error);
                    {
                        let mut tally = lock_or_inner(&summary);
                        tally.started += 1;
                        if was_paused {
                            tally.paused += 1;
                        } else if was_cancelled {
                            tally.cancelled += 1;
                        } else if success {
                            tally.completed += 1;
                        } else {
                            tally.failed += 1;
                        }
                    }
                    let mut guard = lock_or_inner(&coordinator);
                    guard.active = guard.active.saturating_sub(1);
                    if let Err(err) = finish_result {
                        if guard.error.is_none() {
                            guard.error = Some(err.to_string());
                        }
                        guard.stopping = true;
                    }
                    wake.notify_all();
                    if guard.stopping {
                        return;
                    }
                }
            });
        }
    });

    if let Some(err) = coordinator
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .error
    {
        return Err(io::Error::other(err));
    }
    Ok(summary.into_inner().unwrap_or_else(|e| e.into_inner()))
}
