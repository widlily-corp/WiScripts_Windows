//! Native Liquid Glass Application Uninstaller view (`app_uninstaller`).
//!
//! Virtualized table of Win32 installed programs from `wiscripts_windows_lib::uninstaller`
//! with search, sorting (Name/Size/Publisher), ghost-entry detection, and confirmation modals.

use egui::{Align, Id, Layout, ScrollArea, Ui};
use wiscripts_windows_lib::uninstaller::{
    get_installed_apps, remove_installed_app_entry, uninstall_app, InstalledApp,
};

use crate::backend::PolledSlot;
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, glass_badge, glass_button, glass_button_enabled, glass_card, glass_list_row,
    glass_modal_frame, glass_search_input, glass_switch, loading_shimmer,
    segmented_control, unified_kpi_strip, BadgeTone, ButtonVariant, CardOptions, KpiCell,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SortMode {
    #[default]
    Name,
    Size,
    Publisher,
}

#[derive(Clone, Debug)]
enum ConfirmAction {
    Uninstall(InstalledApp),
    RemoveEntry(InstalledApp),
}

/// Installed Win32 programs uninstaller backed by `wiscripts_windows_lib::uninstaller`.
pub struct AppUninstallerView {
    initialized: bool,
    apps_slot: PolledSlot<Vec<InstalledApp>>,
    action_slot: PolledSlot<String>,
    search: String,
    sort_mode: SortMode,
    show_system: bool,
    only_ghosts: bool,
    dry_run: bool,
    confirm_action: Option<ConfirmAction>,
}

impl Default for AppUninstallerView {
    fn default() -> Self {
        Self {
            initialized: false,
            apps_slot: PolledSlot::new(),
            action_slot: PolledSlot::new(),
            search: String::new(),
            sort_mode: SortMode::Name,
            show_system: false,
            only_ghosts: false,
            dry_run: false,
            confirm_action: None,
        }
    }
}

fn format_size_kb(kb: Option<u64>, is_ru: bool) -> String {
    let Some(v) = kb else {
        return "—".to_string();
    };
    if v >= 1024 * 1024 {
        format!(
            "{:.2} {}",
            v as f64 / (1024.0 * 1024.0),
            if is_ru { "ГБ" } else { "GB" }
        )
    } else if v >= 1024 {
        format!("{:.1} {}", v as f64 / 1024.0, if is_ru { "МБ" } else { "MB" })
    } else {
        format!("{v} {}", if is_ru { "КБ" } else { "KB" })
    }
}

impl AppUninstallerView {
    fn refresh(&mut self) {
        self.apps_slot
            .start(|| get_installed_apps().map_err(|e| e.to_string()));
    }

