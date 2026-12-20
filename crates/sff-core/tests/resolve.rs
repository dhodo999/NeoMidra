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

//! Integration tests for manifest GID resolution strategies.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::{Value, json};
use sff_core::resolve::{
    AppInfoProvider, ManifestContext, ResolvedManifest, dlc_ids, resolve_manifest_id,
    resolve_manifest_id_with,
};

#[derive(Default)]
struct FakeProvider {
    single: HashMap<u64, Value>,
    batch: HashMap<u64, Value>,
    batch_calls: RefCell<Vec<Vec<u64>>>,
    single_calls: RefCell<Vec<u64>>,
}

impl AppInfoProvider for FakeProvider {
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value> {
        self.batch_calls.borrow_mut().push(app_ids.to_vec());
        app_ids
            .iter()
            .filter_map(|id| self.batch.get(id).map(|value| (*id, value.clone())))
            .collect()
    }

    fn app_info(&self, app_id: u64) -> Option<Value> {
        self.single_calls.borrow_mut().push(app_id);
        self.single.get(&app_id).cloned()
    }
}

fn app_data_with_public_gid(depot: &str, gid: &str) -> Value {
    json!({
        "depots": {
            depot: {
                "manifests": {
                    "public": { "gid": gid }
                }
            }
        }
    })
}

#[test]
fn standard_strategy_reads_public_gid_from_appinfo() {
    let provider = FakeProvider::default();
    let app_data = app_data_with_public_gid("731", "123456789");
    let ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: None,
    };
    let resolved = resolve_manifest_id(&ctx, 731);
    assert_eq!(
        resolved,
        ResolvedManifest {
            manifest_id: "123456789".to_string(),
            strategy: "Steam appinfo",
        }
    );
    assert!(provider.batch_calls.borrow().is_empty());
    assert!(provider.single_calls.borrow().is_empty());
}

#[test]
fn numeric_gid_is_stringified() {
    let provider = FakeProvider::default();
    let app_data = json!({
        "depots": { "731": { "manifests": { "public": { "gid": 123 } } } }
    });
    let ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: None,
    };
    assert_eq!(resolve_manifest_id(&ctx, 731).manifest_id, "123");
}

#[test]
fn shared_depot_strategy_follows_depotfromapp() {
    let mut provider = FakeProvider::default();
    provider
        .single
        .insert(228_980, app_data_with_public_gid("731", "999"));
    let app_data = json!({
        "depots": { "731": { "depotfromapp": "228980" } }
    });
    let ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: None,
    };
    let resolved = resolve_manifest_id(&ctx, 731);
    assert_eq!(resolved.manifest_id, "999");
    assert_eq!(resolved.strategy, "Shared app depot");
    assert_eq!(*provider.single_calls.borrow(), vec![228_980]);
}

#[test]
fn dlc_strategy_scans_dlc_appinfo() {
    let mut provider = FakeProvider::default();
    provider
        .batch
        .insert(1_002, app_data_with_public_gid("731", "555"));
    let app_data = json!({
        "depots": {},
        "extended": { "listofdlc": "1001, 1002" }
    });
    let ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: None,
    };
    let resolved = resolve_manifest_id(&ctx, 731);
    assert_eq!(resolved.manifest_id, "555");
    assert_eq!(resolved.strategy, "DLC depot appinfo");
    assert_eq!(*provider.batch_calls.borrow(), vec![vec![1_001, 1_002]]);
}

#[test]
fn manual_strategy_uses_the_prompt_callback() {
    let provider = FakeProvider::default();
    let app_data = json!({ "depots": {} });
    let asked = RefCell::new(Vec::new());
    let prompt = |depot: u64| {
        asked.borrow_mut().push(depot);
        "777".to_string()
    };
    let ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: Some(&prompt),
    };
    let resolved = resolve_manifest_id(&ctx, 731);
    assert_eq!(resolved.manifest_id, "777");
    assert_eq!(resolved.strategy, "Typed manifest GID");
    assert_eq!(*asked.borrow(), vec![731]);
}

#[test]
fn manual_strategy_skips_without_prompt_and_for_the_base_app() {
    let provider = FakeProvider::default();
    let app_data = json!({ "depots": {} });

    let gui_ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: None,
    };
    let resolved = resolve_manifest_id(&gui_ctx, 731);
    assert_eq!(resolved.manifest_id, "");
    assert_eq!(resolved.strategy, "Typed manifest GID");

    let asked = RefCell::new(0u32);
    let prompt = |_depot: u64| {
        *asked.borrow_mut() += 1;
        "777".to_string()
    };
    let base_ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: Some(&prompt),
    };
    let resolved = resolve_manifest_id(&base_ctx, 730);
    assert_eq!(resolved.manifest_id, "");
    assert_eq!(*asked.borrow(), 0);
}

#[test]
fn dlc_ids_parses_listofdlc_and_skips_garbage() {
    let app_data = json!({ "extended": { "listofdlc": "1001, 1002,,oops, 1003" } });
    assert_eq!(dlc_ids(&app_data), vec![1_001, 1_002, 1_003]);
    assert!(dlc_ids(&json!({})).is_empty());
    assert!(dlc_ids(&json!({ "extended": { "listofdlc": "" } })).is_empty());
}

#[test]
fn dlc_strategy_is_skipped_when_there_are_no_dlc_ids() {
    let provider = FakeProvider::default();
    let app_data = json!({ "depots": {}, "extended": { "listofdlc": "" } });
    let ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: None,
    };
    assert_eq!(resolve_manifest_id(&ctx, 731).manifest_id, "");
    assert!(provider.batch_calls.borrow().is_empty());
}

#[test]
fn local_strategy_runs_after_appinfo_and_dlc_and_before_manual() {
    let provider = FakeProvider::default();
    let app_data = json!({ "depots": {} });
    let ctx = ManifestContext {
        app_id: 730,
        app_data: &app_data,
        provider: &provider,
        auto: true,
        prompt: Some(&|_| "typed-gid".to_string()),
    };
    let local = |_depot: u64| Some("local-gid".to_string());
    let resolved = resolve_manifest_id_with(&ctx, 731, Some(&local));
    assert_eq!(resolved.manifest_id, "local-gid");
    assert_eq!(resolved.strategy, "Local manifest file");

    // Appinfo wins over the local file.
    let app_with_gid = app_data_with_public_gid("731", "999");
    let ctx = ManifestContext {
        app_id: 730,
        app_data: &app_with_gid,
        provider: &provider,
        auto: true,
        prompt: Some(&|_| "typed-gid".to_string()),
    };
    assert_eq!(
        resolve_manifest_id_with(&ctx, 731, Some(&local)).strategy,
        "Steam appinfo"
    );

    // Without a local hit the manual prompt still answers.
    let none = |_depot: u64| None;
    assert_eq!(
        resolve_manifest_id_with(&ctx, 732, Some(&none)).manifest_id,
        "typed-gid"
    );
    assert_eq!(resolve_manifest_id(&ctx, 732).manifest_id, "typed-gid");
}
