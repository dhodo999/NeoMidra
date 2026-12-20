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

//! Integration tests for AppState bitflags and ACF field access.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sff_core::acf::{Acf, AppState};
use sff_core::vdf::{Vdf, VdfError};

const ACF: &str = include_str!("fixtures/appmanifest_730.acf");

#[test]
fn parses_fixture_fields() {
    let acf = Acf::parse(ACF).unwrap();
    assert_eq!(acf.name(), Some("Counter-Strike 2"));
    assert_eq!(acf.app_id(), Some(730));
    assert_eq!(acf.state(), Some(AppState::FULLY_INSTALLED));
    assert_eq!(acf.install_dir(), "Counter-Strike Global Offensive");
    assert!(!acf.needs_update());
}

#[test]
fn mounted_depots_keep_file_order() {
    let acf = Acf::parse(ACF).unwrap();
    assert_eq!(
        acf.mounted_depots(),
        vec![
            ("731", "1234567890123456789"),
            ("732", "2345678901234567890"),
        ]
    );
}

#[test]
fn needs_update_reads_the_update_required_bit() {
    let with = |flags: &str| {
        Acf::parse(&format!(
            "\"AppState\"\n{{\n\t\"StateFlags\"\t\t\"{flags}\"\n}}\n"
        ))
        .unwrap()
        .needs_update()
    };
    assert!(with("2"));
    assert!(with("6"));
    assert!(!with("4"));
    assert!(!with("0"));
}

#[test]
fn app_id_and_state_require_digits() {
    let acf =
        Acf::parse("\"AppState\"\n{\n\t\"appid\"\t\t\"730abc\"\n\t\"StateFlags\"\t\t\"nope\"\n}\n")
            .unwrap();
    assert_eq!(acf.app_id(), None);
    assert_eq!(acf.state(), None);
    assert!(!acf.needs_update());
}

#[test]
fn missing_fields_use_empty_defaults() {
    let acf = Acf::parse("\"AppState\"\n{\n\t\"appid\"\t\t\"10\"\n}\n").unwrap();
    assert_eq!(acf.name(), None);
    assert_eq!(acf.install_dir(), "");
    assert_eq!(acf.state(), None);
    assert!(acf.mounted_depots().is_empty());
}

#[test]
fn non_acf_documents_yield_empty_defaults() {
    let acf = Acf::parse("\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"/x\"\n\t}\n}\n")
        .unwrap();
    assert_eq!(acf.name(), None);
    assert_eq!(acf.app_id(), None);
    assert_eq!(acf.state(), None);
    assert_eq!(acf.install_dir(), "");
    assert!(!acf.needs_update());
    assert!(acf.mounted_depots().is_empty());
}

#[test]
fn from_vdf_reuses_a_parsed_tree() {
    let acf = Acf::from_vdf(Vdf::parse(ACF).unwrap());
    assert_eq!(acf.app_id(), Some(730));
}

#[test]
fn parse_errors_propagate() {
    assert_eq!(
        Acf::parse("\"AppState\"\n{\n").unwrap_err(),
        VdfError::UnclosedBlock { line: 2 }
    );
}

#[test]
fn state_flag_values_match_steam() {
    assert_eq!(AppState::INVALID.bits(), 0);
    assert_eq!(AppState::UNINSTALLED.bits(), 1);
    assert_eq!(AppState::UPDATE_REQUIRED.bits(), 2);
    assert_eq!(AppState::FULLY_INSTALLED.bits(), 4);
    assert_eq!(AppState::ENCRYPTED.bits(), 8);
    assert_eq!(AppState::LOCKED.bits(), 16);
    assert_eq!(AppState::FILES_MISSING.bits(), 32);
    assert_eq!(AppState::APP_RUNNING.bits(), 64);
    assert_eq!(AppState::FILES_CORRUPT.bits(), 128);
    assert_eq!(AppState::UPDATE_RUNNING.bits(), 256);
    assert_eq!(AppState::UPDATE_PAUSED.bits(), 512);
    assert_eq!(AppState::UPDATE_STARTED.bits(), 1024);
    assert_eq!(AppState::UNINSTALLING.bits(), 2048);
    assert_eq!(AppState::BACKUP_RUNNING.bits(), 4096);
    assert_eq!(AppState::RECONFIGURING.bits(), 65_536);
    assert_eq!(AppState::VALIDATING.bits(), 131_072);
    assert_eq!(AppState::ADDING_FILES.bits(), 262_144);
    assert_eq!(AppState::PREALLOCATING.bits(), 524_288);
    assert_eq!(AppState::DOWNLOADING.bits(), 1_048_576);
    assert_eq!(AppState::STAGING.bits(), 2_097_152);
    assert_eq!(AppState::COMMITTING.bits(), 4_194_304);
    assert_eq!(AppState::UPDATE_STOPPING.bits(), 8_388_608);
    assert_eq!(AppState::RESERVED1.bits(), 16_777_216);
    assert_eq!(AppState::RESERVED2.bits(), 33_554_432);
}

#[test]
fn state_flags_combine_and_test_bits() {
    let combined = AppState::FULLY_INSTALLED | AppState::UPDATE_REQUIRED;
    assert_eq!(combined.bits(), 6);
    assert!(combined.contains(AppState::UPDATE_REQUIRED));
    assert!(combined.contains(AppState::FULLY_INSTALLED));
    assert!(!combined.contains(AppState::UNINSTALLED));
    assert!(combined.contains(AppState::INVALID));
    assert!(AppState::INVALID.is_empty());
    assert!(!combined.is_empty());
    assert_eq!(AppState::from_bits(4), AppState::FULLY_INSTALLED);
}

#[test]
fn installed_depots_keep_file_order_and_skip_blocks() {
    let acf = Acf::parse(
        "\"AppState\"\n{\n\t\"InstalledDepots\"\n\t{\n\t\t\"731\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"555\"\n\t\t}\n\t\t\"732\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"666\"\n\t\t}\n\t\t\"bad\"\n\t\t\"not-a-block\"\n\t}\n}\n",
    )
    .unwrap();
    assert_eq!(acf.installed_depots(), vec![("731", "555"), ("732", "666")]);
}
