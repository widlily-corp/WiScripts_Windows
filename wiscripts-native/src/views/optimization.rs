//! Optimization rule catalog, live status check, preview & apply modal (Windows 11 Pure Mica).

use std::collections::{HashMap, HashSet};

use egui::{Align, CornerRadius, Id, Layout, RichText, ScrollArea, Stroke, Vec2};
use wiscripts_windows_lib::optimization::{self, OptimizationItem};
use wiscripts_windows_lib::runner::ExecutionSummary;

use crate::backend::{dry_run_runner, real_runner, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::theme::GlassElevation;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_checkbox, fluent_info_bar, glass_badge, glass_button, glass_button_enabled,
    glass_card_simple, glass_modal_frame, glass_pill_toggle, glass_search_input, glass_switch,
    loading_shimmer, progress_bar, unified_kpi_strip, BadgeTone, ButtonVariant, KpiCell,
};

struct PreviewPayload {
    items: Vec<OptimizationItem>,
}

pub struct OptimizationView {
    catalog: Vec<OptimizationItem>,
    categories: Vec<String>,
    selected_category: String,
    search: String,
    selected_ids: HashSet<String>,
    status_slot: PolledSlot<HashMap<String, bool>>,
    preview_slot: PolledSlot<Vec<OptimizationItem>>,
    apply_slot: PolledSlot<ExecutionSummary>,
    preview_modal_open: bool,
    preview_data: Option<PreviewPayload>,
    last_summary: Option<ExecutionSummary>,
    create_restore_point: bool,
    dry_run: bool,
    initial_status_requested: bool,
    only_unapplied: bool,
}

impl Default for OptimizationView {
    fn default() -> Self {
        let catalog = optimization::get_rule_catalog();
        let mut categories = Vec::new();
        for item in &catalog {
            if !categories.contains(&item.category) {
                categories.push(item.category.clone());
            }
        }
        Self {
            catalog,
            categories,
            selected_category: "all".to_string(),
            search: String::new(),
            selected_ids: HashSet::new(),
            status_slot: PolledSlot::new(),
            preview_slot: PolledSlot::new(),
            apply_slot: PolledSlot::new(),
            preview_modal_open: false,
            preview_data: None,
            last_summary: None,
            create_restore_point: true,
            dry_run: false,
            initial_status_requested: false,
            only_unapplied: false,
        }
    }
}

