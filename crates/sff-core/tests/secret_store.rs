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

//! Integration tests for NaCl SecretBox helpers and the on-disk key fallback.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::secret_store::{
    KEYNAME, KEYRING_WARNING, KeyringBackend, SERVICE, SecretError, SecretKeyManager, decode_key,
    decrypt, decrypt_b64, encode_key, encrypt, encrypt_b64, generate_key_and_ciphertext, key_path,
    load_or_create_key, load_or_create_key_with_keyring,
};

fn fixed_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = index as u8;
    }
    key
}

#[test]
fn encrypt_decrypt_round_trip_uses_naacl_secretbox_layout() {
    let key = fixed_key();
    let ciphertext = encrypt(&key, "hello world").unwrap();
    assert_eq!(ciphertext.len(), 24 + 16 + "hello world".len());
    assert_eq!(decrypt(&key, &ciphertext).unwrap(), "hello world");
    assert_eq!(decrypt(&key, &ciphertext).unwrap(), "hello world");
}

#[test]
fn encrypt_uses_a_fresh_nonce_each_call() {
    let key = fixed_key();
    let first = encrypt(&key, "same").unwrap();
    let second = encrypt(&key, "same").unwrap();
    assert_ne!(first, second);
    assert_eq!(first.len(), second.len());
    assert_eq!(decrypt(&key, &first).unwrap(), "same");
    assert_eq!(decrypt(&key, &second).unwrap(), "same");
}

#[test]
fn decrypt_rejects_wrong_key_tampering_and_short_input() {
    let key = fixed_key();
    let mut other_key = key;
    other_key[0] ^= 0xff;

    let ciphertext = encrypt(&key, "secret").unwrap();
    assert!(matches!(
        decrypt(&other_key, &ciphertext),
        Err(SecretError::Decrypt)
    ));

    let mut tampered = ciphertext.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    assert!(matches!(
        decrypt(&key, &tampered),
        Err(SecretError::Decrypt)
    ));

    assert!(matches!(
        decrypt(&key, &ciphertext[..20]),
        Err(SecretError::Decrypt)
    ));
    assert!(matches!(decrypt(&key, &[]), Err(SecretError::Decrypt)));
}

#[test]
fn key_encoding_is_padded_standard_base64() {
    let key = fixed_key();
    let encoded = encode_key(&key);
    assert_eq!(encoded.len(), 44);
    assert!(encoded.ends_with('='));
    assert_eq!(decode_key(&encoded).unwrap(), key);
}

#[test]
fn decode_key_rejects_bad_base64_and_wrong_length() {
    assert!(matches!(
        decode_key("not base64!!"),
        Err(SecretError::InvalidKey(_))
    ));
    // "c2hvcnQ=" decodes to b"short" (5 bytes, not a 32-byte key).
    assert!(matches!(
        decode_key("c2hvcnQ="),
        Err(SecretError::InvalidKey(_))
    ));
}

#[test]
fn b64_helpers_round_trip_and_generate_key() {
    let key = fixed_key();
    let key_b64 = encode_key(&key);
    let ciphertext = encrypt_b64(&key_b64, "token-123").unwrap();
    assert_eq!(decrypt_b64(&key_b64, &ciphertext).unwrap(), "token-123");
    assert!(matches!(
        decrypt_b64("bad base64", &ciphertext),
        Err(SecretError::InvalidKey(_))
    ));

    let (generated_key, generated_ciphertext) = generate_key_and_ciphertext("pair").unwrap();
    assert_eq!(decode_key(&generated_key).unwrap().len(), 32);
    assert_eq!(
        decrypt_b64(&generated_key, &generated_ciphertext).unwrap(),
        "pair"
    );
}

#[test]
fn key_path_is_hidden_file_in_data_dir() {
    assert_eq!(
        key_path(Path::new("data")),
        Path::new("data").join(".sff_encryption_key")
    );
}

#[test]
fn load_or_create_key_creates_then_reuses_the_file() {
    let tmp = TempDir::new("key");
    let path = key_path(tmp.path());

    let first = load_or_create_key(&path).unwrap();
    let stored = fs::read_to_string(&path).unwrap();
    assert_eq!(decode_key(&stored).unwrap(), first);

    let second = load_or_create_key(&path).unwrap();
    assert_eq!(first, second);
}

#[test]
fn load_or_create_key_replaces_a_corrupt_file() {
    let tmp = TempDir::new("key-corrupt");
    let path = key_path(tmp.path());
    fs::write(&path, "not-a-key").unwrap();

    let key = load_or_create_key(&path).unwrap();
    let stored = fs::read_to_string(&path).unwrap();
    assert_eq!(decode_key(&stored).unwrap(), key);
}

#[cfg(unix)]
#[test]
fn key_file_is_owner_only_on_unix() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new("key-mode");
    let path = key_path(tmp.path());
    load_or_create_key(&path).unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

struct FakeKeyring {
    stored: RefCell<Option<String>>,
    fail_get: RefCell<bool>,
    fail_set: RefCell<bool>,
    gets: Cell<usize>,
    sets: Cell<usize>,
    last_set: RefCell<Option<(String, String, String)>>,
}

impl FakeKeyring {
    fn new() -> FakeKeyring {
        FakeKeyring {
            stored: RefCell::new(None),
            fail_get: RefCell::new(false),
            fail_set: RefCell::new(false),
            gets: Cell::new(0),
            sets: Cell::new(0),
            last_set: RefCell::new(None),
        }
    }
}

impl KeyringBackend for FakeKeyring {
    fn get_password(&self, _service: &str, _username: &str) -> Result<Option<String>, String> {
        self.gets.set(self.gets.get() + 1);
        if *self.fail_get.borrow() {
            return Err("keyring unavailable".to_string());
        }
        Ok(self.stored.borrow().clone())
    }

