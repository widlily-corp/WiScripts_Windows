//! Non-blocking background worker bridge between `wiscripts-native` and `wiscripts_windows_lib`.
//!
//! All Win32 queries, PowerShell/CLI runners, and filesystem scans run on named background
//! threads (`"wiscripts-bg"`) with `catch_unwind` isolation so slow calls or panics never
//! stall or crash the GPU render loop.

pub use wiscripts_windows_lib;

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use wiscripts_windows_lib::metrics::{
    collect_temperatures, MetricsCollector, SystemMetricsPayload, SystemTemperaturesPayload,
};
use wiscripts_windows_lib::runner::{DryRunRunner, RealRunner};
use wiscripts_windows_lib::AppHandle;

/// Event forwarded from `wiscripts_windows_lib` background operations to the UI thread.
#[derive(Debug, Clone)]
pub struct UiEvent {
    pub event: String,
    pub payload_json: String,
}

/// Builds a lightweight `AppHandle` callback sink that forwards progress/output events
/// (`"task-progress"`, `"script-output-line"`, `"disk-scan-progress"`) over `tx`.
pub fn event_app_handle(tx: Sender<UiEvent>) -> AppHandle {
    AppHandle::with_sink(move |event, value| {
        let _ = tx.send(UiEvent {
            event: event.to_string(),
            payload_json: value.to_string(),
        });
    })
}

/// Spawns a panic-isolated background job on a named `"wiscripts-bg"` thread.
///
/// Always returns promptly without blocking the caller. If the task panics, the panic
/// payload is captured and delivered as `Err(String)`.
pub fn spawn_bg<T, F>(task: F) -> Receiver<Result<T, String>>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    let spawn_res = std::thread::Builder::new()
        .name("wiscripts-bg".to_string())
        .spawn(move || {
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)) {
                Ok(res) => res,
                Err(payload) => {
                    let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                        (*s).to_string()
                    } else if let Some(s) = payload.downcast_ref::<String>() {
                        s.clone()
                    } else {
                        "unknown panic payload".to_string()
                    };
                    Err(format!("Background task panicked: {msg}"))
                }
            };
            let _ = tx.send(result);
        });

    if let Err(err) = spawn_res {
        let (err_tx, err_rx) = mpsc::channel();
        let _ = err_tx.send(Err(format!("Failed to spawn background thread: {err}")));
        return err_rx;
    }

    rx
}

/// Non-blocking single-flight polling slot for native views.
///
/// Call [`PolledSlot::start`] to dispatch work on a background thread and call
/// [`PolledSlot::poll`] once per frame; it returns `true` only when new data or an error
/// arrived so the caller can trigger a repaint without busy-spinning.
pub struct PolledSlot<T> {
    pub in_flight: bool,
    pub data: Option<T>,
    pub error: Option<String>,
    pub last_updated: Option<Instant>,
    rx: Option<Receiver<Result<T, String>>>,
}

impl<T> Default for PolledSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> PolledSlot<T> {
    /// Creates an empty idle slot.
    pub fn new() -> Self {
        Self {
            in_flight: false,
            data: None,
            error: None,
            last_updated: None,
            rx: None,
        }
    }

    /// Launches `task` on a background thread if no request is currently in flight.
    /// Returns `true` if the task was spawned.
    pub fn start<F>(&mut self, task: F) -> bool
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, String> + Send + 'static,
    {
        if self.in_flight {
            return false;
        }
        self.in_flight = true;
        self.error = None;
        self.rx = Some(spawn_bg(task));
        true
    }

    /// Polls the background receiver without blocking.
    /// Returns `true` if a result arrived (or channel disconnected) and state changed.
    pub fn poll(&mut self) -> bool {
        let outcome = match self.rx.as_ref() {
            Some(rx) => match rx.try_recv() {
                Ok(res) => Some(res),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    Some(Err("Background worker exited without returning a result".to_string()))
                }
            },
            None => return false,
        };

        self.in_flight = false;
        self.rx = None;

        if let Some(res) = outcome {
            match res {
                Ok(value) => {
                    self.data = Some(value);
                    self.error = None;
                    self.last_updated = Some(Instant::now());
                }
                Err(err) => {
                    self.error = Some(err);
                }
            }
        }
        true
    }

    /// Returns `true` when the slot is idle and has never updated or exceeded `interval`.
    pub fn is_stale(&self, interval: Duration) -> bool {
        !self.in_flight
            && self
                .last_updated
                .map(|ts| ts.elapsed() >= interval)
                .unwrap_or(true)
    }

    /// Clears the last error message without discarding cached data.
    pub fn clear_error(&mut self) {
        self.error = None;
    }

    /// Resets cached data, error, timestamp, and drops any pending receiver.
    pub fn reset(&mut self) {
        self.in_flight = false;
        self.data = None;
        self.error = None;
        self.last_updated = None;
        self.rx = None;
    }
}

/// Real system telemetry snapshot collected via `wiscripts_windows_lib::metrics` and Win32 APIs.
/// Zero mock values: unavailable hardware readings remain `None`.
#[derive(Debug, Clone)]
pub struct MetricsSnapshot {
    pub metrics: SystemMetricsPayload,
    pub temperatures: Option<SystemTemperaturesPayload>,
    pub uptime_secs: Option<u64>,
    pub process_count: Option<usize>,
    pub is_elevated: bool,
}

