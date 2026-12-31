//! Complete 25-tab, 6-category navigation metadata with 100% parity
//! against `src/components/Navigation.tsx`.
//!
//! Intentionally depends only on `std` and `crate::i18n` (no `egui`/`eframe`).

use crate::i18n::{self, Lang};

/// All 25 application views, matching `TabType` in `src/types.ts` and `NAV_ITEMS` in `Navigation.tsx`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabId {
    #[default]
    Dashboard,
    ScriptRunner,
    AudioManager,
    Governor,
    GamingLatency,
    SmartRam,
    NetworkShield,
    HardwareHealth,
    Optimization,
    PackageManager,
    AppUninstaller,
    Presets,
    SystemCleaner,
    StorageUtilities,
    Startup,
    Scheduler,
    Autoruns,
    DnsContext,
    DriverBackup,
    Diagnostics,
    Odt,
    Activation,
    RestorePoints,
    StateEngine,
    Settings,
}

impl TabId {
    /// All 25 tabs in the canonical order of `NAV_ITEMS`.
    pub const ALL: [TabId; 25] = [
        TabId::Dashboard,
        TabId::ScriptRunner,
        TabId::AudioManager,
        TabId::Governor,
        TabId::GamingLatency,
        TabId::SmartRam,
        TabId::NetworkShield,
        TabId::HardwareHealth,
        TabId::Optimization,
        TabId::PackageManager,
        TabId::AppUninstaller,
        TabId::Presets,
        TabId::SystemCleaner,
        TabId::StorageUtilities,
        TabId::Startup,
        TabId::Scheduler,
        TabId::Autoruns,
        TabId::DnsContext,
        TabId::DriverBackup,
        TabId::Diagnostics,
        TabId::Odt,
        TabId::Activation,
        TabId::RestorePoints,
        TabId::StateEngine,
        TabId::Settings,
    ];

    /// Exact snake_case identifier matching the React app's `TabType`.
    pub const fn as_str(self) -> &'static str {
        match self {
            TabId::Dashboard => "dashboard",
            TabId::ScriptRunner => "script_runner",
            TabId::AudioManager => "audio_manager",
            TabId::Governor => "governor",
            TabId::GamingLatency => "gaming_latency",
            TabId::SmartRam => "smart_ram",
            TabId::NetworkShield => "network_shield",
            TabId::HardwareHealth => "hardware_health",
            TabId::Optimization => "optimization",
            TabId::PackageManager => "package_manager",
            TabId::AppUninstaller => "app_uninstaller",
            TabId::Presets => "presets",
            TabId::SystemCleaner => "system_cleaner",
            TabId::StorageUtilities => "storage_utilities",
            TabId::Startup => "startup",
            TabId::Scheduler => "scheduler",
            TabId::Autoruns => "autoruns",
            TabId::DnsContext => "dns_context",
            TabId::DriverBackup => "driver_backup",
            TabId::Diagnostics => "diagnostics",
            TabId::Odt => "odt",
            TabId::Activation => "activation",
            TabId::RestorePoints => "restore_points",
            TabId::StateEngine => "state_engine",
            TabId::Settings => "settings",
        }
    }

    /// Parse a snake_case `TabType` identifier into a `TabId`.
    pub fn from_id_str(id: &str) -> Option<Self> {
        NAV_ITEMS.iter().find(|item| item.id.as_str() == id).map(|item| item.id)
    }

    /// Static navigation metadata for this tab.
    pub fn meta(self) -> &'static NavItemMeta {
        item_meta(self)
    }

    /// Localized short label (sidebar title).
    pub fn label(self, lang: Lang) -> &'static str {
        i18n::t(lang, self.meta().label_key)
    }

    /// Localized full subtitle (page header).
    pub fn subtitle(self, lang: Lang) -> &'static str {
        i18n::t(lang, self.meta().subtitle_key)
    }

    /// Liquid Glass accent tint `[r, g, b]` for this tab.
    pub fn accent_rgb(self) -> [u8; 3] {
        self.meta().accent_rgb
    }

    /// Parent sidebar category.
    pub fn category(self) -> NavCategoryId {
        self.meta().category
    }
}

/// All 6 navigation categories, matching `NAV_CATEGORIES` in `src/components/Navigation.tsx`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavCategoryId {
    CoreMonitoring,
    Performance,
    StorageCleaner,
    SystemSoftware,
    SecurityNetwork,
    ToolsSettings,
}

