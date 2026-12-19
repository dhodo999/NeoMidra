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

//! LumaCore injection manager helpers ported from
//! `sff/app_injector/lumacore.py`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Lua stub folder inside the Steam folder.
pub fn luma_stplug_in(steam_path: &Path) -> PathBuf {
    steam_path.join("config").join("stplug-in")
}

/// Lists numeric app ids from `<steam>/config/stplug-in/*.lua`.
pub fn luma_get_local_ids(steam_path: &Path) -> BTreeSet<i64> {
    let folder = luma_stplug_in(steam_path);
    let mut ids = BTreeSet::new();
    let Ok(entries) = fs::read_dir(&folder) else {
        return ids;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("lua") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if let Ok(id) = stem.parse::<i64>() {
            ids.insert(id);
        }
    }
    ids
}

/// Writes minimal `addappid(<id>)` Lua stubs for missing ids.
pub fn luma_add_ids(steam_path: &Path, ids: &[i64]) -> usize {
    let folder = luma_stplug_in(steam_path);
    let _ = fs::create_dir_all(&folder);
    let mut changes = 0usize;
    for app_id in ids {
        let lua_path = folder.join(format!("{app_id}.lua"));
        if lua_path.exists() {
            continue;
        }
        if fs::write(&lua_path, format!("addappid({app_id})\n")).is_ok() {
            changes += 1;
        }
    }
    changes
}
