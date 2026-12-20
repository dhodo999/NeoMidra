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

//! Tests for small ported helpers (`ini_config`, `older_version`,
//! `single_instance`, `sls.py` pure managers).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::fs;

use common::TempDir;
use serde_json::json;
use sff_core::ini_config::edit_ini_option;
use sff_core::older_version::{effective_quiet, is_quiet_setting, steamdb_depots_url};
use sff_core::single_instance::{
    CONNECT_TIMEOUT_MS, InstanceMessage, InstanceTransport, SERVER_NAME, dispatch_instance_message,
    format_instance_message, parse_instance_message, serve_instance_messages,
};
use sff_core::sls_manager::{
    DlcAdditions, collect_lua_dlc_additions, dlc_count, filter_lua_dlc_ids, known_depot_ids,
    parse_ids_input,
};

#[test]
fn ini_config_edits_option_preserving_other_lines() {
    let dir = TempDir::new("ini_config");
    let ini = dir.path().join("config.ini");
    fs::write(
        &ini,
        "# header comment\r\n[Section]\r\nKey = old   # keep comment\r\nOther=keep\r\n\r\n[Other]\r\nKey=untouched\r\n",
    )
    .unwrap();
    let result = edit_ini_option(&ini, "Section", "Key", &|value| {
        assert_eq!(value, "old");
        "new-value".to_string()
    })
    .unwrap();
    assert_eq!(result.as_deref(), Some("new-value"));
    let text = fs::read_to_string(&ini).unwrap();
    assert!(text.contains("# header comment\r\n"));
    assert!(text.contains("Key = new-value   # keep comment\r\n"));
    assert!(text.contains("Other=keep\r\n"));
    assert!(text.contains("[Other]\r\nKey=untouched\r\n"));

    let missing =
        edit_ini_option(&ini, "Section", "Missing", &|value| value.to_uppercase()).unwrap();
    assert_eq!(missing, None);
    let missing_section = edit_ini_option(&ini, "Nope", "Key", &|_| "x".to_string()).unwrap();
    assert_eq!(missing_section, None);
    let other = edit_ini_option(&ini, "Other", "Key", &|value| format!("{value}!")).unwrap();
    assert_eq!(other.as_deref(), Some("untouched!"));
    let text = fs::read_to_string(&ini).unwrap();
    assert!(text.contains("[Other]\r\nKey=untouched!\r\n"));
}

#[test]
fn older_version_builds_url_and_reads_quiet_setting() {
    assert_eq!(
        steamdb_depots_url("730"),
        "https://steamdb.info/app/730/depots/"
    );
    assert!(is_quiet_setting(Some("TRUE")));
    assert!(is_quiet_setting(Some(" 1 ")));
    assert!(is_quiet_setting(Some("yes")));
    assert!(!is_quiet_setting(Some("false")));
    assert!(!is_quiet_setting(None));
    assert!(effective_quiet(true, None));
    assert!(effective_quiet(false, Some("Yes")));
    assert!(!effective_quiet(false, Some("0")));
}

#[test]
fn single_instance_messages_and_dispatch() {
    assert_eq!(SERVER_NAME, "SteaMidra-v1");
    assert_eq!(CONNECT_TIMEOUT_MS, 1000);
    assert_eq!(parse_instance_message("SHOW"), InstanceMessage::Show);
    assert_eq!(parse_instance_message(" other \n"), InstanceMessage::Show);
    assert_eq!(
        parse_instance_message(" FILE:/tmp/a b.sav \n"),
        InstanceMessage::File("/tmp/a b.sav".to_string())
    );
    assert_eq!(format_instance_message(&InstanceMessage::Show), "SHOW");
    assert_eq!(
        format_instance_message(&InstanceMessage::File("/x".to_string())),
        "FILE:/x"
    );
    let shown = RefCell::new(0usize);
    let files = RefCell::new(Vec::new());
    let on_show = || *shown.borrow_mut() += 1;
    let on_file = |path: &str| files.borrow_mut().push(path.to_string());
    dispatch_instance_message("SHOW", &on_show, Some(&on_file));
    dispatch_instance_message("FILE:/tmp/save", &on_show, Some(&on_file));
    dispatch_instance_message("FILE:/tmp/no-handler", &on_show, None);
    assert_eq!(*shown.borrow(), 2);
    assert_eq!(*files.borrow(), vec!["/tmp/save".to_string()]);
}

