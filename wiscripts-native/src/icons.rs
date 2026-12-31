//! Procedural Lucide-style vector icon library rendered via `egui::Painter`.
//!
//! Every icon is defined on a normalized `24x24` coordinate grid so strokes stay
//! razor-sharp at every DPI scale factor with zero bitmap assets or allocations.

use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

/// Semantic icon identifier covering all 25 navigation tabs and common UI actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    // 25 Navigation Tabs
    Dashboard,
    Terminal,
    Volume,
    Cpu,
    Zap,
    Layers,
    ShieldCheck,
    Thermometer,
    Sliders,
    Package,
    Trash,
    Sparkles,
    Eraser,
    FolderSearch,
    Power,
    Clock,
    ShieldAlert,
    Globe,
    HardDrive,
    Activity,
    FileCode,
    KeyRound,
    RotateCcw,
    History,
    Settings,
    // Extra & UI Actions
    Search,
    Shield,
    Memory,
    Flame,
    Check,
    AlertCircle,
    AlertTriangle,
    Info,
    X,
    ChevronRight,
    ChevronDown,
    ChevronLeft,
    Refresh,
    Play,
    Stop,
    Sun,
    Moon,
    Lock,
    Pin,
    Copy,
    Folder,
    Download,
    ExternalLink,
    Maximize,
    Restore,
    Minimize,
    Plus,
    Minus,
    Battery,
    Wifi,
    Command,
    ArrowUp,
    ArrowDown,
    ArrowRight,
    Star,
    Eye,
    Save,
}

impl Icon {
    /// Parses an icon name string (accepts `snake_case`, `kebab-case`, or Lucide PascalCase).
    pub fn from_name(name: &str) -> Icon {
        match name {
            "dashboard" | "layout_dashboard" | "layout-dashboard" | "LayoutDashboard" => {
                Icon::Dashboard
            }
            "terminal" | "Terminal" | "script_runner" => Icon::Terminal,
            "volume" | "volume_2" | "volume-2" | "Volume2" | "audio" | "audio_manager" => {
                Icon::Volume
            }
            "cpu" | "Cpu" | "governor" => Icon::Cpu,
            "zap" | "Zap" | "gaming_latency" | "lightning" => Icon::Zap,
            "layers" | "Layers" | "smart_ram" => Icon::Layers,
            "shield_check" | "shield-check" | "ShieldCheck" | "network_shield" => Icon::ShieldCheck,
            "thermometer" | "Thermometer" | "hardware_health" | "temp" => Icon::Thermometer,
            "sliders" | "Sliders" | "optimization" | "sliders-horizontal" => Icon::Sliders,
            "package" | "Package" | "package_manager" => Icon::Package,
            "trash" | "trash_2" | "trash-2" | "Trash2" | "app_uninstaller" => Icon::Trash,
            "sparkles" | "Sparkles" | "presets" => Icon::Sparkles,
            "eraser" | "Eraser" | "system_cleaner" | "cleaner" | "broom" => Icon::Eraser,
            "folder_search" | "folder-search" | "FolderSearch" | "storage_utilities" => {
                Icon::FolderSearch
            }
            "power" | "Power" | "startup" => Icon::Power,
            "clock" | "Clock" | "scheduler" => Icon::Clock,
            "shield_alert" | "shield-alert" | "ShieldAlert" | "autoruns" => Icon::ShieldAlert,
            "globe" | "Globe" | "dns_context" | "network" => Icon::Globe,
            "hard_drive" | "hard-drive" | "HardDrive" | "driver_backup" | "disk" => Icon::HardDrive,
            "activity" | "Activity" | "diagnostics" => Icon::Activity,
            "file_code" | "file-code" | "FileCode" | "odt" => Icon::FileCode,
            "key_round" | "key-round" | "KeyRound" | "key" | "activation" => Icon::KeyRound,
            "rotate_ccw" | "rotate-ccw" | "RotateCcw" | "restore_points" => Icon::RotateCcw,
            "history" | "History" | "state_engine" => Icon::History,
            "settings" | "Settings" | "cog" => Icon::Settings,
            "search" | "Search" => Icon::Search,
            "shield" | "Shield" => Icon::Shield,
            "memory" | "ram" | "MemoryStick" => Icon::Memory,
            "flame" | "Flame" | "fire" => Icon::Flame,
            "check" | "Check" => Icon::Check,
            "alert" | "alert_circle" | "alert-circle" | "AlertCircle" => Icon::AlertCircle,
            "alert_triangle" | "alert-triangle" | "AlertTriangle" | "warning" => {
                Icon::AlertTriangle
            }
            "info" | "Info" => Icon::Info,
            "x" | "X" | "close" => Icon::X,
            "chevron_right" | "chevron-right" | "ChevronRight" => Icon::ChevronRight,
            "chevron_down" | "chevron-down" | "ChevronDown" => Icon::ChevronDown,
            "chevron_left" | "chevron-left" | "ChevronLeft" => Icon::ChevronLeft,
            "refresh" | "refresh_cw" | "refresh-cw" | "RefreshCw" => Icon::Refresh,
            "play" | "Play" => Icon::Play,
            "stop" | "square" | "Square" => Icon::Stop,
            "sun" | "Sun" => Icon::Sun,
            "moon" | "Moon" => Icon::Moon,
            "lock" | "Lock" => Icon::Lock,
            "pin" | "Pin" => Icon::Pin,
            "copy" | "Copy" => Icon::Copy,
            "folder" | "Folder" => Icon::Folder,
            "download" | "Download" => Icon::Download,
            "external_link" | "external-link" | "ExternalLink" => Icon::ExternalLink,
            "maximize" | "Maximize" => Icon::Maximize,
            "restore" | "Restore" => Icon::Restore,
            "minimize" | "Minimize" => Icon::Minimize,
            "plus" | "Plus" => Icon::Plus,
            "minus" | "Minus" => Icon::Minus,
            "battery" | "Battery" => Icon::Battery,
            "wifi" | "Wifi" => Icon::Wifi,
            "command" | "Command" => Icon::Command,
            "arrow_up" | "arrow-up" => Icon::ArrowUp,
            "arrow_down" | "arrow-down" => Icon::ArrowDown,
            "arrow_right" | "arrow-right" => Icon::ArrowRight,
            "star" | "Star" => Icon::Star,
            "eye" | "Eye" => Icon::Eye,
            "save" | "Save" => Icon::Save,
            _ => Icon::Sparkles,
        }
    }
}

