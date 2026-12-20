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

//! Integration tests for content-manifest parsing and filename decryption.
//!
//! Decryption vectors were produced with OpenSSL (`enc -aes-256-ecb` for the
//! IV, `enc -aes-256-cbc` for the payload), so they are independent of the
//! Rust implementation under test.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::{Cursor, Write};

use common::TempDir;
use prost::Message;
use sff_core::manifest::pb::content_manifest_payload::{FileMapping, file_mapping::ChunkData};
use sff_core::manifest::{
    ContentManifestMetadata, ContentManifestPayload, ContentManifestSignature, ManifestError,
    PROTOBUF_ENDOFMANIFEST_MAGIC, PROTOBUF_METADATA_MAGIC, PROTOBUF_PAYLOAD_MAGIC,
    PROTOBUF_SIGNATURE_MAGIC, decrypt_and_save_manifest, decrypt_filename, decrypt_manifest_bytes,
    has_manifest_magic, parse_manifest, payload_crc,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const KEY_HEX: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const IV: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
];

const NAME_VECTOR: &str = "Zws24dFQ4ZC1p/jqj7MFi3PfBHy5W5makuoBQOJqh5Y=";
const NULS_VECTOR: &str = "Zws24dFQ4ZC1p/jqj7MFixOdbUDkW8vac+F6MXrZUDaLudWDdO52Ov/5Flm7JGAA";
const ONE_VECTOR: &str = "Zws24dFQ4ZC1p/jqj7MFi5YD9h2SNEdWgLGqIYFvyWc=";
const BLOCK_VECTOR: &str = "Zws24dFQ4ZC1p/jqj7MFi1sfD+zbtiTMZ5/58eapvf1eygsshW/B66rRjvdk0ftM";

fn key() -> [u8; 32] {
    parse_key_hex(KEY_HEX)
}

fn parse_key_hex(hex: &str) -> [u8; 32] {
    let bytes = hex.as_bytes();
    let mut key = [0u8; 32];
    for index in 0..32 {
        let pair = std::str::from_utf8(&bytes[index * 2..index * 2 + 2]).unwrap();
        key[index] = u8::from_str_radix(pair, 16).unwrap();
    }
    key
}

fn encrypt_filename(plain: &str, key: &[u8; 32], iv: &[u8; 16]) -> String {
    use aes::cipher::block_padding::Pkcs7;
    use aes::cipher::{BlockCipherEncrypt, BlockModeEncrypt, KeyInit, KeyIvInit};

    let block_cipher = aes::Aes256::new_from_slice(key).unwrap();
    let mut iv_block = aes::cipher::Block::<aes::Aes256>::default();
    iv_block.copy_from_slice(iv);
    block_cipher.encrypt_block(&mut iv_block);
    let mut combined = Vec::from(&iv_block[..]);
    let encryptor = cbc::Encryptor::<aes::Aes256>::new_from_slices(key, iv).unwrap();
    combined.extend_from_slice(&encryptor.encrypt_padded_vec::<Pkcs7>(plain.as_bytes()));
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(combined)
}

fn mapping(filename: &str, linktarget: Option<&str>) -> FileMapping {
    FileMapping {
        filename: Some(filename.to_string()),
        size: Some(4_096),
        flags: Some(0),
        sha_filename: Some(vec![1, 2, 3]),
        sha_content: Some(vec![4, 5, 6]),
        chunks: vec![ChunkData {
            sha: Some(vec![7, 8, 9]),
            crc: Some(0xdead_beef),
            offset: Some(0),
            cb_original: Some(4_096),
            cb_compressed: Some(1_024),
        }],
        linktarget: linktarget.map(|value| value.to_string()),
    }
}

fn metadata() -> ContentManifestMetadata {
    ContentManifestMetadata {
        depot_id: Some(731),
        gid_manifest: Some(123_456_789_012_345),
        creation_time: Some(1_700_000_000),
        filenames_encrypted: Some(true),
        cb_disk_original: Some(4_096),
        cb_disk_compressed: Some(1_024),
        unique_chunks: Some(1),
        crc_encrypted: Some(0x1234_5678),
        crc_clear: Some(0),
    }
}

