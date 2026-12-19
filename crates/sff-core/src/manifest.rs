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

//! Steam content-manifest sections, protobuf decoding and filename decryption.
//!
//! Port of `sff/manifest/crypto.py`: little-endian magic+size sections,
//! `ContentManifestPayload`/`Metadata`/`Signature` proto2 messages, and the
//! AES-256 filename scheme (first 16 bytes are an ECB-encrypted IV, the rest
//! is PKCS#7-padded CBC ciphertext, stripped of trailing NULs).
//!
//! The proto schema is vendored at `proto/content_manifest.proto` from
//! ValvePython/steam and compiled in `build.rs`.

use std::fmt;
use std::io;
use std::path::Path;

use prost::Message as _;

/// Generated protobuf types for Steam's content manifest.
#[allow(missing_docs, clippy::all, rustdoc::all)]
pub mod pb {
    include!(concat!(env!("OUT_DIR"), "/content_manifest.rs"));
}

pub use pb::{ContentManifestMetadata, ContentManifestPayload, ContentManifestSignature};

/// Magic number of the payload section.
pub const PROTOBUF_PAYLOAD_MAGIC: u32 = 0x71F6_17D0;
/// Magic number of the metadata section.
pub const PROTOBUF_METADATA_MAGIC: u32 = 0x1F48_12BE;
/// Magic number of the signature section.
pub const PROTOBUF_SIGNATURE_MAGIC: u32 = 0x1B81_B817;
/// Magic number that ends a manifest.
pub const PROTOBUF_ENDOFMANIFEST_MAGIC: u32 = 0x32C4_15AB;

/// Failure while reading or rewriting a manifest.
#[derive(Debug)]
pub enum ManifestError {
    /// Filesystem error.
    Io(io::Error),
    /// A section header or body ended early.
    IncompleteHeader,
    /// A section header carried an unexpected magic number.
    BadMagic {
        /// Magic that was expected.
        expected: u32,
        /// Magic that was found.
        got: u32,
    },
    /// Proto decoding failed.
    Decode(String),
    /// The depot key was not 32 hex-encoded bytes.
    InvalidKey,
    /// The first filename could not be decrypted with the supplied key.
    WrongDepotKey,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Io(err) => write!(f, "i/o error: {err}"),
            ManifestError::IncompleteHeader => write!(f, "manifest section header is incomplete"),
            ManifestError::BadMagic { expected, got } => {
                write!(
                    f,
                    "bad manifest section magic: expected {expected:#x}, got {got:#x}"
                )
            }
            ManifestError::Decode(reason) => write!(f, "manifest protobuf is invalid: {reason}"),
            ManifestError::InvalidKey => write!(f, "depot key must be 32 hex-encoded bytes"),
            ManifestError::WrongDepotKey => write!(
                f,
                "manifest filenames cannot be decrypted with this depot key \u{2014} wrong manifest for this depot, or stale key"
            ),
        }
    }
}

impl std::error::Error for ManifestError {}

impl From<io::Error> for ManifestError {
    fn from(err: io::Error) -> ManifestError {
        ManifestError::Io(err)
    }
}

/// One file mapping row decoded from a manifest payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestMapping {
    /// File name, decrypted when a key was supplied and the manifest is encrypted.
    pub filename: String,
    /// File size in bytes.
    pub size: u64,
    /// Manifest flags (bit `0x40` marks a directory record).
    pub flags: u32,
    /// Chunk descriptors in payload order.
    pub chunks: Vec<ChunkInfo>,
}

/// Chunk descriptor inside a [`ManifestMapping`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkInfo {
    /// SHA-1 of the chunk content.
    pub sha: Vec<u8>,
    /// Byte offset inside the depot file.
    pub offset: u64,
    /// Uncompressed size.
    pub cb_original: u32,
    /// Compressed size.
    pub cb_compressed: u32,
}

