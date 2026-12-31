//! Windows 11 Pure Mica (Fluent 2 / WinUI 3) application shell chrome:
//! - Minimal 40px native-style titlebar with real `WiScripts` icon texture and Win11 `46x40` caption buttons
//! - Calm 228px 6-section sidebar rail with search input, `3px` active accent indicator bar, and compact PC footer
//! - 8-direction frameless resize handles & adaptive repaint pacer.

use std::time::Duration;

use egui::{
    pos2, vec2, Align, Align2, Color32, Context, CornerRadius, CursorIcon, Layout, Rect,
    ResizeDirection, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, ViewportCommand,
};

use crate::fonts;
use crate::glass::animate_hover;
use crate::icons::{self, Icon};
use crate::theme::{lerp_color, mul_alpha, GlassElevation, GlassTheme};
use crate::widgets::{glass_icon_button, glass_search_input};

/// Actions emitted by the Windows 11 Pure Mica titlebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TitlebarAction {
    #[default]
    None,
    ToggleTheme,
    ToggleLang,
    OpenCommandPalette,
    Minimize,
    ToggleMaximize,
    Close,
}

/// Configuration for [`render_mica_titlebar`].
pub struct MicaTitlebarConfig<'a> {
    pub app_title: &'a str,
    pub version_label: &'a str,
    pub brand_icon: Option<&'a TextureHandle>,
    pub theme_tooltip: &'a str,
}

/// Renders the calm 40px Windows 11 Pure Mica titlebar: real app icon + name on left,
/// subtle theme/language quick toggles + authentic `46x40` Win11 min/max/close caption controls on right.
pub fn render_mica_titlebar(
    ui: &mut Ui,
    theme: &GlassTheme,
    cfg: MicaTitlebarConfig<'_>,
) -> TitlebarAction {
    let mut action = TitlebarAction::None;
    let h = 40.0;
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());

    // Drag & double-click maximize (leaving caption controls & theme toggle completely clear).
    let drag_rect = Rect::from_min_max(rect.min, pos2((rect.right() - 230.0).max(rect.left()), rect.bottom()));
    let drag_resp = ui.interact(drag_rect, ui.id().with("mica_tb_drag"), Sense::click_and_drag());
    if drag_resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if drag_resp.double_clicked() {
        let is_max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!is_max));
        action = TitlebarAction::ToggleMaximize;
    }

    // Left: real PNG app icon + title.
    let ic_rect = Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), Vec2::splat(18.0));
    if let Some(tex) = cfg.brand_icon {
        ui.painter().image(
            tex.id(),
            ic_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        ui.painter().rect_filled(ic_rect, CornerRadius::same(4), theme.well_fill());
        icons::draw(ui.painter(), ic_rect.shrink(3.0), Icon::Zap, theme.accent);
    }

    ui.painter().text(
        pos2(ic_rect.right() + 10.0, rect.center().y),
        Align2::LEFT_CENTER,
        cfg.app_title,
        fonts::regular(12.2),
        theme.text_primary(),
    );
    if !cfg.version_label.is_empty() {
        let name_g = ui.painter().layout_no_wrap(
            cfg.app_title.to_owned(),
            fonts::regular(12.2),
            theme.text_primary(),
        );
        ui.painter().text(
            pos2(ic_rect.right() + 10.0 + name_g.size().x + 8.0, rect.center().y + 0.5),
            Align2::LEFT_CENTER,
            cfg.version_label,
            fonts::mono(10.5),
            theme.text_muted(),
        );
    }

    // Right: subtle theme/lang buttons + authentic 46x40 Win11 caption controls.
    let right_rect = Rect::from_min_max(pos2(rect.right() - 230.0, rect.top()), rect.max);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 0.0;

    if win11_caption_btn(&mut child, theme, Icon::X, true).clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        action = TitlebarAction::Close;
    }
    let is_max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    let max_ic = if is_max { Icon::Restore } else { Icon::Maximize };
    if win11_caption_btn(&mut child, theme, max_ic, false).clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!is_max));
        action = TitlebarAction::ToggleMaximize;
    }
    if win11_caption_btn(&mut child, theme, Icon::Minimize, false).clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        action = TitlebarAction::Minimize;
    }
    child.add_space(6.0);
    let theme_ic = if theme.mode.is_dark() { Icon::Sun } else { Icon::Moon };
    if glass_icon_button(&mut child, theme, theme_ic, 30.0, cfg.theme_tooltip, None).clicked() {
        action = TitlebarAction::ToggleTheme;
    }

    action
}