fn build_manifest(payload: &ContentManifestPayload, metadata: &ContentManifestMetadata) -> Vec<u8> {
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

fn read_section<'a>(data: &'a [u8], offset: &mut usize, expected: u32) -> &'a [u8] {
    let magic = u32::from_le_bytes(data[*offset..*offset + 4].try_into().unwrap());
    assert_eq!(magic, expected);
    let size = u32::from_le_bytes(data[*offset + 4..*offset + 8].try_into().unwrap()) as usize;
    *offset += 8;
    let body = &data[*offset..*offset + size];
    *offset += size;
    body
}

fn zip_wrap(data: &[u8]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    writer.start_file("manifest.bin", options).unwrap();
    writer.write_all(data).unwrap();
    writer.finish().unwrap().into_inner()
}

#[test]
fn decrypt_filename_matches_openssl_vectors() {
    let key = key();
    assert_eq!(decrypt_filename(NAME_VECTOR, &key), "Folder/game.dll");
    assert_eq!(decrypt_filename(NULS_VECTOR, &key), "Steam/win64/game.exe");
    assert_eq!(decrypt_filename(ONE_VECTOR, &key), "a");
    assert_eq!(decrypt_filename(BLOCK_VECTOR, &key), "0123456789abcdef");
}

#[test]
fn decrypt_filename_returns_input_when_not_decryptable() {
    let key = parse_key_hex(KEY_HEX);
    assert_eq!(decrypt_filename("bin/game.exe", &key), "bin/game.exe");
    assert_eq!(decrypt_filename("not base64!!", &key), "not base64!!");
    // Valid base64, but the ciphertext after the IV header is not block-aligned.
    let short = "AAAAAAAAAAAAAAAAAAAAAA==";
    assert_eq!(decrypt_filename(short, &key), short);
}

#[test]
fn payload_crc_matches_python_zlib_values() {
    assert_eq!(payload_crc(b"\x08\x01"), 0x43d4_ba36);
    assert_eq!(payload_crc(b""), 0x2144_df1c);
}

#[test]
fn has_manifest_magic_checks_the_first_four_bytes() {
    let tmp = TempDir::new("manifest-magic");
    let good = tmp.path().join("good.manifest");
    let mut bytes = PROTOBUF_PAYLOAD_MAGIC.to_le_bytes().to_vec();
    bytes.extend_from_slice(b"junk");
    fs::write(&good, bytes).unwrap();
    assert!(has_manifest_magic(&good));

    let html = tmp.path().join("error.manifest");
    fs::write(&html, b"<html>no internet</html>").unwrap();
    assert!(!has_manifest_magic(&html));
    assert!(!has_manifest_magic(&tmp.path().join("missing.manifest")));
}

#[test]
fn parse_manifest_reads_sections_and_rejects_bad_headers() {
    let encrypted = encrypt_filename("Folder/game.dll", &key(), &IV);
    let payload = ContentManifestPayload {
        mappings: vec![mapping(&encrypted, Some(&encrypted))],
    };
    let bytes = build_manifest(&payload, &metadata());

    let manifest = parse_manifest(&bytes).unwrap();
    assert_eq!(manifest.payload.mappings.len(), 1);
    assert_eq!(
        manifest.payload.mappings[0].filename.as_deref(),
        Some(encrypted.as_str())
    );
    assert_eq!(manifest.metadata.depot_id, Some(731));
    assert_eq!(manifest.metadata.gid_manifest, Some(123_456_789_012_345));
    assert_eq!(manifest.metadata.filenames_encrypted, Some(true));
    assert_eq!(
        manifest.signature,
        ContentManifestSignature { signature: None }
    );

    assert!(matches!(
        parse_manifest(b"short"),
        Err(ManifestError::IncompleteHeader)
    ));

    let mut bad_magic = bytes.clone();
    bad_magic[0] ^= 0xff;
    assert!(matches!(
        parse_manifest(&bad_magic),
        Err(ManifestError::BadMagic { expected, .. }) if expected == PROTOBUF_PAYLOAD_MAGIC
    ));
}

