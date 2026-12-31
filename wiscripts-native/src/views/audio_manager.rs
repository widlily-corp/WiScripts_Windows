//! Windows Core Audio Manager: devices & per-app mixer/routing (Windows 11 Pure Mica).

use std::collections::HashMap;
use std::time::Duration;

use egui::{Align, ComboBox, Id, Layout, RichText, ScrollArea, Vec2};
use wiscripts_windows_lib::audio::{
    self,
    types::{AppAudioSession, AudioDevice, AudioDevicesPayload, AudioFlow, DeviceState},
};

use crate::backend::PolledSlot;
use crate::fonts;
use crate::icons::Icon;
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, glass_badge, glass_button_enabled, glass_card_simple, glass_icon_button,
    glass_list_row, glass_slider, loading_shimmer, progress_bar, segmented_control, settings_card,
    BadgeTone, ButtonVariant,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum AudioTab {
    All,
    Playback,
    Recording,
    Apps,
}

pub struct AudioManagerView {
    tab: AudioTab,
    devices_slot: PolledSlot<AudioDevicesPayload>,
    sessions_slot: PolledSlot<Vec<AppAudioSession>>,
    action_slot: PolledSlot<String>,
    pending_volumes: HashMap<String, f32>,
}

impl Default for AudioManagerView {
    fn default() -> Self {
        Self {
            tab: AudioTab::All,
            devices_slot: PolledSlot::new(),
            sessions_slot: PolledSlot::new(),
            action_slot: PolledSlot::new(),
            pending_volumes: HashMap::new(),
        }
    }
}

impl AudioManagerView {
    fn refresh(&mut self) {
        self.devices_slot
            .start(|| audio::get_audio_devices().map_err(|e| e.to_string()));
        self.sessions_slot
            .start(|| audio::get_app_audio_sessions().map_err(|e| e.to_string()));
    }

