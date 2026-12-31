//! Smart RAM Monitor: physical breakdown, purge controls & auto-trimmer (Windows 11 Pure Mica).

use std::time::Duration;

use egui::{Align, Color32, CornerRadius, Layout, RichText, Stroke, TextEdit, Vec2};
use wiscripts_windows_lib::memory::{
    self, AutoTrimmerConfig, MemoryBreakdown, PurgeResult, StandbyPurgeMode,
};

use crate::backend::PolledSlot;
use crate::fonts;
use crate::icons::Icon;
use crate::theme::GlassElevation;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    fluent_info_bar, glass_badge, glass_button_enabled, glass_card_simple, glass_slider,
    glass_switch, loading_shimmer, segmented_storage_bar, settings_card, sparkline_chart,
    unified_kpi_strip, BadgeTone, ButtonVariant, KpiCell, StorageSegment,
};

pub struct SmartRamView {
    breakdown_slot: PolledSlot<MemoryBreakdown>,
    purge_slot: PolledSlot<PurgeResult>,
    config_slot: PolledSlot<AutoTrimmerConfig>,
    save_cfg_slot: PolledSlot<AutoTrimmerConfig>,
    cfg_draft: Option<AutoTrimmerConfig>,
    excluded_text: String,
    initial_cfg_loaded: bool,
    last_purge: Option<PurgeResult>,
}

impl Default for SmartRamView {
    fn default() -> Self {
        Self {
            breakdown_slot: PolledSlot::new(),
            purge_slot: PolledSlot::new(),
            config_slot: PolledSlot::new(),
            save_cfg_slot: PolledSlot::new(),
            cfg_draft: None,
            excluded_text: String::new(),
            initial_cfg_loaded: false,
            last_purge: None,
        }
    }
}

