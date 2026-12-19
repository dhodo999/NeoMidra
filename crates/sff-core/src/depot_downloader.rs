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

//! Pure helpers for DepotDownloaderMod orchestration ported from
//! `sff/downloads/depot_downloader.py`. Process spawning stays with the CLI
//! layer.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::manifest::{decrypt_manifest_bytes, parse_manifest};

/// Temp manifest filename constants used by DDMod orchestration.
pub const KEYS_TMP_NAME: &str = "mistwalker_keys.vdf";
/// Temp staging folder name for manifests.
pub const MANIFESTS_TMP_NAME: &str = "mistwalker_manifests";

/// Exit-code hints mirrored from the predecessor.
pub const DD_MOD_EXIT_HINTS: [(u32, &str); 2] = [
    (
        3762504530,
        "DepotDownloaderMod crashed with an unhandled .NET exception. The bundled DDMod may be outdated/corrupt, or the download folder is not writable.",
    ),
    (
        3221225781,
        "DepotDownloaderMod failed to start (missing DLL). Reinstall .NET 9 or re-download DepotDownloaderMod.",
    ),
];

/// Human hint for a known DDMod exit code.
pub fn exit_hint(code: u32) -> Option<&'static str> {
    DD_MOD_EXIT_HINTS
        .iter()
        .find(|(candidate, _)| *candidate == code)
        .map(|(_, hint)| *hint)
}

/// Default system paths scanned for OpenSSL libraries.
pub const SYSTEM_OPENSSL_DIRS: [&str; 11] = [
    "/usr/lib",
    "/usr/lib64",
    "/lib",
    "/lib64",
    "/usr/local/lib",
    "/usr/local/lib64",
    "/usr/lib/x86_64-linux-gnu",
    "/usr/lib/aarch64-linux-gnu",
    "/usr/lib/arm-linux-gnueabihf",
    "/usr/lib/i386-linux-gnu",
    "/usr/local/ssl/lib",
];

/// Locates a folder containing `libcrypto.so.3` for DDMod on Linux.
pub fn find_openssl_lib_dir(
    dotnet_root: &Path,
    system_dirs: &[PathBuf],
    which: &dyn Fn(&str) -> Option<PathBuf>,
) -> PathBuf {
    let runtime_root = dotnet_root.join("shared").join("Microsoft.NETCore.App");
    if let Ok(entries) = fs::read_dir(&runtime_root) {
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        dirs.sort();
        dirs.reverse();
        for candidate in dirs {
            if candidate.join("libcrypto.so.3").is_file() {
                return candidate;
            }
        }
    }
    for system_dir in system_dirs {
        if system_dir.join("libcrypto.so.3").is_file() {
            return system_dir.clone();
        }
    }
    for soname in ["libcrypto.so.3", "libcrypto.so"] {
        if let Some(found) = which(soname)
            && let Some(parent) = found.parent()
        {
            return parent.to_path_buf();
        }
    }
    PathBuf::new()
}

/// Prepends the OpenSSL library dir to `LD_LIBRARY_PATH` when found.
pub fn add_bundled_openssl_env(
    env: &mut BTreeMap<String, String>,
    dotnet_root: &Path,
    system_dirs: &[PathBuf],
    which: &dyn Fn(&str) -> Option<PathBuf>,
) {
    let lib_dir = find_openssl_lib_dir(dotnet_root, system_dirs, which);
    if lib_dir.as_os_str().is_empty() {
        return;
    }
    let lib_dir_text = lib_dir.display().to_string();
    let sep = if cfg!(windows) { ';' } else { ':' };
    let existing = env.get("LD_LIBRARY_PATH").cloned().unwrap_or_default();
    if !existing.is_empty() {
        let parts: Vec<&str> = existing.split(sep).collect();
        if parts.contains(&lib_dir_text.as_str()) {
            return;
        }
    }
    let updated = if existing.is_empty() {
        lib_dir_text
    } else {
        format!("{lib_dir_text}{sep}{existing}")
    };
    env.insert("LD_LIBRARY_PATH".to_string(), updated);
}

fn dir_size_inner(root: &Path, total: &mut u64) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some(".DepotDownloader") {
                continue;
            }
            dir_size_inner(&path, total);
        } else if path.is_file() {
            if path
                .components()
                .any(|part| part.as_os_str() == ".DepotDownloader")
            {
                continue;
            }
            if let Ok(meta) = path.metadata() {
                *total += meta.len();
            }
        }
    }
}

