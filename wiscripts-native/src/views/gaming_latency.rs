//! Gaming Latency, High-Resolution NT Timer & Game Boost (Windows 11 Pure Mica / Fluent 2).

use std::collections::VecDeque;
use std::time::Duration;

use egui::{Align, ComboBox, Id, Layout, RichText, ScrollArea, Vec2};
use wiscripts_windows_lib::gaming::{
    self,
    daemon::{self, DaemonStatus, GameOptimizationConfig, ProcessSelectorItem},
    GameBoostStatus, LatencyMetrics, TimerResolutionInfo,
};

use crate::backend::PolledSlot;
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    dual_line_chart, empty_state, fluent_checkbox, fluent_info_bar, glass_badge,
    glass_button_enabled, glass_card_simple, glass_list_row, glass_search_input, glass_switch,
    loading_shimmer, segmented_control, settings_card, BadgeTone, ButtonVariant,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TimerPreset {
    Ultra05,
    Balanced10,
    Auto,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PriorityPreset {
    High,
    Normal,
}

impl PriorityPreset {
    fn label(self, ru: bool) -> &'static str {
        match self {
            Self::High => {
                if ru {
                    "Высокий"
                } else {
                    "High"
                }
            }
            Self::Normal => {
                if ru {
                    "Обычный"
                } else {
                    "Normal"
                }
            }
        }
    }
}

pub struct GamingLatencyView {
    latency_slot: PolledSlot<LatencyMetrics>,
    boost_slot: PolledSlot<GameBoostStatus>,
    daemon_slot: PolledSlot<DaemonStatus>,
    procs_slot: PolledSlot<Vec<ProcessSelectorItem>>,
    timer_slot: PolledSlot<TimerResolutionInfo>,
    /// Real scheduler wakeup jitter converted to milliseconds (`us / 1000.0`).
    dpc_ms_history: VecDeque<f32>,
    proc_search: String,
    priority_preset: PriorityPreset,
    opt_pin_physical: bool,
    opt_timer_res: bool,
    opt_purge_standby: bool,
    opt_suspend_services: bool,
    initial_procs_loaded: bool,
}

impl Default for GamingLatencyView {
    fn default() -> Self {
        Self {
            latency_slot: PolledSlot::new(),
            boost_slot: PolledSlot::new(),
            daemon_slot: PolledSlot::new(),
            procs_slot: PolledSlot::new(),
            timer_slot: PolledSlot::new(),
            dpc_ms_history: VecDeque::with_capacity(64),
            proc_search: String::new(),
            priority_preset: PriorityPreset::High,
            opt_pin_physical: true,
            opt_timer_res: true,
            opt_purge_standby: false,
            opt_suspend_services: true,
            initial_procs_loaded: false,
        }
    }
}

impl GamingLatencyView {
    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();

        if self.latency_slot.is_stale(Duration::from_secs(2)) {
            self.latency_slot.start(|| {
                gaming::get_latency_metrics_blocking().map_err(|e| e.to_string())
            });
        }
        if self.boost_slot.is_stale(Duration::from_secs(3)) {
            self.boost_slot
                .start(|| gaming::get_game_boost_status().map_err(|e| e.to_string()));
        }
        if self.daemon_slot.is_stale(Duration::from_secs(3)) {
            self.daemon_slot
                .start(|| gaming::get_daemon_status().map_err(|e| e.to_string()));
        }
        if !self.initial_procs_loaded {
            self.initial_procs_loaded = true;
            self.procs_slot.start(|| {
                daemon::get_running_processes_for_selector().map_err(|e| e.to_string())
            });
        }

        if self.latency_slot.poll() {
            if let Some(m) = &self.latency_slot.data {
                if self.dpc_ms_history.len() >= 60 {
                    self.dpc_ms_history.pop_front();
                }
                self.dpc_ms_history
                    .push_back((m.current_latency_us / 1000.0) as f32);
            }
        }
        if self.boost_slot.poll() {
            if let Some(err) = self.boost_slot.error.clone() {
                ctx.toast("Game Boost", err, BadgeTone::Danger);
            }
        }
        if self.daemon_slot.poll() {
            if let Some(err) = self.daemon_slot.error.clone() {
                ctx.toast("Daemon", err, BadgeTone::Danger);
            }
        }
        self.procs_slot.poll();

