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

//! URI forwarding extension for the single-instance message loop.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;

use sff_core::single_instance::{
    InstanceMessage, dispatch_instance_message_with_uri, format_instance_message,
    parse_instance_message, serve_instance_messages_with_uri,
};

#[test]
fn uri_message_roundtrip_and_dispatch() {
    let message = InstanceMessage::Uri("midra://install/730".to_string());
    assert_eq!(format_instance_message(&message), "URI:midra://install/730");
    assert_eq!(
        parse_instance_message(" URI:midra://download/install/440 \n"),
        InstanceMessage::Uri("midra://download/install/440".to_string())
    );
    assert_eq!(parse_instance_message("test:lower"), InstanceMessage::Show);

    let calls = RefCell::new(Vec::new());
    let on_show = || calls.borrow_mut().push("show".to_string());
    let on_file = |path: &str| calls.borrow_mut().push(format!("file:{path}"));
    let on_uri = |uri: &str| calls.borrow_mut().push(format!("uri:{uri}"));
    dispatch_instance_message_with_uri(
        "URI:midra://download/730",
        &on_show,
        Some(&on_file),
        Some(&on_uri),
    );
    dispatch_instance_message_with_uri("URI:midra://ignored", &on_show, Some(&on_file), None);
    dispatch_instance_message_with_uri("FILE:/tmp/a", &on_show, Some(&on_file), Some(&on_uri));
    dispatch_instance_message_with_uri("SHOW", &on_show, Some(&on_file), Some(&on_uri));
    assert_eq!(
        calls.borrow().as_slice(),
        ["uri:midra://download/730", "show", "file:/tmp/a", "show",]
    );
}

#[test]
fn serve_loop_routes_uri_messages() {
    struct Queue(RefCell<Vec<String>>);
    impl sff_core::single_instance::InstanceTransport for Queue {
        fn accept_message(&self, _timeout_ms: u32) -> Option<String> {
            self.0.borrow_mut().pop()
        }
    }
    let transport = Queue(RefCell::new(vec![
        "SHOW".to_string(),
        "URI:midra://install/10".to_string(),
    ]));
    let stop = || transport.0.borrow().is_empty();
    let seen = RefCell::new(Vec::new());
    let on_show = || seen.borrow_mut().push("show".to_string());
    let on_uri = |uri: &str| seen.borrow_mut().push(format!("uri:{uri}"));
    let handled =
        serve_instance_messages_with_uri(&transport, &stop, &on_show, None, Some(&on_uri));
    assert_eq!(handled, 2);
    assert_eq!(seen.borrow().as_slice(), ["uri:midra://install/10", "show"]);
}
