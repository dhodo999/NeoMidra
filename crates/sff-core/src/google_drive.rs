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

//! Google Drive backup helpers ported from `sff/cloud/google_drive.py`.
//! OAuth/token transport stays with the CLI layer; folder sync and metadata
//! logic talk to the [`DriveClient`] trait.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::http::HttpClient;
use crate::process_runner::DEFAULT_POLL_INTERVAL;
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// OAuth scopes requested by the app.
pub const SCOPES: [&str; 1] = ["https://www.googleapis.com/auth/drive.file"];
/// Google OAuth authorization endpoint.
pub const AUTH_URI: &str = "https://accounts.google.com/o/oauth2/auth";
/// Google OAuth token endpoint.
pub const TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
/// Drive folder holding all backups.
pub const BACKUP_ROOT_NAME: &str = "SteaMidra Backups";
/// Hidden metadata folder name.
pub const META_ROOT_NAME: &str = "_steamidra_meta";
/// Internal backup folders skipped in listings.
pub const INTERNAL_BACKUP_FOLDERS: [&str; 2] = [META_ROOT_NAME, "_restore_safety"];
/// Drive folder MIME type.
pub const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

/// Path of the cached OAuth token file.
pub fn token_path(data_dir: &Path) -> PathBuf {
    data_dir.join("gdrive_token.json")
}

/// Builds the installed-app OAuth config when both credentials exist.
pub fn client_config(client_id: &str, client_secret: &str) -> Option<Value> {
    if client_id.is_empty() || client_secret.is_empty() {
        return None;
    }
    Some(json!({
        "installed": {
            "client_id": client_id,
            "client_secret": client_secret,
            "auth_uri": AUTH_URI,
            "token_uri": TOKEN_URI,
            "redirect_uris": ["http://localhost"],
        }
    }))
}

/// Sanitized Drive metadata filename for a backup folder.
pub fn meta_file_name(location: &str, folder_name: &str) -> String {
    let raw = format!("{location}__{folder_name}.json");
    let replaced: String = raw
        .chars()
        .map(|ch| {
            if matches!(
                ch,
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\r' | '\n'
            ) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    replaced.chars().take(180).collect()
}

fn json_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float as i64)),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

fn value_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

/// Extracts the source path from schema-1 or schema-2 backup metadata.
pub fn source_path_from_meta(meta: &Value) -> String {
    let raw_schema = meta.get("schema_version").cloned().unwrap_or(json!(1));
    if let Some(version) = json_int(&raw_schema)
        && version == 2
        && let Some(sources) = meta.get("sources").and_then(Value::as_array)
        && let Some(first) = sources.first().and_then(Value::as_object)
    {
        return value_text(first.get("source_path"));
    }
    value_text(meta.get("source_path"))
}

/// Builds a backup-location entry from Drive folder metadata.
pub fn drive_backup_entry(folder_item: &Value, meta: &Value, legacy: bool) -> Value {
    let folder_id = value_text(folder_item.get("id"));
    let folder_name = value_text(folder_item.get("name"));
    let game_name = meta
        .get("game_name")
        .cloned()
        .unwrap_or_else(|| Value::String(folder_name.clone()));
    let mut map = Map::new();
    map.insert("folder_id".to_string(), Value::String(folder_id));
    map.insert("folder_name".to_string(), Value::String(folder_name));
    map.insert(
        "app_id".to_string(),
        meta.get("app_id").cloned().unwrap_or(Value::Null),
    );
    map.insert("game_name".to_string(), game_name);
    map.insert(
        "source_path".to_string(),
        Value::String(source_path_from_meta(meta)),
    );
    map.insert(
        "backed_up_at".to_string(),
        meta.get("backed_up_at")
            .cloned()
            .unwrap_or_else(|| Value::String(String::new())),
    );
    map.insert(
        "sources".to_string(),
        meta.get("sources")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    map.insert(
        "schema_version".to_string(),
        meta.get("schema_version").cloned().unwrap_or(json!(1)),
    );
    map.insert("legacy_layout".to_string(), Value::Bool(legacy));
    Value::Object(map)
}

/// Error from a Drive client operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveOpError {
    /// Name conflict during folder creation.
    Conflict,
    /// HTTP 429 rate limit.
    RateLimited,
    /// Unauthorized/forbidden request.
    Unauthorized,
    /// Any other failure.
    Other(String),
}

impl fmt::Display for DriveOpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DriveOpError::Conflict => write!(f, "conflict"),
            DriveOpError::RateLimited => write!(f, "rate limited"),
            DriveOpError::Unauthorized => write!(f, "unauthorized"),
            DriveOpError::Other(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for DriveOpError {}

/// One Drive file/folder entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveItem {
    /// Drive file id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// MIME type.
    pub mime_type: String,
    /// Size in bytes when reported.
    pub size: Option<i64>,
}

impl DriveItem {
    /// Parses a Drive API file resource.
    pub fn from_json(value: &Value) -> Option<DriveItem> {
        let id = value.get("id").and_then(Value::as_str)?.to_string();
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mime_type = value
            .get("mimeType")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let size = match value.get("size") {
            Some(Value::Number(number)) => number.as_i64(),
            Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
            _ => None,
        };
        Some(DriveItem {
            id,
            name,
            mime_type,
            size,
        })
    }

    fn to_json(&self) -> Value {
        json!({"id": self.id, "name": self.name, "mimeType": self.mime_type})
    }
}

