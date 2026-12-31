//! Native Liquid Glass Script Runner view (`script_runner`).
//!
//! Two-pane workspace:
//! - Left: Synced local script library browser with search, category chips, and risk badges.
//! - Right: Monospace editor (PowerShell `.ps1` / Batch `.cmd`), Dry-Run & UAC elevation controls,
//!   active cancellation via `ScriptExecutionRegistry`, and live streaming output console.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{vec2, Align, Layout, ScrollArea, TextEdit, Ui};
use wiscripts_windows_lib::runner::CommandOutput;
use wiscripts_windows_lib::script_runner::sync::{
    get_cached_scripts_library_blocking, read_local_library_script_blocking, ScriptManifestEntry,
    ScriptsLibraryManifest,
};
use wiscripts_windows_lib::script_runner::{
    execute_custom_script_blocking, ScriptExecutionRegistry,
};

use crate::backend::PolledSlot;
use crate::fonts;
use crate::icons::Icon;
use crate::theme::{with_alpha, GlassElevation};
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, glass_badge, glass_button, glass_button_enabled, glass_card, glass_modal_frame,
    glass_pill_toggle, glass_search_input, glass_switch, loading_shimmer, segmented_control,
    BadgeTone, ButtonVariant, CardOptions,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ScriptTypeOption {
    #[default]
    PowerShell,
    Batch,
}

impl ScriptTypeOption {
    fn as_backend_str(self) -> &'static str {
        match self {
            ScriptTypeOption::PowerShell => "ps1",
            ScriptTypeOption::Batch => "cmd",
        }
    }
}

fn localize_script_category(cat: &str, is_ru: bool) -> &str {
    if !is_ru {
        return match cat {
            "maintenance" => "Maintenance",
            "network" => "Network",
            "security" => "Security",
            "performance" => "Performance",
            "diagnostics" => "Diagnostics",
            other => other,
        };
    }
    match cat {
        "maintenance" => "Обслуживание",
        "network" => "Сеть",
        "security" => "Безопасность",
        "performance" => "Производительность",
        "diagnostics" => "Диагностика",
        other => other,
    }
}

fn localize_script_risk(risk: &str, is_ru: bool) -> &str {
    match (risk.to_ascii_lowercase().as_str(), is_ru) {
        ("safe", true) => "Безопасно",
        ("safe", false) => "Safe",
        ("elevated", true) => "Повышенный",
        ("elevated", false) => "Elevated",
        ("critical", true) => "Критический",
        ("critical", false) => "Critical",
        _ => risk,
    }
}

