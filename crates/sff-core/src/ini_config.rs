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

//! Line-preserving INI option editor ported from `sff/core/storage/ini_config.py`.

use std::fs;
use std::io;
use std::path::Path;

fn split_ending(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = line.strip_suffix('\n') {
        (body, "\n")
    } else if let Some(body) = line.strip_suffix('\r') {
        (body, "\r")
    } else {
        (line, "")
    }
}

fn section_name(body: &str) -> Option<&str> {
    let trimmed = body.trim();
    trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .map(str::trim)
}

fn find_comment(value_slice: &str) -> Option<usize> {
    let mut prev_whitespace = true;
    for (index, ch) in value_slice.char_indices() {
        if (ch == '#' || ch == ';') && prev_whitespace {
            return Some(index);
        }
        prev_whitespace = ch.is_whitespace();
    }
    None
}

/// Converts a section option in place, returning the new value when found.
pub fn edit_ini_option(
    ini_file: &Path,
    section: &str,
    option: &str,
    converter: &dyn Fn(&str) -> String,
) -> io::Result<Option<String>> {
    let text = fs::read_to_string(ini_file)?;
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_string).collect();
    if lines.is_empty() && !text.is_empty() {
        lines.push(text.clone());
    }
    let mut in_section = false;
    for line in &mut lines {
        let (body, ending) = split_ending(line);
        if let Some(name) = section_name(body) {
            in_section = name.eq_ignore_ascii_case(section);
            continue;
        }
        if !in_section {
            continue;
        }
        let trimmed_start = body.trim_start();
        if trimmed_start.is_empty() || trimmed_start.starts_with(['#', ';']) {
            continue;
        }
        let leading_len = body.len() - trimmed_start.len();
        let Some(delim_rel) = trimmed_start.find(['=', ':']) else {
            continue;
        };
        let delim_pos = leading_len + delim_rel;
        let key = body[..delim_pos].trim();
        if !key.eq_ignore_ascii_case(option) {
            continue;
        }
        let raw_rest = &body[delim_pos + 1..];
        let lead_ws_len = raw_rest.len() - raw_rest.trim_start().len();
        let value_area = &raw_rest[lead_ws_len..];
        let cut = find_comment(value_area).unwrap_or(value_area.len());
        let value_with_trailing = &value_area[..cut];
        let value_end = value_with_trailing.trim_end().len();
        let current_value = &value_with_trailing[..value_end];
        let converted = converter(current_value);
        let after = &raw_rest[lead_ws_len + value_end..];
        let new_body = format!(
            "{}{}{}{}",
            &body[..delim_pos + 1],
            &raw_rest[..lead_ws_len],
            converted,
            after
        );
        *line = format!("{new_body}{ending}");
        let joined: String = lines.iter().map(String::as_str).collect();
        fs::write(ini_file, joined)?;
        return Ok(Some(converted));
    }
    Ok(None)
}
