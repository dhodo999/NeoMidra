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

//! Local save backup/restore helpers ported from `sff/cloud/cloud_saves.py`.
//! Remote providers (rclone / Google Drive) and save scanning stay with the
//! CLI/service layer.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use crate::hashing::md5_hex;

/// Internal folders excluded from backup scans.
pub const INTERNAL_FOLDERS: [&str; 2] = ["_restore_safety", "_steamidra_meta"];

/// True for backup folders that hold internal metadata/safety data.
pub fn is_internal_folder(name: &str) -> bool {
    INTERNAL_FOLDERS.contains(&name)
}

/// Classifies a save location string.
pub fn source_kind(location: &str) -> &'static str {
    let lower = location.to_lowercase();
    if lower.contains("steam userdata") {
        "steam_userdata"
    } else if lower.contains("ludusavi") {
        "ludusavi"
    } else if lower.contains("custom") {
        "custom"
    } else {
        "emulator"
    }
}

fn normalize_key_path(src: &str) -> String {
    if cfg!(windows) {
        src.replace('/', "\\").to_lowercase()
    } else {
        let mut out = String::new();
        let mut last_slash = false;
        for ch in src.chars() {
            if ch == '/' {
                if !last_slash {
                    out.push(ch);
                }
                last_slash = true;
            } else {
                out.push(ch);
                last_slash = false;
            }
        }
        out
    }
}

fn sanitize_key_part(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                ch
            }
        })
        .collect::<String>()
        .trim_matches(|ch| matches!(ch, ' ' | '.' | '_'))
        .to_string()
}

/// Builds a collision-free storage folder name for a save source.
pub fn safe_source_key(
    source_path: &str,
    location: &str,
    index: usize,
    used: &mut BTreeSet<String>,
) -> String {
    let src = source_path;
    let fallback_name = Path::new(src)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Save");
    let raw_loc = if location.is_empty() {
        fallback_name
    } else {
        location
    };
    let mut safe = sanitize_key_part(raw_loc);
    if safe.is_empty() {
        safe = "Save".to_string();
    }
    let digest = md5_hex(normalize_key_path(src).as_bytes());
    let digest = &digest[..8.min(digest.len())];
    let full = format!("{:02}_{}_{}", index + 1, safe, digest);
    let base: String = full.chars().take(100).collect();
    let mut candidate = base.clone();
    let mut bump = 2usize;
    while used.contains(&candidate.to_lowercase()) {
        let suffix = format!("_{bump}");
        let keep = 100usize.saturating_sub(suffix.len());
        let head: String = base.chars().take(keep).collect();
        candidate = format!("{head}{suffix}");
        bump += 1;
    }
    used.insert(candidate.to_lowercase());
    candidate
}

fn value_str(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn value_i64(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse::<i64>().unwrap_or(0),
        Some(Value::Bool(true)) => 1,
        _ => 0,
    }
}

fn truthy_str(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        Some(Value::Number(number)) if number.as_f64().is_some_and(|n| n != 0.0) => {
            Some(number.to_string())
        }
        Some(Value::Bool(true)) => Some("True".to_string()),
        _ => None,
    }
}

/// Expands environment variables and `~` in a path string.
pub fn normalize_path(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    let mut expanded = expand_vars(raw);
    if expanded == "~" || expanded.starts_with("~/") || expanded.starts_with("~\\") {
        let home = std::env::var("HOME")
            .ok()
            .or_else(|| std::env::var("USERPROFILE").ok())
            .or_else(|| {
                let drive = std::env::var("HOMEDRIVE").ok()?;
                let path = std::env::var("HOMEPATH").ok()?;
                Some(format!("{drive}{path}"))
            });
        if let Some(home) = home {
            let rest = expanded
                .trim_start_matches('~')
                .trim_start_matches(['/', '\\']);
            expanded = if rest.is_empty() {
                home
            } else {
                format!(
                    "{}{}{rest}",
                    home.trim_end_matches(['/', '\\']),
                    std::path::MAIN_SEPARATOR
                )
            };
        }
    }
    Some(PathBuf::from(expanded))
}

