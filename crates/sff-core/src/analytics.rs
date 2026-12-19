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

//! Local analytics tracker ported from `sff/analytics.py`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn default_true() -> bool {
    true
}

/// One recorded operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationRecord {
    /// Unix timestamp in seconds.
    pub timestamp: f64,
    /// Operation category (`download`, `fix`, ...).
    pub operation_type: String,
    /// Related app id when known.
    #[serde(default)]
    pub app_id: Option<String>,
    /// Whether the operation succeeded.
    #[serde(default = "default_true")]
    pub success: bool,
    /// Duration in seconds.
    #[serde(default)]
    pub duration: f64,
    /// Failure reason when available.
    #[serde(default)]
    pub error_message: Option<String>,
}

/// Aggregate analytics state persisted to JSON.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AnalyticsData {
    /// All recorded operations.
    #[serde(default)]
    pub operations: Vec<OperationRecord>,
    /// Total number of `download` operations.
    #[serde(default)]
    pub total_downloads: u64,
    /// Total successful operations.
    #[serde(default)]
    pub total_successes: u64,
    /// Total failed operations.
    #[serde(default)]
    pub total_failures: u64,
    /// Per-feature usage counters.
    #[serde(default)]
    pub feature_usage: BTreeMap<String, u64>,
}

/// File-backed analytics tracker.
#[derive(Debug, Clone)]
pub struct AnalyticsTracker {
    path: PathBuf,
    data: AnalyticsData,
}

impl AnalyticsTracker {
    /// Creates a tracker for `path`, loading existing data when valid.
    pub fn new(path: &Path) -> AnalyticsTracker {
        let mut tracker = AnalyticsTracker {
            path: path.to_path_buf(),
            data: AnalyticsData::default(),
        };
        tracker.load();
        tracker
    }

    /// Current analytics data.
    pub fn data(&self) -> &AnalyticsData {
        &self.data
    }

    /// Reloads from disk, resetting on any error.
    pub fn load(&mut self) {
        let Ok(text) = fs::read_to_string(&self.path) else {
            self.data = AnalyticsData::default();
            return;
        };
        match serde_json::from_str::<AnalyticsData>(&text) {
            Ok(data) => self.data = data,
            Err(_) => self.data = AnalyticsData::default(),
        }
    }

    /// Persists analytics to disk, returning false on I/O errors.
    pub fn save(&self) -> bool {
        let Ok(text) = serde_json::to_string_pretty(&self.data) else {
            return false;
        };
        fs::write(&self.path, text).is_ok()
    }

    /// Records an operation with an explicit timestamp.
    pub fn record_operation_at(
        &mut self,
        operation_type: &str,
        app_id: Option<&str>,
        success: bool,
        duration: f64,
        error_message: Option<&str>,
        timestamp: f64,
    ) {
        self.data.operations.push(OperationRecord {
            timestamp,
            operation_type: operation_type.to_string(),
            app_id: app_id.map(str::to_string),
            success,
            duration,
            error_message: error_message.map(str::to_string),
        });
        if operation_type == "download" {
            self.data.total_downloads += 1;
        }
        if success {
            self.data.total_successes += 1;
        } else {
            self.data.total_failures += 1;
        }
        self.save();
    }

