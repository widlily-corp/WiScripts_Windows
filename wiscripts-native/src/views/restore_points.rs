//! Windows System Restore Points view — Windows 11 Pure Mica.
//!
//! Backed 100% by `wiscripts_windows_lib::system_restore`.

use std::time::Duration;

use egui::{vec2, Align, CornerRadius, Id, Layout, RichText, Sense, Stroke, TextEdit, Ui, Vec2};
use wiscripts_windows_lib::runner::ExecutedAction;
use wiscripts_windows_lib::system_restore::{
    create_restore_point_with_seq, get_restore_points, restore_system_point, RestorePoint,
    RestorePointOptions,
};

use crate::backend::{dry_run_runner, real_runner, PolledSlot};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::{with_alpha, GlassElevation};
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_info_bar, glass_badge, glass_button, glass_button_enabled, glass_card,
    glass_modal_frame, glass_switch, loading_shimmer, settings_card, BadgeTone, ButtonVariant,
    CardOptions,
};

#[derive(Clone, Debug)]
struct CreateOutcome {
    action: ExecutedAction,
    seq: Option<i64>,
}

pub struct RestorePointsView {
    points_slot: PolledSlot<Vec<RestorePoint>>,
    create_slot: PolledSlot<CreateOutcome>,
    restore_slot: PolledSlot<ExecutedAction>,
    description_input: String,
    auto_bypass_freq: bool,
    auto_enable_restore: bool,
    dry_run: bool,
    pending_restore: Option<RestorePoint>,
    initialized: bool,
}

impl Default for RestorePointsView {
    fn default() -> Self {
        Self {
            points_slot: PolledSlot::new(),
            create_slot: PolledSlot::new(),
            restore_slot: PolledSlot::new(),
            description_input: "WiScripts Manual Checkpoint".to_string(),
            auto_bypass_freq: false,
            auto_enable_restore: false,
            dry_run: false,
            pending_restore: None,
            initialized: false,
        }
    }
}

impl RestorePointsView {
    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !self.initialized {
            self.initialized = true;
            self.refresh_points();
        }

