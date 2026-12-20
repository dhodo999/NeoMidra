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

//! Integration tests for the depot-history parsers and grouping (port of the
//! pure parts of `sff/manifest/depot_history.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

mod common;

use common::{FakeHttp, TempDir};
use serde_json::json;
use sff_core::depot_history::{
    ManifestEntry, build_tree_map, ensure_build_ids, fetch_file_date, fetch_mirror_tree,
    get_manifests_for_date, group_by_version, is_cf_challenge, is_real_date, load_app_depot_cache,
    load_build_ids_cache, parse_patchnotes_rss, parse_steamdb_app_depots, parse_steamdb_html,
    parse_steamdb_patchnotes, parse_text_date, save_app_depot_cache, save_build_ids_cache,
};

fn entry(manifest_id: &str, date: &str, branch: &str, source: &str) -> ManifestEntry {
    ManifestEntry {
        manifest_id: manifest_id.to_string(),
        date: date.to_string(),
        branch: branch.to_string(),
        size_mb: 0.0,
        source: source.to_string(),
    }
}

#[test]
fn manifest_entry_display_matches_the_predecessor_format() {
    let plain = entry("111", "2024-01-02", "public", "SteamDB");
    assert_eq!(plain.display(), "2024-01-02  —  111  [public]");
    let mut sized = plain.clone();
    sized.size_mb = 1234.0;
    assert_eq!(sized.display(), "2024-01-02  —  111  [public]  (1234 MB)");
}

#[test]
fn text_and_real_date_parsing() {
    assert_eq!(parse_text_date("8 May 2023"), "2023-05-08");
    assert_eq!(parse_text_date(" 25 January 2017 "), "2017-01-25");
    assert_eq!(parse_text_date("8 Foo 2023"), "");
    assert_eq!(parse_text_date("2023-05-08"), "");
    assert!(is_real_date("2023-05-08"));
    assert!(is_real_date("2023-05-08T12:00:00"));
    assert!(!is_real_date("N/A"));
    assert!(!is_real_date("2023-5-8"));
}

#[test]
fn cf_challenge_detection() {
    assert!(is_cf_challenge(""));
    assert!(is_cf_challenge("<html>Just a moment...</html>"));
    assert!(is_cf_challenge(
        "<html>Checking your browser before accessing</html>"
    ));
    assert!(is_cf_challenge("cdn-cgi/challenge-platform"));
    assert!(!is_cf_challenge("<html><table>real data</table></html>"));
}

#[test]
fn parse_steamdb_app_depots_dedups_in_order() {
    let html = r#"
        <a href="/depot/731/">731</a>
        <a href="/depot/731/manifests/">more</a>
        <a href="/depot/732">732</a>
        <a href="/app/730/depots/">app</a>
    "#;
    assert_eq!(parse_steamdb_app_depots(html), vec!["731", "732"]);
    assert!(parse_steamdb_app_depots("<p>none</p>").is_empty());
}

#[test]
fn build_tree_map_groups_top_level_manifest_paths() {
    let tree = vec![
        json!({ "path": "731_111.manifest" }),
        json!({ "path": "731_222.manifest" }),
        json!({ "path": "732_333.manifest" }),
        json!({ "path": "nested/731_444.manifest" }),
        json!({ "path": "731_555.txt" }),
        json!({}),
    ];
    let map = build_tree_map(&tree);
    assert_eq!(
        map.get("731").unwrap(),
        &vec!["111".to_string(), "222".to_string()]
    );
    assert_eq!(map.get("732").unwrap(), &vec!["333".to_string()]);
    assert!(!map.contains_key("444"));
}

