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

//! Integration tests for the native downloader's pure helpers (port of
//! `sff/downloads/native_downloader.py`): VSZTD/VZ1 chunk decompression,
//! SHA-1 validation, manifest id extraction, path normalizing and the
//! speed-throttle math.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::zip_bytes;
use prost::Message;
use sff_core::chunks::{
    ChunkError, SpeedThrottle, chunk_matches_sha1, chunk_sha1_hex, decompress_chunk,
    decompress_vz1, decompress_vzstd, manifest_ids, normalize_manifest_path, path_selected,
};
use sff_core::manifest::{
    ContentManifestMetadata, ContentManifestPayload, PROTOBUF_ENDOFMANIFEST_MAGIC,
    PROTOBUF_METADATA_MAGIC, PROTOBUF_PAYLOAD_MAGIC, PROTOBUF_SIGNATURE_MAGIC,
};

fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

fn vzstd(payload: &[u8]) -> Vec<u8> {
    let body = zstd::stream::encode_all(payload, 0).unwrap();
    let crc = crc32(payload);
    let mut out = Vec::new();
    out.extend_from_slice(b"VSZa");
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(b"zsv");
    out
}

const VZ1_HEX: &str = "565a61000000005d0000800000341949ee8de90e83d0c32b38163d0a949eb43e6d81fffffba7e0009fc18d303c0000007a76";

