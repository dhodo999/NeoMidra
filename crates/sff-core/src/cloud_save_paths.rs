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

//! Ludusavi manifest save-path resolver ported from
//! `sff/cloud/cloud_save_paths.py`.
//!
//! The manifest blocks are parsed with a focused line-based reader instead
//! of a full YAML dependency; it covers the subset used by save entries
//! (`files`, `tags`, `when`, `installDir` and `steam.id`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

/// Path of the bundled Ludusavi manifest under an `sff` folder.
pub fn manifest_path(sff_dir: &Path) -> PathBuf {
    sff_dir.join("data").join("manifest.yaml")
}

/// One `files:` entry from a game block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveFileEntry {
    /// Raw path template (placeholders unresolved).
    pub path_template: String,
    /// Ludusavi tags such as `save` or `config`.
    pub tags: Vec<String>,
    /// Optional `when` condition maps.
    pub when: Vec<BTreeMap<String, String>>,
}

/// Parsed fields of one game block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedGameBlock {
    /// Save/config file entries in manifest order.
    pub files: Vec<SaveFileEntry>,
    /// Install directory names.
    pub install_dirs: Vec<String>,
    /// Steam app id when detected.
    pub steam_id: Option<u64>,
}

/// Lazily indexed raw manifest text.
#[derive(Debug, Clone, Default)]
pub struct ManifestIndex {
    lines: Vec<String>,
    root_keys: Vec<usize>,
    steam_index: BTreeMap<String, usize>,
}

fn steam_id_regex() -> Option<&'static Regex> {
    static REGEX: OnceLock<Option<Regex>> = OnceLock::new();
    REGEX
        .get_or_init(|| Regex::new(r"(?m)^  steam:[ \t]*\r?\n    id:[ \t]*([0-9]+)").ok())
        .as_ref()
}

impl ManifestIndex {
    /// Indexes a manifest YAML document by Steam app id.
    pub fn from_text(text: &str) -> ManifestIndex {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let mut root_keys: Vec<usize> = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let Some(first) = line.chars().next() else {
                continue;
            };
            if !matches!(first, ' ' | '\t' | '\n' | '\r' | '#') && line.contains(':') {
                root_keys.push(index);
            }
        }
        let mut steam_index = BTreeMap::new();
        for (idx, start) in root_keys.iter().enumerate() {
            let end = root_keys.get(idx + 1).copied().unwrap_or(lines.len());
            let block_text = lines[*start..end].join("\n");
            if let Some(caps) = steam_id_regex().and_then(|regex| regex.captures(&block_text))
                && let Some(id) = caps.get(1)
            {
                steam_index.insert(id.as_str().to_string(), *start);
            }
        }
        ManifestIndex {
            lines,
            root_keys,
            steam_index,
        }
    }

    /// Raw game block for a Steam app id.
    pub fn game_block(&self, app_id: u64) -> Option<String> {
        let start = *self.steam_index.get(&app_id.to_string())?;
        let end = self
            .root_keys
            .iter()
            .copied()
            .find(|index| *index > start)
            .unwrap_or(self.lines.len());
        Some(self.lines[start..end].join("\n"))
    }
}

fn leading_spaces(line: &str) -> usize {
    line.chars().take_while(|ch| *ch == ' ').count()
}

fn unescape_double(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn unquote_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        return unescape_double(&trimmed[1..trimmed.len() - 1]);
    }
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        return trimmed[1..trimmed.len() - 1].replace("''", "'");
    }
    trimmed.to_string()
}

fn split_yaml_key(raw: &str) -> Option<(String, String)> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(rest) = text.strip_prefix('"') {
        let mut key = String::new();
        let mut chars = rest.char_indices();
        let mut close_at = None;
        while let Some((idx, ch)) = chars.next() {
            if ch == '\\' {
                if let Some((_, next)) = chars.next() {
                    key.push(next);
                }
            } else if ch == '"' {
                close_at = Some(idx);
                break;
            } else {
                key.push(ch);
            }
        }
        let close_idx = close_at?;
        let after = rest[close_idx + 1..].trim_start();
        let value = after.strip_prefix(':')?.trim().to_string();
        return Some((key, value));
    }
    if let Some(rest) = text.strip_prefix('\'') {
        let mut key = String::new();
        let mut chars = rest.char_indices().peekable();
        let mut close_at = None;
        while let Some((idx, ch)) = chars.next() {
            if ch == '\'' {
                if matches!(chars.peek(), Some((_, '\''))) {
                    chars.next();
                    key.push('\'');
                } else {
                    close_at = Some(idx);
                    break;
                }
            } else {
                key.push(ch);
            }
        }
        let close_idx = close_at?;
        let after = rest[close_idx + 1..].trim_start();
        let value = after.strip_prefix(':')?.trim().to_string();
        return Some((key, value));
    }
    let bytes = text.as_bytes();
    let mut delimiter = None;
    for (index, ch) in text.char_indices() {
        if ch == ':' {
            let next = bytes.get(index + 1).copied();
            if next.is_none() || next.is_some_and(|byte| byte == b' ' || byte == b'\t') {
                delimiter = Some(index);
                break;
            }
        }
    }
    let index = delimiter?;
    Some((
        text[..index].trim().to_string(),
        text[index + 1..].trim().to_string(),
    ))
}