/// Minimal Google Drive operations needed by backup sync.
pub trait DriveClient {
    /// Lists non-trashed children of a folder.
    fn list_children(&self, parent_id: &str) -> Result<Vec<DriveItem>, DriveOpError>;
    /// Creates a folder under `parent_id`.
    fn create_folder(&self, name: &str, parent_id: &str) -> Result<String, DriveOpError>;
    /// Uploads a local file, updating `existing_id` when present.
    fn upload_file(
        &self,
        local_path: &Path,
        name: &str,
        parent_id: &str,
        existing_id: Option<&str>,
    ) -> Result<(), DriveOpError>;
    /// Downloads a file to `local_path`.
    fn download_file(&self, file_id: &str, local_path: &Path) -> Result<(), DriveOpError>;
    /// Returns a file's bytes.
    fn get_media_bytes(&self, file_id: &str) -> Result<Vec<u8>, DriveOpError>;
}

/// Finds a child folder by exact name.
pub fn find_folder(client: &dyn DriveClient, name: &str, parent_id: &str) -> Option<String> {
    let children = client.list_children(parent_id).ok()?;
    children
        .into_iter()
        .find(|item| item.mime_type == FOLDER_MIME && item.name == name)
        .map(|item| item.id)
}

/// Finds or creates a folder with retry and conflict handling.
pub fn get_or_create_folder_with(
    client: &dyn DriveClient,
    name: &str,
    parent_id: &str,
    sleep: &dyn Fn(f64),
) -> Option<String> {
    if let Some(found) = find_folder(client, name, parent_id) {
        return Some(found);
    }
    for attempt in 0..4u32 {
        match client.create_folder(name, parent_id) {
            Ok(id) => return Some(id),
            Err(DriveOpError::Conflict) => return find_folder(client, name, parent_id),
            Err(DriveOpError::RateLimited) => {
                sleep(f64::from(2u32.pow(attempt)));
                continue;
            }
            Err(_) => return None,
        }
    }
    None
}

/// Finds or creates a folder without sleeping on retries.
pub fn get_or_create_folder(
    client: &dyn DriveClient,
    name: &str,
    parent_id: &str,
) -> Option<String> {
    get_or_create_folder_with(client, name, parent_id, &|_| {})
}

/// Lists all children of a folder, swallowing API errors like the predecessor.
pub fn list_folder(client: &dyn DriveClient, parent_id: &str) -> Vec<DriveItem> {
    client.list_children(parent_id).unwrap_or_default()
}

/// Maps child file names to `(file_id, size)` with `-1` for unknown size.
pub fn list_folder_index(
    client: &dyn DriveClient,
    parent_id: &str,
) -> BTreeMap<String, (String, i64)> {
    let mut index = BTreeMap::new();
    for item in list_folder(client, parent_id) {
        if item.mime_type != FOLDER_MIME {
            index.insert(item.name, (item.id, item.size.unwrap_or(-1)));
        }
    }
    index
}

/// Uploads a file using smart sync (skip same size, update changed, create new).
pub fn upload_file_smart(
    client: &dyn DriveClient,
    local_path: &Path,
    parent_id: &str,
    existing_index: &BTreeMap<String, (String, i64)>,
    log: &dyn Fn(&str),
) -> bool {
    if !local_path.exists() {
        return false;
    }
    let Some(name) = local_path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Ok(meta) = fs::metadata(local_path) else {
        return false;
    };
    let local_size = meta.len() as i64;
    let existing = existing_index.get(name);
    if let Some((_, size)) = existing
        && *size == local_size
    {
        log(&format!("  Skipped (unchanged): {name}"));
        return true;
    }
    for attempt in 0..4u32 {
        match client.upload_file(
            local_path,
            name,
            parent_id,
            existing.map(|(id, _)| id.as_str()),
        ) {
            Ok(()) => {
                if existing.is_some() {
                    log(&format!("  Updated: {name}"));
                } else {
                    log(&format!("  Uploaded: {name}"));
                }
                return true;
            }
            Err(DriveOpError::RateLimited) => {
                std::thread::sleep(std::time::Duration::from_secs(u64::from(2u32.pow(attempt))));
                continue;
            }
            Err(err) => {
                log(&format!("  [FAIL] {name}: {err}"));
                return false;
            }
        }
    }
    log(&format!("  [FAIL] {name}: rate-limited after retries"));
    false
}

/// Uploads a new file, returning `None` when the local path is missing.
pub fn upload_file(
    client: &dyn DriveClient,
    local_path: &Path,
    parent_id: &str,
    log: &dyn Fn(&str),
) -> Option<bool> {
    if !local_path.exists() {
        return None;
    }
    let name = local_path.file_name()?.to_str()?;
    for attempt in 0..4u32 {
        match client.upload_file(local_path, name, parent_id, None) {
            Ok(()) => {
                log(&format!("  Uploaded: {name}"));
                return Some(true);
            }
            Err(DriveOpError::RateLimited) => {
                std::thread::sleep(std::time::Duration::from_secs(u64::from(2u32.pow(attempt))));
                continue;
            }
            Err(DriveOpError::Unauthorized) => {
                std::thread::sleep(std::time::Duration::from_secs(1));
                continue;
            }
            Err(err) => {
                log(&format!("  [FAIL] {name}: {err}"));
                return Some(false);
            }
        }
    }
    log(&format!("  [FAIL] {name}: rate-limited after retries"));
    Some(false)
}

/// Uploads or replaces a file by name in `parent_id`.
pub fn upload_file_replace(
    client: &dyn DriveClient,
    local_path: &Path,
    parent_id: &str,
    log: &dyn Fn(&str),
) -> bool {
    let index = list_folder_index(client, parent_id);
    upload_file_smart(client, local_path, parent_id, &index, log)
}

