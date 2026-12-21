## 6.11.1

### Changed

* Removed the legacy Python application tree and Python build/release scripts. SteaMidra now ships from a Rust-only repository with runtime resources in `locales/`, `data/manifest.yaml` and `resources/dlc_unlockers/`.
* Updated packaging, tests, workflows and docs for the relocated resources; the default avatar image (`SFF.png`) is now bundled with the desktop app.
* README and guides now document Rust/Tauri building, CLI usage, installers and data locations instead of the retired Python setup.
