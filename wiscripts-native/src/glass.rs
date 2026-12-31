//! Windows 11 Pure Mica (Fluent 2 / WinUI 3) surface rendering engine:
//! - Calm WGSL Mica Alt wallpaper-tinted backdrop with IGN anti-banding dither (zero neon orbs!)
//! - Crisp flat `8px` Fluent 2 `SettingsCard` surfaces with top catchlight (Dark) / bottom edge (Light)
//! - Clean gradient & primitive helpers.

use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use egui::{
    epaint, pos2, vec2, Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
};
use egui_wgpu::{Callback, CallbackResources, CallbackTrait, ScreenDescriptor};

use crate::theme::{lerp_color, mul_alpha, with_alpha, GlassElevation, GlassTheme};

/// Authentic Windows 11 Mica Alt WGSL shader:
/// Dark: `#1B1B1B` + subtle cool-warm wallpaper tint (`18%, 8%` + `85%, 92%`) + IGN dither.
/// Light: `#F3F3F3` + soft sky/slate tint (`18%, 8%` + `85%, 92%`) + IGN dither.
const MICA_WGSL: &str = r#"
struct Uniforms {
    resolution: vec2<f32>,
    time: f32,
    dark_mix: f32,
    pointer_norm: vec2<f32>,
    intensity: f32,
    _pad: f32,
    bg_top: vec4<f32>,
    bg_bottom: vec4<f32>,
    tint_tl: vec4<f32>,
    tint_br: vec4<f32>,
    _unused: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let xy = p[vid];
    var out: VsOut;
    out.pos = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>(xy.x * 0.5 + 0.5, 0.5 - xy.y * 0.5);
    return out;
}

// Interleaved Gradient Noise to prevent 8-bit gradient banding.
fn ign(px: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(px, vec2<f32>(0.06711056, 0.00583715))));
}

fn ellipse_falloff(uv: vec2<f32>, center: vec2<f32>, radii: vec2<f32>) -> f32 {
    let d = (uv - center) / radii;
    return clamp(1.0 - length(d), 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    var col = u.bg_top.rgb;

    // Gentle Windows 11 Mica Alt wallpaper-derived ambient tint (super calm, zero neon).
    let tl_raw = ellipse_falloff(uv, vec2<f32>(0.18, 0.08), vec2<f32>(0.58, 0.56));
    let br_raw = ellipse_falloff(uv, vec2<f32>(0.85, 0.92), vec2<f32>(0.62, 0.58));
    let tl = tl_raw * tl_raw * mix(0.45, 0.38, u.dark_mix);
    let br = br_raw * br_raw * mix(0.35, 0.28, u.dark_mix);

    col = mix(col, u.tint_tl.rgb, tl);
    col = mix(col, u.tint_br.rgb, br);

    // Subtle film-grain dither eliminating gradient banding on 8-bit displays.
    let noise = (ign(in.pos.xy) - 0.5) / 255.0 * 1.4;
    col = clamp(col + vec3<f32>(noise), vec3<f32>(0.0), vec3<f32>(1.0));

    return vec4<f32>(col, 1.0);
}
"#;

/// 16-byte-aligned uniform block uploaded to the WGSL Mica Alt shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct AuroraUniforms {
    pub resolution: [f32; 2],
    pub time: f32,
    pub dark_mix: f32,
    pub pointer_norm: [f32; 2],
    pub intensity: f32,
    pub _pad: f32,
    pub bg_top: [f32; 4],
    pub bg_bottom: [f32; 4],
    pub tint_tl: [f32; 4],
    pub tint_br: [f32; 4],
    pub unused: [f32; 4],
}

impl AuroraUniforms {
    pub fn from_theme(theme: &GlassTheme, rect: Rect) -> Self {
        let [bg_top, bg_bottom, tint_tl, tint_br, unused] = theme.aurora_shader_palette();
        Self {
            resolution: [rect.width().max(1.0), rect.height().max(1.0)],
            time: theme.time,
            dark_mix: theme.dark_mix,
            pointer_norm: [0.5, 0.5],
            intensity: theme.glass_intensity,
            _pad: 0.0,
            bg_top,
            bg_bottom,
            tint_tl,
            tint_br,
            unused,
        }
    }
}

