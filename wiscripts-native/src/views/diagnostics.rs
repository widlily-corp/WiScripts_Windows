//! Windows 11 Pure Mica Diagnostics & Repair view (SFC, DISM, TCP/IP reset).

use egui::{Align, Layout, RichText, Ui};
use std::path::PathBuf;
use wiscripts_windows_lib::diagnostics::{self, validate_dump_path};
use wiscripts_windows_lib::runner::ExecutionSummary;

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_info_bar, glass_badge, glass_button, glass_button_enabled, glass_card,
    glass_list_row, glass_pill_toggle, glass_switch, loading_shimmer, settings_card, BadgeTone,
    ButtonVariant, CardOptions,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DiagFilter {
    #[default]
    All,
    Ok,
    Warn,
    Fail,
}

/// Runs real Windows system repair & diagnostics commands on a background thread.
pub struct DiagnosticsView {
    run_slot: PolledSlot<ExecutionSummary>,
    filter: DiagFilter,
    dry_run: bool,
    last_action: String,
    last_dump_path: Option<PathBuf>,
}

impl Default for DiagnosticsView {
    fn default() -> Self {
        Self {
            run_slot: PolledSlot::new(),
            filter: DiagFilter::All,
            dry_run: true,
            last_action: String::new(),
            last_dump_path: None,
        }
    }
}

impl DiagnosticsView {
    fn launch_action(&mut self, action: &str, ctx: &ViewContext<'_>) {
        let action_owned = action.to_string();
        let dry_run = self.dry_run;
        let handle = ctx.event_handle();
        self.last_action = action_owned.clone();
        self.run_slot.start(move || {
            if dry_run {
                let r = backend::dry_run_runner();
                diagnostics::run_diagnostics(Some(&handle), &r, &action_owned, true)
                    .map_err(|e| e.to_string())
            } else {
                let r = backend::real_runner();
                diagnostics::run_diagnostics(Some(&handle), &r, &action_owned, false)
                    .map_err(|e| e.to_string())
            }
        });
    }