impl OptimizationView {
    fn category_label(cat: &str, ru: bool) -> &'static str {
        match cat {
            "all" => if ru { "Все" } else { "All" },
            "telemetry" => if ru { "Телеметрия" } else { "Telemetry" },
            "bloatware" => if ru { "Лишнее ПО" } else { "Bloatware" },
            "privacy" => if ru { "Приватность" } else { "Privacy" },
            "services" => if ru { "Службы" } else { "Services" },
            "ui" | "ui_tweaks" => if ru { "Интерфейс" } else { "Shell" },
            "disk" | "disk_cleanup" => if ru { "Очистка диска" } else { "Disk cleanup" },
            "gaming" => if ru { "Игры" } else { "Gaming" },
            "network" => if ru { "Сеть" } else { "Network" },
            "performance" => if ru { "Скорость" } else { "Performance" },
            _ => if ru { "Другое" } else { "Other" },
        }
    }

    fn risk_badge(risk: &str, ru: bool) -> (&'static str, BadgeTone) {
        match risk.to_ascii_lowercase().as_str() {
            "low" | "safe" => (if ru { "Безопасно" } else { "Safe" }, BadgeTone::Success),
            "medium" | "moderate" => (if ru { "Умеренно" } else { "Moderate" }, BadgeTone::Warning),
            _ => (if ru { "Продвинуто" } else { "Advanced" }, BadgeTone::Danger),
        }
    }

    fn trigger_status_check(&mut self) {
        self.status_slot.start(|| {
            let runner = real_runner();
            optimization::check_status(&runner).map_err(|e| e.to_string())
        });
    }

    fn poll_slots(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if !self.initial_status_requested {
            self.initial_status_requested = true;
            self.trigger_status_check();
        }
        if self.status_slot.poll() {
            if let Some(err) = self.status_slot.error.clone() {
                ctx.toast(
                    if ru { "Ошибка проверки" } else { "Status check failed" },
                    err,
                    BadgeTone::Warning,
                );
            }
        }
        if self.preview_slot.poll() {
            if let Some(items) = self.preview_slot.data.take() {
                self.preview_data = Some(PreviewPayload { items });
                self.preview_modal_open = true;
            } else if let Some(err) = self.preview_slot.error.clone() {
                ctx.toast(
                    if ru { "Ошибка предпросмотра" } else { "Preview failed" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if self.apply_slot.poll() {
            if let Some(summary) = self.apply_slot.data.take() {
                let ok = summary.success;
                let count = summary.executed_actions.len();
                self.last_summary = Some(summary);
                self.selected_ids.clear();
                self.trigger_status_check();
                ctx.toast(
                    if ok {
                        if ru { "Оптимизации применены" } else { "Optimizations applied" }
                    } else if ru {
                        "Применено с ошибками"
                    } else {
                        "Completed with warnings"
                    },
                    if ru {
                        format!("Выполнено правил: {count}")
                    } else {
                        format!("Executed rules: {count}")
                    },
                    if ok { BadgeTone::Success } else { BadgeTone::Warning },
                );
            } else if let Some(err) = self.apply_slot.error.clone() {
                ctx.toast(
                    if ru { "Сбой применения" } else { "Execution error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        self.poll_slots(ctx);
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !ctx.is_elevated {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Info,
                if ru { "Обычный режим" } else { "Standard mode" },
                if ru {
                    "Изменение системных служб и ветки HKLM требует прав администратора."
                } else {
                    "Modifying system services and HKLM registry keys requires elevation."
                },
                Some(if ru {
                    "Запустить от администратора"
                } else {
                    "Run as administrator"
                }),
            ) {
                ctx.request_relaunch_admin();
            }
            ui.add_space(12.0);
        }

        let status_map = self.status_slot.data.clone().unwrap_or_default();
        let applied_count = self
            .catalog
            .iter()
            .filter(|r| status_map.get(&r.id).copied().unwrap_or(false))
            .count();
        let total_count = self.catalog.len();
        let rec_count = self.catalog.iter().filter(|r| r.is_recommended).count();
        let applied_frac = if total_count > 0 {
            applied_count as f32 / total_count as f32
        } else {
            0.0
        };

        let total_s = total_count.to_string();
        let applied_s = applied_count.to_string();
        let rec_s = rec_count.to_string();
        let sel_s = self.selected_ids.len().to_string();

        unified_kpi_strip(
            ui,
            &theme,
            &[
                KpiCell {
                    label: if ru { "Всего правил" } else { "Catalog rules" },
                    top_right: "",
                    value: &total_s,
                    unit: "",
                    sub: if ru { "Доступно" } else { "Available" },
                    progress: None,
                    accent: false,
                },
                KpiCell {
                    label: if ru { "Применено" } else { "Applied" },
                    top_right: "",
                    value: &applied_s,
                    unit: "",
                    sub: if ru { "Активно в ОС" } else { "Active on OS" },
                    progress: Some(applied_frac),
                    accent: true,
                },
                KpiCell {
                    label: if ru { "Рекомендуемые" } else { "Recommended" },
                    top_right: "",
                    value: &rec_s,
                    unit: "",
                    sub: if ru { "Низкий риск" } else { "Low risk" },
                    progress: None,
                    accent: false,
                },
                KpiCell {
                    label: if ru { "Выбрано" } else { "Selected" },
                    top_right: "",
                    value: &sel_s,
                    unit: "",
                    sub: if ru { "В очереди" } else { "Queued" },
                    progress: None,
                    accent: !self.selected_ids.is_empty(),
                },
            ],
        );

        ui.add_space(10.0);

        // Compact filter + action card
        glass_card_simple(ui, &theme, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                if glass_pill_toggle(
                    ui,
                    &theme,
                    Self::category_label("all", ru),
                    self.selected_category == "all",
                    None,
                )
                .clicked()
                {
                    self.selected_category = "all".to_string();
                }
                for cat in self.categories.clone() {
                    if glass_pill_toggle(
                        ui,
                        &theme,
                        Self::category_label(&cat, ru),
                        self.selected_category == cat,
                        None,
                    )
                    .clicked()
                    {
                        self.selected_category = cat;
                    }
                }
            });

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                let search_w = (ui.available_width() - 320.0).clamp(160.0, 340.0);
                glass_search_input(
                    ui,
                    &theme,
                    &mut self.search,
                    if ru { "Поиск правил..." } else { "Search rules..." },
                    None,
                    search_w,
                );
                if glass_pill_toggle(
                    ui,
                    &theme,
                    if ru { "Неприменённые" } else { "Unapplied" },
                    self.only_unapplied,
                    None,
                )
                .clicked()
                {
                    self.only_unapplied = !self.only_unapplied;
                }
                if glass_button(
                    ui,
                    &theme,
                    if ru { "Рекоменд." } else { "Select rec." },
                    None,
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    for item in &self.catalog {
                        let applied = status_map.get(&item.id).copied().unwrap_or(false);
                        if item.is_recommended && !applied {
                            self.selected_ids.insert(item.id.clone());
                        }
                    }
                }
                if glass_button(
                    ui,
                    &theme,
                    if ru { "Сбросить" } else { "Clear" },
                    None,
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    self.selected_ids.clear();
                }
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                if glass_button_enabled(
                    ui,
                    &theme,
                    if self.status_slot.in_flight {
                        if ru { "Проверка..." } else { "Checking..." }
                    } else if ru {
                        "Обновить"
                    } else {
                        "Refresh"
                    },
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    !self.status_slot.in_flight,
                )
                .clicked()
                {
                    self.trigger_status_check();
                }
                let can_act = !self.selected_ids.is_empty()
                    && !self.preview_slot.in_flight
                    && !self.apply_slot.in_flight;
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Предпросмотр" } else { "Preview & Apply" },
                    Some(Icon::Play),
                    ButtonVariant::Primary,
                    can_act,
                )
                .clicked()
                {
                    let keys: Vec<String> = self.selected_ids.iter().cloned().collect();
                    self.last_summary = None;
                    self.preview_slot.start(move || {
                        optimization::preview(&keys).map_err(|e| e.to_string())
                    });
                }
            });
        });

        ui.add_space(10.0);

        if self.status_slot.in_flight && self.status_slot.data.is_none() {
            for _ in 0..4 {
                loading_shimmer(ui, &theme, 58.0, 8);
                ui.add_space(6.0);
            }
        }

        let query = self.search.trim().to_lowercase();
        let filtered: Vec<&OptimizationItem> = self
            .catalog
            .iter()
            .filter(|item| {
                if self.selected_category != "all" && item.category != self.selected_category {
                    return false;
                }
                if self.only_unapplied && status_map.get(&item.id).copied().unwrap_or(false) {
                    return false;
                }
                if !query.is_empty() {
                    let hay = format!(
                        "{} {} {} {}",
                        item.id, item.title, item.description, item.category
                    )
                    .to_lowercase();
                    if !hay.contains(&query) {
                        return false;
                    }
                }
                true
            })
            .collect();

        if filtered.is_empty() {
            empty_state(
                ui,
                &theme,
                Icon::Search,
                if ru { "Правила не найдены" } else { "No matching rules" },
                if ru {
                    "Попробуйте другую категорию или сбросьте поиск"
                } else {
                    "Try switching categories or clearing your search filter"
                },
            );
        } else {
            let max_h = (ui.available_height() - 10.0).max(220.0);
            ScrollArea::vertical()
                .id_salt("opt_rules_mica_scroll")
                .max_height(max_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for item in filtered {
                        let applied = status_map.get(&item.id).copied().unwrap_or(false);
                        let mut checked = self.selected_ids.contains(&item.id);
                        let (risk_lbl, risk_tone) = Self::risk_badge(&item.risk_level, ru);

                        egui::Frame::new()
                            .fill(theme.glass_fill(GlassElevation::Elevated, 0.0))
                            .stroke(Stroke::new(1.0, theme.outer_border(GlassElevation::Elevated)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(egui::Margin::symmetric(16, 12))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    if fluent_checkbox(ui, &theme, &mut checked).changed() {
                                        if checked {
                                            self.selected_ids.insert(item.id.clone());
                                        } else {
                                            self.selected_ids.remove(&item.id);
                                        }
                                    }
                                    ui.add_space(12.0);
                                    ui.vertical(|ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(&item.title)
                                                    .font(fonts::semibold(13.5))
                                                    .color(theme.text_primary()),
                                            );
                                            ui.add_space(8.0);
                                            glass_badge(ui, &theme, risk_lbl, risk_tone);
                                            if applied {
                                                glass_badge(
                                                    ui,
                                                    &theme,
                                                    if ru { "Применено" } else { "Applied" },
                                                    BadgeTone::Success,
                                                );
                                            }
                                            if !item.is_reversible {
                                                glass_badge(
                                                    ui,
                                                    &theme,
                                                    if ru { "Необратимо" } else { "Irreversible" },
                                                    BadgeTone::Warning,
                                                );
                                            }
                                        });
                                        ui.add_space(2.0);
                                        ui.label(
                                            RichText::new(&item.description)
                                                .font(fonts::regular(12.0))
                                                .color(theme.text_secondary()),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(Self::category_label(&item.category, ru))
                                                .font(fonts::regular(11.5))
                                                .color(theme.text_muted()),
                                        );
                                    });
                                });
                            });
                        ui.add_space(5.0);
                    }
                });
        }

        self.render_modal(ui, ctx, &theme, ru);
    }

    fn render_modal(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &mut ViewContext<'_>,
        theme: &crate::theme::GlassTheme,
        ru: bool,
    ) {
        let mut close_modal = false;
        let mut execute_now = false;
        let executing = self.apply_slot.in_flight;

        let latest_progress = ctx
            .recent_events
            .iter()
            .rev()
            .find(|ev| ev.event == "task-progress")
            .and_then(|ev| serde_json::from_str::<serde_json::Value>(&ev.payload_json).ok());

        if let Some(outcome) = glass_modal_frame(
            ui.ctx(),
            theme,
            Id::new("opt_preview_modal"),
            720.0,
            self.preview_modal_open,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if ru {
                            "Предпросмотр и применение оптимизаций"
                        } else {
                            "Preview and apply optimizations"
                        })
                        .font(fonts::semibold(16.0))
                        .color(theme.text_primary()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button_enabled(
                            ui,
                            theme,
                            if ru { "Закрыть" } else { "Close" },
                            Some(Icon::X),
                            ButtonVariant::Ghost,
                            !executing,
                        )
                        .clicked()
                        {
                            close_modal = true;
                        }
                    });
                });
                ui.add_space(8.0);

                if executing {
                    let (frac, msg) = if let Some(val) = &latest_progress {
                        let cur = val.get("currentStep").and_then(|v| v.as_f64()).unwrap_or(0.0);
                        let tot = val
                            .get("totalSteps")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(1.0)
                            .max(1.0);
                        let m = val
                            .get("message")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        ((cur / tot) as f32, m)
                    } else {
                        (
                            0.1,
                            if ru {
                                "Выполняется применение правил..."
                            } else {
                                "Applying selected optimizations..."
                            }
                            .to_string(),
                        )
                    };
                    progress_bar(ui, theme, frac, 6.0, Some(theme.accent));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(msg)
                            .font(fonts::mono(11.5))
                            .color(theme.text_secondary()),
                    );
                    ui.add_space(10.0);
                }

                if let Some(summary) = &self.last_summary {
                    let tone = if summary.success {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    };
                    glass_badge(
                        ui,
                        theme,
                        if summary.success {
                            if ru { "Успешно завершено" } else { "Completed successfully" }
                        } else if ru {
                            "Завершено с замечаниями"
                        } else {
                            "Completed with warnings"
                        },
                        tone,
                    );
                    ui.add_space(8.0);
                    ScrollArea::vertical()
                        .id_salt("opt_summary_scroll")
                        .max_height(260.0)
                        .show(ui, |ui| {
                            for act in &summary.executed_actions {
                                let ok = act.output.exit_code == 0;
                                ui.horizontal(|ui| {
                                    glass_badge(
                                        ui,
                                        theme,
                                        if ok { "OK" } else { "Error" },
                                        if ok { BadgeTone::Success } else { BadgeTone::Danger },
                                    );
                                    ui.label(
                                        RichText::new(&act.name)
                                            .font(fonts::semibold(12.5))
                                            .color(theme.text_primary()),
                                    );
                                });
                                let detail = if ok { &act.output.stdout } else { &act.output.stderr };
                                if !detail.trim().is_empty() {
                                    ui.label(
                                        RichText::new(detail.trim())
                                            .font(fonts::mono(11.0))
                                            .color(theme.text_muted()),
                                    );
                                }
                                ui.add_space(6.0);
                            }
                        });
                } else if let Some(preview) = &self.preview_data {
                    ui.label(
                        RichText::new(if ru {
                            format!("Будут выполнены правила ({}):", preview.items.len())
                        } else {
                            format!("Rules to execute ({}):", preview.items.len())
                        })
                        .font(fonts::regular(12.5))
                        .color(theme.text_secondary()),
                    );
                    ui.add_space(8.0);
                    ScrollArea::vertical()
                        .id_salt("opt_preview_scroll")
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for item in &preview.items {
                                let (rl, rt) = Self::risk_badge(&item.risk_level, ru);
                                egui::Frame::new()
                                    .inner_margin(egui::Margin::same(10))
                                    .fill(theme.well_fill())
                                    .corner_radius(CornerRadius::same(6))
                                    .stroke(Stroke::new(1.0, theme.outer_border(GlassElevation::Base)))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(&item.title)
                                                    .font(fonts::semibold(13.0))
                                                    .color(theme.text_primary()),
                                            );
                                            glass_badge(ui, theme, rl, rt);
                                        });
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(&item.powershell_command)
                                                .font(fonts::mono(10.8))
                                                .color(theme.accent_text()),
                                        );
                                    });
                                ui.add_space(6.0);
                            }
                        });

                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(14.0, 8.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            glass_switch(ui, theme, &mut self.create_restore_point);
                            ui.label(
                                RichText::new(if ru {
                                    "Точка восстановления"
                                } else {
                                    "Restore point"
                                })
                                .font(fonts::regular(12.0))
                                .color(theme.text_secondary()),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            glass_switch(ui, theme, &mut self.dry_run);
                            ui.label(
                                RichText::new("Dry-Run")
                                    .font(fonts::regular(12.0))
                                    .color(if self.dry_run {
                                        theme.accent_text()
                                    } else {
                                        theme.text_secondary()
                                    }),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if glass_button_enabled(
                            ui,
                            theme,
                            if executing {
                                if ru { "Выполняется..." } else { "Executing..." }
                            } else if self.dry_run {
                                if ru { "Проверить (Dry-Run)" } else { "Run Dry-Run" }
                            } else if ru {
                                "Применить"
                            } else {
                                "Apply now"
                            },
                            Some(Icon::Check),
                            ButtonVariant::Primary,
                            !executing && !preview.items.is_empty(),
                        )
                        .clicked()
                        {
                            execute_now = true;
                        }
                        if glass_button_enabled(
                            ui,
                            theme,
                            if ru { "Отмена" } else { "Cancel" },
                            None,
                            ButtonVariant::Secondary,
                            !executing,
                        )
                        .clicked()
                        {
                            close_modal = true;
                        }
                    });
                }
            },
        ) {
            if outcome.dismissed && !executing {
                close_modal = true;
            }
        }

        if execute_now {
            if let Some(preview) = &self.preview_data {
                let keys: Vec<String> = preview.items.iter().map(|i| i.id.clone()).collect();
                let handle = ctx.event_handle();
                let create_rp = self.create_restore_point && !self.dry_run;
                let dry_run = self.dry_run;
                self.apply_slot.start(move || {
                    if dry_run {
                        let runner = dry_run_runner();
                        optimization::execute(Some(&handle), &runner, &keys, create_rp)
                            .map_err(|e| e.to_string())
                    } else {
                        let runner = real_runner();
                        optimization::execute(Some(&handle), &runner, &keys, create_rp)
                            .map_err(|e| e.to_string())
                    }
                });
            }
        }
        if close_modal {
            self.preview_modal_open = false;
        }
    }
}