/// GPU resources stored inside `egui_wgpu::Renderer::callback_resources`.
pub struct AuroraPipeline {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl AuroraPipeline {
    fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wiscripts_mica_shader"),
            source: wgpu::ShaderSource::Wgsl(MICA_WGSL.into()),
        });

        let uniform_size = std::mem::size_of::<AuroraUniforms>() as u64;
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wiscripts_mica_uniforms"),
            size: uniform_size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wiscripts_mica_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(uniform_size),
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wiscripts_mica_bg"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wiscripts_mica_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("wiscripts_mica_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        Self {
            pipeline,
            uniform_buffer,
            bind_group,
        }
    }
}

/// Initializes the WGSL Pure Mica Alt backdrop shader pipeline inside `eframe`.
pub fn init_aurora_pipeline(cc: &eframe::CreationContext<'_>) -> bool {
    let Some(render_state) = cc.wgpu_render_state.as_ref() else {
        log::warn!("wgpu_render_state unavailable; using fallback Mica background");
        return false;
    };
    let pipeline = AuroraPipeline::new(&render_state.device, render_state.target_format);
    render_state
        .renderer
        .write()
        .callback_resources
        .insert(pipeline);
    log::info!(
        "Windows 11 Pure Mica WGSL backdrop initialized (format: {:?})",
        render_state.target_format
    );
    true
}

struct AuroraCallback {
    uniforms: AuroraUniforms,
}

impl CallbackTrait for AuroraCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(aurora) = callback_resources.get::<AuroraPipeline>() {
            queue.write_buffer(
                &aurora.uniform_buffer,
                0,
                bytemuck::bytes_of(&self.uniforms),
            );
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: epaint::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        if let Some(aurora) = callback_resources.get::<AuroraPipeline>() {
            render_pass.set_pipeline(&aurora.pipeline);
            render_pass.set_bind_group(0, &aurora.bind_group, &[]);
            render_pass.draw(0..3, 0..1);
        }
    }
}

/// Paints the calm Windows 11 Pure Mica Alt backdrop across `rect`.
pub fn paint_aurora_backdrop(
    painter: &Painter,
    rect: Rect,
    theme: &GlassTheme,
    shader_ready: bool,
) {
    if shader_ready {
        let uniforms = AuroraUniforms::from_theme(theme, rect);
        painter.add(Callback::new_paint_callback(rect, AuroraCallback { uniforms }));
    } else {
        painter.rect_filled(rect, CornerRadius::ZERO, theme.window_base_bg());
    }
}

// ----------------------------------------------------------------------
// Fluent 2 Pure Mica Card Surface Painting
// ----------------------------------------------------------------------

/// Configuration for a single Fluent 2 `SettingsCard` / surface.
#[derive(Clone, Copy, Debug)]
pub struct GlassSurfaceStyle {
    pub elevation: GlassElevation,
    pub radius: u8,
    pub accent_tint: f32,
    pub shadow: bool,
    pub reactive_sheen: bool,
    pub hover: f32,
    pub accent_override: Option<Color32>,
}

impl Default for GlassSurfaceStyle {
    fn default() -> Self {
        Self {
            elevation: GlassElevation::Elevated,
            radius: 8,
            accent_tint: 0.0,
            shadow: false,
            reactive_sheen: false,
            hover: 0.0,
            accent_override: None,
        }
    }
}

impl GlassSurfaceStyle {
    pub fn card(elev: GlassElevation) -> Self {
        Self {
            elevation: elev,
            radius: 8,
            accent_tint: 0.0,
            shadow: matches!(elev, GlassElevation::Modal | GlassElevation::Floating),
            reactive_sheen: false,
            hover: 0.0,
            accent_override: None,
        }
    }
}