/// Sums downloaded file bytes, ignoring DDMod's bookkeeping folder.
pub fn calculate_dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    dir_size_inner(path, &mut total);
    total
}

fn json_obj(value: &Value) -> Option<&Map<String, Value>> {
    value.as_object()
}

fn value_to_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Maps each depot id to the app that owns it, mirroring the predecessor.
pub fn resolve_depot_owners(
    appid: &str,
    depot_ids: &[&str],
    provider: &dyn Fn(&str) -> Value,
) -> BTreeMap<String, Option<String>> {
    let mut owners = BTreeMap::new();
    for depot in depot_ids {
        owners.insert((*depot).to_string(), Some(appid.to_string()));
    }
    let info = provider(appid);
    let app_depots: Map<String, Value> = json_obj(&info)
        .and_then(|obj| obj.get("depots"))
        .and_then(json_obj)
        .cloned()
        .unwrap_or_default();
    let mut candidates: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    for depot in depot_ids {
        if *depot == appid {
            continue;
        }
        let depot_info = provider(depot);
        let has_name = json_obj(&depot_info)
            .and_then(|obj| obj.get("common"))
            .and_then(json_obj)
            .and_then(|common| common.get("name"))
            .and_then(|name| name.as_str())
            .is_some_and(|name| !name.is_empty());
        if has_name {
            let depots = json_obj(&depot_info)
                .and_then(|obj| obj.get("depots"))
                .and_then(json_obj)
                .cloned()
                .unwrap_or_default();
            candidates.insert((*depot).to_string(), depots);
        }
    }
    for depot in depot_ids {
        if *depot == appid || app_depots.contains_key(*depot) {
            continue;
        }
        let resolved = if let Some(Value::Object(meta)) = app_depots.get(*depot) {
            meta.get("depotfromapp").and_then(value_to_text)
        } else {
            None
        };
        let owner = if let Some(from_app) = resolved {
            Some(from_app)
        } else if candidates.contains_key(*depot) {
            Some((*depot).to_string())
        } else {
            let candidate = candidates
                .iter()
                .find(|(_, depots)| depots.contains_key(*depot))
                .map(|(cand, _)| cand.clone());
            if candidate.is_some() { candidate } else { None }
        };
        if let Some(entry) = owners.get_mut(*depot) {
            *entry = owner;
        }
    }
    owners
}

/// Searches candidate folders for a non-empty local manifest file.
pub fn find_local_manifest_bytes(
    depot_id: &str,
    manifest_id: &str,
    dirs: &[PathBuf],
    steam_path: Option<&Path>,
) -> Option<Vec<u8>> {
    let name = format!("{depot_id}_{manifest_id}.manifest");
    let mut all_dirs: Vec<PathBuf> = dirs.to_vec();
    if let Some(steam) = steam_path {
        all_dirs.push(steam.join("depotcache"));
        all_dirs.push(steam.join("config").join("depotcache"));
    }
    for dir in all_dirs {
        let path = dir.join(&name);
        if let Ok(meta) = fs::metadata(&path)
            && meta.is_file()
            && meta.len() > 0
            && let Ok(bytes) = fs::read(&path)
        {
            return Some(bytes);
        }
    }
    None
}