    fn set_password(&self, service: &str, username: &str, password: &str) -> Result<(), String> {
        self.sets.set(self.sets.get() + 1);
        if *self.fail_set.borrow() {
            return Err("keyring write failed".to_string());
        }
        *self.stored.borrow_mut() = Some(password.to_string());
        *self.last_set.borrow_mut() = Some((
            service.to_string(),
            username.to_string(),
            password.to_string(),
        ));
        Ok(())
    }
}

#[test]
fn secret_key_manager_prefers_a_valid_keyring_entry() {
    let tmp = TempDir::new("keyring-existing");
    let key = fixed_key();
    let backend = FakeKeyring::new();
    *backend.stored.borrow_mut() = Some(encode_key(&key));
    let mut manager = SecretKeyManager::new(tmp.path());
    let mut warnings = 0;
    let mut warn = |_msg: &str| warnings += 1;

    let loaded = manager.load_or_create(&backend, &mut warn).unwrap();
    assert_eq!(loaded, key);
    assert_eq!(backend.gets.get(), 1);
    assert_eq!(backend.sets.get(), 0);
    assert_eq!(warnings, 0);
    assert!(!key_path(tmp.path()).exists());
}

#[test]
fn secret_key_manager_saves_file_fallback_and_keyring_entry() {
    let tmp = TempDir::new("keyring-create");
    let backend = FakeKeyring::new();
    let mut manager = SecretKeyManager::new(tmp.path());
    let mut warn = |_msg: &str| {};

    let created = manager.load_or_create(&backend, &mut warn).unwrap();
    let stored_file = fs::read_to_string(key_path(tmp.path())).unwrap();
    assert_eq!(decode_key(&stored_file).unwrap(), created);
    assert_eq!(backend.sets.get(), 1);
    let (service, username, password) = backend.last_set.borrow().clone().unwrap();
    assert_eq!(service, SERVICE);
    assert_eq!(username, KEYNAME);
    assert_eq!(decode_key(&password).unwrap(), created);

    let mut second_manager = SecretKeyManager::new(tmp.path());
    let loaded = second_manager.load_or_create(&backend, &mut warn).unwrap();
    assert_eq!(loaded, created);
    assert_eq!(backend.sets.get(), 1);
    assert_eq!(backend.gets.get(), 2);
}

#[test]
fn secret_key_manager_falls_back_to_file_and_warns_once_on_get_failure() {
    let tmp = TempDir::new("keyring-get-fail");
    let file_key = fixed_key();
    fs::create_dir_all(tmp.path()).unwrap();
    fs::write(key_path(tmp.path()), encode_key(&file_key)).unwrap();
    let backend = FakeKeyring::new();
    *backend.fail_get.borrow_mut() = true;
    let mut manager = SecretKeyManager::new(tmp.path());
    let warnings: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let mut warn = |msg: &str| warnings.borrow_mut().push(msg.to_string());

    assert_eq!(
        manager.load_or_create(&backend, &mut warn).unwrap(),
        file_key
    );
    assert_eq!(
        manager.load_or_create(&backend, &mut warn).unwrap(),
        file_key
    );
    assert_eq!(backend.gets.get(), 1);
    assert_eq!(backend.sets.get(), 0);
    assert_eq!(warnings.borrow().len(), 1);
    assert_eq!(warnings.borrow()[0], KEYRING_WARNING);
}

#[test]
fn secret_key_manager_warns_once_on_set_failure_and_reuses_file_key() {
    let tmp = TempDir::new("keyring-set-fail");
    let backend = FakeKeyring::new();
    *backend.fail_set.borrow_mut() = true;
    let mut manager = SecretKeyManager::new(tmp.path());
    let warnings = Cell::new(0);
    let mut warn = |_msg: &str| warnings.set(warnings.get() + 1);

    let created = manager.load_or_create(&backend, &mut warn).unwrap();
    assert_eq!(
        decode_key(&fs::read_to_string(key_path(tmp.path())).unwrap()).unwrap(),
        created
    );
    assert_eq!(
        manager.load_or_create(&backend, &mut warn).unwrap(),
        created
    );
    assert_eq!(backend.gets.get(), 1);
    assert_eq!(backend.sets.get(), 1);
    assert_eq!(warnings.get(), 1);
}

#[test]
fn secret_key_manager_treats_corrupt_keyring_key_as_unavailable() {
    let tmp = TempDir::new("keyring-corrupt");
    let file_key = fixed_key();
    fs::write(key_path(tmp.path()), encode_key(&file_key)).unwrap();
    let backend = FakeKeyring::new();
    *backend.stored.borrow_mut() = Some("not-a-key".to_string());
    let mut manager = SecretKeyManager::new(tmp.path());
    let warnings = Cell::new(0);
    let mut warn = |_msg: &str| warnings.set(warnings.get() + 1);

    assert_eq!(
        manager.load_or_create(&backend, &mut warn).unwrap(),
        file_key
    );
    assert_eq!(backend.sets.get(), 0);
    assert_eq!(warnings.get(), 1);
}

#[test]
fn load_or_create_key_with_keyring_wrapper_uses_supplied_backend() {
    let tmp = TempDir::new("keyring-wrapper");
    let backend = FakeKeyring::new();
    let mut warn = |_msg: &str| {};
    let key = load_or_create_key_with_keyring(&key_path(tmp.path()), &backend, &mut warn).unwrap();
    assert_eq!(backend.sets.get(), 1);
    assert_eq!(
        decode_key(&fs::read_to_string(key_path(tmp.path())).unwrap()).unwrap(),
        key
    );
}
