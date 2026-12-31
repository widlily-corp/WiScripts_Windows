//! Windows 11 Pure Mica Overview (`DashboardView`) matching `mica_v2_01_overview.png`:
//! - Clean hero bar (`DESKTOP-MLR92IP`, quiet badge, `Диагностика` + accent `Игровой буст`)
//! - Single unified 4-column Mica KPI card with `1px` vertical hairlines and `2px` bottom bars
//! - `Быстрое управление` — 4 crisp `settings_card_nav` rows
//! - `Частые разделы` — 3 compact Fluent navigation tiles

use egui::{vec2, Align, Layout, RichText, Sense, Ui};
use std::time::Duration;
use wiscripts_windows_lib::metrics::SystemTemperaturesPayload;

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::nav::TabId;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    glass_badge, glass_button, glass_card, page_title_bar, settings_card, settings_card_nav,
    unified_kpi_strip, BadgeTone, ButtonVariant, CardOptions, KpiCell,
};

/// Dashboard overview tab rendered with real-time `MetricsSnapshot` data.
pub struct DashboardView {
    temps_slot: PolledSlot<SystemTemperaturesPayload>,
    temp_requested_once: bool,
    hostname: String,
}

impl Default for DashboardView {
    fn default() -> Self {
        Self {
            temps_slot: PolledSlot::new(),
            temp_requested_once: false,
            hostname: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".to_string()),
        }
    }
}

impl DashboardView {
    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();

        // Poll real temperatures asynchronously every 6 seconds (never blocks render thread).
        if self.temps_slot.poll() {
            ui.ctx().request_repaint();
        }
        if !self.temp_requested_once || self.temps_slot.is_stale(Duration::from_secs(6)) {
            self.temp_requested_once = true;
            self.temps_slot.start(backend::fetch_temperatures);
        }

        let theme = ctx.theme.clone();
        let snap = ctx.latest_metrics;
        let host = self.hostname.as_str();