fn normalize_manifest_path(filename: &str) -> Option<String> {
    if filename.is_empty() {
        return None;
    }
    let cleaned = filename.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in cleaned.split('/') {
        let part = part.trim();
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn path_selected(norm: &str, include_dirs: &[String]) -> bool {
    let norm_l = norm.to_lowercase();
    include_dirs
        .iter()
        .any(|dir| norm_l == *dir || norm_l.starts_with(&format!("{dir}/")))
}

fn parse_key_hex(hex: &str) -> Option<[u8; 32]> {
    let trimmed = hex.trim();
    if trimmed.len() != 64 {
        return None;
    }
    let mut key = [0u8; 32];
    for (index, slot) in key.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&trimmed[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(key)
}

/// Expands selected folder paths into DDMod's `-filelist` file.
#[allow(clippy::too_many_arguments)]
pub fn write_ddmod_filelist(
    depot_id: &str,
    manifest_id: &str,
    key: &str,
    dirs: &[&str],
    manifest_dirs: &[PathBuf],
    steam_path: Option<&Path>,
    out_dir: &Path,
    log: &dyn Fn(&str),
) -> Option<PathBuf> {
    let raw = find_local_manifest_bytes(depot_id, manifest_id, manifest_dirs, steam_path)?;
    if key.is_empty() {
        return None;
    }
    let Some(key_bytes) = parse_key_hex(key) else {
        log("DDMod filelist: manifest decode failed (invalid depot key)");
        return None;
    };
    let decoded = match decrypt_manifest_bytes(&raw, &key_bytes)
        .map_err(|err| err.to_string())
        .and_then(|bytes| parse_manifest(&bytes).map_err(|err| err.to_string()))
    {
        Ok(manifest) => manifest,
        Err(err) => {
            log(&format!("DDMod filelist: manifest decode failed ({err})"));
            return None;
        }
    };
    let prefixes: Vec<String> = dirs
        .iter()
        .filter(|dir| !dir.is_empty())
        .map(|dir| dir.replace('\\', "/").trim_matches('/').to_lowercase())
        .collect();
    let mut lines: Vec<String> = Vec::new();
    for mapping in &decoded.payload.mappings {
        if mapping.flags.unwrap_or(0) & 0x40 != 0 {
            continue;
        }
        let filename = mapping.filename.clone().unwrap_or_default();
        if let Some(norm) = normalize_manifest_path(&filename)
            && path_selected(&norm, &prefixes)
        {
            lines.push(filename);
        }
    }
    if lines.is_empty() {
        return None;
    }
    let out = out_dir.join(format!("{depot_id}_{manifest_id}_filelist.txt"));
    let text = format!("{}\n", lines.join("\n"));
    if fs::write(&out, text).is_err() {
        return None;
    }
    log(&format!("DDMod filelist: {} files selected", lines.len()));
    Some(out)
}

/// Parses a DDMod progress percentage at the start of a line.
pub fn parse_progress_percent(line: &str) -> Option<f64> {
    let trimmed = line.trim_start();
    let mut chars = trimmed.chars().peekable();
    let mut digits = String::new();
    while let Some(&ch) = chars.peek() {
        if ch.is_ascii_digit() && digits.len() < 3 {
            digits.push(ch);
            chars.next();
        } else {
            break;
        }
    }
    if digits.is_empty() {
        return None;
    }
    if chars.peek() == Some(&'.') {
        let mut probe = chars.clone();
        probe.next();
        let mut frac = String::new();
        while let Some(&ch) = probe.peek() {
            if ch.is_ascii_digit() {
                frac.push(ch);
                probe.next();
            } else {
                break;
            }
        }
        if frac.is_empty() {
            return None;
        }
        digits.push('.');
        digits.push_str(&frac);
        chars = probe;
    }
    if chars.peek() != Some(&'%') {
        return None;
    }
    chars.next();
    let next = chars.peek().copied();
    if !matches!(next, Some(ch) if ch.is_whitespace()) {
        return None;
    }
    digits.parse::<f64>().ok()
}

/// Picks the effective OS for depot selection and file filtering.
pub fn resolve_target_os(
    selected_depots: &[i64],
    app_info: &Value,
    os_name: Option<&str>,
    log: &dyn Fn(&str),
) -> String {
    let target = os_name.unwrap_or("windows").to_lowercase();
    if target != "linux" || app_info.is_null() {
        return target;
    }
    let depots_section = app_info.get("depots").and_then(Value::as_object);
    let mut oslists: Vec<String> = Vec::new();
    if let Some(depots) = depots_section {
        for depot in selected_depots {
            if let Some(meta) = depots.get(&depot.to_string()).and_then(Value::as_object) {
                let oslist = meta
                    .get("config")
                    .and_then(Value::as_object)
                    .and_then(|config| config.get("oslist"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                if !oslist.is_empty() {
                    oslists.push(oslist);
                }
            }
        }
    }
    if !oslists.is_empty() && !oslists.iter().any(|oslist| oslist.contains("linux")) {
        log("No Linux depot available \u{2014} downloading Windows depots (run via Proton).");
        return "windows".to_string();
    }
    target
}

/// Filters selected depots by target OS and Steam China tags.
pub fn filter_depots_by_os(
    selected_depots: &[i64],
    app_info: &Value,
    log: &dyn Fn(&str),
    os_name: Option<&str>,
) -> Vec<i64> {
    if app_info.is_null() {
        return selected_depots.to_vec();
    }
    let target_os = os_name.unwrap_or("windows").to_lowercase();
    let target_os = if target_os == "all" {
        String::new()
    } else {
        target_os
    };
    let depots_section = app_info.get("depots").and_then(Value::as_object);
    let mut steamchina_ids: Vec<String> = Vec::new();
    let mut collect_ids = |section: Option<&Value>| {
        if let Some(obj) = section.and_then(Value::as_object) {
            for key in obj.keys() {
                if key.chars().all(|ch| ch.is_ascii_digit()) && !key.is_empty() {
                    steamchina_ids.push(key.clone());
                }
            }
        }
    };
    collect_ids(depots_section.and_then(|section| section.get("steamchina")));
    collect_ids(app_info.get("steamchina"));
    let platform_tags: [(&str, &[&str]); 3] = [
        ("windows", &["[windows]", "[win]"]),
        ("linux", &["[linux]", "[steamos]"]),
        ("macos", &["[mac osx]", "[macosx]", "[macos]", "[mac]"]),
    ];
    let mut filtered: Vec<i64> = Vec::new();
    for depot_id in selected_depots {
        let key = depot_id.to_string();
        let depot_meta = depots_section.and_then(|section| section.get(&key));
        let mut oslist = String::new();
        let mut category = String::new();
        let mut realm = String::new();
        let mut ostype = String::new();
        let mut depot_name = String::new();
        if let Some(meta) = depot_meta.and_then(Value::as_object) {
            depot_name = meta
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(config) = meta.get("config").and_then(Value::as_object) {
                oslist = config
                    .get("oslist")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                category = config
                    .get("category")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                realm = config
                    .get("realm")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                ostype = config
                    .get("ostype")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
            }
        }
        if !target_os.is_empty()
            && !oslist.is_empty()
            && !oslist.to_lowercase().contains(&target_os)
        {
            log(&format!(
                "Skipping depot {depot_id} (oslist='{oslist}', not {target_os})"
            ));
            continue;
        }
        if !target_os.is_empty() && oslist.is_empty() && !depot_name.is_empty() {
            let name_lo = depot_name.to_lowercase();
            let tags = platform_tags
                .iter()
                .find(|(platform, _)| *platform == target_os)
                .map(|(_, tags)| *tags)
                .unwrap_or(&[]);
            let other_tags: Vec<&str> = platform_tags
                .iter()
                .filter(|(platform, _)| *platform != target_os)
                .flat_map(|(_, tags)| tags.iter().copied())
                .collect();
            let has_other = other_tags.iter().any(|tag| name_lo.contains(tag));
            let has_ours = tags.iter().any(|tag| name_lo.contains(tag));
            if has_other && !has_ours {
                log(&format!(
                    "Skipping depot {depot_id} (name tag doesn't match {target_os}: '{depot_name}')"
                ));
                continue;
            }
        }
        let mut sc_flag = steamchina_ids.contains(&key)
            || category.to_lowercase().contains("steamchina")
            || realm.to_lowercase().contains("steamchina")
            || ostype.to_lowercase().contains("steamchina");
        if !sc_flag && !depot_name.is_empty() {
            let name_lc = depot_name.to_lowercase();
            let name_up = depot_name.to_uppercase();
            sc_flag = name_lc.contains("steamchina")
                || name_up.ends_with(" SC")
                || name_up.ends_with("_SC")
                || depot_name
                    .chars()
                    .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch));
        }
        if sc_flag {
            log(&format!(
                "Skipping depot {depot_id} (Steam China: realm='{realm}' category='{category}' name='{depot_name}')"
            ));
            continue;
        }
        filtered.push(*depot_id);
    }
    filtered
}

/// Moves downloaded manifests into `<dest>/depotcache` and copies staging ones.
pub fn move_manifests_to_depotcache(
    dest_path: &Path,
    manifests: &BTreeMap<String, String>,
    manifests_tmp: &Path,
    staging: &Path,
    log: &dyn Fn(&str),
) {
    let depotcache = dest_path.join("depotcache");
    let _ = fs::create_dir_all(&depotcache);
    if manifests_tmp.exists() {
        for (depot_id, manifest_id) in manifests {
            let filename = format!("{depot_id}_{manifest_id}.manifest");
            let src = manifests_tmp.join(&filename);
            let dst = depotcache.join(&filename);
            if src.exists() && fs::rename(&src, &dst).is_err() {
                let _ = fs::copy(&src, &dst);
            }
        }
        let _ = fs::remove_dir_all(manifests_tmp);
    }
    if staging.exists()
        && let Ok(entries) = fs::read_dir(staging)
    {
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("manifest")
            })
            .collect();
        files.sort();
        for file in files {
            let Some(name) = file.file_name() else {
                continue;
            };
            let dst = depotcache.join(name);
            if !dst.exists() {
                let _ = fs::copy(&file, &dst);
            }
        }
    }
    log(&format!(
        "Manifests placed in depotcache: {}",
        depotcache.display()
    ));
}
