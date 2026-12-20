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

//! Desktop shell integration: launch arguments, single-instance IPC transport,
//! `midra://` protocol registration and app update checks.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sff_core::http::HttpClient;
use sff_core::registry::RegRoot;
use sff_core::single_instance::{InstanceMessage, InstanceTransport, format_instance_message};
use sff_core::updater::update_available;
use sff_core::uri_handler::{PROTOCOL_DESCRIPTION, parse_uri, registry_key_path};

/// Loopback port used by the desktop single-instance guard.
pub const INSTANCE_PORT: u16 = 47821;

/// Request produced by the process command line or forwarded by a second
/// launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LaunchRequest {
    /// Bring the existing window to front.
    Show,
    /// Open a file supplied with `-f`/`--file`.
    File {
        /// File path to open in Add Game.
        path: String,
    },
    /// Handle a `midra://` deep link.
    Uri {
        /// Original URI text.
        uri: String,
        /// `download`, `install` or `download_install`.
        action: String,
        /// Steam app id.
        app_id: u64,
    },
}

impl LaunchRequest {
    /// Converts the request into its IPC message form.
    pub fn to_message(&self) -> InstanceMessage {
        match self {
            LaunchRequest::Show => InstanceMessage::Show,
            LaunchRequest::File { path } => InstanceMessage::File(path.clone()),
            LaunchRequest::Uri { uri, .. } => InstanceMessage::Uri(uri.clone()),
        }
    }

    /// Builds a URI launch request from raw URI text.
    pub fn from_uri(uri: &str) -> Option<LaunchRequest> {
        let parsed = parse_uri(uri)?;
        Some(LaunchRequest::Uri {
            uri: uri.trim().to_string(),
            action: parsed.action,
            app_id: parsed.app_id,
        })
    }
}

/// Parses command-line arguments into the first launch request.
pub fn parse_launch_args(args: &[String]) -> LaunchRequest {
    for (index, arg) in args.iter().enumerate() {
        if arg == "-f" || arg == "--file" {
            if let Some(path) = args.get(index + 1).filter(|path| !path.is_empty()) {
                return LaunchRequest::File { path: path.clone() };
            }
        } else if let Some(path) = arg.strip_prefix("--file=").filter(|path| !path.is_empty()) {
            return LaunchRequest::File {
                path: path.to_string(),
            };
        }
    }
    for arg in args {
        if arg.to_lowercase().starts_with("midra://") {
            return LaunchRequest::from_uri(arg).unwrap_or(LaunchRequest::Show);
        }
    }
    LaunchRequest::Show
}

/// Loopback TCP transport for the core single-instance server loop.
pub struct TcpInstanceTransport {
    listener: TcpListener,
}

impl TcpInstanceTransport {
    /// Binds the loopback listener on `port` (`0` selects an ephemeral port).
    pub fn bind(port: u16) -> std::io::Result<TcpInstanceTransport> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
        listener.set_nonblocking(true)?;
        Ok(TcpInstanceTransport { listener })
    }

    /// Returns the bound port.
    pub fn local_port(&self) -> std::io::Result<u16> {
        self.listener.local_addr().map(|addr| addr.port())
    }
}

impl InstanceTransport for TcpInstanceTransport {
    fn accept_message(&self, timeout_ms: u32) -> Option<String> {
        let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
        loop {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let mut buffer = Vec::new();
                    let _ = stream.read_to_end(&mut buffer);
                    return Some(String::from_utf8_lossy(&buffer).into_owned());
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return None;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return None,
            }
        }
    }
}

/// Sends one IPC message to an already-running instance. Returns false when
/// no listener is reachable.
pub fn forward_instance_message(port: u16, message: &InstanceMessage, timeout: Duration) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, timeout) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let payload = format_instance_message(message);
    if stream.write_all(payload.as_bytes()).is_err() {
        return false;
    }
    let _ = stream.shutdown(Shutdown::Write);
    true
}

