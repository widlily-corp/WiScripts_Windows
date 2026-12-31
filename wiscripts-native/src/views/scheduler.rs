//! Native Liquid Glass Task Scheduler view (`scheduler`).
//!
//! Virtualized list of real Windows scheduled tasks from `wiscripts_windows_lib::scheduler`
//! with search, All/Enabled/Disabled/Microsoft filters, Run Now, and enable/disable switches.

use egui::{Align, Id, Layout, ScrollArea, Ui};
use wiscripts_windows_lib::runner::ExecutionSummary;
use wiscripts_windows_lib::scheduler::{
    get_scheduled_tasks, run_scheduled_task, toggle_scheduled_task, ScheduledTaskItem,
};

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_info_bar, glass_badge, glass_button, glass_button_enabled, glass_card,
    glass_list_row, glass_modal_frame, glass_pill_toggle, glass_search_input, glass_switch,
    loading_shimmer, unified_kpi_strip, BadgeTone, ButtonVariant, CardOptions, KpiCell,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TaskFilter {
    #[default]
    All,
    Enabled,
    Disabled,
    Microsoft,
}

/// Windows Task Scheduler manager backed by `wiscripts_windows_lib::scheduler`.
pub struct SchedulerView {
    initialized: bool,
    tasks_slot: PolledSlot<Vec<ScheduledTaskItem>>,
    action_slot: PolledSlot<ExecutionSummary>,
    action_label: String,
    search: String,
    filter: TaskFilter,
    dry_run: bool,
    pending_run: Option<ScheduledTaskItem>,
}

impl Default for SchedulerView {
    fn default() -> Self {
        Self {
            initialized: false,
            tasks_slot: PolledSlot::new(),
            action_slot: PolledSlot::new(),
            action_label: String::new(),
            search: String::new(),
            filter: TaskFilter::All,
            dry_run: false,
            pending_run: None,
        }
    }
}

fn is_microsoft_task(task: &ScheduledTaskItem) -> bool {
    task.task_path.to_ascii_lowercase().starts_with("\\microsoft")
        || task.author.to_ascii_lowercase().contains("microsoft")
}

impl SchedulerView {
    fn refresh(&mut self) {
        self.tasks_slot.start(|| {
            let runner = backend::real_runner();
            get_scheduled_tasks(&runner).map_err(|e| e.to_string())
        });
    }