fn is_var_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn expand_vars(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '$' && i + 1 < chars.len() && is_var_char(chars[i + 1]) {
            let start = i + 1;
            let mut end = start;
            while end < chars.len() && is_var_char(chars[end]) {
                end += 1;
            }
            let name: String = chars[start..end].iter().collect();
            if let Ok(value) = std::env::var(&name) {
                out.push_str(&value);
            } else {
                out.extend(&chars[i..end]);
            }
            i = end;
            continue;
        }
        if ch == '%' {
            let start = i + 1;
            let mut end = start;
            while end < chars.len() && is_var_char(chars[end]) {
                end += 1;
            }
            if end > start && end < chars.len() && chars[end] == '%' {
                let name: String = chars[start..end].iter().collect();
                if let Ok(value) = std::env::var(&name) {
                    out.push_str(&value);
                } else {
                    out.extend(&chars[i..=end]);
                }
                i = end + 1;
                continue;
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

/// Normalizes a save entry's sources list.
pub fn entry_sources(entry: &Value) -> Vec<Value> {
    if let Some(raw_sources) = entry.get("sources").and_then(Value::as_array)
        && !raw_sources.is_empty()
    {
        let mut used: BTreeSet<String> = BTreeSet::new();
        let mut out: Vec<Value> = Vec::new();
        let entry_location = entry.get("location");
        for (idx, source) in raw_sources.iter().enumerate() {
            let Some(source_obj) = source.as_object() else {
                continue;
            };
            let source_path = value_str(source_obj.get("source_path"));
            if source_path.is_empty() {
                continue;
            }
            let location = truthy_str(source_obj.get("location"))
                .or_else(|| truthy_str(entry_location))
                .unwrap_or_else(|| "Save".to_string());
            let explicit_storage = value_str(source_obj.get("storage_path"));
            let storage_path = if !explicit_storage.is_empty() {
                used.insert(explicit_storage.to_lowercase());
                explicit_storage
            } else {
                safe_source_key(&source_path, &location, idx, &mut used)
            };
            let kind = truthy_str(source_obj.get("kind"))
                .unwrap_or_else(|| source_kind(&location).to_string());
            let folder_name = value_str(source_obj.get("folder_name"));
            let file_count = value_i64(source_obj.get("file_count"));
            let mut map = Map::new();
            map.insert("source_path".to_string(), Value::String(source_path));
            map.insert("kind".to_string(), Value::String(kind));
            map.insert("location".to_string(), Value::String(location));
            map.insert("folder_name".to_string(), Value::String(folder_name));
            map.insert("file_count".to_string(), json!(file_count));
            map.insert("storage_path".to_string(), Value::String(storage_path));
            out.push(Value::Object(map));
        }
        if !out.is_empty() {
            return out;
        }
    }
    let source_path = value_str(entry.get("source_path"));
    let location = truthy_str(entry.get("location")).unwrap_or_else(|| "Save".to_string());
    let kind = source_kind(&location).to_string();
    let mut used = BTreeSet::new();
    let storage_path = if source_path.is_empty() {
        String::new()
    } else {
        safe_source_key(&source_path, &location, 0, &mut used)
    };
    let mut map = Map::new();
    map.insert("source_path".to_string(), Value::String(source_path));
    map.insert("kind".to_string(), Value::String(kind));
    map.insert("location".to_string(), Value::String(location));
    map.insert(
        "folder_name".to_string(),
        Value::String(value_str(entry.get("folder_name"))),
    );
    map.insert(
        "file_count".to_string(),
        json!(value_i64(entry.get("file_count"))),
    );
    map.insert("storage_path".to_string(), Value::String(storage_path));
    vec![Value::Object(map)]
}

/// Groups scan results by app id (or normalized path) and merges sources.
pub fn group_save_entries(results: &[Value]) -> Vec<Value> {
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for entry in results {
        let source_path = value_str(entry.get("source_path"));
        if source_path.is_empty() {
            continue;
        }
        let key = match entry.get("app_id") {
            None | Some(Value::Null) => format!("path:{}", normalize_key_path(&source_path)),
            Some(_) => {
                let id_value = entry.get("app_id").cloned().unwrap_or(Value::Null);
                let id_text = value_str(Some(&id_value));
                format!("appid:{id_text}")
            }
        };
        if let Some((_, entries)) = groups.iter_mut().find(|(existing, _)| *existing == key) {
            entries.push(entry.clone());
        } else {
            groups.push((key, vec![entry.clone()]));
        }
    }
    let mut output = Vec::new();
    for (_, entries) in groups {
        let first = &entries[0];
        let mut sources: Vec<Value> = Vec::new();
        let mut seen_paths: BTreeSet<String> = BTreeSet::new();
        let mut used_storage: BTreeSet<String> = BTreeSet::new();
        for entry in &entries {
            let source_path = value_str(entry.get("source_path"));
            let norm = normalize_key_path(&source_path);
            if source_path.is_empty() || seen_paths.contains(&norm) {
                continue;
            }
            seen_paths.insert(norm);
            let location = truthy_str(entry.get("location")).unwrap_or_else(|| "Save".to_string());
            let storage_path =
                safe_source_key(&source_path, &location, sources.len(), &mut used_storage);
            let mut map = Map::new();
            map.insert("source_path".to_string(), Value::String(source_path));
            map.insert(
                "kind".to_string(),
                Value::String(source_kind(&location).to_string()),
            );
            map.insert("location".to_string(), Value::String(location));
            map.insert(
                "folder_name".to_string(),
                Value::String(value_str(entry.get("folder_name"))),
            );
            map.insert(
                "file_count".to_string(),
                json!(value_i64(entry.get("file_count"))),
            );
            map.insert("storage_path".to_string(), Value::String(storage_path));
            sources.push(Value::Object(map));
        }
        if sources.is_empty() {
            continue;
        }
        let Some(first_obj) = first.as_object() else {
            continue;
        };
        let mut merged = first_obj.clone();
        let total_files: i64 = sources
            .iter()
            .map(|source| value_i64(source.get("file_count")))
            .sum();
        let first_source_path = value_str(sources[0].get("source_path"));
        merged.insert("location".to_string(), Value::String("Games".to_string()));
        merged.insert("source_path".to_string(), Value::String(first_source_path));
        merged.insert("file_count".to_string(), json!(total_files));
        merged.insert("sources".to_string(), Value::Array(sources));
        output.push(Value::Object(merged));
    }
    output
}

/// Resolves a numeric or named save folder into `(app_id, name, label)`.
pub fn resolve_game_name(
    folder_name: &str,
    name_map_cache: Option<&BTreeMap<u64, String>>,
    all_games_db: Option<&BTreeMap<u64, String>>,
    fix_cache_lookup: &dyn Fn(u64) -> Option<String>,
) -> (Option<u64>, String, String) {
    let all_digits = !folder_name.is_empty() && folder_name.bytes().all(|b| b.is_ascii_digit());
    if all_digits {
        let Ok(app_id) = folder_name.parse::<u64>() else {
            return (None, folder_name.to_string(), sanitize_name(folder_name));
        };
        let mut name = name_map_cache
            .and_then(|cache| cache.get(&app_id))
            .cloned()
            .filter(|value| !value.is_empty());
        if name.is_none() {
            name = all_games_db
                .and_then(|db| db.get(&app_id))
                .cloned()
                .filter(|value| !value.is_empty());
        }
        if name.is_none() {
            name = fix_cache_lookup(app_id).filter(|value| !value.is_empty());
        }
        let game_name = name.unwrap_or_else(|| format!("App {app_id}"));
        let sanitized = sanitize_name(&game_name);
        (Some(app_id), game_name, format!("{app_id} - {sanitized}"))
    } else {
        (None, folder_name.to_string(), sanitize_name(folder_name))
    }
}

fn sanitize_name(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                ch
            }
        })
        .collect()
}

/// Builds the schema-2 metadata object for a backup entry.
pub fn entry_meta(entry: &Value, sources: &[Value], now_iso: &str) -> Value {
    let first_source_path = sources
        .first()
        .map(|source| value_str(source.get("source_path")))
        .unwrap_or_default();
    let app_id = entry.get("app_id").cloned().unwrap_or(Value::Null);
    let game_name = entry
        .get("game_name")
        .cloned()
        .unwrap_or_else(|| Value::String(String::new()));
    let location = truthy_str(entry.get("location")).unwrap_or_else(|| "Games".to_string());
    let mut map = Map::new();
    map.insert("schema_version".to_string(), json!(2));
    map.insert("app_id".to_string(), app_id);
    map.insert("game_name".to_string(), game_name);
    map.insert("source_path".to_string(), Value::String(first_source_path));
    map.insert("location".to_string(), Value::String(location));
    map.insert(
        "backed_up_at".to_string(),
        Value::String(now_iso.to_string()),
    );
    map.insert("sources".to_string(), Value::Array(sources.to_vec()));
    Value::Object(map)
}

