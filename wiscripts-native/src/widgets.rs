//! Windows 11 Pure Mica (Fluent 2 / WinUI 3) reusable widget library.
//!
//! Includes both the new WinUI 3 primitives (`settings_card`, `settings_card_nav`,
//! `settings_expander`, `expander_row`, `fluent_info_bar`, `selector_bar`,
//! `unified_kpi_strip`, `segmented_storage_bar`, `dual_line_chart`,
//! `fluent_checkbox`, `page_title_bar`) and upgraded legacy widget APIs.

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, Id, Layout, Mesh, Pos2, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use crate::fonts;
use crate::glass::{animate_hover, paint_glass_surface, paint_status_dot};
use crate::icons::{self, Icon};
use crate::theme::{lerp_color, mul_alpha, with_alpha, GlassElevation, GlassTheme};

// ----------------------------------------------------------------------
// WinUI 3 Page Title Bar & SelectorBar
// ----------------------------------------------------------------------

/// Crisp `28px` SemiBold Windows 11 page header with optional subtitle and right-aligned actions.
pub fn page_title_bar(
    ui: &mut Ui,
    theme: &GlassTheme,
    title: &str,
    subtitle: Option<&str>,
    add_actions: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                egui::RichText::new(title)
                    .font(fonts::semibold(27.0))
                    .color(theme.text_primary()),
            );
            if let Some(sub) = subtitle {
                if !sub.is_empty() {
                    ui.label(
                        egui::RichText::new(sub)
                            .font(fonts::regular(12.5))
                            .color(theme.text_secondary()),
                    );
                }
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            add_actions(ui);
        });
    });
}

/// Authentic WinUI 3 horizontal underline `SelectorBar` sub-tab switcher.
/// Supports horizontal scrolling at narrow widths so 7+ sub-tabs never clip.
/// Returns `true` when the active index changes.
pub fn selector_bar(
    ui: &mut Ui,
    theme: &GlassTheme,
    id: &str,
    items: &[&str],
    selected: &mut usize,
) -> bool {
    if items.is_empty() {
        return false;
    }
    let bar_id = Id::new(("selector_bar", id));
    let mut changed = false;
    let h = 36.0;
    let total_w = ui.available_width();
    let gap = if items.len() >= 6 && total_w < 820.0 {
        14.0
    } else {
        22.0
    };

    // Measure total natural width to know whether scrolling is needed.
    let mut tab_widths = Vec::with_capacity(items.len());
    let mut sum_w = 0.0_f32;
    for (idx, &label) in items.iter().enumerate() {
        let is_active = idx == *selected;
        let font = if is_active {
            fonts::semibold(13.5)
        } else {
            fonts::regular(13.5)
        };
        let g = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
        let tw = g.size().x + 4.0;
        tab_widths.push((g, tw));
        sum_w += tw + if idx + 1 < items.len() { gap } else { 0.0 };
    }

    let draw_tabs = |ui: &mut Ui, bar_rect: Rect, tab_widths: Vec<(std::sync::Arc<egui::Galley>, f32)>, changed: &mut bool, selected: &mut usize| {
        ui.painter().line_segment(
            [
                pos2(bar_rect.left(), bar_rect.bottom() - 0.5),
                pos2(bar_rect.right().max(bar_rect.left() + total_w), bar_rect.bottom() - 0.5),
            ],
            Stroke::new(1.0, theme.divider()),
        );
        let mut cursor_x = bar_rect.left();
        let mut target_off = 0.0_f32;
        let mut target_w = 0.0_f32;
        for (idx, (galley, tab_w)) in tab_widths.into_iter().enumerate() {
            let tab_rect = Rect::from_min_size(pos2(cursor_x, bar_rect.top()), vec2(tab_w, h));
            let resp = ui
                .interact(tab_rect, bar_id.with(idx), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if resp.clicked() && *selected != idx {
                *selected = idx;
                *changed = true;
            }
            if idx == *selected {
                // Animate scroll-local offset so horizontal scrolling never jitters the underline.
                target_off = tab_rect.left() - bar_rect.left();
                target_w = tab_rect.width();
            }
            let fg = if idx == *selected || resp.hovered() {
                theme.text_primary()
            } else {
                theme.text_secondary()
            };
            ui.painter().galley(
                pos2(
                    tab_rect.left() + 2.0,
                    tab_rect.center().y - galley.size().y * 0.5 - 1.0,
                ),
                galley,
                fg,
            );
            cursor_x += tab_w + gap;
        }
        let anim_off = ui
            .ctx()
            .animate_value_with_time(bar_id.with("ux_off"), target_off, 0.18);
        let anim_w = ui
            .ctx()
            .animate_value_with_time(bar_id.with("uw"), target_w, 0.18);
        let underline = Rect::from_min_size(
            pos2(bar_rect.left() + anim_off, bar_rect.bottom() - 3.0),
            vec2(anim_w.max(12.0), 3.0),
        );
        ui.painter()
            .rect_filled(underline, CornerRadius::same(2), theme.accent);
    };

    if sum_w > total_w + 1.0 {
        egui::ScrollArea::horizontal()
            .id_salt(bar_id.with("hscroll"))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let (bar_rect, _) = ui.allocate_exact_size(vec2(sum_w.max(total_w), h), Sense::hover());
                draw_tabs(ui, bar_rect, tab_widths, &mut changed, selected);
            });
    } else {
        let (bar_rect, _) = ui.allocate_exact_size(vec2(total_w, h), Sense::hover());
        draw_tabs(ui, bar_rect, tab_widths, &mut changed, selected);
    }

    changed
}

// ----------------------------------------------------------------------
// WinUI 3 SettingsCard, SettingsCardNav & SettingsExpander
// ----------------------------------------------------------------------

/// Authentic WinUI 3 horizontal `SettingsCard` (`8px` radius, icon left, title +
/// description middle, arbitrary controls right-aligned).
pub fn settings_card<R>(
    ui: &mut Ui,
    theme: &GlassTheme,
    icon: Icon,
    title: &str,
    description: &str,
    add_right: impl FnOnce(&mut Ui) -> R,
) -> (Response, R) {
    let card_id = ui.id().with(("sc_rw", title));
    let cached_right_w = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(card_id))
        .unwrap_or(180.0);

    let bg_idx = ui.painter().add(Shape::Noop);
    let mut measured_right_w = 0.0_f32;
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 18,
            right: 18,
            top: 13,
            bottom: 13,
        })
        .show(ui, |ui| {
            ui.set_min_height(38.0);
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Reserve icon slot horizontally; draw icon vertically centered against FULL card rect afterwards!
                let (_ic_slot, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                ui.add_space(6.0);

                // Reserve actual previous-frame right-controls width so narrow windows never collide!
                let avail = ui.available_width();
                let safe_right = cached_right_w.clamp(40.0, (avail * 0.62).max(120.0));
                let text_max = (avail - safe_right - 14.0).clamp(110.0, (avail - 48.0).max(110.0));
                ui.allocate_ui_with_layout(
                    vec2(text_max, 0.0),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.set_max_width(text_max);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title)
                                    .font(fonts::semibold(14.0))
                                    .color(theme.text_primary()),
                            )
                            .wrap(),
                        );
                        if !description.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(description)
                                        .font(fonts::regular(12.0))
                                        .color(theme.text_secondary()),
                                )
                                .wrap(),
                            );
                        }
                    },
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let right_start_x = ui.cursor().max.x;
                    let out = add_right(ui);
                    let used = (right_start_x - ui.min_rect().left()).max(0.0);
                    let min_used = (ui.min_rect().width()).max(used);
                    measured_right_w = min_used;
                    out
                })
                .inner
            })
            .inner
        });

    if measured_right_w > 1.0 && (measured_right_w - cached_right_w).abs() > 2.0 {
        ui.ctx().data_mut(|d| d.insert_temp(card_id, measured_right_w));
    }

    let rect = inner.response.rect;
    let shapes = card_surface_shapes(rect, theme, 8, 0.0, false);
    ui.painter().set(bg_idx, Shape::Vec(shapes));

    // Vertically center the icon against the FULL card rect (not the top title line).
    let ic_rect = Rect::from_center_size(pos2(rect.left() + 28.0, rect.center().y), Vec2::splat(19.0));
    icons::draw(ui.painter(), ic_rect, icon, theme.text_primary());
    (inner.response, inner.inner)
}

