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

//! Fix Game cache on disk.
//!
//! Port of `sff/game/fix_game/cache.py`: per-app info JSON, cached Goldberg
//! emulator files and version tag, raw PICS JSON, and Lua DLC-pair extraction.
//! The cache root is passed in by the caller instead of resolved from the
//! executable location; JSON strings keep struct field order, while maps are
//! ordered (BTreeMap) and non-ASCII text is written as UTF-8 rather than
//! `\uXXXX` escapes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Cached information about one game used by the fix pipeline.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CachedAppInfo {
    /// Steam app id (required on disk).
    pub app_id: i64,
    /// Game name.
    #[serde(default)]
    pub name: String,
    /// `{dlc_id: name}` pairs extracted from Lua.
    #[serde(default)]
    pub dlc_list: BTreeMap<String, String>,
    /// `{platform: [paths]}` cloud-save locations.
    #[serde(default)]
    pub cloud_save_paths: BTreeMap<String, Vec<String>>,
    /// Launch configuration objects, kept as raw JSON.
    #[serde(default)]
    pub launch_configs: Vec<Value>,
    /// Steam build id.
    #[serde(default)]
    pub build_id: i64,
    /// Depot entries, kept as raw JSON.
    #[serde(default)]
    pub depots: Vec<Value>,
}

fn dlc_regex() -> Option<&'static regex::Regex> {
    static RE: OnceLock<Option<regex::Regex>> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r#"["']?(\d{4,})["']?\s*[=:]\s*["']([^"']+)["']"#).ok())
        .as_ref()
}

/// Extracts `(dlc_id, name)` pairs (`id = "name"` / `id: 'name'`) from Lua.
pub fn parse_lua_for_cache(lua_content: &str, app_id: i64) -> CachedAppInfo {
    let mut info = CachedAppInfo {
        app_id,
        ..CachedAppInfo::default()
    };
    let Some(regex) = dlc_regex() else {
        return info;
    };
    for captures in regex.captures_iter(lua_content) {
        if let (Some(id), Some(name)) = (captures.get(1), captures.get(2)) {
            info.dlc_list
                .insert(id.as_str().to_string(), name.as_str().to_string());
        }
    }
    info
}

/// Manager for `<data dir>/fix_game_cache/` (goldberg, apps, pics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixGameCache {
    cache_dir: PathBuf,
    goldberg_dir: PathBuf,
    apps_dir: PathBuf,
    pics_dir: PathBuf,
}

impl FixGameCache {
    /// Opens (creating subdirectories) the cache rooted at `cache_dir`.
    pub fn new(cache_dir: &Path) -> FixGameCache {
        let goldberg_dir = cache_dir.join("goldberg");
        let apps_dir = cache_dir.join("apps");
        let pics_dir = cache_dir.join("pics");
        for dir in [&goldberg_dir, &apps_dir, &pics_dir] {
            let _ = std::fs::create_dir_all(dir);
        }
        FixGameCache {
            cache_dir: cache_dir.to_path_buf(),
            goldberg_dir,
            apps_dir,
            pics_dir,
        }
    }

    /// Opens `<data_dir>/fix_game_cache`.
    pub fn with_data_dir(data_dir: &Path) -> FixGameCache {
        FixGameCache::new(&data_dir.join("fix_game_cache"))
    }

    /// Root cache directory.
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Directory holding cached Goldberg emulator files.
    pub fn goldberg_dir(&self) -> &Path {
        &self.goldberg_dir
    }

    /// Directory holding per-game app info JSON files.
    pub fn apps_dir(&self) -> &Path {
        &self.apps_dir
    }

    /// Directory holding cached PICS JSON files.
    pub fn pics_dir(&self) -> &Path {
        &self.pics_dir
    }

    /// Persists `info` as `<apps>/<app_id>.json` (pretty, two-space indent).
    pub fn save_app_info(&self, info: &CachedAppInfo) {
        if let Ok(json) = serde_json::to_string_pretty(info) {
            let _ = std::fs::write(self.apps_dir.join(format!("{}.json", info.app_id)), json);
        }
    }

    /// Loads `<apps>/<app_id>.json`, ignoring unknown fields.
    pub fn load_app_info(&self, app_id: i64) -> Option<CachedAppInfo> {
        let text = std::fs::read_to_string(self.apps_dir.join(format!("{app_id}.json"))).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Cached Goldberg version tag, trimmed.
    pub fn get_goldberg_version(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.goldberg_dir.join("version.txt")).ok()?;
        Some(text.trim().to_string())
    }

    /// Saves the Goldberg version tag (trimmed, no newline).
    pub fn set_goldberg_version(&self, version: &str) {
        let _ = std::fs::write(self.goldberg_dir.join("version.txt"), version.trim());
    }

    /// True when the core Goldberg libraries are present in the cache.
    pub fn has_goldberg_dlls(&self, linux_native: bool) -> bool {
        let required: &[&str] = if linux_native {
            &["libsteam_api.so"]
        } else {
            &["steam_api.dll", "steam_api64.dll"]
        };
        required
            .iter()
            .all(|name| self.goldberg_dir.join(name).exists())
    }

    /// Path to a cached Goldberg file, if it exists.
    pub fn get_goldberg_dll_path(&self, dll_name: &str) -> Option<PathBuf> {
        let path = self.goldberg_dir.join(dll_name);
        path.exists().then_some(path)
    }

    /// Persists raw PICS data as `<pics>/<app_id>.json`.
    pub fn save_pics_data(&self, app_id: i64, data: &Value) {
        if let Ok(json) = serde_json::to_string_pretty(data) {
            let _ = std::fs::write(self.pics_dir.join(format!("{app_id}.json")), json);
        }
    }

    /// Loads cached PICS data for `app_id`.
    pub fn load_pics_data(&self, app_id: i64) -> Option<Value> {
        let text = std::fs::read_to_string(self.pics_dir.join(format!("{app_id}.json"))).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Removes every JSON file from `apps` and `pics`, keeping Goldberg files.
    pub fn clear(&self) {
        for dir in [&self.apps_dir, &self.pics_dir] {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}