        if self.timer_slot.poll() {
            if let Some(info) = self.timer_slot.data.take() {
                let ms = info.current_resolution_100ns as f32 / 10_000.0;
                ctx.toast(
                    if ru {
                        "Таймер обновлён"
                    } else {
                        "Timer updated"
                    },
                    format!("{ms:.2} ms"),
                    BadgeTone::Success,
                );
                self.latency_slot.start(|| {
                    gaming::get_latency_metrics_blocking().map_err(|e| e.to_string())
                });
            } else if let Some(err) = self.timer_slot.error.clone() {
                ctx.toast(
                    if ru {
                        "Ошибка таймера"
                    } else {
                        "Timer error"
                    },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    fn set_timer(&mut self, res_100ns: u32) {
        self.timer_slot
            .start(move || gaming::set_timer_resolution(res_100ns).map_err(|e| e.to_string()));
    }

    fn adaptive_dpc_max(series: &[f32]) -> f32 {
        let peak = series.iter().copied().fold(0.5_f32, f32::max);
        if peak <= 1.0 {
            1.0
        } else if peak <= 2.0 {
            2.0
        } else if peak <= 5.0 {
            5.0
        } else {
            (peak * 1.25).ceil()
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        self.poll_all(ctx);
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        // Compact WinUI 3 InfoBar for non-elevated sessions (matches mica_v2_02)
        if !ctx.is_elevated {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Info,
                if ru { "Обычный режим" } else { "Standard mode" },
                if ru {
                    "Приоритет процессов и остановка служб работают стабильнее с правами администратора."
                } else {
                    "Process priority tuning and service suspension require Administrator privileges."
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

        let boost_enabled = self
            .boost_slot
            .data
            .as_ref()
            .map(|b| b.enabled)
            .unwrap_or(false);
        let mut auto_detect = self
            .daemon_slot
            .data
            .as_ref()
            .map(|d| d.auto_detect)
            .unwrap_or(false);
        let boosted_name = self
            .daemon_slot
            .data
            .as_ref()
            .and_then(|d| d.boosted_name.clone())
            .or_else(|| {
                self.boost_slot
                    .data
                    .as_ref()
                    .and_then(|b| b.boosted_process_name.clone())
            });
        let boosted_pid = self
            .daemon_slot
            .data
            .as_ref()
            .and_then(|d| d.boosted_pid)
            .or_else(|| self.boost_slot.data.as_ref().and_then(|b| b.boosted_pid));

        // Dual-axis CPU (%) vs DPC latency (ms) Pure Mica Chart Card (independent Y axes!)
        let cpu_series: Vec<f32> = ctx.metrics_history.cpu.iter().copied().collect();
        let dpc_series: Vec<f32> = self.dpc_ms_history.iter().copied().collect();
        let cpu_cur = cpu_series.last().copied().unwrap_or(0.0);
        let cpu_peak = cpu_series.iter().copied().fold(20.0_f32, f32::max);
        let cpu_max = if cpu_peak <= 30.0 {
            30.0
        } else if cpu_peak <= 60.0 {
            60.0
        } else {
            100.0
        };
        let dpc_max = Self::adaptive_dpc_max(&dpc_series);
        let dpc_cur = dpc_series.last().copied().unwrap_or(0.0);

        glass_card_simple(ui, &theme, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if ru {
                            "Загрузка CPU и задержка DPC"
                        } else {
                            "CPU load and DPC jitter"
                        })
                        .font(fonts::semibold(14.0))
                        .color(theme.text_primary()),
                    );
                    if let Some(m) = &self.latency_slot.data {
                        ui.label(
                            RichText::new(format!(
                                "DPC/s {}    Avg {:.2} ms    Max {:.2} ms",
                                m.dpc_rate_per_sec,
                                m.average_latency_us / 1000.0,
                                m.max_latency_us / 1000.0
                            ))
                            .font(fonts::mono(11.0))
                            .color(theme.text_muted()),
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(m) = &self.latency_slot.data {
                        let tone = match m.status.as_str() {
                            "Optimal" => BadgeTone::Success,
                            "Moderate" => BadgeTone::Warning,
                            _ => BadgeTone::Danger,
                        };
                        glass_badge(ui, &theme, &m.status, tone);
                    }
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!("DPC {dpc_cur:.2} ms"))
                            .font(fonts::mono(11.0))
                            .color(theme.warning()),
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(format!("CPU {cpu_cur:.1}%"))
                            .font(fonts::mono(11.0))
                            .color(theme.accent_text()),
                    );
                });
            });
            ui.add_space(10.0);
            dual_line_chart(
                ui,
                &theme,
                &cpu_series,
                "CPU",
                "%",
                cpu_max,
                theme.accent,
                &dpc_series,
                "DPC",
                "ms",
                dpc_max,
                theme.warning(),
                154.0,
                if ru { "60 с" } else { "60 s" },
            );
        });