fn localize_script_meta<'a>(entry: &'a ScriptManifestEntry, is_ru: bool) -> (&'a str, &'a str) {
    if !is_ru {
        return (entry.name.as_str(), entry.description.as_str());
    }
    match entry.id.as_str() {
        "maint-clear-wu-cache" => (
            "Очистка кэша обновлений Windows",
            "Останавливает службы обновлений (wuauserv, bits, cryptsvc), очищает SoftwareDistribution/Download и Catroot2, затем запускает службы снова.",
        ),
        "maint-rebuild-icon-cache" => (
            "Пересборка кэша значков и миниатюр",
            "Перезапускает проводник Windows и удаляет повреждённые базы IconCache.db и thumbcache.",
        ),
        "maint-clean-winsxs" => (
            "Очистка хранилища компонентов WinSxS",
            "Выполняет DISM StartComponentCleanup (и опционально ResetBase) для освобождения места от устаревших компонентов Windows.",
        ),
        "net-flush-dns-winsock" => (
            "Сброс DNS и каталога Winsock",
            "Очищает кэш DNS, перерегистрирует клиент DNS, сбрасывает NetBIOS и каталог Winsock.",
        ),
        "net-reset-tcp-ip" => (
            "Сброс стека TCP/IP",
            "Сбрасывает настройки IPv4/IPv6, обновляет аренду DHCP и очищает таблицу ARP.",
        ),
        "net-optimize-tcp-window" => (
            "Оптимизация окна TCP и RSS",
            "Настраивает автонастройку окна приёма TCP, алгоритм перегрузки CUBIC/CTCP и масштабирование RSS.",
        ),
        "sec-harden-smb-netbios" => (
            "Усиление SMB и отключение NetBIOS/LLMNR",
            "Повышает безопасность SMB и отключает устаревшие протоколы широковещания NetBIOS и LLMNR.",
        ),
        "sec-disable-powershell-v2" => (
            "Отключение устаревшего PowerShell 2.0",
            "Отключает небезопасный компонент Windows PowerShell 2.0.",
        ),
        "sec-verify-system-files" => (
            "Проверка целостности системных файлов",
            "Проверяет образ системы и системные файлы Windows (DISM / SFC).",
        ),
        "perf-ultimate-performance" => (
            "Максимальная производительность питания",
            "Активирует скрытую схему электропитания Ultimate Performance.",
        ),
        "perf-disable-core-parking" => (
            "Отключение парковки ядер ЦП (от сети)",
            "Отключает парковку ядер процессора при работе от адаптера питания.",
        ),
        "perf-optimize-ntfs-memory" => (
            "Оптимизация памяти и I/O NTFS",
            "Настраивает кэширование памяти и параметры ввода-вывода файловой системы NTFS.",
        ),
        "diag-export-battery-report" => (
            "Отчёт о состоянии батареи и питания",
            "Экспортирует системный отчёт powercfg об износе аккумулятора и энергопотреблении.",
        ),
        "diag-analyze-bsod-dumps" => (
            "Анализ дампов сбоев BSOD",
            "Собирает сведения о критических сбоях BugCheck и файлах минидампов.",
        ),
        "diag-dump-network-connections" => (
            "Выгрузка сетевых соединений по процессам",
            "Сохраняет таблицу активных подключений TCP/UDP с привязкой к PID и именам процессов.",
        ),
        "diag-deep-network-audit" => (
            "Глубокий аудит сети и интернета",
            "Выполняет расширенную проверку маршрутизации, DNS, адаптеров и доступности узлов.",
        ),
        "diag-network-stability-jitter" => (
            "Тест стабильности, джиттера и потерь",
            "Измеряет задержку, разброс пинга (джиттер) и потерю пакетов.",
        ),
        "net-full-reset-repair" => (
            "Полный сброс и восстановление сети",
            "Комплексный сброс сетевого стека, Winsock, DNS и обновление IP-адресов.",
        ),
        "net-restore-hosts-file" => (
            "Восстановление и очистка файла hosts",
            "Очищает лишние записи и возвращает стандартный системный файл hosts.",
        ),
        "net-disable-quic-http3" => (
            "Отключение QUIC (обход HTTP/3)",
            "Принудительно отключает протокол QUIC/HTTP/3 для устранения проблем с сайтами и прокси.",
        ),
        "net-fix-yandex-access" => (
            "Исправление доступа и DNS для Яндекса",
            "Проверяет и корректирует DNS-маршрутизацию сервисов Яндекса.",
        ),
        "net-setup-lan-sharing" => (
            "Настройка общего доступа в локальной сети",
            "Включает сетевое обнаружение и общий доступ к файлам и папкам по LAN.",
        ),
        "maint-deep-system-recovery" => (
            "Глубокое восстановление компонентов и служб",
            "Комплексное исправление служб и системных компонентов Windows.",
        ),
        "perf-windows-os-tweaks" => (
            "Твики производительности и приватности",
            "Применяет безопасный набор системных настроек для ускорения и снижения фоновой активности.",
        ),
        "perf-power-ac-mode" => (
            "Профиль высокой производительности (от сети)",
            "Переключает питание на профиль максимальной скорости при работе от розетки.",
        ),
        "perf-power-battery-mode" => (
            "Профиль энергосбережения (от батареи)",
            "Снижает энергопотребление и нагрев при автономной работе ноутбука.",
        ),
        "perf-power-autoswitcher-service" => (
            "Автопереключение питания сеть / батарея",
            "Устанавливает задачу автоматического выбора профиля питания при подключении зарядки.",
        ),
        "diag-battery-health-report" => (
            "Подробный анализ износа батареи",
            "Показывает проектную/текущую ёмкость, циклы и процент деградации аккумулятора.",
        ),
        "diag-gpu-telemetry" => (
            "Телеметрия GPU, видеопамяти и драйвера",
            "Собирает данные о видеокарте, объёме VRAM, драйвере и текущем состоянии.",
        ),
        "diag-disk-smart-summary" => (
            "Сводка SMART и физических дисков",
            "Выводит информацию о здоровье накопителей, интерфейсах и параметрах SMART.",
        ),
        "net-flush-dns-renew-ip" => (
            "Очистка DNS, ARP и обновление DHCP",
            "Сбрасывает кэш DNS/ARP и запрашивает свежий IP-адрес у DHCP-сервера.",
        ),
        "net-latency-diagnostics" => (
            "Диагностика пинга, джиттера и MTU",
            "Проверяет задержку и размер MTU до нескольких контрольных узлов.",
        ),
        "net-reset-network-adapters" => (
            "Мягкий перезапуск сетевых адаптеров",
            "Перезапускает адаптеры и применяет базовую оптимизацию параметров TCP.",
        ),
        "maint-clean-windows-update-cache" => (
            "Очистка кэша Windows Update и SoftwareDistribution",
            "Безопасно удаляет загруженные временные пакеты обновлений.",
        ),
        "maint-fast-disk-drilldown-analyzer" => (
            "Быстрый иерархический анализ места на диске",
            "Находит наиболее крупные папки и файлы с пошаговой детализацией.",
        ),
        "maint-safe-browser-cache-cleaner" => (
            "Безопасная очистка кэша браузеров",
            "Удаляет временный кэш веб-браузеров без затрагивания паролей и закладок.",
        ),
        "maint-clean-delivery-optimization" => (
            "Очистка кэша оптимизации доставки",
            "Освобождает место, занятое кэшем P2P-обновлений Delivery Optimization.",
        ),
        "sec-disable-telemetry-tasks" => (
            "Отключение задач телеметрии Windows",
            "Деактивирует фоновые задания планировщика, отвечающие за сбор диагностических данных.",
        ),
        "sec-configure-defender-schedule" => (
            "Расписание и лимит ЦП для Defender",
            "Ограничивает нагрузку Windows Defender на процессор при фоновых проверках.",
        ),
        "perf-clear-ram-standby-list" => (
            "Очистка Standby List и кэша ОЗУ",
            "Освобождает неактивную кэшированную память Standby List.",
        ),
        "perf-optimize-visual-effects" => (
            "Оптимизация визуальных эффектов Windows",
            "Отключает лишние анимации интерфейса ради лучшей отзывчивости.",
        ),
        "sec-toggle-ai-recall-copilot" => (
            "Управление фоновыми функциями Recall и Copilot",
            "Отключает или включает компоненты Windows AI Recall и Copilot.",
        ),
        "sec-disable-modern-telemetry-24h2" => (
            "Отключение телеметрии Windows 24H2",
            "Деактивирует современные задачи диагностической телеметрии в сборках 24H2.",
        ),
        "perf-restore-classic-context-menu" => (
            "Возврат классического контекстного меню",
            "Включает привычное расширенное меню проводника Windows 10/11.",
        ),
        "net-configure-qos-dscp-gaming" => (
            "Настройка игрового QoS DSCP 46",
            "Помечает игровой трафик высоким приоритетом DSCP 46 для снижения задержек.",
        ),
        "net-optimize-nagle-algorithm" => (
            "Оптимизация алгоритма Нейгла и задержки TCP",
            "Включает TCPNoDelay для уменьшения задержки отклика в онлайн-играх.",
        ),
        _ => (entry.name.as_str(), entry.description.as_str()),
    }
}

