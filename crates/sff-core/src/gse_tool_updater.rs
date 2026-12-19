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

//! `generate_emu_config` tool auto-updater.
//!
//! Port of `sff/game/fix_game/gse_tool_updater.py`: GitHub release asset
//! selection (Windows gse_fork and Linux gbe_fork_tools), ZIP staging with
//! prefix stripping for the Windows tool and single-binary extraction for the
//! Linux tool, bundled `third_party/` lookup and the ensure/update flow. Paths,
//! platform and bundled roots are injected so tests stay offline and
//! deterministic; HTTP goes through [`HttpClient`].

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use serde_json::Value;
use zip::ZipArchive;

use crate::http::{HttpClient, HttpRequest};

/// Windows release API (alex47exe/gse_fork).
pub const RELEASES_URL: &str = "https://api.github.com/repos/alex47exe/gse_fork/releases/latest";
/// Linux release API (Detanup01/gbe_fork_tools).
pub const LINUX_RELEASES_URL: &str =
    "https://api.github.com/repos/Detanup01/gbe_fork_tools/releases/latest";
/// Windows staged tool file name.
pub const TOOL_EXE: &str = "generate_emu_config.exe";
/// Linux staged tool file name.
pub const LINUX_TOOL: &str = "generate_emu_config";
/// Windows staged version file name.
pub const VERSION_FILE: &str = "gse_tool_version.txt";
/// Linux staged version file name.
pub const LINUX_VERSION_FILE: &str = "gse_tool_linux_version.txt";

/// Platform-aware staging directory for the tool.
pub fn staging_dir_with(is_windows: bool, home: &Path, appdata: Option<&Path>) -> PathBuf {
    if is_windows {
        let base = appdata
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"));
        base.join("SteaMidra").join("gse_tool")
    } else {
        home.join(".local")
            .join("share")
            .join("SteaMidra")
            .join("gse_tool")
    }
}

/// Platform paths and roots for one updater instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolUpdaterConfig {
    /// Directory where downloaded tools are staged.
    pub staging: PathBuf,
    /// Whether the Windows tool flow is used.
    pub is_windows: bool,
    /// Root searched recursively for a bundled `generate_emu_config.exe`.
    pub bundled_windows_root: PathBuf,
    /// Root searched recursively for a bundled extensionless Linux binary.
    pub bundled_linux_root: PathBuf,
}

fn walk_all_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_all_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn fetch_json(http: &dyn HttpClient, url: &str) -> Option<Value> {
    let request = HttpRequest::get(url)
        .header("Accept", "application/vnd.github.v3+json")
        .header("User-Agent", "SteaMidra/1.0")
        .timeout_ms(15_000);
    let response = http.send(&request).ok()?;
    if !response.is_success() {
        return None;
    }
    response.json()
}

fn asset_name(asset: &Value) -> String {
    asset
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase()
}

fn asset_url(asset: &Value) -> Option<&str> {
    asset.get("browser_download_url").and_then(Value::as_str)
}

fn download_bytes(http: &dyn HttpClient, url: &str) -> Result<Vec<u8>, String> {
    let request = HttpRequest::get(url).timeout_ms(120_000);
    let response = http.send(&request).map_err(|err| err.to_string())?;
    if !response.is_success() {
        return Err(format!("HTTP status {}", response.status));
    }
    Ok(response.body)
}

/// Latest Windows release `(tag, zip_url)` from alex47exe/gse_fork.
pub fn get_latest_release(
    _config: &ToolUpdaterConfig,
    http: &dyn HttpClient,
) -> Option<(String, String)> {
    let data = fetch_json(http, RELEASES_URL)?;
    let tag = data
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let assets = data.get("assets").and_then(Value::as_array)?;
    let pick = assets
        .iter()
        .find(|asset| {
            let name = asset_name(asset);
            name.contains("generate_emu_config") && name.ends_with(".zip")
        })
        .or_else(|| {
            assets.iter().find(|asset| {
                let name = asset_name(asset);
                (name.contains("gen_emu") || name.contains("emu_config")) && name.ends_with(".zip")
            })
        })
        .or_else(|| {
            assets
                .iter()
                .find(|asset| asset_name(asset).ends_with(".zip"))
        })?;
    let url = asset_url(pick)?.to_string();
    Some((tag, url))
}

