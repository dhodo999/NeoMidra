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

//! Native Steam CDN depot downloader.
//!
//! Port of `sff/downloads/native_downloader.py`: manifest fetch from the
//! CDN (or supplied bytes), identity check, decryption, selective download
//! filtering, chunk pre-verification and chunk fetch/decrypt/decompress/
//! verify/write. The Steam CM session (`request_code`, auth token, server
//! list) is injected through [`CdnSession`]; chunk downloads run on a bounded
//! worker pool with round-robin host rotation, retries, shared leaky-bucket
//! pacing, cancellation, progress callbacks and timeout-safe shutdown.

use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;

use crate::chunks::{
    SpeedThrottle, chunk_sha1_hex, decompress_chunk, manifest_ids, normalize_manifest_path,
    path_selected,
};
use crate::hashing::sha1_hex;
use crate::http::{HttpClient, HttpRequest};
use crate::manifest::{ManifestMapping, aes_symmetric_decrypt, parse_manifest};

const CHUNK_RETRIES: u32 = 3;
/// Default chunk worker count when `max_workers` is 0.
pub const DEFAULT_MAX_WORKERS: usize = 8;

/// One CDN server entry from the Steam CM session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdnServer {
    /// Host (may include a non-standard port).
    pub host: String,
    /// Whether HTTPS is mandatory for this server.
    pub https: bool,
    /// Load-balancer entry count (how often the host appears in the pool).
    pub num_entries: u32,
}

/// Steam CM session information needed by the CDN downloader.
pub trait CdnSession {
    /// CDN servers, best-first.
    fn servers(&self) -> Vec<CdnServer>;
    /// Manifest request code for `(app_id, depot_id, manifest_gid)`.
    fn request_code(&self, app_id: u64, depot_id: u64, manifest_gid: u64) -> Option<u64>;
    /// CDN auth token query suffix for `host` (e.g. `?t=...`).
    fn auth_token(&self, app_id: u64, depot_id: u64, host: &str) -> Option<String>;
}

/// One chunk to fetch or verify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatChunk {
    /// Expected SHA-1 hex digest.
    pub sha: String,
    /// Byte offset within the output file.
    pub offset: u64,
    /// Uncompressed chunk size.
    pub cb_original: u64,
    /// Destination file path.
    pub path: PathBuf,
}

/// Progress sink: `(bytes_done, total_bytes)`.
pub type DownloadProgressFn<'a> = dyn Fn(u64, u64) + Sync + 'a;
/// Cancellation probe polled between chunks and during retry/throttle waits.
pub type DownloadCancelFn<'a> = dyn Fn() -> bool + Sync + 'a;

/// Parameters for [`download_depot_with`].
#[derive(Clone)]
pub struct DepotDownloadRequest<'a> {
    /// Owning app id (CDN auth + request code).
    pub app_id: u64,
    /// Depot id.
    pub depot_id: u64,
    /// Manifest GID.
    pub manifest_gid: u64,
    /// Depot decryption key as 64 hex chars.
    pub depot_key_hex: &'a str,
    /// Output folder.
    pub output_dir: &'a Path,
    /// Pre-fetched manifest bytes (skips CDN manifest fetch).
    pub manifest_bytes: Option<&'a [u8]>,
    /// Path to a manifest file (takes precedence over `manifest_bytes`).
    pub manifest_path: Option<&'a Path>,
    /// OS filter: `""`/`"all"`, `"windows"` or `"linux"`.
    pub os_filter: &'a str,
    /// Selective download directories; `Some` with no matches fails.
    pub include_dirs: Option<&'a [String]>,
    /// Speed limit in bytes/second (0 disables).
    pub throttle_rate: u64,
    /// Maximum hosts kept in the active chunk pool.
    pub max_hosts: usize,
    /// Base retry delay in milliseconds (0 disables sleeping).
    pub retry_base_delay_ms: u64,
    /// Chunk worker threads (0 uses [`DEFAULT_MAX_WORKERS`], clamped 1..=64).
    pub max_workers: usize,
    /// Optional cancellation probe.
    pub cancel: Option<&'a DownloadCancelFn<'a>>,
    /// Optional progress observer.
    pub on_progress: Option<&'a DownloadProgressFn<'a>>,
}

/// Download outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DepotDownloadOutcome {
    /// Whether the depot completed.
    pub ok: bool,
    /// Bytes written (or total depot size when everything was cached).
    pub bytes: u64,
    /// Chunks downloaded this run.
    pub downloaded_chunks: usize,
    /// Chunks already valid on disk.
    pub cached_chunks: usize,
}

