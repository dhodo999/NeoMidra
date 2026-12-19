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

//! CLI helpers: fzf choice preparation/lookup, keyboard key mapping and
//! single-instance message routing.
//!
//! Port of `sff/fzf.py`, `sff/keyboard_shortcuts.py` and the message half of
//! `sff/single_instance.py` (process spawning and the IPC server stay with
//! the CLI layer).

use std::path::{Path, PathBuf};

/// IPC server name shared between instances.
pub const SERVER_NAME: &str = "SteaMidra-v1";

/// Connect timeout in milliseconds.
pub const CONNECT_TIMEOUT_MS: u64 = 1000;

/// Platform family for fzf binary lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FzfPlatform {
    /// Use `fzf` from `PATH`.
    Linux,
    /// Use the bundled `third_party/fzf/fzf.exe`.
    Windows,
    /// Unsupported platform.
    Other,
}

/// Joins choices into fzf's stdin format.
pub fn build_choices_text(choices: &[String]) -> String {
    choices.join("\n")
}

/// Reads newline-separated choices from a file.
pub fn read_choices_file(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Resolves the fzf command vector for `platform`, logging the predecessor's
/// user-facing messages on failure.
pub fn resolve_fzf_binary(
    platform: FzfPlatform,
    root_folder: &Path,
    which: &dyn Fn(&str) -> Option<PathBuf>,
    log: &dyn Fn(&str),
) -> Option<Vec<String>> {
    match platform {
        FzfPlatform::Linux => match which("fzf") {
            Some(exe) => Some(vec![exe.display().to_string()]),
            None => {
                log("You don't have fzf installed. Please install it and try this again.");
                None
            }
        },
        FzfPlatform::Windows => {
            let bundled = root_folder.join("third_party").join("fzf").join("fzf.exe");
            if bundled.is_file() {
                Some(vec![bundled.display().to_string()])
            } else {
                log(&format!(
                    "fzf.exe not found at {}.\nPlease re-extract the release zip to ensure third_party/fzf/ is present,\nor enter the App ID directly instead of using game search.",
                    bundled.display()
                ));
                None
            }
        }
        FzfPlatform::Other => None,
    }
}

/// Maps a single byte read from the terminal to a key name.
pub fn map_keypress(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    if bytes == b"\x1b" {
        return Some("ESC".to_string());
    }
    if bytes == b"\x03" {
        return Some("CTRL_C".to_string());
    }
    if bytes.len() == 1 && bytes[0].is_ascii_digit() && bytes[0] != b'0' {
        return Some((bytes[0] as char).to_string());
    }
    Some(String::from_utf8(bytes.to_vec()).unwrap_or_default())
}

/// Maps a blocking key read to a key name (`ENTER` for CR).
pub fn map_wait_key(bytes: &[u8]) -> Option<String> {
    if bytes == b"\r" {
        return Some("ENTER".to_string());
    }
    map_keypress(bytes)
}

/// Number shortcut keys `1`..`9`.
pub fn is_number_key(key: &str) -> bool {
    matches!(key, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
}

/// Parses a number shortcut key.
pub fn number_from_key(key: &str) -> Option<u32> {
    is_number_key(key).then(|| key.parse().ok()).flatten()
}

/// Formats menu items with `[N]` prefixes for indices up to 9.
pub fn format_menu_with_shortcuts(items: &[String], start_index: usize) -> String {
    items
        .iter()
        .enumerate()
        .map(|(offset, item)| {
            let index = start_index + offset;
            if index <= 9 {
                format!("[{index}] {item}")
            } else {
                format!("    {item}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Message a second instance forwards to the running one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceMessage {
    /// Bring the main window to front.
    Show,
    /// Open/handle a file path.
    File(String),
}

/// Routes an incoming IPC message: trimmed `FILE:` payloads go to the file
/// handler, everything else shows the window.
pub fn route_message(message: &str) -> InstanceMessage {
    let trimmed = message.trim();
    if let Some(path) = trimmed.strip_prefix("FILE:") {
        InstanceMessage::File(path.to_string())
    } else {
        InstanceMessage::Show
    }
}
