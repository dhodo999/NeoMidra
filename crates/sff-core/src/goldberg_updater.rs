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

//! Goldberg emulator (gbe_fork) auto-updater.
//!
//! Port of `sff/game/fix_game/goldberg_updater.py`: GitHub release lookup,
//! cache version tracking, archive-layout mapping with recursive file-name
//! fallback, bundled `third_party/` fallback and the ensure/update flow.
//! Archive decoding (7z / tar.bz2) is injected through [`Extractor`] so the
//! crate stays free of archive crates; the CLI layer plugs in 7-Zip or tar.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest};

/// GitHub release API for Detanup01/gbe_fork.
pub const RELEASES_URL: &str = "https://api.github.com/repos/Detanup01/gbe_fork/releases/latest";
/// Windows release archive asset name.
pub const RELEASE_ASSET_NAME: &str = "emu-win-release.7z";
/// Linux release archive asset name.
pub const LINUX_RELEASE_ASSET_NAME: &str = "emu-linux-release.tar.bz2";

/// Windows files extracted from the release archive: `(cache name, archive path)`.
pub const REQUIRED_FILES: [(&str, &str); 10] = [
    ("steam_api.dll", "release/experimental/x86/steam_api.dll"),
    (
        "steam_api64.dll",
        "release/experimental/x64/steam_api64.dll",
    ),
    (
        "steamclient.dll",
        "release/steamclient_experimental/steamclient.dll",
    ),
    (
        "steamclient64.dll",
        "release/steamclient_experimental/steamclient64.dll",
    ),
    (
        "steamclient_loader_x86.exe",
        "release/steamclient_experimental/steamclient_loader_x86.exe",
    ),
    (
        "steamclient_loader_x64.exe",
        "release/steamclient_experimental/steamclient_loader_x64.exe",
    ),
    (
        "steamclient_extra_x86.dll",
        "release/steamclient_experimental/extra_dlls/steamclient_extra_x86.dll",
    ),
    (
        "steamclient_extra_x64.dll",
        "release/steamclient_experimental/extra_dlls/steamclient_extra_x64.dll",
    ),
    (
        "GameOverlayRenderer.dll",
        "release/steamclient_experimental/GameOverlayRenderer.dll",
    ),
    (
        "GameOverlayRenderer64.dll",
        "release/steamclient_experimental/GameOverlayRenderer64.dll",
    ),
];

/// Windows `generate_interfaces` tools: `(cache name, archive path)`.
pub const TOOLS_FILES: [(&str, &str); 2] = [
    (
        "generate_interfaces_x86.exe",
        "release/tools/generate_interfaces/generate_interfaces_x86.exe",
    ),
    (
        "generate_interfaces_x64.exe",
        "release/tools/generate_interfaces/generate_interfaces_x64.exe",
    ),
];

/// Linux files extracted from the release archive: `(cache name, archive path)`.
pub const LINUX_REQUIRED_FILES: [(&str, &str); 4] = [
    ("libsteam_api.so", "release/regular/x64/libsteam_api.so"),
    ("libsteam_api32.so", "release/regular/x86/libsteam_api.so"),
    ("steamclient.so", "release/regular/x64/steamclient.so"),
    ("steamclient32.so", "release/regular/x86/steamclient.so"),
];

/// Linux `generate_interfaces` tools: `(cache name, archive path)`.
pub const LINUX_TOOLS_FILES: [(&str, &str); 2] = [
    (
        "generate_interfaces_x64",
        "release/tools/generate_interfaces/generate_interfaces_x64",
    ),
    (
        "generate_interfaces_x86",
        "release/tools/generate_interfaces/generate_interfaces_x86",
    ),
];

/// Injected archive decoder: unpacks `bytes` into `dest`.
pub type Extractor<'a> = &'a dyn Fn(&[u8], &Path) -> Result<(), String>;

