//! Windows 11 Pure Mica Hardware Health view (`HardwareHealthView`):
//! - Zero-mock storage SMART telemetry + CrystalDiskInfo attribution (`AGENTS.md §3`)
//! - Explicit `fluent_info_bar` elevation requirement when non-elevated
//! - Crisp `settings_card` rows for drives, battery, and Windows power schemes

use egui::{vec2, RichText, Ui};
use wiscripts_windows_lib::hardware_health::{
    enable_ultimate_performance_scheme_blocking, get_battery_health_analytics_blocking,
    get_power_schemes_blocking, get_storage_devices_health_blocking,
    set_active_power_scheme_blocking, BatteryHealthAnalytics, PowerSchemeInfo, StorageDeviceHealth,
};

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_info_bar, glass_badge, glass_button, glass_button_enabled,
    loading_shimmer, progress_bar, settings_card, BadgeTone, ButtonVariant,
};

const CRYSTALDISK_URL: &str = "https://github.com/hiyohiyo/CrystalDiskInfo";

/// Displays authentic SMART drive telemetry, battery wear, and power schemes.
pub struct HardwareHealthView {
    storage_slot: PolledSlot<Vec<StorageDeviceHealth>>,
    battery_slot: PolledSlot<BatteryHealthAnalytics>,
    schemes_slot: PolledSlot<Vec<PowerSchemeInfo>>,
    action_slot: PolledSlot<String>,
    initialized: bool,
}

impl Default for HardwareHealthView {
    fn default() -> Self {
        Self {
            storage_slot: PolledSlot::new(),
            battery_slot: PolledSlot::new(),
            schemes_slot: PolledSlot::new(),
            action_slot: PolledSlot::new(),
            initialized: false,
        }
    }
}

impl HardwareHealthView {
    fn refresh_all(&mut self) {
        self.storage_slot
            .start(|| get_storage_devices_health_blocking().map_err(|e| e.to_string()));
        self.battery_slot
            .start(|| get_battery_health_analytics_blocking().map_err(|e| e.to_string()));
        self.schemes_slot
            .start(|| get_power_schemes_blocking().map_err(|e| e.to_string()));
    }

    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !self.initialized {
            self.initialized = true;
            self.refresh_all();
        }

