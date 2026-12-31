//! Native Windows 11 Pure Mica (Fluent 2 / WinUI 3) Windows & Office Activation view (MAS).
//!
//! Backed exclusively by `wiscripts_windows_lib::mas`:
//! - `validate_mas_endpoint(MAS_SCRIPT_URL)`
//! - `get_activation_script_command(&method)`
//! - `execute_activation(Some(&handle), runner, method, dry_run)`
//!
//! No outer page title is rendered here because `app.rs` provides the category header
//! and WinUI 3 `SelectorBar`.

use egui::{vec2, Align, CornerRadius, Id, Layout, Sense, Stroke};

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::with_alpha;
use crate::view_ctx::ViewContext;
use crate::widgets::{self, BadgeTone, ButtonVariant, CardOptions};

use wiscripts_windows_lib::mas::{self, ActivationMethod, MAS_SCRIPT_URL};
use wiscripts_windows_lib::runner::ExecutionSummary;

struct MethodMeta {
    method: ActivationMethod,
    title: &'static str,
    desc_ru: &'static str,
    desc_en: &'static str,
    tag_ru: &'static str,
    tag_en: &'static str,
    icon: Icon,
}

const METHODS: &[MethodMeta] = &[
    MethodMeta {
        method: ActivationMethod::Hwid,
        title: "HWID",
        desc_ru: "Постоянная цифровая лицензия Windows 10 / 11, привязанная к оборудованию.",
        desc_en: "Permanent digital license for Windows 10 / 11 tied to hardware ID.",
        tag_ru: "Windows 10/11",
        tag_en: "Windows 10/11",
        icon: Icon::KeyRound,
    },
    MethodMeta {
        method: ActivationMethod::Ohook,
        title: "Ohook",
        desc_ru: "Постоянная офлайн-активация установленных редакций Microsoft Office.",
        desc_en: "Permanent offline activation method for installed Microsoft Office suites.",
        tag_ru: "Office",
        tag_en: "Office",
        icon: Icon::FileCode,
    },
    MethodMeta {
        method: ActivationMethod::Kms38,
        title: "KMS38",
        desc_ru: "Активация Windows 10/11 и Windows Server до 2038 года без фонового сервиса.",
        desc_en: "Activates Windows 10/11 and Server editions through 2038 without background tasks.",
        tag_ru: "До 2038",
        tag_en: "Until 2038",
        icon: Icon::Clock,
    },
    MethodMeta {
        method: ActivationMethod::TsForge,
        title: "TSforge",
        desc_ru: "Универсальный метод для Windows, Office и расширенных редакций ESU.",
        desc_en: "Universal activation method supporting Windows, Office, and ESU add-ons.",
        tag_ru: "Универсальный",
        tag_en: "Universal",
        icon: Icon::Sparkles,
    },
];

struct EventRow {
    tag: &'static str,
    message: String,
    is_error: bool,
}