/// Latest Linux release `(tag, asset_url)` from Detanup01/gbe_fork_tools.
pub fn get_latest_linux_release(
    _config: &ToolUpdaterConfig,
    http: &dyn HttpClient,
) -> Option<(String, String)> {
    let data = fetch_json(http, LINUX_RELEASES_URL)?;
    let tag = data
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let assets = data.get("assets").and_then(Value::as_array)?;
    let pick = assets
        .iter()
        .find(|asset| {
            let name = asset_name(asset);
            name.contains("linux") && name.ends_with(".zip")
        })
        .or_else(|| {
            assets.iter().find(|asset| {
                let name = asset_name(asset);
                name.contains("linux") && (name.ends_with(".tar.gz") || name.ends_with(".tar.bz2"))
            })
        })
        .or_else(|| {
            assets.iter().find(|asset| {
                let name = asset_name(asset);
                name.contains("generate_emu") || name.contains("gen_emu")
            })
        })?;
    let url = asset_url(pick)?.to_string();
    Some((tag, url))
}

/// Downloads the Windows release ZIP, extracts files under the tool's prefix
/// into the staging directory and records `tag`.
pub fn download_and_extract(
    config: &ToolUpdaterConfig,
    http: &dyn HttpClient,
    tag: &str,
    url: &str,
    log: &dyn Fn(&str),
) -> bool {
    let data = match download_bytes(http, url) {
        Ok(bytes) => bytes,
        Err(err) => {
            log(&format!("Download error: {err}"));
            return false;
        }
    };
    log(&format!("Downloaded {} bytes", data.len()));
    if let Err(err) = std::fs::create_dir_all(&config.staging) {
        log(&format!("Extraction error: {err}"));
        return false;
    }
    let mut archive = match ZipArchive::new(Cursor::new(&data)) {
        Ok(archive) => archive,
        Err(err) => {
            log(&format!("Extraction error: {err}"));
            return false;
        }
    };
    let count = archive.len();
    let mut names: Vec<String> = Vec::with_capacity(count);
    for index in 0..count {
        let Ok(file) = archive.by_index(index) else {
            log("Extraction error: could not read archive entry");
            return false;
        };
        match file.name() {
            Ok(name) => names.push(name.to_string()),
            Err(err) => {
                log(&format!("Extraction error: {err}"));
                return false;
            }
        }
    }
    log(&format!("Archive contains {} entries", names.len()));
    let Some(exe_entry) = names
        .iter()
        .find(|name| name.to_lowercase().ends_with(TOOL_EXE))
        .cloned()
    else {
        log(&format!("{TOOL_EXE} not found in archive"));
        return false;
    };
    let prefix = exe_entry
        .rsplit_once('/')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_default();
    let mut extracted = 0;
    for (index, name) in names.iter().enumerate() {
        if !prefix.is_empty() && !name.starts_with(&prefix) {
            continue;
        }
        let relative = if prefix.is_empty() {
            name.as_str()
        } else {
            name[prefix.len()..].trim_start_matches('/')
        };
        if relative.is_empty() {
            continue;
        }
        let Some(safe_relative) = crate::archive::sanitize_member_path(relative) else {
            continue;
        };
        let destination = config.staging.join(&safe_relative);
        if name.ends_with('/') {
            let _ = std::fs::create_dir_all(&destination);
            continue;
        }
        let Ok(mut file) = archive.by_index(index) else {
            log("Extraction error: could not read archive entry");
            return false;
        };
        let mut bytes = Vec::new();
        if let Err(err) = file.read_to_end(&mut bytes) {
            log(&format!("Extraction error: {err}"));
            return false;
        }
        if let Some(parent) = destination.parent()
            && let Err(err) = std::fs::create_dir_all(parent)
        {
            log(&format!("Extraction error: {err}"));
            return false;
        }
        if let Err(err) = std::fs::write(&destination, &bytes) {
            log(&format!("Extraction error: {err}"));
            return false;
        }
        extracted += 1;
    }
    log(&format!(
        "Extracted {extracted} files to {}",
        config.staging.display()
    ));
    if let Err(err) = std::fs::write(config.staging.join(VERSION_FILE), tag) {
        log(&format!("Extraction error: {err}"));
        return false;
    }
    log(&format!(
        "GSE tool {tag} downloaded and staged successfully"
    ));
    true
}

