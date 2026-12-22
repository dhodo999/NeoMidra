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

//! Provider fetch ladder.
//!
//! Port of `sff/lua/endpoints.py` without the interactive prompt/settings
//! flows: keys come in as arguments, and every network call goes through an
//! injected [`HttpClient`]. Three outcomes mirror the Python sentinels:
//! [`FetchOutcome::Found`] (bytes/path), [`FetchOutcome::NotFound`] (catalog
//! miss, `NOT_FOUND`) and [`FetchOutcome::Failed`] (network/key/rate-limit,
//! `None`). Differences from the predecessor: the three keyless manifest
//! mirrors are tried in order with a 20 s timeout each instead of racing on
//! threads (no leaked workers, deterministic), and zip manifest extraction
//! runs whenever a `depotcache` is supplied.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::archive::{extract_manifests_from_zip_bytes, read_lua_from_zip_bytes};
use crate::build_details::{build_details_url, parse_build_details_pins};
use crate::depot_keys::{
    DepotKeys, load_cached_depotkeys, parse_depotkeys_json, save_cached_depotkeys,
};
use crate::freelua::{build_trionine_lua, trionine_depot_ids};
use crate::http::{HttpClient, HttpRequest, HttpResponse};
use crate::lua_text::{cached_lua_usable, lua_missing_pins, parse_manifest_pins};

/// trionine depot-key cache TTL (24 hours).
pub const TRIONINE_CACHE_MAX_AGE_SECS: u64 = 86_400;

const TRIONINE_KEYS_URL: &str =
    "https://raw.githubusercontent.com/fylsdy/ManifestHub/main/depotkeys.json";
const TRIONINE_MANIFEST_REPO: &str = "qwe213312/k25FCdfEOoEJ42S6";
const MH_BRANCH_REPOS: [&str; 2] = ["steamtoolsapp/ManifestHub", "steamtools-games/ManifestHub3"];

/// Outcome of a provider fetch, mirroring the Python `NOT_FOUND` / `None`
/// sentinels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchOutcome<T> {
    /// The provider returned usable data.
    Found(T),
    /// The provider's catalog lacks this app (`NOT_FOUND`).
    NotFound,
    /// Network, key or rate-limit failure (`None`).
    Failed,
}

/// Context for [`get_freelua`]: where to write, where to seed manifests and
/// which key cache/local key DB to consult.
pub struct FreeluaContext<'a> {
    /// HTTP client used for every request.
    pub client: &'a dyn HttpClient,
    /// Destination folder for `<app_id>.lua`.
    pub dest: &'a Path,
    /// `depotcache` folder for seeded manifests; `None` skips seeding.
    pub depotcache: Option<&'a Path>,
    /// Staging folder that also receives seeded manifests.
    pub staging: Option<&'a Path>,
    /// Path of the trionine depot-key cache; `None` disables the cache.
    pub keys_cache_path: Option<&'a Path>,
    /// Current unix timestamp in seconds for the cache TTL.
    pub now_secs: u64,
    /// Local key DB merged in for depots the shared dump is missing.
    pub local_keys: Option<&'a DepotKeys>,
    /// Optional provider refresh callback invoked once when depots are still
    /// missing keys, matching Python's MidraEveryDay provider refresh.
    pub provider_refresh: Option<&'a dyn Fn() -> DepotKeys>,
}

/// One Steam app branch returned by appinfo (`depots.branches`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppBranch {
    /// Branch name (`public`, `beta`, ...).
    pub name: String,
    /// Latest build id for the branch.
    pub buildid: String,
    /// Branch description, when present.
    pub description: String,
    /// True when Steam requires a password for this branch.
    pub password_required: bool,
}

