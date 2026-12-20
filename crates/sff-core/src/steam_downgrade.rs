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

//! Steam client downgrade table, update blocking and build metadata helpers.
//!
//! Versions come from Lightwo's Steam client downgrade table. Downgrading runs
//! Steam's own updater against the archived package URL and pins `steam.cfg`
//! so the client does not immediately update back to the latest build.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::http::{HttpClient, HttpRequest};

/// URL of the Steam client downgrade table.
pub const DOWNGRADE_TABLE_URL: &str =
    "https://blog.lightwo.net/steam-client-downgrades-survival-kit.html";
/// Lines written to `steam.cfg` to block Steam client updates.
pub const UPDATE_BLOCK_LINES: [&str; 2] = [
    "BootStrapperInhibitAll=enable",
    "BootStrapperForceSelfUpdate=disable",
];

/// One archived Steam client version from the downgrade table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteamClientVersion {
    /// Wayback timestamp (`YYYYMMDDHHMMSS`).
    pub date: String,
    /// Steam client manifest/build version.
    pub manifest: String,
    /// Short release notes from the table.
    pub notes: String,
}

fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

/// Parses the downgrade table HTML into versions ordered newest first.
pub fn parse_downgrade_table(html: &str) -> Vec<SteamClientVersion> {
    let start = html.find("id=\"the-downgrade-table_1\"");
    let end = html.find("id=\"the-downgrade-table-steamcmd_1\"");
    let section = match (start, end) {
        (Some(start), Some(end)) if end > start => &html[start..end],
        (Some(start), _) => &html[start..],
        (None, Some(end)) => &html[..end],
        _ => html,
    };
    let Ok(row_re) = Regex::new(
        r"(?is)<tr>\s*<td>\s*(\d{14})\s*</td>\s*<td>\s*(\d+)\s*</td>\s*<td>(.*?)</td>\s*</tr>",
    ) else {
        return Vec::new();
    };
    let Ok(tag_re) = Regex::new(r"(?is)<[^>]+>") else {
        return Vec::new();
    };
    let mut versions = Vec::new();
    for captures in row_re.captures_iter(section) {
        let (Some(date), Some(manifest), Some(notes)) =
            (captures.get(1), captures.get(2), captures.get(3))
        else {
            continue;
        };
        let clean_notes = decode_entities(&tag_re.replace_all(notes.as_str(), " "));
        let notes = clean_notes
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace(" ,", ",")
            .replace(" .", ".");
        versions.push(SteamClientVersion {
            date: date.as_str().to_string(),
            manifest: manifest.as_str().to_string(),
            notes,
        });
    }
    versions.sort_by(|left, right| right.date.cmp(&left.date));
    versions
}

/// Fetches and parses the online downgrade table.
pub fn fetch_downgrade_versions(
    http: &dyn HttpClient,
    timeout_ms: u64,
) -> Result<Vec<SteamClientVersion>, String> {
    let request = HttpRequest::get(DOWNGRADE_TABLE_URL).timeout_ms(timeout_ms);
    let response = http
        .send(&request)
        .map_err(|err| format!("Could not fetch Steam downgrade list: {err}"))?;
    if response.status != 200 {
        return Err(format!(
            "Steam downgrade list returned HTTP {}",
            response.status
        ));
    }
    let html = String::from_utf8_lossy(&response.body);
    let versions = parse_downgrade_table(&html);
    if versions.is_empty() {
        return Err("No Steam client versions found in the downgrade table.".to_string());
    }
    Ok(versions)
}

/// Cache path for the last fetched downgrade versions.
pub fn versions_cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("steam_downgrade_versions.json")
}

/// Loads cached downgrade versions, returning an empty list on failure.
pub fn load_versions_cache(path: &Path) -> Vec<SteamClientVersion> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<SteamClientVersion>>(&text).unwrap_or_default()
}

/// Saves downgrade versions atomically.
pub fn save_versions_cache(path: &Path, versions: &[SteamClientVersion]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(versions).map_err(io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, body)?;
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path)?;
    }
    Ok(())
}

/// Wayback package base URL for a downgrade timestamp.
pub fn override_url(date: &str) -> Option<String> {
    if date.len() != 14 || !date.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(format!(
        "https://web.archive.org/web/{date}if_/media.steampowered.com/client"
    ))
}