impl NavCategoryId {
    /// All 6 categories in canonical display order.
    pub const ALL: [NavCategoryId; 6] = [
        NavCategoryId::CoreMonitoring,
        NavCategoryId::Performance,
        NavCategoryId::StorageCleaner,
        NavCategoryId::SystemSoftware,
        NavCategoryId::SecurityNetwork,
        NavCategoryId::ToolsSettings,
    ];

    /// Exact snake_case identifier matching `Navigation.tsx`.
    pub const fn as_str(self) -> &'static str {
        match self {
            NavCategoryId::CoreMonitoring => "core_monitoring",
            NavCategoryId::Performance => "performance",
            NavCategoryId::StorageCleaner => "storage_cleaner",
            NavCategoryId::SystemSoftware => "system_software",
            NavCategoryId::SecurityNetwork => "security_network",
            NavCategoryId::ToolsSettings => "tools_settings",
        }
    }

    /// Static metadata for this category.
    pub fn meta(self) -> &'static NavCategoryMeta {
        category_meta(self)
    }

    /// Localized category header label.
    pub fn label(self, lang: Lang) -> &'static str {
        i18n::t(lang, self.meta().label_key)
    }
}

/// Metadata describing a sidebar navigation category.
#[derive(Clone, Copy, Debug)]
pub struct NavCategoryMeta {
    pub id: NavCategoryId,
    pub label_key: &'static str,
    pub accent_rgb: [u8; 3],
    pub item_ids: &'static [TabId],
}

/// Metadata describing a single navigation tab.
#[derive(Clone, Copy, Debug)]
pub struct NavItemMeta {
    pub id: TabId,
    pub category: NavCategoryId,
    pub label_key: &'static str,
    pub subtitle_key: &'static str,
    pub icon_name: &'static str,
    pub accent_rgb: [u8; 3],
    pub search_keywords: &'static str,
    pub requires_admin_hint: bool,
}

