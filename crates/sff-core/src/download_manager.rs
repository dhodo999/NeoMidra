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

//! Download manager runtime, history, status tokens and retry/progress helpers.
//!
//! Port of `sff/downloads/download_manager.py`: an in-process queue with
//! retries, cancellation, callbacks, external tracking, and persistent
//! history. The predecessor's hidden worker thread is replaced by a driveable
//! `run_pending` loop so callers can own threading. History writes are atomic
//! (temp + rename) and return I/O errors instead of swallowing them.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

/// Maximum entries kept in `download_history.json`.
pub const MAX_HISTORY_ENTRIES: usize = 500;

/// Lifecycle status of one download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStatus {
    /// Waiting for a worker.
    Queued,
    /// Running.
    Active,
    /// Finished successfully.
    Completed,
    /// Finished with an error.
    Failed,
    /// Cancelled by the user.
    Cancelled,
}

impl DownloadStatus {
    /// Lower-case JSON token.
    pub fn as_str(self) -> &'static str {
        match self {
            DownloadStatus::Queued => "queued",
            DownloadStatus::Active => "active",
            DownloadStatus::Completed => "completed",
            DownloadStatus::Failed => "failed",
            DownloadStatus::Cancelled => "cancelled",
        }
    }

    /// Parses a JSON token, `None` when unknown.
    pub fn parse(token: &str) -> Option<DownloadStatus> {
        match token {
            "queued" => Some(DownloadStatus::Queued),
            "active" => Some(DownloadStatus::Active),
            "completed" => Some(DownloadStatus::Completed),
            "failed" => Some(DownloadStatus::Failed),
            "cancelled" => Some(DownloadStatus::Cancelled),
            _ => None,
        }
    }
}

/// One finished download recorded in the history file.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    /// App id.
    pub app_id: u64,
    /// Game name.
    pub game_name: String,
    /// `"completed"` or `"failed"`.
    pub status: String,
    /// Download mode label.
    pub mode: String,
    /// Installed size in bytes.
    pub size: u64,
    /// Destination path.
    pub dest_path: String,
    /// Failure message when applicable.
    pub error: String,
    /// Completion timestamp.
    pub timestamp: f64,
}

/// JSON-backed download history, trimmed to [`MAX_HISTORY_ENTRIES`].
pub struct DownloadHistory {
    path: PathBuf,
    entries: Vec<HistoryEntry>,
}

impl DownloadHistory {
    /// Opens `<data_dir>/download_history.json`, tolerating corrupt files as
    /// an empty history.
    pub fn new(data_dir: &Path) -> DownloadHistory {
        let path = data_dir.join("download_history.json");
        let entries = load_history(&path);
        DownloadHistory { path, entries }
    }

    /// Current entries.
    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// Number of stored entries.
    pub fn count(&self) -> usize {
        self.entries.len()
    }

    /// Appends an entry, dropping the oldest beyond the cap, and persists.
    pub fn add(&mut self, entry: HistoryEntry) -> io::Result<()> {
        self.entries.push(entry);
        while self.entries.len() > MAX_HISTORY_ENTRIES {
            self.entries.remove(0);
        }
        save_history(&self.path, &self.entries)
    }

    /// Clears the history and persists an empty array.
    pub fn clear(&mut self) -> io::Result<()> {
        self.entries.clear();
        save_history(&self.path, &self.entries)
    }
}

/// `int(current / total * 100)` truncated, `None` when `total == 0`.
pub fn progress_percent(current: u64, total: u64) -> Option<u32> {
    if total == 0 {
        return None;
    }
    let percent = current.saturating_mul(100) / total;
    Some(u32::try_from(percent).unwrap_or(u32::MAX))
}

/// Retry backoff in seconds: starts at 2 and doubles per attempt.
pub fn retry_backoff_secs(attempt: u32) -> u32 {
    let shift = attempt.min(30);
    2u32.saturating_mul(1u32 << shift)
}

fn load_history(path: &Path) -> Vec<HistoryEntry> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    rows.iter().filter_map(entry_from_json).collect()
}

