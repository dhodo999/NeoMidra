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

//! Tests for the updater and integrity verifier (`sff/updater.py`,
//! `sff/core/integrity.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir};
use serde_json::json;
use sff_core::integrity::{
    compute_checksum, handle_verification_failure, verify_checksum, verify_file_size,
    verify_manifest_full, verify_manifest_magic, verify_manifest_parseable,
};
use sff_core::updater::{
    LATEST_URL, RELEASES_URL, fetch_release_notes, get_latest_stable, is_newer_version,
    parse_version, release_notes_url, update_available,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn version_parsing_and_comparison() {
    assert_eq!(parse_version("v4.5.0"), vec![4, 5, 0]);
    assert_eq!(parse_version("V6.10.1"), vec![6, 10, 1]);
    assert_eq!(parse_version(" 1.2-rc3 "), vec![1, 2]);
    assert_eq!(parse_version("abc"), Vec::<u64>::new());
    assert!(is_newer_version("v4.5.1", "4.5.0"));
    assert!(!is_newer_version("v4.5.0", "4.5"));
    assert!(!is_newer_version("v4.4.9", "4.5.0"));
    assert!(is_newer_version("5.0", "4.99.99"));
    assert!(!is_newer_version("v4.5.0", "4.5.0"));
}

#[test]
fn latest_stable_listing_and_updates() {
    let http = FakeHttp::new().route(
        LATEST_URL,
        200,
        json!({"tag_name": "v6.11.0", "body": "notes"}).to_string(),
    );
    let release = get_latest_stable(&http).unwrap();
    assert_eq!(release["tag_name"], "v6.11.0");
    assert!(http.requests().iter().all(|request| {
        request
            .headers
            .iter()
            .any(|(k, v)| k == "User-Agent" && v == "SteaMidra-Updater")
    }));
    let (available, found) = update_available(&http, "6.10.1");
    assert!(available);
    assert_eq!(found.unwrap()["tag_name"], "v6.11.0");
    let (available, found) = update_available(&http, "6.11.0");
    assert!(!available);
    assert!(found.is_some());

    // /releases/latest fails -> fall back to list, skipping draft/prerelease.
    let http_list = FakeHttp::new().route(LATEST_URL, 404, "not found").route(
        RELEASES_URL,
        200,
        json!([
            {"tag_name": "v9.0", "draft": true},
            {"tag_name": "v8.0", "prerelease": true},
            {"tag_name": "v7.0", "draft": false, "prerelease": false}
        ])
        .to_string(),
    );
    let release = get_latest_stable(&http_list).unwrap();
    assert_eq!(release["tag_name"], "v7.0");

    let http_empty = FakeHttp::new().route(LATEST_URL, 500, "err").route(
        RELEASES_URL,
        200,
        json!([{"tag_name": "v1", "draft": true}]).to_string(),
    );
    assert!(get_latest_stable(&http_empty).is_none());
    assert_eq!(update_available(&http_empty, "1.0"), (false, None));
}

#[test]
fn release_notes_fetch() {
    let url = release_notes_url("v6.11.0");
    assert_eq!(
        url,
        "https://api.github.com/repos/drappula/SFF/releases/tags/v6.11.0"
    );
    let http = FakeHttp::new().route(&url, 200, json!({"body": "## Notes"}).to_string());
    assert_eq!(fetch_release_notes(&http, "v6.11.0"), "## Notes");
    assert_eq!(fetch_release_notes(&http, ""), "");
    let http_non_dict = FakeHttp::new().route(&url, 200, "[]");
    assert_eq!(fetch_release_notes(&http_non_dict, "v6.11.0"), "");
    let http_bad_body = FakeHttp::new().route(&url, 200, json!({"body": 5}).to_string());
    assert_eq!(fetch_release_notes(&http_bad_body, "v6.11.0"), "");
    let http_err = FakeHttp::new();
    assert_eq!(fetch_release_notes(&http_err, "v6.11.0"), "");
}

#[test]
fn integrity_checks_and_checksums() {
    let tmp = TempDir::new("integrity");
    let manifest = tmp.path().join("730_1.manifest");
    let mut bytes = vec![0x27, 0x44, 0x56, 0x01];
    bytes.extend_from_slice(&[7u8; 40]);
    write_file(&manifest, &bytes);

    assert!(verify_file_size(&manifest, None));
    assert!(verify_file_size(&manifest, Some(44)));
    assert!(!verify_file_size(&manifest, Some(45)));
    assert!(verify_manifest_magic(&manifest));
    assert!(verify_manifest_parseable(&manifest));

    let bad_magic = tmp.path().join("bad.manifest");
    write_file(&bad_magic, &[0u8; 44]);
    assert!(!verify_manifest_magic(&bad_magic));
    assert!(!verify_manifest_parseable(&bad_magic));

    let too_small = tmp.path().join("small.manifest");
    write_file(&too_small, &[0x27, 0x44, 0x56, 0x01, 1, 2, 3]);
    assert!(verify_manifest_magic(&too_small));
    assert!(!verify_manifest_parseable(&too_small));

    let text = tmp.path().join("abc.txt");
    write_file(&text, b"abc");
    assert_eq!(
        compute_checksum(&text, "sha256").unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        compute_checksum(&text, "sha1").unwrap(),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(
        compute_checksum(&text, "md5").unwrap(),
        "900150983cd24fb0d6963f7d28e17f72"
    );
    assert_eq!(compute_checksum(&text, "nope"), None);
    assert!(compute_checksum(&tmp.path().join("missing"), "sha256").is_none());
    assert!(verify_checksum(
        &text,
        "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD",
        "sha256"
    ));
    assert!(!verify_checksum(&text, "00", "sha256"));

    let (ok, message) = verify_manifest_full(&manifest, Some(44), None);
    assert!(ok);
    assert_eq!(message, "Verification successful");
    assert_eq!(
        verify_manifest_full(&tmp.path().join("missing"), None, None),
        (
            false,
            format!("File not found: {}", tmp.path().join("missing").display())
        )
    );
    assert_eq!(
        verify_manifest_full(&manifest, Some(1), None),
        (false, "File size mismatch".to_string())
    );
    assert_eq!(
        verify_manifest_full(&bad_magic, None, None),
        (false, "Invalid manifest magic bytes".to_string())
    );
    assert_eq!(
        verify_manifest_full(&too_small, None, None),
        (false, "Manifest file is corrupted or invalid".to_string())
    );
    assert_eq!(
        verify_manifest_full(&manifest, None, Some("deadbeef")),
        (false, "Checksum mismatch".to_string())
    );
    let sha = compute_checksum(&manifest, "sha256").unwrap();
    assert_eq!(
        verify_manifest_full(&manifest, Some(44), Some(sha.as_str())),
        (true, "Verification successful".to_string())
    );

    assert!(handle_verification_failure(&bad_magic, true));
    assert!(!bad_magic.exists());
    let keep = tmp.path().join("keep.bin");
    write_file(&keep, b"x");
    assert!(!handle_verification_failure(&keep, false));
    assert!(keep.exists());
}