/// Canonical 25 navigation items in exact `src/components/Navigation.tsx` order.
pub static NAV_ITEMS: &[NavItemMeta] = &[
    NavItemMeta {
        id: TabId::Dashboard,
        category: NavCategoryId::CoreMonitoring,
        label_key: "nav.items.dashboard",
        subtitle_key: "header.tab_titles.dashboard",
        icon_name: "layout_dashboard",
        accent_rgb: [56, 189, 248], // Sky Cyan
        search_keywords: "overview home status cpu ram gpu disk monitor metrics дашборд обзор система статус",
        requires_admin_hint: false,
    },
    NavItemMeta {
        id: TabId::ScriptRunner,
        category: NavCategoryId::SystemSoftware,
        label_key: "nav.items.script_runner",
        subtitle_key: "header.tab_titles.script_runner",
        icon_name: "terminal",
        accent_rgb: [129, 140, 248], // Indigo Glow
        search_keywords: "powershell ps1 batch cmd script terminal run library скрипты терминал запуск библиотека",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::AudioManager,
        category: NavCategoryId::Performance,
        label_key: "nav.items.audio_manager",
        subtitle_key: "header.tab_titles.audio_manager",
        icon_name: "volume_2",
        accent_rgb: [192, 132, 252], // Orchid Violet
        search_keywords: "sound volume mixer speaker microphone routing device звук аудио громкость микрофон наушники",
        requires_admin_hint: false,
    },
    NavItemMeta {
        id: TabId::Governor,
        category: NavCategoryId::Performance,
        label_key: "nav.items.governor",
        subtitle_key: "header.tab_titles.governor",
        icon_name: "cpu",
        accent_rgb: [167, 139, 250], // Soft Violet
        search_keywords: "proflow cpu affinity priority process throttle governor ядра приоритет процессы диспетчер",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::GamingLatency,
        category: NavCategoryId::Performance,
        label_key: "nav.items.gaming_latency",
        subtitle_key: "header.tab_titles.gaming_latency",
        icon_name: "zap",
        accent_rgb: [52, 211, 153], // Emerald Surge
        search_keywords: "game gaming fps dpc isr timer resolution latency input lag игры задержки фпс таймер",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::SmartRam,
        category: NavCategoryId::Performance,
        label_key: "nav.items.smart_ram",
        subtitle_key: "header.tab_titles.smart_ram",
        icon_name: "layers",
        accent_rgb: [16, 185, 129], // Mint Emerald
        search_keywords: "memory ram purge standby working set cache cleaner память озу очистка кэш",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::NetworkShield,
        category: NavCategoryId::SecurityNetwork,
        label_key: "nav.items.network_shield",
        subtitle_key: "header.tab_titles.network_shield",
        icon_name: "shield_check",
        accent_rgb: [244, 63, 94], // Shield Rose
        search_keywords: "firewall network traffic connections block tcp udp ports сеть файрвол брандмауэр трафик порты",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::HardwareHealth,
        category: NavCategoryId::CoreMonitoring,
        label_key: "nav.items.hardware_health",
        subtitle_key: "header.tab_titles.hardware_health",
        icon_name: "thermometer",
        accent_rgb: [34, 211, 238], // Luminous Cyan
        search_keywords: "smart nvme ssd hdd disk temperature battery power wear crystaldisk диск здоровье температура батарея питание",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::Optimization,
        category: NavCategoryId::Performance,
        label_key: "nav.items.optimization",
        subtitle_key: "header.tab_titles.optimization",
        icon_name: "sliders",
        accent_rgb: [139, 92, 246], // Electric Violet
        search_keywords: "tweak debloat telemetry services registry privacy optimize твики оптимизация телеметрия службы реестр",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::PackageManager,
        category: NavCategoryId::SystemSoftware,
        label_key: "nav.items.package_manager",
        subtitle_key: "header.tab_titles.package_manager",
        icon_name: "package",
        accent_rgb: [99, 102, 241], // Deep Indigo
        search_keywords: "winget uwp appx install update software apps пакеты установка программы обновление",
        requires_admin_hint: false,
    },
    NavItemMeta {
        id: TabId::AppUninstaller,
        category: NavCategoryId::SystemSoftware,
        label_key: "nav.items.app_uninstaller",
        subtitle_key: "header.tab_titles.app_uninstaller",
        icon_name: "trash_2",
        accent_rgb: [244, 114, 182], // Rose-Indigo
        search_keywords: "uninstall remove apps programs leftovers registry удаление деинсталляция программы",
        requires_admin_hint: false,
    },
    NavItemMeta {
        id: TabId::Presets,
        category: NavCategoryId::ToolsSettings,
        label_key: "nav.items.presets",
        subtitle_key: "header.tab_titles.presets",
        icon_name: "sparkles",
        accent_rgb: [147, 197, 253], // Crystal Blue
        search_keywords: "profiles presets gaming minimal balanced creator пресеты профили готовые настройки",
        requires_admin_hint: false,
    },
    NavItemMeta {
        id: TabId::SystemCleaner,
        category: NavCategoryId::StorageCleaner,
        label_key: "nav.items.system_cleaner",
        subtitle_key: "header.tab_titles.system_cleaner",
        icon_name: "eraser",
        accent_rgb: [251, 191, 36], // Warm Amber
        search_keywords: "clean junk temp cache prefetch logs browser recycle очистка мусор временные файлы кэш корзина",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::StorageUtilities,
        category: NavCategoryId::StorageCleaner,
        label_key: "nav.items.storage_utilities",
        subtitle_key: "header.tab_titles.storage_utilities",
        icon_name: "folder_search",
        accent_rgb: [20, 184, 166], // Ocean Teal
        search_keywords: "disk space analyzer duplicates large files ntfs mft tree диски дубликаты крупные файлы анализ места",
        requires_admin_hint: false,
    },
    NavItemMeta {
        id: TabId::Startup,
        category: NavCategoryId::SystemSoftware,
        label_key: "nav.items.startup",
        subtitle_key: "header.tab_titles.startup",
        icon_name: "power",
        accent_rgb: [56, 189, 248], // Bright Sky
        search_keywords: "boot autostart startup apps run registry автозагрузка запуск старт windows",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::Scheduler,
        category: NavCategoryId::SystemSoftware,
        label_key: "nav.items.scheduler",
        subtitle_key: "header.tab_titles.scheduler",
        icon_name: "clock",
        accent_rgb: [103, 232, 249], // Ice Sky
        search_keywords: "task scheduler cron trigger jobs automation планировщик задачи расписание",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::Autoruns,
        category: NavCategoryId::SystemSoftware,
        label_key: "nav.items.autoruns",
        subtitle_key: "header.tab_titles.autoruns",
        icon_name: "shield_alert",
        accent_rgb: [165, 180, 252], // Periwinkle Indigo
        search_keywords: "autoruns deep startup persistence services drivers winlogon инспектор автозапуск службы драйверы",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::DnsContext,
        category: NavCategoryId::SecurityNetwork,
        label_key: "nav.items.dns_context",
        subtitle_key: "header.tab_titles.dns_context",
        icon_name: "globe",
        accent_rgb: [45, 212, 191], // Network Teal-Emerald
        search_keywords: "dns cloudflare google adguard context menu win11 classic днс контекстное меню сеть",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::DriverBackup,
        category: NavCategoryId::SystemSoftware,
        label_key: "nav.items.driver_backup",
        subtitle_key: "header.tab_titles.driver_backup",
        icon_name: "hard_drive",
        accent_rgb: [79, 70, 229], // Royal Indigo
        search_keywords: "driver backup export restore pnputil inf драйверы бэкап резервная копия экспорт",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::Diagnostics,
        category: NavCategoryId::CoreMonitoring,
        label_key: "nav.items.diagnostics",
        subtitle_key: "header.tab_titles.diagnostics",
        icon_name: "activity",
        accent_rgb: [96, 165, 250], // Sapphire Blue
        search_keywords: "diagnostics health sfc dism event log crash errors bsod диагностика проверка журнал ошибки",
        requires_admin_hint: false,
    },
    NavItemMeta {
        id: TabId::Odt,
        category: NavCategoryId::ToolsSettings,
        label_key: "nav.items.odt",
        subtitle_key: "header.tab_titles.odt",
        icon_name: "file_code",
        accent_rgb: [96, 165, 250], // Office Blue
        search_keywords: "office odt xml word excel powerpoint deployment install офис развертывание установка",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::Activation,
        category: NavCategoryId::ToolsSettings,
        label_key: "nav.items.activation",
        subtitle_key: "header.tab_titles.activation",
        icon_name: "key_round",
        accent_rgb: [251, 146, 60], // Key Amber-Gold
        search_keywords: "mas activation license key hwid kms office windows активация ключ лицензия",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::RestorePoints,
        category: NavCategoryId::SecurityNetwork,
        label_key: "nav.items.restore_points",
        subtitle_key: "header.tab_titles.restore_points",
        icon_name: "rotate_ccw",
        accent_rgb: [52, 211, 153], // Safe Emerald
        search_keywords: "restore point checkpoint rollback vss shadow recovery точка восстановления откат",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::StateEngine,
        category: NavCategoryId::CoreMonitoring,
        label_key: "nav.items.state_engine",
        subtitle_key: "header.tab_titles.state_engine",
        icon_name: "history",
        accent_rgb: [59, 130, 246], // Cobalt Pulse
        search_keywords: "state engine undo history snapshot rollback diff состояния история откат снимок",
        requires_admin_hint: true,
    },
    NavItemMeta {
        id: TabId::Settings,
        category: NavCategoryId::ToolsSettings,
        label_key: "nav.items.settings",
        subtitle_key: "header.tab_titles.settings",
        icon_name: "settings",
        accent_rgb: [148, 163, 184], // Liquid Silver-Slate
        search_keywords: "settings preferences theme glass language dry run update настройки тема язык стекло обновления",
        requires_admin_hint: false,
    },
];

