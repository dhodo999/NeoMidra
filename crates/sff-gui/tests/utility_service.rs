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

//! GUI utility actions tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_core::lua_provider::PROVIDER_URLS;
use sff_gui::{RestartHooks, UtilityService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "sff-gui-utility-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct FakeHttp {
    routes: HashMap<String, (u16, String)>,
}

impl FakeHttp {
    fn new() -> FakeHttp {
        FakeHttp {
            routes: HashMap::new(),
        }
    }

    fn route(mut self, url: &str, status: u16, body: impl Into<String>) -> FakeHttp {
        self.routes.insert(url.to_string(), (status, body.into()));
        self
    }
}

impl HttpClient for FakeHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        match self.routes.get(&request.url) {
            Some((status, body)) => Ok(HttpResponse {
                status: *status,
                headers: Vec::new(),
                body: body.clone().into_bytes(),
            }),
            None => Err(HttpError::Request(format!("offline: {}", request.url))),
        }
    }
}

#[test]
fn utility_service_builds_steam_urls_and_restarts_steam() {
    assert_eq!(
        UtilityService::steam_uri("launch", "730").unwrap(),
        "steam://rungameid/730"
    );
    assert_eq!(
        UtilityService::steam_uri("install", "108600").unwrap(),
        "steam://install/108600"
    );
    assert!(UtilityService::steam_uri("launch", "abc").is_err());
    assert!(UtilityService::steam_uri("bogus", "730").is_err());

    let tmp = TempDir::new("restart");
    let service = UtilityService::new(tmp.path(), tmp.path().join("data"));
    let running = RefCell::new(true);
    let killed = RefCell::new(0usize);
    let launched = RefCell::new(0usize);
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let outcome = service.restart_steam_with(&RestartHooks {
        is_running: &|| *running.borrow(),
        kill: &|| *killed.borrow_mut() += 1,
        wait_stopped: &|| {
            *running.borrow_mut() = false;
            true
        },
        launch: &|| {
            *launched.borrow_mut() += 1;
            (true, "Steam restarted".to_string())
        },
        log: &log,
    });
    assert!(outcome.ok);
    assert_eq!(outcome.message, "Steam restarted");
    assert_eq!(*killed.borrow(), 1);
    assert_eq!(*launched.borrow(), 1);
    assert!(logs.borrow().iter().any(|line| line == "Stopping Steam..."));

    let stuck = service.restart_steam_with(&RestartHooks {
        is_running: &|| true,
        kill: &|| {},
        wait_stopped: &|| false,
        launch: &|| (true, "never".to_string()),
        log: &|_| {},
    });
    assert!(!stuck.ok);
    assert!(stuck.message.contains("did not close"));
}

