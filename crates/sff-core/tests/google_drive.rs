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

//! Tests for `sff/cloud/google_drive.py` metadata and folder sync logic.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::TempDir;
use serde_json::json;
use sff_core::cloud_saves::backup_save_location_gdrive;
use sff_core::google_drive::{
    BACKUP_ROOT_NAME, DriveClient, DriveItem, DriveOpError, FOLDER_MIME, client_config,
    download_file, download_folder, drive_backup_entry, fetch_meta_from_folder,
    fetch_meta_from_index, find_folder, get_backup_root, get_or_create_folder_with,
    list_backup_locations, list_folder, list_folder_index, meta_file_name, source_path_from_meta,
    upload_file, upload_file_replace, upload_file_smart, upload_folder, write_backup_meta,
};

#[derive(Default)]
struct FakeDrive {
    next_id: RefCell<u32>,
    folders: RefCell<BTreeMap<String, Vec<DriveItem>>>,
    media: RefCell<BTreeMap<String, Vec<u8>>>,
    uploads: RefCell<Vec<String>>,
    updates: RefCell<Vec<String>>,
    rate_limit_creates: RefCell<usize>,
    rate_limit_uploads: RefCell<usize>,
    fail_upload_other: RefCell<bool>,
    conflict_once: RefCell<bool>,
    downloads: RefCell<Vec<String>>,
}

impl FakeDrive {
    fn new() -> Self {
        let fake = FakeDrive::default();
        fake.folders
            .borrow_mut()
            .insert("root".to_string(), Vec::new());
        fake
    }

    fn new_id(&self, prefix: &str) -> String {
        let mut id = self.next_id.borrow_mut();
        *id += 1;
        format!("{prefix}{}", *id)
    }

    fn add_folder(&self, parent: &str, name: &str) -> String {
        let id = self.new_id("folder");
        self.folders
            .borrow_mut()
            .entry(parent.to_string())
            .or_default()
            .push(DriveItem {
                id: id.clone(),
                name: name.to_string(),
                mime_type: FOLDER_MIME.to_string(),
                size: None,
            });
        self.folders.borrow_mut().insert(id.clone(), Vec::new());
        id
    }

    fn add_file(&self, parent: &str, name: &str, id: &str, content: &[u8]) {
        self.folders
            .borrow_mut()
            .entry(parent.to_string())
            .or_default()
            .push(DriveItem {
                id: id.to_string(),
                name: name.to_string(),
                mime_type: "application/octet-stream".to_string(),
                size: Some(content.len() as i64),
            });
        self.media
            .borrow_mut()
            .insert(id.to_string(), content.to_vec());
    }
}

impl DriveClient for FakeDrive {
    fn list_children(&self, parent_id: &str) -> Result<Vec<DriveItem>, DriveOpError> {
        Ok(self
            .folders
            .borrow()
            .get(parent_id)
            .cloned()
            .unwrap_or_default())
    }

    fn create_folder(&self, name: &str, parent_id: &str) -> Result<String, DriveOpError> {
        if *self.conflict_once.borrow() {
            *self.conflict_once.borrow_mut() = false;
            self.add_folder(parent_id, name);
            return Err(DriveOpError::Conflict);
        }
        if *self.rate_limit_creates.borrow() > 0 {
            *self.rate_limit_creates.borrow_mut() -= 1;
            return Err(DriveOpError::RateLimited);
        }
        Ok(self.add_folder(parent_id, name))
    }

