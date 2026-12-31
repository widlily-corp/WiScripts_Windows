//! Persistent native UI preferences stored at `%APPDATA%\WiScripts\native_settings.json`.
//!
//! Uses only `std`, `serde`, and `serde_json` so it stays completely decoupled
//! from the rendering framework. Writes are performed atomically via a sibling
//! temporary file + rename so crashes never leave a truncated JSON file.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Current on-disk settings schema version.
pub const SCHEMA_VERSION: u32 = 1;

const APP_DIR_NAME: &str = "WiScripts";
const SETTINGS_FILE_NAME: &str = "native_settings.json";

/// Persistent Liquid Glass UI configuration for `wiscripts-native`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NativeSettings {
    /// Schema version for forward migrations.
    pub schema_version: u32,
    /// Active language code: `"ru"` or `"en"`.
    pub lang: String,
    /// `true` for Dark Obsidian glass, `false` for Light Pearl glass.
    pub dark_mode: bool,
    /// Window backdrop mode: `"mica"`, `"mica_alt"`, or `"acrylic"`.
    pub backdrop_mode: String,
    /// Frosted glass intensity (`0.2..=1.0`).
    pub glass_intensity: f32,
    /// Ambient GPU aurora drift speed multiplier (`0.0..=2.0`).
    pub aurora_speed: f32,
    /// Minimize animations and shader motion for accessibility / battery saving.
    pub reduce_motion: bool,
    /// Whether the navigation sidebar is collapsed to icon-rail width.
    pub sidebar_collapsed: bool,
    /// Last active tab identifier (snake_case `TabType`, e.g. `"dashboard"`).
    pub active_tab: String,
    /// User-pinned tab identifiers shown at the top of navigation.
    pub pinned_tabs: Vec<String>,
    /// Target frame rate while interacting / animating (`30..=144`).
    pub target_fps_active: u32,
    /// Target frame rate while idle / unfocused (`5..=30`).
    pub target_fps_idle: u32,
    /// Show lightweight FPS / frame-time / RAM diagnostic overlay.
    pub show_perf_hud: bool,
    /// Automatically check GitHub Releases (`latest.json`) for signed OTA updates.
    pub auto_check_updates: bool,
}

impl Default for NativeSettings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            lang: "ru".to_string(),
            dark_mode: true,
            backdrop_mode: "mica_alt".to_string(),
            glass_intensity: 0.78,
            aurora_speed: 1.0,
            reduce_motion: false,
            sidebar_collapsed: false,
            active_tab: "dashboard".to_string(),
            pinned_tabs: Vec::new(),
            target_fps_active: 60,
            target_fps_idle: 20,
            show_perf_hud: false,
            auto_check_updates: true,
        }
    }
}

impl NativeSettings {
    /// Clamp numeric values and normalize enum-like strings to valid ranges.
    pub fn sanitize(&mut self) {
        let defaults = Self::default();

        if self.schema_version == 0 || self.schema_version > SCHEMA_VERSION {
            self.schema_version = SCHEMA_VERSION;
        }

        let lang_norm = self.lang.trim().to_ascii_lowercase();
        self.lang = match lang_norm.as_str() {
            "ru" | "en" => lang_norm,
            s if s.starts_with("en") => "en".to_string(),
            s if s.starts_with("ru") => "ru".to_string(),
            _ => defaults.lang,
        };

        let mode_norm = self.backdrop_mode.trim().to_ascii_lowercase();
        self.backdrop_mode = match mode_norm.as_str() {
            "acrylic" | "mica" | "mica_alt" => mode_norm,
            "aurora" => "mica_alt".to_string(),
            _ => defaults.backdrop_mode,
        };

        self.glass_intensity = if self.glass_intensity.is_finite() {
            self.glass_intensity.clamp(0.2, 1.0)
        } else {
            defaults.glass_intensity
        };

        self.aurora_speed = if self.aurora_speed.is_finite() {
            self.aurora_speed.clamp(0.0, 2.0)
        } else {
            defaults.aurora_speed
        };

        let active_tab = self.active_tab.trim().to_ascii_lowercase();
        self.active_tab = if active_tab.is_empty() {
            defaults.active_tab
        } else {
            active_tab
        };

        let mut seen = HashSet::new();
        let mut cleaned_pins = Vec::with_capacity(self.pinned_tabs.len());
        for raw in &self.pinned_tabs {
            let trimmed = raw.trim().to_ascii_lowercase();
            if !trimmed.is_empty() && seen.insert(trimmed.clone()) {
                cleaned_pins.push(trimmed);
            }
        }
        self.pinned_tabs = cleaned_pins;

        self.target_fps_active = self.target_fps_active.clamp(30, 144);
        self.target_fps_idle = self.target_fps_idle.clamp(5, 30);
    }

