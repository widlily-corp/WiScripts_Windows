//! Pure-Rust signed OTA auto-updater for `wiscripts-native` (zero Tauri dependency).
//!
//! Uses the exact same GitHub Releases `latest.json` endpoint and Minisign public key
//! as `@tauri-apps/plugin-updater` v2 so both existing Tauri v1.8.x installations and
//! native v2.0+ installations share one cryptographically verified release pipeline.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;

use crate::view_ctx::APP_VERSION;

/// Same update manifest endpoint used by Tauri v1.8.2 (`src-tauri/tauri.conf.json`).
pub const LATEST_JSON_URL: &str =
    "https://github.com/widlily-corp/WiScripts_Windows/releases/latest/download/latest.json";

/// Exact Minisign public key (base64-wrapped) matching `src-tauri/tauri.conf.json`.
pub const MINISIGN_PUBKEY_B64: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDlGQkZFODYzRTBDNkQwQzIKUldUQzBNYmdZK2kvbjZVWkk3blZEY0JIZTZFV3hsaFVhOU1DckRZdGZIbjlpREJ5UEZDNXNpcUEK";

/// Hard upper bound for downloaded installer size (250 MiB).
const MAX_INSTALLER_BYTES: u64 = 250 * 1024 * 1024;

/// Allowed HTTPS download hosts for release artifacts.
const ALLOWED_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "releases.githubusercontent.com",
    "raw.githubusercontent.com",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<PreId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreId {
    Num(u64),
    Text(String),
}

impl SemVer {
    /// Parses `1.8.2`, `v2.0.0`, or `2.0.0-beta.1` (ignores optional `+build` metadata).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        if trimmed.is_empty() {
            return Err("Empty version string".to_owned());
        }
        let without_build = trimmed.split('+').next().unwrap_or(trimmed);
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parse_num(parts.next(), "major")?;
        let minor = parse_num(parts.next(), "minor")?;
        let patch = parse_num(parts.next(), "patch")?;
        if parts.next().is_some() {
            return Err(format!("Invalid SemVer core '{raw}'"));
        }
        let mut pre = Vec::new();
        if let Some(p) = pre_str {
            if p.is_empty() {
                return Err(format!("Empty prerelease in '{raw}'"));
            }
            for seg in p.split('.') {
                if seg.is_empty() {
                    return Err(format!("Empty prerelease identifier in '{raw}'"));
                }
                if let Ok(n) = seg.parse::<u64>() {
                    if seg.len() > 1 && seg.starts_with('0') {
                        return Err(format!("Leading zero in prerelease '{raw}'"));
                    }
                    pre.push(PreId::Num(n));
                } else if seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    pre.push(PreId::Text(seg.to_owned()));
                } else {
                    return Err(format!("Invalid prerelease chars in '{raw}'"));
                }
            }
        }
        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

fn parse_num(part: Option<&str>, label: &str) -> Result<u64, String> {
    let s = part.ok_or_else(|| format!("Missing {label} version number"))?;
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Invalid {label} version number '{s}'"));
    }
    if s.len() > 1 && s.starts_with('0') {
        return Err(format!("Leading zero in {label} version '{s}'"));
    }
    s.parse::<u64>()
        .map_err(|e| format!("Invalid {label} version '{s}': {e}"))
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (PreId::Num(a), PreId::Num(b)) => a.cmp(b),
            (PreId::Num(_), PreId::Text(_)) => std::cmp::Ordering::Less,
            (PreId::Text(_), PreId::Num(_)) => std::cmp::Ordering::Greater,
            (PreId::Text(a), PreId::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let core = (self.major, self.minor, self.patch).cmp(&(
            other.major,
            other.minor,
            other.patch,
        ));
        if core != std::cmp::Ordering::Equal {
            return core;
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => {
                for (a, b) in self.pre.iter().zip(other.pre.iter()) {
                    let ord = a.cmp(b);
                    if ord != std::cmp::Ordering::Equal {
                        return ord;
                    }
                }
                self.pre.len().cmp(&other.pre.len())
            }
        }
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Returns `true` strictly when `remote` is a newer SemVer than `current`.
pub fn is_newer_version(current: &str, remote: &str) -> Result<bool, String> {
    Ok(SemVer::parse(remote)? > SemVer::parse(current)?)
}

/// Raw Tauri v2 `latest.json` manifest schema.
#[derive(Clone, Debug, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub pub_date: Option<String>,
    pub platforms: HashMap<String, PlatformArtifact>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PlatformArtifact {
    pub signature: String,
    pub url: String,
}

/// Verified update descriptor ready for UI presentation and download.
#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub url: String,
    pub signature_b64: String,
}