/// Extracts app branches from appinfo, sorted with `public` first.
pub fn parse_app_branches(info: &Value) -> Vec<AppBranch> {
    let Some(branches) = info
        .get("depots")
        .and_then(|depots| depots.get("branches"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    let mut out: Vec<AppBranch> = branches
        .iter()
        .filter_map(|(name, branch)| {
            let branch = branch.as_object()?;
            Some(AppBranch {
                name: name.clone(),
                buildid: branch
                    .get("buildid")
                    .map(|value| match value {
                        Value::String(text) => text.clone(),
                        Value::Number(number) => number.to_string(),
                        _ => String::new(),
                    })
                    .unwrap_or_default(),
                description: branch
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                password_required: branch
                    .get("pwdrequired")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect();
    out.sort_by(|left, right| {
        (left.name != "public", left.name.as_str())
            .cmp(&(right.name != "public", right.name.as_str()))
    });
    out
}

/// Requests a non-public branch from Ryuu with a premium API key.
pub fn ryuu_request_branch(
    client: &dyn HttpClient,
    app_id: &str,
    branch: &str,
    api_key: &str,
) -> Result<String, String> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err("No Ryuu premium API key set. Add it in Settings.".to_string());
    }
    let url = encode_url(
        "https://generator.ryuu.lol/requestbranch",
        &[("appid", app_id.trim()), ("branch", branch.trim())],
    );
    let request = HttpRequest::get(url)
        .header("X-Auth-Key", api_key)
        .timeout_ms(15_000);
    let response = client.send(&request).map_err(|err| err.to_string())?;
    if response.status == 200 {
        let message = response
            .json()
            .and_then(|data| {
                data.get("message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "OK".to_string());
        return Ok(message);
    }
    let body = String::from_utf8_lossy(&response.body);
    let snippet: String = body.chars().take(500).collect();
    Err(format!("HTTP {}: {}", response.status, snippet))
}

/// Ryuu old endpoint (`auth_code` query parameter).
pub fn ryuu_download_old(
    client: &dyn HttpClient,
    app_id: &str,
    key: &str,
    file_type: &str,
    depotcache: Option<&Path>,
    staging: Option<&Path>,
) -> FetchOutcome<Vec<u8>> {
    let base = if file_type == "lua" {
        "https://generator.ryuu.lol/resellerlua"
    } else {
        "https://generator.ryuu.lol/secure_download"
    };
    let url = encode_url(base, &[("appid", app_id), ("auth_code", key)]);
    let request = HttpRequest::get(url).timeout_ms(60_000);
    match client.send(&request) {
        Ok(response) if response.status == 404 => FetchOutcome::NotFound,
        Ok(response) if response.status == 200 => {
            extract_lua(response, file_type, depotcache, staging)
        }
        _ => FetchOutcome::Failed,
    }
}

/// Ryuu new endpoint (`X-Auth-Key` header).
pub fn ryuu_download_new(
    client: &dyn HttpClient,
    app_id: &str,
    key: &str,
    branch: &str,
    file_type: &str,
    depotcache: Option<&Path>,
    staging: Option<&Path>,
) -> FetchOutcome<Vec<u8>> {
    let base = format!("https://generator.ryuu.lol/api/download/{app_id}");
    let mut params: Vec<(&str, &str)> = Vec::new();
    if !branch.is_empty() && branch != "public" {
        params.push(("branch", branch));
    }
    if file_type != "zip" {
        params.push(("file_type", file_type));
    }
    let url = encode_url(&base, &params);
    let request = HttpRequest::get(url)
        .header("X-Auth-Key", key)
        .timeout_ms(60_000);
    match client.send(&request) {
        Ok(response) if response.status == 404 => FetchOutcome::NotFound,
        Ok(response) if response.status == 200 => {
            extract_lua(response, file_type, depotcache, staging)
        }
        _ => FetchOutcome::Failed,
    }
}

/// Requests a non-public branch from Ryuu with a saved Discord web session.
pub fn ryuu_request_branch_with_session(
    client: &dyn HttpClient,
    app_id: &str,
    branch: &str,
    session_cookie: &str,
) -> Result<String, String> {
    let cookie = session_cookie.trim();
    if cookie.is_empty() {
        return Err("No Ryuu Discord session saved. Log in in Settings.".to_string());
    }
    let url = encode_url(
        "https://generator.ryuu.lol/requestbranch",
        &[("appid", app_id.trim()), ("branch", branch.trim())],
    );
    let request = HttpRequest::get(url)
        .header("Cookie", format!("session={cookie}"))
        .header("Referer", "https://generator.ryuu.lol/")
        .header("Origin", "https://generator.ryuu.lol")
        .header("Sec-Fetch-Site", "same-origin")
        .timeout_ms(15_000);
    let response = client.send(&request).map_err(|err| err.to_string())?;
    if response.status == 200 {
        let message = response
            .json()
            .and_then(|data| {
                data.get("message")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "OK".to_string());
        return Ok(message);
    }
    let body = String::from_utf8_lossy(&response.body);
    let snippet: String = body.chars().take(500).collect();
    Err(format!("HTTP {}: {}", response.status, snippet))
}

fn ryuu_session_status(
    client: &dyn HttpClient,
    app_id: &str,
    cookie: &str,
    branch: &str,
    file_type: &str,
    depotcache: Option<&Path>,
    staging: Option<&Path>,
) -> Result<FetchOutcome<Vec<u8>>, u16> {
    let query_file_type = if file_type == "lua" {
        "lua"
    } else {
        "manifest"
    };
    let mut params: Vec<(&str, &str)> = Vec::new();
    if !branch.is_empty() && branch != "public" {
        params.push(("branch", branch));
    }
    params.push(("file_type", query_file_type));
    let url = encode_url(
        &format!("https://generator.ryuu.lol/api/download/{app_id}"),
        &params,
    );
    let request = HttpRequest::get(url)
        .header("Cookie", format!("session={cookie}"))
        .header("Referer", "https://generator.ryuu.lol/")
        .header("Origin", "https://generator.ryuu.lol")
        .header("Sec-Fetch-Site", "same-origin")
        .timeout_ms(120_000);
    match client.send(&request) {
        Ok(response) if response.status == 404 => Ok(FetchOutcome::NotFound),
        Ok(response) if response.status == 200 => {
            Ok(extract_lua(response, file_type, depotcache, staging))
        }
        Ok(response) => Err(response.status),
        Err(_) => Err(0),
    }
}

/// Ryuu download authenticated with a Discord web session cookie.
pub fn ryuu_download_session(
    client: &dyn HttpClient,
    app_id: &str,
    session_cookie: &str,
    branch: Option<&str>,
    file_type: &str,
    depotcache: Option<&Path>,
    staging: Option<&Path>,
) -> FetchOutcome<Vec<u8>> {
    let cookie = session_cookie.trim();
    if cookie.is_empty() {
        return FetchOutcome::Failed;
    }
    let branch = branch.unwrap_or("").trim();
    let branch = if branch.is_empty() { "public" } else { branch };
    let file_type = file_type.trim().to_lowercase();
    let file_type = if file_type.is_empty() {
        "zip".to_string()
    } else {
        file_type
    };
    let query_file_type = if file_type == "lua" {
        "lua"
    } else {
        "manifest"
    };
    let mut params: Vec<(&str, &str)> = Vec::new();
    if !branch.is_empty() && branch != "public" {
        params.push(("branch", branch));
    }
    params.push(("file_type", query_file_type));
    let url = encode_url(
        &format!("https://generator.ryuu.lol/api/download/{app_id}"),
        &params,
    );
    let request = HttpRequest::get(url)
        .header("Cookie", format!("session={cookie}"))
        .header("Referer", "https://generator.ryuu.lol/")
        .header("Origin", "https://generator.ryuu.lol")
        .header("Sec-Fetch-Site", "same-origin")
        .timeout_ms(120_000);
    match client.send(&request) {
        Ok(response) if response.status == 404 => FetchOutcome::NotFound,
        Ok(response) if response.status == 200 => {
            extract_lua(response, &file_type, depotcache, staging)
        }
        _ => FetchOutcome::Failed,
    }
}

/// High-level Ryuu fetch authenticated with a saved Discord web session.
pub fn get_ryuu_session(
    ctx: &LuaFetchContext<'_>,
    app_id: &str,
    session_cookie: &str,
    branch: Option<&str>,
    file_type: Option<&str>,
    log: &dyn Fn(&str),
) -> FetchOutcome<PathBuf> {
    let app_id = app_id.trim();
    if !is_valid_app_id(app_id) {
        log(&format!("Invalid App ID: '{app_id}'"));
        return FetchOutcome::Failed;
    }
    let branch = branch.unwrap_or("").trim();
    let branch = if branch.is_empty() { "public" } else { branch };
    let file_type = file_type.unwrap_or("").trim().to_lowercase();
    let file_type = if file_type.is_empty() {
        "zip".to_string()
    } else {
        file_type
    };
    let cookie = session_cookie.trim();
    if cookie.is_empty() {
        log("Ryuu: no Discord session saved. Log in with Discord in Settings.");
        return FetchOutcome::Failed;
    }
    match ryuu_session_status(
        ctx.client,
        app_id,
        cookie,
        branch,
        &file_type,
        ctx.depotcache,
        ctx.staging,
    ) {
        Ok(FetchOutcome::Found(bytes)) => save_provider_lua(ctx, app_id, &bytes, log, Some("Ryuu")),
        Ok(FetchOutcome::NotFound) => {
            log(&format!(
                "Ryuu: App {app_id} is not available from this source (branch: {branch})."
            ));
            FetchOutcome::NotFound
        }
        Ok(FetchOutcome::Failed) => {
            log("ryuu: Discord session download failed");
            FetchOutcome::Failed
        }
        Err(status @ (401 | 403)) => {
            log(&format!(
                "Ryuu: Discord session rejected (HTTP {status}). Log in with Discord again in Settings."
            ));
            FetchOutcome::Failed
        }
        Err(_) => {
            log("ryuu: Discord session download failed");
            FetchOutcome::Failed
        }
    }
}

/// SteamCMD appinfo row for one app, `None` unless the response says
/// `status == "success"`.
pub fn steamcmd_appinfo(client: &dyn HttpClient, app_id: &str) -> Option<Value> {
    let request =
        HttpRequest::get(format!("https://api.steamcmd.net/v1/info/{app_id}")).timeout_ms(30_000);
    let response = client.send(&request).ok()?;
    if response.status != 200 {
        return None;
    }
    let data = response.json()?;
    if data.get("status").and_then(Value::as_str) != Some("success") {
        return None;
    }
    data.get("data").and_then(|row| row.get(app_id)).cloned()
}

/// trionine depot keys, served from `cache_path` while it is younger than
/// `max_age_secs`, otherwise fetched and cached.
pub fn trionine_depotkeys(
    client: &dyn HttpClient,
    cache_path: &Path,
    max_age_secs: u64,
    now_secs: u64,
) -> DepotKeys {
    if let Some(keys) = load_cached_depotkeys(cache_path, max_age_secs, now_secs) {
        return keys;
    }
    let keys = fetch_trionine_keys(client);
    if !keys.is_empty() {
        let _ = save_cached_depotkeys(cache_path, &keys);
    }
    keys
}

/// Fetches `{depot_id}_{gid}.manifest` from the three keyless mirrors in
/// order and writes the first hit to every target. Returns whether a mirror
/// answered 200 with a non-empty body.
pub fn seed_free_manifest(
    client: &dyn HttpClient,
    depot_id: &str,
    gid: &str,
    app_id: &str,
    targets: &[PathBuf],
) -> bool {
    if targets.is_empty() {
        return false;
    }
    let file = format!("{depot_id}_{gid}.manifest");
    let urls = [
        format!("https://raw.githubusercontent.com/{TRIONINE_MANIFEST_REPO}/main/{file}"),
        format!("https://raw.githubusercontent.com/steamtoolsapp/ManifestHub/{app_id}/{file}"),
        format!("https://raw.githubusercontent.com/steamtools-games/ManifestHub3/{app_id}/{file}"),
    ];
    for url in urls {
        let request = HttpRequest::get(url).timeout_ms(20_000);
        let Ok(response) = client.send(&request) else {
            continue;
        };
        if response.status != 200 || response.body.is_empty() {
            continue;
        }
        for target in targets {
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(target, &response.body);
        }
        return true;
    }
    false
}

/// Seeds every manifest pin in `lua_bytes` that is missing from `depotcache`
/// (or always, when no `depotcache` is given). Returns how many were seeded.
pub fn seed_missing_manifests(
    client: &dyn HttpClient,
    lua_bytes: &[u8],
    app_id: &str,
    depotcache: Option<&Path>,
    staging: Option<&Path>,
) -> usize {
    let Some(cache) = depotcache else {
        return 0;
    };
    if lua_bytes.is_empty() {
        return 0;
    }
    let text = String::from_utf8_lossy(lua_bytes);
    let mut seeded = 0;
    for (depot_id, gid) in parse_manifest_pins(&text) {
        let file = format!("{depot_id}_{gid}.manifest");
        if cache.join(&file).exists() {
            continue;
        }
        let targets = seed_targets(Some(cache), staging, &file);
        if seed_free_manifest(client, &depot_id, &gid, app_id, &targets) {
            seeded += 1;
        }
    }
    seeded
}

/// Free-provider Lua chain: cached Lua (repaired if only manifests are
/// missing) -> trionine client-built Lua -> revobd ZIP -> ManifestHub branch
/// repos -> [`FetchOutcome::NotFound`].
pub fn get_freelua(ctx: &FreeluaContext<'_>, app_id: &str) -> FetchOutcome<PathBuf> {
    let app_id = app_id.trim();
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return FetchOutcome::Failed;
    }
    let lua_path = ctx.dest.join(format!("{app_id}.lua"));
    if std::fs::metadata(&lua_path).is_ok_and(|meta| meta.len() > 0) {
        let (usable, _) = cached_lua_usable(&lua_path, ctx.depotcache);
        if usable {
            return FetchOutcome::Found(lua_path);
        }
        let repair = lua_missing_pins(&lua_path, ctx.depotcache);
        if !repair.is_empty() {
            for (depot_id, gid) in &repair {
                let file = format!("{depot_id}_{gid}.manifest");
                let targets = seed_targets(ctx.depotcache, ctx.staging, &file);
                seed_free_manifest(ctx.client, depot_id, gid, app_id, &targets);
            }
            if lua_missing_pins(&lua_path, ctx.depotcache).is_empty() {
                return FetchOutcome::Found(lua_path);
            }
        }
    }

    // 1) trionine: shared key dump + live steamcmd gids.
    if let Some(info) = steamcmd_appinfo(ctx.client, app_id) {
        let depots = trionine_depot_ids(&info);
        let mut keys = if depots.is_empty() {
            DepotKeys::new()
        } else {
            match ctx.keys_cache_path {
                Some(path) => {
                    trionine_depotkeys(ctx.client, path, TRIONINE_CACHE_MAX_AGE_SECS, ctx.now_secs)
                }
                None => fetch_trionine_keys(ctx.client),
            }
        };
        let missing_depot = |keys: &DepotKeys| {
            !depots.is_empty()
                && depots
                    .iter()
                    .any(|depot| !keys.get(depot).is_some_and(|key| !key.is_empty()))
        };
        if missing_depot(&keys)
            && let Some(local) = ctx.local_keys
        {
            for (depot, key) in local {
                if !keys.get(depot).is_some_and(|key| !key.is_empty()) && !key.is_empty() {
                    keys.insert(depot.clone(), key.clone());
                }
            }
        }
        if missing_depot(&keys)
            && let Some(refresh) = ctx.provider_refresh
        {
            let fresh = refresh();
            for (depot, key) in fresh {
                if !keys.get(&depot).is_some_and(|key| !key.is_empty()) && !key.is_empty() {
                    keys.insert(depot, key);
                }
            }
        }
        if let Some(built) = build_trionine_lua(app_id, &info, &keys) {
            if write_lua(ctx.dest, &lua_path, &built.text).is_err() {
                return FetchOutcome::Failed;
            }
            for (depot_id, gid) in &built.pins {
                let file = format!("{depot_id}_{gid}.manifest");
                let targets = seed_targets(ctx.depotcache, ctx.staging, &file);
                seed_free_manifest(ctx.client, depot_id, gid, app_id, &targets);
            }
            return FetchOutcome::Found(lua_path);
        }
    }

    // 3) revobd: pre-built zip with the lua + real manifests.
    let request =
        HttpRequest::get(format!("https://api.luagen.revobd.club/{app_id}.zip")).timeout_ms(30_000);
    if let Ok(response) = ctx.client.send(&request)
        && response.status == 200
        && !response.body.is_empty()
        && let Ok(Some(text)) = read_lua_from_zip_bytes(&response.body)
    {
        if let Some(cache) = ctx.depotcache {
            let _ = extract_manifests_from_zip_bytes(&response.body, cache, ctx.staging);
        }
        if write_lua(ctx.dest, &lua_path, &text).is_err() {
            return FetchOutcome::Failed;
        }
        return FetchOutcome::Found(lua_path);
    }

    // 4/5) ManifestHub / ManifestHub3: one branch per app id.
    for repo in MH_BRANCH_REPOS {
        let url = format!("https://raw.githubusercontent.com/{repo}/{app_id}/{app_id}.lua");
        let request = HttpRequest::get(url).timeout_ms(20_000);
        let Ok(response) = ctx.client.send(&request) else {
            continue;
        };
        if response.status != 200 {
            continue;
        }
        let text = String::from_utf8_lossy(&response.body);
        if !text.trim_start().starts_with("addappid") {
            continue;
        }
        if write_lua(ctx.dest, &lua_path, &text).is_err() {
            return FetchOutcome::Failed;
        }
        for (depot_id, gid) in parse_manifest_pins(&text) {
            let file = format!("{depot_id}_{gid}.manifest");
            let targets = seed_targets(ctx.depotcache, ctx.staging, &file);
            seed_free_manifest(ctx.client, &depot_id, &gid, app_id, &targets);
        }
        return FetchOutcome::Found(lua_path);
    }

    FetchOutcome::NotFound
}

/// DepotBox direct-lua endpoint; `Found` carries the trimmed Lua text.
pub fn depotbox_direct_lua(
    client: &dyn HttpClient,
    app_id: &str,
    key: &str,
) -> FetchOutcome<String> {
    let request = HttpRequest::get(format!(
        "https://depotbox.org/api/direct-lua?appid={app_id}"
    ))
    .header("X-API-Key", key)
    .timeout_ms(300_000);
    match client.send(&request) {
        Ok(response) => match response.status {
            200 => {
                let text = String::from_utf8_lossy(&response.body).trim().to_string();
                if text.is_empty() || !text.starts_with("--") {
                    FetchOutcome::Failed
                } else {
                    FetchOutcome::Found(text)
                }
            }
            404 => FetchOutcome::NotFound,
            _ => FetchOutcome::Failed,
        },
        Err(_) => FetchOutcome::Failed,
    }
}

/// Depotbox build-details lookup: validated URL, `x-api-key` header, parsed
/// pins.
pub fn build_details(
    client: &dyn HttpClient,
    build_id: &str,
    api_key: &str,
) -> Option<BTreeMap<String, String>> {
    let url = build_details_url(build_id)?;
    let request = HttpRequest::get(url)
        .header("x-api-key", api_key)
        .timeout_ms(120_000);
    let response = client.send(&request).ok()?;
    if response.status != 200 {
        return None;
    }
    let data = response.json()?;
    parse_build_details_pins(&data)
}

/// Resolves the build-details API key: a non-blank `env_override` wins,
/// otherwise the built-in token is reassembled.
pub fn resolve_build_details_key(env_override: Option<&str>) -> String {
    if let Some(value) = env_override {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let part0: Vec<u8> = BD_PART_0
        .iter()
        .enumerate()
        .map(|(index, byte)| byte ^ BD_TONE_A[index % 8])
        .collect();
    let part1: Vec<u8> = BD_PART_1
        .iter()
        .enumerate()
        .map(|(index, byte)| byte ^ BD_TONE_B[index % 8])
        .collect::<Vec<u8>>()
        .into_iter()
        .rev()
        .collect();
    let part2: Vec<u8> = BD_PART_2.iter().map(|byte| byte.wrapping_sub(19)).collect();
    let part3: Vec<u8> = BD_PART_3
        .iter()
        .rev()
        .enumerate()
        .map(|(index, byte)| byte ^ BD_TONE_C[index % 8])
        .collect();
    let part4: Vec<u8> = BD_PART_4.iter().map(|byte| byte.wrapping_add(7)).collect();
    let part5: Vec<u8> = BD_PART_5.iter().rev().copied().collect();
    let part6: Vec<u8> = BD_PART_6
        .iter()
        .enumerate()
        .map(|(index, byte)| byte ^ BD_TONE_D[index % 8])
        .collect();
    let mut token = Vec::new();
    token.extend_from_slice(&part0);
    token.extend_from_slice(&part1);
    token.extend_from_slice(&part2);
    token.extend_from_slice(&part3);
    token.extend_from_slice(&part4);
    token.extend_from_slice(&part5);
    token.extend_from_slice(&part6);
    String::from_utf8_lossy(&token).into_owned()
}

const BD_TONE_A: [u8; 8] = [94, 42, 145, 199, 51, 141, 162, 17];
const BD_TONE_B: [u8; 8] = [167, 78, 212, 25, 124, 240, 109, 8];
const BD_TONE_C: [u8; 8] = [71, 83, 239, 42, 145, 191, 51, 197];
const BD_TONE_D: [u8; 8] = [109, 8, 167, 94, 212, 25, 124, 240];
const BD_PART_0: [u8; 8] = [58, 72, 233, 183, 65, 228, 212, 78];
const BD_PART_1: [u8; 8] = [196, 43, 228, 123, 73, 200, 90, 63];
const BD_PART_2: [u8; 8] = [116, 69, 118, 70, 69, 70, 75, 72];
const BD_PART_3: [u8; 8] = [246, 11, 141, 162, 25, 223, 96, 127];
const BD_PART_4: [u8; 8] = [43, 94, 93, 49, 45, 45, 44, 46];
const BD_PART_5: [u8; 8] = [98, 53, 102, 52, 98, 97, 57, 51];
const BD_PART_6: [u8; 8] = [93, 48, 147, 105, 227, 32, 26, 199];

/// Context for the high-level provider wrappers.
pub struct LuaFetchContext<'a> {
    /// HTTP client used for every request.
    pub client: &'a dyn HttpClient,
    /// Destination folder for `<app_id>.lua`.
    pub dest: &'a Path,
    /// `depotcache` folder for seeded manifests.
    pub depotcache: Option<&'a Path>,
    /// Staging folder that also receives seeded manifests.
    pub staging: Option<&'a Path>,
}

fn is_valid_app_id(app_id: &str) -> bool {
    !app_id.is_empty() && app_id.bytes().all(|byte| byte.is_ascii_digit())
}

fn save_provider_lua(
    ctx: &LuaFetchContext<'_>,
    app_id: &str,
    lua_bytes: &[u8],
    log: &dyn Fn(&str),
    success_label: Option<&str>,
) -> FetchOutcome<PathBuf> {
    let lua_path = ctx.dest.join(format!("{app_id}.lua"));
    if let Some(parent) = lua_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&lua_path, lua_bytes).is_err() {
        return FetchOutcome::Failed;
    }
    seed_missing_manifests(ctx.client, lua_bytes, app_id, ctx.depotcache, ctx.staging);
    if let Some(label) = success_label {
        log(&format!("[OK] {label}: Downloaded Lua for {app_id}"));
    }
    FetchOutcome::Found(lua_path)
}

/// High-level Ryuu fetch: premium tries the new endpoint then the old one,
/// reseller the old then the new; a 404 on the first endpoint is final.
pub fn get_ryuu(
    ctx: &LuaFetchContext<'_>,
    app_id: &str,
    is_premium: bool,
    key: &str,
    branch: Option<&str>,
    file_type: Option<&str>,
    log: &dyn Fn(&str),
) -> FetchOutcome<PathBuf> {
    let app_id = app_id.trim();
    if !is_valid_app_id(app_id) {
        log(&format!("Invalid App ID: '{app_id}'"));
        return FetchOutcome::Failed;
    }
    let branch = branch.unwrap_or("").trim();
    let branch = if branch.is_empty() { "public" } else { branch };
    let file_type = file_type.unwrap_or("").trim().to_lowercase();
    let file_type = if file_type.is_empty() {
        "zip".to_string()
    } else {
        file_type
    };
    let key = key.trim();
    if key.is_empty() {
        return FetchOutcome::Failed;
    }
    let old = || {
        ryuu_download_old(
            ctx.client,
            app_id,
            key,
            &file_type,
            ctx.depotcache,
            ctx.staging,
        )
    };
    let new = || {
        ryuu_download_new(
            ctx.client,
            app_id,
            key,
            branch,
            &file_type,
            ctx.depotcache,
            ctx.staging,
        )
    };
    let result = if is_premium {
        match new() {
            FetchOutcome::Failed => old(),
            other => other,
        }
    } else {
        match old() {
            FetchOutcome::Failed => new(),
            other => other,
        }
    };
    match result {
        FetchOutcome::Found(bytes) => save_provider_lua(ctx, app_id, &bytes, log, Some("Ryuu")),
        FetchOutcome::NotFound => {
            log(&format!(
                "Ryuu: App {app_id} is not available from this source (branch: {branch})."
            ));
            FetchOutcome::NotFound
        }
        FetchOutcome::Failed => {
            log("ryuu: both endpoints failed (Attempt 1/3)");
            FetchOutcome::Failed
        }
    }
}

/// High-level Hubcap fetch: key stats check then zip download.
pub fn get_hubcap(
    ctx: &LuaFetchContext<'_>,
    app_id: &str,
    key: &str,
    log: &dyn Fn(&str),
) -> FetchOutcome<PathBuf> {
    let app_id = app_id.trim();
    if !is_valid_app_id(app_id) {
        log(&format!("Invalid App ID: '{app_id}'"));
        return FetchOutcome::Failed;
    }
    let key = key.trim();
    if key.is_empty() {
        return FetchOutcome::Failed;
    }
    let auth = format!("Bearer {key}");
    let stats_request = HttpRequest::get("https://hubcapmanifest.com/api/v1/user/stats")
        .header("Authorization", auth.clone())
        .timeout_ms(15_000);
    let stats_response = match ctx.client.send(&stats_request) {
        Ok(response) => response,
        Err(err) => {
            log(&format!(
                "\nNetwork error connecting to Hubcap Manifest: {err}"
            ));
            return FetchOutcome::Failed;
        }
    };
    if stats_response.status == 401 {
        log("\nHubcap API key is invalid or expired.");
        return FetchOutcome::Failed;
    }
    if stats_response.status != 200 {
        let detail = stats_response
            .json()
            .and_then(|data| {
                data.get("detail")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        if !detail.is_empty() {
            log(&format!("\nHubcap error: {detail}"));
            let lower = detail.to_lowercase();
            if lower.contains("discord") {
                log(
                    "You must be a member of the Hubcap Discord server to use this API.\nJoin at: https://discord.gg/hubcap — then re-authenticate to get a valid key.",
                );
            } else if lower.contains("state") {
                log(
                    "OAuth state error — your authentication session expired or was already used.\nGo to https://hubcapmanifest.com and log in again to get a fresh API key.",
                );
            }
        } else {
            log(&format!(
                "\nHubcap Manifest API returned HTTP {}.",
                stats_response.status
            ));
        }
        return FetchOutcome::Failed;
    }
    let Some(stats) = stats_response.json() else {
        return FetchOutcome::Failed;
    };
    let usage = stats.get("daily_usage").cloned().unwrap_or(Value::Null);
    let limit = stats.get("daily_limit").cloned().unwrap_or(Value::Null);
    let can_request = match stats.get("can_make_requests") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        _ => false,
    };
    if !can_request {
        let display = |value: &Value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        log(&format!(
            "Daily limit exceeded! You used {}/{}",
            display(&usage),
            display(&limit)
        ));
        return FetchOutcome::Failed;
    }
    let manifest_request = HttpRequest::get(format!(
        "https://hubcapmanifest.com/api/v1/manifest/{app_id}"
    ))
    .header("Authorization", auth)
    .timeout_ms(120_000);
    let Ok(response) = ctx.client.send(&manifest_request) else {
        return FetchOutcome::Failed;
    };
    if !response.is_success() {
        return FetchOutcome::Failed;
    }
    match read_lua_from_zip_bytes(&response.body) {
        Ok(Some(text)) => save_provider_lua(ctx, app_id, text.as_bytes(), log, None),
        _ => {
            let decoded = String::from_utf8_lossy(&response.body).into_owned();
            let stripped = decoded.trim_start().to_lowercase();
            let looks_html = stripped.starts_with("<!doctype") || stripped.starts_with("<html");
            if looks_html {
                let lower = decoded.to_lowercase();
                if lower.contains("page not found") || lower.contains("page-not-found") {
                    log(&format!(
                        "Hubcap: app {app_id} is not in the Hubcap database. Try Ryuu or Free Providers for this game."
                    ));
                    return FetchOutcome::NotFound;
                }
                log(
                    "Hubcap returned an HTML page instead of a Lua zip (rate limit, Cloudflare challenge, or service down). Try again in a minute or pick a different provider.",
                );
            }
            FetchOutcome::Failed
        }
    }
}

/// High-level DepotBox fetch with status-specific logging.
pub fn get_depotbox(
    ctx: &LuaFetchContext<'_>,
    app_id: &str,
    key: &str,
    log: &dyn Fn(&str),
) -> FetchOutcome<PathBuf> {
    let app_id = app_id.trim();
    let key = key.trim();
    if !is_valid_app_id(app_id) || key.is_empty() {
        return FetchOutcome::Failed;
    }
    let request = HttpRequest::get(format!(
        "https://depotbox.org/api/direct-lua?appid={app_id}"
    ))
    .header("X-API-Key", key)
    .timeout_ms(300_000);
    let response = match ctx.client.send(&request) {
        Ok(response) => response,
        Err(err) => {
            log(&format!("DepotBox: Error — {err}"));
            return FetchOutcome::Failed;
        }
    };
    let body_text = String::from_utf8_lossy(&response.body).into_owned();
    let preview = |limit: usize| body_text.chars().take(limit).collect::<String>();
    match response.status {
        401 => {
            log("DepotBox: Invalid API key.");
            FetchOutcome::Failed
        }
        403 => {
            log(&format!("DepotBox: {}", preview(300)));
            FetchOutcome::Failed
        }
        404 => {
            log(&format!(
                "DepotBox: No depot keys for App {app_id}. Try another provider."
            ));
            FetchOutcome::NotFound
        }
        429 => {
            log(&format!("DepotBox: Rate limit exceeded. {}", preview(200)));
            FetchOutcome::Failed
        }
        200 => {
            let lua_text = body_text.trim();
            if lua_text.is_empty() || !lua_text.starts_with("--") {
                log("DepotBox: Response doesn't look like a valid .lua file.");
                return FetchOutcome::Failed;
            }
            save_provider_lua(ctx, app_id, lua_text.as_bytes(), log, Some("DepotBox"))
        }
        status => {
            log(&format!("DepotBox: HTTP {status} — {}", preview(300)));
            FetchOutcome::Failed
        }
    }
}

fn encode_url(base: &str, params: &[(&str, &str)]) -> String {
    if params.is_empty() {
        return base.to_string();
    }
    match url::Url::parse_with_params(base, params) {
        Ok(url) => url.to_string(),
        Err(_) => base.to_string(),
    }
}

fn extract_lua(
    response: HttpResponse,
    file_type: &str,
    depotcache: Option<&Path>,
    staging: Option<&Path>,
) -> FetchOutcome<Vec<u8>> {
    if file_type == "lua" {
        return FetchOutcome::Found(response.body);
    }
    match read_lua_from_zip_bytes(&response.body) {
        Ok(Some(text)) => {
            if let Some(cache) = depotcache {
                let _ = extract_manifests_from_zip_bytes(&response.body, cache, staging);
            }
            FetchOutcome::Found(text.into_bytes())
        }
        _ => FetchOutcome::Failed,
    }
}

fn fetch_trionine_keys(client: &dyn HttpClient) -> DepotKeys {
    let request = HttpRequest::get(TRIONINE_KEYS_URL).timeout_ms(60_000);
    let Ok(response) = client.send(&request) else {
        return DepotKeys::new();
    };
    if response.status != 200 {
        return DepotKeys::new();
    }
    let text = String::from_utf8_lossy(&response.body);
    parse_depotkeys_json(&text)
}

fn seed_targets(depotcache: Option<&Path>, staging: Option<&Path>, file: &str) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    if let Some(cache) = depotcache {
        targets.push(cache.join(file));
    }
    if let Some(staging) = staging {
        targets.push(staging.join(file));
    }
    targets
}

fn write_lua(dest: &Path, lua_path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dest)?;
    std::fs::write(lua_path, text)
}
