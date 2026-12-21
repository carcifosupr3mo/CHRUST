//! Resource management: hardware profile, hibernation policy, RAM cap, metrics.
//!
//! Pure logic (clock and process inspection are injected) so that it is fully testable.
#![forbid(unsafe_code)]

pub mod clock;
pub mod habits;
pub mod metrics;
pub mod policy;
pub mod profile;

pub use clock::{Clock, ManualClock, SystemClock};
pub use policy::{Config, TabRun, TabSnapshot, Transition};
pub use profile::{Profile, Thresholds};
