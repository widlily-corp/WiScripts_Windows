//! Top-level Windows 11 Pure Mica (Fluent 2 / WinUI 3) native desktop shell.
//!
//! - Real `WiScripts` PNG icon in the top-left titlebar (`18x18`), taskbar, and PE resource
//! - Calm 228px 6-section sidebar rail covering ALL 25 tools (`1 + 5 + 3 + 7 + 5 + 4 = 25`)
//! - Automatic WinUI 3 page title + `SelectorBar` underline sub-tabs on multi-tool categories
//! - Authentic Dark (`#1B1B1B` / `#60CDFF`) & Light (`#F3F3F3` / `#0067C0`) Pure Mica switching
//! - Live background telemetry polling, `Ctrl+K` command palette, toasts, and atomic settings save.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Align, Align2, Color32, Context, CornerRadius, CursorIcon, Key, Layout, Modifiers,
    Rect, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};
use wiscripts_windows_lib::metrics::MetricsCollector;

use crate::app_shell::{
    apply_frameless_resize_handles, render_mica_nav_item, render_mica_titlebar,
    MicaTitlebarConfig, TitlebarAction,
};
use crate::backend::{self, MetricsSnapshot, UiEvent};
use crate::command_palette::{CommandPalette, PaletteAction};
use crate::dwm::{self, BackdropMode};
use crate::fonts;
use crate::glass;
use crate::i18n::Lang;
use crate::icons::Icon;
use crate::nav::{self, MicaSection, TabId};
use crate::settings_store::NativeSettings;
use crate::theme::{GlassElevation, GlassTheme, ThemeMode};
use crate::updater::{UpdateCommand, UpdateManager, UpdateStatus};
use crate::view_ctx::{MetricsHistory, ToastMessage, ViewContext, APP_VERSION};
use crate::views::Views;
use crate::widgets::{
    fluent_info_bar, glass_button, glass_modal_frame, page_title_bar, progress_bar, selector_bar,
    toast_card, BadgeTone, ButtonVariant,
};

/// Optional startup overrides (`--tab <id>`, `--light`, `--dark`).
#[derive(Clone, Debug, Default)]
pub struct LaunchOverrides {
    pub tab: Option<TabId>,
    pub force_light: Option<bool>,
}

/// Main native Windows 11 Pure Mica desktop application state.
pub struct WiScriptsNativeApp {
    theme: GlassTheme,
    lang: Lang,
    settings: NativeSettings,
    active_tab: TabId,
    sidebar_query: String,
    is_elevated: bool,
    shader_ready: bool,
    dwm_dirty: bool,
    last_dwm_dark: bool,
    last_dwm_backdrop: BackdropMode,
    brand_icon: Option<TextureHandle>,

    // Telemetry & async events
    metrics_collector: Arc<Mutex<MetricsCollector>>,
    metrics_rx: Receiver<MetricsSnapshot>,
    latest_metrics: Option<MetricsSnapshot>,
    metrics_history: MetricsHistory,
    event_tx: Sender<UiEvent>,
    event_rx: Receiver<UiEvent>,
    recent_events: Vec<UiEvent>,

    // Runtime perf stats
    last_frame_time: Instant,
    smooth_fps: f32,
    smooth_frame_ms: f32,
    ram_mb: f32,
    last_ram_poll: Instant,

    // Overlays & persistence
    palette: CommandPalette,
    updater: UpdateManager,
    toasts: Vec<ToastMessage>,
    next_toast_id: u64,
    settings_dirty_at: Option<Instant>,
    tab_anim_start: Instant,
    hostname: String,

    // All 25 real-backend views
    views: Views,
}

impl WiScriptsNativeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, overrides: LaunchOverrides) -> Self {
        fonts::install_fonts(&cc.egui_ctx);
        let shader_ready = glass::init_aurora_pipeline(cc);
        let brand_icon = load_brand_icon_texture(&cc.egui_ctx);

        let mut settings = NativeSettings::load();
        if let Some(light) = overrides.force_light {
            settings.dark_mode = !light;
        }
        let lang = Lang::from_code(&settings.lang).unwrap_or(Lang::Ru);
        let active_tab = overrides
            .tab
            .or_else(|| TabId::from_id_str(&settings.active_tab))
            .unwrap_or(TabId::Dashboard);
        settings.active_tab = active_tab.as_str().to_owned();

        let mode = if settings.dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        let backdrop = map_backdrop(&settings.backdrop_mode);

