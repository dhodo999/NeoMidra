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

//! Steam Workshop collection fetching via the Web API.
//!
//! Port of `sff/manifest/collections.py`: every failure path returns an empty
//! list, like the predecessor's warning-and-return behaviour.

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest};

/// `ISteamRemoteStorage/GetCollectionDetails` endpoint.
pub const GET_COLLECTION_DETAILS_URL: &str =
    "https://api.steampowered.com/ISteamRemoteStorage/GetCollectionDetails/v0001/";

/// Extracts the published file ids from a `GetCollectionDetails` payload.
pub fn parse_collection_children(data: &Value) -> Vec<u64> {
    let Some(details) = data
        .get("response")
        .and_then(|response| response.get("collectiondetails"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let Some(first) = details.first().and_then(Value::as_object) else {
        return Vec::new();
    };
    let Some(children) = first.get("children").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for child in children {
        let Some(pid) = child.get("publishedfileid") else {
            continue;
        };
        let parsed = match pid {
            Value::String(text) => text.parse::<u64>().ok(),
            Value::Number(number) => number.as_u64(),
            _ => None,
        };
        if let Some(id) = parsed {
            result.push(id);
        }
    }
    result
}

/// Fetches the published file ids of a collection. Returns an empty list when
/// the key is blank, the request fails or the response is unexpected.
pub fn get_collection_children(
    client: &dyn HttpClient,
    collection_id: u64,
    api_key: &str,
    timeout_ms: u64,
) -> Vec<u64> {
    if api_key.is_empty() {
        return Vec::new();
    }
    let form = vec![
        ("key".to_string(), api_key.to_string()),
        ("collectioncount".to_string(), "1".to_string()),
        ("publishedfileids[0]".to_string(), collection_id.to_string()),
    ];
    let request = HttpRequest::post_form(GET_COLLECTION_DETAILS_URL, form).timeout_ms(timeout_ms);
    let Ok(response) = client.send(&request) else {
        return Vec::new();
    };
    if response.status >= 400 {
        return Vec::new();
    }
    let Some(data) = response.json() else {
        return Vec::new();
    };
    parse_collection_children(&data)
}