#[test]
fn utility_service_handles_recent_files_and_provider_actions() {
    let tmp = TempDir::new("provider");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    fs::create_dir_all(&steam).unwrap();
    let service = UtilityService::new(&steam, &data);

    let lua = tmp.path().join("source.lua");
    fs::write(&lua, "addappid(730)\n").unwrap();
    assert!(service.recent_files().is_empty());
    assert!(service.add_recent_file(&lua));
    assert_eq!(service.recent_files(), vec![lua.display().to_string()]);
    assert!(service.clear_recent_files());
    assert!(service.recent_files().is_empty());

    let saved = data.join("saved_lua");
    fs::create_dir_all(&saved).unwrap();
    let key = "a".repeat(64);
    fs::write(
        saved.join("730.lua"),
        format!("addappid(730)\naddappid(731, 0, \"{key}\")\naddappid(999, 0, \"bad\")\n"),
    )
    .unwrap();
    let preview = service.provider_preview();
    assert_eq!(preview.valid, 1);

    let submit_http =
        FakeHttp::new().route(sff_core::lua_provider::SUBMIT_URL, 200, r#"{"id":"sub-1"}"#);
    let submitted = service.provider_submit(&submit_http, &|_| {});
    assert!(submitted.ok, "{}", submitted.message);
    assert!(submitted.message.contains("1 accepted"));
    let after = service.provider_preview();
    assert_eq!(after.valid, 0);
    assert_eq!(after.already_submitted, 1);
    assert!(service.provider_reset().ok);
    assert_eq!(service.provider_preview().valid, 1);

    let update_http = FakeHttp::new().route(
        PROVIDER_URLS[0],
        200,
        format!(r#"{{"731":{{"key":"{key}","name":"Depot","kind":"depot"}}}}"#),
    );
    let updated = service.provider_update(&update_http, 1000, &|_| {});
    assert!(updated.ok, "{}", updated.message);
    assert!(updated.message.contains("1 entries"));
    assert!(data.join("provider_cache/fallback_depotkeys.json").exists());
    let failed = service.provider_update(&FakeHttp::new(), 2000, &|_| {});
    assert!(!failed.ok);
    assert!(failed.message.contains("failed"));
}

#[test]
fn utility_service_manages_applist_steam_updates_keys_and_let_updates() {
    let tmp = TempDir::new("actions");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    fs::create_dir_all(&steam).unwrap();
    let service = UtilityService::new(&steam, &data);

    assert!(service.applist_ids().is_empty());
    let added = service.add_applist_ids("730, 440 570 bad");
    assert_eq!(added.added, 3);
    assert_eq!(added.removed, 0);
    assert_eq!(added.ids, vec![440, 570, 730]);
    assert_eq!(service.applist_ids(), vec![440, 570, 730]);
    let removed = service.remove_applist_ids("730, 999");
    assert_eq!(removed.removed, 1);
    assert_eq!(removed.added, 0);
    assert_eq!(removed.ids, vec![440, 570]);
    assert!(!steam.join("config/stplug-in/730.lua").exists());
    assert_eq!(service.applist_ids(), vec![440, 570]);

    assert_eq!(service.steam_updates_state(), "unknown");
    let state = service.set_steam_updates(true).unwrap();
    assert_eq!(state, "blocked");
    assert_eq!(service.steam_updates_state(), "blocked");
    let state = service.set_steam_updates(false).unwrap();
    assert_eq!(state, "unblocked");

    let config_dir = steam.join("config");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.vdf"),
        r#""InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"depots"
				{
					"730"
					{
						"DecryptionKey"		"abc123"
					}
					"440"
					{
						"DecryptionKey"		"def456"
					}
				}
			}
		}
	}
}
"#,
    )
    .unwrap();
    let keys = service.list_vdf_depot_keys(None).unwrap();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0].depot_id, "440");
    assert_eq!(keys[0].decryption_key, "def456");
    assert_eq!(keys[1].depot_id, "730");
    assert_eq!(keys[1].decryption_key, "abc123");
    assert!(
        service
            .list_vdf_depot_keys(Some(&steam.join("missing.vdf")))
            .is_err()
    );

    assert!(!service.let_updates_enabled(730));
    let enabled = service.set_let_updates(730, true);
    assert!(enabled.ok);
    assert!(service.let_updates_enabled(730));
    assert!(
        steam
            .join("config/stplug-in/730/00_LetUpdate_override.lua")
            .exists()
    );
    let disabled = service.set_let_updates(730, false);
    assert!(disabled.ok);
    assert!(!service.let_updates_enabled(730));
    assert!(
        !steam
            .join("config/stplug-in/730/00_LetUpdate_override.lua")
            .exists()
    );

    let exe = Path::new("C:/SteaMidra/steamidra.exe");
    let install = UtilityService::context_menu_install_commands(exe);
    assert_eq!(install.len(), 3);
    assert!(install[0].contains(&"HKCU\\SOFTWARE\\Classes\\*\\shell\\SteaMidra".to_string()));
    assert!(install[1].contains(&"C:/SteaMidra/steamidra.exe".to_string()));
    assert!(install[2].iter().any(|arg| arg.contains("-f \"%V\"")));
    let uninstall = UtilityService::context_menu_uninstall_commands();
    assert_eq!(uninstall.len(), 2);
    assert!(uninstall[0].contains(&"HKCU\\SOFTWARE\\Classes\\*\\shell\\SFF".to_string()));
}