#[test]
fn parse_patchnotes_rss_maps_dates_to_builds() {
    let xml = r#"<?xml version="1.0"?>
        <rss><channel>
        <item>
            <title>Build 11026049 – No title</title>
            <link>https://steamdb.info/patchnotes/11026049/</link>
            <pubDate>Mon, 08 May 2023 01:01:00 +0000</pubDate>
        </item>
        <item>
            <title>Build 22000001 – Bug fix</title>
            <link>https://steamdb.info/patchnotes/</link>
            <pubDate>Tue, 09 May 2023 10:00:00 +0000</pubDate>
        </item>
        <item>
            <title>Build 33000001 – Dup</title>
            <link>https://steamdb.info/patchnotes/33000001/</link>
            <pubDate>Mon, 08 May 2023 12:00:00 +0000</pubDate>
        </item>
        <item>
            <link>https://steamdb.info/patchnotes/44000001/</link>
            <pubDate>not a date</pubDate>
        </item>
        </channel></rss>"#;
    let ids = parse_patchnotes_rss(xml);
    assert_eq!(
        ids,
        BTreeMap::from([
            ("2023-05-08".to_string(), "11026049".to_string()),
            ("2023-05-09".to_string(), "22000001".to_string()),
        ])
    );
    assert!(parse_patchnotes_rss("garbage").is_empty());
}

#[test]
fn parse_steamdb_patchnotes_needs_the_buildid_header() {
    let table = r#"
        <table>
          <tr><th>Date</th><th>Build ID</th></tr>
          <tr>
            <td data-time="2023-05-08T01:01:00Z">8 May 2023</td>
            <td>11026049</td>
          </tr>
          <tr><td>9 May 2023</td><td>2200</td></tr>
          <tr><td>10 May 2023</td><td>33000001</td></tr>
          <tr><td>10 May 2023</td><td>44000002</td></tr>
        </table>"#;
    let ids = parse_steamdb_patchnotes(table);
    assert_eq!(
        ids,
        BTreeMap::from([
            ("2023-05-08".to_string(), "11026049".to_string()),
            ("2023-05-10".to_string(), "33000001".to_string()),
        ])
    );
    assert!(parse_steamdb_patchnotes("<table><tr><td>x</td></tr></table>").is_empty());
}

#[test]
fn parse_steamdb_html_extracts_rows_and_dedups() {
    let html = r#"
        <table>
          <tr>
            <td data-time="2026-03-13T05:16:14Z">13 March 2026 – 05:16:14 UTC</td>
            <td>last month</td>
            <td><a href="/manifest/1234567890123456/">1234567890123456</a></td>
            <td></td>
          </tr>
          <tr>
            <td>old row</td>
            <td>beta</td>
            <td><a>1234567890123456</a></td>
          </tr>
          <tr>
            <td datetime="2026-01-02T00:00:00Z">x</td>
            <td>public</td>
            <td>98765432109876543</td>
          </tr>
          <tr><td>no manifest</td><td>97</td></tr>
        </table>"#;
    let entries = parse_steamdb_html(html);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].manifest_id, "1234567890123456");
    assert_eq!(entries[0].date, "2026-03-13");
    assert_eq!(entries[0].branch, "public");
    assert_eq!(entries[0].source, "SteamDB");
    assert_eq!(entries[1].manifest_id, "98765432109876543");
    assert_eq!(entries[1].date, "2026-01-02");
    assert!(parse_steamdb_html("<table><tr><td>x</td></tr></table>").is_empty());
}

#[test]
fn group_by_version_groups_dated_rows_newest_first() {
    let mut history = BTreeMap::new();
    history.insert(
        "731".to_string(),
        vec![
            entry("222", "2024-01-02", "public", "SteamDB"),
            entry("111", "2024-01-01", "public", "SteamDB"),
        ],
    );
    history.insert(
        "732".to_string(),
        vec![entry("333", "2024-01-02", "public", "SteamDB")],
    );
    let builds = BTreeMap::from([("2024-01-02".to_string(), "1000001".to_string())]);
    let groups = group_by_version(&history, Some(&builds));
    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups[0].label,
        "2024-01-02  —  public  —  SteamDB  (2 depots)  —  Build 1000001"
    );
    assert_eq!(groups[0].date, "2024-01-02");
    assert_eq!(groups[0].build_id, "1000001");
    assert_eq!(
        groups[0].entries,
        vec![
            ("731".to_string(), "222".to_string()),
            ("732".to_string(), "333".to_string())
        ]
    );
    assert_eq!(groups[1].date, "2024-01-01");
    assert_eq!(
        groups[1].label,
        "2024-01-01  —  public  —  SteamDB  (1 depot)  —  Build 1000001"
    );
    assert!(groups[1].entry_map.contains_key("731"));
}

