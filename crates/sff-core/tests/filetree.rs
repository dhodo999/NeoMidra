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

//! Integration tests for the manifest mapping -> file tree builder.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use sff_core::filetree::{FileEntry, Node, NodeKind, build_file_tree};

fn entry(filename: &str, size: u64, flags: u32) -> FileEntry {
    FileEntry {
        filename: filename.to_string(),
        size,
        flags,
    }
}

fn dir_children(node: &Node) -> &[Node] {
    match &node.kind {
        NodeKind::Dir { children } => children,
        NodeKind::File { .. } => panic!("expected a directory node"),
    }
}

fn child<'a>(node: &'a Node, name: &str) -> &'a Node {
    dir_children(node)
        .iter()
        .find(|child| child.name == name)
        .unwrap_or_else(|| panic!("missing child {name}"))
}

fn names(node: &Node) -> Vec<&str> {
    dir_children(node)
        .iter()
        .map(|child| child.name.as_str())
        .collect()
}

#[test]
fn builds_the_predecessor_self_check_tree() {
    let tree = build_file_tree(&[
        entry("Game\\Data\\alpha.txt", 10, 0),
        entry("Game/Data/beta.bin", 20, 0),
        entry("Game\\Launcher.exe", 5, 0),
        entry("../escape.txt", 1, 0),
        entry("Game\\Empty", 0, 0x40),
    ]);

    assert_eq!(tree.name, "");
    assert_eq!(tree.size, 35);
    assert_eq!(names(&tree), vec!["Game"]);

    let game = child(&tree, "Game");
    assert_eq!(game.size, 35);
    assert_eq!(names(game), vec!["Data", "Empty", "Launcher.exe"]);

    let data = child(game, "Data");
    assert_eq!(names(data), vec!["alpha.txt", "beta.bin"]);
    let alpha = child(data, "alpha.txt");
    assert_eq!(alpha.size, 10);
    match &alpha.kind {
        NodeKind::File { path } => assert_eq!(path, "Game/Data/alpha.txt"),
        _ => panic!("alpha must be a file"),
    }

    let empty = child(game, "Empty");
    assert_eq!(empty.size, 0);
    assert!(matches!(&empty.kind, NodeKind::Dir { children } if children.is_empty()));
}

#[test]
fn normalizes_separators_whitespace_and_skips_unsafe_paths() {
    let tree = build_file_tree(&[
        entry(" Game \\ Data \\ alpha.txt ", 1, 0),
        entry("./Game/./dot.txt", 2, 0),
        entry("../up.txt", 4, 0),
        entry("a/../../b.txt", 8, 0),
        entry("", 16, 0),
    ]);
    assert_eq!(tree.size, 3);
    assert_eq!(names(&tree), vec!["Game"]);
    let game = child(&tree, "Game");
    assert_eq!(names(game), vec!["Data", "dot.txt"]);
    assert_eq!(names(child(game, "Data")), vec!["alpha.txt"]);
}

#[test]
fn directories_with_size_only_create_dir_nodes() {
    let tree = build_file_tree(&[entry("Game/Dir", 99, 0x40)]);
    assert_eq!(tree.size, 0);
    let dir = child(child(&tree, "Game"), "Dir");
    assert_eq!(dir.size, 0);
    assert!(matches!(&dir.kind, NodeKind::Dir { children } if children.is_empty()));
}

#[test]
fn exact_duplicate_entries_keep_the_last_file_record() {
    // The predecessor keys children by "lower/name" and adds the root size per
    // record, so the duplicate overwrites the child but both sizes count at the root.
    let tree = build_file_tree(&[entry("Game/a.txt", 10, 0), entry("Game/a.txt", 20, 0)]);
    assert_eq!(names(&tree), vec!["Game"]);
    let game = child(&tree, "Game");
    assert_eq!(names(game), vec!["a.txt"]);
    assert_eq!(child(game, "a.txt").size, 20);
    assert_eq!(tree.size, 30);
}

#[test]
fn empty_mappings_yield_an_empty_root() {
    let tree = build_file_tree(&[]);
    assert_eq!(tree.name, "");
    assert_eq!(tree.size, 0);
    assert!(matches!(&tree.kind, NodeKind::Dir { children } if children.is_empty()));
}

#[test]
fn sorts_directories_before_files_case_insensitively() {
    let tree = build_file_tree(&[
        entry("zdir/x.txt", 1, 0),
        entry("Adir/y.txt", 1, 0),
        entry("b.txt", 1, 0),
        entry("A.txt", 1, 0),
    ]);
    assert_eq!(names(&tree), vec!["Adir", "zdir", "A.txt", "b.txt"]);
}

#[test]
fn json_matches_the_predecessor_shape() {
    let tree = build_file_tree(&[
        entry("Game/Data/alpha.txt", 10, 0),
        entry("Game/Empty", 0, 0x40),
    ]);
    let json = tree.to_json();

    assert_eq!(json["name"], "");
    assert_eq!(json["size"], 10);
    assert!(json.get("path").is_none());

    let game = &json["children"][0];
    assert_eq!(game["name"], "Game");
    assert_eq!(game["size"], 10);
    let data = &game["children"][0];
    assert_eq!(data["name"], "Data");
    assert_eq!(data["children"][0]["path"], "Game/Data/alpha.txt");
    assert!(data["children"][0].get("children").is_none());
    let empty = &game["children"][1];
    assert_eq!(empty["name"], "Empty");
    assert!(empty["children"].as_array().unwrap().is_empty());
    assert!(empty.get("path").is_none());
}
