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

//! Manifest GID resolution strategies over Steam appinfo payloads.
//!
//! Port of `sff/manifest/id_resolver.py`. Strategies run in the predecessor's
//! order: Steam appinfo (`manifests.public.gid`), shared depot via
//! `depotfromapp`, DLC appinfo (`extended.listofdlc`), then manual entry.
//! Network access is hidden behind [`AppInfoProvider`] so tests run offline.
//! An empty `manifest_id` means "skip this depot" (manual strategy skipped,
//! base app with a key, or GUI mode without prompting).

use std::collections::HashMap;

use serde_json::Value;

/// Source of Steam appinfo payloads.
pub trait AppInfoProvider {
    /// Batch lookup keyed by app id.
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value>;
    /// Single app lookup.
    fn app_info(&self, app_id: u64) -> Option<Value>;
}

/// Resolution inputs for one app.
pub struct ManifestContext<'a> {
    /// Base app id.
    pub app_id: u64,
    /// Appinfo payload of the base app.
    pub app_data: &'a Value,
    /// Provider used for shared-depot and DLC lookups.
    pub provider: &'a dyn AppInfoProvider,
    /// Whether the user asked for automatic resolution.
    pub auto: bool,
    /// Manual prompt callback; `None` disables prompting (GUI mode).
    pub prompt: Option<&'a dyn Fn(u64) -> String>,
}

/// Resolved manifest id and the strategy that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedManifest {
    /// Manifest GID, or `""` to skip the depot.
    pub manifest_id: String,
    /// Human-readable strategy name.
    pub strategy: &'static str,
}

/// Resolves the manifest GID for `depot_id` using all strategies in order.
pub fn resolve_manifest_id(ctx: &ManifestContext<'_>, depot_id: u64) -> ResolvedManifest {
    resolve_manifest_id_with(ctx, depot_id, None)
}

/// Like [`resolve_manifest_id`] with an optional local-file lookup that runs
/// between the DLC and manual strategies, matching the predecessor's
/// `LocalManifestStrategy` slot.
pub fn resolve_manifest_id_with(
    ctx: &ManifestContext<'_>,
    depot_id: u64,
    local_lookup: Option<&dyn Fn(u64) -> Option<String>>,
) -> ResolvedManifest {
    if let Some(manifest_id) = public_gid(ctx.app_data, depot_id) {
        return ResolvedManifest {
            manifest_id,
            strategy: "Steam appinfo",
        };
    }
    if let Some(manifest_id) = shared_depot_gid(ctx, depot_id) {
        return ResolvedManifest {
            manifest_id,
            strategy: "Shared app depot",
        };
    }
    if let Some(manifest_id) = dlc_gid(ctx, depot_id) {
        return ResolvedManifest {
            manifest_id,
            strategy: "DLC depot appinfo",
        };
    }
    if let Some(lookup) = local_lookup
        && let Some(manifest_id) = lookup(depot_id)
    {
        return ResolvedManifest {
            manifest_id,
            strategy: "Local manifest file",
        };
    }
    ResolvedManifest {
        manifest_id: manual_gid(ctx, depot_id).unwrap_or_default(),
        strategy: "Typed manifest GID",
    }
}

/// Parses `extended.listofdlc` into DLC app ids, skipping empty or
/// non-numeric entries.
pub fn dlc_ids(app_data: &Value) -> Vec<u64> {
    app_data
        .get("extended")
        .and_then(|extended| extended.get("listofdlc"))
        .and_then(Value::as_str)
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .filter_map(|part| part.parse::<u64>().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn public_gid(app_data: &Value, depot_id: u64) -> Option<String> {
    let public = app_data
        .get("depots")?
        .get(depot_id.to_string())?
        .get("manifests")?
        .get("public")?;
    gid_from_public(public)
}

pub(crate) fn gid_from_public(public: &Value) -> Option<String> {
    match public.get("gid") {
        Some(gid) => gid_string(gid),
        None => gid_string(public),
    }
}

fn gid_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn shared_depot_gid(ctx: &ManifestContext<'_>, depot_id: u64) -> Option<String> {
    let target = ctx
        .app_data
        .get("depots")?
        .get(depot_id.to_string())?
        .get("depotfromapp")?;
    let target_id = match target {
        Value::String(text) => text.parse::<u64>().ok()?,
        Value::Number(number) => number.as_u64()?,
        _ => return None,
    };
    let target_data = ctx.provider.app_info(target_id)?;
    public_gid(&target_data, depot_id)
}

fn dlc_gid(ctx: &ManifestContext<'_>, depot_id: u64) -> Option<String> {
    let ids = dlc_ids(ctx.app_data);
    if ids.is_empty() {
        return None;
    }
    let dlc_data = ctx.provider.apps_info(&ids);
    for id in ids {
        let Some(payload) = dlc_data.get(&id) else {
            continue;
        };
        let Some(public) = payload
            .get("depots")
            .and_then(|depots| depots.get(depot_id.to_string()))
            .and_then(|depot| depot.get("manifests"))
            .and_then(|manifests| manifests.get("public"))
        else {
            continue;
        };
        if let Some(gid) = gid_from_public(public) {
            return Some(gid);
        }
    }
    None
}

fn manual_gid(ctx: &ManifestContext<'_>, depot_id: u64) -> Option<String> {
    if depot_id == ctx.app_id {
        return Some(String::new());
    }
    let Some(prompt) = ctx.prompt else {
        return Some(String::new());
    };
    Some(prompt(depot_id))
}
