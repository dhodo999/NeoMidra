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

//! Tests for Online-Fix search helpers (port of `sff/game/online_fix.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::{FakeHttp, TempDir};
use sff_core::online_fix::{
    ArchiveExtractContext, BROWSER_USER_AGENT, MultiplayerFixContext, ONLINE_FIX_BASE_URL,
    ONLINE_FIX_DISCORD, apply_multiplayer_fix, detect_archiver_with, direct_search_url,
    discover_online_fix_page_with, discovery_search_urls, extract_archive_with_backup,
    extract_search_urls, mark_new_system_message_shown, norm_title, online_fix_game_url,
    score_result, search_online_fix_direct_with, should_show_new_system_message,
};
use sff_core::settings::SettingsStore;

#[test]
fn game_url_parsing_matches_predecessor_cases() {
    let cases = [
        (
            "https://online-fix.me/games/action/123-hades.html",
            "https://online-fix.me/games/action/123-hades.html",
        ),
        (
            "http://online-fix.me/games/x",
            "http://online-fix.me/games/x",
        ),
        (
            "/url?q=https%3A%2F%2Fonline-fix.me%2Fgames%2Faction%2Fhades.html&sa=U&ved=xyz",
            "https://online-fix.me/games/action/hades.html",
        ),
        (
            "https://online-fix.me/games/a?x=1&sa=U&ved=v",
            "https://online-fix.me/games/a",
        ),
        (
            "https://www.online-fix.me/games/x",
            "https://www.online-fix.me/games/x",
        ),
        ("https://example.com/games/x", ""),
        ("/games/x", ""),
        (
            "  https://online-fix.me/games/trim  ",
            "https://online-fix.me/games/trim",
        ),
        (
            "//online-fix.me/games/proto",
            "https://online-fix.me/games/proto",
        ),
        (
            "https://online-fix.me/games/a&ved=b",
            "https://online-fix.me/games/a",
        ),
        ("", ""),
    ];
    for (input, expected) in cases {
        assert_eq!(online_fix_game_url(input), expected, "input {input:?}");
    }
}

#[test]
fn extract_search_urls_dedups_and_ignores_other_links() {
    let html = r#"<a href="https://online-fix.me/games/a">A</a>
        <a href='https://online-fix.me/games/b'>B</a>
        <a HREF="https://online-fix.me/games/a">A2</a>
        <a href="/relative/page">R</a>
        <a href="https://example.com/games/c">C</a>
        <a href="/url?q=https%3A%2F%2Fonline-fix.me%2Fgames%2Fd&sa=U">D</a>"#;
    assert_eq!(
        extract_search_urls(html),
        vec![
            "https://online-fix.me/games/a".to_string(),
            "https://online-fix.me/games/b".to_string(),
            "https://online-fix.me/games/d".to_string(),
        ]
    );
    assert!(extract_search_urls("").is_empty());
}

#[test]
fn norm_title_and_score_cases() {
    assert_eq!(
        norm_title("Cyberpunk 2077: Phantom Liberty!"),
        "cyberpunk 2077 phantom liberty"
    );
    assert_eq!(norm_title(""), "");
    assert_eq!(norm_title("!!!"), "");

    let approx = |actual: f64, expected: f64| (actual - expected).abs() < 1e-9;
    assert!(approx(score_result("Hades", "Hades", "Hades"), 1.0));
    assert!(approx(score_result("Hades", "Hades II", "Hades II"), 1.0));
    assert!(approx(
        score_result("Cyberpunk 2077", "Cyberpunk", "Cyberpunk"),
        0.606_060_606_060_606_1
    ));
    assert!(approx(
        score_result(
            "Totally Different Title",
            "Some Other Game",
            "Some Other Game"
        ),
        0.296_296_296_296_296_3
    ));
    assert!(approx(
        score_result(
            "Stardew Valley",
            "Stardew Valley Online Fix",
            "Stardew Valley Online Fix"
        ),
        1.0
    ));
    assert!(approx(score_result("", "x", "x"), 0.0));
    assert!(approx(score_result("x", "", ""), 0.0));
}

