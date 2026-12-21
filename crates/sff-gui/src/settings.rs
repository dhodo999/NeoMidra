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

//! Desktop settings service over the core `settings.bin` store.

use std::fs;
use std::path::{Path, PathBuf};

pub use sff_core::legacy_import::LegacyImportReport;
use sff_core::legacy_import::{self, is_legacy_data_dir, summarize_legacy_data};
use sff_core::settings::{SettingsStore as CoreSettingsStore, json_to_value, value_to_json};
use sff_core::settings_keys::{SETTINGS, SettingKind, find};

/// One setting row for the desktop settings UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SettingField {
    /// Storage key inside `settings.bin`.
    pub key: String,
    /// Display label.
    pub label: String,
    /// True for encrypted/secret settings.
    pub secret: bool,
    /// Value shape: `bool`, `str` or `dict`.
    pub kind: String,
    /// Current string value; secrets are masked as `[ENCRYPTED]`.
    pub value: String,
}

/// Detected legacy SteaMidra data folder that can be imported.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LegacyDataCandidate {
    /// Folder path.
    pub path: String,
    /// Human-readable label (folder name or path).
    pub label: String,
    /// Total files across known legacy entries.
    pub files: usize,
    /// True when `settings.bin` is present.
    pub has_settings: bool,
    /// Number of files under `saved_lua`.
    pub saved_lua: usize,
    /// Number of files under `manifests`.
    pub manifests: usize,
}

/// Reads and writes preferences under `<data_dir>/settings.bin`.
#[derive(Debug, Clone)]
pub struct SettingsService {
    data_dir: PathBuf,
}

