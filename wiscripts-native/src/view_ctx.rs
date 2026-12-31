//! Shared per-frame rendering context passed to all 25 native Liquid Glass views.

use std::collections::VecDeque;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use wiscripts_windows_lib::metrics::MetricsCollector;
use wiscripts_windows_lib::AppHandle;

use crate::backend::{self, MetricsSnapshot, UiEvent};
use crate::i18n::{self, Lang};
use crate::nav::TabId;
use crate::settings_store::NativeSettings;
use crate::theme::GlassTheme;
use crate::widgets::BadgeTone;

/// Current synchronized WiScripts application version.
pub const APP_VERSION: &str = "2.0.1";

/// Transient floating toast notification rendered by the app shell.
#[derive(Clone, Debug)]
pub struct ToastMessage {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub tone: BadgeTone,
    pub created_at: Instant,
    pub ttl_secs: f32,
}

/// Rolling ring-buffer history of authentic system metrics (zero mock samples).
#[derive(Clone, Debug)]
pub struct MetricsHistory {
    pub cpu: VecDeque<f32>,
    pub ram: VecDeque<f32>,
    pub disk_read: VecDeque<f32>,
    pub disk_write: VecDeque<f32>,
    pub net_rx: VecDeque<f32>,
    pub net_tx: VecDeque<f32>,
    pub capacity: usize,
}

impl Default for MetricsHistory {
    fn default() -> Self {
        Self::new(90)
    }
}

impl MetricsHistory {
    /// Creates an empty rolling history holding up to `capacity` samples.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(8);
        Self {
            cpu: VecDeque::with_capacity(cap),
            ram: VecDeque::with_capacity(cap),
            disk_read: VecDeque::with_capacity(cap),
            disk_write: VecDeque::with_capacity(cap),
            net_rx: VecDeque::with_capacity(cap),
            net_tx: VecDeque::with_capacity(cap),
            capacity: cap,
        }
    }

    /// Appends one real telemetry snapshot, dropping oldest samples beyond `capacity`.
    pub fn push(&mut self, snap: &MetricsSnapshot) {
        let m = &snap.metrics;
        push_capped(&mut self.cpu, m.cpu_usage_percent, self.capacity);
        push_capped(&mut self.ram, m.memory_usage_percent, self.capacity);
        push_capped(
            &mut self.disk_read,
            (m.disk_read_bytes_per_sec / (1024.0 * 1024.0)) as f32,
            self.capacity,
        );
        push_capped(
            &mut self.disk_write,
            (m.disk_write_bytes_per_sec / (1024.0 * 1024.0)) as f32,
            self.capacity,
        );
        push_capped(
            &mut self.net_rx,
            (m.network_rx_bytes_per_sec / 1024.0) as f32,
            self.capacity,
        );
        push_capped(
            &mut self.net_tx,
            (m.network_tx_bytes_per_sec / 1024.0) as f32,
            self.capacity,
        );
    }
}

#[inline]
fn push_capped(buf: &mut VecDeque<f32>, value: f32, capacity: usize) {
    if buf.len() >= capacity {
        buf.pop_front();
    }
    buf.push_back(if value.is_finite() { value } else { 0.0 });
}

/// Shared state & commands passed to every tab view's `render(&mut self, ui, ctx)`.
pub struct ViewContext<'a> {
    pub theme: &'a mut GlassTheme,
    pub lang: &'a mut Lang,
    pub settings: &'a mut NativeSettings,
    pub is_elevated: bool,
    pub shader_ready: bool,
    pub fps: f32,
    pub frame_ms: f32,
    pub ram_mb: f32,
    pub app_version: &'static str,
    pub metrics_collector: &'a Arc<Mutex<MetricsCollector>>,
    pub latest_metrics: Option<&'a MetricsSnapshot>,
    pub metrics_history: &'a MetricsHistory,
    pub event_tx: &'a Sender<UiEvent>,
    pub recent_events: &'a [UiEvent],
    pub active_tab: TabId,
    pub navigate_to: Option<TabId>,
    pub settings_dirty: bool,
    pub apply_dwm: bool,
    pub relaunch_admin: bool,
    pub update_snapshot: crate::updater::UpdateSnapshot,
    pub update_cmd: Option<crate::updater::UpdateCommand>,
    pub toasts: &'a mut Vec<ToastMessage>,
    pub next_toast_id: &'a mut u64,
}

impl<'a> ViewContext<'a> {
    /// Queues a floating toast notification.
    pub fn toast(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        tone: BadgeTone,
    ) {
        let id = *self.next_toast_id;
        *self.next_toast_id = self.next_toast_id.wrapping_add(1);
        let ttl = match tone {
            BadgeTone::Danger | BadgeTone::Warning => 6.0,
            _ => 4.2,
        };
        if self.toasts.len() >= 5 {
            self.toasts.remove(0);
        }
        self.toasts.push(ToastMessage {
            id,
            title: title.into(),
            body: body.into(),
            tone,
            created_at: Instant::now(),
            ttl_secs: ttl,
        });
    }

    /// Requests tab navigation processed at the end of the frame.
    #[inline]
    pub fn navigate(&mut self, tab: TabId) {
        self.navigate_to = Some(tab);
    }

    /// Looks up a localized string from the embedded JSON locales (`ru.json`/`en.json`).
    #[inline]
    pub fn t<'k>(&self, key: &'k str) -> &'k str {
        i18n::t(*self.lang, key)
    }

    /// Looks up a native-only UI string from `i18n::native_str`.
    #[inline]
    pub fn ns<'k>(&self, key: &'k str) -> &'k str {
        i18n::native_str(*self.lang, key)
    }

    /// Convenience helper returning `true` when the active language is Russian.
    #[inline]
    pub fn is_ru(&self) -> bool {
        matches!(*self.lang, Lang::Ru)
    }

    /// Marks `NativeSettings` as modified so the shell debounces a disk save.
    #[inline]
    pub fn mark_settings_dirty(&mut self) {
        self.settings_dirty = true;
    }

    /// Requests re-applying Win32 DWM dark mode, rounded corners, and backdrop material.
    #[inline]
    pub fn request_dwm_apply(&mut self) {
        self.apply_dwm = true;
    }

    /// Requests relaunching the application with UAC Administrator elevation.
    #[inline]
    pub fn request_relaunch_admin(&mut self) {
        self.relaunch_admin = true;
    }

    /// Constructs a backend `AppHandle` wired to stream progress events to the UI thread.
    #[inline]
    pub fn event_handle(&self) -> AppHandle {
        backend::event_app_handle(self.event_tx.clone())
    }
}