#[test]
fn search_urls_use_python_quote_encoding() {
    assert_eq!(
        direct_search_url("Cyberpunk 2077"),
        "https://online-fix.me/index.php?do=search&subaction=search&story=Cyberpunk%202077"
    );
    let urls = discovery_search_urls("Hades");
    assert_eq!(
        urls[0],
        "https://www.google.com/search?q=site%3Aonline-fix.me/games%20Hades%20online%20fix%20me"
    );
    assert_eq!(
        urls[1],
        "https://www.bing.com/search?q=site%3Aonline-fix.me/games%20Hades%20online%20fix%20me"
    );
}

#[test]
fn direct_search_picks_best_match_and_respects_threshold() {
    let url = direct_search_url("Hades");
    let html = r#"<a href="https://online-fix.me/games/other-game">Other</a>
        <a href="https://online-fix.me/games/hades">Hades</a>"#;
    let http = FakeHttp::new().route(&url, 200, html);
    assert_eq!(
        search_online_fix_direct_with(&http, "Hades"),
        "https://online-fix.me/games/hades"
    );
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0]
            .headers
            .iter()
            .any(|(name, value)| name == "User-Agent" && value == BROWSER_USER_AGENT)
    );

    let failing = FakeHttp::new().route(&url, 404, html);
    assert_eq!(search_online_fix_direct_with(&failing, "Hades"), "");
    let empty = FakeHttp::new().route(&url, 200, "<html></html>");
    assert_eq!(search_online_fix_direct_with(&empty, "Hades"), "");

    let weak_html = r#"<a href="https://online-fix.me/games/zzz">zzz</a>"#;
    let weak = FakeHttp::new().route(&url, 200, weak_html);
    assert_eq!(search_online_fix_direct_with(&weak, "Hades"), "");
}

#[test]
fn discover_page_falls_back_across_engines_and_checks_headers() {
    let urls = discovery_search_urls("Hades");
    let html = r#"<a href="https://online-fix.me/games/hades">Hades</a>"#;
    let http = FakeHttp::new()
        .route(&urls[0], 500, "blocked")
        .route(&urls[1], 200, html);
    assert_eq!(
        discover_online_fix_page_with(&http, "Hades"),
        "https://online-fix.me/games/hades"
    );
    let requests = http.requests();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0]
            .headers
            .iter()
            .any(|(name, value)| name == "User-Agent" && value == BROWSER_USER_AGENT)
    );
    assert!(
        requests[0]
            .headers
            .iter()
            .any(|(name, value)| name == "Accept-Language" && value == "en-US,en;q=0.9")
    );

    let none =
        FakeHttp::new()
            .route(&urls[0], 200, "<html></html>")
            .route(&urls[1], 200, "<html></html>");
    assert_eq!(discover_online_fix_page_with(&none, "Hades"), "");
}

#[test]
fn new_system_message_flag_roundtrip() {
    let tmp = TempDir::new("online-fix-msg");
    let store = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));
    assert!(should_show_new_system_message(&store));
    mark_new_system_message_shown(&store);
    assert!(!should_show_new_system_message(&store));
    assert_eq!(
        store.get("online_fix_new_system_shown").unwrap().unwrap(),
        rmpv::Value::Boolean(true)
    );
}

#[test]
fn archiver_detection_follows_predecessor_order() {
    let exists =
        |path: &str| path.starts_with("C:\\Program Files\\7-Zip") || path == "C:\\bin\\winrar.exe";
    let which =
        |name: &str| (name == "winrar").then(|| std::path::PathBuf::from("C:\\bin\\winrar.exe"));
    let (kind, path) = detect_archiver_with(&which, &exists, true);
    assert_eq!(kind, Some("winrar"));
    assert_eq!(path, Some(std::path::PathBuf::from("C:\\bin\\winrar.exe")));

    let which_none = |_: &str| None;
    let (kind, path) = detect_archiver_with(&which_none, &exists, true);
    assert_eq!(kind, Some("7z"));
    assert_eq!(
        path,
        Some(std::path::PathBuf::from("C:\\Program Files\\7-Zip\\7z.exe"))
    );

    let which_linux =
        |name: &str| (name == "unrar").then(|| std::path::PathBuf::from("/usr/bin/unrar"));
    let (kind, path) = detect_archiver_with(&which_linux, &exists, false);
    assert_eq!(kind, Some("winrar"));
    assert_eq!(path, Some(std::path::PathBuf::from("/usr/bin/unrar")));

    let (kind, path) = detect_archiver_with(&which_none, &exists, false);
    assert!(kind.is_none());
    assert!(path.is_none());
}

