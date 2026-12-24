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

//! GUI Store download, depot picker and multi-enqueue service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use prost::Message as _;
use serde_json::json;
use sff_core::download_plan::DownloadPlan;
use sff_core::game_content::{DepotContentDownloader, DepotContentRequest};
use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_core::manifest::pb::content_manifest_payload::FileMapping;
use sff_core::manifest::{
    ContentManifestMetadata, ContentManifestPayload, PROTOBUF_ENDOFMANIFEST_MAGIC,
    PROTOBUF_METADATA_MAGIC, PROTOBUF_PAYLOAD_MAGIC, PROTOBUF_SIGNATURE_MAGIC,
};
use sff_core::steam_client::appinfo_http_url;
use sff_core::steam_store::store_platforms_url;
use sff_gui::{
    AddGameSource, DownloadHistoryService, QueueService, StoreDownloadRequest, StoreDownloadService,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);
const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-sdown-{label}-{}-{id}", std::process::id()));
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

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

fn seed_steam(steam: &Path) {
    write(
        &steam.join("config").join("config.vdf"),
        br#""InstallConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"depots"
				{
				}
			}
		}
	}
}
"#,
    );
    write(
        &steam.join("config").join("libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t}}\n\t}}\n}}\n",
            steam.display()
        )
        .as_bytes(),
    );
}

struct FakeHttp {
    routes: BTreeMap<String, (u16, String)>,
    requests: Mutex<usize>,
}

impl FakeHttp {
    fn new() -> FakeHttp {
        FakeHttp {
            routes: BTreeMap::new(),
            requests: Mutex::new(0),
        }
    }

    fn route(mut self, url: &str, status: u16, body: &str) -> FakeHttp {
        self.routes
            .insert(url.to_string(), (status, body.to_string()));
        self
    }

    fn request_count(&self) -> usize {
        *self.requests.lock().unwrap()
    }
}

impl HttpClient for FakeHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        *self.requests.lock().unwrap() += 1;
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

