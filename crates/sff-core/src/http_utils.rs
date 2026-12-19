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

//! Shared HTTP helpers ported from `sff/network/http_utils.py`.

use std::path::Path;

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest, HttpResponse};

/// Default timeout for small text/JSON requests (seconds).
pub const DEFAULT_REQUEST_TIMEOUT_SECS: f64 = 10.0;
/// Default timeout for file downloads (seconds).
pub const DEFAULT_DOWNLOAD_TIMEOUT_SECS: f64 = 60.0;
/// Timeout used by the temporary-file download helper (seconds).
pub const STREAM_DOWNLOAD_TIMEOUT_SECS: f64 = 120.0;

/// Proxy environment keys inspected at startup.
pub const PROXY_ENV_KEYS: [&str; 6] = [
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "all_proxy",
];
/// Proxy URL schemes the HTTP stack supports.
pub const SUPPORTED_PROXY_SCHEMES: [&str; 4] = ["http", "https", "socks5", "socks5h"];

/// Removes proxy environment variables whose scheme is not supported,
/// logging one warning per removed key.
pub fn sanitize_proxy_env(
    get: &mut dyn FnMut(&str) -> Option<String>,
    remove: &mut dyn FnMut(&str),
    log: &dyn Fn(&str),
) {
    for key in PROXY_ENV_KEYS {
        let Some(raw) = get(key) else {
            continue;
        };
        if raw.is_empty() {
            continue;
        }
        let Some((scheme_part, _)) = raw.split_once("://") else {
            continue;
        };
        let scheme = scheme_part.trim().to_lowercase();
        if !scheme.is_empty() && !SUPPORTED_PROXY_SCHEMES.contains(&scheme.as_str()) {
            log(&format!(
                "Unsupported proxy scheme '{scheme}' in {key}, falling back to direct connection"
            ));
            remove(key);
        }
    }
}

fn seconds_to_ms(seconds: f64) -> u64 {
    if seconds.is_finite() && seconds > 0.0 {
        (seconds * 1000.0) as u64
    } else {
        0
    }
}

fn build_get(url: &str, headers: &[(&str, &str)], timeout_secs: Option<f64>) -> HttpRequest {
    let mut request = HttpRequest::get(url);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if let Some(seconds) = timeout_secs {
        request = request.timeout_ms(seconds_to_ms(seconds));
    }
    request
}

fn log_response_error(status: u16, body: &[u8], redact_url: bool, log: &dyn Fn(&str)) {
    if redact_url {
        log(&format!("Error {status} (body redacted)"));
    } else {
        let text = String::from_utf8_lossy(body);
        let preview: String = text.chars().take(200).collect();
        log(&format!("Error {status}: {preview}"));
    }
}

/// Fetches a URL as text, returning `None` on non-200 or transport errors.
pub fn fetch_text(
    http: &dyn HttpClient,
    url: &str,
    headers: &[(&str, &str)],
    timeout_secs: f64,
    redact_url: bool,
    log: &dyn Fn(&str),
) -> Option<String> {
    let log_url = if redact_url { "<redacted>" } else { url };
    log(&format!("Making request to {log_url}"));
    let response = match http.send(&build_get(url, headers, Some(timeout_secs))) {
        Ok(response) => response,
        Err(err) => {
            log(&format!("Request error: {err}"));
            return None;
        }
    };
    if response.status == 200 {
        log(&format!("Received {} bytes", response.body.len()));
        Some(String::from_utf8_lossy(&response.body).into_owned())
    } else {
        log_response_error(response.status, &response.body, redact_url, log);
        None
    }
}

/// Fetches a URL and parses the JSON body, returning `None` on any failure.
pub fn fetch_json(
    http: &dyn HttpClient,
    url: &str,
    headers: &[(&str, &str)],
    timeout_secs: f64,
    redact_url: bool,
    log: &dyn Fn(&str),
) -> Option<Value> {
    let log_url = if redact_url { "<redacted>" } else { url };
    log(&format!("Making request to {log_url}"));
    let response = match http.send(&build_get(url, headers, Some(timeout_secs))) {
        Ok(response) => response,
        Err(err) => {
            log(&format!("Request error: {err}"));
            return None;
        }
    };
    if response.status == 200 {
        log(&format!("Received {} bytes", response.body.len()));
        response.json()
    } else {
        log_response_error(response.status, &response.body, redact_url, log);
        None
    }
}

/// Resolves a game name from a local cache, then the Steam store API, then an
/// optional prompt or `App <id>` fallback.
pub fn resolve_game_name(
    app_id: &str,
    local_lookup: &dyn Fn(&str) -> String,
    http: &dyn HttpClient,
    log: &dyn Fn(&str),
    prompt: Option<&dyn Fn(&str) -> String>,
) -> String {
    let local = local_lookup(app_id);
    if !local.is_empty() {
        log(&format!("get_game_name({app_id}): local cache -> {local}"));
        return local;
    }
    let url = format!("https://store.steampowered.com/api/appdetails/?appids={app_id}");
    let official = fetch_json(http, &url, &[], DEFAULT_REQUEST_TIMEOUT_SECS, false, log);
    if let Some(info) = official
        && let Some(name) = info
            .get(app_id)
            .and_then(|entry| entry.get("data"))
            .and_then(|data| data.get("name"))
            .and_then(Value::as_str)
        && !name.is_empty()
    {
        log(&format!("get_game_name({app_id}): store API -> {name}"));
        return name.to_string();
    }
    match prompt {
        Some(prompt) => prompt("Request failed. Type the name of the game: "),
        None => {
            log(&format!(
                "get_game_name({app_id}): unresolved, GUI fallback 'App {app_id}'"
            ));
            format!("App {app_id}")
        }
    }
}

/// Downloads a URL to `path`, creating parent folders; returns false on error.
pub fn download_to_path(
    http: &dyn HttpClient,
    url: &str,
    path: &Path,
    headers: &[(&str, &str)],
    timeout_secs: Option<f64>,
    log: &dyn Fn(&str),
) -> bool {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        log(&format!("Download error: {err}"));
        return false;
    }
    let request = build_get(url, headers, timeout_secs);
    let response = match http.send(&request) {
        Ok(response) => response,
        Err(err) => {
            log(&format!("Download error: {err}"));
            return false;
        }
    };
    if !response.is_success() {
        log(&format!("Download error: HTTP {}", response.status));
        return false;
    }
    if let Err(err) = std::fs::write(path, &response.body) {
        log(&format!("Download error: {err}"));
        return false;
    }
    true
}

fn append_params(url: &str, params: &[(&str, &str)]) -> String {
    if params.is_empty() {
        return url.to_string();
    }
    let Ok(mut parsed) = url::Url::parse(url) else {
        return url.to_string();
    };
    {
        let mut pairs = parsed.query_pairs_mut();
        for (key, value) in params {
            pairs.append_pair(key, value);
        }
    }
    parsed.to_string()
}

/// Downloads a URL into memory with the streaming helper's 120-second timeout.
pub fn download_to_bytes(
    http: &dyn HttpClient,
    url: &str,
    headers: &[(&str, &str)],
    params: &[(&str, &str)],
) -> Option<Vec<u8>> {
    let full_url = append_params(url, params);
    let response: Result<HttpResponse, _> = http.send(&build_get(
        &full_url,
        headers,
        Some(STREAM_DOWNLOAD_TIMEOUT_SECS),
    ));
    let response = response.ok()?;
    if !response.is_success() {
        return None;
    }
    Some(response.body)
}