#[test]
fn utility_service_tests_saved_ryuu_keys() {
    let tmp = TempDir::new("ryuu");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    fs::create_dir_all(&steam).unwrap();
    let service = UtilityService::new(&steam, &data);
    let missing = service.test_ryuu_key(&FakeHttp::new(), false);
    assert!(!missing.ok);
    assert!(missing.message.contains("No Ryuu key"));

    let settings = sff_gui::SettingsService::new(&data);
    settings.set_value("ryuu_key", "abc123").unwrap();
    settings.set_value("ryuu_api_key", "premium456").unwrap();
    settings.set_value("ryuu_key_dead", "True").unwrap();
    let old_http = FakeHttp::new().route(
        "https://generator.ryuu.lol/resellerrequestupdate?appid=440&auth_code=abc123",
        200,
        "ok",
    );
    let accepted = service.test_ryuu_key(&old_http, false);
    assert!(accepted.ok, "{}", accepted.message);
    assert_eq!(settings.get_value("ryuu_key_dead").unwrap(), "");

    let fallback_http = FakeHttp::new().route(
        "https://generator.ryuu.lol/requestupdate?appid=440",
        200,
        "ok",
    );
    let fallback = service.test_ryuu_key(&fallback_http, false);
    assert!(fallback.ok, "{}", fallback.message);
    let premium = service.test_ryuu_key(&fallback_http, true);
    assert!(premium.ok, "{}", premium.message);
    assert!(premium.message.contains("API key"));

    let missing_db = service.test_ryuu_key(
        &FakeHttp::new().route(
            "https://generator.ryuu.lol/requestupdate?appid=440",
            400,
            "bad",
        ),
        true,
    );
    assert!(!missing_db.ok);
    assert!(missing_db.message.contains("appid not in db"));
    let rejected = service.test_ryuu_key(
        &FakeHttp::new().route(
            "https://generator.ryuu.lol/requestupdate?appid=440",
            401,
            "denied",
        ),
        true,
    );
    assert!(!rejected.ok);
    assert!(rejected.message.contains("HTTP 401"));
}

#[test]
fn utility_service_saves_clears_ryuu_session_and_requests_branch() {
    let tmp = TempDir::new("ryuu-session");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    fs::create_dir_all(&steam).unwrap();
    let service = UtilityService::new(&steam, &data);
    assert!(!service.ryuu_session_status().logged_in);

    let saved = service.save_ryuu_session("  SESSION-COOKIE  ").unwrap();
    assert!(saved.logged_in);
    assert!(service.ryuu_session_status().logged_in);
    let settings = sff_gui::SettingsService::new(&data);
    assert_eq!(
        settings.get_value("ryuu_session").unwrap(),
        "SESSION-COOKIE"
    );

    struct BranchHttp {
        requests: Mutex<Vec<HttpRequest>>,
    }
    impl HttpClient for BranchHttp {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
            self.requests.lock().unwrap().push(request.clone());
            Ok(HttpResponse {
                status: 200,
                body: b"{\"message\":\"Branch requested\"}".to_vec(),
                headers: Vec::new(),
            })
        }
    }
    let http = BranchHttp {
        requests: Mutex::new(Vec::new()),
    };
    let message = service.request_ryuu_branch(&http, "730", "beta").unwrap();
    assert_eq!(message, "Branch requested");
    let requests = http.requests.lock().unwrap();
    let request = &requests[0];
    assert_eq!(
        request.url,
        "https://generator.ryuu.lol/requestbranch?appid=730&branch=beta"
    );
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Cookie" && v == "session=SESSION-COOKIE")
    );
    assert!(!request.headers.iter().any(|(k, _)| k == "X-Auth-Key"));

    let cleared = service.clear_ryuu_session().unwrap();
    assert!(!cleared.logged_in);
    assert!(!service.ryuu_session_status().logged_in);
    assert_eq!(settings.get_value("ryuu_session").unwrap(), "");
    let missing = service
        .request_ryuu_branch(&FakeHttp::new(), "730", "beta")
        .unwrap_err();
    assert!(
        missing.contains("No Ryuu premium API key set"),
        "err: {missing}"
    );
}

