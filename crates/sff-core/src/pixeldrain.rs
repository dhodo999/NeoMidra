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

//! Pixeldrain downloader with the gamedrive.org proxy bypass.
//!
//! Port of `sff/network/pixeldrain.py`: proxy list fetch/cache, proxy URL
//! normalisation, pixeldrain id extraction, content-disposition filename
//! parsing, archive validation and the proxy-then-direct download flow.
//! The HTTP response body is written in one piece through [`HttpClient`].
//! Random proxy order is replaced by cache order for determinism.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Value, json};
use url::Url;

use crate::http::{HttpClient, HttpRequest};

/// Community proxy list endpoint.
pub const PROXY_LIST_URL: &str = "https://pixeldrain-bypass.gamedrive.org/api/proxy.json";

/// Proxy cache freshness window in seconds.
pub const PROXY_CACHE_TTL_S: f64 = 24.0 * 60.0 * 60.0;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

fn cached_regex(
    cell: &'static OnceLock<Option<Regex>>,
    pattern: &'static str,
) -> Option<&'static Regex> {
    cell.get_or_init(|| Regex::new(pattern).ok()).as_ref()
}

/// Loads the cached proxy list and its timestamp; empty/zero on failure.
pub fn load_cached_proxies(cache_path: &Path) -> (Vec<String>, f64) {
    let Ok(text) = std::fs::read_to_string(cache_path) else {
        return (Vec::new(), 0.0);
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else {
        return (Vec::new(), 0.0);
    };
    let ts = map
        .get("ts")
        .and_then(|value| {
            value
                .as_f64()
                .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        })
        .unwrap_or(0.0);
    let Some(Value::Array(items)) = map.get("proxies") else {
        return (Vec::new(), 0.0);
    };
    let proxies: Vec<String> = items
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    (proxies, ts)
}

/// Writes the proxy cache `{"ts": now, "proxies": [...]}`.
pub fn save_cached_proxies(cache_path: &Path, proxies: &[String], now: u64) {
    if let Some(parent) = cache_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = json!({"ts": now as f64, "proxies": proxies});
    let _ = std::fs::write(cache_path, payload.to_string());
}

/// Normalises one proxy entry: adds `https://` when missing and a trailing
/// slash. Returns `None` for empty entries.
pub fn normalize_proxy(entry: &str) -> Option<String> {
    let trimmed = entry.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let mut normalized = if lower.starts_with("http://") || lower.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    if !normalized.ends_with('/') {
        normalized.push('/');
    }
    Some(normalized)
}

/// Fetches a fresh proxy list and caches it when non-empty. Logs the
/// predecessor's fallback line on failure.
pub fn fetch_fresh_proxies(
    http: &dyn HttpClient,
    cache_path: &Path,
    now: u64,
    log: &dyn Fn(&str),
) -> Vec<String> {
    let request = HttpRequest::get(PROXY_LIST_URL)
        .header("User-Agent", USER_AGENT)
        .header("Cache-Control", "no-store")
        .timeout_ms(10_000);
    let response = match http.send(&request) {
        Ok(response) => response,
        Err(err) => {
            log(&format!(
                "  pixeldrain: proxy list fetch failed ({err}), falling back to cache"
            ));
            return Vec::new();
        }
    };
    if !response.is_success() {
        log(&format!(
            "  pixeldrain: proxy list fetch failed (HTTP status {}), falling back to cache",
            response.status
        ));
        return Vec::new();
    }
    let Some(data) = response.json() else {
        log("  pixeldrain: proxy list fetch failed (invalid JSON), falling back to cache");
        return Vec::new();
    };
    let raw: Vec<Value> = match &data {
        Value::Object(map) => match map.get("proxies") {
            Some(Value::Array(items)) => items.clone(),
            _ => match map.get("proxy") {
                Some(Value::String(text)) => vec![Value::String(text.clone())],
                _ => Vec::new(),
            },
        },
        Value::Array(items) => items.clone(),
        _ => Vec::new(),
    };
    let out: Vec<String> = raw
        .iter()
        .filter_map(Value::as_str)
        .filter_map(normalize_proxy)
        .collect();
    if !out.is_empty() {
        save_cached_proxies(cache_path, &out, now);
    }
    out
}

/// Returns the cached proxy list when fresh, otherwise refreshes and falls
/// back to the cached list on failure.
pub fn proxy_list(
    http: &dyn HttpClient,
    cache_path: &Path,
    now: u64,
    log: &dyn Fn(&str),
) -> Vec<String> {
    let (cached, ts) = load_cached_proxies(cache_path);
    let cache_fresh = !cached.is_empty() && (now as f64 - ts) < PROXY_CACHE_TTL_S;
    if cache_fresh {
        return cached;
    }
    let fresh = fetch_fresh_proxies(http, cache_path, now, log);
    if fresh.is_empty() { cached } else { fresh }
}

/// Extracts a pixeldrain file id from a URL or raw id string.
pub fn extract_pixeldrain_id(href: &str) -> Option<String> {
    let trimmed = href.trim();
    if trimmed.is_empty() {
        return None;
    }
    static RAW_ID: OnceLock<Option<Regex>> = OnceLock::new();
    static U_PATH: OnceLock<Option<Regex>> = OnceLock::new();
    static API_PATH: OnceLock<Option<Regex>> = OnceLock::new();
    static FILE_PATH: OnceLock<Option<Regex>> = OnceLock::new();
    if cached_regex(&RAW_ID, r"^[A-Za-z0-9]{6,16}$").is_some_and(|regex| regex.is_match(trimmed)) {
        return Some(trimmed.to_string());
    }
    let parsed = Url::parse(trimmed).ok()?;
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    if !host.contains("pixeldrain") && !host.contains("pixeldra.in") {
        return None;
    }
    let path = parsed.path();
    if let Some(regex) = cached_regex(&U_PATH, r"^/u/([A-Za-z0-9]+)/?$")
        && let Some(caps) = regex.captures(path)
    {
        return caps.get(1).map(|m| m.as_str().to_string());
    }
    if let Some(regex) = cached_regex(&API_PATH, r"^/api/file/([A-Za-z0-9]+)")
        && let Some(caps) = regex.captures(path)
    {
        return caps.get(1).map(|m| m.as_str().to_string());
    }
    if let Some(regex) = cached_regex(&FILE_PATH, r"^/file/([A-Za-z0-9]+)")
        && let Some(caps) = regex.captures(path)
    {
        return caps.get(1).map(|m| m.as_str().to_string());
    }
    None
}

/// Extracts the filename from a `Content-Disposition` header.
pub fn parse_content_disposition(header: &str) -> Option<String> {
    if header.is_empty() {
        return None;
    }
    static DISPOSITION: OnceLock<Option<Regex>> = OnceLock::new();
    let regex = cached_regex(&DISPOSITION, r#"(?i)filename\*?=(?:UTF-8''|")?([^";]+)"?"#)?;
    let captures = regex.captures(header)?;
    let name = captures.get(1)?.as_str().trim();
    Some(name.to_string())
}

const ARCHIVE_MAGICS: [(&[u8], &str); 5] = [
    (b"Rar!", ".rar"),
    (b"7z\xbc\xaf", ".7z"),
    (b"PK\x03\x04", ".zip"),
    (b"PK\x05\x06", ".zip"),
    (b"PK\x07\x08", ".zip"),
];

/// Confirms the file starts with a known archive magic, renaming the
/// extension when mismatched. Returns the (possibly renamed) path.
pub fn validate_archive(path: &Path) -> Option<PathBuf> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 8];
    let read = file.read(&mut head).ok()?;
    let head = &head[..read];
    let real_ext = ARCHIVE_MAGICS
        .iter()
        .find(|(signature, _)| head.starts_with(signature))
        .map(|(_, ext)| *ext)?;
    let current_ext = path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    if current_ext != real_ext {
        let new_path = path.with_extension(real_ext.trim_start_matches('.'));
        std::fs::rename(path, &new_path).ok()?;
        return Some(new_path);
    }
    Some(path.to_path_buf())
}

