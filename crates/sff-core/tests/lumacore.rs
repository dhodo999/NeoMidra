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

//! Tests for LumaCore injection helpers and status banner
//! (`sff/app_injector/lumacore.py`, `sff/lumacore/auto_setup.py`,
//! `sff/lumacore/status_banner.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::{FakeHttp, TempDir};
use serde_json::json;
use sff_core::lumacore::{
    BannerState, LUMACORE_RELEASE_API, add_ids, check_latest, compose_status, evaluate_status,
    get_local_ids, parse_latest_release, remove_ids, stplug_in, validate_status,
};

#[test]
fn stplug_in_local_ids_and_add_ids() {
    let tmp = TempDir::new("lc-ids");
    let steam = tmp.path().join("steam");
    assert_eq!(stplug_in(&steam), steam.join("config/stplug-in"));
    assert!(get_local_ids(&steam).is_empty());
    fs::create_dir_all(stplug_in(&steam)).unwrap();
    fs::write(stplug_in(&steam).join("730.lua"), "addappid(730)\n").unwrap();
    fs::write(stplug_in(&steam).join("notanumber.lua"), "").unwrap();
    fs::write(stplug_in(&steam).join("readme.txt"), "").unwrap();
    let ids: Vec<i64> = get_local_ids(&steam).into_iter().collect();
    assert_eq!(ids, vec![730]);

    assert_eq!(add_ids(&steam, &[730, 440, 440]), 1);
    assert_eq!(
        fs::read_to_string(stplug_in(&steam).join("440.lua")).unwrap(),
        "addappid(440)\n"
    );
    assert_eq!(
        fs::read_to_string(stplug_in(&steam).join("730.lua")).unwrap(),
        "addappid(730)\n"
    );
    let ids: Vec<i64> = get_local_ids(&steam).into_iter().collect();
    assert_eq!(ids, vec![440, 730]);
    assert_eq!(add_ids(&steam, &[440]), 0);
    let fresh = tmp.path().join("fresh");
    assert_eq!(add_ids(&fresh, &[10]), 1);

    assert_eq!(remove_ids(&steam, &[730, 999]), 1);
    assert!(!stplug_in(&steam).join("730.lua").exists());
    assert!(stplug_in(&steam).join("notanumber.lua").exists());
    assert_eq!(add_ids(&steam, &[730]), 1);
    assert_eq!(remove_ids(&fresh, &[10]), 1);
    assert_eq!(remove_ids(&fresh, &[10]), 0);
}

#[test]
fn parse_latest_release_tag_and_assets() {
    let ok = json!({
        "tag_name": " V12 ",
        "assets": [
            {"name": "README.md", "browser_download_url": "https://x/readme"},
            {"name": "Release.ZIP", "browser_download_url": "https://x/release.zip"}
        ]
    });
    let release = parse_latest_release(&ok).unwrap();
    assert_eq!(release.latest, "V12");
    assert_eq!(release.asset_url, "https://x/release.zip");

    let rar_prefers = json!({
        "tag_name": "V7",
        "assets": [
            {"name": "extra.zip", "browser_download_url": "https://x/extra.zip"},
            {"name": "release.rar", "browser_download_url": "https://x/release.rar"}
        ]
    });
    let release = parse_latest_release(&rar_prefers).unwrap();
    assert_eq!(release.asset_url, "https://x/release.rar");

    let zip_fallback = json!({
        "tag_name": "V8",
        "assets": [
            {"name": "readme.md", "browser_download_url": "https://x/readme"},
            {"name": "bundle.zip", "browser_download_url": "https://x/bundle.zip"}
        ]
    });
    assert_eq!(
        parse_latest_release(&zip_fallback).unwrap().asset_url,
        "https://x/bundle.zip"
    );

    let no_asset = json!({"tag_name": "V8", "assets": []});
    assert_eq!(parse_latest_release(&no_asset).unwrap().asset_url, "");

    assert_eq!(
        parse_latest_release(&json!({"tag_name": "v1"})),
        Err("unexpected tag format".to_string())
    );
    assert_eq!(
        parse_latest_release(&json!({"tag_name": "V1.2"})),
        Err("unexpected tag format".to_string())
    );
    assert_eq!(
        parse_latest_release(&json!({})),
        Err("unexpected tag format".to_string())
    );
}

#[test]
fn check_latest_outcomes() {
    let tmp = TempDir::new("lc-check");
    let steam = tmp.path().join("steam");
    let http = FakeHttp::new().route(
        LUMACORE_RELEASE_API,
        200,
        json!({"tag_name": "V3", "assets": [{"name": "release.zip",
               "browser_download_url": "https://x/r.zip"}]})
        .to_string(),
    );
    let (installed, latest, error) = check_latest(&http, &steam, "V2");
    assert_eq!(installed, "V2");
    assert_eq!(latest, "V3");
    assert_eq!(error, "");
    let request = &http.requests()[0];
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Accept" && v == "application/vnd.github+json")
    );

    let bad_tag = FakeHttp::new().route(
        LUMACORE_RELEASE_API,
        200,
        json!({"tag_name": "x"}).to_string(),
    );
    assert_eq!(
        check_latest(&bad_tag, &steam, "V2"),
        (
            "V2".to_string(),
            String::new(),
            "unexpected tag format".to_string()
        )
    );
    let failing = FakeHttp::new().route(LUMACORE_RELEASE_API, 500, "nope");
    let (installed, latest, error) = check_latest(&failing, &steam, "V2");
    assert_eq!(installed, "V2");
    assert_eq!(latest, "unknown");
    assert!(error.starts_with("HTTP status 500"));
    let offline = FakeHttp::new();
    let (_, latest, error) = check_latest(&offline, &steam, "");
    assert_eq!(latest, "unknown");
    assert!(error.starts_with("http request failed:"));
}