fn copy_file_with_times(src: &Path, target: &Path) -> io::Result<()> {
    fs::copy(src, target)?;
    let modified: SystemTime = fs::metadata(src)?.modified()?;
    let file = fs::File::options().write(true).open(target)?;
    file.set_times(fs::FileTimes::new().set_modified(modified))?;
    Ok(())
}

fn collect_files(root: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if !root.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(root)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_files(&path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn copy_source_to_dest(src: &Path, dest: &Path) -> io::Result<(usize, usize)> {
    let mut files = Vec::new();
    if src.is_file() {
        files.push(src.to_path_buf());
    } else {
        collect_files(src, &mut files)?;
    }
    let mut copied = 0usize;
    let mut skipped = 0usize;
    for file in files {
        let rel = file.strip_prefix(src).unwrap_or(&file).to_path_buf();
        let rel = if rel.as_os_str().is_empty() {
            PathBuf::from(file.file_name().unwrap_or_default())
        } else {
            rel
        };
        let target = dest.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        if target.exists() {
            let src_meta = fs::metadata(&file)?;
            let dst_meta = fs::metadata(&target)?;
            let src_mtime = src_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let dst_mtime = dst_meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if src_meta.len() == dst_meta.len() && src_mtime <= dst_mtime {
                skipped += 1;
                continue;
            }
        }
        copy_file_with_times(&file, &target)?;
        copied += 1;
    }
    Ok((copied, skipped))
}

/// Backs up a save entry locally under `<dest_root>/SteaMidraAllSaves/<label>/`.
pub fn backup_save_location_local(
    entry: &Value,
    dest_root: &Path,
    now_iso: &str,
    log: &dyn Fn(&str),
) -> Option<String> {
    let label = value_str(entry.get("label"));
    let dest_root_norm = normalize_path(&dest_root.to_string_lossy());
    let Some(dest_root_norm) = dest_root_norm else {
        log(&format!(
            "[!] Invalid destination root: {}",
            dest_root.display()
        ));
        return None;
    };
    let dest = dest_root_norm.join("SteaMidraAllSaves").join(&label);
    if let Err(err) = fs::create_dir_all(&dest) {
        log(&format!("  [FAIL] {label}: {err}"));
        return None;
    }
    let mut total_copied = 0usize;
    let mut total_skipped = 0usize;
    let mut meta_sources: Vec<Value> = Vec::new();
    for source in entry_sources(entry) {
        let raw_path = value_str(source.get("source_path"));
        let Some(src) = normalize_path(&raw_path) else {
            log(&format!("  [!] Source not found: {raw_path}"));
            continue;
        };
        if !src.exists() {
            log(&format!("  [!] Source not found: {raw_path}"));
            continue;
        }
        let storage_path = value_str(source.get("storage_path"));
        let payload = dest.join(storage_path);
        let (copied, skipped) = match copy_source_to_dest(&src, &payload) {
            Ok(counts) => counts,
            Err(err) => {
                log(&format!("  [FAIL] {label}: {err}"));
                return None;
            }
        };
        total_copied += copied;
        total_skipped += skipped;
        let mut saved = source.clone();
        if let Some(obj) = saved.as_object_mut() {
            obj.insert(
                "source_path".to_string(),
                Value::String(src.display().to_string()),
            );
        }
        meta_sources.push(saved);
    }
    if meta_sources.is_empty() {
        log(&format!("  [FAIL] No valid sources to back up: {label}"));
        return None;
    }
    let meta = entry_meta(entry, &meta_sources, now_iso);
    let meta_text = match serde_json::to_string_pretty(&meta) {
        Ok(text) => text,
        Err(err) => {
            log(&format!("  [FAIL] {label}: {err}"));
            return None;
        }
    };
    if let Err(err) = fs::write(dest.join("steamidra_meta.json"), meta_text) {
        log(&format!("  [FAIL] {label}: {err}"));
        return None;
    }
    if total_skipped > 0 {
        log(&format!(
            "  Backed up {total_copied} file(s), skipped {total_skipped} unchanged: {label}"
        ));
    } else {
        log(&format!("  Backed up {total_copied} file(s): {label}"));
    }
    Some(dest.display().to_string())
}

fn parse_game_dir_local(game_dir: &Path) -> Option<Value> {
    let meta_file = game_dir.join("steamidra_meta.json");
    if !meta_file.exists() {
        return None;
    }
    let text = fs::read_to_string(&meta_file).ok()?;
    let meta: Value = serde_json::from_str(&text).ok()?;
    let schema = meta.get("schema_version").cloned().unwrap_or(json!(1));
    let source_path = if schema.as_i64() == Some(2) {
        meta.get("sources")
            .and_then(Value::as_array)
            .and_then(|sources| sources.first())
            .and_then(|source| source.get("source_path"))
            .map(|value| value_str(Some(value)))
            .unwrap_or_else(|| value_str(meta.get("source_path")))
    } else {
        value_str(meta.get("source_path"))
    };
    let folder_name = game_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let app_id = meta.get("app_id").cloned().unwrap_or(Value::Null);
    let game_name = meta
        .get("game_name")
        .cloned()
        .unwrap_or_else(|| Value::String(folder_name.clone()));
    let sources = meta
        .get("sources")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let backed_up_at = meta
        .get("backed_up_at")
        .cloned()
        .unwrap_or_else(|| Value::String(String::new()));
    let mut map = Map::new();
    map.insert(
        "folder_path".to_string(),
        Value::String(game_dir.display().to_string()),
    );
    map.insert("folder_name".to_string(), Value::String(folder_name));
    map.insert("app_id".to_string(), app_id);
    map.insert("game_name".to_string(), game_name);
    map.insert("source_path".to_string(), Value::String(source_path));
    map.insert("sources".to_string(), sources);
    map.insert("schema_version".to_string(), schema);
    map.insert("backed_up_at".to_string(), backed_up_at);
    Some(Value::Object(map))
}

fn sorted_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// Scans a local backup root in flat and legacy layouts.
pub fn scan_backup_root_local(backup_root: &Path) -> Value {
    let root = backup_root.join("SteaMidraAllSaves");
    if !root.exists() {
        return json!({});
    }
    let mut all_games: Vec<Value> = Vec::new();
    for item in sorted_dirs(&root) {
        let Some(name) = item.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if is_internal_folder(name) || name == "Games" {
            continue;
        }
        if let Some(parsed) = parse_game_dir_local(&item) {
            all_games.push(parsed);
        }
    }
    let legacy_dir = root.join("Games");
    if legacy_dir.is_dir() {
        for item in sorted_dirs(&legacy_dir) {
            let Some(name) = item.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if is_internal_folder(name) {
                continue;
            }
            if let Some(parsed) = parse_game_dir_local(&item) {
                all_games.push(parsed);
            }
        }
    }
    if all_games.is_empty() {
        return json!({});
    }
    let mut root_map = Map::new();
    root_map.insert(
        "folder_path".to_string(),
        Value::String(root.display().to_string()),
    );
    root_map.insert("games".to_string(), Value::Array(all_games));
    let mut result = Map::new();
    result.insert("All Backups".to_string(), Value::Object(root_map));
    Value::Object(result)
}

/// Sanitized game label used for safety backup folders.
pub fn restore_game_label(game_entry: &Value) -> String {
    let raw = truthy_str(game_entry.get("folder_name"))
        .or_else(|| truthy_str(game_entry.get("label")))
        .or_else(|| truthy_str(game_entry.get("game_name")))
        .or_else(|| truthy_str(game_entry.get("app_id")))
        .unwrap_or_else(|| "unknown".to_string());
    let safe = raw
        .chars()
        .map(|ch| {
            if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                ch
            }
        })
        .collect::<String>()
        .trim_matches(|ch| matches!(ch, ' ' | '.' | '_'))
        .to_string();
    if safe.is_empty() {
        "unknown".to_string()
    } else {
        safe
    }
}

/// Resolves the `_restore_safety` folder for a game entry.
pub fn safety_root_for_entry(game_entry: &Value, default_backup_root: &Path) -> PathBuf {
    if let Some(folder_path) = truthy_str(game_entry.get("folder_path")) {
        let raw = PathBuf::from(folder_path);
        let absolute = std::path::absolute(&raw).unwrap_or(raw);
        for candidate in absolute.ancestors() {
            if candidate.file_name().and_then(|name| name.to_str()) == Some("SteaMidraAllSaves") {
                return candidate.join("_restore_safety");
            }
        }
    }
    default_backup_root
        .join("SteaMidraAllSaves")
        .join("_restore_safety")
}

fn parent_is_writable(parent: &Path) -> bool {
    if !parent.is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(parent)
            .map(|meta| meta.permissions().mode() & 0o222 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        fs::metadata(parent)
            .map(|meta| !meta.permissions().readonly())
            .unwrap_or(false)
    }
}

/// True when `dest` exists as a directory or can be created under a writable parent.
pub fn target_can_be_created(dest: &Path) -> bool {
    if dest.exists() {
        return dest.is_dir();
    }
    let mut parent = dest.parent();
    while let Some(current) = parent {
        if current.exists() {
            return parent_is_writable(current);
        }
        let next = current.parent();
        if next == Some(current) {
            break;
        }
        parent = next;
    }
    false
}

/// Builds a per-source restore result object.
pub fn restore_result(source: &Value, ok: bool, message: &str) -> Value {
    let kind = truthy_str(source.get("kind")).unwrap_or_else(|| "unknown".to_string());
    let location = value_str(source.get("location"));
    json!({
        "source_path": value_str(source.get("source_path")),
        "kind": kind,
        "location": location,
        "ok": ok,
        "message": message,
    })
}

/// Resolves the backup payload folder for a source entry.
pub fn payload_for_source(backup_path: &Path, source: &Value) -> PathBuf {
    let storage_path = value_str(source.get("storage_path")).trim().to_string();
    if !storage_path.is_empty() {
        return backup_path.join(storage_path);
    }
    let source_path = value_str(source.get("source_path"));
    let name = Path::new(&source_path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    backup_path.join(name)
}

fn copy_tree(src: &Path, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    let mut entries: Vec<PathBuf> = fs::read_dir(src)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let target = dest.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            copy_tree(&path, &target)?;
        } else if path.is_file() {
            copy_file_with_times(&path, &target)?;
        }
    }
    Ok(())
}

