//! Native Windows typography loader with crisp Cyrillic + Latin coverage.
//!
//! Loads static system fonts from `C:\Windows\Fonts` (`Segoe UI` regular /
//! semibold / bold and `Cascadia Mono` / `Consolas`) with graceful fallbacks to
//! `egui`'s bundled fonts if any file is absent.

use std::path::Path;
use std::sync::Arc;

use egui::{Context, FontData, FontDefinitions, FontFamily, FontId, TextStyle};

/// Named font family for Semibold UI labels, headings, and KPI numbers.
pub const FAMILY_SEMIBOLD: &str = "semibold";
/// Named font family for Bold titles and primary hero metrics.
pub const FAMILY_BOLD: &str = "bold";

/// Report of which native system fonts were loaded.
#[derive(Clone, Debug, Default)]
pub struct LoadedFonts {
    pub regular: Option<&'static str>,
    pub semibold: Option<&'static str>,
    pub bold: Option<&'static str>,
    pub mono: Option<&'static str>,
}

/// Loads native fonts from disk and installs typography styles onto `ctx`.
pub fn install_fonts(ctx: &Context) -> LoadedFonts {
    let mut defs = FontDefinitions::default();
    let mut report = LoadedFonts::default();

    let regular_candidates = [
        (r"C:\Windows\Fonts\segoeui.ttf", "Segoe UI"),
        (r"C:\Windows\Fonts\SegUIVar.ttf", "Segoe UI Variable"),
        (r"C:\Windows\Fonts\arial.ttf", "Arial"),
    ];
    let semibold_candidates = [
        (r"C:\Windows\Fonts\seguisb.ttf", "Segoe UI Semibold"),
        (r"C:\Windows\Fonts\segoeuib.ttf", "Segoe UI Bold"),
        (r"C:\Windows\Fonts\arialbd.ttf", "Arial Bold"),
    ];
    let bold_candidates = [
        (r"C:\Windows\Fonts\segoeuib.ttf", "Segoe UI Bold"),
        (r"C:\Windows\Fonts\seguisb.ttf", "Segoe UI Semibold"),
        (r"C:\Windows\Fonts\arialbd.ttf", "Arial Bold"),
    ];
    let mono_candidates = [
        (r"C:\Windows\Fonts\CascadiaMono.ttf", "Cascadia Mono"),
        (r"C:\Windows\Fonts\CascadiaCode.ttf", "Cascadia Code"),
        (r"C:\Windows\Fonts\consola.ttf", "Consolas"),
    ];

    if let Some((key, label)) = try_insert_font(&mut defs, "win_ui_regular", &regular_candidates) {
        report.regular = Some(label);
        defs.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, key.to_owned());
    }

    let semibold_family = FontFamily::Name(Arc::from(FAMILY_SEMIBOLD));
    let mut sb_stack = Vec::new();
    if let Some((key, label)) = try_insert_font(&mut defs, "win_ui_semibold", &semibold_candidates)
    {
        report.semibold = Some(label);
        sb_stack.push(key.to_owned());
    }
    if let Some(prop) = defs.families.get(&FontFamily::Proportional) {
        for f in prop {
            if !sb_stack.contains(f) {
                sb_stack.push(f.clone());
            }
        }
    }
    defs.families.insert(semibold_family, sb_stack);

    let bold_family = FontFamily::Name(Arc::from(FAMILY_BOLD));
    let mut bold_stack = Vec::new();
    if let Some((key, label)) = try_insert_font(&mut defs, "win_ui_bold", &bold_candidates) {
        report.bold = Some(label);
        bold_stack.push(key.to_owned());
    }
    if let Some(prop) = defs.families.get(&FontFamily::Proportional) {
        for f in prop {
            if !bold_stack.contains(f) {
                bold_stack.push(f.clone());
            }
        }
    }
    defs.families.insert(bold_family, bold_stack);

    if let Some((key, label)) = try_insert_font(&mut defs, "win_mono", &mono_candidates) {
        report.mono = Some(label);
        defs.families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, key.to_owned());
    }

    ctx.set_fonts(defs);
    configure_text_styles(ctx);
    report
}

fn try_insert_font(
    defs: &mut FontDefinitions,
    key: &'static str,
    candidates: &[(&'static str, &'static str)],
) -> Option<(&'static str, &'static str)> {
    for &(path, label) in candidates {
        if Path::new(path).is_file() {
            if let Ok(bytes) = std::fs::read(path) {
                defs.font_data
                    .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
                return Some((key, label));
            }
        }
    }
    None
}

/// Applies refined Liquid Glass typographic scale (crisp hierarchy + generous leading).
pub fn configure_text_styles(ctx: &Context) {
    let mut style = (*ctx.style()).clone();
    let semibold = FontFamily::Name(Arc::from(FAMILY_SEMIBOLD));
    let bold = FontFamily::Name(Arc::from(FAMILY_BOLD));

    style
        .text_styles
        .insert(TextStyle::Heading, FontId::new(22.0, bold.clone()));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(13.5, FontFamily::Proportional));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::new(13.0, semibold));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::new(11.5, FontFamily::Proportional));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace));
    ctx.set_style(style);
}

/// Convenience font constructor for Semibold UI text.
#[inline]
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(Arc::from(FAMILY_SEMIBOLD)))
}

/// Convenience font constructor for Bold display / KPI numbers.
#[inline]
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(Arc::from(FAMILY_BOLD)))
}

/// Convenience font constructor for regular UI body text.
#[inline]
pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Convenience font constructor for tabular monospace metrics & logs.
#[inline]
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
