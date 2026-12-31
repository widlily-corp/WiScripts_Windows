//! Process Resource Governor: priority, CPU affinity & working-set trim (Windows 11 Pure Mica).

use std::time::Duration;

use egui::{Align, CornerRadius, Id, Layout, RichText, ScrollArea, Stroke, TextEdit, Vec2};
use wiscripts_windows_lib::governor::{self, GovernorStatus, ResourceGovernorRule};

use crate::backend::PolledSlot;
use crate::fonts;
use crate::icons::Icon;
use crate::theme::GlassElevation;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, glass_badge, glass_button, glass_button_enabled, glass_card_simple,
    glass_list_row, glass_modal_frame, glass_pill_toggle, glass_search_input, glass_table_header,
    loading_shimmer, unified_kpi_strip, BadgeTone, ButtonVariant, KpiCell,
};

const PRIORITIES: &[&str] = &[
    "IDLE",
    "BELOW_NORMAL",
    "NORMAL",
    "ABOVE_NORMAL",
    "HIGH",
    "REALTIME",
];

pub struct GovernorView {
    status_slot: PolledSlot<GovernorStatus>,
    rules_slot: PolledSlot<Vec<ResourceGovernorRule>>,
    action_slot: PolledSlot<String>,
    form_process_name: String,
    form_priority: String,
    form_affinity_mask: String,
    form_auto_trim_mb: String,
    proc_search: String,
    max_proc_rows: usize,
    pending_delete_rule: Option<String>,
}

impl Default for GovernorView {
    fn default() -> Self {
        Self {
            status_slot: PolledSlot::new(),
            rules_slot: PolledSlot::new(),
            action_slot: PolledSlot::new(),
            form_process_name: String::new(),
            form_priority: "BELOW_NORMAL".to_string(),
            form_affinity_mask: "0x0000000F".to_string(),
            form_auto_trim_mb: String::new(),
            proc_search: String::new(),
            max_proc_rows: 60,
            pending_delete_rule: None,
        }
    }
}

impl GovernorView {
    fn refresh(&mut self) {
        self.status_slot.start(governor::get_governor_status);
        self.rules_slot.start(governor::list_active_rules);
    }

    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.status_slot.is_stale(Duration::from_secs(3)) {
            self.status_slot.start(governor::get_governor_status);
        }
        if self.rules_slot.is_stale(Duration::from_secs(5)) {
            self.rules_slot.start(governor::list_active_rules);
        }
        self.status_slot.poll();
        self.rules_slot.poll();