/// Clickable WinUI 3 navigation `SettingsCard` with right value/subtitle and `›` chevron.
pub fn settings_card_nav(
    ui: &mut Ui,
    theme: &GlassTheme,
    icon: Icon,
    title: &str,
    description: &str,
    right_value: &str,
    right_sub: &str,
) -> Response {
    let w = ui.available_width();
    let h = if description.is_empty() { 54.0 } else { 64.0 };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let h_t = animate_hover(ui, resp.id.with("scn"), resp.hovered());
        let shapes = card_surface_shapes(rect, theme, 8, h_t, false);
        ui.painter().add(Shape::Vec(shapes));

        let painter = ui.painter();
        let ic_r = Rect::from_center_size(pos2(rect.left() + 28.0, rect.center().y), Vec2::splat(19.0));
        icons::draw(painter, ic_r, icon, theme.text_primary());

        let text_x = rect.left() + 52.0;
        let max_right_reserve = rect.width() * 0.42;
        let right_reserve = if right_value.is_empty() {
            42.0
        } else {
            let rv_w = painter
                .layout_no_wrap(right_value.to_owned(), fonts::mono(13.0), Color32::PLACEHOLDER)
                .size()
                .x;
            let rs_w = if right_sub.is_empty() {
                0.0
            } else {
                painter
                    .layout_no_wrap(right_sub.to_owned(), fonts::regular(11.5), Color32::PLACEHOLDER)
                    .size()
                    .x
            };
            (rv_w.max(rs_w) + 56.0).min(max_right_reserve)
        };
        let text_max_w = (rect.right() - right_reserve - text_x).max(60.0);

        let paint_ellipsized = |y_center: f32, text: &str, font: egui::FontId, color: Color32| {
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

        if description.is_empty() {
            paint_ellipsized(rect.center().y, title, fonts::semibold(14.0), theme.text_primary());
        } else {
            paint_ellipsized(rect.center().y - 8.5, title, fonts::semibold(14.0), theme.text_primary());
            paint_ellipsized(rect.center().y + 9.5, description, fonts::regular(12.0), theme.text_secondary());
        }

        // Right chevron
        let chev_r = Rect::from_center_size(
            pos2(rect.right() - 22.0, rect.center().y),
            Vec2::splat(14.0),
        );
        icons::draw(painter, chev_r, Icon::ChevronRight, theme.text_secondary());

        if !right_value.is_empty() {
            let rx = rect.right() - 40.0;
            let right_max_w = (max_right_reserve - 48.0).max(40.0);
            let paint_right_ell = |y_center: f32, text: &str, font: egui::FontId, color: Color32| {
                let mut job = egui::text::LayoutJob::single_section(
                    text.to_owned(),
                    egui::text::TextFormat {
                        font_id: font,
                        color,
                        ..Default::default()
                    },
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: right_max_w,
                    max_rows: 1,
                    overflow_character: Some('…'),
                    break_anywhere: false,
                };
                let g = painter.layout_job(job);
                painter.galley(pos2(rx - g.size().x, y_center - g.size().y * 0.5), g, color);
            };
            if right_sub.is_empty() {
                paint_right_ell(rect.center().y, right_value, fonts::mono(13.0), theme.text_primary());
            } else {
                paint_right_ell(rect.center().y - 7.5, right_value, fonts::mono(12.5), theme.text_primary());
                paint_right_ell(rect.center().y + 8.5, right_sub, fonts::regular(11.5), theme.text_secondary());
            }
        }
    }

    resp
}

/// Collapsible WinUI 3 `SettingsExpander` housing stacked inner hairline rows (`expander_row`).
pub fn settings_expander(
    ui: &mut Ui,
    theme: &GlassTheme,
    id: &str,
    icon: Icon,
    title: &str,
    description: &str,
    default_open: bool,
    add_rows: impl FnOnce(&mut Ui),
) {
    let mem_id = Id::new(("settings_expander", id));
    let mut open = ui
        .ctx()
        .data_mut(|d| *d.get_persisted_mut_or(mem_id, default_open));

    let bg_idx = ui.painter().add(Shape::Noop);
    let inner = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        let head_h = 66.0;
        let (head_rect, head_resp) = ui.allocate_exact_size(vec2(w, head_h), Sense::click());
        let head_resp = head_resp.on_hover_cursor(CursorIcon::PointingHand);
        if head_resp.clicked() {
            open = !open;
            ui.ctx().data_mut(|d| d.insert_persisted(mem_id, open));
        }

        let painter = ui.painter();
        if head_resp.hovered() {
            let h_cr = if open {
                CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }
            } else {
                CornerRadius::same(8)
            };
            painter.rect_filled(head_rect, h_cr, theme.hover_fill());
        }

        let ic_r = Rect::from_center_size(
            pos2(head_rect.left() + 29.0, head_rect.center().y),
            Vec2::splat(19.0),
        );
        icons::draw(painter, ic_r, icon, theme.text_primary());
        let exp_text_x = head_rect.left() + 54.0;
        let exp_max_w = (head_rect.right() - 44.0 - exp_text_x).max(60.0);
        let paint_exp_text = |y_center: f32, text: &str, font: egui::FontId, color: Color32| {
            let mut job = egui::text::LayoutJob::single_section(
                text.to_owned(),
                egui::text::TextFormat {
                    font_id: font,
                    color,
                    ..Default::default()
                },
            );
            job.wrap = egui::text::TextWrapping {
                max_width: exp_max_w,
                max_rows: 1,
                overflow_character: Some('…'),
                break_anywhere: false,
            };
            let g = painter.layout_job(job);
            painter.galley(pos2(exp_text_x, y_center - g.size().y * 0.5), g, color);
        };
        paint_exp_text(head_rect.center().y - 8.5, title, fonts::semibold(14.0), theme.text_primary());
        paint_exp_text(head_rect.center().y + 9.5, description, fonts::regular(12.0), theme.text_secondary());

        let chev_icon = if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        icons::draw(
            painter,
            Rect::from_center_size(pos2(head_rect.right() - 24.0, head_rect.center().y), Vec2::splat(13.5)),
            chev_icon,
            theme.text_secondary(),
        );

        if open {
            ui.painter().line_segment(
                [
                    pos2(head_rect.left() + 1.0, head_rect.bottom()),
                    pos2(head_rect.right() - 1.0, head_rect.bottom()),
                ],
                Stroke::new(1.0, theme.divider()),
            );
            let sub_bg = ui.painter().add(Shape::Noop);
            let body = ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                add_rows(ui);
            });
            let br = body.response.rect;
            ui.painter().set(
                sub_bg,
                Shape::rect_filled(
                    br.shrink2(vec2(1.0, 0.0)),
                    CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 },
                    theme.sub_card_fill(),
                ),
            );
        }
    });

    let rect = inner.response.rect;
    let shapes = card_surface_shapes(rect, theme, 8, 0.0, false);
    ui.painter().set(bg_idx, Shape::Vec(shapes));
}

/// Inner horizontal row placed inside [`settings_expander`].
pub fn expander_row<R>(
    ui: &mut Ui,
    theme: &GlassTheme,
    title: &str,
    description: &str,
    add_right: impl FnOnce(&mut Ui) -> R,
) -> R {
    let row_id = ui.id().with(("exp_rw", title));
    let cached_right_w = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(row_id))
        .unwrap_or(180.0);
    let mut measured_right_w = 0.0_f32;
    let w = ui.available_width();
    let res = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 54,
            right: 20,
            top: 10,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.set_min_height(34.0);
            ui.set_width((w - 74.0).max(160.0));
            ui.horizontal(|ui| {
                let avail = ui.available_width();
                let safe_right = cached_right_w.clamp(40.0, (avail * 0.56).max(120.0));
                let text_w = (avail - safe_right - 14.0).clamp(110.0, (avail - 40.0).max(110.0));
                ui.allocate_ui_with_layout(
                    vec2(text_w, 0.0),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.set_max_width(text_w);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title)
                                    .font(fonts::regular(13.5))
                                    .color(theme.text_primary()),
                            )
                            .wrap(),
                        );
                        if !description.is_empty() {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(description)
                                        .font(fonts::regular(11.5))
                                        .color(theme.text_secondary()),
                                )
                                .wrap(),
                            );
                        }
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let out = add_right(ui);
                    measured_right_w = ui.min_rect().width();
                    out
                })
                .inner
            })
            .inner
        });

    if measured_right_w > 1.0 && (measured_right_w - cached_right_w).abs() > 2.0 {
        ui.ctx().data_mut(|d| d.insert_temp(row_id, measured_right_w));
    }

    let r = res.response.rect;
    ui.painter().line_segment(
        [pos2(r.left() + 1.0, r.bottom()), pos2(r.right() - 1.0, r.bottom())],
        Stroke::new(1.0, theme.divider()),
    );
    res.inner
}

// ----------------------------------------------------------------------
// WinUI 3 InfoBar (compact, content-wrapped, never stretches vertically)
// ----------------------------------------------------------------------

