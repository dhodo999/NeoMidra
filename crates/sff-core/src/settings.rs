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

//! `settings.bin` msgpack store with atomic writes, caching and migrations.
//!
//! Port of `sff/core/storage/settings.py`. Values are `rmpv::Value` so the
//! msgpack tree round-trips without conversion: strings, bools, nested maps
//! and binary blobs (hidden values encrypted with the machine key).

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use rmpv::Value;

use crate::secret_store::{self, KeyringBackend, SecretError, SecretKeyManager};

/// Settings schema version written under `_version`.
pub const SETTINGS_VERSION: &str = "1.1.0";

/// Summary of an export run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    /// Number of settings written to the JSON file.
    pub exported: usize,
    /// Secrets that could not be decrypted and were left out.
    pub warnings: Vec<String>,
}

/// Summary of an import run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// Number of settings applied to the store.
    pub imported: usize,
    /// Per-key problems: unknown keys, wrong types, write failures.
    pub errors: Vec<String>,
}

/// Failure from a settings operation.
#[derive(Debug)]
pub enum SettingsError {
    /// Filesystem error.
    Io(io::Error),
    /// The file is not valid msgpack or not a map.
    Decode,
    /// The import file is not valid JSON.
    Json(String),
    /// The import file is valid JSON but missing `version`/`settings` of the right shape.
    InvalidFormat(String),
    /// Unsupported value type passed to [`SettingsStore::set`].
    InvalidType,
    /// A hidden value was requested but the stored value is not encrypted.
    NotEncrypted,
    /// Encryption/decryption of a hidden value failed.
    Secret(SecretError),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SettingsError::Io(err) => write!(f, "i/o error: {err}"),
            SettingsError::Decode => write!(f, "settings file is corrupt"),
            SettingsError::Json(reason) => write!(f, "invalid JSON file: {reason}"),
            SettingsError::InvalidFormat(reason) => {
                write!(f, "invalid settings file format: {reason}")
            }
            SettingsError::InvalidType => write!(f, "setting must be a bool, str or map"),
            SettingsError::NotEncrypted => write!(f, "stored value is not encrypted"),
            SettingsError::Secret(err) => write!(f, "secret error: {err}"),
        }
    }
}

impl std::error::Error for SettingsError {}

impl From<io::Error> for SettingsError {
    fn from(err: io::Error) -> SettingsError {
        SettingsError::Io(err)
    }
}

impl From<SecretError> for SettingsError {
    fn from(err: SecretError) -> SettingsError {
        SettingsError::Secret(err)
    }
}

struct SharedKeyring(Arc<dyn KeyringBackend + Send + Sync>);

impl fmt::Debug for SharedKeyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SharedKeyring")
    }
}

#[derive(Debug)]
struct KeyringState {
    backend: SharedKeyring,
    manager: SecretKeyManager,
}

/// Cached, migrates and persists the msgpack settings map.
#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    key_path: PathBuf,
    cache: Mutex<Option<Value>>,
    keyring: Option<Mutex<KeyringState>>,
}

impl SettingsStore {
    /// Creates a store for `settings.bin` plus the machine key file path.
    pub fn new(path: PathBuf, key_path: PathBuf) -> SettingsStore {
        SettingsStore {
            path,
            key_path,
            cache: Mutex::new(None),
            keyring: None,
        }
    }

    /// Creates a store that resolves hidden-value keys through `backend`
    /// first and falls back to the local key file, matching the Python flow.
    pub fn with_keyring(
        path: PathBuf,
        key_path: PathBuf,
        backend: Arc<dyn KeyringBackend + Send + Sync>,
    ) -> SettingsStore {
        SettingsStore {
            path,
            key_path: key_path.clone(),
            cache: Mutex::new(None),
            keyring: Some(Mutex::new(KeyringState {
                backend: SharedKeyring(backend),
                manager: SecretKeyManager::with_key_path(key_path),
            })),
        }
    }

    fn load_key(&self) -> Result<secret_store::Key, SecretError> {
        let Some(keyring) = &self.keyring else {
            return secret_store::load_or_create_key(&self.key_path);
        };
        let mut guard = keyring.lock().map_err(|_| {
            SecretError::Io(io::Error::other("settings keyring state lock poisoned"))
        })?;
        let KeyringState { backend, manager } = &mut *guard;
        let mut warn = |message: &str| eprintln!("{message}");
        manager.load_or_create(backend.0.as_ref(), &mut warn)
    }

    /// Loads the map, running migrations. A missing file yields the migrated
    /// defaults; a corrupt file returns [`SettingsError::Decode`] and the
    /// caller should log it and call [`SettingsStore::reset`].
    pub fn load_all(&self) -> Result<Value, SettingsError> {
        if let Some(cached) = self.cached() {
            return Ok(cached);
        }
        let value = self.read_disk()?;
        self.migrate(value)
    }