        let mut changed = false;
        changed |= self.storage_slot.poll();
        changed |= self.battery_slot.poll();
        changed |= self.schemes_slot.poll();
        if self.action_slot.poll() {
            changed = true;
            if let Some(msg) = self.action_slot.data.take() {
                ctx.toast(
                    if ru { "Схема питания" } else { "Power scheme" },
                    msg,
                    BadgeTone::Success,
                );
                self.schemes_slot
                    .start(|| get_power_schemes_blocking().map_err(|e| e.to_string()));
            } else if let Some(err) = self.action_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка питания" } else { "Power error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
        if changed {
            ui.ctx().request_repaint();
        }

        // Compact section toolbar (parent shell renders page title + SelectorBar)
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru {
                    "Накопители, батарея и схемы питания"
                } else {
                    "Storage drives, battery, and power plans"
                })
                .font(fonts::regular(12.5))
                .color(theme.text_secondary()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = self.storage_slot.in_flight
                    || self.battery_slot.in_flight
                    || self.schemes_slot.in_flight;
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Обновить" } else { "Refresh" },
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    !busy,
                )
                .clicked()
                {
                    self.refresh_all();
                }
            });
        });
        ui.add_space(6.0);

        // Mandatory AGENTS.md §3 elevation notice when non-elevated
        if !ctx.is_elevated {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Warning,
                if ru {
                    "Требуются права админа для SMART"
                } else {
                    "Administrator rights required for SMART"
                },
                if ru {
                    "Отображаются только доступные данные Windows без заглушек."
                } else {
                    "Showing only authentic non-elevated Windows telemetry."
                },
                Some(if ru {
                    "Повысить права"
                } else {
                    "Elevate"
                }),
            ) {
                ctx.request_relaunch_admin();
            }
            ui.add_space(8.0);
        }

        // 1. Storage SMART Devices
        ui.label(
            RichText::new(if ru { "Накопители" } else { "Storage drives" })
                .font(fonts::semibold(14.0))
                .color(theme.text_primary()),
        );
        ui.add_space(6.0);

        if self.storage_slot.in_flight && self.storage_slot.data.is_none() {
            loading_shimmer(ui, &theme, 62.0, 8);
        } else if let Some(err) = self.storage_slot.error.as_deref() {
            empty_state(
                ui,
                &theme,
                Icon::AlertTriangle,
                if ru {
                    "Не удалось опросить накопители"
                } else {
                    "Failed to query drives"
                },
                err,
            );
        } else if let Some(drives) = self.storage_slot.data.as_ref() {
            if drives.is_empty() {
                empty_state(
                    ui,
                    &theme,
                    Icon::HardDrive,
                    if ru {
                        "Накопители не обнаружены"
                    } else {
                        "No storage devices found"
                    },
                    if ru {
                        "Попробуйте обновить список с правами администратора."
                    } else {
                        "Try refreshing with Administrator privileges."
                    },
                );
            } else {
                for d in drives {
                    let letters = if d.drive_letters.is_empty() {
                        String::new()
                    } else {
                        format!("{}  ", d.drive_letters.join(", "))
                    };
                    let size_gb = d.size_bytes as f64 / 1_073_741_824.0;
                    let fw = if d.firmware_revision.is_empty() {
                        "—"
                    } else {
                        &d.firmware_revision
                    };
                    let desc = format!(
                        "{letters}{:.0} GB  FW {fw}  {} {}",
                        size_gb,
                        d.power_on_hours,
                        if ru { "ч" } else { "hrs" },
                    );
                    let title = if d.model.is_empty() {
                        &d.device_id
                    } else {
                        &d.model
                    };
                    settings_card(ui, &theme, Icon::HardDrive, title, &desc, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if !d.bus_type.is_empty() {
                                glass_badge(ui, &theme, &d.bus_type, BadgeTone::Neutral);
                            }
                            if d.temperature_celsius > 0.0 {
                                glass_badge(
                                    ui,
                                    &theme,
                                    &format!("{:.0}°C", d.temperature_celsius),
                                    if d.temperature_celsius >= 60.0 {
                                        BadgeTone::Warning
                                    } else {
                                        BadgeTone::Neutral
                                    },
                                );
                            }
                            if d.health_percentage > 0 {
                                ui.label(
                                    RichText::new(format!("{}%", d.health_percentage))
                                        .font(fonts::semibold(14.0))
                                        .color(theme.text_primary()),
                                );
                            } else if !d.smart_status.is_empty() {
                                glass_badge(ui, &theme, &d.smart_status, BadgeTone::Success);
                            }
                        });
                    });
                    if d.health_percentage > 0 {
                        ui.add_space(2.0);
                        progress_bar(
                            ui,
                            &theme,
                            d.health_percentage as f32 / 100.0,
                            3.0,
                            Some(if d.health_percentage >= 80 {
                                theme.accent
                            } else if d.health_percentage >= 50 {
                                theme.warning()
                            } else {
                                theme.danger()
                            }),
                        );
                    }
                    ui.add_space(6.0);
                }
            }
        }

        ui.add_space(8.0);

        // 2. Battery Analytics
        ui.label(
            RichText::new(if ru { "Батарея" } else { "Battery" })
                .font(fonts::semibold(14.0))
                .color(theme.text_primary()),
        );
        ui.add_space(6.0);

        if self.battery_slot.in_flight && self.battery_slot.data.is_none() {
            loading_shimmer(ui, &theme, 56.0, 8);
        } else if let Some(b) = self.battery_slot.data.as_ref() {
            if !b.has_battery {
                settings_card(
                    ui,
                    &theme,
                    Icon::Battery,
                    if ru {
                        "Батарея не обнаружена"
                    } else {
                        "No battery detected"
                    },
                    if ru {
                        "Питание от сети (стационарный ПК)"
                    } else {
                        "Desktop system powered directly from AC"
                    },
                    |ui| {
                        glass_badge(ui, &theme, if ru { "Сеть" } else { "AC" }, BadgeTone::Neutral);
                    },
                );
            } else {
                let state_label = if b.is_charging {
                    if ru { "Зарядка" } else { "Charging" }
                } else if b.is_ac_online {
                    if ru { "От сети" } else { "AC online" }
                } else if ru {
                    "От батареи"
                } else {
                    "On battery"
                };
                let mut details = vec![state_label.to_string()];
                if let Some(wear) = b.wear_level_percent {
                    details.push(format!(
                        "{} {wear:.1}%",
                        if ru { "Износ" } else { "Wear" }
                    ));
                }
                if let (Some(full), Some(des)) =
                    (b.full_charge_capacity_mwh, b.designed_capacity_mwh)
                {
                    details.push(format!("{full} / {des} mWh"));
                }
                if let Some(cycles) = b.cycle_count {
                    details.push(format!(
                        "{cycles} {}",
                        if ru { "циклов" } else { "cycles" }
                    ));
                }
                let desc = details.join("  ");
                settings_card(
                    ui,
                    &theme,
                    Icon::Battery,
                    if ru {
                        "Состояние аккумулятора"
                    } else {
                        "Battery health"
                    },
                    &desc,
                    |ui| {
                        ui.label(
                            RichText::new(format!("{}%", b.battery_percentage))
                                .font(fonts::semibold(18.0))
                                .color(if b.battery_percentage <= 20 {
                                    theme.danger()
                                } else {
                                    theme.text_primary()
                                }),
                        );
                    },
                );
            }
        }

        ui.add_space(10.0);

        // 3. Power Schemes
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru {
                    "Схемы питания Windows"
                } else {
                    "Windows power plans"
                })
                .font(fonts::semibold(14.0))
                .color(theme.text_primary()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru {
                        "Максимальная производительность"
                    } else {
                        "Enable Ultimate"
                    },
                    Some(Icon::Zap),
                    ButtonVariant::Primary,
                    !self.action_slot.in_flight,
                )
                .clicked()
                {
                    self.action_slot.start(move || {
                        enable_ultimate_performance_scheme_blocking()
                            .map(|s| {
                                if ru {
                                    format!("Активирована схема: {}", s.name)
                                } else {
                                    format!("Enabled: {}", s.name)
                                }
                            })
                            .map_err(|e| e.to_string())
                    });
                }
            });
        });
        ui.add_space(4.0);

        if self.schemes_slot.in_flight && self.schemes_slot.data.is_none() {
            loading_shimmer(ui, &theme, 56.0, 8);
        } else if let Some(schemes) = self.schemes_slot.data.as_ref() {
            for s in schemes {
                let guid = s.guid.clone();
                let name = s.name.clone();
                settings_card(ui, &theme, Icon::Power, &s.name, &s.guid, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if s.is_ultimate_performance {
                            glass_badge(ui, &theme, "Ultimate", BadgeTone::Info);
                        }
                        if s.is_active {
                            glass_badge(
                                ui,
                                &theme,
                                if ru { "Активна" } else { "Active" },
                                BadgeTone::Success,
                            );
                        } else if glass_button_enabled(
                            ui,
                            &theme,
                            if ru { "Выбрать" } else { "Activate" },
                            None,
                            ButtonVariant::Secondary,
                            !self.action_slot.in_flight,
                        )
                        .clicked()
                        {
                            self.action_slot.start(move || {
                                set_active_power_scheme_blocking(guid)
                                    .map(|_| name)
                                    .map_err(|e| e.to_string())
                            });
                        }
                    });
                });
                ui.add_space(3.0);
            }
        }

        ui.add_space(6.0);

        // Mandatory AGENTS.md §3 open-source attribution footer
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
            ui.label(
                RichText::new(if ru {
                    "SMART IOCTL по открытым спецификациям CrystalDiskInfo (Noriyuki Miyazaki / hiyohiyo)."
                } else {
                    "SMART IOCTL references CrystalDiskInfo by Noriyuki Miyazaki (hiyohiyo)."
                })
                .font(fonts::regular(11.5))
                .color(theme.text_muted()),
            );
            if glass_button(
                ui,
                &theme,
                "CrystalDiskInfo",
                Some(Icon::ExternalLink),
                ButtonVariant::Ghost,
            )
            .clicked()
            {
                let _ = backend::open_url(CRYSTALDISK_URL);
            }
        });
    }
}