/// Canonical 6 navigation categories in exact `src/components/Navigation.tsx` order.
pub static NAV_CATEGORIES: &[NavCategoryMeta] = &[
    NavCategoryMeta {
        id: NavCategoryId::CoreMonitoring,
        label_key: "nav.categories.core_monitoring",
        accent_rgb: [56, 189, 248],
        item_ids: &[
            TabId::Dashboard,
            TabId::HardwareHealth,
            TabId::Diagnostics,
            TabId::StateEngine,
        ],
    },
    NavCategoryMeta {
        id: NavCategoryId::Performance,
        label_key: "nav.categories.performance",
        accent_rgb: [139, 92, 246],
        item_ids: &[
            TabId::Optimization,
            TabId::Governor,
            TabId::GamingLatency,
            TabId::SmartRam,
            TabId::AudioManager,
        ],
    },
    NavCategoryMeta {
        id: NavCategoryId::StorageCleaner,
        label_key: "nav.categories.storage_cleaner",
        accent_rgb: [251, 191, 36],
        item_ids: &[TabId::StorageUtilities, TabId::SystemCleaner],
    },
    NavCategoryMeta {
        id: NavCategoryId::SystemSoftware,
        label_key: "nav.categories.system_software",
        accent_rgb: [99, 102, 241],
        item_ids: &[
            TabId::ScriptRunner,
            TabId::PackageManager,
            TabId::AppUninstaller,
            TabId::Startup,
            TabId::Scheduler,
            TabId::Autoruns,
            TabId::DriverBackup,
        ],
    },
    NavCategoryMeta {
        id: NavCategoryId::SecurityNetwork,
        label_key: "nav.categories.security_network",
        accent_rgb: [244, 63, 94],
        item_ids: &[
            TabId::NetworkShield,
            TabId::DnsContext,
            TabId::RestorePoints,
        ],
    },
    NavCategoryMeta {
        id: NavCategoryId::ToolsSettings,
        label_key: "nav.categories.tools_settings",
        accent_rgb: [148, 163, 184],
        item_ids: &[
            TabId::Presets,
            TabId::Odt,
            TabId::Activation,
            TabId::Settings,
        ],
    },
];