impl ManifestMapping {
    /// Views this row as a [`crate::filetree::FileEntry`].
    pub fn to_file_entry(&self) -> crate::filetree::FileEntry {
        crate::filetree::FileEntry {
            filename: self.filename.clone(),
            size: self.size,
            flags: self.flags,
        }
    }
}

/// Parsed manifest sections.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    /// File mappings and chunk data.
    pub payload: ContentManifestPayload,
    /// Depot and manifest-level metadata.
    pub metadata: ContentManifestMetadata,
    /// Signature block (empty bytes when unsigned).
    pub signature: ContentManifestSignature,
}

/// True when the file starts with the manifest payload magic. Catches CDN
/// error pages (HTML) that were saved as `.manifest`.
pub fn has_manifest_magic(path: &Path) -> bool {
    use std::io::Read as _;

    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = [0u8; 4];
    if file.read_exact(&mut head).is_err() {
        return false;
    }
    u32::from_le_bytes(head) == PROTOBUF_PAYLOAD_MAGIC
}

impl Manifest {
    /// Decodes payload mappings into rows. With a key, encrypted filenames are
    /// decrypted and the first non-empty name is probed so a wrong-depot key
    /// fails with [`ManifestError::WrongDepotKey`] instead of bad names.
    pub fn mappings(&self, key: Option<&[u8; 32]>) -> Result<Vec<ManifestMapping>, ManifestError> {
        let encrypted = self.metadata.filenames_encrypted.unwrap_or(false);
        if encrypted
            && let Some(key) = key
            && let Some(probe) = self
                .payload
                .mappings
                .iter()
                .filter_map(|mapping| mapping.filename.as_deref())
                .find(|name| !name.is_empty())
            && try_decrypt_filename(probe, key).is_none()
        {
            return Err(ManifestError::WrongDepotKey);
        }
        let rows = self
            .payload
            .mappings
            .iter()
            .map(|mapping| {
                let raw = mapping.filename.clone().unwrap_or_default();
                let filename = match key {
                    Some(key) if encrypted && !raw.is_empty() => decrypt_filename(&raw, key),
                    _ => raw,
                };
                ManifestMapping {
                    filename,
                    size: mapping.size.unwrap_or(0),
                    flags: mapping.flags.unwrap_or(0),
                    chunks: mapping
                        .chunks
                        .iter()
                        .map(|chunk| ChunkInfo {
                            sha: chunk.sha.clone().unwrap_or_default(),
                            offset: chunk.offset.unwrap_or(0),
                            cb_original: chunk.cb_original.unwrap_or(0),
                            cb_compressed: chunk.cb_compressed.unwrap_or(0),
                        })
                        .collect(),
                }
            })
            .collect();
        Ok(rows)
    }
}

/// Parses the payload, metadata and signature sections of raw manifest bytes.
pub fn parse_manifest(data: &[u8]) -> Result<Manifest, ManifestError> {
    let mut offset = 0;
    let payload_bytes = read_section(data, &mut offset, PROTOBUF_PAYLOAD_MAGIC)?;
    let metadata_bytes = read_section(data, &mut offset, PROTOBUF_METADATA_MAGIC)?;
    let signature_bytes = read_section(data, &mut offset, PROTOBUF_SIGNATURE_MAGIC)?;
    let payload = ContentManifestPayload::decode(payload_bytes)
        .map_err(|err| ManifestError::Decode(err.to_string()))?;
    let metadata = ContentManifestMetadata::decode(metadata_bytes)
        .map_err(|err| ManifestError::Decode(err.to_string()))?;
    let signature = ContentManifestSignature::decode(signature_bytes)
        .map_err(|err| ManifestError::Decode(err.to_string()))?;
    Ok(Manifest {
        payload,
        metadata,
        signature,
    })
}

/// Decrypts one base64 filename; returns it unchanged when it is not
/// encrypted or cannot be decrypted.
pub fn decrypt_filename(encoded: &str, key: &[u8; 32]) -> String {
    try_decrypt_filename(encoded, key).unwrap_or_else(|| encoded.to_string())
}

