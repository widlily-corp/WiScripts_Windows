//! Native Liquid Glass Windows Startup Manager view (`startup`).
//!
//! Lists real registry Run/RunOnce and Startup Folder items from `wiscripts_windows_lib::startup`,
//! with live enabled/disabled KPI tiles, smooth `glass_switch` toggles, and confirmed deletion.

use egui::{Align, Id, Layout, ScrollArea, Ui};
use wiscripts_windows_lib::runner::ExecutionSummary;
use wiscripts_windows_lib::startup::{
    get_startup_items, remove_startup_item, toggle_startup_item, StartupItem,
};

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_info_bar, glass_badge, glass_button, glass_button_enabled, glass_card,
    glass_icon_button, glass_list_row, glass_modal_frame, glass_pill_toggle, glass_search_input,
    glass_switch, loading_shimmer, unified_kpi_strip, BadgeTone, ButtonVariant, CardOptions,
    KpiCell,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum StartupFilter {
    #[default]
    All,
    Enabled,
    Disabled,
}

/// Windows Startup items manager backed by `wiscripts_windows_lib::startup`.
pub struct StartupView {
    initialized: bool,
    items_slot: PolledSlot<Vec<StartupItem>>,
    action_slot: PolledSlot<ExecutionSummary>,
    action_label: String,
    search: String,
    filter: StartupFilter,
    dry_run: bool,
    pending_remove: Option<StartupItem>,
}

impl Default for StartupView {
    fn default() -> Self {
        Self {
            initialized: false,
            items_slot: PolledSlot::new(),
            action_slot: PolledSlot::new(),
            action_label: String::new(),
            search: String::new(),
            filter: StartupFilter::All,
            dry_run: false,
            pending_remove: None,
        }
    }
}

impl StartupView {
    fn refresh(&mut self) {
        self.items_slot.start(|| {
            let runner = backend::real_runner();
            get_startup_items(&runner).map_err(|e| e.to_string())
        });
    }

