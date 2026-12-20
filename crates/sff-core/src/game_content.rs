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

//! Game-content download orchestration over persisted download plans.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::download_plan::{DownloadDepotPlan, DownloadPlan, resolve_output, validate_depot_plan};
use crate::http::HttpClient;
use crate::native_downloader::{
    CdnSession, DepotDownloadRequest, DownloadCancelFn, DownloadProgressFn, download_depot_with,
};

/// Failure while preparing a content download plan.
#[derive(Debug)]
pub enum ContentDownloadError {
    /// App id was missing or not numeric.
    InvalidAppId(String),
    /// Plan validation failed.
    InvalidPlan(String),
    /// Filesystem error.
    Io(io::Error),
    /// Download was canceled before the next depot started.
    Canceled,
}

impl fmt::Display for ContentDownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContentDownloadError::InvalidAppId(raw) => {
                write!(f, "invalid app id: '{raw}' is not numeric")
            }
            ContentDownloadError::InvalidPlan(reason) => {
                write!(f, "invalid download plan: {reason}")
            }
            ContentDownloadError::Io(err) => write!(f, "i/o error: {err}"),
            ContentDownloadError::Canceled => write!(f, "download canceled"),
        }
    }
}

impl std::error::Error for ContentDownloadError {}

impl From<io::Error> for ContentDownloadError {
    fn from(err: io::Error) -> ContentDownloadError {
        ContentDownloadError::Io(err)
    }
}

/// One depot request handed to a [`DepotContentDownloader`].
pub struct DepotContentRequest<'a> {
    /// Owning app id for CDN credentials.
    pub app_id: u64,
    /// Depot plan entry.
    pub depot: &'a DownloadDepotPlan,
    /// Output directory for this game.
    pub output_dir: &'a Path,
    /// Optional cancellation probe polled between chunks.
    pub cancel: Option<&'a DownloadCancelFn<'a>>,
    /// Optional per-chunk progress observer `(bytes_done, total_bytes)`.
    pub on_progress: Option<&'a DownloadProgressFn<'a>>,
}

/// Progress payload for a plan download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanDownloadProgress {
    /// Depots fully finished before the current depot.
    pub completed_depots: u64,
    /// Total depots in the plan.
    pub total_depots: u64,
    /// Current depot id.
    pub depot_id: u64,
    /// Bytes downloaded for the current depot.
    pub depot_bytes_done: u64,
    /// Total bytes for the current depot (0 when not yet known).
    pub depot_bytes_total: u64,
}

/// Content downloader implementation boundary.
pub trait DepotContentDownloader {
    /// Downloads one depot into `request.output_dir`, returning bytes written.
    fn download_depot(
        &self,
        request: &DepotContentRequest<'_>,
        log: &dyn Fn(&str),
    ) -> Result<u64, String>;
}

/// Summary of one plan content download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentDownloadReport {
    /// Resolved output directory.
    pub output_dir: PathBuf,
    /// Total bytes reported by successful depots.
    pub downloaded_bytes: u64,
    /// Number of depots that completed.
    pub completed_depots: usize,
    /// Depot ids that failed.
    pub failed_depots: Vec<u64>,
}

/// Downloads every depot in `plan` through `downloader`, continuing on failure.
pub fn download_plan_content_with(
    plan: &DownloadPlan,
    output_root: &Path,
    app_id: &str,
    downloader: &dyn DepotContentDownloader,
    log: &dyn Fn(&str),
) -> Result<ContentDownloadReport, ContentDownloadError> {
    download_plan_content_with_hooks(
        plan,
        output_root,
        app_id,
        downloader,
        &|| false,
        &|_| {},
        log,
    )
}