/// Validates that an update download URL uses HTTPS and targets an allowed GitHub host.
pub fn validate_download_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .ok_or_else(|| format!("Insecure update URL rejected (HTTPS required): {trimmed}"))?;
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if ALLOWED_HOSTS.iter().any(|allowed| host == *allowed) {
        Ok(())
    } else {
        Err(format!("Untrusted update host rejected: '{host}'"))
    }
}

/// Parses `latest.json` and extracts the Windows x86_64 signed NSIS artifact.
pub fn parse_manifest(json_text: &str) -> Result<(UpdateManifest, PlatformArtifact), String> {
    let clean = json_text.trim_start_matches('\u{feff}');
    let manifest: UpdateManifest = serde_json::from_str(clean)
        .map_err(|e| format!("Invalid latest.json manifest: {e}"))?;
    let artifact = manifest
        .platforms
        .get("windows-x86_64")
        .or_else(|| manifest.platforms.get("windows-x86_64-nsis"))
        .cloned()
        .ok_or_else(|| "Manifest does not contain a windows-x86_64 artifact".to_owned())?;
    let _ = SemVer::parse(&manifest.version)?;
    validate_download_url(&artifact.url)?;
    if artifact.signature.trim().is_empty() {
        return Err("Manifest artifact signature is empty".to_owned());
    }
    Ok((manifest, artifact))
}

/// Decodes a Tauri-style base64-wrapped Minisign public key string.
pub fn decode_public_key_box(pubkey_b64: &str) -> Result<PublicKey, String> {
    let decoded = BASE64_STANDARD
        .decode(pubkey_b64.trim())
        .map_err(|e| format!("Invalid public key base64: {e}"))?;
    let text = String::from_utf8(decoded)
        .map_err(|e| format!("Invalid public key UTF-8: {e}"))?;
    PublicKey::decode(&text).map_err(|e| format!("Invalid Minisign public key: {e}"))
}

/// Verifies `data` against a Tauri-style base64-wrapped Minisign signature and public key.
pub fn verify_minisign_signature(
    data: &[u8],
    sig_b64: &str,
    pubkey_b64: &str,
) -> Result<(), String> {
    let pk = decode_public_key_box(pubkey_b64)?;
    let decoded_sig = BASE64_STANDARD
        .decode(sig_b64.trim())
        .map_err(|e| format!("Invalid signature base64: {e}"))?;
    let sig_text = String::from_utf8(decoded_sig)
        .map_err(|e| format!("Invalid signature UTF-8: {e}"))?;
    let sig = Signature::decode(&sig_text)
        .map_err(|e| format!("Invalid Minisign signature format: {e}"))?;
    pk.verify(data, &sig, false)
        .map_err(|e| format!("Cryptographic signature verification failed: {e}"))
}

/// Events emitted by background check/download threads.
#[derive(Clone, Debug)]
pub enum UpdateEvent {
    CheckDone {
        silent: bool,
        result: Result<Option<UpdateInfo>, String>,
    },
    DownloadProgress {
        downloaded: u64,
        total: Option<u64>,
    },
    DownloadDone {
        result: Result<PathBuf, String>,
    },
}

/// High-level OTA state rendered in the title banner and Settings view.
#[derive(Clone, Debug, PartialEq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading { progress: f32, downloaded: u64, total: Option<u64> },
    Verifying,
    ReadyToRestart(PathBuf),
    Error(String),
}

/// Non-blocking OTA update controller owned by `WiScriptsNativeApp`.
pub struct UpdateManager {
    pub status: UpdateStatus,
    pub info: Option<UpdateInfo>,
    pub banner_dismissed: bool,
    pub notes_modal_open: bool,
    pub last_check_label: Option<String>,
    auto_check_pending: Option<Instant>,
    rx: Option<Receiver<UpdateEvent>>,
    pending_relaunch: Option<PathBuf>,
}

impl Default for UpdateManager {
    fn default() -> Self {
        Self {
            status: UpdateStatus::Idle,
            info: None,
            banner_dismissed: false,
            notes_modal_open: false,
            last_check_label: None,
            auto_check_pending: Some(Instant::now() + Duration::from_secs(2)),
            rx: None,
            pending_relaunch: None,
        }
    }
}

