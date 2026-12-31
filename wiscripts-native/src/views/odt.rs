//! Native Windows 11 Pure Mica (Fluent 2 / WinUI 3) Office Deployment Tool (ODT) view.
//!
//! Backed exclusively by `wiscripts_windows_lib::odt`:
//! - `validate_odt_config(&config)`
//! - `generate_odt_xml(&config)`
//! - `execute_odt_install(Some(&handle), runner, &config, setup_path, dry_run)`
//! - `execute_odt_regional_bypass(Some(&handle), runner, dry_run)`
//!
//! No outer page title is rendered here because `app.rs` provides the category header
//! and WinUI 3 `SelectorBar`.

use egui::{vec2, Align, CornerRadius, Id, Layout, Sense, Stroke};

use crate::backend::{self, PolledSlot};
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::{with_alpha, GlassElevation};
use crate::view_ctx::ViewContext;
use crate::widgets::{self, BadgeTone, ButtonVariant, CardOptions};

use wiscripts_windows_lib::odt::{self, OdtConfig};
use wiscripts_windows_lib::runner::ExecutionSummary;

const PRODUCTS: &[(&str, &str)] = &[
    ("O365ProPlusRetail", "Microsoft 365 Apps"),
    ("ProPlus2024Volume", "Office LTSC 2024"),
    ("ProPlus2021Retail", "Office 2021 ProPlus"),
    ("ProjectProRetail", "Project Pro"),
    ("VisioProRetail", "Visio Pro"),
];

const CHANNELS: &[(&str, &str)] = &[
    ("Current", "Current"),
    ("MonthlyEnterprise", "Monthly Ent."),
    ("SemiAnnual", "Semi-Annual"),
    ("PerpetualVL2024", "VL 2024"),
    ("PerpetualVL2021", "VL 2021"),
    ("PerpetualVL2019", "VL 2019"),
];

const LANGUAGES: &[(&str, &str)] = &[
    ("ru-ru", "RU"),
    ("en-us", "EN"),
    ("de-de", "DE"),
    ("fr-fr", "FR"),
    ("es-es", "ES"),
    ("zh-cn", "ZH"),
];