/// Ordered `(cache name, archive path)` pairs for the chosen platform.
pub fn files_to_extract(linux_native: bool) -> Vec<(&'static str, &'static str)> {
    if linux_native {
        LINUX_REQUIRED_FILES
            .into_iter()
            .chain(LINUX_TOOLS_FILES)
            .collect()
    } else {
        REQUIRED_FILES.into_iter().chain(TOOLS_FILES).collect()
    }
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

fn find_file_by_name(root: &Path, filename: &str) -> Option<PathBuf> {
    let mut files = Vec::new();
    walk_all_files(root, &mut files);
    files
        .into_iter()
        .find(|path| path.file_name().and_then(|name| name.to_str()) == Some(filename))
}

fn set_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(path) {
            let mode = metadata.permissions().mode() | 0o111;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn needs_exec_bit(dest_name: &str) -> bool {
    dest_name.ends_with(".so") || !dest_name.contains('.')
}

/// Copies the needed files from an extracted archive tree into `cache_dir`,
/// preferring the exact archive path and falling back to a recursive name
/// search, then writes `version.txt`. Returns how many files were copied.
pub fn apply_extracted_files(
    cache_dir: &Path,
    extracted_root: &Path,
    tag: &str,
    linux_native: bool,
    log: &dyn Fn(&str),
) -> usize {
    let mut extracted_count = 0;
    for (dest_name, archive_path) in files_to_extract(linux_native) {
        let full = extracted_root.join(archive_path);
        let found = if full.exists() {
            Some(full)
        } else {
            let basename = Path::new(archive_path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            find_file_by_name(extracted_root, &basename)
        };
        let Some(found) = found else {
            continue;
        };
        let destination = cache_dir.join(dest_name);
        if let Some(parent) = destination.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            continue;
        }
        if std::fs::copy(&found, &destination).is_err() {
            continue;
        }
        if linux_native && needs_exec_bit(dest_name) {
            set_executable(&destination);
        }
        extracted_count += 1;
    }
    let _ = std::fs::write(cache_dir.join("version.txt"), tag);
    if linux_native {
        log(&format!("Extracted {extracted_count} file(s)"));
    } else {
        log(&format!("Extracted {extracted_count} files"));
    }
    extracted_count
}

/// Manages the cached Goldberg emulator files under `cache_dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldbergUpdater {
    cache_dir: PathBuf,
}

impl GoldbergUpdater {
    /// Opens (creating) the cache directory.
    pub fn new(cache_dir: &Path) -> GoldbergUpdater {
        let _ = std::fs::create_dir_all(cache_dir);
        GoldbergUpdater {
            cache_dir: cache_dir.to_path_buf(),
        }
    }

    /// Cache directory.
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Currently cached version tag (trimmed), if any.
    pub fn get_cached_version(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.cache_dir.join("version.txt")).ok()?;
        Some(text.trim().to_string())
    }

    /// Latest release `(tag, download_url)`; picks the platform asset by exact
    /// name first, then by platform suffix.
    pub fn get_latest_version(
        &self,
        http: &dyn HttpClient,
        linux_native: bool,
    ) -> Option<(String, String)> {
        let request = HttpRequest::get(RELEASES_URL)
            .header("Accept", "application/vnd.github.v3+json")
            .header("User-Agent", "SteaMidra/1.0")
            .timeout_ms(15_000);
        let response = http.send(&request).ok()?;
        if !response.is_success() {
            return None;
        }
        let data = response.json()?;
        let tag = data
            .get("tag_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let assets = data.get("assets").and_then(Value::as_array)?;
        let want_asset = if linux_native {
            LINUX_RELEASE_ASSET_NAME
        } else {
            RELEASE_ASSET_NAME
        };
        let name_of = |asset: &Value| {
            asset
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let pick = assets
            .iter()
            .find(|asset| name_of(asset) == want_asset)
            .or_else(|| {
                assets.iter().find(|asset| {
                    let name = name_of(asset);
                    if linux_native {
                        name.ends_with(".tar.bz2") && name.to_lowercase().contains("linux")
                    } else {
                        name.ends_with(".7z") && name.to_lowercase().contains("win")
                    }
                })
            })?;
        let url = pick
            .get("browser_download_url")
            .and_then(Value::as_str)?
            .to_string();
        Some((tag, url))
    }

    /// True when the cached version is missing or differs from the latest
    /// release; unknown API state counts as up to date.
    pub fn needs_update(&self, http: &dyn HttpClient) -> bool {
        let Some(cached) = self.get_cached_version() else {
            return true;
        };
        let Some((tag, _)) = self.get_latest_version(http, false) else {
            return false;
        };
        cached != tag
    }

    /// Copies bundled Goldberg files from `third_party/gbe_fork/` (Windows) or
    /// `third_party/gbe_fork_linux/emu-linux-release/` (Linux) into the cache.
    pub fn copy_bundled_fallback(
        &self,
        third_party_root: &Path,
        linux_native: bool,
        log: &dyn Fn(&str),
    ) -> bool {
        let mut copied = 0;
        if linux_native {
            let base_dir = third_party_root
                .join("gbe_fork_linux")
                .join("emu-linux-release");
            if !base_dir.is_dir() {
                return false;
            }
            for (dest_name, archive_path) in files_to_extract(true) {
                let source = base_dir.join(archive_path);
                if !source.exists() {
                    continue;
                }
                let destination = self.cache_dir.join(dest_name);
                if let Some(parent) = destination.parent()
                    && std::fs::create_dir_all(parent).is_err()
                {
                    continue;
                }
                if std::fs::copy(&source, &destination).is_err() {
                    continue;
                }
                if needs_exec_bit(dest_name) {
                    set_executable(&destination);
                }
                copied += 1;
            }
            if copied == 0 {
                return false;
            }
            let _ = std::fs::write(self.cache_dir.join("version.txt"), "bundled");
            log(&format!(
                "Using {copied} bundled Goldberg file(s) from third_party/gbe_fork_linux/"
            ));
            return true;
        }
        let third_party = third_party_root.join("gbe_fork");
        if !third_party.is_dir() {
            return false;
        }
        for (dest_name, _) in files_to_extract(false) {
            let source = third_party.join(dest_name);
            if !source.exists() {
                continue;
            }
            let destination = self.cache_dir.join(dest_name);
            if let Some(parent) = destination.parent()
                && std::fs::create_dir_all(parent).is_err()
            {
                continue;
            }
            if std::fs::copy(&source, &destination).is_err() {
                continue;
            }
            copied += 1;
        }
        if copied == 0 {
            return false;
        }
        let _ = std::fs::write(self.cache_dir.join("version.txt"), "bundled");
        log(&format!(
            "Using {copied} bundled Goldberg file(s) from third_party/gbe_fork/"
        ));
        true
    }

    /// Makes sure the latest Goldberg files are cached, downloading with the
    /// injected [`Extractor`] when needed and falling back to cached files or
    /// bundled `third_party/` copies.
    pub fn ensure_goldberg(
        &self,
        http: &dyn HttpClient,
        third_party_root: &Path,
        force_update: bool,
        linux_native: bool,
        extract: Option<Extractor<'_>>,
        log: &dyn Fn(&str),
    ) -> bool {
        let check_files: &[&str] = if linux_native {
            &["libsteam_api.so"]
        } else {
            &["steam_api.dll", "steam_api64.dll"]
        };
        let has_files = check_files
            .iter()
            .all(|name| self.cache_dir.join(name).exists());
        if has_files
            && !force_update
            && let Some(cached) = self.get_cached_version()
        {
            log(&format!("Goldberg {cached} already cached"));
            return true;
        }
        log("Checking for latest Goldberg emulator...");
        let Some((tag, url)) = self.get_latest_version(http, linux_native) else {
            log("Could not check GitHub releases");
            if has_files {
                return true;
            }
            log("Trying bundled fallback...");
            return self.copy_bundled_fallback(third_party_root, linux_native, log);
        };
        if self.get_cached_version().as_deref() == Some(tag.as_str()) && has_files && !force_update
        {
            log(&format!("Goldberg {tag} is up to date"));
            return true;
        }
        log(&format!("Downloading Goldberg {tag}..."));
        if self.download_and_extract(http, &url, &tag, linux_native, extract, log) {
            return true;
        }
        if has_files {
            log("Download failed — using previously cached files");
            return true;
        }
        log("Download failed — trying bundled fallback...");
        self.copy_bundled_fallback(third_party_root, linux_native, log)
    }

    fn download_and_extract(
        &self,
        http: &dyn HttpClient,
        url: &str,
        tag: &str,
        linux_native: bool,
        extract: Option<Extractor<'_>>,
        log: &dyn Fn(&str),
    ) -> bool {
        let request = HttpRequest::get(url).timeout_ms(120_000);
        let body = match http.send(&request) {
            Ok(response) if response.is_success() => response.body,
            Ok(response) => {
                log(&format!("Download failed: HTTP status {}", response.status));
                return false;
            }
            Err(err) => {
                log(&format!("Download failed: {err}"));
                return false;
            }
        };
        log(&format!("Downloaded {} bytes, extracting...", body.len()));
        let Some(extract) = extract else {
            log("No archive extractor available — install 7-Zip or WinRAR");
            return false;
        };
        let extract_dir = self.cache_dir.join("_extract_tmp");
        let _ = std::fs::remove_dir_all(&extract_dir);
        if let Err(err) = std::fs::create_dir_all(&extract_dir) {
            log(&format!("Extraction failed: {err}"));
            return false;
        }
        let result = extract(&body, &extract_dir);
        let ok = match result {
            Ok(()) => {
                apply_extracted_files(&self.cache_dir, &extract_dir, tag, linux_native, log);
                if linux_native {
                    log(&format!("Goldberg {tag} cached successfully (Linux)"));
                } else {
                    log(&format!("Goldberg {tag} cached successfully"));
                }
                true
            }
            Err(err) => {
                log(&format!("Extraction failed: {err}"));
                false
            }
        };
        let _ = std::fs::remove_dir_all(&extract_dir);
        ok
    }
}