#[test]
fn group_by_version_buckets_undated_and_non_numeric_manifests() {
    let mut history = BTreeMap::new();
    history.insert(
        "731".to_string(),
        vec![
            entry("444", "N/A", "public", "Mirror"),
            entry("999", "N/A", "public", "Mirror"),
            entry("not-a-gid", "loading...", "public", "Local"),
        ],
    );
    history.insert(
        "732".to_string(),
        vec![entry("999", "2024-01-02", "public", "SteamDB")],
    );
    let groups = group_by_version(&history, None);
    let archive = groups
        .iter()
        .find(|group| group.label.starts_with("Archived"))
        .unwrap();
    assert_eq!(archive.label, "Archived  —  public  —  Mirror  (GID 444)");
    assert_eq!(
        archive.entries,
        vec![("731".to_string(), "444".to_string())]
    );
    let unknown = groups
        .iter()
        .find(|group| group.label.starts_with("Unknown date"))
        .unwrap();
    assert_eq!(
        unknown.label,
        "Unknown date  —  public  —  Local  (1 depot)"
    );
    assert_eq!(unknown.date, "0000-00-00");
    // The dated mirror duplicate (GID 999) is dropped.
    assert!(groups.iter().all(|group| {
        !group
            .entries
            .contains(&("731".to_string(), "999".to_string()))
    }));
}

#[test]
fn group_by_version_fills_empty_manifests_and_fills_forward_depots() {
    let mut history = BTreeMap::new();
    history.insert(
        "731".to_string(),
        vec![
            entry("111", "2024-01-01", "public", "SteamDB"),
            entry("", "2024-01-02", "public", "SteamDB"),
        ],
    );
    history.insert(
        "732".to_string(),
        vec![entry("222", "2024-01-01", "public", "SteamDB")],
    );
    let groups = group_by_version(&history, None);
    let day2 = groups.iter().find(|g| g.date == "2024-01-02").unwrap();
    assert_eq!(
        day2.entries,
        vec![
            ("731".to_string(), "111".to_string()),
            ("732".to_string(), "222".to_string())
        ]
    );
    assert_eq!(day2.label, "2024-01-02  —  public  —  SteamDB  (2 depots)");
    let day1 = groups.iter().find(|g| g.date == "2024-01-01").unwrap();
    assert_eq!(day1.entries.len(), 2);
}

#[test]
fn group_by_version_fill_forward_uses_synthetic_empty_entry_and_keeps_cm_groups() {
    let mut history = BTreeMap::new();
    history.insert(
        "731".to_string(),
        vec![entry("111", "2024-01-01", "public", "SteamDB")],
    );
    history.insert("732".to_string(), vec![entry("", "N/A", "public", "Local")]);
    history.insert(
        "733".to_string(),
        vec![entry("333", "2024-01-05", "public", "SteamDB")],
    );
    let groups = group_by_version(&history, None);
    let day1 = groups.iter().find(|g| g.date == "2024-01-01").unwrap();
    // 733 debuted after the group date, so it is excluded; 732 gets its
    // non-dated local entry.
    assert_eq!(
        day1.entries,
        vec![
            ("731".to_string(), "111".to_string()),
            ("732".to_string(), String::new())
        ]
    );
    assert_eq!(day1.label, "2024-01-01  —  public  —  SteamDB  (2 depots)");
}

#[test]
fn get_manifests_for_date_filters_dated_prefixes() {
    let entries = vec![
        entry("111", "2024-01-02", "public", "SteamDB"),
        entry("222", "2024-01-02T12:00:00", "public", "SteamDB"),
        entry("333", "2024-01-03", "public", "SteamDB"),
    ];
    assert_eq!(
        get_manifests_for_date(&entries, "2024-01-02")
            .iter()
            .map(|e| e.manifest_id.as_str())
            .collect::<Vec<_>>(),
        vec!["111", "222"]
    );
    assert!(get_manifests_for_date(&entries, "2024-02-01").is_empty());
}