/// Downloads the Linux release ZIP and stages the `generate_emu_config`
/// binary (executable bit set on Unix) plus its version file.
pub fn download_and_extract_linux(
    config: &ToolUpdaterConfig,
    http: &dyn HttpClient,
    tag: &str,
    url: &str,
    log: &dyn Fn(&str),
) -> bool {
    let data = match download_bytes(http, url) {
        Ok(bytes) => bytes,
        Err(err) => {
            log(&format!("Download error: {err}"));
            return false;
        }
    };
    log(&format!("Downloaded {} bytes", data.len()));
    if let Err(err) = std::fs::create_dir_all(&config.staging) {
        log(&format!("Extraction error: {err}"));
        return false;
    }
    let name_lower = url.rsplit('/').next().unwrap_or("").to_lowercase();
    if !name_lower.ends_with(".zip") {
        log(&format!("Unsupported archive format: {name_lower}"));
        return false;
    }
    let mut archive = match ZipArchive::new(Cursor::new(&data)) {
        Ok(archive) => archive,
        Err(err) => {
            log(&format!("Extraction error: {err}"));
            return false;
        }
    };
    let mut binary_entry: Option<(usize, String)> = None;
    for index in 0..archive.len() {
        let Ok(file) = archive.by_index(index) else {
            continue;
        };
        let Ok(name) = file.name() else {
            continue;
        };
        let trimmed = name.trim_end_matches('/');
        if trimmed.ends_with(LINUX_TOOL) && trimmed.contains('/') {
            binary_entry = Some((index, trimmed.to_string()));
            break;
        }
        if trimmed == LINUX_TOOL {
            binary_entry = Some((index, trimmed.to_string()));
        }
    }
    let Some((index, _)) = binary_entry else {
        log(&format!("{LINUX_TOOL} not found in zip archive"));
        return false;
    };
    let mut bytes = Vec::new();
    let read_result = archive
        .by_index(index)
        .map_err(|err| err.to_string())
        .and_then(|mut file| file.read_to_end(&mut bytes).map_err(|err| err.to_string()));
    if let Err(err) = read_result {
        log(&format!("Extraction error: {err}"));
        return false;
    }
    let destination = config.staging.join(LINUX_TOOL);
    if let Err(err) = std::fs::write(&destination, &bytes) {
        log(&format!("Extraction error: {err}"));
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(&destination) {
            let mode = metadata.permissions().mode() | 0o111;
            let _ = std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(mode));
        }
    }
    log(&format!("Staged {LINUX_TOOL} to {}", destination.display()));
    if let Err(err) = std::fs::write(config.staging.join(LINUX_VERSION_FILE), tag) {
        log(&format!("Extraction error: {err}"));
        return false;
    }
    log(&format!("GSE tool Linux {tag} staged successfully"));
    true
}

impl ToolUpdaterConfig {
    fn read_version(&self, file_name: &str) -> Option<String> {
        let text = std::fs::read_to_string(self.staging.join(file_name)).ok()?;
        Some(text.trim().to_string())
    }

    /// Staged Windows tool version tag.
    pub fn staged_version(&self) -> Option<String> {
        self.read_version(VERSION_FILE)
    }

    /// Staged Linux tool version tag.
    pub fn linux_staged_version(&self) -> Option<String> {
        self.read_version(LINUX_VERSION_FILE)
    }

    fn find_bundled_windows_tool(&self) -> Option<PathBuf> {
        if !self.bundled_windows_root.is_dir() {
            return None;
        }
        let mut files = Vec::new();
        walk_all_files(&self.bundled_windows_root, &mut files);
        files
            .into_iter()
            .find(|path| path.file_name().and_then(|name| name.to_str()) == Some(TOOL_EXE))
    }