    fn upload_file(
        &self,
        local_path: &Path,
        name: &str,
        parent_id: &str,
        existing_id: Option<&str>,
    ) -> Result<(), DriveOpError> {
        if *self.fail_upload_other.borrow() {
            return Err(DriveOpError::Other("boom".to_string()));
        }
        if *self.rate_limit_uploads.borrow() > 0 {
            *self.rate_limit_uploads.borrow_mut() -= 1;
            return Err(DriveOpError::RateLimited);
        }
        let bytes = fs::read(local_path).map_err(|err| DriveOpError::Other(err.to_string()))?;
        if let Some(id) = existing_id {
            self.media
                .borrow_mut()
                .insert(id.to_string(), bytes.clone());
            for items in self.folders.borrow_mut().values_mut() {
                for item in items {
                    if item.id == id {
                        item.name = name.to_string();
                        item.size = Some(bytes.len() as i64);
                    }
                }
            }
            self.updates.borrow_mut().push(name.to_string());
        } else {
            let id = self.new_id("file");
            self.folders
                .borrow_mut()
                .entry(parent_id.to_string())
                .or_default()
                .push(DriveItem {
                    id: id.clone(),
                    name: name.to_string(),
                    mime_type: "application/octet-stream".to_string(),
                    size: Some(bytes.len() as i64),
                });
            self.media.borrow_mut().insert(id, bytes);
            self.uploads.borrow_mut().push(name.to_string());
        }
        Ok(())
    }

    fn download_file(&self, file_id: &str, local_path: &Path) -> Result<(), DriveOpError> {
        let bytes = self
            .media
            .borrow()
            .get(file_id)
            .cloned()
            .ok_or_else(|| DriveOpError::Other("missing".to_string()))?;
        if let Some(parent) = local_path.parent() {
            fs::create_dir_all(parent).map_err(|err| DriveOpError::Other(err.to_string()))?;
        }
        fs::write(local_path, bytes).map_err(|err| DriveOpError::Other(err.to_string()))?;
        self.downloads.borrow_mut().push(file_id.to_string());
        Ok(())
    }

    fn get_media_bytes(&self, file_id: &str) -> Result<Vec<u8>, DriveOpError> {
        self.media
            .borrow()
            .get(file_id)
            .cloned()
            .ok_or_else(|| DriveOpError::Other("missing".to_string()))
    }
}

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn pure_metadata_helpers_match_predecessor() {
    let cfg = client_config("cid", "secret").unwrap();
    let installed = cfg.get("installed").unwrap();
    assert_eq!(installed["client_id"], "cid");
    assert_eq!(installed["client_secret"], "secret");
    assert_eq!(installed["redirect_uris"], json!(["http://localhost"]));
    assert!(client_config("", "secret").is_none());
    assert!(client_config("cid", "").is_none());

    assert_eq!(
        meta_file_name("Steam Userdata", "730 - CS2"),
        "Steam Userdata__730 - CS2.json"
    );
    let dirty = meta_file_name("a/b", "c:d*?\"<>|e\r\n");
    assert!(!dirty.contains('/'));
    assert!(!dirty.contains(':'));
    assert!(!dirty.contains('\n'));
    assert!(meta_file_name(&"x".repeat(250), "y").chars().count() <= 180);

    let schema2 = json!({
        "schema_version": 2,
        "sources": [{"source_path": "/first"}, {"source_path": "/second"}],
        "source_path": "/legacy"
    });
    assert_eq!(source_path_from_meta(&schema2), "/first");
    let schema2_str = json!({"schema_version": "2", "sources": [{"source_path": "/s"}]});
    assert_eq!(source_path_from_meta(&schema2_str), "/s");
    assert_eq!(
        source_path_from_meta(&json!({"source_path": "/legacy"})),
        "/legacy"
    );
    assert_eq!(source_path_from_meta(&json!({"schema_version": 3})), "");
    assert_eq!(
        source_path_from_meta(&json!({"schema_version": 2, "sources": []})),
        ""
    );

    let item = json!({"id": "fid", "name": "730 - CS2"});
    let meta = json!({
        "app_id": 730,
        "game_name": "Counter-Strike 2",
        "backed_up_at": "2025-01-01T00:00:00Z",
        "sources": [{"source_path": "/x"}],
        "schema_version": 2
    });
    let entry = drive_backup_entry(&item, &meta, false);
    assert_eq!(entry["folder_id"], "fid");
    assert_eq!(entry["folder_name"], "730 - CS2");
    assert_eq!(entry["app_id"], 730);
    assert_eq!(entry["game_name"], "Counter-Strike 2");
    assert_eq!(entry["source_path"], "/x");
    assert_eq!(entry["backed_up_at"], "2025-01-01T00:00:00Z");
    assert_eq!(entry["sources"], json!([{"source_path": "/x"}]));
    assert_eq!(entry["schema_version"], 2);
    assert_eq!(entry["legacy_layout"], false);
    let legacy = drive_backup_entry(
        &item,
        &json!({"schema_version": 1, "source_path": "/old"}),
        true,
    );
    assert_eq!(legacy["game_name"], "730 - CS2");
    assert_eq!(legacy["schema_version"], 1);
    assert_eq!(legacy["legacy_layout"], true);
}