        ui.add_space(10.0);

        // 3 Clean WinUI 3 SettingsCards matching mica_v2_02
        let res_100ns = self
            .latency_slot
            .data
            .as_ref()
            .map(|m| m.timer_resolution_100ns)
            .unwrap_or(156250);
        let res_ms = res_100ns as f32 / 10_000.0;
        let current_preset = if res_ms <= 0.6 {
            TimerPreset::Ultra05
        } else if res_ms <= 1.2 {
            TimerPreset::Balanced10
        } else {
            TimerPreset::Auto
        };
        let mut selected_preset = current_preset;

        settings_card(
            ui,
            &theme,
            Icon::Clock,
            if ru {
                "Таймер Windows NT"
            } else {
                "Windows NT timer resolution"
            },
            &if ru {
                format!("Текущий интервал {res_ms:.2} мс. Более низкое значение снижает джиттер планировщика.")
            } else {
                format!("Current interval {res_ms:.2} ms. Lower values reduce scheduler wakeup jitter.")
            },
            |ui| {
                if segmented_control(
                    ui,
                    &theme,
                    Id::new("nt_timer_seg"),
                    &[
                        (TimerPreset::Ultra05, if ru { "0.50 мс" } else { "0.50 ms" }),
                        (TimerPreset::Balanced10, if ru { "1.00 мс" } else { "1.00 ms" }),
                        (TimerPreset::Auto, if ru { "Авто" } else { "Auto" }),
                    ],
                    &mut selected_preset,
                ) && !self.timer_slot.in_flight
                {
                    let target = match selected_preset {
                        TimerPreset::Ultra05 => 5000,
                        TimerPreset::Balanced10 => 10000,
                        TimerPreset::Auto => 156250,
                    };
                    self.set_timer(target);
                }
            },
        );

        ui.add_space(6.0);