/// Snapshot passed to `SettingsView` through `ViewContext`.
#[derive(Clone, Debug)]
pub struct UpdateSnapshot {
    pub status: UpdateStatus,
    pub info: Option<UpdateInfo>,
    pub last_check_label: Option<String>,
}

/// One-shot actions emitted from UI (`SettingsView` or banner) to `UpdateManager`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateCommand {
    CheckNow,
    DownloadAndInstall,
    OpenNotes,
    DismissBanner,
}

impl UpdateManager {
    pub fn snapshot(&self) -> UpdateSnapshot {
        UpdateSnapshot {
            status: self.status.clone(),
            info: self.info.clone(),
            last_check_label: self.last_check_label.clone(),
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self.status,
            UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Verifying
        )
    }

    /// Triggers delayed silent auto-check once and drains background channel events.
    /// Returns `Some(toast_event)` if a user-visible notification should be raised.
    pub fn tick(&mut self, auto_check_enabled: bool, is_ru: bool) -> Option<(String, String, bool)> {
        if let Some(deadline) = self.auto_check_pending {
            if !auto_check_enabled {
                self.auto_check_pending = None;
            } else if Instant::now() >= deadline {
                self.auto_check_pending = None;
                self.start_check(true);
            }
        }

        if let Some(installer) = self.pending_relaunch.take() {
            if let Err(err) = launch_installer_and_exit(&installer) {
                self.status = UpdateStatus::Error(err.clone());
                return Some((
                    if is_ru {
                        "Не удалось запустить установщик".to_owned()
                    } else {
                        "Failed to launch installer".to_owned()
                    },
                    err,
                    true,
                ));
            }
        }

        let mut finished = false;
        let mut toast = None;

        if let Some(rx) = &self.rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    UpdateEvent::CheckDone { silent, result } => {
                        finished = true;
                        self.last_check_label = Some(current_hhmm());
                        match result {
                            Ok(Some(info)) => {
                                let ver = info.version.clone();
                                self.info = Some(info);
                                self.status = UpdateStatus::Available;
                                self.banner_dismissed = false;
                                toast = Some((
                                    if is_ru {
                                        format!("Доступно обновление v{ver}")
                                    } else {
                                        format!("Update v{ver} available")
                                    },
                                    if is_ru {
                                        "Нажмите «Обновить» для установки с проверкой подписи."
                                            .to_owned()
                                    } else {
                                        "Click Update to download and verify the signed installer."
                                            .to_owned()
                                    },
                                    false,
                                ));
                            }
                            Ok(None) => {
                                self.info = None;
                                self.status = UpdateStatus::UpToDate;
                                if !silent {
                                    toast = Some((
                                        if is_ru {
                                            "Установлена последняя версия".to_owned()
                                        } else {
                                            "You are up to date".to_owned()
                                        },
                                        if is_ru {
                                            format!("WiScripts v{APP_VERSION} актуальна.")
                                        } else {
                                            format!("WiScripts v{APP_VERSION} is the latest version.")
                                        },
                                        false,
                                    ));
                                }
                            }
                            Err(err) => {
                                if silent {
                                    log::warn!("Silent OTA update check failed: {err}");
                                    self.status = UpdateStatus::Idle;
                                } else {
                                    self.status = UpdateStatus::Error(err.clone());
                                    toast = Some((
                                        if is_ru {
                                            "Ошибка проверки обновлений".to_owned()
                                        } else {
                                            "Update check failed".to_owned()
                                        },
                                        err,
                                        true,
                                    ));
                                }
                            }
                        }
                    }
                    UpdateEvent::DownloadProgress { downloaded, total } => {
                        let progress = match total {
                            Some(t) if t > 0 => (downloaded as f32 / t as f32).clamp(0.0, 1.0),
                            _ => 0.0,
                        };
                        self.status = UpdateStatus::Downloading {
                            progress,
                            downloaded,
                            total,
                        };
                    }
                    UpdateEvent::DownloadDone { result } => {
                        finished = true;
                        match result {
                            Ok(path) => {
                                self.status = UpdateStatus::ReadyToRestart(path.clone());
                                self.pending_relaunch = Some(path);
                            }
                            Err(err) => {
                                self.status = UpdateStatus::Error(err.clone());
                                toast = Some((
                                    if is_ru {
                                        "Не удалось установить обновление".to_owned()
                                    } else {
                                        "Update installation failed".to_owned()
                                    },
                                    err,
                                    true,
                                ));
                            }
                        }
                    }
                }
            }
        }

        if finished {
            self.rx = None;
        }
        toast
    }

    pub fn handle_command(&mut self, cmd: UpdateCommand) {
        match cmd {
            UpdateCommand::CheckNow => self.start_check(false),
            UpdateCommand::DownloadAndInstall => self.start_download(),
            UpdateCommand::OpenNotes => self.notes_modal_open = true,
            UpdateCommand::DismissBanner => self.banner_dismissed = true,
        }
    }

    pub fn start_check(&mut self, silent: bool) {
        if self.is_busy() {
            return;
        }
        self.status = UpdateStatus::Checking;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let _ = thread::Builder::new()
            .name("wiscripts-ota-check".to_owned())
            .spawn(move || {
                let result = fetch_update_info(APP_VERSION);
                let _ = tx.send(UpdateEvent::CheckDone { silent, result });
            });
    }

    pub fn start_download(&mut self) {
        if self.is_busy() {
            return;
        }
        let Some(info) = self.info.clone() else {
            return;
        };
        self.status = UpdateStatus::Downloading {
            progress: 0.0,
            downloaded: 0,
            total: None,
        };
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let _ = thread::Builder::new()
            .name("wiscripts-ota-dl".to_owned())
            .spawn(move || {
                let result = download_and_verify(&info, &tx);
                let _ = tx.send(UpdateEvent::DownloadDone { result });
            });
    }
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(format!("WiScripts-Native/{APP_VERSION}"))
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))
}