        if self.action_slot.poll() {
            if let Some(msg) = self.action_slot.data.take() {
                ctx.toast(
                    if ru { "Готово" } else { "Governor updated" },
                    msg,
                    BadgeTone::Success,
                );
                self.refresh();
            } else if let Some(err) = self.action_slot.error.clone() {
                ctx.toast(
                    if ru { "Ошибка Governor" } else { "Governor error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    fn priority_tone(prio: &str) -> BadgeTone {
        match prio.to_ascii_uppercase().as_str() {
            "IDLE" | "BELOW_NORMAL" => BadgeTone::Neutral,
            "NORMAL" => BadgeTone::Info,
            "ABOVE_NORMAL" => BadgeTone::Success,
            "HIGH" => BadgeTone::Warning,
            "REALTIME" => BadgeTone::Danger,
            _ => BadgeTone::Neutral,
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        self.poll_all(ctx);
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        let (rules_cnt, probalance_cnt, trimmed_mb, proc_cnt) = match &self.status_slot.data {
            Some(st) => (
                st.active_rules_count.to_string(),
                st.pro_balance_events_triggered.to_string(),
                st.total_memory_trimmed_mb.to_string(),
                st.managed_processes.len().to_string(),
            ),
            None => ("—".into(), "—".into(), "—".into(), "—".into()),
        };

        unified_kpi_strip(
            ui,
            &theme,
            &[
                KpiCell {
                    label: if ru { "Правила" } else { "Active rules" },
                    top_right: "",
                    value: &rules_cnt,
                    unit: "",
                    sub: if ru { "Постоянные политики" } else { "Persistent policies" },
                    progress: None,
                    accent: true,
                },
                KpiCell {
                    label: "ProBalance",
                    top_right: "",
                    value: &probalance_cnt,
                    unit: "",
                    sub: if ru { "Сглажено пиков CPU" } else { "Spikes smoothed" },
                    progress: None,
                    accent: false,
                },
                KpiCell {
                    label: if ru { "Освобождено" } else { "Trimmed RAM" },
                    top_right: "",
                    value: &trimmed_mb,
                    unit: "MB",
                    sub: if ru { "За сессию" } else { "Session total" },
                    progress: None,
                    accent: false,
                },
                KpiCell {
                    label: if ru { "Процессы" } else { "Processes" },
                    top_right: "",
                    value: &proc_cnt,
                    unit: "",
                    sub: if ru { "Под наблюдением" } else { "Tracked live" },
                    progress: None,
                    accent: false,
                },
            ],
        );

        ui.add_space(10.0);

        // Rule creation card
        glass_card_simple(ui, &theme, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if ru {
                        "Новое правило для процесса"
                    } else {
                        "Create process rule"
                    })
                    .font(fonts::semibold(14.0))
                    .color(theme.text_primary()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Обновить" } else { "Refresh" },
                        Some(Icon::Refresh),
                        ButtonVariant::Secondary,
                        !self.status_slot.in_flight,
                    )
                    .clicked()
                    {
                        self.refresh();
                    }
                });
            });
            ui.add_space(8.0);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if ru { "Имя процесса" } else { "Process name" })
                            .font(fonts::semibold(11.5))
                            .color(theme.text_muted()),
                    );
                    egui::Frame::new()
                        .fill(theme.well_fill())
                        .corner_radius(CornerRadius::same(4))
                        .stroke(Stroke::new(1.0, theme.outer_border(GlassElevation::Base)))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.form_process_name)
                                    .frame(false)
                                    .desired_width(180.0)
                                    .font(fonts::mono(12.0))
                                    .hint_text("chrome.exe"),
                            );
                        });
                });

                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if ru { "Маска ядер (hex)" } else { "CPU affinity (hex)" })
                            .font(fonts::semibold(11.5))
                            .color(theme.text_muted()),
                    );
                    egui::Frame::new()
                        .fill(theme.well_fill())
                        .corner_radius(CornerRadius::same(4))
                        .stroke(Stroke::new(1.0, theme.outer_border(GlassElevation::Base)))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.form_affinity_mask)
                                    .frame(false)
                                    .desired_width(120.0)
                                    .font(fonts::mono(12.0))
                                    .hint_text("0x000000FF"),
                            );
                        });
                });

                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if ru { "Авто-трим (МБ)" } else { "Auto-trim (MB)" })
                            .font(fonts::semibold(11.5))
                            .color(theme.text_muted()),
                    );
                    egui::Frame::new()
                        .fill(theme.well_fill())
                        .corner_radius(CornerRadius::same(4))
                        .stroke(Stroke::new(1.0, theme.outer_border(GlassElevation::Base)))
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.form_auto_trim_mb)
                                    .frame(false)
                                    .desired_width(96.0)
                                    .font(fonts::mono(12.0))
                                    .hint_text("1024"),
                            );
                        });
                });

                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if ru { "Пресеты ядер" } else { "Core presets" })
                            .font(fonts::semibold(11.5))
                            .color(theme.text_muted()),
                    );
                    ui.horizontal(|ui| {
                        for (lbl, mask) in [
                            ("0-1", "0x03"),
                            ("0-3", "0x0F"),
                            ("0-7", "0xFF"),
                            ("Even", "0x55"),
                        ] {
                            if glass_pill_toggle(
                                ui,
                                &theme,
                                lbl,
                                self.form_affinity_mask.eq_ignore_ascii_case(mask),
                                None,
                            )
                            .clicked()
                            {
                                self.form_affinity_mask = mask.to_string();
                            }
                        }
                    });
                });
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if ru { "Приоритет" } else { "Priority" })
                        .font(fonts::semibold(12.0))
                        .color(theme.text_secondary()),
                );
                ui.add_space(10.0);
                for &prio in PRIORITIES {
                    if glass_pill_toggle(ui, &theme, prio, self.form_priority == prio, None)
                        .clicked()
                    {
                        self.form_priority = prio.to_string();
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_save =
                        !self.form_process_name.trim().is_empty() && !self.action_slot.in_flight;
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Применить правило" } else { "Apply rule" },
                        Some(Icon::Plus),
                        ButtonVariant::Primary,
                        can_save,
                    )
                    .clicked()
                    {
                        let proc_name = self.form_process_name.trim().to_string();
                        let threshold = self.form_auto_trim_mb.trim().parse::<u64>().ok();
                        let rule = ResourceGovernorRule {
                            process_name: proc_name.clone(),
                            target_priority: self.form_priority.clone(),
                            core_affinity_mask: self.form_affinity_mask.trim().to_string(),
                            audio_endpoint_id: None,
                            auto_trim_memory_mb_threshold: threshold,
                        };
                        let msg_ok = if ru {
                            format!("Правило сохранено: {proc_name}")
                        } else {
                            format!("Rule applied: {proc_name}")
                        };
                        self.action_slot.start(move || {
                            governor::apply_process_governor_rule(rule).map(|_| msg_ok)
                        });
                    }
                });
            });
        });

        ui.add_space(10.0);

        let avail_h = (ui.available_height() - 8.0).max(220.0);
        ScrollArea::vertical()
            .id_salt("gov_mica_scroll")
            .max_height(avail_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Active Rules
                glass_card_simple(ui, &theme, |ui| {
                    ui.label(
                        RichText::new(if ru { "Активные правила" } else { "Active rules" })
                            .font(fonts::semibold(14.0))
                            .color(theme.text_primary()),
                    );
                    ui.add_space(8.0);
                    let rules = self.rules_slot.data.clone().unwrap_or_default();
                    if rules.is_empty() {
                        empty_state(
                            ui,
                            &theme,
                            Icon::Cpu,
                            if ru { "Правил пока нет" } else { "No active rules" },
                            if ru {
                                "Добавьте процесс выше или выберите из таблицы ниже"
                            } else {
                                "Add a process above or click '+ Rule' on any running process"
                            },
                        );
                    } else {
                        glass_table_header(
                            ui,
                            &theme,
                            &[
                                (if ru { "Процесс" } else { "Process" }, 0.30),
                                (if ru { "Приоритет" } else { "Priority" }, 0.22),
                                (if ru { "Маска ядер" } else { "Affinity" }, 0.18),
                                (if ru { "Авто-трим" } else { "Auto-trim" }, 0.15),
                                (if ru { "Действие" } else { "Action" }, 0.15),
                            ],
                        );
                        ui.add_space(4.0);
                        for (i, rule) in rules.into_iter().enumerate() {
                            glass_list_row(ui, &theme, i, 40.0, |ui| {
                                let w = ui.available_width();
                                ui.horizontal(|ui| {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(w * 0.30, 24.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(&rule.process_name)
                                                    .font(fonts::mono(12.0))
                                                    .color(theme.text_primary()),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(w * 0.22, 24.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            glass_badge(
                                                ui,
                                                &theme,
                                                &rule.target_priority,
                                                Self::priority_tone(&rule.target_priority),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(w * 0.18, 24.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(&rule.core_affinity_mask)
                                                    .font(fonts::mono(11.5))
                                                    .color(theme.text_secondary()),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(w * 0.15, 24.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            let txt = rule
                                                .auto_trim_memory_mb_threshold
                                                .map(|v| format!("{v} MB"))
                                                .unwrap_or_else(|| "—".to_string());
                                            ui.label(
                                                RichText::new(txt)
                                                    .font(fonts::mono(11.5))
                                                    .color(theme.text_muted()),
                                            );
                                        },
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if glass_button_enabled(
                                            ui,
                                            &theme,
                                            if ru { "Удалить" } else { "Delete" },
                                            Some(Icon::Trash),
                                            ButtonVariant::Danger,
                                            !self.action_slot.in_flight,
                                        )
                                        .clicked()
                                        {
                                            self.pending_delete_rule = Some(rule.process_name.clone());
                                        }
                                    });
                                });
                            });
                        }
                    }
                });

                ui.add_space(10.0);

                // Running processes
                glass_card_simple(ui, &theme, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(if ru {
                                "Запущенные процессы"
                            } else {
                                "Running processes"
                            })
                            .font(fonts::semibold(14.0))
                            .color(theme.text_primary()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            glass_search_input(
                                ui,
                                &theme,
                                &mut self.proc_search,
                                if ru { "Фильтр процессов..." } else { "Filter processes..." },
                                None,
                                220.0,
                            );
                        });
                    });
                    ui.add_space(8.0);

                    if self.status_slot.in_flight && self.status_slot.data.is_none() {
                        for _ in 0..5 {
                            loading_shimmer(ui, &theme, 34.0, 6);
                            ui.add_space(4.0);
                        }
                    } else if let Some(status) = &self.status_slot.data {
                        let q = self.proc_search.trim().to_lowercase();
                        let rows: Vec<_> = status
                            .managed_processes
                            .iter()
                            .filter(|p| {
                                q.is_empty()
                                    || p.name.to_lowercase().contains(&q)
                                    || p.pid.to_string().contains(&q)
                            })
                            .take(self.max_proc_rows)
                            .collect();

                        glass_table_header(
                            ui,
                            &theme,
                            &[
                                (if ru { "Процесс" } else { "Process" }, 0.30),
                                ("CPU", 0.12),
                                (if ru { "Приоритет" } else { "Priority" }, 0.18),
                                (if ru { "Ядра" } else { "Cores" }, 0.18),
                                (if ru { "Действия" } else { "Actions" }, 0.22),
                            ],
                        );
                        ui.add_space(4.0);
                        for (i, proc_info) in rows.into_iter().enumerate() {
                            glass_list_row(ui, &theme, i, 38.0, |ui| {
                                let w = ui.available_width();
                                ui.horizontal(|ui| {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(w * 0.30, 24.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(&proc_info.name)
                                                    .font(fonts::semibold(12.5))
                                                    .color(theme.text_primary()),
                                            );
                                            ui.label(
                                                RichText::new(format!("PID {}", proc_info.pid))
                                                    .font(fonts::mono(10.5))
                                                    .color(theme.text_muted()),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(w * 0.12, 24.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            let cpu_col = if proc_info.cpu_usage > 20.0 {
                                                theme.warning()
                                            } else {
                                                theme.text_secondary()
                                            };
                                            ui.label(
                                                RichText::new(format!("{:.1}%", proc_info.cpu_usage))
                                                    .font(fonts::mono(11.5))
                                                    .color(cpu_col),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(w * 0.18, 24.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            glass_badge(
                                                ui,
                                                &theme,
                                                &proc_info.current_priority,
                                                Self::priority_tone(&proc_info.current_priority),
                                            );
                                        },
                                    );
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(w * 0.18, 24.0),
                                        Layout::left_to_right(Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(&proc_info.assigned_cores)
                                                    .font(fonts::mono(11.0))
                                                    .color(theme.text_muted()),
                                            );
                                        },
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if glass_button_enabled(
                                            ui,
                                            &theme,
                                            if ru { "Трим" } else { "Trim" },
                                            Some(Icon::Layers),
                                            ButtonVariant::Secondary,
                                            !self.action_slot.in_flight,
                                        )
                                        .clicked()
                                        {
                                            let pid = proc_info.pid;
                                            let name = proc_info.name.clone();
                                            self.action_slot.start(move || {
                                                governor::trim_process_working_set(pid).map(|mb| {
                                                    if ru {
                                                        format!("{name} (PID {pid}): {mb} МБ")
                                                    } else {
                                                        format!("{name} (PID {pid}): {mb} MB")
                                                    }
                                                })
                                            });
                                        }
                                        if glass_button(
                                            ui,
                                            &theme,
                                            if ru { "+ Правило" } else { "+ Rule" },
                                            None,
                                            ButtonVariant::Ghost,
                                        )
                                        .clicked()
                                        {
                                            self.form_process_name = proc_info.name.clone();
                                        }
                                    });
                                });
                            });
                        }
                    } else if let Some(err) = &self.status_slot.error {
                        ui.label(RichText::new(err).color(theme.danger()));
                    }
                });
            });

        // Confirm delete modal
        if let Some(target_name) = self.pending_delete_rule.clone() {
            let mut close_modal = false;
            let mut confirm_del = false;
            if let Some(outcome) = glass_modal_frame(
                ui.ctx(),
                &theme,
                Id::new("gov_delete_rule_modal"),
                440.0,
                true,
                |ui| {
                    ui.label(
                        RichText::new(if ru {
                            "Удалить правило процесса?"
                        } else {
                            "Delete governor rule?"
                        })
                        .font(fonts::semibold(16.0))
                        .color(theme.text_primary()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(if ru {
                            format!("Правило для «{target_name}» будет удалено из планировщика.")
                        } else {
                            format!("The governor rule for '{target_name}' will be removed.")
                        })
                        .font(fonts::regular(12.5))
                        .color(theme.text_secondary()),
                    );
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if ru { "Удалить" } else { "Delete" },
                            Some(Icon::Trash),
                            ButtonVariant::Danger,
                            !self.action_slot.in_flight,
                        )
                        .clicked()
                        {
                            confirm_del = true;
                        }
                        if glass_button(
                            ui,
                            &theme,
                            if ru { "Отмена" } else { "Cancel" },
                            None,
                            ButtonVariant::Secondary,
                        )
                        .clicked()
                        {
                            close_modal = true;
                        }
                    });
                },
            ) {
                if outcome.dismissed {
                    close_modal = true;
                }
            }
            if confirm_del {
                let pname = target_name.clone();
                let msg = if ru {
                    format!("Удалено правило: {pname}")
                } else {
                    format!("Deleted rule: {pname}")
                };
                self.action_slot.start(move || {
                    governor::delete_governor_rule(pname).map(|_| msg)
                });
                close_modal = true;
            }
            if close_modal {
                self.pending_delete_rule = None;
            }
        }
    }
}