        self.poll_slots(ctx);
        if self.any_in_flight() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }

        let mut do_refresh = false;
        let mut do_relaunch_admin = false;
        let mut do_create = false;
        let mut do_restore: Option<u32> = None;

        if !ctx.is_elevated {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Warning,
                if ru { "Требуются права администратора" } else { "Administrator Required" },
                if ru {
                    "Чтение, создание и откат контрольных точек Windows VSS защищены UAC."
                } else {
                    "Listing, creating, and rolling back Windows VSS restore points require elevation."
                },
                Some(if ru { "Повысить права" } else { "Relaunch Admin" }),
            ) {
                do_relaunch_admin = true;
            }
            ui.add_space(10.0);
        }

        // Create restore point card
        glass_card(ui, &theme, CardOptions::elevated().with_padding(18.0, 14.0), |ui| {
            ui.horizontal(|ui| {
                icons::widget(ui, Icon::Plus, 18.0, theme.text_primary());
                ui.label(
                    RichText::new(if ru {
                        "Создать точку восстановления"
                    } else {
                        "Create Restore Point"
                    })
                    .font(fonts::semibold(14.5))
                    .color(theme.text_primary()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Обновить список" } else { "Refresh" },
                        Some(Icon::Refresh),
                        ButtonVariant::Secondary,
                        !self.points_slot.in_flight,
                    )
                    .clicked()
                    {
                        do_refresh = true;
                    }
                    ui.add_space(6.0);
                    glass_switch(ui, &theme, &mut self.dry_run);
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Dry-Run")
                            .font(fonts::semibold(12.0))
                            .color(theme.text_secondary()),
                    );
                });
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                egui::Frame::new()
                    .fill(theme.well_fill())
                    .corner_radius(CornerRadius::same(4))
                    .stroke(Stroke::new(1.0, theme.outer_border(GlassElevation::Base)))
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::singleline(&mut self.description_input)
                                .frame(false)
                                .desired_width(340.0)
                                .font(fonts::regular(13.0))
                                .text_color(theme.text_primary())
                                .hint_text(if ru {
                                    "Описание контрольной точки..."
                                } else {
                                    "Checkpoint description..."
                                }),
                        );
                    });
                if glass_button_enabled(
                    ui,
                    &theme,
                    if self.create_slot.in_flight {
                        if ru { "Создание..." } else { "Creating..." }
                    } else if self.dry_run {
                        if ru { "Проверить" } else { "Preview" }
                    } else if ru {
                        "Создать точку"
                    } else {
                        "Create Point"
                    },
                    Some(Icon::Plus),
                    ButtonVariant::Primary,
                    (ctx.is_elevated || self.dry_run)
                        && !self.create_slot.in_flight
                        && !self.description_input.trim().is_empty(),
                )
                .clicked()
                {
                    do_create = true;
                }
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                glass_switch(ui, &theme, &mut self.auto_bypass_freq);
                ui.add_space(8.0);
                ui.label(
                    RichText::new(if ru {
                        "Обойти лимит 24 часа (SystemRestorePointCreationFrequency = 0)"
                    } else {
                        "Bypass 24h frequency limit"
                    })
                    .font(fonts::regular(11.8))
                    .color(theme.text_secondary()),
                );
                ui.add_space(16.0);
                glass_switch(ui, &theme, &mut self.auto_enable_restore);
                ui.add_space(8.0);
                ui.label(
                    RichText::new(if ru {
                        "Автовключение защиты системного диска"
                    } else {
                        "Auto-enable System Restore on OS drive"
                    })
                    .font(fonts::regular(11.8))
                    .color(theme.text_secondary()),
                );
            });
            if self.create_slot.in_flight || self.restore_slot.in_flight {
                ui.add_space(8.0);
                loading_shimmer(ui, &theme, 6.0, 3);
            }
        });

        ui.add_space(12.0);

        // Timeline list as WinUI 3 SettingsCards
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru {
                    "История контрольных точек"
                } else {
                    "Restore Point Timeline"
                })
                .font(fonts::semibold(14.5))
                .color(theme.text_primary()),
            );
            if let Some(ref pts) = self.points_slot.data {
                glass_badge(ui, &theme, &pts.len().to_string(), BadgeTone::Info);
            }
        });
        ui.add_space(6.0);

        if self.points_slot.in_flight && self.points_slot.data.is_none() {
            loading_shimmer(ui, &theme, 68.0, 8);
            ui.add_space(6.0);
            loading_shimmer(ui, &theme, 68.0, 8);
        } else if let Some(ref err) = self.points_slot.error {
            let clean_err = format_restore_error(err, ru);
            let full_w = ui.available_width();
            ui.allocate_ui_with_layout(
                vec2(full_w, 0.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_min_width(full_w);
                    fluent_info_bar(
                        ui,
                        &theme,
                        BadgeTone::Danger,
                        if ru { "Ошибка загрузки" } else { "Load Error" },
                        &clean_err,
                        None,
                    );
                },
            );
        } else if let Some(points) = self.points_slot.data.clone() {
            if points.is_empty() {
                empty_state(
                    ui,
                    &theme,
                    Icon::History,
                    if ru {
                        "Точки восстановления не найдены"
                    } else {
                        "No restore points found"
                    },
                    if ru {
                        "Создайте первую контрольную точку перед важными изменениями системы."
                    } else {
                        "Create your first checkpoint before making major system changes."
                    },
                );
            } else {
                let mut ordered = points;
                ordered.sort_by(|a, b| b.sequence_number.cmp(&a.sequence_number));
                for (idx, pt) in ordered.iter().enumerate() {
                    let is_latest = idx == 0;
                    let desc = format!(
                        "{}   {}",
                        format_wmi_time(&pt.creation_time),
                        format_restore_type(&pt.restore_point_type)
                    );
                    let (_, restore_clicked) = settings_card(
                        ui,
                        &theme,
                        Icon::RotateCcw,
                        &pt.description,
                        &desc,
                        |ui| {
                            ui.horizontal(|ui| {
                                glass_badge(
                                    ui,
                                    &theme,
                                    &format!("#{}", pt.sequence_number),
                                    if is_latest {
                                        BadgeTone::Success
                                    } else {
                                        BadgeTone::Neutral
                                    },
                                );
                                ui.add_space(6.0);
                                glass_button_enabled(
                                    ui,
                                    &theme,
                                    if ru { "Восстановить" } else { "Restore" },
                                    Some(Icon::RotateCcw),
                                    ButtonVariant::Secondary,
                                    ctx.is_elevated && !self.restore_slot.in_flight,
                                )
                                .clicked()
                            })
                            .inner
                        },
                    );
                    if restore_clicked {
                        self.pending_restore = Some(pt.clone());
                    }
                    ui.add_space(4.0);
                }
            }
        }

        // Confirmation modal before rollback
        if let Some(pt) = self.pending_restore.clone() {
            let mut close = false;
            let mut confirm = false;
            if let Some(outcome) = glass_modal_frame(
                ui.ctx(),
                &theme,
                Id::new("restore_point_confirm_modal"),
                470.0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        let w = theme.warning();
                        let (ic, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                        ui.painter()
                            .rect_filled(ic, CornerRadius::same(6), with_alpha(w, 30));
                        icons::draw(ui.painter(), ic.shrink(7.0), Icon::AlertTriangle, w);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if ru {
                                    "Откат системы к контрольной точке"
                                } else {
                                    "Confirm System Restore"
                                })
                                .font(fonts::bold(16.0))
                                .color(theme.text_primary()),
                            );
                            ui.label(
                                RichText::new(format!("#{}   {}", pt.sequence_number, pt.description))
                                    .font(fonts::semibold(12.5))
                                    .color(theme.accent_text()),
                            );
                        });
                    });
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(if ru {
                            "Windows автоматически перезагрузит компьютер для отката реестра, драйверов и системных файлов. Личные документы обычно не затрагиваются, но сохраните открытые файлы."
                        } else {
                            "Windows will reboot to roll back registry, drivers, and system files. Personal files are typically preserved, but save open work before continuing."
                        })
                        .font(fonts::regular(12.5))
                        .color(theme.text_secondary()),
                    );
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if self.dry_run {
                                if ru { "Проверить" } else { "Preview" }
                            } else if ru {
                                "Запустить откат"
                            } else {
                                "Restore Now"
                            },
                            Some(Icon::RotateCcw),
                            if self.dry_run {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Danger
                            },
                            ctx.is_elevated || self.dry_run,
                        )
                        .clicked()
                        {
                            confirm = true;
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
                            close = true;
                        }
                    });
                },
            ) {
                if outcome.dismissed {
                    close = true;
                }
            }
            if confirm {
                do_restore = Some(pt.sequence_number);
                self.pending_restore = None;
            } else if close {
                self.pending_restore = None;
            }
        }

        if do_refresh {
            self.refresh_points();
        }
        if do_relaunch_admin {
            ctx.request_relaunch_admin();
        }
        if do_create {
            let desc = self.description_input.trim().to_string();
            let dry = self.dry_run;
            let opts = RestorePointOptions {
                auto_bypass_frequency_limit: self.auto_bypass_freq,
                auto_enable_restore: self.auto_enable_restore,
            };
            self.create_slot.start(move || {
                let real = real_runner();
                let dry_r = dry_run_runner();
                let runner: &dyn wiscripts_windows_lib::runner::CommandRunner =
                    if dry { &dry_r } else { &real };
                let (action, seq) = create_restore_point_with_seq(runner, &desc, opts)?;
                Ok(CreateOutcome { action, seq })
            });
        }
        if let Some(seq) = do_restore {
            let dry = self.dry_run;
            self.restore_slot.start(move || {
                let real = real_runner();
                let dry_r = dry_run_runner();
                let runner: &dyn wiscripts_windows_lib::runner::CommandRunner =
                    if dry { &dry_r } else { &real };
                restore_system_point(runner, seq)
            });
        }
    }

    fn refresh_points(&mut self) {
        self.points_slot.start(|| {
            let runner = real_runner();
            get_restore_points(&runner)
        });
    }

    fn poll_slots(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        self.points_slot.poll();
        if self.create_slot.poll() {
            if let Some(out) = self.create_slot.data.take() {
                let seq_note = out.seq.map(|n| format!(" (#{n})")).unwrap_or_default();
                ctx.toast(
                    if ru { "Точка создана" } else { "Restore Point Created" },
                    format!("{}{}", out.action.name, seq_note),
                    BadgeTone::Success,
                );
                self.refresh_points();
            } else if let Some(err) = self.create_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка создания" } else { "Creation Failed" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if self.restore_slot.poll() {
            if let Some(action) = self.restore_slot.data.take() {
                ctx.toast(
                    if ru { "Откат запущен" } else { "Restore Initiated" },
                    action.name,
                    BadgeTone::Warning,
                );
            } else if let Some(err) = self.restore_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка восстановления" } else { "Restore Failed" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    fn any_in_flight(&self) -> bool {
        self.points_slot.in_flight || self.create_slot.in_flight || self.restore_slot.in_flight
    }
}