/// Authentic WinUI 3 `InfoBar` strip with crisp icon, bold title, wrapped message,
/// and optional right-aligned button. Returns `true` when the action button is clicked.
pub fn fluent_info_bar(
    ui: &mut Ui,
    theme: &GlassTheme,
    tone: BadgeTone,
    title: &str,
    message: &str,
    action_label: Option<&str>,
) -> bool {
    let mut clicked = false;
    let (bg, border, badge_color) = match tone {
        BadgeTone::Warning => theme.info_bar_warning(),
        BadgeTone::Danger => theme.info_bar_danger(),
        BadgeTone::Success => theme.info_bar_success(),
        _ => theme.info_bar_info(),
    };

    let bg_idx = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 14,
            right: 14,
            top: 10,
            bottom: 10,
        })
        .show(ui, |ui| {
            let total_w = ui.available_width();
            ui.set_min_width(total_w);
            ui.set_width(total_w);
            let btn_w = if let Some(lbl) = action_label {
                let g = ui
                    .painter()
                    .layout_no_wrap(lbl.to_owned(), fonts::regular(13.0), Color32::PLACEHOLDER);
                (g.size().x + 30.0).max(52.0)
            } else {
                0.0
            };
            let icon_reserve = 28.0;
            let gap_reserve = if action_label.is_some() { 18.0 } else { 0.0 };
            let text_w = (total_w - icon_reserve - btn_w - gap_reserve).max(80.0);

            ui.horizontal(|ui| {
                // Crisp 18px circular info/status icon badge.
                let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                ui.painter().circle_filled(ic_r.center(), 9.0, badge_color);
                let glyph = match tone {
                    BadgeTone::Success => Icon::Check,
                    BadgeTone::Warning | BadgeTone::Danger => Icon::AlertTriangle,
                    _ => Icon::Info,
                };
                let glyph_fg = if theme.is_dark_visual() {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                };
                icons::draw_stroke(ui.painter(), ic_r.shrink(4.0), glyph, glyph_fg, 2.2);
                ui.add_space(6.0);

                ui.allocate_ui_with_layout(
                    vec2(text_w, 0.0),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.set_max_width(text_w);
                        let mut job = egui::text::LayoutJob::default();
                        job.append(
                            title,
                            0.0,
                            egui::text::TextFormat {
                                font_id: fonts::semibold(12.8),
                                color: theme.text_primary(),
                                ..Default::default()
                            },
                        );
                        if !message.is_empty() {
                            job.append(
                                "  ",
                                0.0,
                                egui::text::TextFormat {
                                    font_id: fonts::regular(12.5),
                                    color: theme.text_secondary(),
                                    ..Default::default()
                                },
                            );
                            job.append(
                                message,
                                0.0,
                                egui::text::TextFormat {
                                    font_id: fonts::regular(12.5),
                                    color: theme.text_secondary(),
                                    ..Default::default()
                                },
                            );
                        }
                        job.wrap.max_width = text_w;
                        ui.add(egui::Label::new(job).wrap());
                    },
                );

                if let Some(lbl) = action_label {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glass_button(ui, theme, lbl, None, ButtonVariant::Secondary).clicked() {
                            clicked = true;
                        }
                    });
                }
            });
        });

    let rect = inner.response.rect;
    ui.painter().set(
        bg_idx,
        Shape::Vec(vec![
            Shape::rect_filled(rect, CornerRadius::same(6), bg),
            Shape::rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, border), StrokeKind::Inside),
        ]),
    );
    clicked
}

// ----------------------------------------------------------------------
// WinUI 3 Unified KPI Strip, Storage Sense Bar & Dual-Axis Chart
// ----------------------------------------------------------------------

/// One cell inside [`unified_kpi_strip`].
#[derive(Clone, Copy, Debug)]
pub struct KpiCell<'a> {
    pub label: &'a str,
    pub top_right: &'a str,
    pub value: &'a str,
    pub unit: &'a str,
    pub sub: &'a str,
    pub progress: Option<f32>,
    pub accent: bool,
}

/// ONE crisp `8px` Pure Mica card divided into equal columns by `1px` internal hairlines.
pub fn unified_kpi_strip(ui: &mut Ui, theme: &GlassTheme, cells: &[KpiCell<'_>]) {
    if cells.is_empty() {
        return;
    }
    let total_w = ui.available_width();
    let h = 112.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    ui.painter()
        .add(Shape::Vec(card_surface_shapes(rect, theme, 8, 0.0, false)));

    let cell_w = rect.width() / cells.len() as f32;
    let painter = ui.painter();

    for (i, cell) in cells.iter().enumerate() {
        let cr = Rect::from_min_size(pos2(rect.left() + i as f32 * cell_w, rect.top()), vec2(cell_w, h));
        if i > 0 {
            painter.line_segment(
                [pos2(cr.left(), cr.top() + 14.0), pos2(cr.left(), cr.bottom() - 14.0)],
                Stroke::new(1.0, theme.divider()),
            );
        }

        let lx = cr.left() + 18.0;
        let rx = cr.right() - 18.0;
        let inner_w = (rx - lx).max(32.0);
        let paint_cell_ell = |pos_x: f32, center_y: f32, max_w: f32, text: &str, font: egui::FontId, color: Color32, right_align: bool| {
            let mut job = egui::text::LayoutJob::single_section(
                text.to_owned(),
                egui::text::TextFormat {
                    font_id: font,
                    color,
                    ..Default::default()
                },
            );
            job.wrap = egui::text::TextWrapping {
                max_width: max_w.max(12.0),
                max_rows: 1,
                overflow_character: Some('…'),
                break_anywhere: false,
            };
            let g = painter.layout_job(job);
            let x = if right_align { pos_x - g.size().x } else { pos_x };
            painter.galley(pos2(x, center_y - g.size().y * 0.5), g, color);
        };

        // Measure top_right badge first so left label never collides at 980x640!
        let top_right_w = if cell.top_right.is_empty() {
            0.0
        } else {
            let raw_w = painter
                .layout_no_wrap(cell.top_right.to_owned(), fonts::mono(11.0), theme.text_muted())
                .size()
                .x;
            let capped = raw_w.min(inner_w * 0.44);
            paint_cell_ell(rx, cr.top() + 20.0, capped, cell.top_right, fonts::mono(11.0), theme.text_muted(), true);
            capped + 8.0
        };
        paint_cell_ell(
            lx,
            cr.top() + 20.0,
            (inner_w - top_right_w).max(24.0),
            cell.label,
            fonts::regular(12.0),
            theme.text_secondary(),
            false,
        );

        let val_g = painter.layout_no_wrap(
            cell.value.to_owned(),
            fonts::semibold(30.0),
            theme.text_primary(),
        );
        let val_pos = pos2(lx, cr.top() + 36.0);
        let unit_x = val_pos.x + val_g.size().x + 4.0;
        let unit_y = val_pos.y + val_g.size().y - 13.0;
        painter.galley(val_pos, val_g, theme.text_primary());
        if !cell.unit.is_empty() && unit_x < rx - 8.0 {
            paint_cell_ell(
                unit_x,
                unit_y,
                (rx - unit_x).max(16.0),
                cell.unit,
                fonts::regular(13.5),
                theme.text_muted(),
                false,
            );
        }

        if !cell.sub.is_empty() {
            paint_cell_ell(
                lx,
                cr.top() + 80.0,
                inner_w,
                cell.sub,
                fonts::regular(11.5),
                theme.text_muted(),
                false,
            );
        }

        if let Some(frac) = cell.progress {
            let f = finite_clamp01(frac);
            let bar_r = Rect::from_min_max(pos2(lx, cr.bottom() - 16.0), pos2(rx, cr.bottom() - 13.0));
            painter.rect_filled(bar_r, CornerRadius::same(2), theme.track_bg());
            if f > 0.005 {
                let fill_color = if cell.accent {
                    theme.accent
                } else {
                    theme.text_secondary()
                };
                let fw = (bar_r.width() * f).max(3.0);
                painter.rect_filled(
                    Rect::from_min_size(bar_r.min, vec2(fw, bar_r.height())),
                    CornerRadius::same(2),
                    fill_color,
                );
            }
        }
    }
}

/// One segment inside [`segmented_storage_bar`].
#[derive(Clone, Copy, Debug)]
pub struct StorageSegment<'a> {
    pub label: &'a str,
    pub value_text: &'a str,
    pub amount: f32,
    pub color: Color32,
}

/// Authentic Windows 11 Storage Sense horizontal segmented bar + legend grid.
pub fn segmented_storage_bar(
    ui: &mut Ui,
    theme: &GlassTheme,
    segments: &[StorageSegment<'_>],
    total: f32,
) {
    if segments.is_empty() {
        return;
    }
    let w = ui.available_width();
    let safe_sum: f32 = segments
        .iter()
        .map(|s| finite_pos(s.amount))
        .sum::<f32>()
        .max(1.0);
    let denom = finite_pos(total).max(safe_sum);
    let (bar_rect, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
    if ui.is_rect_visible(bar_rect) {
        let painter = ui.painter();
        painter.rect_filled(bar_rect, CornerRadius::same(7), theme.track_bg());
        let visible_indices: Vec<usize> = segments
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (finite_pos(s.amount) > 0.0).then_some(i))
            .collect();
        let first_vis = visible_indices.first().copied();
        let last_vis = visible_indices.last().copied();
        let gap = 2.0;
        let mut x = bar_rect.left();
        for &i in &visible_indices {
            let seg = &segments[i];
            let frac = finite_clamp01(finite_pos(seg.amount) / denom);
            let seg_w = if Some(i) == last_vis {
                (bar_rect.right() - x).max(0.0)
            } else {
                (bar_rect.width() * frac - gap)
                    .max(3.0)
                    .min((bar_rect.right() - x).max(0.0))
            };
            if seg_w > 0.5 {
                let r = Rect::from_min_size(pos2(x, bar_rect.top()), vec2(seg_w, bar_rect.height()));
                let cr = CornerRadius {
                    nw: if Some(i) == first_vis { 7 } else { 0 },
                    sw: if Some(i) == first_vis { 7 } else { 0 },
                    ne: if Some(i) == last_vis { 7 } else { 0 },
                    se: if Some(i) == last_vis { 7 } else { 0 },
                };
                painter.rect_filled(r, cr, seg.color);
                x += seg_w + gap;
            }
        }
    }

    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 24.0;
        for seg in segments {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (dot_slot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                let dot_idx = ui.painter().add(Shape::Noop);
                let text_resp = ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(
                        egui::RichText::new(seg.label)
                            .font(fonts::regular(11.5))
                            .color(theme.text_secondary()),
                    );
                    ui.label(
                        egui::RichText::new(seg.value_text)
                            .font(fonts::mono(12.0))
                            .color(theme.text_primary()),
                    );
                });
                let centered_dot = Rect::from_center_size(
                    pos2(dot_slot.center().x, text_resp.response.rect.center().y),
                    Vec2::splat(10.0),
                );
                ui.painter().set(
                    dot_idx,
                    Shape::rect_filled(centered_dot, CornerRadius::same(3), seg.color),
                );
            });
        }
    });
}