/// Retrieve static metadata for a given `TabId`.
pub fn item_meta(id: TabId) -> &'static NavItemMeta {
    NAV_ITEMS
        .iter()
        .find(|item| item.id == id)
        .unwrap_or(&NAV_ITEMS[0])
}

/// Retrieve static metadata for a given `NavCategoryId`.
pub fn category_meta(category: NavCategoryId) -> &'static NavCategoryMeta {
    NAV_CATEGORIES
        .iter()
        .find(|cat| cat.id == category)
        .unwrap_or(&NAV_CATEGORIES[0])
}

/// Retrieve all tab metadata items belonging to `category`, in category display order.
pub fn category_items(category: NavCategoryId) -> Vec<&'static NavItemMeta> {
    category_meta(category)
        .item_ids
        .iter()
        .map(|&id| item_meta(id))
        .collect()
}

/// Normalize text for case-insensitive Russian + English search (`ё` -> `е`).
fn normalize_search(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars().flat_map(char::to_lowercase) {
        if ch == 'ё' {
            out.push('е');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Return true if all chars of `needle` appear in `haystack` in order,
/// returning a compact bonus score when matched closely.
fn fuzzy_subsequence_score(needle: &str, haystack: &str) -> Option<u32> {
    if needle.is_empty() {
        return Some(0);
    }
    let mut n_chars = needle.chars();
    let mut current = n_chars.next()?;
    let mut first_pos: Option<usize> = None;
    let mut matched = 0usize;

    for (idx, h_ch) in haystack.chars().enumerate() {
        if h_ch == current {
            if first_pos.is_none() {
                first_pos = Some(idx);
            }
            matched += 1;
            match n_chars.next() {
                Some(next) => current = next,
                None => {
                    let span = idx.saturating_sub(first_pos.unwrap_or(0)) + 1;
                    let compactness = (matched * 20).saturating_div(span.max(1)) as u32;
                    return Some(10 + compactness);
                }
            }
        }
    }
    None
}

fn score_token(token: &str, label: &str, other_label: &str, subtitle: &str, id: &str, keywords: &str) -> Option<u32> {
    if label.starts_with(token) {
        return Some(120);
    }
    if label.contains(token) {
        return Some(95);
    }
    if other_label.starts_with(token) {
        return Some(85);
    }
    if other_label.contains(token) {
        return Some(75);
    }
    if id.contains(token) {
        return Some(65);
    }
    if subtitle.contains(token) {
        return Some(55);
    }
    if keywords.contains(token) {
        return Some(45);
    }
    // Fuzzy fallback across label, other-language label, and id (only for tokens >= 2 chars)
    if token.chars().count() >= 2 {
        if let Some(s) = fuzzy_subsequence_score(token, label) {
            return Some(s + 10);
        }
        if let Some(s) = fuzzy_subsequence_score(token, other_label) {
            return Some(s + 5);
        }
        if let Some(s) = fuzzy_subsequence_score(token, id) {
            return Some(s);
        }
    }
    None
}

/// Filter navigation items by Russian or English query with cross-language and fuzzy matching.
///
/// An empty or whitespace-only query returns all 25 items in canonical order.
/// Non-empty queries match every whitespace-separated token and sort by relevance descending.
pub fn filter_items(query: &str, lang: Lang) -> Vec<&'static NavItemMeta> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return NAV_ITEMS.iter().collect();
    }

    let normalized = normalize_search(trimmed);
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    if tokens.is_empty() {
        return NAV_ITEMS.iter().collect();
    }

    let other_lang = lang.toggle();
    let mut scored: Vec<(u32, usize, &'static NavItemMeta)> = Vec::new();

    for (idx, item) in NAV_ITEMS.iter().enumerate() {
        let label = normalize_search(i18n::t(lang, item.label_key));
        let other_label = normalize_search(i18n::t(other_lang, item.label_key));
        let subtitle = normalize_search(i18n::t(lang, item.subtitle_key));
        let id_str = item.id.as_str();
        let keywords = normalize_search(item.search_keywords);

        let mut total_score = 0u32;
        let mut all_matched = true;
        for &tok in &tokens {
            match score_token(tok, &label, &other_label, &subtitle, id_str, &keywords) {
                Some(s) => total_score += s,
                None => {
                    all_matched = false;
                    break;
                }
            }
        }

        if all_matched {
            scored.push((total_score, idx, item));
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, item)| item).collect()
}

/// Clean 6-section Windows 11 Pure Mica navigation structure covering all 25 tabs
/// (`1 + 5 + 3 + 7 + 5 + 4 = 25`, zero orphaned tools).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MicaSection {
    #[default]
    Overview,
    Performance,
    Storage,
    SystemSoftware,
    SecurityNetwork,
    Settings,
}

impl MicaSection {
    /// All 6 top-level Pure Mica navigation sections in sidebar order.
    pub const ALL: [MicaSection; 6] = [
        MicaSection::Overview,
        MicaSection::Performance,
        MicaSection::Storage,
        MicaSection::SystemSoftware,
        MicaSection::SecurityNetwork,
        MicaSection::Settings,
    ];

    /// Localized display label for the sidebar rail.
    pub fn label(self, lang: Lang) -> &'static str {
        section_label(self, lang)
    }

    /// Procedural icon name matching `icons::Icon::from_name`.
    pub fn icon(self) -> &'static str {
        section_icon(self)
    }

    /// All sub-tabs belonging to this section in `SelectorBar` order.
    pub fn tabs(self) -> &'static [TabId] {
        section_tabs(self)
    }
}