/// Copies an existing destination into the safety backup tree.
pub fn ensure_safety_backup(
    dest_path: &Path,
    safety_base: &Path,
    game_label: &str,
    timestamp: &str,
    log: &dyn Fn(&str),
) -> bool {
    if !dest_path.exists() {
        return true;
    }
    let digest = md5_hex(dest_path.to_string_lossy().as_bytes());
    let src_hash = &digest[..8.min(digest.len())];
    let safety = safety_base.join(timestamp).join(game_label).join(src_hash);
    match (|| -> io::Result<()> {
        fs::create_dir_all(&safety)?;
        copy_tree(dest_path, &safety)
    })() {
        Ok(()) => {
            log(&format!("Safety backup -> {}", safety.display()));
            true
        }
        Err(err) => {
            log(&format!(
                "[FAIL] Safety backup failed for {}: {err}",
                dest_path.display()
            ));
            false
        }
    }
}

/// Copies a backup payload into a destination, skipping metadata files.
pub fn copy_restore_payload(src: &Path, dest: &Path) -> io::Result<usize> {
    fs::create_dir_all(dest)?;
    let mut files = Vec::new();
    if src.is_dir() {
        collect_files(src, &mut files)?;
    } else if src.is_file() {
        files.push(src.to_path_buf());
    }
    let mut restored = 0usize;
    for file in files {
        if file.file_name().and_then(|name| name.to_str()) == Some("steamidra_meta.json") {
            continue;
        }
        let rel = file.strip_prefix(src).unwrap_or(&file).to_path_buf();
        let rel = if rel.as_os_str().is_empty() {
            PathBuf::from(file.file_name().unwrap_or_default())
        } else {
            rel
        };
        let target = dest.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        copy_file_with_times(&file, &target)?;
        restored += 1;
    }
    Ok(restored)
}

fn restore_multi_source_entry(
    backup_dir: &Path,
    sources: &[Value],
    log: &dyn Fn(&str),
    safety_base: &Path,
    game_label: &str,
    timestamp: &str,
) -> Vec<Value> {
    let mut checks: Vec<(usize, Value, PathBuf, PathBuf)> = Vec::new();
    let mut results: Vec<Option<Value>> = vec![None; sources.len()];
    for (idx, raw_source) in sources.iter().enumerate() {
        let source = if raw_source.is_object() {
            raw_source.clone()
        } else {
            json!({"source_path": ""})
        };
        let source_path_raw = value_str(source.get("source_path"));
        let dest = normalize_path(&source_path_raw);
        let payload = payload_for_source(backup_dir, &source);
        let Some(dest) = dest else {
            results[idx] = Some(restore_result(&source, false, "Invalid source_path."));
            continue;
        };
        if !payload.exists() {
            let payload_name = payload
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_string();
            results[idx] = Some(restore_result(
                &source,
                false,
                &format!("Backup payload not found: {payload_name}"),
            ));
            continue;
        }
        if !target_can_be_created(&dest) {
            results[idx] = Some(restore_result(
                &source,
                false,
                "Target path is not writable or creatable.",
            ));
            continue;
        }
        checks.push((idx, source, payload, dest));
    }
    for (idx, source, payload, dest) in checks {
        if !ensure_safety_backup(dest.as_path(), safety_base, game_label, timestamp, log) {
            results[idx] = Some(restore_result(&source, false, "Safety backup failed."));
            continue;
        }
        match copy_restore_payload(&payload, &dest) {
            Ok(restored) => {
                log(&format!(
                    "Restored {restored} file(s) to {}",
                    dest.display()
                ));
                results[idx] = Some(restore_result(
                    &source,
                    true,
                    &format!("Restored {restored} file(s)."),
                ));
            }
            Err(err) => {
                results[idx] = Some(restore_result(&source, false, &err.to_string()));
            }
        }
    }
    results.into_iter().flatten().collect()
}