fn format_restore_type(val: &serde_json::Value) -> String {
    if let Some(s) = val.as_str() {
        return s.to_string();
    }
    match val.as_u64() {
        Some(0) => "APPLICATION_INSTALL".to_string(),
        Some(1) => "APPLICATION_UNINSTALL".to_string(),
        Some(10) => "DEVICE_DRIVER_INSTALL".to_string(),
        Some(12) => "MODIFY_SETTINGS".to_string(),
        Some(13) => "CANCELLED_OPERATION".to_string(),
        Some(n) => format!("TYPE_{n}"),
        None => "CHECKPOINT".to_string(),
    }
}

fn format_restore_error(err: &str, ru: bool) -> String {
    let lower = err.to_lowercase();
    if lower.contains("access denied") || lower.contains("access is denied") || lower.contains("отказано в доступе") {
        return if ru {
            "Доступ запрещён: запустите WiScripts от имени администратора для чтения точек восстановления."
        } else {
            "Access denied: run WiScripts as Administrator to list System Restore points."
        }
        .to_string();
    }
    err.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("At line:") && !l.starts_with('+'))
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_wmi_time(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 14 && s.chars().take(14).all(|c| c.is_ascii_digit()) {
        return format!(
            "{}-{}-{} {}:{}:{}",
            &s[0..4],
            &s[4..6],
            &s[6..8],
            &s[8..10],
            &s[10..12],
            &s[12..14]
        );
    }
    if let Some((date, rest)) = s.split_once('T') {
        let time = rest.split('.').next().unwrap_or(rest).trim_end_matches('Z');
        return format!("{date} {time}");
    }
    s.to_string()
}