#[test]
fn caches_round_trip_build_ids_and_depot_history() {
    let dir = TempDir::new("dh-caches");
    let mut ids = BTreeMap::new();
    ids.insert("2023-05-08".to_string(), "11026049".to_string());
    save_build_ids_cache(dir.path(), "730", &ids).unwrap();
    assert_eq!(load_build_ids_cache(dir.path(), "730"), ids);
    assert!(load_build_ids_cache(dir.path(), "999").is_empty());

    let mut depots = BTreeMap::new();
    depots.insert(
        "731".to_string(),
        vec![ManifestEntry {
            manifest_id: "111".to_string(),
            date: "2024-01-02".to_string(),
            branch: "public".to_string(),
            size_mb: 12.5,
            source: "Steam CM".to_string(),
        }],
    );
    save_app_depot_cache(dir.path(), "730", &depots).unwrap();
    assert_eq!(load_app_depot_cache(dir.path(), "730").unwrap(), depots);
    assert!(load_app_depot_cache(dir.path(), "999").is_none());
}

#[test]
fn build_ids_rss_is_fetched_then_served_from_cache() {
    let dir = TempDir::new("dh-rss");
    let xml = r#"<rss><channel><item>
        <title>Build 11026049 - Fix</title>
        <link>https://steamdb.info/patchnotes/11026049/</link>
        <pubDate>Mon, 08 May 2023 01:01:00 +0000</pubDate>
    </item></channel></rss>"#;
    let http = FakeHttp::new().route(
        &sff_core::depot_history::patchnotes_rss_url("730"),
        200,
        xml.as_bytes().to_vec(),
    );
    let no_log = |_: &str| {};
    let ids = ensure_build_ids(&http, dir.path(), "730", &no_log);
    assert_eq!(ids.get("2023-05-08").map(String::as_str), Some("11026049"));
    assert_eq!(http.request_count(), 1);
    let cached = ensure_build_ids(&http, dir.path(), "730", &no_log);
    assert_eq!(cached, ids);
    assert_eq!(http.request_count(), 1);
}

#[test]
fn mirror_tree_and_file_dates_use_disk_cache() {
    let dir = TempDir::new("dh-tree");
    let tree_body = r#"{"tree":[{"path":"731_111.manifest"},{"path":"732_222.manifest"}]}"#;
    let http = FakeHttp::new()
        .route(
            &sff_core::depot_history::mirror_tree_url(),
            200,
            tree_body.as_bytes().to_vec(),
        )
        .route_prefix(
            "https://api.github.com/repos/qwe213312/k25FCdfEOoEJ42S6/commits",
            200,
            br#"[{"commit":{"committer":{"date":"2024-02-03T00:00:00Z"}}}]"#.to_vec(),
        );
    let no_log = |_: &str| {};
    let tree = fetch_mirror_tree(&http, dir.path(), 1_000, &no_log);
    assert_eq!(tree.len(), 2);
    assert_eq!(http.request_count(), 1);
    let cached = fetch_mirror_tree(&http, dir.path(), 1_000 + 60, &no_log);
    assert_eq!(cached.len(), 2);
    assert_eq!(http.request_count(), 1);
    let refreshed = fetch_mirror_tree(&http, dir.path(), 1_000 + 4_000, &no_log);
    assert_eq!(refreshed.len(), 2);
    assert_eq!(http.request_count(), 2);

    let date = fetch_file_date(&http, dir.path(), "731_111.manifest", &no_log);
    assert_eq!(date, "2024-02-03");
    let count = http.request_count();
    assert_eq!(
        fetch_file_date(&http, dir.path(), "731_111.manifest", &no_log),
        "2024-02-03"
    );
    assert_eq!(http.request_count(), count);
}
