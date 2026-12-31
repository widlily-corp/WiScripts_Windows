//! Native Windows 11 Pure Mica (Fluent 2 / WinUI 3) Driver Backup view.
//!
//! Backed exclusively by `wiscripts_windows_lib::driver_backup`:
//! - `validate_driver_backup_dir(path)`
//! - `backup_drivers(Some(&handle), runner, path, dry_run)`
//!
//! No outer page title is rendered here because `app.rs` provides the category header
//! and WinUI 3 `SelectorBar`.

use egui::{vec2, Align, Layout, Stroke};

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::theme::{with_alpha, GlassElevation};
use crate::view_ctx::ViewContext;
use crate::widgets::{self, BadgeTone, ButtonVariant, CardOptions};

use wiscripts_windows_lib::driver_backup;
use wiscripts_windows_lib::runner::ExecutionSummary;

struct ParsedEvent {
    message: String,
    is_error: bool,
    tag: &'static str,
}

fn extract_recent_events(events: &[backend::UiEvent], limit: usize) -> Vec<ParsedEvent> {
    let mut out = Vec::new();
    for ev in events.iter().rev() {
        if ev.event != "task-progress" && ev.event != "script-output-line" {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&ev.payload_json) {
            if ev.event == "task-progress" {
                let msg = val
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let is_error = val
                    .get("is_error")
                    .or_else(|| val.get("isError"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if !msg.is_empty() {
                    out.push(ParsedEvent {
                        message: msg,
                        is_error,
                        tag: "PROGRESS",
                    });
                }
            } else {
                let line = val
                    .get("line")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let stream = val
                    .get("stream")
                    .and_then(|v| v.as_str())
                    .unwrap_or("stdout");
                if !line.is_empty() {
                    out.push(ParsedEvent {
                        message: line,
                        is_error: stream.eq_ignore_ascii_case("stderr"),
                        tag: if stream.eq_ignore_ascii_case("stderr") {
                            "STDERR"
                        } else {
                            "STDOUT"
                        },
                    });
                }
            }
        }
        if out.len() >= limit {
            break;
        }
    }
    out.reverse();
    out
}

/// View state for the Driver Backup tab (`Export-WindowsDriver`).
pub struct DriverBackupView {
    output_dir: String,
    dry_run: bool,
    backup_slot: PolledSlot<ExecutionSummary>,
    last_summary: Option<ExecutionSummary>,
    show_command: bool,
}

impl Default for DriverBackupView {
    fn default() -> Self {
        Self {
            output_dir: r"C:\DriverBackup".to_string(),
            dry_run: false,
            backup_slot: PolledSlot::new(),
            last_summary: None,
            show_command: false,
        }
    }
}

impl DriverBackupView {
    fn poll_jobs(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.backup_slot.poll() {
            if let Some(err) = self.backup_slot.error.clone() {
                ctx.toast(
                    if ru {
                        "Резервное копирование драйверов"
                    } else {
                        "Driver backup failed"
                    },
                    err,
                    BadgeTone::Danger,
                );
            } else if let Some(summary) = self.backup_slot.data.clone() {
                let ok = summary.success;
                let msg = if summary.is_dry_run {
                    if ru {
                        format!("Dry-run завершён за {} мс", summary.total_duration_ms)
                    } else {
                        format!("Dry-run completed in {} ms", summary.total_duration_ms)
                    }
                } else if ok {
                    if ru {
                        format!(
                            "Экспорт завершён в {} ({} мс)",
                            self.output_dir, summary.total_duration_ms
                        )
                    } else {
                        format!(
                            "Drivers exported to {} ({} ms)",
                            self.output_dir, summary.total_duration_ms
                        )
                    }
                } else if ru {
                    "Экспорт завершился с ошибкой".to_string()
                } else {
                    "Driver export returned a non-zero exit code".to_string()
                };
                self.last_summary = Some(summary);
                ctx.toast(
                    if ru { "Драйверы" } else { "Driver Backup" },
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

        // Subtle description strip
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(if ru {
                    "Экспорт установленных сторонних драйверов Windows через Export-WindowsDriver"
                } else {
                    "Export installed third-party Windows device drivers via Export-WindowsDriver"
                })
                .font(fonts::regular(12.5))
                .color(ctx.theme.text_secondary()),
            );
            if ctx.is_elevated {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::glass_badge(
                        ui,
                        ctx.theme,
                        if ru { "Администратор" } else { "Admin" },
                        BadgeTone::Info,
                    );
                });
            }
        });

        ui.add_space(10.0);

        if !ctx.is_elevated {
            let clicked = widgets::fluent_info_bar(
                ui,
                ctx.theme,
                BadgeTone::Warning,
                if ru {
                    "Требуются права администратора"
                } else {
                    "Administrator privileges required"
                },
                if ru {
                    "Export-WindowsDriver -Online требует повышенных прав или режима Dry-Run."
                } else {
                    "Export-WindowsDriver -Online requires elevation or Dry-Run preview mode."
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

        let validation = driver_backup::validate_driver_backup_dir(&self.output_dir);
        let dir_valid = validation.is_ok();
        let mut start_backup = false;
        let mut open_folder = false;

        // Destination folder merged cleanly into one card with input + quick presets
        widgets::glass_card(
            ui,
            ctx.theme,
            CardOptions::elevated().with_padding(18.0, 14.0),
            |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(if ru {
                                "Каталог назначения"
                            } else {
                                "Destination Folder"
                            })
                            .font(fonts::semibold(14.0))
                            .color(ctx.theme.text_primary()),
                        );
                        ui.label(
                            egui::RichText::new(if ru {
                                "Создаётся автоматически, если папка ещё не существует"
                            } else {
                                "Created automatically if the directory does not exist"
                            })
                            .font(fonts::regular(12.0))
                            .color(ctx.theme.text_secondary()),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::glass_button_enabled(
                            ui,
                            ctx.theme,
                            if ru { "Открыть папку" } else { "Open Folder" },
                            Some(Icon::Folder),
                            ButtonVariant::Secondary,
                            dir_valid,
                        )
                        .clicked()
                        {
                            open_folder = true;
                        }
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let input_w = ui.available_width().max(220.0);
                    ui.scope(|ui| {
                        let visuals = ui.visuals_mut();
                        visuals.extreme_bg_color = ctx.theme.well_fill();
                        visuals.widgets.inactive.bg_stroke =
                            Stroke::new(1.0, ctx.theme.outer_border(GlassElevation::Base));
                        visuals.widgets.hovered.bg_stroke =
                            Stroke::new(1.0, with_alpha(ctx.theme.accent, 140));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.output_dir)
                                .font(fonts::mono(13.0))
                                .desired_width(input_w)
                                .margin(vec2(10.0, 7.0))
                                .hint_text(r"C:\DriverBackup"),
                        );
                    });
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for preset in [
                        r"C:\DriverBackup",
                        r"C:\Backups\Drivers",
                        r"D:\DriverBackup",
                    ] {
                        let active = self.output_dir.trim().eq_ignore_ascii_case(preset);
                        if widgets::glass_pill_toggle(ui, ctx.theme, preset, active, None).clicked()
                        {
                            self.output_dir = preset.to_string();
                        }
                    }
                });
                if let Err(ref err) = validation {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        widgets::glass_badge(
                            ui,
                            ctx.theme,
                            if ru { "Некорректно" } else { "Invalid" },
                            BadgeTone::Danger,
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(err.to_string())
                                .font(fonts::regular(12.0))
                                .color(ctx.theme.danger()),
                        );
                    });
                }
            },
        );

        ui.add_space(6.0);

        // Dry-run switch SettingsCard
        widgets::settings_card(
            ui,
            ctx.theme,
            Icon::Terminal,
            if ru {
                "Тестовый запуск (Dry-Run)"
            } else {
                "Dry-Run Preview Mode"
            },
            if ru {
                "Показывает PowerShell-команду без записи файлов на диск"
            } else {
                "Simulates export and inspects the PowerShell command without writing files"
            },
            |ui| {
                widgets::glass_switch(ui, ctx.theme, &mut self.dry_run);
            },
        );

        ui.add_space(6.0);

        // Primary action SettingsCard
        let can_run = dir_valid && !self.backup_slot.in_flight;
        let run_label = if self.backup_slot.in_flight {
            if ru { "Экспорт..." } else { "Exporting..." }
        } else if self.dry_run {
            if ru { "Запустить Dry-Run" } else { "Run Dry-Run" }
        } else if ru {
            "Создать бэкап драйверов"
        } else {
            "Backup Drivers"
        };
        widgets::settings_card(
            ui,
            ctx.theme,
            Icon::Save,
            if ru {
                "Экспорт драйверов"
            } else {
                "Export Drivers"
            },
            if ru {
                "Выполняется в фоновом потоке с выводом прогресса ниже"
            } else {
                "Runs on a background thread with live progress streamed below"
            },
            |ui| {
                if widgets::glass_button_enabled(
                    ui,
                    ctx.theme,
                    run_label,
                    Some(Icon::Save),
                    ButtonVariant::Primary,
                    can_run,
                )
                .clicked()
                {
                    start_backup = true;
                }
            },
        );

        if open_folder {
            if let Err(err) = backend::open_path_in_explorer(self.output_dir.trim()) {
                ctx.toast(
                    if ru { "Проводник" } else { "Explorer" },
                    err,
                    BadgeTone::Warning,
                );
            }
        }

        if start_backup {
            let dir = self.output_dir.trim().to_string();
            let dry = self.dry_run;
            let handle = ctx.event_handle();
            self.backup_slot.start(move || {
                let result = if dry {
                    let runner = backend::dry_run_runner();
                    driver_backup::backup_drivers(Some(&handle), &runner, &dir, true)
                } else {
                    let runner = backend::real_runner();
                    driver_backup::backup_drivers(Some(&handle), &runner, &dir, false)
                };
                result.map_err(|e| e.to_string())
            });
        }

        ui.add_space(12.0);

        // Live progress & event log card (flat inner dividers, no nested glass boxes)
        widgets::glass_card(
            ui,
            ctx.theme,
            CardOptions::elevated().with_padding(16.0, 14.0),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(if ru {
                            "Прогресс и журнал событий"
                        } else {
                            "Live Progress & Event Log"
                        })
                        .font(fonts::semibold(14.0))
                        .color(ctx.theme.text_primary()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.backup_slot.in_flight {
                            ui.add(egui::Spinner::new().color(ctx.theme.accent));
                            widgets::glass_badge(
                                ui,
                                ctx.theme,
                                if ru { "ВЫПОЛНЯЕТСЯ" } else { "RUNNING" },
                                BadgeTone::Info,
                            );
                        } else if let Some(ref sum) = self.last_summary {
                            let tone = if sum.success {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Danger
                            };
                            let label = if sum.is_dry_run {
                                "DRY-RUN"
                            } else if sum.success {
                                if ru { "ГОТОВО" } else { "DONE" }
                            } else if ru {
                                "ОШИБКА"
                            } else {
                                "FAILED"
                            };
                            widgets::glass_badge(ui, ctx.theme, label, tone);
                        } else {
                            widgets::glass_badge(
                                ui,
                                ctx.theme,
                                if ru { "ОЖИДАНИЕ" } else { "IDLE" },
                                BadgeTone::Neutral,
                            );
                        }
                    });
                });

                ui.add_space(8.0);

                let frac = if self.backup_slot.in_flight {
                    0.35 + 0.45 * ((ctx.theme.time * 1.1).sin() * 0.5 + 0.5)
                } else if let Some(ref sum) = self.last_summary {
                    if sum.success { 1.0 } else { 0.3 }
                } else {
                    0.0
                };
                let bar_color = match self.last_summary.as_ref() {
                    Some(s) if !s.success && !self.backup_slot.in_flight => {
                        Some(ctx.theme.danger())
                    }
                    Some(s) if s.success && !self.backup_slot.in_flight => {
                        Some(ctx.theme.success())
                    }
                    _ => None,
                };
                widgets::progress_bar(ui, ctx.theme, frac, 4.0, bar_color);

                if let Some(ref err) = self.backup_slot.error {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(err)
                            .font(fonts::mono(11.5))
                            .color(ctx.theme.danger()),
                    );
                }

                if let Some(ref sum) = self.last_summary {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        let dur = format!("{} ms", sum.total_duration_ms);
                        widgets::glass_badge(ui, ctx.theme, &dur, BadgeTone::Neutral);
                        if let Some(act) = sum.executed_actions.first() {
                            let code = format!("exit {}", act.output.exit_code);
                            widgets::glass_badge(
                                ui,
                                ctx.theme,
                                &code,
                                if act.output.exit_code == 0 {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Danger
                                },
                            );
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
                        }
                    });

                    if self.show_command {
                        if let Some(act) = sum.executed_actions.first() {
                            ui.add_space(8.0);
                            ui.painter().hline(
                                ui.available_rect_before_wrap().x_range(),
                                ui.cursor().top(),
                                Stroke::new(1.0, ctx.theme.divider()),
                            );
                            ui.add_space(6.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&act.command)
                                        .font(fonts::mono(11.2))
                                        .color(ctx.theme.text_secondary()),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        }
                    }

                    if let Some(act) = sum.executed_actions.first() {
                        let out_text = if !act.output.stderr.trim().is_empty() {
                            act.output.stderr.trim()
                        } else {
                            act.output.stdout.trim()
                        };
                        if !out_text.is_empty() {
                            ui.add_space(8.0);
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(out_text)
                                        .font(fonts::mono(11.2))
                                        .color(if act.output.exit_code == 0 {
                                            ctx.theme.text_secondary()
                                        } else {
                                            ctx.theme.danger()
                                        }),
                                )
                                .wrap(),
                            );
                        }
                    }
                }

                ui.add_space(10.0);
                ui.painter().hline(
                    ui.available_rect_before_wrap().x_range(),
                    ui.cursor().top(),
                    Stroke::new(1.0, ctx.theme.divider()),
                );
                ui.add_space(8.0);

                let parsed = extract_recent_events(ctx.recent_events, 40);
                let log_h = (ui.available_height() - 12.0).clamp(110.0, 240.0);
                if parsed.is_empty() {
                    ui.set_min_height(64.0);
                    ui.label(
                        egui::RichText::new(if ru {
                            "События выполнения появятся здесь во время экспорта."
                        } else {
                            "Live task-progress events will stream here during export."
                        })
                        .font(fonts::regular(12.0))
                        .color(ctx.theme.text_muted()),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("driver_backup_events_scroll")
                        .max_height(log_h)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for ev in &parsed {
                                ui.horizontal(|ui| {
                                    widgets::glass_badge(
                                        ui,
                                        ctx.theme,
                                        ev.tag,
                                        if ev.is_error {
                                            BadgeTone::Danger
                                        } else {
                                            BadgeTone::Info
                                        },
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&ev.message)
                                                .font(fonts::mono(11.3))
                                                .color(if ev.is_error {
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
    }
}
