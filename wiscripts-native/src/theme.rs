//! Windows 11 Pure Mica (Fluent 2 / WinUI 3) design tokens and animation helpers.
//!
//! Matches the exact Dark & Light Pure Mica palette:
//! - Dark: `#1B1B1B` Mica Alt base, `rgba(255,255,255,0.048)` cards, `#60CDFF` accent
//! - Light: `#F3F3F3` Mica Alt base, `rgba(255,255,255,0.78)` cards, `#0067C0` accent.

use egui::{Color32, Context, CornerRadius, Stroke, Visuals};
use serde::{Deserialize, Serialize};

use crate::dwm::BackdropMode;

/// User-selectable color theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        matches!(self, ThemeMode::Dark)
    }

    pub fn toggle(self) -> Self {
        match self {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        }
    }
}

/// Fluent 2 surface elevation tier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlassElevation {
    #[default]
    Base,
    Elevated,
    Floating,
    Modal,
}

/// Animated Pure Mica theme state shared across rendering and widgets.
#[derive(Clone, Debug)]
pub struct GlassTheme {
    pub mode: ThemeMode,
    /// Smoothly interpolated blend factor (`1.0` = Dark, `0.0` = Light).
    pub dark_mix: f32,
    /// Active Fluent accent color (`#60CDFF` Dark / `#0067C0` Light).
    pub accent: Color32,
    /// Target accent color for smooth Dark/Light interpolation.
    pub target_accent: Color32,
    /// Surface opacity multiplier (`0.4..=1.4`).
    pub glass_intensity: f32,
    /// Windows 11 DWM backdrop material.
    pub backdrop_mode: BackdropMode,
    /// When true, snaps transitions immediately.
    pub reduced_motion: bool,
    /// Last cursor position in logical pixels.
    pub pointer_pos: Option<egui::Pos2>,
    /// Elapsed animation time in seconds.
    pub time: f32,
}

impl Default for GlassTheme {
    fn default() -> Self {
        let initial_accent = Color32::from_rgb(96, 205, 255); // Win11 Dark #60CDFF
        Self {
            mode: ThemeMode::Dark,
            dark_mix: 1.0,
            accent: initial_accent,
            target_accent: initial_accent,
            glass_intensity: 1.0,
            backdrop_mode: BackdropMode::MicaAlt,
            reduced_motion: false,
            pointer_pos: None,
            time: 0.0,
        }
    }
}

impl GlassTheme {
    /// Shared mapping from `NativeSettings::glass_intensity` (`0.2..=1.0`) to optical scale.
    #[inline]
    pub fn map_glass_intensity(raw: f32) -> f32 {
        let safe = if raw.is_finite() { raw.clamp(0.2, 1.0) } else { 0.78 };
        (0.45 + safe * 0.80).clamp(0.45, 1.3)
    }

    /// Creates a theme initialized directly to `mode`.
    pub fn with_mode(mode: ThemeMode) -> Self {
        let mut t = Self::default();
        t.mode = mode;
        t.dark_mix = if mode.is_dark() { 1.0 } else { 0.0 };
        let accent = if mode.is_dark() {
            Color32::from_rgb(96, 205, 255)
        } else {
            Color32::from_rgb(0, 103, 192)
        };
        t.accent = accent;
        t.target_accent = accent;
        t
    }

    pub fn set_mode(&mut self, mode: ThemeMode) {
        self.mode = mode;
        self.target_accent = if mode.is_dark() {
            Color32::from_rgb(96, 205, 255) // #60CDFF
        } else {
            Color32::from_rgb(0, 103, 192) // #0067C0
        };
    }

    /// Ignored for Pure Mica consistency — keeps the single authentic Windows 11 accent.
    pub fn set_accent_rgb(&mut self, _rgb: [u8; 3]) {
        self.target_accent = if self.mode.is_dark() {
            Color32::from_rgb(96, 205, 255)
        } else {
            Color32::from_rgb(0, 103, 192)
        };
    }

