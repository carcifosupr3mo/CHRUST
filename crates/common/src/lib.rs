//! Shared types: paths, errors, thread messages, logging, panic hook.
#![deny(unsafe_op_in_unsafe_fn)]

pub mod error;
pub mod files;
pub mod fsutil;
pub mod logging;
pub mod messages;
pub mod paths;
pub mod settings;

/// Product name: single place to rename the application.
pub const APP_NAME: &str = "Chrust";
/// Executable file name.
pub const EXE_NAME: &str = "Chrust.exe";

pub use error::{Error, Result};