/// Summarizes per-source restore results into `(ok, message)`.
pub fn restore_summary(results: &[Value]) -> (bool, String) {
    let total = results.len();
    let ok_count = results
        .iter()
        .filter(|result| result.get("ok").and_then(Value::as_bool) == Some(true))
        .count();
    if total == 0 {
        return (false, "No save locations were restored.".to_string());
    }
    let mut msg = format!("Restored {ok_count} of {total} save location(s).");
    if ok_count != total {
        let details: Vec<String> = results
            .iter()
            .filter(|result| result.get("ok").and_then(Value::as_bool) != Some(true))
            .map(|result| {
                format!(
                    "{}: {}",
                    value_str(result.get("source_path")),
                    value_str(result.get("message"))
                )
            })
            .collect();
        let joined = details.join("; ");
        if !joined.is_empty() {
            msg.push_str(&format!(" Failures: {joined}"));
        }
    }
    (ok_count == total, msg)
}

/// Schema version of a backup entry rendered as text.
pub fn schema_version(game_entry: &Value) -> String {
    let raw = game_entry
        .get("schema_version")
        .cloned()
        .unwrap_or(json!(1));
    match raw {
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                int.to_string()
            } else if let Some(float) = number.as_f64() {
                (float as i64).to_string()
            } else {
                number.to_string()
            }
        }
        Value::String(text) => {
            let trimmed = text.trim();
            if let Ok(int) = trimmed.parse::<i64>() {
                int.to_string()
            } else if let Ok(float) = trimmed.parse::<f64>()
                && float.fract() == 0.0
                && float.is_finite()
            {
                (float as i64).to_string()
            } else {
                text
            }
        }
        Value::Bool(flag) => {
            if flag {
                "1".to_string()
            } else {
                "0".to_string()
            }
        }
        other => other.to_string(),
    }
}

fn do_restore_copy(
    src: &Path,
    dest: &Path,
    log: &dyn Fn(&str),
    safety_base: &Path,
    game_label: &str,
    source: &Value,
    timestamp: &str,
) -> Value {
    if !target_can_be_created(dest) {
        return restore_result(source, false, "Target path is not writable or creatable.");
    }
    if !ensure_safety_backup(dest, safety_base, game_label, timestamp, log) {
        return restore_result(source, false, "Safety backup failed.");
    }
    match copy_restore_payload(src, dest) {
        Ok(restored) => {
            log(&format!(
                "Restored {restored} file(s) to {}",
                dest.display()
            ));
            restore_result(source, true, &format!("Restored {restored} file(s)."))
        }
        Err(err) => {
            log(&format!("[FAIL] Restore copy failed: {err}"));
            restore_result(source, false, &err.to_string())
        }
    }
}

/// Restores a locally backed-up save entry to its recorded source paths.
pub fn restore_save_entry(
    game_entry: &Value,
    default_backup_root: &Path,
    timestamp: &str,
    log: &dyn Fn(&str),
) -> Value {
    let sv = schema_version(game_entry);
    if sv != "1" && sv != "2" {
        let msg = format!("[FAIL] Unsupported backup schema_version={sv}. Cannot restore.");
        log(&msg);
        return json!({"ok": false, "message": msg, "results": []});
    }
    let safety_base = safety_root_for_entry(game_entry, default_backup_root);
    let game_label = restore_game_label(game_entry);
    let folder_path = truthy_str(game_entry.get("folder_path"));
    let Some(folder_path) = folder_path else {
        let msg = "[FAIL] Restore failed: No folder_path, rclone_path, or folder_id in entry.";
        log(msg);
        return json!({
            "ok": false,
            "message": "No folder_path, rclone_path, or folder_id in entry.",
            "results": []
        });
    };
    let src_root = PathBuf::from(&folder_path);
    if !src_root.exists() {
        let message = format!("Backup folder not found: {}", src_root.display());
        log(&format!("[FAIL] Restore failed: {message}"));
        return json!({"ok": false, "message": message, "results": []});
    }
    let results: Vec<Value> = if sv == "2" {
        let sources = game_entry.get("sources").and_then(Value::as_array);
        let Some(sources) = sources.filter(|sources| !sources.is_empty()) else {
            let msg = "[FAIL] schema_version 2 backup has no sources.";
            log(msg);
            return json!({"ok": false, "message": msg, "results": []});
        };
        restore_multi_source_entry(
            &src_root,
            sources,
            log,
            &safety_base,
            &game_label,
            timestamp,
        )
    } else {
        let raw_dest = value_str(game_entry.get("source_path"));
        let Some(dest) = normalize_path(&raw_dest) else {
            let msg = "[FAIL] No valid source_path in entry, cannot restore.";
            log(msg);
            return json!({"ok": false, "message": "No valid source_path.", "results": []});
        };
        let source = json!({
            "source_path": raw_dest,
            "kind": "legacy",
            "location": value_str(game_entry.get("location")),
        });
        vec![do_restore_copy(
            &src_root,
            &dest,
            log,
            &safety_base,
            &game_label,
            &source,
            timestamp,
        )]
    };
    let (ok, msg) = restore_summary(&results);
    log(&msg);
    json!({"ok": ok, "message": msg, "results": results})
}