    fn toggle_task(&mut self, task: ScheduledTaskItem, enable: bool) {
        if self.action_slot.in_flight {
            return;
        }
        let dry = self.dry_run;
        let name = task.task_name;
        let path = task.task_path;
        self.action_label = format!("{name} → {}", if enable { "ON" } else { "OFF" });
        self.action_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                toggle_scheduled_task(&runner, &name, &path, enable).map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                toggle_scheduled_task(&runner, &name, &path, enable).map_err(|e| e.to_string())
            }
        });
    }

    fn run_task(&mut self, task: ScheduledTaskItem, is_ru: bool) {
        if self.action_slot.in_flight {
            return;
        }
        let dry = self.dry_run;
        let name = task.task_name;
        let path = task.task_path;
        self.action_label = if is_ru {
            format!("Запуск: {name}")
        } else {
            format!("Run: {name}")
        };
        self.action_slot.start(move || {
            if dry {
                let runner = backend::dry_run_runner();
                run_scheduled_task(&runner, &name, &path).map_err(|e| e.to_string())
            } else {
                let runner = backend::real_runner();
                run_scheduled_task(&runner, &name, &path).map_err(|e| e.to_string())
            }
        });
    }

    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let is_ru = ctx.is_ru();
        if self.tasks_slot.poll() {
            if let Some(ref err) = self.tasks_slot.error {
                ctx.toast(
                    if is_ru { "Ошибка планировщика" } else { "Scheduler scan failed" },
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
                        if is_ru { "Задача обновлена" } else { "Task updated" }
                    } else if is_ru {
                        "Завершено с предупреждением"
                    } else {
                        "Finished with warning"
                    },
                    label,
                    if summary.success { BadgeTone::Success } else { BadgeTone::Warning },
                );
                if summary.success {
                    self.refresh();
                }
            } else if let Some(err) = self.action_slot.error.take() {
                ctx.toast(
                    if is_ru { "Ошибка задачи" } else { "Task action failed" },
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
                    "Для управления системными задачами Microsoft требуются права администратора."
                } else {
                    "Managing system Microsoft tasks requires Administrator privileges."
                },
                Some(if is_ru { "Запустить от администратора" } else { "Relaunch as admin" }),
            );
            if relaunch {
                ctx.request_relaunch_admin();
            }
            ui.add_space(10.0);
        }

        let (total, enabled_n, disabled_n, ms_n) = match self.tasks_slot.data {
            Some(ref tasks) => {
                let en = tasks.iter().filter(|t| t.enabled).count();
                let ms = tasks.iter().filter(|t| is_microsoft_task(t)).count();
                (tasks.len(), en, tasks.len().saturating_sub(en), ms)
            }
            None => (0, 0, 0, 0),
        };

        {
            let theme = &*ctx.theme;
            let total_s = total.to_string();
            let en_s = enabled_n.to_string();
            let dis_s = disabled_n.to_string();
            let ms_s = ms_n.to_string();
            let ratio = if total > 0 { Some(enabled_n as f32 / total as f32) } else { None };
            unified_kpi_strip(
                ui,
                theme,
                &[
                    KpiCell {
                        label: if is_ru { "Всего задач" } else { "Total Tasks" },
                        top_right: "COM",
                        value: &total_s,
                        unit: "",
                        sub: "ITaskService",
                        progress: None,
                        accent: false,
                    },
                    KpiCell {
                        label: if is_ru { "Включено" } else { "Enabled" },
                        top_right: if is_ru { "Активны" } else { "Active" },
                        value: &en_s,
                        unit: "",
                        sub: if is_ru { "Готовы к запуску" } else { "Ready to run" },
                        progress: ratio,
                        accent: true,
                    },
                    KpiCell {
                        label: if is_ru { "Отключено" } else { "Disabled" },
                        top_right: if is_ru { "Пауза" } else { "Paused" },
                        value: &dis_s,
                        unit: "",
                        sub: if is_ru { "Остановлено" } else { "Inactive" },
                        progress: None,
                        accent: false,
                    },
                    KpiCell {
                        label: "Microsoft",
                        top_right: if is_ru { "Система" } else { "System" },
                        value: &ms_s,
                        unit: "",
                        sub: if is_ru { "Системные задачи" } else { "Built-in tasks" },
                        progress: None,
                        accent: false,
                    },
                ],
            );
        }

        ui.add_space(10.0);

        let mut do_refresh = false;
        let mut toggle_req: Option<(ScheduledTaskItem, bool)> = None;
        let mut run_req: Option<ScheduledTaskItem> = None;

        {
            let theme = &*ctx.theme;
            glass_card(ui, theme, CardOptions::elevated().with_padding(14.0, 14.0), |ui| {
                ui.horizontal_wrapped(|ui| {
                    glass_search_input(
                        ui,
                        theme,
                        &mut self.search,
                        if is_ru { "Поиск задач..." } else { "Search tasks..." },
                        None,
                        (ui.available_width() * 0.30).clamp(150.0, 260.0),
                    );
                    for (mode, label) in [
                        (TaskFilter::All, if is_ru { "Все" } else { "All" }),
                        (TaskFilter::Enabled, if is_ru { "Включённые" } else { "Enabled" }),
                        (TaskFilter::Disabled, if is_ru { "Отключённые" } else { "Disabled" }),
                        (TaskFilter::Microsoft, "Microsoft"),
                    ] {
                        if glass_pill_toggle(ui, theme, label, self.filter == mode, None).clicked() {
                            self.filter = mode;
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button_enabled(
                            ui,
                            theme,
                            if is_ru { "Обновить" } else { "Refresh" },
                            Some(Icon::Refresh),
                            ButtonVariant::Secondary,
                            !self.tasks_slot.in_flight,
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

                if self.tasks_slot.in_flight && self.tasks_slot.data.is_none() {
                    for _ in 0..7 {
                        loading_shimmer(ui, theme, 54.0, 10);
                        ui.add_space(6.0);
                    }
                    return;
                }

                let Some(ref tasks) = self.tasks_slot.data else {
                    empty_state(
                        ui,
                        theme,
                        Icon::Clock,
                        if is_ru { "Нет задач" } else { "No tasks loaded" },
                        if is_ru { "Нажмите «Обновить»." } else { "Click Refresh." },
                    );
                    return;
                };

                let q = self.search.trim().to_lowercase();
                let filtered: Vec<&ScheduledTaskItem> = tasks
                    .iter()
                    .filter(|t| {
                        match self.filter {
                            TaskFilter::All => {}
                            TaskFilter::Enabled => {
                                if !t.enabled {
                                    return false;
                                }
                            }
                            TaskFilter::Disabled => {
                                if t.enabled {
                                    return false;
                                }
                            }
                            TaskFilter::Microsoft => {
                                if !is_microsoft_task(t) {
                                    return false;
                                }
                            }
                        }
                        if q.is_empty() {
                            return true;
                        }
                        t.task_name.to_lowercase().contains(&q)
                            || t.task_path.to_lowercase().contains(&q)
                            || t.action_summary.to_lowercase().contains(&q)
                            || t.author.to_lowercase().contains(&q)
                    })
                    .collect();

                if filtered.is_empty() {
                    empty_state(
                        ui,
                        theme,
                        Icon::Search,
                        if is_ru { "Задачи не найдены" } else { "No matching tasks" },
                        if is_ru {
                            "Измените фильтр или поисковый запрос."
                        } else {
                            "Try another filter or search query."
                        },
                    );
                    return;
                }

                let busy = self.action_slot.in_flight;
                let row_h = 68.0;
                ScrollArea::vertical()
                    .id_salt("scheduler_rows")
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, filtered.len(), |ui, range| {
                        for idx in range {
                            let task = filtered[idx];
                            let state_tone = match task.state.to_ascii_lowercase().as_str() {
                                "running" => BadgeTone::Info,
                                "ready" => BadgeTone::Success,
                                "disabled" => BadgeTone::Neutral,
                                _ => BadgeTone::Warning,
                            };
                            glass_list_row(ui, theme, idx, row_h - 6.0, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_max_width((ui.available_width() - 160.0).max(220.0));
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(&task.task_name)
                                                    .font(fonts::semibold(13.0))
                                                    .color(theme.text_primary()),
                                            );
                                            ui.add_space(8.0);
                                            glass_badge(ui, theme, &task.state, state_tone);
                                            if !task.trigger_type.is_empty() {
                                                ui.add_space(4.0);
                                                glass_badge(
                                                    ui,
                                                    theme,
                                                    &task.trigger_type,
                                                    BadgeTone::Neutral,
                                                );
                                            }
                                        });
                                        if !task.task_path.trim().is_empty()
                                            && task.task_path.trim() != "\\"
                                        {
                                            ui.label(
                                                egui::RichText::new(&task.task_path)
                                                    .font(fonts::mono(10.6))
                                                    .color(theme.accent_text()),
                                            );
                                        }
                                        ui.label(
                                            egui::RichText::new(&task.action_summary)
                                                .font(fonts::regular(11.0))
                                                .color(theme.text_muted()),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let mut enabled = task.enabled;
                                        let sw = glass_switch(ui, theme, &mut enabled);
                                        if sw.changed() && !busy {
                                            toggle_req = Some((task.clone(), enabled));
                                        }
                                        ui.add_space(6.0);
                                        if glass_button_enabled(
                                            ui,
                                            theme,
                                            if is_ru { "Запуск" } else { "Run" },
                                            Some(Icon::Play),
                                            ButtonVariant::Secondary,
                                            !busy && task.enabled,
                                        )
                                        .clicked()
                                        {
                                            run_req = Some(task.clone());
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
        if let Some((task, enable)) = toggle_req {
            self.toggle_task(task, enable);
        }
        if let Some(task) = run_req {
            if self.dry_run {
                self.run_task(task, is_ru);
            } else {
                self.pending_run = Some(task);
            }
        }

        // Confirmation Modal for live scheduled task run
        let modal_open = self.pending_run.is_some();
        let mut confirmed_run: Option<ScheduledTaskItem> = None;
        let mut close_modal = false;
        if let Some(outcome) = glass_modal_frame(
            ui.ctx(),
            ctx.theme,
            Id::new("scheduler_run_confirm_modal"),
            450.0,
            modal_open,
            |ui| {
                let theme = &*ctx.theme;
                if let Some(ref task) = self.pending_run {
                    ui.label(
                        egui::RichText::new(if is_ru {
                            "Запустить задачу планировщика?"
                        } else {
                            "Run Scheduled Task Now?"
                        })
                        .font(fonts::bold(16.0))
                        .color(theme.text_primary()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(&task.task_name)
                            .font(fonts::semibold(13.5))
                            .color(theme.accent_text()),
                    );
                    ui.label(
                        egui::RichText::new(&task.task_path)
                            .font(fonts::mono(10.8))
                            .color(theme.text_muted()),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&task.action_summary)
                                .font(fonts::regular(11.8))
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
                                if is_ru { "Запустить" } else { "Run Now" },
                                Some(Icon::Play),
                                ButtonVariant::Primary,
                            )
                            .clicked()
                            {
                                confirmed_run = Some(task.clone());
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
            self.pending_run = None;
        }
        if let Some(task) = confirmed_run {
            self.run_task(task, is_ru);
        }
    }
}
