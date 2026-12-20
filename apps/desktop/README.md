# SteaMidra desktop shell

Thin Tauri v2 shell over `crates/sff-gui` and `crates/sff-core`.

## Current slices

### Library

- Scans Steam libraries for installed games and managed Lua entries.
- Shows cached/downloaded Steam header covers as data URLs.
- Opens the game folder and removes SteaMidra metadata or deletes a game.

### Settings

- Lists `settings.bin` preferences through `sff-gui::SettingsService`.
- Masks encrypted secrets in the list, decrypts on demand, validates booleans.
- Saving a valid Steam path updates the live library service. Data directory is
  shown read-only (override with `SFF_DATA_DIR`).

## Build / run

```bash
cargo build --manifest-path apps/desktop/Cargo.toml
cargo run --manifest-path apps/desktop/Cargo.toml
```

Set `SFF_DATA_DIR` to override the data directory (`%APPDATA%/SteaMidra` on Windows,
`~/.local/share/SteaMidra` otherwise). The shell lives outside the root cargo
workspace so headless CI stays free of WebKit/Tauri system dependencies.
