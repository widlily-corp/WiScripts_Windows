//! Windows 11 Desktop Window Manager (DWM) integration.
//!
//! Configures native rounded corners, immersive dark/light mode, Mica/Acrylic
//! system backdrop materials, hairline border colors, and frameless shadow
//! geometry using `windows` 0.58 with safe fallbacks for older Windows builds.

use serde::{Deserialize, Serialize};

/// Windows 11 system backdrop material applied via `DWMWA_SYSTEMBACKDROP_TYPE`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BackdropMode {
    /// No OS backdrop (pure GPU aurora shader inside the client area).
    None,
    /// Mica (`DWMSBT_MAINWINDOW`) — subtle wallpaper-tinted material.
    Mica,
    /// Acrylic (`DWMSBT_TRANSIENTWINDOW`) — stronger frosted blur material.
    #[default]
    Acrylic,
    /// Mica Alt / Tabbed (`DWMSBT_TABBEDWINDOW`) — richer wallpaper tint.
    MicaAlt,
}

impl BackdropMode {
    /// Ordered list of all backdrop modes for settings selectors.
    pub const ALL: [BackdropMode; 4] = [
        BackdropMode::Acrylic,
        BackdropMode::Mica,
        BackdropMode::MicaAlt,
        BackdropMode::None,
    ];

    /// Stable identifier suitable for persistence and logs.
    pub fn as_id(self) -> &'static str {
        match self {
            BackdropMode::None => "none",
            BackdropMode::Mica => "mica",
            BackdropMode::Acrylic => "acrylic",
            BackdropMode::MicaAlt => "mica_alt",
        }
    }
}

/// Summary of which DWM effects succeeded on the host window.
#[derive(Clone, Copy, Debug, Default)]
pub struct DwmApplyReport {
    pub dark_mode: bool,
    pub rounded_corners: bool,
    pub backdrop: bool,
    pub border_color: bool,
    pub frame_shadow: bool,
}

