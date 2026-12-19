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

//! Steam update-blocking helper ported from `sff/quick_tools/steam_updates.py`.

use std::fs;
use std::io;
use std::path::Path;

const KEY: &str = "bootstrapperinhibitall";

fn matching_key(line: &str) -> Option<(&str, &str)> {
    let stripped = line.trim();
    if stripped.is_empty() || stripped.starts_with('#') {
        return None;
    }
    let (key, value) = stripped.split_once('=')?;
    if key.trim().eq_ignore_ascii_case(KEY) {
        Some((key, value))
    } else {
        None
    }
}

/// Reads `steam.cfg` and classifies `BootStrapperInhibitAll`.
pub fn get_state(steam_path: &Path) -> &'static str {
    let cfg = steam_path.join("steam.cfg");
    let Ok(text) = fs::read_to_string(&cfg) else {
        return "unknown";
    };
    for line in text.lines() {
        if let Some((_, raw_value)) = matching_key(line) {
            let value = raw_value.trim().to_ascii_lowercase();
            return match value.as_str() {
                "enable" | "enabled" | "true" | "1" | "yes" => "blocked",
                "false" | "0" | "no" | "disable" | "disabled" => "unblocked",
                _ => "unknown",
            };
        }
    }
    "unknown"
}

/// Rewrites the `BootStrapperInhibitAll` line, keeping all other lines.
pub fn set_inhibit(steam_path: &Path, value: &str) -> io::Result<()> {
    let target = steam_path.join("steam.cfg");
    let mut out: Vec<String> = Vec::new();
    if let Ok(text) = fs::read_to_string(&target) {
        let mut replaced = false;
        for line in text.lines() {
            if matching_key(line).is_some() {
                out.push(format!("BootStrapperInhibitAll={value}"));
                replaced = true;
            } else {
                out.push(line.to_string());
            }
        }
        if !replaced {
            out.push(format!("BootStrapperInhibitAll={value}"));
        }
    } else {
        out.push(format!("BootStrapperInhibitAll={value}"));
    }
    let joined = out.join("\n");
    let trimmed = joined.trim_end();
    let payload = format!("{trimmed}\n");
    fs::create_dir_all(steam_path)?;
    let tmp = target.with_file_name("steam.cfg.tmp");
    fs::write(&tmp, payload)?;
    if fs::rename(&tmp, &target).is_err() {
        let _ = fs::remove_file(&target);
        fs::rename(&tmp, &target)?;
    }
    Ok(())
}

/// Blocks Steam updates by enabling `BootStrapperInhibitAll`.
pub fn block_updates(steam_path: &Path) -> io::Result<()> {
    set_inhibit(steam_path, "Enable")
}

/// Allows Steam updates by disabling `BootStrapperInhibitAll`.
pub fn unblock_updates(steam_path: &Path) -> io::Result<()> {
    set_inhibit(steam_path, "False")
}
