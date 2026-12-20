//! Ad blocking (Brave `adblock` engine), cosmetic filters, userscripts, custom CSS, dark mode.
#![forbid(unsafe_code)]

pub mod blocker;
pub mod darkmode;
pub mod userscript;

pub use blocker::{AdBlocker, CosmeticResult};
