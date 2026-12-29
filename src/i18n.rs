//! **Internationalization (i18n)** for the emuforge frontend (desktop, mobile, and `emuserver`
//! WebAssembly).
//!
//! - **16 supported locales** covering Latin, Cyrillic, and CJK/Korean scripts:
//!   `en`, `es`, `pt`, `fr`, `de`, `it`, `nl`, `pl`, `ru`, `tr`, `vi`, `da`, `ja`, `zh-CN`,
//!   `zh-TW`, `ko`.
//! - **Automatic detection:** keys off browser `navigator.languages` / `navigator.language` on
//!   web (`emuserver`), OS locale hints (`forge_app::locale::system_locales()`) on desktop and
//!   mobile, or an explicit user override saved in `settings.txt` (`language = <code>`).
//! - **Zero draw-time I/O and zero allocation for static strings:** all 16 JSON catalogs are
//!   embedded at compile time, parsed once into a `OnceLock` lookup table, and return `&'static str`
//!   directly. Missing keys fall back to English, then to the key itself.

use std::collections::HashMap;
use std::sync::OnceLock;
#[cfg(not(test))]
use std::sync::RwLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use serde_json::Value;

/// Every UI language supported by the emuforge frontend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Locale {
    /// English (source language and fallback).
    #[default]
    En = 0,
    /// Spanish (Español).
    Es = 1,
    /// Portuguese (Português).
    Pt = 2,
    /// French (Français).
    Fr = 3,
    /// German (Deutsch).
    De = 4,
    /// Italian (Italiano).
    It = 5,
    /// Dutch (Nederlands).
    Nl = 6,
    /// Polish (Polski).
    Pl = 7,
    /// Russian (Русский).
    Ru = 8,
    /// Turkish (Türkçe).
    Tr = 9,
    /// Vietnamese (Tiếng Việt).
    Vi = 10,
    /// Danish (Dansk).
    Da = 11,
    /// Japanese (日本語).
    Ja = 12,
    /// Chinese, Simplified (简体中文).
    ZhCn = 13,
    /// Chinese, Traditional (繁體中文).
    ZhTw = 14,
    /// Korean (한국어).
    Ko = 15,
}

impl Locale {
    /// Number of supported locales.
    pub const COUNT: usize = 16;

