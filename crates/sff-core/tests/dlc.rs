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

//! Integration tests for `ParsedDLC` (from `steam_client.py`) and the
//! depotless-DLC helpers (from `dlc_appid_enricher.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::{BTreeSet, HashMap};
use std::fs;

use common::TempDir;
use serde_json::{Value, json};
use sff_core::dlc::{
    DlcType, ParsedDlc, append_depotless_dlcs, classify_dlcs, compute_depotless_set,
};
use sff_core::resolve::AppInfoProvider;

struct FakeProvider {
    apps: HashMap<u64, Value>,
}

impl FakeProvider {
    fn new(entries: &[(u64, Value)]) -> FakeProvider {
        FakeProvider {
            apps: entries.iter().cloned().collect(),
        }
    }
}

impl AppInfoProvider for FakeProvider {
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value> {
        app_ids
            .iter()
            .filter_map(|id| self.apps.get(id).map(|value| (*id, value.clone())))
            .collect()
    }

    fn app_info(&self, app_id: u64) -> Option<Value> {
        self.apps.get(&app_id).cloned()
    }
}

fn parent_with_dlc_list(list: &str) -> Value {
    json!({ "extended": { "listofdlc": list } })
}

#[test]
fn released_dlc_with_own_depots_is_depot_type() {
    let dlc = json!({
        "common": { "name": "Expansion", "releasestate": "released" },
        "depots": { "1001": { "name": "Expansion content" } }
    });
    let parent = json!({ "depots": {} });
    let parsed = ParsedDlc::parse(200, &dlc, &parent, &[]);
    assert_eq!(parsed.id, 200);
    assert_eq!(parsed.name, "Expansion");
    assert_eq!(parsed.release_state, "released");
    assert_eq!(parsed.kind, DlcType::Depot);
    assert!(!parsed.in_applist);
}

#[test]
fn released_dlc_without_depots_depends_on_parent_dlcappid() {
    let dlc = json!({ "common": { "name": "Bonus", "releasestate": "released" } });
    let parent = json!({ "depots": { "9": { "dlcappid": "200" } } });
    assert_eq!(
        ParsedDlc::parse(200, &dlc, &parent, &[]).kind,
        DlcType::Depot
    );
    assert_eq!(
        ParsedDlc::parse(300, &dlc, &parent, &[]).kind,
        DlcType::NotDepot
    );
}

#[test]
fn numeric_dlcappid_does_not_match_like_python() {
    let dlc = json!({ "common": { "name": "Bonus", "releasestate": "released" } });
    let parent = json!({ "depots": { "9": { "dlcappid": 200 } } });
    assert_eq!(
        ParsedDlc::parse(200, &dlc, &parent, &[]).kind,
        DlcType::NotDepot
    );
}

#[test]
fn unreleased_dlc_is_unreleased_even_with_depots() {
    let dlc = json!({
        "common": { "name": "Soon", "releasestate": "prerelease" },
        "depots": { "1001": {} }
    });
    let parent = json!({ "depots": { "9": { "dlcappid": "200" } } });
    let parsed = ParsedDlc::parse(200, &dlc, &parent, &[200, 300]);
    assert_eq!(parsed.kind, DlcType::Unreleased);
    assert!(parsed.in_applist);
}

#[test]
fn missing_fields_default_gracefully() {
    let parsed = ParsedDlc::parse(200, &json!({}), &json!({}), &[]);
    assert_eq!(parsed.name, "");
    assert_eq!(parsed.release_state, "");
    assert_eq!(parsed.kind, DlcType::Unreleased);
    assert!(!parsed.in_applist);
}

#[test]
fn compute_depotless_set_keeps_only_released_dlcs_without_depots() {
    let provider = FakeProvider::new(&[
        (730, parent_with_dlc_list("200, 300, 400, garbage")),
        (
            200,
            json!({ "common": { "name": "No depot", "releasestate": "released" } }),
        ),
        (
            300,
            json!({
                "common": { "name": "Has depot", "releasestate": "released" },
                "depots": { "1001": {} }
            }),
        ),
        (
            400,
            json!({ "common": { "name": "Soon", "releasestate": "prerelease" } }),
        ),
    ]);
    assert_eq!(compute_depotless_set(&provider, 730), BTreeSet::from([200]));
}

#[test]
fn compute_depotless_set_is_empty_when_parent_or_list_is_missing() {
    let provider = FakeProvider::new(&[
        (1, json!({})),
        (2, json!({ "extended": {} })),
        (3, json!({ "extended": { "listofdlc": "  " } })),
    ]);
    assert!(compute_depotless_set(&provider, 999).is_empty());
    assert!(compute_depotless_set(&provider, 1).is_empty());
    assert!(compute_depotless_set(&provider, 2).is_empty());
    assert!(compute_depotless_set(&provider, 3).is_empty());
}

#[test]
fn append_depotless_dlcs_appends_only_missing_ids() {
    let tmp = TempDir::new("dlc-append");
    let lua = tmp.path().join("730.lua");
    fs::write(&lua, "addappid(730)\naddappid(300)\n").unwrap();
    let provider = FakeProvider::new(&[
        (730, parent_with_dlc_list("200,300")),
        (
            200,
            json!({ "common": { "name": "No depot", "releasestate": "released" } }),
        ),
        (
            300,
            json!({ "common": { "name": "Has depot", "releasestate": "released" }, "depots": { "1001": {} } }),
        ),
    ]);
    assert_eq!(append_depotless_dlcs(&lua, 730, &provider), 1);
    assert_eq!(
        fs::read_to_string(&lua).unwrap(),
        "addappid(730)\naddappid(300)\naddappid(200)\n"
    );
    assert_eq!(append_depotless_dlcs(&lua, 730, &provider), 0);
    assert_eq!(
        append_depotless_dlcs(&tmp.path().join("absent.lua"), 730, &provider),
        0
    );
}

#[test]
fn classify_dlcs_lists_parent_order_skips_missing_and_marks_applist() {
    let provider = FakeProvider::new(&[
        (730, parent_with_dlc_list("300, missing, 200")),
        (
            200,
            json!({ "common": { "name": "No depot", "releasestate": "released" } }),
        ),
        (
            300,
            json!({
                "common": { "name": "Has depot", "releasestate": "released" },
                "depots": { "1001": {} }
            }),
        ),
    ]);
    let dlcs = classify_dlcs(&provider, 730, &[200]);
    assert_eq!(dlcs.len(), 2);
    assert_eq!(dlcs[0].id, 300);
    assert_eq!(dlcs[0].kind, DlcType::Depot);
    assert!(!dlcs[0].in_applist);
    assert_eq!(dlcs[1].id, 200);
    assert_eq!(dlcs[1].kind, DlcType::NotDepot);
    assert!(dlcs[1].in_applist);
    assert!(classify_dlcs(&provider, 999, &[]).is_empty());
}
