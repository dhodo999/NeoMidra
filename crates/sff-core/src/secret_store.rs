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

//! Machine-local secret handling for settings data.
//!
//! Port of `sff/core/secret_store.py`. Wire format matches PyNaCl's
//! `SecretBox`: `nonce (24) || Poly1305 tag (16) || ciphertext`, base64 for
//! stored keys and ciphertext, so files written by the Python build stay
//! readable.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use crypto_secretbox::aead::{Aead, AeadCore, KeyInit, OsRng};
use crypto_secretbox::{Key as BoxKey, Nonce, XSalsa20Poly1305};

/// Service name used by the Python keyring fallback.
pub const SERVICE: &str = "sff_tool";
/// Key name used by the Python keyring fallback.
pub const KEYNAME: &str = "master_key";

/// A SecretBox key.
pub type Key = [u8; 32];

/// Failure from a secret-store operation.
#[derive(Debug)]
pub enum SecretError {
    /// Filesystem error.
    Io(io::Error),
    /// Key material was not valid base64 or not 32 bytes.
    InvalidKey(String),
    /// Ciphertext failed authentication or was truncated.
    Decrypt,
    /// Decrypted bytes were not UTF-8.
    InvalidUtf8(std::string::FromUtf8Error),
    /// Ciphertext was not valid base64.
    InvalidCiphertext(String),
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretError::Io(err) => write!(f, "i/o error: {err}"),
            SecretError::InvalidKey(reason) => write!(f, "invalid key: {reason}"),
            SecretError::Decrypt => write!(f, "decryption failed"),
            SecretError::InvalidUtf8(err) => write!(f, "decrypted text is not utf-8: {err}"),
            SecretError::InvalidCiphertext(reason) => {
                write!(f, "invalid ciphertext: {reason}")
            }
        }
    }
}

impl std::error::Error for SecretError {}

impl From<io::Error> for SecretError {
    fn from(err: io::Error) -> SecretError {
        SecretError::Io(err)
    }
}

impl From<std::string::FromUtf8Error> for SecretError {
    fn from(err: std::string::FromUtf8Error) -> SecretError {
        SecretError::InvalidUtf8(err)
    }
}

/// Base64 of a raw key, as stored in the key file and the keyring.
pub fn encode_key(raw: &Key) -> String {
    BASE64.encode(raw)
}

/// Decodes base64 key material into a 32-byte key.
pub fn decode_key(encoded: &str) -> Result<Key, SecretError> {
    let decoded = BASE64
        .decode(encoded)
        .map_err(|err| SecretError::InvalidKey(err.to_string()))?;
    let key: Key = decoded
        .try_into()
        .map_err(|_| SecretError::InvalidKey("key must be 32 bytes".to_string()))?;
    Ok(key)
}