    /// Records an operation using the current wall-clock timestamp.
    pub fn record_operation(
        &mut self,
        operation_type: &str,
        app_id: Option<&str>,
        success: bool,
        duration: f64,
        error_message: Option<&str>,
    ) {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs_f64())
            .unwrap_or(0.0);
        self.record_operation_at(
            operation_type,
            app_id,
            success,
            duration,
            error_message,
            timestamp,
        );
    }

    /// Increments a feature usage counter and saves.
    pub fn record_feature_usage(&mut self, feature_name: &str) {
        *self
            .data
            .feature_usage
            .entry(feature_name.to_string())
            .or_insert(0) += 1;
        self.save();
    }

    /// Most downloaded app ids ordered by count descending.
    pub fn most_downloaded_games(&self, limit: usize) -> Vec<(String, u64)> {
        let mut counts: Vec<(String, u64)> = Vec::new();
        for op in &self.data.operations {
            if op.operation_type != "download" {
                continue;
            }
            let Some(app_id) = &op.app_id else {
                continue;
            };
            if let Some(entry) = counts.iter_mut().find(|(id, _)| id == app_id) {
                entry.1 += 1;
            } else {
                counts.push((app_id.clone(), 1));
            }
        }
        counts.sort_by_key(|entry| std::cmp::Reverse(entry.1));
        counts.truncate(limit);
        counts
    }

    /// Success percentage (`0.0` when there are no results yet).
    pub fn success_rate(&self) -> f64 {
        let total = self.data.total_successes + self.data.total_failures;
        if total == 0 {
            0.0
        } else {
            self.data.total_successes as f64 / total as f64 * 100.0
        }
    }

    /// Average operation duration, optionally filtered by type.
    pub fn average_duration(&self, operation_type: Option<&str>) -> f64 {
        let operations: Vec<&OperationRecord> = self
            .data
            .operations
            .iter()
            .filter(|op| operation_type.is_none_or(|kind| op.operation_type == kind))
            .collect();
        if operations.is_empty() {
            return 0.0;
        }
        let total: f64 = operations.iter().map(|op| op.duration).sum();
        total / operations.len() as f64
    }

    /// Feature usage counters.
    pub fn feature_usage_stats(&self) -> BTreeMap<String, u64> {
        self.data.feature_usage.clone()
    }

    /// Exports a summary JSON document.
    pub fn export_to_json(&self, output_path: &Path) -> bool {
        let most_downloaded: Vec<Value> = self
            .most_downloaded_games(10)
            .into_iter()
            .map(|(app_id, count)| json!({"app_id": app_id, "count": count}))
            .collect();
        let operations: Vec<Value> = self
            .data
            .operations
            .iter()
            .map(|op| {
                json!({
                    "timestamp": op.timestamp,
                    "operation_type": op.operation_type,
                    "app_id": op.app_id,
                    "success": op.success,
                    "duration": op.duration,
                })
            })
            .collect();
        let export = json!({
            "summary": {
                "total_operations": self.data.operations.len(),
                "total_downloads": self.data.total_downloads,
                "total_successes": self.data.total_successes,
                "total_failures": self.data.total_failures,
                "success_rate": format!("{:.2}%", self.success_rate()),
                "average_duration": format!("{:.2}s", self.average_duration(None)),
            },
            "most_downloaded_games": most_downloaded,
            "feature_usage": self.feature_usage_stats(),
            "operations": operations,
        });
        let Ok(text) = serde_json::to_string_pretty(&export) else {
            return false;
        };
        fs::write(output_path, text).is_ok()
    }

    /// Renders the text analytics dashboard.
    pub fn dashboard_text(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        let rule = "=".repeat(80);
        lines.push(rule.clone());
        lines.push("SteaMidra Analytics Dashboard".to_string());
        lines.push(rule.clone());
        lines.push(format!(
            "\nTotal Operations: {}",
            self.data.operations.len()
        ));
        lines.push(format!("Total Downloads: {}", self.data.total_downloads));
        lines.push(format!("Success Rate: {:.2}%", self.success_rate()));
        lines.push(format!(
            "Average Duration: {:.2}s",
            self.average_duration(None)
        ));
        let most_downloaded = self.most_downloaded_games(5);
        if !most_downloaded.is_empty() {
            lines.push(format!("\n{rule}"));
            lines.push("Most Downloaded Games:".to_string());
            lines.push(rule.clone());
            for (app_id, count) in most_downloaded {
                lines.push(format!("  App ID {app_id}: {count} downloads"));
            }
        }
        let mut feature_stats: Vec<(String, u64)> =
            self.feature_usage_stats().into_iter().collect();
        feature_stats.sort_by_key(|entry| std::cmp::Reverse(entry.1));
        if !feature_stats.is_empty() {
            lines.push(format!("\n{rule}"));
            lines.push("Feature Usage:".to_string());
            lines.push(rule);
            for (feature, count) in feature_stats {
                lines.push(format!("  {feature}: {count} times"));
            }
        }
        lines.join("\n")
    }
}
