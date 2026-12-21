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

//! Text-preserving SLSsteam `config.yaml` editing ported from
//! `sff/linux/yaml_config.py`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use regex::Regex;

/// Suffix of the backup copy created before editing a config.
pub const BACKUP_SUFFIX: &str = "bak";
/// Default fake app id (Spacewar).
pub const DEFAULT_FAKE_APPID: &str = "480";

const REQUIRED_FIELDS: &[&str] = &[
    "FakeName: \"\"\n",
    "FakeEmail: \"\"\n",
    "FakeWalletBalance: 0\n",
    "DisableFamilyShareLock: yes\n",
    "UseWhitelist: no\n",
    "DisableCloud: yes\n",
    "DisableUpdates: yes\n",
    "SteamIdOverride:\n",
    "MaxSchemaTries: 10\n",
    "SafeMode: no\n",
    "WarnHashMissmatch: no\n",
    "Notifications: yes\n",
    "NotifyInit: yes\n",
    "API: no\n",
    "LogLevel: 2\n",
    "DumpClientInterfaces: no\n",
    "ExtendedLogging: no\n",
];

fn compile(pattern: &str) -> Option<Regex> {
    Regex::new(pattern).ok()
}

fn escaped(text: &str) -> String {
    regex::escape(text)
}

/// Resolves the SLSsteam config path from `XDG_CONFIG_HOME` (when absolute)
/// or the user's home directory.
pub fn get_user_config_path(home: &Path, xdg_config_home: Option<&Path>) -> PathBuf {
    let config_dir = match xdg_config_home {
        Some(path) if path.is_absolute() => path.join("SLSsteam"),
        _ => home.join(".config").join("SLSsteam"),
    };
    config_dir.join("config.yaml")
}

/// Resolves the default user SLSsteam config path from `XDG_CONFIG_HOME` or
/// `HOME`/`USERPROFILE`. Returns `None` when no home directory is available.
pub fn default_user_config_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(xdg.join("SLSsteam").join("config.yaml"));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".config").join("SLSsteam").join("config.yaml"))
}

fn read_config(config_path: &Path) -> Option<String> {
    std::fs::read_to_string(config_path).ok()
}

fn temp_path_for(config_path: &Path) -> PathBuf {
    let mut name = config_path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    config_path.with_file_name(name)
}

fn atomic_write(config_path: &Path, content: &str) -> bool {
    let temp_path = temp_path_for(config_path);
    if std::fs::write(&temp_path, content).is_err() {
        let _ = std::fs::remove_file(&temp_path);
        return false;
    }
    if std::fs::rename(&temp_path, config_path).is_err() {
        let _ = std::fs::remove_file(&temp_path);
        return false;
    }
    true
}

fn create_backup(config_path: &Path) -> bool {
    if !config_path.exists() {
        return false;
    }
    let backup_path = config_path.with_extension(BACKUP_SUFFIX);
    std::fs::copy(config_path, backup_path).is_ok()
}

fn section_start(content: &str, header: &str) -> Option<usize> {
    let pattern = compile(header)?;
    let found = pattern.find(content)?;
    let mut pos = found.end();
    if pos < content.len() && content.as_bytes()[pos] == b'\n' {
        pos += 1;
    }
    Some(pos)
}

fn section_end(content: &str, start: usize, next_key: &str) -> usize {
    let Some(pattern) = compile(next_key) else {
        return content.len();
    };
    let after = &content[start..];
    pattern
        .find(after)
        .map(|found| start + found.start())
        .unwrap_or(content.len())
}