    /// Overwrites the file with migrated defaults and returns them.
    pub fn reset(&self) -> Result<Value, SettingsError> {
        self.migrate(Value::Map(Vec::new()))
    }

    /// Reads one key from the map, preferring the in-memory cache.
    pub fn get(&self, key: &str) -> Result<Option<Value>, SettingsError> {
        let all = self.load_all()?;
        Ok(map_get(&all, key).cloned())
    }

    /// Writes a bool, string or map value and persists the whole map.
    pub fn set(&self, key: &str, value: Value) -> Result<(), SettingsError> {
        match value {
            Value::Boolean(_) | Value::String(_) | Value::Map(_) => {}
            _ => return Err(SettingsError::InvalidType),
        }
        self.store(key, value)
    }

    /// Removes a key; `Ok(false)` when it was not present.
    pub fn clear(&self, key: &str) -> Result<bool, SettingsError> {
        let all = self.load_all()?;
        let mut entries = into_map(all)?;
        let before = entries.len();
        entries.retain(|(existing, _)| existing.as_str() != Some(key));
        if entries.len() == before {
            return Ok(false);
        }
        self.write_and_cache(Value::Map(entries))?;
        Ok(true)
    }

    /// Encrypts `plaintext` with the machine key and stores it as a binary value.
    pub fn set_hidden(&self, key: &str, plaintext: &str) -> Result<(), SettingsError> {
        let key_bytes = self.load_key()?;
        let ciphertext = secret_store::encrypt(&key_bytes, plaintext)?;
        self.store(key, Value::Binary(ciphertext))
    }

    /// Decrypts a hidden value; `Ok(None)` when the key is absent.
    pub fn get_hidden(&self, key: &str) -> Result<Option<String>, SettingsError> {
        let Some(value) = self.get(key)? else {
            return Ok(None);
        };
        let Value::Binary(ciphertext) = value else {
            return Err(SettingsError::NotEncrypted);
        };
        let key_bytes = self.load_key()?;
        Ok(Some(secret_store::decrypt(&key_bytes, &ciphertext)?))
    }

    /// Reads `advanced_mode`, writing `false` when it is missing or not a bool.
    pub fn resolve_advanced_mode(&self) -> Result<bool, SettingsError> {
        match self.get("advanced_mode")? {
            Some(Value::Boolean(flag)) => Ok(flag),
            _ => {
                self.set("advanced_mode", Value::Boolean(false))?;
                Ok(false)
            }
        }
    }

    /// Writes the known settings as versioned JSON. Secrets are omitted unless
    /// `include_sensitive` is set, in which case they are decrypted to plaintext;
    /// secrets that fail to decrypt are reported in [`ExportReport::warnings`].
    pub fn export_settings(
        &self,
        export_path: &Path,
        include_sensitive: bool,
    ) -> Result<ExportReport, SettingsError> {
        let entries = into_map(self.load_all()?)?;
        let mut exported = serde_json::Map::new();
        let mut warnings = Vec::new();
        for def in crate::settings_keys::SETTINGS {
            let Some(value) = map_get_pairs(&entries, def.key) else {
                continue;
            };
            if def.secret && !include_sensitive {
                continue;
            }
            let json_value = if def.secret {
                match value {
                    Value::Binary(ciphertext) => {
                        let key = self.load_key()?;
                        match secret_store::decrypt(&key, ciphertext) {
                            Ok(text) => serde_json::Value::String(text),
                            Err(err) => {
                                warnings.push(format!("Failed to decrypt {}: {err}", def.key));
                                continue;
                            }
                        }
                    }
                    Value::String(text) => match text.as_str() {
                        Some(text) => serde_json::Value::String(text.to_string()),
                        None => {
                            warnings.push(format!("{}: secret is not valid utf-8", def.key));
                            continue;
                        }
                    },
                    _ => {
                        warnings.push(format!("{}: secret stored in an unknown type", def.key));
                        continue;
                    }
                }
            } else {
                let Some(json) = value_to_json(value) else {
                    warnings.push(format!("{}: value cannot be exported as JSON", def.key));
                    continue;
                };
                json
            };
            exported.insert(def.key.to_string(), json_value);
        }
        let exported_count = exported.len();
        let document = serde_json::json!({
            "version": SETTINGS_VERSION,
            "settings": serde_json::Value::Object(exported),
        });
        let text = serde_json::to_string_pretty(&document)
            .map_err(|err| SettingsError::Json(err.to_string()))?;
        std::fs::write(export_path, text)?;
        Ok(ExportReport {
            exported: exported_count,
            warnings,
        })
    }

