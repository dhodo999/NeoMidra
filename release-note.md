## 6.11.1

### Changed

* Removed the legacy Python application tree and Python build/release scripts. SteaMidra now ships from a Rust-only repository with runtime resources in `locales/`, `data/manifest.yaml` and `resources/dlc_unlockers/`.
* Updated packaging, tests, workflows and docs for the relocated resources; the default avatar image (`SFF.png`) is now bundled with the desktop app.
* README and guides now document Rust/Tauri building, CLI usage, installers and data locations instead of the retired Python setup.

### Downloads

Choose the file that matches your system:

* **`SteaMidra_6.11.1_x64-setup.exe`** — Recommended Windows installer (NSIS). Installs per-user to `%LOCALAPPDATA%\SteaMidra`, creates shortcuts, and handles upgrades from older Python or Rust builds by backing up user/game data to `%APPDATA%\SteaMidra_legacy_backup` before replacing the old installation and merging the backup back without overwriting newer files. Use this for normal Windows installs and legacy upgrades.
* **`SteaMidra_6.11.1_x64_en-US.msi`** — Windows Installer (MSI) package. Use this if you prefer a traditional MSI for managed deployment, Group Policy, or software inventory tooling. It installs the same app, but the legacy backup/migration flow is only built into the NSIS setup, so use the `.exe` when upgrading an old Python-era install.
* **`SteaMidra_6.11.1_amd64.AppImage`** — Portable Linux desktop app for x86_64. Single file, no installation required: `chmod +x SteaMidra_6.11.1_amd64.AppImage` and run it. Best for most Linux users and Steam Deck/SteamOS setups; requires FUSE (or run with `--appimage-extract-and-run` if FUSE is unavailable).
* **`SteaMidra_6.11.1_amd64.deb`** — Debian/Ubuntu package for x86_64. Installs SteaMidra system-wide and pulls in the WebKitGTK/runtime dependencies automatically: `sudo apt install ./SteaMidra_6.11.1_amd64.deb`. Use this on Debian/Ubuntu-based distributions if you prefer a managed package install.