    /// Load settings from `settings_path()`, gracefully returning sanitized defaults
    /// if the file is missing or corrupted.
    pub fn load() -> Self {
        Self::load_from(&settings_path())
    }

    /// Load settings from an explicit path, falling back to sanitized defaults on error.
    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let clean = raw.trim_start_matches('\u{feff}');
        let mut settings = serde_json::from_str::<Self>(clean).unwrap_or_default();
        settings.sanitize();
        settings
    }

    /// Persist settings atomically to `settings_path()`.
    pub fn save(&self) -> Result<(), String> {
        self.save_to(&settings_path())
    }

    /// Persist settings atomically to an explicit path via temp-file + rename.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let mut sanitized = self.clone();
        sanitized.sanitize();

        let json = serde_json::to_string_pretty(&sanitized)
            .map_err(|e| format!("Failed to serialize native settings: {e}"))?;

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create settings directory {}: {e}", parent.display()))?;
            }
        }

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(SETTINGS_FILE_NAME);
        let tmp_path = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));

        let write_result = (|| -> Result<(), String> {
            let mut file = File::create(&tmp_path)
                .map_err(|e| format!("Failed to create temp settings file {}: {e}", tmp_path.display()))?;
            file.write_all(json.as_bytes())
                .map_err(|e| format!("Failed to write temp settings file {}: {e}", tmp_path.display()))?;
            file.write_all(b"\n")
                .map_err(|e| format!("Failed to finish temp settings file {}: {e}", tmp_path.display()))?;
            file.sync_all()
                .map_err(|e| format!("Failed to sync temp settings file {}: {e}", tmp_path.display()))?;
            Ok(())
        })();

        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        if let Err(rename_err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Failed to atomically replace settings file {}: {rename_err}",
                path.display()
            ));
        }

        Ok(())
    }
}

