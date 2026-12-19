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

//! Manifest downloading, depotcache staging and manifest-id resolution.
//!
//! Port of `sff/manifest/downloader.py`: local manifest discovery, preseed,
//! stale-manifest cleanup, the provider fetch ladder (LuasTools -> Hubcap
//! on-demand -> GitHub raw mirrors -> ManifestHub API) and the manifest-id
//! resolution loop with pins, appinfo strategies and the local-file fallback.
//! Differences: sync API over the injected [`HttpClient`], no prompts, and
//! the parallel variant collapses to sequential calls (network concurrency is
//! the caller's choice).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::archive::read_nth_file_from_zip_bytes;
use crate::http::{HttpClient, HttpRequest};
use crate::manifest::{decrypt_and_save_manifest, has_manifest_magic};
use crate::resolve::{AppInfoProvider, ManifestContext, resolve_manifest_id_with};

const LUASTOOLS_MANIFEST_URL: &str = "https://manifest.luastools.xyz/m/{depot_id}/{manifest_id}";
const GITHUB_MANIFEST_REPOS: [&str; 3] = [
    "qwe213312/k25FCdfEOoEJ42S6",
    "mejikuhibiniu1/k25FCdfEOoEJ42S6",
    "Sainan/k25FCdfEOoEJ42S6",
];
const HUB_CAP_GENERATE_URL: &str = "https://hubcapmanifest.com/api/v1/generate/manifest?depot_id={depot_id}&manifest_id={manifest_id}";
const MANIFESTHUB_API_URL: &str = "https://api.manifesthub2.filegear-sg.me/manifest?apikey={api_key}&depotid={depot_id}&manifestid={manifest_id}";

/// One manifest to fetch or reuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadItem {
    /// Depot id.
    pub depot_id: String,
    /// Manifest GID.
    pub manifest_id: String,
    /// Depot decryption key, used when `decrypt` is requested.
    pub dec_key: String,
}

/// Manifest fetcher and local depotcache manager.
pub struct ManifestDownloader<'a> {
    /// HTTP client for the fetch ladder.
    pub client: &'a dyn HttpClient,
    /// Steam root (`steamapps` sibling of `depotcache`).
    pub steam_path: &'a Path,
    /// Staging folder searched before the Steam caches.
    pub staging_dir: Option<&'a Path>,
    /// Hubcap API key for the on-demand manifest endpoint.
    pub hubcap_key: Option<&'a str>,
    /// ManifestHub API key.
    pub manifesthub_key: Option<&'a str>,
    /// Prefer the Hubcap fetch order.
    pub use_hubcap: bool,
}