    /// Imports a JSON export written by [`SettingsStore::export_settings`].
    /// Unknown keys and wrong value types are collected in
    /// [`ImportReport::errors`] instead of failing the whole import.
    pub fn import_settings(&self, import_path: &Path) -> Result<ImportReport, SettingsError> {
        let text = std::fs::read_to_string(import_path)?;
        let document: serde_json::Value =
            serde_json::from_str(&text).map_err(|err| SettingsError::Json(err.to_string()))?;
        let Some(root) = document.as_object() else {
            return Err(SettingsError::InvalidFormat(
                "root must be an object".to_string(),
            ));
        };
        if !root.contains_key("version") || !root.contains_key("settings") {
            return Err(SettingsError::InvalidFormat(
                "missing version or settings".to_string(),
            ));
        }
        let Some(settings) = root.get("settings").and_then(serde_json::Value::as_object) else {
            return Err(SettingsError::InvalidFormat(
                "settings must be a dictionary".to_string(),
            ));
        };
        let mut report = ImportReport {
            imported: 0,
            errors: Vec::new(),
        };
        for (key, value) in settings {
            let Some(def) = crate::settings_keys::find(key) else {
                report.errors.push(format!("Unknown setting: {key}"));
                continue;
            };
            if let Err(actual) = check_kind(def.kind, value) {
                report.errors.push(format!(
                    "{key}: expected {}, got {actual}",
                    kind_name(def.kind)
                ));
                continue;
            }
            let result = if def.secret {
                match value.as_str() {
                    Some(plaintext) => self.set_hidden(key, plaintext),
                    None => Err(SettingsError::InvalidType),
                }
            } else {
                match json_to_value(value) {
                    Some(converted) => self.set(key, converted),
                    None => {
                        report.errors.push(format!("{key}: unsupported JSON value"));
                        continue;
                    }
                }
            };
            match result {
                Ok(()) => report.imported += 1,
                Err(err) => report.errors.push(format!("{key}: {err}")),
            }
        }
        Ok(report)
    }

    fn store(&self, key: &str, value: Value) -> Result<(), SettingsError> {
        let all = self.load_all()?;
        let mut entries = into_map(all)?;
        set_pair(&mut entries, key, value);
        self.write_and_cache(Value::Map(entries))
    }

    fn read_disk(&self) -> Result<Value, SettingsError> {
        if !self.path.exists() {
            return Ok(Value::Map(Vec::new()));
        }
        let bytes = std::fs::read(&self.path)?;
        if bytes.is_empty() {
            return Ok(Value::Map(Vec::new()));
        }
        let mut slice: &[u8] = &bytes;
        let value = rmpv::decode::read_value(&mut slice).map_err(|_| SettingsError::Decode)?;
        match value {
            Value::Map(_) => Ok(value),
            _ => Err(SettingsError::Decode),
        }
    }

    fn migrate(&self, value: Value) -> Result<Value, SettingsError> {
        let mut entries = into_map(value)?;
        let current = map_get_pairs(&entries, "_version")
            .and_then(Value::as_str)
            .unwrap_or("0.0.0")
            .to_string();
        if current == SETTINGS_VERSION {
            let value = Value::Map(entries);
            *self.cache_guard() = Some(value.clone());
            return Ok(value);
        }
        if version_lt(&current, SETTINGS_VERSION) {
            for key in ["provider_contribute_keys", "provider_enrich_steam_metadata"] {
                if map_get_pairs(&entries, key).is_none() {
                    entries.push((Value::from(key), Value::Boolean(true)));
                }
            }
        }
        set_pair(&mut entries, "_version", Value::from(SETTINGS_VERSION));
        let migrated = Value::Map(entries);
        self.write_and_cache(migrated.clone())?;
        Ok(migrated)
    }

    fn write_and_cache(&self, value: Value) -> Result<(), SettingsError> {
        self.atomic_write(&value)?;
        *self.cache_guard() = Some(value);
        Ok(())
    }

    fn atomic_write(&self, value: &Value) -> Result<(), SettingsError> {
        let mut bytes = Vec::new();
        rmpv::encode::write_value(&mut bytes, value).map_err(|_| SettingsError::Decode)?;
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = temp_sibling(&self.path);
        std::fs::write(&tmp, &bytes)?;
        if let Err(err) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(SettingsError::Io(err));
        }
        Ok(())
    }

    fn cached(&self) -> Option<Value> {
        self.cache_guard().clone()
    }

    fn cache_guard(&self) -> MutexGuard<'_, Option<Value>> {
        match self.cache.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn into_map(value: Value) -> Result<Vec<(Value, Value)>, SettingsError> {
    match value {
        Value::Map(entries) => Ok(entries),
        _ => Err(SettingsError::Decode),
    }
}

fn map_get_pairs<'a>(entries: &'a [(Value, Value)], key: &str) -> Option<&'a Value> {
    entries
        .iter()
        .find(|(existing, _)| existing.as_str() == Some(key))
        .map(|(_, value)| value)
}