fn stream_to_file(
    http: &dyn HttpClient,
    url: &str,
    dest_dir: &Path,
    fallback_name: &str,
    log: &dyn Fn(&str),
) -> Option<PathBuf> {
    let request = HttpRequest::get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "*/*");
    let response = match http.send(&request) {
        Ok(response) => response,
        Err(err) => {
            log(&format!("  Stream failed: {err}"));
            return None;
        }
    };
    if !response.is_success() {
        log(&format!("  HTTP {} from {url}", response.status));
        return None;
    }
    let content_disposition = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-disposition"))
        .map(|(_, value)| value.as_str())
        .unwrap_or("");
    let fname = parse_content_disposition(content_disposition)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| fallback_name.to_string());
    if std::fs::create_dir_all(dest_dir).is_err() {
        return None;
    }
    let dest = dest_dir.join(fname);
    if std::fs::write(&dest, &response.body).is_err() {
        return None;
    }
    Some(dest)
}

/// Downloads a pixeldrain file through the proxies (then direct API),
/// validates the archive and opens the share page via `open_browser` when
/// the download is unusable.
pub fn download_pixeldrain_with(
    http: &dyn HttpClient,
    file_id: &str,
    temp_dir: &Path,
    cache_path: &Path,
    now: u64,
    log: &dyn Fn(&str),
    open_browser: &dyn Fn(&str),
) -> Option<PathBuf> {
    log(&format!(
        "Downloading from pixeldrain ({file_id}) via bypass..."
    ));
    let proxies = proxy_list(http, cache_path, now, log);
    let fallback_name = format!("{file_id}.bin");
    let mut archive: Option<PathBuf> = None;
    for proxy in &proxies {
        let url = format!("{proxy}{file_id}");
        log(&format!("  proxy: {proxy}"));
        if let Some(path) = stream_to_file(http, &url, temp_dir, &fallback_name, log) {
            let non_empty = std::fs::metadata(&path)
                .map(|meta| meta.len() > 0)
                .unwrap_or(false);
            if non_empty {
                archive = Some(path);
                break;
            }
            let _ = std::fs::remove_file(&path);
        }
    }
    if archive.is_none() {
        let direct = format!("https://pixeldrain.com/api/file/{file_id}?download");
        log("  All proxies failed. Trying direct pixeldrain...");
        archive = stream_to_file(http, &direct, temp_dir, &fallback_name, log);
    }
    let Some(archive) = archive.filter(|path| {
        std::fs::metadata(path)
            .map(|meta| meta.len() > 0)
            .unwrap_or(false)
    }) else {
        log("Could not download from pixeldrain. Opening the share page in your browser.");
        open_browser(&format!("https://pixeldrain.com/u/{file_id}"));
        return None;
    };
    match validate_archive(&archive) {
        Some(validated) => Some(validated),
        None => {
            log(
                "Downloaded file isn't a valid archive (got HTML or junk). Opening the share page in your browser.",
            );
            let _ = std::fs::remove_file(&archive);
            open_browser(&format!("https://pixeldrain.com/u/{file_id}"));
            None
        }
    }
}