#[test]
fn utility_service_lists_and_applies_let_updates_pins() {
    let tmp = TempDir::new("letupdates");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let plug = steam.join("config/stplug-in");
    fs::create_dir_all(&plug).unwrap();
    fs::write(
        plug.join("730.lua"),
        "addappid(730) -- Counter-Strike 2\naddappid(731, 1, \"K\")\nsetManifestid(731, \"111\")\n",
    )
    .unwrap();
    fs::write(
        plug.join("440.lua"),
        "addappid(440) -- Team Fortress 2\naddappid(441, 1, \"K\")\n-- setManifestid(441, \"222\")\n",
    )
    .unwrap();
    let service = UtilityService::new(&steam, &data);

    let listed = service.let_updates_games();
    assert!(!listed.helper_exists);
    assert_eq!(listed.games.len(), 2);
    let cs2 = listed
        .games
        .iter()
        .find(|game| game.app_id == "730")
        .unwrap();
    assert_eq!(cs2.name, "Counter-Strike 2");
    assert!(!cs2.allow_update);
    assert_eq!(cs2.active_pins, 1);
    assert_eq!(cs2.pin_depots, vec!["731".to_string()]);
    let tf2 = listed
        .games
        .iter()
        .find(|game| game.app_id == "440")
        .unwrap();
    assert!(tf2.allow_update);

    let helper = service.set_let_updates_helper(true);
    assert!(helper.ok);
    assert!(helper.helper_exists);
    assert!(plug.join("00_LetUpdate_override.lua").exists());

    let unlocked = service.add_let_updates_game("730");
    assert!(unlocked.ok, "{:?}", unlocked.errors);
    assert_eq!(unlocked.changed_games, 1);
    assert!(
        fs::read_to_string(plug.join("730.lua"))
            .unwrap()
            .contains("-- setManifestid(731")
    );
    // Existing selections stay allowed when adding one more game.
    assert!(
        fs::read_to_string(plug.join("440.lua"))
            .unwrap()
            .contains("-- setManifestid(441")
    );
    assert!(
        unlocked
            .games
            .iter()
            .find(|game| game.app_id == "730")
            .unwrap()
            .allow_update
    );
    assert!(
        unlocked
            .games
            .iter()
            .find(|game| game.app_id == "440")
            .unwrap()
            .allow_update
    );
    let repeat = service.add_let_updates_game("730");
    assert!(repeat.ok, "{:?}", repeat.errors);
    assert_eq!(repeat.changed_games, 0);

    let applied = service.apply_let_updates(&["730".to_string()]);
    assert!(applied.ok, "{:?}", applied.errors);
    assert_eq!(applied.changed_games, 1);
    assert!(applied.global_override);
    assert_eq!(applied.games.len(), 2);
    assert!(
        applied
            .games
            .iter()
            .find(|game| game.app_id == "730")
            .unwrap()
            .allow_update
    );
    assert!(
        !applied
            .games
            .iter()
            .find(|game| game.app_id == "440")
            .unwrap()
            .allow_update
    );
    let helper_text = fs::read_to_string(plug.join("00_LetUpdate_override.lua")).unwrap();
    assert!(helper_text.contains("[731] = true"));
    assert!(
        fs::read_to_string(plug.join("730.lua"))
            .unwrap()
            .contains("-- setManifestid(731")
    );

    let disabled = service.apply_let_updates(&[]);
    assert!(disabled.ok, "{:?}", disabled.errors);
    assert!(
        !disabled
            .games
            .iter()
            .find(|game| game.app_id == "730")
            .unwrap()
            .allow_update
    );
    assert!(
        !disabled
            .games
            .iter()
            .find(|game| game.app_id == "440")
            .unwrap()
            .allow_update
    );
    assert!(
        fs::read_to_string(plug.join("730.lua"))
            .unwrap()
            .contains("setManifestid(731")
    );

    let removed = service.set_let_updates_helper(false);
    assert!(removed.ok);
    assert!(!removed.helper_exists);
    assert!(!plug.join("00_LetUpdate_override.lua").exists());
}