fn remove_line_for_match(content: &str, start: usize, end: usize) -> String {
    let line_start = content[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut line_end = content[end..]
        .find('\n')
        .map(|i| end + i)
        .unwrap_or(content.len());
    if line_end < content.len() && content.as_bytes()[line_end] == b'\n' {
        line_end += 1;
    }
    format!("{}{}", &content[..line_start], &content[line_end..])
}

fn remove_matching_entry(config_path: &Path, pattern: &str) -> bool {
    let Some(content) = read_config(config_path) else {
        return false;
    };
    let Some(regex) = compile(pattern) else {
        return false;
    };
    let Some(found) = regex.find(&content) else {
        return false;
    };
    let new_content = remove_line_for_match(&content, found.start(), found.end());
    create_backup(config_path);
    atomic_write(config_path, &new_content)
}

const RE_ADDITIONAL_APPS: &str = r"(?m)^AdditionalApps:[ \t]*(?:#.*)?$";
const RE_APP_TOKENS: &str = r"(?m)^AppTokens:[ \t]*(?:#.*)?$";
const RE_MANIFEST_IDS: &str = r"(?m)^ManifestIds:[ \t]*(?:#.*)?$";
const RE_DLC_DATA: &str = r"(?m)^DlcData:[ \t]*(?:#.*)?$";
const RE_FAKE_APP_IDS: &str = r"(?m)^FakeAppIds:[ \t]*(?:#.*)?$";
const RE_NEXT_KEY: &str = r"(?m)^[A-Za-z][A-Za-z0-9]*:[ \t]*$";
const RE_NEXT_KEY_SIMPLE: &str = r"(?m)^[A-Za-z]";
const RE_MISALIGNED_ITEMS: &str = r"(?m)^([ \t]*)-([ \t]*)([^\n#]*?)([ \t]*)(#.*)?$";
const RE_LAST_TOKEN: &str = r"(?m)^[ \t]*\d+[ \t]*:[ \t]*[^\n]*$";
const RE_TOKEN: &str = r"(?m)(^)([ \t]*)(\d+)([ \t]*:[ \t]*[^\n]*)";

fn fix_additional_apps_indentation(content: &str) -> (String, bool) {
    let Some(start) = section_start(content, RE_ADDITIONAL_APPS) else {
        return (content.to_string(), false);
    };
    let end = section_end(content, start, RE_NEXT_KEY_SIMPLE);
    let Some(misaligned) = compile(RE_MISALIGNED_ITEMS) else {
        return (content.to_string(), false);
    };
    let section = &content[start..end];
    let fixed = misaligned.replace_all(section, "  - $3$4$5");
    if fixed != section {
        let mut combined =
            String::with_capacity(content.len() + fixed.len().saturating_sub(section.len()));
        combined.push_str(&content[..start]);
        combined.push_str(fixed.as_ref());
        combined.push_str(&content[end..]);
        (combined, true)
    } else {
        (content.to_string(), false)
    }
}

fn get_app_tokens_section(content: &str) -> String {
    let Some(start) = section_start(content, RE_APP_TOKENS) else {
        return String::new();
    };
    let end = section_end(content, start, RE_NEXT_KEY);
    content[start..end].to_string()
}

fn get_manifest_ids_section(content: &str) -> String {
    let Some(start) = section_start(content, RE_MANIFEST_IDS) else {
        return String::new();
    };
    let end = section_end(content, start, RE_NEXT_KEY);
    content[start..end].to_string()
}

fn fix_token_section(content: &str, header: &str) -> (String, bool) {
    let Some(start) = section_start(content, header) else {
        return (content.to_string(), false);
    };
    let after = &content[start..];
    let Some(last_token) = compile(RE_LAST_TOKEN) else {
        return (content.to_string(), false);
    };
    let matches: Vec<_> = last_token.find_iter(after).collect();
    let end = if let Some(last) = matches.last() {
        let last_end = last.end();
        if let Some(nl) = after[last_end..].find('\n').map(|i| last_end + i) {
            start + nl + 1
        } else {
            section_end(content, start, RE_NEXT_KEY)
        }
    } else {
        section_end(content, start, RE_NEXT_KEY)
    };
    let section = &content[start..end];
    let Some(token_re) = compile(RE_TOKEN) else {
        return (content.to_string(), false);
    };
    let fixed = token_re.replace_all(section, "$1  $3$4");
    if fixed != section {
        let mut combined =
            String::with_capacity(content.len() + fixed.len().saturating_sub(section.len()));
        combined.push_str(&content[..start]);
        combined.push_str(fixed.as_ref());
        combined.push_str(&content[end..]);
        (combined, true)
    } else {
        (content.to_string(), false)
    }
}

/// Fixes indentation of AdditionalApps, AppTokens and ManifestIds entries.
pub fn fix_slssteam_config_indentation(config_path: &Path) -> bool {
    let Some(content) = read_config(config_path) else {
        return false;
    };
    let (fixed, mod_apps) = fix_additional_apps_indentation(&content);
    let (fixed, mod_tokens) = fix_token_section(&fixed, RE_APP_TOKENS);
    let (fixed, mod_manifest) = fix_token_section(&fixed, RE_MANIFEST_IDS);
    if mod_apps || mod_tokens || mod_manifest {
        return atomic_write(config_path, &fixed);
    }
    false
}

/// Updates a boolean (`yes`/`no`) value in place, preserving formatting.
pub fn update_yaml_boolean_value(config_path: &Path, key: &str, value: bool) -> bool {
    let Some(content) = read_config(config_path) else {
        return false;
    };
    let pattern = format!(
        r"(?m)^([ \t]*){key_esc}[ \t]*:[ \t]*(yes|no|true|false|Yes|No|True|False)\b",
        key_esc = escaped(key)
    );
    let Some(regex) = compile(&pattern) else {
        return false;
    };
    let Some(found) = regex.captures(&content) else {
        return false;
    };
    let old_val = found.get(2).map(|m| m.as_str()).unwrap_or("");
    let new_val = if value { "yes" } else { "no" };
    if old_val.eq_ignore_ascii_case(new_val) {
        return false;
    }
    let replacement = format!("${{1}}{key}: {new_val}");
    let new_content = regex.replace_all(&content, replacement.as_str());
    create_backup(config_path);
    atomic_write(config_path, new_content.as_ref())
}

/// Enables the SLSsteam API setting.
pub fn ensure_slssteam_api_enabled(config_path: &Path) -> bool {
    update_yaml_boolean_value(config_path, "API", true)
}

fn init_config_template(app_id: &str, comment: &str) -> String {
    let mut template = String::new();
    template.push_str("DisableFamilyShareLock: yes\n");
    template.push_str("UseWhitelist: no\n");
    template.push_str("AppIds:\n");
    template.push_str("AdditionalApps:\n");
    template.push_str(&format!("  - {app_id}"));
    if !comment.is_empty() {
        template.push_str(&format!("   # {comment}"));
    }
    template.push('\n');
    template.push_str("DlcData:\n");
    template.push_str("AppTokens:\n");
    template.push_str("FakeOffline:\n");
    template.push_str("FakeAppIds:\n");
    template.push_str("ManifestIds:\n");
    template.push_str("DepotBlacklist:\n");
    template.push_str("IdleStatus:\n");
    template.push_str("  AppId: 0\n");
    template.push_str("  Title: \"\"\n");
    template.push_str("GameTitles:\n");
    template.push_str("SubscriptionTimestamps:\n");
    template.push_str("DenuvoGames:\n");
    template.push_str("SteamIdOverride:\n");
    template.push_str("MaxSchemaTries: 10\n");
    template.push_str("SafeMode: no\n");
    template.push_str("Notifications: yes\n");
    template.push_str("WarnHashMissmatch: no\n");
    template.push_str("NotifyInit: yes\n");
    template.push_str("API: no\n");
    template.push_str("DisableCloud: yes\n");
    template.push_str("DisableUpdates: yes\n");
    template.push_str("FakeName: \"\"\n");
    template.push_str("FakeEmail: \"\"\n");
    template.push_str("FakeWalletBalance: 0\n");
    template.push_str("LogLevel: 2\n");
    template.push_str("DumpClientInterfaces: no\n");
    template.push_str("ExtendedLogging: no\n");
    template
}

fn init_config_with_app(config_path: &Path, app_id: &str, comment: &str) -> bool {
    let template = init_config_template(app_id, comment);
    if let Some(parent) = config_path.parent()
        && !parent.as_os_str().is_empty()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    atomic_write(config_path, &template)
}

/// Appends missing required SLSsteam fields to `content`, writing the file and
/// a backup when anything is added.
pub fn patch_missing_slssteam_fields(config_path: &Path, content: &str) -> String {
    let mut missing = String::new();
    for field in REQUIRED_FIELDS {
        let key = field.split_once(':').map(|(k, _)| k).unwrap_or(field);
        let pattern = format!(r"(?m)^{}:[ \t]*:", escaped(key));
        let has_key = compile(&pattern)
            .and_then(|regex| regex.is_match(content).then_some(()))
            .is_some();
        if !has_key {
            missing.push_str(field);
        }
    }
    if missing.is_empty() {
        return content.to_string();
    }
    let new_content = format!("{}\n{}", content.trim_end_matches('\n'), missing);
    create_backup(config_path);
    if atomic_write(config_path, &new_content) {
        new_content
    } else {
        content.to_string()
    }
}

fn append_to_additional_apps(
    content: &str,
    app_id: &str,
    comment: &str,
    match_end: usize,
) -> String {
    let mut start = match_end;
    if start < content.len() && content.as_bytes()[start] == b'\n' {
        start += 1;
    }
    let end = section_end(content, start, RE_NEXT_KEY_SIMPLE);
    let section = &content[start..end];
    let mut insert_at = start;
    let mut offset = 0usize;
    for line in section.split('\n') {
        offset += line.len() + 1;
        if line.trim_start().starts_with('-') {
            insert_at = start + offset;
        }
    }
    let mut entry = format!("  - {app_id}");
    if !comment.is_empty() {
        entry.push_str(&format!("   # {comment}"));
    }
    entry.push('\n');
    format!(
        "{}{}{}",
        &content[..insert_at],
        entry,
        &content[insert_at..]
    )
}

/// Adds an app id to `AdditionalApps`, creating a default config when missing.
pub fn add_additional_app(config_path: &Path, app_id: &str, comment: &str) -> bool {
    let Some(content) = read_config(config_path) else {
        return init_config_with_app(config_path, app_id, comment);
    };
    let (mut fixed, _) = fix_additional_apps_indentation(&content);
    let existing_pattern = format!(r"(?m)^[ \t]*-[ \t]*{}[ \t]*(?:#.*)?$", escaped(app_id));
    let exists = compile(&existing_pattern)
        .map(|regex| regex.is_match(&fixed))
        .unwrap_or(false);
    if exists {
        if !fixed.contains("FakeName:") {
            let _ = patch_missing_slssteam_fields(config_path, &fixed);
        }
        return false;
    }
    if !fixed.contains("FakeName:") {
        fixed = patch_missing_slssteam_fields(config_path, &fixed);
    }
    let header = compile(RE_ADDITIONAL_APPS).and_then(|regex| regex.find(&fixed));
    let new_content = if let Some(found) = header {
        append_to_additional_apps(&fixed, app_id, comment, found.end())
    } else {
        let mut entry = format!("AdditionalApps:\n  - {app_id}");
        if !comment.is_empty() {
            entry.push_str(&format!("   # {comment}"));
        }
        entry.push('\n');
        format!("{fixed}\n{entry}")
    };
    create_backup(config_path);
    atomic_write(config_path, &new_content)
}

/// True when `app_id` appears under `AdditionalApps`.
pub fn is_additional_app(config_path: &Path, app_id: &str) -> bool {
    let Some(content) = read_config(config_path) else {
        return false;
    };
    let Some(start) = section_start(&content, RE_ADDITIONAL_APPS) else {
        return false;
    };
    let end = section_end(&content, start, RE_NEXT_KEY_SIMPLE);
    let section = &content[start..end];
    let pattern = format!(r"(?m)^[ \t]*-[ \t]*{}[ \t]*(?:#.*)?$", escaped(app_id));
    compile(&pattern)
        .map(|regex| regex.is_match(section))
        .unwrap_or(false)
}

/// Removes an app id line from `AdditionalApps`.
pub fn remove_additional_app(config_path: &Path, app_id: &str) -> bool {
    let pattern = format!(r"(?m)^[ \t]*-[ \t]*{}[ \t]*(?:#.*)?$", escaped(app_id));
    remove_matching_entry(config_path, &pattern)
}

/// Adds or updates an app token in `AppTokens`.
pub fn add_app_token(config_path: &Path, app_id: &str, token: &str) -> bool {
    let Some(content) = read_config(config_path) else {
        return false;
    };
    let has_header = compile(RE_APP_TOKENS)
        .map(|regex| regex.is_match(&content))
        .unwrap_or(false);
    if !has_header {
        let new_entry = format!("AppTokens:\n  {app_id}: {token}\n");
        create_backup(config_path);
        return atomic_write(config_path, &format!("{content}{new_entry}"));
    }
    let (fixed, _) = fix_token_section(&content, RE_APP_TOKENS);
    let content = fixed;
    let section = get_app_tokens_section(&content);
    let existing_pattern = format!(r"(?m)^ {{2}}{}[ \t]*:[ \t]*(.+)$", escaped(app_id));
    let existing = compile(&existing_pattern).and_then(|regex| regex.captures(&section));
    if let Some(captures) = existing {
        let current = captures.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        if current == token {
            return false;
        }
        let Some(tokens_start) = content.find("AppTokens:") else {
            return false;
        };
        let match_start = captures.get(0).map(|m| m.start()).unwrap_or(0);
        let match_len = captures.get(0).map(|m| m.as_str().len()).unwrap_or(0);
        let line_start = tokens_start + "AppTokens:\n".len() + match_start;
        let line_end = line_start + match_len;
        let new_line = format!("  {app_id}: {token}");
        let new_content = format!(
            "{}{}{}",
            &content[..line_start],
            new_line,
            &content[line_end..]
        );
        create_backup(config_path);
        return atomic_write(config_path, &new_content);
    }
    let new_token_line = format!("  {app_id}: {token}");
    let token_line_pattern = compile(r"(?m)(^AppTokens:\n)( {2}\S+:[^\n]*)");
    let new_content = if let Some(found) = token_line_pattern.and_then(|regex| regex.find(&content))
    {
        format!(
            "{}\n{}{}",
            &content[..found.end()],
            new_token_line,
            &content[found.end()..]
        )
    } else {
        content.replacen("AppTokens:", &format!("AppTokens:\n{new_token_line}"), 1)
    };
    create_backup(config_path);
    atomic_write(config_path, &new_content)
}

/// Reads all numeric app tokens from `AppTokens`.
pub fn get_app_tokens(config_path: &Path) -> BTreeMap<String, String> {
    let mut tokens = BTreeMap::new();
    let Some(content) = read_config(config_path) else {
        return tokens;
    };
    let section = get_app_tokens_section(&content);
    let Some(regex) = compile(r"(?m)^[ \t]*(\d+)[ \t]*:[ \t]*(.+)$") else {
        return tokens;
    };
    for captures in regex.captures_iter(&section) {
        if let (Some(key), Some(value)) = (captures.get(1), captures.get(2)) {
            tokens.insert(key.as_str().to_string(), value.as_str().trim().to_string());
        }
    }
    tokens
}

/// Adds or updates a pinned manifest id in `ManifestIds`.
pub fn add_manifest_id(config_path: &Path, depot_id: &str, manifest_id: &str) -> bool {
    let Some(content) = read_config(config_path) else {
        return false;
    };
    let has_header = compile(RE_MANIFEST_IDS)
        .map(|regex| regex.is_match(&content))
        .unwrap_or(false);
    if !has_header {
        let new_entry = format!(
            "\n#Override Depot manifest IDs\n#Use this to download older game versions or to lock a game to a specific version\nManifestIds:\n  {depot_id}: {manifest_id}\n"
        );
        create_backup(config_path);
        return atomic_write(config_path, &format!("{content}{new_entry}"));
    }
    let (fixed, _) = fix_token_section(&content, RE_MANIFEST_IDS);
    let content = fixed;
    let Some(header) = compile(RE_MANIFEST_IDS).and_then(|regex| regex.find(&content)) else {
        return false;
    };
    let mut start = header.end();
    if start < content.len() && content.as_bytes()[start] == b'\n' {
        start += 1;
    }
    let end = section_end(&content, start, RE_NEXT_KEY);
    let section = content[start..end].to_string();
    let existing_pattern = format!(r"(?m)^ {{2}}{}[ \t]*:[ \t]*(.+)$", escaped(depot_id));
    if let Some(captures) = compile(&existing_pattern).and_then(|regex| regex.captures(&section)) {
        let current = captures.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        if current == manifest_id {
            return false;
        }
        let match_start = captures.get(0).map(|m| m.start()).unwrap_or(0);
        let match_len = captures.get(0).map(|m| m.as_str().len()).unwrap_or(0);
        let line_start = start + match_start;
        let line_end = line_start + match_len;
        let new_line = format!("  {depot_id}: {manifest_id}");
        let new_content = format!(
            "{}{}{}",
            &content[..line_start],
            new_line,
            &content[line_end..]
        );
        create_backup(config_path);
        return atomic_write(config_path, &new_content);
    }
    let mut insert_at = start;
    let mut offset = 0usize;
    let Some(numeric_line) = compile(r"^[ \t]*\d+[ \t]*:") else {
        return false;
    };
    for line in section.split('\n') {
        offset += line.len() + 1;
        if numeric_line.is_match(line) {
            insert_at = start + offset;
        }
    }
    let new_line = format!("  {depot_id}: {manifest_id}\n");
    let new_content = format!(
        "{}{}{}",
        &content[..insert_at],
        new_line,
        &content[insert_at..]
    );
    create_backup(config_path);
    atomic_write(config_path, &new_content)
}

/// Removes a pinned manifest id from `ManifestIds`.
pub fn remove_manifest_id(config_path: &Path, depot_id: &str) -> bool {
    let pattern = format!(r"(?m)^ {{2}}{}[ \t]*:[ \t]*[^\n]*$", escaped(depot_id));
    remove_matching_entry(config_path, &pattern)
}

/// Reads pinned depot/manifest pairs from `ManifestIds`.
pub fn get_manifest_ids(config_path: &Path) -> BTreeMap<String, String> {
    let mut ids = BTreeMap::new();
    let Some(content) = read_config(config_path) else {
        return ids;
    };
    let section = get_manifest_ids_section(&content);
    let Some(regex) = compile(r"(?m)^[ \t]*(\d+)[ \t]*:[ \t]*(\d+)[ \t]*$") else {
        return ids;
    };
    for captures in regex.captures_iter(&section) {
        if let (Some(key), Some(value)) = (captures.get(1), captures.get(2)) {
            ids.insert(key.as_str().to_string(), value.as_str().to_string());
        }
    }
    ids
}

fn end_of_last_content_line(text: &str, base: usize) -> usize {
    let mut pos = base;
    let mut offset = 0usize;
    for line in text.split('\n') {
        offset += line.len() + 1;
        let stripped = line.trim();
        if !stripped.is_empty() && !stripped.starts_with('#') {
            pos = base + offset;
        }
    }
    pos
}

/// Adds a DLC entry under its parent app in `DlcData`.
pub fn add_dlc_data(config_path: &Path, parent_app_id: &str, dlc_id: &str, dlc_name: &str) -> bool {
    let Some(content) = read_config(config_path) else {
        return false;
    };
    let header = compile(RE_DLC_DATA).and_then(|regex| regex.find(&content));
    let safe_name = if dlc_name.is_empty() {
        "\"\"".to_string()
    } else {
        format!("\"{dlc_name}\"")
    };
    let Some(header) = header else {
        let new_entry = format!("DlcData:\n  {parent_app_id}:\n    {dlc_id}: {safe_name}\n");
        create_backup(config_path);
        return atomic_write(config_path, &format!("{content}\n{new_entry}"));
    };
    let mut start = header.end();
    if start < content.len() && content.as_bytes()[start] == b'\n' {
        start += 1;
    }
    let end = section_end(&content, start, RE_NEXT_KEY_SIMPLE);
    let section = &content[start..end];
    let parent_pattern = format!(r"(?m)^([ \t]*){}:[ \t]*(?:#.*)?$", escaped(parent_app_id));
    let Some(parent_match) = compile(&parent_pattern).and_then(|regex| regex.captures(section))
    else {
        let insert_pos = end_of_last_content_line(section, start);
        let new_entry = format!("  {parent_app_id}:\n    {dlc_id}: {safe_name}\n");
        let new_content = format!(
            "{}{}{}",
            &content[..insert_pos],
            new_entry,
            &content[insert_pos..]
        );
        create_backup(config_path);
        return atomic_write(config_path, &new_content);
    };
    let parent_indent = parent_match.get(1).map(|m| m.as_str().len()).unwrap_or(0);
    let parent_line_end = start + parent_match.get(0).map(|m| m.end()).unwrap_or(0);
    let remaining = &content[parent_line_end..end];
    let next_parent_pattern = format!(r"(?m)^\s{{{parent_indent}}}[0-9]");
    let next_parent = compile(&next_parent_pattern).and_then(|regex| regex.find(remaining));
    let (parent_section, insert_pos) = if let Some(found) = next_parent {
        (&remaining[..found.start()], parent_line_end + found.start())
    } else {
        (
            remaining,
            end_of_last_content_line(remaining, parent_line_end),
        )
    };
    let dup_pattern = format!(r#"(?m)^[ \t]*{}:[ \t]*""#, escaped(dlc_id));
    if compile(&dup_pattern)
        .map(|regex| regex.is_match(parent_section))
        .unwrap_or(false)
    {
        return false;
    }
    let new_entry = format!(
        "{}{}: {}\n",
        " ".repeat(parent_indent + 2),
        dlc_id,
        safe_name
    );
    let new_content = format!(
        "{}{}{}",
        &content[..insert_pos],
        new_entry,
        &content[insert_pos..]
    );
    create_backup(config_path);
    atomic_write(config_path, &new_content)
}

fn fake_ids_section(content: &str) -> Option<String> {
    let regex = compile(RE_FAKE_APP_IDS)?;
    let found = regex.find(content)?;
    let after = &content[found.end()..];
    let next = compile(RE_NEXT_KEY_SIMPLE)?;
    Some(match next.find(after) {
        Some(found) => after[..found.start()].to_string(),
        None => after.to_string(),
    })
}

/// Returns all real app ids mapped to `fake_appid` (default Spacewar).
pub fn get_fake_app_ids(config_path: &Path, fake_appid: &str) -> BTreeSet<String> {
    let fake = if fake_appid.is_empty() {
        DEFAULT_FAKE_APPID
    } else {
        fake_appid
    };
    let mut ids = BTreeSet::new();
    let Some(content) = read_config(config_path) else {
        return ids;
    };
    let Some(section) = fake_ids_section(&content) else {
        return ids;
    };
    let pattern = format!(r"(?m)^[ \t]*(\d+)[ \t]*:[ \t]*{}", escaped(fake));
    let Some(regex) = compile(&pattern) else {
        return ids;
    };
    for captures in regex.captures_iter(&section) {
        if let Some(matched) = captures.get(1) {
            ids.insert(matched.as_str().trim().to_string());
        }
    }
    ids
}

/// Returns the fake app id mapped to a real app id.
pub fn get_fake_appid(config_path: &Path, app_id: &str) -> Option<String> {
    let content = read_config(config_path)?;
    let section = fake_ids_section(&content)?;
    let pattern = format!(r"(?m)^[ \t]*{}[ \t]*:[ \t]*(\d+)", escaped(app_id));
    let regex = compile(&pattern)?;
    regex
        .captures(&section)
        .and_then(|caps| caps.get(1))
        .map(|matched| matched.as_str().trim().to_string())
}

/// Adds an app id to `FakeAppIds` (default target Spacewar 480).
pub fn add_fake_app_id(
    config_path: &Path,
    app_id: &str,
    game_name: &str,
    fake_appid: &str,
) -> bool {
    let fake = if fake_appid.is_empty() {
        DEFAULT_FAKE_APPID
    } else {
        fake_appid
    };
    let suffix = if fake == "480" {
        "Spacewar"
    } else {
        "SLSonline"
    };
    let Some(content) = read_config(config_path) else {
        if let Some(parent) = config_path.parent()
            && !parent.as_os_str().is_empty()
            && std::fs::create_dir_all(parent).is_err()
        {
            return false;
        }
        let mut entry = format!("FakeAppIds:\n  {app_id}: {fake}");
        if !game_name.is_empty() {
            entry.push_str(&format!("  # {game_name} -> {suffix}"));
        }
        entry.push('\n');
        return atomic_write(config_path, &entry);
    };
    let existing_pattern = format!(
        r"(?m)^[ \t]*{}[ \t]*:[ \t]*{}",
        escaped(app_id),
        escaped(fake)
    );
    if compile(&existing_pattern)
        .map(|regex| regex.is_match(&content))
        .unwrap_or(false)
    {
        return false;
    }
    let mut entry = format!("  {app_id}: {fake}");
    if !game_name.is_empty() {
        entry.push_str(&format!("  # {game_name} -> {suffix}"));
    }
    entry.push('\n');
    let header = compile(RE_FAKE_APP_IDS).and_then(|regex| regex.find(&content));
    let new_content = if let Some(found) = header {
        let mut start = found.end();
        if start < content.len() && content.as_bytes()[start] == b'\n' {
            start += 1;
        }
        let remaining = &content[start..];
        let lines: Vec<&str> = remaining.split('\n').collect();
        let mut last_entry_end = start;
        let mut broke = false;
        for (i, line) in lines.iter().enumerate() {
            let stripped = line.trim();
            let first_digit = stripped
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_digit());
            if !stripped.is_empty() && first_digit {
                let consumed: usize = lines[..=i].iter().map(|entry| entry.len() + 1).sum();
                last_entry_end = start + consumed;
            } else if stripped.is_empty() || stripped.starts_with('#') {
                continue;
            } else {
                broke = true;
                break;
            }
        }
        if !broke {
            last_entry_end = content.len();
        }
        format!(
            "{}{}{}",
            &content[..last_entry_end],
            entry,
            &content[last_entry_end..]
        )
    } else {
        format!("{content}\nFakeAppIds:\n{entry}")
    };
    create_backup(config_path);
    atomic_write(config_path, &new_content)
}

/// Removes an app id from `FakeAppIds` for the given fake target.
pub fn remove_fake_app_id(config_path: &Path, app_id: &str, fake_appid: &str) -> bool {
    let fake = if fake_appid.is_empty() {
        DEFAULT_FAKE_APPID
    } else {
        fake_appid
    };
    let pattern = format!(
        r"(?m)^[ \t]*{}[ \t]*:[ \t]*{}(?:[ \t]*#.*)?$",
        escaped(app_id),
        escaped(fake)
    );
    remove_matching_entry(config_path, &pattern)
}
