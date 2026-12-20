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

//! Integration tests for the msgpack settings store.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use rmpv::Value;
use sff_core::secret_store::SecretError;
use sff_core::settings::{SETTINGS_VERSION, SettingsError, SettingsStore};

fn store_in(dir: &Path) -> SettingsStore {
    SettingsStore::new(dir.join("settings.bin"), dir.join(".sff_encryption_key"))
}

fn map_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let entries = value.as_map()?;
    entries
        .iter()
        .find(|(k, _)| k.as_str() == Some(key))
        .map(|(_, v)| v)
}

fn write_msgpack(path: &Path, value: &Value) {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, value).unwrap();
    fs::write(path, bytes).unwrap();
}

fn read_msgpack(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap();
    let mut slice: &[u8] = &bytes;
    rmpv::decode::read_value(&mut slice).unwrap()
}

fn map(entries: Vec<(&str, Value)>) -> Value {
    Value::Map(
        entries
            .into_iter()
            .map(|(k, v)| (Value::from(k), v))
            .collect(),
    )
}

#[test]
fn missing_file_loads_migrated_defaults_and_writes_them() {
    let tmp = TempDir::new("settings-new");
    let store = store_in(tmp.path());

    let loaded = store.load_all().unwrap();
    assert_eq!(
        map_get(&loaded, "_version").and_then(Value::as_str),
        Some(SETTINGS_VERSION)
    );
    assert_eq!(
        map_get(&loaded, "provider_contribute_keys").and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(
        map_get(&loaded, "provider_enrich_steam_metadata").and_then(Value::as_bool),
        Some(true)
    );

    let on_disk = read_msgpack(&tmp.path().join("settings.bin"));
    assert_eq!(on_disk, loaded);
}

#[test]
fn old_version_migrates_preserving_existing_keys() {
    let tmp = TempDir::new("settings-old");
    let path = tmp.path().join("settings.bin");
    write_msgpack(
        &path,
        &map(vec![
            ("_version", Value::from("1.0.0")),
            ("theme", Value::from("dark")),
            ("provider_contribute_keys", Value::from(false)),
        ]),
    );

    let store = store_in(tmp.path());
    let loaded = store.load_all().unwrap();
    assert_eq!(
        map_get(&loaded, "_version").and_then(Value::as_str),
        Some(SETTINGS_VERSION)
    );
    assert_eq!(
        map_get(&loaded, "theme").and_then(Value::as_str),
        Some("dark")
    );
    assert_eq!(
        map_get(&loaded, "provider_contribute_keys").and_then(Value::as_bool),
        Some(false)
    );
    assert_eq!(
        map_get(&loaded, "provider_enrich_steam_metadata").and_then(Value::as_bool),
        Some(true)
    );
    assert_eq!(read_msgpack(&path), loaded);
}

#[test]
fn current_version_does_not_rewrite_the_file() {
    let tmp = TempDir::new("settings-current");
    let path = tmp.path().join("settings.bin");
    let original = map(vec![
        ("_version", Value::from(SETTINGS_VERSION)),
        ("theme", Value::from("dark")),
    ]);
    write_msgpack(&path, &original);
    let before = fs::read(&path).unwrap();

    let store = store_in(tmp.path());
    let loaded = store.load_all().unwrap();
    assert_eq!(loaded, original);
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn set_get_clear_persist_across_instances() {
    let tmp = TempDir::new("settings-roundtrip");
    let store = store_in(tmp.path());

    store.set("advanced_mode", Value::from(true)).unwrap();
    store.set("theme", Value::from("dark")).unwrap();
    store
        .set(
            "active_unlocker_per_game",
            map(vec![("730", Value::from("smokeapi"))]),
        )
        .unwrap();

    assert_eq!(store.get("theme").unwrap(), Some(Value::from("dark")));
    assert_eq!(store.get("missing").unwrap(), None);

    let reopened = store_in(tmp.path());
    assert_eq!(
        reopened.get("advanced_mode").unwrap(),
        Some(Value::from(true))
    );
    let per_game = reopened.get("active_unlocker_per_game").unwrap().unwrap();
    assert_eq!(
        map_get(&per_game, "730").and_then(Value::as_str),
        Some("smokeapi")
    );

    assert!(reopened.clear("theme").unwrap());
    assert_eq!(reopened.get("theme").unwrap(), None);
    assert!(!reopened.clear("theme").unwrap());
    assert_eq!(store_in(tmp.path()).get("theme").unwrap(), None);
}

#[test]
fn set_rejects_unsupported_value_types() {
    let tmp = TempDir::new("settings-types");
    let store = store_in(tmp.path());
    assert!(matches!(
        store.set("bad", Value::from(42)),
        Err(SettingsError::InvalidType)
    ));
    assert_eq!(store.get("bad").unwrap(), None);
}

#[test]
fn hidden_values_are_stored_encrypted() {
    let tmp = TempDir::new("settings-hidden");
    let store = store_in(tmp.path());
    store.set_hidden("steam_web_api_key", "abc123").unwrap();

    let raw = store.get("steam_web_api_key").unwrap().unwrap();
    let bytes = raw.as_slice().unwrap();
    assert!(!bytes.is_empty());
    assert!(!bytes.windows(6).any(|window| window == b"abc123"));
    assert_eq!(
        store.get_hidden("steam_web_api_key").unwrap(),
        Some("abc123".to_string())
    );

    let reopened = store_in(tmp.path());
    assert_eq!(
        reopened.get_hidden("steam_web_api_key").unwrap(),
        Some("abc123".to_string())
    );
    assert_eq!(reopened.get_hidden("missing").unwrap(), None);
}

#[test]
fn hidden_value_fails_with_a_different_key() {
    let tmp = TempDir::new("settings-wrongkey");
    let store = store_in(tmp.path());
    store.set_hidden("steam_pass", "hunter2").unwrap();

    let other = TempDir::new("settings-otherkey");
    fs::copy(
        tmp.path().join("settings.bin"),
        other.path().join("settings.bin"),
    )
    .unwrap();
    let foreign = store_in(other.path());
    assert!(matches!(
        foreign.get_hidden("steam_pass"),
        Err(SettingsError::Secret(SecretError::Decrypt))
    ));
}

#[test]
fn get_hidden_rejects_plaintext_values() {
    let tmp = TempDir::new("settings-plain");
    let store = store_in(tmp.path());
    store.set("steam_pass", Value::from("plain")).unwrap();
    assert!(matches!(
        store.get_hidden("steam_pass"),
        Err(SettingsError::NotEncrypted)
    ));
}

#[test]
fn resolve_advanced_mode_defaults_to_false_and_repairs_strings() {
    let tmp = TempDir::new("settings-adv");
    let store = store_in(tmp.path());
    assert!(!store.resolve_advanced_mode().unwrap());
    assert_eq!(
        store.get("advanced_mode").unwrap(),
        Some(Value::from(false))
    );

    store.set("advanced_mode", Value::from(true)).unwrap();
    assert!(store.resolve_advanced_mode().unwrap());

    store.set("advanced_mode", Value::from("yes")).unwrap();
    assert!(!store.resolve_advanced_mode().unwrap());
    assert_eq!(
        store.get("advanced_mode").unwrap(),
        Some(Value::from(false))
    );
}

#[test]
fn corrupt_file_errors_and_reset_restores_defaults() {
    let tmp = TempDir::new("settings-corrupt");
    let path = tmp.path().join("settings.bin");
    fs::write(&path, b"not msgpack at all").unwrap();

    let store = store_in(tmp.path());
    assert!(matches!(store.load_all(), Err(SettingsError::Decode)));

    let reset = store.reset().unwrap();
    assert_eq!(
        map_get(&reset, "_version").and_then(Value::as_str),
        Some(SETTINGS_VERSION)
    );
    assert_eq!(read_msgpack(&path), reset);
    assert_eq!(store.load_all().unwrap(), reset);
}

#[test]
fn non_map_documents_are_rejected_as_corrupt() {
    let tmp = TempDir::new("settings-nonmap");
    let path = tmp.path().join("settings.bin");
    write_msgpack(&path, &Value::from("scalar"));
    let store = store_in(tmp.path());
    assert!(matches!(store.load_all(), Err(SettingsError::Decode)));
}

fn write_json(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn export_writes_versioned_json_and_skips_secrets_by_default() {
    let tmp = TempDir::new("export-basic");
    let store = store_in(tmp.path());
    store.set("theme", Value::from("dark")).unwrap();
    store.set("advanced_mode", Value::from(true)).unwrap();
    store.set_hidden("steam_pass", "hunter2").unwrap();
    store.set("not_a_real_setting", Value::from("x")).unwrap();

    let out = tmp.path().join("export.json");
    let report = store.export_settings(&out, false).unwrap();
    // theme + advanced_mode + the two provider flags written by migration.
    assert_eq!(report.exported, 4);

    let json = read_json(&out);
    assert_eq!(json["version"], SETTINGS_VERSION);
    assert_eq!(json["settings"]["theme"], "dark");
    assert_eq!(json["settings"]["advanced_mode"], true);
    assert!(json["settings"].get("steam_pass").is_none());
    assert!(json["settings"].get("not_a_real_setting").is_none());
}

#[test]
fn export_with_sensitive_round_trips_through_import() {
    let tmp = TempDir::new("export-sensitive");
    let store = store_in(tmp.path());
    store.set("theme", Value::from("dark")).unwrap();
    store.set_hidden("steam_pass", "hunter2").unwrap();
    store
        .set(
            "active_unlocker_per_game",
            map(vec![("730", Value::from("smokeapi"))]),
        )
        .unwrap();

    let out = tmp.path().join("export.json");
    let report = store.export_settings(&out, true).unwrap();
    assert_eq!(report.exported, 5);
    assert!(report.warnings.is_empty());

    let json = read_json(&out);
    assert_eq!(json["settings"]["steam_pass"], "hunter2");

    let other = TempDir::new("import-roundtrip");
    let target = store_in(other.path());
    let imported = target.import_settings(&out).unwrap();
    assert_eq!(imported.imported, 5);
    assert!(imported.errors.is_empty());
    assert_eq!(target.get("theme").unwrap(), Some(Value::from("dark")));
    assert_eq!(
        target.get_hidden("steam_pass").unwrap(),
        Some("hunter2".to_string())
    );
    let per_game = target.get("active_unlocker_per_game").unwrap().unwrap();
    assert_eq!(
        map_get(&per_game, "730").and_then(Value::as_str),
        Some("smokeapi")
    );
    // Re-encrypted with the target machine key, never stored as plaintext.
    let raw = target.get("steam_pass").unwrap().unwrap();
    assert!(raw.as_slice().is_some());
}

#[test]
fn export_warns_about_undecryptable_secrets() {
    let source = TempDir::new("export-foreign-src");
    let foreign_store = store_in(source.path());
    foreign_store.set("theme", Value::from("dark")).unwrap();
    foreign_store.set_hidden("steam_pass", "hunter2").unwrap();

    let tmp = TempDir::new("export-foreign");
    fs::copy(
        source.path().join("settings.bin"),
        tmp.path().join("settings.bin"),
    )
    .unwrap();
    let store = store_in(tmp.path());

    let out = tmp.path().join("export.json");
    let report = store.export_settings(&out, true).unwrap();
    assert_eq!(report.exported, 3);
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].contains("steam_pass"));

    let json = read_json(&out);
    assert_eq!(json["settings"]["theme"], "dark");
    assert!(json["settings"].get("steam_pass").is_none());
}

#[test]
fn import_reports_unknown_keys_and_type_mismatches() {
    let tmp = TempDir::new("import-errors");
    let store = store_in(tmp.path());
    let file = tmp.path().join("in.json");
    write_json(
        &file,
        r#"{
          "version": "1.1.0",
          "settings": {
            "theme": 5,
            "advanced_mode": "yes",
            "bogus_key": "x",
            "play_music": true,
            "morrenus_key": "key123"
          }
        }"#,
    );

    let report = store.import_settings(&file).unwrap();
    assert_eq!(report.imported, 2);
    assert_eq!(report.errors.len(), 3);
    assert!(
        report
            .errors
            .contains(&"Unknown setting: bogus_key".to_string())
    );
    assert!(
        report
            .errors
            .contains(&"theme: expected str, got int".to_string())
    );
    assert!(
        report
            .errors
            .contains(&"advanced_mode: expected bool, got str".to_string())
    );
    assert_eq!(store.get("play_music").unwrap(), Some(Value::from(true)));
    assert_eq!(
        store.get_hidden("morrenus_key").unwrap(),
        Some("key123".to_string())
    );
}