fn parse_depot_key(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let value = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    let mut key = [0u8; 32];
    for (index, slot) in key.iter_mut().enumerate() {
        let high = value(bytes[index * 2])?;
        let low = value(bytes[index * 2 + 1])?;
        *slot = (high << 4) | low;
    }
    Some(key)
}

/// Whether a normalized manifest path passes the OS filter.
pub fn os_filter_allows(filename: &str, filter: &str) -> bool {
    if filter.is_empty() || filter == "all" {
        return true;
    }
    let lower = filename.to_lowercase();
    static OS_DIR: OnceLock<Option<Regex>> = OnceLock::new();
    let os_dir = OS_DIR.get_or_init(|| Regex::new(r"/(linux|osx|mac)/").ok());
    if filter == "linux" {
        if lower.contains("/win") && !lower.contains("/window") {
            return false;
        }
        return true;
    }
    if filter == "windows" {
        if lower.ends_with(".so") || lower.ends_with(".dylib") {
            return false;
        }
        if os_dir.as_ref().is_some_and(|regex| regex.is_match(&lower)) {
            return false;
        }
        return true;
    }
    true
}

/// Applies the `include_dirs` filter: `None` keeps everything, `Some` keeps
/// mappings whose normalized path equals or sits inside a listed directory
/// (case-insensitive), returning `None` when nothing matched.
pub fn select_mappings(
    mappings: &[ManifestMapping],
    include_dirs: Option<&[String]>,
) -> Option<Vec<ManifestMapping>> {
    let Some(dirs) = include_dirs else {
        return Some(mappings.to_vec());
    };
    let normalized_dirs: Vec<String> = dirs
        .iter()
        .filter_map(|dir| normalize_manifest_path(dir))
        .map(|dir| dir.to_lowercase())
        .collect();
    let kept: Vec<ManifestMapping> = mappings
        .iter()
        .filter(|mapping| {
            normalize_manifest_path(&mapping.filename)
                .is_some_and(|norm| path_selected(&norm, &normalized_dirs))
        })
        .cloned()
        .collect();
    if kept.is_empty() { None } else { Some(kept) }
}

fn hex_string(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Builds the flat chunk list for `mappings`: skips directory records
/// (flag `0x40`), unsafe names and OS-filtered files, preallocates output
/// files to their mapping size and drops chunks without a SHA-1.
pub fn build_flat_chunks(
    mappings: &[ManifestMapping],
    output_dir: &Path,
    os_filter: &str,
) -> Vec<FlatChunk> {
    let mut flat = Vec::new();
    for mapping in mappings {
        let Some(filename) = normalize_manifest_path(&mapping.filename) else {
            continue;
        };
        if mapping.flags & 0x40 != 0 {
            continue;
        }
        if !os_filter_allows(&filename, os_filter) {
            continue;
        }
        let file_path = output_dir.join(&filename);
        if let Some(parent) = file_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if mapping.size > 0
            && !file_path.exists()
            && let Ok(file) = std::fs::File::create(&file_path)
        {
            let _ = file.set_len(mapping.size);
        }
        for chunk in &mapping.chunks {
            if chunk.sha.is_empty() {
                continue;
            }
            flat.push(FlatChunk {
                sha: hex_string(&chunk.sha),
                offset: chunk.offset,
                cb_original: u64::from(chunk.cb_original),
                path: file_path.clone(),
            });
        }
    }
    flat
}

/// SHA-1 hex digests of chunks whose bytes already match on disk.
pub fn preverify_flat_chunks(flat: &[FlatChunk]) -> HashSet<String> {
    let mut verified = HashSet::new();
    for chunk in flat {
        let Ok(meta) = std::fs::metadata(&chunk.path) else {
            continue;
        };
        if chunk.offset.saturating_add(chunk.cb_original) > meta.len() {
            continue;
        }
        let Ok(mut file) = std::fs::File::open(&chunk.path) else {
            continue;
        };
        if file.seek(SeekFrom::Start(chunk.offset)).is_err() {
            continue;
        }
        let mut buffer = vec![0u8; chunk.cb_original as usize];
        if file.read_exact(&mut buffer).is_err() {
            continue;
        }
        if sha1_hex(&buffer).eq_ignore_ascii_case(&chunk.sha) {
            verified.insert(chunk.sha.clone());
        }
    }
    verified
}

fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn unwrap_manifest_bytes(data: &[u8]) -> Vec<u8> {
    if data.starts_with(b"PK\x03\x04")
        && let Ok(Some(inner)) = crate::archive::read_nth_file_from_zip_bytes(0, data)
    {
        return inner;
    }
    data.to_vec()
}

fn mark_chunk_failed(failed: &AtomicBool, slot: &Mutex<Option<String>>, sha: &str) {
    if let Ok(mut guard) = slot.lock()
        && guard.is_none()
    {
        *guard = Some(sha.to_string());
    }
    failed.store(true, Ordering::SeqCst);
}

fn sleep_cancelable(seconds: f64, cancel: Option<&DownloadCancelFn<'_>>) -> bool {
    if !(seconds.is_finite() && seconds > 0.0) {
        return cancel.is_some_and(|probe| probe());
    }
    let deadline = Instant::now() + Duration::from_secs_f64(seconds);
    loop {
        if cancel.is_some_and(|probe| probe()) {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(50)));
    }
}

