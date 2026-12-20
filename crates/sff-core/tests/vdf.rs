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

//! Integration tests for VDF/ACF parsing and dumping against a real appmanifest fixture.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sff_core::vdf::{Value, Vdf, VdfError};

const ACF: &str = include_str!("fixtures/appmanifest_730.acf");

#[test]
fn parses_acf_fixture_fields() {
    let acf = Vdf::parse(ACF).unwrap();
    assert_eq!(acf.enter_str(&["AppState", "appid"]), Some("730"));
    assert_eq!(
        acf.enter_str(&["AppState", "name"]),
        Some("Counter-Strike 2")
    );
    assert_eq!(
        acf.enter_str(&["AppState", "installdir"]),
        Some("Counter-Strike Global Offensive")
    );
    assert_eq!(
        acf.enter_str(&["AppState", "MountedDepots", "732"]),
        Some("2345678901234567890")
    );
    assert_eq!(
        acf.enter_str(&["AppState", "InstalledDepots", "731", "manifest",]),
        Some("1234567890123456789")
    );
    assert!(acf.get_str("AppState").is_none());
}

#[test]
fn lookups_are_case_insensitive() {
    let acf = Vdf::parse(ACF).unwrap();
    assert_eq!(acf.enter_str(&["appstate", "APPID"]), Some("730"));
    let appstate = acf.get_block("aPpStAtE").unwrap();
    assert_eq!(appstate.get_str("Name"), Some("Counter-Strike 2"));
}

#[test]
fn skips_line_comments_and_blank_lines() {
    let doc = Vdf::parse("// header\n\n\t\"a\"\t\t\"1\" // trailing\n// end\n").unwrap();
    assert_eq!(doc.get_str("a"), Some("1"));
}

#[test]
fn unescapes_quoted_values() {
    let doc = Vdf::parse(r#""k" "a\"b\\c\td\ne""#).unwrap();
    let expected = concat!("a\"b\\c", "\t", "d\n", "e");
    assert_eq!(doc.get_str("k"), Some(expected));
}

#[test]
fn parses_bare_tokens() {
    let doc = Vdf::parse("\"a\" bare\nb \"2\"\n\"block\" { raw 1 }\n").unwrap();
    assert_eq!(doc.get_str("a"), Some("bare"));
    assert_eq!(doc.get_str("b"), Some("2"));
    assert_eq!(doc.enter_str(&["block", "raw"]), Some("1"));
}

#[test]
fn parses_utf8_bom_and_crlf() {
    let doc = Vdf::parse("\u{feff}\"a\"\t\t\"1\"\r\n\"b\"\t\t\"2\"\r\n").unwrap();
    assert_eq!(doc.get_str("a"), Some("1"));
    assert_eq!(doc.get_str("b"), Some("2"));
}

#[test]
fn keeps_first_match_for_duplicate_keys() {
    let doc = Vdf::parse("\"a\" \"1\"\n\"a\" \"2\"\n").unwrap();
    assert_eq!(doc.get_str("a"), Some("1"));
}

#[test]
fn reports_unclosed_block_at_opening_line() {
    let err = Vdf::parse("\"a\"\n{\n\t\"b\" \"1\"\n").unwrap_err();
    assert_eq!(err, VdfError::UnclosedBlock { line: 2 });
    assert_eq!(err.to_string(), "unclosed block opened at line 2");
}

#[test]
fn reports_unterminated_string() {
    let err = Vdf::parse("\"a\"\n\"b\n").unwrap_err();
    assert_eq!(err, VdfError::UnexpectedEof { line: 2 });
    assert_eq!(err.to_string(), "unexpected end of input at line 2");
}

#[test]
fn reports_missing_value() {
    assert_eq!(
        Vdf::parse("\"a\"\n{\n\t\"b\"\n}\n").unwrap_err(),
        VdfError::MissingValue { line: 4 }
    );
    assert_eq!(
        Vdf::parse("\"a\"").unwrap_err(),
        VdfError::MissingValue { line: 1 }
    );
}

#[test]
fn reports_unexpected_closing_brace() {
    assert_eq!(
        Vdf::parse("}\n").unwrap_err(),
        VdfError::UnexpectedBrace { line: 1 }
    );
}

#[test]
fn dumps_acf_style_tabs_and_nesting() {
    let doc = Vdf::parse("\"AppState\" { \"appid\" \"730\" \"MountedDepots\" { \"731\" \"1\" } }")
        .unwrap();
    let expected = concat!(
        "\"AppState\"\n",
        "{\n",
        "\t\"appid\"\t\t\"730\"\n",
        "\t\"MountedDepots\"\n",
        "\t{\n",
        "\t\t\"731\"\t\t\"1\"\n",
        "\t}\n",
        "}\n",
    );
    assert_eq!(doc.dump(), expected);
}

#[test]
fn round_trips_fixture_through_dump() {
    let parsed = Vdf::parse(ACF).unwrap();
    let dumped = parsed.dump();
    let fixture = ACF.replace("\r\n", "\n");
    assert_eq!(dumped, fixture);
    assert_eq!(Vdf::parse(&dumped).unwrap(), parsed);
}

#[test]
fn re_escapes_quotes_and_backslashes_on_dump() {
    let doc = Vdf::parse("\"k\" \"a\\\"b\\\\c\"\n").unwrap();
    assert_eq!(doc.dump(), "\"k\"\t\t\"a\\\"b\\\\c\"\n");
}

#[test]
fn entries_preserve_file_order_and_values() {
    let doc = Vdf::parse("\"z\" \"1\"\n\"a\" { \"b\" \"2\" }\n\"z\" \"3\"\n").unwrap();
    let entries = doc.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].0, "z");
    assert_eq!(entries[0].1, Value::Str("1".to_string()));
    assert_eq!(entries[1].0, "a");
    assert!(matches!(entries[1].1, Value::Block(_)));
    assert_eq!(entries[2].0, "z");
    assert_eq!(entries[2].1, Value::Str("3".to_string()));
}

