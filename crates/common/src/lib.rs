//! Shared types: paths, errors, thread messages, logging, panic hook.
#![deny(unsafe_op_in_unsafe_fn)]

pub mod error;
pub mod files;
pub mod fsutil;
pub mod logging;
pub mod messages;
pub mod paths;
pub mod settings;
pub mod sys;

/// Product name: single place to rename the application.
pub const APP_NAME: &str = "Chrust";
/// Executable file name.
pub const EXE_NAME: &str = "Chrust.exe";

/// Identificatore casuale di 32 cifre esadecimali (nomi di file e record, non segreti).
pub fn new_uid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let half = || {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.finish()
    };
    format!("{:016x}{:016x}", half(), half())
}

pub use error::{Error, Result};
