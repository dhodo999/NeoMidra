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

//! Valve KeyValues text VDF/ACF parsing and dumping.
//!
//! Port of the `vdf` dependency used by `sff/core/storage/vdf.py`: an ordered
//! key/value tree, quoted or bare tokens, `//` line comments, and the `\t\t`
//! key/value separator Steam writes in ACF files.

use std::fmt;

/// A VDF node's value: either a string leaf or a nested block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// Leaf string, escapes already resolved.
    Str(String),
    /// Nested block.
    Block(Vdf),
}

/// Ordered key/value list; duplicate keys are preserved, lookups take the first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vdf {
    entries: Vec<(String, Value)>,
}

impl Vdf {
    /// Parses a text VDF document, skipping a leading UTF-8 BOM.
    ///
    /// Keys are looked up case-insensitively like Valve's KeyValues. Inside a
    /// quoted string the escapes `\\`, `\"`, `\n`, `\r` and `\t` are resolved;
    /// any other backslash sequence is kept verbatim.
    pub fn parse(input: &str) -> Result<Vdf, VdfError> {
        let input = input.strip_prefix('\u{feff}').unwrap_or(input);
        let mut parser = Parser {
            s: input,
            pos: 0,
            line: 1,
        };
        let mut root = Vdf::default();
        parser.parse_block(&mut root, None)?;
        Ok(root)
    }

    /// Entries in file order, duplicate keys included.
    pub fn entries(&self) -> &[(String, Value)] {
        &self.entries
    }

    /// First value for `key`, matching case-insensitively like Valve's KeyValues.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, value)| value)
    }

    /// First string value for `key`.
    pub fn get_str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Value::Str(text)) => Some(text.as_str()),
            _ => None,
        }
    }

    /// First nested block for `key`.
    pub fn get_block(&self, key: &str) -> Option<&Vdf> {
        match self.get(key) {
            Some(Value::Block(block)) => Some(block),
            _ => None,
        }
    }

    /// Sets the first string value for `key` in place, appending the key when it
    /// is missing or holds a block.
    pub fn set_str(&mut self, key: &str, value: &str) {
        for (existing_key, existing_value) in &mut self.entries {
            if existing_key.eq_ignore_ascii_case(key) {
                if let Value::Str(slot) = existing_value {
                    *slot = value.to_string();
                    return;
                }
                break;
            }
        }
        self.entries
            .push((key.to_string(), Value::Str(value.to_string())));
    }

    /// Replaces the first entry for `key` (any value type) with `block`, or
    /// appends it when the key is missing.
    pub fn set_block(&mut self, key: &str, block: Vdf) {
        for (existing_key, existing_value) in &mut self.entries {
            if existing_key.eq_ignore_ascii_case(key) {
                *existing_value = Value::Block(block);
                return;
            }
        }
        self.entries.push((key.to_string(), Value::Block(block)));
    }

    /// Removes every entry matching `key`; returns whether anything was removed.
    pub fn remove(&mut self, key: &str) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|(existing, _)| !existing.eq_ignore_ascii_case(key));
        before != self.entries.len()
    }

    /// Mutable access to the first block for `key`, creating an empty block
    /// when the key is missing.
    pub fn ensure_block(&mut self, key: &str) -> &mut Vdf {
        let existing = self.entries.iter().position(|(existing_key, value)| {
            existing_key.eq_ignore_ascii_case(key) && matches!(value, Value::Block(_))
        });
        let index = match existing {
            Some(index) => index,
            None => {
                self.entries
                    .push((key.to_string(), Value::Block(Vdf::default())));
                self.entries.len() - 1
            }
        };
        match &mut self.entries[index].1 {
            Value::Block(block) => block,
            Value::Str(_) => unreachable!("index points at a block"),
        }
    }

    /// Follows `path` through nested blocks and returns the final string leaf.
    pub fn enter_str(&self, path: &[&str]) -> Option<&str> {
        let (last, parents) = path.split_last()?;
        let mut node = self;
        for key in parents {
            node = node.get_block(key)?;
        }
        node.get_str(last)
    }

    /// Renders the tree the way Steam writes ACF files: two tabs between key and
    /// value, one tab per nesting level, LF line endings.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.dump_into(&mut out, 0);
        out
    }

    fn dump_into(&self, out: &mut String, depth: usize) {
        for (key, value) in &self.entries {
            push_indent(out, depth);
            push_quoted(out, key);
            match value {
                Value::Str(text) => {
                    out.push_str("\t\t");
                    push_quoted(out, text);
                    out.push('\n');
                }
                Value::Block(block) => {
                    out.push('\n');
                    push_indent(out, depth);
                    out.push_str("{\n");
                    block.dump_into(out, depth + 1);
                    push_indent(out, depth);
                    out.push_str("}\n");
                }
            }
        }
    }
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push('\t');
    }
}

