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

//! Tests for Linux desktop shortcuts (`sff/linux/desktop_shortcuts.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::io::Cursor;

use common::{FakeHttp, TempDir};
use image::{DynamicImage, GenericImageView, ImageFormat, Rgba, RgbaImage};
use serde_json::json;
use sff_core::desktop_shortcuts::{
    SGDB_API_BASE, STEAM_CDN_HEADER, ShortcutContext, create_shortcut, detect_exec_cmd,
    fetch_icon_steam_cdn, fetch_icon_steamgriddb, install_icon, process_header_icon,
    process_icon_square, safe_filename,
};

fn png_of(columns: &[(u8, u8, u8)]) -> Vec<u8> {
    let width = columns.len() as u32;
    let image = RgbaImage::from_fn(width, 1, |x, _| {
        let (r, g, b) = columns[x as usize];
        Rgba([r, g, b, 255])
    });
    let mut bytes = Vec::new();
    DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    bytes
}

fn header_png() -> Vec<u8> {
    // 4x2: left column red, then green, blue, right column white.
    let width = 4u32;
    let height = 2u32;
    let colors = [
        (255, 0, 0, 255),
        (0, 255, 0, 255),
        (0, 0, 255, 255),
        (255, 255, 255, 255),
    ];
    let image = RgbaImage::from_fn(width, height, |x, _| {
        let (r, g, b, a) = colors[x as usize];
        Rgba([r, g, b, a])
    });
    let mut bytes = Vec::new();
    DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .unwrap();
    bytes
}

#[test]
fn safe_filenames_and_exec_command_detection() {
    assert_eq!(safe_filename("Half-Life: Alyx?"), "Half-Life_ Alyx_");
    assert_eq!(safe_filename("   "), "game");
    assert_eq!(safe_filename(""), "game");
    assert_eq!(safe_filename("ok name"), "ok name");
    assert_eq!(safe_filename("a\\b|c<d>e\"f*g"), "a_b_c_d_e_f_g");

    let tmp = TempDir::new("ds-exec");
    let flatpak_home = tmp.path().join("flatpak");
    fs::create_dir_all(
        flatpak_home
            .join(".var")
            .join("app")
            .join("com.valvesoftware.Steam"),
    )
    .unwrap();
    assert_eq!(
        detect_exec_cmd(&flatpak_home, "730"),
        "flatpak run com.valvesoftware.Steam steam://rungameid/730"
    );

    let sls_home = tmp.path().join("sls");
    let sls_dir = sls_home.join(".local").join("share").join("SLSsteam");
    fs::create_dir_all(&sls_dir).unwrap();
    fs::write(sls_dir.join("SLSsteam.so"), b"so").unwrap();
    assert_eq!(
        detect_exec_cmd(&sls_home, "730"),
        "steam steam://rungameid/730"
    );
    fs::write(sls_dir.join("library-inject.so"), b"so").unwrap();
    let expected_audit = format!(
        "{}:{}",
        sls_dir.join("library-inject.so").display(),
        sls_dir.join("SLSsteam.so").display()
    );
    assert_eq!(
        detect_exec_cmd(&sls_home, "730"),
        format!("env LD_AUDIT=\"{expected_audit}\" steam steam://rungameid/730")
    );

    let plain_home = tmp.path().join("plain");
    fs::create_dir_all(&plain_home).unwrap();
    assert_eq!(
        detect_exec_cmd(&plain_home, "10"),
        "steam steam://rungameid/10"
    );
}

#[test]
fn icon_processing_crops_and_resizes_to_256_png() {
    let mut header = Vec::new();
    let image = RgbaImage::from_fn(4, 2, |x, _| match x {
        0 => Rgba([255, 0, 0, 255]),
        1 => Rgba([0, 255, 0, 255]),
        2 => Rgba([0, 0, 255, 255]),
        _ => Rgba([255, 255, 255, 255]),
    });
    DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut header), ImageFormat::Png)
        .unwrap();
    let processed = process_header_icon(&header).unwrap();
    assert!(processed.starts_with(b"\x89PNG"));
    let decoded = image::load_from_memory(&processed).unwrap();
    assert_eq!(decoded.dimensions(), (256, 256));
    let left = decoded.get_pixel(30, 128);
    let right = decoded.get_pixel(220, 128);
    assert!(left[1] > 200 && left[0] < 50);
    assert!(right[2] > 200 && right[0] < 50);

    // Non-square inputs resize exactly like PIL's resize((256, 256)).
    let wide = png_of(&[(255, 0, 0), (0, 0, 255)]);
    let square = process_icon_square(&wide).unwrap();
    let decoded = image::load_from_memory(&square).unwrap();
    assert_eq!(decoded.dimensions(), (256, 256));
    assert!(decoded.get_pixel(10, 10)[0] > 200);
    assert!(decoded.get_pixel(240, 240)[2] > 200);
    assert!(process_header_icon(b"not an image").is_none());
    assert!(process_icon_square(b"").is_none());
}

