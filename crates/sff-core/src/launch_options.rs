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

//! Per-game Steam launch options in `localconfig.vdf`.
//!
//! Port of `sff/game/launch_options.py`: resolves the active account's
//! `localconfig.vdf` via `loginusers.vdf`, reads/writes `LaunchOptions`
//! case-insensitively, and toggles the `-onlinefix` flag. Writes are refused
//! while Steam is running, because Steam overwrites the file on exit.

use std::path::{Path, PathBuf};

use crate::processes::is_proc_running;
use crate::vdf::{Value, Vdf};

/// Flag toggled by [`toggle_online_fix`].
pub const ONLINE_FIX_FLAG: &str = "-onlinefix";

/// True when the Steam client process is alive.
pub fn is_steam_running() -> bool {
    #[cfg(windows)]
    let wanted = "steam.exe";
    #[cfg(not(windows))]
    let wanted = "steam";
    is_proc_running(wanted)
}

/// Lower 32 bits of the SteamID64 whose `users` entry is active: first
/// `MostRecent=1` wins, otherwise the highest `Timestamp`.
pub fn active_steamid3_from_text(loginusers_text: &str) -> Option<String> {
    let data = Vdf::parse(loginusers_text).ok()?;
    let users = data.get_block("users")?;
    let flag = |entry: &Vdf, key: &str| {
        entry
            .get_str(key)
            .and_then(|value| value.trim().parse::<i64>().ok())
            .unwrap_or(0)
    };
    let mut chosen: Option<String> = None;
    let mut chosen_timestamp: i64 = -1;
    for (steam_id64, value) in users.entries() {
        let Value::Block(entry) = value else {
            continue;
        };
        if flag(entry, "MostRecent") == 1 {
            chosen = Some(steam_id64.clone());
            break;
        }
        let timestamp = flag(entry, "Timestamp");
        if timestamp > chosen_timestamp {
            chosen_timestamp = timestamp;
            chosen = Some(steam_id64.clone());
        }
    }
    let chosen = chosen?;
    let id64: i64 = chosen.trim().parse().ok()?;
    Some(((id64 as u64) & 0xFFFF_FFFF).to_string())
}

/// Reads `<steam>/config/loginusers.vdf` and picks the active account id.
pub fn active_steamid3(steam_path: &Path) -> Option<String> {
    let config = steam_path.join("config").join("loginusers.vdf");
    if !config.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&config).ok()?;
    active_steamid3_from_text(&text)
}

/// Resolves the active account's `localconfig.vdf`, falling back to the first
/// userdata folder that has one.
pub fn find_localconfig(steam_path: &Path) -> Option<PathBuf> {
    let userdata = steam_path.join("userdata");
    if !userdata.is_dir() {
        return None;
    }
    if let Some(sid3) = active_steamid3(steam_path) {
        let config = userdata.join(sid3).join("config").join("localconfig.vdf");
        if config.is_file() {
            return Some(config);
        }
    }
    let entries = std::fs::read_dir(&userdata).ok()?;
    let mut folders: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    folders.sort();
    for folder in folders {
        let config = folder.join("config").join("localconfig.vdf");
        if config.is_file() {
            return Some(config);
        }
    }
    None
}

fn navigate_apps(data: &mut Vdf, create: bool) -> Option<&mut Vdf> {
    const PATH: [&str; 5] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];
    let mut node = data;
    for label in PATH {
        let kind = match node.get(label) {
            Some(Value::Block(_)) => 1,
            Some(Value::Str(_)) => 2,
            None => 0,
        };
        match kind {
            1 => node = node.ensure_block(label),
            2 => return None,
            _ => {
                if !create {
                    return None;
                }
                node = node.ensure_block(label);
            }
        }
    }
    Some(node)
}