/// Encrypts `plaintext` with a fresh random nonce.
pub fn encrypt(key: &Key, plaintext: &str) -> Result<Vec<u8>, SecretError> {
    let cipher = cipher_for(key);
    let nonce = XSalsa20Poly1305::generate_nonce(&mut OsRng);
    let sealed = cipher
        .encrypt(&nonce, plaintext.as_bytes())
        .map_err(|_| SecretError::Decrypt)?;
    let mut out = Vec::with_capacity(nonce.len() + sealed.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Decrypts `ciphertext` produced by [`encrypt`].
pub fn decrypt(key: &Key, ciphertext: &[u8]) -> Result<String, SecretError> {
    let nonce_len = Nonce::default().len();
    if ciphertext.len() < nonce_len + 16 {
        return Err(SecretError::Decrypt);
    }
    let (nonce_bytes, sealed) = ciphertext.split_at(nonce_len);
    let nonce = Nonce::from_slice(nonce_bytes);
    let cipher = cipher_for(key);
    let plaintext = cipher
        .decrypt(nonce, sealed)
        .map_err(|_| SecretError::Decrypt)?;
    String::from_utf8(plaintext).map_err(SecretError::InvalidUtf8)
}

/// Encrypts `plaintext` with a base64 key, returning base64 ciphertext.
pub fn encrypt_b64(key_b64: &str, plaintext: &str) -> Result<String, SecretError> {
    let key = decode_key(key_b64)?;
    let ciphertext = encrypt(&key, plaintext)?;
    Ok(BASE64.encode(ciphertext))
}

/// Decrypts base64 ciphertext with a base64 key.
pub fn decrypt_b64(key_b64: &str, ciphertext_b64: &str) -> Result<String, SecretError> {
    let key = decode_key(key_b64)?;
    let ciphertext = BASE64
        .decode(ciphertext_b64)
        .map_err(|err| SecretError::InvalidCiphertext(err.to_string()))?;
    decrypt(&key, &ciphertext)
}

/// Generates a fresh key and encrypts `plaintext`, both base64.
pub fn generate_key_and_ciphertext(plaintext: &str) -> Result<(String, String), SecretError> {
    let key = generate_key();
    let key_b64 = encode_key(&key);
    let ciphertext = BASE64.encode(encrypt(&key, plaintext)?);
    Ok((key_b64, ciphertext))
}

/// Location of the local key fallback inside a data directory.
pub fn key_path(data_dir: &Path) -> PathBuf {
    data_dir.join(".sff_encryption_key")
}

/// Loads the base64 key from `path`, creating it (owner-only on Unix) when
/// missing or unreadable. A corrupt file is replaced: the old material is
/// lost, so the caller is responsible for logging that.
pub fn load_or_create_key(path: &Path) -> Result<Key, SecretError> {
    if let Ok(text) = std::fs::read_to_string(path)
        && let Ok(key) = decode_key(text.trim())
    {
        return Ok(key);
    }
    let key = generate_key();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, encode_key(&key))?;
    set_owner_only(path);
    Ok(key)
}

fn cipher_for(key: &Key) -> XSalsa20Poly1305 {
    XSalsa20Poly1305::new(BoxKey::from_slice(key))
}

fn generate_key() -> Key {
    let generated = XSalsa20Poly1305::generate_key(&mut OsRng);
    let mut key = [0u8; 32];
    key.copy_from_slice(generated.as_slice());
    key
}

#[cfg(unix)]
fn set_owner_only(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn set_owner_only(_path: &Path) {}

/// Warning emitted once when the OS keyring is unavailable or rejects access.
pub const KEYRING_WARNING: &str = "System keyring unavailable, storing encryption key locally. The key is saved in the local key file instead.";

/// OS keychain boundary so tests and headless builds stay offline.
pub trait KeyringBackend {
    /// Reads a stored password, `Ok(None)` when no entry exists.
    fn get_password(&self, service: &str, username: &str) -> Result<Option<String>, String>;
    /// Stores or replaces a password.
    fn set_password(&self, service: &str, username: &str, password: &str) -> Result<(), String>;
}

/// System keychain backend using the `keyring` crate's platform store.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemKeyring;

impl KeyringBackend for SystemKeyring {
    fn get_password(&self, service: &str, username: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(service, username).map_err(|err| err.to_string())?;
        match entry.get_password() {
            Ok(password) => Ok(Some(password)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn set_password(&self, service: &str, username: &str, password: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(service, username).map_err(|err| err.to_string())?;
        entry.set_password(password).map_err(|err| err.to_string())
    }
}

/// Stateful key-chain/file resolver preserving Python's warn-once and
/// disable-after-failure semantics for a process session.
#[derive(Debug)]
pub struct SecretKeyManager {
    key_path: PathBuf,
    keyring_working: bool,
    warned: bool,
}

impl SecretKeyManager {
    /// Creates a manager using the standard key path inside `data_dir`.
    pub fn new(data_dir: &Path) -> SecretKeyManager {
        SecretKeyManager::with_key_path(key_path(data_dir))
    }

    /// Creates a manager with an explicit key file path.
    pub fn with_key_path(key_path: PathBuf) -> SecretKeyManager {
        SecretKeyManager {
            key_path,
            keyring_working: true,
            warned: false,
        }
    }

    /// Key file location used as the always-present fallback.
    pub fn key_path(&self) -> &Path {
        &self.key_path
    }

    fn note_keyring_failure(&mut self, warn: &mut dyn FnMut(&str)) {
        self.keyring_working = false;
        if !self.warned {
            self.warned = true;
            warn(KEYRING_WARNING);
        }
    }

    /// Loads the master key from the keyring or file, creating and saving a
    /// new key (always to the file, then the keyring when working).
    pub fn load_or_create(
        &mut self,
        backend: &dyn KeyringBackend,
        warn: &mut dyn FnMut(&str),
    ) -> Result<Key, SecretError> {
        if self.keyring_working {
            match backend.get_password(SERVICE, KEYNAME) {
                Ok(Some(saved)) => match decode_key(saved.trim()) {
                    Ok(key) => return Ok(key),
                    Err(_) => self.note_keyring_failure(warn),
                },
                Ok(None) => {}
                Err(_) => self.note_keyring_failure(warn),
            }
        }
        if !self.keyring_working
            && let Some(existing) = read_existing_key(&self.key_path)
        {
            return Ok(existing);
        }
        let key = generate_key();
        write_key_file(&self.key_path, &key)?;
        if self.keyring_working
            && backend
                .set_password(SERVICE, KEYNAME, &encode_key(&key))
                .is_err()
        {
            self.note_keyring_failure(warn);
        }
        Ok(key)
    }
}

fn read_existing_key(path: &Path) -> Option<Key> {
    let text = std::fs::read_to_string(path).ok()?;
    decode_key(text.trim()).ok()
}

fn write_key_file(path: &Path, key: &Key) -> Result<(), SecretError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, encode_key(key))?;
    set_owner_only(path);
    Ok(())
}

/// Loads or creates the master key with the supplied keyring backend.
pub fn load_or_create_key_with_keyring(
    key_path: &Path,
    backend: &dyn KeyringBackend,
    warn: &mut dyn FnMut(&str),
) -> Result<Key, SecretError> {
    let mut manager = SecretKeyManager::with_key_path(key_path.to_path_buf());
    manager.load_or_create(backend, warn)
}
