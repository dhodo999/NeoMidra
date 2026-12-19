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

//! `midra://` URI parsing and registration data.
//!
//! Port of `sff/uri_handler.py`. Registry writes stay with the CLI/OS layer;
//! this module produces the values to write.

/// Protocol scheme name.
pub const PROTOCOL_NAME: &str = "midra";

/// Human-readable protocol description.
pub const PROTOCOL_DESCRIPTION: &str = "SteaMidra Protocol";

/// Parsed `midra://` link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUri {
    /// `download`, `install` or `download_install`.
    pub action: String,
    /// Steam app id.
    pub app_id: u64,
}

/// Registry key path under `HKCU` for the protocol.
pub fn registry_key_path() -> String {
    format!("Software\\Classes\\{PROTOCOL_NAME}")
}

/// Registry values to write: `(subkey path relative to the protocol root, value)`.
/// An empty subkey path sets the protocol root name.
pub fn registry_values_for_exe(exe_path: &str) -> Vec<(String, String)> {
    vec![
        (String::new(), format!("URL:{PROTOCOL_DESCRIPTION}")),
        ("URL Protocol".to_string(), String::new()),
        ("DefaultIcon".to_string(), format!("\"{exe_path}\",1")),
        (
            "shell\\open\\command".to_string(),
            format!("\"{exe_path}\" \"%1\""),
        ),
    ]
}

/// Parses `midra://download/{id}`, `midra://install/{id}` and
/// `midra://download/install/{id}` (case-insensitive).
pub fn parse_uri(uri: &str) -> Option<ParsedUri> {
    let trimmed = uri.trim();
    let lower = trimmed.to_lowercase();
    let rest = lower.strip_prefix("midra://")?;
    let parts: Vec<&str> = rest.split('/').collect();
    let (action, id_text) = match parts.as_slice() {
        ["download", id] => ("download", *id),
        ["install", id] => ("install", *id),
        ["download", "install", id] => ("download_install", *id),
        _ => return None,
    };
    if id_text.is_empty() || !id_text.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let app_id = id_text.parse::<u64>().ok()?;
    Some(ParsedUri {
        action: action.to_string(),
        app_id,
    })
}

/// Returns the parsed URI from the first argument starting with `midra://`
/// (case-insensitive), stopping at that argument even when invalid.
pub fn check_args_for_uri(args: &[String]) -> Option<ParsedUri> {
    for arg in args {
        if arg.to_lowercase().starts_with("midra://") {
            return parse_uri(arg);
        }
    }
    None
}