    fn export_report(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let Some(summary) = self.run_slot.data.as_ref() else {
            return;
        };
        let base_dir = std::env::temp_dir().join("WiScriptsDiagnostics");
        if let Err(err) = std::fs::create_dir_all(&base_dir) {
            ctx.toast(
                if ru { "Ошибка экспорта" } else { "Export error" },
                err.to_string(),
                BadgeTone::Danger,
            );
            return;
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let target = base_dir.join(format!("wiscripts_diag_{stamp}.txt"));
        match validate_dump_path(&target, &base_dir) {
            Ok(safe_path) => {
                let mut report = format!(
                    "WiScripts Diagnostics Report (v{})\nAction: {}\nSuccess: {}\nDryRun: {}\nDuration: {} ms\n\n",
                    ctx.app_version,
                    self.last_action,
                    summary.success,
                    summary.is_dry_run,
                    summary.total_duration_ms
                );
                for act in &summary.executed_actions {
                    report.push_str(&format!(
                        "[{}] {} (exit={})\nCMD: {}\nSTDOUT:\n{}\nSTDERR:\n{}\n---\n",
                        act.id,
                        act.name,
                        act.output.exit_code,
                        act.command,
                        act.output.stdout,
                        act.output.stderr
                    ));
                }
                match std::fs::write(&safe_path, report) {
                    Ok(()) => {
                        let p_str = safe_path.to_string_lossy().into_owned();
                        self.last_dump_path = Some(safe_path);
                        ctx.toast(
                            if ru { "Отчёт сохранён" } else { "Report exported" },
                            p_str,
                            BadgeTone::Success,
                        );
                    }
                    Err(e) => ctx.toast(
                        if ru { "Ошибка экспорта" } else { "Export error" },
                        e.to_string(),
                        BadgeTone::Danger,
                    ),
                }
            }
            Err(e) => ctx.toast(
                if ru {
                    "Недопустимый путь экспорта"
                } else {
                    "Path validation failed"
                },
                e.to_string(),
                BadgeTone::Danger,
            ),
        }
    }

    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if self.run_slot.poll() {
            ui.ctx().request_repaint();
            if let Some(summary) = self.run_slot.data.as_ref() {
                let ok = summary.success;
                ctx.toast(
                    if ru {
                        "Диагностика завершена"
                    } else {
                        "Diagnostics complete"
                    },
                    if ok {
                        if ru {
                            format!("Все шаги выполнены ({} мс)", summary.total_duration_ms)
                        } else {
                            format!("All steps completed ({} ms)", summary.total_duration_ms)
                        }
                    } else if ru {
                        "Обнаружены ошибки в отдельных шагах".to_string()
                    } else {
                        "Some diagnostic steps reported errors".to_string()
                    },
                    if ok {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
            } else if let Some(err) = self.run_slot.error.clone() {
                ctx.toast(
                    if ru {
                        "Ошибка диагностики"
                    } else {
                        "Diagnostics error"
                    },
                    err,
                    BadgeTone::Danger,
                );
            }
        }

        // Compact toolbar (parent shell renders title + SelectorBar)
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru {
                    "Проверка системных файлов, образа Windows и сетевого стека"
                } else {
                    "System file checker, Windows image repair, and TCP/IP reset"
                })
                .font(fonts::regular(12.5))
                .color(theme.text_secondary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                glass_switch(ui, &theme, &mut self.dry_run);
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Dry-Run")
                        .font(fonts::regular(12.0))
                        .color(theme.text_secondary()),
                );
            });
        });
        ui.add_space(10.0);

        if !ctx.is_elevated && !self.dry_run {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Warning,
                if ru {
                    "Нужны права администратора"
                } else {
                    "Administrator rights required"
                },
                if ru {
                    "Включите Dry-Run для предпросмотра или повысьте права для запуска SFC и DISM."
                } else {
                    "Enable Dry-Run to preview or relaunch elevated for live SFC and DISM."
                },
                Some(if ru {
                    "Повысить права"
                } else {
                    "Elevate"
                }),
            ) {
                ctx.request_relaunch_admin();
            }
            ui.add_space(10.0);
        }

        let busy = self.run_slot.in_flight;

        // Clean SettingsCard action rows
        settings_card(
            ui,
            &theme,
            Icon::Activity,
            if ru {
                "Комплексная проверка"
            } else {
                "Full system check"
            },
            if ru {
                "Последовательно запускает SFC, DISM RestoreHealth и сброс TCP/IP"
            } else {
                "Runs SFC, DISM RestoreHealth, and TCP/IP stack reset in sequence"
            },
            |ui| {
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Запустить всё" } else { "Run all" },
                    Some(Icon::Play),
                    ButtonVariant::Primary,
                    !busy,
                )
                .clicked()
                {
                    self.launch_action("all", ctx);
                }
            },
        );
        ui.add_space(5.0);

        settings_card(
            ui,
            &theme,
            Icon::ShieldCheck,
            "SFC /scannow",
            if ru {
                "Проверка и восстановление защищённых системных файлов"
            } else {
                "Verify and repair protected Windows system files"
            },
            |ui| {
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Запустить" } else { "Run" },
                    None,
                    ButtonVariant::Secondary,
                    !busy,
                )
                .clicked()
                {
                    self.launch_action("sfc_scannow", ctx);
                }
            },
        );
        ui.add_space(5.0);

        settings_card(
            ui,
            &theme,
            Icon::Layers,
            "DISM RestoreHealth",
            if ru {
                "Восстановление хранилища компонентов Windows"
            } else {
                "Repair the Windows component store image"
            },
            |ui| {
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Запустить" } else { "Run" },
                    None,
                    ButtonVariant::Secondary,
                    !busy,
                )
                .clicked()
                {
                    self.launch_action("dism_restorehealth", ctx);
                }
            },
        );
        ui.add_space(5.0);

        settings_card(
            ui,
            &theme,
            Icon::Globe,
            if ru {
                "Сброс TCP/IP и Winsock"
            } else {
                "Reset TCP/IP and Winsock"
            },
            if ru {
                "Сбрасывает сетевые параметры и сокеты Windows"
            } else {
                "Resets network stack and Winsock catalog"
            },
            |ui| {
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Сбросить" } else { "Reset" },
                    None,
                    ButtonVariant::Secondary,
                    !busy,
                )
                .clicked()
                {
                    self.launch_action("reset_tcpip", ctx);
                }
            },
        );

        ui.add_space(14.0);

        // Results section
        if busy {
            loading_shimmer(ui, &theme, 34.0, 8);
            ui.add_space(6.0);
            loading_shimmer(ui, &theme, 34.0, 8);
        } else if let Some(summary) = self.run_slot.data.as_ref() {
            let mut ok_count = 0usize;
            let mut warn_count = 0usize;
            let mut fail_count = 0usize;
            for act in &summary.executed_actions {
                if act.skipped {
                    warn_count += 1;
                } else if act.output.exit_code == 0 {
                    ok_count += 1;
                } else {
                    fail_count += 1;
                }
            }

            let mut do_export = false;
            ui.horizontal(|ui| {
                glass_badge(ui, &theme, &format!("OK {ok_count}"), BadgeTone::Success);
                glass_badge(
                    ui,
                    &theme,
                    &format!("Skip {warn_count}"),
                    BadgeTone::Warning,
                );
                glass_badge(ui, &theme, &format!("Fail {fail_count}"), BadgeTone::Danger);
                ui.add_space(8.0);
                for (f, lbl) in [
                    (DiagFilter::All, if ru { "Все" } else { "All" }),
                    (DiagFilter::Ok, "OK"),
                    (DiagFilter::Warn, "Warn"),
                    (DiagFilter::Fail, "Fail"),
                ] {
                    if glass_pill_toggle(ui, &theme, lbl, self.filter == f, None).clicked() {
                        self.filter = f;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button(
                        ui,
                        &theme,
                        if ru { "Экспорт" } else { "Export" },
                        Some(Icon::Download),
                        ButtonVariant::Secondary,
                    )
                    .clicked()
                    {
                        do_export = true;
                    }
                    if let Some(path) = self.last_dump_path.clone() {
                        if glass_button(
                            ui,
                            &theme,
                            if ru { "Открыть" } else { "Reveal" },
                            Some(Icon::Folder),
                            ButtonVariant::Ghost,
                        )
                        .clicked()
                        {
                            let _ = backend::open_path_in_explorer(&path.to_string_lossy());
                        }
                    }
                });
            });
            ui.add_space(8.0);

            glass_card(
                ui,
                &theme,
                CardOptions::elevated().with_padding(10.0, 8.0),
                |ui| {
                    for (idx, act) in summary.executed_actions.iter().enumerate() {
                        let kind = if act.skipped {
                            DiagFilter::Warn
                        } else if act.output.exit_code == 0 {
                            DiagFilter::Ok
                        } else {
                            DiagFilter::Fail
                        };
                        if self.filter != DiagFilter::All && self.filter != kind {
                            continue;
                        }
                        let (tone, badge_txt) = match kind {
                            DiagFilter::Ok => (BadgeTone::Success, "OK"),
                            DiagFilter::Warn => (BadgeTone::Warning, "Skip"),
                            DiagFilter::Fail => (BadgeTone::Danger, "Fail"),
                            DiagFilter::All => (BadgeTone::Info, "Info"),
                        };
                        glass_list_row(ui, &theme, idx, 48.0, |ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    glass_badge(ui, &theme, badge_txt, tone);
                                    ui.label(
                                        RichText::new(&act.name)
                                            .font(fonts::semibold(13.0))
                                            .color(theme.text_primary()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!("exit {}", act.output.exit_code))
                                                .font(fonts::mono(11.0))
                                                .color(theme.text_muted()),
                                        );
                                    });
                                });
                                if !act.output.stdout.trim().is_empty() {
                                    ui.label(
                                        RichText::new(act.output.stdout.trim())
                                            .font(fonts::regular(11.5))
                                            .color(theme.text_secondary()),
                                    );
                                }
                                if !act.output.stderr.trim().is_empty() {
                                    ui.label(
                                        RichText::new(act.output.stderr.trim())
                                            .font(fonts::regular(11.5))
                                            .color(theme.danger()),
                                    );
                                }
                            });
                        });
                    }
                },
            );
            if do_export {
                self.export_report(ctx);
            }
        } else {
            empty_state(
                ui,
                &theme,
                Icon::Activity,
                if ru {
                    "Проверки ещё не запускались"
                } else {
                    "No diagnostics run yet"
                },
                if ru {
                    "Выберите SFC, DISM, сброс сети или комплексную проверку выше."
                } else {
                    "Choose SFC, DISM, TCP/IP reset, or Full system check above."
                },
            );
        }
    }
}