    fn toggle_item(&mut self, item: StartupItem, enable: bool) {
        if self.action_slot.in_flight {
            return;
        }
        let dry = self.dry_run;
        let id = item.id.clone();
        let value_name = item.value_name.clone();
        let location = item.location.clone();
        self.action_label = format!("{} → {}", item.name, if enable { "ON" } else { "OFF" });
        self.action_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                toggle_startup_item(&runner, &id, &value_name, &location, enable)
                    .map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                toggle_startup_item(&runner, &id, &value_name, &location, enable)
                    .map_err(|e| e.to_string())
            }
        });
    }

    fn remove_item(&mut self, item: StartupItem, is_ru: bool) {
        if self.action_slot.in_flight {
            return;
        }
        let dry = self.dry_run;
        let id = item.id.clone();
        let value_name = item.value_name.clone();
        let location = item.location.clone();
        self.action_label = if is_ru {
            format!("Удаление: {}", item.name)
        } else {
            format!("Delete: {}", item.name)
        };
        self.action_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                remove_startup_item(&runner, &id, &value_name, &location)
                    .map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                remove_startup_item(&runner, &id, &value_name, &location)
                    .map_err(|e| e.to_string())
            }
        });
    }

    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let is_ru = ctx.is_ru();
        if self.items_slot.poll() {
            if let Some(ref err) = self.items_slot.error {
                ctx.toast(
                    if is_ru { "Ошибка автозагрузки" } else { "Startup scan failed" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }
        if self.action_slot.poll() {
            let label = std::mem::take(&mut self.action_label);
            if let Some(summary) = self.action_slot.data.take() {
                ctx.toast(
                    if summary.success {
                        if is_ru { "Обновлено" } else { "Updated" }
                    } else if is_ru {
                        "Завершено с предупреждением"
                    } else {
                        "Completed with warning"
                    },
                    label,
                    if summary.success { BadgeTone::Success } else { BadgeTone::Warning },
                );
                if summary.success {
                    self.refresh();
                }
            } else if let Some(err) = self.action_slot.error.take() {
                ctx.toast(
                    if is_ru { "Ошибка изменения" } else { "Change failed" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        if !self.initialized {
            self.initialized = true;
            self.refresh();
        }
        self.poll_all(ctx);

        let is_ru = ctx.is_ru();
        if !ctx.is_elevated {
            let relaunch = fluent_info_bar(
                ui,
                ctx.theme,
                BadgeTone::Warning,
                if is_ru { "Обычный режим" } else { "Standard mode" },
                if is_ru {
                    "Для изменения системных ключей HKLM Run требуются права администратора."
                } else {
                    "Modifying HKLM Run entries requires Administrator privileges."
                },
                Some(if is_ru { "Запустить от администратора" } else { "Relaunch as admin" }),
            );
            if relaunch {
                ctx.request_relaunch_admin();
            }
            ui.add_space(10.0);
        }

        let (total, enabled_n, disabled_n) = match self.items_slot.data {
            Some(ref items) => {
                let en = items.iter().filter(|i| i.enabled).count();
                (items.len(), en, items.len().saturating_sub(en))
            }
            None => (0, 0, 0),
        };

        {
            let theme = &*ctx.theme;
            let total_s = total.to_string();
            let en_s = enabled_n.to_string();
            let dis_s = disabled_n.to_string();
            let ratio = if total > 0 { Some(enabled_n as f32 / total as f32) } else { None };
            unified_kpi_strip(
                ui,
                theme,
                &[
                    KpiCell {
                        label: if is_ru { "Всего элементов" } else { "Total Entries" },
                        top_right: if is_ru { "Автозапуск" } else { "Startup" },
                        value: &total_s,
                        unit: "",
                        sub: if is_ru { "Реестр и папки" } else { "Registry & folders" },
                        progress: None,
                        accent: false,
                    },
                    KpiCell {
                        label: if is_ru { "Активно" } else { "Enabled" },
                        top_right: if is_ru { "Вкл" } else { "On" },
                        value: &en_s,
                        unit: "",
                        sub: if is_ru { "Запускаются при входе" } else { "Runs at logon" },
                        progress: ratio,
                        accent: true,
                    },
                    KpiCell {
                        label: if is_ru { "Отключено" } else { "Disabled" },
                        top_right: if is_ru { "Выкл" } else { "Off" },
                        value: &dis_s,
                        unit: "",
                        sub: if is_ru { "На паузе" } else { "Paused" },
                        progress: None,
                        accent: false,
                    },
                ],
            );
        }

        ui.add_space(10.0);

        let mut do_refresh = false;
        let mut toggle_req: Option<(StartupItem, bool)> = None;
        let mut remove_req: Option<StartupItem> = None;

        {
            let theme = &*ctx.theme;
            glass_card(ui, theme, CardOptions::elevated().with_padding(14.0, 14.0), |ui| {
                ui.horizontal_wrapped(|ui| {
                    glass_search_input(
                        ui,
                        theme,
                        &mut self.search,
                        if is_ru { "Поиск в автозагрузке..." } else { "Search startup items..." },
                        None,
                        (ui.available_width() * 0.36).clamp(170.0, 300.0),
                    );
                    if glass_pill_toggle(
                        ui,
                        theme,
                        if is_ru { "Все" } else { "All" },
                        self.filter == StartupFilter::All,
                        None,
                    )
                    .clicked()
                    {
                        self.filter = StartupFilter::All;
                    }
                    if glass_pill_toggle(
                        ui,
                        theme,
                        if is_ru { "Включённые" } else { "Enabled" },
                        self.filter == StartupFilter::Enabled,
                        None,
                    )
                    .clicked()
                    {
                        self.filter = StartupFilter::Enabled;
                    }
                    if glass_pill_toggle(
                        ui,
                        theme,
                        if is_ru { "Отключённые" } else { "Disabled" },
                        self.filter == StartupFilter::Disabled,
                        None,
                    )
                    .clicked()
                    {
                        self.filter = StartupFilter::Disabled;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button_enabled(
                            ui,
                            theme,
                            if is_ru { "Обновить" } else { "Refresh" },
                            Some(Icon::Refresh),
                            ButtonVariant::Secondary,
                            !self.items_slot.in_flight,
                        )
                        .clicked()
                        {
                            do_refresh = true;
                        }
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new("Dry-Run")
                                .font(fonts::semibold(11.5))
                                .color(theme.text_secondary()),
                        );
                        ui.add_space(8.0);
                        glass_switch(ui, theme, &mut self.dry_run);
                    });
                });

                ui.add_space(10.0);

                if self.items_slot.in_flight && self.items_slot.data.is_none() {
                    for _ in 0..6 {
                        loading_shimmer(ui, theme, 50.0, 10);
                        ui.add_space(6.0);
                    }
                    return;
                }

                let Some(ref items) = self.items_slot.data else {
                    empty_state(
                        ui,
                        theme,
                        Icon::Power,
                        if is_ru { "Нет данных автозагрузки" } else { "No startup entries" },
                        if is_ru { "Нажмите «Обновить»." } else { "Click Refresh." },
                    );
                    return;
                };

                let q = self.search.trim().to_lowercase();
                let filtered: Vec<&StartupItem> = items
                    .iter()
                    .filter(|i| {
                        match self.filter {
                            StartupFilter::All => {}
                            StartupFilter::Enabled => {
                                if !i.enabled {
                                    return false;
                                }
                            }
                            StartupFilter::Disabled => {
                                if i.enabled {
                                    return false;
                                }
                            }
                        }
                        if q.is_empty() {
                            return true;
                        }
                        i.name.to_lowercase().contains(&q)
                            || i.command.to_lowercase().contains(&q)
                            || i.location.to_lowercase().contains(&q)
                            || i.publisher
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&q)
                    })
                    .collect();

                if filtered.is_empty() {
                    empty_state(
                        ui,
                        theme,
                        Icon::Search,
                        if is_ru { "Совпадений нет" } else { "No matching entries" },
                        if is_ru {
                            "Измените фильтр или запрос."
                        } else {
                            "Try another filter or search query."
                        },
                    );
                    return;
                }

                let busy = self.action_slot.in_flight;
                ScrollArea::vertical()
                    .id_salt("startup_items_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (idx, item) in filtered.iter().enumerate() {
                            glass_list_row(ui, theme, idx, 58.0, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_max_width((ui.available_width() - 120.0).max(200.0));
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(&item.name)
                                                    .font(fonts::semibold(13.0))
                                                    .color(theme.text_primary()),
                                            );
                                            ui.add_space(8.0);
                                            glass_badge(
                                                ui,
                                                theme,
                                                &item.location,
                                                if item.location.contains("HKLM") {
                                                    BadgeTone::Admin
                                                } else {
                                                    BadgeTone::Info
                                                },
                                            );
                                        });
                                        ui.label(
                                            egui::RichText::new(&item.command)
                                                .font(fonts::mono(10.8))
                                                .color(theme.text_muted()),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if glass_icon_button(
                                            ui,
                                            theme,
                                            Icon::Trash,
                                            28.0,
                                            if is_ru { "Удалить" } else { "Delete" },
                                            Some(theme.danger()),
                                        )
                                        .clicked()
                                            && !busy
                                        {
                                            remove_req = Some((*item).clone());
                                        }
                                        ui.add_space(6.0);
                                        let mut enabled = item.enabled;
                                        let sw = glass_switch(ui, theme, &mut enabled);
                                        if sw.changed() && !busy {
                                            toggle_req = Some(((*item).clone(), enabled));
                                        }
                                    });
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });
            });
        }

        if do_refresh {
            self.refresh();
        }
        if let Some((item, enable)) = toggle_req {
            self.toggle_item(item, enable);
        }
        if let Some(item) = remove_req {
            self.pending_remove = Some(item);
        }

        // Confirmation Modal for deletion
        let modal_open = self.pending_remove.is_some();
        let mut confirmed: Option<StartupItem> = None;
        let mut close_modal = false;
        if let Some(outcome) = glass_modal_frame(
            ui.ctx(),
            ctx.theme,
            Id::new("startup_remove_modal"),
            430.0,
            modal_open,
            |ui| {
                let theme = &*ctx.theme;
                if let Some(ref item) = self.pending_remove {
                    ui.label(
                        egui::RichText::new(if is_ru {
                            "Удалить элемент автозагрузки?"
                        } else {
                            "Delete Startup Entry?"
                        })
                        .font(fonts::bold(16.0))
                        .color(theme.text_primary()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(&item.name)
                            .font(fonts::semibold(14.0))
                            .color(theme.accent_text()),
                    );
                    ui.label(
                        egui::RichText::new(&item.location)
                            .font(fonts::mono(11.0))
                            .color(theme.text_muted()),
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
                                if is_ru { "Удалить" } else { "Delete" },
                                Some(Icon::Trash),
                                ButtonVariant::Danger,
                            )
                            .clicked()
                            {
                                confirmed = Some(item.clone());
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
            self.pending_remove = None;
        }
        if let Some(item) = confirmed {
            self.remove_item(item, is_ru);
        }
    }
}