/// Downloads one depot directly from the Steam CDN.
pub fn download_depot_with(
    http: &dyn HttpClient,
    cdn: &dyn CdnSession,
    request: &DepotDownloadRequest<'_>,
    log: &dyn Fn(&str),
) -> DepotDownloadOutcome {
    let mut outcome = DepotDownloadOutcome::default();
    let _ = std::fs::create_dir_all(request.output_dir);
    let Some(key) = parse_depot_key(request.depot_key_hex) else {
        log("[native] Manifest decrypt failed: depot key must be 64 hex characters");
        return outcome;
    };
    let mut servers = cdn.servers();
    if servers.is_empty() {
        servers.push(CdnServer {
            host: "steampipe.akamaized.net".to_string(),
            https: false,
            num_entries: 1,
        });
    }
    let mut auth_token = String::new();
    for server in &servers {
        if let Some(token) = cdn.auth_token(request.app_id, request.depot_id, &server.host)
            && !token.is_empty()
        {
            auth_token = token;
            break;
        }
    }

    let mut manifest_bytes: Option<Vec<u8>> = request.manifest_bytes.map(<[u8]>::to_vec);
    if let Some(path) = request.manifest_path
        && let Ok(bytes) = std::fs::read(path)
    {
        manifest_bytes = Some(bytes);
    }
    if let Some(bytes) = &manifest_bytes
        && !bytes.is_empty()
    {
        log(&format!(
            "[native] Using provided manifest ({} bytes)",
            bytes.len()
        ));
    }
    let manifest_bytes = match manifest_bytes.filter(|bytes| !bytes.is_empty()) {
        Some(bytes) => bytes,
        None => {
            let Some(code) =
                cdn.request_code(request.app_id, request.depot_id, request.manifest_gid)
            else {
                log(&format!(
                    "[native] Manifest download failed: No manifest request code for depot {}",
                    request.depot_id
                ));
                return outcome;
            };
            let mut last_err = String::new();
            let mut found = None;
            for server in &servers {
                let scheme = if server.https { "https" } else { "http" };
                let url = format!(
                    "{scheme}://{}/depot/{}/manifest/{}/5/{code}{auth_token}",
                    server.host, request.depot_id, request.manifest_gid
                );
                last_err = format!("HTTP error from {}", server.host);
                let http_request = HttpRequest::get(url).timeout_ms(60_000);
                if let Ok(response) = http.send(&http_request)
                    && response.is_success()
                    && !response.body.is_empty()
                {
                    log(&format!("[native] Manifest from {}", server.host));
                    found = Some(response.body);
                    break;
                }
            }
            match found {
                Some(bytes) => bytes,
                None => {
                    log(&format!("[native] Manifest download failed: {last_err}"));
                    return outcome;
                }
            }
        }
    };

    if let Some((meta_depot, meta_gid)) = manifest_ids(&manifest_bytes)
        && meta_depot != 0
        && meta_gid != 0
        && (meta_depot != request.depot_id || meta_gid != request.manifest_gid)
    {
        log(&format!(
            "[native] Manifest is for depot {meta_depot} (manifest {meta_gid}), not depot {} — wrong manifest in bundle/staging, try another source",
            request.depot_id
        ));
        return outcome;
    }

    let unwrapped = unwrap_manifest_bytes(&manifest_bytes);
    let manifest = match parse_manifest(&unwrapped) {
        Ok(manifest) => manifest,
        Err(err) => {
            log(&format!("[native] Manifest decrypt failed: {err}"));
            return outcome;
        }
    };
    let mappings = match manifest.mappings(Some(&key)) {
        Ok(mappings) => mappings,
        Err(err) => {
            log(&format!("[native] Manifest decrypt failed: {err}"));
            return outcome;
        }
    };
    let mappings = match select_mappings(&mappings, request.include_dirs) {
        Some(selected) => {
            if request.include_dirs.is_some() {
                log(&format!(
                    "[native] Selective download: {} of the depot's files selected",
                    selected.len()
                ));
            }
            selected
        }
        None => {
            log("[native] File selection matched no files in this depot - nothing to download");
            return outcome;
        }
    };
    let total_chunks: usize = mappings.iter().map(|mapping| mapping.chunks.len()).sum();
    let total_size: u64 = mappings.iter().map(|mapping| mapping.size).sum();
    log(&format!(
        "[native] {} files, {} chunks, {} bytes",
        mappings.len(),
        total_chunks,
        thousands(total_size)
    ));

    let flat = build_flat_chunks(&mappings, request.output_dir, request.os_filter);
    let verified = preverify_flat_chunks(&flat);
    let pending: Vec<FlatChunk> = flat
        .iter()
        .filter(|chunk| !verified.contains(&chunk.sha))
        .cloned()
        .collect();
    let skipped = verified.len();
    if skipped > 0 {
        log(&format!(
            "[native] {skipped}/{total_chunks} chunks already on disk (skipping)"
        ));
    }
    if pending.is_empty() {
        log(&format!(
            "[native] Depot {} fully cached: {skipped} chunks, 0 downloaded",
            request.depot_id
        ));
        outcome.ok = true;
        outcome.bytes = total_size;
        outcome.cached_chunks = skipped;
        return outcome;
    }

    let mut server_hosts: Vec<String> = Vec::new();
    for server in &servers {
        for _ in 0..server.num_entries.max(1) {
            server_hosts.push(server.host.clone());
        }
    }
    if server_hosts.is_empty() {
        server_hosts.push("steampipe.akamaized.net".to_string());
    }
    let max_hosts = request.max_hosts.max(1);
    server_hosts.truncate(max_hosts);
    let https_hosts: HashSet<String> = servers
        .iter()
        .filter(|server| server.https)
        .map(|server| server.host.clone())
        .collect();

    let total_pending = pending.len();
    let cached_bytes: u64 = flat
        .iter()
        .filter(|chunk| verified.contains(&chunk.sha))
        .map(|chunk| chunk.cb_original)
        .sum::<u64>()
        .min(total_size);
    if let Some(progress) = request.on_progress {
        progress(cached_bytes, total_size.max(cached_bytes));
    }
    let started = Instant::now();
    let next_index = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let cancelled = AtomicBool::new(false);
    let downloaded_bytes = AtomicU64::new(0);
    let downloaded_chunks = AtomicUsize::new(0);
    let failed_sha: Mutex<Option<String>> = Mutex::new(None);
    let throttle = Mutex::new(SpeedThrottle::new(request.throttle_rate, 0.0));
    let workers = if request.max_workers == 0 {
        DEFAULT_MAX_WORKERS
    } else {
        request.max_workers
    }
    .clamp(1, 64)
    .min(total_pending);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    if failed.load(Ordering::Relaxed) || cancelled.load(Ordering::Relaxed) {
                        break;
                    }
                    if request.cancel.is_some_and(|probe| probe()) {
                        cancelled.store(true, Ordering::SeqCst);
                        break;
                    }
                    let index = next_index.fetch_add(1, Ordering::Relaxed);
                    if index >= pending.len() {
                        break;
                    }
                    let chunk = &pending[index];
                    let initial_host = &server_hosts[index % server_hosts.len()];
                    let host_position = server_hosts
                        .iter()
                        .position(|host| host == initial_host)
                        .unwrap_or(0);
                    let mut chunk_data: Option<Vec<u8>> = None;
                    for retry in 0..CHUNK_RETRIES {
                        if failed.load(Ordering::Relaxed) || cancelled.load(Ordering::Relaxed) {
                            break;
                        }
                        if request.cancel.is_some_and(|probe| probe()) {
                            cancelled.store(true, Ordering::SeqCst);
                            break;
                        }
                        if retry > 0 && request.retry_base_delay_ms > 0 {
                            let delay = (request.retry_base_delay_ms * (1u64 << retry)).min(15_000)
                                as f64
                                / 1000.0;
                            if sleep_cancelable(delay, request.cancel) {
                                cancelled.store(true, Ordering::SeqCst);
                                break;
                            }
                        }
                        let current_host =
                            &server_hosts[(host_position + retry as usize) % server_hosts.len()];
                        let scheme = if https_hosts.contains(current_host) {
                            "https"
                        } else {
                            "http"
                        };
                        let url = format!(
                            "{scheme}://{current_host}/depot/{}/chunk/{}{auth_token}",
                            request.depot_id, chunk.sha
                        );
                        let http_request = HttpRequest::get(url).timeout_ms(60_000);
                        if let Ok(response) = http.send(&http_request)
                            && response.is_success()
                            && !response.body.is_empty()
                        {
                            chunk_data = Some(response.body);
                            break;
                        }
                    }
                    let Some(chunk_data) = chunk_data else {
                        if !cancelled.load(Ordering::SeqCst) {
                            mark_chunk_failed(&failed, &failed_sha, &chunk.sha);
                        }
                        break;
                    };
                    if request.throttle_rate > 0 {
                        let wait = {
                            let mut bucket = throttle.lock().unwrap_or_else(|err| err.into_inner());
                            bucket.acquire(chunk_data.len() as u64, started.elapsed().as_secs_f64())
                        };
                        if wait > 0.0 && sleep_cancelable(wait, request.cancel) {
                            cancelled.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                    if request.cancel.is_some_and(|probe| probe()) {
                        cancelled.store(true, Ordering::SeqCst);
                        break;
                    }
                    let Some(decrypted) = aes_symmetric_decrypt(&chunk_data, &key) else {
                        mark_chunk_failed(&failed, &failed_sha, &chunk.sha);
                        break;
                    };
                    let Ok(raw) = decompress_chunk(&decrypted) else {
                        mark_chunk_failed(&failed, &failed_sha, &chunk.sha);
                        break;
                    };
                    if !chunk_sha1_hex(&raw).eq_ignore_ascii_case(&chunk.sha) {
                        mark_chunk_failed(&failed, &failed_sha, &chunk.sha);
                        break;
                    }
                    let wrote = std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&chunk.path)
                        .and_then(|mut file| {
                            file.seek(SeekFrom::Start(chunk.offset))?;
                            file.write_all(&raw)
                        });
                    if wrote.is_err() {
                        mark_chunk_failed(&failed, &failed_sha, &chunk.sha);
                        break;
                    }
                    let raw_len = raw.len() as u64;
                    let done_bytes =
                        downloaded_bytes.fetch_add(raw_len, Ordering::SeqCst) + raw_len;
                    downloaded_chunks.fetch_add(1, Ordering::SeqCst);
                    if let Some(progress) = request.on_progress {
                        let current = cached_bytes.saturating_add(done_bytes);
                        let total = total_size.max(current);
                        progress(current, total);
                    }
                }
            });
        }
    });

    let downloaded_chunks = downloaded_chunks.load(Ordering::SeqCst);
    let downloaded_bytes = downloaded_bytes.load(Ordering::SeqCst);
    if let Some(progress) = request.on_progress {
        let current = cached_bytes.saturating_add(downloaded_bytes);
        let total = total_size.max(current);
        progress(current, total);
    }
    if cancelled.load(Ordering::SeqCst) || failed.load(Ordering::SeqCst) {
        let failed_sha = failed_sha
            .into_inner()
            .unwrap_or_else(|err| err.into_inner());
        if let Some(sha) = failed_sha {
            log(&format!(
                "[native] Failed chunk {}... ({downloaded_chunks}/{total_pending} done)",
                &sha[..sha.len().min(16)]
            ));
        }
        outcome.bytes = downloaded_bytes;
        outcome.downloaded_chunks = downloaded_chunks;
        outcome.cached_chunks = skipped;
        return outcome;
    }

    log(&format!(
        "[native] Depot {} done: {} bytes ({skipped} cached, {total_pending} downloaded)",
        request.depot_id,
        thousands(downloaded_bytes)
    ));
    outcome.ok = true;
    outcome.bytes = downloaded_bytes;
    outcome.downloaded_chunks = downloaded_chunks;
    outcome.cached_chunks = skipped;
    outcome
}
