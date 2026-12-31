//! Network Shield view — Windows 11 Pure Mica live TCP/UDP sockets & Firewall rules.
//!
//! Backed 100% by `wiscripts_windows_lib::network_shield`.

use std::time::Duration;

use egui::{vec2, Align, CornerRadius, Id, Layout, RichText, Sense, Ui, Vec2};
use wiscripts_windows_lib::network_shield::{
    block_process_firewall_blocking, get_active_network_connections_blocking,
    get_firewall_rules_blocking, unblock_process_firewall_blocking, FirewallActionResult,
    FirewallRuleInfo, NetworkConnection,
};

use crate::backend::PolledSlot;
use crate::fonts;
use crate::icons::{self, Icon};
use crate::theme::{with_alpha, GlassTheme};
use crate::view_ctx::ViewContext;
use crate::widgets::{
    empty_state, fluent_checkbox, fluent_info_bar, glass_badge, glass_button,
    glass_button_enabled, glass_card, glass_list_row, glass_modal_frame, glass_pill_toggle,
    glass_search_input, glass_switch, glass_table_header, loading_shimmer, segmented_control,
    unified_kpi_strip, BadgeTone, ButtonVariant, CardOptions, KpiCell,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ShieldTab {
    #[default]
    Connections,
    FirewallRules,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ProtoFilter {
    #[default]
    All,
    Tcp,
    Udp,
    Established,
}

#[derive(Clone, Debug)]
struct PendingBlock {
    process_name: String,
    process_path: String,
    rule_name: String,
}

pub struct NetworkShieldView {
    active_tab: ShieldTab,
    proto_filter: ProtoFilter,
    connections_slot: PolledSlot<Vec<NetworkConnection>>,
    rules_slot: PolledSlot<Vec<FirewallRuleInfo>>,
    action_slot: PolledSlot<FirewallActionResult>,
    search_query: String,
    only_wiscripts_rules: bool,
    pending_block: Option<PendingBlock>,
    pending_unblock: Option<String>,
    dry_run: bool,
    initialized: bool,
}

impl Default for NetworkShieldView {
    fn default() -> Self {
        Self {
            active_tab: ShieldTab::Connections,
            proto_filter: ProtoFilter::All,
            connections_slot: PolledSlot::new(),
            rules_slot: PolledSlot::new(),
            action_slot: PolledSlot::new(),
            search_query: String::new(),
            only_wiscripts_rules: false,
            pending_block: None,
            pending_unblock: None,
            dry_run: false,
            initialized: false,
        }
    }
}

impl NetworkShieldView {
    pub fn render(&mut self, ui: &mut Ui, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        let theme = ctx.theme.clone();

        if !self.initialized {
            self.initialized = true;
            self.refresh_all();
        }

        self.poll_slots(ctx);
        if self.any_in_flight() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }

        let mut do_refresh = false;
        let mut do_relaunch_admin = false;
        let mut do_block: Option<PendingBlock> = None;
        let mut do_unblock: Option<String> = None;

        if !ctx.is_elevated {
            if fluent_info_bar(
                ui,
                &theme,
                BadgeTone::Warning,
                if ru { "Обычный режим" } else { "Standard Mode" },
                if ru {
                    "Просмотр соединений доступен без UAC. Для изменения правил брандмауэра нужны права администратора."
                } else {
                    "Viewing sockets works unprivileged. Modifying firewall rules requires elevation."
                },
                Some(if ru { "Повысить права" } else { "Relaunch Admin" }),
            ) {
                do_relaunch_admin = true;
            }
            ui.add_space(10.0);
        }

        // Unified Pure Mica KPI strip
        let (total_conns, established_cnt, listening_cnt) = self
            .connections_slot
            .data
            .as_ref()
            .map(|list| {
                let est = list.iter().filter(|c| c.state == "ESTABLISHED").count();
                let lis = list.iter().filter(|c| c.state == "LISTEN").count();
                (list.len(), est, lis)
            })
            .unwrap_or((0, 0, 0));
        let rules_cnt = self.rules_slot.data.as_ref().map(|r| r.len()).unwrap_or(0);
        let c_str = total_conns.to_string();
        let e_str = established_cnt.to_string();
        let l_str = listening_cnt.to_string();
        let r_str = rules_cnt.to_string();

        let cells = [
            KpiCell {
                label: if ru { "Соединения" } else { "Total Sockets" },
                top_right: "TCP / UDP",
                value: &c_str,
                unit: "",
                sub: "IPv4 и IPv6",
                progress: None,
                accent: true,
            },
            KpiCell {
                label: if ru { "Активные" } else { "Established" },
                top_right: "",
                value: &e_str,
                unit: "",
                sub: "ESTABLISHED",
                progress: None,
                accent: false,
            },
            KpiCell {
                label: if ru { "Слушающие" } else { "Listening" },
                top_right: "",
                value: &l_str,
                unit: "",
                sub: "LISTEN",
                progress: None,
                accent: false,
            },
            KpiCell {
                label: if ru { "Правила Firewall" } else { "Firewall Rules" },
                top_right: "",
                value: &r_str,
                unit: "",
                sub: "INetFwPolicy2",
                progress: None,
                accent: false,
            },
        ];
        unified_kpi_strip(ui, &theme, &cells);

        ui.add_space(12.0);

        // Controls bar: explicit 2-row layout when narrow so Dry-Run / Refresh never clip or collide at 980x640
        let bar_w = ui.available_width();
        let narrow_bar = bar_w < 820.0;
        let tabs = [
            (
                ShieldTab::Connections,
                if ru { "Соединения" } else { "Connections" },
            ),
            (
                ShieldTab::FirewallRules,
                if ru { "Правила" } else { "Firewall" },
            ),
        ];
        let search_ph = if ru {
            "Процесс, IP, порт..."
        } else {
            "Process, IP, port..."
        };

        let render_pills = |ui: &mut Ui, this: &mut Self| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                match this.active_tab {
                    ShieldTab::Connections => {
                        for (f, lbl) in [
                            (ProtoFilter::All, if ru { "Все" } else { "All" }),
                            (ProtoFilter::Tcp, "TCP"),
                            (ProtoFilter::Udp, "UDP"),
                            (ProtoFilter::Established, "ESTAB"),
                        ] {
                            if glass_pill_toggle(ui, &theme, lbl, this.proto_filter == f, None)
                                .clicked()
                            {
                                this.proto_filter = f;
                            }
                        }
                    }
                    ShieldTab::FirewallRules => {
                        if glass_pill_toggle(
                            ui,
                            &theme,
                            if ru { "Только WiScripts" } else { "WiScripts only" },
                            this.only_wiscripts_rules,
                            Some(Icon::Shield),
                        )
                        .clicked()
                        {
                            this.only_wiscripts_rules = !this.only_wiscripts_rules;
                        }
                    }
                }
            });
        };

        if narrow_bar {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                segmented_control(
                    ui,
                    &theme,
                    Id::new("network_shield_tabs"),
                    &tabs,
                    &mut self.active_tab,
                );
                let search_w = ui.available_width().max(140.0);
                glass_search_input(
                    ui,
                    &theme,
                    &mut self.search_query,
                    search_ph,
                    None,
                    search_w,
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                render_pills(ui, self);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Обновить" } else { "Refresh" },
                        Some(Icon::Refresh),
                        ButtonVariant::Secondary,
                        !self.connections_slot.in_flight && !self.rules_slot.in_flight,
                    )
                    .clicked()
                    {
                        do_refresh = true;
                    }
                    ui.add_space(4.0);
                    glass_switch(ui, &theme, &mut self.dry_run);
                    ui.label(
                        RichText::new("Dry-Run")
                            .font(fonts::semibold(12.0))
                            .color(theme.text_secondary()),
                    );
                });
            });
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                segmented_control(
                    ui,
                    &theme,
                    Id::new("network_shield_tabs"),
                    &tabs,
                    &mut self.active_tab,
                );
                glass_search_input(ui, &theme, &mut self.search_query, search_ph, None, 220.0);
                render_pills(ui, self);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if glass_button_enabled(
                        ui,
                        &theme,
                        if ru { "Обновить" } else { "Refresh" },
                        Some(Icon::Refresh),
                        ButtonVariant::Secondary,
                        !self.connections_slot.in_flight && !self.rules_slot.in_flight,
                    )
                    .clicked()
                    {
                        do_refresh = true;
                    }
                    ui.add_space(4.0);
                    glass_switch(ui, &theme, &mut self.dry_run);
                    ui.label(
                        RichText::new("Dry-Run")
                            .font(fonts::semibold(12.0))
                            .color(theme.text_secondary()),
                    );
                });
            });
        }

        ui.add_space(10.0);

        match self.active_tab {
            ShieldTab::Connections => self.render_connections(ui, &theme, ru, ctx.is_elevated),
            ShieldTab::FirewallRules => self.render_rules(ui, &theme, ru, ctx.is_elevated),
        }

        // Block modal
        if let Some(target) = self.pending_block.clone() {
            let mut close = false;
            let mut confirm = false;
            if let Some(outcome) = glass_modal_frame(
                ui.ctx(),
                &theme,
                Id::new("shield_block_modal"),
                460.0,
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        let d = theme.danger();
                        let (ic, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                        ui.painter()
                            .rect_filled(ic, CornerRadius::same(6), with_alpha(d, 30));
                        icons::draw(ui.painter(), ic.shrink(7.0), Icon::ShieldAlert, d);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(if ru {
                                "Заблокировать доступ в сеть?"
                            } else {
                                "Block process in Firewall?"
                            })
                            .font(fonts::bold(16.0))
                            .color(theme.text_primary()),
                        );
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(&target.process_name)
                            .font(fonts::semibold(13.5))
                            .color(theme.text_primary()),
                    );
                    ui.label(
                        RichText::new(&target.process_path)
                            .font(fonts::mono(11.0))
                            .color(theme.text_muted()),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        fluent_checkbox(ui, &theme, &mut self.dry_run);
                        ui.label(
                            RichText::new(if ru {
                                "Dry-Run (предпросмотр без изменения брандмауэра)"
                            } else {
                                "Dry-Run (preview without modifying firewall)"
                            })
                            .font(fonts::regular(12.0))
                            .color(theme.text_secondary()),
                        );
                    });
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if self.dry_run {
                                if ru { "Проверить" } else { "Preview" }
                            } else if ru {
                                "Заблокировать"
                            } else {
                                "Block"
                            },
                            Some(Icon::ShieldAlert),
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
                do_block = Some(target);
                self.pending_block = None;
            } else if close {
                self.pending_block = None;
            }
        }

        // Unblock modal
        if let Some(rule_name) = self.pending_unblock.clone() {
            let mut close = false;
            let mut confirm = false;
            if let Some(outcome) = glass_modal_frame(
                ui.ctx(),
                &theme,
                Id::new("shield_unblock_modal"),
                440.0,
                true,
                |ui| {
                    ui.label(
                        RichText::new(if ru {
                            "Удалить правило брандмауэра?"
                        } else {
                            "Remove firewall rule?"
                        })
                        .font(fonts::bold(16.0))
                        .color(theme.text_primary()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(&rule_name)
                            .font(fonts::mono(12.0))
                            .color(theme.text_secondary()),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        fluent_checkbox(ui, &theme, &mut self.dry_run);
                        ui.label(
                            RichText::new(if ru {
                                "Dry-Run (предпросмотр без удаления правила)"
                            } else {
                                "Dry-Run (preview without removing rule)"
                            })
                            .font(fonts::regular(12.0))
                            .color(theme.text_secondary()),
                        );
                    });
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button_enabled(
                            ui,
                            &theme,
                            if self.dry_run {
                                if ru { "Проверить" } else { "Preview" }
                            } else if ru {
                                "Удалить"
                            } else {
                                "Remove"
                            },
                            Some(Icon::Check),
                            ButtonVariant::Primary,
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
                do_unblock = Some(rule_name);
                self.pending_unblock = None;
            } else if close {
                self.pending_unblock = None;
            }
        }

        if do_refresh {
            self.refresh_all();
        }
        if do_relaunch_admin {
            ctx.request_relaunch_admin();
        }
        if let Some(b) = do_block {
            if self.dry_run {
                ctx.toast(
                    if ru { "Брандмауэр (Dry-Run)" } else { "Firewall (Dry-Run)" },
                    if ru {
                        format!("Предпросмотр блокировки: {} ({})", b.process_name, b.rule_name)
                    } else {
                        format!("Preview block rule: {} ({})", b.process_name, b.rule_name)
                    },
                    BadgeTone::Info,
                );
            } else {
                self.action_slot.start(move || {
                    block_process_firewall_blocking(b.process_path, b.rule_name)
                        .map_err(|e| e.to_string())
                });
            }
        }
        if let Some(rule_name) = do_unblock {
            if self.dry_run {
                ctx.toast(
                    if ru { "Брандмауэр (Dry-Run)" } else { "Firewall (Dry-Run)" },
                    if ru {
                        format!("Предпросмотр удаления правила: {rule_name}")
                    } else {
                        format!("Preview remove rule: {rule_name}")
                    },
                    BadgeTone::Info,
                );
            } else {
                self.action_slot.start(move || {
                    unblock_process_firewall_blocking(rule_name).map_err(|e| e.to_string())
                });
            }
        }
    }

    fn render_connections(
        &mut self,
        ui: &mut Ui,
        theme: &GlassTheme,
        ru: bool,
        is_elevated: bool,
    ) {
        if self.connections_slot.in_flight && self.connections_slot.data.is_none() {
            loading_shimmer(ui, theme, 160.0, 8);
            return;
        }

        let Some(conns) = self.connections_slot.data.clone() else {
            empty_state(
                ui,
                theme,
                Icon::Wifi,
                if ru { "Нет данных о соединениях" } else { "No connection telemetry" },
                self.connections_slot.error.as_deref().unwrap_or(""),
            );
            return;
        };

        let q = self.search_query.trim().to_lowercase();
        let filtered: Vec<&NetworkConnection> = conns
            .iter()
            .filter(|c| match self.proto_filter {
                ProtoFilter::All => true,
                ProtoFilter::Tcp => c.protocol.to_uppercase().starts_with("TCP"),
                ProtoFilter::Udp => c.protocol.to_uppercase().starts_with("UDP"),
                ProtoFilter::Established => c.state == "ESTABLISHED",
            })
            .filter(|c| {
                q.is_empty()
                    || c.process_name.to_lowercase().contains(&q)
                    || c.local_address.contains(&q)
                    || c.remote_address.contains(&q)
                    || c.pid.to_string().contains(&q)
                    || c.local_port.to_string().contains(&q)
                    || c.remote_port.to_string().contains(&q)
            })
            .collect();

        glass_card(ui, theme, CardOptions::base().with_padding(10.0, 10.0), |ui| {
            glass_table_header(
                ui,
                theme,
                &[
                    (if ru { "Процесс" } else { "Process" }, 0.24),
                    (if ru { "Протокол" } else { "Proto" }, 0.09),
                    (if ru { "Локальный" } else { "Local" }, 0.195),
                    (if ru { "Удалённый" } else { "Remote" }, 0.195),
                    (if ru { "Статус" } else { "State" }, 0.155),
                    (if ru { "Действие" } else { "Action" }, 0.125),
                ],
            );
            ui.add_space(4.0);
            if filtered.is_empty() {
                empty_state(
                    ui,
                    theme,
                    Icon::Search,
                    if ru { "Ничего не найдено" } else { "No matching sockets" },
                    "",
                );
                return;
            }
            for (idx, c) in filtered.iter().take(120).enumerate() {
                glass_list_row(ui, theme, idx, 48.0, |ui| {
                    let row_w = ui.available_width().max(200.0);
                    let w0 = row_w * 0.24;
                    let w1 = row_w * 0.09;
                    let w2 = row_w * 0.195;
                    let w3 = row_w * 0.195;
                    let w4 = row_w * 0.155;
                    let w5 = (row_w - w0 - w1 - w2 - w3 - w4).max(60.0);
                    let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 38.0), Sense::hover());
                    let x0 = row_rect.left();
                    let x1 = x0 + w0;
                    let x2 = x1 + w1;
                    let x3 = x2 + w2;
                    let x4 = x3 + w3;
                    let x5 = x4 + w4;
                    let y0 = row_rect.top();
                    let h = row_rect.height();

                    let col_rect = |l: f32, w: f32| {
                        egui::Rect::from_min_size(egui::pos2(l, y0), vec2((w - 8.0).max(24.0), h))
                    };

                    // Col 0: Process + PID
                    {
                        let r = col_rect(x0, w0);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::top_down(Align::LEFT)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        cui.add(
                            egui::Label::new(
                                RichText::new(&c.process_name)
                                    .font(fonts::semibold(12.0))
                                    .color(theme.text_primary()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(c.process_path.as_deref().unwrap_or(&c.process_name));
                        cui.label(
                            RichText::new(format!("PID {}", c.pid))
                                .font(fonts::mono(10.0))
                                .color(theme.text_muted()),
                        );
                    }

                    // Col 1: Protocol badge
                    {
                        let r = col_rect(x1, w1);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        let tone = if c.protocol.starts_with("TCP") {
                            BadgeTone::Info
                        } else {
                            BadgeTone::Neutral
                        };
                        glass_badge(&mut cui, theme, &c.protocol, tone);
                    }

                    // Col 2: Local endpoint
                    {
                        let r = col_rect(x2, w2);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        let local_ep = format!("{}:{}", c.local_address, c.local_port);
                        cui.add(
                            egui::Label::new(
                                RichText::new(&local_ep)
                                    .font(fonts::mono(11.0))
                                    .color(theme.text_secondary()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(local_ep);
                    }

                    // Col 3: Remote endpoint
                    {
                        let r = col_rect(x3, w3);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        let remote_ep = format!("{}:{}", c.remote_address, c.remote_port);
                        cui.add(
                            egui::Label::new(
                                RichText::new(&remote_ep)
                                    .font(fonts::mono(11.0))
                                    .color(theme.text_secondary()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(remote_ep);
                    }

                    // Col 4: State badge
                    {
                        let r = col_rect(x4, w4);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(r.intersect(ui.clip_rect()));
                        let tone = match c.state.as_str() {
                            "ESTABLISHED" => BadgeTone::Success,
                            "LISTEN" => BadgeTone::Warning,
                            _ => BadgeTone::Neutral,
                        };
                        glass_badge(&mut cui, theme, &c.state, tone);
                    }

                    // Col 5: Action
                    {
                        let r = egui::Rect::from_min_size(egui::pos2(x5, y0), vec2(w5, h));
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(r)
                                .layout(Layout::right_to_left(Align::Center)),
                        );
                        if let Some(ref p) = c.process_path {
                            if !p.is_empty()
                                && glass_button_enabled(
                                    &mut cui,
                                    theme,
                                    if ru { "Блок" } else { "Block" },
                                    Some(Icon::ShieldAlert),
                                    ButtonVariant::Danger,
                                    (is_elevated || self.dry_run) && !self.action_slot.in_flight,
                                )
                                .clicked()
                            {
                                let safe_name = sanitize_rule_name(&c.process_name);
                                self.pending_block = Some(PendingBlock {
                                    process_name: c.process_name.clone(),
                                    process_path: p.clone(),
                                    rule_name: format!("WiScripts_Block_{safe_name}"),
                                });
                            }
                        } else {
                            glass_badge(
                                &mut cui,
                                theme,
                                if ru { "Система" } else { "Sys" },
                                BadgeTone::Neutral,
                            );
                        }
                    }
                });
            }
            if filtered.len() > 120 {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if ru {
                        format!("Показаны первые 120 из {} соединений", filtered.len())
                    } else {
                        format!("Showing first 120 of {} sockets", filtered.len())
                    })
                    .font(fonts::regular(11.5))
                    .color(theme.text_muted()),
                );
            }
        });
    }

    fn render_rules(&mut self, ui: &mut Ui, theme: &GlassTheme, ru: bool, is_elevated: bool) {
        if self.rules_slot.in_flight && self.rules_slot.data.is_none() {
            loading_shimmer(ui, theme, 160.0, 8);
            return;
        }

        let Some(rules) = self.rules_slot.data.clone() else {
            empty_state(
                ui,
                theme,
                Icon::ShieldCheck,
                if ru { "Правила не загружены" } else { "No firewall rules loaded" },
                self.rules_slot.error.as_deref().unwrap_or(""),
            );
            return;
        };

        let q = self.search_query.trim().to_lowercase();
        let filtered: Vec<&FirewallRuleInfo> = rules
            .iter()
            .filter(|r| {
                !self.only_wiscripts_rules || r.name.to_lowercase().contains("wiscripts")
            })
            .filter(|r| {
                q.is_empty()
                    || r.name.to_lowercase().contains(&q)
                    || r.program.to_lowercase().contains(&q)
                    || r.direction.to_lowercase().contains(&q)
            })
            .collect();

        glass_card(ui, theme, CardOptions::base().with_padding(10.0, 10.0), |ui| {
            glass_table_header(
                ui,
                theme,
                &[
                    (if ru { "Правило" } else { "Rule Name" }, 0.34),
                    (if ru { "Направление" } else { "Dir" }, 0.12),
                    (if ru { "Действие" } else { "Action" }, 0.12),
                    (if ru { "Программа" } else { "Program" }, 0.28),
                    ("", 0.14),
                ],
            );
            ui.add_space(4.0);
            if filtered.is_empty() {
                empty_state(
                    ui,
                    theme,
                    Icon::Shield,
                    if ru { "Правила не найдены" } else { "No matching rules" },
                    "",
                );
                return;
            }
            for (idx, r) in filtered.iter().take(120).enumerate() {
                glass_list_row(ui, theme, idx, 38.0, |ui| {
                    let row_w = (ui.available_width() - 2.0).max(200.0);
                    let w0 = row_w * 0.34;
                    let w1 = row_w * 0.12;
                    let w2 = row_w * 0.12;
                    let w3 = row_w * 0.28;
                    let w4 = (row_w - w0 - w1 - w2 - w3).max(60.0);
                    let (row_rect, _) = ui.allocate_exact_size(vec2(row_w, 28.0), Sense::hover());
                    let x0 = row_rect.left();
                    let x1 = x0 + w0;
                    let x2 = x1 + w1;
                    let x3 = x2 + w2;
                    let x4 = x3 + w3;
                    let y0 = row_rect.top();
                    let h = row_rect.height();

                    let col_rect = |l: f32, w: f32| {
                        egui::Rect::from_min_size(egui::pos2(l, y0), vec2((w - 8.0).max(24.0), h))
                    };

                    {
                        let rect = col_rect(x0, w0);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(rect.intersect(ui.clip_rect()));
                        cui.add(
                            egui::Label::new(
                                RichText::new(&r.name)
                                    .font(fonts::semibold(12.0))
                                    .color(theme.text_primary()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(format!("{} ({})", r.name, r.profile));
                    }
                    {
                        let rect = col_rect(x1, w1);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        glass_badge(&mut cui, theme, &r.direction, BadgeTone::Neutral);
                    }
                    {
                        let rect = col_rect(x2, w2);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        let is_block = r.action.eq_ignore_ascii_case("Block");
                        glass_badge(
                            &mut cui,
                            theme,
                            &r.action,
                            if is_block {
                                BadgeTone::Danger
                            } else {
                                BadgeTone::Success
                            },
                        );
                    }
                    {
                        let rect = col_rect(x3, w3);
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        cui.set_clip_rect(rect.intersect(ui.clip_rect()));
                        cui.add(
                            egui::Label::new(
                                RichText::new(shorten_end(&r.program, 42))
                                    .font(fonts::mono(10.5))
                                    .color(theme.text_muted()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&r.program);
                    }
                    {
                        let rect = egui::Rect::from_min_size(egui::pos2(x4, y0), vec2(w4, h));
                        let mut cui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(Layout::right_to_left(Align::Center)),
                        );
                        if glass_button_enabled(
                            &mut cui,
                            theme,
                            if ru { "Удалить" } else { "Unblock" },
                            Some(Icon::Trash),
                            ButtonVariant::Ghost,
                            (is_elevated || self.dry_run) && !self.action_slot.in_flight,
                        )
                        .clicked()
                        {
                            self.pending_unblock = Some(r.name.clone());
                        }
                    }
                });
            }
        });
    }

    fn refresh_all(&mut self) {
        self.connections_slot.start(|| {
            get_active_network_connections_blocking().map_err(|e| e.to_string())
        });
        self.rules_slot
            .start(|| get_firewall_rules_blocking().map_err(|e| e.to_string()));
    }

    fn poll_slots(&mut self, ctx: &mut ViewContext<'_>) {
        let ru = ctx.is_ru();
        self.connections_slot.poll();
        self.rules_slot.poll();
        if self.action_slot.poll() {
            if let Some(res) = self.action_slot.data.take() {
                ctx.toast(
                    if ru { "Брандмауэр" } else { "Firewall" },
                    res.message,
                    if res.success {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
                self.rules_slot
                    .start(|| get_firewall_rules_blocking().map_err(|e| e.to_string()));
            } else if let Some(err) = self.action_slot.error.take() {
                ctx.toast(
                    if ru { "Ошибка брандмауэра" } else { "Firewall Error" },
                    err,
                    BadgeTone::Danger,
                );
            }
        }
    }

    fn any_in_flight(&self) -> bool {
        self.connections_slot.in_flight
            || self.rules_slot.in_flight
            || self.action_slot.in_flight
    }
}

fn sanitize_rule_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if cleaned.is_empty() {
        "Process".to_string()
    } else {
        cleaned.chars().take(48).collect()
    }
}

fn shorten_end(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let tail: String = s.chars().skip(s.chars().count() - keep).collect();
    format!("...{tail}")
}
