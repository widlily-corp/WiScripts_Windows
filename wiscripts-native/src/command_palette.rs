//! Floating Liquid Glass `Ctrl+K` command palette for instant navigation
//! across all 25 tabs and shell quick actions.

use egui::{
    pos2, vec2, Align, Color32, Context, CornerRadius, CursorIcon, Id, Key, Layout, Rect,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Vec2,
};

use crate::fonts;
use crate::glass::animate_hover;
use crate::i18n::{self, Lang};
use crate::icons::{self, Icon};
use crate::nav::{self, TabId};
use crate::theme::{lerp_color, GlassElevation, GlassTheme};
use crate::widgets::{glass_badge, glass_modal_frame, BadgeTone};

/// Shell action triggered by choosing a command palette entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    Navigate(TabId),
    ToggleTheme,
    ToggleLang,
    TogglePerfHud,
    CycleBackdrop,
    ToggleSidebar,
    RelaunchAdmin,
}

enum PaletteEntry {
    Tab {
        tab: TabId,
        label: String,
        subtitle: String,
        icon_name: &'static str,
        accent: Color32,
        admin_hint: bool,
    },
    Quick {
        action: PaletteAction,
        label: &'static str,
        subtitle: &'static str,
        icon: Icon,
        accent: Color32,
    },
}

/// Interactive state for the `Ctrl+K` command palette overlay.
#[derive(Clone, Debug, Default)]
pub struct CommandPalette {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    focus_input: bool,
    scroll_to_selected: bool,
}