/// Crisp dual-line telemetry chart with **TWO independent Y-axes** (left + right),
/// horizontal hairline grid, clean legend, and zero neon blur/fill slop.
#[allow(clippy::too_many_arguments)]
pub fn dual_line_chart(
    ui: &mut Ui,
    theme: &GlassTheme,
    left_series: &[f32],
    left_label: &str,
    left_unit: &str,
    left_max: f32,
    left_color: Color32,
    right_series: &[f32],
    right_label: &str,
    right_unit: &str,
    right_max: f32,
    right_color: Color32,
    height: f32,
    time_span_label: &str,
) {
    // Legend header
    ui.horizontal(|ui| {
        let (sw1, _) = ui.allocate_exact_size(vec2(14.0, 12.0), Sense::hover());
        ui.painter().line_segment(
            [pos2(sw1.left(), sw1.center().y), pos2(sw1.right(), sw1.center().y)],
            Stroke::new(2.0, left_color),
        );
        ui.label(
            egui::RichText::new(format!("{} ({})", left_label, left_unit))
                .font(fonts::regular(12.0))
                .color(theme.text_primary()),
        );
        ui.add_space(12.0);
        let (sw2, _) = ui.allocate_exact_size(vec2(14.0, 12.0), Sense::hover());
        ui.painter().line_segment(
            [pos2(sw2.left(), sw2.center().y), pos2(sw2.right(), sw2.center().y)],
            Stroke::new(2.0, right_color),
        );
        ui.label(
            egui::RichText::new(format!("{} ({})", right_label, right_unit))
                .font(fonts::regular(12.0))
                .color(theme.text_secondary()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                egui::RichText::new(time_span_label)
                    .font(fonts::mono(11.0))
                    .color(theme.text_muted()),
            );
        });
    });
    ui.add_space(6.0);

    let total_w = ui.available_width().max(180.0);
    let h = height.max(100.0);
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let left_gutter = 46.0;
    let right_gutter = 54.0;
    let plot = Rect::from_min_max(
        pos2(rect.left() + left_gutter, rect.top() + 8.0),
        pos2(rect.right() - right_gutter, rect.bottom() - 8.0),
    );
    if plot.width() < 20.0 || plot.height() < 20.0 {
        return;
    }

    let l_max = finite_pos(left_max).max(1.0);
    let r_max = finite_pos(right_max).max(0.1);
    let painter = ui.painter();

    // 4 horizontal gridlines + independent Left & Right Y-axis ticks.
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let y = plot.bottom() - plot.height() * t;
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(1.0, theme.divider()),
        );
        let lv = l_max * t;
        let l_txt = if l_max >= 10.0 {
            format!("{:.0}{}", lv, left_unit)
        } else {
            format!("{:.1}{}", lv, left_unit)
        };
        painter.text(
            pos2(plot.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            l_txt,
            fonts::mono(10.5),
            theme.text_muted(),
        );
        let rv = r_max * t;
        let r_txt = if r_max >= 10.0 {
            format!("{:.0}{}", rv, right_unit)
        } else {
            format!("{:.2}{}", rv, right_unit)
        };
        painter.text(
            pos2(plot.right() + 8.0, y),
            Align2::LEFT_CENTER,
            r_txt,
            fonts::mono(10.5),
            theme.text_muted(),
        );
    }

    let draw_series = |series: &[f32], max_v: f32, color: Color32, width: f32| {
        if series.len() < 2 {
            return;
        }
        let denom = (series.len() - 1) as f32;
        let pts: Vec<Pos2> = series
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let norm = finite_clamp01(finite_or_zero(v) / max_v);
                pos2(
                    plot.left() + plot.width() * (i as f32 / denom),
                    plot.bottom() - plot.height() * norm,
                )
            })
            .collect();
        painter.add(Shape::line(pts.clone(), Stroke::new(width, color)));
        if let Some(&last) = pts.last() {
            painter.circle_filled(last, 2.8, color);
        }
    };

    draw_series(right_series, r_max, right_color, 1.4);
    draw_series(left_series, l_max, left_color, 1.75);
}

// ----------------------------------------------------------------------
// WinUI 3 Checkbox
// ----------------------------------------------------------------------

/// Crisp `18x18` rounded `4px` Windows 11 checkbox with accent fill and checkmark.
pub fn fluent_checkbox(ui: &mut Ui, theme: &GlassTheme, checked: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let box_r = rect.shrink(1.0);
        let cr = CornerRadius::same(4);
        let painter = ui.painter();
        if *checked {
            painter.rect_filled(box_r, cr, theme.accent);
            let fg = theme.text_on_accent();
            icons::draw_stroke(painter, box_r.shrink(2.5), Icon::Check, fg, 2.2);
        } else {
            let fill = if resp.hovered() {
                theme.hover_fill()
            } else {
                Color32::TRANSPARENT
            };
            let stroke_c = lerp_color(theme.text_muted(), theme.text_primary(), if resp.hovered() { 0.5 } else { 0.0 });
            painter.rect_filled(box_r, cr, fill);
            painter.rect_stroke(box_r, cr, Stroke::new(1.5, stroke_c), StrokeKind::Inside);
        }
    }

    resp
}

// ----------------------------------------------------------------------
// Legacy & Shared Cards / Buttons (Upgraded to Pure Mica Fluent 2)
// ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct CardOptions {
    pub elevation: GlassElevation,
    pub padding: Vec2,
    pub radius: u8,
    pub accent_tint: f32,
    pub accent_override: Option<Color32>,
    pub shadow: bool,
    pub reactive_sheen: bool,
    pub interactive: bool,
}

impl Default for CardOptions {
    fn default() -> Self {
        Self {
            elevation: GlassElevation::Elevated,
            padding: vec2(18.0, 16.0),
            radius: 8,
            accent_tint: 0.0,
            accent_override: None,
            shadow: false,
            reactive_sheen: false,
            interactive: false,
        }
    }
}

impl CardOptions {
    pub fn base() -> Self {
        Self {
            elevation: GlassElevation::Base,
            radius: 8,
            padding: vec2(16.0, 14.0),
            ..Default::default()
        }
    }

    pub fn elevated() -> Self {
        Self::default()
    }

    pub fn floating() -> Self {
        Self {
            elevation: GlassElevation::Floating,
            radius: 8,
            shadow: true,
            ..Default::default()
        }
    }

    pub fn modal() -> Self {
        Self {
            elevation: GlassElevation::Modal,
            padding: vec2(22.0, 20.0),
            radius: 8,
            shadow: true,
            ..Default::default()
        }
    }

    pub fn with_accent(self, _color: Color32, _tint: f32) -> Self {
        self
    }

    pub fn with_padding(mut self, x: f32, y: f32) -> Self {
        self.padding = vec2(x, y);
        self
    }
}

pub fn glass_card<R>(
    ui: &mut Ui,
    theme: &GlassTheme,
    opts: CardOptions,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let outer_id = ui.id().with(("mica_card", ui.next_auto_id()));
    let bg_idx = ui.painter().add(Shape::Noop);

    let frame = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: opts.padding.x.round() as i8,
            right: opts.padding.x.round() as i8,
            top: opts.padding.y.round() as i8,
            bottom: opts.padding.y.round() as i8,
        })
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE);

    let inner = frame.show(ui, add_contents);
    let rect = inner.response.rect;
    let hovered = opts.interactive && ui.rect_contains_pointer(rect);
    let h_t = if opts.interactive {
        animate_hover(ui, outer_id, hovered)
    } else {
        0.0
    };

    let shapes = card_surface_shapes(rect, theme, opts.radius, h_t, opts.shadow);
    ui.painter().set(bg_idx, Shape::Vec(shapes));
    inner
}