        let mut theme = GlassTheme::with_mode(mode);
        theme.glass_intensity = GlassTheme::map_glass_intensity(settings.glass_intensity);
        theme.backdrop_mode = backdrop;
        theme.reduced_motion = settings.reduce_motion;
        theme.apply_egui_visuals(&cc.egui_ctx);

        let is_elevated = backend::is_elevated();
        let metrics_collector = Arc::new(Mutex::new(MetricsCollector::new()));
        let (metrics_tx, metrics_rx) = mpsc::channel();
        spawn_telemetry_worker(Arc::clone(&metrics_collector), metrics_tx);

        let (event_tx, event_rx) = mpsc::channel();
        let hostname = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".to_owned());

        let mut app = Self {
            theme,
            lang,
            settings,
            active_tab,
            sidebar_query: String::new(),
            is_elevated,
            shader_ready,
            dwm_dirty: true,
            last_dwm_dark: mode.is_dark(),
            last_dwm_backdrop: backdrop,
            brand_icon,
            metrics_collector,
            metrics_rx,
            latest_metrics: None,
            metrics_history: MetricsHistory::new(90),
            event_tx,
            event_rx,
            recent_events: Vec::with_capacity(128),
            last_frame_time: Instant::now(),
            smooth_fps: 60.0,
            smooth_frame_ms: 16.6,
            ram_mb: query_process_ram_mb(),
            last_ram_poll: Instant::now(),
            palette: CommandPalette::default(),
            updater: UpdateManager::default(),
            toasts: Vec::new(),
            next_toast_id: 1,
            settings_dirty_at: None,
            tab_anim_start: Instant::now(),
            hostname,
            views: Views::default(),
        };
        app.sync_theme_from_settings();
        app
    }

    fn sync_theme_from_settings(&mut self) {
        self.theme.set_mode(if self.settings.dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        });
        self.theme.glass_intensity = GlassTheme::map_glass_intensity(self.settings.glass_intensity);
        self.theme.backdrop_mode = map_backdrop(&self.settings.backdrop_mode);
        self.theme.reduced_motion = self.settings.reduce_motion;
    }

    fn set_active_tab(&mut self, tab: TabId) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.settings.active_tab = tab.as_str().to_owned();
            self.tab_anim_start = Instant::now();
            self.mark_settings_dirty();
        }
    }

    fn mark_settings_dirty(&mut self) {
        self.settings_dirty_at = Some(Instant::now());
    }

    fn apply_palette_action(&mut self, action: PaletteAction) {
        match action {
            PaletteAction::Navigate(tab) => self.set_active_tab(tab),
            PaletteAction::ToggleTheme => {
                self.settings.dark_mode = !self.settings.dark_mode;
                self.sync_theme_from_settings();
                self.dwm_dirty = true;
                self.mark_settings_dirty();
            }
            PaletteAction::ToggleLang => {
                self.lang = self.lang.toggle();
                self.settings.lang = self.lang.code().to_owned();
                self.mark_settings_dirty();
            }
            PaletteAction::TogglePerfHud => {
                self.settings.show_perf_hud = !self.settings.show_perf_hud;
                self.mark_settings_dirty();
            }
            PaletteAction::CycleBackdrop => {
                self.settings.backdrop_mode = match self.settings.backdrop_mode.as_str() {
                    "mica" => "mica_alt".to_owned(),
                    "mica_alt" => "acrylic".to_owned(),
                    _ => "mica".to_owned(),
                };
                self.sync_theme_from_settings();
                self.dwm_dirty = true;
                self.mark_settings_dirty();
            }
            PaletteAction::ToggleSidebar => {
                self.settings.sidebar_collapsed = !self.settings.sidebar_collapsed;
                self.mark_settings_dirty();
            }
            PaletteAction::RelaunchAdmin => {
                if let Err(err) = backend::relaunch_elevated() {
                    self.push_toast(
                        if matches!(self.lang, Lang::Ru) {
                            "Не удалось повысить права"
                        } else {
                            "Elevation failed"
                        },
                        err,
                        BadgeTone::Danger,
                    );
                }
            }
        }
    }

    fn push_toast(&mut self, title: impl Into<String>, body: impl Into<String>, tone: BadgeTone) {
        let id = self.next_toast_id;
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        if self.toasts.len() >= 5 {
            self.toasts.remove(0);
        }
        self.toasts.push(ToastMessage {
            id,
            title: title.into(),
            body: body.into(),
            tone,
            created_at: Instant::now(),
            ttl_secs: match tone {
                BadgeTone::Danger | BadgeTone::Warning => 6.0,
                _ => 4.2,
            },
        });
    }

    fn drain_background_channels(&mut self) {
        while let Ok(snap) = self.metrics_rx.try_recv() {
            self.is_elevated = snap.is_elevated;
            self.metrics_history.push(&snap);
            self.latest_metrics = Some(snap);
        }
        while let Ok(ev) = self.event_rx.try_recv() {
            if self.recent_events.len() >= 240 {
                self.recent_events.drain(0..60);
            }
            self.recent_events.push(ev);
        }
        if self.last_ram_poll.elapsed() >= Duration::from_secs(2) {
            self.ram_mb = query_process_ram_mb();
            self.last_ram_poll = Instant::now();
        }
    }

    fn render_update_banner(&mut self, ui: &mut Ui) {
        let ru = matches!(self.lang, Lang::Ru);
        match self.updater.status.clone() {
            UpdateStatus::Available if !self.updater.banner_dismissed => {
                if let Some(info) = self.updater.info.clone() {
                    let title = if ru {
                        format!("Доступно обновление v{}", info.version)
                    } else {
                        format!("Update v{} available", info.version)
                    };
                    let msg = if ru {
                        "Подписанный установщик GitHub Releases готов к загрузке."
                    } else {
                        "A signed GitHub Releases installer is ready to download."
                    };
                    let cta = if ru { "Обновить" } else { "Update" };
                    ui.horizontal(|ui| {
                        let clicked = ui
                            .allocate_ui(vec2((ui.available_width() - 96.0).max(200.0), 0.0), |ui| {
                                fluent_info_bar(ui, &self.theme, BadgeTone::Info, &title, msg, Some(cta))
                            })
                            .inner;
                        if clicked {
                            self.updater.handle_command(UpdateCommand::DownloadAndInstall);
                        }
                        if glass_button(
                            ui,
                            &self.theme,
                            if ru { "Скрыть" } else { "Later" },
                            None,
                            ButtonVariant::Ghost,
                        )
                        .clicked()
                        {
                            self.updater.handle_command(UpdateCommand::DismissBanner);
                        }
                    });
                    ui.add_space(10.0);
                }
            }
            UpdateStatus::Downloading {
                progress,
                downloaded,
                total,
            } => {
                let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                let title = if ru {
                    "Загрузка обновления"
                } else {
                    "Downloading update"
                };
                let msg = match total {
                    Some(t) if t > 0 => format!("{:.1} / {:.1} MB", mb_done, t as f64 / (1024.0 * 1024.0)),
                    _ => format!("{mb_done:.1} MB"),
                };
                fluent_info_bar(ui, &self.theme, BadgeTone::Info, title, &msg, None);
                ui.add_space(4.0);
                progress_bar(ui, &self.theme, progress, 4.0, Some(self.theme.accent));
                ui.add_space(10.0);
            }
            UpdateStatus::Verifying => {
                let title = if ru {
                    "Проверка подписи Minisign"
                } else {
                    "Verifying Minisign signature"
                };
                fluent_info_bar(ui, &self.theme, BadgeTone::Info, title, "", None);
                ui.add_space(10.0);
            }
            _ => {}
        }
    }

    fn render_update_notes_modal(&mut self, ctx: &Context) {
        if !self.updater.notes_modal_open {
            return;
        }
        let ru = matches!(self.lang, Lang::Ru);
        let Some(info) = self.updater.info.clone() else {
            self.updater.notes_modal_open = false;
            return;
        };
        let title = if ru {
            format!("Что нового в WiScripts v{}", info.version)
        } else {
            format!("What's new in WiScripts v{}", info.version)
        };
        let body = info.notes.unwrap_or_else(|| {
            if ru {
                "Описание изменений не найдено в манифесте релиза.".to_owned()
            } else {
                "No release notes provided in manifest.".to_owned()
            }
        });
        let outcome = glass_modal_frame(
            ctx,
            &self.theme,
            egui::Id::new("ota_release_notes_modal"),
            600.0,
            self.updater.notes_modal_open,
            |ui| {
                ui.label(
                    egui::RichText::new(&title)
                        .font(fonts::semibold(16.0))
                        .color(self.theme.text_primary()),
                );
                ui.add_space(10.0);
                ScrollArea::vertical()
                    .id_salt("ota_notes_scroll")
                    .max_height(320.0)
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(body)
                                .font(fonts::regular(12.5))
                                .color(self.theme.text_primary()),
                        );
                    });
                ui.add_space(12.0);
                let mut act = None;
                ui.horizontal(|ui| {
                    if glass_button(
                        ui,
                        &self.theme,
                        if ru { "Обновить сейчас" } else { "Update now" },
                        Some(Icon::Refresh),
                        ButtonVariant::Primary,
                    )
                    .clicked()
                    {
                        act = Some(true);
                    }
                    if glass_button(
                        ui,
                        &self.theme,
                        if ru { "Закрыть" } else { "Close" },
                        None,
                        ButtonVariant::Secondary,
                    )
                    .clicked()
                    {
                        act = Some(false);
                    }
                });
                act
            },
        );
        if let Some(res) = outcome {
            if res.dismissed {
                self.updater.notes_modal_open = false;
            }
            match res.inner {
                Some(true) => {
                    self.updater.notes_modal_open = false;
                    self.updater.handle_command(UpdateCommand::DownloadAndInstall);
                }
                Some(false) => self.updater.notes_modal_open = false,
                None => {}
            }
        }
    }

    fn flush_debounced_settings(&mut self) {
        if let Some(dirty_at) = self.settings_dirty_at {
            if dirty_at.elapsed() >= Duration::from_millis(600) {
                self.settings_dirty_at = None;
                self.settings.sanitize();
                if let Err(err) = self.settings.save() {
                    log::warn!("Failed to save native settings: {}", err);
                }
            }
        }
    }

    fn render_sidebar(&mut self, ui: &mut Ui) {
        let h = ui.available_height();
        if self.settings.sidebar_collapsed {
            let w = 58.0;
            let (panel_rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let inner = Rect::from_min_max(
                pos2(panel_rect.left() + 8.0, panel_rect.top() + 8.0),
                pos2(panel_rect.right() - 8.0, panel_rect.bottom() - 14.0),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(Layout::top_down(Align::Center)),
            );
            let search_btn = crate::widgets::glass_icon_button(
                &mut child,
                &self.theme,
                Icon::Search,
                34.0,
                if matches!(self.lang, Lang::Ru) { "Поиск (Ctrl+K)" } else { "Search (Ctrl+K)" },
                None,
            );
            if search_btn.clicked() {
                self.palette.open();
            }
            child.add_space(10.0);
            let active_section = nav::tab_section(self.active_tab);
            for &sec in &MicaSection::ALL {
                let is_active = sec == active_section;
                let (btn_r, btn_resp) = child.allocate_exact_size(vec2(40.0, 36.0), Sense::click());
                let btn_resp = btn_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(nav::section_label(sec, self.lang));
                if is_active {
                    child.painter().rect_filled(
                        btn_r,
                        CornerRadius::same(5),
                        self.theme.active_pill_fill(),
                    );
                    let bar = Rect::from_center_size(
                        pos2(btn_r.left() + 1.5, btn_r.center().y),
                        vec2(3.0, 16.0),
                    );
                    child.painter().rect_filled(bar, CornerRadius::same(2), self.theme.accent);
                } else if btn_resp.hovered() {
                    child.painter().rect_filled(
                        btn_r,
                        CornerRadius::same(5),
                        self.theme.hover_fill(),
                    );
                }
                let ic_color = if is_active {
                    self.theme.accent
                } else if btn_resp.hovered() {
                    self.theme.text_primary()
                } else {
                    self.theme.text_secondary()
                };
                crate::icons::draw_by_name(
                    child.painter(),
                    Rect::from_center_size(btn_r.center(), Vec2::splat(16.0)),
                    nav::section_icon(sec),
                    ic_color,
                );
                if btn_resp.clicked() {
                    if let Some(&first_tab) = nav::section_tabs(sec).first() {
                        self.set_active_tab(first_tab);
                    }
                }
            }
            return;
        }

        let w = 228.0;
        let (panel_rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());

        let inner = Rect::from_min_max(
            pos2(panel_rect.left() + 12.0, panel_rect.top() + 8.0),
            pos2(panel_rect.right() - 12.0, panel_rect.bottom() - 16.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::LEFT)),
        );

        // Fluent search box opening quick filter across ALL 25 tools.
        let search_placeholder = if matches!(self.lang, Lang::Ru) {
            "Найти параметр"
        } else {
            "Find a setting"
        };
        let search_resp = crate::widgets::glass_search_input(
            &mut child,
            &self.theme,
            &mut self.sidebar_query,
            search_placeholder,
            None,
            inner.width(),
        );
        let _ = search_resp;
        child.add_space(14.0);

        let active_section = nav::tab_section(self.active_tab);
        let query = self.sidebar_query.trim().to_owned();
        let mut clicked_tab: Option<TabId> = None;

        let footer_h = 68.0;
        let nav_h = (child.available_height() - footer_h).max(120.0);
        ScrollArea::vertical()
            .id_salt("mica_nav_scroll")
            .max_height(nav_h)
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                if !query.is_empty() {
                    let hits = nav::filter_items(&query, self.lang);
                    if hits.is_empty() {
                        ui.add_space(14.0);
                        ui.label(
                            egui::RichText::new(if matches!(self.lang, Lang::Ru) {
                                "Ничего не найдено"
                            } else {
                                "No results"
                            })
                            .font(fonts::regular(12.5))
                            .color(self.theme.text_muted()),
                        );
                    } else {
                        for item in hits {
                            let mut hsh = DefaultHasher::new();
                            item.id.hash(&mut hsh);
                            if render_mica_nav_item(
                                ui,
                                &self.theme,
                                hsh.finish(),
                                nav::tab_short_label(item.id, self.lang),
                                item.icon_name,
                                item.id == self.active_tab,
                            )
                            .clicked()
                            {
                                clicked_tab = Some(item.id);
                            }
                        }
                    }
                } else {
                    // Calm 6-row Windows 11 navigation rail (ZERO padlock spam!).
                    for &sec in &MicaSection::ALL {
                        let is_active = sec == active_section;
                        let mut hsh = DefaultHasher::new();
                        sec.hash(&mut hsh);
                        let label = nav::section_label(sec, self.lang);
                        let icon_name = nav::section_icon(sec);
                        if render_mica_nav_item(
                            ui,
                            &self.theme,
                            hsh.finish(),
                            label,
                            icon_name,
                            is_active,
                        )
                        .clicked()
                        {
                            if let Some(&first_tab) = nav::section_tabs(sec).first() {
                                clicked_tab = Some(first_tab);
                            }
                        }
                    }
                }
            });

        if let Some(tab) = clicked_tab {
            self.set_active_tab(tab);
            if !query.is_empty() {
                self.sidebar_query.clear();
            }
        }

        // Compact PC identity footer (hostname, mode, uptime — ZERO middle dots!).
        let footer_top = inner.bottom() - footer_h + 10.0;
        child.painter().line_segment(
            [pos2(inner.left() + 6.0, footer_top), pos2(inner.right() - 6.0, footer_top)],
            Stroke::new(1.0, self.theme.divider()),
        );
        let footer_rect = Rect::from_min_max(
            pos2(inner.left() + 8.0, footer_top + 10.0),
            pos2(inner.right() - 8.0, inner.bottom()),
        );
        let mut f_ui = child.new_child(
            egui::UiBuilder::new()
                .max_rect(footer_rect)
                .layout(Layout::top_down(Align::LEFT)),
        );
        f_ui.spacing_mut().item_spacing.y = 2.0;
        f_ui.label(
            egui::RichText::new(&self.hostname)
                .font(fonts::mono(11.8))
                .color(self.theme.text_primary()),
        );
        let mode_label = if self.is_elevated {
            if matches!(self.lang, Lang::Ru) { "Администратор" } else { "Administrator" }
        } else if matches!(self.lang, Lang::Ru) {
            "Обычный режим"
        } else {
            "Standard mode"
        };
        f_ui.label(
            egui::RichText::new(mode_label)
                .font(fonts::regular(11.5))
                .color(self.theme.text_secondary()),
        );
        if let Some(snap) = &self.latest_metrics {
            if let Some(secs) = snap.uptime_secs {
                let mins = secs / 60;
                let hrs = mins / 60;
                let rem = mins % 60;
                let uptime_txt = if matches!(self.lang, Lang::Ru) {
                    format!("Аптайм {hrs} ч {rem} м")
                } else {
                    format!("Uptime {hrs}h {rem}m")
                };
                f_ui.label(
                    egui::RichText::new(uptime_txt)
                        .font(fonts::regular(11.5))
                        .color(self.theme.text_muted()),
                );
            }
        }
    }

    fn render_toasts(&mut self, ctx: &Context) {
        let now = Instant::now();
        self.toasts
            .retain(|t| now.duration_since(t.created_at).as_secs_f32() < t.ttl_secs);
        if self.toasts.is_empty() {
            return;
        }
        let mut dismissed_ids = Vec::new();
        egui::Area::new(egui::Id::new("mica_toast_stack"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -24.0))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for toast in self.toasts.iter().rev() {
                    let msg = if toast.body.is_empty() {
                        toast.title.clone()
                    } else {
                        format!("{} — {}", toast.title, toast.body)
                    };
                    if toast_card(ui, &self.theme, &msg, toast.tone) {
                        dismissed_ids.push(toast.id);
                    }
                }
            });
        if !dismissed_ids.is_empty() {
            self.toasts.retain(|t| !dismissed_ids.contains(&t.id));
        }
    }

    fn render_perf_hud(&self, ctx: &Context) {
        if !self.settings.show_perf_hud {
            return;
        }
        egui::Area::new(egui::Id::new("mica_perf_hud"))
            .order(egui::Order::Foreground)
            .anchor(Align2::LEFT_BOTTOM, vec2(18.0, -14.0))
            .show(ctx, |ui| {
                let text = format!(
                    "{:.0} FPS  {:.1} ms  RAM {:.0} MB",
                    self.smooth_fps, self.smooth_frame_ms, self.ram_mb
                );
                let g = ui
                    .painter()
                    .layout_no_wrap(text, fonts::mono(11.0), self.theme.text_primary());
                let (rect, _) = ui.allocate_exact_size(g.size() + vec2(18.0, 10.0), Sense::hover());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(6),
                    self.theme.glass_fill(GlassElevation::Modal, 0.0),
                );
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(6),
                    Stroke::new(1.0, self.theme.outer_border(GlassElevation::Modal)),
                    StrokeKind::Inside,
                );
                ui.painter().galley(rect.center() - g.size() * 0.5, g, self.theme.text_primary());
            });
    }
}