/// Returns the launch options for `app_id`, or an empty string when none.
pub fn get_launch_options(steam_path: &Path, app_id: &str) -> String {
    let Some(config) = find_localconfig(steam_path) else {
        return String::new();
    };
    let Ok(text) = std::fs::read_to_string(&config) else {
        return String::new();
    };
    let Ok(data) = Vdf::parse(&text) else {
        return String::new();
    };
    let Some(apps) = data
        .get_block("UserLocalConfigStore")
        .and_then(|store| store.get_block("Software"))
        .and_then(|software| software.get_block("Valve"))
        .and_then(|valve| valve.get_block("Steam"))
        .and_then(|steam| steam.get_block("apps"))
    else {
        return String::new();
    };
    apps.get_block(app_id)
        .and_then(|app| app.get_str("LaunchOptions"))
        .map(str::to_string)
        .unwrap_or_default()
}

/// Overwrites the launch options for `app_id`, refusing when `steam_running`
/// is true. Injected-state seam for tests.
pub fn set_launch_options_with(
    steam_path: &Path,
    app_id: &str,
    options: &str,
    steam_running: bool,
) -> bool {
    if steam_running {
        return false;
    }
    let Some(config) = find_localconfig(steam_path) else {
        return false;
    };
    let Ok(text) = std::fs::read_to_string(&config) else {
        return false;
    };
    let Ok(mut data) = Vdf::parse(&text) else {
        return false;
    };
    let Some(apps) = navigate_apps(&mut data, true) else {
        return false;
    };
    let app_kind = match apps.get(app_id) {
        Some(Value::Block(_)) => 1,
        Some(Value::Str(_)) => 2,
        None => 0,
    };
    if app_kind == 2 {
        return false;
    }
    let app_block = apps.ensure_block(app_id);
    let options_key = app_block
        .entries()
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("LaunchOptions"))
        .map(|(key, _)| key.clone())
        .unwrap_or_else(|| "LaunchOptions".to_string());
    if matches!(app_block.get("LaunchOptions"), Some(Value::Block(_))) {
        app_block.remove("LaunchOptions");
    }
    app_block.set_str(&options_key, options);
    std::fs::write(&config, data.dump()).is_ok()
}

/// Overwrites the launch options for `app_id`; returns `false` when Steam is
/// running or the file cannot be updated.
pub fn set_launch_options(steam_path: &Path, app_id: &str, options: &str) -> bool {
    set_launch_options_with(steam_path, app_id, options, is_steam_running())
}

/// True when `-onlinefix` is one of the app's launch option tokens.
pub fn online_fix_enabled(steam_path: &Path, app_id: &str) -> bool {
    get_launch_options(steam_path, app_id)
        .split_whitespace()
        .any(|token| token == ONLINE_FIX_FLAG)
}

/// Adds or removes `-onlinefix` for `app_id`.
pub fn toggle_online_fix(steam_path: &Path, app_id: &str) -> (bool, String) {
    toggle_online_fix_with(steam_path, app_id, is_steam_running())
}

/// Adds or removes `-onlinefix` for `app_id`, with the Steam-running state
/// injected so tests do not depend on the host.
pub fn toggle_online_fix_with(
    steam_path: &Path,
    app_id: &str,
    steam_running: bool,
) -> (bool, String) {
    if steam_running {
        return (
            false,
            "Steam is running — close Steam first. Steam keeps localconfig.vdf in memory and overwrites external edits on exit."
                .to_string(),
        );
    }
    let options = get_launch_options(steam_path, app_id);
    let mut tokens: Vec<&str> = options.split_whitespace().collect();
    let new_state = if tokens.contains(&ONLINE_FIX_FLAG) {
        tokens.retain(|token| *token != ONLINE_FIX_FLAG);
        false
    } else {
        tokens.push(ONLINE_FIX_FLAG);
        true
    };
    if !set_launch_options_with(steam_path, app_id, &tokens.join(" "), false) {
        return (
            false,
            "Failed to write localconfig.vdf — see log".to_string(),
        );
    }
    let state = if new_state { "enabled" } else { "disabled" };
    (
        true,
        format!("LC Online Fix {state} for App {app_id}. Start Steam to apply."),
    )
}
