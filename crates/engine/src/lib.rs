//! WebView2 management: tabs, events, bounds, screenshots.
//!
//! Everything here lives on the main (STA) thread: `wry::WebView` is not `Send`.
#![deny(unsafe_op_in_unsafe_fn)]

pub mod capture;
pub mod engine;
pub use engine::AgentScope;
pub mod extensions;
mod isolated;
pub mod keys;
mod nested;
mod pulse;

pub use extensions::ExtensionInfo;
pub use keys::{KeyPress, Mods, Reserved};

pub use engine::{
    ANY_TEMPORARY, Engine, EngineEvent, FilterStats, PxRect, RamPolicy, RequestFilter, TabId,
    TabOptions, browser_args, https_upgrade, is_risky_download,
};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("WebView2 runtime not available: {0}")]
    RuntimeMissing(String),
    #[error("webview error: {0}")]
    WebView(#[from] wry::Error),
    #[error("unknown tab {0}")]
    NoSuchTab(TabId),
    #[error("capture failed: {0}")]
    Capture(String),
    #[error("webview2 com error: {0}")]
    Com(String),
}

/// Returns the installed WebView2 Runtime version.
pub fn runtime_version() -> Result<String, EngineError> {
    wry::webview_version().map_err(|e| EngineError::RuntimeMissing(e.to_string()))
}