/// Helper mapping normalized `24x24` icon coordinates into `rect`.
#[derive(Clone, Copy)]
struct IconCanvas<'a> {
    p: &'a Painter,
    origin: Pos2,
    scale: f32,
    stroke: Stroke,
}

impl<'a> IconCanvas<'a> {
    #[inline]
    fn new(p: &'a Painter, rect: Rect, color: Color32, stroke_width: f32) -> Self {
        let side = rect.width().min(rect.height());
        let origin = pos2(
            rect.center().x - side * 0.5,
            rect.center().y - side * 0.5,
        );
        let scale = side / 24.0;
        let sw = (stroke_width * scale).max(1.0);
        Self {
            p,
            origin,
            scale,
            stroke: Stroke::new(sw, color),
        }
    }

    #[inline]
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.origin.x + x * self.scale, self.origin.y + y * self.scale)
    }

    #[inline]
    fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.p
            .line_segment([self.pt(x1, y1), self.pt(x2, y2)], self.stroke);
    }

    #[inline]
    fn poly(&self, pts: &[(f32, f32)]) {
        let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.p.add(Shape::line(mapped, self.stroke));
    }

    #[inline]
    fn closed_poly(&self, pts: &[(f32, f32)]) {
        let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        self.p.add(Shape::closed_line(mapped, self.stroke));
    }

    #[inline]
    fn rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let rect = Rect::from_min_size(self.pt(x, y), vec2(w * self.scale, h * self.scale));
        let cr = CornerRadius::same((r * self.scale).round().clamp(0.0, 255.0) as u8);
        self.p.rect_stroke(rect, cr, self.stroke, StrokeKind::Middle);
    }

    #[inline]
    fn circle(&self, cx: f32, cy: f32, r: f32) {
        self.p.circle_stroke(self.pt(cx, cy), r * self.scale, self.stroke);
    }

    #[inline]
    fn dot(&self, cx: f32, cy: f32, r: f32) {
        let radius = (r * self.scale).max(self.stroke.width * 0.56);
        self.p
            .circle_filled(self.pt(cx, cy), radius, self.stroke.color);
    }

    #[inline]
    fn arc(&self, cx: f32, cy: f32, r: f32, start_deg: f32, end_deg: f32, steps: usize) {
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let a = (start_deg + (end_deg - start_deg) * t).to_radians();
            pts.push(self.pt(cx + r * a.cos(), cy + r * a.sin()));
        }
        self.p.add(Shape::line(pts, self.stroke));
    }
}