/// Decrypts one base64 filename, returning `None` when it cannot be decrypted.
pub fn decrypt_filename_strict(encoded: &str, key: &[u8; 32]) -> Option<String> {
    try_decrypt_filename(encoded, key)
}

/// CRC-32 of `len(payload)` (little-endian u32) followed by the payload bytes.
pub fn payload_crc(payload_bytes: &[u8]) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&(payload_bytes.len() as u32).to_le_bytes());
    hasher.update(payload_bytes);
    hasher.finalize()
}

/// Decrypts every filename/linktarget, clears the encrypted flag and rewrites
/// the manifest with a fresh payload CRC. Accepts ZIP-wrapped manifests the
/// way the predecessor does.
pub fn decrypt_manifest_bytes(data: &[u8], key: &[u8; 32]) -> Result<Vec<u8>, ManifestError> {
    let (bytes, _crc) = decrypt_inner(data, key)?;
    Ok(bytes)
}

/// Decrypts and writes a manifest to `output`, returning the new payload CRC.
pub fn decrypt_and_save_manifest(
    data: &[u8],
    output: &Path,
    dec_key_hex: &str,
) -> Result<u32, ManifestError> {
    let key = parse_key_hex(dec_key_hex)?;
    let (bytes, crc) = decrypt_inner(data, &key)?;
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output, bytes)?;
    Ok(crc)
}

fn decrypt_inner(data: &[u8], key: &[u8; 32]) -> Result<(Vec<u8>, u32), ManifestError> {
    let inner = unwrap_archive(data);
    let mut offset = 0;
    let payload_bytes = read_section(&inner, &mut offset, PROTOBUF_PAYLOAD_MAGIC)?;
    let metadata_bytes = read_section(&inner, &mut offset, PROTOBUF_METADATA_MAGIC)?;

    let mut payload = ContentManifestPayload::decode(payload_bytes)
        .map_err(|err| ManifestError::Decode(err.to_string()))?;
    for mapping in &mut payload.mappings {
        if let Some(name) = mapping.filename.take() {
            mapping.filename = Some(decrypt_filename(&name, key));
        }
        if let Some(target) = mapping.linktarget.take()
            && !target.is_empty()
        {
            mapping.linktarget = Some(decrypt_filename(&target, key));
        }
    }

    let new_payload_bytes = payload.encode_to_vec();
    let crc = payload_crc(&new_payload_bytes);

    let mut metadata = ContentManifestMetadata::decode(metadata_bytes)
        .map_err(|err| ManifestError::Decode(err.to_string()))?;
    metadata.crc_clear = Some(crc);
    metadata.filenames_encrypted = Some(false);
    let new_metadata_bytes = metadata.encode_to_vec();

    let mut out = Vec::with_capacity(new_payload_bytes.len() + new_metadata_bytes.len() + 36);
    out.extend_from_slice(&PROTOBUF_PAYLOAD_MAGIC.to_le_bytes());
    out.extend_from_slice(&(new_payload_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&new_payload_bytes);
    out.extend_from_slice(&PROTOBUF_METADATA_MAGIC.to_le_bytes());
    out.extend_from_slice(&(new_metadata_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&new_metadata_bytes);
    out.extend_from_slice(&PROTOBUF_SIGNATURE_MAGIC.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&PROTOBUF_ENDOFMANIFEST_MAGIC.to_le_bytes());
    Ok((out, crc))
}

fn read_section<'a>(
    data: &'a [u8],
    offset: &mut usize,
    expected: u32,
) -> Result<&'a [u8], ManifestError> {
    if data.len() < *offset + 8 {
        return Err(ManifestError::IncompleteHeader);
    }
    let magic = u32::from_le_bytes([
        data[*offset],
        data[*offset + 1],
        data[*offset + 2],
        data[*offset + 3],
    ]);
    if magic != expected {
        return Err(ManifestError::BadMagic {
            expected,
            got: magic,
        });
    }
    let size = u32::from_le_bytes([
        data[*offset + 4],
        data[*offset + 5],
        data[*offset + 6],
        data[*offset + 7],
    ]) as usize;
    let start = *offset + 8;
    let end = start
        .checked_add(size)
        .ok_or(ManifestError::IncompleteHeader)?;
    if data.len() < end {
        return Err(ManifestError::IncompleteHeader);
    }
    *offset = end;
    Ok(&data[start..end])
}