#[test]
fn folders_find_create_retry_and_conflict() {
    let fake = FakeDrive::new();
    let root_id = fake.add_folder("root", BACKUP_ROOT_NAME);
    assert_eq!(
        find_folder(&fake, BACKUP_ROOT_NAME, "root"),
        Some(root_id.clone())
    );
    assert_eq!(find_folder(&fake, "missing", "root"), None);
    assert_eq!(
        get_or_create_folder_with(&fake, BACKUP_ROOT_NAME, "root", &|_| {}),
        Some(root_id)
    );

    let sleeps: RefCell<Vec<f64>> = RefCell::new(Vec::new());
    *fake.rate_limit_creates.borrow_mut() = 2;
    let created = get_or_create_folder_with(&fake, "RetryFolder", "root", &|seconds| {
        sleeps.borrow_mut().push(seconds);
    });
    assert!(created.is_some());
    assert_eq!(*sleeps.borrow(), vec![1.0, 2.0]);

    *fake.conflict_once.borrow_mut() = true;
    let conflict_id = get_or_create_folder_with(&fake, "ConflictFolder", "root", &|_| {});
    assert!(conflict_id.is_some());
    assert_eq!(find_folder(&fake, "ConflictFolder", "root"), conflict_id);
}

#[test]
fn list_index_and_smart_upload_skip_update_create() {
    let dir = TempDir::new("gdrive_upload");
    let fake = FakeDrive::new();
    let parent = fake.add_folder("root", "Parent");
    fake.add_file(&parent, "same.bin", "id_same", b"abc");
    fake.add_file(&parent, "changed.bin", "id_changed", b"ab");
    fake.add_file(&parent, "skip.txt", "id_skip", b"z");
    let index = list_folder_index(&fake, &parent);
    assert_eq!(index.get("same.bin"), Some(&("id_same".to_string(), 3)));
    assert_eq!(
        index.get("changed.bin"),
        Some(&("id_changed".to_string(), 2))
    );

    let same = dir.path().join("same.bin");
    let changed = dir.path().join("changed.bin");
    let new_file = dir.path().join("new.bin");
    touch(&same, b"abc");
    touch(&changed, b"abcd");
    touch(&new_file, b"newbytes");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    assert!(upload_file_smart(&fake, &same, &parent, &index, &log));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Skipped (unchanged): same.bin"))
    );
    assert!(upload_file_smart(&fake, &changed, &parent, &index, &log));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Updated: changed.bin"))
    );
    assert!(fake.updates.borrow().contains(&"changed.bin".to_string()));
    assert!(upload_file_smart(&fake, &new_file, &parent, &index, &log));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Uploaded: new.bin"))
    );
    assert!(fake.uploads.borrow().contains(&"new.bin".to_string()));
    assert!(!upload_file_smart(
        &fake,
        &dir.path().join("missing.bin"),
        &parent,
        &index,
        &log
    ));

    assert_eq!(
        upload_file(&fake, &dir.path().join("missing.bin"), &parent, &log),
        None
    );
    *fake.rate_limit_uploads.borrow_mut() = 1;
    assert_eq!(upload_file(&fake, &same, &parent, &log), Some(true));
    *fake.fail_upload_other.borrow_mut() = true;
    assert_eq!(upload_file(&fake, &same, &parent, &log), Some(false));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("[FAIL] same.bin: boom"))
    );
    *fake.fail_upload_other.borrow_mut() = false;

    assert!(upload_file_replace(&fake, &changed, &parent, &log));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Updated: changed.bin"))
    );
}