fn vz1_fixture() -> Vec<u8> {
    (0..VZ1_HEX.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&VZ1_HEX[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn decompress_vzstd_round_trips_and_verifies_header() {
    let payload = b"VSZTD payload for the chunk decoder";
    let container = vzstd(payload);
    assert_eq!(decompress_vzstd(&container).unwrap(), payload);

    // Mismatched header/footer CRC.
    let mut bad_crc = container.clone();
    let footer_crc_at = container.len() - 15;
    bad_crc[footer_crc_at] ^= 0xFF;
    assert!(matches!(
        decompress_vzstd(&bad_crc),
        Err(ChunkError::CrcMismatch { .. })
    ));

    // Same header/footer CRC but wrong contents.
    let mut corrupt_body = container.clone();
    corrupt_body[12] ^= 0xFF;
    let outcome = decompress_vzstd(&corrupt_body);
    assert!(matches!(
        outcome,
        Err(ChunkError::CrcMismatch { .. } | ChunkError::Decompress(_))
    ));

    // Wrong expected size.
    let mut bad_size = container.clone();
    let size_at = container.len() - 11;
    bad_size[size_at..size_at + 8].copy_from_slice(&(payload.len() as u64 + 1).to_le_bytes());
    assert!(matches!(
        decompress_vzstd(&bad_size),
        Err(ChunkError::SizeMismatch { .. })
    ));

    assert!(matches!(
        decompress_vzstd(b"VSZa\x00\x00"),
        Err(ChunkError::InvalidContainer(_))
    ));
    let mut bad_suffix = container.clone();
    let last = bad_suffix.len() - 1;
    bad_suffix[last] = b'x';
    assert!(matches!(
        decompress_vzstd(&bad_suffix),
        Err(ChunkError::InvalidContainer(_))
    ));
}

#[test]
fn decompress_vz1_decodes_the_python_fixture_and_checks_footer() {
    let payload = b"hello VZ1 chunkhello VZ1 chunkhello VZ1 chunkhello VZ1 chunk";
    let container = vz1_fixture();
    assert_eq!(decompress_vz1(&container).unwrap(), payload);

    let mut bad_crc = container.clone();
    let crc_at = container.len() - 10;
    bad_crc[crc_at] ^= 0x01;
    assert!(matches!(
        decompress_vz1(&bad_crc),
        Err(ChunkError::CrcMismatch { .. })
    ));

    let mut bad_size = container.clone();
    bad_size[crc_at + 4..crc_at + 8].copy_from_slice(&(payload.len() as u32 + 1).to_le_bytes());
    assert!(matches!(
        decompress_vz1(&bad_size),
        Err(ChunkError::SizeMismatch { .. } | ChunkError::Decompress(_))
    ));

    assert!(matches!(
        decompress_vz1(b"VZa short"),
        Err(ChunkError::InvalidContainer(_))
    ));
}

#[test]
fn decompress_chunk_dispatches_by_magic_and_reports_unknown() {
    let payload = b"dispatch payload";
    let vzstd_container = vzstd(payload);
    assert_eq!(decompress_chunk(&vzstd_container).unwrap(), payload);

    let vz1_payload = b"hello VZ1 chunkhello VZ1 chunkhello VZ1 chunkhello VZ1 chunk";
    assert_eq!(decompress_chunk(&vz1_fixture()).unwrap(), vz1_payload);

    let zipped = zip_bytes(&[("chunk.bin", payload)]);
    assert_eq!(decompress_chunk(&zipped).unwrap(), payload);

    assert!(matches!(
        decompress_chunk(b"ZZZZdata"),
        Err(ChunkError::UnknownMagic(_))
    ));
}

#[test]
fn chunk_sha1_hex_and_matches() {
    assert_eq!(
        chunk_sha1_hex(b"abc"),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert!(chunk_matches_sha1(
        b"abc",
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    ));
    assert!(chunk_matches_sha1(
        b"abc",
        "A9993E364706816ABA3E25717850C26C9CD0D89D"
    ));
    assert!(!chunk_matches_sha1(
        b"abc",
        "0000000000000000000000000000000000000000"
    ));
}

fn build_manifest(metadata: &ContentManifestMetadata) -> Vec<u8> {
    let payload_bytes = ContentManifestPayload::default().encode_to_vec();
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
fn manifest_ids_reads_depot_and_gid_from_raw_and_zip() {
    let metadata = ContentManifestMetadata {
        depot_id: Some(731),
        gid_manifest: Some(123_456_789_012_345),
        ..ContentManifestMetadata::default()
    };
    let raw = build_manifest(&metadata);
    assert_eq!(manifest_ids(&raw), Some((731, 123_456_789_012_345)));
    let zipped = zip_bytes(&[("731_123456789012345.manifest", &raw)]);
    assert_eq!(manifest_ids(&zipped), Some((731, 123_456_789_012_345)));
    assert_eq!(manifest_ids(b"<html>nope</html>"), None);
    assert_eq!(manifest_ids(&[]), None);
}

#[test]
fn normalize_manifest_path_and_selection() {
    assert_eq!(
        normalize_manifest_path("Some\\File\\Name.exe").as_deref(),
        Some("Some/File/Name.exe")
    );
    assert_eq!(normalize_manifest_path("a/./b").as_deref(), Some("a/b"));
    assert_eq!(
        normalize_manifest_path("a// b /c").as_deref(),
        Some("a/b/c")
    );
    assert_eq!(normalize_manifest_path("..\\evil").as_deref(), None);
    assert_eq!(normalize_manifest_path("a/../b").as_deref(), None);
    assert_eq!(normalize_manifest_path(""), None);
    assert_eq!(normalize_manifest_path("/   /").as_deref(), None);

    let dirs = vec!["bin".to_string(), "data/maps".to_string()];
    assert!(path_selected("bin/game.exe", &dirs));
    assert!(path_selected("BIN/Game.exe", &dirs));
    assert!(path_selected("data/maps/a.bsp", &dirs));
    assert!(!path_selected("binaries/game.exe", &dirs));
    assert!(!path_selected("data/map", &dirs));
}

#[test]
fn speed_throttle_wait_math() {
    let mut throttle = SpeedThrottle::new(100, 0.0);
    assert_eq!(throttle.acquire(0, 0.0), 0.0);
    assert_eq!(throttle.acquire(50, 0.0), 0.0);
    assert_eq!(throttle.acquire(100, 0.0), 0.5);
    // Tokens refill over time; debt is paid off before the cap restores.
    let mut throttle = SpeedThrottle::new(100, 0.0);
    assert_eq!(throttle.acquire(100, 0.0), 0.0);
    assert_eq!(throttle.acquire(50, 0.25), 0.25);
    assert_eq!(throttle.acquire(100, 0.5), 1.0);
    let mut unlimited = SpeedThrottle::new(0, 0.0);
    assert_eq!(unlimited.acquire(10_000, 1.0), 0.0);
}
