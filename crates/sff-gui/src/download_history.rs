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

//! Desktop download history service.
//!
//! Wraps `sff_core::download_manager::DownloadHistory` with the serializable
//! row shape used by the Downloads view.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use sff_core::download_manager::{DownloadHistory, HistoryEntry};

/// One persisted download history row for the desktop UI.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DownloadHistoryItem {
    /// Steam app id.
    pub app_id: String,
    /// Game display name.
    pub name: String,
    /// `completed` or `failed`.
    pub status: String,
    /// Download source/mode label.
    pub mode: String,
    /// Downloaded size in bytes.
    pub size: u64,
    /// Destination path when known.
    pub dest_path: String,
    /// Failure message when applicable.
    pub error: String,
    /// Completion timestamp.
    pub timestamp: f64,
}

/// File-backed download history bound to a data directory.
#[derive(Debug, Clone)]
pub struct DownloadHistoryService {
    /// SteaMidra data directory.
    data_dir: PathBuf,
}

impl DownloadHistoryService {
    /// Creates a service bound to `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> DownloadHistoryService {
        DownloadHistoryService {
            data_dir: data_dir.into(),
        }
    }

    /// Lists history entries newest first.
    pub fn list(&self) -> Vec<DownloadHistoryItem> {
        let history = DownloadHistory::new(&self.data_dir);
        let mut items: Vec<DownloadHistoryItem> =
            history.entries().iter().map(item_from_entry).collect();
        items.sort_by(|left, right| {
            right
                .timestamp
                .partial_cmp(&left.timestamp)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| right.app_id.cmp(&left.app_id))
        });
        items
    }

    /// Appends one entry, filling `timestamp` when unset.
    pub fn record(&self, item: &DownloadHistoryItem) -> Result<(), String> {
        let app_id = item
            .app_id
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("invalid app id: {}", item.app_id))?;
        let timestamp = if item.timestamp > 0.0 {
            item.timestamp
        } else {
            now_secs()
        };
        let entry = HistoryEntry {
            app_id,
            game_name: item.name.clone(),
            status: item.status.clone(),
            mode: item.mode.clone(),
            size: item.size,
            dest_path: item.dest_path.clone(),
            error: item.error.clone(),
            timestamp,
        };
        DownloadHistory::new(&self.data_dir)
            .add(entry)
            .map_err(|err| err.to_string())
    }

    /// Clears all history entries.
    pub fn clear(&self) -> Result<Vec<DownloadHistoryItem>, String> {
        DownloadHistory::new(&self.data_dir)
            .clear()
            .map_err(|err| err.to_string())?;
        Ok(Vec::new())
    }
}

fn item_from_entry(entry: &HistoryEntry) -> DownloadHistoryItem {
    DownloadHistoryItem {
        app_id: entry.app_id.to_string(),
        name: entry.game_name.clone(),
        status: entry.status.clone(),
        mode: entry.mode.clone(),
        size: entry.size,
        dest_path: entry.dest_path.clone(),
        error: entry.error.clone(),
        timestamp: entry.timestamp,
    }
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}