#[test]
fn upload_folder_recurses_and_caches_folders() {
    let dir = TempDir::new("gdrive_folder");
    let local = dir.path().join("GameSaves");
    touch(&local.join("a.txt"), b"aaa");
    touch(&local.join("sub").join("b.txt"), b"bb");
    let fake = FakeDrive::new();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let mut cache = BTreeMap::new();
    assert!(upload_folder(&fake, &local, "root", &log, &mut cache, None));
    assert!(cache.contains_key(&("GameSaves".to_string(), "root".to_string())));
    let game_folder = cache[&("GameSaves".to_string(), "root".to_string())].clone();
    assert!(cache.contains_key(&("sub".to_string(), game_folder)));
    assert!(fake.uploads.borrow().contains(&"a.txt".to_string()));
    assert!(fake.uploads.borrow().contains(&"b.txt".to_string()));
    let upload_count = fake.uploads.borrow().len();
    assert!(upload_folder(&fake, &local, "root", &log, &mut cache, None));
    assert_eq!(fake.uploads.borrow().len(), upload_count);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Skipped (unchanged): a.txt"))
    );
    assert!(!upload_folder(
        &fake,
        &dir.path().join("missing"),
        "root",
        &log,
        &mut cache,
        None
    ));
}

#[test]
fn download_file_and_folder_handle_errors() {
    let dir = TempDir::new("gdrive_download");
    let fake = FakeDrive::new();
    let parent = fake.add_folder("root", "Saves");
    let sub = fake.add_folder(&parent, "sub");
    fake.add_file(&parent, "a.txt", "f1", b"alpha");
    fake.add_file(&sub, "b.txt", "f2", b"beta");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let dest = dir.path().join("out");
    assert!(download_folder(&fake, &parent, &dest, &log));
    assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(dest.join("sub").join("b.txt")).unwrap(), b"beta");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Downloaded: a.txt"))
    );
    assert!(!download_file(
        &fake,
        "missing_id",
        &dir.path().join("x.bin"),
        &log
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("[FAIL] Download x.bin: missing"))
    );
    assert_eq!(list_folder(&fake, &parent).len(), 2);
}

#[test]
fn backup_meta_and_listing_flat_and_legacy() {
    let dir = TempDir::new("gdrive_backup");
    let fake = FakeDrive::new();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let backup_root = get_backup_root(&fake).unwrap();
    assert_eq!(
        find_folder(&fake, BACKUP_ROOT_NAME, "root"),
        Some(backup_root.clone())
    );

    let meta = json!({
        "schema_version": 2,
        "app_id": 730,
        "game_name": "Counter-Strike 2",
        "source_path": "/saves/cs2",
        "sources": [{"source_path": "/saves/cs2"}],
        "backed_up_at": "2025-01-01T00:00:00Z"
    });
    assert!(write_backup_meta(
        &fake,
        &backup_root,
        "Steam Userdata",
        "730 - CS2",
        &meta,
        &log
    ));
    assert_eq!(
        fetch_meta_from_index(&fake, &backup_root, "Steam Userdata", "730 - CS2"),
        meta
    );
    assert_eq!(
        fetch_meta_from_index(&fake, &backup_root, "Unknown", "missing"),
        json!({})
    );

    let flat = fake.add_folder(&backup_root, "730 - CS2");
    let meta_path = dir.path().join("steamidra_meta.json");
    fs::write(&meta_path, serde_json::to_vec(&meta).unwrap()).unwrap();
    fake.upload_file(&meta_path, "steamidra_meta.json", &flat, None)
        .unwrap();
    assert_eq!(fetch_meta_from_folder(&fake, &flat), meta);

    let games_folder = fake.add_folder(&backup_root, "Games");
    let legacy = fake.add_folder(&games_folder, "440 - TF2");
    let legacy_meta = json!({
        "schema_version": 1,
        "app_id": 440,
        "game_name": "Team Fortress 2",
        "source_path": "/legacy/tf2",
        "backed_up_at": "2024-01-01T00:00:00Z"
    });
    let legacy_path = dir.path().join("legacy_meta.json");
    fs::write(&legacy_path, serde_json::to_vec(&legacy_meta).unwrap()).unwrap();
    fake.upload_file(&legacy_path, "steamidra_meta.json", &legacy, None)
        .unwrap();
    let _internal = fake.add_folder(&backup_root, "_restore_safety");
    let _no_meta = fake.add_folder(&backup_root, "Unbacked");
    let listing = list_backup_locations(&fake);
    let games = listing["All Backups"]["games"].as_array().unwrap();
    assert_eq!(games.len(), 2);
    let flat_entry = games
        .iter()
        .find(|entry| entry["folder_id"] == flat.as_str())
        .unwrap();
    assert_eq!(flat_entry["legacy_layout"], false);
    assert_eq!(flat_entry["game_name"], "Counter-Strike 2");
    let legacy_entry = games
        .iter()
        .find(|entry| entry["folder_id"] == legacy.as_str())
        .unwrap();
    assert_eq!(legacy_entry["legacy_layout"], true);
    assert_eq!(legacy_entry["source_path"], "/legacy/tf2");
    assert_eq!(listing["All Backups"]["folder_id"], backup_root.as_str());

    let empty_fake = FakeDrive::new();
    assert_eq!(list_backup_locations(&empty_fake), json!({}));
    assert!(write_backup_meta(
        &empty_fake,
        "root",
        "loc",
        "folder",
        &json!({}),
        &log
    ));
}