        // 1. Page title bar + host metadata + actions
        page_title_bar(
            ui,
            &theme,
            if ru { "Обзор" } else { "Overview" },
            None,
            |ui| {
                if glass_button(
                    ui,
                    &theme,
                    if ru { "Игровой буст" } else { "Game Boost" },
                    Some(Icon::Zap),
                    ButtonVariant::Primary,
                )
                .clicked()
                {
                    ctx.navigate(TabId::GamingLatency);
                }
                if glass_button(
                    ui,
                    &theme,
                    if ru { "Диагностика" } else { "Diagnostics" },
                    Some(Icon::Activity),
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    ctx.navigate(TabId::Diagnostics);
                }
            },
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(
                RichText::new(host)
                    .font(fonts::mono(12.2))
                    .color(theme.text_secondary()),
            );
            glass_badge(
                ui,
                &theme,
                if ctx.is_elevated {
                    if ru { "Администратор" } else { "Administrator" }
                } else if ru {
                    "Обычный режим"
                } else {
                    "Standard mode"
                },
                if ctx.is_elevated {
                    BadgeTone::Success
                } else {
                    BadgeTone::Neutral
                },
            );
            if let Some(uptime) = snap.and_then(|s| s.uptime_secs) {
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        if ru { "Аптайм" } else { "Uptime" },
                        format_uptime(uptime, ru)
                    ))
                    .font(fonts::regular(12.0))
                    .color(theme.text_muted()),
                );
            }
            if let Some(procs) = snap.and_then(|s| s.process_count) {
                ui.label(
                    RichText::new(format!(
                        "{procs} {}",
                        if ru { "процессов" } else { "processes" }
                    ))
                    .font(fonts::regular(12.0))
                    .color(theme.text_muted()),
                );
            }
        });

        ui.add_space(18.0);

        // 2. Unified 4-column Pure Mica KPI strip
        let cpu_temp = self
            .temps_slot
            .data
            .as_ref()
            .and_then(|t| t.cpu_temp_celsius);
        let gpu_temp = self
            .temps_slot
            .data
            .as_ref()
            .and_then(|t| t.gpu_temp_celsius);

        let (cpu_pct, ram_pct, ram_used_gb, ram_total_gb, disk_mb_s, net_kb_s, cores) =
            if let Some(s) = snap {
                let m = &s.metrics;
                let disk =
                    (m.disk_read_bytes_per_sec + m.disk_write_bytes_per_sec) / (1024.0 * 1024.0);
                let net = (m.network_rx_bytes_per_sec + m.network_tx_bytes_per_sec) / 1024.0;
                (
                    m.cpu_usage_percent,
                    m.memory_usage_percent,
                    m.memory_used_mb as f64 / 1024.0,
                    m.memory_total_mb as f64 / 1024.0,
                    disk,
                    net,
                    m.cpu_core_count,
                )
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0)
            };

        let cpu_val = if snap.is_some() {
            format!("{cpu_pct:.1}")
        } else {
            "—".to_string()
        };
        let cpu_tr = cpu_temp
            .map(|t| format!("{t:.0}°C"))
            .unwrap_or_default();
        let cpu_sub = if cores > 0 {
            if ru {
                format!("{cores} потоков")
            } else {
                format!("{cores} threads")
            }
        } else if ru {
            "Сбор данных".to_string()
        } else {
            "Sampling".to_string()
        };

        let ram_val = if snap.is_some() {
            format!("{ram_used_gb:.1}")
        } else {
            "—".to_string()
        };
        let ram_unit = if ru { "ГБ" } else { "GB" };
        let ram_tr = if snap.is_some() {
            format!("{ram_pct:.0}%")
        } else {
            String::new()
        };
        let ram_sub = if snap.is_some() {
            if ru {
                format!("из {ram_total_gb:.1} ГБ")
            } else {
                format!("of {ram_total_gb:.1} GB")
            }
        } else {
            String::new()
        };

        let disk_val = if snap.is_some() {
            format!("{disk_mb_s:.1}")
        } else {
            "—".to_string()
        };
        let disk_unit = if ru { "МБ/с" } else { "MB/s" };

        let net_is_mb = net_kb_s >= 1024.0;
        let net_val = if snap.is_some() {
            if net_is_mb {
                format!("{:.2}", net_kb_s / 1024.0)
            } else {
                format!("{net_kb_s:.0}")
            }
        } else {
            "—".to_string()
        };
        let net_unit = if net_is_mb {
            if ru { "МБ/с" } else { "MB/s" }
        } else if ru {
            "КБ/с"
        } else {
            "KB/s"
        };

        unified_kpi_strip(
            ui,
            &theme,
            &[
                KpiCell {
                    label: if ru { "Процессор" } else { "Processor" },
                    top_right: &cpu_tr,
                    value: &cpu_val,
                    unit: "%",
                    sub: &cpu_sub,
                    progress: snap.map(|_| (cpu_pct / 100.0).clamp(0.0, 1.0)),
                    accent: true,
                },
                KpiCell {
                    label: if ru { "Память" } else { "Memory" },
                    top_right: &ram_tr,
                    value: &ram_val,
                    unit: ram_unit,
                    sub: &ram_sub,
                    progress: snap.map(|_| (ram_pct / 100.0).clamp(0.0, 1.0)),
                    accent: false,
                },
                KpiCell {
                    label: if ru { "Диск" } else { "Disk" },
                    top_right: "",
                    value: &disk_val,
                    unit: disk_unit,
                    sub: if ru {
                        "Чтение и запись"
                    } else {
                        "Read and write"
                    },
                    progress: None,
                    accent: false,
                },
                KpiCell {
                    label: if ru { "Сеть" } else { "Network" },
                    top_right: "",
                    value: &net_val,
                    unit: net_unit,
                    sub: if ru {
                        "Приём и отдача"
                    } else {
                        "Receive and send"
                    },
                    progress: None,
                    accent: false,
                },
            ],
        );

        ui.add_space(22.0);

        // 3. Quick Management SettingsCards
        ui.label(
            RichText::new(if ru {
                "Быстрое управление"
            } else {
                "Quick management"
            })
            .font(fonts::semibold(14.0))
            .color(theme.text_primary()),
        );
        ui.add_space(8.0);

        if settings_card_nav(
            ui,
            &theme,
            Icon::Eraser,
            if ru {
                "Очистка системы"
            } else {
                "System cleaner"
            },
            if ru {
                "Временные файлы, кэш обновлений и шейдеры GPU"
            } else {
                "Temporary files, update cache, and GPU shaders"
            },
            "",
            if ru { "Открыть" } else { "Open" },
        )
        .clicked()
        {
            ctx.navigate(TabId::SystemCleaner);
        }
        ui.add_space(5.0);

        let ram_right = if snap.is_some() {
            format!("{ram_used_gb:.1} / {ram_total_gb:.1} {}", if ru { "ГБ" } else { "GB" })
        } else {
            "—".to_string()
        };
        if settings_card_nav(
            ui,
            &theme,
            Icon::Layers,
            if ru { "Умная память" } else { "Smart RAM" },
            if ru {
                "Очистка Standby-списков и автотримминг процессов"
            } else {
                "Standby memory purge and automatic working-set trim"
            },
            &ram_right,
            if ru { "Оптимизировать" } else { "Optimize" },
        )
        .clicked()
        {
            ctx.navigate(TabId::SmartRam);
        }
        ui.add_space(5.0);

        if settings_card_nav(
            ui,
            &theme,
            Icon::HardDrive,
            if ru { "Здоровье SSD" } else { "SSD health" },
            if ctx.is_elevated {
                if ru {
                    "SMART, износ ячеек, батарея и схемы питания"
                } else {
                    "SMART telemetry, wear level, battery, and power plans"
                }
            } else if ru {
                "Для полного чтения SMART требуются права администратора"
            } else {
                "Administrator rights required for full SMART telemetry"
            },
            "",
            if ctx.is_elevated {
                if ru { "Доступно" } else { "Ready" }
            } else if ru {
                "Нужны права"
            } else {
                "Admin needed"
            },
        )
        .clicked()
        {
            ctx.navigate(TabId::HardwareHealth);
        }
        ui.add_space(5.0);

        let sensors_summary = match (cpu_temp, gpu_temp) {
            (Some(c), Some(g)) => format!("CPU {c:.0}°C  GPU {g:.0}°C"),
            (Some(c), None) => format!("CPU {c:.0}°C"),
            (None, Some(g)) => format!("GPU {g:.0}°C"),
            (None, None) => {
                if ru {
                    "Нет датчика".to_string()
                } else {
                    "No sensor".to_string()
                }
            }
        };
        let sensors_desc = match self.temps_slot.data.as_ref().map(|t| t.sensor_source.as_str()) {
            Some(src) if !src.is_empty() => format!(
                "{} ({src})",
                if ru {
                    "Показания NVML, AMD ADL, ACPI"
                } else {
                    "Live readings from NVML, AMD ADL, ACPI"
                }
            ),
            _ => if ru {
                "Показания NVML, AMD ADL, ACPI и системных сенсоров".to_string()
            } else {
                "Live readings from NVML, AMD ADL, ACPI, and system probes".to_string()
            },
        };
        settings_card(
            ui,
            &theme,
            Icon::Thermometer,
            if ru {
                "Датчики температуры"
            } else {
                "Temperature sensors"
            },
            &sensors_desc,
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.label(
                        RichText::new(&sensors_summary)
                            .font(fonts::mono(12.0))
                            .color(theme.text_primary()),
                    );
                    if glass_button(
                        ui,
                        &theme,
                        if ru { "Обновить" } else { "Refresh" },
                        Some(Icon::Refresh),
                        ButtonVariant::Secondary,
                    )
                    .clicked()
                    {
                        self.temps_slot.start(backend::fetch_temperatures);
                        ctx.toast(
                            if ru {
                                "Обновление датчиков"
                            } else {
                                "Refreshing sensors"
                            },
                            if ru {
                                "Опрос NVML, AMD ADL и ACPI"
                            } else {
                                "Polling NVML, AMD ADL, and ACPI"
                            },
                            BadgeTone::Info,
                        );
                    }
                });
            },
        );

        ui.add_space(22.0);

        // 4. Frequent Sections — 3 compact Fluent navigation tiles
        ui.label(
            RichText::new(if ru {
                "Частые разделы"
            } else {
                "Frequent sections"
            })
            .font(fonts::semibold(14.0))
            .color(theme.text_primary()),
        );
        ui.add_space(8.0);

        ui.columns(3, |cols| {
            if quick_nav_tile(
                &mut cols[0],
                &theme,
                Icon::Terminal,
                if ru {
                    "Скрипты PowerShell"
                } else {
                    "PowerShell scripts"
                },
                if ru {
                    "Библиотека и безопасный запуск"
                } else {
                    "Synced library and safe runner"
                },
            ) {
                ctx.navigate(TabId::ScriptRunner);
            }
            if quick_nav_tile(
                &mut cols[1],
                &theme,
                Icon::Power,
                if ru {
                    "Автозагрузка и задачи"
                } else {
                    "Startup and tasks"
                },
                if ru {
                    "Управление запуском Windows"
                } else {
                    "Manage Windows startup entries"
                },
            ) {
                ctx.navigate(TabId::Startup);
            }
            if quick_nav_tile(
                &mut cols[2],
                &theme,
                Icon::ShieldCheck,
                if ru {
                    "Сетевой экран"
                } else {
                    "Network shield"
                },
                if ru {
                    "Активные соединения и правила"
                } else {
                    "Live connections and firewall"
                },
            ) {
                ctx.navigate(TabId::NetworkShield);
            }
        });
    }
}