const MICA_OVERVIEW_TABS: &[TabId] = &[TabId::Dashboard];
const MICA_PERFORMANCE_TABS: &[TabId] = &[
    TabId::GamingLatency,
    TabId::Optimization,
    TabId::Governor,
    TabId::SmartRam,
    TabId::AudioManager,
];
const MICA_STORAGE_TABS: &[TabId] = &[
    TabId::StorageUtilities,
    TabId::SystemCleaner,
    TabId::HardwareHealth,
];
const MICA_SYSTEM_TABS: &[TabId] = &[
    TabId::ScriptRunner,
    TabId::PackageManager,
    TabId::AppUninstaller,
    TabId::Startup,
    TabId::Scheduler,
    TabId::Autoruns,
    TabId::DriverBackup,
];
const MICA_SECURITY_TABS: &[TabId] = &[
    TabId::NetworkShield,
    TabId::DnsContext,
    TabId::RestorePoints,
    TabId::StateEngine,
    TabId::Diagnostics,
];
const MICA_SETTINGS_TABS: &[TabId] = &[
    TabId::Settings,
    TabId::Presets,
    TabId::Odt,
    TabId::Activation,
];

/// Localized top-level Pure Mica sidebar label.
pub fn section_label(s: MicaSection, lang: Lang) -> &'static str {
    match (s, lang) {
        (MicaSection::Overview, Lang::Ru) => "Обзор",
        (MicaSection::Overview, Lang::En) => "Overview",
        (MicaSection::Performance, Lang::Ru) => "Производительность",
        (MicaSection::Performance, Lang::En) => "Performance",
        (MicaSection::Storage, Lang::Ru) => "Диски и очистка",
        (MicaSection::Storage, Lang::En) => "Storage & Clean",
        (MicaSection::SystemSoftware, Lang::Ru) => "Система и ПО",
        (MicaSection::SystemSoftware, Lang::En) => "System & Apps",
        (MicaSection::SecurityNetwork, Lang::Ru) => "Безопасность и сеть",
        (MicaSection::SecurityNetwork, Lang::En) => "Security & Net",
        (MicaSection::Settings, Lang::Ru) => "Параметры",
        (MicaSection::Settings, Lang::En) => "Settings",
    }
}

/// Procedural icon name for each Pure Mica top-level section.
pub fn section_icon(s: MicaSection) -> &'static str {
    match s {
        MicaSection::Overview => "layout_dashboard",
        MicaSection::Performance => "zap",
        MicaSection::Storage => "hard_drive",
        MicaSection::SystemSoftware => "terminal",
        MicaSection::SecurityNetwork => "shield_check",
        MicaSection::Settings => "settings",
    }
}

/// Sub-tabs shown inside the WinUI 3 `SelectorBar` for each section.
pub fn section_tabs(s: MicaSection) -> &'static [TabId] {
    match s {
        MicaSection::Overview => MICA_OVERVIEW_TABS,
        MicaSection::Performance => MICA_PERFORMANCE_TABS,
        MicaSection::Storage => MICA_STORAGE_TABS,
        MicaSection::SystemSoftware => MICA_SYSTEM_TABS,
        MicaSection::SecurityNetwork => MICA_SECURITY_TABS,
        MicaSection::Settings => MICA_SETTINGS_TABS,
    }
}