/// Paints a crisp Fluent 2 Pure Mica surface (`8px` radius, flat card fill,
/// top catchlight in Dark mode, bottom subtle hairline in Light mode, zero glow).
pub fn paint_glass_surface(
    painter: &Painter,
    rect: Rect,
    theme: &GlassTheme,
    style: GlassSurfaceStyle,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }

    let cr = CornerRadius::same(style.radius);

    // Optional soft elevation shadow ONLY for modals/popups (cards stay flat WinUI 3!).
    if style.shadow && matches!(style.elevation, GlassElevation::Modal | GlassElevation::Floating) {
        let base_shadow = theme.shadow_color(style.elevation);
        if base_shadow.a() > 0 {
            let sr = rect.expand(2.0).translate(vec2(0.0, 6.0));
            painter.rect_filled(
                sr,
                CornerRadius::same(style.radius.saturating_add(2)),
                mul_alpha(base_shadow, 0.55),
            );
            let sr2 = rect.expand(6.0).translate(vec2(0.0, 14.0));
            painter.rect_filled(
                sr2,
                CornerRadius::same(style.radius.saturating_add(6)),
                mul_alpha(base_shadow, 0.28),
            );
        }
    }

    // Card fill.
    let mut fill = theme.glass_fill(style.elevation, 0.0);
    if style.hover > 0.001 {
        let hover_target = if theme.is_dark_visual() {
            with_alpha(Color32::WHITE, fill.a().saturating_add(10))
        } else {
            with_alpha(Color32::from_rgb(248, 248, 248), fill.a().saturating_add(20))
        };
        fill = lerp_color(fill, hover_target, style.hover);
    }
    painter.rect_filled(rect, cr, fill);

    // Outer 1px border.
    let border = theme.outer_border(style.elevation);
    painter.rect_stroke(rect, cr, Stroke::new(1.0, border), StrokeKind::Inside);

    // Signature Fluent 2 directional stroke: top catchlight (Dark) / bottom edge (Light).
    let pad = (style.radius as f32).min(rect.width() * 0.25);
    if rect.width() > pad * 2.0 + 4.0 {
        if theme.is_dark_visual() {
            let y = rect.top() + 0.5;
            painter.line_segment(
                [pos2(rect.left() + pad, y), pos2(rect.right() - pad, y)],
                Stroke::new(1.0, theme.rim_top_left(style.elevation)),
            );
        } else {
            let y = rect.bottom() - 0.5;
            painter.line_segment(
                [pos2(rect.left() + pad, y), pos2(rect.right() - pad, y)],
                Stroke::new(1.0, theme.rim_bottom_right(style.elevation)),
            );
        }
    }
}

/// No-op in Pure Mica (zero glowing halos or concentric rings).
pub fn paint_soft_glow(_painter: &Painter, _center: Pos2, _radius: f32, _color: Color32, _alpha: f32) {}

/// Paints a smooth vertical linear gradient rectangle using an `egui::Mesh`.
pub fn paint_vertical_gradient(
    painter: &Painter,
    rect: Rect,
    _rounding: CornerRadius,
    top: Color32,
    bottom: Color32,
) {
    let mut mesh = Mesh::default();
    let idx = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(idx, idx + 1, idx + 2);
    mesh.add_triangle(idx, idx + 2, idx + 3);
    painter.add(Shape::mesh(mesh));
}

/// Paints a smooth rounded-corner horizontal gradient bar.
pub fn paint_gradient_rect(
    painter: &Painter,
    rect: Rect,
    radius: CornerRadius,
    left_color: Color32,
    right_color: Color32,
) {
    let mid = lerp_color(left_color, right_color, 0.5);
    painter.rect_filled(rect, radius, mid);
}

/// No-op in flat Fluent 2 Pure Mica (clean crisp controls without glossy pills).
pub fn paint_pill_glint(_painter: &Painter, _rect: Rect, _alpha: u8) {}

/// Fast Fluent 2 hover transition value.
pub fn animate_hover(ui: &egui::Ui, id: egui::Id, hovered: bool) -> f32 {
    ui.ctx().animate_bool_with_time(id, hovered, 0.11)
}

/// Paints a crisp status indicator dot (zero glow halo).
pub fn paint_status_dot(painter: &Painter, center: Pos2, radius: f32, color: Color32, _pulse: f32) {
    painter.circle_filled(center, radius, color);
}