#[test]
fn decrypt_manifest_bytes_rewrites_names_flags_and_crc() {
    let encrypted = encrypt_filename("Folder/game.dll", &key(), &IV);
    let link = encrypt_filename("target.dll", &key(), &IV);
    let payload = ContentManifestPayload {
        mappings: vec![
            mapping(&encrypted, Some(&link)),
            mapping(&encrypt_filename("bin/tool.exe", &key(), &IV), None),
        ],
    };
    let bytes = build_manifest(&payload, &metadata());

    let out = decrypt_manifest_bytes(&bytes, &key()).unwrap();
    let mut offset = 0;
    let payload_bytes = read_section(&out, &mut offset, PROTOBUF_PAYLOAD_MAGIC);
    let metadata_bytes = read_section(&out, &mut offset, PROTOBUF_METADATA_MAGIC);
    let signature_bytes = read_section(&out, &mut offset, PROTOBUF_SIGNATURE_MAGIC);
    assert!(signature_bytes.is_empty());
    assert_eq!(
        u32::from_le_bytes(out[offset..offset + 4].try_into().unwrap()),
        PROTOBUF_ENDOFMANIFEST_MAGIC
    );
    assert_eq!(offset + 4, out.len());

    let decoded_payload = ContentManifestPayload::decode(payload_bytes).unwrap();
    assert_eq!(
        decoded_payload.mappings[0].filename.as_deref(),
        Some("Folder/game.dll")
    );
    assert_eq!(
        decoded_payload.mappings[0].linktarget.as_deref(),
        Some("target.dll")
    );
    assert_eq!(
        decoded_payload.mappings[1].filename.as_deref(),
        Some("bin/tool.exe")
    );
    assert_eq!(decoded_payload.mappings[1].linktarget, None);
    assert_eq!(decoded_payload.mappings[0].size, Some(4_096));
    assert_eq!(decoded_payload.mappings[0].chunks[0].crc, Some(0xdead_beef));

    let decoded_metadata = ContentManifestMetadata::decode(metadata_bytes).unwrap();
    assert_eq!(decoded_metadata.filenames_encrypted, Some(false));
    assert_eq!(decoded_metadata.crc_clear, Some(payload_crc(payload_bytes)));
    assert_eq!(decoded_metadata.depot_id, Some(731));
}

#[test]
fn decrypt_manifest_bytes_accepts_zip_wrapped_manifests() {
    let encrypted = encrypt_filename("Folder/game.dll", &key(), &IV);
    let payload = ContentManifestPayload {
        mappings: vec![mapping(&encrypted, None)],
    };
    let wrapped = zip_wrap(&build_manifest(&payload, &metadata()));
    let out = decrypt_manifest_bytes(&wrapped, &key()).unwrap();
    let manifest = parse_manifest(&out).unwrap();
    assert_eq!(
        manifest.payload.mappings[0].filename.as_deref(),
        Some("Folder/game.dll")
    );
}

#[test]
fn decrypt_and_save_writes_the_file_and_returns_the_crc() {
    let tmp = TempDir::new("manifest-save");
    let encrypted = encrypt_filename("Folder/game.dll", &key(), &IV);
    let payload = ContentManifestPayload {
        mappings: vec![mapping(&encrypted, None)],
    };
    let bytes = build_manifest(&payload, &metadata());

    let output = tmp.path().join("nested").join("app_731.manifest");
    let crc = decrypt_and_save_manifest(&bytes, &output, KEY_HEX).unwrap();
    let written = fs::read(&output).unwrap();
    assert_eq!(written, decrypt_manifest_bytes(&bytes, &key()).unwrap());
    let manifest = parse_manifest(&written).unwrap();
    assert_eq!(manifest.metadata.crc_clear, Some(crc));
    assert_eq!(manifest.metadata.filenames_encrypted, Some(false));

    assert!(matches!(
        decrypt_and_save_manifest(&bytes, &output, "zz"),
        Err(ManifestError::InvalidKey)
    ));
    assert!(matches!(
        decrypt_and_save_manifest(&bytes, &output, "00112233"),
        Err(ManifestError::InvalidKey)
    ));
}