#[test]
fn multiplayer_fix_opens_direct_fallback_and_site_with_one_time_notice() {
    let tmp = TempDir::new("online_flow");
    let store = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));
    let direct = direct_search_url("Hades");
    let game_url = "https://online-fix.me/games/action/hades";
    let http = FakeHttp::new().route(&direct, 200, format!(r#"<a href="{game_url}">Hades</a>"#));
    let opened: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let logs: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let open = |url: &str| -> Result<(), String> {
        opened.borrow_mut().push(url.to_string());
        Ok(())
    };
    let print_fn = |line: &str| logs.borrow_mut().push(line.to_string());
    let ctx = MultiplayerFixContext {
        http: &http,
        settings: &store,
        open_browser: &open,
        print_fn: &print_fn,
    };
    assert!(apply_multiplayer_fix("Hades", &ctx));
    assert_eq!(*opened.borrow(), vec![game_url.to_string()]);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == " Online-Fix system changed")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == &format!("Found: {game_url}"))
    );
    assert!(!should_show_new_system_message(&store));

    logs.borrow_mut().clear();
    assert!(apply_multiplayer_fix("Hades", &ctx));
    assert!(
        !logs
            .borrow()
            .iter()
            .any(|line| line == " Online-Fix system changed")
    );

    // Fallback search engine discovery path.
    let fallback_http = FakeHttp::new().route(&direct, 404, "").route(
        &discovery_search_urls("Hades")[0],
        200,
        format!(r#"<a href="{game_url}">Hades online-fix</a>"#),
    );
    let opened: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let open = |url: &str| -> Result<(), String> {
        opened.borrow_mut().push(url.to_string());
        Ok(())
    };
    let fallback_ctx = MultiplayerFixContext {
        http: &fallback_http,
        settings: &store,
        open_browser: &open,
        print_fn: &print_fn,
    };
    assert!(apply_multiplayer_fix("Hades", &fallback_ctx));
    assert_eq!(*opened.borrow(), vec![game_url.to_string()]);

    // No match opens the main site and prints tips.
    let no_match = FakeHttp::new()
        .route(&direct, 404, "")
        .route(&discovery_search_urls("Hades")[0], 404, "")
        .route(&discovery_search_urls("Hades")[1], 404, "");
    let opened: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let open = |url: &str| -> Result<(), String> {
        opened.borrow_mut().push(url.to_string());
        Ok(())
    };
    logs.borrow_mut().clear();
    let no_match_ctx = MultiplayerFixContext {
        http: &no_match,
        settings: &store,
        open_browser: &open,
        print_fn: &print_fn,
    };
    assert!(apply_multiplayer_fix("Hades", &no_match_ctx));
    assert_eq!(*opened.borrow(), vec![ONLINE_FIX_BASE_URL.to_string()]);
    assert!(logs.borrow().iter().any(|line| line == "Tips:"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains(ONLINE_FIX_DISCORD))
    );
}

