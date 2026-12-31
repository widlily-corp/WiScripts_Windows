#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Entrypoint for `wiscripts-native.exe` — Native GPU Windows 11 Pure Mica UI.

use std::sync::Arc;

use egui::ViewportBuilder;
use wiscripts_native::app::{LaunchOverrides, WiScriptsNativeApp};
use wiscripts_native::nav::TabId;

fn parse_launch_overrides() -> LaunchOverrides {
    let mut ov = LaunchOverrides::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--light" => ov.force_light = Some(true),
            "--dark" => ov.force_light = Some(false),
            "--tab" => {
                if let Some(val) = args.next() {
                    ov.tab = TabId::from_id_str(&val);
                }
            }
            s if s.starts_with("--tab=") => {
                ov.tab = TabId::from_id_str(&s["--tab=".len()..]);
            }
            _ => {}
        }
    }
    ov
}

fn load_window_icon() -> Option<Arc<egui::IconData>> {
    // Embedded directly in the binary so taskbar & Alt+Tab icon always work standalone.
    let bytes = include_bytes!("../../src-tauri/icons/128x128.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn main() -> eframe::Result<()> {
    let _ = simplelog::SimpleLogger::init(
        if cfg!(debug_assertions) {
            simplelog::LevelFilter::Info
        } else {
            simplelog::LevelFilter::Warn
        },
        simplelog::Config::default(),
    );

    let overrides = parse_launch_overrides();
    let mut viewport = ViewportBuilder::default()
        .with_title("WiScripts")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([960.0, 620.0])
        .with_decorations(false)
        .with_transparent(false)
        .with_resizable(true);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
        present_mode: eframe::wgpu::PresentMode::AutoVsync,
        ..Default::default()
    };

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        vsync: true,
        multisampling: 0,
        wgpu_options,
        ..Default::default()
    };

    eframe::run_native(
        "WiScripts",
        options,
        Box::new(move |cc| Ok(Box::new(WiScriptsNativeApp::new(cc, overrides)))),
    )
}