fn unwrap_archive(data: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    use std::io::Read as _;

    if data.starts_with(b"PK")
        && let Ok(mut archive) = zip::ZipArchive::new(std::io::Cursor::new(data))
        && !archive.is_empty()
        && let Ok(mut file) = archive.by_index(0)
    {
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_ok() {
            return std::borrow::Cow::Owned(bytes);
        }
    }
    std::borrow::Cow::Borrowed(data)
}

/// Decrypts Valve depot data: the first 16 bytes are an AES-256-ECB
/// encrypted IV, the rest is PKCS#7-padded AES-256-CBC ciphertext.
/// Returns `None` when the ciphertext is malformed or the padding is invalid.
pub fn aes_symmetric_decrypt(ciphertext: &[u8], key: &[u8; 32]) -> Option<Vec<u8>> {
    use aes::cipher::block_padding::Pkcs7;
    use aes::cipher::{BlockCipherDecrypt, BlockModeDecrypt, KeyInit, KeyIvInit};

    if ciphertext.len() < 32 {
        return None;
    }
    let (iv_header, body) = ciphertext.split_at(16);
    if body.is_empty() || body.len() % 16 != 0 {
        return None;
    }
    let block_cipher = aes::Aes256::new_from_slice(key).ok()?;
    let mut iv_block = aes::cipher::Block::<aes::Aes256>::default();
    iv_block.copy_from_slice(iv_header);
    block_cipher.decrypt_block(&mut iv_block);
    let decryptor = cbc::Decryptor::<aes::Aes256>::new_from_slices(key, &iv_block).ok()?;
    decryptor.decrypt_padded_vec::<Pkcs7>(body).ok()
}

fn try_decrypt_filename(encoded: &str, key: &[u8; 32]) -> Option<String> {
    use aes::cipher::block_padding::Pkcs7;
    use aes::cipher::{BlockCipherDecrypt, BlockModeDecrypt, KeyInit, KeyIvInit};
    use base64::Engine as _;

    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    if decoded.len() < 32 {
        return None;
    }
    let (iv_header, ciphertext) = decoded.split_at(16);
    if ciphertext.len() % 16 != 0 {
        return None;
    }
    let block_cipher = aes::Aes256::new_from_slice(key).ok()?;
    let mut iv_block = aes::cipher::Block::<aes::Aes256>::default();
    iv_block.copy_from_slice(iv_header);
    block_cipher.decrypt_block(&mut iv_block);
    let decryptor = cbc::Decryptor::<aes::Aes256>::new_from_slices(key, &iv_block).ok()?;
    let mut plaintext = decryptor.decrypt_padded_vec::<Pkcs7>(ciphertext).ok()?;
    while plaintext.last() == Some(&0) {
        plaintext.pop();
    }
    String::from_utf8(plaintext).ok()
}

fn parse_key_hex(hex: &str) -> Result<[u8; 32], ManifestError> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return Err(ManifestError::InvalidKey);
    }
    let mut key = [0u8; 32];
    for (index, slot) in key.iter_mut().enumerate() {
        let high = hex_value(bytes[index * 2]).ok_or(ManifestError::InvalidKey)?;
        let low = hex_value(bytes[index * 2 + 1]).ok_or(ManifestError::InvalidKey)?;
        *slot = (high << 4) | low;
    }
    Ok(key)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
