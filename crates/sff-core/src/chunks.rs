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

//! Pure helpers from the native CDN downloader.
//!
//! Port of `sff/downloads/native_downloader.py`: VSZTD (zstd + CRC32) and
//! VZ1 (raw LZMA1 + CRC32) chunk containers, ZIP-wrapped chunks, SHA-1 chunk
//! validation, manifest id extraction, safe manifest path normalization and
//! the leaky-bucket speed throttle math (the caller performs the waiting).

use std::fmt;
use std::io::{self, Read};

use sha1::{Digest, Sha1};

use crate::archive::read_nth_file_from_zip_bytes;
use crate::manifest::parse_manifest;

/// Failure while decoding or validating a chunk.
#[derive(Debug)]
pub enum ChunkError {
    /// The container header or footer was missing or malformed.
    InvalidContainer(String),
    /// The CRC32 footer did not match the payload.
    CrcMismatch {
        /// CRC stored in the container.
        expected: u32,
        /// CRC computed over the payload.
        actual: u32,
    },
    /// The decoded length differed from the stored size.
    SizeMismatch {
        /// Size stored in the container.
        expected: u64,
        /// Size actually decoded.
        actual: u64,
    },
    /// The chunk magic was not recognised.
    UnknownMagic([u8; 4]),
    /// The decompressor failed.
    Decompress(String),
    /// Filesystem/IO failure while unwrapping.
    Io(io::Error),
}

impl fmt::Display for ChunkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChunkError::InvalidContainer(message) => {
                write!(f, "invalid chunk container: {message}")
            }
            ChunkError::CrcMismatch { expected, actual } => {
                write!(f, "chunk CRC 0x{actual:08X} != 0x{expected:08X}")
            }
            ChunkError::SizeMismatch { expected, actual } => {
                write!(f, "chunk size {actual} != {expected}")
            }
            ChunkError::UnknownMagic(magic) => {
                write!(
                    f,
                    "unknown chunk magic: {:02x}{:02x}{:02x}{:02x}",
                    magic[0], magic[1], magic[2], magic[3]
                )
            }
            ChunkError::Decompress(message) => write!(f, "chunk decompress failed: {message}"),
            ChunkError::Io(err) => write!(f, "chunk i/o error: {err}"),
        }
    }
}

impl std::error::Error for ChunkError {}

impl From<io::Error> for ChunkError {
    fn from(err: io::Error) -> ChunkError {
        ChunkError::Io(err)
    }
}

/// Shared leaky-bucket pacing over wire bytes. `rate` is bytes per second; 0
/// disables it. [`acquire`] returns how long the caller should wait.
#[derive(Debug, Clone)]
pub struct SpeedThrottle {
    rate: u64,
    tokens: f64,
    last: f64,
}

impl SpeedThrottle {
    /// Creates a full bucket starting at timestamp `now` (seconds).
    pub fn new(rate: u64, now: f64) -> SpeedThrottle {
        SpeedThrottle {
            rate,
            tokens: rate as f64,
            last: now,
        }
    }

    /// Buys `n` bytes at timestamp `now`, returning the wait in seconds.
    pub fn acquire(&mut self, n: u64, now: f64) -> f64 {
        if self.rate == 0 || n == 0 {
            return 0.0;
        }
        let rate = self.rate as f64;
        self.tokens = (self.tokens + (now - self.last) * rate).min(rate);
        self.last = now;
        self.tokens -= n as f64;
        if self.tokens < 0.0 {
            -self.tokens / rate
        } else {
            0.0
        }
    }
}

/// Decodes a VSZTD container: `VSZa | hdr CRC32 | zstd body | ftr CRC32 |
/// size u64 | zsv`.
pub fn decompress_vzstd(data: &[u8]) -> Result<Vec<u8>, ChunkError> {
    const HEADER: usize = 8;
    const TRAILER: usize = 15;
    if data.len() < HEADER + TRAILER || &data[..4] != b"VSZa" || &data[data.len() - 3..] != b"zsv" {
        return Err(ChunkError::InvalidContainer("VSZTD header/footer".into()));
    }
    let header_crc = le_u32(data, 4)?;
    let trailer_start = data.len() - TRAILER;
    let footer_crc = le_u32(data, trailer_start)?;
    let expected_size = le_u64(data, trailer_start + 4)?;
    if header_crc != footer_crc {
        return Err(ChunkError::CrcMismatch {
            expected: header_crc,
            actual: footer_crc,
        });
    }
    let compressed = &data[HEADER..trailer_start];
    let out = zstd::stream::decode_all(compressed)
        .map_err(|err| ChunkError::Decompress(err.to_string()))?;
    if out.len() as u64 != expected_size {
        return Err(ChunkError::SizeMismatch {
            expected: expected_size,
            actual: out.len() as u64,
        });
    }
    let actual = crc32fast::hash(&out);
    if actual != header_crc {
        return Err(ChunkError::CrcMismatch {
            expected: header_crc,
            actual,
        });
    }
    Ok(out)
}

