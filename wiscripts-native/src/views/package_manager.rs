//! Native Liquid Glass Package Manager view (`package_manager`).
//!
//! Switches cleanly between:
//! - **Winget**: live search, Install, and Update via `wiscripts_windows_lib::packages`.
//! - **UWP Apps**: installed Appx inventory with framework toggle and modal-confirmed removal.

use egui::{Align, Id, Layout, ScrollArea, Ui};
use wiscripts_windows_lib::packages::{
    get_uwp_apps, remove_uwp_app, winget_install, winget_search, winget_update, UwpAppInfo,
    WingetPackage,
};
use wiscripts_windows_lib::runner::ExecutionSummary;

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, glass_badge, glass_button, glass_button_enabled, glass_card, glass_list_row,
    glass_modal_frame, glass_search_input, glass_switch, glass_table_header, loading_shimmer,
    segmented_control, BadgeTone, ButtonVariant, CardOptions,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PackageMode {
    #[default]
    Winget,
    Uwp,
}

/// Winget & UWP package manager backed by `wiscripts_windows_lib::packages`.
pub struct PackageManagerView {
    mode: PackageMode,
    dry_run: bool,
    winget_query: String,
    winget_slot: PolledSlot<Vec<WingetPackage>>,
    action_slot: PolledSlot<ExecutionSummary>,
    action_label: String,
    uwp_loaded_once: bool,
    uwp_slot: PolledSlot<Vec<UwpAppInfo>>,
    uwp_filter: String,
    show_frameworks: bool,
    pending_uwp_remove: Option<UwpAppInfo>,
    last_progress: Option<String>,
    seen_event_count: usize,
}

impl Default for PackageManagerView {
    fn default() -> Self {
        Self {
            mode: PackageMode::Winget,
            dry_run: false,
            winget_query: String::new(),
            winget_slot: PolledSlot::new(),
            action_slot: PolledSlot::new(),
            action_label: String::new(),
            uwp_loaded_once: false,
            uwp_slot: PolledSlot::new(),
            uwp_filter: String::new(),
            show_frameworks: false,
            pending_uwp_remove: None,
            last_progress: None,
            seen_event_count: 0,
        }
    }
}