/// Restores a backup entry whose payload lives in Google Drive (`folder_id`).
pub fn restore_drive_entry(
    game_entry: &Value,
    client: &dyn crate::google_drive::DriveClient,
    temp_root: &Path,
    default_backup_root: &Path,
    timestamp: &str,
    log: &dyn Fn(&str),
) -> Value {
    let folder_id = truthy_str(game_entry.get("folder_id"));
    let Some(folder_id) = folder_id else {
        let msg = "No folder_id in entry.";
        log(&format!("[FAIL] Restore failed: {msg}"));
        return json!({"ok": false, "message": msg, "results": []});
    };
    static DRIVE_RESTORE_COUNTER: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);
    let counter = DRIVE_RESTORE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = temp_root.join(format!(
        "steamidra_restore_{}_{}",
        std::process::id(),
        counter
    ));
    if let Err(err) = fs::create_dir_all(&tmp) {
        let msg = format!("Restore failed: {err}");
        log(&format!("[FAIL] {msg}"));
        return json!({"ok": false, "message": msg, "results": []});
    }
    log("Downloading from Google Drive...");
    if !crate::google_drive::download_folder(client, &folder_id, &tmp, log) {
        let _ = fs::remove_dir_all(&tmp);
        let msg = "Download failed.";
        log(&format!("[FAIL] Restore failed: {msg}"));
        return json!({"ok": false, "message": msg, "results": []});
    }
    let mut entry = game_entry.clone();
    if let Some(object) = entry.as_object_mut() {
        object.insert(
            "folder_path".to_string(),
            Value::String(tmp.display().to_string()),
        );
    }
    let result = restore_save_entry(&entry, default_backup_root, timestamp, log);
    let _ = fs::remove_dir_all(&tmp);
    result
}

static GDRIVE_META_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Uploads a save entry to Google Drive using the injected Drive client.
pub fn backup_save_location_gdrive(
    entry: &Value,
    client: &dyn crate::google_drive::DriveClient,
    backup_root_id: &str,
    now_iso: &str,
    log: &dyn Fn(&str),
    folder_cache: Option<&mut BTreeMap<(String, String), String>>,
) -> bool {
    let mut local_fc: BTreeMap<(String, String), String> = match folder_cache.as_deref() {
        Some(cache) => cache.clone(),
        None => BTreeMap::new(),
    };
    let label = value_str(entry.get("label"));
    let Some(game_folder_id) =
        crate::google_drive::get_or_create_folder(client, &label, backup_root_id)
    else {
        log(&format!(
            "  [FAIL] Could not create Drive folder for {label}"
        ));
        return false;
    };
    let mut meta_sources: Vec<Value> = Vec::new();
    for source in entry_sources(entry) {
        let raw_path = value_str(source.get("source_path"));
        let Some(src) = normalize_path(&raw_path) else {
            log(&format!("  [!] Source not found: {raw_path}"));
            continue;
        };
        if !src.exists() {
            log(&format!("  [!] Source not found: {raw_path}"));
            continue;
        }
        let storage = value_str(source.get("storage_path"));
        crate::google_drive::upload_folder(
            client,
            &src,
            &game_folder_id,
            log,
            &mut local_fc,
            Some(&storage),
        );
        let mut saved = source.clone();
        if let Some(obj) = saved.as_object_mut() {
            obj.insert(
                "source_path".to_string(),
                Value::String(src.display().to_string()),
            );
        }
        meta_sources.push(saved);
    }
    if meta_sources.is_empty() {
        log(&format!("  [FAIL] No valid sources to upload: {label}"));
        return false;
    }
    let meta = entry_meta(entry, &meta_sources, now_iso);
    let counter = GDRIVE_META_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_dir =
        std::env::temp_dir().join(format!("steamidra_meta_{}_{}", std::process::id(), counter));
    if fs::create_dir_all(&tmp_dir).is_ok() {
        let meta_path = tmp_dir.join("steamidra_meta.json");
        let text = serde_json::to_string_pretty(&meta).unwrap_or_else(|_| "{}".to_string());
        if fs::write(&meta_path, text).is_ok() {
            crate::google_drive::upload_file_replace(client, &meta_path, &game_folder_id, log);
        }
        let _ = fs::remove_dir_all(&tmp_dir);
    }
    crate::google_drive::write_backup_meta(client, backup_root_id, "Games", &label, &meta, log);
    if let Some(cache) = folder_cache {
        *cache = local_fc;
    }
    log(&format!("  Synced to Drive: {label}"));
    true
}

/// Builds the rclone copy command for one save source folder.
pub fn rclone_backup_command(rclone_exe: &str, src: &Path, remote_path: &str) -> Vec<String> {
    vec![
        rclone_exe.to_string(),
        "copy".to_string(),
        src.display().to_string(),
        remote_path.to_string(),
        "--update".to_string(),
        "--transfers".to_string(),
        "9".to_string(),
        "--checkers".to_string(),
        "18".to_string(),
        "--create-empty-src-dirs".to_string(),
        "--fast-list".to_string(),
    ]
}

/// Builds the rclone copyto command for the backup metadata file.
pub fn rclone_backup_meta_command(
    rclone_exe: &str,
    meta_file: &Path,
    remote_path: &str,
) -> Vec<String> {
    vec![
        rclone_exe.to_string(),
        "copyto".to_string(),
        meta_file.display().to_string(),
        format!("{remote_path}/steamidra_meta.json"),
        "--no-update-modtime".to_string(),
    ]
}

/// Builds the rclone command that downloads only metadata for scanning.
pub fn rclone_scan_command(rclone_exe: &str, remote_dest: &str, local_tmp: &Path) -> Vec<String> {
    let remote_root = format!("{}/SteaMidraAllSaves", remote_dest.trim_end_matches('/'));
    vec![
        rclone_exe.to_string(),
        "copy".to_string(),
        remote_root,
        local_tmp.display().to_string(),
        "--include".to_string(),
        "steamidra_meta.json".to_string(),
        "--fast-list".to_string(),
        "--transfers".to_string(),
        "10".to_string(),
    ]
}

/// Builds the rclone command that downloads a backup payload for restore.
pub fn rclone_restore_download_command(
    rclone_exe: &str,
    rclone_path: &str,
    local_tmp: &Path,
) -> Vec<String> {
    vec![
        rclone_exe.to_string(),
        "copy".to_string(),
        rclone_path.to_string(),
        local_tmp.display().to_string(),
        "--exclude".to_string(),
        "steamidra_meta.json".to_string(),
        "--transfers".to_string(),
        "10".to_string(),
        "--fast-list".to_string(),
    ]
}

fn parse_meta_value(meta: &Value, key: &str) -> Value {
    meta.get(key).cloned().unwrap_or(Value::Null)
}

