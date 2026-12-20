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

//! Integration tests for the Steam Workshop collection fetch (port of
//! `sff/manifest/collections.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::FakeHttp;
use serde_json::json;
use sff_core::collections::{
    GET_COLLECTION_DETAILS_URL, get_collection_children, parse_collection_children,
};
use sff_core::http::HttpMethod;

#[test]
fn parse_collection_children_keeps_numeric_ids() {
    let data = json!({
        "response": {
            "collectiondetails": [{
                "children": [
                    { "publishedfileid": "123" },
                    { "publishedfileid": 456 },
                    { "publishedfileid": "abc" },
                    { "publishedfileid": null },
                    { "filetype": 0 }
                ]
            }]
        }
    });
    assert_eq!(parse_collection_children(&data), vec![123, 456]);
}

#[test]
fn parse_collection_children_handles_missing_shapes() {
    assert!(parse_collection_children(&json!({})).is_empty());
    assert!(parse_collection_children(&json!({ "response": {} })).is_empty());
    assert!(
        parse_collection_children(&json!({ "response": { "collectiondetails": [] } })).is_empty()
    );
    assert!(
        parse_collection_children(
            &json!({ "response": { "collectiondetails": [{ "children": [] }] } })
        )
        .is_empty()
    );
    assert!(
        parse_collection_children(&json!({ "response": { "collectiondetails": ["nope"] } }))
            .is_empty()
    );
}

#[test]
fn get_collection_children_posts_form_and_returns_ids() {
    let body = json!({
        "response": { "collectiondetails": [{ "children": [{ "publishedfileid": "900" }] }] }
    });
    let fake = FakeHttp::new().route(
        GET_COLLECTION_DETAILS_URL,
        200,
        serde_json::to_vec(&body).unwrap(),
    );
    let ids = get_collection_children(&fake, 555, "WEBAPI", 15_000);
    assert_eq!(ids, vec![900]);
    let request = &fake.requests()[0];
    assert_eq!(request.method, HttpMethod::Post);
    assert_eq!(request.timeout_ms, Some(15_000));
    assert_eq!(
        request.form,
        vec![
            ("key".to_string(), "WEBAPI".to_string()),
            ("collectioncount".to_string(), "1".to_string()),
            ("publishedfileids[0]".to_string(), "555".to_string())
        ]
    );
}

#[test]
fn get_collection_children_handles_errors_and_blank_key() {
    let blank = FakeHttp::new();
    assert!(get_collection_children(&blank, 555, "", 15_000).is_empty());
    assert_eq!(blank.request_count(), 0);

    let failing = FakeHttp::new().route(GET_COLLECTION_DETAILS_URL, 500, b"oops".to_vec());
    assert!(get_collection_children(&failing, 555, "KEY", 15_000).is_empty());

    let garbage = FakeHttp::new().route(GET_COLLECTION_DETAILS_URL, 200, b"<html>".to_vec());
    assert!(get_collection_children(&garbage, 555, "KEY", 15_000).is_empty());
}