pub fn glass_card_simple<R>(
    ui: &mut Ui,
    theme: &GlassTheme,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    glass_card(ui, theme, CardOptions::elevated(), add_contents)
}

fn card_surface_shapes(
    rect: Rect,
    theme: &GlassTheme,
    radius: u8,
    hover: f32,
    shadow: bool,
) -> Vec<Shape> {
    let mut out = Vec::with_capacity(6);
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return out;
    }
    let cr = CornerRadius::same(radius);
    let elev = if shadow {
        GlassElevation::Modal
    } else {
        GlassElevation::Elevated
    };
    if shadow {
        let sc = theme.shadow_color(elev);
        if sc.a() > 0 {
            out.push(Shape::rect_filled(
                rect.expand(2.0).translate(vec2(0.0, 6.0)),
                CornerRadius::same(radius.saturating_add(2)),
                mul_alpha(sc, 0.52),
            ));
            out.push(Shape::rect_filled(
                rect.expand(8.0).translate(vec2(0.0, 16.0)),
                CornerRadius::same(radius.saturating_add(8)),
                mul_alpha(sc, 0.25),
            ));
        }
    }

    let mut fill = theme.glass_fill(elev, 0.0);
    if hover > 0.01 {
        let target = theme.card_hover_fill(fill.a());
        fill = lerp_color(fill, target, hover);
    }
    out.push(Shape::rect_filled(rect, cr, fill));
    out.push(Shape::rect_stroke(
        rect,
        cr,
        Stroke::new(1.0, theme.outer_border(elev)),
        StrokeKind::Inside,
    ));

    let pad = (radius as f32).min(rect.width() * 0.25);
    if rect.width() > pad * 2.0 + 4.0 {
        if theme.is_dark_visual() {
            let y = rect.top() + 0.5;
            out.push(Shape::line_segment(
                [pos2(rect.left() + pad, y), pos2(rect.right() - pad, y)],
                Stroke::new(1.0, theme.rim_top_left(elev)),
            ));
        } else {
            let y = rect.bottom() - 0.5;
            out.push(Shape::line_segment(
                [pos2(rect.left() + pad, y), pos2(rect.right() - pad, y)],
                Stroke::new(1.0, theme.rim_bottom_right(elev)),
            ));
        }
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Danger,
    Ghost,
}

pub fn glass_button(
    ui: &mut Ui,
    theme: &GlassTheme,
    label: &str,
    icon: Option<Icon>,
    variant: ButtonVariant,
) -> Response {
    glass_button_enabled(ui, theme, label, icon, variant, true)
}

/// Fluent 2 `4px`-radius button (`#60CDFF`/`#0067C0` accent Primary, subtle smoked Secondary).
pub fn glass_button_enabled(
    ui: &mut Ui,
    theme: &GlassTheme,
    label: &str,
    icon: Option<Icon>,
    variant: ButtonVariant,
    enabled: bool,
) -> Response {
    let font = if matches!(variant, ButtonVariant::Primary) {
        fonts::semibold(13.0)
    } else {
        fonts::regular(13.0)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let icon_w = if icon.is_some() { 20.0 } else { 0.0 };
    let pad_x = if matches!(variant, ButtonVariant::Ghost) {
        10.0
    } else {
        14.0
    };
    let desired = vec2((galley.size().x + icon_w + pad_x * 2.0).max(52.0), 32.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(desired, sense);
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };

    if ui.is_rect_visible(rect) {
        let h_t = animate_hover(ui, resp.id.with("fb"), enabled && resp.hovered());
        let pressed = enabled && resp.is_pointer_button_down_on();
        let cr = CornerRadius::same(4);
        let painter = ui.painter();

        let fg = match variant {
            ButtonVariant::Primary => {
                let base = if pressed {
                    lerp_color(theme.accent, Color32::BLACK, 0.14)
                } else {
                    lerp_color(theme.accent, Color32::WHITE, h_t * 0.10)
                };
                let fill = if enabled {
                    base
                } else {
                    theme.disabled_primary_fill()
                };
                painter.rect_filled(rect, cr, fill);
                painter.rect_stroke(
                    rect,
                    cr,
                    Stroke::new(1.0, if enabled { theme.accent_border_highlight() } else { theme.divider() }),
                    StrokeKind::Inside,
                );
                if enabled {
                    theme.text_on_accent()
                } else {
                    theme.disabled_primary_text()
                }
            }
            ButtonVariant::Secondary => {
                let fill = if pressed {
                    theme.hover_fill()
                } else {
                    lerp_color(theme.button_fill(), theme.button_hover_fill(), h_t)
                };
                painter.rect_filled(rect, cr, fill);
                painter.rect_stroke(
                    rect,
                    cr,
                    Stroke::new(1.0, theme.button_border()),
                    StrokeKind::Inside,
                );
                let edge_y = if theme.is_dark_visual() {
                    rect.top() + 0.5
                } else {
                    rect.bottom() - 0.5
                };
                painter.line_segment(
                    [pos2(rect.left() + 3.0, edge_y), pos2(rect.right() - 3.0, edge_y)],
                    Stroke::new(1.0, theme.button_elevation_edge()),
                );
                if enabled {
                    theme.text_primary()
                } else {
                    theme.text_muted()
                }
            }
            ButtonVariant::Danger => {
                let d = theme.danger();
                let fill = with_alpha(d, if enabled { (26.0 + h_t * 24.0) as u8 } else { 14 });
                painter.rect_filled(rect, cr, fill);
                painter.rect_stroke(
                    rect,
                    cr,
                    Stroke::new(1.0, with_alpha(d, if enabled { 110 } else { 44 })),
                    StrokeKind::Inside,
                );
                if enabled { d } else { mul_alpha(d, 0.45) }
            }
            ButtonVariant::Ghost => {
                if h_t > 0.01 || pressed {
                    painter.rect_filled(rect, cr, mul_alpha(theme.hover_fill(), h_t));
                }
                if enabled {
                    lerp_color(theme.text_secondary(), theme.text_primary(), h_t)
                } else {
                    theme.text_muted()
                }
            }
        };

        let content_w = galley.size().x + icon_w;
        let sx = rect.center().x - content_w * 0.5;
        if let Some(ic) = icon {
            icons::draw(
                painter,
                Rect::from_center_size(pos2(sx + 7.0, rect.center().y), Vec2::splat(14.5)),
                ic,
                fg,
            );
        }
        painter.galley(
            pos2(sx + icon_w, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }

    resp
}

pub fn glass_icon_button(
    ui: &mut Ui,
    theme: &GlassTheme,
    icon: Icon,
    size: f32,
    tooltip: &str,
    accent_tint: Option<Color32>,
) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if !tooltip.is_empty() {
        resp = resp.on_hover_text(tooltip);
    }
    if ui.is_rect_visible(rect) {
        let h_t = animate_hover(ui, resp.id.with("ib"), resp.hovered());
        if h_t > 0.01 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(4),
                mul_alpha(theme.hover_fill(), h_t),
            );
        }
        let fg = if let Some(c) = accent_tint {
            lerp_color(theme.text_secondary(), c, h_t)
        } else {
            lerp_color(theme.text_secondary(), theme.text_primary(), h_t)
        };
        icons::draw(ui.painter(), rect.shrink(size * 0.27), icon, fg);
    }
    resp
}

// ----------------------------------------------------------------------
// Fluent 2 Switch, Pill Toggle & Segmented Control
// ----------------------------------------------------------------------

/// Authentic Windows 11 `ToggleSwitch` (`40x20` pill).
pub fn glass_switch(ui: &mut Ui, theme: &GlassTheme, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.14);
        let painter = ui.painter();
        let cr = CornerRadius::same(10);

        let track_fill = lerp_color(Color32::TRANSPARENT, theme.accent, t);
        let border_c = lerp_color(theme.text_secondary(), theme.accent, t);
        painter.rect_filled(rect, cr, track_fill);
        painter.rect_stroke(rect, cr, Stroke::new(1.0, border_c), StrokeKind::Inside);

        let knob_r = 6.0 + t * 0.5;
        let x0 = rect.left() + 10.0;
        let x1 = rect.right() - 10.0;
        let knob_c = pos2(x0 + (x1 - x0) * t, rect.center().y);
        let knob_color = lerp_color(theme.text_secondary(), theme.text_on_accent(), t);
        painter.circle_filled(knob_c, knob_r, knob_color);
    }
    resp
}