impl ManifestDownloader<'_> {
    /// Manifest search folders: staging, `steam/depotcache`,
    /// `steam/config/depotcache`, deduplicated case-insensitively.
    pub fn search_dirs(&self) -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(staging) = self.staging_dir {
            candidates.push(staging.to_path_buf());
        }
        candidates.push(self.steam_path.join("depotcache"));
        candidates.push(self.steam_path.join("config").join("depotcache"));
        let mut seen = Vec::new();
        let mut dirs = Vec::new();
        for directory in candidates {
            let key = directory.to_string_lossy().to_lowercase();
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            dirs.push(directory);
        }
        dirs
    }

    /// Newest existing exact local manifest for `(depot_id, manifest_id)`.
    pub fn find_exact_local_manifest(&self, depot_id: &str, manifest_id: &str) -> Option<PathBuf> {
        let name = format!("{depot_id}_{manifest_id}.manifest");
        let mut best: Option<(PathBuf, u128)> = None;
        for directory in self.search_dirs() {
            let candidate = directory.join(&name);
            if !candidate.exists() {
                continue;
            }
            let mtime = file_mtime_nanos(&candidate);
            if best
                .as_ref()
                .is_none_or(|(_, best_mtime)| mtime > *best_mtime)
            {
                best = Some((candidate, mtime));
            }
        }
        best.map(|(path, _)| path)
    }

    /// Newest local manifest for `depot_id` regardless of GID.
    pub fn find_latest_local_manifest_id(&self, depot_id: &str) -> Option<(String, PathBuf)> {
        let mut best: Option<(String, PathBuf, u128)> = None;
        for directory in self.search_dirs() {
            let Ok(entries) = std::fs::read_dir(&directory) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(manifest_id) = manifest_id_from_name(&path, depot_id) else {
                    continue;
                };
                let mtime = file_mtime_nanos(&path);
                if best
                    .as_ref()
                    .is_none_or(|(_, _, best_mtime)| mtime > *best_mtime)
                {
                    best = Some((manifest_id, path, mtime));
                }
            }
        }
        best.map(|(manifest_id, path, _)| (manifest_id, path))
    }

    /// Copies a local manifest into `steam/depotcache` and syncs it to
    /// `steam/config/depotcache`.
    pub fn copy_local_manifest_to_depotcache(
        &self,
        source: &Path,
        depot_id: &str,
        manifest_id: &str,
    ) -> PathBuf {
        let depotcache = self.steam_path.join("depotcache");
        let _ = std::fs::create_dir_all(&depotcache);
        let dest = depotcache.join(format!("{depot_id}_{manifest_id}.manifest"));
        let same = match (source.canonicalize(), dest.canonicalize()) {
            (Ok(source_real), Ok(dest_real)) => source_real == dest_real,
            _ => source == dest,
        };
        if !same {
            let _ = std::fs::copy(source, &dest);
        }
        sync_config_depotcache(self.steam_path, &dest);
        dest
    }

    /// Deletes same-depot manifests with a different GID from the live caches.
    pub fn cleanup_live_stale_manifests(&self, manifest_ids: &BTreeMap<String, String>) -> usize {
        let live_dirs = [
            self.steam_path.join("depotcache"),
            self.steam_path.join("config").join("depotcache"),
        ];
        let mut removed = 0;
        for (depot_id, correct_manifest_id) in manifest_ids {
            if depot_id.is_empty() || correct_manifest_id.is_empty() {
                continue;
            }
            for directory in &live_dirs {
                let Ok(entries) = std::fs::read_dir(directory) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Some(manifest_id) = raw_manifest_suffix(&path, depot_id) else {
                        continue;
                    };
                    if manifest_id == *correct_manifest_id {
                        continue;
                    }
                    if std::fs::remove_file(&path).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
        removed
    }

    /// Copies every exact local manifest into the live caches.
    pub fn preseed_depotcache(&self, manifest_ids: &BTreeMap<String, String>) -> usize {
        let mut copied = 0;
        for (depot_id, manifest_id) in manifest_ids {
            let Some(source) = self.find_exact_local_manifest(depot_id, manifest_id) else {
                continue;
            };
            self.copy_local_manifest_to_depotcache(&source, depot_id, manifest_id);
            copied += 1;
        }
        copied
    }

    /// Writes raw or ZIP-wrapped manifest bytes to depotcache, optionally
    /// decrypting first, rejecting bytes without the manifest magic.
    pub fn write_manifest_to_depotcache(
        &self,
        raw: &[u8],
        depot_id: &str,
        manifest_id: &str,
        decrypt: bool,
        dec_key: &str,
    ) -> Option<PathBuf> {
        let depotcache = self.steam_path.join("depotcache");
        let _ = std::fs::create_dir_all(&depotcache);
        let dest = depotcache.join(format!("{depot_id}_{manifest_id}.manifest"));
        if decrypt && !dec_key.is_empty() {
            let _ = decrypt_and_save_manifest(raw, &dest, dec_key);
        } else if let Ok(Some(extracted)) = read_nth_file_from_zip_bytes(0, raw) {
            let _ = std::fs::write(&dest, extracted);
        } else {
            let _ = std::fs::write(&dest, raw);
        }
        if dest.exists() && !has_manifest_magic(&dest) {
            let _ = std::fs::remove_file(&dest);
            return None;
        }
        if dest.exists() {
            sync_config_depotcache(self.steam_path, &dest);
            return Some(dest);
        }
        None
    }

    /// LuasTools mirror lookup.
    pub fn try_luastools(&self, depot_id: &str, manifest_id: &str) -> Option<Vec<u8>> {
        let url = LUASTOOLS_MANIFEST_URL
            .replace("{depot_id}", depot_id)
            .replace("{manifest_id}", manifest_id);
        fetch_bytes(self.client, &url, &[], 30_000)
    }

    /// Hubcap on-demand manifest generation.
    pub fn try_hubcap_generate(&self, depot_id: &str, manifest_id: &str) -> Option<Vec<u8>> {
        let api_key = self.hubcap_key.filter(|key| !key.is_empty())?;
        let url = HUB_CAP_GENERATE_URL
            .replace("{depot_id}", depot_id)
            .replace("{manifest_id}", manifest_id);
        let headers = [("Authorization".to_string(), format!("Bearer {api_key}"))];
        fetch_bytes(self.client, &url, &headers, 60_000)
    }

    /// GitHub raw mirror ladder.
    pub fn try_github_manifest_bytes(&self, depot_id: &str, manifest_id: &str) -> Option<Vec<u8>> {
        for repo in GITHUB_MANIFEST_REPOS {
            let url = format!(
                "https://raw.githubusercontent.com/{repo}/main/{depot_id}_{manifest_id}.manifest"
            );
            if let Some(bytes) = fetch_bytes(self.client, &url, &[], 30_000) {
                return Some(bytes);
            }
        }
        None
    }

    /// ManifestHub API lookup.
    pub fn try_manifesthub(&self, depot_id: &str, manifest_id: &str) -> Option<Vec<u8>> {
        let api_key = self.manifesthub_key.filter(|key| !key.is_empty())?;
        let url = MANIFESTHUB_API_URL
            .replace("{api_key}", api_key)
            .replace("{depot_id}", depot_id)
            .replace("{manifest_id}", manifest_id);
        fetch_bytes(self.client, &url, &[], 30_000)
    }

    /// Runs the provider fetch ladder for one manifest.
    pub fn download_single_manifest(&self, depot_id: &str, manifest_id: &str) -> Option<Vec<u8>> {
        if let Some(bytes) = self.try_luastools(depot_id, manifest_id) {
            return Some(bytes);
        }
        if self.use_hubcap {
            if let Some(bytes) = self.try_hubcap_generate(depot_id, manifest_id) {
                return Some(bytes);
            }
            if let Some(bytes) = self.try_github_manifest_bytes(depot_id, manifest_id) {
                return Some(bytes);
            }
            return self.try_manifesthub(depot_id, manifest_id);
        }
        if let Some(bytes) = self.try_github_manifest_bytes(depot_id, manifest_id) {
            return Some(bytes);
        }
        self.try_manifesthub(depot_id, manifest_id)
    }

    /// Resolves local copies or fetches every item, returning written paths.
    pub fn download_manifests(&self, items: &[DownloadItem], decrypt: bool) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for item in items {
            if item.manifest_id.is_empty() {
                continue;
            }
            if let Some(local) = self.find_exact_local_manifest(&item.depot_id, &item.manifest_id) {
                let written = self.copy_local_manifest_to_depotcache(
                    &local,
                    &item.depot_id,
                    &item.manifest_id,
                );
                paths.push(written);
                continue;
            }
            if let Some(raw) = self.download_single_manifest(&item.depot_id, &item.manifest_id)
                && let Some(written) = self.write_manifest_to_depotcache(
                    &raw,
                    &item.depot_id,
                    &item.manifest_id,
                    decrypt,
                    &item.dec_key,
                )
            {
                paths.push(written);
            }
        }
        paths
    }

    /// Resolves manifest GIDs for the given depots using pins, appinfo
    /// strategies and the local-file fallback.
    #[allow(clippy::too_many_arguments)]
    pub fn get_manifest_ids(
        &self,
        app_id: u64,
        depots: &[(String, String)],
        main_app_data: &Value,
        provider: &dyn AppInfoProvider,
        pin_map: &BTreeMap<String, String>,
        use_pins: bool,
        auto: bool,
    ) -> BTreeMap<String, String> {
        let mut manifest_ids = BTreeMap::new();
        let ctx = ManifestContext {
            app_id,
            app_data: main_app_data,
            provider,
            auto,
            prompt: None,
        };
        let app_id_str = app_id.to_string();
        let main_truthy = is_truthy(main_app_data);
        for (depot_id, dec_key) in depots {
            if dec_key.is_empty() {
                continue;
            }
            if *depot_id == app_id_str
                && main_truthy
                && !main_app_data
                    .get("depots")
                    .and_then(|depots| depots.get(depot_id))
                    .is_some_and(is_truthy)
            {
                continue;
            }
            if use_pins && let Some(pinned) = pin_map.get(depot_id) {
                manifest_ids.insert(depot_id.clone(), pinned.clone());
                continue;
            }
            let Ok(depot_num) = depot_id.parse::<u64>() else {
                continue;
            };
            let local_lookup = |depot: u64| {
                self.find_latest_local_manifest_id(&depot.to_string())
                    .map(|(manifest_id, _)| manifest_id)
            };
            let resolved = resolve_manifest_id_with(&ctx, depot_num, Some(&local_lookup));
            if resolved.manifest_id.is_empty() {
                continue;
            }
            manifest_ids.insert(depot_id.clone(), resolved.manifest_id);
        }
        manifest_ids
    }
}

