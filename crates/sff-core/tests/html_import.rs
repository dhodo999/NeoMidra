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

//! Integration tests for SteamDB HTML manifest import.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::html_import::{
    ImportError, ManifestEntry, flatten_manifest_groups, format_manifest_entries,
    parse_depot_manifest_html, parse_depot_manifest_html_files,
};

fn entry(depot: &str, manifest: &str) -> ManifestEntry {
    ManifestEntry {
        depot_id: depot.to_string(),
        manifest_id: manifest.to_string(),
        branch: None,
        date: None,
    }
}

#[test]
fn parses_manifest_table_rows_with_branch_date_and_dedupe() {
    let html = r#"
    <table>
      <tr data-branch="public">
        <td><a href="/depot/731/history/?changeid=M:1234567890">Manifest</a></td>
        <td class="text-right">  Mon <b>Jan</b> 1 &nbsp; 2024 </td>
      </tr>
      <tr data-branch="public">
        <td><a href="/depot/731/history/?changeid=M:1234567890">dup</a></td>
      </tr>
      <tr><td>no pair here</td></tr>
      <tr data-branch="beta">
        <td><a href="/depot/732/history/?changeid=M:2222222222">Manifest</a></td>
      </tr>
    </table>"#;
    let entries = parse_depot_manifest_html(html).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].depot_id, "731");
    assert_eq!(entries[0].manifest_id, "1234567890");
    assert_eq!(entries[0].branch.as_deref(), Some("public"));
    assert_eq!(entries[0].date.as_deref(), Some("Mon Jan 1 2024"));
    assert_eq!(entries[1].depot_id, "732");
    assert_eq!(entries[1].branch.as_deref(), Some("beta"));
    assert_eq!(entries[1].date, None);
}

#[test]
fn falls_back_to_history_links_without_a_table() {
    let html = r#"<div>
      <a href="/depot/731/history/?changeid=M:555">one</a>
      <a href="/depot/731/history/?changeid=M:555">dup</a>
      <a href="/depot/732/history/?changeid=M:666">two</a>
    </div>"#;
    let entries = parse_depot_manifest_html(html).unwrap();
    assert_eq!(entries, vec![entry("731", "555"), entry("732", "666")]);
}

#[test]
fn falls_back_to_first_depot_and_changeid() {
    let html = "<p>Depot 731 &mdash; latest changeid=M:999 found</p>";
    let entries = parse_depot_manifest_html(html).unwrap();
    assert_eq!(entries, vec![entry("731", "999")]);

    let attr_html = r#"<div data-depotid="731">ManifestID: 731 9876543210</div>"#;
    let entries = parse_depot_manifest_html(attr_html).unwrap();
    assert_eq!(entries, vec![entry("731", "9876543210")]);

    let slash_html = r#"<span>/depot/440/</span><p>ManifestID 888888888</p>"#;
    let entries = parse_depot_manifest_html(slash_html).unwrap();
    assert_eq!(entries, vec![entry("440", "888888888")]);
}

#[test]
fn rejects_empty_html_and_html_without_ids() {
    assert!(matches!(
        parse_depot_manifest_html(""),
        Err(ImportError::EmptyHtml)
    ));
    assert!(matches!(
        parse_depot_manifest_html("   \n "),
        Err(ImportError::EmptyHtml)
    ));
    assert!(matches!(
        parse_depot_manifest_html("<html>nothing here</html>"),
        Err(ImportError::NoDepotId)
    ));
    assert!(matches!(
        parse_depot_manifest_html("<p>Depot 731 only</p>"),
        Err(ImportError::NoManifestId)
    ));
}

#[test]
fn unescapes_html_entities_before_parsing() {
    let html = r#"<a href="/depot/731/history/?changeid=M:777&amp;x=1">link</a>"#;
    let entries = parse_depot_manifest_html(html).unwrap();
    assert_eq!(entries, vec![entry("731", "777")]);
}

#[test]
fn file_groups_dedupe_across_files_and_flag_single_depot_choices() {
    let tmp = TempDir::new("html-files");
    let first = tmp.path().join("first.html");
    let second = tmp.path().join("second.html");
    let broken = tmp.path().join("broken.html");

    fs::write(
        &first,
        r#"<a href="/depot/731/history/?changeid=M:111">a</a>
           <a href="/depot/731/history/?changeid=M:222">b</a>"#,
    )
    .unwrap();
    fs::write(
        &second,
        r#"<a href="/depot/731/history/?changeid=M:111">dup</a>
           <a href="/depot/732/history/?changeid=M:333">c</a>"#,
    )
    .unwrap();
    fs::write(&broken, "no depot in here").unwrap();

    let groups = parse_depot_manifest_html_files(&[first, second, broken]).unwrap();
    assert_eq!(groups.len(), 2);

    let group = &groups[0];
    assert_eq!(group.label, "first.html");
    assert_eq!(group.date, "Imported");
    assert_eq!(group.branch, "manual");
    assert_eq!(group.source, "Imported HTML");
    assert!(group.single_depot_choices);
    assert_eq!(group.entries.len(), 2);

    let group = &groups[1];
    assert_eq!(group.label, "second.html");
    assert!(!group.single_depot_choices);
    assert_eq!(group.entries, vec![entry("732", "333")]);
}

#[test]
fn flatten_and_format_entries() {
    let tmp = TempDir::new("html-flatten");
    let file = tmp.path().join("list.html");
    fs::write(
        &file,
        r#"<a href="/depot/731/history/?changeid=M:111">a</a>
           <a href="/depot/732/history/?changeid=M:333">c</a>"#,
    )
    .unwrap();
    let groups = parse_depot_manifest_html_files(&[file]).unwrap();
    let flat = flatten_manifest_groups(&groups);
    assert_eq!(flat, vec![entry("731", "111"), entry("732", "333")]);
    assert_eq!(format_manifest_entries(&flat), "731=111\n732=333");
}
