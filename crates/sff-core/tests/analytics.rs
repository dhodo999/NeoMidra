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

//! Tests for `sff/analytics.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::analytics::AnalyticsTracker;

#[test]
fn analytics_records_persists_and_computes_stats() {
    let dir = TempDir::new("analytics");
    let path = dir.path().join("analytics.json");
    let mut tracker = AnalyticsTracker::new(&path);
    assert_eq!(tracker.data().operations.len(), 0);
    tracker.record_operation_at("download", Some("730"), true, 2.5, None, 100.0);
    tracker.record_operation_at("download", Some("730"), true, 1.5, None, 101.0);
    tracker.record_operation_at("fix", Some("440"), false, 4.0, Some("bad zip"), 102.0);
    tracker.record_feature_usage("cloud_saves");
    tracker.record_feature_usage("cloud_saves");
    tracker.record_feature_usage("lua_search");

    let data = tracker.data();
    assert_eq!(data.operations.len(), 3);
    assert_eq!(data.total_downloads, 2);
    assert_eq!(data.total_successes, 2);
    assert_eq!(data.total_failures, 1);
    assert_eq!(tracker.success_rate(), 2.0 / 3.0 * 100.0);
    assert!((tracker.average_duration(None) - (8.0 / 3.0)).abs() < 1e-9);
    assert!((tracker.average_duration(Some("download")) - 2.0).abs() < 1e-9);
    assert_eq!(tracker.average_duration(Some("missing")), 0.0);
    assert_eq!(
        tracker.most_downloaded_games(10),
        vec![("730".to_string(), 2u64)]
    );
    assert_eq!(tracker.feature_usage_stats().get("cloud_saves"), Some(&2));

    let reloaded = AnalyticsTracker::new(&path);
    assert_eq!(reloaded.data().operations.len(), 3);
    assert_eq!(reloaded.data().total_downloads, 2);
    assert_eq!(reloaded.data().total_failures, 1);
    assert_eq!(
        reloaded.data().operations[2].error_message.as_deref(),
        Some("bad zip")
    );
    assert_eq!(reloaded.data().feature_usage.get("lua_search"), Some(&1));
}

#[test]
fn analytics_dashboard_and_export_shapes() {
    let dir = TempDir::new("analytics_export");
    let path = dir.path().join("analytics.json");
    let mut tracker = AnalyticsTracker::new(&path);
    tracker.record_operation_at("download", Some("100"), true, 1.0, None, 1.0);
    tracker.record_operation_at("download", Some("730"), true, 3.0, None, 2.0);
    tracker.record_operation_at("download", Some("100"), true, 2.0, None, 3.0);
    tracker.record_operation_at("download", Some("200"), true, 2.0, None, 4.0);
    tracker.record_feature_usage("alpha");
    tracker.record_feature_usage("beta");
    tracker.record_feature_usage("beta");
    assert_eq!(
        tracker.most_downloaded_games(2),
        vec![("100".to_string(), 2u64), ("730".to_string(), 1u64)]
    );

    let dashboard = tracker.dashboard_text();
    assert!(dashboard.starts_with(&"=".repeat(80)));
    assert!(dashboard.contains("SteaMidra Analytics Dashboard"));
    assert!(dashboard.contains("Total Operations: 4"));
    assert!(dashboard.contains("Total Downloads: 4"));
    assert!(dashboard.contains("Success Rate: 100.00%"));
    assert!(dashboard.contains("Average Duration: 2.00s"));
    assert!(dashboard.contains("App ID 100: 2 downloads"));
    assert!(dashboard.contains("App ID 730: 1 downloads"));
    assert!(dashboard.contains("beta: 2 times"));
    assert!(dashboard.contains("alpha: 1 times"));

    let out = dir.path().join("export.json");
    assert!(tracker.export_to_json(&out));
    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(value["summary"]["total_operations"], 4);
    assert_eq!(value["summary"]["success_rate"], "100.00%");
    assert_eq!(value["summary"]["average_duration"], "2.00s");
    assert_eq!(value["most_downloaded_games"][0]["app_id"], "100");
    assert_eq!(value["most_downloaded_games"][0]["count"], 2);
    assert_eq!(value["feature_usage"]["beta"], 2);
    assert_eq!(value["operations"].as_array().unwrap().len(), 4);
    assert_eq!(value["operations"][0]["operation_type"], "download");
}

#[test]
fn analytics_corrupt_file_resets_and_missing_export_parent_fails() {
    let dir = TempDir::new("analytics_corrupt");
    let path = dir.path().join("analytics.json");
    fs::write(&path, "not json").unwrap();
    let mut tracker = AnalyticsTracker::new(&path);
    assert_eq!(tracker.data().operations.len(), 0);
    tracker.record_feature_usage("x");
    let out = dir.path().join("missing").join("export.json");
    assert!(!tracker.export_to_json(&out));
    assert_eq!(tracker.success_rate(), 0.0);
    assert!(tracker.dashboard_text().contains("Success Rate: 0.00%"));
}