fn parse_flow_list(raw: &str) -> Vec<String> {
    let inner = raw.trim().trim_start_matches('[').trim_end_matches(']');
    inner
        .split(',')
        .map(unquote_scalar)
        .filter(|value| !value.is_empty())
        .collect()
}

fn parse_flow_map(raw: &str) -> BTreeMap<String, String> {
    let inner = raw.trim().trim_start_matches('{').trim_end_matches('}');
    let mut map = BTreeMap::new();
    for part in inner.split(',') {
        if let Some((key, value)) = split_yaml_key(part.trim()) {
            map.insert(unquote_scalar(&key), unquote_scalar(&value));
        }
    }
    map
}

fn parse_tags_value(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[') {
        return parse_flow_list(trimmed);
    }
    vec![unquote_scalar(trimmed)]
}

/// Parses `files`, `installDir` and `steam.id` from one game block.
pub fn parse_game_block(block: &str) -> ParsedGameBlock {
    let lines: Vec<&str> = block.lines().collect();
    let mut parsed = ParsedGameBlock::default();
    if let Some(caps) = steam_id_regex().and_then(|regex| regex.captures(block))
        && let Some(id) = caps.get(1)
    {
        parsed.steam_id = id.as_str().parse::<u64>().ok();
    }
    let mut section = "";
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            i += 1;
            continue;
        }
        let indent = leading_spaces(line);
        if indent == 2 && trimmed.ends_with(':') && !trimmed.starts_with('-') {
            let name = trimmed.trim_end_matches(':').trim();
            section = match name {
                "files" => "files",
                "installDir" => "installDir",
                _ => "other",
            };
            i += 1;
            continue;
        }
        if section == "installDir" && indent == 4 {
            if let Some((key, _)) = split_yaml_key(trimmed) {
                parsed.install_dirs.push(unquote_scalar(&key));
            }
            i += 1;
            continue;
        }
        if section == "files" && indent == 4 {
            let Some((path_template, _)) = split_yaml_key(trimmed) else {
                i += 1;
                continue;
            };
            let mut entry = SaveFileEntry {
                path_template: unquote_scalar(&path_template),
                ..SaveFileEntry::default()
            };
            i += 1;
            while i < lines.len() {
                let inner_line = lines[i];
                let inner_trimmed = inner_line.trim();
                let inner_indent = leading_spaces(inner_line);
                if inner_trimmed.is_empty() || inner_trimmed.starts_with('#') {
                    i += 1;
                    continue;
                }
                if inner_indent <= 4 {
                    break;
                }
                if inner_indent == 6
                    && let Some((key, value)) = split_yaml_key(inner_trimmed)
                {
                    if key == "tags" {
                        if !value.is_empty() {
                            entry.tags.extend(parse_tags_value(&value));
                            i += 1;
                        } else {
                            i += 1;
                            while i < lines.len() {
                                let l2 = lines[i];
                                let lt2 = l2.trim();
                                let li2 = leading_spaces(l2);
                                if lt2.is_empty() {
                                    i += 1;
                                    continue;
                                }
                                if li2 <= 6 {
                                    break;
                                }
                                if let Some(rest) = lt2.strip_prefix('-') {
                                    let tag = unquote_scalar(rest.trim());
                                    if !tag.is_empty() {
                                        entry.tags.push(tag);
                                    }
                                }
                                i += 1;
                            }
                        }
                        continue;
                    }
                    if key == "when" {
                        if !value.is_empty() {
                            if value.starts_with('{') {
                                let map = parse_flow_map(&value);
                                if !map.is_empty() {
                                    entry.when.push(map);
                                }
                            }
                            i += 1;
                        } else {
                            i += 1;
                            let mut current: Option<BTreeMap<String, String>> = None;
                            while i < lines.len() {
                                let l2 = lines[i];
                                let lt2 = l2.trim();
                                let li2 = leading_spaces(l2);
                                if lt2.is_empty() {
                                    i += 1;
                                    continue;
                                }
                                if li2 <= 6 {
                                    break;
                                }
                                let content = if let Some(rest) = lt2.strip_prefix("- ") {
                                    if let Some(cur) = current.take() {
                                        entry.when.push(cur);
                                    }
                                    current = Some(BTreeMap::new());
                                    rest.trim()
                                } else if lt2 == "-" {
                                    if let Some(cur) = current.take() {
                                        entry.when.push(cur);
                                    }
                                    current = Some(BTreeMap::new());
                                    ""
                                } else {
                                    lt2
                                };
                                if !content.is_empty() {
                                    if current.is_none() {
                                        current = Some(BTreeMap::new());
                                    }
                                    if let Some((k, v)) = split_yaml_key(content)
                                        && let Some(cur) = current.as_mut()
                                    {
                                        cur.insert(unquote_scalar(&k), unquote_scalar(&v));
                                    }
                                }
                                i += 1;
                            }
                            if let Some(cur) = current.take() {
                                entry.when.push(cur);
                            }
                        }
                        continue;
                    }
                }
                i += 1;
            }
            parsed.files.push(entry);
            continue;
        }
        i += 1;
    }
    parsed
}