fn parse_remote_game_dir(
    game_dir: &Path,
    remote_root: &str,
    prefix_in_remote: &str,
) -> Option<Value> {
    let meta_file = game_dir.join("steamidra_meta.json");
    if !meta_file.exists() {
        return None;
    }
    let text = fs::read_to_string(&meta_file).ok()?;
    let meta: Value = serde_json::from_str(&text).ok()?;
    let folder_name = game_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    let suffix = format!("{prefix_in_remote}{folder_name}");
    let game_remote = format!("{remote_root}/{suffix}");
    let sv = meta.get("schema_version").cloned().unwrap_or(json!(1));
    let source_path = if sv == json!(2) {
        meta.get("sources")
            .and_then(Value::as_array)
            .and_then(|sources| sources.first())
            .and_then(|source| source.get("source_path"))
            .map(|value| value_str(Some(value)))
            .unwrap_or_else(|| value_str(meta.get("source_path")))
    } else {
        value_str(meta.get("source_path"))
    };
    let game_name = meta
        .get("game_name")
        .cloned()
        .unwrap_or_else(|| Value::String(folder_name.clone()));
    let mut map = Map::new();
    map.insert(
        "folder_path".to_string(),
        Value::String(game_remote.clone()),
    );
    map.insert("folder_name".to_string(), Value::String(folder_name));
    map.insert("app_id".to_string(), parse_meta_value(&meta, "app_id"));
    map.insert("game_name".to_string(), game_name);
    map.insert("source_path".to_string(), Value::String(source_path));
    map.insert(
        "sources".to_string(),
        meta.get("sources")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    map.insert("schema_version".to_string(), sv);
    map.insert(
        "backed_up_at".to_string(),
        meta.get("backed_up_at")
            .cloned()
            .unwrap_or_else(|| Value::String(String::new())),
    );
    map.insert("rclone_path".to_string(), Value::String(game_remote));
    Some(Value::Object(map))
}

/// Parses a downloaded rclone metadata tree into the backup listing structure.
pub fn scan_backup_root_rclone_dir(downloaded_root: &Path, remote_root: &str) -> Value {
    if !downloaded_root.exists() {
        return json!({});
    }
    let mut all_games: Vec<Value> = Vec::new();
    for item in sorted_dirs(downloaded_root) {
        let Some(name) = item.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if is_internal_folder(name) || name == "Games" {
            continue;
        }
        if let Some(parsed) = parse_remote_game_dir(&item, remote_root, "") {
            all_games.push(parsed);
        }
    }
    let legacy_dir = downloaded_root.join("Games");
    if legacy_dir.is_dir() {
        for item in sorted_dirs(&legacy_dir) {
            let Some(name) = item.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if is_internal_folder(name) {
                continue;
            }
            if let Some(parsed) = parse_remote_game_dir(&item, remote_root, "Games/") {
                all_games.push(parsed);
            }
        }
    }
    if all_games.is_empty() {
        return json!({});
    }
    json!({
        "All Backups": {
            "folder_path": remote_root,
            "games": all_games,
        }
    })
}

/// Uploads a save entry via an injected rclone runner.
#[allow(clippy::too_many_arguments)]
pub fn backup_save_location_rclone(
    entry: &Value,
    rclone_exe: &str,
    remote_dest: &str,
    now_iso: &str,
    run: &dyn Fn(&[String]) -> (i32, String),
    log: &dyn Fn(&str),
) -> bool {
    let label = value_str(entry.get("label"));
    let remote_path = format!(
        "{}/SteaMidraAllSaves/{label}",
        remote_dest.trim_end_matches('/')
    );
    let mut meta_sources: Vec<Value> = Vec::new();
    for source in entry_sources(entry) {
        let raw_path = value_str(source.get("source_path"));
        let Some(src) = normalize_path(&raw_path) else {
            log(&format!("  [!] Source not found: {raw_path}"));
            continue;
        };
        if !src.exists() {
            log(&format!("  [!] Source not found: {raw_path}"));
            continue;
        }
        let storage = value_str(source.get("storage_path"));
        let sub_path = format!("{remote_path}/{storage}");
        let cmd = rclone_backup_command(rclone_exe, &src, &sub_path);
        let (code, stderr) = run(&cmd);
        if code != 0 {
            let excerpt: String = stderr.chars().take(200).collect();
            let src_name = src.file_name().and_then(|name| name.to_str()).unwrap_or("");
            log(&format!("  [FAIL] rclone for {src_name}: {excerpt}"));
            continue;
        }
        let mut saved = source.clone();
        if let Some(obj) = saved.as_object_mut() {
            obj.insert(
                "source_path".to_string(),
                Value::String(src.display().to_string()),
            );
        }
        meta_sources.push(saved);
    }
    if meta_sources.is_empty() {
        log(&format!("  [FAIL] No valid sources to upload: {label}"));
        return false;
    }
    let meta = entry_meta(entry, &meta_sources, now_iso);
    let counter = GDRIVE_META_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_dir =
        std::env::temp_dir().join(format!("steamidra_meta_{}_{}", std::process::id(), counter));
    if fs::create_dir_all(&tmp_dir).is_ok() {
        let meta_file = tmp_dir.join("steamidra_meta.json");
        let text = serde_json::to_string_pretty(&meta).unwrap_or_else(|_| "{}".to_string());
        if fs::write(&meta_file, text).is_ok() {
            let cmd = rclone_backup_meta_command(rclone_exe, &meta_file, &remote_path);
            let _ = run(&cmd);
        }
        let _ = fs::remove_dir_all(&tmp_dir);
    }
    log(&format!("  Uploaded: {label} \u{2192} {remote_path}"));
    true
}

/// Formats a byte count using the predecessor's 1024-based units.
pub fn format_size(size_bytes: u64) -> String {
    let mut size = size_bytes as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if size < 1024.0 {
            return format!("{size:.1} {unit}");
        }
        size /= 1024.0;
    }
    format!("{size:.1} TB")
}

fn sanitize_game_label(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                ch
            }
        })
        .collect()
}

fn steam_app_names(steam_path: &Path) -> BTreeMap<u64, String> {
    let mut names = BTreeMap::new();
    let mut libs = crate::library::steam_libs(steam_path).unwrap_or_default();
    if !libs.contains(&steam_path.to_path_buf()) {
        libs.insert(0, steam_path.to_path_buf());
    }
    for lib in libs {
        let steamapps = lib.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !file_name.starts_with("appmanifest_") || !file_name.ends_with(".acf") {
                continue;
            }
            let stem = file_name.trim_end_matches(".acf");
            let Some((_, appid_str)) = stem.split_once('_') else {
                continue;
            };
            if !appid_str.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let Ok(appid) = appid_str.parse::<u64>() else {
                continue;
            };
            if names.contains_key(&appid) {
                continue;
            }
            if let Ok(text) = fs::read_to_string(&path)
                && let Ok(acf) = crate::acf::Acf::parse(&text)
                && let Some(name) = acf.name()
                && !name.is_empty()
            {
                names.insert(appid, name.to_string());
            }
        }
    }
    names
}