fn fetch_bytes(
    client: &dyn HttpClient,
    url: &str,
    headers: &[(String, String)],
    timeout_ms: u64,
) -> Option<Vec<u8>> {
    let mut request = HttpRequest::get(url.to_string()).timeout_ms(timeout_ms);
    for (name, value) in headers {
        request = request.header(name.clone(), value.clone());
    }
    let response = client.send(&request).ok()?;
    if response.status == 200 && !response.body.is_empty() {
        Some(response.body)
    } else {
        None
    }
}

fn sync_config_depotcache(steam_path: &Path, manifest_path: &Path) -> bool {
    if !manifest_path.exists() {
        return false;
    }
    let config_depot = steam_path.join("config").join("depotcache");
    if std::fs::create_dir_all(&config_depot).is_err() {
        return false;
    }
    let Some(name) = manifest_path.file_name() else {
        return false;
    };
    let dest = config_depot.join(name);
    if dest != manifest_path {
        let _ = std::fs::copy(manifest_path, &dest);
    }
    true
}

fn file_mtime_nanos(path: &Path) -> u128 {
    let Ok(modified) = std::fs::metadata(path).and_then(|meta| meta.modified()) else {
        return 0;
    };
    modified
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0)
}

/// Extracts the suffix of `<depot_id>_<suffix>.manifest`.
fn raw_manifest_suffix(path: &Path, depot_id: &str) -> Option<String> {
    let name = path.file_name().and_then(|name| name.to_str())?;
    let stem = name.strip_suffix(".manifest")?;
    let (prefix, suffix) = stem.split_once('_')?;
    if prefix != depot_id || suffix.is_empty() {
        return None;
    }
    Some(suffix.to_string())
}

/// Like [`raw_manifest_suffix`] but requiring an all-digit GID, matching the
/// `glob(f"{depot_id}_*.manifest")` scan with `isdigit()` check.
fn manifest_id_from_name(path: &Path, depot_id: &str) -> Option<String> {
    let suffix = raw_manifest_suffix(path, depot_id)?;
    if !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(suffix)
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}