#[test]
fn import_rejects_missing_file_bad_json_and_bad_structure() {
    let tmp = TempDir::new("import-bad");
    let store = store_in(tmp.path());

    assert!(matches!(
        store.import_settings(&tmp.path().join("missing.json")),
        Err(SettingsError::Io(_))
    ));

    let bad_json = tmp.path().join("bad.json");
    write_json(&bad_json, "{not json");
    assert!(matches!(
        store.import_settings(&bad_json),
        Err(SettingsError::Json(_))
    ));

    let missing_fields = tmp.path().join("nofields.json");
    write_json(&missing_fields, r#"{"version": "1.1.0"}"#);
    assert!(matches!(
        store.import_settings(&missing_fields),
        Err(SettingsError::InvalidFormat(_))
    ));

    let bad_settings = tmp.path().join("badsettings.json");
    write_json(&bad_settings, r#"{"version": "1.1.0", "settings": []}"#);
    assert!(matches!(
        store.import_settings(&bad_settings),
        Err(SettingsError::InvalidFormat(_))
    ));
}

struct FakeKeyring {
    value: std::sync::Mutex<Option<String>>,
    gets: std::sync::atomic::AtomicUsize,
}

impl sff_core::secret_store::KeyringBackend for FakeKeyring {
    fn get_password(&self, _service: &str, _username: &str) -> Result<Option<String>, String> {
        self.gets.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self.value.lock().unwrap().clone())
    }

    fn set_password(&self, _service: &str, _username: &str, password: &str) -> Result<(), String> {
        *self.value.lock().unwrap() = Some(password.to_string());
        Ok(())
    }
}

#[test]
fn settings_with_keyring_encrypts_and_decrypts_hidden_values() {
    let tmp = TempDir::new("settings-keyring");
    let mut raw = [0u8; 32];
    for (index, byte) in raw.iter_mut().enumerate() {
        *byte = index as u8;
    }
    let key = sff_core::secret_store::encode_key(&raw);
    let backend = std::sync::Arc::new(FakeKeyring {
        value: std::sync::Mutex::new(Some(key)),
        gets: std::sync::atomic::AtomicUsize::new(0),
    });
    let store = SettingsStore::with_keyring(
        tmp.path().join("settings.bin"),
        tmp.path().join(".sff_encryption_key"),
        backend.clone(),
    );
    store.set_hidden("api_key", "top-secret").unwrap();
    assert_eq!(
        store.get_hidden("api_key").unwrap().as_deref(),
        Some("top-secret")
    );
    assert!(!tmp.path().join(".sff_encryption_key").exists());
    assert!(backend.gets.load(std::sync::atomic::Ordering::SeqCst) >= 2);
}
