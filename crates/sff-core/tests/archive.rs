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

//! Integration tests for archive helpers ported from `sff/zip.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;

use common::TempDir;
use sff_core::archive::{
    ArchiveError, extract_archive_with_tools, extract_manifests_from_zip_bytes,
    read_lua_from_zip_bytes, read_nth_file_from_zip_bytes, safe_extract_zip,
    safe_extract_zip_with_password, sanitize_member_path, zip_folder,
};
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

fn build_zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in members {
        if name.ends_with('/') {
            writer.add_directory(*name, options).unwrap();
        } else {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

fn zip_member_names(bytes: &[u8]) -> Vec<String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut names = Vec::new();
    for index in 0..archive.len() {
        names.push(archive.by_index(index).unwrap().name().unwrap().to_string());
    }
    names
}

fn read_zip_member(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name(name).unwrap();
    let mut out = Vec::new();
    file.read_to_end(&mut out).unwrap();
    out
}

#[test]
fn sanitize_normalizes_separators_and_rejects_traversal() {
    assert_eq!(
        sanitize_member_path("Folder\\file.dll").as_deref(),
        Some("Folder/file.dll")
    );
    assert_eq!(sanitize_member_path("./a//b/").as_deref(), Some("a/b"));
    assert_eq!(sanitize_member_path("a/b/").as_deref(), Some("a/b"));
    assert_eq!(sanitize_member_path("a/../b"), None);
    assert_eq!(sanitize_member_path("..\\evil.dll"), None);
    assert_eq!(sanitize_member_path(""), None);
    assert_eq!(sanitize_member_path("."), None);
    assert_eq!(sanitize_member_path("/"), None);
    assert_eq!(sanitize_member_path(r"A:\A").as_deref(), Some("A"));
    assert_eq!(sanitize_member_path("A:"), None);
    assert!(sanitize_member_path(r"C:\evil\file.dll").is_some());
}

#[test]
fn read_lua_from_zip_returns_first_lua_as_utf8() {
    let bytes = build_zip(&[
        ("readme.txt", b"ignore me"),
        ("first.lua", b"addappid(730)"),
        ("second.lua", b"addappid(440)"),
    ]);
    assert_eq!(
        read_lua_from_zip_bytes(&bytes).unwrap().as_deref(),
        Some("addappid(730)")
    );

    let no_lua = build_zip(&[("readme.txt", b"nothing")]);
    assert_eq!(read_lua_from_zip_bytes(&no_lua).unwrap(), None);

    let bad = build_zip(&[("bad.lua", &[0xff, 0xfe, 0x00])]);
    assert!(matches!(
        read_lua_from_zip_bytes(&bad),
        Err(ArchiveError::InvalidUtf8)
    ));
}

#[test]
fn read_lua_rejects_non_zip_bytes() {
    assert!(matches!(
        read_lua_from_zip_bytes(b"not a zip"),
        Err(ArchiveError::Zip(_))
    ));
}

#[test]
fn extract_manifests_writes_depotcache_and_staging() {
    let bytes = build_zip(&[
        ("sub/app_730.manifest", b"manifest-one"),
        ("readme.txt", b"ignore"),
        ("nested/deep/app_440.manifest", b"manifest-two"),
    ]);
    let tmp = TempDir::new("manifests");
    let depotcache = tmp.path().join("depotcache");
    let staging = tmp.path().join("manifests");

    let written = extract_manifests_from_zip_bytes(&bytes, &depotcache, Some(&staging)).unwrap();
    assert_eq!(written, vec!["app_730.manifest", "app_440.manifest"]);
    assert_eq!(
        fs::read(depotcache.join("app_730.manifest")).unwrap(),
        b"manifest-one"
    );
    assert_eq!(
        fs::read(staging.join("app_440.manifest")).unwrap(),
        b"manifest-two"
    );
    assert!(!depotcache.join("readme.txt").exists());
}

#[test]
fn extract_manifests_without_staging_skips_it() {
    let bytes = build_zip(&[("app_730.manifest", b"one")]);
    let tmp = TempDir::new("manifests-nostaging");
    let depotcache = tmp.path().join("depotcache");
    let written = extract_manifests_from_zip_bytes(&bytes, &depotcache, None).unwrap();
    assert_eq!(written, vec!["app_730.manifest"]);
    assert_eq!(
        fs::read(depotcache.join("app_730.manifest")).unwrap(),
        b"one"
    );
}

#[test]
fn extract_manifests_rejects_corrupt_archives() {
    let tmp = TempDir::new("manifests-bad");
    assert!(matches!(
        extract_manifests_from_zip_bytes(b"junk", &tmp.path().join("dc"), None),
        Err(ArchiveError::Zip(_))
    ));
}

#[test]
fn zip_folder_round_trips_relative_names() {
    let tmp = TempDir::new("zipfolder");
    let source = tmp.path().join("source");
    fs::create_dir_all(source.join("sub")).unwrap();
    fs::write(source.join("a.txt"), b"alpha").unwrap();
    fs::write(source.join("sub").join("b.txt"), b"beta").unwrap();

    let output = tmp.path().join("out.zip");
    zip_folder(&source, &output).unwrap();
    let bytes = fs::read(&output).unwrap();
    let mut names = zip_member_names(&bytes);
    names.sort();
    assert_eq!(names, vec!["a.txt", "sub/b.txt"]);
    assert_eq!(read_zip_member(&bytes, "sub/b.txt"), b"beta");
}

#[test]
fn safe_extract_zip_skips_traversal_and_normalizes_names() {
    let bytes = build_zip(&[
        ("../evil.txt", b"escape"),
        ("ok/good.txt", b"good"),
        ("win\\style.txt", b"style"),
        ("./dot.txt", b"dot"),
        ("empty/", b""),
    ]);
    let tmp = TempDir::new("safe-extract");
    let dest = tmp.path().join("dest");

    let written = safe_extract_zip(&bytes, &dest).unwrap();
    assert_eq!(written, vec!["ok/good.txt", "win/style.txt", "dot.txt"]);
    assert_eq!(fs::read(dest.join("ok/good.txt")).unwrap(), b"good");
    assert_eq!(fs::read(dest.join("win/style.txt")).unwrap(), b"style");
    assert_eq!(fs::read(dest.join("dot.txt")).unwrap(), b"dot");
    assert!(!tmp.path().join("evil.txt").exists());
    assert!(!dest.join("../evil.txt").exists());
    assert!(dest.join("empty").is_dir());
}

#[test]
fn safe_extract_zip_rejects_corrupt_archives() {
    let tmp = TempDir::new("safe-extract-bad");
    assert!(matches!(
        safe_extract_zip(b"nope", &tmp.path().join("dest")),
        Err(ArchiveError::Zip(_))
    ));
}

#[test]
fn sanitize_keeps_backslashless_paths_unchanged() {
    assert_eq!(
        sanitize_member_path("depotcache/appmanifest_730.acf").as_deref(),
        Some("depotcache/appmanifest_730.acf")
    );
}

#[test]
fn read_nth_file_returns_member_or_none_for_bad_zip() {
    let zipped = build_zip(&[("first.bin", b"ONE"), ("second.bin", b"TWO")]);
    assert_eq!(
        read_nth_file_from_zip_bytes(0, &zipped).unwrap(),
        Some(b"ONE".to_vec())
    );
    assert_eq!(
        read_nth_file_from_zip_bytes(1, &zipped).unwrap(),
        Some(b"TWO".to_vec())
    );
    assert_eq!(read_nth_file_from_zip_bytes(2, &zipped).unwrap(), None);
    assert_eq!(read_nth_file_from_zip_bytes(0, b"not a zip").unwrap(), None);
}

#[test]
fn password_protected_zip_extracts_with_correct_password_only() {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .with_aes_encryption(AesMode::Aes256, "secret");
    writer.start_file("locked.txt", options).unwrap();
    writer.write_all(b"hidden-data").unwrap();
    let bytes = writer.finish().unwrap().into_inner();

    let tmp = TempDir::new("zip-password");
    let dest = tmp.path().join("dest");
    let written = safe_extract_zip_with_password(&bytes, &dest, "secret").unwrap();
    assert_eq!(written, vec!["locked.txt"]);
    assert_eq!(fs::read(dest.join("locked.txt")).unwrap(), b"hidden-data");

    let wrong_dest = tmp.path().join("wrong");
    assert!(safe_extract_zip_with_password(&bytes, &wrong_dest, "wrong").is_err());

    let plain = build_zip(&[("plain.txt", b"plain")]);
    let plain_dest = tmp.path().join("plain");
    let written = safe_extract_zip_with_password(&plain, &plain_dest, "ignored").unwrap();
    assert_eq!(written, vec!["plain.txt"]);
}

#[test]
fn archive_extraction_dispatches_zip_tar_bz2_7z_and_rar() {
    let tmp = TempDir::new("archive-tools");
    let no_log = |_: &str| {};

    let zip_bytes = build_zip(&[("folder/hello.txt", b"hello")]);
    let zip_path = tmp.path().join("bundle.zip");
    fs::write(&zip_path, &zip_bytes).unwrap();
    let zip_dest = tmp.path().join("zip-dest");
    let no_which = |_: &str| None;
    let no_run = |_: &[String]| -> Result<bool, String> { Ok(false) };
    let written =
        extract_archive_with_tools(&zip_path, &zip_dest, None, &no_which, &no_run, &no_log)
            .unwrap();
    assert_eq!(written, vec!["folder/hello.txt"]);
    assert_eq!(
        fs::read(zip_dest.join("folder/hello.txt")).unwrap(),
        b"hello"
    );

    let calls = RefCell::new(Vec::new());
    let tar_path = tmp.path().join("game.tar.bz2");
    fs::write(&tar_path, b"not really bz2").unwrap();
    let tar_dest = tmp.path().join("tar-dest");
    let which_tar = |name: &str| (name == "tar").then(|| PathBuf::from("/usr/bin/tar"));
    let run = |argv: &[String]| -> Result<bool, String> {
        calls.borrow_mut().push(argv.to_vec());
        if argv[0] == "/usr/bin/tar" {
            fs::create_dir_all(tar_dest.join("game")).unwrap();
            fs::write(tar_dest.join("game").join("setup.exe"), b"exe").unwrap();
        } else if argv[0] == "/opt/7z" {
            fs::write(tmp.path().join("7z-dest").join("out.bin"), b"bin").unwrap();
        } else {
            fs::write(tmp.path().join("rar-dest").join("rar.txt"), b"rar").unwrap();
        }
        Ok(true)
    };
    let written =
        extract_archive_with_tools(&tar_path, &tar_dest, None, &which_tar, &run, &no_log).unwrap();
    assert_eq!(written, vec!["game/setup.exe"]);
    assert_eq!(
        calls.borrow()[0],
        vec![
            "/usr/bin/tar".to_string(),
            "-xjf".to_string(),
            tar_path.display().to_string(),
            "-C".to_string(),
            tar_dest.display().to_string(),
        ]
    );

    let seven_path = tmp.path().join("game.7z");
    fs::write(&seven_path, b"7z").unwrap();
    let seven_dest = tmp.path().join("7z-dest");
    fs::create_dir_all(&seven_dest).unwrap();
    let which_7z = |name: &str| (name == "7z").then(|| PathBuf::from("/opt/7z"));
    let written = extract_archive_with_tools(
        &seven_path,
        &seven_dest,
        Some("secret"),
        &which_7z,
        &run,
        &no_log,
    )
    .unwrap();
    assert_eq!(written, vec!["out.bin"]);
    let argv = calls.borrow()[1].clone();
    assert_eq!(argv[0], "/opt/7z");
    assert_eq!(argv[1], "x");
    assert!(argv.contains(&"-psecret".to_string()));
    assert!(argv.contains(&"-y".to_string()));
    assert!(argv.contains(&format!("-o{}", seven_dest.display())));
    assert!(argv.contains(&seven_path.display().to_string()));

    let rar_path = tmp.path().join("game.rar");
    fs::write(&rar_path, b"rar").unwrap();
    let rar_dest = tmp.path().join("rar-dest");
    fs::create_dir_all(&rar_dest).unwrap();
    let which_rar = |name: &str| (name == "unrar").then(|| PathBuf::from("/opt/unrar"));
    let written =
        extract_archive_with_tools(&rar_path, &rar_dest, None, &which_rar, &run, &no_log).unwrap();
    assert_eq!(written, vec!["rar.txt"]);
    let argv = calls.borrow()[2].clone();
    assert_eq!(argv[0], "/opt/unrar");
    assert_eq!(argv[1], "x");
    assert!(argv.contains(&"-y".to_string()));
    assert!(argv.contains(&rar_path.display().to_string()));
    assert!(argv.last().unwrap().ends_with(std::path::MAIN_SEPARATOR));

    let unknown = tmp.path().join("game.xz");
    fs::write(&unknown, b"xz").unwrap();
    let err = extract_archive_with_tools(
        &unknown,
        &tmp.path().join("x"),
        None,
        &no_which,
        &run,
        &no_log,
    )
    .unwrap_err();
    assert!(err.to_string().contains("unsupported archive type"));
    let missing = tmp.path().join("game.7z");
    fs::write(&missing, b"7z").unwrap();
    let err = extract_archive_with_tools(
        &missing,
        &tmp.path().join("m"),
        None,
        &no_which,
        &run,
        &no_log,
    )
    .unwrap_err();
    assert!(err.to_string().contains("archiver not found"));
    let failed = extract_archive_with_tools(
        &tar_path,
        &tmp.path().join("f"),
        None,
        &which_tar,
        &no_run,
        &no_log,
    )
    .unwrap_err();
    assert!(failed.to_string().contains("archiver failed"));
}
