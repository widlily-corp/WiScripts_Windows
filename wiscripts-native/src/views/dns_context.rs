//! DNS & Classic Context Menu view — Windows 11 Pure Mica.
//!
//! Uses authentic WinUI 3 `settings_card` rows for curated DNS presets,
//! custom IPv4/IPv6 DNS configuration, and the Windows 11 Classic Context Menu toggle.

use std::net::IpAddr;
use std::time::Duration;

use egui::{CornerRadius, RichText, Stroke, TextEdit, Ui};
use wiscripts_windows_lib::dns_context::{
    get_classic_context_menu_status, set_dns_server, toggle_classic_context_menu,
};
use wiscripts_windows_lib::odt::escape_powershell_literal;
use wiscripts_windows_lib::runner::{CommandRunner, ExecutionSummary};

use crate::backend::{dry_run_runner, real_runner, PolledSlot};
use crate::fonts;
use crate::icons::Icon;
use crate::theme::{GlassElevation, GlassTheme};
use crate::view_ctx::ViewContext;
use crate::widgets::{
    fluent_info_bar, glass_badge, glass_button_enabled, glass_card, glass_switch, loading_shimmer,
    settings_card, BadgeTone, ButtonVariant, CardOptions,
};

struct DnsPreset {
    id: &'static str,
    title: &'static str,
    primary: &'static str,
    secondary: &'static str,
    tag_ru: &'static str,
    tag_en: &'static str,
    desc_ru: &'static str,
    desc_en: &'static str,
    use_backend_provider: bool,
}

const DNS_PRESETS: &[DnsPreset] = &[
    DnsPreset {
        id: "cloudflare",
        title: "Cloudflare",
        primary: "1.1.1.1",
        secondary: "1.0.0.1",
        tag_ru: "Скорость",
        tag_en: "Fastest",
        desc_ru: "Минимальная задержка и приватность без журналирования IP.",
        desc_en: "Low-latency resolution with strict no-logging privacy.",
        use_backend_provider: true,
    },
    DnsPreset {
        id: "google",
        title: "Google DNS",
        primary: "8.8.8.8",
        secondary: "8.8.4.4",
        tag_ru: "Надёжность",
        tag_en: "Reliable",
        desc_ru: "Глобальная сеть Anycast с высокой стабильностью.",
        desc_en: "Global Anycast network tuned for maximum reliability.",
        use_backend_provider: true,
    },
    DnsPreset {
        id: "quad9",
        title: "Quad9",
        primary: "9.9.9.9",
        secondary: "149.112.112.112",
        tag_ru: "Защита",
        tag_en: "Security",
        desc_ru: "Блокировка вредоносных и фишинговых доменов на уровне DNS.",
        desc_en: "Blocks known malware and phishing domains at DNS level.",
        use_backend_provider: false,
    },
    DnsPreset {
        id: "adguard",
        title: "AdGuard DNS",
        primary: "94.140.14.14",
        secondary: "94.140.15.15",
        tag_ru: "Антиреклама",
        tag_en: "AdBlock",
        desc_ru: "Фильтрация трекеров, баннеров и телеметрии.",
        desc_en: "Filters ads, trackers, and analytics domains automatically.",
        use_backend_provider: true,
    },
    DnsPreset {
        id: "dhcp",
        title: "DHCP Auto",
        primary: "Auto",
        secondary: "Router",
        tag_ru: "Сброс",
        tag_en: "Reset",
        desc_ru: "Вернуть получение адресов DNS от маршрутизатора или провайдера.",
        desc_en: "Restore automatic DNS assignment from your router or ISP.",
        use_backend_provider: true,
    },
];

#[derive(Clone, Debug)]
struct DnsOutcome {
    label: String,
    summary: ExecutionSummary,
}

pub struct DnsContextView {
    dns_slot: PolledSlot<DnsOutcome>,
    ctx_status_slot: PolledSlot<bool>,
    ctx_toggle_slot: PolledSlot<ExecutionSummary>,
    interface_alias: String,
    custom_primary: String,
    custom_secondary: String,
    active_preset: String,
    pending_preset: Option<String>,
    classic_menu_enabled: bool,
    dry_run: bool,
    last_command_preview: Option<String>,
    initialized: bool,
}