impl SettingsService {
    /// Creates a settings service for `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> SettingsService {
        SettingsService {
            data_dir: data_dir.into(),
        }
    }

    /// Data directory holding `settings.bin`.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn store(&self) -> CoreSettingsStore {
        CoreSettingsStore::new(
            self.data_dir.join("settings.bin"),
            self.data_dir.join(".sff_encryption_key"),
        )
    }

    /// Lists every known setting with its current value.
    pub fn list_settings(&self) -> Result<Vec<SettingField>, String> {
        let store = self.store();
        let mut fields = Vec::with_capacity(SETTINGS.len());
        for def in SETTINGS {
            let value = if def.secret {
                match store
                    .get(def.key)
                    .map_err(|err| format!("failed to read setting {}: {err}", def.key))?
                {
                    Some(_) => "[ENCRYPTED]".to_string(),
                    None => String::new(),
                }
            } else if def.kind == SettingKind::Map {
                String::new()
            } else {
                format_stored_value(
                    store
                        .get(def.key)
                        .map_err(|err| format!("failed to read setting {}: {err}", def.key))?
                        .as_ref(),
                )
            };
            fields.push(SettingField {
                key: def.key.to_string(),
                label: def.label.to_string(),
                secret: def.secret,
                kind: kind_name(def.kind).to_string(),
                value,
            });
        }
        Ok(fields)
    }

    /// Reads one setting value, decrypting secrets.
    pub fn get_value(&self, key: &str) -> Result<String, String> {
        let def = find(key).ok_or_else(|| format!("unknown setting: {key}"))?;
        let store = self.store();
        if def.secret {
            let value = store
                .get_hidden(key)
                .map_err(|err| format!("failed to read secret setting {key}: {err}"))?;
            return Ok(value.unwrap_or_default());
        }
        let value = store
            .get(key)
            .map_err(|err| format!("failed to read setting {key}: {err}"))?;
        Ok(format_stored_value(value.as_ref()))
    }

    /// Exports settings as a versioned JSON file.
    pub fn export_settings(&self, path: &Path, include_sensitive: bool) -> Result<String, String> {
        let report = self
            .store()
            .export_settings(path, include_sensitive)
            .map_err(|err| format!("failed to export settings: {err}"))?;
        let warnings = if report.warnings.is_empty() {
            String::new()
        } else {
            format!(" ({} warning(s))", report.warnings.len())
        };
        Ok(format!(
            "Exported {} setting(s) to {}{warnings}",
            report.exported,
            path.display()
        ))
    }

    /// Imports settings from an exported JSON file.
    pub fn import_settings(&self, path: &Path) -> Result<String, String> {
        let report = self
            .store()
            .import_settings(path)
            .map_err(|err| format!("failed to import settings: {err}"))?;
        if report.errors.is_empty() {
            Ok(format!("Imported {} setting(s)", report.imported))
        } else {
            Ok(format!(
                "Imported {} setting(s) with {} warning(s): {}",
                report.imported,
                report.errors.len(),
                report.errors.join("; ")
            ))
        }
    }

    fn default_legacy_dirs(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        if let Some(value) = std::env::var_os("STEAMIDRA_LEGACY_DIR") {
            let path = PathBuf::from(value);
            if !path.as_os_str().is_empty() {
                roots.push(path);
            }
        }
        #[cfg(windows)]
        {
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                roots.push(PathBuf::from(&local).join("SteaMidra"));
                roots.push(PathBuf::from(local).join("Programs").join("SteaMidra"));
            }
            if let Some(roaming) = std::env::var_os("APPDATA") {
                roots.push(PathBuf::from(roaming).join("SteaMidra_legacy_backup"));
            }
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(parent) = exe.parent()
        {
            roots.push(parent.to_path_buf());
        }
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(cwd);
        }
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            roots.push(PathBuf::from(home).join("SteaMidra"));
        }
        roots
    }

    /// Detects legacy SteaMidra data folders that differ from `data_dir`.
    pub fn legacy_data_candidates(&self) -> Vec<LegacyDataCandidate> {
        let roots = self.default_legacy_dirs();
        self.legacy_data_candidates_with(&roots)
    }

    /// Candidate scan over explicit roots (tests and callers with known paths).
    pub fn legacy_data_candidates_with(&self, roots: &[PathBuf]) -> Vec<LegacyDataCandidate> {
        let target_real = self
            .data_dir
            .canonicalize()
            .unwrap_or_else(|_| self.data_dir.clone());
        let mut out = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for root in roots {
            if !is_legacy_data_dir(root) {
                continue;
            }
            let real = root.canonicalize().unwrap_or_else(|_| root.clone());
            if real == target_real || !seen.insert(real) {
                continue;
            }
            let summary = summarize_legacy_data(root);
            if summary.files == 0 {
                continue;
            }
            out.push(LegacyDataCandidate {
                path: root.display().to_string(),
                label: root
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("legacy")
                    .to_string(),
                files: summary.files,
                has_settings: summary.has_settings,
                saved_lua: summary.saved_lua,
                manifests: summary.manifests,
            });
        }
        out
    }

    /// Copies known legacy files and folders into the active data directory.
    pub fn import_legacy_data(
        &self,
        source: &Path,
        overwrite: bool,
    ) -> Result<LegacyImportReport, String> {
        legacy_import::import_legacy_data(source, &self.data_dir, overwrite)
            .map_err(|err| err.to_string())
    }

    /// Copies a local image into `<data_dir>/webui_custom/background.<ext>`,
    /// removes previous copies, and stores the copied path in settings.
    pub fn set_custom_background(&self, source: &Path) -> Result<String, String> {
        if !source.is_file() {
            return Err("File not found".to_string());
        }
        let ext = source
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            return Err("Use PNG, JPG, JPEG, or WebP".to_string());
        }
        let size = fs::metadata(source).map_err(|err| err.to_string())?.len();
        if size > 10 * 1024 * 1024 {
            return Err("Image must be 10 MB or smaller".to_string());
        }
        let target_dir = self.data_dir.join("webui_custom");
        fs::create_dir_all(&target_dir).map_err(|err| err.to_string())?;
        let target = target_dir.join(format!("background.{ext}"));
        let same_file = source
            .canonicalize()
            .ok()
            .zip(target.canonicalize().ok())
            .is_some_and(|(left, right)| left == right);
        if let Ok(entries) = fs::read_dir(&target_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path == target {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("background.") && path.is_file() {
                    let _ = fs::remove_file(path);
                }
            }
        }
        if !same_file {
            fs::copy(source, &target).map_err(|err| err.to_string())?;
        }
        let stored = target.display().to_string();
        self.set_value("custom_background_image", &stored)?;
        Ok(stored)
    }

    /// Clears the custom background setting and removes copied background files.
    pub fn clear_custom_background(&self) -> Result<(), String> {
        self.store()
            .clear("custom_background_image")
            .map_err(|err| format!("failed to clear setting custom_background_image: {err}"))?;
        let target_dir = self.data_dir.join("webui_custom");
        if let Ok(entries) = fs::read_dir(&target_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let path = entry.path();
                if name.starts_with("background.") && path.is_file() {
                    let _ = fs::remove_file(path);
                }
            }
        }
        Ok(())
    }

    /// Writes one setting value from its string representation.
    pub fn set_value(&self, key: &str, raw: &str) -> Result<(), String> {
        let def = find(key).ok_or_else(|| format!("unknown setting: {key}"))?;
        let store = self.store();
        if def.secret {
            return store
                .set_hidden(key, raw)
                .map_err(|err| format!("failed to save secret setting {key}: {err}"));
        }
        match def.kind {
            SettingKind::Bool => {
                let flag = parse_bool(raw)
                    .ok_or_else(|| format!("invalid boolean value for {key}: {raw}"))?;
                let value = json_to_value(&serde_json::Value::Bool(flag))
                    .ok_or_else(|| format!("invalid boolean value for {key}: {raw}"))?;
                store
                    .set(key, value)
                    .map_err(|err| format!("failed to save setting {key}: {err}"))
            }
            SettingKind::Str => {
                let value = json_to_value(&serde_json::Value::String(raw.to_string()))
                    .ok_or_else(|| format!("invalid string value for {key}"))?;
                store
                    .set(key, value)
                    .map_err(|err| format!("failed to save setting {key}: {err}"))
            }
            SettingKind::Map => Err(format!(
                "setting {key} is a map and cannot be edited as text"
            )),
        }
    }
}

fn format_stored_value(value: Option<&rmpv::Value>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    match value_to_json(value) {
        Some(serde_json::Value::Bool(flag)) => {
            if flag {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Some(serde_json::Value::String(text)) => text,
        Some(serde_json::Value::Object(_)) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn kind_name(kind: SettingKind) -> &'static str {
    match kind {
        SettingKind::Bool => "bool",
        SettingKind::Str => "str",
        SettingKind::Map => "dict",
    }
}
