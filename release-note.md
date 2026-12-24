## 6.12.3

### Changed

* Store downloads and Add to Library now honor the Destination / Steam library field. Pick an existing Steam library folder on another drive (for example `H:\SteamLibrary`) and the game's ACF, library registration and native download will use that library instead of always using the main Steam install on `C:`.

### Ryuu login disclaimer

Ryuu free-account login is an unofficial convenience integration. SteaMidra is not affiliated with Ryuu's Manifests. The login window loads the official `generator.ryuu.lol` Discord page and your Discord credentials are entered only on Discord; the session cookie is stored encrypted locally. Free-account downloads remain subject to Ryuu's rules and daily limits, and you use your own account at your own risk.

### Downloads

Choose the file that matches your system:

* **`SteaMidra_6.12.3_x64-setup.exe`** — Recommended Windows installer (NSIS). Installs per-user to `%LOCALAPPDATA%\SteaMidra`, creates shortcuts, and handles upgrades from older Python or Rust builds by backing up user/game data to `%APPDATA%\SteaMidra_legacy_backup` before replacing the old installation and merging the backup back without overwriting newer files. Use this for normal Windows installs and legacy upgrades.
* **`SteaMidra_6.12.3_x64_en-US.msi`** — Windows Installer (MSI) package. Use this if you prefer a traditional MSI for managed deployment, Group Policy, or software inventory tooling. It installs the same app, but the legacy backup/migration flow is only built into the NSIS setup, so use the `.exe` when upgrading an old Python-era install.
* **`SteaMidra_6.12.3_amd64.AppImage`** — Portable Linux desktop app for x86_64. Single file, no installation required: `chmod +x SteaMidra_6.12.3_amd64.AppImage` and run it. Best for most Linux users and Steam Deck/SteamOS setups; requires FUSE (or run with `--appimage-extract-and-run` if FUSE is unavailable).
* **`SteaMidra_6.12.3_amd64.deb`** — Debian/Ubuntu package for x86_64. Installs SteaMidra system-wide and pulls in the WebKitGTK/runtime dependencies automatically: `sudo apt install ./SteaMidra_6.12.3_amd64.deb`. Use this on Debian/Ubuntu-based distributions if you prefer a managed package install.
