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

//! Single-instance IPC message helpers ported from `sff/single_instance.py`.
//! The loop below is transport-agnostic: the GUI/CLI supplies the OS socket
//! listener through [`InstanceTransport`].

/// Local server name.
pub const SERVER_NAME: &str = "SteaMidra-v1";
/// Connection timeout in milliseconds.
pub const CONNECT_TIMEOUT_MS: u32 = 1000;
/// Default activation message.
pub const MESSAGE_SHOW: &str = "SHOW";

/// Message received from a second instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceMessage {
    /// Bring the main window to front.
    Show,
    /// Open a specific file.
    File(String),
    /// Handle a `midra://` URI forwarded by a second launch.
    Uri(String),
}

/// Parses a raw IPC message.
pub fn parse_instance_message(raw: &str) -> InstanceMessage {
    let trimmed = raw.trim();
    if let Some(path) = trimmed.strip_prefix("FILE:") {
        InstanceMessage::File(path.to_string())
    } else if let Some(uri) = trimmed.strip_prefix("URI:") {
        InstanceMessage::Uri(uri.to_string())
    } else {
        InstanceMessage::Show
    }
}

/// Formats a message for sending to another instance.
pub fn format_instance_message(message: &InstanceMessage) -> String {
    match message {
        InstanceMessage::Show => MESSAGE_SHOW.to_string(),
        InstanceMessage::File(path) => format!("FILE:{path}"),
        InstanceMessage::Uri(uri) => format!("URI:{uri}"),
    }
}

/// Dispatches a raw message to the show, file or URI callback.
pub fn dispatch_instance_message_with_uri(
    raw: &str,
    on_show: &dyn Fn(),
    on_file: Option<&dyn Fn(&str)>,
    on_uri: Option<&dyn Fn(&str)>,
) {
    match parse_instance_message(raw) {
        InstanceMessage::File(path) => {
            if let Some(handler) = on_file {
                handler(&path);
            } else {
                on_show();
            }
        }
        InstanceMessage::Uri(uri) => {
            if let Some(handler) = on_uri {
                handler(&uri);
            } else {
                on_show();
            }
        }
        InstanceMessage::Show => on_show(),
    }
}

/// Dispatches a raw message to the show or file callback.
pub fn dispatch_instance_message(raw: &str, on_show: &dyn Fn(), on_file: Option<&dyn Fn(&str)>) {
    dispatch_instance_message_with_uri(raw, on_show, on_file, None);
}

/// Blocking message source for the single-instance server loop.
pub trait InstanceTransport {
    /// Waits up to `timeout_ms` for one message, returning `None` on timeout.
    fn accept_message(&self, timeout_ms: u32) -> Option<String>;
}

/// Runs the single-instance server loop until `stop` returns true,
/// dispatching every received message. Returns how many messages were handled.
pub fn serve_instance_messages(
    transport: &dyn InstanceTransport,
    stop: &dyn Fn() -> bool,
    on_show: &dyn Fn(),
    on_file: Option<&dyn Fn(&str)>,
) -> usize {
    serve_instance_messages_with_uri(transport, stop, on_show, on_file, None)
}

/// Runs the server loop including a `midra://` URI callback.
pub fn serve_instance_messages_with_uri(
    transport: &dyn InstanceTransport,
    stop: &dyn Fn() -> bool,
    on_show: &dyn Fn(),
    on_file: Option<&dyn Fn(&str)>,
    on_uri: Option<&dyn Fn(&str)>,
) -> usize {
    let mut handled = 0usize;
    while !stop() {
        if let Some(raw) = transport.accept_message(CONNECT_TIMEOUT_MS) {
            dispatch_instance_message_with_uri(&raw, on_show, on_file, on_uri);
            handled += 1;
        }
    }
    handled
}
