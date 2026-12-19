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

//! Keyboard shortcut helpers ported from `sff/keyboard_shortcuts.py`.
//! Console reads stay with the CLI layer.

/// True on platforms with a console keyboard reader implementation.
pub const KEYBOARD_AVAILABLE: bool = cfg!(windows);

/// Formats menu items with `[n]` prefixes up to nine, indented after that.
pub fn format_menu_with_shortcuts<T: AsRef<str>>(items: &[T], start_index: usize) -> String {
    let mut lines = Vec::new();
    for (offset, item) in items.iter().enumerate() {
        let index = start_index + offset;
        if index <= 9 {
            lines.push(format!("[{index}] {}", item.as_ref()));
        } else {
            lines.push(format!("    {}", item.as_ref()));
        }
    }
    lines.join("\n")
}

/// True for single-character number keys `1` through `9`.
pub fn is_number_key(key: &str) -> bool {
    matches!(key, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
}

/// Numeric value of a number key.
pub fn get_number_from_key(key: &str) -> Option<u32> {
    if is_number_key(key) {
        key.parse::<u32>().ok()
    } else {
        None
    }
}

/// Maps a byte from a non-blocking keypress check.
pub fn check_keypress_byte(byte: u8) -> Option<String> {
    match byte {
        0x1b => Some("ESC".to_string()),
        0x03 => Some("CTRL_C".to_string()),
        _ if byte.is_ascii() => Some((byte as char).to_string()),
        _ => None,
    }
}

/// Maps a byte from a blocking key read.
pub fn wait_key_byte(byte: u8) -> String {
    match byte {
        0x1b => "ESC".to_string(),
        0x03 => "CTRL_C".to_string(),
        b'\r' => "ENTER".to_string(),
        _ if byte.is_ascii() => (byte as char).to_string(),
        _ => String::new(),
    }
}