fn win11_caption_btn(ui: &mut Ui, theme: &GlassTheme, icon: Icon, is_close: bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(46.0, 40.0), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let h_t = animate_hover(ui, resp.id.with("w11c"), resp.hovered());
    let painter = ui.painter();
    if h_t > 0.01 {
        let fill = if is_close {
            Color32::from_rgba_unmultiplied(196, 43, 28, (h_t * 255.0) as u8) // Win11 #C42B1C
        } else {
            mul_alpha(theme.hover_fill(), h_t * 1.4)
        };
        painter.rect_filled(rect, CornerRadius::ZERO, fill);
    }
    let fg = if is_close && h_t > 0.25 {
        Color32::WHITE
    } else {
        lerp_color(theme.text_secondary(), theme.text_primary(), h_t)
    };
    icons::draw_stroke(painter, Rect::from_center_size(rect.center(), Vec2::splat(10.5)), icon, fg, 1.55);
    resp
}

/// Kept for API compatibility — routes directly to [`render_mica_titlebar`].
pub struct TitlebarConfig<'a> {
    pub app_title: &'a str,
    pub version_label: &'a str,
    pub active_title: &'a str,
    pub active_subtitle: &'a str,
    pub is_elevated: bool,
    pub admin_label: &'a str,
    pub user_label: &'a str,
    pub lang_label: &'a str,
    pub search_placeholder: &'a str,
}

pub fn render_titlebar(ui: &mut Ui, theme: &GlassTheme, cfg: TitlebarConfig<'_>) -> TitlebarAction {
    render_mica_titlebar(
        ui,
        theme,
        MicaTitlebarConfig {
            app_title: cfg.app_title,
            version_label: cfg.version_label,
            brand_icon: None,
            theme_tooltip: "",
        },
    )
}

/// Renders one calm Windows 11 navigation rail row (`36px` tall, `3px` left accent pill when active, zero padlocks).
pub fn render_mica_nav_item(
    ui: &mut Ui,
    theme: &GlassTheme,
    id_hash: u64,
    label: &str,
    icon_name: &str,
    active: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let id = egui::Id::new(("mica_nav", id_hash));
        let act_t = ui.ctx().animate_bool_with_time(id.with("act"), active, 0.14);
        let h_t = animate_hover(ui, id.with("hv"), resp.hovered());
        let painter = ui.painter();
        let cr = CornerRadius::same(5);

        if act_t > 0.01 || h_t > 0.01 {
            let fill = if act_t > 0.01 {
                lerp_color(theme.hover_fill(), theme.active_pill_fill(), act_t)
            } else {
                mul_alpha(theme.hover_fill(), h_t)
            };
            painter.rect_filled(rect, cr, fill);
        }
        if act_t > 0.01 {
            let bar_h = 16.0 * act_t;
            let bar = Rect::from_center_size(pos2(rect.left() + 1.5, rect.center().y), vec2(3.0, bar_h));
            painter.rect_filled(bar, CornerRadius::same(2), theme.accent);
        }

        let ic_color = if active {
            theme.accent
        } else {
            lerp_color(theme.text_secondary(), theme.text_primary(), h_t)
        };
        icons::draw_by_name(
            painter,
            Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(16.0)),
            icon_name,
            ic_color,
        );

        let text_color = if active {
            theme.text_primary()
        } else {
            lerp_color(theme.text_secondary(), theme.text_primary(), h_t * 0.8 + 0.2)
        };
        let font = if active {
            fonts::semibold(13.3)
        } else {
            fonts::regular(13.3)
        };
        let max_w = (rect.width() - 44.0).max(40.0);
        let mut job = egui::text::LayoutJob::single_section(
            label.to_owned(),
            egui::text::TextFormat {
                font_id: font,
                color: text_color,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: max_w,
            max_rows: 1,
            overflow_character: Some('…'),
            break_anywhere: false,
        };
        let g = painter.layout_job(job);
        painter.galley(pos2(rect.left() + 38.0, rect.center().y - g.size().y * 0.5), g, text_color);
    }

    resp
}