    /// All supported locales in display order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::En,
        Self::Es,
        Self::Pt,
        Self::Fr,
        Self::De,
        Self::It,
        Self::Nl,
        Self::Pl,
        Self::Ru,
        Self::Tr,
        Self::Vi,
        Self::Da,
        Self::Ja,
        Self::ZhCn,
        Self::ZhTw,
        Self::Ko,
    ];

    /// Canonical BCP-47 tag stored in `settings.txt` and JSON filenames.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
            Self::Pt => "pt",
            Self::Fr => "fr",
            Self::De => "de",
            Self::It => "it",
            Self::Nl => "nl",
            Self::Pl => "pl",
            Self::Ru => "ru",
            Self::Tr => "tr",
            Self::Vi => "vi",
            Self::Da => "da",
            Self::Ja => "ja",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::Ko => "ko",
        }
    }

    /// Native language name shown in the Language selector so players can always recognize their own.
    #[must_use]
    pub const fn autonym(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Es => "Español",
            Self::Pt => "Português",
            Self::Fr => "Français",
            Self::De => "Deutsch",
            Self::It => "Italiano",
            Self::Nl => "Nederlands",
            Self::Pl => "Polski",
            Self::Ru => "Русский",
            Self::Tr => "Türkçe",
            Self::Vi => "Tiếng Việt",
            Self::Da => "Dansk",
            Self::Ja => "日本語",
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::Ko => "한국어",
        }
    }

    /// Two-letter metadata language key matching REG-Vault's stored `titles` / `descriptions` maps.
    #[must_use]
    pub const fn meta_code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
            Self::Pt => "pt",
            Self::Fr => "fr",
            Self::De => "de",
            Self::It => "it",
            Self::Nl => "nl",
            Self::Pl => "pl",
            Self::Ru => "ru",
            Self::Tr => "tr",
            Self::Vi => "vi",
            Self::Da => "da",
            Self::Ja => "ja",
            Self::ZhCn | Self::ZhTw => "zh",
            Self::Ko => "ko",
        }
    }

    /// Resolves a single BCP-47 or POSIX language tag to a supported [`Locale`].
    ///
    /// Handles regional and script subtags: e.g. `es-MX` -> `Es`, `pt-BR` -> `Pt`, and splits
    /// Chinese by script/region (`zh-Hant`, `zh-TW`, `zh-HK`, `zh-MO` -> `ZhTw`; any other `zh*`
    /// -> `ZhCn`).
    #[must_use]
    pub fn resolve(tag: &str) -> Option<Self> {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            return None;
        }
        let cleaned = trimmed.split(['.', '@']).next().unwrap_or(trimmed).trim();
        let parts: Vec<String> = cleaned
            .split(['-', '_'])
            .filter(|p| !p.is_empty())
            .map(|p| p.to_ascii_lowercase())
            .collect();
        let primary = parts.first()?.as_str();
        match primary {
            "en" => Some(Self::En),
            "es" => Some(Self::Es),
            "pt" => Some(Self::Pt),
            "fr" => Some(Self::Fr),
            "de" => Some(Self::De),
            "it" => Some(Self::It),
            "nl" => Some(Self::Nl),
            "pl" => Some(Self::Pl),
            "ru" => Some(Self::Ru),
            "tr" => Some(Self::Tr),
            "vi" => Some(Self::Vi),
            "da" => Some(Self::Da),
            "ja" => Some(Self::Ja),
            "ko" => Some(Self::Ko),
            "zh" => {
                let is_trad =
                    parts[1..].iter().any(|p| matches!(p.as_str(), "hant" | "tw" | "hk" | "mo"));
                Some(if is_trad { Self::ZhTw } else { Self::ZhCn })
            }
            _ => None,
        }
    }

    /// Resolves an ordered preference list of BCP-47 tags, falling back to [`Locale::En`].
    #[must_use]
    pub fn resolve_list<S: AsRef<str>>(tags: &[S]) -> Self {
        for tag in tags {
            if let Some(loc) = Self::resolve(tag.as_ref()) {
                return loc;
            }
        }
        Self::En
    }

    const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Es,
            2 => Self::Pt,
            3 => Self::Fr,
            4 => Self::De,
            5 => Self::It,
            6 => Self::Nl,
            7 => Self::Pl,
            8 => Self::Ru,
            9 => Self::Tr,
            10 => Self::Vi,
            11 => Self::Da,
            12 => Self::Ja,
            13 => Self::ZhCn,
            14 => Self::ZhTw,
            15 => Self::Ko,
            _ => Self::En,
        }
    }
}

static ACTIVE: AtomicU8 = AtomicU8::new(0);
static GENERATION: AtomicU64 = AtomicU64::new(1);
#[cfg(not(test))]
static HOST_HINT: OnceLock<RwLock<Option<String>>> = OnceLock::new();
static CATALOG: OnceLock<[HashMap<String, String>; Locale::COUNT]> = OnceLock::new();

#[cfg(test)]
thread_local! {
    static TEST_ACTIVE: std::cell::Cell<Option<Locale>> = const { std::cell::Cell::new(None) };
    static TEST_HOST_HINT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[cfg(not(test))]
fn host_hint_lock() -> &'static RwLock<Option<String>> {
    HOST_HINT.get_or_init(|| RwLock::new(None))
}

