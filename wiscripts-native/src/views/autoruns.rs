//! Native Windows 11 Pure Mica (Fluent 2 / WinUI 3) Autoruns Scanner & Manager view.
//!
//! Backed exclusively by `wiscripts_windows_lib::autoruns`:
//! - `scan_autorun_entries()`
//! - `verify_file_authenticode(image_path)`
//! - `toggle_autorun_entry(id, enabled)`
//! - `quarantine_autorun_entry(id)`
//!
//! No outer page title is rendered here because `app.rs` provides the category header
//! and WinUI 3 `SelectorBar`.

use std::collections::HashMap;

use egui::{vec2, Align, CornerRadius, Id, Layout, Sense, Stroke, StrokeKind};

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::with_alpha;
use crate::view_ctx::ViewContext;
use crate::widgets::{self, BadgeTone, ButtonVariant, CardOptions, KpiCell};

use wiscripts_windows_lib::autoruns::{self, AutorunEntry, QuarantineResult};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CategoryFilter {
    #[default]
    All,
    Registry,
    Startup,
    Services,
    Tasks,
    Wmi,
    Unsigned,
}

impl CategoryFilter {
    fn label(self, ru: bool) -> &'static str {
        match (self, ru) {
            (Self::All, true) => "Все",
            (Self::All, false) => "All",
            (Self::Registry, true) => "Реестр",
            (Self::Registry, false) => "Registry",
            (Self::Startup, true) => "Автозагрузка",
            (Self::Startup, false) => "Startup",
            (Self::Services, true) => "Службы",
            (Self::Services, false) => "Services",
            (Self::Tasks, true) => "Планировщик",
            (Self::Tasks, false) => "Tasks",
            (Self::Wmi, _) => "WMI",
            (Self::Unsigned, true) => "Без подписи",
            (Self::Unsigned, false) => "Unsigned",
        }
    }

    fn matches(self, entry: &AutorunEntry) -> bool {
        if self == Self::All {
            return true;
        }
        if self == Self::Unsigned {
            return entry.signature_status != "Valid";
        }
        let loc = entry.location.to_ascii_lowercase();
        match self {
            Self::Registry => {
                loc.contains("hklm")
                    || loc.contains("hkcu")
                    || loc.contains("run")
                    || loc.contains("winlogon")
                    || loc.contains("reg")
                    || loc.contains("explorer")
                    || loc.contains("shellexecute")
                    || loc.contains("appinit")
            }
            Self::Startup => loc.contains("startup") || loc.contains("start menu"),
            Self::Services => loc.contains("service") || loc.contains("driver"),
            Self::Tasks => loc.contains("task") || loc.contains("schedul"),
            Self::Wmi => loc.contains("wmi") || loc.contains("subscription"),
            Self::All | Self::Unsigned => true,
        }
    }
}

fn ru_plural<'a>(n: usize, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    let m10 = n % 10;
    let m100 = n % 100;
    if m10 == 1 && m100 != 11 {
        one
    } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
        few
    } else {
        many
    }
}

/// View state for the Autoruns persistence scanner tab.
pub struct AutorunsView {
    scan_slot: PolledSlot<Vec<AutorunEntry>>,
    verify_slot: PolledSlot<(String, String)>,
    toggle_slot: PolledSlot<(String, bool, bool)>,
    quarantine_slot: PolledSlot<QuarantineResult>,
    verify_target_id: Option<String>,
    toggle_target_id: Option<String>,
    search: String,
    category: CategoryFilter,
    only_risky: bool,
    dry_run: bool,
    initial_scan_started: bool,
    confirm_quarantine: Option<AutorunEntry>,
    verified_overrides: HashMap<String, String>,
    status_line: Option<(String, BadgeTone)>,
}

impl Default for AutorunsView {
    fn default() -> Self {
        Self {
            scan_slot: PolledSlot::new(),
            verify_slot: PolledSlot::new(),
            toggle_slot: PolledSlot::new(),
            quarantine_slot: PolledSlot::new(),
            verify_target_id: None,
            toggle_target_id: None,
            search: String::new(),
            category: CategoryFilter::All,
            only_risky: false,
            dry_run: false,
            initial_scan_started: false,
            confirm_quarantine: None,
            verified_overrides: HashMap::new(),
            status_line: None,
        }
    }
}