#[test]
fn fetch_icon_helpers_handle_success_and_failures() {
    let tmp = TempDir::new("ds-fetch");
    let header = header_png();
    let cdn_url = STEAM_CDN_HEADER.replace("{appid}", "730");
    let http = FakeHttp::new().route(&cdn_url, 200, header.clone());
    let data = fetch_icon_steam_cdn(&http, "730").unwrap();
    assert_eq!(
        image::load_from_memory(&data).unwrap().dimensions(),
        (256, 256)
    );
    assert_eq!(http.requests()[0].timeout_ms, Some(15_000));
    let not_found = FakeHttp::new().route(&cdn_url, 404, "");
    assert!(fetch_icon_steam_cdn(&not_found, "730").is_none());
    let broken = FakeHttp::new().route(&cdn_url, 200, "junk");
    assert!(fetch_icon_steam_cdn(&broken, "730").is_none());
    let empty = FakeHttp::new();
    assert!(fetch_icon_steam_cdn(&empty, "730").is_none());
    let _ = tmp.path();

    let games_url = format!("{SGDB_API_BASE}/games/steam/730");
    let icons_url = format!("{SGDB_API_BASE}/icons/game/42?types=static&limit=1");
    let icon_url = "https://img.test/icon.png";
    let http_ok = FakeHttp::new()
        .route(&games_url, 200, json!({"data": {"id": 42}}).to_string())
        .route(
            &icons_url,
            200,
            json!({"data": [{"url": icon_url}]}).to_string(),
        )
        .route(icon_url, 200, header.clone());
    let icon = fetch_icon_steamgriddb(&http_ok, "730", "KEY").unwrap();
    assert_eq!(
        image::load_from_memory(&icon).unwrap().dimensions(),
        (256, 256)
    );
    let requests = http_ok.requests();
    assert!(
        requests[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer KEY")
    );
    assert_eq!(requests[1].url, icons_url);
    assert!(
        requests[2]
            .headers
            .iter()
            .all(|(k, _)| k != "Authorization")
    );
    assert_eq!(requests[0].timeout_ms, Some(15_000));

    // Each failure shape returns None.
    let no_game = FakeHttp::new().route(&games_url, 200, json!({"data": null}).to_string());
    assert!(fetch_icon_steamgriddb(&no_game, "730", "KEY").is_none());
    let no_id = FakeHttp::new().route(&games_url, 200, json!({"data": {}}).to_string());
    assert!(fetch_icon_steamgriddb(&no_id, "730", "KEY").is_none());
    let bad_games = FakeHttp::new().route(&games_url, 500, "");
    assert!(fetch_icon_steamgriddb(&bad_games, "730", "KEY").is_none());
    let no_icons = FakeHttp::new()
        .route(&games_url, 200, json!({"data": {"id": 42}}).to_string())
        .route(&icons_url, 200, json!({"data": []}).to_string());
    assert!(fetch_icon_steamgriddb(&no_icons, "730", "KEY").is_none());
    let no_url = FakeHttp::new()
        .route(&games_url, 200, json!({"data": {"id": 42}}).to_string())
        .route(&icons_url, 200, json!({"data": [{"url": ""}]}).to_string());
    assert!(fetch_icon_steamgriddb(&no_url, "730", "KEY").is_none());
    let bad_icon = FakeHttp::new()
        .route(&games_url, 200, json!({"data": {"id": 42}}).to_string())
        .route(
            &icons_url,
            200,
            json!({"data": [{"url": icon_url}]}).to_string(),
        )
        .route(icon_url, 404, "");
    assert!(fetch_icon_steamgriddb(&bad_icon, "730", "KEY").is_none());
    let bad_image = FakeHttp::new()
        .route(&games_url, 200, json!({"data": {"id": 42}}).to_string())
        .route(
            &icons_url,
            200,
            json!({"data": [{"url": icon_url}]}).to_string(),
        )
        .route(icon_url, 200, "junk");
    assert!(fetch_icon_steamgriddb(&bad_image, "730", "KEY").is_none());

    // install_icon writes into the hicolor directory.
    let home = tmp.path().join("home");
    let installed = install_icon(&home, "730", b"PNGDATA").unwrap();
    assert_eq!(
        installed,
        home.join(".local/share/icons/hicolor/256x256/apps/steam_icon_730.png")
    );
    assert_eq!(fs::read(&installed).unwrap(), b"PNGDATA");
}

#[test]
fn create_shortcut_writes_desktop_entry_with_icon_fallbacks() {
    let tmp = TempDir::new("ds-shortcut");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let header = header_png();
    let cdn_url = STEAM_CDN_HEADER.replace("{appid}", "730");
    let http = FakeHttp::new().route(&cdn_url, 200, header);
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let ctx = ShortcutContext {
        is_linux: true,
        home: &home,
        http: &http,
        sgdb_api_key: "",
        print_fn: &print_fn,
    };
    assert!(create_shortcut("730", "Half-Life: Alyx?", &ctx));
    let icon_path = home
        .join(".local")
        .join("share")
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps")
        .join("steam_icon_730.png")
        .display()
        .to_string();
    let desktop_path = home
        .join(".local")
        .join("share")
        .join("applications")
        .join("Half-Life_ Alyx_.desktop");
    let content = fs::read_to_string(&desktop_path).unwrap();
    assert_eq!(
        content,
        format!(
            "[Desktop Entry]\nName=Half-Life: Alyx?\nComment=Play this game on Steam\nExec=steam steam://rungameid/730\nIcon={icon_path}\nTerminal=false\nType=Application\nCategories=Game;\n"
        )
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Fetching icon from Steam CDN...")
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == &format!("Icon saved: {icon_path}"))
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == &format!("Desktop shortcut created: {}", desktop_path.display()))
    );

    // SGDB failure falls back to Steam CDN, sending the bearer header.
    let games_url = format!("{SGDB_API_BASE}/games/steam/730");
    let http_fallback =
        FakeHttp::new()
            .route(&games_url, 404, "")
            .route(&cdn_url, 200, header_png());
    let prints2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print2 = |line: &str| prints2.borrow_mut().push(line.to_string());
    let home2 = tmp.path().join("home2");
    fs::create_dir_all(&home2).unwrap();
    let ctx2 = ShortcutContext {
        is_linux: true,
        home: &home2,
        http: &http_fallback,
        sgdb_api_key: "KEY",
        print_fn: &print2,
    };
    assert!(create_shortcut("730", "Game", &ctx2));
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "Fetching icon from SteamGridDB...")
    );
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "Fetching icon from Steam CDN...")
    );
    assert!(
        http_fallback.requests()[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer KEY")
    );

    // SGDB success avoids the CDN.
    let icons_url = format!("{SGDB_API_BASE}/icons/game/42?types=static&limit=1");
    let icon_url = "https://img.test/icon.png";
    let http_sgdb = FakeHttp::new()
        .route(&games_url, 200, json!({"data": {"id": 42}}).to_string())
        .route(
            &icons_url,
            200,
            json!({"data": [{"url": icon_url}]}).to_string(),
        )
        .route(icon_url, 200, header_png());
    let prints3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print3 = |line: &str| prints3.borrow_mut().push(line.to_string());
    let home3 = tmp.path().join("home3");
    fs::create_dir_all(&home3).unwrap();
    let ctx3 = ShortcutContext {
        is_linux: true,
        home: &home3,
        http: &http_sgdb,
        sgdb_api_key: "KEY",
        print_fn: &print3,
    };
    assert!(create_shortcut("730", "Game", &ctx3));
    assert!(
        !prints3
            .borrow()
            .iter()
            .any(|line| line == "Fetching icon from Steam CDN...")
    );
    assert_eq!(http_sgdb.request_count(), 3);

    // No icon available still creates the shortcut with Icon=steam.
    let http_none = FakeHttp::new();
    let prints4: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print4 = |line: &str| prints4.borrow_mut().push(line.to_string());
    let home4 = tmp.path().join("home4");
    fs::create_dir_all(&home4).unwrap();
    let ctx4 = ShortcutContext {
        is_linux: true,
        home: &home4,
        http: &http_none,
        sgdb_api_key: "",
        print_fn: &print4,
    };
    assert!(create_shortcut("570", "Dota 2", &ctx4));
    assert!(
        prints4
            .borrow()
            .iter()
            .any(|line| line == "No icon available — shortcut will use default icon.")
    );
    let content =
        fs::read_to_string(home4.join(".local/share/applications/Dota 2.desktop")).unwrap();
    assert!(content.contains("Icon=steam\n"));

    // Non-Linux and write failures.
    let prints5: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print5 = |line: &str| prints5.borrow_mut().push(line.to_string());
    let linux_ctx = ShortcutContext {
        is_linux: false,
        home: &home4,
        http: &http_none,
        sgdb_api_key: "",
        print_fn: &print5,
    };
    assert!(!create_shortcut("730", "Game", &linux_ctx));
    assert!(
        prints5
            .borrow()
            .iter()
            .any(|line| line == "Desktop shortcuts are Linux-only.")
    );
    let home6 = tmp.path().join("home6");
    fs::create_dir_all(home6.join(".local")).unwrap();
    fs::write(home6.join(".local").join("share"), b"blocker").unwrap();
    let prints6: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print6 = |line: &str| prints6.borrow_mut().push(line.to_string());
    let ctx6 = ShortcutContext {
        is_linux: true,
        home: &home6,
        http: &http_none,
        sgdb_api_key: "",
        print_fn: &print6,
    };
    assert!(!create_shortcut("730", "Game", &ctx6));
    assert!(
        prints6
            .borrow()
            .iter()
            .any(|line| line.starts_with("Failed to create shortcut:"))
    );
}