/// Collects live CPU/RAM/disk/network metrics plus authentic uptime and process count.
/// Temperature probing is left optional (`None`) so high-frequency 1 Hz polling never stalls on WMI.
pub fn fetch_metrics_snapshot(collector: &Mutex<MetricsCollector>) -> Result<MetricsSnapshot, String> {
    let metrics = {
        let mut guard = collector
            .lock()
            .map_err(|_| "MetricsCollector mutex was poisoned".to_string())?;
        guard.collect().map_err(|e| e.to_string())?
    };

    Ok(MetricsSnapshot {
        metrics,
        temperatures: None,
        uptime_secs: query_uptime_secs(),
        process_count: query_process_count(),
        is_elevated: is_elevated(),
    })
}

/// Collects live metrics together with real hardware temperatures (NVML/ADL/LHM/OHM/ACPI).
/// Intended for slower refresh cadences (~5 s) on a background thread.
pub fn fetch_metrics_snapshot_with_temps(
    collector: &Mutex<MetricsCollector>,
) -> Result<MetricsSnapshot, String> {
    let mut snapshot = fetch_metrics_snapshot(collector)?;
    snapshot.temperatures = collect_temperatures().ok();
    Ok(snapshot)
}

/// Collects real hardware temperature sensors from `wiscripts_windows_lib::metrics`.
pub fn fetch_temperatures() -> Result<SystemTemperaturesPayload, String> {
    collect_temperatures().map_err(|e| e.to_string())
}

/// Creates a live command runner for backend modules accepting `&dyn CommandRunner`.
pub fn real_runner() -> RealRunner {
    RealRunner::new()
}

/// Creates a dry-run command runner for safe previews and simulations.
pub fn dry_run_runner() -> DryRunRunner {
    DryRunRunner::new()
}

/// Returns `true` when the current process token has Administrator elevation.
pub fn is_elevated() -> bool {
    wiscripts_windows_lib::winapi::check_is_elevated()
}

/// Opens an `http://` or `https://` URL in the user's default browser without spawning a console window.
pub fn open_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(format!("Refusing to open non-HTTP(S) URL: '{trimmed}'"));
    }
    shell_execute("open", trimmed, None, 1)
}

/// Opens a file or folder path in Windows File Explorer without spawning a console window.
/// For files, selects the item in its parent folder (`/select,`).
pub fn open_path_in_explorer(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Path cannot be empty".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let p = std::path::Path::new(trimmed);
        let mut cmd = std::process::Command::new("explorer.exe");
        if p.is_file() {
            cmd.arg(format!("/select,{trimmed}"));
        } else {
            cmd.arg(trimmed);
        }
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to launch explorer.exe for '{trimmed}': {e}"))
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = trimmed;
        Err("Explorer integration is only available on Windows".to_string())
    }
}

/// Relaunches the current executable with UAC Administrator elevation (`ShellExecuteW` `"runas"`).
pub fn relaunch_elevated() -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Failed to resolve current executable path: {e}"))?;
    let exe_str = exe.to_string_lossy();
    let cwd = exe.parent().map(|p| p.to_string_lossy().into_owned());
    shell_execute("runas", &exe_str, cwd.as_deref(), 1)
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
fn shell_execute(verb: &str, target: &str, dir: Option<&str>, show_cmd: i32) -> Result<(), String> {
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: isize,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    let op_w = to_wide_null(verb);
    let file_w = to_wide_null(target);
    let dir_w = dir.map(to_wide_null);
    let dir_ptr = dir_w
        .as_ref()
        .map(|v| v.as_ptr())
        .unwrap_or(std::ptr::null());

    // ShellExecuteW returns > 32 on success.
    let result = unsafe {
        ShellExecuteW(
            0,
            op_w.as_ptr(),
            file_w.as_ptr(),
            std::ptr::null(),
            dir_ptr,
            show_cmd,
        )
    };
    if result > 32 {
        Ok(())
    } else {
        Err(format!(
            "ShellExecuteW('{verb}', '{target}') failed with code {result}"
        ))
    }
}

#[cfg(not(target_os = "windows"))]
fn shell_execute(_verb: &str, _target: &str, _dir: Option<&str>, _show_cmd: i32) -> Result<(), String> {
    Err("ShellExecuteW is only available on Windows".to_string())
}

#[cfg(target_os = "windows")]
fn query_uptime_secs() -> Option<u64> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }
    Some(unsafe { GetTickCount64() } / 1000)
}

#[cfg(not(target_os = "windows"))]
fn query_uptime_secs() -> Option<u64> {
    None
}

#[cfg(target_os = "windows")]
fn query_process_count() -> Option<usize> {
    #[link(name = "kernel32")]
    extern "system" {
        fn K32EnumProcesses(
            lpid_process: *mut u32,
            cb: u32,
            lpcb_needed: *mut u32,
        ) -> i32;
    }

    // Stack buffer holds up to 2048 PIDs without heap allocation.
    let mut pids = [0u32; 2048];
    let mut bytes_needed: u32 = 0;
    let ok = unsafe {
        K32EnumProcesses(
            pids.as_mut_ptr(),
            std::mem::size_of_val(&pids) as u32,
            &mut bytes_needed,
        )
    };
    if ok != 0 {
        Some((bytes_needed as usize) / std::mem::size_of::<u32>())
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
fn query_process_count() -> Option<usize> {
    None
}