impl PackageManagerView {
    fn start_winget_search(&mut self) {
        let query = self.winget_query.trim().to_string();
        if query.is_empty() || self.winget_slot.in_flight {
            return;
        }
        let dry = self.dry_run;
        self.winget_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                winget_search(&runner, &query).map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                winget_search(&runner, &query).map_err(|e| e.to_string())
            }
        });
    }

    fn start_uwp_refresh(&mut self) {
        if self.uwp_slot.in_flight {
            return;
        }
        let dry = self.dry_run;
        self.uwp_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                get_uwp_apps(&runner).map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                get_uwp_apps(&runner).map_err(|e| e.to_string())
            }
        });
    }

    fn start_winget_install(&mut self, ctx: &ViewContext<'_>, pkg_id: String, name: String) {
        if self.action_slot.in_flight {
            return;
        }
        let app = ctx.event_handle();
        let dry = self.dry_run;
        self.action_label = if ctx.is_ru() {
            format!("Установка: {name}")
        } else {
            format!("Install: {name}")
        };
        self.last_progress = None;
        self.seen_event_count = ctx.recent_events.len();
        self.action_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                winget_install(Some(&app), &runner, &pkg_id, true).map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                winget_install(Some(&app), &runner, &pkg_id, false).map_err(|e| e.to_string())
            }
        });
    }

    fn start_winget_update(&mut self, ctx: &ViewContext<'_>, pkg_id: String, name: String) {
        if self.action_slot.in_flight {
            return;
        }
        let app = ctx.event_handle();
        let dry = self.dry_run;
        self.action_label = if ctx.is_ru() {
            format!("Обновление: {name}")
        } else {
            format!("Update: {name}")
        };
        self.last_progress = None;
        self.seen_event_count = ctx.recent_events.len();
        self.action_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                winget_update(Some(&app), &runner, &pkg_id, true).map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                winget_update(Some(&app), &runner, &pkg_id, false).map_err(|e| e.to_string())
            }
        });
    }

    fn confirm_remove_uwp(&mut self, ctx: &ViewContext<'_>, uwp: UwpAppInfo) {
        if self.action_slot.in_flight {
            return;
        }
        let app = ctx.event_handle();
        let dry = self.dry_run;
        let full_name = uwp.package_full_name.clone();
        self.action_label = if ctx.is_ru() {
            format!("Удаление UWP: {}", uwp.name)
        } else {
            format!("Remove UWP: {}", uwp.name)
        };
        self.last_progress = None;
        self.seen_event_count = ctx.recent_events.len();
        self.action_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                remove_uwp_app(Some(&app), &runner, &full_name, true).map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                remove_uwp_app(Some(&app), &runner, &full_name, false).map_err(|e| e.to_string())
            }
        });
    }

    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let is_ru = ctx.is_ru();

        if ctx.recent_events.len() < self.seen_event_count {
            self.seen_event_count = 0;
        }
        if self.action_slot.in_flight {
            for ev in &ctx.recent_events[self.seen_event_count..] {
                if ev.event == "task-progress" {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&ev.payload_json) {
                        if let Some(msg) = v.get("message").and_then(|m| m.as_str()) {
                            self.last_progress = Some(msg.to_string());
                        }
                    }
                }
            }
        }
        self.seen_event_count = ctx.recent_events.len();

        if self.winget_slot.poll() {
            if let Some(ref err) = self.winget_slot.error {
                ctx.toast(
                    if is_ru { "Ошибка поиска Winget" } else { "Winget search error" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }
        if self.uwp_slot.poll() {
            if let Some(ref err) = self.uwp_slot.error {
                ctx.toast(
                    if is_ru { "Ошибка списка UWP" } else { "UWP list error" },
                    err.clone(),
                    BadgeTone::Danger,
                );
            }
        }
        if self.action_slot.poll() {
            let label = std::mem::take(&mut self.action_label);
            self.last_progress = None;
            if let Some(summary) = self.action_slot.data.take() {
                ctx.toast(
                    if summary.success {
                        if is_ru { "Операция выполнена" } else { "Operation succeeded" }
                    } else if is_ru {
                        "Операция завершилась с ошибками"
                    } else {
                        "Operation finished with warnings"
                    },
                    format!(
                        "{label} ({} {})",
                        summary.total_duration_ms,
                        if is_ru { "мс" } else { "ms" }
                    ),
                    if summary.success { BadgeTone::Success } else { BadgeTone::Warning },
                );
                if matches!(self.mode, PackageMode::Uwp) && summary.success {
                    self.start_uwp_refresh();
                }
            } else if let Some(err) = self.action_slot.error.take() {
                ctx.toast(
                    if is_ru { "Ошибка операции" } else { "Operation failed" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        self.poll_all(ctx);
        let is_ru = ctx.is_ru();

        // Top Mode Bar (compact Pure Mica)
        let prev_mode = self.mode;
        {
            let theme = &*ctx.theme;
            glass_card(ui, theme, CardOptions::elevated().with_padding(14.0, 10.0), |ui| {
                ui.horizontal_wrapped(|ui| {
                    segmented_control(
                        ui,
                        theme,
                        ui.id().with("pkg_mode_seg"),
                        &[
                            (PackageMode::Winget, "Winget"),
                            (PackageMode::Uwp, if is_ru { "UWP приложения" } else { "UWP Apps" }),
                        ],
                        &mut self.mode,
                    );

                    if self.action_slot.in_flight {
                        let msg = self
                            .last_progress
                            .as_deref()
                            .unwrap_or(self.action_label.as_str());
                        glass_badge(ui, theme, msg, BadgeTone::Info);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("Dry-Run")
                                .font(fonts::semibold(12.0))
                                .color(theme.text_secondary()),
                        );
                        ui.add_space(8.0);
                        glass_switch(ui, theme, &mut self.dry_run);
                    });
                });
            });
        }

        if self.mode == PackageMode::Uwp && (!self.uwp_loaded_once || prev_mode != self.mode && self.uwp_slot.data.is_none()) {
            self.uwp_loaded_once = true;
            self.start_uwp_refresh();
        }

        ui.add_space(10.0);

        match self.mode {
            PackageMode::Winget => self.render_winget_tab(ui, ctx, is_ru),
            PackageMode::Uwp => self.render_uwp_tab(ui, ctx, is_ru),
        }

        // Confirmation Modal for UWP removal
        let modal_open = self.pending_uwp_remove.is_some();
        let mut do_remove: Option<UwpAppInfo> = None;
        let mut close_modal = false;
        if let Some(outcome) = glass_modal_frame(
            ui.ctx(),
            ctx.theme,
            Id::new("uwp_remove_modal"),
            440.0,
            modal_open,
            |ui| {
                let theme = &*ctx.theme;
                if let Some(ref target) = self.pending_uwp_remove {
                    ui.label(
                        egui::RichText::new(if is_ru {
                            "Удалить UWP-приложение?"
                        } else {
                            "Remove UWP Application?"
                        })
                        .font(fonts::bold(16.0))
                        .color(theme.text_primary()),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(&target.name)
                            .font(fonts::semibold(14.0))
                            .color(theme.accent_text()),
                    );
                    ui.label(
                        egui::RichText::new(&target.package_full_name)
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
                                if is_ru { "Удалить" } else { "Remove" },
                                Some(Icon::Trash),
                                ButtonVariant::Danger,
                            )
                            .clicked()
                            {
                                do_remove = Some(target.clone());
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
            self.pending_uwp_remove = None;
        }
        if let Some(target) = do_remove {
            self.confirm_remove_uwp(ctx, target);
        }
    }

    fn render_winget_tab(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>, is_ru: bool) {
        let mut do_search = false;
        let mut pending_install: Option<(String, String)> = None;
        let mut pending_update: Option<(String, String)> = None;

        let theme = &*ctx.theme;
        glass_card(ui, theme, CardOptions::elevated().with_padding(14.0, 14.0), |ui| {
            ui.horizontal(|ui| {
                let sw = (ui.available_width() - 134.0).max(160.0);
                let resp = glass_search_input(
                    ui,
                    theme,
                    &mut self.winget_query,
                    if is_ru {
                        "Поиск пакетов winget (7zip, vscode, vlc)..."
                    } else {
                        "Search winget packages (e.g. 7zip, vscode, vlc)..."
                    },
                    None,
                    sw,
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    do_search = true;
                }
                ui.add_space(8.0);
                if glass_button_enabled(
                    ui,
                    theme,
                    if is_ru { "Найти" } else { "Search" },
                    Some(Icon::Search),
                    ButtonVariant::Primary,
                    !self.winget_slot.in_flight && !self.winget_query.trim().is_empty(),
                )
                .clicked()
                {
                    do_search = true;
                }
            });

            ui.add_space(10.0);

            if self.winget_slot.in_flight {
                for _ in 0..6 {
                    loading_shimmer(ui, theme, 42.0, 10);
                    ui.add_space(6.0);
                }
                return;
            }

            let Some(ref pkgs) = self.winget_slot.data else {
                empty_state(
                    ui,
                    theme,
                    Icon::Package,
                    if is_ru { "Поиск пакетов Winget" } else { "Winget Package Search" },
                    if is_ru {
                        "Введите название программы выше и нажмите «Найти»."
                    } else {
                        "Enter a package name above and click Search."
                    },
                );
                return;
            };

            if pkgs.is_empty() {
                empty_state(
                    ui,
                    theme,
                    Icon::Search,
                    if is_ru { "Пакеты не найдены" } else { "No packages found" },
                    if is_ru {
                        "Попробуйте уточнить запрос."
                    } else {
                        "Try refining your search query."
                    },
                );
                return;
            }

            let weights = [0.30_f32, 0.30, 0.14, 0.26];
            glass_table_header(
                ui,
                theme,
                &[
                    (if is_ru { "Название" } else { "Name" }, weights[0]),
                    ("ID", weights[1]),
                    (if is_ru { "Версия" } else { "Version" }, weights[2]),
                    (if is_ru { "Действия" } else { "Actions" }, weights[3]),
                ],
            );
            ui.add_space(6.0);

            let busy = self.action_slot.in_flight;
            let row_h = 52.0;
            ScrollArea::vertical()
                .id_salt("winget_results_scroll")
                .auto_shrink([false, true])
                .max_height((ui.available_height() - 8.0).max(200.0))
                .show(ui, |ui| {
                    for (idx, pkg) in pkgs.iter().enumerate() {
                        glass_list_row(ui, theme, idx, row_h - 6.0, |ui| {
                            let row_w = ui.available_width();
                            let (full_rect, _) =
                                ui.allocate_exact_size(egui::vec2(row_w, 36.0), egui::Sense::hover());
                            let gap = 8.0;
                            let total_gaps = gap * 3.0;
                            let usable = (full_rect.width() - total_gaps).max(100.0);
                            let mut x = full_rect.left();
                            let col_rects: [egui::Rect; 4] = std::array::from_fn(|i| {
                                let w = usable * weights[i];
                                let r = egui::Rect::from_min_size(
                                    egui::pos2(x, full_rect.top()),
                                    egui::vec2(w, full_rect.height()),
                                );
                                x += w + gap;
                                r
                            });

                            // Col 0: Name
                            ui.allocate_new_ui(
                                egui::UiBuilder::new()
                                    .max_rect(col_rects[0])
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    ui.set_clip_rect(col_rects[0]);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&pkg.name)
                                                .font(fonts::semibold(13.0))
                                                .color(theme.text_primary()),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&pkg.name);
                                },
                            );

                            // Col 1: ID
                            ui.allocate_new_ui(
                                egui::UiBuilder::new()
                                    .max_rect(col_rects[1])
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    ui.set_clip_rect(col_rects[1]);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&pkg.id)
                                                .font(fonts::mono(11.0))
                                                .color(theme.text_muted()),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&pkg.id);
                                },
                            );

                            // Col 2: Version
                            ui.allocate_new_ui(
                                egui::UiBuilder::new()
                                    .max_rect(col_rects[2])
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| {
                                    ui.set_clip_rect(col_rects[2]);
                                    glass_badge(ui, theme, &pkg.version, BadgeTone::Info);
                                },
                            );

                            // Col 3: Actions
                            ui.allocate_new_ui(
                                egui::UiBuilder::new()
                                    .max_rect(col_rects[3])
                                    .layout(Layout::right_to_left(Align::Center)),
                                |ui| {
                                    ui.set_clip_rect(col_rects[3]);
                                    if glass_button_enabled(
                                        ui,
                                        theme,
                                        if is_ru { "Обновить" } else { "Update" },
                                        Some(Icon::Refresh),
                                        ButtonVariant::Secondary,
                                        !busy,
                                    )
                                    .clicked()
                                    {
                                        pending_update = Some((pkg.id.clone(), pkg.name.clone()));
                                    }
                                    ui.add_space(6.0);
                                    if glass_button_enabled(
                                        ui,
                                        theme,
                                        if is_ru { "Установить" } else { "Install" },
                                        Some(Icon::Download),
                                        ButtonVariant::Primary,
                                        !busy,
                                    )
                                    .clicked()
                                    {
                                        pending_install = Some((pkg.id.clone(), pkg.name.clone()));
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                    }
                });
        });

        if do_search {
            self.start_winget_search();
        }
        if let Some((id, name)) = pending_install {
            self.start_winget_install(ctx, id, name);
        }
        if let Some((id, name)) = pending_update {
            self.start_winget_update(ctx, id, name);
        }
    }

    fn render_uwp_tab(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>, is_ru: bool) {
        let mut do_refresh = false;
        let mut ask_remove: Option<UwpAppInfo> = None;

        let theme = &*ctx.theme;
        glass_card(ui, theme, CardOptions::elevated().with_padding(14.0, 14.0), |ui| {
            ui.horizontal_wrapped(|ui| {
                glass_search_input(
                    ui,
                    theme,
                    &mut self.uwp_filter,
                    if is_ru { "Фильтр UWP приложений..." } else { "Filter UWP apps..." },
                    None,
                    (ui.available_width() * 0.48).clamp(180.0, 360.0),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(if is_ru { "Фреймворки" } else { "Frameworks" })
                        .font(fonts::regular(12.0))
                        .color(theme.text_secondary()),
                );
                glass_switch(ui, theme, &mut self.show_frameworks);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button_enabled(
                        ui,
                        theme,
                        if is_ru { "Обновить" } else { "Refresh" },
                        Some(Icon::Refresh),
                        ButtonVariant::Secondary,
                        !self.uwp_slot.in_flight,
                    )
                    .clicked()
                    {
                        do_refresh = true;
                    }
                });
            });

            ui.add_space(10.0);

            if self.uwp_slot.in_flight && self.uwp_slot.data.is_none() {
                for _ in 0..7 {
                    loading_shimmer(ui, theme, 44.0, 10);
                    ui.add_space(6.0);
                }
                return;
            }

            let Some(ref apps) = self.uwp_slot.data else {
                empty_state(
                    ui,
                    theme,
                    Icon::Package,
                    if is_ru { "Нет данных UWP" } else { "No UWP data" },
                    if is_ru {
                        "Нажмите «Обновить» для сканирования пакетов."
                    } else {
                        "Click Refresh to scan installed packages."
                    },
                );
                return;
            };

            let q = self.uwp_filter.trim().to_lowercase();
            let filtered: Vec<&UwpAppInfo> = apps
                .iter()
                .filter(|a| {
                    if !self.show_frameworks && a.is_framework {
                        return false;
                    }
                    if q.is_empty() {
                        return true;
                    }
                    a.name.to_lowercase().contains(&q)
                        || a.package_full_name.to_lowercase().contains(&q)
                })
                .collect();

            ui.label(
                egui::RichText::new(if is_ru {
                    format!("Показано: {} из {}", filtered.len(), apps.len())
                } else {
                    format!("Showing: {} of {}", filtered.len(), apps.len())
                })
                .font(fonts::regular(11.5))
                .color(theme.text_muted()),
            );
            ui.add_space(6.0);

            let busy = self.action_slot.in_flight;
            let row_h = 56.0;
            ScrollArea::vertical()
                .id_salt("uwp_list_scroll")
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
                                        if app.is_framework {
                                            glass_badge(ui, theme, "Framework", BadgeTone::Warning);
                                        }
                                    });
                                    ui.label(
                                        egui::RichText::new(&app.package_full_name)
                                            .font(fonts::mono(10.6))
                                            .color(theme.text_muted()),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glass_button_enabled(
                                        ui,
                                        theme,
                                        if is_ru { "Удалить" } else { "Remove" },
                                        Some(Icon::Trash),
                                        ButtonVariant::Danger,
                                        !busy && !app.is_framework,
                                    )
                                    .clicked()
                                    {
                                        ask_remove = Some(app.clone());
                                    }
                                });
                            });
                        });
                    }
                });
        });

        if do_refresh {
            self.start_uwp_refresh();
        }
        if let Some(app) = ask_remove {
            self.pending_uwp_remove = Some(app);
        }
    }
}
