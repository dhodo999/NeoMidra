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

//! Tests for per-game launch options in `localconfig.vdf` (port of
//! `sff/game/launch_options.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::launch_options::{
    active_steamid3, active_steamid3_from_text, find_localconfig, get_launch_options,
    online_fix_enabled, set_launch_options_with, toggle_online_fix_with,
};
use sff_core::vdf::{Value, Vdf};

const LAUNCH_OPTIONS_VDF: &str = r#""UserLocalConfigStore"
{
	"software"
	{
		"valve"
		{
			"Steam"
			{
				"APPS"
				{
					"730"
					{
						"launchoptions"		"-novid -windowed"
					}
				}
			}
		}
	}
}
"#;

fn write_localconfig(steam: &Path, user: &str, text: &str) {
    let dir = steam.join("userdata").join(user).join("config");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("localconfig.vdf"), text).unwrap();
}

#[test]
fn active_steamid3_prefers_most_recent_then_timestamp() {
    let with_recent = r#""users"
{
	"76561198000000001" { "MostRecent" "0" "Timestamp" "100" }
	"76561198000000002" { "MostRecent" "0" "Timestamp" "200" }
	"76561198000000003" { "MostRecent" "1" "Timestamp" "50" }
	"76561198000000004" { "MostRecent" "0" "Timestamp" "999" }
}
"#;
    assert_eq!(
        active_steamid3_from_text(with_recent),
        Some((76_561_198_000_000_003u64 & 0xFFFF_FFFF).to_string())
    );

    let by_timestamp = r#""users"
{
	"76561198000000001" { "Timestamp" "100" }
	"76561198000000004" { "Timestamp" "999" }
	"76561198000000005" { "Timestamp" "not-a-number" }
}
"#;
    assert_eq!(
        active_steamid3_from_text(by_timestamp),
        Some((76_561_198_000_000_004u64 & 0xFFFF_FFFF).to_string())
    );
    assert!(active_steamid3_from_text("\"users\"\n{\n}\n").is_none());
    assert!(active_steamid3_from_text("not vdf").is_none());

    let tmp = TempDir::new("steamid3");
    let steam = tmp.path().join("steam");
    assert!(active_steamid3(&steam).is_none());
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::write(steam.join("config").join("loginusers.vdf"), with_recent).unwrap();
    assert_eq!(
        active_steamid3(&steam),
        Some((76_561_198_000_000_003u64 & 0xFFFF_FFFF).to_string())
    );
}

#[test]
fn find_localconfig_prefers_active_account_then_sorted_fallback() {
    let tmp = TempDir::new("localconfig");
    let steam = tmp.path().join("steam");
    assert!(find_localconfig(&steam).is_none());

    write_localconfig(&steam, "111", "x");
    write_localconfig(&steam, "222", "y");
    assert_eq!(
        find_localconfig(&steam),
        Some(
            steam
                .join("userdata")
                .join("111")
                .join("config")
                .join("localconfig.vdf")
        )
    );

    let active = 76_561_198_000_000_004u64 & 0xFFFF_FFFF;
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::write(
        steam.join("config").join("loginusers.vdf"),
        r#""users"
{
	"76561198000000004" { "MostRecent" "1" }
}
"#,
    )
    .unwrap();
    write_localconfig(&steam, &active.to_string(), "z");
    assert_eq!(
        find_localconfig(&steam),
        Some(
            steam
                .join("userdata")
                .join(active.to_string())
                .join("config")
                .join("localconfig.vdf")
        )
    );
}

#[test]
fn get_launch_options_reads_case_insensitively() {
    let tmp = TempDir::new("launch-get");
    let steam = tmp.path().join("steam");
    write_localconfig(&steam, "111", LAUNCH_OPTIONS_VDF);
    assert_eq!(get_launch_options(&steam, "730"), "-novid -windowed");
    assert_eq!(get_launch_options(&steam, "440"), "");
    assert_eq!(get_launch_options(&tmp.path().join("missing"), "730"), "");
}