fn save_history(path: &Path, entries: &[HistoryEntry]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let rows: Vec<Value> = entries.iter().map(entry_to_json).collect();
    let text = serde_json::to_string_pretty(&Value::Array(rows))
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

fn entry_to_json(entry: &HistoryEntry) -> Value {
    json!({
        "app_id": entry.app_id,
        "game_name": entry.game_name,
        "status": entry.status,
        "mode": entry.mode,
        "size": entry.size,
        "dest_path": entry.dest_path,
        "error": entry.error,
        "timestamp": entry.timestamp,
    })
}

fn entry_from_json(value: &Value) -> Option<HistoryEntry> {
    let object = value.as_object()?;
    let app_id = object.get("app_id").and_then(Value::as_u64)?;
    let game_name = object.get("game_name").and_then(Value::as_str)?;
    let status = object.get("status").and_then(Value::as_str)?;
    let mode = object.get("mode").and_then(Value::as_str)?;
    Some(HistoryEntry {
        app_id,
        game_name: game_name.to_string(),
        status: status.to_string(),
        mode: mode.to_string(),
        size: object.get("size").and_then(Value::as_u64).unwrap_or(0),
        dest_path: object
            .get("dest_path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        error: object
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        timestamp: object
            .get("timestamp")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
    })
}

/// Download function invoked by [`DownloadManager`].
///
/// Receives `(app_id, dest_path, progress_callback)` and returns `Ok(true)`
/// on success, `Ok(false)` for a soft failure, or `Err(message)`.
pub type DownloadFunc =
    Box<dyn FnMut(u64, &str, &mut dyn FnMut(u64, u64)) -> Result<bool, String> + Send>;

/// In-process download item tracked by [`DownloadManager`].
#[derive(Debug, Clone, PartialEq)]
pub struct DownloadItem {
    /// Steam app id.
    pub app_id: u64,
    /// Game display name.
    pub game_name: String,
    /// Current lifecycle status.
    pub status: DownloadStatus,
    /// Download mode label.
    pub mode: String,
    /// Progress percentage (0-100).
    pub progress: u32,
    /// Total bytes reported by the callback.
    pub total_bytes: u64,
    /// Downloaded bytes reported by the callback.
    pub downloaded_bytes: u64,
    /// Destination path.
    pub dest_path: String,
    /// Last failure message.
    pub error: String,
    /// Start timestamp.
    pub started_at: f64,
    /// Completion timestamp.
    pub completed_at: f64,
    /// Number of retries spent so far.
    pub retry_count: u32,
    /// Maximum retries after the first attempt.
    pub max_retries: u32,
}

impl DownloadItem {
    fn queued(app_id: u64, game_name: &str, dest_path: &str) -> DownloadItem {
        DownloadItem {
            app_id,
            game_name: game_name.to_string(),
            status: DownloadStatus::Queued,
            mode: "LumaCore".to_string(),
            progress: 0,
            total_bytes: 0,
            downloaded_bytes: 0,
            dest_path: dest_path.to_string(),
            error: String::new(),
            started_at: 0.0,
            completed_at: 0.0,
            retry_count: 0,
            max_retries: 3,
        }
    }
}

type ItemCallback = Arc<dyn Fn(&DownloadItem) + Send + Sync>;
type QueueCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct ManagerCallbacks {
    on_progress: Option<ItemCallback>,
    on_completed: Option<ItemCallback>,
    on_failed: Option<ItemCallback>,
    on_queue_changed: Option<QueueCallback>,
}

struct QueuedDownload {
    item: DownloadItem,
    func: Option<DownloadFunc>,
}

struct FailedDownload {
    item: DownloadItem,
    func: Option<DownloadFunc>,
}

struct ManagerState {
    queue: VecDeque<QueuedDownload>,
    active: Option<DownloadItem>,
    completed: Vec<DownloadItem>,
    failed: Vec<FailedDownload>,
}

struct ManagerInner {
    state: Mutex<ManagerState>,
    history: Mutex<DownloadHistory>,
    callbacks: Mutex<ManagerCallbacks>,
    now: Arc<dyn Fn() -> f64 + Send + Sync>,
    sleep: Arc<dyn Fn(f64) + Send + Sync>,
    cancel: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

/// Queue + retry + history manager ported from `sff/downloads/download_manager.py`.
///
/// The predecessor ran a hidden daemon worker thread; this port is driveable
/// from the caller ([`DownloadManager::run_pending`] / [`DownloadManager::run_next`])
/// while staying clonable and thread-safe for cancellation and callbacks.
#[derive(Clone)]
pub struct DownloadManager {
    inner: Arc<ManagerInner>,
}

impl DownloadManager {
    /// Creates a manager backed by `<data_dir>/download_history.json`.
    pub fn new(data_dir: &Path) -> DownloadManager {
        let now: Arc<dyn Fn() -> f64 + Send + Sync> = Arc::new(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs_f64())
                .unwrap_or(0.0)
        });
        let sleep: Arc<dyn Fn(f64) + Send + Sync> = Arc::new(|seconds: f64| {
            if seconds.is_finite() && seconds > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
            }
        });
        DownloadManager::with_clock(data_dir, now, sleep)
    }

    /// Creates a manager with injected clock and sleep hooks.
    pub fn with_clock(
        data_dir: &Path,
        now: Arc<dyn Fn() -> f64 + Send + Sync>,
        sleep: Arc<dyn Fn(f64) + Send + Sync>,
    ) -> DownloadManager {
        DownloadManager {
            inner: Arc::new(ManagerInner {
                state: Mutex::new(ManagerState {
                    queue: VecDeque::new(),
                    active: None,
                    completed: Vec::new(),
                    failed: Vec::new(),
                }),
                history: Mutex::new(DownloadHistory::new(data_dir)),
                callbacks: Mutex::new(ManagerCallbacks::default()),
                now,
                sleep,
                cancel: AtomicBool::new(false),
            }),
        }
    }

    /// Registers the progress callback.
    pub fn set_on_progress(&self, callback: ItemCallback) {
        lock(&self.inner.callbacks).on_progress = Some(callback);
    }

    /// Registers the completion callback.
    pub fn set_on_completed(&self, callback: ItemCallback) {
        lock(&self.inner.callbacks).on_completed = Some(callback);
    }

    /// Registers the failure callback.
    pub fn set_on_failed(&self, callback: ItemCallback) {
        lock(&self.inner.callbacks).on_failed = Some(callback);
    }

    /// Registers the queue-changed callback.
    pub fn set_on_queue_changed(&self, callback: QueueCallback) {
        lock(&self.inner.callbacks).on_queue_changed = Some(callback);
    }

    fn emit_queue_changed(&self) {
        let callback = lock(&self.inner.callbacks).on_queue_changed.clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    fn invoke_item_callback(&self, callback: &Option<ItemCallback>, item: &DownloadItem) {
        if let Some(callback) = callback.clone() {
            callback(item);
        }
    }

    /// Queues one download, returning its queued snapshot.
    pub fn queue_download(
        &self,
        app_id: u64,
        game_name: &str,
        dest_path: &str,
        func: Option<DownloadFunc>,
    ) -> DownloadItem {
        let item = DownloadItem::queued(app_id, game_name, dest_path);
        lock(&self.inner.state).queue.push_back(QueuedDownload {
            item: item.clone(),
            func,
        });
        self.emit_queue_changed();
        item
    }

    /// Drops queued rows for `app_id` and cancels it when active.
    pub fn cancel_download(&self, app_id: u64) {
        {
            let mut state = lock(&self.inner.state);
            state.queue.retain(|entry| entry.item.app_id != app_id);
            if let Some(active) = state.active.as_mut()
                && active.app_id == app_id
            {
                self.inner.cancel.store(true, Ordering::SeqCst);
                active.status = DownloadStatus::Cancelled;
            }
        }
        self.emit_queue_changed();
    }

    /// Moves a failed row back to the queue, preserving its function.
    pub fn retry_download(&self, app_id: u64) {
        {
            let mut state = lock(&self.inner.state);
            if let Some(index) = state
                .failed
                .iter()
                .position(|entry| entry.item.app_id == app_id)
            {
                let mut entry = state.failed.remove(index);
                entry.item.status = DownloadStatus::Queued;
                entry.item.error.clear();
                entry.item.retry_count = 0;
                state.queue.push_back(QueuedDownload {
                    item: entry.item,
                    func: entry.func,
                });
            }
        }
        self.emit_queue_changed();
    }

    /// Queued snapshots.
    pub fn get_queue(&self) -> Vec<DownloadItem> {
        lock(&self.inner.state)
            .queue
            .iter()
            .map(|entry| entry.item.clone())
            .collect()
    }

    /// Active snapshot.
    pub fn get_active(&self) -> Option<DownloadItem> {
        lock(&self.inner.state).active.clone()
    }

    /// Completed snapshots.
    pub fn get_completed(&self) -> Vec<DownloadItem> {
        lock(&self.inner.state).completed.clone()
    }

    /// Failed snapshots.
    pub fn get_failed(&self) -> Vec<DownloadItem> {
        lock(&self.inner.state)
            .failed
            .iter()
            .map(|entry| entry.item.clone())
            .collect()
    }

    /// Active plus queued count.
    pub fn active_count(&self) -> usize {
        let state = lock(&self.inner.state);
        usize::from(state.active.is_some()) + state.queue.len()
    }

    /// Clears completed rows.
    pub fn clear_completed(&self) {
        lock(&self.inner.state).completed.clear();
        self.emit_queue_changed();
    }

    /// Clears failed rows.
    pub fn clear_failed(&self) {
        lock(&self.inner.state).failed.clear();
        self.emit_queue_changed();
    }

    /// Registers an externally driven download as the active item.
    pub fn track_external(&self, app_id: u64, game_name: &str) -> DownloadItem {
        let mut item = DownloadItem::queued(app_id, game_name, "");
        item.status = DownloadStatus::Active;
        item.started_at = (self.inner.now)();
        lock(&self.inner.state).active = Some(item.clone());
        self.emit_queue_changed();
        item
    }

    /// Completes an externally tracked item, recording history.
    pub fn complete_external(&self, item: &DownloadItem, success: bool, error: &str) {
        let now = (self.inner.now)();
        let mut updated = item.clone();
        updated.completed_at = now;
        let history_entry = if success {
            updated.status = DownloadStatus::Completed;
            updated.progress = 100;
            let mut state = lock(&self.inner.state);
            state.completed.push(updated.clone());
            if state
                .active
                .as_ref()
                .is_some_and(|active| active.app_id == updated.app_id)
            {
                state.active = None;
            }
            HistoryEntry {
                app_id: updated.app_id,
                game_name: updated.game_name.clone(),
                status: "completed".to_string(),
                mode: updated.mode.clone(),
                size: updated.total_bytes,
                dest_path: updated.dest_path.clone(),
                error: String::new(),
                timestamp: updated.completed_at,
            }
        } else {
            updated.status = DownloadStatus::Failed;
            updated.error = error.to_string();
            let mut state = lock(&self.inner.state);
            state.failed.push(FailedDownload {
                item: updated.clone(),
                func: None,
            });
            if state
                .active
                .as_ref()
                .is_some_and(|active| active.app_id == updated.app_id)
            {
                state.active = None;
            }
            HistoryEntry {
                app_id: updated.app_id,
                game_name: updated.game_name.clone(),
                status: "failed".to_string(),
                mode: updated.mode.clone(),
                size: 0,
                dest_path: String::new(),
                error: error.to_string(),
                timestamp: updated.completed_at,
            }
        };
        let _ = lock(&self.inner.history).add(history_entry);
        let callback = if success {
            lock(&self.inner.callbacks).on_completed.clone()
        } else {
            lock(&self.inner.callbacks).on_failed.clone()
        };
        self.invoke_item_callback(&callback, &updated);
        self.emit_queue_changed();
    }

    /// History snapshot.
    pub fn history_entries(&self) -> Vec<HistoryEntry> {
        lock(&self.inner.history).entries().to_vec()
    }

    /// Processes the next queued item, returning false when the queue was empty.
    pub fn run_next(&self) -> bool {
        let (item, mut func) = {
            let mut state = lock(&self.inner.state);
            let Some(mut entry) = state.queue.pop_front() else {
                state.active = None;
                return false;
            };
            entry.item.status = DownloadStatus::Active;
            entry.item.started_at = (self.inner.now)();
            let snapshot = entry.item.clone();
            state.active = Some(snapshot.clone());
            (snapshot, entry.func)
        };
        self.emit_queue_changed();
        let success = self.execute_download(&item, &mut func);
        let now = (self.inner.now)();
        if success {
            let finished = {
                let mut state = lock(&self.inner.state);
                let mut finished = state.active.clone().unwrap_or_else(|| item.clone());
                finished.status = DownloadStatus::Completed;
                finished.completed_at = now;
                finished.progress = 100;
                state.completed.push(finished.clone());
                state.active = None;
                finished
            };
            let entry = HistoryEntry {
                app_id: finished.app_id,
                game_name: finished.game_name.clone(),
                status: "completed".to_string(),
                mode: finished.mode.clone(),
                size: finished.total_bytes,
                dest_path: finished.dest_path.clone(),
                error: String::new(),
                timestamp: finished.completed_at,
            };
            let _ = lock(&self.inner.history).add(entry);
            let callback = lock(&self.inner.callbacks).on_completed.clone();
            self.invoke_item_callback(&callback, &finished);
            self.emit_queue_changed();
        } else {
            let mut cancelled = false;
            let mut failed_item = None;
            {
                let mut state = lock(&self.inner.state);
                let mut finished = state.active.clone().unwrap_or_else(|| item.clone());
                if finished.status == DownloadStatus::Cancelled {
                    state.active = None;
                    cancelled = true;
                } else {
                    finished.status = DownloadStatus::Failed;
                    finished.completed_at = now;
                    state.failed.push(FailedDownload {
                        item: finished.clone(),
                        func,
                    });
                    state.active = None;
                    failed_item = Some(finished);
                }
            }
            if !cancelled && let Some(finished) = failed_item {
                let entry = HistoryEntry {
                    app_id: finished.app_id,
                    game_name: finished.game_name.clone(),
                    status: "failed".to_string(),
                    mode: finished.mode.clone(),
                    size: 0,
                    dest_path: String::new(),
                    error: finished.error.clone(),
                    timestamp: finished.completed_at,
                };
                let _ = lock(&self.inner.history).add(entry);
                let callback = lock(&self.inner.callbacks).on_failed.clone();
                self.invoke_item_callback(&callback, &finished);
            }
            self.emit_queue_changed();
        }
        true
    }

    /// Runs queued downloads until the queue is empty.
    pub fn run_pending(&self) {
        while self.run_next() {}
    }

    fn update_active(&self, update: impl FnOnce(&mut DownloadItem)) -> Option<DownloadItem> {
        let mut state = lock(&self.inner.state);
        let active = state.active.as_mut()?;
        update(active);
        Some(active.clone())
    }

    fn execute_download(&self, item: &DownloadItem, func: &mut Option<DownloadFunc>) -> bool {
        self.inner.cancel.store(false, Ordering::SeqCst);
        let Some(func) = func.as_mut() else {
            let _ = self.update_active(|active| {
                active.error = "No download function provided".to_string();
            });
            return false;
        };
        let mut backoff = 2u64;
        for attempt in 0..=item.max_retries {
            if self.inner.cancel.load(Ordering::SeqCst) {
                return false;
            }
            let result = {
                let mut progress = |current: u64, total: u64| {
                    self.record_progress(item.app_id, current, total);
                };
                func(item.app_id, &item.dest_path, &mut progress)
            };
            match result {
                Ok(true) => return true,
                Ok(false) => {
                    let _ = self.update_active(|active| {
                        active.error = "Download function returned False".to_string();
                    });
                }
                Err(err) => {
                    let _ = self.update_active(|active| active.error = err);
                }
            }
            let retry_count = attempt + 1;
            let _ = self.update_active(|active| active.retry_count = retry_count);
            if attempt < item.max_retries {
                let chunks = backoff * 10;
                for _ in 0..chunks {
                    if self.inner.cancel.load(Ordering::SeqCst) {
                        return false;
                    }
                    (self.inner.sleep)(0.1);
                }
                backoff *= 2;
            }
        }
        false
    }

    fn record_progress(&self, app_id: u64, current: u64, total: u64) {
        let snapshot = self.update_active(|active| {
            if active.app_id != app_id {
                return;
            }
            active.downloaded_bytes = current;
            active.total_bytes = total;
            if total > 0 {
                active.progress = progress_percent(current, total).unwrap_or(0);
            }
        });
        if let Some(snapshot) = snapshot {
            let callback = lock(&self.inner.callbacks).on_progress.clone();
            self.invoke_item_callback(&callback, &snapshot);
        }
    }
}
