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

//! Steam app info provider.
//!
//! Port of `sff/network/steam_client.py`: app info lookup with the
//! persistent cache, the SteamCMD HTTP mirror (`api.steamcmd.net`) and an
//! injected CM session fallback with the predecessor's retry ladder
//! (15/30/60s, quick 25s). The real CM login lives in the CLI/network
//! layer behind [`CmClient`]; the retry sleep is injected for tests.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::cache::ApiCache;
use crate::http::{HttpClient, HttpRequest};

/// TTL for cached app info payloads (7 days).
pub const APP_INFO_TTL: u64 = 7 * 24 * 3600;

/// Retry timeouts for the full CM ladder.
pub const APP_INFO_TIMEOUTS: [u64; 3] = [15, 30, 60];

/// Quick-mode CM timeout.
pub const QUICK_TIMEOUT: u64 = 25;

const APPINFO_HTTP_BASE: &str = "https://api.steamcmd.net/v1/info/";
const HTTP_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";

/// SteamCMD HTTP mirror URL for an app id.
pub fn appinfo_http_url(app_id: &str) -> String {
    format!("{APPINFO_HTTP_BASE}{app_id}")
}

/// Minimal CM session boundary used for app info lookups.
pub trait CmClient {
    /// Requests app info for `app_ids` with a timeout in seconds; returns
    /// the product info payload (`{"apps": {...}, "packages": {...}}`) or
    /// `None` on timeout/failure.
    fn request_app_info(&self, app_ids: &[u64], timeout_secs: u64) -> Option<Value>;
    /// Reconnects the CM session after a transient failure.
    fn reopen(&self) {}
}

/// Fetches one app payload from the SteamCMD HTTP mirror.
pub fn fetch_app_info_http(http: &dyn HttpClient, app_id: &str) -> Option<Value> {
    let trimmed = app_id.trim();
    if trimmed.is_empty() || trimmed.len() > 12 || !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let request = HttpRequest::get(appinfo_http_url(trimmed))
        .header("User-Agent", HTTP_UA)
        .header("Accept", "application/json")
        .timeout_ms(10_000);
    let response = http.send(&request).ok()?;
    if !response.is_success() {
        return None;
    }
    let data = response.json()?;
    let object = data.as_object()?;
    let status = object
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_lowercase();
    if status != "success" {
        return None;
    }
    let payload = object
        .get("data")
        .and_then(|value| value.get(trimmed))
        .filter(|value| value.is_object())?;
    if !payload.get("depots").is_some_and(Value::is_object) {
        return None;
    }
    Some(payload.clone())
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        _ => false,
    }
}

/// App info provider backed by an in-memory map and a persistent cache.
#[derive(Debug)]
pub struct SteamInfoProvider {
    cache: Arc<ApiCache>,
    memory: RefCell<HashMap<u64, Value>>,
}

impl SteamInfoProvider {
    /// Creates a provider over the persistent `cache`.
    pub fn new(cache: Arc<ApiCache>) -> SteamInfoProvider {
        SteamInfoProvider {
            cache,
            memory: RefCell::new(HashMap::new()),
        }
    }

    fn cache_key(app_id: u64) -> String {
        format!("app_info_{app_id}")
    }

    fn load_cached_app(&self, app_id: u64) -> bool {
        match self.cache.get_stale(&Self::cache_key(app_id)) {
            Some(value) if !value.is_null() => {
                self.memory.borrow_mut().insert(app_id, value);
                true
            }
            _ => false,
        }
    }

    fn store_app_payloads(&self, apps: &BTreeMap<u64, Value>) {
        for (app_id, data) in apps {
            self.memory.borrow_mut().insert(*app_id, data.clone());
            let _ = self
                .cache
                .set(&Self::cache_key(*app_id), data.clone(), Some(APP_INFO_TTL));
        }
    }

    /// Drops an app from both the in-memory and persistent caches.
    pub fn invalidate_app(&self, app_id: u64) {
        self.memory.borrow_mut().remove(&app_id);
        let _ = self.cache.invalidate(Some(&Self::cache_key(app_id)));
    }

    fn memory_get(&self, app_id: u64) -> Option<Value> {
        self.memory.borrow().get(&app_id).cloned()
    }

    fn fill_from_http(&self, http: &dyn HttpClient, app_ids: &[u64]) {
        for app_id in app_ids {
            if truthy(self.memory_get(*app_id).as_ref()) {
                continue;
            }
            if let Some(payload) = fetch_app_info_http(http, &app_id.to_string())
                && truthy(Some(&payload))
            {
                let mut single = BTreeMap::new();
                single.insert(*app_id, payload);
                self.store_app_payloads(&single);
            }
        }
    }

    fn resolve_missing(&self, app_ids: &[u64]) -> Vec<u64> {
        let mut missing = Vec::new();
        for app_id in app_ids {
            if self.memory.borrow().contains_key(app_id) {
                continue;
            }
            if !self.load_cached_app(*app_id) {
                missing.push(*app_id);
            }
        }
        missing
    }