/// Extracts a raw Win32 `HWND` integer value from any `HasWindowHandle` provider
/// (e.g. `eframe::Frame`). Returns `None` on non-Windows platforms or missing handles.
#[cfg(windows)]
pub fn extract_hwnd(provider: &impl raw_window_handle::HasWindowHandle) -> Option<isize> {
    use raw_window_handle::RawWindowHandle;
    match provider.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

#[cfg(not(windows))]
pub fn extract_hwnd(_provider: &impl raw_window_handle::HasWindowHandle) -> Option<isize> {
    None
}

/// Applies Windows 11 DWM visual attributes to the given `HWND`.
///
/// Safe to call repeatedly (for example when toggling Dark/Light theme or
/// changing backdrop material in Settings). Individual attribute failures are
/// handled gracefully so Windows 10 builds remain fully functional.
#[cfg(windows)]
pub fn apply_window_effects(
    hwnd_raw: isize,
    dark_mode: bool,
    backdrop: BackdropMode,
    round_corners: bool,
    extend_shadow: bool,
) -> DwmApplyReport {
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_AUTO, DWMSBT_MAINWINDOW,
        DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW, DWMWA_BORDER_COLOR,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWM_SYSTEMBACKDROP_TYPE, DWM_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_ROUND,
    };
    use windows::Win32::UI::Controls::MARGINS;

    let mut report = DwmApplyReport::default();
    if hwnd_raw == 0 {
        return report;
    }

    let hwnd = HWND(hwnd_raw as *mut c_void);

    // 1. Immersive dark mode (Windows 10 20H1+ attribute 20, fallback to 19).
    let dark_val: i32 = if dark_mode { 1 } else { 0 };
    // SAFETY: Valid HWND handle and stack-allocated i32 matching DWORD attribute size.
    unsafe {
        if DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark_val as *const i32).cast::<c_void>(),
            size_of::<i32>() as u32,
        )
        .is_ok()
        {
            report.dark_mode = true;
        } else {
            let legacy_attr = windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(19);
            report.dark_mode = DwmSetWindowAttribute(
                hwnd,
                legacy_attr,
                (&dark_val as *const i32).cast::<c_void>(),
                size_of::<i32>() as u32,
            )
            .is_ok();
        }
    }

    // 2. Rounded window corners (Windows 11+).
    let corner_pref: DWM_WINDOW_CORNER_PREFERENCE = if round_corners {
        DWMWCP_ROUND
    } else {
        DWMWCP_DEFAULT
    };
    // SAFETY: Valid HWND handle and stack-allocated enum repr(i32).
    unsafe {
        report.rounded_corners = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner_pref as *const DWM_WINDOW_CORNER_PREFERENCE).cast::<c_void>(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        )
        .is_ok();
    }

    // 3. System backdrop material (Windows 11 22H2+ / 26H1).
    let backdrop_val: DWM_SYSTEMBACKDROP_TYPE = match backdrop {
        BackdropMode::None => DWMSBT_NONE,
        BackdropMode::Mica => DWMSBT_MAINWINDOW,
        BackdropMode::Acrylic => DWMSBT_TRANSIENTWINDOW,
        BackdropMode::MicaAlt => DWMSBT_TABBEDWINDOW,
    };
    // SAFETY: Valid HWND handle and stack-allocated enum repr(i32).
    unsafe {
        if DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&backdrop_val as *const DWM_SYSTEMBACKDROP_TYPE).cast::<c_void>(),
            size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
        .is_ok()
        {
            report.backdrop = true;
        } else {
            // Clean fallback to auto on builds that reject a specific material.
            report.backdrop = DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&DWMSBT_AUTO as *const DWM_SYSTEMBACKDROP_TYPE).cast::<c_void>(),
                size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
            )
            .is_ok();
        }
    }

    // 4. Hairline DWM outer border color (COLORREF = 0x00BBGGRR).
    let border_colorref: u32 = if dark_mode {
        // Subtle cool slate-blue rim (#334155 -> 0x00554133)
        0x00_55_41_33
    } else {
        // Soft pearl-silver rim (#CBD5E1 -> 0x00E1D5CB)
        0x00_E1_D5_CB
    };
    // SAFETY: Valid HWND handle and stack-allocated u32 COLORREF.
    unsafe {
        report.border_color = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border_colorref as *const u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        )
        .is_ok();
    }

    // 5. Frameless shadow + translucent sheet extension (only when enabled).
    if extend_shadow {
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        // SAFETY: Valid HWND handle and initialized MARGINS struct.
        unsafe {
            report.frame_shadow = DwmExtendFrameIntoClientArea(hwnd, &margins).is_ok();
        }
    }

    report
}

#[cfg(not(windows))]
pub fn apply_window_effects(
    _hwnd_raw: isize,
    _dark_mode: bool,
    _backdrop: BackdropMode,
    _round_corners: bool,
    _extend_shadow: bool,
) -> DwmApplyReport {
    DwmApplyReport::default()
}

/// Convenience helper: applies theme-synced DWM effects directly from an `eframe::Frame`
/// or any `HasWindowHandle` implementor.
pub fn apply_for_window(
    provider: &impl raw_window_handle::HasWindowHandle,
    dark_mode: bool,
    backdrop: BackdropMode,
    round_corners: bool,
    extend_shadow: bool,
) -> DwmApplyReport {
    match extract_hwnd(provider) {
        Some(hwnd) => {
            apply_window_effects(hwnd, dark_mode, backdrop, round_corners, extend_shadow)
        }
        None => DwmApplyReport::default(),
    }
}

/// Returns `true` if the window is currently maximized according to Win32 `IsZoomed`.
#[cfg(windows)]
pub fn is_window_maximized(hwnd_raw: isize) -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::IsZoomed;

    if hwnd_raw == 0 {
        return false;
    }
    // SAFETY: Validating non-zero HWND before querying maximize state.
    unsafe { IsZoomed(HWND(hwnd_raw as *mut c_void)).as_bool() }
}

#[cfg(not(windows))]
pub fn is_window_maximized(_hwnd_raw: isize) -> bool {
    false
}