#[test]
fn cloud_saves_gdrive_backup_uploads_sources_and_meta() {
    let dir = TempDir::new("gdrive_cloud_saves");
    let save_dir = dir.path().join("savefiles");
    touch(&save_dir.join("slot1.sav"), b"one");
    touch(&save_dir.join("sub").join("slot2.sav"), b"two");
    let entry = json!({
        "label": "730 - CS2",
        "app_id": 730,
        "game_name": "Counter-Strike 2",
        "location": "Games",
        "sources": [{
            "source_path": save_dir.display().to_string(),
            "storage_path": "01_save",
            "location": "Steam Userdata",
            "file_count": 2
        }]
    });
    let fake = FakeDrive::new();
    let root_id = get_backup_root(&fake).unwrap();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let mut cache = BTreeMap::new();
    assert!(backup_save_location_gdrive(
        &entry,
        &fake,
        &root_id,
        "2025-01-01T00:00:00Z",
        &log,
        Some(&mut cache)
    ));
    let game_id = find_folder(&fake, "730 - CS2", &root_id).unwrap();
    let uploaded_folder = find_folder(&fake, "01_save", &game_id).unwrap();
    let names: Vec<String> = list_folder(&fake, &uploaded_folder)
        .into_iter()
        .map(|item| item.name)
        .collect();
    assert!(names.contains(&"slot1.sav".to_string()));
    assert!(names.contains(&"sub".to_string()));
    let meta = fetch_meta_from_index(&fake, &root_id, "Games", "730 - CS2");
    assert_eq!(meta["schema_version"], 2);
    assert_eq!(meta["app_id"], 730);
    assert_eq!(meta["game_name"], "Counter-Strike 2");
    assert_eq!(meta["backed_up_at"], "2025-01-01T00:00:00Z");
    assert_eq!(meta["location"], "Games");
    let source = &meta["sources"][0];
    assert_eq!(source["storage_path"], "01_save");
    assert_eq!(source["kind"], "steam_userdata");
    assert_eq!(source["file_count"], 2);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Synced to Drive: 730 - CS2"))
    );
    assert!(cache.contains_key(&("01_save".to_string(), game_id)));

    let missing_entry = json!({
        "label": "99 - Missing",
        "app_id": 99,
        "game_name": "Missing",
        "location": "Games",
        "sources": [{
            "source_path": dir.path().join("does-not-exist").display().to_string(),
            "storage_path": "01_save"
        }]
    });
    logs.borrow_mut().clear();
    assert!(!backup_save_location_gdrive(
        &missing_entry,
        &fake,
        &root_id,
        "2025-01-01T00:00:00Z",
        &log,
        None
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("No valid sources to upload: 99 - Missing"))
    );
}
