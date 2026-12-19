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

//! Persistent download queue.
//!
//! Port of `sff/game/download_queue.py`: FIFO queue with a bounded number of
//! parallel slots, JSON persistence in the data dir, in-flight cancel flags,
//! in-session pause gates (condition variables instead of `threading.Event`)
//! and the startup requeue pass. Timestamps are injected for determinism;
//! state file I/O errors are returned instead of swallowed. Divergences: a
//! malformed field in one row no longer discards the whole file, and
//! `wait_while_paused` reports a cancel flag set while parked even when the
//! gate was opened by that cancel.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// Item lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueState {
    /// Waiting for a slot.
    Queued,
    /// Currently downloading.
    Downloading,
    /// Finished successfully.
    Done,
    /// Finished with an error.
    Failed,
}

impl QueueState {
    /// Lower-case JSON token.
    pub fn as_str(self) -> &'static str {
        match self {
            QueueState::Queued => "queued",
            QueueState::Downloading => "downloading",
            QueueState::Done => "done",
            QueueState::Failed => "failed",
        }
    }

    /// Parses a JSON token, `None` when unknown.
    pub fn parse(token: &str) -> Option<QueueState> {
        match token {
            "queued" => Some(QueueState::Queued),
            "downloading" => Some(QueueState::Downloading),
            "done" => Some(QueueState::Done),
            "failed" => Some(QueueState::Failed),
            _ => None,
        }
    }
}

/// One queue entry.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueItem {
    /// Unique hex id.
    pub id: String,
    /// App id (digits).
    pub app_id: String,
    /// Display name.
    pub name: String,
    /// Source label (`freelua`, `hubcap`, ...).
    pub source: String,
    /// Lifecycle state.
    pub state: QueueState,
    /// Enqueue timestamp.
    pub added_at: f64,
    /// Download start timestamp.
    pub started_at: Option<f64>,
    /// Last failure message.
    pub error: String,
    /// Paused flag for queued rows.
    pub paused: bool,
    /// Last reported percent.
    pub progress: f64,
}

/// UI snapshot: items plus the queue pause flag and concurrency clamp.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueSnapshot {
    /// Current items.
    pub items: Vec<QueueItem>,
    /// True while the queue pause marker file exists.
    pub paused: bool,
    /// Clamped worker count (1..=10).
    pub concurrency: u32,
}

/// Condition-variable gate a native downloader worker parks on while paused.
#[derive(Debug)]
pub struct PauseGate {
    open: Mutex<bool>,
    cv: Condvar,
}

impl PauseGate {
    fn new(open: bool) -> PauseGate {
        PauseGate {
            open: Mutex::new(open),
            cv: Condvar::new(),
        }
    }

    /// Opens the gate (resumes a parked worker).
    pub fn set(&self) {
        let mut open = lock(&self.open);
        *open = true;
        self.cv.notify_all();
    }

    /// Closes the gate (parks the worker on its next wait).
    pub fn clear(&self) {
        let mut open = lock(&self.open);
        *open = false;
    }

    /// True while the gate is open.
    pub fn is_open(&self) -> bool {
        *lock(&self.open)
    }

    /// Blocks while the gate is closed.
    pub fn wait(&self) {
        let mut open = lock(&self.open);
        while !*open {
            open = self.cv.wait(open).unwrap_or_else(|err| err.into_inner());
        }
    }
}

struct QueueInner {
    cancelled: BTreeSet<String>,
    paused_apps: BTreeSet<String>,
    last_progress: BTreeMap<String, f64>,
    gates: BTreeMap<String, Arc<PauseGate>>,
}

/// File-backed download queue with in-flight cancel/pause state.
pub struct DownloadQueue {
    queue_path: PathBuf,
    pause_path: PathBuf,
    file_lock: Mutex<()>,
    inner: Mutex<QueueInner>,
}

