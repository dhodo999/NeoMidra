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

//! Read-only Windows registry lookups (port of the lookup half of
//! `sff/registry_access.py`).
//!
//! Registry writes (context-menu install/uninstall) stay out of this module.
//! Every function returns `None`/`false` on non-Windows targets.

use std::path::PathBuf;

/// Registry root keys used by the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegRoot {
    /// `HKEY_CURRENT_USER`.
    Hkcu,
    /// `HKEY_LOCAL_MACHINE`.
    Hklm,
}

/// Reads a string value from the registry, `None` when absent.
#[cfg(windows)]
pub fn read_value(root: RegRoot, key_path: &str, value_name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let hive: HKEY = match root {
        RegRoot::Hkcu => HKEY_CURRENT_USER,
        RegRoot::Hklm => HKEY_LOCAL_MACHINE,
    };
    let subkey = wide(key_path);
    let name = wide(value_name);
    #[allow(unsafe_code)]
    unsafe {
        let mut handle: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(hive, subkey.as_ptr(), 0, KEY_READ, &mut handle) != 0 {
            return None;
        }
        let mut value_type = 0u32;
        let mut size = 0u32;
        let status = RegQueryValueExW(
            handle,
            name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut size,
        );
        if status != 0 || size == 0 {
            RegCloseKey(handle);
            return None;
        }
        let mut buffer = vec![0u8; size as usize];
        let status = RegQueryValueExW(
            handle,
            name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            buffer.as_mut_ptr(),
            &mut size,
        );
        RegCloseKey(handle);
        if status != 0 {
            return None;
        }
        let units: Vec<u16> = buffer
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|unit| *unit != 0)
            .collect();
        String::from_utf16(&units).ok()
    }
}

/// Reads a string value from the registry, `None` when absent.
#[cfg(not(windows))]
pub fn read_value(_root: RegRoot, _key_path: &str, _value_name: &str) -> Option<String> {
    None
}

/// True when the key exists and can be opened for reading.
#[cfg(windows)]
pub fn key_exists(root: RegRoot, key_path: &str) -> bool {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };

    let hive: HKEY = match root {
        RegRoot::Hkcu => HKEY_CURRENT_USER,
        RegRoot::Hklm => HKEY_LOCAL_MACHINE,
    };
    let subkey: Vec<u16> = key_path.encode_utf16().chain(std::iter::once(0)).collect();
    #[allow(unsafe_code)]
    unsafe {
        let mut handle: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(hive, subkey.as_ptr(), 0, KEY_READ, &mut handle) != 0 {
            return false;
        }
        RegCloseKey(handle);
        true
    }
}

/// True when the key exists and can be opened for reading.
#[cfg(not(windows))]
pub fn key_exists(_root: RegRoot, _key_path: &str) -> bool {
    false
}

/// Finds the Steam installation path from `HKCU\SOFTWARE\Valve\Steam\SteamPath`
/// or `HKLM\SOFTWARE\WOW6432Node\Valve\Steam\InstallPath`.
pub fn find_steam_path_from_registry() -> Option<PathBuf> {
    let lookup = [
        (RegRoot::Hkcu, r"SOFTWARE\Valve\Steam", "SteamPath"),
        (
            RegRoot::Hklm,
            r"SOFTWARE\WOW6432Node\Valve\Steam",
            "InstallPath",
        ),
    ];
    for (root, key_path, value_name) in lookup {
        if let Some(found) = read_value(root, key_path, value_name) {
            return Some(PathBuf::from(found));
        }
    }
    None
}