    /// SteamCMD HTTP mirror + persistent cache only; never touches CM.
    pub fn get_app_info_http_only(
        &self,
        http: &dyn HttpClient,
        app_ids: &[u64],
    ) -> BTreeMap<u64, Value> {
        let missing = self.resolve_missing(app_ids);
        if !missing.is_empty() {
            self.fill_from_http(http, &missing);
        }
        let mut result = BTreeMap::new();
        for app_id in app_ids {
            if let Some(value) = self.memory_get(*app_id)
                && truthy(Some(&value))
            {
                result.insert(*app_id, value);
            }
        }
        result
    }

    /// Single-app variant of [`SteamInfoProvider::get_app_info_http_only`].
    pub fn get_single_app_info_http_only(&self, http: &dyn HttpClient, app_id: u64) -> Value {
        self.get_app_info_http_only(http, &[app_id])
            .remove(&app_id)
            .unwrap_or_else(|| json!({}))
    }

    fn fetch_via_cm(
        cm: &dyn CmClient,
        app_ids: &[u64],
        quick: bool,
        sleep: &dyn Fn(u64),
    ) -> (BTreeMap<u64, Value>, bool) {
        fn apps_from_info(info: &Value) -> BTreeMap<u64, Value> {
            let mut apps = BTreeMap::new();
            if let Some(map) = info.get("apps").and_then(Value::as_object) {
                for (key, value) in map {
                    if let Ok(app_id) = key.parse::<u64>() {
                        apps.insert(app_id, value.clone());
                    }
                }
            }
            apps
        }
        if quick {
            return match cm.request_app_info(app_ids, QUICK_TIMEOUT) {
                Some(info) => (apps_from_info(&info), true),
                None => (BTreeMap::new(), false),
            };
        }
        let total = APP_INFO_TIMEOUTS.len();
        for (index, timeout) in APP_INFO_TIMEOUTS.iter().enumerate() {
            if let Some(info) = cm.request_app_info(app_ids, *timeout) {
                return (apps_from_info(&info), true);
            }
            if index + 1 < total {
                cm.reopen();
                sleep(2);
            }
        }
        (BTreeMap::new(), false)
    }

    /// Resolves app info: memory -> persistent cache -> HTTP mirror -> CM
    /// fallback (with quick mode and retry ladder) -> HTTP retry.
    pub fn get_app_info(
        &self,
        http: &dyn HttpClient,
        cm: Option<&dyn CmClient>,
        app_ids: &[u64],
        quick: bool,
        sleep: &dyn Fn(u64),
    ) -> BTreeMap<u64, Value> {
        let missing = self.resolve_missing(app_ids);
        if !missing.is_empty() {
            self.fill_from_http(http, &missing);
            let still_missing: Vec<u64> = missing
                .iter()
                .filter(|app_id| !truthy(self.memory_get(**app_id).as_ref()))
                .copied()
                .collect();
            if !still_missing.is_empty()
                && let Some(cm) = cm
            {
                let (apps, complete) = Self::fetch_via_cm(cm, &still_missing, quick, sleep);
                let valid_ids: Vec<u64> = apps.keys().copied().collect();
                self.store_app_payloads(&apps);
                if complete {
                    for app_id in &still_missing {
                        if !valid_ids.contains(app_id) {
                            self.memory.borrow_mut().insert(*app_id, Value::Bool(false));
                        }
                    }
                }
                let leftovers: Vec<u64> = still_missing
                    .iter()
                    .filter(|app_id| !truthy(self.memory_get(**app_id).as_ref()))
                    .copied()
                    .collect();
                if !leftovers.is_empty() {
                    self.fill_from_http(http, &leftovers);
                }
            }
        }
        let mut result = BTreeMap::new();
        for app_id in app_ids {
            if let Some(value) = self.memory_get(*app_id)
                && truthy(Some(&value))
            {
                result.insert(*app_id, value);
            }
        }
        result
    }

    /// Single-app variant of [`SteamInfoProvider::get_app_info`].
    pub fn get_single_app_info(
        &self,
        http: &dyn HttpClient,
        cm: Option<&dyn CmClient>,
        app_id: u64,
        quick: bool,
        sleep: &dyn Fn(u64),
    ) -> Value {
        self.get_app_info(http, cm, &[app_id], quick, sleep)
            .remove(&app_id)
            .unwrap_or_else(|| json!({}))
    }
}

/// Wraps provider results into the `{"apps": ..., "packages": {}}` product
/// info shape (HTTP/cache path only; CM is reached through `get_app_info`).
pub fn get_product_info(
    provider: &SteamInfoProvider,
    http: &dyn HttpClient,
    app_ids: &[u64],
) -> Value {
    let apps = provider.get_app_info_http_only(http, app_ids);
    let mut apps_map = Map::new();
    for (app_id, value) in apps {
        apps_map.insert(app_id.to_string(), value);
    }
    json!({"apps": Value::Object(apps_map), "packages": {}})
}

/// Looks up one app payload inside a product info dict.
pub fn product_app(product_info: &Value, app_id: u64) -> Option<&Value> {
    product_info
        .get("apps")
        .and_then(|apps| apps.get(app_id.to_string()))
        .filter(|value| value.is_object())
}