fn quick_nav_tile(
    ui: &mut Ui,
    theme: &crate::theme::GlassTheme,
    icon: Icon,
    title: &str,
    subtitle: &str,
) -> bool {
    let mut clicked = false;
    let resp = glass_card(
        ui,
        theme,
        CardOptions::elevated().with_padding(14.0, 12.0),
        |ui| {
            ui.set_min_height(46.0);
            ui.horizontal(|ui| {
                let row_w = ui.available_width();
                let icon_w = 24.0;
                let chevron_w = 22.0;
                let text_w = (row_w - icon_w - chevron_w - 8.0).max(60.0);

                let (ic_r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icons::draw(ui.painter(), ic_r, icon, theme.text_secondary());
                ui.add_space(4.0);
                ui.allocate_ui_with_layout(
                    vec2(text_w, 42.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_max_width(text_w);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new(title)
                                    .font(fonts::semibold(13.0))
                                    .color(theme.text_primary()),
                            )
                            .truncate(),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(subtitle)
                                    .font(fonts::regular(11.0))
                                    .color(theme.text_muted()),
                            )
                            .truncate(),
                        );
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (ch_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    icons::draw(ui.painter(), ch_r, Icon::ChevronRight, theme.text_muted());
                });
            });
        },
    )
    .response;
    let interact = ui.interact(
        resp.rect,
        ui.id().with(("quick_nav_tile", title)),
        Sense::click(),
    );
    if interact.clicked() {
        clicked = true;
    }
    if interact.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    clicked
}

fn format_uptime(secs: u64, ru: bool) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    if days > 0 {
        if ru {
            format!("{days} д {hours} ч {mins} м")
        } else {
            format!("{days}d {hours}h {mins}m")
        }
    } else if ru {
        format!("{hours} ч {mins} м")
    } else {
        format!("{hours}h {mins}m")
    }
}