const EXCLUDABLE_APPS: &[&str] = &[
    "Access",
    "Bing",
    "Groove",
    "Lync",
    "OneDrive",
    "OneNote",
    "Outlook",
    "Publisher",
    "Teams",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArchChoice {
    X64,
    X86,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DisplayChoice {
    None,
    Full,
}

/// View state for the Office Deployment Tool configurator tab.
pub struct OdtView {
    config: OdtConfig,
    setup_path: String,
    dry_run: bool,
    xml_cache: String,
    install_slot: PolledSlot<ExecutionSummary>,
    bypass_slot: PolledSlot<ExecutionSummary>,
    confirm_install: bool,
    confirm_bypass: bool,
    last_summary: Option<ExecutionSummary>,
}

impl Default for OdtView {
    fn default() -> Self {
        let config = OdtConfig {
            architecture: "64".to_string(),
            channel: "Current".to_string(),
            products: vec!["O365ProPlusRetail".to_string()],
            excluded_apps: vec!["Groove".to_string(), "Lync".to_string()],
            language: "ru-ru".to_string(),
            display_level: "Full".to_string(),
            remove_existing_office: true,
            accept_eula: true,
        };
        let xml_cache = odt::generate_odt_xml(&config);
        Self {
            config,
            setup_path: String::new(),
            dry_run: false,
            xml_cache,
            install_slot: PolledSlot::new(),
            bypass_slot: PolledSlot::new(),
            confirm_install: false,
            confirm_bypass: false,
            last_summary: None,
        }
    }
}

impl OdtView {
    fn regenerate_xml(&mut self) {
        self.xml_cache = odt::generate_odt_xml(&self.config);
    }

    fn poll_jobs(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.install_slot.poll() {
            if let Some(err) = self.install_slot.error.clone() {
                ctx.toast(
                    if ru { "Установка Office" } else { "ODT Install" },
                    err,
                    BadgeTone::Danger,
                );
            } else if let Some(sum) = self.install_slot.data.clone() {
                let ok = sum.success;
                let msg = if sum.is_dry_run {
                    if ru {
                        "Dry-run установки ODT завершён"
                    } else {
                        "ODT install dry-run completed"
                    }
                } else if ok {
                    if ru {
                        "Установка Office успешно завершена"
                    } else {
                        "Office installation completed"
                    }
                } else if ru {
                    "Установка завершилась с ошибкой"
                } else {
                    "Office installation failed"
                };
                self.last_summary = Some(sum);
                ctx.toast("ODT", msg, if ok { BadgeTone::Success } else { BadgeTone::Danger });
            }
        }

        if self.bypass_slot.poll() {
            if let Some(err) = self.bypass_slot.error.clone() {
                ctx.toast(
                    if ru {
                        "Обход регионального блока"
                    } else {
                        "Regional Bypass"
                    },
                    err,
                    BadgeTone::Danger,
                );
            } else if let Some(sum) = self.bypass_slot.data.clone() {
                let ok = sum.success;
                let msg = if sum.is_dry_run {
                    if ru {
                        "Dry-run обхода региона завершён"
                    } else {
                        "Regional bypass dry-run completed"
                    }
                } else if ok {
                    if ru {
                        "Параметры обхода регионального блока применены"
                    } else {
                        "Regional bypass policies applied"
                    }
                } else if ru {
                    "Ошибка применения обхода региона"
                } else {
                    "Regional bypass failed"
                };
                self.last_summary = Some(sum);
                ctx.toast("ODT", msg, if ok { BadgeTone::Success } else { BadgeTone::Danger });
            }
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui, ctx: &mut ViewContext<'_>) {
        self.poll_jobs(ctx);
        let ru = ctx.is_ru();
        let validation = odt::validate_odt_config(&self.config);
        let is_valid = validation.is_ok();
        let busy = self.install_slot.in_flight || self.bypass_slot.in_flight;

        // Compact section toolbar (no duplicate page title)
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(if ru {
                    "Генерация configuration.xml, обход региональных ограничений и установка Microsoft Office"
                } else {
                    "Build configuration.xml, apply regional bypass policies, and deploy Microsoft Office"
                })
                .font(fonts::regular(12.5))
                .color(ctx.theme.text_secondary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::glass_badge(
                    ui,
                    ctx.theme,
                    if is_valid {
                        if ru { "XML валиден" } else { "Valid XML" }
                    } else if ru {
                        "Ошибка конфига"
                    } else {
                        "Invalid"
                    },
                    if is_valid {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Danger
                    },
                );
                if busy {
                    ui.add(egui::Spinner::new().color(ctx.theme.accent));
                }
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
                    "Генерация XML работает сразу; установка setup.exe и политики региона требуют прав администратора."
                } else {
                    "XML generation works without elevation; setup.exe and regional policies require Admin rights."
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

        let mut config_changed = false;
        let mut copy_xml = false;
        let mut req_install = false;
        let mut req_bypass = false;

        let wide = ui.available_width() >= 900.0;
        let cols = if wide { 2 } else { 1 };

        ui.columns(cols, |columns| {
            // LEFT: Controls on calm Mica surface (balanced height with right preview)
            widgets::glass_card(
                &mut columns[0],
                ctx.theme,
                CardOptions::elevated().with_padding(16.0, 14.0),
                |ui| {
                    if wide {
                        ui.set_min_height(468.0);
                    }
                    ui.label(
                        egui::RichText::new(if ru { "Редакция (Products)" } else { "Edition (Products)" })
                            .font(fonts::semibold(13.0))
                            .color(ctx.theme.text_primary()),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        for (id, label) in PRODUCTS {
                            let selected = self.config.products.iter().any(|p| p == id);
                            if widgets::glass_pill_toggle(ui, ctx.theme, label, selected, None)
                                .clicked()
                            {
                                if selected && self.config.products.len() > 1 {
                                    self.config.products.retain(|p| p != id);
                                } else if !selected {
                                    self.config.products.push((*id).to_string());
                                }
                                config_changed = true;
                            }
                        }
                    });

                    ui.add_space(12.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(if ru { "Архитектура" } else { "Architecture" })
                                    .font(fonts::semibold(12.5))
                                    .color(ctx.theme.text_secondary()),
                            );
                            ui.add_space(4.0);
                            let mut arch = if self.config.architecture == "32"
                                || self.config.architecture == "x86"
                            {
                                ArchChoice::X86
                            } else {
                                ArchChoice::X64
                            };
                            if widgets::segmented_control(
                                ui,
                                ctx.theme,
                                Id::new("odt_arch_seg"),
                                &[(ArchChoice::X64, "64-bit"), (ArchChoice::X86, "32-bit")],
                                &mut arch,
                            ) {
                                self.config.architecture = match arch {
                                    ArchChoice::X64 => "64",
                                    ArchChoice::X86 => "32",
                                }
                                .to_string();
                                config_changed = true;
                            }
                        });

                        ui.add_space(14.0);

                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(if ru { "Интерфейс установки" } else { "Display Level" })
                                    .font(fonts::semibold(12.5))
                                    .color(ctx.theme.text_secondary()),
                            );
                            ui.add_space(4.0);
                            let mut disp = if self.config.display_level.eq_ignore_ascii_case("None") {
                                DisplayChoice::None
                            } else {
                                DisplayChoice::Full
                            };
                            if widgets::segmented_control(
                                ui,
                                ctx.theme,
                                Id::new("odt_display_seg"),
                                &[
                                    (DisplayChoice::Full, if ru { "Полный" } else { "Full" }),
                                    (DisplayChoice::None, if ru { "Тихий" } else { "Silent" }),
                                ],
                                &mut disp,
                            ) {
                                self.config.display_level = match disp {
                                    DisplayChoice::Full => "Full",
                                    DisplayChoice::None => "None",
                                }
                                .to_string();
                                config_changed = true;
                            }
                        });
                    });

                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(if ru { "Канал обновлений" } else { "Update Channel" })
                            .font(fonts::semibold(12.5))
                            .color(ctx.theme.text_secondary()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (id, label) in CHANNELS {
                            let active = self.config.channel.eq_ignore_ascii_case(id);
                            if widgets::glass_pill_toggle(ui, ctx.theme, label, active, None)
                                .clicked()
                            {
                                self.config.channel = (*id).to_string();
                                config_changed = true;
                            }
                        }
                    });

                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(if ru { "Язык" } else { "Language" })
                            .font(fonts::semibold(12.5))
                            .color(ctx.theme.text_secondary()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (code, label) in LANGUAGES {
                            let active = self.config.language.eq_ignore_ascii_case(code);
                            if widgets::glass_pill_toggle(ui, ctx.theme, label, active, None)
                                .clicked()
                            {
                                self.config.language = (*code).to_string();
                                config_changed = true;
                            }
                        }
                    });

                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new(if ru {
                            "Исключить приложения"
                        } else {
                            "Exclude Apps"
                        })
                        .font(fonts::semibold(12.5))
                        .color(ctx.theme.text_secondary()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for app in EXCLUDABLE_APPS {
                            let excluded = self.config.excluded_apps.iter().any(|a| a == app);
                            if widgets::glass_pill_toggle(ui, ctx.theme, app, excluded, None)
                                .clicked()
                            {
                                if excluded {
                                    self.config.excluded_apps.retain(|a| a != app);
                                } else {
                                    self.config.excluded_apps.push((*app).to_string());
                                }
                                config_changed = true;
                            }
                        }
                    });

                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if widgets::fluent_checkbox(
                            ui,
                            ctx.theme,
                            &mut self.config.remove_existing_office,
                        )
                        .changed()
                        {
                            config_changed = true;
                        }
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(if ru {
                                "Удалить старые MSI-версии"
                            } else {
                                "Remove existing MSI Office"
                            })
                            .font(fonts::regular(12.5))
                            .color(ctx.theme.text_primary()),
                        );
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if widgets::fluent_checkbox(ui, ctx.theme, &mut self.config.accept_eula)
                            .changed()
                        {
                            config_changed = true;
                        }
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(if ru {
                                "Автоматически принять EULA"
                            } else {
                                "Accept EULA automatically"
                            })
                            .font(fonts::regular(12.5))
                            .color(ctx.theme.text_primary()),
                        );
                    });

                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(if ru {
                            "Путь к setup.exe (необязательно)"
                        } else {
                            "Custom setup.exe path (optional)"
                        })
                        .font(fonts::regular(11.5))
                        .color(ctx.theme.text_muted()),
                    );
                    ui.add_space(3.0);
                    ui.scope(|ui| {
                        let visuals = ui.visuals_mut();
                        visuals.extreme_bg_color = ctx.theme.well_fill();
                        visuals.widgets.inactive.bg_stroke =
                            Stroke::new(1.0, ctx.theme.outer_border(GlassElevation::Base));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.setup_path)
                                .font(fonts::mono(12.0))
                                .desired_width(ui.available_width())
                                .hint_text(r"C:\ODT\setup.exe"),
                        );
                    });
                },
            );

            // RIGHT: XML Preview & Actions (flat divider, no nested card soup)
            let right_col = if wide { &mut columns[1] } else { &mut columns[0] };
            if !wide {
                right_col.add_space(12.0);
            }

            widgets::glass_card(
                right_col,
                ctx.theme,
                CardOptions::elevated().with_padding(16.0, 14.0),
                |ui| {
                    if wide {
                        ui.set_min_height(468.0);
                    }
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("configuration.xml")
                                .font(fonts::mono(13.5))
                                .color(ctx.theme.text_primary()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::glass_button(
                                ui,
                                ctx.theme,
                                if ru { "Копировать" } else { "Copy" },
                                Some(Icon::Copy),
                                ButtonVariant::Ghost,
                            )
                            .clicked()
                            {
                                copy_xml = true;
                            }
                            if widgets::glass_button(
                                ui,
                                ctx.theme,
                                if ru { "Обновить" } else { "Generate" },
                                Some(Icon::Refresh),
                                ButtonVariant::Ghost,
                            )
                            .clicked()
                            {
                                config_changed = true;
                            }
                        });
                    });

                    if let Err(ref err) = validation {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(err.to_string())
                                .font(fonts::regular(11.8))
                                .color(ctx.theme.danger()),
                        );
                    }

                    ui.add_space(8.0);
                    ui.painter().hline(
                        ui.available_rect_before_wrap().x_range(),
                        ui.cursor().top(),
                        Stroke::new(1.0, ctx.theme.divider()),
                    );
                    ui.add_space(8.0);

                    egui::ScrollArea::vertical()
                        .id_salt("odt_xml_preview_scroll")
                        .max_height(330.0)
                        .show(ui, |ui| {
                            ui.set_min_height(if wide { 310.0 } else { 180.0 });
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&self.xml_cache)
                                        .font(fonts::mono(11.8))
                                        .color(ctx.theme.accent_text()),
                                )
                                .selectable(true),
                            );
                        });

                    ui.add_space(10.0);
                    ui.painter().hline(
                        ui.available_rect_before_wrap().x_range(),
                        ui.cursor().top(),
                        Stroke::new(1.0, ctx.theme.divider()),
                    );
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        widgets::glass_switch(ui, ctx.theme, &mut self.dry_run);
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("Dry-Run")
                                .font(fonts::semibold(12.2))
                                .color(ctx.theme.text_primary()),
                        )
                        .on_hover_text(if ru {
                            "Проверить команды без запуска установки"
                        } else {
                            "Preview commands without installing"
                        });
                    });

                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        if widgets::glass_button_enabled(
                            ui,
                            ctx.theme,
                            if ru { "Установить Office" } else { "Install Office" },
                            Some(Icon::Download),
                            ButtonVariant::Primary,
                            is_valid && !busy,
                        )
                        .clicked()
                        {
                            req_install = true;
                        }
                        if widgets::glass_button_enabled(
                            ui,
                            ctx.theme,
                            if ru {
                                "Обход регионального блока"
                            } else {
                                "Regional Bypass"
                            },
                            Some(Icon::Globe),
                            ButtonVariant::Secondary,
                            !busy,
                        )
                        .clicked()
                        {
                            req_bypass = true;
                        }
                    });

                    if let Some(ref sum) = self.last_summary {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            widgets::glass_badge(
                                ui,
                                ctx.theme,
                                if sum.is_dry_run {
                                    "DRY-RUN"
                                } else if sum.success {
                                    "OK"
                                } else {
                                    "ERR"
                                },
                                if sum.success {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Danger
                                },
                            );
                            let txt = format!("{} ms", sum.total_duration_ms);
                            widgets::glass_badge(ui, ctx.theme, &txt, BadgeTone::Neutral);
                            if let Some(act) = sum.executed_actions.first() {
                                ui.label(
                                    egui::RichText::new(&act.name)
                                        .font(fonts::regular(11.8))
                                        .color(ctx.theme.text_secondary()),
                                );
                            }
                        });
                    }
                },
            );
        });

        if config_changed {
            self.regenerate_xml();
        }

        if copy_xml {
            ui.ctx().copy_text(self.xml_cache.clone());
            ctx.toast(
                "ODT XML",
                if ru {
                    "configuration.xml скопирован в буфер обмена"
                } else {
                    "configuration.xml copied to clipboard"
                },
                BadgeTone::Success,
            );
        }

        if req_install {
            self.confirm_install = true;
        }
        if req_bypass {
            self.confirm_bypass = true;
        }

        // Confirmation modal: Install Office
        if self.confirm_install {
            let mut go = false;
            let mut cancel = false;
            let outcome = widgets::glass_modal_frame(
                ui.ctx(),
                ctx.theme,
                Id::new("odt_install_confirm_modal"),
                480.0,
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
                            Icon::Download,
                            ctx.theme.accent_text(),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(if ru {
                                "Запустить установку Office?"
                            } else {
                                "Start Office ODT Deployment?"
                            })
                            .font(fonts::semibold(16.5))
                            .color(ctx.theme.text_primary()),
                        );
                    });
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(if self.dry_run {
                            if ru {
                                "Будет выполнен безопасный Dry-Run для сгенерированного XML."
                            } else {
                                "Runs a safe dry-run simulation of the generated XML deployment."
                            }
                        } else if ru {
                            "setup.exe /configure будет запущен с проверкой Authenticode-подписи Microsoft. Если локальный файл не указан, ODT скачается с download.microsoft.com."
                        } else {
                            "Executes setup.exe /configure after verifying Microsoft Authenticode signatures. Auto-downloads official ODT from download.microsoft.com if no path is set."
                        })
                        .font(fonts::regular(12.5))
                        .color(ctx.theme.text_secondary()),
                    );
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::glass_button(
                            ui,
                            ctx.theme,
                            if ru { "Запустить" } else { "Proceed" },
                            Some(Icon::Play),
                            ButtonVariant::Primary,
                        )
                        .clicked()
                        {
                            go = true;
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
                            cancel = true;
                        }
                    });
                },
            );
            if go {
                self.confirm_install = false;
                let cfg = self.config.clone();
                let setup = if self.setup_path.trim().is_empty() {
                    None
                } else {
                    Some(self.setup_path.trim().to_string())
                };
                let dry = self.dry_run;
                let handle = ctx.event_handle();
                self.install_slot.start(move || {
                    if dry {
                        let runner = backend::dry_run_runner();
                        odt::execute_odt_install(Some(&handle), &runner, &cfg, setup, true)
                    } else {
                        let runner = backend::real_runner();
                        odt::execute_odt_install(Some(&handle), &runner, &cfg, setup, false)
                    }
                });
            } else if cancel || outcome.map(|o| o.dismissed).unwrap_or(false) {
                self.confirm_install = false;
            }
        }

        // Confirmation modal: Regional Bypass
        if self.confirm_bypass {
            let mut go = false;
            let mut cancel = false;
            let outcome = widgets::glass_modal_frame(
                ui.ctx(),
                ctx.theme,
                Id::new("odt_bypass_confirm_modal"),
                460.0,
                true,
                |ui| {
                    ui.label(
                        egui::RichText::new(if ru {
                            "Применить обход регионального блока?"
                        } else {
                            "Apply ODT Regional Bypass?"
                        })
                        .font(fonts::semibold(16.5))
                        .color(ctx.theme.text_primary()),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(if ru {
                            "Запишет политики обновлений Microsoft Office в реестр для обхода региональной блокировки CDN."
                        } else {
                            "Sets Microsoft Office update policy registry entries to bypass regional CDN restrictions."
                        })
                        .font(fonts::regular(12.5))
                        .color(ctx.theme.text_secondary()),
                    );
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::glass_button(
                            ui,
                            ctx.theme,
                            if ru { "Применить" } else { "Apply" },
                            Some(Icon::Globe),
                            ButtonVariant::Primary,
                        )
                        .clicked()
                        {
                            go = true;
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
                            cancel = true;
                        }
                    });
                },
            );
            if go {
                self.confirm_bypass = false;
                let dry = self.dry_run;
                let handle = ctx.event_handle();
                self.bypass_slot.start(move || {
                    if dry {
                        let runner = backend::dry_run_runner();
                        odt::execute_odt_regional_bypass(Some(&handle), &runner, true)
                    } else {
                        let runner = backend::real_runner();
                        odt::execute_odt_regional_bypass(Some(&handle), &runner, false)
                    }
                });
            } else if cancel || outcome.map(|o| o.dismissed).unwrap_or(false) {
                self.confirm_bypass = false;
            }
        }
    }
}