#[test]
fn set_launch_options_creates_levels_and_preserves_existing_casing() {
    let tmp = TempDir::new("launch-set");
    let steam = tmp.path().join("steam");
    write_localconfig(
        &steam,
        "111",
        "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t}\n\t}\n}\n",
    );
    assert!(set_launch_options_with(&steam, "730", "-onlinefix", false));
    assert_eq!(get_launch_options(&steam, "730"), "-onlinefix");

    assert!(set_launch_options_with(&steam, "730", "-novid", false));
    assert_eq!(get_launch_options(&steam, "730"), "-novid");

    write_localconfig(&steam, "111", LAUNCH_OPTIONS_VDF);
    assert!(set_launch_options_with(&steam, "730", "-dx11", false));
    let cfg = find_localconfig(&steam).unwrap();
    let parsed = Vdf::parse(&fs::read_to_string(&cfg).unwrap()).unwrap();
    let apps = parsed
        .get_block("UserLocalConfigStore")
        .unwrap()
        .get_block("Software")
        .unwrap()
        .get_block("Valve")
        .unwrap()
        .get_block("Steam")
        .unwrap()
        .get_block("apps")
        .unwrap();
    let app = apps.get_block("730").unwrap();
    let (key, value) = app.entries().first().unwrap();
    assert_eq!(key, "launchoptions");
    assert_eq!(value, &Value::Str("-dx11".to_string()));
}

#[test]
fn set_launch_options_refuses_when_steam_running_or_structure_is_broken() {
    let tmp = TempDir::new("launch-refuse");
    let steam = tmp.path().join("steam");
    write_localconfig(&steam, "111", LAUNCH_OPTIONS_VDF);
    let cfg = find_localconfig(&steam).unwrap();
    let before = fs::read_to_string(&cfg).unwrap();
    assert!(!set_launch_options_with(&steam, "730", "-nope", true));
    assert_eq!(fs::read_to_string(&cfg).unwrap(), before);

    assert!(!set_launch_options_with(
        &tmp.path().join("missing"),
        "730",
        "-x",
        false
    ));
    write_localconfig(
        &steam,
        "111",
        "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\t\t\"junk\"\n\t\t\t}\n\t\t}\n\t}\n}\n",
    );
    assert!(!set_launch_options_with(&steam, "730", "-x", false));

    write_localconfig(
        &steam,
        "111",
        "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"730\"\t\t\"junk\"\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n",
    );
    assert!(!set_launch_options_with(&steam, "730", "-x", false));
}

#[test]
fn online_fix_toggle_adds_and_removes_flag() {
    let tmp = TempDir::new("launch-toggle");
    let steam = tmp.path().join("steam");
    write_localconfig(&steam, "111", LAUNCH_OPTIONS_VDF);
    assert!(!online_fix_enabled(&steam, "730"));

    let (ok, message) = toggle_online_fix_with(&steam, "730", true);
    assert!(!ok);
    assert_eq!(
        message,
        "Steam is running — close Steam first. Steam keeps localconfig.vdf in memory and overwrites external edits on exit."
    );

    let (ok, message) = toggle_online_fix_with(&steam, "730", false);
    assert!(ok);
    assert_eq!(
        message,
        "LC Online Fix enabled for App 730. Start Steam to apply."
    );
    assert_eq!(
        get_launch_options(&steam, "730"),
        "-novid -windowed -onlinefix"
    );
    assert!(online_fix_enabled(&steam, "730"));

    let (ok, message) = toggle_online_fix_with(&steam, "730", false);
    assert!(ok);
    assert_eq!(
        message,
        "LC Online Fix disabled for App 730. Start Steam to apply."
    );
    assert_eq!(get_launch_options(&steam, "730"), "-novid -windowed");
    assert!(!online_fix_enabled(&steam, "730"));

    let (ok, _) = toggle_online_fix_with(&steam, "440", false);
    assert!(ok);
    assert_eq!(get_launch_options(&steam, "440"), "-onlinefix");

    let (ok, message) = toggle_online_fix_with(&tmp.path().join("missing"), "730", false);
    assert!(!ok);
    assert_eq!(message, "Failed to write localconfig.vdf — see log");
}