fn valid_status() -> serde_json::Value {
    json!({
        "build_id": "16200000",
        "toml_found": {"steamclient": false, "steamui": false},
        "hooks_installed": 0,
        "hooks_missed": 2,
        "steamclient_sha": "abcdef1234567890",
        "steamui_sha": "9876543210fedcba",
        "diagnostic_reason": "pattern-missing-no-cache",
        "pattern_status": {
            "steamclient": {"source": "none"},
            "steamui": {"source": "cache"}
        }
    })
}

#[test]
fn status_validation_rules() {
    let payload = valid_status();
    assert!(validate_status(&payload));
    let ok_true = json!({
        "build_id": "1",
        "toml_found": {"steamclient": true, "steamui": true, "extra": false},
        "hooks_installed": 3,
        "hooks_missed": 0,
        "steamclient_sha": "",
        "steamui_sha": ""
    });
    assert!(validate_status(&ok_true));
    assert!(!validate_status(&json!([])));
    for missing in [
        "build_id",
        "toml_found",
        "hooks_installed",
        "hooks_missed",
        "steamclient_sha",
        "steamui_sha",
    ] {
        let mut copy = valid_status();
        copy.as_object_mut().unwrap().remove(missing);
        assert!(
            !validate_status(&copy),
            "expected missing {missing} to fail"
        );
    }
    let mut bad_toml = valid_status();
    bad_toml["toml_found"] = json!("nope");
    assert!(!validate_status(&bad_toml));
    let mut missing_toml_key = valid_status();
    missing_toml_key["toml_found"] = json!({"steamclient": false});
    assert!(!validate_status(&missing_toml_key));
    let mut bad_toml_value = valid_status();
    bad_toml_value["toml_found"] = json!({"steamclient": false, "steamui": "yes"});
    assert!(!validate_status(&bad_toml_value));
    let mut bad_hooks = valid_status();
    bad_hooks["hooks_installed"] = json!("0");
    assert!(!validate_status(&bad_hooks));
    let mut bad_sha = valid_status();
    bad_sha["steamclient_sha"] = json!(5);
    assert!(!validate_status(&bad_sha));
}

#[test]
fn status_compose_and_evaluate() {
    let payload = valid_status();
    assert_eq!(
        compose_status(&payload),
        "Steam build 16200000 | steamclient: abcdef123456 | steamui: 9876543210fe | No cached LumaCore support data for this Steam build. Start Steam once with internet, downgrade Steam if possible, or report this build."
    );
    assert_eq!(
        evaluate_status(&payload),
        Some(BannerState::Unavailable(
            "Steam build 16200000 | steamclient: abcdef123456 | steamui: 9876543210fe | No cached LumaCore support data for this Steam build. Start Steam once with internet, downgrade Steam if possible, or report this build."
                .to_string()
        ))
    );

    let mut loading = valid_status();
    loading["diagnostic_reason"] = json!("");
    loading["pattern_status"] =
        json!({"steamclient": {"source": "cache"}, "steamui": {"source": "cache"}});
    assert_eq!(
        compose_status(&loading),
        "Steam build 16200000 | steamclient: abcdef123456 | steamui: 9876543210fe | LumaCore support data is still loading. Restart Steam after the fetch finishes, or report this build if it keeps happening."
    );

    let mut source_missing = loading.clone();
    source_missing["pattern_status"] = json!({"steamclient": {"source": "cache"}});
    assert!(compose_status(&source_missing).contains("No cached LumaCore support data"));

    let mut bad_status_shape = loading.clone();
    bad_status_shape["pattern_status"] =
        json!({"steamclient": "junk", "steamui": {"source": "cache"}});
    assert!(compose_status(&bad_status_shape).contains("LumaCore support data is still loading"));
    let mut missing_module = loading.clone();
    missing_module["pattern_status"] = json!({"steamclient": {"source": "cache"}});
    assert!(compose_status(&missing_module).contains("No cached LumaCore support data"));

    let ready = json!({
        "build_id": "1",
        "toml_found": {"steamclient": true, "steamui": true},
        "hooks_installed": 0,
        "hooks_missed": 0,
        "steamclient_sha": "abc",
        "steamui_sha": "def"
    });
    assert_eq!(evaluate_status(&ready), Some(BannerState::Cleared));
    assert_eq!(evaluate_status(&json!({"build_id": "1"})), None);

    let minimal = json!({
        "build_id": "99",
        "toml_found": {"steamclient": false, "steamui": false},
        "hooks_installed": 0,
        "hooks_missed": 0,
        "steamclient_sha": "",
        "steamui_sha": ""
    });
    assert_eq!(
        compose_status(&minimal),
        "Steam build 99 | LumaCore support data is still loading. Restart Steam after the fetch finishes, or report this build if it keeps happening."
    );
    assert_eq!(
        compose_status(&json!({})),
        "Steam build ? | LumaCore support data is still loading. Restart Steam after the fetch finishes, or report this build if it keeps happening."
    );
}
