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

//! ManifestHub API key cache helpers (24 h validity).
//!
//! Port of `sff/manifest/manifesthub_key.py` without the browser opener and
//! text prompt: callers resolve the outcome, show the prompt, then store
//! [`accept_pasted_key`]'s result. Expiry timestamps are whole unix seconds
//! here (Python stored `str(time.time() + 86400)` floats; both parse the same
//! in [`key_is_valid`]).

/// Key generator / renewal page shown when the cached key is missing or
/// expired.
pub const KEY_URL: &str = "https://manifesthub2.filegear-sg.me";

/// Key validity window in seconds (24 hours).
pub const EXPIRY_SECONDS: u64 = 86_400;

/// Outcome of checking the cached ManifestHub key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyResolution {
    /// Cached key is still valid.
    Valid(String),
    /// No valid key and the user already skipped the prompt this session.
    Skipped,
    /// The caller must prompt for a key; `had_key` tells whether an expired
    /// key is on disk.
    NeedPrompt {
        /// True when a (stale) key was previously saved.
        had_key: bool,
    },
}

/// True when a key is present and its stored expiry parses as a number later
/// than `now_secs`.
pub fn key_is_valid(key: Option<&str>, expiry: Option<&str>, now_secs: u64) -> bool {
    let Some(key) = key else {
        return false;
    };
    if key.is_empty() {
        return false;
    }
    let Some(expiry) = expiry else {
        return false;
    };
    match expiry.trim().parse::<f64>() {
        Ok(value) if value.is_finite() => (now_secs as f64) < value,
        _ => false,
    }
}

/// Expiry value saved alongside a freshly pasted key.
pub fn expiry_timestamp(now_secs: u64) -> String {
    (now_secs + EXPIRY_SECONDS).to_string()
}

/// Resolves the cached key state into an action for the caller.
pub fn resolve_key(
    key: Option<&str>,
    expiry: Option<&str>,
    skipped_this_session: bool,
    now_secs: u64,
) -> KeyResolution {
    if key_is_valid(key, expiry, now_secs)
        && let Some(valid) = key
    {
        return KeyResolution::Valid(valid.to_string());
    }
    if skipped_this_session {
        return KeyResolution::Skipped;
    }
    KeyResolution::NeedPrompt {
        had_key: key.is_some(),
    }
}

/// Trims a pasted key; blank answers return `None`, otherwise the saved
/// `(key, expiry)` pair.
pub fn accept_pasted_key(pasted: &str, now_secs: u64) -> Option<(String, String)> {
    let trimmed = pasted.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some((trimmed.to_string(), expiry_timestamp(now_secs)))
}
