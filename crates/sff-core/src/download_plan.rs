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

//! Persisted per-app download plans used by queue workers and CLI flows.
//!
//! A plan lists the depots to fetch for one queued app, with the depot key,
//! manifest reference and worker/throttle options. Plans live at
//! `<plans_dir>/<app_id>.json` and are validated before any network work.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

fn default_os_filter() -> String {
    "all".to_string()
}

fn default_max_hosts() -> usize {
    4
}

fn default_max_servers() -> u32 {
    20
}

/// One depot download entry inside a [`DownloadPlan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadDepotPlan {
    /// Owning app id for CDN credentials; falls back to the queue app id.
    #[serde(default)]
    pub app_id: Option<u64>,
    /// Depot id.
    pub depot_id: u64,
    /// Manifest GID.
    pub manifest_gid: u64,
    /// Depot decryption key (64 hex characters).
    pub depot_key_hex: String,
    /// Optional local manifest file path.
    #[serde(default)]
    pub manifest_path: Option<PathBuf>,
    /// OS filter (`all`, `windows`, `linux`).
    #[serde(default = "default_os_filter")]
    pub os_filter: String,
    /// Selective download directories.
    #[serde(default)]
    pub include_dirs: Vec<String>,
    /// Chunk worker count (0 uses default).
    #[serde(default)]
    pub max_workers: usize,
    /// Maximum CDN hosts in the active pool.
    #[serde(default = "default_max_hosts")]
    pub max_hosts: usize,
    /// Speed limit in bytes/second (0 disables).
    #[serde(default)]
    pub throttle_rate: u64,
    /// Steam cell id for server discovery.
    #[serde(default)]
    pub cell_id: u32,
    /// Maximum servers requested from the content directory.
    #[serde(default = "default_max_servers")]
    pub max_servers: u32,
}

/// Per-app download plan persisted as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadPlan {
    /// Optional sanitized output subfolder under the output root.
    #[serde(default)]
    pub output_subdir: Option<String>,
    /// Depots to download.
    pub depots: Vec<DownloadDepotPlan>,
}

/// Plan path for `app_id` under `plans_dir`.
pub fn plan_path(plans_dir: &Path, app_id: &str) -> PathBuf {
    plans_dir.join(format!("{app_id}.json"))
}

/// Validates key length, OS filter and depot id basics.
pub fn validate_depot_plan(depot: &DownloadDepotPlan) -> Result<(), String> {
    if depot.depot_id == 0 {
        return Err("depot_id must be non-zero".to_string());
    }
    if depot.manifest_gid == 0 {
        return Err("manifest_gid must be non-zero".to_string());
    }
    let key = depot.depot_key_hex.trim();
    if key.len() != 64 || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("depot_key_hex must be 64 hex characters".to_string());
    }
    if !matches!(depot.os_filter.as_str(), "all" | "windows" | "linux") {
        return Err(format!("invalid os_filter: {}", depot.os_filter));
    }
    Ok(())
}

impl DownloadPlan {
    /// Loads and validates a plan from `path`.
    pub fn load(path: &Path) -> Result<DownloadPlan, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("failed to read download plan {}: {err}", path.display()))?;
        let plan: DownloadPlan = serde_json::from_str(&text)
            .map_err(|err| format!("invalid download plan {}: {err}", path.display()))?;
        if plan.depots.is_empty() {
            return Err(format!("download plan {} has no depots", path.display()));
        }
        for depot in &plan.depots {
            validate_depot_plan(depot)
                .map_err(|err| format!("invalid download plan {}: {err}", path.display()))?;
        }
        Ok(plan)
    }

    /// Writes the plan as pretty JSON, creating parent directories.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|err| err.to_string())?;
        std::fs::write(path, text).map_err(|err| err.to_string())
    }
}

/// Resolves the output folder for a plan: a sanitized `output_subdir` when
/// set, otherwise `<output_root>/<app_id>`.
pub fn resolve_output(output_root: &Path, app_id: &str, plan: &DownloadPlan) -> PathBuf {
    if let Some(subdir) = &plan.output_subdir {
        let trimmed = subdir.trim();
        if !trimmed.is_empty() {
            let sanitized = sanitize_filename::sanitize(trimmed);
            if !sanitized.trim().is_empty() && sanitized != "." && sanitized != ".." {
                return output_root.join(sanitized);
            }
        }
    }
    output_root.join(app_id)
}