    fn execute_confirmed(&mut self, action: ConfirmAction, is_ru: bool) {
        let dry = self.dry_run;
        match action {
            ConfirmAction::Uninstall(app) => {
                let name = app.name.clone();
                self.action_slot.start(move || {
                    let summary = uninstall_app(&app, dry).map_err(|e| e.to_string())?;
                    if summary.success {
                        Ok(if is_ru {
                            format!("Удалено: {name} ({} мс)", summary.total_duration_ms)
                        } else {
                            format!("Uninstalled: {name} ({} ms)", summary.total_duration_ms)
                        })
                    } else {
                        Err(if is_ru {
                            format!("Деинсталлятор сообщил об ошибках: {name}")
                        } else {
                            format!("Uninstaller reported errors for {name}")
                        })
                    }
                });
            }
            ConfirmAction::RemoveEntry(app) => {
                let name = app.name.clone();
                let reg_path = app.registry_path.clone();
                self.action_slot.start(move || {
                    remove_installed_app_entry(&reg_path).map_err(|e| e.to_string())?;
                    Ok(if is_ru {
                        format!("Удалена запись реестра: {name}")
                    } else {
                        format!("Removed registry entry: {name}")
                    })
                });
            }
        }
    }

    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let is_ru = ctx.is_ru();
        if self.apps_slot.poll() {
            if let Some(ref err) = self.apps_slot.error {
                ctx.toast(
                    if is_ru { "Ошибка сканирования приложений" } else { "Scan failed" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }
        if self.action_slot.poll() {
            if let Some(msg) = self.action_slot.data.take() {
                ctx.toast(
                    if is_ru { "Готово" } else { "Done" },
                    msg,
                    BadgeTone::Success,
                );
                self.refresh();
            } else if let Some(err) = self.action_slot.error.take() {
                ctx.toast(
                    if is_ru { "Ошибка удаления" } else { "Uninstall failed" },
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
        let (total_count, total_gb, ghost_count) = match self.apps_slot.data {
            Some(ref apps) => {
                let kb: u64 = apps.iter().filter_map(|a| a.estimated_size_kb).sum();
                let ghosts = apps.iter().filter(|a| a.is_ghost).count();
                (apps.len(), kb as f64 / (1024.0 * 1024.0), ghosts)
            }
            None => (0, 0.0, 0),
        };

        // Top Unified Pure Mica KPI Strip
        {
            let theme = &*ctx.theme;
            let total_str = total_count.to_string();
            let size_str = format!("{total_gb:.1}");
            let ghost_str = ghost_count.to_string();
            unified_kpi_strip(
                ui,
                theme,
                &[
                    KpiCell {
                        label: if is_ru { "Всего программ" } else { "Installed Apps" },
                        top_right: if is_ru { "Реестр" } else { "Registry" },
                        value: &total_str,
                        unit: "",
                        sub: if is_ru { "Записи Uninstall" } else { "Uninstall keys" },
                        progress: None,
                        accent: false,
                    },
                    KpiCell {
                        label: if is_ru { "Оценочный размер" } else { "Estimated Size" },
                        top_right: if is_ru { "ГБ" } else { "GB" },
                        value: &size_str,
                        unit: if is_ru { "ГБ" } else { "GB" },
                        sub: if is_ru { "Суммарный объём" } else { "Combined footprint" },
                        progress: None,
                        accent: true,
                    },
                    KpiCell {
                        label: if is_ru { "Призрачные записи" } else { "Ghost Entries" },
                        top_right: if is_ru { "Очистка" } else { "Cleanup" },
                        value: &ghost_str,
                        unit: "",
                        sub: if is_ru { "Файлы не найдены" } else { "Missing install path" },
                        progress: None,
                        accent: false,
                    },
                ],
            );
        }

        ui.add_space(10.0);

        let mut do_refresh = false;
        let mut ask_action: Option<ConfirmAction> = None;

        // Controls & Virtualized Table
        {
            let theme = &*ctx.theme;
            glass_card(ui, theme, CardOptions::elevated().with_padding(14.0, 14.0), |ui| {
                ui.horizontal_wrapped(|ui| {
                    glass_search_input(
                        ui,
                        theme,
                        &mut self.search,
                        if is_ru { "Поиск программ..." } else { "Search applications..." },
                        None,
                        (ui.available_width() * 0.34).clamp(160.0, 280.0),
                    );
                    segmented_control(
                        ui,
                        theme,
                        ui.id().with("uninst_sort_seg"),
                        &[
                            (SortMode::Name, if is_ru { "Имя" } else { "Name" }),
                            (SortMode::Size, if is_ru { "Размер" } else { "Size" }),
                            (SortMode::Publisher, if is_ru { "Издатель" } else { "Publisher" }),
                        ],
                        &mut self.sort_mode,
                    );
                    if glass_button_enabled(
                        ui,
                        theme,
                        if is_ru { "Системные" } else { "System" },
                        if self.show_system { Some(Icon::Check) } else { None },
                        if self.show_system {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        true,
                    )
                    .clicked()
                    {
                        self.show_system = !self.show_system;
                    }
                    if glass_button_enabled(
                        ui,
                        theme,
                        if is_ru { "Призраки" } else { "Ghosts" },
                        Some(Icon::AlertTriangle),
                        if self.only_ghosts {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        },
                        true,
                    )
                    .clicked()
                    {
                        self.only_ghosts = !self.only_ghosts;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button_enabled(
                            ui,
                            theme,
                            if is_ru { "Обновить" } else { "Refresh" },
                            Some(Icon::Refresh),
                            ButtonVariant::Secondary,
                            !self.apps_slot.in_flight,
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

                if self.apps_slot.in_flight && self.apps_slot.data.is_none() {
                    for _ in 0..7 {
                        loading_shimmer(ui, theme, 48.0, 10);
                        ui.add_space(6.0);
                    }
                    return;
                }

                let Some(ref apps) = self.apps_slot.data else {
                    empty_state(
                        ui,
                        theme,
                        Icon::Trash,
                        if is_ru { "Список пуст" } else { "No apps loaded" },
                        if is_ru {
                            "Нажмите «Обновить» для чтения реестра."
                        } else {
                            "Click Refresh to scan installed software."
                        },
                    );
                    return;
                };

                let q = self.search.trim().to_lowercase();
                let mut filtered: Vec<&InstalledApp> = apps
                    .iter()
                    .filter(|a| {
                        if !self.show_system && a.is_system_component {
                            return false;
                        }
                        if self.only_ghosts && !a.is_ghost {
                            return false;
                        }
                        if q.is_empty() {
                            return true;
                        }
                        a.name.to_lowercase().contains(&q)
                            || a.publisher
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&q)
                    })
                    .collect();

                match self.sort_mode {
                    SortMode::Name => {
                        filtered.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                    }
                    SortMode::Size => filtered.sort_by(|a, b| {
                        b.estimated_size_kb
                            .unwrap_or(0)
                            .cmp(&a.estimated_size_kb.unwrap_or(0))
                    }),
                    SortMode::Publisher => filtered.sort_by(|a, b| {
                        a.publisher
                            .as_deref()
                            .unwrap_or("zzz")
                            .to_lowercase()
                            .cmp(&b.publisher.as_deref().unwrap_or("zzz").to_lowercase())
                    }),
                }

                if filtered.is_empty() {
                    empty_state(
                        ui,
                        theme,
                        Icon::Search,
                        if is_ru { "Ничего не найдено" } else { "No matching apps" },
                        if is_ru {
                            "Сбросьте фильтры или измените поиск."
                        } else {
                            "Adjust your filters or search text."
                        },
                    );
                    return;
                }

                let busy = self.action_slot.in_flight;
                let row_h = 62.0;
                ScrollArea::vertical()
                    .id_salt("uninstaller_rows")
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, filtered.len(), |ui, range| {
                        for idx in range {
                            let app = filtered[idx];
                            glass_list_row(ui, theme, idx, row_h - 6.0, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(&app.name)
                                                    .font(fonts::semibold(13.0))
                                                    .color(theme.text_primary()),
                                            );
                                            if let Some(ref ver) = app.version {
                                                glass_badge(ui, theme, ver, BadgeTone::Neutral);
                                            }
                                            if app.is_ghost {
                                                glass_badge(
                                                    ui,
                                                    theme,
                                                    if is_ru { "Призрак" } else { "Ghost" },
                                                    BadgeTone::Warning,
                                                );
                                            }
                                            if app.is_system_component {
                                                glass_badge(ui, theme, "SYS", BadgeTone::Info);
                                            }
                                        });
                                        ui.horizontal(|ui| {
                                            let pub_str = app.publisher.as_deref().unwrap_or("—");
                                            ui.label(
                                                egui::RichText::new(pub_str)
                                                    .font(fonts::regular(11.5))
                                                    .color(theme.text_muted()),
                                            );
                                            ui.add_space(10.0);
                                            ui.label(
                                                egui::RichText::new(format_size_kb(app.estimated_size_kb, is_ru))
                                                    .font(fonts::mono(11.2))
                                                    .color(theme.accent_text()),
                                            );
                                        });
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if glass_button_enabled(
                                            ui,
                                            theme,
                                            if is_ru { "Удалить запись" } else { "Remove Entry" },
                                            Some(Icon::Eraser),
                                            ButtonVariant::Ghost,
                                            !busy,
                                        )
                                        .clicked()
                                        {
                                            ask_action = Some(ConfirmAction::RemoveEntry(app.clone()));
                                        }
                                        if glass_button_enabled(
                                            ui,
                                            theme,
                                            if is_ru { "Удалить" } else { "Uninstall" },
                                            Some(Icon::Trash),
                                            ButtonVariant::Danger,
                                            !busy && app.uninstall_string.is_some(),
                                        )
                                        .clicked()
                                        {
                                            ask_action = Some(ConfirmAction::Uninstall(app.clone()));
                                        }
                                    });
                                });
                            });
                        }
                    });
            });
        }

        if do_refresh {
            self.refresh();
        }
        if let Some(action) = ask_action {
            self.confirm_action = Some(action);
        }

        // Safety Confirmation Modal
        let modal_open = self.confirm_action.is_some();
        let mut confirmed: Option<ConfirmAction> = None;
        let mut close_modal = false;
        if let Some(outcome) = glass_modal_frame(
            ui.ctx(),
            ctx.theme,
            Id::new("uninstaller_confirm_modal"),
            450.0,
            modal_open,
            |ui| {
                let theme = &*ctx.theme;
                if let Some(ref act) = self.confirm_action {
                    let (title, app, warn) = match act {
                        ConfirmAction::Uninstall(a) => (
                            if is_ru { "Запустить деинсталлятор?" } else { "Run Uninstaller?" },
                            a,
                            if is_ru {
                                "Будет выполнен штатный скрипт удаления программы."
                            } else {
                                "This launches the application's registered uninstaller."
                            },
                        ),
                        ConfirmAction::RemoveEntry(a) => (
                            if is_ru {
                                "Удалить запись из реестра?"
                            } else {
                                "Remove Registry Entry?"
                            },
                            a,
                            if is_ru {
                                "Файлы программы НЕ будут удалены — только запись в списке."
                            } else {
                                "Program files will NOT be deleted — only the Uninstall registry entry."
                            },
                        ),
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .font(fonts::bold(16.0))
                            .color(theme.text_primary()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(&app.name)
                            .font(fonts::semibold(14.0))
                            .color(theme.accent_text()),
                    );
                    ui.label(
                        egui::RichText::new(warn)
                            .font(fonts::regular(12.2))
                            .color(theme.text_secondary()),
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
                                if is_ru { "Подтвердить" } else { "Confirm" },
                                Some(Icon::Trash),
                                ButtonVariant::Danger,
                            )
                            .clicked()
                            {
                                confirmed = Some(act.clone());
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
            self.confirm_action = None;
        }
        if let Some(action) = confirmed {
            self.execute_confirmed(action, is_ru);
        }
    }
}
