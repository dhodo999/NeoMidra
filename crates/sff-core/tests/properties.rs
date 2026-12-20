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

//! Property-based invariants for parsers and safety boundaries.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use proptest::prelude::*;
use serde_json::{Map, Value};
use sff_core::archive::sanitize_member_path;
use sff_core::secret_store::{decrypt, encrypt};
use sff_core::yaml::{parse_yaml, to_yaml_string};

fn safe_component(component: std::path::Component<'_>) -> bool {
    !matches!(component, std::path::Component::ParentDir)
}

fn yaml_scalar() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        (-1_000_000_i64..1_000_000_i64).prop_map(Value::from),
        "[ -~]{0,24}".prop_map(Value::String),
    ]
}

fn yaml_value() -> impl Strategy<Value = Value> {
    yaml_scalar().prop_recursive(3, 32, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
            prop::collection::vec(("[A-Za-z0-9_-]{1,16}", inner), 0..4).prop_map(|entries| {
                let mut map = Map::new();
                for (key, value) in entries {
                    map.insert(key, value);
                }
                Value::Object(map)
            }),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn yaml_round_trips_json_values(value in yaml_value()) {
        let text = to_yaml_string(&value).unwrap();
        let parsed = parse_yaml(&text).unwrap();
        prop_assert_eq!(parsed, value);
    }

    #[test]
    fn secret_box_round_trips_arbitrary_text(text in "\\PC{0,200}") {
        let key = [7u8; 32];
        let ciphertext = encrypt(&key, &text).unwrap();
        prop_assert_eq!(decrypt(&key, &ciphertext).unwrap(), text);
    }

    #[test]
    fn sanitized_archive_paths_never_escape_root(name in "[A-Za-z0-9_./\\\\: ]{0,80}") {
        if let Some(sanitized) = sanitize_member_path(&name) {
            let path = Path::new(&sanitized);
            prop_assert!(!path.is_absolute());
            prop_assert!(path.components().all(safe_component));
        }
    }
}