#[test]
fn utility_service_checks_migrates_and_dismisses_lua_folder_files() {
    let tmp = TempDir::new("lua-migration");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let source = steam.join("config").join("lua");
    let target = steam.join("config").join("stplug-in");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("aaa.lua"), "addappid(1)\n").unwrap();
    fs::write(source.join("bbb.lua"), "addappid(2)\n").unwrap();
    let service = UtilityService::new(&steam, &data);
    let store = sff_core::settings::SettingsStore::new(
        data.join("settings.bin"),
        data.join(".sff_encryption_key"),
    );
    store
        .set(
            "lua_folder_migration_known",
            rmpv::Value::String("[\"bbb.lua\"]".into()),
        )
        .unwrap();

    let check = service.check_lua_folder_migration();
    assert_eq!(check.files, vec!["aaa.lua", "bbb.lua"]);
    assert_eq!(check.known, vec!["bbb.lua"]);
    assert_eq!(check.new, vec!["aaa.lua"]);

    let migrated = service.migrate_lua_folder(&["aaa.lua".to_string()]);
    assert!(migrated.ok);
    assert_eq!(migrated.moved, 1);
    assert_eq!(migrated.skipped, 0);
    assert_eq!(migrated.missing, 0);
    assert!(migrated.message.contains("Migrated 1 Lua file"));
    assert!(!source.join("aaa.lua").exists());
    assert!(target.join("aaa.lua").exists());
    assert_eq!(
        service.check_lua_folder_migration().new,
        Vec::<String>::new()
    );

    fs::write(source.join("bbb.lua"), "old\n").unwrap();
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("bbb.lua"), "existing").unwrap();
    let skipped = service.migrate_lua_folder(&["bbb.lua".to_string()]);
    assert!(skipped.ok);
    assert_eq!(skipped.skipped, 1);
    assert!(skipped.message.contains("skipped 1"));
    assert!(source.join("bbb.lua").exists());

    let empty = service.migrate_lua_folder(&[]);
    assert!(!empty.ok);
    assert_eq!(empty.message, "Nothing to migrate.");

    fs::write(source.join("ccc.lua"), "addappid(3)\n").unwrap();
    service.lua_folder_migration_dismiss(&["../ccc.lua".to_string()]);
    let after = service.check_lua_folder_migration();
    assert!(after.new.is_empty());
    assert!(after.known.contains(&"ccc.lua".to_string()));
}

#[test]
fn utility_service_requests_ryuu_branch_with_saved_premium_key() {
    let tmp = TempDir::new("ryuu-branch");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let service = UtilityService::new(&steam, &data);
    let http = FakeHttp::new().route(
        "https://generator.ryuu.lol/requestbranch?appid=730&branch=beta",
        200,
        r#"{"message":"Branch requested"}"#,
    );
    assert_eq!(
        service.request_ryuu_branch(&http, "730", "beta"),
        Err("No Ryuu premium API key set. Add it in Settings.".to_string())
    );
    let store = sff_core::settings::SettingsStore::new(
        data.join("settings.bin"),
        data.join(".sff_encryption_key"),
    );
    store.set_hidden("ryuu_api_key", "PREMIUM").unwrap();
    assert_eq!(
        service.request_ryuu_branch(&http, "730", "beta"),
        Ok("Branch requested".to_string())
    );
    assert_eq!(
        service.request_ryuu_branch(&http, "abc", "beta"),
        Err("Enter a numeric App ID.".to_string())
    );
    assert_eq!(
        service.request_ryuu_branch(&http, "730", "public"),
        Err("Select a non-public branch first.".to_string())
    );
}

#[test]
fn utility_service_reports_provider_cache_status() {
    let tmp = TempDir::new("provider-status");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let service = UtilityService::new(&steam, &data);
    let initial = service.provider_cache_status(1_000);
    assert!(!initial.available);
    assert_eq!(initial.size_bytes, 0);
    assert_eq!(initial.last_attempt_at, 0);
    assert_eq!(initial.last_success_at, 0);
    assert!(initial.due);
    assert_eq!(initial.interval_seconds, 6 * 60 * 60);

    fs::create_dir_all(data.join("provider_cache")).unwrap();
    fs::write(
        data.join("provider_cache").join("fallback_depotkeys.json"),
        b"{\"730\":{}}",
    )
    .unwrap();
    let store = sff_core::settings::SettingsStore::new(
        data.join("settings.bin"),
        data.join(".sff_encryption_key"),
    );
    store
        .set(
            "provider_last_update_attempt",
            rmpv::Value::String("5000".into()),
        )
        .unwrap();
    store
        .set(
            "provider_last_update_success",
            rmpv::Value::String("5000".into()),
        )
        .unwrap();
    store
        .set(
            "provider_last_update_error",
            rmpv::Value::String("old error".into()),
        )
        .unwrap();
    let status = service.provider_cache_status(6_000);
    assert!(status.available);
    assert!(status.size_bytes > 0);
    assert_eq!(status.last_attempt_at, 5_000);
    assert_eq!(status.last_success_at, 5_000);
    assert_eq!(status.last_error, "old error");
    assert!(!status.due);
    assert!(service.provider_cache_status(100_000).due);
}