fn fetch_update_info(current_version: &str) -> Result<Option<UpdateInfo>, String> {
    let client = build_http_client(15)?;
    let resp = client
        .get(LATEST_JSON_URL)
        .header("Accept", "application/json")
        .send()
        .map_err(|e| format!("Failed to reach GitHub Releases: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Update server returned HTTP {}", resp.status()));
    }
    let body = resp
        .text()
        .map_err(|e| format!("Failed to read latest.json: {e}"))?;
    let (manifest, artifact) = parse_manifest(&body)?;
    if !is_newer_version(current_version, &manifest.version)? {
        return Ok(None);
    }
    Ok(Some(UpdateInfo {
        version: manifest.version,
        current_version: current_version.to_owned(),
        notes: manifest.notes.filter(|s| !s.trim().is_empty()),
        pub_date: manifest.pub_date,
        url: artifact.url,
        signature_b64: artifact.signature,
    }))
}

fn download_and_verify(
    info: &UpdateInfo,
    tx: &mpsc::Sender<UpdateEvent>,
) -> Result<PathBuf, String> {
    validate_download_url(&info.url)?;
    let client = build_http_client(180)?;
    let mut resp = client
        .get(&info.url)
        .send()
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Installer download returned HTTP {}", resp.status()));
    }
    // Validate final URL after redirects too.
    validate_download_url(resp.url().as_str())?;

    let total = resp.content_length();
    if let Some(len) = total {
        if len > MAX_INSTALLER_BYTES {
            return Err("Installer exceeds maximum allowed size (250 MB)".to_owned());
        }
    }

    let safe_ver: String = info
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    let dest = std::env::temp_dir().join(format!("WiScripts_{safe_ver}_x64-setup.exe"));
    let mut file =
        File::create(&dest).map_err(|e| format!("Failed to create temp installer: {e}"))?;
    let mut all_bytes = Vec::with_capacity(total.unwrap_or(16 * 1024 * 1024) as usize);
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;

    loop {
        let n = resp.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(&dest);
            format!("Network read error: {e}")
        })?;
        if n == 0 {
            break;
        }
        downloaded += n as u64;
        if downloaded > MAX_INSTALLER_BYTES {
            let _ = fs::remove_file(&dest);
            return Err("Installer exceeded maximum allowed size (250 MB)".to_owned());
        }
        file.write_all(&buf[..n]).map_err(|e| {
            let _ = fs::remove_file(&dest);
            format!("Temp file write error: {e}")
        })?;
        all_bytes.extend_from_slice(&buf[..n]);
        let _ = tx.send(UpdateEvent::DownloadProgress { downloaded, total });
    }
    file.flush().map_err(|e| {
        let _ = fs::remove_file(&dest);
        format!("Temp file flush error: {e}")
    })?;
    drop(file);

    // Fail-closed cryptographic verification BEFORE ever launching the installer.
    if let Err(err) = verify_minisign_signature(&all_bytes, &info.signature_b64, MINISIGN_PUBKEY_B64)
    {
        let _ = fs::remove_file(&dest);
        return Err(err);
    }
    Ok(dest)
}