impl Default for DnsContextView {
    fn default() -> Self {
        Self {
            dns_slot: PolledSlot::new(),
            ctx_status_slot: PolledSlot::new(),
            ctx_toggle_slot: PolledSlot::new(),
            interface_alias: String::new(),
            custom_primary: String::new(),
            custom_secondary: String::new(),
            active_preset: String::new(),
            pending_preset: None,
            classic_menu_enabled: false,
            dry_run: false,
            last_command_preview: None,
            initialized: false,
        }
    }
}

impl DnsContextView {
    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !self.initialized {
            self.initialized = true;
            self.refresh_context_menu_status();
        }

        self.poll_slots(ctx);
        if self.any_in_flight() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }

        let mut do_relaunch_admin = false;
        let mut do_apply_preset: Option<&'static DnsPreset> = None;
        let mut do_apply_custom: Option<(String, Option<String>)> = None;
        let mut do_toggle_menu: Option<bool> = None;
        let mut do_refresh_menu = false;
        let mut pending_toast: Option<(String, String, BadgeTone)> = None;

        if !ctx.is_elevated && !self.dry_run {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Warning,
                if ru { "Требуются права администратора" } else { "Administrator Required" },
                if ru {
                    "Для смены DNS нужен запуск от администратора или режим Dry-Run. Контекстное меню работает без UAC."
                } else {
                    "Changing DNS requires elevation or Dry-Run preview. Context menu uses HKCU without UAC."
                },
                Some(if ru { "Повысить права" } else { "Relaunch Admin" }),
            ) {
                do_relaunch_admin = true;
            }
            ui.add_space(10.0);
        }

        // Toolbar row with Dry-run switch
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if ru { "Пресеты DNS" } else { "DNS Presets" })
                    .font(fonts::semibold(14.5))
                    .color(theme.text_primary()),
            );
            if self.dns_slot.in_flight {
                glass_badge(
                    ui,
                    &theme,
                    if ru { "Применяем..." } else { "Applying..." },
                    BadgeTone::Info,
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                glass_switch(ui, &theme, &mut self.dry_run);
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Dry-Run")
                        .font(fonts::semibold(12.0))
                        .color(theme.text_secondary()),
                );
            });
        });
        ui.add_space(6.0);

        for preset in DNS_PRESETS {
            let is_active = self.active_preset == preset.id;
            let title = format!("{}  ({} / {})", preset.title, preset.primary, preset.secondary);
            let (_, clicked) = settings_card(
                ui,
                &theme,
                Icon::Globe,
                &title,
                if ru { preset.desc_ru } else { preset.desc_en },
                |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_text = if is_active {
                            if ru { "Применён" } else { "Applied" }
                        } else if self.dry_run {
                            if ru { "Проверить" } else { "Preview" }
                        } else if ru {
                            "Применить"
                        } else {
                            "Apply"
                        };
                        let clicked = glass_button_enabled(
                            ui,
                            &theme,
                            btn_text,
                            Some(if is_active { Icon::Check } else { Icon::Zap }),
                            if is_active {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Primary
                            },
                            !self.dns_slot.in_flight && (ctx.is_elevated || self.dry_run),
                        )
                        .clicked();
                        ui.add_space(8.0);
                        glass_badge(
                            ui,
                            &theme,
                            if ru { preset.tag_ru } else { preset.tag_en },
                            if is_active {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Neutral
                            },
                        );
                        clicked
                    })
                    .inner
                },
            );
            if clicked {
                do_apply_preset = Some(preset);
            }
            ui.add_space(4.0);
        }

        ui.add_space(10.0);

        // Custom DNS card
        glass_card(ui, &theme, CardOptions::elevated().with_padding(18.0, 14.0), |ui| {
            ui.label(
                RichText::new(if ru {
                    "Пользовательские DNS-серверы"
                } else {
                    "Custom DNS Resolvers"
                })
                .font(fonts::semibold(14.0))
                .color(theme.text_primary()),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                labeled_input(
                    ui,
                    &theme,
                    if ru { "Основной IP" } else { "Primary IP" },
                    &mut self.custom_primary,
                    "1.1.1.1",
                    150.0,
                );
                labeled_input(
                    ui,
                    &theme,
                    if ru { "Резервный IP" } else { "Secondary IP" },
                    &mut self.custom_secondary,
                    "1.0.0.1",
                    150.0,
                );
                labeled_input(
                    ui,
                    &theme,
                    if ru { "Адаптер" } else { "Interface" },
                    &mut self.interface_alias,
                    if ru { "Все активные" } else { "All Up adapters" },
                    180.0,
                );
                ui.add_space(6.0);
                if glass_button_enabled(
                    ui,
                    &theme,
                    if ru { "Применить" } else { "Apply" },
                    Some(Icon::Sliders),
                    ButtonVariant::Primary,
                    !self.dns_slot.in_flight
                        && !self.custom_primary.trim().is_empty()
                        && (ctx.is_elevated || self.dry_run),
                )
                .clicked()
                {
                    let p_str = self.custom_primary.trim().to_string();
                    let s_str = self.custom_secondary.trim().to_string();
                    match p_str.parse::<IpAddr>() {
                        Ok(primary_ip) => {
                            let sec = if s_str.is_empty() {
                                None
                            } else {
                                match s_str.parse::<IpAddr>() {
                                    Ok(ip) => Some(ip.to_string()),
                                    Err(_) => {
                                        pending_toast = Some((
                                            if ru { "Неверный IP" } else { "Invalid IP" }.to_string(),
                                            if ru {
                                                "Проверьте формат резервного IP-адреса"
                                            } else {
                                                "Secondary DNS must be a valid IPv4/IPv6 address"
                                            }
                                            .to_string(),
                                            BadgeTone::Warning,
                                        ));
                                        None
                                    }
                                }
                            };
                            if pending_toast.is_none() {
                                do_apply_custom = Some((primary_ip.to_string(), sec));
                            }
                        }
                        Err(_) => {
                            pending_toast = Some((
                                if ru { "Неверный IP" } else { "Invalid IP" }.to_string(),
                                if ru {
                                    "Основной DNS должен быть корректным IPv4/IPv6-адресом"
                                } else {
                                    "Primary DNS must be a valid IPv4/IPv6 address"
                                }
                                .to_string(),
                                BadgeTone::Warning,
                            ));
                        }
                    }
                }
            });

            if let Some(ref cmd) = self.last_command_preview {
                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(theme.well_fill())
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(cmd)
                                .font(fonts::mono(11.0))
                                .color(theme.text_secondary()),
                        );
                    });
            }
        });

        ui.add_space(12.0);

        // Windows 11 Classic Context Menu SettingsCard
        ui.label(
            RichText::new(if ru { "Оболочка Windows 11" } else { "Windows 11 Shell" })
                .font(fonts::semibold(14.5))
                .color(theme.text_primary()),
        );
        ui.add_space(6.0);

        let (_, (toggled, refresh_clicked)) = settings_card(
            ui,
            &theme,
            Icon::Layers,
            if ru {
                "Классическое контекстное меню Windows 11"
            } else {
                "Windows 11 Classic Context Menu"
            },
            if ru {
                "Раскрывает полный список команд ПКМ без пункта «Показать дополнительные параметры» (HKCU CLSID)."
            } else {
                "Restores the full right-click menu without 'Show more options' (per-user HKCU CLSID)."
            },
            |ui| {
                ui.horizontal(|ui| {
                    glass_badge(
                        ui,
                        &theme,
                        if self.classic_menu_enabled {
                            if ru { "Классическое" } else { "Classic" }
                        } else if ru {
                            "Современное"
                        } else {
                            "Modern"
                        },
                        if self.classic_menu_enabled {
                            BadgeTone::Success
                        } else {
                            BadgeTone::Neutral
                        },
                    );
                    let ref_clicked = glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Проверить" } else { "Refresh" },
                        Some(Icon::Refresh),
                        ButtonVariant::Ghost,
                        !self.ctx_status_slot.in_flight,
                    )
                    .clicked();
                    let mut toggled = None;
                    if self.ctx_status_slot.in_flight || self.ctx_toggle_slot.in_flight {
                        ui.add_sized([44.0, 20.0], |ui: &mut Ui| {
                            loading_shimmer(ui, &theme, 18.0, 9)
                        });
                    } else {
                        let mut on = self.classic_menu_enabled;
                        if glass_switch(ui, &theme, &mut on).changed() {
                            toggled = Some(on);
                        }
                    }
                    (toggled, ref_clicked)
                })
                .inner
            },
        );
        if let Some(on) = toggled {
            do_toggle_menu = Some(on);
        }
        if refresh_clicked {
            do_refresh_menu = true;
        }

        if do_relaunch_admin {
            ctx.request_relaunch_admin();
        }
        if do_refresh_menu {
            self.refresh_context_menu_status();
        }
        if let Some(toast) = pending_toast {
            ctx.toast(toast.0, toast.1, toast.2);
        }
        if let Some(preset) = do_apply_preset {
            let alias = trimmed_opt(&self.interface_alias);
            let dry = self.dry_run;
            let app_handle = ctx.event_handle();
            let title = preset.title.to_string();
            let preset_id = preset.id;
            let primary = preset.primary;
            let secondary = preset.secondary;
            let use_backend = preset.use_backend_provider;
            self.dns_slot.start(move || {
                let runner_real = real_runner();
                let runner_dry = dry_run_runner();
                let runner: &dyn CommandRunner = if dry { &runner_dry } else { &runner_real };
                let summary = if use_backend {
                    set_dns_server(Some(&app_handle), runner, preset_id, alias.as_deref(), dry)
                        .map_err(|e| e.to_string())?
                } else {
                    apply_custom_dns_command(runner, primary, Some(secondary), alias.as_deref(), dry)?
                };
                Ok(DnsOutcome {
                    label: title,
                    summary,
                })
            });
            self.pending_preset = Some(preset.id.to_string());
        }
        if let Some((primary, secondary)) = do_apply_custom {
            let alias = trimmed_opt(&self.interface_alias);
            let dry = self.dry_run;
            let label = format!("Custom ({primary})");
            self.dns_slot.start(move || {
                let runner_real = real_runner();
                let runner_dry = dry_run_runner();
                let runner: &dyn CommandRunner = if dry { &runner_dry } else { &runner_real };
                let summary = apply_custom_dns_command(
                    runner,
                    &primary,
                    secondary.as_deref(),
                    alias.as_deref(),
                    dry,
                )?;
                Ok(DnsOutcome { label, summary })
            });
            self.pending_preset = Some("custom".to_string());
        }
        if let Some(enable) = do_toggle_menu {
            let dry = self.dry_run;
            let app_handle = ctx.event_handle();
            self.ctx_toggle_slot.start(move || {
                let runner_real = real_runner();
                let runner_dry = dry_run_runner();
                let runner: &dyn CommandRunner = if dry { &runner_dry } else { &runner_real };
                toggle_classic_context_menu(Some(&app_handle), runner, enable, dry)
                    .map_err(|e| e.to_string())
            });
        }
    }

    fn refresh_context_menu_status(&mut self) {
        self.ctx_status_slot.start(|| {
            let runner = real_runner();
            get_classic_context_menu_status(&runner).map_err(|e| e.to_string())
        });
    }

    fn poll_slots(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        if self.dns_slot.poll() {
            let pending = self.pending_preset.take();
            if let Some(outcome) = self.dns_slot.data.take() {
                if let Some(act) = outcome.summary.executed_actions.first() {
                    self.last_command_preview = Some(act.command.clone());
                }
                if outcome.summary.success && !outcome.summary.is_dry_run {
                    if let Some(id) = pending {
                        self.active_preset = id;
                    }
                }
                let tone = if outcome.summary.success {
                    BadgeTone::Success
                } else {
                    BadgeTone::Danger
                };
                let mode = if outcome.summary.is_dry_run {
                    " (Dry-Run)"
                } else {
                    ""
                };
                ctx.toast(
                    format!("DNS: {}{mode}", outcome.label),
                    if outcome.summary.success {
                        if ru { "Настройка DNS выполнена" } else { "DNS configuration applied" }
                    } else if ru {
                        "Команда вернула ошибку (проверьте права администратора)"
                    } else {
                        "Command returned an error (check elevation)"
                    },
                    tone,
                );
            } else if let Some(err) = self.dns_slot.error.take() {
                ctx.toast("DNS", err, BadgeTone::Danger);
            }
        }
        if self.ctx_status_slot.poll() {
            if let Some(enabled) = self.ctx_status_slot.data {
                self.classic_menu_enabled = enabled;
            }
        }
        if self.ctx_toggle_slot.poll() {
            if let Some(summary) = self.ctx_toggle_slot.data.take() {
                if summary.success {
                    ctx.toast(
                        if ru { "Контекстное меню" } else { "Context Menu" },
                        if summary.is_dry_run {
                            if ru { "Предпросмотр выполнен" } else { "Dry-Run preview completed" }
                        } else if ru {
                            "Обновлено! Перезапустите Проводник при необходимости."
                        } else {
                            "Updated! Restart Explorer if changes do not appear immediately."
                        },
                        BadgeTone::Success,
                    );
                    if !summary.is_dry_run {
                        self.refresh_context_menu_status();
                    }
                } else {
                    ctx.toast(
                        if ru { "Контекстное меню" } else { "Context Menu" },
                        if ru { "Ошибка переключения" } else { "Toggle failed" },
                        BadgeTone::Danger,
                    );
                }
            } else if let Some(err) = self.ctx_toggle_slot.error.take() {
                ctx.toast(
                    if ru { "Контекстное меню" } else { "Context Menu" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    fn any_in_flight(&self) -> bool {
        self.dns_slot.in_flight
            || self.ctx_status_slot.in_flight
            || self.ctx_toggle_slot.in_flight
    }
}

fn labeled_input(
    ui: &mut Ui,
    theme: &GlassTheme,
    label: &str,
    buf: &mut String,
    hint: &str,
    width: f32,
) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(label)
                .font(fonts::semibold(11.0))
                .color(theme.text_muted()),
        );
        egui::Frame::new()
            .fill(theme.well_fill())
            .corner_radius(CornerRadius::same(4))
            .stroke(Stroke::new(1.0, theme.outer_border(GlassElevation::Base)))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.add(
                    TextEdit::singleline(buf)
                        .frame(false)
                        .desired_width(width)
                        .font(fonts::mono(12.0))
                        .text_color(theme.text_primary())
                        .hint_text(hint),
                );
            });
    });
}