impl eframe::App for WiScriptsNativeApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let bg = self.theme.window_base_bg();
        [
            bg.r() as f32 / 255.0,
            bg.g() as f32 / 255.0,
            bg.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = (now - self.last_frame_time).as_secs_f32().clamp(0.001, 0.25);
        self.last_frame_time = now;
        let inst_ms = dt * 1000.0;
        self.smooth_frame_ms = self.smooth_frame_ms * 0.9 + inst_ms * 0.1;
        self.smooth_fps = (1000.0 / self.smooth_frame_ms.max(0.5)).clamp(1.0, 240.0);

        self.drain_background_channels();
        if let Some((title, body, is_err)) =
            self.updater
                .tick(self.settings.auto_check_updates, matches!(self.lang, Lang::Ru))
        {
            self.push_toast(
                title,
                body,
                if is_err {
                    BadgeTone::Danger
                } else {
                    BadgeTone::Info
                },
            );
        }
        self.sync_theme_from_settings();
        self.theme.pointer_pos = ctx.input(|i| i.pointer.hover_pos());

        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            self.palette.toggle();
        }

        let transitioning = self.theme.tick(dt);
        self.theme.apply_egui_visuals(ctx);

        // Apply Windows 11 DWM rounded corners, dark mode & Mica/Acrylic material.
        let is_dark = self.theme.mode.is_dark();
        if self.dwm_dirty
            || self.last_dwm_dark != is_dark
            || self.last_dwm_backdrop != self.theme.backdrop_mode
        {
            dwm::apply_for_window(frame, is_dark, self.theme.backdrop_mode, true, false);
            self.dwm_dirty = false;
            self.last_dwm_dark = is_dark;
            self.last_dwm_backdrop = self.theme.backdrop_mode;
        }

        // 1. Calm Windows 11 Pure Mica Alt WGSL backdrop across the entire window.
        let screen_rect = ctx.screen_rect();
        glass::paint_aurora_backdrop(
            &ctx.layer_painter(egui::LayerId::background()),
            screen_rect,
            &self.theme,
            self.shader_ready,
        );

        // 2. Shell layout: 40px Titlebar + Split (228px 6-row Nav Rail | Generous Content Area).
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                // Top 40px native-style titlebar.
                let theme_tip = if self.theme.mode.is_dark() {
                    if matches!(self.lang, Lang::Ru) { "Светлая тема" } else { "Light theme" }
                } else if matches!(self.lang, Lang::Ru) {
                    "Тёмная тема"
                } else {
                    "Dark theme"
                };
                let tb_action = render_mica_titlebar(
                    ui,
                    &self.theme,
                    MicaTitlebarConfig {
                        app_title: "WiScripts",
                        version_label: if cfg!(debug_assertions) {
                            "dev"
                        } else {
                            ""
                        },
                        brand_icon: self.brand_icon.as_ref(),
                        theme_tooltip: theme_tip,
                    },
                );
                match tb_action {
                    TitlebarAction::ToggleTheme => {
                        self.apply_palette_action(PaletteAction::ToggleTheme);
                    }
                    TitlebarAction::ToggleLang => {
                        self.apply_palette_action(PaletteAction::ToggleLang);
                    }
                    TitlebarAction::OpenCommandPalette => {
                        self.palette.toggle();
                    }
                    _ => {}
                }

                // Body row: Sidebar rail + scrollable main content area.
                let body_rect = ui.available_rect_before_wrap();
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(body_rect)
                        .layout(Layout::left_to_right(Align::TOP)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        self.render_sidebar(ui);

                        // Main content stage with generous Fluent 2 padding.
                        let stage_rect = ui.available_rect_before_wrap();
                        let content_rect = Rect::from_min_max(
                            pos2(stage_rect.left() + 34.0, stage_rect.top() + 8.0),
                            pos2(stage_rect.right() - 40.0, stage_rect.bottom() - 16.0),
                        );

                        let mut nav_request = None;
                        let mut dirty_request = false;
                        let mut dwm_request = false;
                        let mut relaunch_request = false;
                        let mut update_cmd_request = None;

                        ui.allocate_new_ui(
                            egui::UiBuilder::new()
                                .max_rect(content_rect)
                                .layout(Layout::top_down(Align::LEFT)),
                            |ui| {
                                self.render_update_banner(ui);
                                let sec = nav::tab_section(self.active_tab);
                                let tabs = nav::section_tabs(sec);

                                // Render category title + WinUI 3 SelectorBar ONLY for multi-tool sections.
                                // (Overview renders its own hero bar.)
                                if tabs.len() > 1 {
                                    let sec_title = nav::section_label(sec, self.lang);
                                    page_title_bar(ui, &self.theme, sec_title, None, |ui| {
                                        let lbl = if matches!(self.lang, Lang::Ru) {
                                            "Поиск"
                                        } else {
                                            "Search"
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    egui::RichText::new(format!("{lbl}  Ctrl+K"))
                                                        .font(fonts::regular(12.0))
                                                        .color(self.theme.text_secondary()),
                                                )
                                                .fill(self.theme.button_fill())
                                                .stroke(Stroke::new(1.0, self.theme.button_border()))
                                                .corner_radius(CornerRadius::same(4)),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            self.palette.open();
                                        }
                                    });
                                    ui.add_space(10.0);

                                    let labels: Vec<&str> = tabs
                                        .iter()
                                        .map(|&t| nav::tab_short_label(t, self.lang))
                                        .collect();
                                    let mut sel_idx =
                                        tabs.iter().position(|&t| t == self.active_tab).unwrap_or(0);
                                    let bar_id = format!("mica_sel_{:?}", sec);
                                    if selector_bar(ui, &self.theme, &bar_id, &labels, &mut sel_idx)
                                    {
                                        if let Some(&next) = tabs.get(sel_idx) {
                                            nav_request = Some(next);
                                        }
                                    }
                                    ui.add_space(16.0);
                                }

                                // Subtle enter rise on tab switch.
                                let tab_age = self.tab_anim_start.elapsed().as_secs_f32();
                                let enter_off = if self.theme.reduced_motion || tab_age > 0.22 {
                                    0.0
                                } else {
                                    let t = (tab_age / 0.20).clamp(0.0, 1.0);
                                    (1.0 - t) * (1.0 - t) * 5.0
                                };
                                if enter_off > 0.1 {
                                    ui.add_space(enter_off);
                                }

                                ScrollArea::vertical()
                                    .id_salt(("mica_view_scroll", self.active_tab))
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.spacing_mut().item_spacing.y = 8.0;

                                        let mut view_ctx = ViewContext {
                                            theme: &mut self.theme,
                                            lang: &mut self.lang,
                                            settings: &mut self.settings,
                                            is_elevated: self.is_elevated,
                                            shader_ready: self.shader_ready,
                                            fps: self.smooth_fps,
                                            frame_ms: self.smooth_frame_ms,
                                            ram_mb: self.ram_mb,
                                            app_version: APP_VERSION,
                                            metrics_collector: &self.metrics_collector,
                                            latest_metrics: self.latest_metrics.as_ref(),
                                            metrics_history: &self.metrics_history,
                                            event_tx: &self.event_tx,
                                            recent_events: &self.recent_events,
                                            active_tab: self.active_tab,
                                            navigate_to: None,
                                            settings_dirty: false,
                                            apply_dwm: false,
                                            relaunch_admin: false,
                                            update_snapshot: self.updater.snapshot(),
                                            update_cmd: None,
                                            toasts: &mut self.toasts,
                                            next_toast_id: &mut self.next_toast_id,
                                        };
                                        self.views.render_active(
                                            self.active_tab,
                                            ui,
                                            &mut view_ctx,
                                        );
                                        if view_ctx.navigate_to.is_some() {
                                            nav_request = view_ctx.navigate_to;
                                        }
                                        dirty_request = view_ctx.settings_dirty;
                                        dwm_request = view_ctx.apply_dwm;
                                        relaunch_request = view_ctx.relaunch_admin;
                                        update_cmd_request = view_ctx.update_cmd;
                                        ui.add_space(20.0);
                                    });
                            },
                        );

                        if let Some(next_tab) = nav_request {
                            self.set_active_tab(next_tab);
                        }
                        if dirty_request {
                            self.sync_theme_from_settings();
                            self.mark_settings_dirty();
                        }
                        if dwm_request {
                            self.dwm_dirty = true;
                        }
                        if relaunch_request {
                            self.apply_palette_action(PaletteAction::RelaunchAdmin);
                        }
                        if let Some(cmd) = update_cmd_request {
                            self.updater.handle_command(cmd);
                        }
                    },
                );
            });

        // 3. Overlays: Command Palette, Toasts, Perf HUD, Frameless Resize Handles.
        if let Some(action) = self
            .palette
            .show(ctx, &self.theme, self.lang, self.is_elevated)
        {
            self.apply_palette_action(action);
        }
        self.render_update_notes_modal(ctx);
        self.render_toasts(ctx);
        self.render_perf_hud(ctx);
        apply_frameless_resize_handles(ctx);

        self.flush_debounced_settings();

        // 4. Adaptive repaint pacing.
        let tab_animating = self.tab_anim_start.elapsed().as_secs_f32() < 0.25;
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let interacting = ctx.input(|i| {
            i.pointer.any_down()
                || i.pointer.velocity().length_sq() > 2.0
                || i.smooth_scroll_delta.length_sq() > 0.1
                || !i.events.is_empty()
        });
        if minimized || !focused {
            ctx.request_repaint_after(Duration::from_millis(1000));
        } else if transitioning || tab_animating || interacting {
            let active_fps = self.settings.target_fps_active.clamp(30, 144) as f32;
            ctx.request_repaint_after(Duration::from_secs_f32(1.0 / active_fps));
        } else {
            let idle_fps = self.settings.target_fps_idle.clamp(5, 30) as f32;
            ctx.request_repaint_after(Duration::from_secs_f32(1.0 / idle_fps));
        }

        let _ = Icon::Info;
    }

    fn on_exit(&mut self) {
        self.settings.sanitize();
        let _ = self.settings.save();
    }
}