/// Draws a procedural vector icon centered in `rect` with stroke width `1.85` (normalized to 24px).
pub fn draw(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    draw_stroke(painter, rect, icon, color, 1.85);
}

/// Convenience helper: looks up an icon by string name and renders it inside `rect`.
pub fn draw_by_name(painter: &Painter, rect: Rect, name: &str, color: Color32) {
    draw(painter, rect, Icon::from_name(name), color);
}

/// Convenience helper: renders an icon inside a square widget slot of `size` logical pixels.
pub fn widget(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        draw(ui.painter(), rect, icon, color);
    }
    resp
}

/// Draws an icon with a custom normalized stroke weight (default Lucide weight is `1.85`).
pub fn draw_stroke(
    painter: &Painter,
    rect: Rect,
    icon: Icon,
    color: Color32,
    stroke_width: f32,
) {
    let c = IconCanvas::new(painter, rect, color, stroke_width);
    match icon {
        Icon::Dashboard => {
            c.rect(3.0, 3.0, 7.0, 9.0, 1.8);
            c.rect(14.0, 3.0, 7.0, 5.0, 1.8);
            c.rect(14.0, 12.0, 7.0, 9.0, 1.8);
            c.rect(3.0, 16.0, 7.0, 5.0, 1.8);
        }
        Icon::Terminal => {
            c.rect(2.5, 3.5, 19.0, 17.0, 2.5);
            c.poly(&[(6.5, 9.0), (10.5, 12.0), (6.5, 15.0)]);
            c.line(12.5, 15.0, 17.0, 15.0);
        }
        Icon::Volume => {
            c.closed_poly(&[
                (11.0, 5.0),
                (6.0, 9.0),
                (2.5, 9.0),
                (2.5, 15.0),
                (6.0, 15.0),
                (11.0, 19.0),
            ]);
            c.arc(11.5, 12.0, 4.5, -48.0, 48.0, 10);
            c.arc(11.5, 12.0, 8.5, -52.0, 52.0, 14);
        }
        Icon::Cpu => {
            c.rect(6.0, 6.0, 12.0, 12.0, 2.0);
            c.rect(9.5, 9.5, 5.0, 5.0, 0.8);
            for p in [9.0, 12.0, 15.0] {
                c.line(p, 2.5, p, 6.0);
                c.line(p, 18.0, p, 21.5);
                c.line(2.5, p, 6.0, p);
                c.line(18.0, p, 21.5, p);
            }
        }
        Icon::Zap => {
            c.closed_poly(&[
                (13.0, 2.5),
                (4.0, 14.0),
                (11.5, 14.0),
                (10.5, 21.5),
                (20.0, 10.0),
                (12.5, 10.0),
            ]);
        }
        Icon::Layers => {
            c.closed_poly(&[(12.0, 3.0), (2.5, 8.0), (12.0, 13.0), (21.5, 8.0)]);
            c.poly(&[(2.5, 12.5), (12.0, 17.5), (21.5, 12.5)]);
            c.poly(&[(2.5, 16.5), (12.0, 21.5), (21.5, 16.5)]);
        }
        Icon::Shield | Icon::ShieldCheck | Icon::ShieldAlert => {
            c.closed_poly(&[
                (12.0, 2.5),
                (4.0, 6.0),
                (4.0, 11.8),
                (6.0, 17.0),
                (12.0, 21.5),
                (18.0, 17.0),
                (20.0, 11.8),
                (20.0, 6.0),
            ]);
            if icon == Icon::ShieldCheck {
                c.poly(&[(8.5, 12.2), (11.0, 14.7), (15.8, 9.6)]);
            } else if icon == Icon::ShieldAlert {
                c.line(12.0, 8.0, 12.0, 13.0);
                c.dot(12.0, 16.2, 0.9);
            }
        }
        Icon::Thermometer => {
            c.arc(12.0, 5.0, 2.5, 180.0, 360.0, 10);
            c.line(9.5, 5.0, 9.5, 14.3);
            c.line(14.5, 5.0, 14.5, 14.3);
            c.arc(12.0, 17.2, 4.0, -52.0, 232.0, 16);
            c.line(12.0, 8.5, 12.0, 15.8);
            c.dot(12.0, 17.2, 1.8);
        }
        Icon::Sliders => {
            c.line(4.0, 6.0, 10.0, 6.0);
            c.line(14.0, 6.0, 20.0, 6.0);
            c.circle(12.0, 6.0, 2.0);
            c.line(4.0, 12.0, 6.0, 12.0);
            c.line(10.0, 12.0, 20.0, 12.0);
            c.circle(8.0, 12.0, 2.0);
            c.line(4.0, 18.0, 14.0, 18.0);
            c.line(18.0, 18.0, 20.0, 18.0);
            c.circle(16.0, 18.0, 2.0);
        }
        Icon::Package => {
            c.closed_poly(&[
                (12.0, 2.5),
                (20.5, 7.2),
                (20.5, 16.8),
                (12.0, 21.5),
                (3.5, 16.8),
                (3.5, 7.2),
            ]);
            c.poly(&[(3.5, 7.2), (12.0, 12.0), (20.5, 7.2)]);
            c.line(12.0, 12.0, 12.0, 21.5);
            c.line(7.5, 4.9, 16.2, 9.7);
        }
        Icon::Trash => {
            c.line(3.5, 6.0, 20.5, 6.0);
            c.poly(&[(8.5, 6.0), (9.5, 3.0), (14.5, 3.0), (15.5, 6.0)]);
            c.poly(&[(5.5, 6.0), (6.8, 20.5), (17.2, 20.5), (18.5, 6.0)]);
            c.line(10.0, 10.5, 10.3, 16.5);
            c.line(14.0, 10.5, 13.7, 16.5);
        }
        Icon::Sparkles => {
            // Primary 4-point star
            c.closed_poly(&[
                (11.0, 2.5),
                (13.0, 8.8),
                (19.5, 11.0),
                (13.0, 13.2),
                (11.0, 19.5),
                (9.0, 13.2),
                (2.5, 11.0),
                (9.0, 8.8),
            ]);
            // Accent mini sparkle
            c.line(19.0, 3.0, 19.0, 6.5);
            c.line(17.25, 4.75, 20.75, 4.75);
            c.dot(18.8, 19.0, 1.1);
        }
        Icon::Eraser => {
            c.closed_poly(&[
                (16.0, 3.0),
                (21.0, 8.0),
                (11.0, 18.0),
                (6.0, 18.0),
                (3.0, 15.0),
                (6.0, 12.0),
            ]);
            c.line(11.0, 7.0, 16.5, 12.5);
            c.line(6.0, 21.0, 21.0, 21.0);
        }
        Icon::FolderSearch => {
            c.poly(&[
                (10.0, 19.5),
                (3.0, 19.5),
                (3.0, 6.5),
                (4.0, 5.0),
                (9.5, 5.0),
                (11.5, 7.5),
                (20.0, 7.5),
                (21.0, 8.5),
                (21.0, 11.5),
            ]);
            c.circle(16.0, 15.5, 3.2);
            c.line(18.3, 17.8, 21.0, 20.5);
        }
        Icon::Power => {
            c.line(12.0, 2.8, 12.0, 11.5);
            c.arc(12.0, 12.5, 7.8, -55.0, 235.0, 20);
        }
        Icon::Clock => {
            c.circle(12.0, 12.0, 9.0);
            c.poly(&[(12.0, 6.5), (12.0, 12.0), (15.8, 14.5)]);
        }
        Icon::Globe => {
            c.circle(12.0, 12.0, 9.0);
            c.line(3.2, 12.0, 20.8, 12.0);
            c.line(5.2, 7.5, 18.8, 7.5);
            c.line(5.2, 16.5, 18.8, 16.5);
            c.arc(17.0, 12.0, 10.5, 122.0, 238.0, 14);
            c.arc(7.0, 12.0, 10.5, -58.0, 58.0, 14);
        }
        Icon::HardDrive => {
            c.rect(2.5, 5.5, 19.0, 13.0, 2.6);
            c.line(2.5, 13.0, 21.5, 13.0);
            c.dot(6.8, 15.8, 1.0);
            c.dot(10.5, 15.8, 1.0);
            c.line(14.5, 15.8, 18.0, 15.8);
        }
        Icon::Activity => {
            c.poly(&[
                (2.5, 12.0),
                (6.5, 12.0),
                (9.2, 4.0),
                (14.2, 20.0),
                (17.2, 12.0),
                (21.5, 12.0),
            ]);
        }
        Icon::FileCode => {
            c.closed_poly(&[
                (6.0, 2.5),
                (14.5, 2.5),
                (19.0, 7.0),
                (19.0, 21.5),
                (6.0, 21.5),
            ]);
            c.poly(&[(14.0, 2.5), (14.0, 7.5), (19.0, 7.5)]);
            c.poly(&[(10.2, 12.0), (8.0, 14.5), (10.2, 17.0)]);
            c.poly(&[(14.2, 12.0), (16.4, 14.5), (14.2, 17.0)]);
        }
        Icon::KeyRound => {
            c.circle(8.2, 15.2, 4.6);
            c.line(11.6, 11.8, 20.2, 3.2);
            c.line(17.0, 6.4, 20.0, 9.4);
            c.line(14.6, 8.8, 16.8, 11.0);
        }
        Icon::RotateCcw => {
            c.arc(12.0, 12.0, 8.5, -135.0, 175.0, 22);
            c.poly(&[(3.5, 4.2), (3.5, 9.5), (8.8, 9.5)]);
        }
        Icon::History => {
            c.arc(12.0, 12.0, 8.5, -135.0, 180.0, 22);
            c.poly(&[(3.5, 4.2), (3.5, 9.5), (8.8, 9.5)]);
            c.poly(&[(12.0, 7.0), (12.0, 12.0), (15.5, 14.5)]);
        }
        Icon::Settings => {
            c.circle(12.0, 12.0, 3.3);
            c.circle(12.0, 12.0, 7.2);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                c.line(
                    12.0 + 7.2 * a.cos(),
                    12.0 + 7.2 * a.sin(),
                    12.0 + 10.0 * a.cos(),
                    12.0 + 10.0 * a.sin(),
                );
            }
        }
        Icon::Search => {
            c.circle(10.3, 10.3, 6.8);
            c.line(15.3, 15.3, 20.5, 20.5);
        }
        Icon::Memory => {
            c.rect(2.5, 7.0, 19.0, 10.0, 1.8);
            for x in [6.5, 11.0, 15.5] {
                c.rect(x, 9.5, 2.2, 4.5, 0.5);
            }
            for x in [5.5, 9.0, 12.5, 16.0, 18.5] {
                c.line(x, 17.0, x, 20.0);
            }
        }
        Icon::Flame => {
            c.closed_poly(&[
                (12.2, 2.5),
                (16.0, 6.8),
                (18.5, 10.8),
                (18.5, 15.0),
                (16.0, 19.5),
                (12.0, 21.2),
                (8.0, 19.5),
                (5.5, 15.0),
                (6.0, 11.0),
                (8.0, 9.0),
                (9.2, 12.0),
                (10.8, 8.2),
            ]);
        }
        Icon::Check => {
            c.poly(&[(4.5, 12.5), (9.5, 17.5), (19.5, 6.5)]);
        }
        Icon::AlertCircle => {
            c.circle(12.0, 12.0, 9.0);
            c.line(12.0, 7.5, 12.0, 13.0);
            c.dot(12.0, 16.5, 1.0);
        }
        Icon::AlertTriangle => {
            c.closed_poly(&[(12.0, 3.0), (21.2, 19.5), (2.8, 19.5)]);
            c.line(12.0, 9.2, 12.0, 13.8);
            c.dot(12.0, 16.8, 0.95);
        }
        Icon::Info => {
            c.circle(12.0, 12.0, 9.0);
            c.dot(12.0, 7.8, 1.0);
            c.line(12.0, 11.2, 12.0, 16.8);
        }
        Icon::X => {
            c.line(5.5, 5.5, 18.5, 18.5);
            c.line(18.5, 5.5, 5.5, 18.5);
        }
        Icon::ChevronRight => {
            c.poly(&[(9.0, 5.5), (15.5, 12.0), (9.0, 18.5)]);
        }
        Icon::ChevronDown => {
            c.poly(&[(5.5, 9.0), (12.0, 15.5), (18.5, 9.0)]);
        }
        Icon::ChevronLeft => {
            c.poly(&[(15.0, 5.5), (8.5, 12.0), (15.0, 18.5)]);
        }
        Icon::Refresh => {
            c.arc(12.0, 12.0, 8.2, -160.0, -25.0, 12);
            c.poly(&[(19.5, 4.5), (19.5, 9.5), (14.5, 9.5)]);
            c.arc(12.0, 12.0, 8.2, 20.0, 155.0, 12);
            c.poly(&[(4.5, 19.5), (4.5, 14.5), (9.5, 14.5)]);
        }
        Icon::Play => {
            c.closed_poly(&[(6.5, 4.2), (19.5, 12.0), (6.5, 19.8)]);
        }
        Icon::Stop => {
            c.rect(5.5, 5.5, 13.0, 13.0, 2.2);
        }
        Icon::Sun => {
            c.circle(12.0, 12.0, 4.2);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                c.line(
                    12.0 + 7.2 * a.cos(),
                    12.0 + 7.2 * a.sin(),
                    12.0 + 9.6 * a.cos(),
                    12.0 + 9.6 * a.sin(),
                );
            }
        }
        Icon::Moon => {
            c.arc(12.0, 12.0, 8.5, 35.0, 295.0, 20);
            c.arc(16.0, 8.5, 7.2, 85.0, 210.0, 14);
        }
        Icon::Lock => {
            c.rect(4.5, 10.5, 15.0, 10.5, 2.2);
            c.arc(12.0, 8.0, 4.2, 180.0, 360.0, 12);
            c.line(7.8, 8.0, 7.8, 10.5);
            c.line(16.2, 8.0, 16.2, 10.5);
            c.dot(12.0, 15.6, 1.2);
        }
        Icon::Pin => {
            c.line(12.0, 14.5, 12.0, 21.5);
            c.closed_poly(&[
                (8.5, 3.5),
                (15.5, 3.5),
                (14.5, 9.5),
                (18.0, 13.5),
                (6.0, 13.5),
                (9.5, 9.5),
            ]);
        }
        Icon::Copy => {
            c.rect(9.0, 9.0, 11.5, 11.5, 2.0);
            c.poly(&[(15.0, 9.0), (15.0, 4.5), (4.5, 4.5), (4.5, 15.0), (9.0, 15.0)]);
        }
        Icon::Folder => {
            c.closed_poly(&[
                (3.0, 5.5),
                (9.5, 5.5),
                (11.5, 8.0),
                (21.0, 8.0),
                (21.0, 19.5),
                (3.0, 19.5),
            ]);
        }
        Icon::Download => {
            c.line(12.0, 3.5, 12.0, 15.2);
            c.poly(&[(7.0, 10.8), (12.0, 15.8), (17.0, 10.8)]);
            c.poly(&[(3.5, 16.5), (3.5, 20.0), (20.5, 20.0), (20.5, 16.5)]);
        }
        Icon::ExternalLink => {
            c.poly(&[
                (18.0, 13.5),
                (18.0, 20.0),
                (4.0, 20.0),
                (4.0, 6.0),
                (10.5, 6.0),
            ]);
            c.line(13.5, 4.0, 20.0, 4.0);
            c.line(20.0, 4.0, 20.0, 10.5);
            c.line(10.5, 13.5, 20.0, 4.0);
        }
        Icon::Maximize => {
            c.rect(4.5, 4.5, 15.0, 15.0, 2.0);
        }
        Icon::Restore => {
            c.rect(4.0, 8.0, 11.5, 11.5, 1.5);
            c.poly(&[(8.5, 8.0), (8.5, 4.5), (19.5, 4.5), (19.5, 15.5), (15.5, 15.5)]);
        }
        Icon::Minimize => {
            c.line(5.0, 12.5, 19.0, 12.5);
        }
        Icon::Plus => {
            c.line(12.0, 5.0, 12.0, 19.0);
            c.line(5.0, 12.0, 19.0, 12.0);
        }
        Icon::Minus => {
            c.line(5.0, 12.0, 19.0, 12.0);
        }
        Icon::Battery => {
            c.rect(2.5, 6.5, 17.0, 11.0, 2.0);
            c.line(21.5, 9.8, 21.5, 14.2);
            c.line(6.5, 10.0, 6.5, 14.0);
            c.line(10.0, 10.0, 10.0, 14.0);
        }
        Icon::Wifi => {
            c.arc(12.0, 18.0, 13.5, -135.0, -45.0, 16);
            c.arc(12.0, 18.0, 9.0, -135.0, -45.0, 14);
            c.arc(12.0, 18.0, 4.6, -135.0, -45.0, 10);
            c.dot(12.0, 18.5, 1.2);
        }
        Icon::Command => {
            c.rect(7.5, 7.5, 9.0, 9.0, 0.5);
            c.circle(5.5, 5.5, 2.4);
            c.circle(18.5, 5.5, 2.4);
            c.circle(5.5, 18.5, 2.4);
            c.circle(18.5, 18.5, 2.4);
        }
        Icon::ArrowUp => {
            c.line(12.0, 19.5, 12.0, 4.5);
            c.poly(&[(6.0, 10.5), (12.0, 4.5), (18.0, 10.5)]);
        }
        Icon::ArrowDown => {
            c.line(12.0, 4.5, 12.0, 19.5);
            c.poly(&[(6.0, 13.5), (12.0, 19.5), (18.0, 13.5)]);
        }
        Icon::ArrowRight => {
            c.line(4.5, 12.0, 19.5, 12.0);
            c.poly(&[(13.5, 6.0), (19.5, 12.0), (13.5, 18.0)]);
        }
        Icon::Star => {
            c.closed_poly(&[
                (12.0, 2.8),
                (14.9, 8.8),
                (21.4, 9.7),
                (16.7, 14.3),
                (17.8, 20.8),
                (12.0, 17.7),
                (6.2, 20.8),
                (7.3, 14.3),
                (2.6, 9.7),
                (9.1, 8.8),
            ]);
        }
        Icon::Eye => {
            c.arc(12.0, 18.5, 12.5, -138.0, -42.0, 16);
            c.arc(12.0, 5.5, 12.5, 42.0, 138.0, 16);
            c.circle(12.0, 12.0, 2.9);
        }
        Icon::Save => {
            c.closed_poly(&[
                (4.0, 3.5),
                (17.0, 3.5),
                (20.5, 7.0),
                (20.5, 20.5),
                (4.0, 20.5),
            ]);
            c.rect(7.5, 3.5, 8.0, 5.0, 0.5);
            c.rect(7.0, 13.0, 10.0, 7.5, 0.8);
        }
    }
}