/// Evaluates a save entry's `when` conditions like the predecessor.
pub fn matches_when(conditions: &[BTreeMap<String, String>], is_windows: bool) -> bool {
    if conditions.is_empty() {
        return true;
    }
    for cond in conditions {
        let cond_os = cond
            .get("os")
            .map(|value| value.to_lowercase())
            .unwrap_or_default();
        let cond_store = cond
            .get("store")
            .map(|value| value.to_lowercase())
            .unwrap_or_default();
        if !cond_os.is_empty() && ((cond_os == "windows") != is_windows) {
            return false;
        }
        if !cond_store.is_empty() && cond_store != "steam" {
            return false;
        }
    }
    true
}

fn path_separator(home: &str) -> char {
    if home.contains('\\') { '\\' } else { '/' }
}

/// Resolves placeholders and expands wildcard matches.
pub fn resolve_placeholder(
    path_template: &str,
    base: &str,
    root: &str,
    home: &str,
    is_windows: bool,
    env: &dyn Fn(&str) -> Option<String>,
    glob: &dyn Fn(&str) -> Vec<String>,
) -> Vec<String> {
    let sep = path_separator(home);
    let mut text = path_template
        .replace("<base>", base)
        .replace("<root>", root)
        .replace("<home>", home);
    if is_windows {
        text = text.replace("<winDocuments>", &format!("{home}{sep}Documents"));
        text = text.replace("<winAppData>", &env("APPDATA").unwrap_or_default());
        text = text.replace(
            "<winLocalAppData>",
            &env("LOCALAPPDATA").unwrap_or_default(),
        );
        let local_low = env("LOCALAPPDATA").unwrap_or_default();
        let local_sep = path_separator(&local_low);
        text = text.replace(
            "<winLocalAppDataLow>",
            &format!("{local_low}{local_sep}..{local_sep}LocalLow"),
        );
        text = text.replace("<winProgramData>", &env("PROGRAMDATA").unwrap_or_default());
    } else {
        text = text.replace("<xdgData>", &format!("{home}{sep}.local{sep}share"));
        text = text.replace("<xdgConfig>", &format!("{home}{sep}.config"));
    }
    text = text.replace("<storeUserId>", "*");
    text = text.replace("<storeGameId>", "*");
    let os_user = match env("USERNAME") {
        Some(value) => value,
        None => env("USER").unwrap_or_default(),
    };
    text = text.replace("<osUserName>", &os_user);
    if text.contains(['*', '?', '[']) {
        let mut matches = glob(&text);
        if matches.is_empty() {
            return vec![text];
        }
        matches.sort();
        return matches;
    }
    vec![text]
}

/// Resolves save-tagged paths for a parsed game block.
pub fn get_save_paths(
    parsed: &ParsedGameBlock,
    game_base_dir: &str,
    is_windows: bool,
    home: &str,
    env: &dyn Fn(&str) -> Option<String>,
    glob: &dyn Fn(&str) -> Vec<String>,
) -> Vec<String> {
    let base_path = Path::new(game_base_dir);
    let base = base_path.display().to_string();
    let root = base_path
        .parent()
        .map(|parent| parent.display().to_string())
        .unwrap_or_default();
    let mut paths = Vec::new();
    for entry in &parsed.files {
        if !entry.tags.iter().any(|tag| tag == "save") {
            continue;
        }
        if !matches_when(&entry.when, is_windows) {
            continue;
        }
        paths.extend(resolve_placeholder(
            &entry.path_template,
            &base,
            &root,
            home,
            is_windows,
            env,
            glob,
        ));
    }
    paths
}

/// Install directory names declared for a parsed game block.
pub fn get_install_dir_candidates(parsed: &ParsedGameBlock) -> Vec<String> {
    parsed.install_dirs.clone()
}
