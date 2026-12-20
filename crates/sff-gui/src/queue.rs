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

//! Desktop persistent download queue service.
//!
//! Wraps `sff_core::download_queue` and the worker pool behind serializable
//! views and thin action helpers. The production worker downloads persisted
//! per-app plans through the same native CDN path as Add Game.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sff_core::cdn_session::SteamCdnSession;
use sff_core::download_queue::{DownloadQueue, QueueItem, QueueSnapshot};
use sff_core::game_content::{NativeDepotDownloader, PlanDownloadProgress};
use sff_core::http::ReqwestClient;
use sff_core::steam_cm::{CachedCmCredentials, SteamCmClient};
use sff_core::worker_pool::{
    QueueJobFn, QueuePoolConfig, QueueProgressFn, QueueRunSummary, run_queue_pool,
};

use crate::AddGameService;
use crate::SettingsService;

const DEFAULT_CONCURRENCY: u32 = 3;
const DEFAULT_MAX_RETRIES: u32 = 1;

/// Serializable queue row for the desktop UI.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QueueItemView {
    /// Unique queue row id.
    pub id: String,
    /// Steam app id.
    pub app_id: String,
    /// Display name.
    pub name: String,
    /// Source label.
    pub source: String,
    /// Lifecycle state (`queued`, `downloading`, `done`, `failed`).
    pub state: String,
    /// Enqueue timestamp.
    pub added_at: f64,
    /// Download start timestamp.
    pub started_at: Option<f64>,
    /// Last failure message.
    pub error: String,
    /// Paused flag.
    pub paused: bool,
    /// Last reported percent.
    pub progress: f64,
}

impl From<QueueItem> for QueueItemView {
    fn from(item: QueueItem) -> QueueItemView {
        QueueItemView {
            id: item.id,
            app_id: item.app_id,
            name: item.name,
            source: item.source,
            state: item.state.as_str().to_string(),
            added_at: item.added_at,
            started_at: item.started_at,
            error: item.error,
            paused: item.paused,
            progress: item.progress,
        }
    }
}

/// Queue snapshot returned to the UI.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QueueView {
    /// Current queue rows.
    pub items: Vec<QueueItemView>,
    /// True while the whole queue is paused.
    pub paused: bool,
    /// Clamped worker count from settings.
    pub concurrency: u32,
}

impl QueueView {
    fn from_snapshot(snapshot: QueueSnapshot) -> QueueView {
        QueueView {
            items: snapshot
                .items
                .into_iter()
                .map(QueueItemView::from)
                .collect(),
            paused: snapshot.paused,
            concurrency: snapshot.concurrency,
        }
    }
}

/// Summary of one queue pool run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueueRunResult {
    /// Items claimed by workers.
    pub started: usize,
    /// Items finished successfully.
    pub completed: usize,
    /// Items that failed after retries.
    pub failed: usize,
    /// Items removed after cancellation.
    pub cancelled: usize,
    /// Items returned to queued and paused.
    pub paused: usize,
    /// Human-readable summary.
    pub message: String,
}

impl From<QueueRunSummary> for QueueRunResult {
    fn from(summary: QueueRunSummary) -> QueueRunResult {
        let message = if summary.started == 0 {
            "Queue is idle — nothing to download".to_string()
        } else {
            format!(
                "Queue run finished: {} completed, {} failed, {} cancelled, {} paused",
                summary.completed, summary.failed, summary.cancelled, summary.paused
            )
        };
        QueueRunResult {
            started: summary.started,
            completed: summary.completed,
            failed: summary.failed,
            cancelled: summary.cancelled,
            paused: summary.paused,
            message,
        }
    }
}

/// Desktop queue actions and worker runner.
#[derive(Clone)]
pub struct QueueService {
    /// Steam root used by queue downloads.
    pub steam_path: PathBuf,
    /// SteaMidra data directory holding the queue file and plans.
    pub data_dir: PathBuf,
    queue: Arc<DownloadQueue>,
}

