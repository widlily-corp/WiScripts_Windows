# Release Notes — WiScripts Windows v2.0.0

**WiScripts Windows v2.0.0** is a major architecture upgrade replacing the WebView2/HTML frontend with a **native GPU-accelerated Windows 11 Pure Mica (Fluent 2 / WinUI 3)** desktop application built with Rust (`eframe` + `egui` + `wgpu`).

---

## Native Pure Mica Engine (Zero WebView2)

- **Native GPU Rendering (`wiscripts-native`):** Eliminates `msedgewebview2.exe`, `WebView2Loader.dll`, HTML/JS runtime, and JSON-IPC serialization overhead. All 30+ Rust/Win32 backend modules run directly in-process.
- **Windows 11 Pure Mica (Fluent 2 / WinUI 3):** Authentic Dark & Light Mica Alt themes with DWM rounded corners, immersive dark mode, native window backdrop switching (`Mica`, `Mica Alt`, `Acrylic`), and crisp `Segoe UI Variable` / `Cascadia Mono` typography.
- **Simplified 6-Category Navigation:** All 25 tools organized into 6 calm sidebar sections (`Обзор`, `Производительность`, `Диски и очистка`, `Система и ПО`, `Безопасность и сеть`, `Параметры`) with horizontal `SelectorBar` sub-tabs and `Ctrl+K` Command Palette search.
- **Real Application Icon & DPI Awareness:** Embedded PE icon (`icon.ico`), taskbar/Alt+Tab icon, titlebar brand icon, and `PerMonitorV2` manifest.

---

## Seamless OTA Auto-Updater (Tauri v1.8.2 → Native v2.0.0 & Beyond)

- **One-Click Upgrade from v1.8.2:** NSIS migration installer matches the existing `$LOCALAPPDATA\WiScripts` directory, `wiscripts_windows.exe` binary name, shortcuts, and Uninstall registry entry while preserving `logs`, `ScriptsLibCache`, and `TempScripts`.
- **Built-in Pure-Rust OTA Updater:** Native `wiscripts-native` includes a fail-closed cryptographic Minisign auto-updater (`latest.json` + exact existing public key), HTTPS/GitHub host allowlisting, SemVer enforcement, live download progress bar, release notes modal, and silent passive relaunch.

---

## All 25 Tools & Safety Improvements

- Dual independent Y-axis chart (`CPU %` left / `DPC ms` right) in Gaming Latency.
- Storage Sense drive bars, GPU shader cache nuker, localized System Cleaner descriptions, and CrystalDiskInfo attribution (`Noriyuki Miyazaki / hiyohiyo`).
- `Dry-Run` preview toggles and confirmation modals across Optimization, System Cleaner, Storage Utilities, Network Shield, Restore Points, Autoruns, Script Runner, Governor, and Scheduler.
- Strict `NaN` guards across all charts, gauges, and progress bars.

---

## Release Artifacts

- **Installer:** `WiScripts_2.0.0_x64-setup.exe` (Per-user NSIS migration & OTA installer)
- **Signature:** `WiScripts_2.0.0_x64-setup.exe.sig` (Minisign)
- **Manifest:** `latest.json` (Tauri v2 compatible signed OTA manifest)
