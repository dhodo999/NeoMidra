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

//! Integration tests for the YAML wrapper (port of `sff/core/storage/yaml.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use serde_json::json;
use sff_core::yaml::{
    YamlError, YamlParser, parse_yaml, read_yaml_file, to_yaml_string, write_yaml_file,
};

#[test]
fn parse_yaml_reads_scalars_sequences_and_nested_maps() {
    let parsed = parse_yaml(
        "AdditionalApps:\n  - 730\n  - 440\nConfig:\n  SafeMode: false\n  Count: 10\n  Name: \"SLS\"\nList:\n  - a\n  - b\nEmpty:\n",
    )
    .unwrap();
    assert_eq!(parsed["AdditionalApps"], json!([730, 440]));
    assert_eq!(parsed["Config"]["SafeMode"], json!(false));
    assert_eq!(parsed["Config"]["Count"], json!(10));
    assert_eq!(parsed["Config"]["Name"], json!("SLS"));
    assert_eq!(parsed["List"], json!(["a", "b"]));
    assert_eq!(parsed["Empty"], serde_json::Value::Null);
}

#[test]
fn parse_yaml_reports_syntax_errors() {
    let error = parse_yaml("key: [unclosed").unwrap_err();
    assert!(matches!(error, YamlError::Parse(_)));
    assert!(!error.to_string().is_empty());
}

#[test]
fn yaml_string_round_trips_values() {
    let value = json!({
        "AdditionalApps": [730, 440],
        "Config": {"SafeMode": false, "Name": "SLS", "Nested": {"Value": 1}},
    });
    let text = to_yaml_string(&value).unwrap();
    assert!(text.contains("AdditionalApps"));
    assert_eq!(parse_yaml(&text).unwrap(), value);
}

#[test]
fn yaml_parser_reads_and_writes_files() {
    let tmp = TempDir::new("yaml");
    let path = tmp.path().join("config.yaml");
    let parser = YamlParser::new(&path);
    assert_eq!(parser.path(), path.as_path());
    assert_eq!(parser.read(), None);
    assert!(parser.read_result().is_err());

    let value = json!({"AdditionalApps": [480], "Config": {"SafeMode": true}});
    parser.write(&value).unwrap();
    assert_eq!(parser.read().unwrap(), value);
    assert_eq!(parser.read_result().unwrap(), value);
    assert!(!path.with_extension("yaml.tmp").exists());

    parser
        .write(&json!({"AdditionalApps": [480, 730]}))
        .unwrap();
    assert_eq!(
        parser.read().unwrap(),
        json!({"AdditionalApps": [480, 730]})
    );
}

#[test]
fn read_yaml_file_handles_missing_and_corrupt_files() {
    let tmp = TempDir::new("yaml-io");
    let missing = tmp.path().join("missing.yaml");
    assert!(matches!(read_yaml_file(&missing), Err(YamlError::Io(_))));

    let corrupt = tmp.path().join("corrupt.yaml");
    fs::write(&corrupt, "key: [unclosed").unwrap();
    assert!(matches!(read_yaml_file(&corrupt), Err(YamlError::Parse(_))));

    let parser = YamlParser::new(&corrupt);
    assert_eq!(parser.read(), None);
}

#[test]
fn write_yaml_file_creates_parent_directories() {
    let tmp = TempDir::new("yaml-parents");
    let path = tmp.path().join("nested").join("config.yaml");
    write_yaml_file(&path, &json!({"ok": true})).unwrap();
    assert_eq!(read_yaml_file(&path).unwrap(), json!({"ok": true}));
}