        settings_card(
            ui,
            &theme,
            Icon::Zap,
            if ru {
                "Автоопределение игр"
            } else {
                "Game auto-detection"
            },
            &if let Some(ref name) = boosted_name {
                let pid_txt = boosted_pid.map(|p| format!(" (PID {p})")).unwrap_or_default();
                if ru {
                    format!("Активный ускоренный процесс: {name}{pid_txt}")
                } else {
                    format!("Active boosted process: {name}{pid_txt}")
                }
            } else if ru {
                "Автоматически повышает приоритет и снижает таймер при запуске известных игр".to_string()
            } else {
                "Automatically boosts priority and timer resolution when known games launch".to_string()
            },
            |ui| {
                if boosted_pid.is_some()
                    && glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Восстановить" } else { "Restore" },
                        Some(Icon::RotateCcw),
                        ButtonVariant::Secondary,
                        !self.daemon_slot.in_flight,
                    )
                    .clicked()
                {
                    self.daemon_slot
                        .start(|| daemon::restore_game_process().map_err(|e| e.to_string()));
                }
                if glass_switch(ui, &theme, &mut auto_detect).changed() {
                    self.daemon_slot.start(move || {
                        gaming::set_daemon_auto_detect(auto_detect).map_err(|e| e.to_string())
                    });
                }
            },
        );

        ui.add_space(6.0);

        settings_card(
            ui,
            &theme,
            Icon::Cpu,
            if ru {
                "Приоритет игрового процесса"
            } else {
                "Game boost mode"
            },
            if ru {
                "Останавливает некритичные службы и блокирует таймер 0.50 мс для активного окна"
            } else {
                "Suspends non-essential services and locks 0.50 ms timer for the active game window"
            },
            |ui| {
                // Note: settings_card renders right controls in RTL, so rightmost button comes FIRST!
                if glass_button_enabled(
                    ui,
                    &theme,
                    if boost_enabled {
                        if ru {
                            "Отключить"
                        } else {
                            "Disable"
                        }
                    } else if ru {
                        "Оптимизировать"
                    } else {
                        "Optimize"
                    },
                    Some(Icon::Zap),
                    if boost_enabled {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Primary
                    },
                    !self.boost_slot.in_flight,
                )
                .clicked()
                {
                    let next = !boost_enabled;
                    let high_prio = matches!(self.priority_preset, PriorityPreset::High);
                    if next && !high_prio {
                        let pin = self.opt_pin_physical;
                        let timer = self.opt_timer_res;
                        let purge = self.opt_purge_standby;
                        let susp = self.opt_suspend_services;
                        self.daemon_slot.start(move || {
                            let fg = daemon::get_running_processes_for_selector()
                                .map_err(|e| e.to_string())?
                                .into_iter()
                                .find(|p| p.is_known_game);
                            if let Some(p) = fg {
                                daemon::optimize_game_process(GameOptimizationConfig {
                                    target_pid: p.pid,
                                    process_name: p.name,
                                    set_high_priority: false,
                                    pin_physical_cores: pin,
                                    set_timer_resolution: timer,
                                    purge_standby_ram: purge,
                                    suspend_services: susp,
                                })
                                .map_err(|e| e.to_string())
                            } else {
                                gaming::set_daemon_auto_detect(true).map_err(|e| e.to_string())
                            }
                        });
                    } else {
                        self.boost_slot.start(move || {
                            gaming::toggle_game_boost_blocking(None, next)
                                .map_err(|e| e.to_string())
                        });
                    }
                }
                ui.add_space(8.0);
                ComboBox::from_id_salt("game_priority_combo")
                    .selected_text(self.priority_preset.label(ru))
                    .width(126.0)
                    .show_ui(ui, |ui| {
                        for p in [PriorityPreset::High, PriorityPreset::Normal] {
                            ui.selectable_value(&mut self.priority_preset, p, p.label(ru));
                        }
                    });
            },
        );

        ui.add_space(10.0);

        // Compact process selector list inside a calm single Mica card
        glass_card_simple(ui, &theme, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if ru {
                        "Процессы для оптимизации"
                    } else {
                        "Target processes"
                    })
                    .font(fonts::semibold(14.0))
                    .color(theme.text_primary()),
                );
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0, 4.0);
                    fluent_checkbox(ui, &theme, &mut self.opt_pin_physical);
                    ui.label(
                        RichText::new(if ru { "Физ. ядра" } else { "Physical cores" })
                            .font(fonts::regular(11.5))
                            .color(theme.text_secondary()),
                    );
                    fluent_checkbox(ui, &theme, &mut self.opt_timer_res);
                    ui.label(
                        RichText::new(if ru { "Таймер 0.5 мс" } else { "0.5 ms timer" })
                            .font(fonts::regular(11.5))
                            .color(theme.text_secondary()),
                    );
                    fluent_checkbox(ui, &theme, &mut self.opt_purge_standby);
                    ui.label(
                        RichText::new(if ru { "Standby RAM" } else { "Purge Standby" })
                            .font(fonts::regular(11.5))
                            .color(theme.text_secondary()),
                    );
                    fluent_checkbox(ui, &theme, &mut self.opt_suspend_services);
                    ui.label(
                        RichText::new(if ru { "Пауза служб" } else { "Pause services" })
                            .font(fonts::regular(11.5))
                            .color(theme.text_secondary()),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Обновить" } else { "Refresh" },
                        Some(Icon::Refresh),
                        ButtonVariant::Secondary,
                        !self.procs_slot.in_flight,
                    )
                    .clicked()
                    {
                        self.procs_slot.start(|| {
                            daemon::get_running_processes_for_selector().map_err(|e| e.to_string())
                        });
                    }
                    glass_search_input(
                        ui,
                        &theme,
                        &mut self.proc_search,
                        if ru { "Поиск процесса..." } else { "Filter process..." },
                        None,
                        190.0,
                    );
                });
            });
            ui.add_space(8.0);

            if self.procs_slot.in_flight && self.procs_slot.data.is_none() {
                for _ in 0..3 {
                    loading_shimmer(ui, &theme, 36.0, 6);
                    ui.add_space(4.0);
                }
            } else if let Some(procs) = self.procs_slot.data.clone() {
                let q = self.proc_search.trim().to_lowercase();
                let filtered: Vec<_> = procs
                    .into_iter()
                    .filter(|p| {
                        q.is_empty()
                            || p.name.to_lowercase().contains(&q)
                            || p.window_title.to_lowercase().contains(&q)
                            || p.pid.to_string().contains(&q)
                    })
                    .collect();
                if filtered.is_empty() {
                    empty_state(
                        ui,
                        &theme,
                        Icon::Zap,
                        if ru {
                            "Процессы не найдены"
                        } else {
                            "No processes found"
                        },
                        if ru {
                            "Запустите игру или очистите поиск"
                        } else {
                            "Launch a game or clear your filter"
                        },
                    );
                } else {
                    let max_h = (ui.available_height() - 8.0).max(160.0);
                    ScrollArea::vertical()
                        .id_salt("gaming_procs_mica_scroll")
                        .max_height(max_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (i, p) in filtered.into_iter().enumerate() {
                                let is_boosted = boosted_pid == Some(p.pid);
                                glass_list_row(ui, &theme, i, 42.0, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&p.name)
                                                        .font(fonts::semibold(13.0))
                                                        .color(theme.text_primary()),
                                                );
                                                ui.label(
                                                    RichText::new(format!("PID {}", p.pid))
                                                        .font(fonts::mono(11.0))
                                                        .color(theme.text_muted()),
                                                );
                                                if p.is_known_game {
                                                    glass_badge(
                                                        ui,
                                                        &theme,
                                                        if ru { "Игра" } else { "Game" },
                                                        BadgeTone::Info,
                                                    );
                                                }
                                                if is_boosted {
                                                    glass_badge(
                                                        ui,
                                                        &theme,
                                                        if ru { "Активен" } else { "Boosted" },
                                                        BadgeTone::Success,
                                                    );
                                                }
                                            });
                                            if !p.window_title.is_empty() {
                                                ui.label(
                                                    RichText::new(&p.window_title)
                                                        .font(fonts::regular(11.5))
                                                        .color(theme.text_muted()),
                                                );
                                            }
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if is_boosted {
                                                if glass_button_enabled(
                                                    ui,
                                                    &theme,
                                                    if ru { "Сбросить" } else { "Restore" },
                                                    Some(Icon::RotateCcw),
                                                    ButtonVariant::Secondary,
                                                    !self.daemon_slot.in_flight,
                                                )
                                                .clicked()
                                                {
                                                    self.daemon_slot.start(|| {
                                                        daemon::restore_game_process()
                                                            .map_err(|e| e.to_string())
                                                    });
                                                }
                                            } else if glass_button_enabled(
                                                ui,
                                                &theme,
                                                if ru { "Оптимизировать" } else { "Optimize" },
                                                Some(Icon::Zap),
                                                ButtonVariant::Secondary,
                                                !self.daemon_slot.in_flight,
                                            )
                                            .clicked()
                                            {
                                                let cfg = GameOptimizationConfig {
                                                    target_pid: p.pid,
                                                    process_name: p.name.clone(),
                                                    set_high_priority: matches!(
                                                        self.priority_preset,
                                                        PriorityPreset::High
                                                    ),
                                                    pin_physical_cores: self.opt_pin_physical,
                                                    set_timer_resolution: self.opt_timer_res,
                                                    purge_standby_ram: self.opt_purge_standby,
                                                    suspend_services: self.opt_suspend_services,
                                                };
                                                self.daemon_slot.start(move || {
                                                    daemon::optimize_game_process(cfg)
                                                        .map_err(|e| e.to_string())
                                                });
                                            }
                                            ui.add_space(10.0);
                                            ui.label(
                                                RichText::new(format!("{} MB", p.memory_mb))
                                                    .font(fonts::mono(11.5))
                                                    .color(theme.text_secondary()),
                                            );
                                        });
                                    });
                                });
                            }
                        });
                }
            }
        });
    }
}