impl DownloadQueue {
    /// Opens the queue stored under `data_dir` (`download_queue.json` and
    /// `download_queue_paused`).
    pub fn new(data_dir: &Path) -> DownloadQueue {
        DownloadQueue {
            queue_path: data_dir.join("download_queue.json"),
            pause_path: data_dir.join("download_queue_paused"),
            file_lock: Mutex::new(()),
            inner: Mutex::new(QueueInner {
                cancelled: BTreeSet::new(),
                paused_apps: BTreeSet::new(),
                last_progress: BTreeMap::new(),
                gates: BTreeMap::new(),
            }),
        }
    }

    /// Loads the persisted items, skipping malformed rows.
    pub fn load(&self) -> Vec<QueueItem> {
        let _file = lock(&self.file_lock);
        self.load_unlocked()
    }

    fn load_unlocked(&self) -> Vec<QueueItem> {
        let Ok(text) = std::fs::read_to_string(&self.queue_path) else {
            return Vec::new();
        };
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&text) else {
            return Vec::new();
        };
        let Some(Value::Array(rows)) = root.get("items") else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for row in rows {
            let Some(object) = row.as_object() else {
                continue;
            };
            let app_id = object.get("app_id").map(scalar_text).unwrap_or_default();
            if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let id = match object.get("id").map(scalar_text) {
                Some(id) if !id.is_empty() => id,
                _ => generate_id(),
            };
            let state = object
                .get("state")
                .map(scalar_text)
                .and_then(|token| QueueState::parse(&token))
                .unwrap_or(QueueState::Queued);
            let source = object
                .get("source")
                .map(scalar_text)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "freelua".to_string());
            let added_at = number_or(object.get("added_at"), now_unix_f64());
            let started_at = number_or(object.get("started_at"), 0.0);
            items.push(QueueItem {
                id,
                app_id,
                name: object.get("name").map(scalar_text).unwrap_or_default(),
                source,
                state,
                added_at,
                started_at: if started_at > 0.0 {
                    Some(started_at)
                } else {
                    None
                },
                error: object.get("error").map(scalar_text).unwrap_or_default(),
                paused: object
                    .get("paused")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                progress: number_or(object.get("progress"), 0.0).clamp(0.0, 100.0),
            });
        }
        items
    }

    /// Adds an app, returning the existing active row when already queued or
    /// downloading, `None` for a non-numeric app id.
    pub fn enqueue(
        &self,
        app_id: &str,
        name: &str,
        source: &str,
        now: f64,
    ) -> std::io::Result<Option<QueueItem>> {
        let app_id = app_id.trim();
        if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Ok(None);
        }
        let _file = lock(&self.file_lock);
        let mut items = self.load_unlocked();
        if let Some(existing) = items.iter().find(|item| {
            item.app_id == app_id
                && matches!(item.state, QueueState::Queued | QueueState::Downloading)
        }) {
            return Ok(Some(existing.clone()));
        }
        let trimmed_name = name.trim();
        let item = QueueItem {
            id: generate_id(),
            app_id: app_id.to_string(),
            name: if trimmed_name.is_empty() {
                format!("App {app_id}")
            } else {
                trimmed_name.to_string()
            },
            source: if source.is_empty() {
                "freelua".to_string()
            } else {
                source.to_string()
            },
            state: QueueState::Queued,
            added_at: now,
            started_at: None,
            error: String::new(),
            paused: false,
            progress: 0.0,
        };
        items.push(item.clone());
        self.save_unlocked(&items)?;
        Ok(Some(item))
    }

    /// UI snapshot with `concurrency` clamped to 1..=10.
    pub fn snapshot(&self, concurrency: u32) -> QueueSnapshot {
        QueueSnapshot {
            items: self.load(),
            paused: self.queue_paused(),
            concurrency: concurrency.clamp(1, 10),
        }
    }

    /// True while the queue pause marker file exists.
    pub fn queue_paused(&self) -> bool {
        self.pause_path.exists()
    }

    /// Creates or removes the queue pause marker file.
    pub fn set_queue_paused(&self, paused: bool) -> std::io::Result<()> {
        if paused {
            if let Some(parent) = self.pause_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&self.pause_path, "1")
        } else {
            match std::fs::remove_file(&self.pause_path) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(err),
            }
        }
    }

    /// Marks an item downloading with `started_at = now`.
    pub fn mark_started(&self, item_id: &str, now: f64) -> std::io::Result<bool> {
        let _file = lock(&self.file_lock);
        let mut items = self.load_unlocked();
        for item in &mut items {
            if item.id == item_id {
                item.state = QueueState::Downloading;
                item.started_at = Some(now);
                self.save_unlocked(&items)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Records download percent, throttled to 1% deltas (100% always saved).
    pub fn record_progress(&self, app_id: &str, pct: f64) -> std::io::Result<()> {
        if !pct.is_finite() {
            return Ok(());
        }
        let pct = pct.clamp(0.0, 100.0);
        let _file = lock(&self.file_lock);
        {
            let mut inner = lock(&self.inner);
            inner.last_progress.insert(app_id.to_string(), pct);
        }
        let mut items = self.load_unlocked();
        for item in &mut items {
            if item.app_id == app_id {
                if pct >= 100.0 || (pct - item.progress).abs() >= 1.0 {
                    item.progress = pct;
                    self.save_unlocked(&items)?;
                }
                break;
            }
        }
        Ok(())
    }

    /// Finishes a downloading item, honouring pause/cancel flags.
    pub fn mark_finished(&self, app_id: &str, success: bool, error: &str) -> std::io::Result<bool> {
        let _file = lock(&self.file_lock);
        if self.is_app_paused(app_id) {
            self.clear_pause(app_id);
            let mut items = self.load_unlocked();
            for item in &mut items {
                if item.app_id == app_id {
                    item.state = QueueState::Queued;
                    item.paused = true;
                    item.started_at = None;
                }
            }
            self.save_unlocked(&items)?;
            return Ok(true);
        }
        if self.is_cancelled(app_id) {
            self.clear_cancel(app_id);
            let items: Vec<QueueItem> = self
                .load_unlocked()
                .into_iter()
                .filter(|item| item.app_id != app_id)
                .collect();
            self.save_unlocked(&items)?;
            return Ok(true);
        }
        let mut items = self.load_unlocked();
        let mut found = false;
        for item in &mut items {
            if item.app_id == app_id && item.state == QueueState::Downloading {
                item.state = if success {
                    QueueState::Done
                } else {
                    QueueState::Failed
                };
                if !success && !error.is_empty() {
                    item.error = error.chars().take(300).collect();
                }
                found = true;
            }
        }
        if found {
            self.save_unlocked(&items)?;
        }
        Ok(found)
    }

    /// Removes an item by id.
    pub fn remove_item(&self, item_id: &str) -> std::io::Result<()> {
        let _file = lock(&self.file_lock);
        let items: Vec<QueueItem> = self
            .load_unlocked()
            .into_iter()
            .filter(|item| item.id != item_id)
            .collect();
        self.save_unlocked(&items)
    }

    /// Flags an in-flight cancel for `app_id`.
    pub fn request_cancel(&self, app_id: &str) {
        lock(&self.inner).cancelled.insert(app_id.to_string());
    }

    /// Clears the in-flight cancel flag for `app_id`.
    pub fn clear_cancel(&self, app_id: &str) {
        lock(&self.inner).cancelled.remove(app_id);
    }

    /// True while `app_id` has an in-flight cancel flag.
    pub fn is_cancelled(&self, app_id: &str) -> bool {
        lock(&self.inner).cancelled.contains(app_id)
    }

    /// Cancels a row: queued rows are dropped, downloading rows are flagged.
    pub fn cancel_item(&self, item_id: &str) -> std::io::Result<Option<QueueItem>> {
        let _file = lock(&self.file_lock);
        let items = self.load_unlocked();
        let Some(found) = items.iter().find(|item| item.id == item_id).cloned() else {
            return Ok(None);
        };
        if found.state == QueueState::Downloading {
            self.clear_pause_flag(&found.app_id);
            self.request_cancel(&found.app_id);
            let gate = lock(&self.inner).gates.get(&found.app_id).cloned();
            if let Some(gate) = gate {
                gate.set();
            }
        } else {
            let remaining: Vec<QueueItem> = items
                .into_iter()
                .filter(|item| item.id != item_id)
                .collect();
            self.save_unlocked(&remaining)?;
        }
        Ok(Some(found))
    }

    /// Registers a pause gate for `app_id` (closed when already paused).
    pub fn register_pause_gate(&self, app_id: &str) -> Arc<PauseGate> {
        let gate = Arc::new(PauseGate::new(!self.is_app_paused(app_id)));
        lock(&self.inner)
            .gates
            .insert(app_id.to_string(), Arc::clone(&gate));
        gate
    }

    /// Drops the pause gate for `app_id`.
    pub fn unregister_pause_gate(&self, app_id: &str) {
        lock(&self.inner).gates.remove(app_id);
    }

    /// True while a pause gate exists for `app_id`.
    pub fn has_gate(&self, app_id: &str) -> bool {
        lock(&self.inner).gates.contains_key(app_id)
    }

    /// Wakes every parked worker on app quit (cancels and opens all gates).
    pub fn release_all_gates(&self) {
        let gates: Vec<(String, Arc<PauseGate>)> = lock(&self.inner)
            .gates
            .iter()
            .map(|(app_id, gate)| (app_id.clone(), Arc::clone(gate)))
            .collect();
        for (app_id, gate) in gates {
            self.request_cancel(&app_id);
            gate.set();
        }
    }

    /// Blocks while the app is paused; true when a cancel arrived.
    pub fn wait_while_paused(&self, app_id: &str) -> bool {
        let gate = lock(&self.inner).gates.get(app_id).cloned();
        let Some(gate) = gate else {
            return self.is_cancelled(app_id);
        };
        gate.wait();
        self.is_cancelled(app_id)
    }

    /// Pauses a running app, flagging cancel when no gate exists.
    pub fn request_pause(&self, app_id: &str) {
        let gate = {
            let mut inner = lock(&self.inner);
            inner.paused_apps.insert(app_id.to_string());
            inner.gates.get(app_id).cloned()
        };
        match gate {
            Some(gate) => gate.clear(),
            None => self.request_cancel(app_id),
        }
    }

    /// Resumes a paused app (opens its gate, clears cancel/pause flags).
    pub fn clear_pause(&self, app_id: &str) {
        let gate = {
            let mut inner = lock(&self.inner);
            inner.paused_apps.remove(app_id);
            inner.gates.get(app_id).cloned()
        };
        if let Some(gate) = gate {
            gate.set();
        }
        self.clear_cancel(app_id);
    }

    /// Drops only the paused flag, keeping the cancel flag.
    pub fn clear_pause_flag(&self, app_id: &str) {
        lock(&self.inner).paused_apps.remove(app_id);
    }

    /// True while `app_id` is flagged paused in this session.
    pub fn is_app_paused(&self, app_id: &str) -> bool {
        lock(&self.inner).paused_apps.contains(app_id)
    }

    /// Pauses a row: running rows pause in flight, others get `paused = true`.
    pub fn pause_item(&self, item_id: &str) -> std::io::Result<Option<QueueItem>> {
        let _file = lock(&self.file_lock);
        let mut items = self.load_unlocked();
        let Some(index) = items.iter().position(|item| item.id == item_id) else {
            return Ok(None);
        };
        if items[index].state == QueueState::Downloading {
            let app_id = items[index].app_id.clone();
            self.request_pause(&app_id);
        } else {
            items[index].paused = true;
            self.save_unlocked(&items)?;
        }
        Ok(Some(items[index].clone()))
    }

    /// Pauses by app id, creating a downloading row when none exists.
    pub fn pause_by_app_id(
        &self,
        app_id: &str,
        name: &str,
        source: &str,
        now: f64,
    ) -> std::io::Result<()> {
        let _file = lock(&self.file_lock);
        let mut items = self.load_unlocked();
        if let Some(existing) = items.iter_mut().find(|item| item.app_id == app_id) {
            existing.paused = true;
            self.save_unlocked(&items)?;
        } else {
            let trimmed_name = name.trim();
            let progress = lock(&self.inner)
                .last_progress
                .get(app_id)
                .copied()
                .unwrap_or(0.0);
            items.push(QueueItem {
                id: generate_id(),
                app_id: app_id.to_string(),
                name: if trimmed_name.is_empty() {
                    format!("App {app_id}")
                } else {
                    trimmed_name.to_string()
                },
                source: if source.is_empty() {
                    "freelua".to_string()
                } else {
                    source.to_string()
                },
                state: QueueState::Downloading,
                added_at: now,
                started_at: Some(now),
                error: String::new(),
                paused: true,
                progress,
            });
            self.save_unlocked(&items)?;
        }
        self.request_pause(app_id);
        Ok(())
    }

    /// Clears the paused flag, resetting finished rows back to queued.
    pub fn resume_item(&self, item_id: &str) -> std::io::Result<Option<QueueItem>> {
        let _file = lock(&self.file_lock);
        let mut items = self.load_unlocked();
        let Some(index) = items.iter().position(|item| item.id == item_id) else {
            return Ok(None);
        };
        items[index].paused = false;
        if !matches!(
            items[index].state,
            QueueState::Queued | QueueState::Downloading
        ) {
            items[index].state = QueueState::Queued;
            items[index].error = String::new();
            items[index].started_at = None;
        }
        self.save_unlocked(&items)?;
        let app_id = items[index].app_id.clone();
        self.clear_pause(&app_id);
        Ok(Some(items[index].clone()))
    }

    /// Resets a failed/done row back to queued for another attempt.
    pub fn retry_item(&self, item_id: &str) -> std::io::Result<bool> {
        let _file = lock(&self.file_lock);
        let mut items = self.load_unlocked();
        for item in &mut items {
            if item.id == item_id && matches!(item.state, QueueState::Failed | QueueState::Done) {
                item.state = QueueState::Queued;
                item.error = String::new();
                item.started_at = None;
                self.save_unlocked(&items)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Removes finished (done/failed) rows.
    pub fn clear_finished(&self) -> std::io::Result<()> {
        let _file = lock(&self.file_lock);
        let items: Vec<QueueItem> = self
            .load_unlocked()
            .into_iter()
            .filter(|item| matches!(item.state, QueueState::Queued | QueueState::Downloading))
            .collect();
        self.save_unlocked(&items)
    }

    /// Startup pass: interrupted downloading rows go back to queued.
    pub fn requeue_interrupted(&self) -> std::io::Result<()> {
        let _file = lock(&self.file_lock);
        let mut items = self.load_unlocked();
        let mut changed = false;
        for item in &mut items {
            if item.state == QueueState::Downloading {
                item.state = QueueState::Queued;
                item.started_at = None;
                changed = true;
            }
        }
        if changed {
            self.save_unlocked(&items)?;
        }
        Ok(())
    }

    fn save_unlocked(&self, items: &[QueueItem]) -> std::io::Result<()> {
        if let Some(parent) = self.queue_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let rows: Vec<Value> = items
            .iter()
            .map(|item| {
                json!({
                    "id": item.id,
                    "app_id": item.app_id,
                    "name": item.name,
                    "source": item.source,
                    "state": item.state.as_str(),
                    "added_at": item.added_at,
                    "started_at": item.started_at,
                    "error": item.error,
                    "paused": item.paused,
                    "progress": item.progress,
                })
            })
            .collect();
        let text = serde_json::to_string_pretty(&json!({ "items": rows }))
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        let tmp = self.queue_path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.queue_path)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        _ => String::new(),
    }
}

fn number_or(value: Option<&Value>, fallback: f64) -> f64 {
    match value {
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|v| v.is_finite())
            .unwrap_or(fallback),
        Some(Value::String(text)) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(fallback),
        _ => fallback,
    }
}

fn now_unix_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs_f64())
        .unwrap_or(0.0)
}

fn generate_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
