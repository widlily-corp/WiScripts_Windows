//! Windows 11 Pure Mica Settings view (`SettingsView`) matching `mica_v2_04_light_settings.png`:
//! - Expanded WinUI 3 `settings_expander` for Appearance & Window Material
//! - Standalone `settings_card` rows for FPS pacing, privileges, reset, and About (CrystalDiskInfo credit)

use egui::{vec2, Align, Layout, RichText, Ui};

use crate::backend;
use crate::dwm::BackdropMode;
use crate::fonts;
use crate::i18n::Lang;
use crate::icons::Icon;
use crate::settings_store::NativeSettings;
use crate::theme::ThemeMode;
use crate::updater::{UpdateCommand, UpdateStatus};
use crate::view_ctx::ViewContext;
use crate::widgets::{
    expander_row, glass_badge, glass_button, glass_slider, glass_switch, progress_bar,
    segmented_control, settings_card, settings_expander, BadgeTone, ButtonVariant,
};

const CRYSTALDISK_URL: &str = "https://github.com/hiyohiyo/CrystalDiskInfo";

/// Preferences panel synced immediately with `NativeSettings` (debounced atomic save).
#[derive(Default)]
pub struct SettingsView;

impl SettingsView {
    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        // Compact toolbar (parent shell renders section title + SelectorBar)
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru {
                    "Оформление, поведение интерфейса и сведения о приложении"
                } else {
                    "Appearance, interface behavior, and application info"
                })
                .font(fonts::regular(12.5))
                .color(theme.text_secondary()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glass_button(
                    ui,
                    &theme,
                    if ru {
                        "Сбросить по умолчанию"
                    } else {
                        "Reset defaults"
                    },
                    Some(Icon::RotateCcw),
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    *ctx.settings = NativeSettings::default();
                    *ctx.lang = Lang::from_code(&ctx.settings.lang).unwrap_or(Lang::Ru);
                    ctx.theme.set_mode(ThemeMode::Dark);
                    ctx.theme.reduced_motion = ctx.settings.reduce_motion;
                    ctx.theme.backdrop_mode = BackdropMode::MicaAlt;
                    ctx.mark_settings_dirty();
                    ctx.request_dwm_apply();
                    ctx.toast(
                        if ru {
                            "Настройки сброшены"
                        } else {
                            "Settings reset"
                        },
                        if ru {
                            "Восстановлены значения по умолчанию"
                        } else {
                            "Restored default preferences"
                        },
                        BadgeTone::Info,
                    );
                }
            });
        });
        ui.add_space(10.0);

        // 1. Expanded WinUI 3 SettingsExpander — Appearance & Material
        settings_expander(
            ui,
            &theme,
            "settings_appearance_expander",
            Icon::Sparkles,
            if ru {
                "Оформление и материал окна"
            } else {
                "Appearance and window material"
            },
            if ru {
                "Тема, материал Mica, язык интерфейса и прозрачность"
            } else {
                "Theme, Mica backdrop, language, and surface opacity"
            },
            true,
            |ui| {
                expander_row(
                    ui,
                    &theme,
                    if ru {
                        "Тема оформления"
                    } else {
                        "Color theme"
                    },
                    if ru {
                        "Тёмная или светлая палитра Windows 11 Mica"
                    } else {
                        "Dark or light Windows 11 Mica palette"
                    },
                    |ui| {
                        let mut mode = ctx.theme.mode;
                        if segmented_control(
                            ui,
                            &theme,
                            egui::Id::new("settings_theme_seg"),
                            &[
                                (ThemeMode::Dark, if ru { "Тёмная" } else { "Dark" }),
                                (ThemeMode::Light, if ru { "Светлая" } else { "Light" }),
                            ],
                            &mut mode,
                        ) {
                            ctx.theme.set_mode(mode);
                            ctx.settings.dark_mode = mode.is_dark();
                            ctx.mark_settings_dirty();
                            ctx.request_dwm_apply();
                        }
                    },
                );

                expander_row(
                    ui,
                    &theme,
                    if ru {
                        "Материал фона"
                    } else {
                        "Backdrop material"
                    },
                    if ru {
                        "Нативный системный эффект DWM окна"
                    } else {
                        "Native Windows DWM backdrop effect"
                    },
                    |ui| {
                        let mut bd = match ctx.settings.backdrop_mode.as_str() {
                            "acrylic" => 0u8,
                            "mica" => 1u8,
                            _ => 2u8,
                        };
                        if segmented_control(
                            ui,
                            &theme,
                            egui::Id::new("settings_backdrop_seg"),
                            &[(1, "Mica"), (2, "Mica Alt"), (0, "Acrylic")],
                            &mut bd,
                        ) {
                            let (name, dwm_mode) = match bd {
                                0 => ("acrylic", BackdropMode::Acrylic),
                                1 => ("mica", BackdropMode::Mica),
                                _ => ("mica_alt", BackdropMode::MicaAlt),
                            };
                            ctx.settings.backdrop_mode = name.to_string();
                            ctx.theme.backdrop_mode = dwm_mode;
                            ctx.mark_settings_dirty();
                            ctx.request_dwm_apply();
                        }
                    },
                );

                expander_row(
                    ui,
                    &theme,
                    if ru {
                        "Язык интерфейса"
                    } else {
                        "Display language"
                    },
                    if ru {
                        "Встроенные словари RU и EN (1780 ключей)"
                    } else {
                        "Embedded RU and EN dictionaries (1780 keys)"
                    },
                    |ui| {
                        let mut lang = *ctx.lang;
                        if segmented_control(
                            ui,
                            &theme,
                            egui::Id::new("settings_lang_seg"),
                            &[(Lang::Ru, "Русский"), (Lang::En, "English")],
                            &mut lang,
                        ) {
                            *ctx.lang = lang;
                            ctx.settings.lang = lang.code().to_string();
                            ctx.mark_settings_dirty();
                        }
                    },
                );

                expander_row(
                    ui,
                    &theme,
                    if ru {
                        "Интенсивность прозрачности"
                    } else {
                        "Surface opacity"
                    },
                    &format!("{:.0}%", ctx.settings.glass_intensity * 100.0),
                    |ui| {
                        let mut v = ctx.settings.glass_intensity;
                        if glass_slider(ui, &theme, &mut v, 0.2..=1.0, 180.0).changed() {
                            ctx.settings.glass_intensity = v;
                            ctx.mark_settings_dirty();
                        }
                    },
                );

                expander_row(
                    ui,
                    &theme,
                    if ru {
                        "Уменьшить анимации"
                    } else {
                        "Reduce motion"
                    },
                    if ru {
                        "Спокойные переходы без лишней нагрузки на GPU"
                    } else {
                        "Calmer transitions and lower GPU usage"
                    },
                    |ui| {
                        let mut v = ctx.settings.reduce_motion;
                        if glass_switch(ui, &theme, &mut v).changed() {
                            ctx.settings.reduce_motion = v;
                            ctx.theme.reduced_motion = v;
                            ctx.mark_settings_dirty();
                        }
                    },
                );
            },
        );

        ui.add_space(10.0);

        // 2. Performance & FPS Pacing
        settings_card(
            ui,
            &theme,
            Icon::Zap,
            if ru {
                "Плавность и FPS"
            } else {
                "Smoothness and FPS"
            },
            &format!(
                "{} {} FPS  |  {} {} FPS",
                if ru { "Активно" } else { "Active" },
                ctx.settings.target_fps_active,
                if ru { "Простой" } else { "Idle" },
                ctx.settings.target_fps_idle
            ),
            |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let mut hud = ctx.settings.show_perf_hud;
                        if glass_switch(ui, &theme, &mut hud).changed() {
                            ctx.settings.show_perf_hud = hud;
                            ctx.mark_settings_dirty();
                        }
                        ui.label(
                            RichText::new("HUD")
                                .font(fonts::regular(12.0))
                                .color(theme.text_secondary()),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(
                            RichText::new(format!("{} FPS", ctx.settings.target_fps_active))
                                .font(fonts::mono(11.5))
                                .color(theme.text_primary()),
                        );
                        let mut active = ctx.settings.target_fps_active as f32;
                        if glass_slider(ui, &theme, &mut active, 30.0..=144.0, 110.0).changed() {
                            ctx.settings.target_fps_active =
                                active.round().clamp(30.0, 144.0) as u32;
                            ctx.mark_settings_dirty();
                        }
                        ui.label(
                            RichText::new(if ru { "Активно" } else { "Active" })
                                .font(fonts::regular(11.5))
                                .color(theme.text_muted()),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(
                            RichText::new(format!("{} FPS", ctx.settings.target_fps_idle))
                                .font(fonts::mono(11.5))
                                .color(theme.text_primary()),
                        );
                        let mut idle = ctx.settings.target_fps_idle as f32;
                        if glass_slider(ui, &theme, &mut idle, 5.0..=30.0, 110.0).changed() {
                            ctx.settings.target_fps_idle = idle.round().clamp(5.0, 30.0) as u32;
                            ctx.mark_settings_dirty();
                        }
                        ui.label(
                            RichText::new(if ru { "Простой" } else { "Idle" })
                                .font(fonts::regular(11.5))
                                .color(theme.text_muted()),
                        );
                    });
                });
            },
        );

        ui.add_space(6.0);

        // 3. Windows Privileges
        settings_card(
            ui,
            &theme,
            Icon::Shield,
            if ru {
                "Привилегии Windows"
            } else {
                "Windows privileges"
            },
            if ctx.is_elevated {
                if ru {
                    "Полный доступ: SMART IOCTL, службы, SFC и DISM"
                } else {
                    "Full access: SMART IOCTL, services, SFC, and DISM"
                }
            } else if ru {
                "Обычный режим. Часть системных операций требует повышения прав."
            } else {
                "Standard mode. Some system operations require elevation."
            },
            |ui| {
                if ctx.is_elevated {
                    glass_badge(
                        ui,
                        &theme,
                        if ru { "Администратор" } else { "Administrator" },
                        BadgeTone::Success,
                    );
                } else if glass_button(
                    ui,
                    &theme,
                    if ru {
                        "Перезапустить с правами"
                    } else {
                        "Relaunch as admin"
                    },
                    Some(Icon::Lock),
                    ButtonVariant::Secondary,
                )
                .clicked()
                {
                    ctx.request_relaunch_admin();
                }
            },
        );

        ui.add_space(6.0);

        // 3b. Signed OTA Auto-Updater (GitHub Releases + Minisign verification)
        let upd_snap = ctx.update_snapshot.clone();
        let upd_desc = match &upd_snap.status {
            UpdateStatus::Checking => {
                if ru {
                    "Проверка подписанного манифеста latest.json...".to_owned()
                } else {
                    "Checking signed latest.json manifest...".to_owned()
                }
            }
            UpdateStatus::Available => {
                let ver = upd_snap.info.as_ref().map(|i| i.version.as_str()).unwrap_or("?");
                if ru {
                    format!("Доступна новая версия v{ver} (проверка подписи Minisign)")
                } else {
                    format!("New version v{ver} available (Minisign verified)")
                }
            }
            UpdateStatus::Downloading {
                downloaded, total, ..
            } => {
                let mb = *downloaded as f64 / (1024.0 * 1024.0);
                match total {
                    Some(t) if *t > 0 => format!(
                        "{} {:.1} / {:.1} MB",
                        if ru { "Загрузка:" } else { "Downloading:" },
                        mb,
                        *t as f64 / (1024.0 * 1024.0)
                    ),
                    _ => format!(
                        "{} {mb:.1} MB",
                        if ru { "Загрузка:" } else { "Downloading:" }
                    ),
                }
            }
            UpdateStatus::Verifying => {
                if ru {
                    "Проверка криптографической подписи Minisign...".to_owned()
                } else {
                    "Verifying Minisign cryptographic signature...".to_owned()
                }
            }
            UpdateStatus::UpToDate => match &upd_snap.last_check_label {
                Some(t) => {
                    if ru {
                        format!("Актуальная версия (проверено в {t})")
                    } else {
                        format!("Up to date (checked at {t})")
                    }
                }
                None => {
                    if ru {
                        "Установлена последняя версия".to_owned()
                    } else {
                        "You are on the latest version".to_owned()
                    }
                }
            },
            UpdateStatus::Error(err) => err.clone(),
            UpdateStatus::ReadyToRestart(_) => {
                if ru {
                    "Подпись подтверждена, перезапуск установщика...".to_owned()
                } else {
                    "Signature verified, launching installer...".to_owned()
                }
            }
            UpdateStatus::Idle => {
                if ru {
                    "Автоматическая проверка обновлений GitHub Releases с подписью Minisign"
                        .to_owned()
                } else {
                    "Automatic GitHub Releases updates verified with Minisign".to_owned()
                }
            }
        };
        settings_card(
            ui,
            &theme,
            Icon::Refresh,
            if ru {
                "Обновления (OTA)"
            } else {
                "Updates (OTA)"
            },
            &upd_desc,
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let mut auto_chk = ctx.settings.auto_check_updates;
                    ui.label(
                        RichText::new(if ru { "Авто" } else { "Auto" })
                            .font(fonts::regular(12.0))
                            .color(theme.text_secondary()),
                    );
                    if glass_switch(ui, &theme, &mut auto_chk).changed() {
                        ctx.settings.auto_check_updates = auto_chk;
                        ctx.mark_settings_dirty();
                    }
                    ui.add_space(4.0);
                    match &upd_snap.status {
                        UpdateStatus::Available => {
                            if glass_button(
                                ui,
                                &theme,
                                if ru { "Что нового" } else { "Notes" },
                                None,
                                ButtonVariant::Secondary,
                            )
                            .clicked()
                            {
                                ctx.update_cmd = Some(UpdateCommand::OpenNotes);
                            }
                            if glass_button(
                                ui,
                                &theme,
                                if ru { "Обновить" } else { "Update" },
                                Some(Icon::Refresh),
                                ButtonVariant::Primary,
                            )
                            .clicked()
                            {
                                ctx.update_cmd = Some(UpdateCommand::DownloadAndInstall);
                            }
                        }
                        UpdateStatus::Checking
                        | UpdateStatus::Downloading { .. }
                        | UpdateStatus::Verifying
                        | UpdateStatus::ReadyToRestart(_) => {
                            glass_badge(
                                ui,
                                &theme,
                                if ru { "Выполняется" } else { "Working" },
                                BadgeTone::Info,
                            );
                        }
                        _ => {
                            if glass_button(
                                ui,
                                &theme,
                                if ru { "Проверить" } else { "Check" },
                                Some(Icon::Refresh),
                                ButtonVariant::Secondary,
                            )
                            .clicked()
                            {
                                ctx.update_cmd = Some(UpdateCommand::CheckNow);
                            }
                        }
                    }
                });
            },
        );
        if let UpdateStatus::Downloading { progress, .. } = upd_snap.status {
            ui.add_space(3.0);
            progress_bar(ui, &theme, progress, 4.0, Some(theme.accent));
        }

        ui.add_space(6.0);

        // 4. About WiScripts + CrystalDiskInfo Attribution
        settings_card(
            ui,
            &theme,
            Icon::Info,
            if ru {
                "О приложении WiScripts"
            } else {
                "About WiScripts"
            },
            if ru {
                "Нативный GPU-движок wgpu без WebView2. SMART по спецификациям CrystalDiskInfo (Noriyuki Miyazaki / hiyohiyo)."
            } else {
                "Native wgpu engine with zero WebView2. SMART references CrystalDiskInfo (Noriyuki Miyazaki / hiyohiyo)."
            },
            |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    glass_badge(
                        ui,
                        &theme,
                        &format!("v{}", ctx.app_version),
                        BadgeTone::Neutral,
                    );
                    if glass_button(
                        ui,
                        &theme,
                        "CrystalDiskInfo",
                        Some(Icon::ExternalLink),
                        ButtonVariant::Secondary,
                    )
                    .clicked()
                    {
                        let _ = backend::open_url(CRYSTALDISK_URL);
                    }
                });
            },
        );

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.label(
                RichText::new(if ru {
                    "Настройки сохраняются атомарно в %APPDATA%\\WiScripts\\native_settings.json"
                } else {
                    "Settings save atomically to %APPDATA%\\WiScripts\\native_settings.json"
                })
                .font(fonts::regular(11.5))
                .color(theme.text_muted()),
            );
            ui.allocate_space(vec2(0.0, 0.0));
        });
    }
}
