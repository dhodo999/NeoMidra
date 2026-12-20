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

//! End-to-end tests for the thin CLI binary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use sff_core::strings::VERSION;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sff-cli-{tag}-{}-{counter}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_SteaMidra"))
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn help_version_and_argument_errors() {
    let (code, stdout, _) = run(&["--version"]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), format!("SteaMidra {VERSION}"));

    let (code, stdout, _) = run(&["--help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Usage:"));
    let (code, stdout, _) = run(&[]);
    assert_eq!(code, 0);
    assert!(stdout.contains("steam-updates status"));
    assert!(stdout.contains("add-game"));
    assert!(stdout.contains("remove-game"));
    assert!(stdout.contains("fix-game"));
    assert!(stdout.contains("download depot"));
    assert!(stdout.contains("queue run"));

    let (code, _, stderr) = run(&["nope"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("unknown command: nope"));
    let (code, _, stderr) = run(&["steam-updates", "block"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <steam_path>"));
    let (code, _, stderr) = run(&["steam-updates", "bogus", "/tmp/x"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("unknown steam-updates subcommand: bogus"));
    let (code, _, stderr) = run(&["cloud", "list-games", "/tmp/steam"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <steam32_id>"));
}

#[test]
fn steam_updates_commands_toggle_state() {
    let dir = TempDir::new("updates");
    let steam = dir.path().to_string_lossy().to_string();
    let (code, stdout, _) = run(&["steam-updates", "status", &steam]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "unknown");

    let (code, stdout, _) = run(&["steam-updates", "block", &steam]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "blocked");
    let (code, stdout, _) = run(&["steam-updates", "status", &steam]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "blocked");

    let (code, stdout, _) = run(&["steam-updates", "unblock", &steam]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "unblocked");
    let (code, stdout, _) = run(&["steam-updates", "status", &steam]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "unblocked");
}

#[test]
fn cloud_commands_list_games_and_backups() {
    let dir = TempDir::new("cloud");
    let steam = dir.path().join("steam");
    let remote = steam
        .join("userdata")
        .join("12345")
        .join("730")
        .join("remote");
    fs::create_dir_all(&remote).unwrap();
    fs::write(remote.join("save.sav"), b"x").unwrap();
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    let (code, stdout, _) = run(&[
        "cloud",
        "list-games",
        steam.to_string_lossy().as_ref(),
        "12345",
    ]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "730\tApp 730");

    let backup_root = dir.path().join("backups");
    let meta_dir = backup_root.join("SteaMidraAllSaves").join("730 - CS2");
    fs::create_dir_all(&meta_dir).unwrap();
    fs::write(
        meta_dir.join("steamidra_meta.json"),
        r#"{"schema_version":1,"app_id":730,"game_name":"Counter-Strike 2","source_path":"/saves/cs2"}"#,
    )
    .unwrap();
    let (code, stdout, _) = run(&[
        "cloud",
        "list-backups",
        backup_root.to_string_lossy().as_ref(),
    ]);
    assert_eq!(code, 0);
    assert!(stdout.contains("\"SteaMidraAllSaves\"") || stdout.contains("All Backups"));
    assert!(stdout.contains("Counter-Strike 2"));
    assert!(stdout.contains("/saves/cs2"));

    let empty = TempDir::new("empty_backups");
    let (code, stdout, _) = run(&[
        "cloud",
        "list-backups",
        empty.path().to_string_lossy().as_ref(),
    ]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "{}");
}

#[test]
fn queue_commands_manage_persisted_queue() {
    let dir = TempDir::new("queue");
    let data = dir.path().join("data");
    let data_str = data.to_string_lossy().to_string();

    let (code, stdout, _) = run(&["queue", "enqueue", &data_str, "730", "Counter-Strike 2"]);
    assert_eq!(code, 0);
    let first_id = stdout.trim().to_string();
    assert!(!first_id.is_empty());
    let (code, stdout, _) = run(&["queue", "enqueue", &data_str, "570", "Dota 2", "ryuu"]);
    assert_eq!(code, 0);
    let second_id = stdout.trim().to_string();
    assert_ne!(first_id, second_id);
    let (code, _, stderr) = run(&["queue", "enqueue", &data_str, "abc", "Nope"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("invalid app id"));

    let (code, stdout, _) = run(&["queue", "list", &data_str]);
    assert_eq!(code, 0);
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listing["paused"], false);
    assert_eq!(listing["items"].as_array().unwrap().len(), 2);
    assert_eq!(listing["items"][0]["app_id"], "730");
    assert_eq!(listing["items"][0]["name"], "Counter-Strike 2");
    assert_eq!(listing["items"][0]["source"], "freelua");
    assert_eq!(listing["items"][1]["source"], "ryuu");

    let (code, stdout, _) = run(&["queue", "pause", &data_str]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "paused");
    let (code, stdout, _) = run(&["queue", "list", &data_str]);
    assert_eq!(code, 0);
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listing["paused"], true);
    let (code, stdout, _) = run(&["queue", "resume", &data_str]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "resumed");

    let (code, stdout, _) = run(&["queue", "cancel", &data_str, &first_id]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "cancelled");
    let (code, _, stderr) = run(&["queue", "cancel", &data_str, &first_id]);
    assert_eq!(code, 1);
    assert!(stderr.contains("not found"));

    let queue = sff_core::download_queue::DownloadQueue::new(&data);
    let item = queue
        .enqueue("999", "Broken", "freelua", 1.0)
        .unwrap()
        .unwrap();
    queue.mark_started(&item.id, 2.0).unwrap();
    queue.mark_finished("999", false, "boom").unwrap();
    let (code, _, stderr) = run(&["queue", "retry", &data_str, &item.id]);
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    let retried = queue
        .load()
        .into_iter()
        .find(|row| row.id == item.id)
        .unwrap();
    assert_eq!(retried.state, sff_core::download_queue::QueueState::Queued);
    queue.mark_started(&item.id, 3.0).unwrap();
    queue.mark_finished("999", false, "boom").unwrap();
    let (code, stdout, _) = run(&["queue", "cancel", &data_str, &second_id]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "cancelled");
    let (code, stdout, _) = run(&["queue", "clear", &data_str]);
    assert_eq!(code, 0);
    assert_eq!(stdout.trim(), "cleared");
    assert!(queue.load().is_empty());

    let (code, _, _) = run(&["queue", "requeue", &data_str]);
    assert_eq!(code, 0);
    let (code, _, stderr) = run(&["queue", "retry", &data_str, "missing"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("not found"));
}

#[test]
fn cloud_commands_backup_and_restore_steam_save() {
    let dir = TempDir::new("cloud_steam_cli");
    let steam = dir.path().join("steam");
    let remote = steam
        .join("userdata")
        .join("12345")
        .join("730")
        .join("remote");
    fs::create_dir_all(&remote).unwrap();
    fs::write(remote.join("save.sav"), b"original-save").unwrap();
    fs::write(remote.join("nested.txt"), b"nested").unwrap();
    let backup_root = dir.path().join("backups");
    let (code, stdout, _) = run(&[
        "cloud",
        "backup-steam",
        steam.to_string_lossy().as_ref(),
        "12345",
        "730",
        "Counter-Strike 2",
        backup_root.to_string_lossy().as_ref(),
    ]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Backed up 2 file(s)"));
    let backup_folder = backup_root.join("Counter-Strike 2 [730]");
    assert_eq!(
        fs::read(backup_folder.join("remote").join("save.sav")).unwrap(),
        b"original-save"
    );

    fs::write(remote.join("save.sav"), b"changed-save").unwrap();
    let safety = dir.path().join("safety");
    let (code, stdout, _) = run(&[
        "cloud",
        "restore-steam",
        backup_folder.to_string_lossy().as_ref(),
        steam.to_string_lossy().as_ref(),
        "12345",
        "730",
        safety.to_string_lossy().as_ref(),
        "20250101_000000",
    ]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Restored 2 file(s)"));
    assert_eq!(fs::read(remote.join("save.sav")).unwrap(), b"original-save");
    assert!(
        safety
            .join("730")
            .join("pre_restore_20250101_000000")
            .join("save.sav")
            .exists()
    );

    let missing = dir.path().join("missing-steam");
    let (code, _, stderr) = run(&[
        "cloud",
        "backup-steam",
        missing.to_string_lossy().as_ref(),
        "12345",
        "730",
        "Counter-Strike 2",
        backup_root.to_string_lossy().as_ref(),
    ]);
    assert_eq!(code, 1);
    assert!(stderr.contains("steam save backup failed"));

    let (code, _, stderr) = run(&["cloud", "backup-steam", "/tmp/steam"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing"));
    let (code, _, stderr) = run(&[
        "cloud",
        "backup-steam",
        "/tmp/steam",
        "12345",
        "not-a-number",
        "Game",
        "/tmp/backups",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>"));
}

#[test]
fn queue_run_fails_item_with_missing_plan_and_reports_summary() {
    let dir = TempDir::new("queue-run");
    let data = dir.path().join("data");
    let plans = dir.path().join("plans");
    let out = dir.path().join("out");
    let data_s = data.to_string_lossy().into_owned();
    let plans_s = plans.to_string_lossy().into_owned();
    let out_s = out.to_string_lossy().into_owned();
    let (code, _, stderr) = run(&["queue", "enqueue", data_s.as_str(), "730", "CS2"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, stdout, stderr) = run(&[
        "queue",
        "run",
        data_s.as_str(),
        plans_s.as_str(),
        out_s.as_str(),
        "--max-retries",
        "0",
        "--concurrency",
        "1",
        "--no-cm",
    ]);
    assert_eq!(code, 1, "stdout: {stdout} stderr: {stderr}");
    assert!(stdout.contains("\"failed\":1"), "stdout: {stdout}");
    assert!(stdout.contains("\"completed\":0"), "stdout: {stdout}");
    assert!(stderr.contains("1 queue item(s) failed"));
    let (code, listing, stderr) = run(&["queue", "list", data_s.as_str()]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let listing: serde_json::Value = serde_json::from_str(&listing).unwrap();
    let item = &listing["items"][0];
    assert_eq!(item["state"], "failed");
    assert!(
        item["error"]
            .as_str()
            .unwrap()
            .contains("failed to read download plan")
    );
}

#[test]
fn add_game_command_installs_local_lua_manifest_keys_and_acf() {
    let dir = TempDir::new("addgame");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    fs::create_dir_all(steam.join("depotcache")).unwrap();
    fs::write(
        steam.join("config").join("config.vdf"),
        "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"depots\"\n\t\t\t\t{\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n",
    )
    .unwrap();
    fs::write(
        steam.join("depotcache").join("731_555.manifest"),
        b"fake manifest",
    )
    .unwrap();
    let key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let lua = dir.path().join("input.lua");
    fs::write(
        &lua,
        format!("addappid(730)\naddappid(731, 0, \"{key}\")\n"),
    )
    .unwrap();
    let steam_s = steam.to_string_lossy().into_owned();
    let data_s = data.to_string_lossy().into_owned();
    let lua_s = lua.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&[
        "add-game",
        steam_s.as_str(),
        "730",
        "--lua",
        lua_s.as_str(),
        "--data-dir",
        data_s.as_str(),
        "--name",
        "Test Game",
        "--build-id",
        "42",
    ]);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Wrote ACF"), "stdout: {stdout}");
    let json_line = stdout
        .lines()
        .find(|line| line.starts_with('{'))
        .expect("summary json");
    let summary: serde_json::Value = serde_json::from_str(json_line).unwrap();
    assert_eq!(summary["app_id"], "730");
    assert_eq!(summary["game_name"], "Test Game");
    assert_eq!(summary["lua_installed"], true);
    assert_eq!(summary["manifests"], 1);
    assert_eq!(summary["pins_written"], 1);
    assert_eq!(summary["keys_added"], 1);
    assert!(
        summary["acf_path"]
            .as_str()
            .unwrap()
            .ends_with("appmanifest_730.acf")
    );
    let plan_path = summary["plan_path"].as_str().unwrap();
    assert!(std::path::Path::new(plan_path).exists(), "{plan_path}");

    let saved = fs::read_to_string(data.join("saved_lua").join("730.lua")).unwrap();
    assert!(saved.contains("setManifestid(731, \"555\")"), "{saved}");
    let installed =
        fs::read_to_string(steam.join("config").join("stplug-in").join("730.lua")).unwrap();
    assert!(
        installed.contains("setManifestid(731, \"555\")"),
        "{installed}"
    );
    let config = fs::read_to_string(steam.join("config").join("config.vdf")).unwrap();
    assert!(config.contains("731"), "{config}");
    assert!(config.contains("DecryptionKey"), "{config}");
    let acf = fs::read_to_string(steam.join("steamapps").join("appmanifest_730.acf")).unwrap();
    assert!(acf.contains("\"buildid\"\t\t\"42\""), "{acf}");
    assert!(acf.contains("\"555\""), "{acf}");
}

#[test]
fn remove_game_command_cleans_lua_acf_manifests_and_keys() {
    let dir = TempDir::new("removegame");
    let steam = dir.path().join("steam");
    fs::create_dir_all(steam.join("config").join("stplug-in")).unwrap();
    fs::create_dir_all(steam.join("config").join("depotcache")).unwrap();
    fs::create_dir_all(steam.join("depotcache")).unwrap();
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    fs::write(
        steam.join("config").join("stplug-in").join("730.lua"),
        "-- lua",
    )
    .unwrap();
    fs::write(
        steam.join("config").join("config.vdf"),
        "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"depots\"\n\t\t\t\t{\n\t\t\t\t\t\"731\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"DecryptionKey\"\t\t\"key731\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n",
    )
    .unwrap();
    fs::write(steam.join("depotcache").join("731_555.manifest"), b"m1").unwrap();
    fs::write(
        steam
            .join("config")
            .join("depotcache")
            .join("731_555.manifest"),
        b"m1",
    )
    .unwrap();
    fs::write(
        steam.join("steamapps").join("appmanifest_730.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"name\"\t\t\"Test Game\"\n\t\"MountedDepots\"\n\t{\n\t\t\"731\"\t\t\"555\"\n\t}\n}\n",
    )
    .unwrap();
    let steam_s = steam.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&[
        "remove-game",
        steam_s.as_str(),
        "730",
        "--full",
        "--remove-keys",
    ]);
    assert_eq!(code, 0, "stdout: {stdout}\nstderr: {stderr}");
    assert!(stdout.contains("Removed"), "stdout: {stdout}");
    let json_line = stdout
        .lines()
        .find(|line| line.starts_with('{'))
        .expect("summary json");
    let summary: serde_json::Value = serde_json::from_str(json_line).unwrap();
    assert_eq!(summary["app_id"], "730");
    assert_eq!(summary["lua_removed"], true);
    assert_eq!(summary["acf_removed"], true);
    assert_eq!(summary["manifests_deleted"], 2);
    assert_eq!(summary["keys_removed"], 1);
    assert!(
        !steam
            .join("config")
            .join("stplug-in")
            .join("730.lua")
            .exists()
    );
    assert!(!steam.join("steamapps").join("appmanifest_730.acf").exists());
    assert!(!steam.join("depotcache").join("731_555.manifest").exists());
    assert!(
        !steam
            .join("config")
            .join("depotcache")
            .join("731_555.manifest")
            .exists()
    );
    let config = fs::read_to_string(steam.join("config").join("config.vdf")).unwrap();
    assert!(!config.contains("key731"), "{config}");
}

#[test]
fn settings_commands_round_trip_values_hidden_secrets_and_export() {
    let dir = TempDir::new("settings-cli");
    let data = dir.path().join("data");
    let data_s = data.to_string_lossy().into_owned();
    let export = dir.path().join("export.json");

    let (code, stdout, stderr) = run(&["settings", "set", &data_s, "advanced_mode", "true"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"advanced_mode\":true"), "{stdout}");

    let (code, _, stderr) = run(&["settings", "set", &data_s, "depotbox_rate_limit", "30"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, stdout, stderr) = run(&["settings", "get", &data_s, "depotbox_rate_limit"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout.trim(), "\"30\"");

    let (code, _, stderr) = run(&[
        "settings",
        "set",
        &data_s,
        "ryuu_key",
        "super-secret",
        "--hidden",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, stdout, stderr) = run(&["settings", "get", &data_s, "ryuu_key", "--hidden"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout.trim(), "\"super-secret\"");

    let (code, stdout, stderr) = run(&["settings", "list", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listing["advanced_mode"], true);
    assert_eq!(listing["depotbox_rate_limit"], "30");
    assert!(listing.get("ryuu_key").is_some());

    let (code, _, stderr) = run(&["settings", "clear", &data_s, "depotbox_rate_limit"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, _, stderr) = run(&["settings", "get", &data_s, "depotbox_rate_limit"]);
    assert_eq!(code, 1);
    assert!(stderr.contains("setting not found"));

    let export_s = export.to_string_lossy().into_owned();
    let (code, _, stderr) = run(&[
        "settings",
        "export",
        &data_s,
        &export_s,
        "--include-sensitive",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let exported = fs::read_to_string(&export).unwrap();
    let exported: serde_json::Value = serde_json::from_str(&exported).unwrap();
    assert_eq!(exported["settings"]["advanced_mode"], true);
    assert_eq!(exported["settings"]["ryuu_key"], "super-secret");

    let (code, _, stderr) = run(&["settings", "set", &data_s, "advanced_mode"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <value>"));
}

#[test]
fn recent_commands_manage_the_list() {
    let dir = TempDir::new("recent-cli");
    let data = dir.path().join("data");
    let first = dir.path().join("first.lua");
    let second = dir.path().join("second.lua");
    fs::write(&first, "addappid(1)\n").unwrap();
    fs::write(&second, "addappid(2)\n").unwrap();
    let data_s = data.to_string_lossy().into_owned();
    let first_s = first.to_string_lossy().into_owned();
    let second_s = second.to_string_lossy().into_owned();

    let (code, _, stderr) = run(&["recent", "add", &data_s, &first_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, _, stderr) = run(&["recent", "add", &data_s, &second_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, stdout, stderr) = run(&["recent", "list", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let items = listing.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0].as_str().unwrap().ends_with("second.lua"));
    assert!(items[1].as_str().unwrap().ends_with("first.lua"));

    let (code, _, stderr) = run(&["recent", "remove", &data_s, &second_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, stdout, stderr) = run(&["recent", "list", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listing.as_array().unwrap().len(), 1);

    let (code, _, stderr) = run(&["recent", "clear", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, stdout, stderr) = run(&["recent", "list", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout.trim(), "[]");
}

#[test]
fn library_scan_command_prints_and_exports_reports() {
    let dir = TempDir::new("library-cli");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::create_dir_all(steam.join("steamapps").join("common").join("Test Game")).unwrap();
    fs::create_dir_all(data.join("saved_lua")).unwrap();
    fs::create_dir_all(steam.join("config").join("stplug-in")).unwrap();
    fs::write(
        steam.join("config").join("stplug-in").join("730.lua"),
        "addappid(730)\n",
    )
    .unwrap();
    fs::write(data.join("saved_lua").join("730.lua"), "addappid(730)\n").unwrap();
    fs::write(
        steam.join("steamapps").join("appmanifest_730.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Test Game\"\n\t\"installdir\"\t\t\"Test Game\"\n\t\"StateFlags\"\t\t\"4\"\n}\n",
    )
    .unwrap();
    let steam_vdf = steam.to_string_lossy().replace('\\', "/");
    fs::write(
        steam.join("config").join("libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{steam_vdf}\"\n\t}}\n}}\n"
        ),
    )
    .unwrap();
    let steam_s = steam.to_string_lossy().into_owned();
    let lua_dir = data.join("saved_lua");
    let lua_s = lua_dir.to_string_lossy().into_owned();

    let (code, stdout, stderr) = run(&["library", "scan", &steam_s, &lua_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("SteaMidra Comprehensive Library Scan Report"));
    assert!(stdout.contains("Test Game"));

    let report_path = dir.path().join("report.json");
    let report_s = report_path.to_string_lossy().into_owned();
    let (code, _, stderr) = run(&["library", "scan", &steam_s, &lua_s, "--json", &report_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(report["total_games"], 1);
    assert_eq!(report["games"][0]["app_id"], 730);
    assert_eq!(report["games"][0]["name"], "Test Game");
    assert_eq!(report["games"][0]["in_applist"], true);
    assert_eq!(report["games"][0]["has_lua_backup"], true);
}

#[test]
fn acf_commands_enqueue_list_and_apply_pending_edits() {
    let dir = TempDir::new("acf-cli");
    let data = dir.path().join("data");
    let steam = dir.path().join("steam");
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    let data_s = data.to_string_lossy().into_owned();
    let steam_s = steam.to_string_lossy().into_owned();

    let (code, _, stderr) = run(&["acf", "enqueue", &data_s, "730", "42", "--pin", "731=555"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let (code, stdout, stderr) = run(&["acf", "list", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listing.as_array().unwrap().len(), 1);
    assert_eq!(listing[0]["app_id"], "730");
    assert_eq!(listing[0]["build_id"], "42");
    assert_eq!(listing[0]["pins"]["731"], "555");

    fs::write(
        steam.join("steamapps").join("appmanifest_730.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Test Game\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"buildid\"\t\t\"100\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"731\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"100\"\n\t\t}\n\t}\n}\n",
    )
    .unwrap();
    let (code, stdout, stderr) = run(&["acf", "apply", &data_s, &steam_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"applied\":[\"730\"]"), "{stdout}");
    let acf = fs::read_to_string(steam.join("steamapps").join("appmanifest_730.acf")).unwrap();
    assert!(acf.contains("\"buildid\"\t\t\"42\""), "{acf}");
    assert!(acf.contains("\"555\""), "{acf}");
    let (code, stdout, stderr) = run(&["acf", "list", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listing.as_array().unwrap().len(), 0);

    let (code, _, stderr) = run(&["acf", "enqueue", &data_s, "bad", "42"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>"));
}

#[test]
fn steamauto_command_reports_missing_cli() {
    let dir = TempDir::new("steamauto-bin");
    let game = dir.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let missing = dir.path().join("missing-cli.exe");
    let game_s = game.to_string_lossy().into_owned();
    let missing_s = missing.to_string_lossy().into_owned();
    let (code, _, stderr) = run(&["steamauto", "730", &game_s, "--cli", &missing_s]);
    assert_eq!(code, 1);
    assert!(stderr.contains("SteamAutoCrack CLI not found"), "{stderr}");
}

#[test]
fn unpack_restore_command_restores_steamstub_backups() {
    let dir = TempDir::new("unpack-bin");
    let game = dir.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("game.exe.steamstub.bak"), b"original").unwrap();
    fs::write(game.join("game.exe"), b"packed").unwrap();
    let game_s = game.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&["unpack", &game_s, "--restore"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        stdout.contains("Restored 1 SteamStub backup(s)"),
        "{stdout}"
    );
    assert_eq!(fs::read(game.join("game.exe")).unwrap(), b"original");
    assert!(!game.join("game.exe.steamstub.bak").exists());
}

#[test]
fn pins_commands_list_and_toggle_update_permission() {
    let dir = TempDir::new("pins-cli");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    let stplug = steam.join("config").join("stplug-in");
    fs::create_dir_all(&stplug).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(
        stplug.join("730.lua"),
        "addappid(730)\naddappid(731, 0, \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\")\nsetManifestid(731, \"555\")\n",
    )
    .unwrap();
    let steam_s = steam.to_string_lossy().into_owned();
    let data_s = data.to_string_lossy().into_owned();

    let (code, stdout, stderr) = run(&["pins", "list", &steam_s, "--data-dir", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listing.as_array().unwrap().len(), 1);
    assert_eq!(listing[0]["app_id"], "730");
    assert_eq!(listing[0]["allow_update"], false);
    assert_eq!(listing[0]["active_pins"], 1);
    assert_eq!(listing[0]["pin_depots"][0], "731");

    let (code, stdout, stderr) = run(&[
        "pins",
        "set",
        &steam_s,
        "730",
        "--allow-update",
        "--data-dir",
        &data_s,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let result: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["ok"], true);
    assert_eq!(result["target_allow_update"], true);
    assert_eq!(result["global_override"], true);
    let lua = fs::read_to_string(stplug.join("730.lua")).unwrap();
    assert!(lua.contains("-- setManifestid(731, \"555\")"), "{lua}");
    let override_path = stplug.join("00_LetUpdate_override.lua");
    assert!(override_path.exists());
    let override_text = fs::read_to_string(&override_path).unwrap();
    assert!(override_text.contains("[731] = true"), "{override_text}");

    let (code, stdout, stderr) = run(&[
        "pins",
        "set",
        &steam_s,
        "730",
        "--pin",
        "--data-dir",
        &data_s,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let result: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["target_allow_update"], false);
    let lua = fs::read_to_string(stplug.join("730.lua")).unwrap();
    assert!(lua.contains("setManifestid(731, \"555\")"), "{lua}");
    assert!(!lua.contains("-- setManifestid"), "{lua}");

    let (code, _, stderr) = run(&["pins", "set", &steam_s, "abc", "--pin"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>: abc"));
    let (code, _, stderr) = run(&["pins", "set", &steam_s, "730"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing --allow-update or --pin"));
}

#[test]
fn lua_commands_parse_pin_and_remove_depots() {
    let dir = TempDir::new("lua-cli");
    let lua = dir.path().join("730.lua");
    fs::write(
        &lua,
        "addappid(730)\naddappid(731, 0, \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\")\naddappid(732)\nsetManifestid(731, \"555\")\n",
    )
    .unwrap();
    let lua_s = lua.to_string_lossy().into_owned();

    let (code, stdout, stderr) = run(&["lua", "parse", &lua_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let parsed: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(parsed["app_id"], "730");
    assert_eq!(parsed["depots"][0]["depot_id"], "731");
    assert_eq!(parsed["manifest_overrides"]["731"], "555");

    let (code, stdout, stderr) = run(&["lua", "pin", &lua_s, "731=999"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let result: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["updated"], 1);
    let text = fs::read_to_string(&lua).unwrap();
    assert!(text.contains("setManifestid(731, \"999\")"), "{text}");

    let (code, stdout, stderr) = run(&["lua", "remove-depots", &lua_s, "732"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let result: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["removed"], 1);
    let text = fs::read_to_string(&lua).unwrap();
    assert!(!text.contains("732"), "{text}");

    let missing = dir.path().join("missing.lua");
    let (code, _, _stderr) = run(&["lua", "parse", missing.to_string_lossy().as_ref()]);
    assert_eq!(code, 1);

    let (code, _, stderr) = run(&["lua", "pin", &lua_s, "bad"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <depot=gid>: bad"));
}

#[test]
fn dlc_commands_install_and_uninstall_creamapi_and_smokeapi() {
    let dir = TempDir::new("dlc-cli");
    let game = dir.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("steam_api64.dll"), b"orig64").unwrap();
    let dll_dir = dir.path().join("dlls");
    fs::create_dir_all(&dll_dir).unwrap();
    let dll32 = dll_dir.join("cream32.dll");
    let dll64 = dll_dir.join("cream64.dll");
    fs::write(&dll32, b"cream32").unwrap();
    fs::write(&dll64, b"cream64").unwrap();
    let game_s = game.to_string_lossy().into_owned();
    let dll32_s = dll32.to_string_lossy().into_owned();
    let dll64_s = dll64.to_string_lossy().into_owned();

    let (code, _, stderr) = run(&["dlc", "install-cream", &game_s, "730", "100", "200"]);
    assert_eq!(code, 1);
    let _ = stderr;

    let (code, stdout, stderr) = run(&[
        "dlc",
        "install-cream",
        &game_s,
        "730",
        "100",
        "200",
        "--dll-32",
        &dll32_s,
        "--dll-64",
        &dll64_s,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"ok\":true"), "{stdout}");
    assert_eq!(fs::read(game.join("steam_api64_o.dll")).unwrap(), b"orig64");
    assert_eq!(fs::read(game.join("steam_api64.dll")).unwrap(), b"cream64");
    let ini = fs::read_to_string(game.join("cream_api.ini")).unwrap();
    assert!(ini.contains("100 = DLC_100"), "{ini}");
    assert!(ini.contains("200 = DLC_200"), "{ini}");

    let (code, stdout, stderr) = run(&["dlc", "status", &game_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let status: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(status["platform"], "steam");
    assert_eq!(status["architecture"], "64");
    assert_eq!(status["cream_installed"], true);

    let (code, _, stderr) = run(&["dlc", "uninstall-cream", &game_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(fs::read(game.join("steam_api64.dll")).unwrap(), b"orig64");
    assert!(!game.join("cream_api.ini").exists());
    assert!(!game.join("steam_api64_o.dll").exists());

    fs::remove_file(game.join("steam_api64.dll")).unwrap();
    fs::write(game.join("steam_api.dll"), b"orig32").unwrap();
    let smoke_dir = dir.path().join("smoke");
    fs::create_dir_all(&smoke_dir).unwrap();
    fs::write(smoke_dir.join("smoke_api32.dll"), b"smoke32").unwrap();
    let smoke_s = smoke_dir.to_string_lossy().into_owned();
    let (code, _, stderr) = run(&[
        "dlc",
        "install-smoke",
        &game_s,
        "730",
        "300",
        "--smoke-dir",
        &smoke_s,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(fs::read(game.join("steam_api_o.dll")).unwrap(), b"orig32");
    assert_eq!(fs::read(game.join("steam_api.dll")).unwrap(), b"smoke32");
    let config = fs::read_to_string(game.join("SmokeAPI.config.json")).unwrap();
    assert!(config.contains("\"300\""), "{config}");
    let (code, _, stderr) = run(&["dlc", "uninstall-smoke", &game_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(fs::read(game.join("steam_api.dll")).unwrap(), b"orig32");
    assert!(!game.join("SmokeAPI.config.json").exists());

    let (code, _, stderr) = run(&["dlc", "install-uplay", "r1", &game_s]);
    assert_eq!(code, 1, "stderr: {stderr}");
    fs::write(game.join("uplay_r1_loader.dll"), b"uplay-orig").unwrap();
    let uplay_dir = dir.path().join("uplay");
    fs::create_dir_all(&uplay_dir).unwrap();
    fs::write(uplay_dir.join("uplay_r1_loader.dll"), b"uplay-hack").unwrap();
    let uplay_s = uplay_dir.to_string_lossy().into_owned();
    let (code, _, stderr) = run(&[
        "dlc",
        "install-uplay",
        "r1",
        &game_s,
        "--unlocker-dir",
        &uplay_s,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        fs::read(game.join("uplay_r1_loader_o.dll")).unwrap(),
        b"uplay-orig"
    );
    let (code, stdout, stderr) = run(&["dlc", "status", &game_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let status: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(status["uplay_r1_installed"], true);
    let (code, _, stderr) = run(&["dlc", "uninstall-uplay", "r1", &game_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        fs::read(game.join("uplay_r1_loader.dll")).unwrap(),
        b"uplay-orig"
    );

    let (code, _, stderr) = run(&["dlc", "install-uplay", "r3", &game_s]);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <r1|r2>: r3"));
}

#[test]
fn manifest_check_command_reports_empty_tracking_dir() {
    let dir = TempDir::new("manifest-check-bin");
    let tracking = dir.path().join("missing");
    let tracking_s = tracking.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&["manifest", "check", &tracking_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout.trim().lines().last(), Some("[]"));
}

#[test]
fn cloud_restore_entry_command_restores_local_backup_with_safety_copy() {
    let dir = TempDir::new("cloud-restore-entry");
    let backup = dir.path().join("backups").join("730 - Game");
    fs::create_dir_all(backup.join("save")).unwrap();
    fs::write(backup.join("save").join("slot.sav"), b"backed-up").unwrap();
    let target = dir.path().join("save-target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("slot.sav"), b"old-save").unwrap();
    let entry = dir.path().join("entry.json");
    fs::write(
        &entry,
        serde_json::json!({
            "schema_version": 2,
            "folder_path": backup.display().to_string(),
            "app_id": 730,
            "game_name": "Game",
            "sources": [{
                "source_path": target.display().to_string(),
                "storage_path": "save"
            }]
        })
        .to_string(),
    )
    .unwrap();
    let safety = dir.path().join("safety");
    let entry_s = entry.to_string_lossy().into_owned();
    let safety_s = safety.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&[
        "cloud",
        "restore-entry",
        &entry_s,
        "--backup-root",
        &safety_s,
        "--timestamp",
        "20250101_000000",
    ]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert_eq!(fs::read(target.join("slot.sav")).unwrap(), b"backed-up");
    let result_line = stdout
        .lines()
        .rev()
        .find(|line| line.starts_with('{'))
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(result_line).unwrap();
    assert_eq!(result["ok"], true);
    assert!(
        safety
            .join("SteaMidraAllSaves")
            .join("_restore_safety")
            .join("20250101_000000")
            .exists()
    );

    let missing = dir.path().join("missing.json");
    let (code, _, _stderr) = run(&["cloud", "restore-entry", missing.to_string_lossy().as_ref()]);
    assert_eq!(code, 1);
}

#[test]
fn manifest_preserve_command_polls_and_reports_summary() {
    let dir = TempDir::new("preserve-bin");
    let steam = dir.path().join("steam");
    let staging = dir.path().join("staging");
    fs::create_dir_all(steam.join("depotcache")).unwrap();
    fs::create_dir_all(&staging).unwrap();
    fs::write(steam.join("depotcache").join("731_555.manifest"), b"m").unwrap();
    fs::write(staging.join("731_555.manifest"), b"m").unwrap();
    let steam_s = steam.to_string_lossy().into_owned();
    let staging_s = staging.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&[
        "manifest",
        "preserve",
        &steam_s,
        &staging_s,
        "--interval-secs",
        "0",
        "--iterations",
        "1",
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let summary: serde_json::Value = serde_json::from_str(
        stdout
            .lines()
            .find(|line| line.starts_with('{'))
            .expect("preserve summary"),
    )
    .unwrap();
    assert_eq!(summary["restored"], 0);
    assert_eq!(summary["iterations"], 1);
    assert_eq!(summary["directories"], 1);
    assert!(steam.join("depotcache").join("731_555.manifest").exists());

    let missing = dir.path().join("no-steam");
    let (code, _, _stderr) = run(&[
        "manifest",
        "preserve",
        missing.to_string_lossy().as_ref(),
        &staging_s,
        "--iterations",
        "1",
    ]);
    assert_eq!(code, 1);
}

#[test]
fn export_ids_command_writes_sorted_lua_ids() {
    let dir = TempDir::new("export-ids");
    let steam = dir.path().join("steam");
    let stplug = steam.join("config").join("stplug-in");
    fs::create_dir_all(&stplug).unwrap();
    fs::write(stplug.join("730.lua"), b"addappid(730)").unwrap();
    fs::write(stplug.join("123.lua"), b"addappid(123)").unwrap();
    fs::write(stplug.join("notes.txt"), b"ignore").unwrap();
    let export = dir.path().join("ids.txt");
    let steam_s = steam.to_string_lossy().into_owned();
    let export_s = export.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&["export-ids", &steam_s, &export_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Exported 2 IDs to:"));
    assert_eq!(fs::read_to_string(&export).unwrap(), "123\n730\n");

    let sls_config = dir.path().join("config.yaml");
    fs::write(&sls_config, "AdditionalApps:\n  - 7\n  - 42\n").unwrap();
    let sls_s = sls_config.to_string_lossy().into_owned();
    let (code, _, stderr) = run(&["export-ids", &steam_s, &export_s, "--sls-config", &sls_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(fs::read_to_string(&export).unwrap(), "7\n42\n");

    let (code, _, stderr) = run(&["export-ids", &steam_s]);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <export_path>"));
}

#[test]
fn analytics_commands_render_dashboard_and_export_summary() {
    let dir = TempDir::new("analytics");
    let data = dir.path().join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(
        data.join("analytics.json"),
        serde_json::json!({
            "operations": [
                {"timestamp": 1.0, "operation_type": "download", "app_id": "730", "success": true, "duration": 2.0},
                {"timestamp": 2.0, "operation_type": "download", "app_id": "730", "success": false, "duration": 4.0, "error_message": "boom"}
            ],
            "total_downloads": 2,
            "total_successes": 1,
            "total_failures": 1,
            "feature_usage": {"process_lua_full": 3}
        })
        .to_string(),
    )
    .unwrap();
    let data_s = data.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&["analytics", "dashboard", "--data-dir", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("SteaMidra Analytics Dashboard"));
    assert!(stdout.contains("Total Operations: 2"));
    assert!(stdout.contains("App ID 730: 2 downloads"));
    assert!(stdout.contains("process_lua_full: 3 times"));

    let output = dir.path().join("export.json");
    let output_s = output.to_string_lossy().into_owned();
    let (code, stdout, stderr) = run(&["analytics", "export", &output_s, "--data-dir", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Analytics exported to:"));
    let exported: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&output).unwrap()).unwrap();
    assert_eq!(exported["summary"]["total_downloads"], 2);
    assert_eq!(exported["most_downloaded_games"][0]["app_id"], "730");

    let (code, _, stderr) = run(&["analytics"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing analytics subcommand"));
}

#[test]
fn covers_command_reports_stats_and_clears_cache() {
    let dir = TempDir::new("covers-cli");
    let data = dir.path().join("data");
    let cache_dir = data.join("SteaMidra").join("image_cache");
    fs::create_dir_all(&cache_dir).unwrap();
    fs::write(cache_dir.join("730.jpg"), b"jpegdata").unwrap();
    fs::write(cache_dir.join("570.jpg"), b"more").unwrap();
    let data_s = data.to_string_lossy().into_owned();

    let (code, stdout, stderr) = run(&["covers", "stats", "--data-dir", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let stats: serde_json::Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(stats["size"], 2);
    assert_eq!(stats["disk_usage"], 12);

    let (code, stdout, stderr) = run(&["covers", "clear", "--data-dir", &data_s]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"size\":0"));
    assert!(!cache_dir.join("730.jpg").exists());
    assert!(!cache_dir.join("570.jpg").exists());

    let (code, _, stderr) = run(&["covers", "fetch", "--data-dir", &data_s]);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <app_id>"));
    let (code, _, stderr) = run(&["covers", "bogus"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("unknown covers subcommand: bogus"));
}
