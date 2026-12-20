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

//! Integration tests for the depotbox build-details parsing helpers (port of
//! `fetch_build_details` in `sff/lua/endpoints.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use serde_json::json;
use sff_core::build_details::{build_details_url, parse_build_details_pins};

#[test]
fn build_details_url_validates_the_build_id() {
    assert_eq!(
        build_details_url(" 730 ").as_deref(),
        Some("https://depotbox.org/api/depotboxtool/v1/build-details?build_id=730")
    );
    assert_eq!(
        build_details_url("123456789012").as_deref().map(|_| "ok"),
        Some("ok")
    );
    assert!(build_details_url("0").is_none());
    assert!(build_details_url("abc").is_none());
    assert!(build_details_url("1234567890123").is_none());
    assert!(build_details_url("").is_none());
}

#[test]
fn parse_build_details_keeps_only_valid_pins() {
    let data = json!({
        "success": true,
        "depots": [
            { "depot_id": 731, "manifest_id": "111" },
            { "depot_id": "732", "manifest_id": 222 },
            { "depot_id": "x", "manifest_id": "1" },
            { "depot_id": "1234567890123", "manifest_id": "1" },
            { "depot_id": "1", "manifest_id": "12345678901234567890123" },
            "not a dict"
        ]
    });
    let pins = parse_build_details_pins(&data).unwrap();
    assert_eq!(
        pins,
        BTreeMap::from([
            ("731".to_string(), "111".to_string()),
            ("732".to_string(), "222".to_string())
        ])
    );
}

#[test]
fn parse_build_details_requires_success_and_a_list_of_pins() {
    assert!(parse_build_details_pins(&json!({ "success": false, "depots": [] })).is_none());
    assert!(parse_build_details_pins(&json!({ "success": true })).is_none());
    assert!(parse_build_details_pins(&json!({ "success": true, "depots": [] })).is_none());
    assert!(parse_build_details_pins(&json!({ "success": true, "depots": {} })).is_none());
    assert!(parse_build_details_pins(&json!([])).is_none());
}
