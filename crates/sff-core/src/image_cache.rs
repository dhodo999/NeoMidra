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

//! Steam header image cache ported from `sff/image_cache.py`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::http::{HttpClient, HttpRequest};

/// Steam CDN URL template for game headers.
pub const STEAM_CDN_URL: &str =
    "https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/header.jpg";
/// Maximum cached images kept on disk.
pub const MAX_CACHE_SIZE: usize = 200;
/// Cache folder name under the app data directory.
pub const CACHE_DIR_NAME: &str = "image_cache";
/// Thumbnail width constant from the predecessor.
pub const TARGET_WIDTH: u32 = 280;

/// Cache directory under `<base>/SteaMidra/image_cache`, creating it.
pub fn cache_dir_for_base(base: &Path) -> PathBuf {
    let cache_dir = base.join("SteaMidra").join(CACHE_DIR_NAME);
    let _ = fs::create_dir_all(&cache_dir);
    cache_dir
}

fn normalize_id(app_id: &str) -> String {
    app_id
        .trim()
        .parse::<i64>()
        .map(|value| value.to_string())
        .unwrap_or_else(|_| app_id.to_string())
}

/// LRU disk cache of Steam header images.
#[derive(Debug, Clone)]
pub struct ImageCache {
    max_size: usize,
    cache_dir: PathBuf,
    access_order: Vec<(String, f64)>,
}

impl ImageCache {
    /// Opens or creates a cache directory and loads existing images.
    pub fn new(cache_dir: &Path, max_size: usize) -> ImageCache {
        let _ = fs::create_dir_all(cache_dir);
        let mut cache = ImageCache {
            max_size,
            cache_dir: cache_dir.to_path_buf(),
            access_order: Vec::new(),
        };
        cache.load_existing();
        cache
    }

    fn load_existing(&mut self) {
        let Ok(entries) = fs::read_dir(&self.cache_dir) else {
            return;
        };
        let mut items: Vec<(String, f64)> = Vec::new();
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_jpg = path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg"));
            if !is_jpg {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Ok(app_id) = stem.parse::<i64>() else {
                continue;
            };
            let mtime = fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_secs_f64())
                .unwrap_or(0.0);
            items.push((app_id.to_string(), mtime));
        }
        items.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        self.access_order = items;
    }

    fn cache_path(&self, app_id: &str) -> PathBuf {
        self.cache_dir.join(format!("{}.jpg", normalize_id(app_id)))
    }

    fn touch(&mut self, app_id: &str, now: f64) {
        let id = normalize_id(app_id);
        self.access_order.retain(|(existing, _)| *existing != id);
        self.access_order.push((id, now));
    }

    fn evict_if_needed(&mut self) {
        while self.access_order.len() > self.max_size {
            let (oldest_id, _) = self.access_order.remove(0);
            let _ = fs::remove_file(self.cache_dir.join(format!("{oldest_id}.jpg")));
        }
    }

    /// Returns the cached path and marks it recently used.
    pub fn get_path(&mut self, app_id: &str, now: f64) -> Option<PathBuf> {
        let path = self.cache_path(app_id);
        if path.exists() {
            self.touch(app_id, now);
            Some(path)
        } else {
            None
        }
    }

    /// True when the image is already on disk.
    pub fn has(&self, app_id: &str) -> bool {
        self.cache_path(app_id).exists()
    }

    /// Downloads and caches an image unless already present and not forced.
    pub fn download(
        &mut self,
        client: &dyn HttpClient,
        app_id: &str,
        force: bool,
        now: f64,
    ) -> Option<PathBuf> {
        let path = self.cache_path(app_id);
        if path.exists() && !force {
            self.touch(app_id, now);
            return Some(path);
        }
        let url = STEAM_CDN_URL.replace("{appid}", &normalize_id(app_id));
        self.fetch_url(client, app_id, &url, now)
    }

    /// Downloads and caches an image from an explicit URL (used for resolved
    /// hashed Steam asset paths).
    pub fn download_url(
        &mut self,
        client: &dyn HttpClient,
        app_id: &str,
        url: &str,
        now: f64,
    ) -> Option<PathBuf> {
        let path = self.cache_path(app_id);
        if path.exists() {
            self.touch(app_id, now);
            return Some(path);
        }
        self.fetch_url(client, app_id, url, now)
    }

    fn fetch_url(
        &mut self,
        client: &dyn HttpClient,
        app_id: &str,
        url: &str,
        now: f64,
    ) -> Option<PathBuf> {
        let path = self.cache_path(app_id);
        let request = HttpRequest::get(url.to_string()).timeout_ms(15_000);
        let response = client.send(&request).ok()?;
        if !(200..300).contains(&response.status) || response.body.is_empty() {
            return None;
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&path, &response.body).ok()?;
        self.touch(app_id, now);
        self.evict_if_needed();
        Some(path)
    }

    /// Downloads multiple images, reusing cached ones.
    pub fn download_batch(
        &mut self,
        client: &dyn HttpClient,
        app_ids: &[&str],
        now: f64,
    ) -> Vec<(String, Option<PathBuf>)> {
        let mut results: Vec<(String, Option<PathBuf>)> = Vec::new();
        let mut missing: Vec<usize> = Vec::new();
        for app_id in app_ids {
            let existing = self.get_path(app_id, now);
            if existing.is_none() {
                missing.push(results.len());
            }
            results.push(((*app_id).to_string(), existing));
        }
        let snapshot: Vec<(usize, String)> = missing
            .into_iter()
            .map(|index| (index, results[index].0.clone()))
            .collect();
        for (index, app_id) in snapshot {
            results[index].1 = self.download(client, &app_id, false, now);
        }
        results
    }

    /// Removes every cached image.
    pub fn clear(&mut self) {
        if let Ok(entries) = fs::read_dir(&self.cache_dir) {
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg"))
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
        self.access_order.clear();
    }

    /// Number of tracked cached images.
    pub fn size(&self) -> usize {
        self.access_order.len()
    }

    /// Total bytes used by cached JPEG files.
    pub fn disk_usage(&self) -> u64 {
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(&self.cache_dir) {
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg"))
                    && let Ok(meta) = fs::metadata(&path)
                {
                    total += meta.len();
                }
            }
        }
        total
    }
}