pub fn glass_pill_toggle(
    ui: &mut Ui,
    theme: &GlassTheme,
    label: &str,
    active: bool,
    icon: Option<Icon>,
) -> Response {
    let font = fonts::regular(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let icon_w = if icon.is_some() { 18.0 } else { 0.0 };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(galley.size().x + icon_w + 22.0, 29.0), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let on_t = ui.ctx().animate_bool_with_time(resp.id.with("pt_on"), active, 0.14);
        let h_t = animate_hover(ui, resp.id.with("pt_h"), resp.hovered());
        let cr = CornerRadius::same(4);
        let painter = ui.painter();

        let fill = lerp_color(
            lerp_color(theme.button_fill(), theme.button_hover_fill(), h_t),
            with_alpha(theme.accent, if theme.is_dark_visual() { 40 } else { 26 }),
            on_t,
        );
        let border = lerp_color(theme.button_border(), with_alpha(theme.accent, 140), on_t);
        painter.rect_filled(rect, cr, fill);
        painter.rect_stroke(rect, cr, Stroke::new(1.0, border), StrokeKind::Inside);

        let fg = lerp_color(theme.text_secondary(), theme.text_primary(), on_t.max(h_t));
        let sx = rect.center().x - (galley.size().x + icon_w) * 0.5;
        if let Some(ic) = icon {
            icons::draw(
                painter,
                Rect::from_center_size(pos2(sx + 6.5, rect.center().y), Vec2::splat(13.0)),
                ic,
                fg,
            );
        }
        painter.galley(
            pos2(sx + icon_w, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    resp
}

pub fn segmented_control<T: PartialEq + Copy>(
    ui: &mut Ui,
    theme: &GlassTheme,
    id: Id,
    options: &[(T, &str)],
    selected: &mut T,
) -> bool {
    if options.is_empty() {
        return false;
    }
    let font = fonts::regular(12.5);
    let mut widths = Vec::with_capacity(options.len());
    let mut total_w = 6.0;
    for (_, label) in options {
        let g = ui
            .painter()
            .layout_no_wrap((*label).to_owned(), font.clone(), Color32::PLACEHOLDER);
        let w = (g.size().x + 22.0).max(48.0);
        widths.push((g, w));
        total_w += w;
    }

    let h = 32.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, h), Sense::hover());
    let mut changed = false;
    let selected_idx = options.iter().position(|(v, _)| v == selected).unwrap_or(0);

    let mut target_x = rect.left() + 3.0;
    let mut target_w = widths[selected_idx].1;
    for (i, (_, w)) in widths.iter().enumerate() {
        if i == selected_idx {
            target_w = *w;
            break;
        }
        target_x += *w;
    }
    let anim_x = ui.ctx().animate_value_with_time(id.with("sx"), target_x, 0.16);
    let anim_w = ui.ctx().animate_value_with_time(id.with("sw"), target_w, 0.16);

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(5), theme.well_fill());
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, theme.button_border()),
        StrokeKind::Inside,
    );

    let pill = Rect::from_min_size(pos2(anim_x, rect.top() + 3.0), vec2(anim_w, h - 6.0));
    painter.rect_filled(pill, CornerRadius::same(4), theme.button_hover_fill());
    painter.rect_stroke(
        pill,
        CornerRadius::same(4),
        Stroke::new(1.0, theme.button_elevation_edge()),
        StrokeKind::Inside,
    );

    let mut cx = rect.left() + 3.0;
    for (i, ((val, _), (galley, w))) in options.iter().zip(widths.into_iter()).enumerate() {
        let seg_r = Rect::from_min_size(pos2(cx, rect.top() + 3.0), vec2(w, h - 6.0));
        let seg_resp = ui
            .interact(seg_r, id.with(("seg", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if seg_resp.clicked() && *selected != *val {
            *selected = *val;
            changed = true;
        }
        let fg = if i == selected_idx || seg_resp.hovered() {
            theme.text_primary()
        } else {
            theme.text_secondary()
        };
        ui.painter().galley(
            pos2(seg_r.center().x - galley.size().x * 0.5, seg_r.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
        cx += w;
    }
    changed
}

// ----------------------------------------------------------------------
// Fluent 2 Slider & Progress Bar
// ----------------------------------------------------------------------

pub fn glass_slider(
    ui: &mut Ui,
    theme: &GlassTheme,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(width.max(80.0), 24.0), Sense::click_and_drag());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let min = finite_or_zero(*range.start());
    let max = finite_or_zero(*range.end()).max(min + 1e-6);
    let pad = 9.0;
    let tl = rect.left() + pad;
    let tr = rect.right() - pad;

    if (resp.dragged() || resp.clicked()) && tr > tl {
        if let Some(pos) = resp.interact_pointer_pos() {
            let norm = finite_clamp01((pos.x - tl) / (tr - tl));
            *value = min + norm * (max - min);
            resp.mark_changed();
        }
    }

    if ui.is_rect_visible(rect) {
        let norm = finite_clamp01((finite_or_zero(*value) - min) / (max - min));
        let painter = ui.painter();
        let track = Rect::from_min_max(
            pos2(tl, rect.center().y - 2.0),
            pos2(tr, rect.center().y + 2.0),
        );
        painter.rect_filled(track, CornerRadius::same(2), theme.track_bg());

        let kx = tl + (tr - tl) * norm;
        painter.rect_filled(
            Rect::from_min_max(track.min, pos2(kx, track.max.y)),
            CornerRadius::same(2),
            theme.accent,
        );

        let h_t = animate_hover(ui, resp.id.with("sl"), resp.hovered() || resp.dragged());
        let outer_c = theme.slider_knob_outer();
        let center = pos2(kx, rect.center().y);
        painter.circle_filled(center, 9.0, outer_c);
        painter.circle_stroke(
            center,
            9.0,
            Stroke::new(1.0, theme.button_elevation_edge()),
        );
        painter.circle_filled(center, 4.8 + h_t * 1.1, theme.accent);
    }
    resp
}

pub fn progress_bar(
    ui: &mut Ui,
    theme: &GlassTheme,
    fraction: f32,
    height: f32,
    color_override: Option<Color32>,
) -> Response {
    let w = ui.available_width().max(40.0);
    let h = height.max(3.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let cr = CornerRadius::same((h * 0.5).ceil() as u8);
        ui.painter().rect_filled(rect, cr, theme.track_bg());
        let f = finite_clamp01(fraction);
        if f > 0.005 {
            let fw = (rect.width() * f).max(h.min(rect.width()));
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min, vec2(fw, h)),
                cr,
                color_override.unwrap_or(theme.accent),
            );
        }
    }
    resp
}

// ----------------------------------------------------------------------
// Badges & Search Input
// ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeTone {
    #[default]
    Info,
    Success,
    Warning,
    Danger,
    Admin,
    Neutral,
}

pub fn glass_badge(ui: &mut Ui, theme: &GlassTheme, text: &str, tone: BadgeTone) -> Response {
    let (fg, bg, border) = match tone {
        BadgeTone::Success => (theme.success(), with_alpha(theme.success(), 24), with_alpha(theme.success(), 68)),
        BadgeTone::Warning => (theme.warning(), with_alpha(theme.warning(), 24), with_alpha(theme.warning(), 68)),
        BadgeTone::Danger => (theme.danger(), with_alpha(theme.danger(), 24), with_alpha(theme.danger(), 68)),
        BadgeTone::Info | BadgeTone::Admin => (
            theme.accent,
            with_alpha(theme.accent, if theme.is_dark_visual() { 26 } else { 20 }),
            with_alpha(theme.accent, 68),
        ),
        BadgeTone::Neutral => (theme.text_secondary(), theme.well_fill(), theme.button_border()),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), fonts::regular(11.5), fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 14.0, 22.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let cr = CornerRadius::same(4);
        ui.painter().rect_filled(rect, cr, bg);
        ui.painter().rect_stroke(rect, cr, Stroke::new(1.0, border), StrokeKind::Inside);
        ui.painter().galley(rect.center() - galley.size() * 0.5, galley, fg);
    }
    resp
}

pub fn glass_search_input(
    ui: &mut Ui,
    theme: &GlassTheme,
    query: &mut String,
    placeholder: &str,
    shortcut_hint: Option<&str>,
    width: f32,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(120.0), 34.0), Sense::hover());
    let cr = CornerRadius::same(4);
    let edit_id = ui.id().with(("fluent_search", placeholder, rect.left().round() as i32, rect.top().round() as i32));
    let has_focus = ui.memory(|m| m.has_focus(edit_id));
    let painter = ui.painter();

    painter.rect_filled(rect, cr, theme.well_fill());
    painter.rect_stroke(rect, cr, Stroke::new(1.0, theme.button_border()), StrokeKind::Inside);
    // WinUI 3 distinctive bottom input border.
    let bottom_c = if has_focus {
        theme.accent
    } else {
        theme.input_bottom_border()
    };
    let bottom_w = if has_focus { 2.0 } else { 1.5 };
    painter.line_segment(
        [pos2(rect.left() + 2.0, rect.bottom() - 0.8), pos2(rect.right() - 2.0, rect.bottom() - 0.8)],
        Stroke::new(bottom_w, bottom_c),
    );

    icons::draw(
        painter,
        Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(13.5)),
        Icon::Search,
        if has_focus { theme.accent } else { theme.text_secondary() },
    );

    let right_reserve = if !query.is_empty() {
        28.0
    } else if shortcut_hint.is_some() {
        56.0
    } else {
        10.0
    };
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 30.0, rect.top() + 5.0),
        pos2(rect.right() - right_reserve, rect.bottom() - 5.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(text_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let edit_resp = child.add(
        TextEdit::singleline(query)
            .id(edit_id)
            .frame(false)
            .desired_width(text_rect.width())
            .font(fonts::regular(13.0))
            .text_color(theme.text_primary())
            .hint_text(egui::RichText::new(placeholder).color(theme.text_muted())),
    );

    if !query.is_empty() {
        let clear_r = Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), Vec2::splat(18.0));
        let cr_resp = ui
            .interact(clear_r, edit_id.with("clr"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if cr_resp.hovered() {
            ui.painter().rect_filled(clear_r, CornerRadius::same(3), theme.hover_fill());
        }
        icons::draw(ui.painter(), clear_r.shrink(4.0), Icon::X, theme.text_secondary());
        if cr_resp.clicked() {
            query.clear();
        }
    } else if let Some(hint) = shortcut_hint {
        let g = ui.painter().layout_no_wrap(hint.to_owned(), fonts::mono(10.0), theme.text_muted());
        let badge = Rect::from_center_size(
            pos2(rect.right() - g.size().x * 0.5 - 10.0, rect.center().y),
            g.size() + vec2(8.0, 4.0),
        );
        ui.painter().rect_filled(badge, CornerRadius::same(3), theme.hover_fill());
        ui.painter().galley(badge.center() - g.size() * 0.5, g, theme.text_muted());
    }

    edit_resp
}

// ----------------------------------------------------------------------
// Stat Tile, Sparkline Chart & Ring Gauge (Pure Mica Minimal)
// ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct StatTileData<'a> {
    pub title: &'a str,
    pub value: &'a str,
    pub unit: &'a str,
    pub subtitle: &'a str,
    pub icon: Icon,
    pub accent: Color32,
    pub sparkline: Option<&'a [f32]>,
}