fn trimmed_opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn apply_custom_dns_command(
    runner: &dyn CommandRunner,
    primary: &str,
    secondary: Option<&str>,
    interface_alias: Option<&str>,
    dry_run: bool,
) -> Result<ExecutionSummary, String> {
    let start = std::time::Instant::now();
    let p_ip: IpAddr = primary
        .trim()
        .parse()
        .map_err(|_| format!("Invalid primary IP address: '{primary}'"))?;
    let addr_list = if let Some(sec) = secondary.map(str::trim).filter(|s| !s.is_empty()) {
        let s_ip: IpAddr = sec
            .parse()
            .map_err(|_| format!("Invalid secondary IP address: '{sec}'"))?;
        format!("('{p_ip}', '{s_ip}')")
    } else {
        format!("('{p_ip}')")
    };

    let command = match interface_alias.map(str::trim).filter(|s| !s.is_empty()) {
        Some(alias) => format!(
            "Set-DnsClientServerAddress -InterfaceAlias {} -ServerAddresses {}",
            escape_powershell_literal(alias),
            addr_list
        ),
        None => format!(
            "Get-NetAdapter | Where-Object Status -eq 'Up' | ForEach-Object {{ Set-DnsClientServerAddress -InterfaceAlias $_.Name -ServerAddresses {} }}",
            addr_list
        ),
    };

    let output = runner.run_powershell(&command)?;
    let success = output.exit_code == 0;
    Ok(ExecutionSummary {
        success,
        executed_actions: vec![wiscripts_windows_lib::runner::ExecutedAction {
            id: "dns_custom".to_string(),
            name: format!("Set DNS: {p_ip}"),
            command,
            output,
            skipped: false,
        }],
        total_duration_ms: start.elapsed().as_millis() as u64,
        is_dry_run: runner.is_dry_run() || dry_run,
    })
}
