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

//! Steam Lua generation and provider-key database handling.
//!
//! Port of `sff/lua/generator.py` (`render_grouped_lua`), the validation and
//! file helpers of `sff/lua/provider.py`, and the redistributable-depot table
//! from `sff/lua/update_pins.py`. The provider is passed in explicitly so
//! generation is deterministic and testable without touching disk or network.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::io;
use std::path::Path;

use serde_json::Value;

/// Entry kinds that identify a root app (no parent fields kept).
const ROOT_KINDS: [&str; 2] = ["game", "software"];
/// Kinds accepted by the provider validation; anything else becomes `unknown`.
const ALLOWED_KINDS: [&str; 6] = ["game", "software", "dlc", "depot", "dlc_depot", "unknown"];

/// One provider-database entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderEntry {
    /// Lower-cased hex depot key.
    pub key: String,
    /// Cleaned display name.
    pub name: String,
    /// `game`, `software`, `dlc`, `depot`, `dlc_depot` or `unknown`.
    pub kind: String,
    /// Parent app id for depot entries; empty for root kinds.
    pub parent_appid: String,
    /// Parent app name; empty for root kinds.
    pub parent_name: String,
}

/// Provider database keyed by numeric id (lexicographic map order).
pub type Provider = BTreeMap<String, ProviderEntry>;

/// One depot to render into a Lua file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LuaDepot {
    /// Numeric depot id.
    pub depot_id: String,
    /// Decryption key; empty falls back to the provider entry.
    pub key: String,
    /// Display name; empty falls back to the provider entry or `Depot <id>`.
    pub name: String,
    /// Sharing parent app id; non-empty makes this a shared depot.
    pub parent_appid: String,
    /// Sharing parent app name.
    pub parent_name: String,
    /// Manifest GID to pin; empty falls back to the override map.
    pub manifest_id: String,
    /// Uncompressed manifest size, written only when non-zero.
    pub manifest_size: u64,
}

/// One DLC to render into a Lua file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LuaDlc {
    /// Numeric DLC app id.
    pub app_id: String,
    /// Display name for the comment.
    pub name: String,
    /// Optional app token.
    pub token: String,
}

/// Failure from a provider-file operation.
#[derive(Debug)]
pub enum ProviderError {
    /// Filesystem error.
    Io(io::Error),
    /// The file is not valid JSON or not shaped like a provider object.
    Format(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderError::Io(err) => write!(f, "i/o error: {err}"),
            ProviderError::Format(reason) => write!(f, "invalid provider data: {reason}"),
        }
    }
}

impl std::error::Error for ProviderError {}

impl From<io::Error> for ProviderError {
    fn from(err: io::Error) -> ProviderError {
        ProviderError::Io(err)
    }
}

/// True when `value` is a non-empty all-digit id.
pub fn is_valid_id(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

/// True when `value` is 64 hex characters and not all zeros.
pub fn is_valid_key(value: &str) -> bool {
    value.len() == 64
        && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        && !value.bytes().all(|byte| byte == b'0')
}

/// Normalizes a provider JSON object into a [`Provider`], dropping ids that
/// are not numeric and entries that are neither strings nor objects.
pub fn validate_provider_data(data: &Value) -> Result<Provider, ProviderError> {
    let Some(object) = data.as_object() else {
        return Err(ProviderError::Format(
            "provider root must be an object".to_string(),
        ));
    };
    let mut provider = Provider::new();
    for (item_id, value) in object {
        if let Some(entry) = normalize_entry(item_id, value) {
            provider.insert(item_id.clone(), entry);
        }
    }
    Ok(provider)
}

/// Loads and validates a provider JSON file.
pub fn load_provider_file(path: &Path) -> Result<Provider, ProviderError> {
    let text = std::fs::read_to_string(path)?;
    let data: Value =
        serde_json::from_str(&text).map_err(|err| ProviderError::Format(err.to_string()))?;
    validate_provider_data(&data)
}

/// Writes the validated provider as indented JSON (atomic via temp file).
pub fn atomic_save_provider(provider: &Provider, path: &Path) -> Result<(), ProviderError> {
    let mut document = serde_json::Map::new();
    for (id, entry) in provider {
        let mut object = serde_json::Map::new();
        object.insert("key".to_string(), Value::String(entry.key.clone()));
        object.insert("name".to_string(), Value::String(entry.name.clone()));
        object.insert("kind".to_string(), Value::String(entry.kind.clone()));
        if !entry.parent_appid.is_empty() {
            object.insert(
                "parent_appid".to_string(),
                Value::String(entry.parent_appid.clone()),
            );
        }
        if !entry.parent_name.is_empty() {
            object.insert(
                "parent_name".to_string(),
                Value::String(entry.parent_name.clone()),
            );
        }
        document.insert(id.clone(), Value::Object(object));
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(document))
        .map_err(|err| ProviderError::Format(err.to_string()))?;
    text.push('\n');
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    std::fs::write(&tmp, text)?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(ProviderError::Io(err));
    }
    Ok(())
}