/// Maps any of the 25 `TabId` values to its owning `MicaSection`.
pub fn tab_section(tab: TabId) -> MicaSection {
    match tab {
        TabId::Dashboard => MicaSection::Overview,
        TabId::GamingLatency
        | TabId::Optimization
        | TabId::Governor
        | TabId::SmartRam
        | TabId::AudioManager => MicaSection::Performance,
        TabId::StorageUtilities | TabId::SystemCleaner | TabId::HardwareHealth => {
            MicaSection::Storage
        }
        TabId::ScriptRunner
        | TabId::PackageManager
        | TabId::AppUninstaller
        | TabId::Startup
        | TabId::Scheduler
        | TabId::Autoruns
        | TabId::DriverBackup => MicaSection::SystemSoftware,
        TabId::NetworkShield
        | TabId::DnsContext
        | TabId::RestorePoints
        | TabId::StateEngine
        | TabId::Diagnostics => MicaSection::SecurityNetwork,
        TabId::Settings | TabId::Presets | TabId::Odt | TabId::Activation => MicaSection::Settings,
    }
}

/// Concise label for the horizontal WinUI 3 `SelectorBar` so up to 7 tabs fit comfortably at 1280px.
pub fn tab_short_label(tab: TabId, lang: Lang) -> &'static str {
    match (tab, lang) {
        (TabId::Dashboard, Lang::Ru) => "Обзор",
        (TabId::Dashboard, Lang::En) => "Overview",
        (TabId::GamingLatency, Lang::Ru) => "Игровые задержки",
        (TabId::GamingLatency, Lang::En) => "Gaming Latency",
        (TabId::Optimization, Lang::Ru) => "Оптимизация",
        (TabId::Optimization, Lang::En) => "Optimization",
        (TabId::Governor, Lang::Ru) => "Диспетчер",
        (TabId::Governor, Lang::En) => "Governor",
        (TabId::SmartRam, Lang::Ru) => "Память",
        (TabId::SmartRam, Lang::En) => "Smart RAM",
        (TabId::AudioManager, Lang::Ru) => "Звук",
        (TabId::AudioManager, Lang::En) => "Audio",
        (TabId::StorageUtilities, Lang::Ru) => "Диски",
        (TabId::StorageUtilities, Lang::En) => "Storage",
        (TabId::SystemCleaner, Lang::Ru) => "Очистка",
        (TabId::SystemCleaner, Lang::En) => "Cleaner",
        (TabId::HardwareHealth, Lang::Ru) => "SSD и питание",
        (TabId::HardwareHealth, Lang::En) => "SSD & Power",
        (TabId::ScriptRunner, Lang::Ru) => "Скрипты",
        (TabId::ScriptRunner, Lang::En) => "Scripts",
        (TabId::PackageManager, Lang::Ru) => "Пакеты",
        (TabId::PackageManager, Lang::En) => "Packages",
        (TabId::AppUninstaller, Lang::Ru) => "Программы",
        (TabId::AppUninstaller, Lang::En) => "Uninstaller",
        (TabId::Startup, Lang::Ru) => "Автозагрузка",
        (TabId::Startup, Lang::En) => "Startup",
        (TabId::Scheduler, Lang::Ru) => "Планировщик",
        (TabId::Scheduler, Lang::En) => "Scheduler",
        (TabId::Autoruns, Lang::Ru) => "Autoruns",
        (TabId::Autoruns, Lang::En) => "Autoruns",
        (TabId::DriverBackup, Lang::Ru) => "Драйверы",
        (TabId::DriverBackup, Lang::En) => "Drivers",
        (TabId::NetworkShield, Lang::Ru) => "Сеть",
        (TabId::NetworkShield, Lang::En) => "Firewall",
        (TabId::DnsContext, Lang::Ru) => "DNS и меню",
        (TabId::DnsContext, Lang::En) => "DNS & Menu",
        (TabId::RestorePoints, Lang::Ru) => "Восстановление",
        (TabId::RestorePoints, Lang::En) => "Restore",
        (TabId::StateEngine, Lang::Ru) => "Снимки",
        (TabId::StateEngine, Lang::En) => "Snapshots",
        (TabId::Diagnostics, Lang::Ru) => "Диагностика",
        (TabId::Diagnostics, Lang::En) => "Diagnostics",
        (TabId::Settings, Lang::Ru) => "Параметры",
        (TabId::Settings, Lang::En) => "Settings",
        (TabId::Presets, Lang::Ru) => "Пресеты",
        (TabId::Presets, Lang::En) => "Presets",
        (TabId::Odt, Lang::Ru) => "Office",
        (TabId::Odt, Lang::En) => "Office ODT",
        (TabId::Activation, Lang::Ru) => "Активация",
        (TabId::Activation, Lang::En) => "Activation",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn mica_sections_cover_all_25_tabs_exactly_once() {
        assert_eq!(MicaSection::ALL.len(), 6);
        let expected_counts = [1, 5, 3, 7, 5, 4];
        let mut seen = HashSet::new();
        for (section, &count) in MicaSection::ALL.iter().zip(expected_counts.iter()) {
            let tabs = section_tabs(*section);
            assert_eq!(tabs.len(), count, "unexpected tab count in {:?}", section);
            for &tab in tabs {
                assert!(seen.insert(tab), "duplicate tab {:?} in MicaSection", tab);
                assert_eq!(tab_section(tab), *section, "tab_section mismatch for {:?}", tab);
                for lang in Lang::ALL {
                    assert!(!tab_short_label(tab, lang).trim().is_empty());
                }
            }
            for lang in Lang::ALL {
                assert!(!section_label(*section, lang).trim().is_empty());
            }
            assert!(!section_icon(*section).trim().is_empty());
        }
        assert_eq!(seen.len(), TabId::ALL.len(), "all 25 tabs must be mapped exactly once");
    }

    #[test]
    fn nav_counts_and_category_coverage_match_react_app() {
        assert_eq!(TabId::ALL.len(), 25);
        assert_eq!(NAV_ITEMS.len(), 25);
        assert_eq!(NavCategoryId::ALL.len(), 6);
        assert_eq!(NAV_CATEGORIES.len(), 6);

        let mut seen = HashSet::new();
        for cat in NAV_CATEGORIES {
            assert!(!cat.item_ids.is_empty(), "empty category: {:?}", cat.id);
            for &tab in cat.item_ids {
                assert!(seen.insert(tab), "duplicate tab across categories: {:?}", tab);
                assert_eq!(item_meta(tab).category, cat.id, "category mismatch for {:?}", tab);
            }
        }
        assert_eq!(seen.len(), 25, "every TabId must belong to exactly one category");
    }

    #[test]
    fn all_labels_and_subtitles_resolve_in_both_languages() {
        for item in NAV_ITEMS {
            for lang in Lang::ALL {
                let label = i18n::t(lang, item.label_key);
                let subtitle = i18n::t(lang, item.subtitle_key);
                assert_ne!(label, item.label_key, "unresolved label key {} in {:?}", item.label_key, lang);
                assert_ne!(subtitle, item.subtitle_key, "unresolved subtitle key {} in {:?}", item.subtitle_key, lang);
                assert!(!label.trim().is_empty());
                assert!(!subtitle.trim().is_empty());
            }
            assert!(!item.icon_name.is_empty());
            assert_eq!(TabId::from_id_str(item.id.as_str()), Some(item.id));
        }

        for cat in NAV_CATEGORIES {
            for lang in Lang::ALL {
                let label = i18n::t(lang, cat.label_key);
                assert_ne!(label, cat.label_key, "unresolved category key {} in {:?}", cat.label_key, lang);
            }
        }
    }

    #[test]
    fn filter_supports_russian_english_cross_lang_and_fuzzy() {
        assert_eq!(filter_items("", Lang::Ru).len(), 25);
        assert_eq!(filter_items("   ", Lang::En).len(), 25);

        let ram_ru = filter_items("озу", Lang::Ru);
        assert!(ram_ru.iter().any(|i| i.id == TabId::SmartRam));

        // Cross-language search (English query while UI is Russian)
        let dpc_ru = filter_items("dpc", Lang::Ru);
        assert_eq!(dpc_ru.first().map(|i| i.id), Some(TabId::GamingLatency));

        // Cross-language search (Russian query while UI is English)
        let disk_en = filter_items("диск", Lang::En);
        assert!(disk_en.iter().any(|i| i.id == TabId::StorageUtilities));

        // Fuzzy subsequence match
        let dash = filter_items("dshb", Lang::En);
        assert!(dash.iter().any(|i| i.id == TabId::Dashboard));

        // Multi-token search
        let nvme = filter_items("nvme smart", Lang::Ru);
        assert_eq!(nvme.first().map(|i| i.id), Some(TabId::HardwareHealth));
    }
}
