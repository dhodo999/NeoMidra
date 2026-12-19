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

//! DLC classification and depotless-DLC appid enrichment.
//!
//! Port of `ParsedDLC` + `DLCTypes` (`sff/network/steam_client.py`,
//! `sff/core/structs.py`) and `_compute_depotless_set` / `append_depotless_dlcs`
//! (`sff/lua/dlc_appid_enricher.py`). The predecessor `enter_path` returns `{}`
//! for missing keys; here a missing or non-string `name` becomes `""` and a
//! missing `releasestate` becomes `""` (which classifies as unreleased).
//! `dlcappid` matching stays string-only, like Python's `str(depot_id) in ...`.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use crate::lua_text::{append_depotless_lines, existing_addappid_ids, missing_depotless_ids};
use crate::resolve::AppInfoProvider;

/// Classification of a DLC entry, matching `DLCTypes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DlcType {
    /// DLC ships its own depot (`DOWNLOAD REQUIRED`).
    Depot,
    /// DLC has no depot of its own (`PRE-INSTALLED`).
    NotDepot,
    /// DLC is not released yet.
    Unreleased,
}

/// Parsed DLC appinfo row, matching `ParsedDLC`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDlc {
    /// DLC app id.
    pub id: u64,
    /// `common.name`, empty when missing.
    pub name: String,
    /// `common.releasestate`, empty when missing.
    pub release_state: String,
    /// Classification derived from the release state and depots.
    pub kind: DlcType,
    /// True when the DLC was in the locally installed app list.
    pub in_applist: bool,
}

impl ParsedDlc {
    /// Classifies one DLC row against its parent app's appinfo.
    pub fn parse(
        depot_id: u64,
        dlc_data: &Value,
        parent_data: &Value,
        local_ids: &[u64],
    ) -> ParsedDlc {
        let common = dlc_data.get("common");
        let name = common
            .and_then(|value| value.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let release_state = common
            .and_then(|value| value.get("releasestate"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let has_depots = is_truthy(dlc_data.get("depots"));
        let parent_dlcappid = format!("{depot_id}");
        let parent_claims = parent_data
            .get("depots")
            .and_then(Value::as_object)
            .is_some_and(|depots| {
                depots.values().any(|depot| {
                    depot.get("dlcappid").and_then(Value::as_str) == Some(parent_dlcappid.as_str())
                })
            });
        let kind = if release_state == "released" {
            if has_depots || parent_claims {
                DlcType::Depot
            } else {
                DlcType::NotDepot
            }
        } else {
            DlcType::Unreleased
        };
        ParsedDlc {
            id: depot_id,
            name,
            release_state,
            kind,
            in_applist: local_ids.contains(&depot_id),
        }
    }
}

fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
    }
}

/// DLC ids listed under a parent's `extended.listofdlc` that classify as
/// [`DlcType::NotDepot`]. Empty on any missing or malformed input.
pub fn compute_depotless_set(provider: &dyn AppInfoProvider, parent_id: u64) -> BTreeSet<u64> {
    let Some(parent_info) = provider.app_info(parent_id) else {
        return BTreeSet::new();
    };
    let list = parent_info
        .get("extended")
        .and_then(|extended| extended.get("listofdlc"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let dlc_ids: Vec<u64> = list
        .split(',')
        .map(str::trim)
        .filter(|token| token.bytes().all(|byte| byte.is_ascii_digit()) && !token.is_empty())
        .filter_map(|token| token.parse::<u64>().ok())
        .collect();
    if dlc_ids.is_empty() {
        return BTreeSet::new();
    }
    let dlc_infos = provider.apps_info(&dlc_ids);
    let mut depotless = BTreeSet::new();
    for dlc_id in dlc_ids {
        let Some(data) = dlc_infos.get(&dlc_id) else {
            continue;
        };
        let dlc = ParsedDlc::parse(dlc_id, data, &parent_info, &[]);
        if dlc.kind == DlcType::NotDepot {
            depotless.insert(dlc_id);
        }
    }
    depotless
}

fn parent_dlc_ids(parent_info: &Value) -> Vec<u64> {
    parent_info
        .get("extended")
        .and_then(|extended| extended.get("listofdlc"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|token| !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit()))
        .filter_map(|token| token.parse::<u64>().ok())
        .collect()
}

/// Classifies every DLC listed by `parent_id` in parent order, skipping DLCs
/// without appinfo. `local_ids` marks entries already present locally.
pub fn classify_dlcs(
    provider: &dyn AppInfoProvider,
    parent_id: u64,
    local_ids: &[u64],
) -> Vec<ParsedDlc> {
    let Some(parent_info) = provider.app_info(parent_id) else {
        return Vec::new();
    };
    let dlc_ids = parent_dlc_ids(&parent_info);
    if dlc_ids.is_empty() {
        return Vec::new();
    }
    let dlc_infos = provider.apps_info(&dlc_ids);
    let mut dlcs = Vec::with_capacity(dlc_ids.len());
    for dlc_id in dlc_ids {
        if let Some(data) = dlc_infos.get(&dlc_id) {
            dlcs.push(ParsedDlc::parse(dlc_id, data, &parent_info, local_ids));
        }
    }
    dlcs
}

/// Best-effort append of `addappid(<dlc>)` lines for depotless DLCs missing
/// from a saved Lua. Returns the number of appended lines, `0` on any failure.
pub fn append_depotless_dlcs(
    lua_path: &Path,
    parent_id: u64,
    provider: &dyn AppInfoProvider,
) -> usize {
    if !lua_path.exists() {
        return 0;
    }
    let depotless = compute_depotless_set(provider, parent_id);
    if depotless.is_empty() {
        return 0;
    }
    let Ok(bytes) = std::fs::read(lua_path) else {
        return 0;
    };
    let text = String::from_utf8_lossy(&bytes);
    let existing = existing_addappid_ids(&text);
    let depotless: Vec<u64> = depotless.into_iter().collect();
    let missing = missing_depotless_ids(&depotless, &existing, parent_id);
    if missing.is_empty() {
        return 0;
    }
    append_depotless_lines(lua_path, &missing).unwrap_or(0)
}
