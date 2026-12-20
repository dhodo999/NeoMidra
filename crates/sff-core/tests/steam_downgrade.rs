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

//! Steam downgrade tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{FakeHttp, TempDir};
use sff_core::steam_downgrade::{
    DOWNGRADE_TABLE_URL, SteamClientVersion, downgrade_args, fetch_downgrade_versions,
    load_versions_cache, override_url, parse_downgrade_table, read_current_build,
    remove_update_block, reset_installed_manifest_version, save_versions_cache, steam_cfg_path,
    update_block_enabled, write_update_block,
};

const TABLE_HTML: &str = r#"
<table>
<tbody>
<tr><td>N/A</td><td>1674790765</td><td>Fixes</td></tr>
<tr><td>20230428150517</td><td>1682573004</td><td>Around the time new <b>UI</b></td></tr>
<tr><td>20261217142747</td><td>1797452023</td><td>Better offline support &amp; fixes</td></tr>
</tbody>
</table>
<table>
<thead><tr><th id="the-downgrade-table-steamcmd_1">SteamCMD</th></tr></thead>
<tbody>
<tr><td>20230428150517</td><td>9999999999</td><td>SteamCMD variant</td></tr>
</tbody>
</table>
"#;

#[test]
fn parses_downgrade_table_newest_first() {
    let versions = parse_downgrade_table(TABLE_HTML);
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].date, "20261217142747");
    assert_eq!(versions[0].manifest, "1797452023");
    assert_eq!(versions[0].notes, "Better offline support & fixes");
    assert_eq!(versions[1].date, "20230428150517");
    assert_eq!(versions[1].notes, "Around the time new UI");
}

#[test]
fn builds_override_url_and_arguments() {
    let url = override_url("20261217142747").unwrap();
    assert_eq!(
        url,
        "https://web.archive.org/web/20261217142747if_/media.steampowered.com/client"
    );
    let args = downgrade_args("20261217142747").unwrap();
    assert_eq!(args[0], "-forcesteamupdate");
    assert_eq!(args[1], "-forcepackagedownload");
    assert_eq!(args[2], "-overridepackageurl");
    assert_eq!(args[3], url);
    assert_eq!(args[4], "-exitsteam");
    assert_eq!(args[5], "-clearbeta");
    assert!(override_url("bad-date").is_none());
    assert!(downgrade_args("../../oops").is_none());
}

#[test]
fn fetches_and_caches_versions() {
    let http = FakeHttp::new().route(DOWNGRADE_TABLE_URL, 200, TABLE_HTML);
    let versions = fetch_downgrade_versions(&http, 5000).unwrap();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].manifest, "1797452023");

    let temp = TempDir::new("steam-downgrade-cache");
    let cache = temp.path().join("steam_downgrade_versions.json");
    save_versions_cache(&cache, &versions).unwrap();
    let loaded = load_versions_cache(&cache);
    assert_eq!(loaded, versions);
}

#[test]
fn manages_steam_cfg_update_block() {
    let temp = TempDir::new("steam-downgrade-cfg");
    let steam = temp.path().join("steam");
    std::fs::create_dir_all(&steam).unwrap();
    let cfg = steam_cfg_path(&steam);
    std::fs::write(&cfg, "ExistingSetting=1\n").unwrap();
    assert!(!update_block_enabled(&steam));

    write_update_block(&steam).unwrap();
    assert!(update_block_enabled(&steam));
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(text.contains("ExistingSetting=1"));
    assert!(text.contains("BootStrapperInhibitAll=enable"));
    assert!(text.contains("BootStrapperForceSelfUpdate=disable"));

    assert!(remove_update_block(&steam).unwrap());
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(text.contains("ExistingSetting=1"));
    assert!(!text.contains("BootStrapperInhibitAll"));
    assert!(!remove_update_block(&steam).unwrap());

    std::fs::write(&cfg, "BootStrapperInhibitAll=enable\n").unwrap();
    assert!(remove_update_block(&steam).unwrap());
    assert!(!cfg.exists());
}

#[test]
fn resets_installed_manifest_version_and_reads_current_build() {
    let temp = TempDir::new("steam-downgrade-build");
    let steam = temp.path().join("steam");
    std::fs::create_dir_all(steam.join("package")).unwrap();
    assert_eq!(read_current_build(&steam), "");
    let manifest = steam.join("package/steam_client_win64.manifest");
    std::fs::write(
        &manifest,
        "\"version\"\t\t\"1792618285\"\n\"something\"\t\"x\"\n",
    )
    .unwrap();
    assert_eq!(read_current_build(&steam), "1792618285");
    assert!(reset_installed_manifest_version(&steam).unwrap());
    let text = std::fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("\"version\"\t\t\"1\""));
    assert!(!text.contains("1792618285"));

    std::fs::create_dir_all(steam.join("lumacore")).unwrap();
    std::fs::write(
        steam.join("lumacore/status.json"),
        r#"{"build_id":"1792618285","toml_found":{"steamclient":false,"steamui":false},"hooks_installed":0,"hooks_missed":0,"steamclient_sha":"abc","steamui_sha":"def"}"#,
    )
    .unwrap();
    assert_eq!(read_current_build(&steam), "1792618285");
}

#[test]
fn version_json_round_trip_shape() {
    let version = SteamClientVersion {
        date: "20261217142747".to_string(),
        manifest: "1797452023".to_string(),
        notes: "Notes".to_string(),
    };
    let json = serde_json::to_string(&version).unwrap();
    assert!(json.contains("\"date\":\"20261217142747\""));
    assert!(json.contains("\"manifest\":\"1797452023\""));
}