#[test]
fn set_str_updates_existing_value_in_place() {
    let mut doc = Vdf::parse("\"a\" \"1\"\n\"b\" \"2\"\n").unwrap();
    doc.set_str("a", "9");
    assert_eq!(doc.dump(), "\"a\"\t\t\"9\"\n\"b\"\t\t\"2\"\n");
}

#[test]
fn set_str_appends_when_key_missing() {
    let mut doc = Vdf::parse("\"a\" \"1\"\n").unwrap();
    doc.set_str("c", "3");
    assert_eq!(doc.dump(), "\"a\"\t\t\"1\"\n\"c\"\t\t\"3\"\n");
}

#[test]
fn ensure_block_returns_existing_or_creates_empty_block() {
    let mut doc = Vdf::parse("\"apps\" { \"1\" \"1\" }\n").unwrap();
    doc.ensure_block("apps").set_str("2", "1");
    assert_eq!(doc.enter_str(&["apps", "2"]), Some("1"));
    assert_eq!(doc.enter_str(&["apps", "1"]), Some("1"));
    doc.ensure_block("extra").set_str("k", "v");
    assert_eq!(doc.enter_str(&["extra", "k"]), Some("v"));
}

#[test]
fn set_block_replaces_existing_or_appends_new() {
    let mut doc =
        Vdf::parse("\"AppState\"\n{\n\t\"StateFlags\"\t\t\"1\"\n}\n\"Other\"\t\t\"x\"\n").unwrap();
    let mut block = Vdf::default();
    block.set_str("name", "Game");
    doc.set_block("AppState", block);
    assert_eq!(doc.enter_str(&["AppState", "name"]), Some("Game"));
    assert_eq!(doc.enter_str(&["AppState", "StateFlags"]), None);
    assert_eq!(doc.get_str("Other"), Some("x"));

    let mut extra = Vdf::default();
    extra.set_str("k", "v");
    doc.set_block("Extra", extra);
    assert_eq!(doc.enter_str(&["Extra", "k"]), Some("v"));
    assert_eq!(doc.dump().matches("\"AppState\"").count(), 1);
}

#[test]
fn remove_deletes_every_matching_entry() {
    let mut doc = Vdf::parse("\"a\" \"1\"\n\"b\" \"2\"\n\"a\" \"3\"\n").unwrap();
    assert!(doc.remove("A"));
    assert!(!doc.remove("a"));
    assert_eq!(doc.dump(), "\"b\"\t\t\"2\"\n");
}
