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

//! Compiles the vendored Steam manifest `.proto` with the pure-Rust `protox`
//! compiler and feeds the descriptor to `prost-build`, so builds need no
//! `protoc` binary.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto/content_manifest.proto");
    let descriptor_set = protox::compile(["proto/content_manifest.proto"], ["proto"])?;
    let mut config = prost_build::Config::new();
    // The Steam schema has no `package`, so name the generated file explicitly.
    config.default_package_filename("content_manifest");
    config.compile_fds(descriptor_set)?;
    Ok(())
}