/// Lists Steam userdata games with resolved names, sorted resolved-first.
pub fn list_steam_games(
    steam_path: &Path,
    steam32_id: &str,
    fix_cache_lookup: &dyn Fn(u64) -> Option<String>,
    all_games_lookup: &dyn Fn(u64) -> Option<String>,
    store_lookup: &dyn Fn(u64) -> Option<String>,
) -> Vec<(u64, String)> {
    let userdata_dir = steam_path.join("userdata").join(steam32_id);
    if !userdata_dir.exists() {
        return Vec::new();
    }
    let mut app_ids: Vec<u64> = Vec::new();
    if let Ok(entries) = fs::read_dir(&userdata_dir) {
        for entry in entries.filter_map(Result::ok) {
            let item = entry.path();
            if !item.is_dir() {
                continue;
            }
            let Some(name) = item.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let Ok(appid) = name.parse::<u64>() else {
                continue;
            };
            if appid == 0 {
                continue;
            }
            if item.join("remote").exists() {
                app_ids.push(appid);
            }
        }
    }
    if app_ids.is_empty() {
        return Vec::new();
    }
    let mut name_map = steam_app_names(steam_path);
    for appid in &app_ids {
        if name_map.contains_key(appid) {
            continue;
        }
        if let Some(name) = fix_cache_lookup(*appid)
            && !name.is_empty()
        {
            name_map.insert(*appid, name);
            continue;
        }
        if let Some(name) = all_games_lookup(*appid)
            && !name.is_empty()
        {
            name_map.insert(*appid, name);
            continue;
        }
        if let Some(name) = store_lookup(*appid)
            && !name.is_empty()
        {
            name_map.insert(*appid, name);
        }
    }
    let mut results: Vec<(u64, String)> = app_ids
        .into_iter()
        .map(|appid| {
            let name = name_map
                .get(&appid)
                .cloned()
                .unwrap_or_else(|| format!("App {appid}"));
            (appid, name)
        })
        .collect();
    results.sort_by(|a, b| {
        let a_unresolved = a.1.starts_with("App ");
        let b_unresolved = b.1.starts_with("App ");
        a_unresolved
            .cmp(&b_unresolved)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
            .then_with(|| a.0.cmp(&b.0))
    });
    results
}

/// Backs up `<steam>/userdata/<id>/<app>/remote/` into a timestamped folder.
pub fn backup_steam_save(
    steam_path: &Path,
    steam32_id: &str,
    app_id: i64,
    game_name: &str,
    dest_folder: &Path,
    custom_save_paths: &dyn Fn(i64) -> Vec<PathBuf>,
    log: &dyn Fn(&str),
) -> Option<PathBuf> {
    let src = steam_path
        .join("userdata")
        .join(steam32_id)
        .join(app_id.to_string())
        .join("remote");
    if !src.exists() {
        log(&format!("No remote/ folder found at {}", src.display()));
        return None;
    }
    let safe_name = sanitize_game_label(game_name);
    let dest_base = dest_folder.join(format!("{safe_name} [{app_id}]"));
    let dest = dest_base.join("remote");
    let result: io::Result<(usize, u64)> = (|| {
        fs::create_dir_all(&dest)?;
        let mut files = Vec::new();
        collect_files(&src, &mut files)?;
        let mut file_count = 0usize;
        let mut total_size = 0u64;
        for file in files {
            let rel = file.strip_prefix(&src).unwrap_or(&file).to_path_buf();
            let target = dest.join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            copy_file_with_times(&file, &target)?;
            file_count += 1;
            total_size += fs::metadata(&file).map(|meta| meta.len()).unwrap_or(0);
        }
        Ok((file_count, total_size))
    })();
    let (file_count, total_size) = match result {
        Ok(values) => values,
        Err(err) => {
            log(&format!("Backup failed: {err}"));
            return None;
        }
    };
    log(&format!(
        "\u{2713} Backed up {file_count} file(s) ({}) \u{2192} {}",
        format_size(total_size),
        dest.display()
    ));
    let custom_dest_root = dest_base.join("custom_saves");
    let mut backed_custom = 0usize;
    for sp in custom_save_paths(app_id) {
        if !sp.exists() {
            continue;
        }
        let Some(name) = sp.file_name() else {
            continue;
        };
        if sp.is_dir() {
            let custom_dest = custom_dest_root.join(name);
            let mut files = Vec::new();
            if collect_files(&sp, &mut files).is_ok() {
                for cf in files {
                    let rel = cf.strip_prefix(&sp).unwrap_or(&cf).to_path_buf();
                    let tgt = custom_dest.join(rel);
                    if let Some(parent) = tgt.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if copy_file_with_times(&cf, &tgt).is_ok() {
                        backed_custom += 1;
                    }
                }
            }
        } else if sp.is_file() {
            let custom_dest = custom_dest_root.join(name);
            if let Some(parent) = custom_dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if copy_file_with_times(&sp, &custom_dest).is_ok() {
                backed_custom += 1;
            }
        }
    }
    if backed_custom > 0 {
        log(&format!(
            "\u{2713} Backed up {backed_custom} custom save file(s)"
        ));
    }
    Some(dest_base)
}

/// Restores a Steam userdata backup with a safety copy of current saves.
pub fn restore_steam_save(
    backup_folder: &Path,
    steam_path: &Path,
    steam32_id: &str,
    app_id: i64,
    backup_dir: &Path,
    timestamp: &str,
    log: &dyn Fn(&str),
) -> bool {
    let src = backup_folder.join("remote");
    if !src.exists() {
        log(&format!(
            "Backup remote/ folder not found at {}",
            src.display()
        ));
        return false;
    }
    let dest = steam_path
        .join("userdata")
        .join(steam32_id)
        .join(app_id.to_string())
        .join("remote");
    if dest.exists() {
        let safety = backup_dir
            .join(app_id.to_string())
            .join(format!("pre_restore_{timestamp}"));
        match copy_tree(&dest, &safety) {
            Ok(()) => log(&format!(
                "Safety backup of current saves \u{2192} {}",
                safety.display()
            )),
            Err(err) => log(&format!(
                "Warning: safety backup failed ({err}), proceeding anyway"
            )),
        }
    }
    match copy_restore_payload(&src, &dest) {
        Ok(restored) => {
            log(&format!(
                "\u{2713} Restored {restored} file(s) to {}",
                dest.display()
            ));
            true
        }
        Err(err) => {
            log(&format!("Restore failed: {err}"));
            false
        }
    }
}
