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

//! Self-updater GitHub queries and version comparison.
//!
//! Port of `sff/updater.py` (updates always come from the SFF releases
//! repository).

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest};

/// Latest release endpoint.
pub const LATEST_URL: &str = "https://api.github.com/repos/drappula/SFF/releases/latest";

/// Release list endpoint used when the latest release is a draft.
pub const RELEASES_URL: &str = "https://api.github.com/repos/drappula/SFF/releases";

/// Parses numeric components of a version tag (`v` prefix stripped, stops at
/// the first non-numeric part).
pub fn parse_version(tag: &str) -> Vec<u64> {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    let mut out = Vec::new();
    for part in trimmed.split(['.', '-']) {
        match part.parse::<u64>() {
            Ok(number) => out.push(number),
            Err(_) => break,
        }
    }
    out
}

/// Whether `remote_tag` is a newer version than `current` (missing parts
/// compare as zero).
pub fn is_newer_version(remote_tag: &str, current: &str) -> bool {
    let mut remote = parse_version(remote_tag);
    let mut cur = parse_version(current);
    let len = remote.len().max(cur.len());
    remote.resize(len, 0);
    cur.resize(len, 0);
    remote > cur
}

fn github_headers(request: HttpRequest) -> HttpRequest {
    request
        .header("Accept", "application/vnd.github.v3+json")
        .header("User-Agent", "SteaMidra-Updater")
        .timeout_ms(20_000)
}

fn get_json(http: &dyn HttpClient, url: &str) -> Option<Value> {
    let response = http.send(&github_headers(HttpRequest::get(url))).ok()?;
    if !response.is_success() {
        return None;
    }
    response.json()
}

/// Fetches the latest stable release: `/releases/latest`, falling back to
/// the release list when that fails, skipping drafts/prereleases.
pub fn get_latest_stable(http: &dyn HttpClient) -> Option<Value> {
    if let Some(response) = get_json(http, LATEST_URL)
        && response.is_object()
    {
        return Some(response);
    }
    let list = get_json(http, RELEASES_URL)?;
    let Value::Array(releases) = list else {
        return None;
    };
    for release in releases {
        if release.get("draft").and_then(Value::as_bool) == Some(true)
            || release.get("prerelease").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        return Some(release);
    }
    None
}

/// Checks whether a newer release exists than `current_version`.
pub fn update_available(http: &dyn HttpClient, current_version: &str) -> (bool, Option<Value>) {
    let Some(release) = get_latest_stable(http) else {
        return (false, None);
    };
    let remote_tag = release
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !is_newer_version(remote_tag, current_version) {
        return (false, Some(release));
    }
    (true, Some(release))
}

/// GitHub release-by-tag URL.
pub fn release_notes_url(version: &str) -> String {
    format!("https://api.github.com/repos/drappula/SFF/releases/tags/{version}")
}

/// Fetches the rendered release notes body; returns `""` on any failure.
pub fn fetch_release_notes(http: &dyn HttpClient, version: &str) -> String {
    if version.is_empty() {
        return String::new();
    }
    let Some(response) = get_json(http, &release_notes_url(version)) else {
        return String::new();
    };
    response
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}