    /// Advances smooth Dark/Light interpolation.
    pub fn tick(&mut self, dt: f32) -> bool {
        let dt_clamped = dt.clamp(0.0, 0.05);
        if !self.reduced_motion {
            self.time += dt_clamped;
        }

        let target_dark = if self.mode.is_dark() { 1.0 } else { 0.0 };
        if self.reduced_motion {
            self.dark_mix = target_dark;
            self.accent = self.target_accent;
            return false;
        }

        let prev_mix = self.dark_mix;
        self.dark_mix = exp_lerp(self.dark_mix, target_dark, 12.0, dt_clamped);
        if (self.dark_mix - target_dark).abs() < 0.002 {
            self.dark_mix = target_dark;
        }

        let prev_acc = self.accent;
        self.accent = exp_lerp_color(self.accent, self.target_accent, 12.0, dt_clamped);
        if color_dist(self.accent, self.target_accent) <= 1 {
            self.accent = self.target_accent;
        }

        (self.dark_mix - prev_mix).abs() > 0.0005 || self.accent != prev_acc
    }

    #[inline]
    pub fn is_dark_visual(&self) -> bool {
        self.dark_mix >= 0.5
    }

    // ------------------------------------------------------------------
    // Fluent 2 Surface Tokens (Dark #1B1B1B / Light #F3F3F3)
    // ------------------------------------------------------------------