fn read_recent_events(events: &[backend::UiEvent], limit: usize) -> Vec<EventRow> {
    let mut rows = Vec::new();
    for ev in events.iter().rev() {
        if ev.event != "task-progress" && ev.event != "script-output-line" {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&ev.payload_json) {
            if ev.event == "task-progress" {
                let message = val
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let is_error = val
                    .get("is_error")
                    .or_else(|| val.get("isError"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if !message.is_empty() {
                    rows.push(EventRow {
                        tag: "PROGRESS",
                        message,
                        is_error,
                    });
                }
            } else {
                let message = val
                    .get("line")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let stream = val
                    .get("stream")
                    .and_then(|v| v.as_str())
                    .unwrap_or("stdout");
                if !message.is_empty() {
                    rows.push(EventRow {
                        tag: if stream.eq_ignore_ascii_case("stderr") {
                            "STDERR"
                        } else {
                            "STDOUT"
                        },
                        message,
                        is_error: stream.eq_ignore_ascii_case("stderr"),
                    });
                }
            }
        }
        if rows.len() >= limit {
            break;
        }
    }
    rows.reverse();
    rows
}

/// View state for the MAS Activation tab.
pub struct ActivationView {
    selected: ActivationMethod,
    dry_run: bool,
    show_command: bool,
    confirm_open: bool,
    run_slot: PolledSlot<(ActivationMethod, ExecutionSummary)>,
    last_summary: Option<(ActivationMethod, ExecutionSummary)>,
}

impl Default for ActivationView {
    fn default() -> Self {
        Self {
            selected: ActivationMethod::Hwid,
            dry_run: false,
            show_command: false,
            confirm_open: false,
            run_slot: PolledSlot::new(),
            last_summary: None,
        }
    }
}

impl ActivationView {
    fn poll_jobs(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.run_slot.poll() {
            if let Some(err) = self.run_slot.error.clone() {
                ctx.toast(
                    if ru {
                        "Ошибка активации"
                    } else {
                        "Activation failed"
                    },
                    err,
                    BadgeTone::Danger,
                );
            } else if let Some((method, sum)) = self.run_slot.data.take() {
                let ok = sum.success;
                let msg = if sum.is_dry_run {
                    if ru {
                        format!("Dry-run {} завершён ({} мс)", method, sum.total_duration_ms)
                    } else {
                        format!(
                            "{} dry-run completed ({} ms)",
                            method, sum.total_duration_ms
                        )
                    }
                } else if ok {
                    if ru {
                        format!("Активация {} завершена успешно", method)
                    } else {
                        format!("{} activation completed successfully", method)
                    }
                } else if ru {
                    format!("Активация {} завершилась с ошибкой", method)
                } else {
                    format!("{} activation returned an error", method)
                };
                self.last_summary = Some((method, sum));
                ctx.toast(
                    "MAS",
                    msg,
                    if ok {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Danger
                    },
                );
            }
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        self.poll_jobs(ctx);
        let ru = ctx.is_ru();
        let endpoint_ok = mas::validate_mas_endpoint(MAS_SCRIPT_URL).is_ok();

        // Compact section toolbar (no duplicate page title)
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(if ru {
                    "Официальный защищённый HTTPS-эндпоинт get.activated.win с ручным подтверждением"
                } else {
                    "Verified HTTPS endpoint get.activated.win with explicit confirmation gate"
                })
                .font(fonts::regular(12.5))
                .color(ctx.theme.text_secondary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                widgets::glass_badge(
                    ui,
                    ctx.theme,
                    if endpoint_ok { "HTTPS OK" } else { "BLOCKED" },
                    if endpoint_ok {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Danger
                    },
                );
                if self.run_slot.in_flight {
                    ui.add_space(6.0);
                    ui.add(egui::Spinner::new().color(ctx.theme.accent));
                }
            });
        });

        ui.add_space(10.0);

        // Compact WinUI 3 InfoBar warning (stretched full width to match InfoBar below)
        let warn_msg = if ru {
            "Загружает и выполняет удалённый PowerShell-скрипт https://get.activated.win. Используйте только на собственных устройствах."
        } else {
            "Downloads and runs a remote PowerShell script from https://get.activated.win. Use only on devices you own."
        };
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_min_width(ui.available_width());
                widgets::fluent_info_bar(
                    ui,
                    ctx.theme,
                    BadgeTone::Warning,
                    if ru { "Внимание" } else { "Notice" },
                    warn_msg,
                    None,
                );
            },
        );

        if !ctx.is_elevated {
            ui.add_space(6.0);
            let clicked = widgets::fluent_info_bar(
                ui,
                ctx.theme,
                BadgeTone::Info,
                if ru {
                    "Обычный режим"
                } else {
                    "Standard mode"
                },
                if ru {
                    "Для реальной активации нужны права администратора (или используйте Dry-Run)."
                } else {
                    "Live activation requires Administrator privileges (or toggle Dry-Run)."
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
        }

        ui.add_space(12.0);

        // Calm WinUI 3 SettingsCard method selector rows (no neon glow boxes)
        for meta in METHODS {
            let selected = self.selected == meta.method;
            let desc = if ru { meta.desc_ru } else { meta.desc_en };
            let tag = if ru { meta.tag_ru } else { meta.tag_en };

            let (row_resp, _) =
                widgets::settings_card(ui, ctx.theme, meta.icon, meta.title, desc, |ui| {
                    let mut is_sel = selected;
                    if widgets::fluent_checkbox(ui, ctx.theme, &mut is_sel).changed() && is_sel {
                        self.selected = meta.method;
                    }
                    widgets::glass_badge(
                        ui,
                        ctx.theme,
                        tag,
                        if selected {
                            BadgeTone::Info
                        } else {
                            BadgeTone::Neutral
                        },
                    );
                });
            let click_resp = ui.interact(
                row_resp.rect,
                Id::new(("mas_method_row", meta.title)),
                Sense::click(),
            );
            if click_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.selected = meta.method;
            }
            ui.add_space(6.0);
        }

        ui.add_space(6.0);

        // Action bar SettingsCard
        let mut req_confirm = false;
        widgets::settings_card(
            ui,
            ctx.theme,
            Icon::Play,
            if ru {
                "Выполнение скрипта"
            } else {
                "Run activation"
            },
            if ru {
                "Перед реальным запуском откроется окно подтверждения"
            } else {
                "Opens an explicit confirmation modal before running live"
            },
            |ui| {
                let btn_label = if self.run_slot.in_flight {
                    if ru {
                        "Выполняется...".to_string()
                    } else {
                        "Running...".to_string()
                    }
                } else if self.dry_run {
                    format!("Dry-Run {}", self.selected)
                } else if ru {
                    format!("Запустить {}", self.selected)
                } else {
                    format!("Run {}", self.selected)
                };
                if widgets::glass_button_enabled(
                    ui,
                    ctx.theme,
                    &btn_label,
                    Some(Icon::KeyRound),
                    if self.dry_run {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Danger
                    },
                    endpoint_ok && !self.run_slot.in_flight,
                )
                .clicked()
                {
                    req_confirm = true;
                }
                if widgets::glass_pill_toggle(
                    ui,
                    ctx.theme,
                    if ru { "Команда" } else { "Command" },
                    self.show_command,
                    Some(Icon::Terminal),
                )
                .clicked()
                {
                    self.show_command = !self.show_command;
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    widgets::glass_switch(ui, ctx.theme, &mut self.dry_run);
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("Dry-Run")
                            .font(fonts::regular(12.2))
                            .color(ctx.theme.text_secondary()),
                    );
                });
            },
        );

        if self.show_command {
            ui.add_space(6.0);
            widgets::glass_card(
                ui,
                ctx.theme,
                CardOptions::elevated().with_padding(14.0, 10.0),
                |ui| {
                    let cmd = mas::get_activation_script_command(&self.selected);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(cmd)
                                .font(fonts::mono(11.0))
                                .color(ctx.theme.text_secondary()),
                        )
                        .wrap()
                        .selectable(true),
                    );
                },
            );
        }

        ui.add_space(12.0);

        // Live event log card (flat divider, no nested boxes)
        widgets::glass_card(
            ui,
            ctx.theme,
            CardOptions::elevated().with_padding(16.0, 14.0),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(if ru {
                            "Журнал выполнения"
                        } else {
                            "Live Event Log"
                        })
                        .font(fonts::semibold(14.0))
                        .color(ctx.theme.text_primary()),
                    );
                    if let Some((method, ref sum)) = self.last_summary {
                        let tag = format!("{}  |  {} ms", method, sum.total_duration_ms);
                        widgets::glass_badge(
                            ui,
                            ctx.theme,
                            &tag,
                            if sum.success {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Danger
                            },
                        );
                    }
                });

                ui.add_space(8.0);
                ui.painter().hline(
                    ui.available_rect_before_wrap().x_range(),
                    ui.cursor().top(),
                    Stroke::new(1.0, ctx.theme.divider()),
                );
                ui.add_space(8.0);

                let rows = read_recent_events(ctx.recent_events, 40);
                let log_h = (ui.available_height() - 12.0).clamp(110.0, 220.0);
                if rows.is_empty() {
                    ui.set_min_height(64.0);
                    ui.label(
                        egui::RichText::new(if ru {
                            "События выполнения MAS появятся здесь в реальном времени."
                        } else {
                            "Live MAS execution events will appear here."
                        })
                        .font(fonts::regular(12.0))
                        .color(ctx.theme.text_muted()),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("mas_event_log_scroll")
                        .max_height(log_h)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for row in &rows {
                                ui.horizontal(|ui| {
                                    widgets::glass_badge(
                                        ui,
                                        ctx.theme,
                                        row.tag,
                                        if row.is_error {
                                            BadgeTone::Danger
                                        } else {
                                            BadgeTone::Info
                                        },
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&row.message)
                                                .font(fonts::mono(11.3))
                                                .color(if row.is_error {
                                                    ctx.theme.danger()
                                                } else {
                                                    ctx.theme.text_secondary()
                                                }),
                                        )
                                        .wrap(),
                                    );
                                });
                                ui.add_space(3.0);
                            }
                        });
                }
            },
        );

        if req_confirm {
            self.confirm_open = true;
        }

        // Explicit safety confirmation modal
        if self.confirm_open {
            let mut confirmed = false;
            let mut cancelled = false;
            let method = self.selected;
            let dry = self.dry_run;
            let outcome = widgets::glass_modal_frame(
                ui.ctx(),
                ctx.theme,
                Id::new("mas_confirm_modal"),
                480.0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                        ui.painter().rect_filled(
                            ic_r,
                            CornerRadius::same(6),
                            with_alpha(ctx.theme.danger(), 32),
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
                                format!("Подтвердить запуск {method}?")
                            } else {
                                format!("Confirm {method} Execution?")
                            })
                            .font(fonts::semibold(16.5))
                            .color(ctx.theme.text_primary()),
                        );
                    });
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(if dry {
                            if ru {
                                "Будет выполнен безопасный Dry-Run без обращения к сети и без изменения лицензии.".to_string()
                            } else {
                                "Runs a safe dry-run simulation without network requests or licensing changes.".to_string()
                            }
                        } else if ru {
                            format!(
                                "WiScripts выполнит скрипт активации {method} с https://get.activated.win. Убедитесь, что вы понимаете последствия."
                            )
                        } else {
                            format!(
                                "WiScripts will execute the {method} activation script fetched from https://get.activated.win. Confirm that you want to proceed."
                            )
                        })
                        .font(fonts::regular(12.5))
                        .color(ctx.theme.text_secondary()),
                    );
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::glass_button(
                            ui,
                            ctx.theme,
                            if dry {
                                if ru { "Запустить Dry-Run" } else { "Run Dry-Run" }
                            } else if ru {
                                "Подтвердить запуск"
                            } else {
                                "Confirm & Run"
                            },
                            Some(Icon::Play),
                            if dry {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Danger
                            },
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
                self.confirm_open = false;
                let handle = ctx.event_handle();
                self.run_slot.start(move || {
                    let res = if dry {
                        let runner = backend::dry_run_runner();
                        mas::execute_activation(Some(&handle), &runner, method, true)
                    } else {
                        let runner = backend::real_runner();
                        mas::execute_activation(Some(&handle), &runner, method, false)
                    };
                    res.map(|s| (method, s))
                });
            } else if cancelled || outcome.map(|o| o.dismissed).unwrap_or(false) {
                self.confirm_open = false;
            }
        }
    }
}