pub fn stat_tile(ui: &mut Ui, theme: &GlassTheme, data: StatTileData<'_>) -> Response {
    glass_card(ui, theme, CardOptions::elevated().with_padding(16.0, 14.0), |ui| {
        ui.set_min_width(140.0);
        ui.horizontal(|ui| {
            let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            icons::draw(ui.painter(), ic_r, data.icon, theme.text_secondary());
            ui.label(
                egui::RichText::new(data.title)
                    .font(fonts::regular(12.0))
                    .color(theme.text_secondary()),
            );
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new(data.value)
                    .font(fonts::semibold(26.0))
                    .color(theme.text_primary()),
            );
            if !data.unit.is_empty() {
                ui.label(
                    egui::RichText::new(data.unit)
                        .font(fonts::regular(13.0))
                        .color(theme.text_muted()),
                );
            }
        });
        if !data.subtitle.is_empty() {
            ui.label(
                egui::RichText::new(data.subtitle)
                    .font(fonts::regular(11.5))
                    .color(theme.text_muted()),
            );
        }
        if let Some(samples) = data.sparkline {
            ui.add_space(6.0);
            sparkline_chart(ui, theme, samples, 32.0, theme.accent, false);
        }
    })
    .response
}

pub fn sparkline_chart(
    ui: &mut Ui,
    theme: &GlassTheme,
    samples: &[f32],
    height: f32,
    color: Color32,
    interactive_tooltip: bool,
) -> Response {
    let w = ui.available_width().max(60.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height.max(24.0)), Sense::hover());

    if ui.is_rect_visible(rect) && samples.len() >= 2 {
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for &s in samples {
            if s.is_finite() {
                min_v = min_v.min(s);
                max_v = max_v.max(s);
            }
        }
        if !min_v.is_finite() || (max_v - min_v).abs() < 1e-4 {
            min_v = 0.0;
            max_v = max_v.max(1.0);
        } else {
            let pad = (max_v - min_v) * 0.14;
            min_v -= pad;
            max_v += pad;
        }

        let inner = rect.shrink2(vec2(2.0, 4.0));
        let denom = (samples.len() - 1) as f32;
        let pts: Vec<Pos2> = samples
            .iter()
            .enumerate()
            .map(|(i, &val)| {
                let safe_val = if val.is_finite() { val } else { min_v };
                let y_norm = finite_clamp01((safe_val - min_v) / (max_v - min_v).max(1e-6));
                pos2(
                    inner.left() + inner.width() * (i as f32 / denom),
                    inner.bottom() - inner.height() * y_norm,
                )
            })
            .collect();

        let painter = ui.painter();
        let mut mesh = Mesh::default();
        let top_c = with_alpha(color, if theme.is_dark_visual() { 30 } else { 24 });
        let bot_c = with_alpha(color, 0);
        for i in 0..pts.len() - 1 {
            let p0 = pts[i];
            let p1 = pts[i + 1];
            let idx = mesh.vertices.len() as u32;
            mesh.colored_vertex(p0, top_c);
            mesh.colored_vertex(p1, top_c);
            mesh.colored_vertex(pos2(p1.x, rect.bottom()), bot_c);
            mesh.colored_vertex(pos2(p0.x, rect.bottom()), bot_c);
            mesh.add_triangle(idx, idx + 1, idx + 2);
            mesh.add_triangle(idx, idx + 2, idx + 3);
        }
        painter.add(Shape::mesh(mesh));
        painter.add(Shape::line(pts.clone(), Stroke::new(1.5, color)));
        if let Some(&last) = pts.last() {
            paint_status_dot(painter, last, 2.5, color, 0.0);
        }

        if interactive_tooltip && resp.hovered() {
            if let Some(ptr) = resp.hover_pos() {
                let norm = ((ptr.x - inner.left()) / inner.width().max(1.0)).clamp(0.0, 1.0);
                let idx = ((norm * denom).round() as usize).min(samples.len() - 1);
                let pt = pts[idx];
                painter.line_segment(
                    [pos2(pt.x, rect.top()), pos2(pt.x, rect.bottom())],
                    Stroke::new(1.0, theme.divider()),
                );
                painter.circle_filled(pt, 3.5, color);
                let g = painter.layout_no_wrap(format!("{:.1}", samples[idx]), fonts::mono(11.0), theme.text_primary());
                let tip = Rect::from_center_size(
                    pos2(pt.x.clamp(rect.left() + 26.0, rect.right() - 26.0), rect.top() + 10.0),
                    g.size() + vec2(10.0, 5.0),
                );
                painter.rect_filled(tip, CornerRadius::same(4), theme.glass_fill(GlassElevation::Modal, 0.0));
                painter.rect_stroke(tip, CornerRadius::same(4), Stroke::new(1.0, theme.outer_border(GlassElevation::Modal)), StrokeKind::Inside);
                painter.galley(tip.center() - g.size() * 0.5, g, theme.text_primary());
            }
        }
    }
    resp
}

pub fn ring_gauge(
    ui: &mut Ui,
    theme: &GlassTheme,
    fraction: f32,
    size: f32,
    center_value: &str,
    label: &str,
    color: Color32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size.max(72.0)), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = rect.center();
        let stroke_w = (size * 0.08).clamp(5.0, 9.0);
        let radius = size * 0.5 - stroke_w - 4.0;
        let f = finite_clamp01(fraction);
        let arc_pts = |frac: f32, steps: usize| -> Vec<Pos2> {
            (0..=steps)
                .map(|i| {
                    let a = (135.0_f32 + 270.0 * frac * (i as f32 / steps as f32)).to_radians();
                    pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
                })
                .collect()
        };
        painter.add(Shape::line(arc_pts(1.0, 48), Stroke::new(stroke_w, theme.track_bg())));
        if f > 0.005 {
            let active = arc_pts(f, (48.0 * f).max(6.0) as usize);
            painter.add(Shape::line(active.clone(), Stroke::new(stroke_w, color)));
            if let Some(&tip) = active.last() {
                painter.circle_filled(tip, stroke_w * 0.5, color);
            }
            if let Some(&start) = active.first() {
                painter.circle_filled(start, stroke_w * 0.5, color);
            }
        }
        let val_g = painter.layout_no_wrap(
            center_value.to_owned(),
            fonts::semibold((size * 0.20).clamp(13.0, 24.0)),
            theme.text_primary(),
        );
        let lbl_g = painter.layout_no_wrap(
            label.to_owned(),
            fonts::regular((size * 0.10).clamp(10.0, 12.0)),
            theme.text_secondary(),
        );
        painter.galley(pos2(center.x - val_g.size().x * 0.5, center.y - val_g.size().y * 0.62), val_g, theme.text_primary());
        painter.galley(pos2(center.x - lbl_g.size().x * 0.5, center.y + size * 0.12), lbl_g, theme.text_secondary());
    }
    resp
}

// ----------------------------------------------------------------------
// Tables, Rows, Empty States, Elevation Banner (routed to InfoBar), Modals & Toasts
// ----------------------------------------------------------------------