    pub fn window_base_bg(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(243, 243, 243),
            Color32::from_rgb(27, 27, 27),
            self.dark_mix,
        )
    }

    /// Pure Mica `SettingsCard` / surface fill (`4.8%` white Dark / `78%` white Light).
    pub fn glass_fill(&self, elev: GlassElevation, _accent_tint: f32) -> Color32 {
        let scale = (0.76 + 0.24 * self.glass_intensity.clamp(0.4, 1.4)).clamp(0.8, 1.15);
        let light_a = match elev {
            GlassElevation::Base => 145.0,
            GlassElevation::Elevated => 199.0, // ~78% white
            GlassElevation::Floating => 224.0,
            GlassElevation::Modal => 246.0,
        };
        let dark_a = match elev {
            GlassElevation::Base => 9.0,
            GlassElevation::Elevated => 12.0, // ~4.8% white
            GlassElevation::Floating => 18.0,
            GlassElevation::Modal => 244.0,
        };
        let light_c = Color32::from_rgba_unmultiplied(
            255,
            255,
            255,
            (light_a * scale).clamp(110.0, 252.0) as u8,
        );
        let dark_c = match elev {
            GlassElevation::Modal => Color32::from_rgba_unmultiplied(36, 36, 36, 248),
            _ => Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                (dark_a * scale).clamp(6.0, 30.0) as u8,
            ),
        };
        lerp_color(light_c, dark_c, self.dark_mix)
    }

    /// Secondary inner card row fill (e.g. expanded `SettingsExpander` child items).
    pub fn sub_card_fill(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 143), // ~56% white
            Color32::from_rgba_unmultiplied(255, 255, 255, 8),
            self.dark_mix,
        )
    }

    /// Default Fluent button background (`rgba(255,255,255,15)` Dark / `rgba(255,255,255,215)` Light).
    pub fn button_fill(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 215),
            Color32::from_rgba_unmultiplied(255, 255, 255, 15),
            self.dark_mix,
        )
    }

    /// Default Fluent button hover background.
    pub fn button_hover_fill(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(249, 249, 249, 232),
            Color32::from_rgba_unmultiplied(255, 255, 255, 23),
            self.dark_mix,
        )
    }

    /// Default Fluent button border.
    pub fn button_border(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 22),
            Color32::from_rgba_unmultiplied(255, 255, 255, 20),
            self.dark_mix,
        )
    }

    /// Fluent button highlight edge (top in Dark, bottom in Light).
    pub fn button_elevation_edge(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 38),
            Color32::from_rgba_unmultiplied(255, 255, 255, 30),
            self.dark_mix,
        )
    }

    /// Subtle inner well fill for search inputs, tracks, and code blocks.
    pub fn well_fill(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(255, 255, 255, 195),
            Color32::from_rgba_unmultiplied(255, 255, 255, 13),
            self.dark_mix,
        )
    }

    /// Subtle hover overlay fill.
    pub fn hover_fill(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 12),
            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
            self.dark_mix,
        )
    }

    /// Active sidebar navigation pill fill.
    pub fn active_pill_fill(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 13), // ~5% black
            Color32::from_rgba_unmultiplied(255, 255, 255, 17), // ~6.5% white
            self.dark_mix,
        )
    }

    /// Top catchlight border on Dark cards (`rgba(255,255,255,0.095)`).
    pub fn rim_top_left(&self, _elev: GlassElevation) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 17),
            Color32::from_rgba_unmultiplied(255, 255, 255, 24),
            self.dark_mix,
        )
    }

    /// Bottom hairline elevation edge on Light cards (`rgba(0,0,0,0.12)`).
    pub fn rim_bottom_right(&self, _elev: GlassElevation) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 30),
            Color32::from_rgba_unmultiplied(255, 255, 255, 17),
            self.dark_mix,
        )
    }

    /// Outer 1px card border (`rgba(255,255,255,0.068)` Dark / `rgba(0,0,0,0.065)` Light).
    pub fn outer_border(&self, elev: GlassElevation) -> Color32 {
        let light_a = match elev {
            GlassElevation::Modal => 32,
            _ => 17,
        };
        let dark_a = match elev {
            GlassElevation::Modal => 34,
            _ => 17,
        };
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, light_a),
            Color32::from_rgba_unmultiplied(255, 255, 255, dark_a),
            self.dark_mix,
        )
    }

    /// Neutral shadow color used only on modals/popups (cards stay flat Fluent 2!).
    pub fn shadow_color(&self, elev: GlassElevation) -> Color32 {
        let a = match elev {
            GlassElevation::Modal => lerp_f32(36.0, 96.0, self.dark_mix),
            GlassElevation::Floating => lerp_f32(18.0, 48.0, self.dark_mix),
            _ => 0.0,
        } as u8;
        Color32::from_rgba_unmultiplied(0, 0, 0, a)
    }

    pub fn divider(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 15),
            Color32::from_rgba_unmultiplied(255, 255, 255, 16),
            self.dark_mix,
        )
    }

    pub fn track_bg(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 52),
            Color32::from_rgba_unmultiplied(255, 255, 255, 28),
            self.dark_mix,
        )
    }

    // ------------------------------------------------------------------
    // Fluent 2 Typography Tokens
    // ------------------------------------------------------------------

    pub fn text_primary(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(26, 26, 26),   // #1A1A1A
            Color32::from_rgb(255, 255, 255), // #FFFFFF
            self.dark_mix,
        )
    }

    pub fn text_secondary(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(92, 92, 92),    // #5C5C5C
            Color32::from_rgb(176, 176, 176), // #B0B0B0
            self.dark_mix,
        )
    }

    pub fn text_muted(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(138, 138, 138), // #8A8A8A
            Color32::from_rgb(122, 122, 122), // #7A7A7A
            self.dark_mix,
        )
    }

    /// High-contrast foreground on accent buttons (`#000000` on Dark `#60CDFF`, `#FFFFFF` on Light `#0067C0`).
    pub fn text_on_accent(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(255, 255, 255),
            Color32::from_rgb(0, 0, 0),
            self.dark_mix,
        )
    }

    // ------------------------------------------------------------------
    // Semantic Status Colors (WinUI 3 calm tones)
    // ------------------------------------------------------------------

    pub fn success(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(15, 123, 15),
            Color32::from_rgb(108, 203, 95),
            self.dark_mix,
        )
    }

    pub fn warning(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(157, 93, 0),
            Color32::from_rgb(252, 225, 0),
            self.dark_mix,
        )
    }

    pub fn danger(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(196, 43, 28),
            Color32::from_rgb(255, 153, 164),
            self.dark_mix,
        )
    }

    pub fn info(&self) -> Color32 {
        self.accent
    }

    pub fn accent_text(&self) -> Color32 {
        self.accent
    }

    /// Distinct slate-indigo token for Standby memory segments (readable in Dark & Light).
    pub fn standby_memory(&self) -> Color32 {
        lerp_color(
            Color32::from_rgb(92, 108, 152),
            Color32::from_rgb(100, 116, 158),
            self.dark_mix,
        )
    }

    /// Card hover background surface token.
    pub fn card_hover_fill(&self, base_alpha: u8) -> Color32 {
        if self.is_dark_visual() {
            with_alpha(Color32::WHITE, base_alpha.saturating_add(9))
        } else {
            with_alpha(Color32::from_rgb(248, 248, 248), base_alpha.saturating_add(16))
        }
    }

    /// Crisp subtle highlight stroke for accent buttons.
    pub fn accent_border_highlight(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 28),
            Color32::from_rgba_unmultiplied(255, 255, 255, 42),
            self.dark_mix,
        )
    }

    /// Legible disabled primary button fill (avoids invisible white-on-pale-blue in Light mode).
    pub fn disabled_primary_fill(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 26),
            Color32::from_rgba_unmultiplied(255, 255, 255, 24),
            self.dark_mix,
        )
    }

    /// Legible disabled primary button text.
    pub fn disabled_primary_text(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(26, 26, 26, 128),
            Color32::from_rgba_unmultiplied(255, 255, 255, 110),
            self.dark_mix,
        )
    }

    /// Outer ring fill for Fluent slider knobs.
    pub fn slider_knob_outer(&self) -> Color32 {
        lerp_color(
            Color32::WHITE,
            Color32::from_rgb(69, 69, 69),
            self.dark_mix,
        )
    }

    /// Bottom rule on unfocused WinUI 3 text inputs.
    pub fn input_bottom_border(&self) -> Color32 {
        lerp_color(
            Color32::from_rgba_unmultiplied(0, 0, 0, 115),
            Color32::from_rgba_unmultiplied(255, 255, 255, 115),
            self.dark_mix,
        )
    }

    /// Dimmed modal scrim backdrop color scaled by `t` (`0.0..=1.0`).
    pub fn modal_scrim(&self, t: f32) -> Color32 {
        let max_a = lerp_f32(72.0, 130.0, self.dark_mix);
        let a = (t.clamp(0.0, 1.0) * max_a).round() as u8;
        Color32::from_rgba_unmultiplied(0, 0, 0, a)
    }

    /// WinUI 3 InfoBar `(background, border, badge_color)` tokens.
    pub fn info_bar_warning(&self) -> (Color32, Color32, Color32) {
        (
            lerp_color(
                Color32::from_rgba_unmultiplied(255, 244, 206, 225),
                Color32::from_rgba_unmultiplied(67, 53, 25, 195),
                self.dark_mix,
            ),
            lerp_color(
                Color32::from_rgba_unmultiplied(157, 93, 0, 48),
                Color32::from_rgba_unmultiplied(252, 225, 0, 48),
                self.dark_mix,
            ),
            self.warning(),
        )
    }

    pub fn info_bar_danger(&self) -> (Color32, Color32, Color32) {
        (
            lerp_color(
                Color32::from_rgba_unmultiplied(253, 231, 233, 225),
                Color32::from_rgba_unmultiplied(68, 39, 38, 195),
                self.dark_mix,
            ),
            with_alpha(self.danger(), 72),
            self.danger(),
        )
    }

    pub fn info_bar_success(&self) -> (Color32, Color32, Color32) {
        (
            lerp_color(
                Color32::from_rgba_unmultiplied(223, 246, 221, 225),
                Color32::from_rgba_unmultiplied(57, 61, 27, 190),
                self.dark_mix,
            ),
            with_alpha(self.success(), 64),
            self.success(),
        )
    }

    pub fn info_bar_info(&self) -> (Color32, Color32, Color32) {
        (
            lerp_color(
                Color32::from_rgba_unmultiplied(234, 242, 252, 220),
                Color32::from_rgba_unmultiplied(112, 134, 168, 36),
                self.dark_mix,
            ),
            lerp_color(
                Color32::from_rgba_unmultiplied(0, 103, 192, 42),
                Color32::from_rgba_unmultiplied(154, 180, 218, 46),
                self.dark_mix,
            ),
            self.accent,
        )
    }

    /// Pure Mica Alt WGSL palette: `[bg_base, bg_bot, tint_top_left, tint_bottom_right, unused]`.
    pub fn aurora_shader_palette(&self) -> [[f32; 4]; 5] {
        let base = lerp_color(
            Color32::from_rgb(243, 243, 243), // #F3F3F3
            Color32::from_rgb(27, 27, 27),    // #1B1B1B
            self.dark_mix,
        );
        let tint_tl = lerp_color(
            Color32::from_rgb(196, 214, 242),
            Color32::from_rgb(46, 56, 74),
            self.dark_mix,
        );
        let tint_br = lerp_color(
            Color32::from_rgb(215, 222, 235),
            Color32::from_rgb(36, 42, 52),
            self.dark_mix,
        );
        [
            color_to_f32(base),
            color_to_f32(base),
            color_to_f32(tint_tl),
            color_to_f32(tint_br),
            color_to_f32(base),
        ]
    }

    /// Synchronizes built-in `egui` widget visuals with Windows 11 Pure Mica tokens.
    pub fn apply_egui_visuals(&self, ctx: &Context) {
        let mut visuals = if self.is_dark_visual() {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = self.glass_fill(GlassElevation::Modal, 0.0);
        visuals.window_stroke = Stroke::new(1.0, self.outer_border(GlassElevation::Modal));
        visuals.window_corner_radius = CornerRadius::same(8);
        visuals.menu_corner_radius = CornerRadius::same(8);
        visuals.faint_bg_color = self.well_fill();
        visuals.extreme_bg_color = Color32::TRANSPARENT;
        visuals.code_bg_color = self.well_fill();
        visuals.override_text_color = None;
        visuals.hyperlink_color = self.accent_text();
        visuals.warn_fg_color = self.warning();
        visuals.error_fg_color = self.danger();
        visuals.selection.bg_fill = with_alpha(self.accent, 64);
        visuals.selection.stroke = Stroke::new(1.0, self.accent_text());
        visuals.popup_shadow.color = self.shadow_color(GlassElevation::Floating);
        visuals.window_shadow.color = self.shadow_color(GlassElevation::Modal);

        let cr = CornerRadius::same(4);
        visuals.widgets.noninteractive.bg_fill = self.well_fill();
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.divider());
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.text_primary());
        visuals.widgets.noninteractive.corner_radius = cr;

        visuals.widgets.inactive.bg_fill = self.button_fill();
        visuals.widgets.inactive.weak_bg_fill = self.well_fill();
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, self.button_border());
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.text_primary());
        visuals.widgets.inactive.corner_radius = cr;

        visuals.widgets.hovered.bg_fill = self.button_hover_fill();
        visuals.widgets.hovered.weak_bg_fill = self.hover_fill();
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, self.button_elevation_edge());
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, self.text_primary());
        visuals.widgets.hovered.corner_radius = cr;
        visuals.widgets.hovered.expansion = 0.0;

        visuals.widgets.active.bg_fill = self.active_pill_fill();
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, with_alpha(self.accent, 160));
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, self.text_primary());
        visuals.widgets.active.corner_radius = cr;
        visuals.widgets.active.expansion = 0.0;

        visuals.widgets.open.bg_fill = self.button_hover_fill();
        visuals.widgets.open.bg_stroke = Stroke::new(1.0, self.button_elevation_edge());
        visuals.widgets.open.fg_stroke = Stroke::new(1.0, self.text_primary());
        visuals.widgets.open.corner_radius = cr;

        let mut style = (*ctx.style()).clone();
        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.scroll.floating = true;
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.bar_inner_margin = 3.0;
        style.spacing.scroll.handle_min_length = 28.0;
        style.spacing.tooltip_width = 320.0;
        ctx.set_style(style);
    }
}

