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

//! Tests for the native CDN depot downloader
//! (`sff/downloads/native_downloader.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir, zip_bytes};
use prost::Message as _;
use sff_core::chunks::normalize_manifest_path;
use sff_core::hashing::sha1_hex;
use sff_core::manifest::pb::content_manifest_payload::FileMapping;
use sff_core::manifest::pb::content_manifest_payload::file_mapping::ChunkData;
use sff_core::manifest::{
    ContentManifestMetadata, ContentManifestPayload, PROTOBUF_ENDOFMANIFEST_MAGIC,
    PROTOBUF_METADATA_MAGIC, PROTOBUF_PAYLOAD_MAGIC, PROTOBUF_SIGNATURE_MAGIC,
    aes_symmetric_decrypt,
};
use sff_core::native_downloader::{
    CdnServer, CdnSession, DepotDownloadRequest, FlatChunk, build_flat_chunks, download_depot_with,
    os_filter_allows, preverify_flat_chunks, select_mappings,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

/// Encrypts chunk bytes like Valve: `AES-ECB(iv) || AES-CBC-PKCS7(data, iv)`.
fn encrypt_symmetric(data: &[u8], key: &[u8; 32]) -> Vec<u8> {
    use aes::cipher::block_padding::Pkcs7;
    use aes::cipher::{BlockCipherEncrypt, BlockModeEncrypt, KeyInit, KeyIvInit};

    let iv_block: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let cipher = aes::Aes256::new_from_slice(key).unwrap();
    let mut encrypted_iv = aes::cipher::Block::<aes::Aes256>::default();
    encrypted_iv.copy_from_slice(&iv_block);
    cipher.encrypt_block(&mut encrypted_iv);
    let encryptor = cbc::Encryptor::<aes::Aes256>::new_from_slices(key, &iv_block).unwrap();
    let ciphertext = encryptor.encrypt_padded_vec::<Pkcs7>(data);
    let mut out = Vec::with_capacity(16 + ciphertext.len());
    out.extend_from_slice(&encrypted_iv);
    out.extend_from_slice(&ciphertext);
    out
}

fn sha1_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn build_manifest(depot_id: u32, gid: u64, mappings: Vec<FileMapping>, encrypted: bool) -> Vec<u8> {
    let payload = ContentManifestPayload { mappings };
    let metadata = ContentManifestMetadata {
        depot_id: Some(depot_id),
        gid_manifest: Some(gid),
        filenames_encrypted: Some(encrypted),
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

#[test]
fn aes_symmetric_decrypt_roundtrip_and_rejects_bad_input() {
    let key = [7u8; 32];
    let plain = b"hello chunk payload";
    let ciphertext = encrypt_symmetric(plain, &key);
    assert_eq!(aes_symmetric_decrypt(&ciphertext, &key).unwrap(), plain);
    assert!(aes_symmetric_decrypt(b"short", &key).is_none());
    let mut bad = ciphertext.clone();
    if let Some(last) = bad.last_mut() {
        *last ^= 0xFF;
    }
    assert!(aes_symmetric_decrypt(&bad, &key).is_none());
    let mut not_block = ciphertext.clone();
    not_block.push(0);
    assert!(aes_symmetric_decrypt(&not_block, &key).is_none());
}

#[test]
fn os_filter_rules_and_selective_mapping_filter() {
    assert!(os_filter_allows("Data/file.bin", "all"));
    assert!(os_filter_allows("Data/file.bin", ""));
    assert!(!os_filter_allows("bin/win64/game.exe", "linux"));
    assert!(os_filter_allows("bin/window/game.exe", "linux"));
    assert!(os_filter_allows("bin/linux/game", "linux"));
    assert!(!os_filter_allows("lib/libfoo.so", "windows"));
    assert!(!os_filter_allows("lib/libfoo.dylib", "windows"));
    assert!(!os_filter_allows("lib/linux/libfoo.bin", "windows"));
    assert!(!os_filter_allows("lib/osx/libfoo.bin", "windows"));
    assert!(!os_filter_allows("lib/mac/libfoo.bin", "windows"));
    assert!(os_filter_allows("Data/file.bin", "windows"));

    let manifest = build_manifest(
        100,
        200,
        vec![
            FileMapping {
                filename: Some(r"Data\a.bin".to_string()),
                ..Default::default()
            },
            FileMapping {
                filename: Some("data/Sub/b.bin".to_string()),
                ..Default::default()
            },
            FileMapping {
                filename: Some("Other/c.bin".to_string()),
                ..Default::default()
            },
        ],
        false,
    );
    let parsed = sff_core::manifest::parse_manifest(&manifest).unwrap();
    let mappings = parsed.mappings(None).unwrap();
    let selected = select_mappings(&mappings, Some(&["Data".to_string()])).unwrap();
    assert_eq!(selected.len(), 2);
    assert_eq!(
        normalize_manifest_path(&selected[0].filename).unwrap(),
        "Data/a.bin"
    );
    assert!(select_mappings(&mappings, Some(&["Nope".to_string()])).is_none());
    assert_eq!(select_mappings(&mappings, None).unwrap().len(), 3);
    assert!(select_mappings(&mappings, Some(&[])).is_none());
}

#[test]
fn build_flat_chunks_and_preverify() {
    let tmp = TempDir::new("nd-flat");
    let out = tmp.path().join("game");
    let content = b"hello world";
    let sha = sha1_hex(content);
    let manifest = build_manifest(
        100,
        200,
        vec![
            FileMapping {
                filename: Some(r"Data\file.bin".to_string()),
                size: Some(content.len() as u64),
                flags: Some(0),
                chunks: vec![
                    ChunkData {
                        sha: Some(sha1_bytes(&sha)),
                        offset: Some(0),
                        cb_original: Some(content.len() as u32),
                        cb_compressed: Some(20),
                        ..Default::default()
                    },
                    ChunkData {
                        sha: Some(Vec::new()),
                        offset: Some(0),
                        cb_original: Some(1),
                        cb_compressed: Some(1),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            FileMapping {
                filename: Some("Data".to_string()),
                size: Some(0),
                flags: Some(0x40),
                ..Default::default()
            },
            FileMapping {
                filename: Some(r"Data\win64\tool.exe".to_string()),
                size: Some(4),
                flags: Some(0),
                chunks: vec![ChunkData {
                    sha: Some(sha1_bytes("0123456789abcdef0123456789abcdef01234567")),
                    offset: Some(0),
                    cb_original: Some(4),
                    cb_compressed: Some(8),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
        false,
    );
    let parsed = sff_core::manifest::parse_manifest(&manifest).unwrap();
    let mappings = parsed.mappings(None).unwrap();
    let flat = build_flat_chunks(&mappings, &out, "linux");
    assert_eq!(flat.len(), 1);
    assert_eq!(flat[0].sha, sha);
    assert_eq!(flat[0].offset, 0);
    assert_eq!(flat[0].cb_original, content.len() as u64);
    assert_eq!(flat[0].path, out.join("Data").join("file.bin"));
    assert_eq!(
        fs::metadata(out.join("Data").join("file.bin"))
            .unwrap()
            .len(),
        content.len() as u64
    );

    assert!(preverify_flat_chunks(&flat).is_empty());
    write_file(&flat[0].path, content);
    let verified = preverify_flat_chunks(&flat);
    assert_eq!(verified.len(), 1);
    assert!(verified.contains(&sha));
    write_file(&flat[0].path, b"HELLO WORLD");
    assert!(preverify_flat_chunks(&flat).is_empty());

    let extra = vec![FlatChunk {
        sha: sha.clone(),
        offset: 100,
        cb_original: 5,
        path: flat[0].path.clone(),
    }];
    assert!(preverify_flat_chunks(&extra).is_empty());

    let windows_flat = build_flat_chunks(&mappings, &out, "windows");
    assert_eq!(windows_flat.len(), 2);
    assert!(windows_flat.iter().any(|chunk| chunk.sha == sha));
}

struct FakeCdn {
    servers: Vec<CdnServer>,
    request_code: Option<u64>,
    token: Option<String>,
    token_calls: RefCell<usize>,
}

impl FakeCdn {
    fn new(server: CdnServer, code: Option<u64>, token: Option<&str>) -> FakeCdn {
        FakeCdn {
            servers: vec![server],
            request_code: code,
            token: token.map(str::to_string),
            token_calls: RefCell::new(0),
        }
    }
}

impl CdnSession for FakeCdn {
    fn servers(&self) -> Vec<CdnServer> {
        self.servers.clone()
    }

    fn request_code(&self, _app_id: u64, _depot_id: u64, _manifest_gid: u64) -> Option<u64> {
        self.request_code
    }

    fn auth_token(&self, _app_id: u64, _depot_id: u64, _host: &str) -> Option<String> {
        *self.token_calls.borrow_mut() += 1;
        self.token.clone()
    }
}

fn plain_server() -> CdnServer {
    CdnServer {
        host: "cdn.test".to_string(),
        https: false,
        num_entries: 1,
    }
}

fn download_fixture(content: &[u8]) -> (Vec<u8>, Vec<u8>, [u8; 32], String) {
    let key = [9u8; 32];
    let key_hex = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let sha = sha1_hex(content);
    let chunk_plain_zip = zip_bytes(&[("chunk", content)]);
    let chunk_cipher = encrypt_symmetric(&chunk_plain_zip, &key);
    let manifest = build_manifest(
        100,
        200,
        vec![FileMapping {
            filename: Some(r"Data\file.bin".to_string()),
            size: Some(content.len() as u64),
            flags: Some(0),
            chunks: vec![ChunkData {
                sha: Some(sha1_bytes(&sha)),
                offset: Some(0),
                cb_original: Some(content.len() as u32),
                cb_compressed: Some(chunk_cipher.len() as u32),
                ..Default::default()
            }],
            ..Default::default()
        }],
        false,
    );
    (manifest, chunk_cipher, key, key_hex)
}

#[test]
fn download_depot_from_cdn_manifest_and_chunks() {
    let tmp = TempDir::new("nd-cdn");
    let content = b"hello world";
    let (manifest, chunk_cipher, _key, key_hex) = download_fixture(content);
    let sha = sha1_hex(content);
    let manifest_url = "http://cdn.test/depot/100/manifest/200/5/123?t=abc";
    let chunk_url = format!("http://cdn.test/depot/100/chunk/{sha}?t=abc");
    let http = FakeHttp::new()
        .route(manifest_url, 200, manifest.clone())
        .route(&chunk_url, 200, chunk_cipher.clone());
    let cdn = FakeCdn::new(plain_server(), Some(123), Some("?t=abc"));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let out = tmp.path().join("game");

    let request = DepotDownloadRequest {
        app_id: 100,
        depot_id: 100,
        manifest_gid: 200,
        depot_key_hex: &key_hex,
        output_dir: &out,
        manifest_bytes: None,
        manifest_path: None,
        os_filter: "all",
        include_dirs: None,
        throttle_rate: 0,
        max_hosts: 4,
        retry_base_delay_ms: 0,
        max_workers: 0,
        cancel: None,
        on_progress: None,
    };
    let outcome = download_depot_with(&http, &cdn, &request, &log);
    assert!(outcome.ok);
    assert_eq!(outcome.bytes, content.len() as u64);
    assert_eq!(outcome.downloaded_chunks, 1);
    assert_eq!(outcome.cached_chunks, 0);
    assert_eq!(
        fs::read(out.join("Data").join("file.bin")).unwrap(),
        content
    );
    assert_eq!(*cdn.token_calls.borrow(), 1);
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line == "[native] Manifest from cdn.test")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "[native] 1 files, 1 chunks, 11 bytes")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "[native] Depot 100 done: 11 bytes (0 cached, 1 downloaded)")
    );
    assert_eq!(http.request_count(), 2);

    let requests_before = http.request_count();
    let outcome = download_depot_with(&http, &cdn, &request, &log);
    assert!(outcome.ok);
    assert_eq!(outcome.bytes, content.len() as u64);
    assert_eq!(outcome.downloaded_chunks, 0);
    assert_eq!(outcome.cached_chunks, 1);
    assert_eq!(http.request_count(), requests_before + 1);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[native] Depot 100 fully cached: 1 chunks, 0 downloaded")
    );
}

#[test]
fn download_depot_uses_provided_manifest_and_reports_errors() {
    let tmp = TempDir::new("nd-errors");
    let content = b"hello world";
    let (manifest, chunk_cipher, _key, key_hex) = download_fixture(content);
    let sha = sha1_hex(content);
    let chunk_url = format!("http://cdn.test/depot/100/chunk/{sha}?t=abc");
    let http = FakeHttp::new().route(&chunk_url, 200, chunk_cipher);
    let cdn = FakeCdn::new(plain_server(), Some(123), Some("?t=abc"));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let out = tmp.path().join("provided");
    let request = DepotDownloadRequest {
        app_id: 100,
        depot_id: 100,
        manifest_gid: 200,
        depot_key_hex: &key_hex,
        output_dir: &out,
        manifest_bytes: Some(&manifest),
        manifest_path: None,
        os_filter: "all",
        include_dirs: None,
        throttle_rate: 0,
        max_hosts: 4,
        retry_base_delay_ms: 0,
        max_workers: 0,
        cancel: None,
        on_progress: None,
    };
    let outcome = download_depot_with(&http, &cdn, &request, &log);
    assert!(outcome.ok);
    assert_eq!(
        fs::read(out.join("Data").join("file.bin")).unwrap(),
        content
    );
    assert_eq!(http.request_count(), 1);
    let expected_line = format!(
        "[native] Using provided manifest ({} bytes)",
        manifest.len()
    );
    assert!(logs.borrow().iter().any(|line| line == &expected_line));

    let wrong = build_manifest(999, 200, vec![], false);
    let http_empty = FakeHttp::new();
    let request_wrong = DepotDownloadRequest {
        manifest_bytes: Some(&wrong),
        ..request.clone()
    };
    let outcome = download_depot_with(&http_empty, &cdn, &request_wrong, &log);
    assert!(!outcome.ok);
    assert_eq!(http_empty.request_count(), 0);
    assert!(logs.borrow().iter().any(|line| line
        == "[native] Manifest is for depot 999 (manifest 200), not depot 100 — wrong manifest in bundle/staging, try another source"));

    let cdn_no_code = FakeCdn::new(plain_server(), None, None);
    let request_cdn = DepotDownloadRequest {
        manifest_bytes: None,
        ..request.clone()
    };
    let outcome = download_depot_with(&http_empty, &cdn_no_code, &request_cdn, &log);
    assert!(!outcome.ok);
    assert!(
        logs.borrow().iter().any(|line| line
            == "[native] Manifest download failed: No manifest request code for depot 100")
    );

    let request_include = DepotDownloadRequest {
        manifest_bytes: Some(&manifest),
        include_dirs: Some(&["NoSuchDir".to_string()]),
        ..request.clone()
    };
    let outcome = download_depot_with(&http_empty, &cdn, &request_include, &log);
    assert!(!outcome.ok);
    assert!(logs.borrow().iter().any(|line| line
        == "[native] File selection matched no files in this depot - nothing to download"));

    let request_bad_key = DepotDownloadRequest {
        depot_key_hex: "abcd",
        ..request.clone()
    };
    let outcome = download_depot_with(&http_empty, &cdn, &request_bad_key, &log);
    assert!(!outcome.ok);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("[native] Manifest decrypt failed:"))
    );

    let wrong_key = "00".repeat(32);
    let out_wrong_key = tmp.path().join("wrong_key");
    let request_wrong_key = DepotDownloadRequest {
        depot_key_hex: &wrong_key,
        output_dir: &out_wrong_key,
        ..request.clone()
    };
    let outcome = download_depot_with(&http_empty, &cdn, &request_wrong_key, &log);
    assert!(!outcome.ok);

    let http_bad_chunk = FakeHttp::new().route(&chunk_url, 200, b"garbage".to_vec());
    let out_bad = tmp.path().join("bad");
    let request_bad = DepotDownloadRequest {
        manifest_bytes: Some(&manifest),
        output_dir: &out_bad,
        ..request.clone()
    };
    logs.borrow_mut().clear();
    let outcome = download_depot_with(&http_bad_chunk, &cdn, &request_bad, &log);
    assert!(!outcome.ok);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("[native] Failed chunk "))
    );
}

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sff_core::http::ReqwestClient;

fn multi_chunk_fixture(contents: &[&[u8]]) -> (Vec<u8>, Vec<Vec<u8>>, [u8; 32], String) {
    let key = [11u8; 32];
    let key_hex = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let total_size: usize = contents.iter().map(|content| content.len()).sum();
    let mut chunks = Vec::new();
    let mut chunk_datas = Vec::new();
    let mut offset = 0u64;
    for content in contents {
        let sha = sha1_hex(content);
        let zip = zip_bytes(&[("chunk", content)]);
        let cipher = encrypt_symmetric(&zip, &key);
        chunks.push(ChunkData {
            sha: Some(sha1_bytes(&sha)),
            offset: Some(offset),
            cb_original: Some(content.len() as u32),
            cb_compressed: Some(cipher.len() as u32),
            ..Default::default()
        });
        chunk_datas.push(cipher);
        offset += content.len() as u64;
    }
    let manifest = build_manifest(
        100,
        200,
        vec![FileMapping {
            filename: Some(r"Data\all.bin".to_string()),
            size: Some(total_size as u64),
            flags: Some(0),
            chunks,
            ..Default::default()
        }],
        false,
    );
    (manifest, chunk_datas, key, key_hex)
}

#[test]
fn download_depot_parallel_workers_write_chunks_and_report_progress() {
    let tmp = TempDir::new("nd-parallel");
    let contents: Vec<&[u8]> = vec![b"alpha", b"beta", b"gamma", b"delta"];
    let (manifest, chunk_datas, _key, key_hex) = multi_chunk_fixture(&contents);
    let mut http = FakeHttp::new();
    for (content, cipher) in contents.iter().zip(&chunk_datas) {
        let sha = sha1_hex(content);
        let url = format!("http://cdn.test/depot/100/chunk/{sha}");
        http = http.route(&url, 200, cipher.clone());
    }
    let cdn = FakeCdn::new(plain_server(), Some(123), None);
    let progress: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
    let on_progress = |current: u64, total: u64| {
        progress.lock().unwrap().push((current, total));
    };
    let cancel = || false;
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let out = tmp.path().join("game");
    let request = DepotDownloadRequest {
        app_id: 100,
        depot_id: 100,
        manifest_gid: 200,
        depot_key_hex: &key_hex,
        output_dir: &out,
        manifest_bytes: Some(&manifest),
        manifest_path: None,
        os_filter: "all",
        include_dirs: None,
        throttle_rate: 0,
        max_hosts: 4,
        retry_base_delay_ms: 0,
        max_workers: 4,
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
    };
    let outcome = download_depot_with(&http, &cdn, &request, &log);
    assert!(outcome.ok);
    assert_eq!(outcome.downloaded_chunks, 4);
    assert_eq!(outcome.bytes, 19);
    let expected: Vec<u8> = contents.iter().flat_map(|c| c.iter().copied()).collect();
    assert_eq!(
        fs::read(out.join("Data").join("all.bin")).unwrap(),
        expected
    );
    let progress = progress.lock().unwrap();
    assert!(progress.len() >= 2, "progress: {:?}", *progress);
    assert_eq!(progress.last(), Some(&(19, 19)));
    assert_eq!(http.request_count(), 4);
}

#[test]
fn download_depot_parallel_reports_failure_and_honours_cancellation() {
    let tmp = TempDir::new("nd-parallel-fail");
    let contents: Vec<&[u8]> = vec![b"one", b"two", b"three"];
    let (manifest, chunk_datas, _key, key_hex) = multi_chunk_fixture(&contents);
    let mut http = FakeHttp::new();
    for (index, (content, cipher)) in contents.iter().zip(&chunk_datas).enumerate() {
        let sha = sha1_hex(content);
        let url = format!("http://cdn.test/depot/100/chunk/{sha}");
        if index == 1 {
            http = http.route(&url, 200, b"not-a-chunk".to_vec());
        } else {
            http = http.route(&url, 200, cipher.clone());
        }
    }
    let cdn = FakeCdn::new(plain_server(), Some(123), None);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let out = tmp.path().join("bad");
    let request = DepotDownloadRequest {
        app_id: 100,
        depot_id: 100,
        manifest_gid: 200,
        depot_key_hex: &key_hex,
        output_dir: &out,
        manifest_bytes: Some(&manifest),
        manifest_path: None,
        os_filter: "all",
        include_dirs: None,
        throttle_rate: 0,
        max_hosts: 4,
        retry_base_delay_ms: 0,
        max_workers: 3,
        cancel: None,
        on_progress: None,
    };
    let outcome = download_depot_with(&http, &cdn, &request, &log);
    assert!(!outcome.ok);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("[native] Failed chunk "))
    );

    let http_ok = FakeHttp::new();
    let mut route_http = http_ok;
    for (content, cipher) in contents.iter().zip(&chunk_datas) {
        let sha = sha1_hex(content);
        let url = format!("http://cdn.test/depot/100/chunk/{sha}");
        route_http = route_http.route(&url, 200, cipher.clone());
    }
    let cancelled = AtomicBool::new(false);
    let cancel = || cancelled.load(Ordering::SeqCst);
    let progress = |current: u64, _total: u64| {
        if current > 0 {
            cancelled.store(true, Ordering::SeqCst);
        }
    };
    let out_cancel = tmp.path().join("cancel");
    let request_cancel = DepotDownloadRequest {
        output_dir: &out_cancel,
        max_workers: 1,
        cancel: Some(&cancel),
        on_progress: Some(&progress),
        ..request.clone()
    };
    logs.borrow_mut().clear();
    let outcome = download_depot_with(&route_http, &cdn, &request_cancel, &log);
    assert!(!outcome.ok);
    assert!(outcome.downloaded_chunks < 3);
}

