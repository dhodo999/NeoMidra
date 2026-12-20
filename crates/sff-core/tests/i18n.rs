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

//! Integration tests for locale loading, language resolution and fallbacks.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use sff_core::i18n::{Translator, is_rtl_language, resolve_language, resolve_language_prefixed};

fn repo_locales() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sff/locales")
}

fn sample_locales() -> TempDir {
    let tmp = TempDir::new("locales");
    fs::write(
        tmp.path().join("en.json"),
        r#"{"Hello": "Hello", "Only in en": "English only", "Path:": "Path:"}"#,
    )
    .unwrap();
    fs::write(
        tmp.path().join("id.json"),
        r#"{"Hello": "Halo", "Path:": "Jalur:"}"#,
    )
    .unwrap();
    fs::write(tmp.path().join("pt.json"), r#"{"Hello": "Olá"}"#).unwrap();
    fs::write(tmp.path().join("pt_BR.json"), r#"{"Hello": "Olá BR"}"#).unwrap();
    tmp
}

#[test]
fn translate_uses_primary_then_english_then_key() {
    let tmp = sample_locales();
    let translator = Translator::load_with_locale(tmp.path(), "id", None);
    assert_eq!(translator.language(), "id");
    assert_eq!(translator.translate("Hello"), "Halo");
    assert_eq!(translator.translate("Only in en"), "English only");
    assert_eq!(translator.translate("Missing key"), "Missing key");
    assert_eq!(translator.translate(""), "");
}

#[test]
fn resolve_language_prefers_exact_region_then_base_then_english() {
    let tmp = sample_locales();
    assert_eq!(resolve_language(tmp.path(), "pt_BR", None), "pt_BR");
    assert_eq!(resolve_language(tmp.path(), "pt-BR", None), "pt_BR");
    assert_eq!(resolve_language(tmp.path(), "es", None), "en");
    assert_eq!(resolve_language(tmp.path(), "xx_YY", None), "en");

    fs::remove_file(tmp.path().join("pt_BR.json")).unwrap();
    assert_eq!(resolve_language(tmp.path(), "pt_BR", None), "pt");
    assert_eq!(
        Translator::load_with_locale(tmp.path(), "pt_BR", None).translate("Hello"),
        "Olá"
    );
}

#[test]
fn auto_uses_system_locale_base_code() {
    let tmp = sample_locales();
    assert_eq!(resolve_language(tmp.path(), "Auto", Some("pt_BR")), "pt");
    assert_eq!(resolve_language(tmp.path(), "auto", Some("id-ID")), "id");
    assert_eq!(resolve_language(tmp.path(), "", Some("es_ES")), "en");
    assert_eq!(resolve_language(tmp.path(), "Auto", None), "en");

    let translator = Translator::load_with_locale(tmp.path(), "Auto", Some("id_ID"));
    assert_eq!(translator.language(), "id");
    assert_eq!(translator.translate("Hello"), "Halo");
}

#[test]
fn missing_and_corrupt_locale_files_degrade_to_keys() {
    let tmp = TempDir::new("locales-broken");
    fs::write(tmp.path().join("en.json"), "{broken").unwrap();
    let translator = Translator::load_with_locale(tmp.path(), "en", None);
    assert_eq!(translator.language(), "en");
    assert_eq!(translator.translate("Hello"), "Hello");
}

#[test]
fn auto_constructor_never_panics_without_locale_files() {
    let tmp = TempDir::new("locales-none");
    let translator = Translator::auto(tmp.path());
    assert_eq!(translator.language(), "en");
    assert_eq!(translator.translate("Path:"), "Path:");
}

#[test]
fn prefixed_webui_locales_resolve_and_merge_fallbacks() {
    let tmp = TempDir::new("webui-locales");
    fs::write(
        tmp.path().join("webui_en.json"),
        r#"{"Home": "Home", "Only in en": "English only"}"#,
    )
    .unwrap();
    fs::write(tmp.path().join("webui_id.json"), r#"{"Home": "Beranda"}"#).unwrap();
    fs::write(tmp.path().join("webui_ar.json"), r#"{"Home": "الرئيسية"}"#).unwrap();
    fs::write(tmp.path().join("webui_pt.json"), r#"{"Home": "Início"}"#).unwrap();

    assert_eq!(
        resolve_language_prefixed(tmp.path(), "webui_", "pt_BR", None),
        "pt"
    );
    assert_eq!(
        resolve_language_prefixed(tmp.path(), "webui_", "Auto", Some("id_ID")),
        "id"
    );
    assert_eq!(
        resolve_language_prefixed(tmp.path(), "webui_", "xx", None),
        "en"
    );

    let translator = Translator::load_prefixed_with_locale(tmp.path(), "webui_", "id", None);
    assert_eq!(translator.language(), "id");
    assert_eq!(translator.translate("Home"), "Beranda");
    assert_eq!(translator.translate("Only in en"), "English only");
    assert_eq!(translator.translate("Missing"), "Missing");
    let merged = translator.translations();
    assert_eq!(merged.get("Home").map(String::as_str), Some("Beranda"));
    assert_eq!(
        merged.get("Only in en").map(String::as_str),
        Some("English only")
    );

    let arabic = Translator::load_prefixed_with_locale(tmp.path(), "webui_", "ar", None);
    assert_eq!(arabic.translate("Home"), "الرئيسية");
    assert!(is_rtl_language("ar"));
    assert!(is_rtl_language("ar_SA"));
    assert!(!is_rtl_language("id"));
    assert!(!is_rtl_language(""));
}

#[test]
fn real_repo_webui_locales_load_all_languages() {
    let locales = repo_locales();
    let indonesian = Translator::load_prefixed_with_locale(&locales, "webui_", "id", None);
    assert_eq!(indonesian.translate("Home"), "Beranda");
    assert_eq!(indonesian.translate("Settings"), "Pengaturan");

    let simplified = Translator::load_prefixed_with_locale(&locales, "webui_", "zh_CN", None);
    assert_eq!(simplified.language(), "zh_CN");
    assert_ne!(simplified.translate("Home"), "Home");

    let arabic = Translator::load_prefixed_with_locale(&locales, "webui_", "ar", None);
    assert_eq!(arabic.translate("Home"), "الرئيسية");
    assert!(is_rtl_language(arabic.language()));

    for language in [
        "ar", "cs", "de", "en", "es", "fr", "id", "it", "ja", "ko", "pl", "pt", "ru", "th", "tr",
        "uk", "vi", "zh_CN", "zh_TW",
    ] {
        let translator = Translator::load_prefixed_with_locale(&locales, "webui_", language, None);
        assert_eq!(translator.language(), language);
        assert!(
            !translator.translations().is_empty(),
            "{language} should have webui translations"
        );
    }
}

#[test]
fn real_repo_locales_translate_indonesian() {
    let locales = repo_locales();
    let translator = Translator::load_with_locale(&locales, "id", None);
    assert_eq!(translator.language(), "id");
    assert_eq!(translator.translate("Path:"), "Jalur:");
    assert_eq!(translator.translate("Steam games"), "Game Steam");
    assert_eq!(translator.translate("Refresh list"), "Segarkan daftar");

    let traditional = Translator::load_with_locale(&locales, "zh_TW", None);
    assert_eq!(traditional.language(), "zh_TW");
    assert_ne!(traditional.translate("Refresh list"), "Refresh list");
}