/// Resolve the default settings path: `%APPDATA%\WiScripts\native_settings.json`
/// (falling back to `./native_settings.json` if `APPDATA` is unset or empty).
pub fn settings_path() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let trimmed = appdata.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join(APP_DIR_NAME).join(SETTINGS_FILE_NAME);
        }
    }
    PathBuf::from(SETTINGS_FILE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_settings_file(label: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "wiscripts_native_settings_test_{}_{}_{}",
            std::process::id(),
            label,
            id
        ));
        dir.join(SETTINGS_FILE_NAME)
    }

    fn cleanup_parent(path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }

    #[test]
    fn round_trip_save_and_load_preserves_values() {
        let path = temp_settings_file("round_trip");
        let original = NativeSettings {
            schema_version: SCHEMA_VERSION,
            lang: "en".to_string(),
            dark_mode: false,
            backdrop_mode: "mica".to_string(),
            glass_intensity: 0.62,
            aurora_speed: 1.45,
            reduce_motion: true,
            sidebar_collapsed: true,
            active_tab: "hardware_health".to_string(),
            pinned_tabs: vec!["dashboard".to_string(), "gaming_latency".to_string()],
            target_fps_active: 120,
            target_fps_idle: 15,
            show_perf_hud: true,
            auto_check_updates: false,
        };

        original.save_to(&path).expect("save_to should succeed");
        let loaded = NativeSettings::load_from(&path);
        assert_eq!(loaded, original);

        // Second save verifies atomic overwrite of an existing file.
        let mut updated = loaded;
        updated.dark_mode = true;
        updated.backdrop_mode = "acrylic".to_string();
        updated.save_to(&path).expect("overwrite save_to should succeed");
        let reloaded = NativeSettings::load_from(&path);
        assert_eq!(reloaded, updated);

        cleanup_parent(&path);
    }

    #[test]
    fn missing_and_corrupt_files_fall_back_to_defaults() {
        let missing = temp_settings_file("missing");
        assert_eq!(NativeSettings::load_from(&missing), NativeSettings::default());

        let corrupt = temp_settings_file("corrupt");
        fs::create_dir_all(corrupt.parent().unwrap()).unwrap();
        fs::write(&corrupt, "{ this is not valid json !!!").unwrap();
        assert_eq!(NativeSettings::load_from(&corrupt), NativeSettings::default());

        // Partial JSON fills omitted fields from defaults and strips BOM.
        fs::write(&corrupt, "\u{feff}{\"lang\":\"en\",\"glass_intensity\":0.5}").unwrap();
        let partial = NativeSettings::load_from(&corrupt);
        assert_eq!(partial.lang, "en");
        assert!((partial.glass_intensity - 0.5).abs() < f32::EPSILON);
        assert_eq!(partial.backdrop_mode, NativeSettings::default().backdrop_mode);
        assert_eq!(partial.active_tab, "dashboard");

        cleanup_parent(&corrupt);
    }

    #[test]
    fn sanitize_clamps_out_of_range_and_normalizes_strings() {
        let mut s = NativeSettings {
            schema_version: 999,
            lang: "FR".to_string(),
            dark_mode: true,
            backdrop_mode: "invalid_mode".to_string(),
            glass_intensity: 4.5,
            aurora_speed: -2.0,
            reduce_motion: false,
            sidebar_collapsed: false,
            active_tab: "   ".to_string(),
            pinned_tabs: vec![
                "Dashboard".to_string(),
                "".to_string(),
                "dashboard".to_string(),
                " Smart_Ram ".to_string(),
            ],
            target_fps_active: 999,
            target_fps_idle: 1,
            show_perf_hud: false,
            auto_check_updates: true,
        };

        s.sanitize();
        assert_eq!(s.schema_version, SCHEMA_VERSION);
        assert_eq!(s.lang, "ru");
        assert_eq!(s.backdrop_mode, "mica_alt");
        assert!((s.glass_intensity - 1.0).abs() < f32::EPSILON);
        assert!((s.aurora_speed - 0.0).abs() < f32::EPSILON);
        assert_eq!(s.active_tab, "dashboard");
        assert_eq!(s.pinned_tabs, vec!["dashboard".to_string(), "smart_ram".to_string()]);
        assert_eq!(s.target_fps_active, 144);
        assert_eq!(s.target_fps_idle, 5);

        // Non-finite floats fall back to defaults.
        s.glass_intensity = f32::NAN;
        s.aurora_speed = f32::INFINITY;
        s.target_fps_active = 10;
        s.target_fps_idle = 90;
        s.sanitize();
        assert!((s.glass_intensity - NativeSettings::default().glass_intensity).abs() < f32::EPSILON);
        assert!((s.aurora_speed - NativeSettings::default().aurora_speed).abs() < f32::EPSILON);
        assert_eq!(s.target_fps_active, 30);
        assert_eq!(s.target_fps_idle, 30);
    }

    #[test]
    fn settings_path_ends_with_expected_filename() {
        let path = settings_path();
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some(SETTINGS_FILE_NAME)
        );
    }
}