    fn poll_all(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.devices_slot.is_stale(Duration::from_secs(5)) {
            self.devices_slot
                .start(|| audio::get_audio_devices().map_err(|e| e.to_string()));
        }
        if self.sessions_slot.is_stale(Duration::from_secs(4)) {
            self.sessions_slot
                .start(|| audio::get_app_audio_sessions().map_err(|e| e.to_string()));
        }

        self.devices_slot.poll();
        if self.sessions_slot.poll() {
            if let Some(sessions) = &self.sessions_slot.data {
                for s in sessions {
                    self.pending_volumes
                        .entry(s.session_id.clone())
                        .or_insert(s.volume);
                }
            }
        }
        if self.action_slot.poll() {
            if let Some(msg) = self.action_slot.data.take() {
                if !msg.is_empty() {
                    ctx.toast(
                        if ru { "Аудио обновлено" } else { "Audio updated" },
                        msg,
                        BadgeTone::Success,
                    );
                }
                self.refresh();
            } else if let Some(err) = self.action_slot.error.clone() {
                ctx.toast(
                    if ru { "Ошибка аудио" } else { "Audio error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    fn render_device_row(
        ui: &mut egui::Ui,
        theme: &crate::theme::GlassTheme,
        dev: &AudioDevice,
        ru: bool,
        busy: bool,
    ) -> bool {
        let mut set_default = false;
        let state_desc = match dev.state {
            DeviceState::Active => {
                if dev.is_muted {
                    if ru { "Без звука" } else { "Muted" }.to_string()
                } else {
                    format!("{}%", (dev.volume * 100.0).clamp(0.0, 100.0).round())
                }
            }
            DeviceState::Disabled => {
                if ru { "Отключено" } else { "Disabled" }.to_string()
            }
            DeviceState::Unplugged => {
                if ru { "Не подключено" } else { "Unplugged" }.to_string()
            }
            DeviceState::NotPresent => {
                if ru { "Отсутствует" } else { "Not present" }.to_string()
            }
        };

        settings_card(ui, theme, Icon::Volume, &dev.name, &state_desc, |ui| {
            // Note: settings_card renders right controls in RTL (rightmost element FIRST).
            if !dev.is_default && dev.state == DeviceState::Active {
                if glass_button_enabled(
                    ui,
                    theme,
                    if ru { "По умолчанию" } else { "Set default" },
                    Some(Icon::Check),
                    ButtonVariant::Secondary,
                    !busy,
                )
                .clicked()
                {
                    set_default = true;
                }
                ui.add_space(8.0);
            }
            if dev.state == DeviceState::Active {
                ui.allocate_ui(Vec2::new(96.0, 6.0), |ui| {
                    progress_bar(
                        ui,
                        theme,
                        if dev.is_muted { 0.0 } else { dev.volume },
                        4.0,
                        Some(if dev.is_default {
                            theme.accent
                        } else {
                            theme.text_muted()
                        }),
                    );
                });
                ui.add_space(8.0);
            }
            if dev.is_default_communications {
                glass_badge(
                    ui,
                    theme,
                    if ru { "Для связи" } else { "Comm." },
                    BadgeTone::Info,
                )
                .on_hover_text(if ru {
                    "Устройство связи по умолчанию"
                } else {
                    "Default communications device"
                });
                ui.add_space(6.0);
            }
            if dev.is_default {
                glass_badge(
                    ui,
                    theme,
                    if ru { "По умолчанию" } else { "Default" },
                    BadgeTone::Success,
                );
            }
        });
        set_default
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        self.poll_all(ctx);
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        ui.horizontal(|ui| {
            segmented_control(
                ui,
                &theme,
                Id::new("audio_mgr_mica_tabs"),
                &[
                    (AudioTab::All, if ru { "Обзор" } else { "Overview" }),
                    (AudioTab::Playback, if ru { "Воспроизведение" } else { "Playback" }),
                    (AudioTab::Recording, if ru { "Запись" } else { "Recording" }),
                    (AudioTab::Apps, if ru { "Приложения" } else { "App mixer" }),
                ],
                &mut self.tab,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Обновить" } else { "Refresh" },
                    Some(Icon::Refresh),
                    ButtonVariant::Secondary,
                    !self.devices_slot.in_flight,
                )
                .clicked()
                {
                    self.refresh();
                }
            });
        });

        ui.add_space(12.0);

        let devices_opt = self.devices_slot.data.clone();
        let sessions_opt = self.sessions_slot.data.clone();
        let busy = self.action_slot.in_flight;

        let max_h = (ui.available_height() - 10.0).max(200.0);
        ScrollArea::vertical()
            .id_salt("audio_mgr_mica_scroll")
            .max_height(max_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let show_playback = matches!(self.tab, AudioTab::All | AudioTab::Playback);
                let show_recording = matches!(self.tab, AudioTab::All | AudioTab::Recording);
                let show_apps = matches!(self.tab, AudioTab::All | AudioTab::Apps);

                if show_playback || show_recording {
                    if let Some(payload) = &devices_opt {
                        if show_playback {
                            ui.label(
                                RichText::new(if ru {
                                    "Устройства воспроизведения"
                                } else {
                                    "Playback devices"
                                })
                                .font(fonts::semibold(14.0))
                                .color(theme.text_primary()),
                            );
                            ui.add_space(6.0);
                            if payload.render_devices.is_empty() {
                                empty_state(
                                    ui,
                                    &theme,
                                    Icon::Volume,
                                    if ru { "Нет устройств вывода" } else { "No playback devices" },
                                    "",
                                );
                            } else {
                                for dev in &payload.render_devices {
                                    if Self::render_device_row(ui, &theme, dev, ru, busy) {
                                        let id = dev.id.clone();
                                        let name = dev.name.clone();
                                        self.action_slot.start(move || {
                                            audio::set_global_audio_device(&id, AudioFlow::Render)
                                                .map(|_| {
                                                    if ru {
                                                        format!("Вывод: {name}")
                                                    } else {
                                                        format!("Default output: {name}")
                                                    }
                                                })
                                                .map_err(|e| e.to_string())
                                        });
                                    }
                                    ui.add_space(5.0);
                                }
                            }
                            ui.add_space(10.0);
                        }

                        if show_recording {
                            ui.label(
                                RichText::new(if ru {
                                    "Устройства записи"
                                } else {
                                    "Recording devices"
                                })
                                .font(fonts::semibold(14.0))
                                .color(theme.text_primary()),
                            );
                            ui.add_space(6.0);
                            if payload.capture_devices.is_empty() {
                                empty_state(
                                    ui,
                                    &theme,
                                    Icon::Volume,
                                    if ru { "Нет микрофонов" } else { "No recording devices" },
                                    "",
                                );
                            } else {
                                for dev in &payload.capture_devices {
                                    if Self::render_device_row(ui, &theme, dev, ru, busy) {
                                        let id = dev.id.clone();
                                        let name = dev.name.clone();
                                        self.action_slot.start(move || {
                                            audio::set_global_audio_device(&id, AudioFlow::Capture)
                                                .map(|_| {
                                                    if ru {
                                                        format!("Микрофон: {name}")
                                                    } else {
                                                        format!("Default input: {name}")
                                                    }
                                                })
                                                .map_err(|e| e.to_string())
                                        });
                                    }
                                    ui.add_space(5.0);
                                }
                            }
                            ui.add_space(10.0);
                        }
                    } else if self.devices_slot.in_flight {
                        for _ in 0..3 {
                            loading_shimmer(ui, &theme, 54.0, 8);
                            ui.add_space(5.0);
                        }
                    } else if let Some(err) = &self.devices_slot.error {
                        ui.label(RichText::new(err).color(theme.danger()));
                    }
                }

                if show_apps {
                    ui.label(
                        RichText::new(if ru {
                            "Микшер приложений"
                        } else {
                            "Per-app mixer"
                        })
                        .font(fonts::semibold(14.0))
                        .color(theme.text_primary()),
                    );
                    ui.add_space(6.0);

                    glass_card_simple(ui, &theme, |ui| {
                        if let Some(sessions) = &sessions_opt {
                            if sessions.is_empty() {
                                empty_state(
                                    ui,
                                    &theme,
                                    Icon::Volume,
                                    if ru { "Нет активных сессий" } else { "No active sessions" },
                                    if ru {
                                        "Запустите браузер, плеер или игру со звуком"
                                    } else {
                                        "Play audio in any app to control volume and routing here"
                                    },
                                );
                            } else {
                                let render_devs = devices_opt
                                    .as_ref()
                                    .map(|p| p.render_devices.clone())
                                    .unwrap_or_default();
                                let capture_devs = devices_opt
                                    .as_ref()
                                    .map(|p| p.capture_devices.clone())
                                    .unwrap_or_default();

                                for (i, s) in sessions.iter().enumerate() {
                                    glass_list_row(ui, &theme, i, 60.0, |ui| {
                                        let combo_w = (ui.available_width() * 0.42).clamp(150.0, 260.0);
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 4.0;
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 8.0;
                                                    ui.label(
                                                        RichText::new(&s.name)
                                                            .font(fonts::semibold(13.0))
                                                            .color(theme.text_primary()),
                                                    );
                                                    glass_badge(
                                                        ui,
                                                        &theme,
                                                        &format!("PID {}", s.pid),
                                                        BadgeTone::Neutral,
                                                    );
                                                });

                                                let choices = match s.flow {
                                                    AudioFlow::Render => &render_devs,
                                                    AudioFlow::Capture => &capture_devs,
                                                };
                                                if !choices.is_empty() {
                                                    let current_name = choices
                                                        .iter()
                                                        .find(|d| d.id == s.device_id)
                                                        .map(|d| d.name.as_str())
                                                        .unwrap_or(if ru {
                                                            "По умолчанию"
                                                        } else {
                                                            "Default"
                                                        });
                                                    let mut selected_id = s.device_id.clone();
                                                    ComboBox::from_id_salt(("audio_route", &s.session_id))
                                                        .selected_text(current_name)
                                                        .width(combo_w)
                                                        .show_ui(ui, |ui| {
                                                            for d in choices {
                                                                if ui
                                                                    .selectable_value(
                                                                        &mut selected_id,
                                                                        d.id.clone(),
                                                                        &d.name,
                                                                    )
                                                                    .clicked()
                                                                    && !self.action_slot.in_flight
                                                                {
                                                                    let pid = s.pid;
                                                                    let flow = s.flow;
                                                                    let target_id = d.id.clone();
                                                                    let dname = d.name.clone();
                                                                    let aname = s.name.clone();
                                                                    self.action_slot.start(move || {
                                                                        audio::set_app_audio_device(
                                                                            pid, &target_id, flow,
                                                                        )
                                                                        .map(|_| {
                                                                            format!("{aname} → {dname}")
                                                                        })
                                                                        .map_err(|e| e.to_string())
                                                                    });
                                                                }
                                                            }
                                                        });
                                                }
                                            });

                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                let vol_entry = self
                                                    .pending_volumes
                                                    .entry(s.session_id.clone())
                                                    .or_insert(s.volume);
                                                let mut vol_pct = (*vol_entry * 100.0).clamp(0.0, 100.0);

                                                ui.add_sized(
                                                    Vec2::new(40.0, 20.0),
                                                    egui::Label::new(
                                                        RichText::new(format!("{vol_pct:.0}%"))
                                                            .font(fonts::mono(11.5))
                                                            .color(theme.text_secondary()),
                                                    ),
                                                );
                                                ui.add_space(8.0);
                                                let sl_resp = glass_slider(
                                                    ui,
                                                    &theme,
                                                    &mut vol_pct,
                                                    0.0..=100.0,
                                                    150.0,
                                                );
                                                *vol_entry = vol_pct / 100.0;
                                                if (sl_resp.drag_stopped()
                                                    || (sl_resp.clicked() && sl_resp.changed()))
                                                    && !self.action_slot.in_flight
                                                {
                                                    let pid = s.pid;
                                                    let new_vol = *vol_entry;
                                                    let muted = s.is_muted;
                                                    self.action_slot.start(move || {
                                                        audio::set_app_volume(pid, new_vol, muted)
                                                            .map(|_| String::new())
                                                            .map_err(|e| e.to_string())
                                                    });
                                                }
                                                ui.add_space(8.0);

                                                let mute_tip = if s.is_muted {
                                                    if ru { "Включить звук" } else { "Unmute" }
                                                } else if ru {
                                                    "Заглушить"
                                                } else {
                                                    "Mute"
                                                };
                                                if glass_icon_button(
                                                    ui,
                                                    &theme,
                                                    if s.is_muted { Icon::X } else { Icon::Volume },
                                                    28.0,
                                                    mute_tip,
                                                    if s.is_muted {
                                                        Some(theme.warning())
                                                    } else {
                                                        None
                                                    },
                                                )
                                                .clicked()
                                                    && !self.action_slot.in_flight
                                                {
                                                    let pid = s.pid;
                                                    let vol = *vol_entry;
                                                    let next_muted = !s.is_muted;
                                                    self.action_slot.start(move || {
                                                        audio::set_app_volume(pid, vol, next_muted)
                                                            .map(|_| String::new())
                                                            .map_err(|e| e.to_string())
                                                    });
                                                }
                                            });
                                        });
                                    });
                                }
                            }
                        } else if self.sessions_slot.in_flight {
                            for _ in 0..3 {
                                loading_shimmer(ui, &theme, 44.0, 6);
                                ui.add_space(4.0);
                            }
                        } else if let Some(err) = &self.sessions_slot.error {
                            ui.label(RichText::new(err).color(theme.danger()));
                        }
                    });
                }
            });
    }
}
