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

//! Integration tests for the ManifestHub key cache helpers (port of
//! `sff/manifest/manifesthub_key.py` without the browser/prompt flow).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sff_core::manifesthub_key::{
    KEY_URL, KeyResolution, accept_pasted_key, expiry_timestamp, key_is_valid, resolve_key,
};

#[test]
fn key_is_valid_requires_key_and_a_future_parsable_expiry() {
    assert!(key_is_valid(Some("k"), Some("200"), 150));
    assert!(key_is_valid(Some("k"), Some("150.5"), 150));
    assert!(!key_is_valid(None, Some("200"), 150));
    assert!(!key_is_valid(Some(""), Some("200"), 150));
    assert!(!key_is_valid(Some("k"), None, 150));
    assert!(!key_is_valid(Some("k"), Some("nope"), 150));
    assert!(!key_is_valid(Some("k"), Some("150"), 150));
    assert!(!key_is_valid(Some("k"), Some("100"), 150));
}

#[test]
fn resolve_key_reports_valid_prompt_or_skipped() {
    assert_eq!(
        resolve_key(Some("live"), Some("200"), false, 150),
        KeyResolution::Valid("live".to_string())
    );
    assert_eq!(
        resolve_key(Some("expired"), Some("100"), true, 150),
        KeyResolution::Skipped
    );
    assert_eq!(
        resolve_key(None, None, false, 150),
        KeyResolution::NeedPrompt { had_key: false }
    );
    assert_eq!(
        resolve_key(Some("expired"), Some("100"), false, 150),
        KeyResolution::NeedPrompt { had_key: true }
    );
    assert_eq!(
        resolve_key(Some("no-expiry"), None, false, 150),
        KeyResolution::NeedPrompt { had_key: true }
    );
}

#[test]
fn accept_pasted_key_trims_and_computes_expiry() {
    assert_eq!(
        accept_pasted_key("  pasted-key  ", 1_000),
        Some(("pasted-key".to_string(), expiry_timestamp(1_000)))
    );
    assert_eq!(expiry_timestamp(1_000), "87400");
    assert!(key_is_valid(
        Some("pasted-key"),
        Some(&expiry_timestamp(1_000)),
        1_000 + 86_399
    ));
    assert_eq!(accept_pasted_key("   ", 1_000), None);
    assert_eq!(accept_pasted_key("", 1_000), None);
    assert!(KEY_URL.starts_with("https://"));
}