fn raw_json(locale: Locale) -> &'static str {
    match locale {
        Locale::En => include_str!("../assets/i18n/en.json"),
        Locale::Es => include_str!("../assets/i18n/es.json"),
        Locale::Pt => include_str!("../assets/i18n/pt.json"),
        Locale::Fr => include_str!("../assets/i18n/fr.json"),
        Locale::De => include_str!("../assets/i18n/de.json"),
        Locale::It => include_str!("../assets/i18n/it.json"),
        Locale::Nl => include_str!("../assets/i18n/nl.json"),
        Locale::Pl => include_str!("../assets/i18n/pl.json"),
        Locale::Ru => include_str!("../assets/i18n/ru.json"),
        Locale::Tr => include_str!("../assets/i18n/tr.json"),
        Locale::Vi => include_str!("../assets/i18n/vi.json"),
        Locale::Da => include_str!("../assets/i18n/da.json"),
        Locale::Ja => include_str!("../assets/i18n/ja.json"),
        Locale::ZhCn => include_str!("../assets/i18n/zh-CN.json"),
        Locale::ZhTw => include_str!("../assets/i18n/zh-TW.json"),
        Locale::Ko => include_str!("../assets/i18n/ko.json"),
    }
}

fn flatten_json(prefix: &str, value: &Value, out: &mut HashMap<String, String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let next = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten_json(&next, v, out);
            }
        }
        Value::String(s) if !prefix.is_empty() => {
            out.insert(prefix.to_owned(), s.clone());
        }
        _ => {}
    }
}

fn load_table(locale: Locale) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(val) = serde_json::from_str::<Value>(raw_json(locale)) {
        flatten_json("", &val, &mut map);
    }
    map
}

fn catalog() -> &'static [HashMap<String, String>; Locale::COUNT] {
    CATALOG.get_or_init(|| std::array::from_fn(|idx| load_table(Locale::from_u8(idx as u8))))
}

/// Returns the currently active UI [`Locale`] (lock-free, zero allocation).
#[must_use]
pub fn current() -> Locale {
    #[cfg(test)]
    if let Some(loc) = TEST_ACTIVE.with(std::cell::Cell::get) {
        return loc;
    }
    Locale::from_u8(ACTIVE.load(Ordering::Acquire))
}

/// Monotonic counter incremented whenever the active locale changes.
#[must_use]
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Sets the active UI locale directly.
pub fn set_locale(locale: Locale) {
    #[cfg(test)]
    {
        TEST_ACTIVE.with(|cell| cell.set(Some(locale)));
        GENERATION.fetch_add(1, Ordering::AcqRel);
    }
    #[cfg(not(test))]
    {
        let prev = ACTIVE.swap(locale as u8, Ordering::AcqRel);
        if prev != locale as u8 {
            GENERATION.fetch_add(1, Ordering::AcqRel);
        }
    }
}

/// Stores a host-provided locale hint (e.g. comma-separated `navigator.languages` from `emuserver`
/// web, or an explicit `set_locale` hint from `emuforge --agent`).
pub fn set_host_hint(tag: Option<&str>) {
    let cleaned = tag.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    #[cfg(test)]
    {
        TEST_HOST_HINT.with(|cell| *cell.borrow_mut() = cleaned);
    }
    #[cfg(not(test))]
    {
        let mut guard = host_hint_lock().write().unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = cleaned;
    }
}

/// Resolves the best locale from the host hint (browser/agent) or OS locale hints.
#[must_use]
pub fn system_resolved() -> Locale {
    #[cfg(test)]
    let hint = TEST_HOST_HINT.with(|cell| cell.borrow().clone());
    #[cfg(not(test))]
    let hint = host_hint_lock().read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if let Some(raw) = hint {
        let tags: Vec<&str> =
            raw.split([',', ':']).map(str::trim).filter(|s| !s.is_empty()).collect();
        if let Some(loc) = tags.iter().find_map(|tag| Locale::resolve(tag)) {
            return loc;
        }
    }
    #[cfg(test)]
    {
        Locale::En
    }
    #[cfg(not(test))]
    {
        let os_tags = forge_app::locale::system_locales();
        Locale::resolve_list(&os_tags)
    }
}

/// Applies a user language setting (`None` or `"auto"` follows host/OS hints; otherwise uses the
/// explicit locale) and returns the active [`Locale`].
pub fn apply(setting: Option<&str>) -> Locale {
    let chosen = setting
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
        .and_then(Locale::resolve)
        .unwrap_or_else(system_resolved);
    set_locale(chosen);
    chosen
}