fn collect_files_sorted(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_files_sorted(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

/// Recursively uploads a local folder using smart sync.
pub fn upload_folder(
    client: &dyn DriveClient,
    local_folder: &Path,
    parent_id: &str,
    log: &dyn Fn(&str),
    folder_cache: &mut BTreeMap<(String, String), String>,
    drive_folder_name: Option<&str>,
) -> bool {
    if !local_folder.exists() {
        return false;
    }
    let folder_name = drive_folder_name
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .or_else(|| {
            local_folder
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_string)
        })
        .unwrap_or_default();
    let cache_key = (folder_name.clone(), parent_id.to_string());
    let folder_id = match folder_cache.get(&cache_key).cloned() {
        Some(id) => id,
        None => match get_or_create_folder(client, &folder_name, parent_id) {
            Some(id) => {
                folder_cache.insert(cache_key.clone(), id.clone());
                id
            }
            None => return false,
        },
    };
    let mut subfolder_index_cache: BTreeMap<String, BTreeMap<String, (String, i64)>> =
        BTreeMap::new();
    subfolder_index_cache.insert(folder_id.clone(), list_folder_index(client, &folder_id));
    let mut files = Vec::new();
    collect_files_sorted(local_folder, &mut files);
    let mut ok = true;
    for file in files {
        let Ok(relative) = file.strip_prefix(local_folder) else {
            continue;
        };
        let parts: Vec<String> = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        if parts.is_empty() {
            continue;
        }
        let mut cur_parent = Some(folder_id.clone());
        for part in &parts[..parts.len() - 1] {
            let Some(parent) = cur_parent.clone() else {
                break;
            };
            let sub_key = (part.clone(), parent.clone());
            let sub_id = match folder_cache.get(&sub_key).cloned() {
                Some(id) => id,
                None => match get_or_create_folder(client, part, &parent) {
                    Some(id) => {
                        folder_cache.insert(sub_key, id.clone());
                        id
                    }
                    None => {
                        ok = false;
                        cur_parent = None;
                        break;
                    }
                },
            };
            if !subfolder_index_cache.contains_key(&sub_id) {
                subfolder_index_cache.insert(sub_id.clone(), list_folder_index(client, &sub_id));
            }
            cur_parent = Some(sub_id);
        }
        if let Some(parent) = cur_parent {
            let empty = BTreeMap::new();
            let index = subfolder_index_cache.get(&parent).unwrap_or(&empty);
            if !upload_file_smart(client, &file, &parent, index, log) {
                ok = false;
            }
        }
    }
    ok
}

/// Downloads one Drive file into a local path.
pub fn download_file(
    client: &dyn DriveClient,
    file_id: &str,
    local_path: &Path,
    log: &dyn Fn(&str),
) -> bool {
    let name = local_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_string();
    if let Some(parent) = local_path.parent()
        && fs::create_dir_all(parent).is_err()
    {
        log(&format!("  [FAIL] Download {name}: cannot create folder"));
        return false;
    }
    match client.download_file(file_id, local_path) {
        Ok(()) => {
            log(&format!("  Downloaded: {name}"));
            true
        }
        Err(err) => {
            log(&format!("  [FAIL] Download {name}: {err}"));
            false
        }
    }
}

/// Downloads a Drive folder tree into `local_dest`.
pub fn download_folder(
    client: &dyn DriveClient,
    folder_id: &str,
    local_dest: &Path,
    log: &dyn Fn(&str),
) -> bool {
    let _ = fs::create_dir_all(local_dest);
    let mut ok = true;
    for item in list_folder(client, folder_id) {
        if item.mime_type == FOLDER_MIME {
            if !download_folder(client, &item.id, &local_dest.join(&item.name), log) {
                ok = false;
            }
        } else if !download_file(client, &item.id, &local_dest.join(&item.name), log) {
            ok = false;
        }
    }
    ok
}

/// Returns or creates the top-level backup folder.
pub fn get_backup_root(client: &dyn DriveClient) -> Option<String> {
    get_or_create_folder(client, BACKUP_ROOT_NAME, "root")
}

static META_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Stores backup metadata in the hidden Drive metadata tree.
pub fn write_backup_meta(
    client: &dyn DriveClient,
    backup_root_id: &str,
    location: &str,
    folder_name: &str,
    meta: &Value,
    log: &dyn Fn(&str),
) -> bool {
    let Some(meta_root) = get_or_create_folder(client, META_ROOT_NAME, backup_root_id) else {
        return false;
    };
    let location_name = if location.is_empty() {
        "unknown"
    } else {
        location
    };
    let Some(loc_root) = get_or_create_folder(client, location_name, &meta_root) else {
        return false;
    };
    let counter = META_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_dir = std::env::temp_dir().join(format!(
        "steamidra_drive_meta_{}_{}",
        std::process::id(),
        counter
    ));
    if fs::create_dir_all(&tmp_dir).is_err() {
        return false;
    }
    let file_name = meta_file_name(location, folder_name);
    let meta_path = tmp_dir.join(&file_name);
    let text = serde_json::to_string_pretty(meta).unwrap_or_else(|_| "{}".to_string());
    let uploaded = if fs::write(&meta_path, text).is_ok() {
        let index = BTreeMap::new();
        upload_file_smart(client, &meta_path, &loc_root, &index, log)
    } else {
        false
    };
    let _ = fs::remove_dir_all(&tmp_dir);
    uploaded
}

/// Fetches metadata from the hidden metadata folder index.
pub fn fetch_meta_from_index(
    client: &dyn DriveClient,
    backup_root_id: &str,
    location: &str,
    folder_name: &str,
) -> Value {
    let empty = json!({});
    let Some(meta_root) = find_folder(client, META_ROOT_NAME, backup_root_id) else {
        return empty;
    };
    let location_name = if location.is_empty() {
        "unknown"
    } else {
        location
    };
    let Some(loc_root) = find_folder(client, location_name, &meta_root) else {
        return empty;
    };
    let name = meta_file_name(location, folder_name);
    let Some(item) = list_folder(client, &loc_root)
        .into_iter()
        .find(|item| item.name == name)
    else {
        return empty;
    };
    let Ok(bytes) = client.get_media_bytes(&item.id) else {
        return empty;
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}))
}