#[derive(Clone, Debug)]
struct ConsoleLine {
    text: String,
    is_stderr: bool,
}

/// Interactive PowerShell / Batch script runner backed by `wiscripts_windows_lib::script_runner`.
pub struct ScriptRunnerView {
    initialized: bool,
    library_slot: PolledSlot<Option<ScriptsLibraryManifest>>,
    script_load_slot: PolledSlot<(String, String)>,
    exec_slot: PolledSlot<CommandOutput>,
    search_query: String,
    selected_category: Option<String>,
    selected_script_id: Option<String>,
    selected_script_meta: Option<ScriptManifestEntry>,
    editor_text: String,
    script_type: ScriptTypeOption,
    dry_run: bool,
    active_exec_id: Option<String>,
    exec_seq: u64,
    console_lines: Vec<ConsoleLine>,
    seen_event_count: usize,
    last_exit: Option<(i32, String)>,
    pending_exec_elevate: Option<bool>,
}

impl Default for ScriptRunnerView {
    fn default() -> Self {
        Self {
            initialized: false,
            library_slot: PolledSlot::new(),
            script_load_slot: PolledSlot::new(),
            exec_slot: PolledSlot::new(),
            search_query: String::new(),
            selected_category: None,
            selected_script_id: None,
            selected_script_meta: None,
            editor_text: "# Write PowerShell script here...\nGet-ComputerInfo | Select-Object WindowsProductName, OsBuildNumber\n".to_string(),
            script_type: ScriptTypeOption::PowerShell,
            dry_run: true,
            active_exec_id: None,
            exec_seq: 0,
            console_lines: Vec::new(),
            seen_event_count: 0,
            last_exit: None,
            pending_exec_elevate: None,
        }
    }
}

impl ScriptRunnerView {
    fn refresh_library(&mut self) {
        self.library_slot
            .start(|| get_cached_scripts_library_blocking().map_err(|e| e.to_string()));
    }

    fn load_script(&mut self, entry: ScriptManifestEntry) {
        let id = entry.id.clone();
        let is_batch = entry.path.to_ascii_lowercase().ends_with(".bat")
            || entry.path.to_ascii_lowercase().ends_with(".cmd");
        self.script_type = if is_batch {
            ScriptTypeOption::Batch
        } else {
            ScriptTypeOption::PowerShell
        };
        self.selected_script_id = Some(id.clone());
        self.selected_script_meta = Some(entry);
        self.script_load_slot.reset();
        self.script_load_slot.start(move || {
            let content = read_local_library_script_blocking(&id).map_err(|e| e.to_string())?;
            Ok((id, content.trim_start_matches('\u{feff}').to_string()))
        });
    }

