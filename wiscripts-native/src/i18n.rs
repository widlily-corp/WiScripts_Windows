//! Zero-drift localization backed directly by the shared `src/i18n/locales/*.json` files.
//!
//! This module intentionally depends only on `std` and `serde_json` so it remains
//! UI-framework-agnostic and trivially unit-testable.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

const RU_JSON: &str = include_str!("../../src/i18n/locales/ru.json");
const EN_JSON: &str = include_str!("../../src/i18n/locales/en.json");

static RU_MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
static EN_MAP: OnceLock<HashMap<String, String>> = OnceLock::new();

/// Active interface language. Defaults to Russian (`Lang::Ru`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    Ru,
    En,
}

impl Lang {
    /// All supported languages in display order.
    pub const ALL: [Lang; 2] = [Lang::Ru, Lang::En];

    /// ISO language code (`"ru"` or `"en"`).
    pub const fn code(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
        }
    }

    /// Native display name of the language.
    pub const fn label(self) -> &'static str {
        match self {
            Lang::Ru => "Русский",
            Lang::En => "English",
        }
    }

    /// Compact two-letter badge text.
    pub const fn short_label(self) -> &'static str {
        match self {
            Lang::Ru => "RU",
            Lang::En => "EN",
        }
    }

    /// Switch to the opposite language.
    pub const fn toggle(self) -> Self {
        match self {
            Lang::Ru => Lang::En,
            Lang::En => Lang::Ru,
        }
    }

    /// Parse a language code (case-insensitive, supports locale prefixes like `"ru-RU"`).
    pub fn from_code(code: &str) -> Option<Self> {
        let trimmed = code.trim();
        if trimmed.len() >= 2 && trimmed[..2].eq_ignore_ascii_case("ru") {
            Some(Lang::Ru)
        } else if trimmed.len() >= 2 && trimmed[..2].eq_ignore_ascii_case("en") {
            Some(Lang::En)
        } else {
            None
        }
    }
}

fn flatten_json(value: &Value, prefix: &mut String, out: &mut HashMap<String, String>) {
    match value {
        Value::Object(map) => {
            let base_len = prefix.len();
            for (k, v) in map {
                if base_len > 0 {
                    prefix.push('.');
                }
                prefix.push_str(k);
                flatten_json(v, prefix, out);
                prefix.truncate(base_len);
            }
        }
        Value::Array(items) => {
            let base_len = prefix.len();
            for (idx, v) in items.iter().enumerate() {
                if base_len > 0 {
                    prefix.push('.');
                }
                let _ = std::fmt::Write::write_fmt(prefix, format_args!("{idx}"));
                flatten_json(v, prefix, out);
                prefix.truncate(base_len);
            }
        }
        Value::String(s) => {
            if !prefix.is_empty() {
                out.insert(prefix.clone(), s.clone());
            }
        }
        Value::Number(n) => {
            if !prefix.is_empty() {
                out.insert(prefix.clone(), n.to_string());
            }
        }
        Value::Bool(b) => {
            if !prefix.is_empty() {
                out.insert(prefix.clone(), b.to_string());
            }
        }
        Value::Null => {}
    }
}

fn parse_locale(raw: &str) -> HashMap<String, String> {
    let clean = raw.trim_start_matches('\u{feff}');
    let mut map = HashMap::with_capacity(2048);
    if let Ok(value) = serde_json::from_str::<Value>(clean) {
        let mut prefix = String::with_capacity(96);
        flatten_json(&value, &mut prefix, &mut map);
    }
    map
}

fn locale_map(lang: Lang) -> &'static HashMap<String, String> {
    match lang {
        Lang::Ru => RU_MAP.get_or_init(|| parse_locale(RU_JSON)),
        Lang::En => EN_MAP.get_or_init(|| parse_locale(EN_JSON)),
    }
}

/// Look up a translated string by dot-separated key (e.g. `"nav.items.dashboard"`).
///
/// Lookup order:
/// 1. Native-only UI keys (`native.*`) in `lang`.
/// 2. Embedded locale JSON in `lang`.
/// 3. Fallback locale JSON (`lang.toggle()`).
/// 4. Returns `key` unchanged if missing everywhere (zero allocations).
pub fn t<'a>(lang: Lang, key: &'a str) -> &'a str {
    if let Some(native) = native_str_opt(lang, key) {
        return native;
    }
    if let Some(val) = locale_map(lang).get(key) {
        return val.as_str();
    }
    if let Some(val) = locale_map(lang.toggle()).get(key) {
        return val.as_str();
    }
    key
}

/// Look up a translated string, returning `fallback` if the key does not exist.
pub fn t_or<'a>(lang: Lang, key: &str, fallback: &'a str) -> &'a str {
    if let Some(native) = native_str_opt(lang, key) {
        return native;
    }
    if let Some(val) = locale_map(lang).get(key) {
        return val.as_str();
    }
    if let Some(val) = locale_map(lang.toggle()).get(key) {
        return val.as_str();
    }
    fallback
}