fn build_manifest(depot_id: u32, gid: u64, files: &[(&str, u64, u32)]) -> Vec<u8> {
    let mappings = files
        .iter()
        .map(|(name, size, flags)| FileMapping {
            filename: Some((*name).to_string()),
            size: Some(*size),
            flags: Some(*flags),
            ..Default::default()
        })
        .collect();
    let payload = ContentManifestPayload { mappings };
    let metadata = ContentManifestMetadata {
        depot_id: Some(depot_id),
        gid_manifest: Some(gid),
        filenames_encrypted: Some(false),
        ..Default::default()
    };
    let payload_bytes = payload.encode_to_vec();
    let metadata_bytes = metadata.encode_to_vec();
    let mut out = Vec::new();
    out.extend_from_slice(&PROTOBUF_PAYLOAD_MAGIC.to_le_bytes());
    out.extend_from_slice(&(payload_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload_bytes);
    out.extend_from_slice(&PROTOBUF_METADATA_MAGIC.to_le_bytes());
    out.extend_from_slice(&(metadata_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&metadata_bytes);
    out.extend_from_slice(&PROTOBUF_SIGNATURE_MAGIC.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&PROTOBUF_ENDOFMANIFEST_MAGIC.to_le_bytes());
    out
}

struct FakeDownloader {
    depots: Mutex<Vec<u64>>,
}

impl DepotContentDownloader for FakeDownloader {
    fn download_depot(
        &self,
        request: &DepotContentRequest<'_>,
        log: &dyn Fn(&str),
    ) -> Result<u64, String> {
        self.depots.lock().unwrap().push(request.depot.depot_id);
        let path = request
            .output_dir
            .join(format!("{}.bin", request.depot.depot_id));
        fs::write(path, b"data").unwrap();
        log(&format!("downloaded depot {}", request.depot.depot_id));
        Ok(16)
    }
}

#[test]
fn store_download_service_lists_app_depots_sorted_and_filtered() {
    let tmp = TempDir::new("depots");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    fs::create_dir_all(&steam).unwrap();
    let service = StoreDownloadService::new(&steam, &data);
    let body = json!({
        "status": "success",
        "data": {
            "730": {
                "common": {"name": "Test Game"},
                "depots": {
                    "731": {
                        "name": "English Windows Depot",
                        "config": {"oslist": "windows", "language": "english"},
                        "manifests": {
                            "public": {"gid": "111", "size": 100},
                            "beta": {"gid": "112", "size": 250}
                        }
                    },
                    "732": {
                        "name": "Linux Depot",
                        "config": {"oslist": "linux", "language": "english"},
                        "manifests": {"public": {"gid": "222", "size": 80}}
                    },
                    "733": {
                        "name": "All OS Depot",
                        "config": {"oslist": "all"},
                        "manifests": {"public": {"gid": "333", "size": 50}}
                    },
                    "734": {
                        "depotfromapp": "228980",
                        "manifests": {"public": {"size": 999}}
                    },
                    "735": {
                        "name": "Japanese Depot",
                        "config": {"language": "japanese"},
                        "manifests": {"public": {"gid": "444", "size": 20}}
                    },
                    "branches": {"public": {"buildid": "42"}}
                }
            }
        }
    })
    .to_string();
    let http = FakeHttp::new().route(&appinfo_http_url("730"), 200, &body);
    let list = service.app_depots("730", &http);
    assert_eq!(list.name, "Test Game");
    let ids: Vec<&str> = list.depots.iter().map(|depot| depot.id.as_str()).collect();
    assert_eq!(ids, ["731", "732", "733", "735"]);
    assert_eq!(list.depots[0].size, 250);
    assert_eq!(list.depots[0].oslist, "windows");

    let invalid = service.app_depots("abc", &FakeHttp::new());
    assert!(invalid.depots.is_empty());
}

#[test]
fn store_download_service_builds_depot_filetree_from_local_lua_and_manifest() {
    let tmp = TempDir::new("filetree");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed_steam(&steam);
    write(
        &data.join("saved_lua").join("730.lua"),
        format!("addappid(730)\naddappid(761, 0, \"{KEY}\")\nsetManifestid(761, \"555\")\n")
            .as_bytes(),
    );
    let manifest = build_manifest(
        761,
        555,
        &[("bin/game.exe", 10, 0), ("data/save.bin", 20, 0)],
    );
    write(
        &steam.join("depotcache").join("761_555.manifest"),
        &manifest,
    );
    let service = StoreDownloadService::new(&steam, &data);
    let result = service.depot_filetree("730", "761", "", &FakeHttp::new(), &|_| {});
    assert!(result.ok, "error: {}", result.error);
    assert_eq!(result.gid, "555");
    let tree = result.tree.unwrap();
    assert_eq!(tree["name"], "");
    let children = tree["children"].as_array().unwrap();
    assert_eq!(children[0]["name"], "bin");
    assert_eq!(children[0]["children"][0]["name"], "game.exe");
    assert_eq!(children[0]["children"][0]["path"], "bin/game.exe");
    assert_eq!(children[1]["name"], "data");

    let invalid = service.depot_filetree("abc", "761", "", &FakeHttp::new(), &|_| {});
    assert!(!invalid.ok);
    assert!(invalid.error.contains("Invalid"));
}

fn seed_download_fixture(tmp: &TempDir) -> (PathBuf, PathBuf, PathBuf) {
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed_steam(&steam);
    write(
        &steam.join("depotcache").join("731_555.manifest"),
        b"fake-731",
    );
    write(
        &steam.join("depotcache").join("732_556.manifest"),
        b"fake-732",
    );
    let lua = tmp.path().join("game.lua");
    write(
        &lua,
        format!("addappid(730)\naddappid(731, 0, \"{KEY}\")\naddappid(732, 0, \"{KEY}\")\n")
            .as_bytes(),
    );
    (steam, data, lua)
}

fn appinfo_body() -> String {
    json!({
        "status": "success",
        "data": {
            "730": {
                "common": {"name": "Test Game"},
                "config": {"installdir": "Test Game"},
                "depots": {
                    "731": {
                        "name": "Windows Depot",
                        "config": {"oslist": "windows"},
                        "manifests": {"public": {"gid": "555", "size": 10}}
                    },
                    "732": {
                        "name": "Linux Depot",
                        "config": {"oslist": "linux"},
                        "manifests": {"public": {"gid": "556", "size": 10}}
                    },
                    "branches": {"public": {"buildid": "42"}}
                }
            }
        }
    })
    .to_string()
}

#[test]
fn store_download_filters_os_depots_and_writes_output() {
    let tmp = TempDir::new("native-os");
    let (steam, data, lua) = seed_download_fixture(&tmp);
    let service = StoreDownloadService::new(&steam, &data);
    let request = StoreDownloadRequest {
        app_id: "730".to_string(),
        game_name: Some("Test Game".to_string()),
        source: AddGameSource::Local {
            path: lua.display().to_string(),
        },
        mode: "native".to_string(),
        destination: Some(steam.display().to_string()),
        target_os: "windows".to_string(),
        custom_depots: Vec::new(),
        file_filters: BTreeMap::from([("731".to_string(), vec!["Data/file.bin".to_string()])]),
        use_cm: false,
        manifest_folder: None,
    };
    let http = FakeHttp::new().route(&appinfo_http_url("730"), 200, &appinfo_body());
    let downloader = FakeDownloader {
        depots: Mutex::new(Vec::new()),
    };
    let outcome = service
        .store_download_with_downloader(&request, &http, &downloader, &|| false, &|_| {}, &|_| {})
        .unwrap();
    assert_eq!(outcome.plan_depots, vec![731]);
    assert!(outcome.dest_is_library);
    assert_eq!(downloader.depots.lock().unwrap().as_slice(), [731]);
    let plan = DownloadPlan::load(&data.join("plans").join("730.json")).unwrap();
    assert_eq!(plan.depots.len(), 1);
    assert_eq!(plan.depots[0].os_filter, "windows");
    assert_eq!(plan.depots[0].include_dirs, ["Data/file.bin"]);
    let download = outcome.download.unwrap();
    assert_eq!(download.completed_depots, 1);
    assert!(
        Path::new(&download.output_dir)
            .ends_with(Path::new("steamapps").join("common").join("Test Game"))
    );
    assert!(Path::new(&download.output_dir).join("731.bin").exists());
    let history = DownloadHistoryService::new(&data).list();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].app_id, "730");
    assert_eq!(history[0].name, "Test Game");
    assert_eq!(history[0].status, "completed");
    assert_eq!(history[0].mode, "local");
    assert!(history[0].size > 0);
    assert_eq!(history[0].dest_path, download.output_dir);
}