    fn start_execution(&mut self, ctx: &mut ViewContext<'_>, elevate: bool) {
        if self.exec_slot.in_flight {
            return;
        }
        let clean = self.editor_text.trim_start_matches('\u{feff}').to_string();
        if clean.trim().is_empty() {
            let is_ru = ctx.is_ru();
            ctx.toast(
                if is_ru { "Пустой скрипт" } else { "Empty script" },
                if is_ru {
                    "Введите команды или выберите скрипт из библиотеки."
                } else {
                    "Enter commands or pick a script from the library."
                },
                BadgeTone::Warning,
            );
            return;
        }

        self.exec_seq = self.exec_seq.wrapping_add(1);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let exec_id = format!("native_{ts}_{}", self.exec_seq);
        self.active_exec_id = Some(exec_id.clone());
        self.last_exit = None;
        self.console_lines.clear();
        self.seen_event_count = ctx.recent_events.len();

        let app_handle = ctx.event_handle();
        let stype = self.script_type.as_backend_str().to_string();
        let dry_run = self.dry_run;
        self.exec_slot.start(move || {
            execute_custom_script_blocking(
                app_handle,
                clean,
                stype,
                Some(dry_run),
                Some(exec_id),
                Some(300),
                Some(elevate),
            )
            .map_err(|e| e.to_string())
        });
    }

    fn cancel_execution(&mut self, ctx: &mut ViewContext<'_>) {
        if let Some(ref exec_id) = self.active_exec_id {
            let is_ru = ctx.is_ru();
            match ScriptExecutionRegistry::global().cancel(exec_id) {
                Ok(()) => ctx.toast(
                    if is_ru { "Отмена запрошена" } else { "Cancellation requested" },
                    exec_id.clone(),
                    BadgeTone::Warning,
                ),
                Err(e) => ctx.toast(
                    if is_ru { "Ошибка отмены" } else { "Cancel failed" },
                    e.to_string(),
                    BadgeTone::Danger,
                ),
            }
        }
    }