fn push_quoted(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
}

/// Parse failure with the 1-based line where it was detected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VdfError {
    /// A quoted or bare token ran to end of input.
    UnexpectedEof {
        /// 1-based line.
        line: usize,
    },
    /// A `{` block was never closed.
    UnclosedBlock {
        /// 1-based line the block opened on.
        line: usize,
    },
    /// A `{` or `}` appeared where a key was expected.
    UnexpectedBrace {
        /// 1-based line.
        line: usize,
    },
    /// A key was not followed by a value or block.
    MissingValue {
        /// 1-based line.
        line: usize,
    },
}

impl fmt::Display for VdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VdfError::UnexpectedEof { line } => write!(f, "unexpected end of input at line {line}"),
            VdfError::UnclosedBlock { line } => write!(f, "unclosed block opened at line {line}"),
            VdfError::UnexpectedBrace { line } => write!(f, "unexpected brace at line {line}"),
            VdfError::MissingValue { line } => write!(f, "key without value at line {line}"),
        }
    }
}

impl std::error::Error for VdfError {}

struct Parser<'a> {
    s: &'a str,
    pos: usize,
    line: usize,
}

impl<'a> Parser<'a> {
    fn bytes(&self) -> &'a [u8] {
        self.s.as_bytes()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes().get(self.pos + offset).copied()
    }

    fn bump(&mut self) {
        if let Some(byte) = self.peek() {
            self.pos += 1;
            if byte == b'\n' {
                self.line += 1;
            }
        }
    }

    fn skip_trivia(&mut self) {
        loop {
            match self.peek() {
                Some(byte) if byte.is_ascii_whitespace() => self.bump(),
                Some(b'/') if self.peek_at(1) == Some(b'/') => {
                    while let Some(byte) = self.peek() {
                        if byte == b'\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                _ => break,
            }
        }
    }

    fn parse_block(&mut self, out: &mut Vdf, open_line: Option<usize>) -> Result<(), VdfError> {
        loop {
            self.skip_trivia();
            match self.peek() {
                None => {
                    return match open_line {
                        Some(line) => Err(VdfError::UnclosedBlock { line }),
                        None => Ok(()),
                    };
                }
                Some(b'}') => {
                    return match open_line {
                        Some(_) => {
                            self.bump();
                            Ok(())
                        }
                        None => Err(VdfError::UnexpectedBrace { line: self.line }),
                    };
                }
                Some(b'{') => return Err(VdfError::UnexpectedBrace { line: self.line }),
                _ => {}
            }

            let key = self.read_token()?;
            self.skip_trivia();
            match self.peek() {
                None | Some(b'}') => return Err(VdfError::MissingValue { line: self.line }),
                Some(b'{') => {
                    let line = self.line;
                    self.bump();
                    let mut child = Vdf::default();
                    self.parse_block(&mut child, Some(line))?;
                    out.entries.push((key, Value::Block(child)));
                }
                _ => {
                    let value = self.read_token()?;
                    out.entries.push((key, Value::Str(value)));
                }
            }
        }
    }

    fn read_token(&mut self) -> Result<String, VdfError> {
        if self.peek() == Some(b'"') {
            self.read_quoted()
        } else {
            self.read_bare()
        }
    }

    fn read_quoted(&mut self) -> Result<String, VdfError> {
        let start_line = self.line;
        self.bump();
        let mut out = String::new();
        loop {
            let chunk_start = self.pos;
            loop {
                match self.peek() {
                    None => return Err(VdfError::UnexpectedEof { line: start_line }),
                    Some(b'"') | Some(b'\\') => break,
                    _ => self.bump(),
                }
            }
            out.push_str(&self.s[chunk_start..self.pos]);
            match self.peek() {
                Some(b'"') => {
                    self.bump();
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.bump();
                    let rest = &self.s[self.pos..];
                    let Some(ch) = rest.chars().next() else {
                        return Err(VdfError::UnexpectedEof { line: start_line });
                    };
                    self.pos += ch.len_utf8();
                    if ch == '\n' {
                        self.line += 1;
                    }
                    match ch {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        other => {
                            out.push('\\');
                            out.push(other);
                        }
                    }
                }
                _ => return Err(VdfError::UnexpectedEof { line: start_line }),
            }
        }
    }

    fn read_bare(&mut self) -> Result<String, VdfError> {
        let start_line = self.line;
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_whitespace() || byte == b'{' || byte == b'}' || byte == b'"' {
                break;
            }
            if byte == b'/' && self.peek_at(1) == Some(b'/') {
                break;
            }
            self.bump();
        }
        if self.pos == start {
            return Err(VdfError::MissingValue { line: start_line });
        }
        Ok(self.s[start..self.pos].to_string())
    }
}