#[test]
fn plaintext_names_survive_the_decryption_pass() {
    let payload = ContentManifestPayload {
        mappings: vec![mapping("bin/game.exe", Some("bin/real.exe"))],
    };
    let out = decrypt_manifest_bytes(&build_manifest(&payload, &metadata()), &key()).unwrap();
    let manifest = parse_manifest(&out).unwrap();
    assert_eq!(
        manifest.payload.mappings[0].filename.as_deref(),
        Some("bin/game.exe")
    );
    assert_eq!(
        manifest.payload.mappings[0].linktarget.as_deref(),
        Some("bin/real.exe")
    );
}

#[test]
fn mappings_decrypt_names_with_key_and_expose_chunks() {
    let encrypted = encrypt_filename("Folder/game.dll", &key(), &IV);
    let payload = ContentManifestPayload {
        mappings: vec![mapping(&encrypted, Some("ignored"))],
    };
    let manifest = parse_manifest(&build_manifest(&payload, &metadata())).unwrap();

    let rows = manifest.mappings(Some(&key())).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].filename, "Folder/game.dll");
    assert_eq!(rows[0].size, 4_096);
    assert_eq!(rows[0].flags, 0);
    assert_eq!(rows[0].chunks.len(), 1);
    assert_eq!(rows[0].chunks[0].sha, vec![7, 8, 9]);
    assert_eq!(rows[0].chunks[0].offset, 0);
    assert_eq!(rows[0].chunks[0].cb_original, 4_096);
    assert_eq!(rows[0].chunks[0].cb_compressed, 1_024);
}

#[test]
fn mappings_keep_raw_names_when_no_key_or_not_encrypted() {
    let encrypted = encrypt_filename("Folder/game.dll", &key(), &IV);
    let payload = ContentManifestPayload {
        mappings: vec![mapping(&encrypted, None)],
    };
    let manifest = parse_manifest(&build_manifest(&payload, &metadata())).unwrap();
    let raw = manifest.mappings(None).unwrap();
    assert_eq!(raw[0].filename, encrypted);

    let mut plain_metadata = metadata();
    plain_metadata.filenames_encrypted = Some(false);
    let plain_payload = ContentManifestPayload {
        mappings: vec![mapping("bin/game.exe", None)],
    };
    let manifest = parse_manifest(&build_manifest(&plain_payload, &plain_metadata)).unwrap();
    let rows = manifest.mappings(Some(&key())).unwrap();
    assert_eq!(rows[0].filename, "bin/game.exe");
}

#[test]
fn mappings_report_wrong_depot_key_from_the_probe() {
    let payload = ContentManifestPayload {
        mappings: vec![mapping("not-base64-at-all!!", None)],
    };
    let manifest = parse_manifest(&build_manifest(&payload, &metadata())).unwrap();
    assert!(matches!(
        manifest.mappings(Some(&key())),
        Err(ManifestError::WrongDepotKey)
    ));

    // An empty filename is skipped by the probe; the first real name decides.
    let encrypted = encrypt_filename("Folder/game.dll", &key(), &IV);
    let payload = ContentManifestPayload {
        mappings: vec![
            FileMapping {
                filename: Some(String::new()),
                ..Default::default()
            },
            mapping(&encrypted, None),
        ],
    };
    let manifest = parse_manifest(&build_manifest(&payload, &metadata())).unwrap();
    let rows = manifest.mappings(Some(&key())).unwrap();
    assert_eq!(rows[0].filename, "");
    assert_eq!(rows[1].filename, "Folder/game.dll");
}

#[test]
fn mappings_feed_the_file_tree() {
    use sff_core::filetree::build_file_tree;

    let payload = ContentManifestPayload {
        mappings: vec![
            mapping(&encrypt_filename("Folder/a.dll", &key(), &IV), None),
            FileMapping {
                size: Some(50),
                ..mapping(&encrypt_filename("Folder/b.dll", &key(), &IV), None)
            },
        ],
    };
    let manifest = parse_manifest(&build_manifest(&payload, &metadata())).unwrap();
    let rows = manifest.mappings(Some(&key())).unwrap();
    let entries: Vec<_> = rows.iter().map(|row| row.to_file_entry()).collect();
    let tree = build_file_tree(&entries);
    assert_eq!(tree.size, 4_096 + 50);
    assert_eq!(tree.to_json()["children"][0]["name"], "Folder");
}