// ----------------------------------------------------------------------
// Color & easing math utilities
// ----------------------------------------------------------------------

#[inline]
pub fn exp_lerp(current: f32, target: f32, speed: f32, dt: f32) -> f32 {
    let factor = 1.0 - (-speed * dt.max(0.0)).exp();
    current + (target - current) * factor
}

#[inline]
pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    const C1: f32 = 1.70158;
    const C3: f32 = C1 + 1.0;
    1.0 + C3 * t * t * t + C1 * t * t
}

#[inline]
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t).round() as u8,
    )
}

#[inline]
pub fn exp_lerp_color(current: Color32, target: Color32, speed: f32, dt: f32) -> Color32 {
    let factor = 1.0 - (-speed * dt.max(0.0)).exp();
    lerp_color(current, target, factor)
}

#[inline]
fn color_dist(a: Color32, b: Color32) -> i32 {
    (a.r() as i32 - b.r() as i32).abs()
        + (a.g() as i32 - b.g() as i32).abs()
        + (a.b() as i32 - b.b() as i32).abs()
        + (a.a() as i32 - b.a() as i32).abs()
}

#[inline]
pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

#[inline]
pub fn mul_alpha(c: Color32, factor: f32) -> Color32 {
    let a = (c.a() as f32 * factor).clamp(0.0, 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

#[inline]
pub fn lighten(c: Color32, amount: f32) -> Color32 {
    lerp_color(c, Color32::from_rgba_unmultiplied(255, 255, 255, c.a()), amount)
}

#[inline]
pub fn darken(c: Color32, amount: f32) -> Color32 {
    lerp_color(c, Color32::from_rgba_unmultiplied(0, 0, 0, c.a()), amount)
}

#[inline]
pub fn color_to_f32(c: Color32) -> [f32; 4] {
    [
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
        c.a() as f32 / 255.0,
    ]
}