/// Registry operations used by the `midra://` protocol registration.
pub trait UriRegistry {
    /// Whether the protocol key exists.
    fn is_registered(&self, key_path: &str) -> bool;
    /// Writes the default (unnamed) value of `key_path`.
    fn set_default(&self, key_path: &str, value: &str) -> Result<(), String>;
    /// Writes a named value under `key_path`.
    fn set_value(&self, key_path: &str, name: &str, value: &str) -> Result<(), String>;
    /// Deletes `key_path` and its children.
    fn delete_tree(&self, key_path: &str) -> Result<(), String>;
}

/// System registry implementation (Windows only; other targets report
/// unsupported operations).
pub struct SystemUriRegistry;

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn write_registry_value(key_path: &str, value_name: &str, value: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };

    let subkey = wide(key_path);
    let name = wide(value_name);
    let bytes: Vec<u8> = value
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    unsafe {
        let mut handle: HKEY = std::ptr::null_mut();
        let mut disposition = 0u32;
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_WRITE,
            std::ptr::null(),
            &mut handle,
            &mut disposition,
        );
        if status != 0 {
            return Err(format!("Could not open registry key: {status}"));
        }
        let status = RegSetValueExW(
            handle,
            name.as_ptr(),
            0,
            REG_SZ,
            bytes.as_ptr(),
            bytes.len() as u32,
        );
        RegCloseKey(handle);
        if status != 0 {
            return Err(format!("Could not write registry value: {status}"));
        }
    }
    Ok(())
}

impl UriRegistry for SystemUriRegistry {
    fn is_registered(&self, key_path: &str) -> bool {
        sff_core::registry::key_exists(RegRoot::Hkcu, key_path)
    }

    fn set_default(&self, key_path: &str, value: &str) -> Result<(), String> {
        #[cfg(windows)]
        {
            write_registry_value(key_path, "", value)
        }
        #[cfg(not(windows))]
        {
            let _ = (key_path, value);
            Err("URI protocol registration is only supported on Windows".to_string())
        }
    }

    fn set_value(&self, key_path: &str, name: &str, value: &str) -> Result<(), String> {
        #[cfg(windows)]
        {
            write_registry_value(key_path, name, value)
        }
        #[cfg(not(windows))]
        {
            let _ = (key_path, name, value);
            Err("URI protocol registration is only supported on Windows".to_string())
        }
    }

    fn delete_tree(&self, key_path: &str) -> Result<(), String> {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
            let subkey = wide(key_path);
            #[allow(unsafe_code)]
            unsafe {
                let status = RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr());
                if status != 0 && status != 2 {
                    return Err(format!("Could not delete registry key: {status}"));
                }
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = key_path;
            Err("URI protocol registration is only supported on Windows".to_string())
        }
    }
}

/// Protocol registration state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UriStatus {
    /// True on Windows where registry registration is supported.
    pub supported: bool,
    /// True when the protocol key exists.
    pub registered: bool,
    /// Registry key path.
    pub key_path: String,
}

/// Result of checking GitHub for a newer release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUpdateStatus {
    /// True when the release request succeeded.
    pub ok: bool,
    /// True when the latest release is newer than the current version.
    pub update_available: bool,
    /// Running application version.
    pub current_version: String,
    /// Latest release tag.
    pub latest_version: String,
    /// Latest release display name.
    pub release_name: String,
    /// Latest release page URL.
    pub release_url: String,
    /// Human-readable summary.
    pub message: String,
}

/// Shell integration service used by Tauri commands.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShellService;

impl ShellService {
    /// Creates a shell service.
    pub fn new() -> ShellService {
        ShellService
    }

    /// Reports `midra://` registration state against a custom registry.
    pub fn uri_status_with(&self, registry: &dyn UriRegistry) -> UriStatus {
        let key_path = registry_key_path();
        UriStatus {
            supported: cfg!(windows),
            registered: registry.is_registered(&key_path),
            key_path,
        }
    }