/// Decodes a VZ1 container: `VZa | 4 skip | 5 LZMA props | body |
/// CRC32 u32 | size u32 | zv`.
pub fn decompress_vz1(data: &[u8]) -> Result<Vec<u8>, ChunkError> {
    if data.len() < 22 || &data[..3] != b"VZa" || &data[data.len() - 2..] != b"zv" {
        return Err(ChunkError::InvalidContainer("VZ1 header/footer".into()));
    }
    let props = data[7];
    let dict_size = le_u32(data, 8)?;
    let body_end = data.len() - 10;
    let lzma_body = &data[12..body_end];
    let expected_crc = le_u32(data, body_end)?;
    let expected_size = le_u32(data, body_end + 4)?;
    let mut reader = lzma_rust2::LzmaReader::new_with_props(
        lzma_body,
        u64::from(expected_size),
        props,
        dict_size,
        None,
    )
    .map_err(|err| ChunkError::Decompress(err.to_string()))?;
    let mut out = Vec::with_capacity(expected_size as usize);
    reader
        .read_to_end(&mut out)
        .map_err(|err| ChunkError::Decompress(err.to_string()))?;
    if out.len() as u64 != u64::from(expected_size) {
        return Err(ChunkError::SizeMismatch {
            expected: u64::from(expected_size),
            actual: out.len() as u64,
        });
    }
    let actual = crc32fast::hash(&out);
    if actual != expected_crc {
        return Err(ChunkError::CrcMismatch {
            expected: expected_crc,
            actual,
        });
    }
    Ok(out)
}

/// Dispatches on the chunk magic: `VZa`, `VSZa`, `PK\x03\x04` or error.
pub fn decompress_chunk(data: &[u8]) -> Result<Vec<u8>, ChunkError> {
    if data.starts_with(b"VZa") {
        return decompress_vz1(data);
    }
    if data.starts_with(b"VSZa") {
        return decompress_vzstd(data);
    }
    if data.starts_with(b"PK") {
        return match read_nth_file_from_zip_bytes(0, data) {
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => Err(ChunkError::InvalidContainer("empty zip chunk".into())),
            Err(err) => Err(ChunkError::Decompress(err.to_string())),
        };
    }
    let mut magic = [0u8; 4];
    for (slot, byte) in magic.iter_mut().zip(data.iter()) {
        *slot = *byte;
    }
    Err(ChunkError::UnknownMagic(magic))
}

/// Lower-case hex SHA-1 of `data`.
pub fn chunk_sha1_hex(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Compares `data`'s SHA-1 against a hex digest, case-insensitively.
pub fn chunk_matches_sha1(data: &[u8], expected_hex: &str) -> bool {
    chunk_sha1_hex(data).eq_ignore_ascii_case(expected_hex)
}

/// Reads `(depot_id, gid_manifest)` from raw or ZIP-wrapped manifest bytes
/// without needing a depot key.
pub fn manifest_ids(raw: &[u8]) -> Option<(u64, u64)> {
    let unwrapped;
    let data: &[u8] = if raw.starts_with(b"PK") {
        unwrapped = read_nth_file_from_zip_bytes(0, raw).ok().flatten()?;
        &unwrapped
    } else {
        raw
    };
    let manifest = parse_manifest(data).ok()?;
    Some((
        u64::from(manifest.metadata.depot_id.unwrap_or(0)),
        manifest.metadata.gid_manifest.unwrap_or(0),
    ))
}

/// Normalizes a manifest filename into a safe POSIX relative path, returning
/// `None` when empty or escaping via `..`.
pub fn normalize_manifest_path(filename: &str) -> Option<String> {
    if filename.is_empty() {
        return None;
    }
    let cleaned = filename.replace('\\', "/");
    let mut parts = Vec::new();
    for part in cleaned.split('/') {
        let part = part.trim();
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

/// True when `norm` equals a directory or sits inside one (case-insensitive).
pub fn path_selected(norm: &str, include_dirs: &[String]) -> bool {
    let lower = norm.to_lowercase();
    include_dirs
        .iter()
        .any(|directory| lower == *directory || lower.starts_with(&format!("{directory}/")))
}

fn le_u32(data: &[u8], offset: usize) -> Result<u32, ChunkError> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| ChunkError::InvalidContainer("truncated u32".into()))?;
    let mut array = [0u8; 4];
    array.copy_from_slice(slice);
    Ok(u32::from_le_bytes(array))
}

fn le_u64(data: &[u8], offset: usize) -> Result<u64, ChunkError> {
    let slice = data
        .get(offset..offset + 8)
        .ok_or_else(|| ChunkError::InvalidContainer("truncated u64".into()))?;
    let mut array = [0u8; 8];
    array.copy_from_slice(slice);
    Ok(u64::from_le_bytes(array))
}
