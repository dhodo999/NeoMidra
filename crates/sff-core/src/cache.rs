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

//! JSON cache for Steam API responses with per-entry TTL and debounced saves.
//!
//! Port of `sff/core/cache.py` (`APICache`). Methods come in two flavours:
//! wall-clock wrappers and `*_at` variants that take the current time in
//! seconds so TTL and debounce behaviour is testable without sleeping.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// Default entry lifetime in seconds.
pub const DEFAULT_TTL: u64 = 3_600;

/// Minimum seconds between debounced saves.
pub const SAVE_DEBOUNCE: u64 = 5;

/// Failure from a cache operation.
#[derive(Debug)]
pub enum CacheError {
    /// Filesystem error.
    Io(io::Error),
    /// The cache file is not valid JSON.
    Json(String),
}

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CacheError::Io(err) => write!(f, "i/o error: {err}"),
            CacheError::Json(reason) => write!(f, "cache file is not valid json: {reason}"),
        }
    }
}

impl std::error::Error for CacheError {}

impl From<io::Error> for CacheError {
    fn from(err: io::Error) -> CacheError {
        CacheError::Io(err)
    }
}

/// File-backed JSON cache keyed by arbitrary strings.
#[derive(Debug)]
pub struct ApiCache {
    path: PathBuf,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    entries: BTreeMap<String, Entry>,
    dirty: bool,
    last_save: u64,
}

#[derive(Debug, Clone)]
struct Entry {
    data: serde_json::Value,
    timestamp: u64,
    ttl: u64,
}

impl ApiCache {
    /// Opens the cache file. A missing or empty file yields an empty cache;
    /// corrupt JSON returns [`CacheError::Json`] so the caller can log it and
    /// fall back to [`ApiCache::empty`].
    pub fn open(path: PathBuf) -> Result<ApiCache, CacheError> {
        let mut entries = BTreeMap::new();
        if path.exists() {
            let text = std::fs::read_to_string(&path)?;
            if !text.trim().is_empty() {
                let document: serde_json::Value =
                    serde_json::from_str(&text).map_err(|err| CacheError::Json(err.to_string()))?;
                let object = document
                    .as_object()
                    .ok_or_else(|| CacheError::Json("cache root must be an object".to_string()))?;
                for (key, value) in object {
                    if let Some(entry) = parse_entry(value) {
                        entries.insert(key.clone(), entry);
                    }
                }
            }
        }
        Ok(ApiCache {
            path,
            state: Mutex::new(State {
                entries,
                dirty: false,
                last_save: 0,
            }),
        })
    }

    /// Creates an empty cache without touching the file.
    pub fn empty(path: PathBuf) -> ApiCache {
        ApiCache {
            path,
            state: Mutex::new(State::default()),
        }
    }

    /// Returns a live entry for `key`, dropping it when its TTL expired.
    pub fn get(&self, key: &str) -> Option<serde_json::Value> {
        self.get_at(key, now_secs())
    }

    /// [`ApiCache::get`] at a given unix time in seconds.
    pub fn get_at(&self, key: &str, now: u64) -> Option<serde_json::Value> {
        let mut state = self.guard();
        let entry = state.entries.get(key)?;
        if now.saturating_sub(entry.timestamp) > entry.ttl {
            state.entries.remove(key);
            return None;
        }
        Some(entry.data.clone())
    }

    /// Returns an entry even when expired, without dropping it.
    pub fn get_stale(&self, key: &str) -> Option<serde_json::Value> {
        self.guard()
            .entries
            .get(key)
            .map(|entry| entry.data.clone())
    }

    /// Stores `data` with [`DEFAULT_TTL`] or the given TTL and saves (debounced).
    pub fn set(
        &self,
        key: &str,
        data: serde_json::Value,
        ttl: Option<u64>,
    ) -> Result<(), CacheError> {
        self.set_at(key, data, ttl, now_secs())
    }

    /// [`ApiCache::set`] at a given unix time in seconds.
    pub fn set_at(
        &self,
        key: &str,
        data: serde_json::Value,
        ttl: Option<u64>,
        now: u64,
    ) -> Result<(), CacheError> {
        {
            let mut state = self.guard();
            state.entries.insert(
                key.to_string(),
                Entry {
                    data,
                    timestamp: now,
                    ttl: ttl.unwrap_or(DEFAULT_TTL),
                },
            );
            state.dirty = true;
        }
        self.save_at(false, now)
    }

    /// Drops one key, or all entries when `key` is `None`, then force-saves.
    pub fn invalidate(&self, key: Option<&str>) -> Result<(), CacheError> {
        self.invalidate_at(key, now_secs())
    }

    /// [`ApiCache::invalidate`] at a given unix time in seconds.
    pub fn invalidate_at(&self, key: Option<&str>, now: u64) -> Result<(), CacheError> {
        {
            let mut state = self.guard();
            match key {
                None => state.entries.clear(),
                Some(key) => {
                    state.entries.remove(key);
                }
            }
            state.dirty = true;
        }
        self.save_at(true, now)
    }

    /// Drops every expired entry, force-saving when anything was removed.
    pub fn cleanup_expired(&self) -> Result<usize, CacheError> {
        self.cleanup_expired_at(now_secs())
    }

    /// [`ApiCache::cleanup_expired`] at a given unix time in seconds.
    pub fn cleanup_expired_at(&self, now: u64) -> Result<usize, CacheError> {
        let removed = {
            let mut state = self.guard();
            let before = state.entries.len();
            state
                .entries
                .retain(|_, entry| now.saturating_sub(entry.timestamp) <= entry.ttl);
            let removed = before - state.entries.len();
            if removed > 0 {
                state.dirty = true;
            }
            removed
        };
        if removed > 0 {
            self.save_at(true, now)?;
        }
        Ok(removed)
    }

    /// Writes the cache when dirty; debounced unless `force` is set.
    pub fn save(&self, force: bool) -> Result<(), CacheError> {
        self.save_at(force, now_secs())
    }

    /// [`ApiCache::save`] at a given unix time in seconds.
    pub fn save_at(&self, force: bool, now: u64) -> Result<(), CacheError> {
        let mut state = self.guard();
        if !state.dirty {
            return Ok(());
        }
        if !force && now.saturating_sub(state.last_save) < SAVE_DEBOUNCE {
            return Ok(());
        }
        let document = serialize_entries(&state.entries);
        let mut bytes = Vec::new();
        serde_json::to_writer(&mut bytes, &document)
            .map_err(|err| CacheError::Json(err.to_string()))?;
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = temp_sibling(&self.path);
        std::fs::write(&tmp, &bytes)?;
        if let Err(err) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(CacheError::Io(err));
        }
        state.last_save = now;
        state.dirty = false;
        Ok(())
    }

    fn guard(&self) -> MutexGuard<'_, State> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn parse_entry(value: &serde_json::Value) -> Option<Entry> {
    let object = value.as_object()?;
    let data = object.get("data")?.clone();
    let timestamp = object
        .get("timestamp")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let ttl = object
        .get("ttl")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(DEFAULT_TTL);
    Some(Entry {
        data,
        timestamp,
        ttl,
    })
}

fn serialize_entries(entries: &BTreeMap<String, Entry>) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    for (key, entry) in entries {
        object.insert(
            key.clone(),
            serde_json::json!({
                "data": entry.data,
                "timestamp": entry.timestamp,
                "ttl": entry.ttl,
            }),
        );
    }
    serde_json::Value::Object(object)
}

fn temp_sibling(path: &std::path::Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    path.with_file_name(name)
}
