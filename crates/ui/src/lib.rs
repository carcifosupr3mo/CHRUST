//! egui shell: tabs, URL bar, palette, native pages. No `unsafe`, no WebView types here.
#![deny(unsafe_op_in_unsafe_fn)]
#![forbid(unsafe_code)]

pub mod a11y;
pub mod actions;
pub mod appearance;
pub mod claude;
pub mod command;
pub mod glyphs;
pub mod google;
pub mod icons;
pub mod model;
pub mod monitor;
pub mod newtab;
pub mod omnibox;
pub mod onboarding;
pub mod pages;
pub mod palette;
pub mod password_setup;
pub mod privacy;
pub mod reader;
pub mod rustpass;
pub mod safe_text;
pub mod settings_page;
pub mod sheet;
pub mod shell;
pub mod shortcut_editor;
pub mod shortcuts;
pub mod suggest;
pub mod theme;
pub mod widgets;

pub use actions::Action;
pub use model::{Model, TabId, TabLayout, ThemeMode};
pub use shell::{Shell, ShellOutput};
