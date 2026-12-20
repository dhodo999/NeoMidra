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

//! Tests for SLSsteam config.yaml editing (`sff/linux/yaml_config.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::yaml_config::{
    DEFAULT_FAKE_APPID, add_additional_app, add_app_token, add_dlc_data, add_fake_app_id,
    add_manifest_id, ensure_slssteam_api_enabled, fix_slssteam_config_indentation, get_app_tokens,
    get_fake_app_ids, get_fake_appid, get_manifest_ids, get_user_config_path, is_additional_app,
    remove_additional_app, remove_fake_app_id, remove_manifest_id, update_yaml_boolean_value,
};

fn read(path: &std::path::Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn config(tmp: &TempDir, name: &str, content: &str) -> std::path::PathBuf {
    let path = tmp.path().join(name);
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn config_path_and_init_template_and_additional_apps() {
    let tmp = TempDir::new("yc-init");
    let home = tmp.path().join("home");
    let xdg = tmp.path().join("xdg");
    assert_eq!(
        get_user_config_path(&home, Some(&xdg)),
        xdg.join("SLSsteam").join("config.yaml")
    );
    assert_eq!(
        get_user_config_path(&home, Some(std::path::Path::new("rel"))),
        home.join(".config/SLSsteam/config.yaml")
    );
    assert_eq!(
        get_user_config_path(&home, None),
        home.join(".config/SLSsteam/config.yaml")
    );

    let path = tmp.path().join("nested").join("config.yaml");
    assert!(add_additional_app(&path, "730", "My Game"));
    let created = read(&path);
    assert!(created.starts_with(
        "DisableFamilyShareLock: yes\nUseWhitelist: no\nAppIds:\nAdditionalApps:\n  - 730   # My Game\nDlcData:\n"
    ));
    assert!(created.ends_with("ExtendedLogging: no\n"));
    assert!(created.contains("FakeName: \"\"\n"));
    assert!(created.contains("API: no\n"));
    assert!(!tmp.path().join("nested").join("config.bak").exists());

    // Adding a second app reads, backs up and inserts before the next section.
    assert!(add_additional_app(&path, "570", ""));
    let updated = read(&path);
    assert!(updated.contains("AdditionalApps:\n  - 730   # My Game\n  - 570\nDlcData:\n"));
    assert_eq!(read(&tmp.path().join("nested").join("config.bak")), created);
    assert!(is_additional_app(&path, "730"));
    assert!(is_additional_app(&path, "570"));
    assert!(!is_additional_app(&path, "999"));
    assert!(!add_additional_app(&path, "570", "Dup"));

    // Missing header appends a new AdditionalApps block.
    let no_header = config(&tmp, "noheader.yaml", "FakeName: \"\"\n");
    assert!(add_additional_app(&no_header, "999", ""));
    assert_eq!(
        read(&no_header),
        "FakeName: \"\"\n\nAdditionalApps:\n  - 999\n"
    );
    assert_eq!(read(&tmp.path().join("noheader.bak")), "FakeName: \"\"\n");

    // Missing required fields are patched when the app already exists.
    let legacy = config(&tmp, "legacy.yaml", "AdditionalApps:\n  - 1\n");
    assert!(!add_additional_app(&legacy, "1", ""));
    let patched = read(&legacy);
    assert!(patched.contains("FakeName: \"\"\n"));
    assert!(patched.contains("ExtendedLogging: no\n"));
    // Section-scoped lookup prefers AdditionalApps content.
    assert!(is_additional_app(&legacy, "1"));
    assert!(remove_additional_app(&legacy, "1"));
    assert!(!is_additional_app(&legacy, "1"));
    assert!(!remove_additional_app(&legacy, "1"));
}

#[test]
fn indentation_fix_aligns_apps_tokens_and_manifests() {
    let tmp = TempDir::new("yc-indent");
    let content = "AdditionalApps:\n- 10\n    - 20   # comment\nFakeOffline:\nAppTokens:\n    123: abc\n   456:def\nOther:\nManifestIds:\n   100: 500\nTail:\n";
    let path = config(&tmp, "config.yaml", content);
    assert!(fix_slssteam_config_indentation(&path));
    let fixed = read(&path);
    assert!(
        fixed.contains("AdditionalApps:\n  - 10\n  - 20   # comment\nFakeOffline:\n"),
        "{fixed:?}"
    );
    assert!(fixed.contains("AppTokens:\n  123: abc\n  456:def\nOther:\n"));
    assert!(fixed.contains("ManifestIds:\n  100: 500\nTail:\n"));
    assert!(!tmp.path().join("config.bak").exists());
    assert!(!fix_slssteam_config_indentation(&path));
    let missing = tmp.path().join("missing.yaml");
    assert!(!fix_slssteam_config_indentation(&missing));
}

#[test]
fn boolean_updates_preserve_formatting_and_backup() {
    let tmp = TempDir::new("yc-bool");
    let original = "API: no\nUseWhitelist: yes\n";
    let path = config(&tmp, "config.yaml", original);
    assert!(update_yaml_boolean_value(&path, "API", true));
    assert_eq!(read(&path), "API: yes\nUseWhitelist: yes\n");
    assert_eq!(read(&tmp.path().join("config.bak")), original);
    assert!(!update_yaml_boolean_value(&path, "API", true));
    assert!(update_yaml_boolean_value(&path, "API", false));
    assert_eq!(read(&path), "API: no\nUseWhitelist: yes\n");
    assert!(!update_yaml_boolean_value(&path, "Missing", true));
    let indented = config(&tmp, "indented.yaml", "  API: false\n");
    assert!(update_yaml_boolean_value(&indented, "API", true));
    assert_eq!(read(&indented), "  API: yes\n");
    let ensure = config(&tmp, "ensure.yaml", "API: no\n");
    assert!(ensure_slssteam_api_enabled(&ensure));
    assert_eq!(read(&ensure), "API: yes\n");
    assert!(!ensure_slssteam_api_enabled(&ensure));
}

#[test]
fn app_tokens_add_update_and_read() {
    let tmp = TempDir::new("yc-tokens");
    let no_section = config(&tmp, "nosection.yaml", "UseWhitelist: no\n");
    assert!(add_app_token(&no_section, "730", "abc"));
    assert_eq!(
        read(&no_section),
        "UseWhitelist: no\nAppTokens:\n  730: abc\n"
    );

    let empty_header = config(&tmp, "empty.yaml", "AppTokens:\nFakeOffline:\n");
    assert!(add_app_token(&empty_header, "730", "abc"));
    assert_eq!(
        read(&empty_header),
        "AppTokens:\n  730: abc\nFakeOffline:\n"
    );

    let path = config(
        &tmp,
        "config.yaml",
        "AppTokens:\n  730: abc\nFakeOffline:\n  999: ignore\n",
    );
    assert!(add_app_token(&path, "570", "def"));
    assert_eq!(
        read(&path),
        "AppTokens:\n  730: abc\n  570: def\nFakeOffline:\n  999: ignore\n"
    );
    assert!(!add_app_token(&path, "730", "abc"));
    assert!(add_app_token(&path, "730", "newtoken"));
    assert_eq!(
        read(&path),
        "AppTokens:\n  730: newtoken\n  570: def\nFakeOffline:\n  999: ignore\n"
    );
    let tokens = get_app_tokens(&path);
    assert_eq!(tokens.len(), 2);
    assert_eq!(tokens.get("730").map(String::as_str), Some("newtoken"));
    assert_eq!(tokens.get("570").map(String::as_str), Some("def"));
    // Missing or unreadable files yield an empty map.
    assert!(get_app_tokens(&tmp.path().join("missing.yaml")).is_empty());
    // Misaligned existing token is fixed before updating.
    let misaligned = config(&tmp, "mis.yaml", "AppTokens:\n      730: old\nTail:\n");
    assert!(add_app_token(&misaligned, "730", "next"));
    assert_eq!(read(&misaligned), "AppTokens:\n  730: next\nTail:\n");
}

#[test]
fn manifest_ids_add_update_remove_and_read_bounded() {
    let tmp = TempDir::new("yc-manifest");
    let no_section = config(&tmp, "nosection.yaml", "FakeOffline:\n");
    assert!(add_manifest_id(&no_section, "100", "500"));
    let content = read(&no_section);
    assert!(content.contains("#Override Depot manifest IDs\n"));
    assert!(content.ends_with("ManifestIds:\n  100: 500\n"));

    let empty_header = config(&tmp, "empty.yaml", "ManifestIds:\nFakeOffline:\n");
    assert!(add_manifest_id(&empty_header, "100", "500"));
    assert_eq!(
        read(&empty_header),
        "ManifestIds:\n  100: 500\nFakeOffline:\n"
    );

    let path = config(
        &tmp,
        "config.yaml",
        "ManifestIds:\n  100: 500\n\n# keep comment\nOther:\n  999: 888\n",
    );
    assert!(add_manifest_id(&path, "200", "600"));
    assert!(read(&path).starts_with(
        "ManifestIds:\n  100: 500\n  200: 600\n\n# keep comment\nOther:\n  999: 888\n"
    ));
    assert!(!add_manifest_id(&path, "100", "500"));
    assert!(add_manifest_id(&path, "100", "501"));
    assert!(read(&path).contains("  100: 501\n"));
    let ids = get_manifest_ids(&path);
    assert_eq!(ids.len(), 2);
    assert_eq!(ids.get("100").map(String::as_str), Some("501"));
    assert_eq!(ids.get("200").map(String::as_str), Some("600"));
    assert!(!ids.contains_key("999"));
    assert!(remove_manifest_id(&path, "100"));
    assert!(!read(&path).contains("  100: 501"));
    assert!(!remove_manifest_id(&path, "100"));
    assert!(get_manifest_ids(&tmp.path().join("missing.yaml")).is_empty());
}

#[test]
fn dlc_data_creates_and_inserts_under_parents() {
    let tmp = TempDir::new("yc-dlc");
    let no_section = config(&tmp, "nosection.yaml", "FakeOffline:\n");
    assert!(add_dlc_data(&no_section, "730", "731", "DLC Name"));
    assert_eq!(
        read(&no_section),
        "FakeOffline:\n\nDlcData:\n  730:\n    731: \"DLC Name\"\n"
    );

    let empty_header = config(&tmp, "empty.yaml", "DlcData:\nFakeOffline:\n");
    assert!(add_dlc_data(&empty_header, "730", "731", ""));
    assert_eq!(
        read(&empty_header),
        "DlcData:\n  730:\n    731: \"\"\nFakeOffline:\n"
    );

    let path = config(
        &tmp,
        "config.yaml",
        "DlcData:\n  730:\n    731: \"DLC\"\n  740:\n    741: \"B\"\nFakeOffline:\nTail:\n",
    );
    assert!(!add_dlc_data(&path, "730", "731", "dup"));
    assert!(add_dlc_data(&path, "730", "732", "Second"));
    assert!(read(&path).contains(
        "DlcData:\n  730:\n    731: \"DLC\"\n    732: \"Second\"\n  740:\n    741: \"B\"\nFakeOffline:\n"
    ));
    assert!(add_dlc_data(&path, "740", "742", "Third"));
    let text = read(&path);
    let pos_742 = text.find("    742: \"Third\"").unwrap();
    let pos_fake = text.find("FakeOffline:").unwrap();
    assert!(pos_742 < pos_fake);
    assert!(add_dlc_data(&path, "999", "1000", "New Parent"));
    let text = read(&path);
    let pos_new = text.find("  999:\n    1000: \"New Parent\"").unwrap();
    assert!(pos_new < text.find("FakeOffline:").unwrap());
    // Missing config file.
    assert!(!add_dlc_data(
        &tmp.path().join("missing.yaml"),
        "730",
        "731",
        ""
    ));
}

#[test]
fn fake_app_ids_add_read_remove_bounded() {
    let tmp = TempDir::new("yc-fake");
    assert_eq!(DEFAULT_FAKE_APPID, "480");
    let missing = tmp.path().join("new.yaml");
    assert!(add_fake_app_id(&missing, "730", "CS2", ""));
    assert_eq!(
        read(&missing),
        "FakeAppIds:\n  730: 480  # CS2 -> Spacewar\n"
    );
    assert_eq!(get_fake_appid(&missing, "730").as_deref(), Some("480"));
    assert!(get_fake_app_ids(&missing, "").contains("730"));
    assert!(get_fake_app_ids(&missing, "999").is_empty());

    let path = config(
        &tmp,
        "config.yaml",
        "FakeAppIds:\n  730: 480  # CS2 -> Spacewar\nFakeOffline:\n  999: 480\n",
    );
    assert!(add_fake_app_id(&path, "570", "Dota", ""));
    assert!(read(&path).starts_with(
        "FakeAppIds:\n  730: 480  # CS2 -> Spacewar\n  570: 480  # Dota -> Spacewar\nFakeOffline:\n"
    ));
    assert!(!add_fake_app_id(&path, "570", "Dota", ""));
    assert!(add_fake_app_id(&path, "900", "X", "1234"));
    assert!(read(&path).contains("  900: 1234  # X -> SLSonline\n"));
    assert_eq!(get_fake_appid(&path, "900").as_deref(), Some("1234"));
    assert!(get_fake_app_ids(&path, "1234").contains("900"));
    assert!(!get_fake_app_ids(&path, "").contains("900"));
    assert!(get_fake_app_ids(&path, "").contains("730"));
    assert!(!get_fake_app_ids(&path, "").contains("999"));
    assert_eq!(get_fake_appid(&path, "999"), None);
    // Adding without a section appends a new block.
    let no_section = config(&tmp, "nosection.yaml", "UseWhitelist: no\n");
    assert!(add_fake_app_id(&no_section, "10", "Game", ""));
    assert_eq!(
        read(&no_section),
        "UseWhitelist: no\n\nFakeAppIds:\n  10: 480  # Game -> Spacewar\n"
    );
    // Removal respects the fake id and comments.
    assert!(!remove_fake_app_id(&path, "730", "1234"));
    assert!(remove_fake_app_id(&path, "730", ""));
    assert!(!read(&path).contains("730: 480"));
    assert!(remove_fake_app_id(&path, "900", "1234"));
    assert_eq!(get_fake_appid(&path, "900"), None);
    assert!(!remove_fake_app_id(&path, "900", "1234"));
}