#[test]
fn extract_archive_with_backup_backs_up_replaces_rolls_back_and_cleans_temp() {
    let tmp = TempDir::new("online_extract");
    let target = tmp.path().join("game");
    fs::create_dir_all(target.join("sub")).unwrap();
    fs::write(target.join("a.dll"), b"old-a").unwrap();
    fs::write(target.join("sub").join("keep.txt"), b"keep").unwrap();
    let archive = tmp.path().join("fix.7z");
    fs::write(&archive, b"archive").unwrap();
    let archiver = tmp.path().join("7z.exe");
    let captured_temp: std::cell::RefCell<Option<std::path::PathBuf>> =
        std::cell::RefCell::new(None);
    let run = |argv: &[String]| -> Result<bool, String> {
        assert_eq!(argv[0], archiver.display().to_string());
        assert_eq!(argv[1], "x");
        assert_eq!(argv[2], "-ponline-fix.me");
        assert_eq!(argv[3], "-y");
        let out = argv
            .iter()
            .find_map(|arg| arg.strip_prefix("-o"))
            .unwrap()
            .to_string();
        let out = std::path::PathBuf::from(out);
        fs::create_dir_all(out.join("sub")).unwrap();
        fs::write(out.join("a.dll"), b"new-a").unwrap();
        fs::write(out.join("sub").join("new.txt"), b"new").unwrap();
        *captured_temp.borrow_mut() = Some(out);
        Ok(true)
    };
    let logs: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let print_fn = |line: &str| logs.borrow_mut().push(line.to_string());
    let ctx = ArchiveExtractContext {
        archive: &archive,
        target: &target,
        archiver_type: "7z",
        archiver_path: &archiver,
        password: "online-fix.me",
        run: &run,
        print_fn: &print_fn,
    };
    assert!(extract_archive_with_backup(&ctx));
    assert_eq!(fs::read(target.join("a.dll")).unwrap(), b"new-a");
    assert_eq!(fs::read(target.join("a.dll.bak")).unwrap(), b"old-a");
    assert_eq!(
        fs::read(target.join("sub").join("new.txt")).unwrap(),
        b"new"
    );
    assert_eq!(
        fs::read(target.join("sub").join("keep.txt")).unwrap(),
        b"keep"
    );
    assert!(!captured_temp.borrow().as_ref().unwrap().exists());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "\u{2713} Fix applied successfully!")
    );

    // WinRAR command shape.
    let winrar = tmp.path().join("winrar.exe");
    let winrar_run = |argv: &[String]| -> Result<bool, String> {
        assert_eq!(argv[0], winrar.display().to_string());
        assert_eq!(argv[1], "x");
        assert_eq!(argv[2], "-ponline-fix.me");
        assert_eq!(argv[3], "-y");
        assert_eq!(argv[4], archive.display().to_string());
        let out = std::path::PathBuf::from(argv[5].trim_end_matches(['/', '\\']));
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("win.txt"), b"w").unwrap();
        Ok(true)
    };
    let winrar_ctx = ArchiveExtractContext {
        archive: &archive,
        target: &target,
        archiver_type: "winrar",
        archiver_path: &winrar,
        password: "online-fix.me",
        run: &winrar_run,
        print_fn: &print_fn,
    };
    assert!(extract_archive_with_backup(&winrar_ctx));
    assert_eq!(fs::read(target.join("win.txt")).unwrap(), b"w");

    // Failure before commit logs detail and leaves target untouched.
    let fail_run = |_argv: &[String]| -> Result<bool, String> { Err("bad password".to_string()) };
    logs.borrow_mut().clear();
    let fail_ctx = ArchiveExtractContext {
        archive: &archive,
        target: &target,
        archiver_type: "7z",
        archiver_path: &archiver,
        password: "online-fix.me",
        run: &fail_run,
        print_fn: &print_fn,
    };
    assert!(!extract_archive_with_backup(&fail_ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("bad password"))
    );
    assert_eq!(fs::read(target.join("a.dll")).unwrap(), b"new-a");

    // Commit failure rolls back backed-up files.
    let rollback_target = tmp.path().join("rollback");
    fs::create_dir_all(&rollback_target).unwrap();
    fs::write(rollback_target.join("a.txt"), b"old").unwrap();
    fs::write(rollback_target.join("sub"), b"blocker").unwrap();
    let rollback_run = |argv: &[String]| -> Result<bool, String> {
        let out = argv
            .iter()
            .find_map(|arg| arg.strip_prefix("-o"))
            .unwrap()
            .to_string();
        let out = std::path::PathBuf::from(out);
        fs::create_dir_all(out.join("sub")).unwrap();
        fs::write(out.join("a.txt"), b"new").unwrap();
        fs::write(out.join("sub").join("nested.txt"), b"nested").unwrap();
        Ok(true)
    };
    logs.borrow_mut().clear();
    let rollback_ctx = ArchiveExtractContext {
        archive: &archive,
        target: &rollback_target,
        archiver_type: "7z",
        archiver_path: &archiver,
        password: "online-fix.me",
        run: &rollback_run,
        print_fn: &print_fn,
    };
    assert!(!extract_archive_with_backup(&rollback_ctx));
    assert_eq!(fs::read(rollback_target.join("a.txt")).unwrap(), b"old");
    assert!(!rollback_target.join("a.txt.bak").exists());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Installation error") || line.contains("Recovering"))
    );
}