/// Steam updater argument list for downgrading to an archived version.
pub fn downgrade_args(date: &str) -> Option<Vec<String>> {
    let url = override_url(date)?;
    Some(vec![
        "-forcesteamupdate".to_string(),
        "-forcepackagedownload".to_string(),
        "-overridepackageurl".to_string(),
        url,
        "-exitsteam".to_string(),
        "-clearbeta".to_string(),
    ])
}

/// Steam configuration path that blocks client updates.
pub fn steam_cfg_path(steam_path: &Path) -> PathBuf {
    steam_path.join("steam.cfg")
}

fn is_block_line(line: &str) -> bool {
    UPDATE_BLOCK_LINES
        .iter()
        .any(|block| line.trim().eq_ignore_ascii_case(block))
}

/// True when `steam.cfg` contains an update-blocking line.
pub fn update_block_enabled(steam_path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(steam_cfg_path(steam_path)) else {
        return false;
    };
    text.lines().any(is_block_line)
}

fn read_lines(path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(|line| line.trim_end_matches('\r').to_string())
        .collect()
}

fn join_lines(lines: &[String]) -> String {
    let mut body = lines.join("\r\n");
    if !body.is_empty() {
        body.push_str("\r\n");
    }
    body
}

/// Adds the update-blocking lines to `steam.cfg`, preserving other settings.
pub fn write_update_block(steam_path: &Path) -> io::Result<()> {
    fs::create_dir_all(steam_path)?;
    let path = steam_cfg_path(steam_path);
    let mut lines = read_lines(&path);
    for block in UPDATE_BLOCK_LINES {
        if !lines
            .iter()
            .any(|line| line.trim().eq_ignore_ascii_case(block))
        {
            lines.push(block.to_string());
        }
    }
    fs::write(path, join_lines(&lines))
}

/// Removes the update-blocking lines from `steam.cfg`.
pub fn remove_update_block(steam_path: &Path) -> io::Result<bool> {
    let path = steam_cfg_path(steam_path);
    if !path.is_file() {
        return Ok(false);
    }
    let lines = read_lines(&path);
    let original_len = lines.len();
    let kept: Vec<String> = lines
        .into_iter()
        .filter(|line| !is_block_line(line))
        .collect();
    let changed = kept.len() != original_len;
    if !changed {
        return Ok(false);
    }
    if kept.iter().all(|line| line.trim().is_empty()) {
        fs::remove_file(&path)?;
    } else {
        fs::write(&path, join_lines(&kept))?;
    }
    Ok(true)
}

/// Resets the installed client manifest version so Steam updates again.
pub fn reset_installed_manifest_version(steam_path: &Path) -> io::Result<bool> {
    let path = steam_path
        .join("package")
        .join("steam_client_win64.manifest");
    if !path.is_file() {
        return Ok(false);
    }
    let text = fs::read_to_string(&path)?;
    let Ok(version_re) = Regex::new(r#"(?m)("version"\s+)"\d+""#) else {
        return Ok(false);
    };
    let updated = version_re.replace(&text, "$1\"1\"");
    if updated == text {
        return Ok(false);
    }
    fs::write(path, updated.as_ref())?;
    Ok(true)
}

/// Reads the current Steam client build id from LumaCore status or the
/// installed package manifest.
pub fn read_current_build(steam_path: &Path) -> String {
    let status_path = steam_path.join("lumacore").join("status.json");
    if let Ok(text) = fs::read_to_string(status_path)
        && let Ok(payload) = serde_json::from_str::<Value>(&text)
    {
        let build = match payload.get("build_id") {
            Some(Value::String(text)) => text.trim().to_string(),
            Some(Value::Number(number)) => number.to_string(),
            _ => String::new(),
        };
        if !build.is_empty() {
            return build;
        }
    }
    let manifest_path = steam_path
        .join("package")
        .join("steam_client_win64.manifest");
    let Ok(text) = fs::read_to_string(manifest_path) else {
        return String::new();
    };
    let Ok(version_re) = Regex::new(r#"(?m)^\s*"version"\s+"(\d+)""#) else {
        return String::new();
    };
    version_re
        .captures(&text)
        .and_then(|captures| captures.get(1))
        .map(|value| value.as_str().to_string())
        .unwrap_or_default()
}