impl CommandPalette {
    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.focus_input = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_input = false;
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open();
        }
    }

    /// Renders the palette when open (or animating out) and returns an optional action.
    pub fn show(
        &mut self,
        ctx: &Context,
        theme: &GlassTheme,
        lang: Lang,
        is_elevated: bool,
    ) -> Option<PaletteAction> {
        let mut chosen: Option<PaletteAction> = None;

        // Build filtered list of tabs + quick actions.
        let mut entries: Vec<PaletteEntry> = Vec::with_capacity(32);
        let q_lower = self.query.trim().to_lowercase();

        for item in nav::filter_items(&self.query, lang) {
            entries.push(PaletteEntry::Tab {
                tab: item.id,
                label: i18n::t(lang, item.label_key).to_owned(),
                subtitle: i18n::t(lang, item.subtitle_key).to_owned(),
                icon_name: item.icon_name,
                accent: Color32::from_rgb(item.accent_rgb[0], item.accent_rgb[1], item.accent_rgb[2]),
                admin_hint: item.requires_admin_hint,
            });
        }

        let is_ru = matches!(lang, Lang::Ru);
        let quick_actions: [(PaletteAction, &str, &str, Icon, Color32, &str); 6] = [
            (
                PaletteAction::ToggleTheme,
                if is_ru { "Переключить тему" } else { "Toggle Theme" },
                if is_ru { "Тёмное / светлое стекло" } else { "Dark / Light Liquid Glass" },
                if theme.mode.is_dark() { Icon::Sun } else { Icon::Moon },
                Color32::from_rgb(251, 191, 36),
                "theme dark light тема светлая темная",
            ),
            (
                PaletteAction::ToggleLang,
                if is_ru { "Сменить язык (RU / EN)" } else { "Switch Language (RU / EN)" },
                if is_ru { "Русский / English" } else { "Russian / English" },
                Icon::Globe,
                Color32::from_rgb(56, 189, 248),
                "language lang язык ru en",
            ),
            (
                PaletteAction::CycleBackdrop,
                if is_ru { "Сменить фон окна" } else { "Cycle Backdrop Mode" },
                if is_ru { "Mica / Mica Alt / Acrylic" } else { "Mica / Mica Alt / Acrylic" },
                Icon::Sparkles,
                Color32::from_rgb(167, 139, 250),
                "backdrop mica acrylic aurora фон стекло",
            ),
            (
                PaletteAction::TogglePerfHud,
                if is_ru { "Показать/скрыть Perf HUD" } else { "Toggle Perf HUD" },
                if is_ru { "FPS, кадр (мс), память процесса" } else { "FPS, frame time, process RAM" },
                Icon::Activity,
                Color32::from_rgb(52, 211, 153),
                "fps hud perf memory рам производительность",
            ),
            (
                PaletteAction::ToggleSidebar,
                if is_ru { "Свернуть/развернуть меню" } else { "Toggle Sidebar" },
                if is_ru { "Компактный режим иконок" } else { "Compact icon rail mode" },
                Icon::Layers,
                Color32::from_rgb(148, 163, 184),
                "sidebar collapse menu меню сайдбар",
            ),
            (
                PaletteAction::RelaunchAdmin,
                if is_ru { "Перезапустить от имени администратора" } else { "Relaunch as Administrator" },
                if is_elevated {
                    if is_ru { "Уже запущено с правами админа" } else { "Already elevated" }
                } else if is_ru {
                    "Запросить повышение UAC"
                } else {
                    "Request UAC elevation"
                },
                Icon::Lock,
                Color32::from_rgb(192, 132, 252),
                "admin uac elevate админ права",
            ),
        ];

        for (action, label, subtitle, icon, accent, kw) in quick_actions {
            if q_lower.is_empty()
                || label.to_lowercase().contains(&q_lower)
                || subtitle.to_lowercase().contains(&q_lower)
                || kw.contains(&q_lower)
            {
                if action == PaletteAction::RelaunchAdmin && is_elevated {
                    continue;
                }
                entries.push(PaletteEntry::Quick {
                    action,
                    label,
                    subtitle,
                    icon,
                    accent,
                });
            }
        }

        if entries.is_empty() {
            self.selected = 0;
        } else if self.selected >= entries.len() {
            self.selected = entries.len() - 1;
        }

        if self.open {
            ctx.input(|i| {
                if i.key_pressed(Key::ArrowDown) && !entries.is_empty() {
                    self.selected = (self.selected + 1) % entries.len();
                    self.scroll_to_selected = true;
                }
                if i.key_pressed(Key::ArrowUp) && !entries.is_empty() {
                    self.selected = (self.selected + entries.len() - 1) % entries.len();
                    self.scroll_to_selected = true;
                }
                if i.key_pressed(Key::Enter) {
                    if let Some(entry) = entries.get(self.selected) {
                        chosen = Some(entry_action(entry));
                    }
                }
            });
        }

        let modal_id = Id::new("liquid_command_palette");
        let outcome = glass_modal_frame(ctx, theme, modal_id, 560.0, self.open, |ui| {
            // Search input header
            ui.horizontal(|ui| {
                let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                icons::draw(ui.painter(), ic_r.shrink(3.0), Icon::Search, theme.accent_text());
                let input_id = modal_id.with("query_input");
                let edit = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .id(input_id)
                        .frame(false)
                        .desired_width(ui.available_width() - 62.0)
                        .font(fonts::regular(15.5))
                        .text_color(theme.text_primary())
                        .hint_text(
                            egui::RichText::new(i18n::native_str(lang, "native.command_palette"))
                                .color(theme.text_muted()),
                        ),
                );
                if self.focus_input {
                    edit.request_focus();
                    self.focus_input = false;
                }
                if edit.changed() {
                    self.selected = 0;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    glass_badge(ui, theme, "ESC", BadgeTone::Neutral);
                });
            });

            ui.add_space(6.0);
            let (div, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(div, CornerRadius::ZERO, theme.divider());
            ui.add_space(6.0);

            // Results list
            if entries.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(22.0);
                    ui.label(
                        egui::RichText::new(if is_ru {
                            "Ничего не найдено"
                        } else {
                            "No matching commands"
                        })
                        .font(fonts::semibold(13.5))
                        .color(theme.text_muted()),
                    );
                    ui.add_space(22.0);
                });
            } else {
                const ROW_H: f32 = 44.0;
                const ROW_GAP: f32 = 3.0;
                const VISIBLE_ROWS: f32 = 6.0;
                let max_scroll_h = VISIBLE_ROWS * ROW_H + (VISIBLE_ROWS - 1.0) * ROW_GAP;
                ScrollArea::vertical()
                    .id_salt("cmd_palette_scroll")
                    .max_height(max_scroll_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = ROW_GAP;
                        ui.set_width(ui.available_width());
                        for (idx, entry) in entries.iter().enumerate() {
                            let is_sel = idx == self.selected;
                            let w = ui.available_width();
                            let h = ROW_H;
                            let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                            let h_t = animate_hover(ui, modal_id.with(("cp_row", idx)), resp.hovered());
                            if resp.hovered() {
                                self.selected = idx;
                            }

                            let cr = CornerRadius::same(5);
                            let painter = ui.painter();
                            let (accent, title, subtitle, admin) = match entry {
                                PaletteEntry::Tab {
                                    label,
                                    subtitle,
                                    accent,
                                    admin_hint,
                                    ..
                                } => (*accent, label.as_str(), subtitle.as_str(), *admin_hint),
                                PaletteEntry::Quick {
                                    label,
                                    subtitle,
                                    accent,
                                    ..
                                } => (*accent, *label, *subtitle, false),
                            };

                            if is_sel || h_t > 0.01 {
                                let fill = if is_sel {
                                    theme.active_pill_fill()
                                } else {
                                    theme.hover_fill()
                                };
                                painter.rect_filled(rect, cr, fill);
                                if is_sel {
                                    painter.rect_stroke(
                                        rect,
                                        cr,
                                        Stroke::new(1.0, theme.outer_border(GlassElevation::Floating)),
                                        StrokeKind::Inside,
                                    );
                                }
                            }

                            let ic_bg = Rect::from_center_size(
                                pos2(rect.left() + 22.0, rect.center().y),
                                Vec2::splat(26.0),
                            );
                            painter.rect_filled(
                                ic_bg,
                                CornerRadius::same(4),
                                theme.well_fill(),
                            );
                            match entry {
                                PaletteEntry::Tab { icon_name, .. } => {
                                    icons::draw_by_name(
                                        painter,
                                        ic_bg.shrink(5.5),
                                        icon_name,
                                        if is_sel { theme.text_primary() } else { theme.text_secondary() },
                                    );
                                }
                                PaletteEntry::Quick { icon, .. } => {
                                    icons::draw(
                                        painter,
                                        ic_bg.shrink(5.5),
                                        *icon,
                                        if is_sel { theme.text_primary() } else { theme.text_secondary() },
                                    );
                                }
                            }

                            let text_x = rect.left() + 44.0;
                            let right_reserve = if admin { 44.0 } else { 28.0 };
                            let text_max_w = (rect.right() - right_reserve - text_x).max(60.0);
                            let paint_ell = |y_center: f32, text: &str, font: egui::FontId, color: Color32| {
                                let mut job = egui::text::LayoutJob::single_section(
                                    text.to_owned(),
                                    egui::text::TextFormat {
                                        font_id: font,
                                        color,
                                        ..Default::default()
                                    },
                                );
                                job.wrap = egui::text::TextWrapping {
                                    max_width: text_max_w,
                                    max_rows: 1,
                                    overflow_character: Some('…'),
                                    break_anywhere: false,
                                };
                                let g = painter.layout_job(job);
                                painter.galley(pos2(text_x, y_center - g.size().y * 0.5), g, color);
                            };
                            paint_ell(
                                rect.center().y - 7.5,
                                title,
                                fonts::semibold(13.0),
                                lerp_color(theme.text_secondary(), theme.text_primary(), if is_sel { 1.0 } else { 0.85 }),
                            );
                            paint_ell(
                                rect.center().y + 8.5,
                                subtitle,
                                fonts::regular(11.0),
                                theme.text_muted(),
                            );

                            if admin {
                                let lock_r = Rect::from_center_size(
                                    pos2(rect.right() - 28.0, rect.center().y),
                                    Vec2::splat(11.0),
                                );
                                icons::draw_stroke(painter, lock_r, Icon::Lock, theme.text_muted(), 1.6);
                            }
                            if is_sel {
                                let arrow_r = Rect::from_center_size(
                                    pos2(rect.right() - 14.0, rect.center().y),
                                    Vec2::splat(13.0),
                                );
                                icons::draw(painter, arrow_r, Icon::ChevronRight, theme.text_secondary());
                            }
                            let _ = accent;

                            if resp.clicked() {
                                chosen = Some(entry_action(entry));
                            }
                            if is_sel && self.scroll_to_selected {
                                resp.scroll_to_me(Some(Align::Center));
                                self.scroll_to_selected = false;
                            }
                        }
                    });
            }

            // Subtle hint footer cleanly separated from scroll viewport.
            ui.add_space(10.0);
            let (fdiv, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(fdiv, CornerRadius::ZERO, theme.divider());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(if is_ru {
                        "↑↓ выбор  |  Enter открыть  |  Esc закрыть"
                    } else {
                        "↑↓ navigate  |  Enter open  |  Esc close"
                    })
                    .font(fonts::mono(10.5))
                    .color(theme.text_muted()),
                );
            });
        });

        if let Some(out) = outcome {
            if out.dismissed {
                self.close();
            }
        }
        if chosen.is_some() {
            self.close();
        }
        chosen
    }
}

fn entry_action(entry: &PaletteEntry) -> PaletteAction {
    match entry {
        PaletteEntry::Tab { tab, .. } => PaletteAction::Navigate(*tab),
        PaletteEntry::Quick { action, .. } => *action,
    }
}