fn map_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value
        .as_map()
        .and_then(|entries| map_get_pairs(entries, key))
}

fn set_pair(entries: &mut Vec<(Value, Value)>, key: &str, value: Value) {
    for (existing, slot) in entries.iter_mut() {
        if existing.as_str() == Some(key) {
            *slot = value;
            return;
        }
    }
    entries.push((Value::from(key), value));
}

fn temp_sibling(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    path.with_file_name(name)
}

fn version_lt(left: &str, right: &str) -> bool {
    let parse = |version: &str| {
        version
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    let left = parse(left);
    let right = parse(right);
    for index in 0..left.len().max(right.len()) {
        let left_part = left.get(index).copied().unwrap_or(0);
        let right_part = right.get(index).copied().unwrap_or(0);
        if left_part != right_part {
            return left_part < right_part;
        }
    }
    false
}

fn check_kind(
    kind: crate::settings_keys::SettingKind,
    value: &serde_json::Value,
) -> Result<(), &'static str> {
    use crate::settings_keys::SettingKind;

    let ok = match kind {
        SettingKind::Bool => value.is_boolean(),
        SettingKind::Str => value.is_string(),
        SettingKind::Map => value.is_object(),
    };
    if ok {
        Ok(())
    } else {
        Err(json_type_name(value))
    }
}

fn kind_name(kind: crate::settings_keys::SettingKind) -> &'static str {
    use crate::settings_keys::SettingKind;

    match kind {
        SettingKind::Bool => "bool",
        SettingKind::Str => "str",
        SettingKind::Map => "dict",
    }
}

fn json_type_name(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(number) => {
            if number.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        serde_json::Value::String(_) => "str",
        serde_json::Value::Array(_) => "list",
        serde_json::Value::Object(_) => "dict",
    }
}

/// Converts a whole settings map into JSON, rendering binary secrets as `"<hidden>"`.
pub fn settings_to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Map(entries) => {
            let mut object = serde_json::Map::new();
            for (key, item) in entries {
                if let Some(key) = key.as_str() {
                    object.insert(key.to_string(), settings_to_json(item));
                }
            }
            serde_json::Value::Object(object)
        }
        other => value_to_json(other)
            .unwrap_or_else(|| serde_json::Value::String("<hidden>".to_string())),
    }
}

/// Converts a msgpack settings value into JSON; binary and extension values return `None`.
pub fn value_to_json(value: &Value) -> Option<serde_json::Value> {
    match value {
        Value::Nil => Some(serde_json::Value::Null),
        Value::Boolean(flag) => Some(serde_json::Value::Bool(*flag)),
        Value::String(text) => text
            .as_str()
            .map(|text| serde_json::Value::String(text.to_string())),
        Value::Integer(number) => number
            .as_i64()
            .map(|n| serde_json::Value::Number(n.into()))
            .or_else(|| number.as_u64().map(|n| serde_json::Value::Number(n.into()))),
        Value::F32(number) => {
            serde_json::Number::from_f64(f64::from(*number)).map(serde_json::Value::Number)
        }
        Value::F64(number) => serde_json::Number::from_f64(*number).map(serde_json::Value::Number),
        Value::Map(entries) => {
            let mut object = serde_json::Map::new();
            for (key, item) in entries {
                let key = key.as_str()?;
                object.insert(key.to_string(), value_to_json(item)?);
            }
            Some(serde_json::Value::Object(object))
        }
        Value::Array(items) => Some(serde_json::Value::Array(
            items
                .iter()
                .map(value_to_json)
                .collect::<Option<Vec<_>>>()?,
        )),
        Value::Binary(_) | Value::Ext(_, _) => None,
    }
}

/// Converts a JSON value into a msgpack settings value.
pub fn json_to_value(value: &serde_json::Value) -> Option<Value> {
    match value {
        serde_json::Value::Null => Some(Value::Nil),
        serde_json::Value::Bool(flag) => Some(Value::Boolean(*flag)),
        serde_json::Value::String(text) => Some(Value::from(text.as_str())),
        serde_json::Value::Number(number) => number
            .as_i64()
            .map(Value::from)
            .or_else(|| number.as_u64().map(Value::from))
            .or_else(|| number.as_f64().map(Value::from)),
        serde_json::Value::Array(items) => Some(Value::Array(
            items
                .iter()
                .map(json_to_value)
                .collect::<Option<Vec<_>>>()?,
        )),
        serde_json::Value::Object(object) => {
            let mut entries = Vec::with_capacity(object.len());
            for (key, item) in object {
                entries.push((Value::from(key.as_str()), json_to_value(item)?));
            }
            Some(Value::Map(entries))
        }
    }
}