impl SmartRamView {
    fn fmt_gb(bytes: u64, ru: bool) -> String {
        let unit = if ru { "ГБ" } else { "GB" };
        format!("{:.2} {unit}", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }

    fn fmt_mb(bytes: u64, ru: bool) -> String {
        let unit = if ru { "МБ" } else { "MB" };
        format!("{:.0} {unit}", bytes as f64 / (1024.0 * 1024.0))
    }

    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.breakdown_slot.is_stale(Duration::from_secs(2)) {
            self.breakdown_slot
                .start(|| memory::get_memory_breakdown_blocking().map_err(|e| e.to_string()));
        }
        if !self.initial_cfg_loaded {
            self.initial_cfg_loaded = true;
            self.config_slot
                .start(|| memory::get_ram_auto_trimmer_config().map_err(|e| e.to_string()));
        }
        self.breakdown_slot.poll();

        if self.config_slot.poll() {
            if let Some(cfg) = self.config_slot.data.take() {
                self.excluded_text = cfg.excluded_process_names.join(", ");
                self.cfg_draft = Some(cfg);
            }
        }
        if self.save_cfg_slot.poll() {
            if let Some(cfg) = self.save_cfg_slot.data.take() {
                self.excluded_text = cfg.excluded_process_names.join(", ");
                self.cfg_draft = Some(cfg);
                ctx.toast(
                    if ru {
                        "Авто-триммер сохранён"
                    } else {
                        "Auto-trimmer saved"
                    },
                    if ru {
                        "Настройки применены"
                    } else {
                        "Configuration updated"
                    },
                    BadgeTone::Success,
                );
            } else if let Some(err) = self.save_cfg_slot.error.clone() {
                ctx.toast("Auto-trimmer", err, BadgeTone::Danger);
            }
        }
        if self.purge_slot.poll() {
            if let Some(res) = self.purge_slot.data.take() {
                let tone = if res.success {
                    BadgeTone::Success
                } else {
                    BadgeTone::Warning
                };
                ctx.toast(
                    if res.success {
                        if ru {
                            "Память очищена"
                        } else {
                            "Memory purged"
                        }
                    } else if ru {
                        "Требуются права админа"
                    } else {
                        "Elevation notice"
                    },
                    res.message.clone(),
                    tone,
                );
                self.last_purge = Some(res);
                self.breakdown_slot
                    .start(|| memory::get_memory_breakdown_blocking().map_err(|e| e.to_string()));
            } else if let Some(err) = self.purge_slot.error.clone() {
                ctx.toast("Smart RAM", err, BadgeTone::Danger);
            }
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        self.poll_all(ctx);
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !ctx.is_elevated {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Info,
                if ru {
                    "Очистка Standby требует прав администратора"
                } else {
                    "Standby purge requires Administrator privileges"
                },
                if ru {
                    "Обрезка рабочих наборов доступна сейчас. Для полного сброса Standby перезапустите приложение."
                } else {
                    "Working-set trimming works now. Full Standby List purge requires SeProfileSingleProcessPrivilege."
                },
                Some(if ru {
                    "Запустить от администратора"
                } else {
                    "Run as administrator"
                }),
            ) {
                ctx.request_relaunch_admin();
            }
            ui.add_space(12.0);
        }

        if let Some(b) = self.breakdown_slot.data.clone() {
            let used_s = format!("{:.1}", b.used_bytes as f64 / (1024.0 * 1024.0 * 1024.0));
            let gb_unit = if ru { "ГБ" } else { "GB" };
            let total_s = format!(
                "{:.1} {gb_unit}",
                b.total_physical_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
            );
            let paged_s = Self::fmt_mb(b.paged_pool_bytes, ru);
            let nonpaged_s = Self::fmt_mb(b.non_paged_pool_bytes, ru);
            let cache_s = Self::fmt_mb(b.system_cache_bytes, ru);

            unified_kpi_strip(
                ui,
                &theme,
                &[
                    KpiCell {
                        label: if ru { "Использовано" } else { "Used RAM" },
                        top_right: &total_s,
                        value: &used_s,
                        unit: gb_unit,
                        sub: &format!("{:.0}%", b.usage_percent),
                        progress: Some((b.usage_percent / 100.0).clamp(0.0, 1.0)),
                        accent: true,
                    },
                    KpiCell {
                        label: if ru { "Выгружаемый пул" } else { "Paged pool" },
                        top_right: "",
                        value: &paged_s,
                        unit: "",
                        sub: if ru { "Память ядра" } else { "Kernel virtual pool" },
                        progress: None,
                        accent: false,
                    },
                    KpiCell {
                        label: if ru { "Невыгружаемый" } else { "Non-paged" },
                        top_right: "",
                        value: &nonpaged_s,
                        unit: "",
                        sub: if ru { "В физической RAM" } else { "Locked in RAM" },
                        progress: None,
                        accent: false,
                    },
                    KpiCell {
                        label: if ru { "Системный кэш" } else { "System cache" },
                        top_right: "",
                        value: &cache_s,
                        unit: "",
                        sub: if ru { "Файловый кэш ОС" } else { "OS file cache" },
                        progress: None,
                        accent: false,
                    },
                ],
            );

            ui.add_space(10.0);

            // Segmented Storage-Sense-style RAM bar card
            glass_card_simple(ui, &theme, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if ru {
                            "Распределение физической памяти"
                        } else {
                            "Physical memory breakdown"
                        })
                        .font(fonts::semibold(14.0))
                        .color(theme.text_primary()),
                    );
                    if let Some(res) = &self.last_purge {
                        glass_badge(
                            ui,
                            &theme,
                            &format!("{:.1} {}", res.mb_freed, if ru { "МБ" } else { "MB" }),
                            if res.success {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Warning
                            },
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let busy = self.purge_slot.in_flight;
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if ru { "Обновить" } else { "Refresh" },
                            Some(Icon::Refresh),
                            ButtonVariant::Secondary,
                            !self.breakdown_slot.in_flight,
                        )
                        .clicked()
                        {
                            self.breakdown_slot.start(|| {
                                memory::get_memory_breakdown_blocking().map_err(|e| e.to_string())
                            });
                        }
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if ru { "Очистить Standby" } else { "Purge standby" },
                            Some(Icon::Eraser),
                            ButtonVariant::Primary,
                            !busy,
                        )
                        .clicked()
                        {
                            self.purge_slot.start(|| {
                                memory::purge_standby_memory_blocking(StandbyPurgeMode::All)
                                    .map_err(|e| e.to_string())
                            });
                        }
                    });
                });

                ui.add_space(12.0);
                let active_gb = b.used_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
                let standby_gb = b.standby_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
                let modified_gb = b.modified_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
                let free_gb = b.free_bytes as f32 / (1024.0 * 1024.0 * 1024.0);
                let total_gb = (b.total_physical_bytes as f32 / (1024.0 * 1024.0 * 1024.0)).max(1.0);

                let used_txt = Self::fmt_gb(b.used_bytes, ru);
                let standby_txt = Self::fmt_gb(b.standby_bytes, ru);
                let modified_txt = Self::fmt_gb(b.modified_bytes, ru);
                let free_txt = Self::fmt_gb(b.free_bytes, ru);
                let standby_col = if theme.is_dark_visual() {
                    Color32::from_rgb(100, 116, 158)
                } else {
                    Color32::from_rgb(92, 112, 160)
                };

                segmented_storage_bar(
                    ui,
                    &theme,
                    &[
                        StorageSegment {
                            label: if ru { "Активно" } else { "Active" },
                            value_text: &used_txt,
                            amount: active_gb,
                            color: theme.accent,
                        },
                        StorageSegment {
                            label: "Standby",
                            value_text: &standby_txt,
                            amount: standby_gb,
                            color: standby_col,
                        },
                        StorageSegment {
                            label: "Modified",
                            value_text: &modified_txt,
                            amount: modified_gb,
                            color: theme.warning(),
                        },
                        StorageSegment {
                            label: if ru { "Свободно" } else { "Free" },
                            value_text: &free_txt,
                            amount: free_gb,
                            color: theme.track_bg(),
                        },
                    ],
                    total_gb,
                );
            });

            ui.add_space(6.0);

            let busy = self.purge_slot.in_flight;
            settings_card(
                ui,
                &theme,
                Icon::Layers,
                if ru {
                    "Обрезка рабочих наборов"
                } else {
                    "Working set trim"
                },
                if ru {
                    "Выгружает неиспользуемые страницы памяти фоновых процессов без перезапуска"
                } else {
                    "Reclaims unused memory pages from background processes without restarting them"
                },
                |ui| {
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Low-Prio Standby" } else { "Low-priority" },
                        None,
                        ButtonVariant::Secondary,
                        !busy,
                    )
                    .clicked()
                    {
                        self.purge_slot.start(|| {
                            memory::purge_standby_memory_blocking(StandbyPurgeMode::LowPriorityOnly)
                                .map_err(|e| e.to_string())
                        });
                    }
                    ui.add_space(6.0);
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Очистить Working Sets" } else { "Trim working sets" },
                        Some(Icon::Layers),
                        ButtonVariant::Secondary,
                        !busy,
                    )
                    .clicked()
                    {
                        self.purge_slot.start(|| {
                            memory::purge_working_sets_blocking(Vec::new())
                                .map_err(|e| e.to_string())
                        });
                    }
                },
            );
        } else {
            loading_shimmer(ui, &theme, 160.0, 8);
        }

        ui.add_space(10.0);

        // Live history sparkline
        let ram_samples: Vec<f32> = ctx.metrics_history.ram.iter().copied().collect();
        if ram_samples.len() >= 2 {
            glass_card_simple(ui, &theme, |ui| {
                ui.label(
                    RichText::new(if ru {
                        "Динамика загрузки RAM (%)"
                    } else {
                        "Live RAM usage history (%)"
                    })
                    .font(fonts::semibold(13.5))
                    .color(theme.text_primary()),
                );
                ui.add_space(6.0);
                sparkline_chart(ui, &theme, &ram_samples, 54.0, theme.accent, true);
            });
            ui.add_space(10.0);
        }

        // Auto-trimmer settings card
        if let Some(cfg) = self.cfg_draft.as_mut() {
            glass_card_simple(ui, &theme, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if ru {
                            "Фоновый авто-триммер памяти"
                        } else {
                            "Background RAM auto-trimmer"
                        })
                        .font(fonts::semibold(14.0))
                        .color(theme.text_primary()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        glass_switch(ui, &theme, &mut cfg.enabled);
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(if cfg.enabled {
                                if ru { "Вкл" } else { "On" }
                            } else if ru {
                                "Выкл"
                            } else {
                                "Off"
                            })
                            .font(fonts::semibold(12.0))
                            .color(if cfg.enabled {
                                theme.accent_text()
                            } else {
                                theme.text_muted()
                            }),
                        );
                    });
                });

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(24.0, 8.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if ru {
                                format!("Порог срабатывания: {:.0}%", cfg.threshold_percent)
                            } else {
                                format!("Trigger threshold: {:.0}%", cfg.threshold_percent)
                            })
                            .font(fonts::semibold(12.0))
                            .color(theme.text_secondary()),
                        );
                        glass_slider(ui, &theme, &mut cfg.threshold_percent, 50.0..=95.0, 220.0);
                    });

                    ui.vertical(|ui| {
                        let mut secs_f = cfg.interval_seconds as f32;
                        ui.label(
                            RichText::new(if ru {
                                format!("Интервал проверки: {} с", cfg.interval_seconds)
                            } else {
                                format!("Check interval: {} s", cfg.interval_seconds)
                            })
                            .font(fonts::semibold(12.0))
                            .color(theme.text_secondary()),
                        );
                        if glass_slider(ui, &theme, &mut secs_f, 30.0..=600.0, 220.0).changed() {
                            cfg.interval_seconds = secs_f.round() as u64;
                        }
                    });
                });

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(16.0, 8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        glass_switch(ui, &theme, &mut cfg.purge_standby);
                        ui.label(
                            RichText::new(if ru { "Очищать Standby" } else { "Purge standby" })
                                .font(fonts::regular(12.0))
                                .color(theme.text_secondary()),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        glass_switch(ui, &theme, &mut cfg.purge_working_sets);
                        ui.label(
                            RichText::new(if ru {
                                "Обрезать Working Sets"
                            } else {
                                "Trim working sets"
                            })
                            .font(fonts::regular(12.0))
                            .color(theme.text_secondary()),
                        );
                    });
                });

                ui.add_space(8.0);
                ui.label(
                    RichText::new(if ru {
                        "Исключения (через запятую)"
                    } else {
                        "Excluded processes (comma-separated)"
                    })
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
                            TextEdit::singleline(&mut self.excluded_text)
                                .frame(false)
                                .desired_width(ui.available_width())
                                .font(fonts::mono(12.0)),
                        );
                    });

                ui.add_space(10.0);
                let to_save = cfg.clone();
                let excl = self.excluded_text.clone();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Сохранить" } else { "Save config" },
                        Some(Icon::Save),
                        ButtonVariant::Primary,
                        !self.save_cfg_slot.in_flight,
                    )
                    .clicked()
                    {
                        let mut next = to_save;
                        next.excluded_process_names = excl
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        self.save_cfg_slot.start(move || {
                            memory::configure_ram_auto_trimmer(next).map_err(|e| e.to_string())
                        });
                    }
                });
            });
        }
    }
}