/// Looks up a static dotted translation key in the active locale, falling back to English and then
/// to `key` itself. Allocation-free.
#[must_use]
pub fn t(key: &'static str) -> &'static str {
    let tables = catalog();
    let idx = current() as usize;
    if let Some(hit) = tables[idx].get(key) {
        return hit.as_str();
    }
    if idx != Locale::En as usize
        && let Some(hit) = tables[Locale::En as usize].get(key)
    {
        return hit.as_str();
    }
    key
}

/// Looks up a dynamically constructed dotted translation key, falling back to `fallback`.
#[must_use]
pub fn t_or<'a>(key: &str, fallback: &'a str) -> &'a str {
    let tables = catalog();
    let idx = current() as usize;
    if let Some(hit) = tables[idx].get(key) {
        return hit.as_str();
    }
    if idx != Locale::En as usize
        && let Some(hit) = tables[Locale::En as usize].get(key)
    {
        return hit.as_str();
    }
    fallback
}

/// Translates `key` and substitutes `{name}` placeholders from `vars`.
#[must_use]
pub fn tf(key: &'static str, vars: &[(&str, &str)]) -> String {
    interpolate(t(key), vars)
}

/// Substitutes `{name}` placeholders in `template` using `vars`, leaving unknown placeholders
/// intact (matching Selkies' `i18n.ts` behavior).
#[must_use]
pub fn interpolate(template: &str, vars: &[(&str, &str)]) -> String {
    if vars.is_empty() || !template.contains('{') {
        return template.to_owned();
    }
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(close) = after.find('}') {
            let name = &after[..close];
            if let Some((_, val)) = vars.iter().find(|(k, _)| *k == name) {
                out.push_str(val);
            } else {
                out.push('{');
                out.push_str(name);
                out.push('}');
            }
            rest = &after[close + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn extract_placeholders(s: &str) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        let mut rest = s;
        while let Some(open) = rest.find('{') {
            let after = &rest[open + 1..];
            if let Some(close) = after.find('}') {
                let name = &after[..close];
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    set.insert(name.to_owned());
                }
                rest = &after[close + 1..];
            } else {
                break;
            }
        }
        set
    }

    #[test]
    fn resolves_bcp47_and_chinese_variants() {
        assert_eq!(Locale::resolve("en-US"), Some(Locale::En));
        assert_eq!(Locale::resolve("es_MX.UTF-8"), Some(Locale::Es));
        assert_eq!(Locale::resolve("pt-BR"), Some(Locale::Pt));
        assert_eq!(Locale::resolve("fr-CA"), Some(Locale::Fr));
        assert_eq!(Locale::resolve("de-AT"), Some(Locale::De));
        assert_eq!(Locale::resolve("zh"), Some(Locale::ZhCn));
        assert_eq!(Locale::resolve("zh-CN"), Some(Locale::ZhCn));
        assert_eq!(Locale::resolve("zh-Hans-SG"), Some(Locale::ZhCn));
        assert_eq!(Locale::resolve("zh-TW"), Some(Locale::ZhTw));
        assert_eq!(Locale::resolve("zh-HK"), Some(Locale::ZhTw));
        assert_eq!(Locale::resolve("zh-MO"), Some(Locale::ZhTw));
        assert_eq!(Locale::resolve("zh-Hant"), Some(Locale::ZhTw));
        assert_eq!(Locale::resolve("zh-Hant-US"), Some(Locale::ZhTw));
        assert_eq!(Locale::resolve("ja-JP"), Some(Locale::Ja));
        assert_eq!(Locale::resolve("ko-KR"), Some(Locale::Ko));
        assert_eq!(Locale::resolve("sv-SE"), None);
        assert_eq!(Locale::resolve_list(&["sv-SE", "es-AR", "en-US"]), Locale::Es);
        assert_eq!(Locale::resolve_list(&["sv-SE", "nb-NO"]), Locale::En);
    }

    #[test]
    fn interpolates_named_placeholders() {
        assert_eq!(
            interpolate("Found {count} games in {name}", &[("count", "42"), ("name", "SNES")]),
            "Found 42 games in SNES"
        );
        assert_eq!(interpolate("Keep {unknown}", &[("count", "1")]), "Keep {unknown}");
    }

    #[test]
    fn all_locales_have_exact_key_parity_with_en() {
        let tables = catalog();
        let en = &tables[Locale::En as usize];
        assert!(!en.is_empty(), "English catalog must not be empty");
        let en_keys: BTreeSet<&str> = en.keys().map(String::as_str).collect();

        for &loc in &Locale::ALL {
            let table = &tables[loc as usize];
            let keys: BTreeSet<&str> = table.keys().map(String::as_str).collect();
            let missing: Vec<&str> = en_keys.difference(&keys).copied().collect();
            let extra: Vec<&str> = keys.difference(&en_keys).copied().collect();
            assert!(
                missing.is_empty(),
                "Locale {} is missing {} keys from en.json: {:?}",
                loc.code(),
                missing.len(),
                &missing[..missing.len().min(20)]
            );
            assert!(
                extra.is_empty(),
                "Locale {} has {} extra keys not in en.json: {:?}",
                loc.code(),
                extra.len(),
                &extra[..extra.len().min(20)]
            );
            for (k, v) in table {
                let en_v = &en[k];
                if !en_v.is_empty() {
                    assert!(
                        !v.trim().is_empty(),
                        "Locale {} has empty translation for key '{k}'",
                        loc.code()
                    );
                }
            }
        }
    }

    #[test]
    fn all_locales_preserve_placeholders() {
        let tables = catalog();
        let en = &tables[Locale::En as usize];
        for &loc in &Locale::ALL {
            if loc == Locale::En {
                continue;
            }
            let table = &tables[loc as usize];
            for (k, en_val) in en {
                let expected = extract_placeholders(en_val);
                let got = extract_placeholders(&table[k]);
                assert_eq!(
                    got,
                    expected,
                    "Placeholder mismatch in locale {} for key '{k}': en={en_val:?}, got={:?}",
                    loc.code(),
                    table[k]
                );
            }
        }
    }

    #[test]
    fn all_non_cjk_catalog_glyphs_are_covered_by_bundled_fonts() {
        let text = crate::draw::Text::new();
        let tables = catalog();
        for &loc in &Locale::ALL {
            // CJK/Korean glyphs are checked by `all_cjk_glyphs_are_covered_when_subset_present`.
            if matches!(loc, Locale::Ja | Locale::ZhCn | Locale::ZhTw | Locale::Ko) {
                continue;
            }
            for (k, v) in &tables[loc as usize] {
                for ch in v.chars() {
                    if ch.is_control() || ch.is_whitespace() {
                        continue;
                    }
                    assert!(
                        text.has_glyph(ch, crate::draw::Face::Regular),
                        "Missing glyph U+{:04X} ({ch:?}) in bundled fonts for locale {} key '{k}'",
                        ch as u32,
                        loc.code()
                    );
                }
            }
        }
    }

    #[cfg(has_cjk_subset_font)]
    #[test]
    fn all_cjk_glyphs_are_covered_by_bundled_subset_font() {
        let text = crate::draw::Text::new();
        let tables = catalog();
        for &loc in &[Locale::Ja, Locale::ZhCn, Locale::ZhTw, Locale::Ko] {
            for ch in loc.autonym().chars() {
                assert!(
                    text.has_glyph(ch, crate::draw::Face::Regular),
                    "Missing autonym glyph U+{:04X} ({ch:?}) for locale {} - run tools/subset_cjk.py",
                    ch as u32,
                    loc.code()
                );
            }
            for (k, v) in &tables[loc as usize] {
                for ch in v.chars() {
                    if ch.is_control() || ch.is_whitespace() {
                        continue;
                    }
                    assert!(
                        text.has_glyph(ch, crate::draw::Face::Regular),
                        "Missing CJK glyph U+{:04X} ({ch:?}) for locale {} key '{k}' - run tools/subset_cjk.py",
                        ch as u32,
                        loc.code()
                    );
                }
            }
        }
    }
}