fn load_brand_icon_texture(ctx: &Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../../src-tauri/icons/64x64.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("wiscripts_brand_icon", color_image, TextureOptions::LINEAR))
}

fn map_backdrop(mode: &str) -> BackdropMode {
    match mode {
        "acrylic" => BackdropMode::Acrylic,
        "mica" => BackdropMode::Mica,
        "mica_alt" => BackdropMode::MicaAlt,
        _ => BackdropMode::MicaAlt,
    }
}

fn spawn_telemetry_worker(collector: Arc<Mutex<MetricsCollector>>, tx: Sender<MetricsSnapshot>) {
    let _ = std::thread::Builder::new()
        .name("wiscripts-telemetry".to_owned())
        .spawn(move || {
            let mut tick: u64 = 0;
            loop {
                let res = if tick % 4 == 0 {
                    backend::fetch_metrics_snapshot_with_temps(&collector)
                } else {
                    backend::fetch_metrics_snapshot(&collector)
                };
                if let Ok(snap) = res {
                    if tx.send(snap).is_err() {
                        break;
                    }
                }
                tick = tick.wrapping_add(1);
                std::thread::sleep(Duration::from_millis(1500));
            }
        });
}

#[cfg(windows)]
fn query_process_ram_mb() -> f32 {
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    let mut counters = ProcessMemoryCounters {
        cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
        ..Default::default()
    };
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    if ok != 0 {
        counters.working_set_size as f32 / (1024.0 * 1024.0)
    } else {
        0.0
    }
}

#[cfg(not(windows))]
fn query_process_ram_mb() -> f32 {
    0.0
}
