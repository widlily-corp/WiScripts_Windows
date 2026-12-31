//! Native Windows 11 Pure Mica (Fluent 2 / WinUI 3) Optimization Presets gallery view.
//!
//! Backed exclusively by `wiscripts_windows_lib::{profiles, optimization}`:
//! - `profiles::get_optimization_profiles()`
//! - `optimization::get_rule_catalog()`
//! - `profiles::apply_optimization_profile_with_options(...)`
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

use wiscripts_windows_lib::optimization::{self, OptimizationItem};
use wiscripts_windows_lib::profiles::{self, OptimizationProfile};
use wiscripts_windows_lib::runner::ExecutionSummary;

fn profile_localized_title(p: &OptimizationProfile, ru: bool) -> &str {
    if !ru {
        return &p.name;
    }
    match p.id.as_str() {
        "gaming" => "Игровой профиль",
        "privacy" => "Максимальная приватность",
        "work" => "Рабочая станция",
        _ => &p.name,
    }
}

fn profile_localized_desc(p: &OptimizationProfile, ru: bool) -> &str {
    if !ru {
        return &p.description;
    }
    match p.id.as_str() {
        "gaming" => "Оптимизирует фоновые службы, отключает телеметрию и лишние компоненты для максимальной производительности в играх.",
        "privacy" => "Усиливает приватность системы: отключает отслеживание, телеметрию, историю активности и рекламный ID.",
        "work" => "Очищает временные файлы, включает расширения и скрытые элементы в Проводнике и отключает ненужные фоновые службы.",
        _ => &p.description,
    }
}

fn profile_icon(p: &OptimizationProfile) -> Icon {
    match p.id.as_str() {
        "gaming" => Icon::Zap,
        "privacy" => Icon::ShieldCheck,
        "work" => Icon::Layers,
        _ => Icon::from_name(&p.icon_name),
    }
}

/// View state for the curated 1-click Optimization Presets gallery.
pub struct PresetsView {
    profiles: Vec<OptimizationProfile>,
    catalog: Vec<OptimizationItem>,
    apply_slot: PolledSlot<(String, ExecutionSummary)>,
    active_profile_id: Option<String>,
    preview_profile: Option<OptimizationProfile>,
    confirm_profile: Option<OptimizationProfile>,
    dry_run: bool,
    create_restore_point: bool,
    last_result: Option<(String, ExecutionSummary)>,
}

impl Default for PresetsView {
    fn default() -> Self {
        Self {
            profiles: profiles::get_optimization_profiles(),
            catalog: optimization::get_rule_catalog(),
            apply_slot: PolledSlot::new(),
            active_profile_id: None,
            preview_profile: None,
            confirm_profile: None,
            dry_run: false,
            create_restore_point: true,
            last_result: None,
        }
    }
}

impl PresetsView {
    fn resolve_rules(&self, profile: &OptimizationProfile) -> Vec<OptimizationItem> {
        profile
            .rule_ids
            .iter()
            .filter_map(|id| self.catalog.iter().find(|r| &r.id == id).cloned())
            .collect()
    }

    fn poll_jobs(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.apply_slot.poll() {
            self.active_profile_id = None;
            if let Some(err) = self.apply_slot.error.clone() {
                ctx.toast(
                    if ru { "Ошибка профиля" } else { "Profile failed" },
                    err,
                    BadgeTone::Danger,
                );
            } else if let Some((id, summary)) = self.apply_slot.data.take() {
                let ok = summary.success;
                let msg = if summary.is_dry_run {
                    if ru {
                        format!(
                            "Dry-run «{}»: {} действий ({} мс)",
                            id,
                            summary.executed_actions.len(),
                            summary.total_duration_ms
                        )
                    } else {
                        format!(
                            "Dry-run '{}': {} actions ({} ms)",
                            id,
                            summary.executed_actions.len(),
                            summary.total_duration_ms
                        )
                    }
                } else if ok {
                    if ru {
                        format!(
                            "Профиль «{}» применён: {} действий",
                            id,
                            summary.executed_actions.len()
                        )
                    } else {
                        format!(
                            "Applied '{}': {} actions completed",
                            id,
                            summary.executed_actions.len()
                        )
                    }
                } else if ru {
                    format!("Профиль «{}» завершился с предупреждениями", id)
                } else {
                    format!("Profile '{}' completed with errors", id)
                };
                self.last_result = Some((id, summary));
                ctx.toast(
                    if ru { "Профили" } else { "Presets" },
                    msg,
                    if ok {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
            }
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        self.poll_jobs(ctx);
        let ru = ctx.is_ru();

        // Compact section toolbar (no duplicate page title)
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(if ru {
                    "Готовые наборы правил для игр, приватности и продуктивной работы"
                } else {
                    "Curated 1-click optimization rule bundles for gaming, privacy, and productivity"
                })
                .font(fonts::regular(12.5))
                .color(ctx.theme.text_secondary()),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.apply_slot.in_flight {
                    ui.add(egui::Spinner::new().color(ctx.theme.accent));
                    widgets::glass_badge(
                        ui,
                        ctx.theme,
                        if ru { "ПРИМЕНЕНИЕ" } else { "APPLYING" },
                        BadgeTone::Info,
                    );
                }
                let total_rules = format!(
                    "{} {}",
                    self.catalog.len(),
                    if ru { "правил в каталоге" } else { "catalog rules" }
                );
                widgets::glass_badge(ui, ctx.theme, &total_rules, BadgeTone::Neutral);
            });
        });

