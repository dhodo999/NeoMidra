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

//! Desktop locale service tests over the shipped `webui_*.json` translations.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sff_gui::LocaleService;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "sff-gui-locale-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn repo_locales() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sff/locales")
}

#[test]
fn language_options_cover_supported_languages_with_auto() {
    let tmp = TempDir::new("options");
    let service = LocaleService::new(tmp.path());
    let options = service.languages();
    assert_eq!(options.len(), 20);
    let codes: Vec<&str> = options.iter().map(|option| option.code.as_str()).collect();
    for code in [
        "en", "pt", "de", "es", "pl", "ru", "ar", "zh_CN", "zh_TW", "fr", "it", "ja", "ko", "tr",
        "uk", "vi", "id", "th", "cs", "Auto",
    ] {
        assert!(codes.contains(&code), "missing language code {code}");
    }
    let auto = options.iter().find(|option| option.code == "Auto").unwrap();
    assert_eq!(auto.label, "Auto");
    let simplified = options
        .iter()
        .find(|option| option.code == "zh_CN")
        .unwrap();
    assert!(simplified.label.contains("简体中文"));
    assert_eq!(service.locales_dir(), tmp.path());
}

#[test]
fn bundle_resolves_auto_region_fallback_and_english_fallback() {
    let tmp = TempDir::new("bundle");
    fs::write(
        tmp.path().join("webui_en.json"),
        r#"{"Home": "Home", "Only in en": "English only"}"#,
    )
    .unwrap();
    fs::write(tmp.path().join("webui_id.json"), r#"{"Home": "Beranda"}"#).unwrap();
    fs::write(tmp.path().join("webui_pt.json"), r#"{"Home": "Início"}"#).unwrap();
    fs::write(tmp.path().join("webui_ar.json"), r#"{"Home": "الرئيسية"}"#).unwrap();

    let service = LocaleService::new(tmp.path());
    let auto = service.bundle_with_locale("Auto", Some("id_ID"));
    assert_eq!(auto.requested, "Auto");
    assert_eq!(auto.language, "id");
    assert!(!auto.rtl);
    assert_eq!(
        auto.translations.get("Home").map(String::as_str),
        Some("Beranda")
    );
    assert_eq!(
        auto.translations.get("Only in en").map(String::as_str),
        Some("English only")
    );

    let region = service.bundle_with_locale("pt-BR", None);
    assert_eq!(region.language, "pt");
    assert_eq!(
        region.translations.get("Home").map(String::as_str),
        Some("Início")
    );

    let arabic = service.bundle_with_locale("ar", None);
    assert_eq!(arabic.language, "ar");
    assert!(arabic.rtl);
    assert_eq!(
        arabic.translations.get("Home").map(String::as_str),
        Some("الرئيسية")
    );

    let unknown = service.bundle_with_locale("xx_YY", None);
    assert_eq!(unknown.language, "en");
    assert_eq!(unknown.requested, "xx_YY");
    assert!(!unknown.rtl);
    assert_eq!(
        unknown.translations.get("Home").map(String::as_str),
        Some("Home")
    );

    assert_eq!(service.translate_with_locale("id", "Home", None), "Beranda");
    assert_eq!(
        service.translate_with_locale("id", "Missing", None),
        "Missing"
    );
}

#[test]
fn shipped_webui_locales_load_for_every_supported_language() {
    let locales = repo_locales();
    assert!(locales.is_dir(), "expected sff/locales at {locales:?}");
    let service = LocaleService::new(&locales);
    let mut loaded = 0usize;
    for option in service.languages() {
        if option.code == "Auto" {
            continue;
        }
        let bundle = service.bundle_with_locale(&option.code, None);
        assert_eq!(bundle.language, option.code);
        assert!(
            !bundle.translations.is_empty(),
            "{} should load translations",
            option.code
        );
        assert_eq!(
            bundle.rtl,
            option.code == "ar",
            "unexpected text direction for {}",
            option.code
        );
        loaded += 1;
    }
    assert_eq!(loaded, 19);

    let indonesian = service.bundle_with_locale("id", None);
    assert_eq!(
        indonesian.translations.get("Home").map(String::as_str),
        Some("Beranda")
    );
    assert_eq!(
        indonesian.translations.get("Settings").map(String::as_str),
        Some("Pengaturan")
    );
    let simplified = service.bundle_with_locale("zh_CN", None);
    assert_eq!(simplified.language, "zh_CN");
    assert_ne!(
        simplified.translations.get("Home").map(String::as_str),
        Some("Home")
    );
}