fn serve_chunks_once(
    chunk_datas: &[Vec<u8>],
    paths: &[String],
) -> (String, std::thread::JoinHandle<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let routes: Vec<(String, Vec<u8>)> = paths
        .iter()
        .cloned()
        .zip(chunk_datas.iter().cloned())
        .collect();
    let handle = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let mut served = 0usize;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while served < routes.len() && std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let request_line = request.lines().next().unwrap_or("");
                    let path = request_line.split_whitespace().nth(1).unwrap_or("");
                    let body = routes
                        .iter()
                        .find(|(route, _)| route == path)
                        .map(|(_, body)| body.clone());
                    if let Some(body) = body {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(&body);
                        served += 1;
                    } else {
                        let _ = stream.write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
        served
    });
    (format!("127.0.0.1:{}", addr.port()), handle)
}

#[test]
fn download_depot_against_local_fixture_http_server() {
    let tmp = TempDir::new("nd-fixture-server");
    let contents: Vec<&[u8]> = vec![b"fixture-a", b"fixture-b"];
    let (manifest, chunk_datas, _key, key_hex) = multi_chunk_fixture(&contents);
    let paths: Vec<String> = contents
        .iter()
        .map(|content| format!("/depot/100/chunk/{}", sha1_hex(content)))
        .collect();
    let (host, handle) = serve_chunks_once(&chunk_datas, &paths);
    let http = ReqwestClient::new().unwrap();
    let server = CdnServer {
        host,
        https: false,
        num_entries: 1,
    };
    let cdn = FakeCdn::new(server, Some(123), None);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let out = tmp.path().join("game");
    let request = DepotDownloadRequest {
        app_id: 100,
        depot_id: 100,
        manifest_gid: 200,
        depot_key_hex: &key_hex,
        output_dir: &out,
        manifest_bytes: Some(&manifest),
        manifest_path: None,
        os_filter: "all",
        include_dirs: None,
        throttle_rate: 0,
        max_hosts: 4,
        retry_base_delay_ms: 0,
        max_workers: 2,
        cancel: None,
        on_progress: None,
    };
    let outcome = download_depot_with(&http, &cdn, &request, &log);
    let served = handle.join().unwrap();
    assert_eq!(served, 2);
    assert!(outcome.ok, "logs: {:?}", logs.borrow());
    let expected: Vec<u8> = contents.iter().flat_map(|c| c.iter().copied()).collect();
    assert_eq!(
        fs::read(out.join("Data").join("all.bin")).unwrap(),
        expected
    );
}