    /// Registers `midra://` against a custom registry.
    pub fn register_uri_with(
        &self,
        exe_path: &str,
        registry: &dyn UriRegistry,
    ) -> Result<UriStatus, String> {
        let exe_path = exe_path.trim();
        if exe_path.is_empty() {
            return Err("executable path is required".to_string());
        }
        let root = registry_key_path();
        registry.set_default(&root, &format!("URL:{PROTOCOL_DESCRIPTION}"))?;
        registry.set_value(&root, "URL Protocol", "")?;
        registry.set_default(
            &format!("{root}\\DefaultIcon"),
            &format!("\"{exe_path}\",1"),
        )?;
        registry.set_default(
            &format!("{root}\\shell\\open\\command"),
            &format!("\"{exe_path}\" \"%1\""),
        )?;
        Ok(self.uri_status_with(registry))
    }

    /// Removes the `midra://` protocol key from a custom registry.
    pub fn unregister_uri_with(&self, registry: &dyn UriRegistry) -> Result<UriStatus, String> {
        registry.delete_tree(&registry_key_path())?;
        Ok(self.uri_status_with(registry))
    }

    /// Reports `midra://` registration state on the current platform.
    pub fn uri_status(&self) -> UriStatus {
        self.uri_status_with(&SystemUriRegistry)
    }

    /// Registers `midra://` for `exe_path` on Windows.
    pub fn register_uri(&self, exe_path: &str) -> Result<UriStatus, String> {
        if !cfg!(windows) {
            return Err("URI protocol registration is only supported on Windows".to_string());
        }
        self.register_uri_with(exe_path, &SystemUriRegistry)
    }

    /// Removes the `midra://` registration on Windows.
    pub fn unregister_uri(&self) -> Result<UriStatus, String> {
        if !cfg!(windows) {
            return Err("URI protocol registration is only supported on Windows".to_string());
        }
        self.unregister_uri_with(&SystemUriRegistry)
    }

    /// Checks the latest GitHub release with an injected HTTP client.
    pub fn check_app_update_with(
        &self,
        http: &dyn HttpClient,
        current_version: &str,
    ) -> AppUpdateStatus {
        let (available, release) = update_available(http, current_version);
        let Some(release) = release else {
            return AppUpdateStatus {
                ok: false,
                update_available: false,
                current_version: current_version.to_string(),
                latest_version: String::new(),
                release_name: String::new(),
                release_url: String::new(),
                message: "Could not check for updates.".to_string(),
            };
        };
        let latest = release
            .get("tag_name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let name = release
            .get("name")
            .and_then(serde_json::Value::as_str)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| latest.clone());
        let url = release
            .get("html_url")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://github.com/drappula/SFF/releases/tag/{latest}"));
        let message = if available {
            format!("Update {latest} is available (current v{current_version}).")
        } else {
            "SteaMidra is up to date.".to_string()
        };
        AppUpdateStatus {
            ok: true,
            update_available: available,
            current_version: current_version.to_string(),
            latest_version: latest,
            release_name: name,
            release_url: url,
            message,
        }
    }

    /// Checks for an app update using a real HTTP client.
    pub fn check_app_update(&self, current_version: &str) -> Result<AppUpdateStatus, String> {
        let client = sff_core::http::ReqwestClient::new().map_err(|err| err.to_string())?;
        Ok(self.check_app_update_with(&client, current_version))
    }

    /// Whether a URL points at the project's GitHub release pages.
    pub fn is_release_url(url: &str) -> bool {
        let url = url.trim();
        url.starts_with("https://github.com/drappula/SFF/releases")
            && !url.chars().any(char::is_whitespace)
    }
}

pub use sff_core::single_instance::{
    dispatch_instance_message_with_uri, serve_instance_messages_with_uri,
};