/// Fetches `steamidra_meta.json` from inside a visible backup folder.
pub fn fetch_meta_from_folder(client: &dyn DriveClient, folder_id: &str) -> Value {
    let empty = json!({});
    for item in list_folder(client, folder_id) {
        if item.name == "steamidra_meta.json"
            && let Ok(bytes) = client.get_media_bytes(&item.id)
            && let Ok(parsed) = serde_json::from_slice(&bytes)
        {
            return parsed;
        }
    }
    empty
}

/// Lists all Drive backup locations, including legacy `Games/` entries.
pub fn list_backup_locations(client: &dyn DriveClient) -> Value {
    let Some(root_id) = find_folder(client, BACKUP_ROOT_NAME, "root") else {
        return json!({});
    };
    let mut games: Vec<Value> = Vec::new();
    for item in list_folder(client, &root_id) {
        if item.mime_type != FOLDER_MIME {
            continue;
        }
        if INTERNAL_BACKUP_FOLDERS.contains(&item.name.as_str()) {
            continue;
        }
        if item.name == "Games" {
            for game_item in list_folder(client, &item.id) {
                if game_item.mime_type != FOLDER_MIME {
                    continue;
                }
                let mut meta = fetch_meta_from_folder(client, &game_item.id);
                if meta.as_object().is_none_or(Map::is_empty) {
                    meta = fetch_meta_from_index(client, &root_id, "Games", &game_item.name);
                }
                if meta.as_object().is_some_and(|obj| !obj.is_empty()) {
                    games.push(drive_backup_entry(&game_item.to_json(), &meta, true));
                }
            }
            continue;
        }
        let mut meta = fetch_meta_from_folder(client, &item.id);
        if meta.as_object().is_none_or(Map::is_empty) {
            meta = fetch_meta_from_index(client, &root_id, "Games", &item.name);
        }
        if meta.as_object().is_none_or(Map::is_empty) {
            meta = fetch_meta_from_index(client, &root_id, "unknown", &item.name);
        }
        if meta.as_object().is_some_and(|obj| !obj.is_empty()) {
            games.push(drive_backup_entry(&item.to_json(), &meta, false));
        }
    }
    if games.is_empty() {
        return json!({});
    }
    json!({
        "All Backups": {
            "folder_id": root_id,
            "games": games,
        }
    })
}

/// Google Drive REST API base URL.
pub const DRIVE_API_BASE: &str = "https://www.googleapis.com/drive/v3";
/// Google Drive multipart upload base URL.
pub const DRIVE_UPLOAD_BASE: &str = "https://www.googleapis.com/upload/drive/v3";

const MULTIPART_BOUNDARY: &str = "steamidra-drive-boundary";

/// OAuth client credentials for the installed app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthClient {
    /// OAuth client id.
    pub client_id: String,
    /// OAuth client secret.
    pub client_secret: String,
}

/// Cached Google OAuth token.
#[derive(Debug, Clone, PartialEq)]
pub struct DriveToken {
    /// Bearer access token.
    pub access_token: String,
    /// Refresh token used to renew expired access tokens.
    pub refresh_token: String,
    /// Expiry timestamp in epoch seconds when known.
    pub expiry_epoch: Option<f64>,
    /// OAuth client id stored with the token.
    pub client_id: Option<String>,
    /// OAuth client secret stored with the token.
    pub client_secret: Option<String>,
    /// Token type, normally `Bearer`.
    pub token_type: String,
    /// Granted scopes.
    pub scope: String,
}