/// Computes pixel-exact column rects sharing one geometry formula between
/// `glass_table_header` and table data rows.
pub fn table_col_rects(rect: Rect, weights: &[f32], gap: f32) -> Vec<Rect> {
    if weights.is_empty() {
        return Vec::new();
    }
    let inner_l = rect.left() + 12.0;
    let total_inner_w = (rect.width() - 24.0).max(1.0);
    let total_gaps = gap * weights.len().saturating_sub(1) as f32;
    let usable_w = (total_inner_w - total_gaps).max(1.0);
    let weight_sum: f32 = weights.iter().map(|&w| finite_pos(w).max(0.01)).sum();
    let mut out = Vec::with_capacity(weights.len());
    let mut x = inner_l;
    for (i, &w) in weights.iter().enumerate() {
        let cw = if i + 1 == weights.len() {
            (inner_l + total_inner_w - x).max(1.0)
        } else {
            (usable_w * (finite_pos(w).max(0.01) / weight_sum)).max(1.0)
        };
        out.push(Rect::from_min_size(pos2(x, rect.top()), vec2(cw, rect.height())));
        x += cw + gap;
    }
    out
}

pub fn glass_table_header(ui: &mut Ui, theme: &GlassTheme, columns: &[(&str, f32)]) {
    let total_w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, 30.0), Sense::hover());
    ui.painter().line_segment(
        [pos2(rect.left(), rect.bottom() - 0.5), pos2(rect.right(), rect.bottom() - 0.5)],
        Stroke::new(1.0, theme.divider()),
    );
    let weights: Vec<f32> = columns.iter().map(|&(_, w)| w).collect();
    let col_rects = table_col_rects(rect, &weights, 8.0);
    for ((title, _), cr) in columns.iter().zip(col_rects.into_iter()) {
        let mut job = egui::text::LayoutJob::single_section(
            (*title).to_owned(),
            egui::text::TextFormat {
                font_id: fonts::semibold(11.5),
                color: theme.text_secondary(),
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: cr.width().max(12.0),
            max_rows: 1,
            overflow_character: Some('…'),
            break_anywhere: false,
        };
        let g = ui.painter().layout_job(job);
        ui.painter()
            .galley(pos2(cr.left(), cr.center().y - g.size().y * 0.5), g, theme.text_secondary());
    }
}

/// Shared Fluent 2 single-line text input (`4px` radius, subtle well, accent bottom focus underline).
pub fn glass_text_input(
    ui: &mut Ui,
    theme: &GlassTheme,
    id_salt: &str,
    text: &mut String,
    placeholder: &str,
    width: f32,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(width.max(80.0), 32.0), Sense::hover());
    let cr = CornerRadius::same(4);
    let edit_id = ui.id().with(("fluent_text_input", id_salt));
    let has_focus = ui.memory(|m| m.has_focus(edit_id));
    let painter = ui.painter();
    painter.rect_filled(rect, cr, theme.well_fill());
    painter.rect_stroke(rect, cr, Stroke::new(1.0, theme.button_border()), StrokeKind::Inside);
    let bottom_c = if has_focus {
        theme.accent
    } else {
        theme.input_bottom_border()
    };
    let bottom_w = if has_focus { 2.0 } else { 1.5 };
    painter.line_segment(
        [pos2(rect.left() + 2.0, rect.bottom() - 0.8), pos2(rect.right() - 2.0, rect.bottom() - 0.8)],
        Stroke::new(bottom_w, bottom_c),
    );
    let inner = rect.shrink2(vec2(10.0, 4.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.add(
        TextEdit::singleline(text)
            .id(edit_id)
            .frame(false)
            .desired_width(inner.width())
            .font(fonts::regular(13.0))
            .text_color(theme.text_primary())
            .hint_text(egui::RichText::new(placeholder).color(theme.text_muted())),
    )
}

pub fn glass_list_row<R>(
    ui: &mut Ui,
    theme: &GlassTheme,
    index: usize,
    min_height: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    let bg_idx = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 8 })
        .show(ui, |ui| {
            ui.set_min_height((min_height - 16.0).max(20.0));
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        });
    let rect = inner.response.rect;
    let h_t = animate_hover(ui, ui.id().with(("lr", index, rect.top() as i32)), ui.rect_contains_pointer(rect));
    let mut shapes = vec![Shape::line_segment(
        [pos2(rect.left() + 8.0, rect.bottom()), pos2(rect.right() - 8.0, rect.bottom())],
        Stroke::new(1.0, theme.divider()),
    )];
    if h_t > 0.02 {
        shapes.insert(0, Shape::rect_filled(rect, CornerRadius::same(4), mul_alpha(theme.hover_fill(), h_t)));
    }
    ui.painter().set(bg_idx, Shape::Vec(shapes));
    inner
}

pub fn loading_shimmer(ui: &mut Ui, theme: &GlassTheme, height: f32, radius: u8) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(40.0), height.max(12.0)), Sense::hover());
    if ui.is_rect_visible(rect) {
        let cr = CornerRadius::same(radius.min(6));
        ui.painter().rect_filled(rect, cr, theme.well_fill());
        let phase = if theme.reduced_motion { 0.35 } else { (theme.time * 0.85).fract() };
        let bw = (rect.width() * 0.28).clamp(40.0, 160.0);
        let sx = rect.left() - bw + phase * (rect.width() + bw * 2.0);
        let band = Rect::from_min_size(pos2(sx, rect.top()), vec2(bw, rect.height())).intersect(rect);
        if band.width() > 2.0 {
            ui.painter().rect_filled(band, cr, theme.hover_fill());
        }
    }
    resp
}

pub fn empty_state(
    ui: &mut Ui,
    theme: &GlassTheme,
    icon: Icon,
    title: &str,
    description: &str,
) {
    ui.vertical_centered(|ui| {
        ui.add_space(26.0);
        let (orb, _) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::hover());
        ui.painter().rect_filled(orb, CornerRadius::same(8), theme.well_fill());
        ui.painter().rect_stroke(orb, CornerRadius::same(8), Stroke::new(1.0, theme.outer_border(GlassElevation::Elevated)), StrokeKind::Inside);
        icons::draw(ui.painter(), orb.shrink(13.0), icon, theme.text_secondary());
        ui.add_space(10.0);
        ui.label(egui::RichText::new(title).font(fonts::semibold(15.0)).color(theme.text_primary()));
        ui.add_space(3.0);
        ui.label(egui::RichText::new(description).font(fonts::regular(12.5)).color(theme.text_secondary()));
        ui.add_space(20.0);
    });
}

/// Routed directly to WinUI 3 [`fluent_info_bar`] so every existing view automatically gets crisp Pure Mica banners!
pub fn elevation_banner(
    ui: &mut Ui,
    theme: &GlassTheme,
    title: &str,
    subtitle: &str,
    cta_label: Option<&str>,
) -> bool {
    fluent_info_bar(ui, theme, BadgeTone::Info, title, subtitle, cta_label)
}

pub fn toast_card(ui: &mut Ui, theme: &GlassTheme, message: &str, tone: BadgeTone) -> bool {
    let mut dismissed = false;
    let (accent, icon) = match tone {
        BadgeTone::Success => (theme.success(), Icon::Check),
        BadgeTone::Warning => (theme.warning(), Icon::AlertTriangle),
        BadgeTone::Danger => (theme.danger(), Icon::AlertCircle),
        _ => (theme.accent, Icon::Info),
    };
    glass_card(ui, theme, CardOptions::modal().with_padding(14.0, 10.0), |ui| {
        ui.horizontal(|ui| {
            let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            icons::draw(ui.painter(), ic_r.shrink(1.0), icon, accent);
            ui.add_space(4.0);
            ui.allocate_ui_with_layout(vec2(340.0, 0.0), Layout::top_down(Align::LEFT), |ui| {
                ui.set_max_width(340.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(message)
                            .font(fonts::regular(12.5))
                            .color(theme.text_primary()),
                    )
                    .wrap(),
                );
            });
            ui.add_space(6.0);
            if glass_icon_button(ui, theme, Icon::X, 22.0, "", None).clicked() {
                dismissed = true;
            }
        });
    });
    dismissed
}

pub struct ModalOutcome<R> {
    pub inner: R,
    pub dismissed: bool,
}

pub fn glass_modal_frame<R>(
    ctx: &egui::Context,
    theme: &GlassTheme,
    id: Id,
    max_width: f32,
    open: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<ModalOutcome<R>> {
    let t = ctx.animate_bool_with_time(id.with("open"), open, 0.16);
    if t <= 0.01 {
        return None;
    }

    let screen = ctx.screen_rect();
    let mut should_close = open && ctx.input(|i| i.key_pressed(egui::Key::Escape));

    egui::Area::new(id.with("scrim"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(r, CornerRadius::ZERO, theme.modal_scrim(t));
            if resp.clicked() && open {
                should_close = true;
            }
        });

    let y_offset = (1.0 - t) * 14.0;
    let mut result = None;
    egui::Area::new(id.with("dialog"))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, y_offset))
        .show(ctx, |ui| {
            ui.set_max_width(max_width.min(screen.width() - 48.0));
            ui.set_min_width(320.0_f32.min(max_width));
            let res = glass_card(ui, theme, CardOptions::modal(), add_contents);
            result = Some(res.inner);
        });

    let _ = paint_glass_surface;
    result.map(|inner| ModalOutcome {
        inner,
        dismissed: should_close,
    })
}

#[inline]
fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn finite_pos(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn finite_clamp01(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}
