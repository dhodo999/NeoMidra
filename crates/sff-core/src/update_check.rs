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

//! Depot manifest tracking files and update checks against Steam appinfo.
//!
//! Port of `sff/manifest/update_check.py`. Tracking files live in
//! `SteaMidra/depots/<appid>.depot` with one `depot:manifest[:token]` line per
//! depot; the token is only written on the first line.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::resolve::AppInfoProvider;

/// How many app ids are sent to the provider per batch.
pub const BATCH_SIZE: usize = 20;

/// Failure from a tracking-file operation.
#[derive(Debug)]
pub enum TrackError {
    /// Filesystem error.
    Io(io::Error),
}

impl fmt::Display for TrackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrackError::Io(err) => write!(f, "i/o error: {err}"),
        }
    }
}

impl std::error::Error for TrackError {}

impl From<io::Error> for TrackError {
    fn from(err: io::Error) -> TrackError {
        TrackError::Io(err)
    }
}

/// Tracked depots and per-app tokens read from a tracking folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackedGames {
    /// App id -> `(depot_id, manifest_id)` pairs in file order.
    pub games: BTreeMap<String, Vec<(String, String)>>,
    /// App id -> saved depot token.
    pub tokens: BTreeMap<String, String>,
}

/// Result status of one app's update check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStatus {
    /// Saved manifests match the current public manifests.
    UpToDate,
    /// At least one depot has a newer public manifest.
    UpdateAvailable,
    /// Steam appinfo was missing or unusable.
    CannotDetermine,
}

/// One row of a [`check_game_updates`] run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheck {
    /// App id as stored in the tracking file name.
    pub app_id: String,
    /// Check outcome.
    pub status: UpdateStatus,
    /// Depots that changed (update available) or the reason it could not be determined.
    pub detail: String,
}

/// Resolves the tracking folder from platform inputs (`%APPDATA%` on Windows,
/// `~/.local/share` everywhere else).
pub fn tracking_dir_from(appdata: Option<&Path>, home: &Path, windows: bool) -> PathBuf {
    if windows && let Some(appdata) = appdata {
        return appdata.join("SteaMidra").join("depots");
    }
    home.join(".local")
        .join("share")
        .join("SteaMidra")
        .join("depots")
}

/// Tracking folder for the current platform and user.
pub fn default_tracking_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    tracking_dir_from(appdata.as_deref(), &home, cfg!(windows))
}

/// Writes `depot:manifest[:token]` lines for one app.
pub fn save_depot_tracking(
    dir: &Path,
    appid: &str,
    manifests: &[(String, String)],
    token: &str,
) -> Result<(), TrackError> {
    std::fs::create_dir_all(dir)?;
    let mut lines = Vec::with_capacity(manifests.len());
    for (index, (depot_id, manifest_id)) in manifests.iter().enumerate() {
        let mut line = format!("{depot_id}:{manifest_id}");
        if index == 0 && !token.is_empty() {
            line.push(':');
            line.push_str(token);
        }
        lines.push(line);
    }
    let text = format!("{}\n", lines.join("\n"));
    std::fs::write(dir.join(format!("{appid}.depot")), text)?;
    Ok(())
}

/// Reads every `*.depot` file in the tracking folder.
pub fn read_tracked_games(dir: &Path) -> Result<TrackedGames, TrackError> {
    let mut tracked = TrackedGames::default();
    if !dir.exists() {
        return Ok(tracked);
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("depot") {
            files.push(path);
        }
    }
    files.sort();
    for path in files {
        let Some(appid) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut depots: Vec<(String, String)> = Vec::new();
        let mut token: Option<String> = None;
        for line in content.lines() {
            let parts: Vec<&str> = line.trim().split(':').collect();
            if parts.len() < 2 {
                continue;
            }
            let depot = parts[0].trim();
            let manifest = parts[1].trim();
            if depot.is_empty() || manifest.is_empty() {
                continue;
            }
            depots.push((depot.to_string(), manifest.to_string()));
            if parts.len() >= 3 {
                let saved_token = parts[2].trim();
                if !saved_token.is_empty() {
                    token = Some(saved_token.to_string());
                }
            }
        }
        if !depots.is_empty() {
            tracked.games.insert(appid.to_string(), depots);
            if let Some(token) = token {
                tracked.tokens.insert(appid.to_string(), token);
            }
        }
    }
    Ok(tracked)
}

/// Compares tracked manifests against current Steam appinfo, batching app
/// lookups by [`BATCH_SIZE`].
pub fn check_game_updates(
    dir: &Path,
    provider: &dyn AppInfoProvider,
) -> Result<Vec<UpdateCheck>, TrackError> {
    let tracked = read_tracked_games(dir)?;
    if tracked.games.is_empty() {
        return Ok(Vec::new());
    }

    let numeric_ids: Vec<u64> = tracked
        .games
        .keys()
        .filter_map(|key| key.parse::<u64>().ok())
        .collect();
    let mut all_info: HashMap<u64, Value> = HashMap::new();
    for batch in numeric_ids.chunks(BATCH_SIZE) {
        all_info.extend(provider.apps_info(batch));
    }

    let mut results = Vec::with_capacity(tracked.games.len());
    for (app_id, depots) in &tracked.games {
        let Ok(id) = app_id.parse::<u64>() else {
            results.push(UpdateCheck {
                app_id: app_id.clone(),
                status: UpdateStatus::CannotDetermine,
                detail: "No info from Steam API".to_string(),
            });
            continue;
        };
        let Some(app_info) = all_info.get(&id) else {
            results.push(UpdateCheck {
                app_id: app_id.clone(),
                status: UpdateStatus::CannotDetermine,
                detail: "No info from Steam API".to_string(),
            });
            continue;
        };
        let depots_info = app_info.get("depots").and_then(Value::as_object);
        let mut details = Vec::new();
        for (depot_id, saved_manifest) in depots {
            let Some(public) = depots_info
                .and_then(|depots| depots.get(depot_id.as_str()))
                .and_then(|depot| depot.get("manifests"))
                .and_then(|manifests| manifests.get("public"))
            else {
                continue;
            };
            let Some(current) = crate::resolve::gid_from_public(public) else {
                continue;
            };
            if current != *saved_manifest {
                details.push(format!(
                    "depot {depot_id}: {}.. \u{2192} {}..",
                    truncate(saved_manifest),
                    truncate(&current)
                ));
            }
        }
        if details.is_empty() {
            results.push(UpdateCheck {
                app_id: app_id.clone(),
                status: UpdateStatus::UpToDate,
                detail: String::new(),
            });
        } else {
            results.push(UpdateCheck {
                app_id: app_id.clone(),
                status: UpdateStatus::UpdateAvailable,
                detail: details.join("; "),
            });
        }
    }
    Ok(results)
}

fn truncate(manifest: &str) -> String {
    manifest.chars().take(12).collect()
}