fn value_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn value_f64(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month = i64::from(month);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

fn parse_iso8601_utc(text: &str) -> Option<f64> {
    let text = text.trim();
    let (date_part, time_part) = text.split_once('T').or_else(|| text.split_once(' '))?;
    let mut date = date_part.split('-');
    let year = date.next()?.parse::<i64>().ok()?;
    let month = date.next()?.parse::<u32>().ok()?;
    let day = date.next()?.parse::<u32>().ok()?;
    if date.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (clock, offset_seconds) = if let Some(rest) = time_part.strip_suffix('Z') {
        (rest, 0i64)
    } else if let Some(rest) = time_part.strip_suffix('z') {
        (rest, 0i64)
    } else if let Some(index) = time_part.rfind(['+', '-']) {
        let zone = &time_part[index..];
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let mut parts = zone[1..].split(':');
        let hours = parts.next()?.parse::<i64>().ok()?;
        let minutes = parts.next().unwrap_or("0").parse::<i64>().ok()?;
        (&time_part[..index], sign * (hours * 3600 + minutes * 60))
    } else {
        (time_part, 0)
    };
    let (hms, fraction) = match clock.split_once('.') {
        Some((left, right)) => (left, right.parse::<f64>().ok()?),
        None => (clock, 0.0),
    };
    let mut time = hms.split(':');
    let hour = time.next()?.parse::<i64>().ok()?;
    let minute = time.next()?.parse::<i64>().ok()?;
    let second = time.next().unwrap_or("0").parse::<i64>().ok()?;
    if time.next().is_some() {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset_seconds;
    Some(seconds as f64 + fraction)
}

fn format_iso8601_utc(epoch: f64) -> String {
    let whole = epoch.floor() as i64;
    let days = whole.div_euclid(86_400);
    let rem = whole.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

impl DriveToken {
    /// Parses a token file in either the Python credentials format or the
    /// compact format written by [`DriveToken::to_json`].
    pub fn from_json(value: &Value) -> Option<DriveToken> {
        let access_token =
            value_string(value.get("token")).or_else(|| value_string(value.get("access_token")))?;
        let refresh_token = value_string(value.get("refresh_token")).unwrap_or_default();
        let expiry_epoch = value_f64(value.get("expiry"))
            .or_else(|| {
                value
                    .get("expiry")
                    .and_then(Value::as_str)
                    .and_then(parse_iso8601_utc)
            })
            .or_else(|| value_f64(value.get("expires_at_epoch")));
        Some(DriveToken {
            access_token,
            refresh_token,
            expiry_epoch,
            client_id: value_string(value.get("client_id")),
            client_secret: value_string(value.get("client_secret")),
            token_type: value_string(value.get("token_type"))
                .unwrap_or_else(|| "Bearer".to_string()),
            scope: value_string(value.get("scope")).unwrap_or_default(),
        })
    }

    /// Serializes the token in the predecessor credentials JSON layout.
    pub fn to_json(&self) -> Value {
        let expiry = self
            .expiry_epoch
            .map(format_iso8601_utc)
            .map(Value::String)
            .unwrap_or(Value::Null);
        json!({
            "token": self.access_token,
            "refresh_token": self.refresh_token,
            "token_uri": TOKEN_URI,
            "client_id": self.client_id,
            "client_secret": self.client_secret,
            "scopes": SCOPES,
            "expiry": expiry,
        })
    }
}

/// True while the access token has not expired.
pub fn is_token_valid(token: &DriveToken, now: f64) -> bool {
    !token.access_token.is_empty() && token.expiry_epoch.is_none_or(|expiry| now < expiry)
}

/// Loads a cached token, returning `None` for missing or corrupt files.
pub fn load_token(path: &Path) -> Option<DriveToken> {
    let text = fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    DriveToken::from_json(&value)
}

/// Writes a token atomically so a crash cannot leave a half-written file.
pub fn save_token(path: &Path, token: &DriveToken) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(&token.to_json())
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

/// Resolves OAuth credentials from environment variables, then
/// `<data_dir>/gdrive_client.json`.
pub fn resolve_client_config(
    data_dir: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<OAuthClient> {
    let env_id = env("SFF_GDRIVE_CLIENT_ID").unwrap_or_default();
    let env_secret = env("SFF_GDRIVE_CLIENT_SECRET").unwrap_or_default();
    if !env_id.is_empty() && !env_secret.is_empty() {
        return Some(OAuthClient {
            client_id: env_id,
            client_secret: env_secret,
        });
    }
    let text = fs::read_to_string(data_dir.join("gdrive_client.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let client_id = value_string(value.get("client_id"))?;
    let client_secret = value_string(value.get("client_secret"))?;
    Some(OAuthClient {
        client_id,
        client_secret,
    })
}

/// Builds the Google OAuth authorization URL for the installed-app flow.
pub fn authorization_url(client_id: &str, redirect_uri: &str, state: Option<&str>) -> String {
    let Ok(mut url) = url::Url::parse(AUTH_URI) else {
        return AUTH_URI.to_string();
    };
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("response_type", "code");
        pairs.append_pair("client_id", client_id);
        pairs.append_pair("redirect_uri", redirect_uri);
        pairs.append_pair("scope", SCOPES[0]);
        pairs.append_pair("access_type", "offline");
        pairs.append_pair("prompt", "consent");
        if let Some(state) = state {
            pairs.append_pair("state", state);
        }
    }
    url.to_string()
}

fn map_status(status: u16, body: &[u8]) -> DriveOpError {
    match status {
        401 | 403 => DriveOpError::Unauthorized,
        409 => DriveOpError::Conflict,
        429 => DriveOpError::RateLimited,
        _ => {
            let detail = serde_json::from_slice::<Value>(body)
                .ok()
                .and_then(|value| {
                    let error = value.get("error")?;
                    error
                        .get("message")
                        .and_then(Value::as_str)
                        .or_else(|| error.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_default();
            if detail.is_empty() {
                DriveOpError::Other(format!("google drive request failed: HTTP {status}"))
            } else {
                DriveOpError::Other(format!(
                    "google drive request failed: HTTP {status}: {detail}"
                ))
            }
        }
    }
}

fn parse_token_response(
    response: &crate::http::HttpResponse,
    client: &OAuthClient,
    fallback_refresh: Option<&str>,
    now: f64,
) -> Result<DriveToken, DriveOpError> {
    if !response.is_success() {
        return Err(map_status(response.status, &response.body));
    }
    let value = response
        .json()
        .ok_or_else(|| DriveOpError::Other("invalid token response".to_string()))?;
    let access_token = value_string(value.get("access_token"))
        .ok_or_else(|| DriveOpError::Other("missing access token".to_string()))?;
    let refresh_token = value_string(value.get("refresh_token"))
        .or_else(|| fallback_refresh.map(str::to_string))
        .unwrap_or_default();
    let expires_in = value_f64(value.get("expires_in"));
    let token_type = value_string(value.get("token_type")).unwrap_or_else(|| "Bearer".to_string());
    let scope = value_string(value.get("scope")).unwrap_or_default();
    Ok(DriveToken {
        access_token,
        refresh_token,
        expiry_epoch: expires_in.map(|seconds| now + seconds),
        client_id: Some(client.client_id.clone()),
        client_secret: Some(client.client_secret.clone()),
        token_type,
        scope,
    })
}

fn send_token_request(
    http: &dyn HttpClient,
    form: Vec<(String, String)>,
) -> Result<crate::http::HttpResponse, DriveOpError> {
    let request =
        crate::http::HttpRequest::post_form(TOKEN_URI, form).header("accept", "application/json");
    http.send(&request)
        .map_err(|err| DriveOpError::Other(err.to_string()))
}

/// Exchanges an authorization code for an access and refresh token.
pub fn exchange_code(
    http: &dyn HttpClient,
    client: &OAuthClient,
    code: &str,
    redirect_uri: &str,
    now: f64,
) -> Result<DriveToken, DriveOpError> {
    let form = vec![
        ("grant_type".to_string(), "authorization_code".to_string()),
        ("code".to_string(), code.to_string()),
        ("client_id".to_string(), client.client_id.clone()),
        ("client_secret".to_string(), client.client_secret.clone()),
        ("redirect_uri".to_string(), redirect_uri.to_string()),
    ];
    let response = send_token_request(http, form)?;
    parse_token_response(&response, client, None, now)
}

/// Renews an expired access token using its refresh token.
pub fn refresh_token(
    http: &dyn HttpClient,
    client: &OAuthClient,
    token: &DriveToken,
    now: f64,
) -> Result<DriveToken, DriveOpError> {
    if token.refresh_token.is_empty() {
        return Err(DriveOpError::Other("missing refresh token".to_string()));
    }
    let form = vec![
        ("grant_type".to_string(), "refresh_token".to_string()),
        ("refresh_token".to_string(), token.refresh_token.clone()),
        ("client_id".to_string(), client.client_id.clone()),
        ("client_secret".to_string(), client.client_secret.clone()),
    ];
    let response = send_token_request(http, form)?;
    parse_token_response(&response, client, Some(&token.refresh_token), now)
}

/// Returns a valid access token, refreshing and persisting it when expired.
pub fn ensure_access_token(
    http: &dyn HttpClient,
    data_dir: &Path,
    client: &OAuthClient,
    now: f64,
) -> Result<DriveToken, DriveOpError> {
    let path = token_path(data_dir);
    let token = load_token(&path).ok_or(DriveOpError::Unauthorized)?;
    if is_token_valid(&token, now) {
        return Ok(token);
    }
    if token.refresh_token.is_empty() {
        let _ = fs::remove_file(&path);
        return Err(DriveOpError::Unauthorized);
    }
    let refreshed = refresh_token(http, client, &token, now)?;
    save_token(&path, &refreshed).map_err(|err| DriveOpError::Other(err.to_string()))?;
    Ok(refreshed)
}

fn build_url(base: &str, pairs: &[(String, String)]) -> Result<String, DriveOpError> {
    let mut url = url::Url::parse(base).map_err(|err| DriveOpError::Other(err.to_string()))?;
    {
        let mut query = url.query_pairs_mut();
        for (name, value) in pairs {
            query.append_pair(name, value);
        }
    }
    Ok(url.to_string())
}

fn escape_query_value(value: &str) -> String {
    value.replace('\'', "\\'")
}

fn multipart_body(metadata: &str, bytes: &[u8]) -> Vec<u8> {
    let crlf = [13u8, 10u8];
    let mut body = Vec::new();
    body.extend_from_slice(b"--");
    body.extend_from_slice(MULTIPART_BOUNDARY.as_bytes());
    body.extend_from_slice(&crlf);
    body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8");
    body.extend_from_slice(&crlf);
    body.extend_from_slice(&crlf);
    body.extend_from_slice(metadata.as_bytes());
    body.extend_from_slice(&crlf);
    body.extend_from_slice(b"--");
    body.extend_from_slice(MULTIPART_BOUNDARY.as_bytes());
    body.extend_from_slice(&crlf);
    body.extend_from_slice(b"Content-Type: application/octet-stream");
    body.extend_from_slice(&crlf);
    body.extend_from_slice(&crlf);
    body.extend_from_slice(bytes);
    body.extend_from_slice(&crlf);
    body.extend_from_slice(b"--");
    body.extend_from_slice(MULTIPART_BOUNDARY.as_bytes());
    body.extend_from_slice(b"--");
    body.extend_from_slice(&crlf);
    body
}

/// Concrete [`DriveClient`] backed by the shared [`HttpClient`] boundary.
pub struct HttpDriveClient<'a, C: HttpClient + ?Sized> {
    http: &'a C,
    access_token: String,
}

impl<'a, C: HttpClient + ?Sized> HttpDriveClient<'a, C> {
    /// Builds a client authorized with `access_token`.
    pub fn new(http: &'a C, access_token: impl Into<String>) -> HttpDriveClient<'a, C> {
        HttpDriveClient {
            http,
            access_token: access_token.into(),
        }
    }

    fn authorized(&self, request: crate::http::HttpRequest) -> crate::http::HttpRequest {
        request.header("authorization", format!("Bearer {}", self.access_token))
    }

    fn send_ok(
        &self,
        request: crate::http::HttpRequest,
    ) -> Result<crate::http::HttpResponse, DriveOpError> {
        let response = self
            .http
            .send(&self.authorized(request))
            .map_err(|err| DriveOpError::Other(err.to_string()))?;
        if !response.is_success() {
            return Err(map_status(response.status, &response.body));
        }
        Ok(response)
    }

    fn send_json(&self, request: crate::http::HttpRequest) -> Result<Value, DriveOpError> {
        let response = self.send_ok(request)?;
        response
            .json()
            .ok_or_else(|| DriveOpError::Other("invalid JSON response".to_string()))
    }

    fn list_url(&self, parent_id: &str, page_token: Option<&str>) -> Result<String, DriveOpError> {
        let query = format!(
            "'{}' in parents and trashed=false",
            escape_query_value(parent_id)
        );
        let mut pairs = vec![
            ("q".to_string(), query),
            (
                "fields".to_string(),
                "nextPageToken,files(id,name,mimeType,size)".to_string(),
            ),
            ("pageSize".to_string(), "1000".to_string()),
        ];
        if let Some(token) = page_token {
            pairs.push(("pageToken".to_string(), token.to_string()));
        }
        build_url(&format!("{DRIVE_API_BASE}/files"), &pairs)
    }

    fn media_url(&self, file_id: &str) -> Result<String, DriveOpError> {
        build_url(
            &format!("{DRIVE_API_BASE}/files/{file_id}"),
            &[("alt".to_string(), "media".to_string())],
        )
    }
}

impl<C: HttpClient + ?Sized> DriveClient for HttpDriveClient<'_, C> {
    fn list_children(&self, parent_id: &str) -> Result<Vec<DriveItem>, DriveOpError> {
        let mut items = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let url = self.list_url(parent_id, page_token.as_deref())?;
            let value = self.send_json(crate::http::HttpRequest::get(url))?;
            if let Some(files) = value.get("files").and_then(Value::as_array) {
                for file in files {
                    if let Some(item) = DriveItem::from_json(file) {
                        items.push(item);
                    }
                }
            }
            page_token = value_string(value.get("nextPageToken"));
            if page_token.is_none() {
                break;
            }
        }
        Ok(items)
    }

    fn create_folder(&self, name: &str, parent_id: &str) -> Result<String, DriveOpError> {
        let url = build_url(
            &format!("{DRIVE_API_BASE}/files"),
            &[("fields".to_string(), "id".to_string())],
        )?;
        let body = json!({
            "name": name,
            "mimeType": FOLDER_MIME,
            "parents": [parent_id],
        })
        .to_string();
        let value = self.send_json(crate::http::HttpRequest::post_json(url, body))?;
        value_string(value.get("id"))
            .ok_or_else(|| DriveOpError::Other("missing folder id".to_string()))
    }

    fn upload_file(
        &self,
        local_path: &Path,
        name: &str,
        parent_id: &str,
        existing_id: Option<&str>,
    ) -> Result<(), DriveOpError> {
        let bytes = fs::read(local_path)
            .map_err(|err| DriveOpError::Other(format!("read upload failed: {err}")))?;
        let metadata = match existing_id {
            Some(_) => json!({"name": name}).to_string(),
            None => json!({"name": name, "parents": [parent_id]}).to_string(),
        };
        let body = multipart_body(&metadata, &bytes);
        let content_type = format!("multipart/related; boundary={MULTIPART_BOUNDARY}");
        let request = match existing_id {
            Some(file_id) => {
                let url = build_url(
                    &format!("{DRIVE_UPLOAD_BASE}/files/{file_id}"),
                    &[
                        ("uploadType".to_string(), "multipart".to_string()),
                        ("fields".to_string(), "id".to_string()),
                    ],
                )?;
                crate::http::HttpRequest::patch_bytes(url, content_type, body)
            }
            None => {
                let url = build_url(
                    &format!("{DRIVE_UPLOAD_BASE}/files"),
                    &[
                        ("uploadType".to_string(), "multipart".to_string()),
                        ("fields".to_string(), "id".to_string()),
                    ],
                )?;
                crate::http::HttpRequest::post_bytes(url, content_type, body)
            }
        };
        let _ = self.send_ok(request)?;
        Ok(())
    }

    fn download_file(&self, file_id: &str, local_path: &Path) -> Result<(), DriveOpError> {
        let url = self.media_url(file_id)?;
        let response = self.send_ok(crate::http::HttpRequest::get(url))?;
        if let Some(parent) = local_path.parent() {
            fs::create_dir_all(parent).map_err(|err| DriveOpError::Other(err.to_string()))?;
        }
        fs::write(local_path, &response.body).map_err(|err| DriveOpError::Other(err.to_string()))
    }

    fn get_media_bytes(&self, file_id: &str) -> Result<Vec<u8>, DriveOpError> {
        let url = self.media_url(file_id)?;
        let response = self.send_ok(crate::http::HttpRequest::get(url))?;
        Ok(response.body)
    }
}

/// OAuth callback parameters returned by the loopback server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthCallback {
    /// Authorization code to exchange for tokens.
    pub code: String,
    /// OAuth state echoed by Google.
    pub state: Option<String>,
}

/// Injectable environment for [`authorize_drive`].
pub struct AuthorizeDriveContext<'a> {
    /// HTTP client used for the token exchange.
    pub http: &'a dyn HttpClient,
    /// Data directory holding `gdrive_token.json`.
    pub data_dir: &'a Path,
    /// Environment lookup for client credentials.
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// Opens the authorization URL in the user's browser.
    pub open_browser: &'a dyn Fn(&str) -> Result<(), String>,
    /// User-facing output.
    pub log: &'a dyn Fn(&str),
    /// Current epoch timestamp.
    pub now: f64,
    /// How long to wait for the browser callback.
    pub timeout: Duration,
}

/// Platform family used to choose the browser-launch command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserPlatform {
    /// Windows `cmd /C start`.
    Windows,
    /// macOS `open`.
    MacOs,
    /// Linux `xdg-open`.
    Linux,
}

/// Fixed loopback redirect URI for a local port.
pub fn local_redirect_uri(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// Parses and validates the loopback callback request target.
pub fn parse_oauth_callback_target(
    target: &str,
    expected_state: Option<&str>,
) -> Result<OAuthCallback, DriveOpError> {
    let target = target.split('#').next().unwrap_or(target);
    let query = target.split_once('?').map_or("", |(_, query)| query);
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    let get = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .filter(|value| !value.is_empty())
    };
    if let Some(error) = get("error") {
        return Err(DriveOpError::Other(format!("oauth error: {error}")));
    }
    let state = get("state");
    if let Some(expected) = expected_state
        && state.as_deref() != Some(expected)
    {
        return Err(DriveOpError::Other("oauth state mismatch".to_string()));
    }
    let code = get("code")
        .ok_or_else(|| DriveOpError::Other("oauth callback missing code".to_string()))?;
    Ok(OAuthCallback { code, state })
}

fn handle_oauth_connection(
    mut stream: TcpStream,
    expected_state: Option<&str>,
) -> Result<OAuthCallback, DriveOpError> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if buffer.windows(4).any(|window| window == b"\r\n\r\n") || buffer.len() > 16_384 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let request = String::from_utf8_lossy(&buffer);
    let target = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");
    let result = parse_oauth_callback_target(target, expected_state);
    let (status, body) = match &result {
        Ok(_) => (
            "200 OK",
            "Authentication complete. You can close this window.".to_string(),
        ),
        Err(err) => ("400 Bad Request", format!("Authorization failed: {err}")),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
    result
}

/// Accepts one browser OAuth callback on a bound loopback listener.
pub fn run_local_oauth_server(
    listener: TcpListener,
    expected_state: Option<&str>,
    timeout: Duration,
) -> Result<OAuthCallback, DriveOpError> {
    listener
        .set_nonblocking(true)
        .map_err(|err| DriveOpError::Other(format!("oauth server failed: {err}")))?;
    let started = Instant::now();
    loop {
        match listener.accept() {
            Ok((stream, _)) => return handle_oauth_connection(stream, expected_state),
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                let elapsed = started.elapsed();
                if elapsed >= timeout {
                    return Err(DriveOpError::Other("oauth callback timed out".to_string()));
                }
                std::thread::sleep(DEFAULT_POLL_INTERVAL.min(timeout - elapsed));
            }
            Err(err) => {
                return Err(DriveOpError::Other(format!("oauth server failed: {err}")));
            }
        }
    }
}

/// Runs the installed-app loopback OAuth flow and stores the resulting token.
pub fn authorize_drive(ctx: &AuthorizeDriveContext<'_>) -> bool {
    let path = token_path(ctx.data_dir);
    if load_token(&path).is_some_and(|token| !token.refresh_token.is_empty()) {
        (ctx.log)("[OK] Google Drive already connected.");
        return true;
    }
    let Some(client) = resolve_client_config(ctx.data_dir, ctx.env) else {
        (ctx.log)("[!] Google Drive not available in this build.");
        return false;
    };
    let listener = match TcpListener::bind(("127.0.0.1", 0)) {
        Ok(listener) => listener,
        Err(err) => {
            (ctx.log)(&format!("[FAIL] Google Drive auth failed: {err}"));
            return false;
        }
    };
    let port = match listener.local_addr() {
        Ok(addr) => addr.port(),
        Err(err) => {
            (ctx.log)(&format!("[FAIL] Google Drive auth failed: {err}"));
            return false;
        }
    };
    let redirect_uri = local_redirect_uri(port);
    let state = Uuid::new_v4().simple().to_string();
    let auth_url = authorization_url(&client.client_id, &redirect_uri, Some(&state));
    if let Err(err) = (ctx.open_browser)(&auth_url) {
        (ctx.log)(&format!("[FAIL] Google Drive auth failed: {err}"));
        return false;
    }
    let callback = match run_local_oauth_server(listener, Some(&state), ctx.timeout) {
        Ok(callback) => callback,
        Err(err) => {
            (ctx.log)(&format!("[FAIL] Google Drive auth failed: {err}"));
            return false;
        }
    };
    let token = match exchange_code(ctx.http, &client, &callback.code, &redirect_uri, ctx.now) {
        Ok(token) => token,
        Err(err) => {
            (ctx.log)(&format!("[FAIL] Google Drive auth failed: {err}"));
            return false;
        }
    };
    if let Err(err) = save_token(&path, &token) {
        (ctx.log)(&format!("[FAIL] Google Drive auth failed: {err}"));
        return false;
    }
    (ctx.log)("[OK] Google Drive connected.");
    true
}

/// Returns the browser-launch command for a platform family.
pub fn browser_command_for(platform: BrowserPlatform, url: &str) -> (String, Vec<String>) {
    match platform {
        BrowserPlatform::Windows => (
            "cmd".to_string(),
            vec![
                "/C".to_string(),
                "start".to_string(),
                String::new(),
                url.to_string(),
            ],
        ),
        BrowserPlatform::MacOs => ("open".to_string(), vec![url.to_string()]),
        BrowserPlatform::Linux => ("xdg-open".to_string(), vec![url.to_string()]),
    }
}

fn current_browser_platform() -> BrowserPlatform {
    if cfg!(windows) {
        BrowserPlatform::Windows
    } else if cfg!(target_os = "macos") {
        BrowserPlatform::MacOs
    } else {
        BrowserPlatform::Linux
    }
}

/// Opens `url` in the default browser without waiting for the browser process.
pub fn open_browser(url: &str) -> std::io::Result<()> {
    let (program, args) = browser_command_for(current_browser_platform(), url);
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::process_runner::hide_console_window(&mut command);
    command.spawn().map(|_| ())
}