impl AutorunsView {
    fn start_scan(&mut self) {
        self.scan_slot.start(autoruns::scan_autorun_entries);
    }

    fn poll_jobs(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();

        if self.scan_slot.poll() {
            if let Some(err) = self.scan_slot.error.clone() {
                let title = if ru {
                    "Ошибка сканирования"
                } else {
                    "Scan failed"
                };
                self.status_line = Some((err.clone(), BadgeTone::Danger));
                ctx.toast(title, err, BadgeTone::Danger);
            } else if let Some(ref entries) = self.scan_slot.data {
                let n = entries.len();
                let msg = if ru {
                    format!(
                        "Найдено {n} {}",
                        ru_plural(n, "запись автозапуска", "записи автозапуска", "записей автозапуска")
                    )
                } else {
                    format!("Found {n} autorun entries")
                };
                self.status_line = Some((msg, BadgeTone::Success));
            }
        }

        if self.verify_slot.poll() {
            let target = self.verify_target_id.take();
            if let Some(err) = self.verify_slot.error.clone() {
                ctx.toast(
                    if ru {
                        "Проверка подписи"
                    } else {
                        "Signature check"
                    },
                    err,
                    BadgeTone::Warning,
                );
            } else if let Some((id, status)) = self.verify_slot.data.take() {
                self.verified_overrides.insert(id.clone(), status.clone());
                if let Some(entries) = self.scan_slot.data.as_mut() {
                    if let Some(entry) = entries.iter_mut().find(|e| e.id == id) {
                        entry.signature_status = status.clone();
                    }
                }
                let tone = if status == "Valid" {
                    BadgeTone::Success
                } else if status == "InvalidCertificate" {
                    BadgeTone::Danger
                } else {
                    BadgeTone::Warning
                };
                let body = if ru {
                    format!("Статус подписи: {status}")
                } else {
                    format!("Signature status: {status}")
                };
                ctx.toast("Authenticode", body, tone);
            } else if let Some(id) = target {
                self.verified_overrides.remove(&id);
            }
        }

        if self.toggle_slot.poll() {
            self.toggle_target_id = None;
            if let Some(err) = self.toggle_slot.error.clone() {
                ctx.toast(
                    if ru {
                        "Переключение записи"
                    } else {
                        "Toggle entry"
                    },
                    err,
                    BadgeTone::Danger,
                );
            } else if let Some((id, requested, ok)) = self.toggle_slot.data.take() {
                if ok {
                    if let Some(entries) = self.scan_slot.data.as_mut() {
                        if let Some(entry) = entries.iter_mut().find(|e| e.id == id) {
                            entry.enabled = requested;
                        }
                    }
                    let msg = match (requested, ru) {
                        (true, true) => "Запись включена",
                        (true, false) => "Entry enabled",
                        (false, true) => "Запись отключена",
                        (false, false) => "Entry disabled",
                    };
                    ctx.toast("Autoruns", msg, BadgeTone::Success);
                } else {
                    ctx.toast(
                        "Autoruns",
                        if ru {
                            "Не удалось изменить состояние"
                        } else {
                            "Failed to change entry state"
                        },
                        BadgeTone::Warning,
                    );
                }
            }
        }

        if self.quarantine_slot.poll() {
            if let Some(err) = self.quarantine_slot.error.clone() {
                ctx.toast(
                    if ru { "Карантин" } else { "Quarantine" },
                    err,
                    BadgeTone::Danger,
                );
            } else if let Some(res) = self.quarantine_slot.data.take() {
                if res.success {
                    if let Some(entries) = self.scan_slot.data.as_mut() {
                        entries.retain(|e| e.id != res.entry_id);
                    }
                    let detail = if ru {
                        format!("Перемещено в карантин: {}", res.quarantined_path)
                    } else {
                        format!("Quarantined to: {}", res.quarantined_path)
                    };
                    self.status_line = Some((detail.clone(), BadgeTone::Success));
                    ctx.toast(
                        if ru {
                            "Карантин выполнен"
                        } else {
                            "Entry quarantined"
                        },
                        detail,
                        BadgeTone::Success,
                    );
                } else {
                    let err_txt = res.error.unwrap_or_else(|| {
                        if ru {
                            "Неизвестная ошибка карантина".to_string()
                        } else {
                            "Unknown quarantine error".to_string()
                        }
                    });
                    ctx.toast(
                        if ru { "Карантин" } else { "Quarantine" },
                        err_txt,
                        BadgeTone::Danger,
                    );
                }
            }
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        if !self.initial_scan_started {
            self.initial_scan_started = true;
            self.start_scan();
        }
        self.poll_jobs(ctx);

        let ru = ctx.is_ru();
        let any_busy = self.scan_slot.in_flight
            || self.verify_slot.in_flight
            || self.toggle_slot.in_flight
            || self.quarantine_slot.in_flight;

        // Compact section toolbar (no duplicate page title)
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(if ru {
                    "Проверка реестра, служб, задач, WMI и подписей Authenticode"
                } else {
                    "Inspect registry keys, services, scheduled tasks, WMI & Authenticode signatures"
                })
                .font(fonts::regular(12.5))
                .color(ctx.theme.text_secondary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let scan_label = if self.scan_slot.in_flight {
                    if ru {
                        "Сканирование..."
                    } else {
                        "Scanning..."
                    }
                } else if ru {
                    "Сканировать"
                } else {
                    "Rescan"
                };
                if widgets::glass_button_enabled(
                    ui,
                    ctx.theme,
                    scan_label,
                    Some(Icon::Refresh),
                    ButtonVariant::Primary,
                    !self.scan_slot.in_flight,
                )
                .clicked()
                {
                    self.start_scan();
                }

                if any_busy {
                    ui.add(egui::Spinner::new().color(ctx.theme.accent));
                    ui.add_space(6.0);
                }

                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Dry-Run")
                        .font(fonts::regular(12.2))
                        .color(ctx.theme.text_secondary()),
                );
                ui.add_space(8.0);
                widgets::glass_switch(ui, ctx.theme, &mut self.dry_run);
            });
        });

        ui.add_space(10.0);

        if !ctx.is_elevated {
            let clicked = widgets::fluent_info_bar(
                ui,
                ctx.theme,
                BadgeTone::Warning,
                if ru {
                    "Обычный режим"
                } else {
                    "Standard mode"
                },
                if ru {
                    "Для переключения и карантина системных записей HKLM, служб и задач требуются права администратора."
                } else {
                    "Toggling or quarantining HKLM, services, and system tasks requires elevation."
                },
                Some(if ru {
                    "Запустить от администратора"
                } else {
                    "Relaunch Admin"
                }),
            );
            if clicked {
                ctx.request_relaunch_admin();
            }
            ui.add_space(10.0);
        }

        // Authentic KPI summary strip (one unified 8px card with 1px hairlines)
        let (total_count, enabled_count, unsigned_count, high_risk_count) =
            if let Some(ref entries) = self.scan_slot.data {
                let mut en = 0usize;
                let mut un = 0usize;
                let mut hr = 0usize;
                for e in entries {
                    if e.enabled {
                        en += 1;
                    }
                    if e.signature_status != "Valid" {
                        un += 1;
                    }
                    if e.risk_score >= 60 {
                        hr += 1;
                    }
                }
                (entries.len(), en, un, hr)
            } else {
                (0, 0, 0, 0)
            };

        let total_s = total_count.to_string();
        let enabled_s = enabled_count.to_string();
        let unsigned_s = unsigned_count.to_string();
        let risky_s = high_risk_count.to_string();
        let enabled_ratio = if total_count > 0 {
            Some(enabled_count as f32 / total_count as f32)
        } else {
            None
        };
        let unsigned_ratio = if total_count > 0 {
            Some(unsigned_count as f32 / total_count as f32)
        } else {
            None
        };

        widgets::unified_kpi_strip(
            ui,
            ctx.theme,
            &[
                KpiCell {
                    label: if ru { "Всего записей" } else { "Total" },
                    top_right: "Autoruns",
                    value: &total_s,
                    unit: "",
                    sub: if ru { "точек автозапуска" } else { "entries scanned" },
                    progress: None,
                    accent: false,
                },
                KpiCell {
                    label: if ru { "Активные" } else { "Enabled" },
                    top_right: if ru { "Загрузка" } else { "Boot" },
                    value: &enabled_s,
                    unit: "",
                    sub: if ru { "включены сейчас" } else { "active on boot" },
                    progress: enabled_ratio,
                    accent: true,
                },
                KpiCell {
                    label: if ru { "Без подписи" } else { "Unsigned" },
                    top_right: "Authenticode",
                    value: &unsigned_s,
                    unit: "",
                    sub: if ru { "требуют внимания" } else { "unverified files" },
                    progress: unsigned_ratio,
                    accent: false,
                },
                KpiCell {
                    label: if ru { "Высокий риск" } else { "High Risk" },
                    top_right: ">= 60",
                    value: &risky_s,
                    unit: "",
                    sub: if ru { "оценка риска" } else { "risk score" },
                    progress: None,
                    accent: false,
                },
            ],
        );

        ui.add_space(12.0);

        // Flat filter bar directly on Mica surface (zero nested card soup)
        ui.horizontal_wrapped(|ui| {
            let search_w = (ui.available_width() * 0.34).clamp(180.0, 290.0);
            widgets::glass_search_input(
                ui,
                ctx.theme,
                &mut self.search,
                if ru {
                    "Поиск по имени, пути, издателю..."
                } else {
                    "Filter by name, path, publisher..."
                },
                None,
                search_w,
            );
            ui.add_space(6.0);

            for cat in [
                CategoryFilter::All,
                CategoryFilter::Registry,
                CategoryFilter::Startup,
                CategoryFilter::Services,
                CategoryFilter::Tasks,
                CategoryFilter::Wmi,
                CategoryFilter::Unsigned,
            ] {
                let active = self.category == cat;
                if widgets::glass_pill_toggle(ui, ctx.theme, cat.label(ru), active, None).clicked()
                {
                    self.category = cat;
                }
            }

            if widgets::glass_pill_toggle(
                ui,
                ctx.theme,
                if ru { "Риск >= 50" } else { "Risk >= 50" },
                self.only_risky,
                Some(Icon::AlertCircle),
            )
            .clicked()
            {
                self.only_risky = !self.only_risky;
            }
        });

        if let Some((ref msg, tone)) = self.status_line {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                widgets::glass_badge(ui, ctx.theme, if ru { "Статус" } else { "Status" }, tone);
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(msg)
                        .font(fonts::regular(12.0))
                        .color(ctx.theme.text_secondary()),
                );
            });
        }

        ui.add_space(10.0);

        let mut verify_req: Option<(String, String)> = None;
        let mut toggle_req: Option<(String, bool)> = None;
        let mut quarantine_req: Option<AutorunEntry> = None;
        let mut open_req: Option<String> = None;

        let query = self.search.trim().to_ascii_lowercase();
        let filtered_entries: Vec<AutorunEntry> = self
            .scan_slot
            .data
            .as_ref()
            .map(|list| {
                let mut out: Vec<AutorunEntry> = list
                    .iter()
                    .filter(|e| self.category.matches(e))
                    .filter(|e| !self.only_risky || e.risk_score >= 50)
                    .filter(|e| {
                        if query.is_empty() {
                            true
                        } else {
                            e.name.to_ascii_lowercase().contains(&query)
                                || e.image_path.to_ascii_lowercase().contains(&query)
                                || e.publisher.to_ascii_lowercase().contains(&query)
                                || e.location.to_ascii_lowercase().contains(&query)
                        }
                    })
                    .cloned()
                    .collect();
                out.sort_by(|a, b| b.risk_score.cmp(&a.risk_score).then_with(|| a.name.cmp(&b.name)));
                out
            })
            .unwrap_or_default();

        // Single clean Mica list container
        widgets::glass_card(
            ui,
            ctx.theme,
            CardOptions::elevated().with_padding(8.0, 8.0),
            |ui| {
                if self.scan_slot.in_flight && self.scan_slot.data.is_none() {
                    for _ in 0..5 {
                        widgets::loading_shimmer(ui, ctx.theme, 52.0, 6);
                        ui.add_space(6.0);
                    }
                    return;
                }

                if filtered_entries.is_empty() {
                    let (title, desc) = if let Some(ref err) = self.scan_slot.error {
                        (
                            if ru {
                                "Не удалось просканировать систему"
                            } else {
                                "Unable to scan autorun entries"
                            },
                            err.as_str(),
                        )
                    } else if self.scan_slot.data.is_some() {
                        (
                            if ru {
                                "Записи не найдены"
                            } else {
                                "No matching entries"
                            },
                            if ru {
                                "Измените фильтр или поисковый запрос"
                            } else {
                                "Adjust category filters or search query"
                            },
                        )
                    } else {
                        (
                            if ru { "Нет данных" } else { "No scan data yet" },
                            if ru {
                                "Нажмите «Сканировать», чтобы проверить точки автозапуска"
                            } else {
                                "Press Rescan to inspect persistence locations"
                            },
                        )
                    };
                    widgets::empty_state(ui, ctx.theme, Icon::ShieldAlert, title, desc);
                    return;
                }

                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(if ru {
                            format!("Показано записей: {}", filtered_entries.len())
                        } else {
                            format!("Showing entries: {}", filtered_entries.len())
                        })
                        .font(fonts::semibold(11.5))
                        .color(ctx.theme.text_muted()),
                    );
                });
                ui.add_space(4.0);

                let max_h = (ui.available_height() - 12.0).max(260.0);
                egui::ScrollArea::vertical()
                    .id_salt("autoruns_entries_scroll")
                    .max_height(max_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (idx, entry) in filtered_entries.iter().enumerate() {
                            let sig_status = self
                                .verified_overrides
                                .get(&entry.id)
                                .map(String::as_str)
                                .unwrap_or(entry.signature_status.as_str());

                            let (sig_tone, sig_label) = match sig_status {
                                "Valid" => (
                                    BadgeTone::Success,
                                    if ru { "Подписан" } else { "Valid" },
                                ),
                                "InvalidCertificate" => (
                                    BadgeTone::Danger,
                                    if ru { "Невалиден" } else { "Invalid" },
                                ),
                                "Unsigned" => (
                                    BadgeTone::Warning,
                                    if ru { "Без подписи" } else { "Unsigned" },
                                ),
                                _ => (
                                    BadgeTone::Neutral,
                                    if ru { "Неизвестно" } else { "Unknown" },
                                ),
                            };

                            let risk_tone = if entry.risk_score >= 70 {
                                BadgeTone::Danger
                            } else if entry.risk_score >= 40 {
                                BadgeTone::Warning
                            } else {
                                BadgeTone::Success
                            };

                            let is_verifying_this = self.verify_slot.in_flight
                                && self.verify_target_id.as_deref() == Some(entry.id.as_str());
                            let is_toggling_this = self.toggle_slot.in_flight
                                && self.toggle_target_id.as_deref() == Some(entry.id.as_str());

                            widgets::glass_list_row(ui, ctx.theme, idx, 60.0, |ui| {
                                ui.horizontal(|ui| {
                                    let bar_color = match risk_tone {
                                        BadgeTone::Danger => ctx.theme.danger(),
                                        BadgeTone::Warning => ctx.theme.warning(),
                                        _ => ctx.theme.success(),
                                    };
                                    let (bar_r, _) =
                                        ui.allocate_exact_size(vec2(3.0, 38.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        bar_r,
                                        CornerRadius::same(2),
                                        with_alpha(bar_color, if entry.enabled { 215 } else { 90 }),
                                    );
                                    ui.add_space(10.0);

                                    ui.vertical(|ui| {
                                        let max_info_w = (ui.available_width() - 324.0).max(180.0);
                                        ui.set_max_width(max_info_w);
                                        ui.set_min_height(46.0);

                                        ui.horizontal(|ui| {
                                            let badge_reserve = 172.0;
                                            let name_w = (max_info_w - badge_reserve).max(90.0);
                                            ui.allocate_ui_with_layout(
                                                vec2(name_w, 22.0),
                                                Layout::left_to_right(Align::Center),
                                                |ui| {
                                                    ui.set_max_width(name_w);
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(&entry.name)
                                                                .font(fonts::semibold(13.2))
                                                                .color(if entry.enabled {
                                                                    ctx.theme.text_primary()
                                                                } else {
                                                                    ctx.theme.text_muted()
                                                                }),
                                                        )
                                                        .truncate(),
                                                    );
                                                },
                                            );
                                            ui.add_space(8.0);
                                            widgets::glass_badge(ui, ctx.theme, sig_label, sig_tone);
                                            ui.add_space(4.0);
                                            let risk_txt = format!("R:{}", entry.risk_score);
                                            widgets::glass_badge(ui, ctx.theme, &risk_txt, risk_tone);
                                        });

                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&entry.image_path)
                                                    .font(fonts::mono(11.0))
                                                    .color(ctx.theme.text_secondary()),
                                            )
                                            .truncate(),
                                        );

                                        let publisher = if entry.publisher.trim().is_empty() {
                                            if ru {
                                                "Издатель неизвестен"
                                            } else {
                                                "Unknown publisher"
                                            }
                                        } else {
                                            entry.publisher.as_str()
                                        };
                                        let meta = format!("{}  |  {}", entry.location, publisher);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(meta)
                                                    .font(fonts::regular(11.0))
                                                    .color(ctx.theme.text_muted()),
                                            )
                                            .truncate(),
                                        );
                                    });

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if widgets::glass_icon_button(
                                            ui,
                                            ctx.theme,
                                            Icon::Trash,
                                            28.0,
                                            if ru {
                                                "Поместить в карантин"
                                            } else {
                                                "Quarantine entry"
                                            },
                                            Some(ctx.theme.danger()),
                                        )
                                        .clicked()
                                            && !self.quarantine_slot.in_flight
                                        {
                                            quarantine_req = Some(entry.clone());
                                        }

                                        if widgets::glass_icon_button(
                                            ui,
                                            ctx.theme,
                                            Icon::Folder,
                                            28.0,
                                            if ru {
                                                "Показать в проводнике"
                                            } else {
                                                "Reveal in Explorer"
                                            },
                                            None,
                                        )
                                        .clicked()
                                        {
                                            open_req = Some(entry.image_path.clone());
                                        }

                                        let v_label = if is_verifying_this {
                                            "..."
                                        } else if ru {
                                            "Проверить"
                                        } else {
                                            "Verify"
                                        };
                                        if widgets::glass_button_enabled(
                                            ui,
                                            ctx.theme,
                                            v_label,
                                            Some(Icon::ShieldCheck),
                                            ButtonVariant::Ghost,
                                            !self.verify_slot.in_flight,
                                        )
                                        .clicked()
                                        {
                                            verify_req =
                                                Some((entry.id.clone(), entry.image_path.clone()));
                                        }

                                        ui.add_space(4.0);

                                        let mut enabled_mut = entry.enabled;
                                        ui.add_enabled_ui(
                                            !is_toggling_this && !self.toggle_slot.in_flight,
                                            |ui| {
                                                let resp = widgets::glass_switch(
                                                    ui,
                                                    ctx.theme,
                                                    &mut enabled_mut,
                                                );
                                                if resp.changed() {
                                                    toggle_req =
                                                        Some((entry.id.clone(), enabled_mut));
                                                }
                                            },
                                        );
                                    });
                                });
                            });
                            ui.add_space(2.0);
                        }
                    });
            },
        );

        if let Some((id, raw_path)) = verify_req {
            let file_path = autoruns::extract_executable_path(&raw_path).unwrap_or(raw_path);
            self.verify_target_id = Some(id.clone());
            self.verify_slot.start(move || {
                let status = autoruns::verify_file_authenticode(file_path)?;
                Ok((id, status))
            });
        }

        if let Some((id, enable)) = toggle_req {
            self.toggle_target_id = Some(id.clone());
            self.toggle_slot.start(move || {
                let ok = autoruns::toggle_autorun_entry(id.clone(), enable)?;
                Ok((id, enable, ok))
            });
        }

        if let Some(raw_path) = open_req {
            let clean = autoruns::extract_executable_path(&raw_path).unwrap_or(raw_path);
            if let Err(err) = backend::open_path_in_explorer(&clean) {
                ctx.toast(
                    if ru { "Проводник" } else { "Explorer" },
                    err,
                    BadgeTone::Warning,
                );
            }
        }

        if let Some(entry) = quarantine_req {
            self.confirm_quarantine = Some(entry);
        }

        if let Some(target) = self.confirm_quarantine.clone() {
            let mut confirmed = false;
            let mut cancelled = false;
            let outcome = widgets::glass_modal_frame(
                ui.ctx(),
                ctx.theme,
                Id::new("autoruns_quarantine_modal"),
                460.0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                        ui.painter().rect_filled(
                            ic_r,
                            CornerRadius::same(6),
                            with_alpha(ctx.theme.danger(), 32),
                        );
                        ui.painter().rect_stroke(
                            ic_r,
                            CornerRadius::same(6),
                            Stroke::new(1.0, with_alpha(ctx.theme.danger(), 110)),
                            StrokeKind::Inside,
                        );
                        icons::draw(
                            ui.painter(),
                            ic_r.shrink(6.0),
                            Icon::ShieldAlert,
                            ctx.theme.danger(),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(if ru {
                                "Поместить запись в карантин?"
                            } else {
                                "Quarantine autorun entry?"
                            })
                            .font(fonts::semibold(16.5))
                            .color(ctx.theme.text_primary()),
                        );
                    });

                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(if ru {
                            "Запись будет сохранена в резервный ключ и удалена из активного автозапуска, а целевой файл может быть изолирован."
                        } else {
                            "The persistence entry will be backed up and removed from active startup, and the associated target may be quarantined."
                        })
                        .font(fonts::regular(12.5))
                        .color(ctx.theme.text_secondary()),
                    );

                    ui.add_space(10.0);
                    egui::Frame::new()
                        .fill(ctx.theme.well_fill())
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0, ctx.theme.divider()))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(&target.name)
                                    .font(fonts::semibold(13.0))
                                    .color(ctx.theme.text_primary()),
                            );
                            ui.label(
                                egui::RichText::new(&target.image_path)
                                    .font(fonts::mono(11.0))
                                    .color(ctx.theme.text_secondary()),
                            );
                            ui.label(
                                egui::RichText::new(&target.location)
                                    .font(fonts::regular(11.0))
                                    .color(ctx.theme.text_muted()),
                            );
                        });

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        widgets::fluent_checkbox(ui, ctx.theme, &mut self.dry_run);
                        ui.label(
                            egui::RichText::new(if ru {
                                "Dry-Run (предпросмотр без изменения системы)"
                            } else {
                                "Dry-Run (preview without modifying system)"
                            })
                            .font(fonts::regular(12.2))
                            .color(ctx.theme.text_secondary()),
                        );
                    });

                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let q_label = if self.dry_run {
                            if ru {
                                "Предпросмотр"
                            } else {
                                "Preview"
                            }
                        } else if ru {
                            "В карантин"
                        } else {
                            "Quarantine"
                        };
                        let q_variant = if self.dry_run {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Danger
                        };
                        if widgets::glass_button(
                            ui,
                            ctx.theme,
                            q_label,
                            Some(Icon::Trash),
                            q_variant,
                        )
                        .clicked()
                        {
                            confirmed = true;
                        }
                        if widgets::glass_button(
                            ui,
                            ctx.theme,
                            if ru { "Отмена" } else { "Cancel" },
                            None,
                            ButtonVariant::Secondary,
                        )
                        .clicked()
                        {
                            cancelled = true;
                        }
                    });
                },
            );

            if confirmed {
                let entry_id = target.id.clone();
                let entry_name = target.name.clone();
                let entry_loc = target.location.clone();
                self.confirm_quarantine = None;
                if self.dry_run {
                    let preview_msg = if ru {
                        format!(
                            "Dry-Run: «{entry_name}» ({entry_loc}) будет перемещена в карантин без изменений"
                        )
                    } else {
                        format!(
                            "Dry-Run: '{entry_name}' ({entry_loc}) would be quarantined (no changes made)"
                        )
                    };
                    self.status_line = Some((preview_msg.clone(), BadgeTone::Info));
                    ctx.toast(
                        if ru {
                            "Карантин (Dry-Run)"
                        } else {
                            "Quarantine (Dry-Run)"
                        },
                        preview_msg,
                        BadgeTone::Info,
                    );
                } else {
                    self.quarantine_slot
                        .start(move || autoruns::quarantine_autorun_entry(entry_id));
                }
            } else if cancelled || outcome.map(|o| o.dismissed).unwrap_or(false) {
                self.confirm_quarantine = None;
            }
        }
    }
}