/// Sidebar container shell used by legacy helpers (kept compatible).
#[derive(Clone, Copy, Debug)]
pub struct SidebarItemView<'a> {
    pub id_hash: u64,
    pub label: &'a str,
    pub icon_name: &'a str,
    pub accent: Color32,
    pub active: bool,
    pub admin_hint: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn render_sidebar_shell<R>(
    ui: &mut Ui,
    theme: &GlassTheme,
    width: f32,
    _app_name: &str,
    _version_text: &str,
    filter_query: &mut String,
    filter_placeholder: &str,
    _footer_fps: f32,
    add_nav_items: impl FnOnce(&mut Ui) -> R,
) -> R {
    let h = ui.available_height();
    let (panel_rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let inner = panel_rect.shrink2(vec2(12.0, 8.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::LEFT)),
    );
    glass_search_input(&mut child, theme, filter_query, filter_placeholder, None, inner.width());
    child.add_space(12.0);
    add_nav_items(&mut child)
}

pub fn render_sidebar_category(ui: &mut Ui, theme: &GlassTheme, label: &str) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(label).font(fonts::semibold(11.0)).color(theme.text_muted()));
}

pub fn render_sidebar_item(ui: &mut Ui, theme: &GlassTheme, item: SidebarItemView<'_>) -> egui::Response {
    render_mica_nav_item(ui, theme, item.id_hash, item.label, item.icon_name, item.active)
}

/// Renders invisible frameless resize edge/corner grips for native 8-direction drag-resizing.
pub fn apply_frameless_resize_handles(ctx: &Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let screen = ctx.screen_rect();
    let edge = 5.0;
    let corner = 12.0;

    let zones: [(Rect, ResizeDirection, CursorIcon); 7] = [
        // Top-right corner intentionally omitted so the 46x40 Close caption button stays 100% unobstructed.
        (Rect::from_min_size(screen.min, vec2(corner, corner)), ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (Rect::from_min_size(pos2(screen.left(), screen.bottom() - corner), vec2(corner, corner)), ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (Rect::from_min_size(pos2(screen.right() - corner, screen.bottom() - corner), vec2(corner, corner)), ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (Rect::from_min_max(pos2(screen.left() + corner, screen.top()), pos2((screen.right() - 46.0).max(screen.left() + corner), screen.top() + edge)), ResizeDirection::North, CursorIcon::ResizeVertical),
        (Rect::from_min_max(pos2(screen.left() + corner, screen.bottom() - edge), pos2(screen.right() - corner, screen.bottom())), ResizeDirection::South, CursorIcon::ResizeVertical),
        (Rect::from_min_max(pos2(screen.left(), screen.top() + corner), pos2(screen.left() + edge, screen.bottom() - corner)), ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (Rect::from_min_max(pos2(screen.right() - edge, screen.top() + 40.0), pos2(screen.right(), screen.bottom() - corner)), ResizeDirection::East, CursorIcon::ResizeHorizontal),
    ];

    let Some(ptr) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    for (rect, dir, cursor) in zones {
        if rect.contains(ptr) {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
            break;
        }
    }
}

/// Minimal fallback icon mark if texture decoding fails.
pub fn draw_brand_mark(ui: &mut Ui, theme: &GlassTheme, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(6), theme.well_fill());
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, theme.outer_border(GlassElevation::Elevated)),
        StrokeKind::Inside,
    );
    icons::draw(ui.painter(), rect.shrink(size * 0.24), Icon::Zap, theme.accent);
    resp
}

/// Adaptive repaint pacer keeping UI responsive on interaction and near-zero CPU when idle.
#[derive(Clone, Debug)]
pub struct RepaintPacer {
    smooth_fps: f32,
    last_time: f64,
    active_until: f64,
}

impl Default for RepaintPacer {
    fn default() -> Self {
        Self {
            smooth_fps: 60.0,
            last_time: 0.0,
            active_until: 0.0,
        }
    }
}

impl RepaintPacer {
    pub fn tick(&mut self, ctx: &Context, animating: bool, _reduced_motion: bool) -> f32 {
        let now = ctx.input(|i| i.time);
        let dt = if self.last_time > 0.0 {
            (now - self.last_time).clamp(0.001, 1.0) as f32
        } else {
            1.0 / 60.0
        };
        self.last_time = now;
        self.smooth_fps = self.smooth_fps * 0.9 + (1.0 / dt).clamp(1.0, 240.0) * 0.1;

        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let interacting = ctx.input(|i| {
            i.pointer.any_down()
                || i.pointer.velocity().length_sq() > 2.0
                || i.smooth_scroll_delta.length_sq() > 0.1
                || !i.events.is_empty()
        });
        if animating || interacting {
            self.active_until = now + 0.35;
        }
        if minimized || !focused {
            ctx.request_repaint_after(Duration::from_millis(1000));
        } else if now < self.active_until {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        dt
    }

    #[inline]
    pub fn fps(&self) -> f32 {
        self.smooth_fps
    }
}