    fn find_bundled_linux_tool(&self) -> Option<PathBuf> {
        if !self.bundled_linux_root.is_dir() {
            return None;
        }
        let mut files = Vec::new();
        walk_all_files(&self.bundled_linux_root, &mut files);
        files.into_iter().find(|path| {
            path.file_name().and_then(|name| name.to_str()) == Some(LINUX_TOOL)
                && path.extension().is_none()
        })
    }

    /// Path to the Linux tool: staged binary preferred, then bundled.
    pub fn linux_tool_path(&self) -> Option<PathBuf> {
        let staged = self.staging.join(LINUX_TOOL);
        if staged.exists() {
            return Some(staged);
        }
        self.find_bundled_linux_tool()
    }

    /// True when a usable tool is staged or bundled for this platform.
    pub fn is_available(&self) -> bool {
        if !self.is_windows {
            return self.linux_tool_path().is_some();
        }
        self.staging.join(TOOL_EXE).exists() || self.find_bundled_windows_tool().is_some()
    }

    /// True when the staged version is missing or differs from the latest tag.
    pub fn needs_update(&self, http: &dyn HttpClient) -> bool {
        if !self.is_available() {
            return true;
        }
        let Some(cached) = self.staged_version() else {
            return true;
        };
        let Some((tag, _)) = get_latest_release(self, http) else {
            return false;
        };
        cached != tag
    }

    /// Makes sure the tool is available, downloading the latest release when
    /// needed or when `force_update` is set.
    pub fn ensure_tool(
        &self,
        http: &dyn HttpClient,
        force_update: bool,
        log: &dyn Fn(&str),
    ) -> bool {
        if !self.is_windows {
            return self.ensure_tool_linux(http, force_update, log);
        }
        if self.is_available()
            && !force_update
            && let Some(version) = self.staged_version()
        {
            log(&format!("GSE tool {version} already staged"));
            return true;
        }
        log("Checking for latest generate_emu_config from alex47exe/gse_fork...");
        let Some((tag, url)) = get_latest_release(self, http) else {
            log("Could not reach GitHub releases API");
            return self.is_available();
        };
        if self.staged_version().as_deref() == Some(tag.as_str())
            && self.is_available()
            && !force_update
        {
            log(&format!("GSE tool {tag} is up to date"));
            return true;
        }
        log(&format!("Downloading GSE tool {tag} from {url}..."));
        if download_and_extract(self, http, &tag, &url, log) {
            return true;
        }
        log("Download failed — trying bundled third_party fallback...");
        if let Some(bundled) = self.find_bundled_windows_tool() {
            let destination = self.staging.join(TOOL_EXE);
            let copied = std::fs::create_dir_all(&self.staging).is_ok()
                && std::fs::copy(&bundled, &destination).is_ok();
            if copied {
                log(&format!("Using bundled {TOOL_EXE} from third_party/"));
                return true;
            }
            log("Could not copy bundled tool");
        }
        self.staging.join(TOOL_EXE).exists()
    }

    fn ensure_tool_linux(
        &self,
        http: &dyn HttpClient,
        force_update: bool,
        log: &dyn Fn(&str),
    ) -> bool {
        let tool = self.linux_tool_path();
        if let Some(path) = &tool
            && !force_update
        {
            let cached = self.linux_staged_version();
            let suffix = cached
                .map(|version| format!(" [{version}]"))
                .unwrap_or_default();
            log(&format!(
                "GSE tool (Linux) available: {}{suffix}",
                path.display()
            ));
            return true;
        }
        log("Checking for latest generate_emu_config from Detanup01/gbe_fork_tools...");
        let Some((tag, url)) = get_latest_linux_release(self, http) else {
            log("Could not reach GitHub releases API");
            return tool.is_some();
        };
        if self.linux_staged_version().as_deref() == Some(tag.as_str())
            && tool.is_some()
            && !force_update
        {
            log(&format!("GSE tool (Linux) {tag} is up to date"));
            return true;
        }
        log(&format!("Downloading GSE tool Linux {tag}..."));
        if download_and_extract_linux(self, http, &tag, &url, log) {
            return true;
        }
        log("Download failed — using bundled/cached tool if available");
        self.linux_tool_path().is_some()
    }
}
