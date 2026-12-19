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

//! Integrity verification helpers.
//!
//! Port of `sff/core/integrity.py`: size/magic/parseable/checksum checks,
//! manifest verification pipeline and corrupted-file cleanup.

use std::io::Read;
use std::path::Path;

use crate::hashing::{md5_hex, sha1_hex, sha256_hex};

/// Steam depot manifest magic bytes.
pub const MANIFEST_MAGIC: [u8; 4] = [0x27, 0x44, 0x56, 0x01];

/// Checks the file size against `expected_size` when provided.
pub fn verify_file_size(file_path: &Path, expected_size: Option<u64>) -> bool {
    let Some(expected) = expected_size else {
        return true;
    };
    match std::fs::metadata(file_path) {
        Ok(meta) => meta.len() == expected,
        Err(_) => false,
    }
}

/// Checks the 4-byte Steam manifest magic.
pub fn verify_manifest_magic(file_path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(file_path) else {
        return false;
    };
    bytes.len() >= 4 && bytes[..4] == MANIFEST_MAGIC
}

fn digest_hex(algorithm: &str, bytes: &[u8]) -> Option<String> {
    match algorithm.to_lowercase().as_str() {
        "sha256" => Some(sha256_hex(bytes)),
        "sha1" => Some(sha1_hex(bytes)),
        "md5" => Some(md5_hex(bytes)),
        _ => None,
    }
}

/// Computes a hex checksum (`sha256`, `sha1` or `md5`); `None` on unknown
/// algorithm or read failure.
pub fn compute_checksum(file_path: &Path, algorithm: &str) -> Option<String> {
    let bytes = std::fs::read(file_path).ok()?;
    digest_hex(algorithm, &bytes)
}

/// Compares a file's checksum case-insensitively.
pub fn verify_checksum(file_path: &Path, expected_checksum: &str, algorithm: &str) -> bool {
    let Some(actual) = compute_checksum(file_path, algorithm) else {
        return false;
    };
    actual.eq_ignore_ascii_case(expected_checksum)
}

/// Checks the magic plus the minimum 24-byte header size.
pub fn verify_manifest_parseable(file_path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(file_path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() || magic != MANIFEST_MAGIC {
        return false;
    }
    let mut head = [0u8; 100];
    file.read(&mut head).is_ok_and(|read| read >= 20)
}

/// Runs the verification pipeline and returns `(ok, message)` with the
/// predecessor's user-facing messages.
pub fn verify_manifest_full(
    file_path: &Path,
    expected_size: Option<u64>,
    expected_checksum: Option<&str>,
) -> (bool, String) {
    if !file_path.exists() {
        return (false, format!("File not found: {}", file_path.display()));
    }
    if let Some(size) = expected_size
        && !verify_file_size(file_path, Some(size))
    {
        return (false, "File size mismatch".to_string());
    }
    if !verify_manifest_magic(file_path) {
        return (false, "Invalid manifest magic bytes".to_string());
    }
    if !verify_manifest_parseable(file_path) {
        return (false, "Manifest file is corrupted or invalid".to_string());
    }
    if let Some(checksum) = expected_checksum
        && !verify_checksum(file_path, checksum, "sha256")
    {
        return (false, "Checksum mismatch".to_string());
    }
    (true, "Verification successful".to_string())
}

/// Deletes a corrupted file when `delete` is true. Returns whether the file
/// was removed.
pub fn handle_verification_failure(file_path: &Path, delete: bool) -> bool {
    if !delete {
        return false;
    }
    std::fs::remove_file(file_path).is_ok()
}