    fn ingest_stream_events(&mut self, ctx: &ViewContext<'_>) {
        if ctx.recent_events.len() < self.seen_event_count {
            self.seen_event_count = 0;
        }
        if !self.exec_slot.in_flight && self.seen_event_count == ctx.recent_events.len() {
            return;
        }
        for ev in &ctx.recent_events[self.seen_event_count..] {
            if ev.event == "script-output-line" {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&ev.payload_json) {
                    let line = val
                        .get("line")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let is_stderr = val
                        .get("stream")
                        .and_then(|v| v.as_str())
                        .map(|s| s.eq_ignore_ascii_case("stderr"))
                        .unwrap_or(false);
                    if self.console_lines.len() >= 1500 {
                        self.console_lines.remove(0);
                    }
                    self.console_lines.push(ConsoleLine { text: line, is_stderr });
                }
            }
        }
        self.seen_event_count = ctx.recent_events.len();
    }

    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let is_ru = ctx.is_ru();

        if self.library_slot.poll() {
            if let Some(ref err) = self.library_slot.error {
                ctx.toast(
                    if is_ru { "Ошибка библиотеки" } else { "Library error" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }

        if self.script_load_slot.poll() {
            if let Some((_, content)) = self.script_load_slot.data.take() {
                self.editor_text = content;
            }
            if let Some(ref err) = self.script_load_slot.error {
                ctx.toast(
                    if is_ru { "Ошибка загрузки скрипта" } else { "Script load error" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }

        self.ingest_stream_events(ctx);

        if self.exec_slot.poll() {
            self.active_exec_id = None;
            if let Some(out) = self.exec_slot.data.take() {
                if self.console_lines.is_empty() {
                    for line in out.stdout.lines() {
                        self.console_lines.push(ConsoleLine {
                            text: line.to_string(),
                            is_stderr: false,
                        });
                    }
                    for line in out.stderr.lines() {
                        self.console_lines.push(ConsoleLine {
                            text: line.to_string(),
                            is_stderr: true,
                        });
                    }
                }
                let ok = out.exit_code == 0;
                self.last_exit = Some((
                    out.exit_code,
                    if ok {
                        if is_ru { "Успешно" } else { "Completed" }.to_string()
                    } else {
                        if is_ru { "Ошибка кода" } else { "Exit error" }.to_string()
                    },
                ));
                ctx.toast(
                    if ok {
                        if is_ru { "Скрипт завершён" } else { "Script completed" }
                    } else if is_ru {
                        "Скрипт завершился с ошибкой"
                    } else {
                        "Script exited with error"
                    },
                    if is_ru {
                        format!("Код выхода: {}", out.exit_code)
                    } else {
                        format!("Exit code: {}", out.exit_code)
                    },
                    if ok { BadgeTone::Success } else { BadgeTone::Warning },
                );
            } else if let Some(err) = self.exec_slot.error.take() {
                self.console_lines.push(ConsoleLine {
                    text: err.clone(),
                    is_stderr: true,
                });
                self.last_exit = Some((-1, err.clone()));
                ctx.toast(
                    if is_ru { "Сбой выполнения" } else { "Execution failed" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        if !self.initialized {
            self.initialized = true;
            self.refresh_library();
        }
        self.poll_all(ctx);

        let is_ru = ctx.is_ru();
        let avail = ui.available_size();
        let total_w = avail.x.max(480.0);
        let gap = 12.0;
        let item_gap = ui.spacing().item_spacing.x;
        let left_w = (total_w * 0.34).clamp(210.0, 310.0);
        let right_w = (total_w - left_w - gap - item_gap * 2.0).max(260.0);
        let panel_h = (avail.y - 8.0).max(420.0);

        ui.horizontal_top(|ui| {
            // Left Pane: Library browser
            ui.allocate_ui_with_layout(
                vec2(left_w, panel_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_max_width(left_w);
                    self.render_library_pane(ui, ctx, panel_h);
                },
            );

            ui.add_space(gap);

            // Right Pane: Editor & Streaming Console
            ui.allocate_ui_with_layout(
                vec2(right_w, panel_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_max_width(right_w);
                    self.render_workspace_pane(ui, ctx, panel_h, is_ru);
                },
            );
        });
    }

    fn render_library_pane(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>, panel_h: f32) {
        let is_ru = ctx.is_ru();
        let theme = &*ctx.theme;
        let opts = CardOptions::elevated().with_padding(14.0, 14.0);

        let mut clicked_entry: Option<ScriptManifestEntry> = None;
        let mut trigger_refresh = false;

        glass_card(ui, theme, opts, |ui| {
            let card_w = (panel_h - 28.0).max(360.0);
            ui.set_max_width(ui.available_width());
            ui.set_min_height(card_w);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(if is_ru { "Библиотека скриптов" } else { "Script Library" })
                        .font(fonts::semibold(14.5))
                        .color(theme.text_primary()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button_enabled(
                        ui,
                        theme,
                        "",
                        Some(Icon::Refresh),
                        ButtonVariant::Ghost,
                        !self.library_slot.in_flight,
                    )
                    .on_hover_text(if is_ru { "Обновить кэш" } else { "Refresh cache" })
                    .clicked()
                    {
                        trigger_refresh = true;
                    }
                });
            });

            ui.add_space(8.0);
            let search_w = ui.available_width();
            glass_search_input(
                ui,
                theme,
                &mut self.search_query,
                if is_ru { "Поиск скриптов..." } else { "Search scripts..." },
                None,
                search_w,
            );

            ui.add_space(8.0);

            if self.library_slot.in_flight && self.library_slot.data.is_none() {
                for _ in 0..5 {
                    loading_shimmer(ui, theme, 54.0, 12);
                    ui.add_space(6.0);
                }
                return;
            }

            let manifest_opt = self
                .library_slot
                .data
                .as_ref()
                .and_then(|inner| inner.as_ref());

            let Some(manifest) = manifest_opt else {
                empty_state(
                    ui,
                    theme,
                    Icon::Terminal,
                    if is_ru { "Кэш библиотеки пуст" } else { "No cached scripts" },
                    if is_ru {
                        "Вы можете редактировать и запускать свой PowerShell / CMD скрипт справа."
                    } else {
                        "You can edit and run a custom PowerShell / CMD script on the right."
                    },
                );
                return;
            };

            let mut categories: BTreeSet<String> = BTreeSet::new();
            for s in &manifest.scripts {
                if !s.category.trim().is_empty() {
                    categories.insert(s.category.clone());
                }
            }

            if !categories.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    let all_active = self.selected_category.is_none();
                    if glass_pill_toggle(
                        ui,
                        theme,
                        if is_ru { "Все" } else { "All" },
                        all_active,
                        None,
                    )
                    .clicked()
                    {
                        self.selected_category = None;
                    }
                    for cat in &categories {
                        let active = self.selected_category.as_deref() == Some(cat.as_str());
                        let cat_label = localize_script_category(cat, is_ru);
                        if glass_pill_toggle(ui, theme, cat_label, active, None).clicked() {
                            self.selected_category = if active { None } else { Some(cat.clone()) };
                        }
                    }
                });
                ui.add_space(8.0);
            }

            let q = self.search_query.trim().to_lowercase();
            let filtered: Vec<&ScriptManifestEntry> = manifest
                .scripts
                .iter()
                .filter(|s| {
                    if let Some(ref cat) = self.selected_category {
                        if &s.category != cat {
                            return false;
                        }
                    }
                    if q.is_empty() {
                        return true;
                    }
                    let (loc_name, loc_desc) = localize_script_meta(s, is_ru);
                    s.name.to_lowercase().contains(&q)
                        || s.description.to_lowercase().contains(&q)
                        || loc_name.to_lowercase().contains(&q)
                        || loc_desc.to_lowercase().contains(&q)
                        || s.category.to_lowercase().contains(&q)
                        || localize_script_category(&s.category, is_ru)
                            .to_lowercase()
                            .contains(&q)
                        || s.tags.iter().any(|t| t.to_lowercase().contains(&q))
                })
                .collect();

            if filtered.is_empty() {
                empty_state(
                    ui,
                    theme,
                    Icon::Search,
                    if is_ru { "Совпадений нет" } else { "No matches" },
                    if is_ru {
                        "Измените строку поиска или категорию."
                    } else {
                        "Try another query or category."
                    },
                );
                return;
            }

            let scroll_max = (panel_h - 140.0).max(200.0);
            ScrollArea::vertical()
                .id_salt("script_lib_scroll")
                .max_height(scroll_max)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for entry in filtered {
                        let selected = self.selected_script_id.as_deref() == Some(entry.id.as_str());
                        let risk_tone = match entry.risk_level.to_ascii_lowercase().as_str() {
                            "critical" => BadgeTone::Danger,
                            "elevated" => BadgeTone::Warning,
                            _ => BadgeTone::Success,
                        };
                        let card_opts = if selected {
                            CardOptions::base()
                                .with_accent(theme.accent, 0.06)
                                .with_padding(10.0, 9.0)
                        } else {
                            CardOptions::base().with_padding(10.0, 9.0)
                        };
                        let (loc_name, loc_desc) = localize_script_meta(entry, is_ru);
                        let risk_label = localize_script_risk(&entry.risk_level, is_ru);
                        let resp = glass_card(ui, theme, card_opts, |ui| {
                            ui.set_min_width(ui.available_width());
                            let narrow_card = ui.available_width() < 260.0;
                            if narrow_card {
                                // Stack title on row 1 and badges on row 2 so title never hits UAC
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(loc_name)
                                            .font(fonts::semibold(12.0))
                                            .color(theme.text_primary()),
                                    )
                                    .truncate(),
                                );
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if entry.requires_admin {
                                        glass_badge(ui, theme, "UAC", BadgeTone::Admin);
                                    }
                                    glass_badge(ui, theme, risk_label, risk_tone);
                                });
                            } else {
                                ui.horizontal(|ui| {
                                    let risk_est =
                                        (risk_label.chars().count() as f32 * 6.8 + 22.0).max(70.0);
                                    let badge_reserve =
                                        risk_est + if entry.requires_admin { 52.0 } else { 8.0 };
                                    let title_w = (ui.available_width() - badge_reserve).max(60.0);
                                    ui.add_sized(
                                        [title_w, 20.0],
                                        egui::Label::new(
                                            egui::RichText::new(loc_name)
                                                .font(fonts::semibold(12.0))
                                                .color(theme.text_primary()),
                                        )
                                        .truncate(),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        glass_badge(ui, theme, risk_label, risk_tone);
                                        if entry.requires_admin {
                                            ui.add_space(4.0);
                                            glass_badge(ui, theme, "UAC", BadgeTone::Admin);
                                        }
                                    });
                                });
                            }
                            ui.add_space(3.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(loc_desc)
                                        .font(fonts::regular(11.0))
                                        .color(theme.text_muted()),
                                )
                                .wrap(),
                            );
                        });
                        if ui
                            .interact(
                                resp.response.rect,
                                ui.id().with(("lib_item", &entry.id)),
                                egui::Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            clicked_entry = Some(entry.clone());
                        }
                        ui.add_space(6.0);
                    }
                });
        });

        if trigger_refresh {
            self.refresh_library();
        }
        if let Some(entry) = clicked_entry {
            self.load_script(entry);
        }
    }

    fn render_workspace_pane(
        &mut self,
        ui: &mut Ui,
        ctx: &mut ViewContext<'_>,
        panel_h: f32,
        is_ru: bool,
    ) {
        let mut run_normal = false;
        let mut run_elevated = false;
        let mut cancel = false;
        let mut clear_console = false;

        // Toolbar Card (two clean non-overlapping rows: title + controls)
        {
            let theme = &*ctx.theme;
            glass_card(ui, theme, CardOptions::elevated().with_padding(14.0, 10.0), |ui| {
                ui.set_max_width(ui.available_width());
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let title = self
                        .selected_script_meta
                        .as_ref()
                        .map(|m| localize_script_meta(m, is_ru).0)
                        .unwrap_or(if is_ru {
                            "Пользовательский скрипт"
                        } else {
                            "Custom Script"
                        });
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(title)
                                .font(fonts::semibold(13.5))
                                .color(theme.text_primary()),
                        )
                        .truncate(),
                    );
                    if self.script_load_slot.in_flight {
                        ui.add_space(6.0);
                        glass_badge(
                            ui,
                            theme,
                            if is_ru { "Загрузка..." } else { "Loading..." },
                            BadgeTone::Info,
                        );
                    }
                });
                ui.add_space(8.0);
                let narrow_toolbar = ui.available_width() < 510.0;
                let render_actions = |ui: &mut Ui, run_elevated: &mut bool, run_normal: &mut bool, cancel: &mut bool| {
                    let running = self.exec_slot.in_flight;
                    if running {
                        if glass_button(
                            ui,
                            theme,
                            if is_ru { "Остановить" } else { "Cancel" },
                            Some(Icon::Stop),
                            ButtonVariant::Danger,
                        )
                        .clicked()
                        {
                            *cancel = true;
                        }
                    } else {
                        if glass_button(
                            ui,
                            theme,
                            if is_ru { "Запустить" } else { "Run" },
                            Some(Icon::Play),
                            ButtonVariant::Primary,
                        )
                        .clicked()
                        {
                            *run_normal = true;
                        }
                        if glass_button(
                            ui,
                            theme,
                            if is_ru { "От админа" } else { "Run Elevated" },
                            Some(Icon::Lock),
                            ButtonVariant::Secondary,
                        )
                        .clicked()
                        {
                            *run_elevated = true;
                        }
                    }
                };
                if narrow_toolbar {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        segmented_control(
                            ui,
                            theme,
                            ui.id().with("script_type_seg"),
                            &[
                                (ScriptTypeOption::PowerShell, "PowerShell"),
                                (ScriptTypeOption::Batch, "Batch"),
                            ],
                            &mut self.script_type,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("Dry-Run")
                                    .font(fonts::semibold(12.0))
                                    .color(theme.text_secondary()),
                            );
                            ui.add_space(4.0);
                            glass_switch(ui, theme, &mut self.dry_run);
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_actions(ui, &mut run_elevated, &mut run_normal, &mut cancel);
                        });
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        segmented_control(
                            ui,
                            theme,
                            ui.id().with("script_type_seg"),
                            &[
                                (ScriptTypeOption::PowerShell, "PowerShell"),
                                (ScriptTypeOption::Batch, "Batch"),
                            ],
                            &mut self.script_type,
                        );
                        ui.horizontal(|ui| {
                            glass_switch(ui, theme, &mut self.dry_run);
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new("Dry-Run")
                                    .font(fonts::semibold(12.0))
                                    .color(theme.text_secondary()),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            render_actions(ui, &mut run_elevated, &mut run_normal, &mut cancel);
                        });
                    });
                }
            });
        }

        if run_normal {
            if self.dry_run {
                self.start_execution(ctx, false);
            } else {
                self.pending_exec_elevate = Some(false);
            }
        } else if run_elevated {
            self.pending_exec_elevate = Some(true);
        } else if cancel {
            self.cancel_execution(ctx);
        }

        ui.add_space(10.0);

        let editor_h = ((panel_h - 110.0) * 0.54).max(160.0);
        let console_h = (panel_h - editor_h - 102.0).max(130.0);

        // Editor Card
        {
            let theme = &*ctx.theme;
            glass_card(ui, theme, CardOptions::base().with_padding(14.0, 12.0), |ui| {
                ui.set_max_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(if is_ru {
                            "Редактор скрипта (UTF-8, единый BOM при запуске)"
                        } else {
                            "Script Editor (UTF-8, single BOM staging on run)"
                        })
                        .font(fonts::semibold(12.0))
                        .color(theme.text_muted()),
                    );
                    if let Some(ref meta) = self.selected_script_meta {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            glass_badge(ui, theme, &format!("v{}", meta.version), BadgeTone::Neutral);
                        });
                    }
                });
                ui.add_space(6.0);
                ScrollArea::vertical()
                    .id_salt("script_editor_scroll")
                    .max_height((editor_h - 38.0).max(110.0))
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut self.editor_text)
                                .font(fonts::mono(12.2))
                                .desired_width(f32::INFINITY)
                                .desired_rows(12)
                                .code_editor()
                                .text_color(theme.text_primary()),
                        );
                    });
            });
        }

        ui.add_space(10.0);

        // Live Output Console Card (Pure Mica, zero tinted accent wash)
        {
            let theme = &*ctx.theme;
            glass_card(
                ui,
                theme,
                CardOptions::elevated().with_padding(14.0, 12.0),
                |ui| {
                    ui.set_max_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(if is_ru { "Консоль вывода" } else { "Output Console" })
                                .font(fonts::semibold(12.5))
                                .color(theme.text_primary()),
                        );
                        if self.exec_slot.in_flight {
                            glass_badge(
                                ui,
                                theme,
                                if is_ru { "Выполняется..." } else { "Running..." },
                                BadgeTone::Info,
                            );
                        } else if let Some((code, ref status)) = self.last_exit {
                            glass_badge(
                                ui,
                                theme,
                                &format!("{status} ({code})"),
                                if code == 0 {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Danger
                                },
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if glass_button(
                                ui,
                                theme,
                                if is_ru { "Очистить" } else { "Clear" },
                                Some(Icon::Eraser),
                                ButtonVariant::Ghost,
                            )
                            .clicked()
                            {
                                clear_console = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let well = egui::Frame::new()
                        .fill(theme.well_fill())
                        .corner_radius(egui::CornerRadius::same(6))
                        .stroke(egui::Stroke::new(1.0, theme.outer_border(GlassElevation::Base)))
                        .inner_margin(egui::Margin::same(10));
                    well.show(ui, |ui| {
                        ScrollArea::vertical()
                            .id_salt("script_console_scroll")
                            .stick_to_bottom(true)
                            .max_height((console_h - 56.0).max(80.0))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if self.console_lines.is_empty() {
                                    ui.label(
                                        egui::RichText::new(if is_ru {
                                            "Готово к запуску. Строки stdout/stderr появятся здесь в реальном времени."
                                        } else {
                                            "Ready. Live stdout/stderr lines will stream here."
                                        })
                                        .font(fonts::mono(11.5))
                                        .color(with_alpha(theme.text_muted(), 190)),
                                    );
                                } else {
                                    for line in &self.console_lines {
                                        let color = if line.is_stderr {
                                            theme.danger()
                                        } else {
                                            theme.text_primary()
                                        };
                                        ui.label(
                                            egui::RichText::new(&line.text)
                                                .font(fonts::mono(11.6))
                                                .color(color),
                                        );
                                    }
                                }
                            });
                    });
                },
            );
        }

        if clear_console {
            self.console_lines.clear();
            self.last_exit = None;
        }

        // Confirmation Modal for live or elevated script execution
        let modal_open = self.pending_exec_elevate.is_some();
        let mut confirmed_elevate: Option<bool> = None;
        let mut close_modal = false;
        if let Some(outcome) = glass_modal_frame(
            ui.ctx(),
            ctx.theme,
            egui::Id::new("script_exec_confirm_modal"),
            460.0,
            modal_open,
            |ui| {
                let theme = &*ctx.theme;
                if let Some(elevate) = self.pending_exec_elevate {
                    let title = if elevate {
                        if is_ru {
                            "Запустить скрипт от администратора?"
                        } else {
                            "Run Script Elevated?"
                        }
                    } else if is_ru {
                        "Выполнить скрипт вживую?"
                    } else {
                        "Execute Live Script?"
                    };
                    let body = if elevate {
                        if is_ru {
                            "Будет запрошено повышение прав UAC. Скрипт выполнится с полным доступом к системе."
                        } else {
                            "Windows will prompt for UAC elevation and execute this script with full system access."
                        }
                    } else if is_ru {
                        "Режим Dry-Run выключен. Команды будут реально применены в системе."
                    } else {
                        "Dry-Run is disabled. Commands will make live changes on this machine."
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .font(fonts::bold(16.0))
                            .color(theme.text_primary()),
                    );
                    ui.add_space(6.0);
                    let script_name = self
                        .selected_script_meta
                        .as_ref()
                        .map(|m| localize_script_meta(m, is_ru).0)
                        .unwrap_or(if is_ru {
                            "Пользовательский скрипт"
                        } else {
                            "Custom Script"
                        });
                    ui.label(
                        egui::RichText::new(script_name)
                            .font(fonts::semibold(13.5))
                            .color(theme.accent_text()),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(body)
                                .font(fonts::regular(12.2))
                                .color(theme.text_secondary()),
                        )
                        .wrap(),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if glass_button(
                            ui,
                            theme,
                            if is_ru { "Отмена" } else { "Cancel" },
                            None,
                            ButtonVariant::Secondary,
                        )
                        .clicked()
                        {
                            close_modal = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if glass_button(
                                ui,
                                theme,
                                if is_ru { "Подтвердить" } else { "Confirm & Run" },
                                Some(if elevate { Icon::Lock } else { Icon::Play }),
                                if elevate {
                                    ButtonVariant::Danger
                                } else {
                                    ButtonVariant::Primary
                                },
                            )
                            .clicked()
                            {
                                confirmed_elevate = Some(elevate);
                                close_modal = true;
                            }
                        });
                    });
                }
            },
        ) {
            if outcome.dismissed {
                close_modal = true;
            }
        }
        if close_modal {
            self.pending_exec_elevate = None;
        }
        if let Some(elevate) = confirmed_elevate {
            self.start_execution(ctx, elevate);
        }
    }
}