#[test]
fn store_download_custom_depots_and_custom_destination_skip_acf() {
    let tmp = TempDir::new("native-custom");
    let (steam, data, lua) = seed_download_fixture(&tmp);
    let custom_dest = tmp.path().join("custom");
    fs::create_dir_all(&custom_dest).unwrap();
    let service = StoreDownloadService::new(&steam, &data);
    let request = StoreDownloadRequest {
        app_id: "730".to_string(),
        game_name: Some("Test Game".to_string()),
        source: AddGameSource::Local {
            path: lua.display().to_string(),
        },
        mode: "native".to_string(),
        destination: Some(custom_dest.display().to_string()),
        target_os: "custom".to_string(),
        custom_depots: vec!["732".to_string()],
        file_filters: BTreeMap::from([("732".to_string(), vec!["Data".to_string()])]),
        use_cm: false,
        manifest_folder: None,
    };
    let downloader = FakeDownloader {
        depots: Mutex::new(Vec::new()),
    };
    let outcome = service
        .store_download_with_downloader(
            &request,
            &FakeHttp::new(),
            &downloader,
            &|| false,
            &|_| {},
            &|_| {},
        )
        .unwrap();
    assert_eq!(outcome.plan_depots, vec![732]);
    assert!(!outcome.dest_is_library);
    assert!(outcome.added.acf_path.is_none());
    let plan = DownloadPlan::load(&data.join("plans").join("730.json")).unwrap();
    assert_eq!(plan.depots[0].os_filter, "all");
    assert_eq!(plan.depots[0].include_dirs, ["Data"]);
    let download = outcome.download.unwrap();
    assert!(Path::new(&download.output_dir).starts_with(&custom_dest));
    assert!(Path::new(&download.output_dir).join("732.bin").exists());
}

#[test]
fn store_download_library_mode_registers_without_content_download() {
    let tmp = TempDir::new("library");
    let (steam, data, lua) = seed_download_fixture(&tmp);
    let service = StoreDownloadService::new(&steam, &data);
    let request = StoreDownloadRequest {
        app_id: "730".to_string(),
        game_name: Some("Test Game".to_string()),
        source: AddGameSource::Local {
            path: lua.display().to_string(),
        },
        mode: "library".to_string(),
        destination: None,
        target_os: String::new(),
        custom_depots: Vec::new(),
        file_filters: BTreeMap::new(),
        use_cm: false,
        manifest_folder: None,
    };
    let downloader = FakeDownloader {
        depots: Mutex::new(Vec::new()),
    };
    let outcome = service
        .store_download_with_downloader(
            &request,
            &FakeHttp::new(),
            &downloader,
            &|| false,
            &|_| {},
            &|_| {},
        )
        .unwrap();
    assert!(outcome.download.is_none());
    assert!(outcome.added.acf_path.is_some());
    assert!(downloader.depots.lock().unwrap().is_empty());
    assert!(DownloadHistoryService::new(&data).list().is_empty());
}

