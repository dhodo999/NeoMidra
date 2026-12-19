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

//! Nested folder/file tree built from manifest mapping rows.
//!
//! Port of `sff/downloads/filetree.py` (the Advanced depot picker's file
//! explorer): folders first, children sorted case-insensitively, folder size
//! is the sum of its files, `..` segments dropped.

/// One manifest mapping row as consumed by [`build_file_tree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Manifest path, Windows or POSIX separators.
    pub filename: String,
    /// File size in bytes.
    pub size: u64,
    /// Manifest flags; bit `0x40` marks a directory record.
    pub flags: u32,
}

/// Manifest flag bit that marks a directory record.
pub const DIR_FLAG: u32 = 0x40;

/// A tree node: directory or file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Display name (`""` for the root).
    pub name: String,
    /// File size, or the sum of contained file sizes for directories.
    pub size: u64,
    /// Whether this node is a directory or a file (with its normalized path).
    pub kind: NodeKind,
}

/// Directory (with children) or file (with normalized path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    /// Directory node.
    Dir {
        /// Sorted children: directories first, then case-insensitive by name.
        children: Vec<Node>,
    },
    /// File node.
    File {
        /// Normalized path with `/` separators.
        path: String,
    },
}

impl Node {
    /// Renders the predecessor's JSON shape: `{name, size, children}` for
    /// directories and `{name, size, path}` for files.
    pub fn to_json(&self) -> serde_json::Value {
        let mut object = serde_json::Map::new();
        object.insert(
            "name".to_string(),
            serde_json::Value::String(self.name.clone()),
        );
        object.insert("size".to_string(), serde_json::Value::from(self.size));
        match &self.kind {
            NodeKind::Dir { children } => {
                object.insert(
                    "children".to_string(),
                    serde_json::Value::Array(children.iter().map(Node::to_json).collect()),
                );
            }
            NodeKind::File { path } => {
                object.insert("path".to_string(), serde_json::Value::String(path.clone()));
            }
        }
        serde_json::Value::Object(object)
    }
}

/// Builds the file tree for a list of manifest mapping rows.
pub fn build_file_tree(entries: &[FileEntry]) -> Node {
    let mut root = Builder::dir("");
    for entry in entries {
        let Some(parts) = normalize(&entry.filename) else {
            continue;
        };
        let is_dir = entry.flags & DIR_FLAG != 0;
        if is_dir && entry.size == 0 {
            let mut node = &mut root;
            for part in &parts {
                node = node.child_dir(part);
            }
            continue;
        }
        let dir_count = if is_dir { parts.len() } else { parts.len() - 1 };
        let mut node = &mut root;
        for part in &parts[..dir_count] {
            node = node.child_dir(part);
        }
        if is_dir {
            continue;
        }
        let name = &parts[parts.len() - 1];
        let key = format!("{}/{}", name.to_lowercase(), name);
        let file = Builder {
            name: name.clone(),
            dir: false,
            size: entry.size,
            path: parts.join("/"),
            children: Vec::new(),
        };
        match node
            .children
            .iter()
            .position(|(existing, _)| *existing == key)
        {
            Some(index) => node.children[index].1 = file,
            None => node.children.push((key, file)),
        }
        root.size += entry.size;
    }
    finalize(&mut root);
    into_node(root)
}

fn normalize(filename: &str) -> Option<Vec<String>> {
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
        parts.push(part.to_string());
    }
    if parts.is_empty() { None } else { Some(parts) }
}

struct Builder {
    name: String,
    dir: bool,
    size: u64,
    path: String,
    children: Vec<(String, Builder)>,
}

impl Builder {
    fn dir(name: &str) -> Builder {
        Builder {
            name: name.to_string(),
            dir: true,
            size: 0,
            path: String::new(),
            children: Vec::new(),
        }
    }

    fn child_dir(&mut self, part: &str) -> &mut Builder {
        let key = format!("{}/{}", part.to_lowercase(), part);
        if let Some(index) = self
            .children
            .iter()
            .position(|(existing, _)| *existing == key)
        {
            return &mut self.children[index].1;
        }
        self.children.push((key, Builder::dir(part)));
        let index = self.children.len() - 1;
        &mut self.children[index].1
    }
}

fn finalize(builder: &mut Builder) {
    let mut total = 0u64;
    for (_, child) in &mut builder.children {
        if child.dir {
            finalize(child);
        }
        total += child.size;
    }
    if builder.dir {
        builder.size = builder.size.max(total);
    }
    let mut children = std::mem::take(&mut builder.children);
    children.sort_by(|(_, left), (_, right)| {
        (!left.dir, left.name.to_lowercase()).cmp(&(!right.dir, right.name.to_lowercase()))
    });
    builder.children = children;
}

fn into_node(builder: Builder) -> Node {
    let Builder {
        name,
        dir,
        size,
        path,
        children,
    } = builder;
    let kind = if dir {
        NodeKind::Dir {
            children: children
                .into_iter()
                .map(|(_, child)| into_node(child))
                .collect(),
        }
    } else {
        NodeKind::File { path }
    };
    Node { name, size, kind }
}