#[test]
fn sls_dlc_helpers_count_and_collect() {
    assert_eq!(dlc_count(&json!({})), 0);
    assert_eq!(dlc_count(&json!({"extended": {"listofdlc": "1,2,3"}})), 3);
    assert_eq!(
        dlc_count(&json!({"extended": {"listofdlc": "10, , 20 ,"}})),
        2
    );
    assert_eq!(dlc_count(&json!({"extended": {"listofdlc": ""}})), 0);

    let app_info = json!({
        "common": {"name": "Base Game"},
        "depots": {
            "11": {"name": "Depot 11"},
            "12": {"dlcappid": "1001", "name": "Depot DLC"},
            "13": {"dlcappid": 1002},
            "14": {"dlcappid": "1001"},
            "abc": {"name": "Weird"}
        }
    });
    let known = known_depot_ids(&app_info);
    assert_eq!(
        known,
        ["11", "12", "13", "14"]
            .into_iter()
            .map(String::from)
            .collect()
    );
    let provider = |dlc_id: i64| -> serde_json::Value {
        if dlc_id == 1001 {
            json!({"common": {"name": "DLC One"}})
        } else {
            json!({})
        }
    };
    let additions = collect_lua_dlc_additions(&app_info, "100", &provider);
    assert_eq!(additions.ids, vec![100, 1001, 1002]);
    assert_eq!(additions.known_depot_ids, known);
    assert!(additions.dlc_data.is_empty());

    let many = (1..=64)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let big_info = json!({
        "extended": {"listofdlc": many},
        "common": {"name": "Base Game"},
        "depots": {
            "12": {"dlcappid": "1001", "name": "Depot DLC"},
            "13": {"dlcappid": "1002"},
            "14": {"dlcappid": "1001"}
        }
    });
    let big = collect_lua_dlc_additions(&big_info, "100", &provider);
    assert_eq!(big.ids, vec![100, 1001, 1002]);
    assert_eq!(
        big.dlc_data,
        vec![
            ("100".to_string(), "1001".to_string(), "DLC One".to_string()),
            (
                "100".to_string(),
                "1002".to_string(),
                "Base Game".to_string()
            ),
            ("100".to_string(), "1001".to_string(), "DLC One".to_string()),
        ]
    );

    assert_eq!(
        filter_lua_dlc_ids(&[100, 12, 1001, 13], "100", &known),
        vec![100, 1001]
    );
    assert_eq!(parse_ids_input("10 20 abc 30\t-5"), vec![10, 20, 30]);
    let _ = DlcAdditions {
        ids: vec![],
        known_depot_ids: Default::default(),
        dlc_data: vec![],
    };
}

#[test]
fn sls_get_local_ids_reads_config_yaml_and_tolerates_missing() {
    let dir = TempDir::new("sls-local-ids");
    let config = dir.path().join("config.yaml");
    assert!(sff_core::sls_manager::get_local_ids(&config).is_empty());
    fs::write(
        &config,
        "AdditionalApps:\n  - 730\n  - \"440\"\n  - bad\nConfig:\n  SafeMode: false\n",
    )
    .unwrap();
    assert_eq!(
        sff_core::sls_manager::get_local_ids(&config),
        vec![730, 440]
    );
    fs::write(&config, "AdditionalApps: [10, 20]\n").unwrap();
    assert_eq!(sff_core::sls_manager::get_local_ids(&config), vec![10, 20]);
    fs::write(&config, "AdditionalApps:\n").unwrap();
    assert!(sff_core::sls_manager::get_local_ids(&config).is_empty());
    fs::write(&config, "not: [valid").unwrap();
    assert!(sff_core::sls_manager::get_local_ids(&config).is_empty());
}

#[test]
fn single_instance_server_loop_dispatches_until_stopped() {
    struct ScriptedTransport {
        messages: RefCell<Vec<Option<String>>>,
    }
    impl InstanceTransport for ScriptedTransport {
        fn accept_message(&self, timeout_ms: u32) -> Option<String> {
            assert_eq!(timeout_ms, CONNECT_TIMEOUT_MS);
            self.messages.borrow_mut().remove(0)
        }
    }
    let transport = ScriptedTransport {
        messages: RefCell::new(vec![
            Some("SHOW".to_string()),
            Some("FILE:/tmp/save".to_string()),
            None,
        ]),
    };
    let checks = RefCell::new(0usize);
    let stop = || {
        *checks.borrow_mut() += 1;
        *checks.borrow() > 3
    };
    let shown = RefCell::new(0usize);
    let files = RefCell::new(Vec::new());
    let on_show = || *shown.borrow_mut() += 1;
    let on_file = |path: &str| files.borrow_mut().push(path.to_string());
    let handled = serve_instance_messages(&transport, &stop, &on_show, Some(&on_file));
    assert_eq!(handled, 2);
    assert_eq!(*shown.borrow(), 1);
    assert_eq!(*files.borrow(), vec!["/tmp/save".to_string()]);
}