/// Look up a translated string and interpolate `{{var}}` placeholders (i18next format).
pub fn t_fmt(lang: Lang, key: &str, vars: &[(&str, &str)]) -> String {
    let mut out = t(lang, key).to_owned();
    for (name, value) in vars {
        let mut needle = String::with_capacity(name.len() + 4);
        needle.push_str("{{");
        needle.push_str(name);
        needle.push_str("}}");
        if out.contains(&needle) {
            out = out.replace(&needle, value);
        }
    }
    out
}

/// Look up a native-only UI string, returning `key` if unrecognized.
pub fn native_str<'a>(lang: Lang, key: &'a str) -> &'a str {
    native_str_opt(lang, key).unwrap_or(key)
}

/// Returns `true` if `key` exists in the specified locale JSON or native table.
pub fn has_key(lang: Lang, key: &str) -> bool {
    native_str_opt(lang, key).is_some() || locale_map(lang).contains_key(key)
}

/// Number of flattened keys loaded from the shared JSON locale file for `lang`.
pub fn key_count(lang: Lang) -> usize {
    locale_map(lang).len()
}

/// All native-only key names for parity testing and diagnostics.
#[cfg(test)]
const NATIVE_KEYS: &[&str] = &[
    "native.search_placeholder",
    "native.search_empty",
    "native.theme_dark",
    "native.theme_light",
    "native.theme_system",
    "native.theme_toggle",
    "native.language",
    "native.lang_toggle",
    "native.admin_required",
    "native.admin_badge",
    "native.admin_elevated",
    "native.admin_standard",
    "native.admin_banner_title",
    "native.admin_banner_desc",
    "native.requires_admin_short",
    "native.fps",
    "native.ram_usage",
    "native.cpu_usage",
    "native.gpu_backend",
    "native.glass_intensity",
    "native.glass_opacity",
    "native.glass_blur",
    "native.backdrop_mode",
    "native.backdrop_aurora",
    "native.backdrop_mica",
    "native.backdrop_mica_alt",
    "native.backdrop_acrylic",
    "native.backdrop_solid",
    "native.command_palette",
    "native.command_palette_hint",
    "native.command_palette_empty",
    "native.accent_tint",
    "native.animations",
    "native.reduced_motion",
    "native.window_minimize",
    "native.window_maximize",
    "native.window_restore",
    "native.window_close",
    "native.sidebar_collapse",
    "native.sidebar_expand",
    "native.dry_run",
    "native.live_mode",
    "native.reset_defaults",
    "native.refreshing",
    "native.ready",
    "native.error_title",
    "native.no_data",
    "native.open_tab",
    "native.recent_tabs",
    "native.settings_appearance",
    "native.settings_glass",
    "native.settings_performance",
    "native.settings_about",
    "native.settings_native_badge",
    "native.crystaldisk_credit",
];

