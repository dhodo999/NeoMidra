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

//! Locale loading and translation lookup.
//!
//! Port of `sff/i18n.py`: `{language}.json` files under the locales folder,
//! region codes (`pt_BR`) tried before their base code (`pt`), English as the
//! per-key fallback, and the key itself when nothing matches. Unreadable or
//! malformed locale files degrade to an empty map.

use std::collections::HashMap;
use std::path::Path;

/// Loaded translations for one language plus the English fallback map.
#[derive(Debug, Clone, Default)]
pub struct Translator {
    language: String,
    map: HashMap<String, String>,
    fallback: HashMap<String, String>,
}

impl Translator {
    /// Loads `requested` from `locales_dir`, resolving `Auto` through the
    /// system locale.
    pub fn load(locales_dir: &Path, requested: &str) -> Translator {
        Translator::load_prefixed(locales_dir, "", requested)
    }

    /// Loads `requested` from files named `{prefix}{language}.json`.
    pub fn load_prefixed(locales_dir: &Path, prefix: &str, requested: &str) -> Translator {
        let system_locale = sys_locale::get_locale();
        Translator::load_prefixed_with_locale(
            locales_dir,
            prefix,
            requested,
            system_locale.as_deref(),
        )
    }

    /// Loads the system locale (same as `load(.., "Auto")`).
    pub fn auto(locales_dir: &Path) -> Translator {
        Translator::load(locales_dir, "Auto")
    }

    /// Loads `requested` using an explicit system locale instead of the OS
    /// query, which keeps the resolution logic testable.
    pub fn load_with_locale(
        locales_dir: &Path,
        requested: &str,
        system_locale: Option<&str>,
    ) -> Translator {
        Translator::load_prefixed_with_locale(locales_dir, "", requested, system_locale)
    }

    /// Loads `{prefix}{language}.json` for `requested` using an explicit
    /// system locale.
    pub fn load_prefixed_with_locale(
        locales_dir: &Path,
        prefix: &str,
        requested: &str,
        system_locale: Option<&str>,
    ) -> Translator {
        let language = resolve_language_prefixed(locales_dir, prefix, requested, system_locale);
        let map = load_locale_file(locales_dir, prefix, &language);
        let fallback = if language == "en" {
            HashMap::new()
        } else {
            load_locale_file(locales_dir, prefix, "en")
        };
        Translator {
            language,
            map,
            fallback,
        }
    }

    /// Resolved language code that was actually loaded.
    pub fn language(&self) -> &str {
        &self.language
    }

    /// Translates `key`: primary language, then English, then the key itself.
    pub fn translate(&self, key: &str) -> String {
        if key.is_empty() {
            return String::new();
        }
        if let Some(text) = self.map.get(key) {
            return text.clone();
        }
        if let Some(text) = self.fallback.get(key) {
            return text.clone();
        }
        key.to_string()
    }

    /// Primary translations merged over the English fallback map.
    pub fn translations(&self) -> HashMap<String, String> {
        let mut merged = self.fallback.clone();
        merged.extend(
            self.map
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        merged
    }
}

/// Right-to-left languages supported by the UI.
pub fn is_rtl_language(language: &str) -> bool {
    let base = language
        .trim()
        .split(['_', '-'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(base.as_str(), "ar" | "he" | "fa" | "ur")
}

/// Resolves the requested language (or `Auto` with `system_locale`) to a
/// locale file that exists in `locales_dir`, falling back to `en`.
pub fn resolve_language(
    locales_dir: &Path,
    requested: &str,
    system_locale: Option<&str>,
) -> String {
    resolve_language_prefixed(locales_dir, "", requested, system_locale)
}

/// Same as [`resolve_language`] over `{prefix}{language}.json` files.
pub fn resolve_language_prefixed(
    locales_dir: &Path,
    prefix: &str,
    requested: &str,
    system_locale: Option<&str>,
) -> String {
    let requested = requested.trim();
    let language = if requested.is_empty() || requested.eq_ignore_ascii_case("auto") {
        let locale = system_locale
            .map(|value| value.replace('-', "_"))
            .unwrap_or_default();
        locale.split('_').next().unwrap_or_default().to_string()
    } else {
        requested.replace('-', "_")
    };
    if language.is_empty() {
        return "en".to_string();
    }
    if locale_exists(locales_dir, prefix, &language) {
        return language;
    }
    if let Some(base) = language.split('_').next().filter(|base| !base.is_empty())
        && locale_exists(locales_dir, prefix, base)
    {
        return base.to_string();
    }
    "en".to_string()
}

fn locale_exists(locales_dir: &Path, prefix: &str, language: &str) -> bool {
    locales_dir
        .join(format!("{prefix}{language}.json"))
        .is_file()
}

fn load_locale_file(locales_dir: &Path, prefix: &str, language: &str) -> HashMap<String, String> {
    let path = locales_dir.join(format!("{prefix}{language}.json"));
    let Ok(text) = std::fs::read_to_string(&path) else {
        return HashMap::new();
    };
    let Ok(serde_json::Value::Object(object)) = serde_json::from_str::<serde_json::Value>(&text)
    else {
        return HashMap::new();
    };
    object
        .into_iter()
        .filter_map(|(key, value)| value.as_str().map(|text| (key, text.to_string())))
        .collect()
}
