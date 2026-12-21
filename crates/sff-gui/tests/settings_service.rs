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

//! GUI settings service integration tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sff_gui::SettingsService;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "sff-gui-settings-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn settings_service_round_trips_preferences_and_masks_secrets() {
    let tmp = TempDir::new("roundtrip");
    let service = SettingsService::new(tmp.path());

    let fields = service.list_settings().unwrap();
    assert!(fields.iter().any(|field| field.key == "steam_path"));
    let steam = fields
        .iter()
        .find(|field| field.key == "steam_path")
        .unwrap();
    assert_eq!(steam.value, "");
    assert_eq!(steam.kind, "str");

    service.set_value("steam_path", "H:/Steam").unwrap();
    service.set_value("advanced_mode", "true").unwrap();
    service.set_value("morrenus_key", "secret-key").unwrap();

    assert_eq!(service.get_value("steam_path").unwrap(), "H:/Steam");
    assert_eq!(service.get_value("advanced_mode").unwrap(), "True");
    assert_eq!(service.get_value("morrenus_key").unwrap(), "secret-key");

    let fields = service.list_settings().unwrap();
    let secret = fields
        .iter()
        .find(|field| field.key == "morrenus_key")
        .unwrap();
    assert!(secret.secret);
    assert_eq!(secret.value, "[ENCRYPTED]");
    let advanced = fields
        .iter()
        .find(|field| field.key == "advanced_mode")
        .unwrap();
    assert_eq!(advanced.value, "True");

    let reopened = SettingsService::new(tmp.path());
    assert_eq!(reopened.get_value("steam_path").unwrap(), "H:/Steam");
    assert_eq!(reopened.get_value("morrenus_key").unwrap(), "secret-key");

    let err = service.set_value("does_not_exist", "1").unwrap_err();
    assert!(err.contains("unknown setting"), "err: {err}");
    let err = service.set_value("advanced_mode", "maybe").unwrap_err();
    assert!(err.contains("invalid boolean"), "err: {err}");
}

#[test]
fn settings_service_exports_and_imports_json() {
    let tmp = TempDir::new("export");
    let service = SettingsService::new(tmp.path());
    service.set_value("steam_path", "H:/Steam").unwrap();
    service.set_value("advanced_mode", "true").unwrap();
    service.set_value("morrenus_key", "secret").unwrap();
    let export_path = tmp.path().join("export.json");
    let message = service.export_settings(&export_path, false).unwrap();
    assert!(message.contains("Exported"));
    let text = fs::read_to_string(&export_path).unwrap();
    assert!(text.contains("steam_path"));
    assert!(!text.contains("morrenus_key"));

    let target_tmp = TempDir::new("import");
    let target = SettingsService::new(target_tmp.path());
    let message = target.import_settings(&export_path).unwrap();
    assert!(message.contains("Imported"));
    assert_eq!(target.get_value("steam_path").unwrap(), "H:/Steam");
    assert_eq!(target.get_value("advanced_mode").unwrap(), "True");
    assert_eq!(target.get_value("morrenus_key").unwrap(), "");

    let bad = tmp.path().join("bad.json");
    fs::write(&bad, "{}").unwrap();
    let err = target.import_settings(&bad).unwrap_err();
    assert!(err.contains("failed to import"), "err: {err}");
}

#[test]
fn settings_service_copies_replaces_and_clears_custom_background() {
    let tmp = TempDir::new("background");
    let service = SettingsService::new(tmp.path());
    let png = tmp.path().join("source.png");
    fs::write(&png, b"png-bytes").unwrap();
    let stored = service.set_custom_background(&png).unwrap();
    let stored_path = PathBuf::from(&stored);
    assert_eq!(stored_path, tmp.path().join("webui_custom/background.png"));
    assert_eq!(fs::read(&stored_path).unwrap(), b"png-bytes");
    assert_eq!(
        service.get_value("custom_background_image").unwrap(),
        stored
    );

    let jpg = tmp.path().join("source.jpg");
    fs::write(&jpg, b"jpg-bytes").unwrap();
    let replaced = service.set_custom_background(&jpg).unwrap();
    assert_eq!(
        PathBuf::from(replaced),
        tmp.path().join("webui_custom/background.jpg")
    );
    assert!(!stored_path.exists());
    assert_eq!(
        fs::read(tmp.path().join("webui_custom/background.jpg")).unwrap(),
        b"jpg-bytes"
    );

    let bad_ext = tmp.path().join("source.gif");
    fs::write(&bad_ext, b"gif").unwrap();
    let err = service.set_custom_background(&bad_ext).unwrap_err();
    assert!(err.contains("PNG"), "err: {err}");
    let missing = tmp.path().join("missing.png");
    assert!(service.set_custom_background(&missing).is_err());

    service.clear_custom_background().unwrap();
    assert!(!tmp.path().join("webui_custom/background.jpg").exists());
    assert_eq!(service.get_value("custom_background_image").unwrap(), "");
}

#[test]
fn settings_service_detects_and_imports_legacy_data() {
    let tmp = TempDir::new("legacy-gui");
    let legacy = tmp.path().join("legacy");
    let data = tmp.path().join("data");
    fs::create_dir_all(legacy.join("saved_lua")).unwrap();
    fs::create_dir_all(legacy.join("manifests")).unwrap();
    fs::write(legacy.join("settings.bin"), b"settings").unwrap();
    fs::write(legacy.join("saved_lua").join("730.lua"), b"lua").unwrap();
    fs::write(legacy.join("manifests").join("731_1.manifest"), b"manifest").unwrap();
    let service = SettingsService::new(&data);
    let candidates = service.legacy_data_candidates_with(&[
        legacy.clone(),
        data.clone(),
        tmp.path().join("missing"),
    ]);
    assert_eq!(candidates.len(), 1);
    assert_eq!(PathBuf::from(&candidates[0].path), legacy);
    assert_eq!(candidates[0].files, 3);
    assert!(candidates[0].has_settings);
    assert_eq!(candidates[0].saved_lua, 1);
    assert_eq!(candidates[0].manifests, 1);

    let report = service.import_legacy_data(&legacy, false).unwrap();
    assert_eq!(report.imported_files, 3);
    assert!(data.join("settings.bin").is_file());
    assert!(data.join("saved_lua").join("730.lua").is_file());
    assert_eq!(
        service
            .legacy_data_candidates_with(std::slice::from_ref(&legacy))
            .len(),
        1,
        "candidate still reports the legacy root"
    );
    let again = service.import_legacy_data(&legacy, false).unwrap();
    assert_eq!(again.imported_files, 0);
    assert_eq!(again.skipped_files, 3);
    assert!(
        service
            .import_legacy_data(&tmp.path().join("missing"), false)
            .is_err()
    );
}