/// Look up a native Liquid Glass UI string in `lang`.
pub fn native_str_opt(lang: Lang, key: &str) -> Option<&'static str> {
    let pair = match key {
        "native.search_placeholder" => ("Поиск разделов и команд...", "Search tabs & commands..."),
        "native.search_empty" => ("Разделы не найдены", "No matching sections"),
        "native.theme_dark" => ("Тёмная", "Dark"),
        "native.theme_light" => ("Светлая", "Light"),
        "native.theme_system" => ("Системная", "System"),
        "native.theme_toggle" => ("Переключить тему", "Toggle theme"),
        "native.language" => ("Язык интерфейса", "Interface language"),
        "native.lang_toggle" => ("Сменить язык (RU / EN)", "Switch language (RU / EN)"),
        "native.admin_required" => ("Требуются права администратора", "Administrator rights required"),
        "native.admin_badge" => ("Админ", "Admin"),
        "native.admin_elevated" => ("Режим администратора", "Elevated Mode"),
        "native.admin_standard" => ("Стандартный режим", "Standard Mode"),
        "native.admin_banner_title" => (
            "Требуются права администратора",
            "Administrator Elevation Required",
        ),
        "native.admin_banner_desc" => (
            "Некоторые системные операции и SMART-телеметрия недоступны без повышенных привилегий.",
            "Some system modifications and direct SMART telemetry require administrator privileges.",
        ),
        "native.requires_admin_short" => ("Нужны права админа", "Admin required"),
        "native.fps" => ("FPS", "FPS"),
        "native.ram_usage" => ("Память ОЗУ", "RAM Usage"),
        "native.cpu_usage" => ("Нагрузка ЦП", "CPU Usage"),
        "native.gpu_backend" => ("Рендерер GPU", "GPU Backend"),
        "native.glass_intensity" => ("Интенсивность стекла", "Glass Intensity"),
        "native.glass_opacity" => ("Прозрачность панелей", "Panel Opacity"),
        "native.glass_blur" => ("Эффект матовости", "Frosted Depth"),
        "native.backdrop_mode" => ("Фон окна", "Backdrop Mode"),
        "native.backdrop_aurora" => ("Mica Alt", "Mica Alt"),
        "native.backdrop_mica" => ("Mica (Win11)", "Mica (Win11)"),
        "native.backdrop_mica_alt" => ("Mica Alt", "Mica Alt"),
        "native.backdrop_acrylic" => ("Acrylic", "Acrylic"),
        "native.backdrop_solid" => ("Сплошной", "Solid"),
        "native.command_palette" => ("Палитра команд", "Command Palette"),
        "native.command_palette_hint" => ("Ctrl+K — быстрый переход", "Ctrl+K — quick jump"),
        "native.command_palette_empty" => (
            "По запросу ничего не найдено",
            "No commands match your query",
        ),
        "native.accent_tint" => ("Оттенок активного раздела", "Active Tab Accent Tint"),
        "native.animations" => ("Плавные анимации", "Smooth Animations"),
        "native.reduced_motion" => ("Уменьшенное движение", "Reduced Motion"),
        "native.window_minimize" => ("Свернуть", "Minimize"),
        "native.window_maximize" => ("Развернуть", "Maximize"),
        "native.window_restore" => ("Восстановить окно", "Restore"),
        "native.window_close" => ("Закрыть", "Close"),
        "native.sidebar_collapse" => ("Свернуть меню", "Collapse sidebar"),
        "native.sidebar_expand" => ("Развернуть меню", "Expand sidebar"),
        "native.dry_run" => ("Dry-Run", "Dry-Run"),
        "native.live_mode" => ("Применение", "Live"),
        "native.reset_defaults" => ("Сбросить настройки", "Reset defaults"),
        "native.refreshing" => ("Обновление...", "Refreshing..."),
        "native.ready" => ("Готово", "Ready"),
        "native.error_title" => ("Ошибка", "Error"),
        "native.no_data" => ("Нет данных", "No data"),
        "native.open_tab" => ("Открыть раздел", "Open section"),
        "native.recent_tabs" => ("Недавние разделы", "Recent tabs"),
        "native.settings_appearance" => ("Внешний вид", "Appearance"),
        "native.settings_glass" => ("Эффекты Liquid Glass", "Liquid Glass Effects"),
        "native.settings_performance" => ("Производительность рендера", "Render Performance"),
        "native.settings_about" => ("О приложении", "About"),
        "native.settings_native_badge" => (
            "Нативный движок Rust + WGPU (без WebView2)",
            "Native Rust + WGPU engine (zero WebView2)",
        ),
        "native.crystaldisk_credit" => (
            "SMART IOCTL вдохновлён CrystalDiskInfo (Noriyuki Miyazaki / hiyohiyo)",
            "SMART IOCTL inspired by CrystalDiskInfo (Noriyuki Miyazaki / hiyohiyo)",
        ),
        _ => return None,
    };

    Some(match lang {
        Lang::Ru => pair.0,
        Lang::En => pair.1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_locales_load_with_full_parity() {
        let ru = locale_map(Lang::Ru);
        let en = locale_map(Lang::En);

        assert!(ru.len() >= 1700, "unexpected ru key count: {}", ru.len());
        assert_eq!(ru.len(), en.len(), "ru and en key counts must match");

        for key in ru.keys() {
            assert!(en.contains_key(key), "key present in ru.json but missing in en.json: {key}");
        }
        for key in en.keys() {
            assert!(ru.contains_key(key), "key present in en.json but missing in ru.json: {key}");
        }
    }

    #[test]
    fn native_keys_are_non_empty_in_both_languages() {
        for &key in NATIVE_KEYS {
            let ru = native_str_opt(Lang::Ru, key).unwrap_or_else(|| panic!("missing RU native key: {key}"));
            let en = native_str_opt(Lang::En, key).unwrap_or_else(|| panic!("missing EN native key: {key}"));
            assert!(!ru.trim().is_empty(), "empty RU native key: {key}");
            assert!(!en.trim().is_empty(), "empty EN native key: {key}");
            assert_eq!(t(Lang::Ru, key), ru);
            assert_eq!(t(Lang::En, key), en);
        }
    }

    #[test]
    fn lookup_interpolation_and_fallbacks_work() {
        assert_eq!(t(Lang::Ru, "nav.items.dashboard"), "Панель управления");
        assert_eq!(t(Lang::En, "nav.items.dashboard"), "Dashboard");

        assert_eq!(
            t_fmt(Lang::En, "nav.app_version", &[("version", "1.6.1")]),
            "Windows Utility v1.6.1"
        );
        assert_eq!(
            t_fmt(Lang::Ru, "header.stats.cpu", &[("cpu", "24")]),
            "24% ЦП"
        );

        assert_eq!(t(Lang::Ru, "does.not.exist"), "does.not.exist");
        assert_eq!(t_or(Lang::Ru, "does.not.exist", "fallback"), "fallback");
        assert_eq!(Lang::Ru.toggle(), Lang::En);
        assert_eq!(Lang::En.toggle(), Lang::Ru);
        assert_eq!(Lang::from_code("ru-RU"), Some(Lang::Ru));
        assert_eq!(Lang::from_code("en_US"), Some(Lang::En));
        assert_eq!(Lang::from_code("de"), None);
    }
}
