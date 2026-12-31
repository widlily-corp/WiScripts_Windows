//! Conditional bridge for event emission and handle passing.
//!
//! When `feature = "tauri-app"` is enabled, these re-export `tauri::AppHandle`
//! and `tauri::Emitter` directly with zero runtime overhead or signature changes
//! for the Tauri desktop app.
//!
//! When `feature = "tauri-app"` is disabled (e.g. `wiscripts-native` GPU UI),
//! `AppHandle` is a lightweight cloneable callback sink that delivers events
//! as `(event_name, serde_json::Value)` with zero Tauri/WebView2 linkage.

#[cfg(feature = "tauri-app")]
pub use tauri::AppHandle;
#[cfg(feature = "tauri-app")]
pub use tauri::Emitter;

#[cfg(not(feature = "tauri-app"))]
pub trait Emitter {
    fn emit<S: serde::Serialize>(&self, event: &str, payload: S) -> Result<(), String>;
}

#[cfg(not(feature = "tauri-app"))]
#[derive(Clone)]
pub struct AppHandle {
    sink: std::sync::Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>,
}

#[cfg(not(feature = "tauri-app"))]
impl AppHandle {
    /// Creates an event-sink handle that forwards emitted events to `sink`.
    pub fn with_sink<F>(sink: F) -> Self
    where
        F: Fn(&str, serde_json::Value) + Send + Sync + 'static,
    {
        Self {
            sink: std::sync::Arc::new(sink),
        }
    }

    /// Creates a no-op handle that silently discards emitted events.
    pub fn noop() -> Self {
        Self::with_sink(|_, _| {})
    }
}

#[cfg(not(feature = "tauri-app"))]
impl Emitter for AppHandle {
    fn emit<S: serde::Serialize>(&self, event: &str, payload: S) -> Result<(), String> {
        let value = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        (self.sink)(event, value);
        Ok(())
    }
}