/// Provider entry for `id`, or an all-empty entry.
pub fn get_entry(provider: &Provider, id: &str) -> ProviderEntry {
    provider.get(id).cloned().unwrap_or_default()
}

/// Provider key for `id` when it is a valid 64-hex key, else `""`.
pub fn get_key(provider: &Provider, id: &str) -> String {
    let key = get_entry(provider, id).key;
    if is_valid_key(&key) {
        key
    } else {
        String::new()
    }
}

/// Parent app id for a redistributable depot: `1007` for 1004-1006, `228980`
/// for the shared Steamworks depots, `None` otherwise.
pub fn redist_parent(depot_id: u64) -> Option<&'static str> {
    match depot_id {
        1004..=1006 => Some("1007"),
        228500 | 228980 | 228981 | 228982 | 228983 | 228984 | 228985 | 228986 | 228987 | 228988
        | 228989 | 228990 | 229000 | 229001 | 229002 | 229003 | 229004 | 229005 | 229006
        | 229007 | 229010 | 229011 | 229012 | 229020 | 229021 | 229030 | 229031 | 229032
        | 229033 | 229040 | 229060 | 229080 => Some("228980"),
        _ => None,
    }
}

/// Renders the grouped Lua file for one app: base app line, main depots,
/// shared depots and DLC app ids.
pub fn render_grouped_lua(
    provider: &Provider,
    app_id: &str,
    app_name: &str,
    depots: &[LuaDepot],
    manifest_overrides: &BTreeMap<String, String>,
    dlcs: &[LuaDlc],
) -> String {
    let manifests: BTreeMap<String, String> = manifest_overrides
        .iter()
        .filter(|(_, value)| {
            let trimmed = value.trim();
            !trimmed.is_empty() && is_valid_id(trimmed)
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();

    let mut main_depots: Vec<LuaDepot> = Vec::new();
    let mut shared_depots: Vec<LuaDepot> = Vec::new();
    let mut seen_depots: HashSet<String> = HashSet::new();

    for raw in depots {
        let depot_id = raw.depot_id.trim().to_string();
        if depot_id.is_empty() || !is_valid_id(&depot_id) || seen_depots.contains(&depot_id) {
            continue;
        }
        let provider_entry = get_entry(provider, &depot_id);
        let key = if raw.key.trim().is_empty() {
            provider_entry.key.clone()
        } else {
            raw.key.trim().to_string()
        };
        if !is_valid_key(&key) {
            continue;
        }
        let name = if !raw.name.trim().is_empty() {
            raw.name.trim().to_string()
        } else if !provider_entry.name.is_empty() {
            provider_entry.name.clone()
        } else {
            format!("Depot {depot_id}")
        };
        let parent_appid = if raw.parent_appid.trim().is_empty() {
            provider_entry.parent_appid.clone()
        } else {
            raw.parent_appid.trim().to_string()
        };
        let parent_name = if raw.parent_name.trim().is_empty() {
            provider_entry.parent_name.clone()
        } else {
            raw.parent_name.trim().to_string()
        };
        let mut manifest_id = raw.manifest_id.trim().to_string();
        if manifest_id.is_empty() {
            manifest_id = manifests.get(&depot_id).cloned().unwrap_or_default();
        }
        seen_depots.insert(depot_id.clone());
        let numeric: u64 = depot_id.parse().unwrap_or(0);
        let mut depot = LuaDepot {
            depot_id,
            key: key.to_lowercase(),
            name,
            parent_appid,
            parent_name,
            manifest_id,
            manifest_size: raw.manifest_size,
        };
        if !depot.parent_appid.is_empty() && depot.parent_appid != app_id {
            shared_depots.push(depot);
        } else if let Some(parent) = redist_parent(numeric) {
            depot.parent_appid = parent.to_string();
            shared_depots.push(depot);
        } else {
            main_depots.push(depot);
        }
    }

    let mut lines: Vec<String> = vec!["-- MAIN APPLICATION".to_string()];
    let base_key = get_entry(provider, app_id).key;
    if is_valid_key(&base_key) {
        lines.push(line_with_comment(
            &format!("addappid({app_id}, 1, \"{}\")", base_key.to_lowercase()),
            app_name,
        ));
    } else {
        lines.push(line_with_comment(&format!("addappid({app_id})"), app_name));
    }

    if !main_depots.is_empty() {
        lines.push(String::new());
        lines.push("-- MAIN APP DEPOTS".to_string());
        main_depots.sort_by_key(|depot| depot.depot_id.parse::<u64>().unwrap_or(0));
        for depot in &main_depots {
            lines.push(line_with_comment(
                &format!("addappid({}, 1, \"{}\")", depot.depot_id, depot.key),
                &depot.name,
            ));
            push_manifest_line(&mut lines, depot);
        }
    }

    if !shared_depots.is_empty() {
        lines.push(String::new());
        lines.push("-- SHARED DEPOTS (from other apps)".to_string());
        shared_depots.sort_by_key(|depot| depot.depot_id.parse::<u64>().unwrap_or(0));
        for depot in &shared_depots {
            let mut label = depot.name.clone();
            if !depot.parent_appid.is_empty() {
                label.push_str(&format!(" (Shared from App {})", depot.parent_appid));
            }
            lines.push(line_with_comment(
                &format!("addappid({}, 1, \"{}\")", depot.depot_id, depot.key),
                &label,
            ));
            push_manifest_line(&mut lines, depot);
        }
    }

    let mut clean_dlcs: Vec<LuaDlc> = Vec::new();
    let mut seen_dlcs: HashSet<String> = HashSet::new();
    for raw in dlcs {
        let app = raw.app_id.trim().to_string();
        if app.is_empty() || !is_valid_id(&app) || app == app_id || seen_depots.contains(&app) {
            continue;
        }
        if !seen_dlcs.insert(app.clone()) {
            continue;
        }
        clean_dlcs.push(LuaDlc {
            app_id: app,
            name: raw.name.clone(),
            token: raw.token.clone(),
        });
    }

    if !clean_dlcs.is_empty() {
        lines.push(String::new());
        lines.push("-- DLCS WITHOUT DEDICATED DEPOTS".to_string());
        clean_dlcs.sort_by_key(|dlc| dlc.app_id.parse::<u64>().unwrap_or(0));
        for dlc in &clean_dlcs {
            lines.push(line_with_comment(
                &format!("addappid({})", dlc.app_id),
                &dlc.name,
            ));
            if !dlc.token.is_empty() {
                let token = dlc.token.replace('"', "");
                lines.push(format!("addtoken({}, \"{}\")", dlc.app_id, token));
            }
        }
    }

    format!("{}\n", lines.join("\n").trim_end())
}

fn push_manifest_line(lines: &mut Vec<String>, depot: &LuaDepot) {
    if depot.manifest_id.is_empty() {
        return;
    }
    let size_part = if depot.manifest_size != 0 {
        format!(", {}", depot.manifest_size)
    } else {
        String::new()
    };
    lines.push(format!(
        "setManifestid({}, \"{}\"{})",
        depot.depot_id, depot.manifest_id, size_part
    ));
}

fn normalize_entry(item_id: &str, value: &Value) -> Option<ProviderEntry> {
    if !is_valid_id(item_id) {
        return None;
    }
    let object = match value {
        Value::String(text) => {
            let mut map = serde_json::Map::new();
            map.insert("key".to_string(), Value::String(text.clone()));
            map
        }
        Value::Object(map) => map.clone(),
        _ => return None,
    };
    let text_field = |field: &str| -> String {
        object
            .get(field)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let kind_raw = text_field("kind").trim().to_lowercase();
    let kind = if ALLOWED_KINDS.contains(&kind_raw.as_str()) {
        kind_raw
    } else {
        "unknown".to_string()
    };
    let key = text_field("key").trim().to_lowercase();
    let name = clean_text(&text_field("name"));
    let mut parent_appid = text_field("parent_appid").trim().to_string();
    if !parent_appid.is_empty() && !is_valid_id(&parent_appid) {
        parent_appid = String::new();
    }
    let mut parent_name = clean_text(&text_field("parent_name"));
    if ROOT_KINDS.contains(&kind.as_str()) {
        parent_appid = String::new();
        parent_name = String::new();
    }
    Some(ProviderEntry {
        key,
        name,
        kind,
        parent_appid,
        parent_name,
    })
}

fn clean_text(value: &str) -> String {
    let cleaned = value.replace(['\r', '\n'], " ");
    cleaned.trim().chars().take(160).collect()
}

fn comment(text: &str) -> String {
    let cleaned = text.replace(['\r', '\n'], " ");
    cleaned.trim().chars().take(180).collect()
}

fn line_with_comment(line: &str, text: &str) -> String {
    let text = comment(text);
    if text.is_empty() {
        line.to_string()
    } else {
        format!("{line} -- {text}")
    }
}