fn launch_installer_and_exit(installer_path: &Path) -> Result<(), String> {
    if !installer_path.is_file() {
        return Err("Verified installer file is missing".to_owned());
    }
    Command::new(installer_path)
        .args(["/P", "/R", "/UPDATE"])
        .spawn()
        .map_err(|e| format!("Failed to start installer: {e}"))?;
    // Exit promptly so NSIS can overwrite the running executable without file locking.
    std::process::exit(0);
}

fn current_hhmm() -> String {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        extern "system" {
            fn GetLocalTime(lp_system_time: *mut SystemTime);
        }
        let mut st = SystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        format!("{:02}:{:02}", st.hour, st.minute)
    }
    #[cfg(not(windows))]
    {
        "now".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_handles_major_minor_patch_and_prerelease() {
        assert!(is_newer_version("1.8.2", "2.0.0").unwrap());
        assert!(is_newer_version("1.8.2", "v1.8.3").unwrap());
        assert!(!is_newer_version("1.8.2", "1.8.2").unwrap());
        assert!(!is_newer_version("2.0.0", "1.8.2").unwrap());
        assert!(is_newer_version("2.0.0-beta.1", "2.0.0").unwrap());
        assert!(is_newer_version("2.0.0-alpha.2", "2.0.0-beta.1").unwrap());
        assert!(!is_newer_version("2.0.0", "2.0.0-rc.1").unwrap());
        assert!(SemVer::parse("1.8").is_err());
        assert!(SemVer::parse("01.8.2").is_err());
    }

    #[test]
    fn embedded_minisign_pubkey_decodes_cleanly() {
        let _pk = decode_public_key_box(MINISIGN_PUBKEY_B64).expect("pubkey must decode");
        assert!(decode_public_key_box("not-a-valid-key").is_err());
    }

    #[test]
    fn parse_live_style_latest_json_accepts_tauri_v2_schema() {
        let sample = r##"{
            "version": "2.0.0",
            "notes": "# Release 2.0.0",
            "pub_date": "2026-12-31T12:00:00Z",
            "platforms": {
                "windows-x86_64": {
                    "signature": "ZmFrZQ==",
                    "url": "https://github.com/widlily-corp/WiScripts_Windows/releases/download/v2.0.0/WiScripts_2.0.0_x64-setup.exe"
                },
                "windows-x86_64-nsis": {
                    "signature": "ZmFrZQ==",
                    "url": "https://github.com/widlily-corp/WiScripts_Windows/releases/download/v2.0.0/WiScripts_2.0.0_x64-setup.exe"
                }
            }
        }"##;
        let (m, art) = parse_manifest(sample).unwrap();
        assert_eq!(m.version, "2.0.0");
        assert!(art.url.ends_with("WiScripts_2.0.0_x64-setup.exe"));
    }

    #[test]
    fn download_url_allowlist_blocks_insecure_and_untrusted_hosts() {
        assert!(validate_download_url(
            "https://github.com/widlily-corp/WiScripts_Windows/releases/download/v2.0.0/WiScripts_2.0.0_x64-setup.exe"
        )
        .is_ok());
        assert!(validate_download_url(
            "https://release-assets.githubusercontent.com/abc/setup.exe"
        )
        .is_ok());
        assert!(validate_download_url("http://github.com/a/b.exe").is_err());
        assert!(validate_download_url("https://evil.example.com/setup.exe").is_err());
    }

    #[test]
    fn verify_minisign_rejects_bad_and_tampered_signatures() {
        assert!(verify_minisign_signature(b"hello", "not-valid-base64!!!", MINISIGN_PUBKEY_B64)
            .is_err());
        assert!(verify_minisign_signature(
            b"tampered",
            "dW50cnVzdGVkIGNvbW1lbnQ6IGZha2UK",
            MINISIGN_PUBKEY_B64
        )
        .is_err());
    }
}
