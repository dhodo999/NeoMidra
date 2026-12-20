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

//! Desktop translation bundles over the shipped `webui_*.json` locales.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sff_core::i18n::{Translator, is_rtl_language};

/// Prefix of the web UI translation files under `sff/locales`.
pub const WEBUI_LOCALE_PREFIX: &str = "webui_";

/// Language choice shown in Settings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LanguageOption {
    /// Setting value sent to `settings.bin` and locale resolution.
    pub code: String,
    /// Native display label.
    pub label: String,
}

/// Translation map and direction metadata sent to the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LocaleBundle {
    /// Language originally requested (`Auto`, `en`, `zh_CN`, ...).
    pub requested: String,
    /// Resolved locale code that was loaded.
    pub language: String,
    /// True for right-to-left languages.
    pub rtl: bool,
    /// Primary translations merged over the English fallback map.
    pub translations: BTreeMap<String, String>,
}

/// Loads desktop translation bundles from the locale directory.
#[derive(Debug, Clone)]
pub struct LocaleService {
    locales_dir: PathBuf,
}

impl LocaleService {
    /// Creates a locale service bound to `locales_dir`.
    pub fn new(locales_dir: impl Into<PathBuf>) -> LocaleService {
        LocaleService {
            locales_dir: locales_dir.into(),
        }
    }

    /// Directory holding the locale JSON files.
    pub fn locales_dir(&self) -> &Path {
        &self.locales_dir
    }

    /// Lists the supported language choices.
    pub fn languages(&self) -> Vec<LanguageOption> {
        let languages = [
            ("en", "English"),
            ("pt", "Português"),
            ("de", "Deutsch"),
            ("es", "Español"),
            ("pl", "Polski"),
            ("ru", "Русский"),
            ("ar", "العربية"),
            ("zh_CN", "简体中文"),
            ("zh_TW", "繁體中文"),
            ("fr", "Français"),
            ("it", "Italiano"),
            ("ja", "日本語"),
            ("ko", "한국어"),
            ("tr", "Türkçe"),
            ("uk", "Українська"),
            ("vi", "Tiếng Việt"),
            ("id", "Bahasa Indonesia"),
            ("th", "ไทย"),
            ("cs", "Čeština"),
            ("Auto", "Auto"),
        ];
        languages
            .into_iter()
            .map(|(code, label)| LanguageOption {
                code: code.to_string(),
                label: label.to_string(),
            })
            .collect()
    }

    /// Loads the translation bundle for `requested`, resolving `Auto` through
    /// the OS locale.
    pub fn bundle(&self, requested: &str) -> LocaleBundle {
        let translator =
            Translator::load_prefixed(&self.locales_dir, WEBUI_LOCALE_PREFIX, requested);
        self.bundle_from(translator, requested)
    }

    /// Loads the translation bundle with an explicit system locale.
    pub fn bundle_with_locale(&self, requested: &str, system_locale: Option<&str>) -> LocaleBundle {
        let translator = Translator::load_prefixed_with_locale(
            &self.locales_dir,
            WEBUI_LOCALE_PREFIX,
            requested,
            system_locale,
        );
        self.bundle_from(translator, requested)
    }

    fn bundle_from(&self, translator: Translator, requested: &str) -> LocaleBundle {
        let language = translator.language().to_string();
        let rtl = is_rtl_language(&language);
        let translations = translator.translations().into_iter().collect();
        LocaleBundle {
            requested: requested.to_string(),
            language,
            rtl,
            translations,
        }
    }

    /// Translates one key for `requested` using the OS locale for `Auto`.
    pub fn translate(&self, requested: &str, key: &str) -> String {
        Translator::load_prefixed(&self.locales_dir, WEBUI_LOCALE_PREFIX, requested).translate(key)
    }

    /// Translates one key with an explicit system locale.
    pub fn translate_with_locale(
        &self,
        requested: &str,
        key: &str,
        system_locale: Option<&str>,
    ) -> String {
        Translator::load_prefixed_with_locale(
            &self.locales_dir,
            WEBUI_LOCALE_PREFIX,
            requested,
            system_locale,
        )
        .translate(key)
    }
}
