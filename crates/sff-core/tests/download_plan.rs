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

//! Tests for persisted queue download plans.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::TempDir;
use serde_json::json;
use sff_core::download_plan::{
    DownloadDepotPlan, DownloadPlan, plan_path, resolve_output, validate_depot_plan,
};

fn depot_plan() -> DownloadDepotPlan {
    DownloadDepotPlan {
        app_id: Some(730),
        depot_id: 731,
        manifest_gid: 555,
        depot_key_hex: "ab".repeat(32),
        manifest_path: None,
        os_filter: "all".to_string(),
        include_dirs: vec![],
        max_workers: 4,
        max_hosts: 2,
        throttle_rate: 1024,
        cell_id: 7,
        max_servers: 5,
    }
}

#[test]
fn plan_round_trips_and_validates_fields() {
    let plan = DownloadPlan {
        output_subdir: Some("Counter-Strike 2".to_string()),
        depots: vec![depot_plan()],
    };
    let text = serde_json::to_string(&plan).unwrap();
    let parsed: DownloadPlan = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed, plan);
    validate_depot_plan(&parsed.depots[0]).unwrap();
    assert!(validate_depot_plan(&depot_plan()).is_ok());

    let mut bad_key = depot_plan();
    bad_key.depot_key_hex = "not-a-key".to_string();
    assert!(validate_depot_plan(&bad_key).is_err());

    let mut bad_os = depot_plan();
    bad_os.os_filter = "mac".to_string();
    assert!(validate_depot_plan(&bad_os).is_err());
}

#[test]
fn plan_load_save_and_defaults() {
    let tmp = TempDir::new("download-plan");
    let path = plan_path(tmp.path(), "730");
    assert_eq!(path, tmp.path().join("730.json"));
    std::fs::write(
        &path,
        json!({
            "depots": [
                {
                    "depot_id": 731,
                    "manifest_gid": 555,
                    "depot_key_hex": "ab".repeat(32)
                }
            ]
        })
        .to_string(),
    )
    .unwrap();
    let plan = DownloadPlan::load(&path).unwrap();
    assert_eq!(plan.output_subdir, None);
    let depot = &plan.depots[0];
    assert_eq!(depot.app_id, None);
    assert_eq!(depot.manifest_path, None);
    assert_eq!(depot.os_filter, "all");
    assert!(depot.include_dirs.is_empty());
    assert_eq!(depot.max_workers, 0);
    assert_eq!(depot.max_hosts, 4);
    assert_eq!(depot.throttle_rate, 0);
    assert_eq!(depot.cell_id, 0);
    assert_eq!(depot.max_servers, 20);

    let saved = tmp.path().join("saved.json");
    plan.save(&saved).unwrap();
    assert_eq!(DownloadPlan::load(&saved).unwrap(), plan);

    assert!(DownloadPlan::load(&tmp.path().join("missing.json")).is_err());
    let empty = tmp.path().join("empty.json");
    std::fs::write(&empty, r#"{"depots":[]}"#).unwrap();
    assert!(DownloadPlan::load(&empty).is_err());
    let malformed = tmp.path().join("malformed.json");
    std::fs::write(&malformed, "not json").unwrap();
    assert!(DownloadPlan::load(&malformed).is_err());
    let invalid_key = tmp.path().join("invalid-key.json");
    std::fs::write(
        &invalid_key,
        json!({"depots": [{"depot_id": 1, "manifest_gid": 2, "depot_key_hex": "zz".repeat(32)}]})
            .to_string(),
    )
    .unwrap();
    assert!(DownloadPlan::load(&invalid_key).is_err());
}

#[test]
fn resolve_output_uses_sanitized_subdir_or_app_id() {
    let tmp = TempDir::new("download-plan-out");
    let root = tmp.path();
    let mut plan = DownloadPlan {
        output_subdir: None,
        depots: vec![],
    };
    assert_eq!(resolve_output(root, "730", &plan), root.join("730"));
    plan.output_subdir = Some("../evil:/Game".to_string());
    let resolved = resolve_output(root, "730", &plan);
    assert!(resolved.starts_with(root));
    assert!(!resolved.ends_with("evil:/Game"));
    assert!(resolved.parent() == Some(root));
    plan.output_subdir = Some("  ".to_string());
    assert_eq!(resolve_output(root, "730", &plan), root.join("730"));
}