        ui.add_space(10.0);

        if !ctx.is_elevated {
            let clicked = widgets::fluent_info_bar(
                ui,
                ctx.theme,
                BadgeTone::Warning,
                if ru {
                    "Обычный режим"
                } else {
                    "Standard mode"
                },
                if ru {
                    "Предпросмотр и Dry-Run работают сразу; для реального применения системных правил нужны права администратора."
                } else {
                    "Preview and Dry-Run work immediately; live application requires Administrator privileges."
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

        // Calm WinUI 3 SettingsCard rows (consistent with Pure Mica, zero glow blobs)
        let mut req_preview: Option<OptimizationProfile> = None;
        let mut req_apply: Option<OptimizationProfile> = None;

        for profile in &self.profiles {
            let title = profile_localized_title(profile, ru);
            let desc = profile_localized_desc(profile, ru);
            let icon = profile_icon(profile);
            let rule_count = profile.rule_ids.len();
            let is_applying = self.apply_slot.in_flight
                && self.active_profile_id.as_deref() == Some(profile.id.as_str());

            let full_desc = format!(
                "{}  ({} {})",
                desc,
                rule_count,
                if ru { "правил" } else { "rules" }
            );

            widgets::settings_card(ui, ctx.theme, icon, title, &full_desc, |ui| {
                let apply_label = if is_applying {
                    if ru { "Применяю..." } else { "Applying..." }
                } else if ru {
                    "Применить"
                } else {
                    "Apply"
                };
                if widgets::glass_button_enabled(
                    ui,
                    ctx.theme,
                    apply_label,
                    Some(Icon::Play),
                    ButtonVariant::Primary,
                    !self.apply_slot.in_flight,
                )
                .clicked()
                {
                    req_apply = Some(profile.clone());
                }
                if widgets::glass_button(
                    ui,
                    ctx.theme,
                    if ru { "Обзор" } else { "Preview" },
                    Some(Icon::Eye),
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    req_preview = Some(profile.clone());
                }
            });
            ui.add_space(6.0);
        }

        // Safety defaults Expander / SettingsCards
        ui.add_space(6.0);
        widgets::settings_card(
            ui,
            ctx.theme,
            Icon::History,
            if ru {
                "Создавать точку восстановления"
            } else {
                "Create restore point"
            },
            if ru {
                "Автоматически создаёт точку восстановления Windows перед реальным применением профиля"
            } else {
                "Automatically creates a Windows restore point before applying a profile live"
            },
            |ui| {
                widgets::glass_switch(ui, ctx.theme, &mut self.create_restore_point);
            },
        );
        ui.add_space(6.0);
        widgets::settings_card(
            ui,
            ctx.theme,
            Icon::Terminal,
            if ru {
                "Безопасный Dry-Run"
            } else {
                "Safe Dry-Run mode"
            },
            if ru {
                "Выполняет симуляцию применения правил без внесения изменений в систему"
            } else {
                "Simulates profile execution without making system changes"
            },
            |ui| {
                widgets::glass_switch(ui, ctx.theme, &mut self.dry_run);
            },
        );

        ui.add_space(12.0);

        // Last execution result card
        if let Some((ref prof_id, ref sum)) = self.last_result {
            widgets::glass_card(
                ui,
                ctx.theme,
                CardOptions::elevated().with_padding(16.0, 14.0),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(if ru {
                                format!("Последний запуск: {prof_id}")
                            } else {
                                format!("Last Execution: {prof_id}")
                            })
                            .font(fonts::semibold(14.0))
                            .color(ctx.theme.text_primary()),
                        );
                        widgets::glass_badge(
                            ui,
                            ctx.theme,
                            if sum.is_dry_run {
                                "DRY-RUN"
                            } else if sum.success {
                                if ru { "УСПЕШНО" } else { "SUCCESS" }
                            } else if ru {
                                "С ОШИБКАМИ"
                            } else {
                                "PARTIAL"
                            },
                            if sum.success {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Warning
                            },
                        );
                        let dur = format!("{} ms", sum.total_duration_ms);
                        widgets::glass_badge(ui, ctx.theme, &dur, BadgeTone::Neutral);
                    });

                    ui.add_space(8.0);
                    egui::ScrollArea::vertical()
                        .id_salt("presets_last_summary_scroll")
                        .max_height(190.0)
                        .show(ui, |ui| {
                            for (i, act) in sum.executed_actions.iter().enumerate() {
                                widgets::glass_list_row(ui, ctx.theme, i, 36.0, |ui| {
                                    ui.horizontal(|ui| {
                                        let tone = if act.skipped {
                                            BadgeTone::Neutral
                                        } else if act.output.exit_code == 0 {
                                            BadgeTone::Success
                                        } else {
                                            BadgeTone::Danger
                                        };
                                        let tag = if act.skipped {
                                            "SKIP"
                                        } else if act.output.exit_code == 0 {
                                            "OK"
                                        } else {
                                            "ERR"
                                        };
                                        widgets::glass_badge(ui, ctx.theme, tag, tone);
                                        ui.label(
                                            egui::RichText::new(&act.name)
                                                .font(fonts::semibold(12.2))
                                                .color(ctx.theme.text_primary()),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(
                                                egui::RichText::new(&act.id)
                                                    .font(fonts::mono(10.8))
                                                    .color(ctx.theme.text_muted()),
                                            );
                                        });
                                    });
                                });
                            }
                        });
                },
            );
        }

        if let Some(p) = req_preview {
            self.preview_profile = Some(p);
        }
        if let Some(p) = req_apply {
            self.confirm_profile = Some(p);
        }

        // Preview modal showing every rule in the profile
        if let Some(profile) = self.preview_profile.clone() {
            let rules = self.resolve_rules(&profile);
            let mut close = false;
            let mut jump_apply = false;
            let outcome = widgets::glass_modal_frame(
                ui.ctx(),
                ctx.theme,
                Id::new("presets_preview_modal"),
                620.0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                        ui.painter().rect_filled(
                            ic_r,
                            CornerRadius::same(6),
                            with_alpha(ctx.theme.accent, 32),
                        );
                        icons::draw(
                            ui.painter(),
                            ic_r.shrink(6.0),
                            profile_icon(&profile),
                            ctx.theme.accent_text(),
                        );
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(profile_localized_title(&profile, ru))
                                    .font(fonts::semibold(16.5))
                                    .color(ctx.theme.text_primary()),
                            );
                            ui.label(
                                egui::RichText::new(if ru {
                                    format!("Состав профиля: {} правил", profile.rule_ids.len())
                                } else {
                                    format!("Profile contents: {} rules", profile.rule_ids.len())
                                })
                                .font(fonts::regular(12.0))
                                .color(ctx.theme.text_muted()),
                            );
                        });
                    });

                    ui.add_space(10.0);
                    egui::ScrollArea::vertical()
                        .id_salt("presets_preview_rules_scroll")
                        .max_height(340.0)
                        .show(ui, |ui| {
                            for (idx, rule) in rules.iter().enumerate() {
                                widgets::glass_list_row(ui, ctx.theme, idx, 52.0, |ui| {
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(&rule.title)
                                                    .font(fonts::semibold(13.0))
                                                    .color(ctx.theme.text_primary()),
                                            );
                                            let risk_tone =
                                                match rule.risk_level.to_ascii_lowercase().as_str()
                                                {
                                                    "high" => BadgeTone::Danger,
                                                    "medium" => BadgeTone::Warning,
                                                    _ => BadgeTone::Success,
                                                };
                                            widgets::glass_badge(
                                                ui,
                                                ctx.theme,
                                                &rule.risk_level,
                                                risk_tone,
                                            );
                                            if rule.is_reversible {
                                                widgets::glass_badge(
                                                    ui,
                                                    ctx.theme,
                                                    if ru { "Откат" } else { "Reversible" },
                                                    BadgeTone::Info,
                                                );
                                            }
                                        });
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&rule.description)
                                                    .font(fonts::regular(11.6))
                                                    .color(ctx.theme.text_secondary()),
                                            )
                                            .wrap(),
                                        );
                                        ui.label(
                                            egui::RichText::new(&rule.id)
                                                .font(fonts::mono(10.5))
                                                .color(ctx.theme.text_muted()),
                                        );
                                    });
                                });
                                ui.add_space(2.0);
                            }
                            if rules.is_empty() {
                                for rid in &profile.rule_ids {
                                    ui.label(
                                        egui::RichText::new(rid)
                                            .font(fonts::mono(12.0))
                                            .color(ctx.theme.text_secondary()),
                                    );
                                }
                            }
                        });

                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::glass_button(
                            ui,
                            ctx.theme,
                            if ru {
                                "Применить профиль"
                            } else {
                                "Apply Profile"
                            },
                            Some(Icon::Play),
                            ButtonVariant::Primary,
                        )
                        .clicked()
                        {
                            jump_apply = true;
                        }
                        if widgets::glass_button(
                            ui,
                            ctx.theme,
                            if ru { "Закрыть" } else { "Close" },
                            None,
                            ButtonVariant::Secondary,
                        )
                        .clicked()
                        {
                            close = true;
                        }
                    });
                },
            );

            if jump_apply {
                self.preview_profile = None;
                self.confirm_profile = Some(profile);
            } else if close || outcome.map(|o| o.dismissed).unwrap_or(false) {
                self.preview_profile = None;
            }
        }

        // Safety confirmation modal before applying a profile
        if let Some(profile) = self.confirm_profile.clone() {
            let mut confirmed = false;
            let mut cancelled = false;
            let outcome = widgets::glass_modal_frame(
                ui.ctx(),
                ctx.theme,
                Id::new("presets_apply_confirm_modal"),
                480.0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                        ui.painter().rect_filled(
                            ic_r,
                            CornerRadius::same(6),
                            with_alpha(ctx.theme.warning(), 32),
                        );
                        icons::draw(
                            ui.painter(),
                            ic_r.shrink(6.0),
                            Icon::AlertTriangle,
                            ctx.theme.warning(),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(if ru {
                                "Подтвердите применение профиля"
                            } else {
                                "Confirm Profile Application"
                            })
                            .font(fonts::semibold(16.5))
                            .color(ctx.theme.text_primary()),
                        );
                    });

                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(if ru {
                            format!(
                                "Будет выполнено {} правил из набора «{}».",
                                profile.rule_ids.len(),
                                profile_localized_title(&profile, true)
                            )
                        } else {
                            format!(
                                "This will execute {} rules from '{}'.",
                                profile.rule_ids.len(),
                                profile_localized_title(&profile, false)
                            )
                        })
                        .font(fonts::regular(12.8))
                        .color(ctx.theme.text_secondary()),
                    );

                    ui.add_space(12.0);
                    egui::Frame::new()
                        .fill(ctx.theme.well_fill())
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0, ctx.theme.divider()))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                widgets::fluent_checkbox(
                                    ui,
                                    ctx.theme,
                                    &mut self.create_restore_point,
                                );
                                ui.label(
                                    egui::RichText::new(if ru {
                                        "Создать точку восстановления перед запуском"
                                    } else {
                                        "Create System Restore Point before applying"
                                    })
                                    .font(fonts::regular(12.5))
                                    .color(ctx.theme.text_primary()),
                                );
                            });
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                widgets::fluent_checkbox(ui, ctx.theme, &mut self.dry_run);
                                ui.label(
                                    egui::RichText::new(if ru {
                                        "Безопасный Dry-Run (без изменений)"
                                    } else {
                                        "Safe Dry-Run mode (no system changes)"
                                    })
                                    .font(fonts::regular(12.5))
                                    .color(ctx.theme.text_primary()),
                                );
                            });
                        });

                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::glass_button(
                            ui,
                            ctx.theme,
                            if self.dry_run {
                                if ru { "Запустить Dry-Run" } else { "Run Dry-Run" }
                            } else if ru {
                                "Применить"
                            } else {
                                "Apply Now"
                            },
                            Some(Icon::Play),
                            ButtonVariant::Primary,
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
                let id = profile.id.clone();
                let dry = self.dry_run;
                let restore = self.create_restore_point && !dry;
                let handle = ctx.event_handle();
                self.confirm_profile = None;
                self.active_profile_id = Some(id.clone());
                self.apply_slot.start(move || {
                    let res = if dry {
                        let runner = backend::dry_run_runner();
                        profiles::apply_optimization_profile_with_options(
                            Some(&handle),
                            &runner,
                            &id,
                            true,
                            false,
                        )
                    } else {
                        let runner = backend::real_runner();
                        profiles::apply_optimization_profile_with_options(
                            Some(&handle),
                            &runner,
                            &id,
                            false,
                            restore,
                        )
                    };
                    res.map(|s| (id, s)).map_err(|e| e.to_string())
                });
            } else if cancelled || outcome.map(|o| o.dismissed).unwrap_or(false) {
                self.confirm_profile = None;
            }
        }
    }
}