impl QueueService {
    /// Creates a service with its own queue handle.
    pub fn new(steam_path: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> QueueService {
        let data_dir = data_dir.into();
        let queue = Arc::new(DownloadQueue::new(&data_dir));
        QueueService::with_queue(steam_path, data_dir, queue)
    }

    /// Creates a service sharing an existing queue handle (needed so cancel
    /// and pause flags reach a running worker).
    pub fn with_queue(
        steam_path: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        queue: Arc<DownloadQueue>,
    ) -> QueueService {
        QueueService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
            queue,
        }
    }

    /// Effective queue concurrency from settings, defaulting to 3.
    pub fn concurrency(&self) -> u32 {
        SettingsService::new(&self.data_dir)
            .get_value("download_queue_concurrency")
            .ok()
            .and_then(|raw| raw.trim().parse::<i64>().ok())
            .map(|value| value.clamp(1, 10) as u32)
            .unwrap_or(DEFAULT_CONCURRENCY)
    }

    /// Current queue snapshot.
    pub fn snapshot(&self) -> Result<QueueView, String> {
        Ok(self.view())
    }

    fn view(&self) -> QueueView {
        QueueView::from_snapshot(self.queue.snapshot(self.concurrency()))
    }

    /// Adds an app to the queue, returning the existing active row if present.
    pub fn enqueue(&self, app_id: &str, name: &str, source: &str) -> Result<QueueItemView, String> {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let item = self
            .queue
            .enqueue(app_id, name, source, now_secs())
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("invalid app id: {}", app_id.trim()))?;
        Ok(QueueItemView::from(item))
    }

    /// Pauses the whole queue.
    pub fn pause_queue(&self) -> Result<QueueView, String> {
        self.queue
            .set_queue_paused(true)
            .map_err(|err| err.to_string())?;
        Ok(self.view())
    }

    /// Resumes the whole queue.
    pub fn resume_queue(&self) -> Result<QueueView, String> {
        self.queue
            .set_queue_paused(false)
            .map_err(|err| err.to_string())?;
        Ok(self.view())
    }

    /// Pauses one queue row.
    pub fn pause_item(&self, item_id: &str) -> Result<QueueView, String> {
        self.queue
            .pause_item(item_id)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("queue item not found: {item_id}"))?;
        Ok(self.view())
    }

    /// Resumes one queue row.
    pub fn resume_item(&self, item_id: &str) -> Result<QueueView, String> {
        self.queue
            .resume_item(item_id)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("queue item not found: {item_id}"))?;
        Ok(self.view())
    }

    /// Cancels a queued or in-flight row.
    pub fn cancel_item(&self, item_id: &str) -> Result<QueueView, String> {
        self.queue
            .cancel_item(item_id)
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("queue item not found: {item_id}"))?;
        Ok(self.view())
    }

    /// Retries a done or failed row.
    pub fn retry_item(&self, item_id: &str) -> Result<QueueView, String> {
        if !self
            .queue
            .retry_item(item_id)
            .map_err(|err| err.to_string())?
        {
            return Err(format!("queue item not found or not retryable: {item_id}"));
        }
        Ok(self.view())
    }

    /// Removes a row by id.
    pub fn remove_item(&self, item_id: &str) -> Result<QueueView, String> {
        if !self.queue.load().iter().any(|item| item.id == item_id) {
            return Err(format!("queue item not found: {item_id}"));
        }
        self.queue
            .remove_item(item_id)
            .map_err(|err| err.to_string())?;
        Ok(self.view())
    }

    /// Removes done and failed rows.
    pub fn clear_finished(&self) -> Result<QueueView, String> {
        self.queue.clear_finished().map_err(|err| err.to_string())?;
        Ok(self.view())
    }

    /// Requeues rows left in `downloading` after a crash.
    pub fn requeue_interrupted(&self) -> Result<QueueView, String> {
        self.queue
            .requeue_interrupted()
            .map_err(|err| err.to_string())?;
        Ok(self.view())
    }

    /// Runs the worker pool with an injected job (used by tests and services).
    pub fn run_queue_with_job(
        &self,
        job: &QueueJobFn<'_>,
        max_retries: u32,
        sleep: &(dyn Fn(u32) + Sync),
        log: &(dyn Fn(&str) + Sync),
        progress: &QueueProgressFn<'_>,
    ) -> Result<QueueRunResult, String> {
        let now = || now_secs();
        let config = QueuePoolConfig {
            concurrency: self.concurrency(),
            max_retries,
            now: &now,
            sleep,
            log,
            on_progress: progress,
        };
        let summary =
            run_queue_pool(Arc::clone(&self.queue), job, &config).map_err(|err| err.to_string())?;
        Ok(QueueRunResult::from(summary))
    }

    /// Runs queued download plans through the native CDN downloader.
    pub fn run_queue(
        &self,
        use_cm: bool,
        log: &(dyn Fn(&str) + Sync),
        progress: &QueueProgressFn<'_>,
    ) -> Result<QueueRunResult, String> {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let _ = self.queue.requeue_interrupted();
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let shared_cm = if use_cm {
            match SteamCmClient::connect(Duration::from_secs(20)) {
                Ok(client) => {
                    log("[queue] Steam CM connected for queue workers");
                    Some(client)
                }
                Err(err) => {
                    log(&format!(
                        "[queue] Steam CM unavailable ({err}); continuing without CM credentials"
                    ));
                    None
                }
            }
        } else {
            log("[queue] Steam CM disabled");
            None
        };
        let steam_path = self.steam_path.clone();
        let data_dir = self.data_dir.clone();
        let shared_cm_ref = shared_cm.as_ref();
        let job = move |app_id: &str,
                        _source: &str,
                        job_progress: &(dyn Fn(u64, u64) + Sync),
                        cancel: &(dyn Fn() -> bool + Sync)|
              -> Result<(), String> {
            let cm_log = |line: &str| log(line);
            let credentials = shared_cm_ref.map(|client| {
                CachedCmCredentials::new(
                    Box::new(client.clone()),
                    Box::new(|| {
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|duration| duration.as_secs())
                            .unwrap_or(0)
                    }),
                )
                .with_log(&cm_log)
            });
            let session = SteamCdnSession::new(&http, 0)
                .with_max_servers(20)
                .with_probing(true);
            let session = match credentials.as_ref() {
                Some(credentials) => session.with_credentials(credentials),
                None => session,
            };
            let downloader = NativeDepotDownloader {
                http: &http,
                cdn: &session,
                max_workers: 0,
                max_hosts: 0,
                throttle_rate: 0,
                retry_base_delay_ms: 250,
            };
            let add_service = AddGameService::new(&steam_path, &data_dir);
            let plan_progress = |event: PlanDownloadProgress| {
                if event.total_depots == 0 {
                    return;
                }
                let total = event.total_depots as f64;
                let fraction = if event.depot_bytes_total > 0 {
                    (event.depot_bytes_done as f64 / event.depot_bytes_total as f64).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let pct = (((event.completed_depots as f64) + fraction) / total * 100.0)
                    .clamp(0.0, 100.0) as u64;
                job_progress(pct, 100);
            };
            let result = add_service.download_game_with_downloader(
                app_id,
                None,
                &downloader,
                cancel,
                &plan_progress,
                log,
            )?;
            if !result.failed_depots.is_empty() {
                return Err(format!(
                    "{} depot(s) failed: {:?}",
                    result.failed_depots.len(),
                    result.failed_depots
                ));
            }
            Ok(())
        };
        let sleep = |seconds: u32| std::thread::sleep(Duration::from_secs(u64::from(seconds)));
        self.run_queue_with_job(&job, DEFAULT_MAX_RETRIES, &sleep, log, progress)
    }
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}