/// Downloads every depot in `plan` with optional cancellation and progress hooks.
///
/// `cancel` is checked before each depot and forwarded to the downloader;
/// `progress` receives [`PlanDownloadProgress`] before, during and after each depot.
pub fn download_plan_content_with_hooks(
    plan: &DownloadPlan,
    output_root: &Path,
    app_id: &str,
    downloader: &dyn DepotContentDownloader,
    cancel: &(dyn Fn() -> bool + Sync),
    progress: &(dyn Fn(PlanDownloadProgress) + Sync),
    log: &dyn Fn(&str),
) -> Result<ContentDownloadReport, ContentDownloadError> {
    let app_id = app_id.trim();
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ContentDownloadError::InvalidAppId(app_id.to_string()));
    }
    for depot in &plan.depots {
        validate_depot_plan(depot).map_err(ContentDownloadError::InvalidPlan)?;
    }
    let fallback_app_id = app_id
        .parse::<u64>()
        .map_err(|_| ContentDownloadError::InvalidAppId(app_id.to_string()))?;
    if cancel() {
        return Err(ContentDownloadError::Canceled);
    }
    let output_dir = resolve_output(output_root, app_id, plan);
    std::fs::create_dir_all(&output_dir)?;
    let mut downloaded_bytes = 0u64;
    let mut completed_depots = 0usize;
    let mut failed_depots = Vec::new();
    let total_depots = plan.depots.len() as u64;
    let mut finished_depots = 0u64;
    for depot in &plan.depots {
        if cancel() {
            return Err(ContentDownloadError::Canceled);
        }
        let completed_before = finished_depots;
        progress(PlanDownloadProgress {
            completed_depots: completed_before,
            total_depots,
            depot_id: depot.depot_id,
            depot_bytes_done: 0,
            depot_bytes_total: 0,
        });
        let depot_progress = |bytes_done: u64, bytes_total: u64| {
            progress(PlanDownloadProgress {
                completed_depots: completed_before,
                total_depots,
                depot_id: depot.depot_id,
                depot_bytes_done: bytes_done,
                depot_bytes_total: bytes_total,
            });
        };
        let request = DepotContentRequest {
            app_id: depot.app_id.unwrap_or(fallback_app_id),
            depot,
            output_dir: &output_dir,
            cancel: Some(cancel),
            on_progress: Some(&depot_progress),
        };
        match downloader.download_depot(&request, log) {
            Ok(bytes) => {
                downloaded_bytes = downloaded_bytes.saturating_add(bytes);
                completed_depots += 1;
                log(&format!(
                    "[content] Depot {} complete ({bytes} bytes)",
                    depot.depot_id
                ));
            }
            Err(err) => {
                failed_depots.push(depot.depot_id);
                log(&format!("[content] Depot {} failed: {err}", depot.depot_id));
            }
        }
        finished_depots = finished_depots.saturating_add(1);
        progress(PlanDownloadProgress {
            completed_depots: finished_depots,
            total_depots,
            depot_id: depot.depot_id,
            depot_bytes_done: 0,
            depot_bytes_total: 0,
        });
    }
    if cancel() {
        return Err(ContentDownloadError::Canceled);
    }
    Ok(ContentDownloadReport {
        output_dir,
        downloaded_bytes,
        completed_depots,
        failed_depots,
    })
}

/// Concrete downloader backed by the native parallel chunk downloader.
pub struct NativeDepotDownloader<'a> {
    /// HTTP transport.
    pub http: &'a dyn HttpClient,
    /// CDN session (servers, request codes, auth tokens).
    pub cdn: &'a dyn CdnSession,
    /// Worker override (0 uses the depot plan/default).
    pub max_workers: usize,
    /// Host pool override (0 uses the depot plan/default).
    pub max_hosts: usize,
    /// Throttle override in bytes/second (0 uses the depot plan).
    pub throttle_rate: u64,
    /// Base retry delay in milliseconds.
    pub retry_base_delay_ms: u64,
}

impl DepotContentDownloader for NativeDepotDownloader<'_> {
    fn download_depot(
        &self,
        request: &DepotContentRequest<'_>,
        log: &dyn Fn(&str),
    ) -> Result<u64, String> {
        let include_dirs = if request.depot.include_dirs.is_empty() {
            None
        } else {
            Some(request.depot.include_dirs.as_slice())
        };
        let depot_request = DepotDownloadRequest {
            app_id: request.app_id,
            depot_id: request.depot.depot_id,
            manifest_gid: request.depot.manifest_gid,
            depot_key_hex: &request.depot.depot_key_hex,
            output_dir: request.output_dir,
            manifest_bytes: None,
            manifest_path: request.depot.manifest_path.as_deref(),
            os_filter: &request.depot.os_filter,
            include_dirs,
            throttle_rate: if self.throttle_rate > 0 {
                self.throttle_rate
            } else {
                request.depot.throttle_rate
            },
            max_hosts: if self.max_hosts > 0 {
                self.max_hosts
            } else {
                request.depot.max_hosts
            },
            retry_base_delay_ms: self.retry_base_delay_ms,
            max_workers: if self.max_workers > 0 {
                self.max_workers
            } else {
                request.depot.max_workers
            },
            cancel: request.cancel,
            on_progress: request.on_progress,
        };
        let outcome = download_depot_with(self.http, self.cdn, &depot_request, log);
        if outcome.ok {
            Ok(outcome.bytes)
        } else {
            Err(format!("depot {} download failed", request.depot.depot_id))
        }
    }
}