#[test]
fn store_download_library_mode_uses_selected_steam_library_destination() {
    let tmp = TempDir::new("library-destination");
    let (steam, data, lua) = seed_download_fixture(&tmp);
    let destination = tmp.path().join("H").join("SteamLibrary");
    write(&destination.join("steamapps").join(".keep"), b"");
    let service = StoreDownloadService::new(&steam, &data);
    let request = StoreDownloadRequest {
        app_id: "730".to_string(),
        game_name: Some("Test Game".to_string()),
        source: AddGameSource::Local {
            path: lua.display().to_string(),
        },
        mode: "library".to_string(),
        destination: Some(destination.display().to_string()),
        target_os: String::new(),
        custom_depots: Vec::new(),
        file_filters: BTreeMap::new(),
        use_cm: false,
        manifest_folder: None,
    };
    let downloader = FakeDownloader {
        depots: Mutex::new(Vec::new()),
    };
    let outcome = service
        .store_download_with_downloader(
            &request,
            &FakeHttp::new(),
            &downloader,
            &|| false,
            &|_| {},
            &|_| {},
        )
        .unwrap();
    assert!(outcome.dest_is_library);
    assert!(outcome.download.is_none());
    let acf = outcome.added.acf_path.clone().unwrap();
    assert!(
        Path::new(&acf).starts_with(&destination),
        "acf {acf} should be under {}",
        destination.display()
    );
    assert!(
        destination
            .join("steamapps")
            .join("appmanifest_730.acf")
            .is_file()
    );
    assert!(!steam.join("steamapps").join("appmanifest_730.acf").exists());
    let libraries = sff_core::library::steam_libs(&steam).unwrap();
    assert!(
        libraries
            .iter()
            .any(|library| { library.canonicalize().ok() == destination.canonicalize().ok() })
    );
}

#[test]
fn queue_enqueue_many_dedupes_and_prepares_missing_plan() {
    let tmp = TempDir::new("queue");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed_steam(&steam);
    write(
        &data.join("saved_lua").join("730.lua"),
        format!("addappid(730)\naddappid(731, 0, \"{KEY}\")\n").as_bytes(),
    );
    write(
        &steam.join("depotcache").join("731_555.manifest"),
        b"fake-731",
    );
    let queue = QueueService::new(&steam, &data);
    let result = queue
        .enqueue_many(
            &[
                ("730".to_string(), "Test Game".to_string()),
                ("440".to_string(), "Other".to_string()),
                ("730".to_string(), "Duplicate".to_string()),
                ("bad".to_string(), "Bad".to_string()),
            ],
            "freelua",
        )
        .unwrap();
    assert_eq!(result.added, 2);
    assert_eq!(queue.snapshot().unwrap().items.len(), 2);
    let again = queue
        .enqueue_many(&[("730".to_string(), "Test Game".to_string())], "freelua")
        .unwrap();
    assert_eq!(again.added, 0);
    let plan = queue
        .prepare_queue_plan_with("730", "local", &FakeHttp::new(), &|_| {})
        .unwrap();
    assert_eq!(plan, data.join("plans").join("730.json"));
    assert!(plan.is_file());
}

#[test]
fn store_download_service_reads_ryuu_branches_and_refreshes_cache() {
    let tmp = TempDir::new("branches");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let service = StoreDownloadService::new(&steam, &data);
    let payload = json!({
        "status": "success",
        "data": {
            "730": {
                "depots": {
                    "branches": {
                        "beta": {"buildid": "222", "description": "Beta"},
                        "public": {"buildid": "111"}
                    }
                }
            }
        }
    })
    .to_string();
    let http = FakeHttp::new().route(&appinfo_http_url("730"), 200, &payload);
    let branches = service.app_branches("730", &http, false);
    assert_eq!(branches.len(), 2);
    assert_eq!(branches[0].name, "public");
    assert_eq!(branches[1].name, "beta");
    assert_eq!(service.app_branches("bad", &http, false), Vec::new());
    assert!(
        service
            .app_branches("999", &FakeHttp::new(), false)
            .is_empty()
    );

    let refreshed = service.app_branches("730", &http, true);
    assert_eq!(refreshed.len(), 2);
    assert_eq!(http.request_count(), 2);
}

#[test]
fn store_download_service_reads_app_platforms() {
    let tmp = TempDir::new("platforms");
    let service = StoreDownloadService::new(tmp.path().join("steam"), tmp.path().join("data"));
    let http = FakeHttp::new().route(
        &store_platforms_url(&[730]),
        200,
        &json!({"response": {"store_items": [
            {"appid": 730, "platforms": {"windows": true, "steamos_linux": true}}
        ]}})
        .to_string(),
    );
    assert_eq!(
        service.app_platforms("730", &http),
        vec!["linux".to_string(), "windows".to_string()]
    );
    assert!(service.app_platforms("bad", &http).is_empty());
    assert!(service.app_platforms("999", &FakeHttp::new()).is_empty());
}
