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

//! Auto-enable update prompts default for newly added games.
//!
//! Port of the setting parser in `sff/game/auto_update_defaults.py`. The
//! `steam_game_has_pins` and `apply_new_game_update_default` halves depend on
//! `sff/lua/update_pins.py`, which is not ported yet.

use crate::settings::SettingsStore;

/// Settings key for the auto-enable default.
pub const AUTO_ENABLE_SETTING: &str = "auto_enable_updates_new_games";

/// True when new games should get update prompts enabled automatically.
/// Always `false` outside Windows (the LumaCore override is Windows-only).
#[cfg(windows)]
pub fn auto_enable_new_games_enabled(settings: &SettingsStore) -> bool {
    match settings.get(AUTO_ENABLE_SETTING).ok().flatten() {
        Some(rmpv::Value::Boolean(flag)) => flag,
        Some(other) => other
            .as_str()
            .map(|text| {
                matches!(
                    text.trim().to_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(false),
        None => false,
    }
}

/// True when new games should get update prompts enabled automatically.
/// Always `false` outside Windows (the LumaCore override is Windows-only).
#[cfg(not(windows))]
pub fn auto_enable_new_games_enabled(_settings: &SettingsStore) -> bool {
    false
}
