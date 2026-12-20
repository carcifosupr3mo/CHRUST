//! Injectable monotonic clock (milliseconds).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// Real clock, with an optional acceleration offset used by the self-test
/// to jump minutes ahead (`advance`).
#[derive(Debug, Clone)]
pub struct SystemClock {
    start: Instant,
    offset: Arc<AtomicU64>,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            offset: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl SystemClock {
    /// Moves the clock forward (self-test "accelerated clock").
    pub fn advance(&self, ms: u64) {
        self.offset.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64 + self.offset.load(Ordering::SeqCst)
    }
}

/// Fully manual clock for deterministic unit tests.
#[derive(Debug, Clone, Default)]
pub struct ManualClock(Arc<AtomicU64>);

impl ManualClock {
    pub fn new(start_ms: u64) -> Self {
        Self(Arc::new(AtomicU64::new(start_ms)))
    }
    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_and_accelerated_clocks() {
        let m = ManualClock::new(10);
        m.advance(5);
        assert_eq!(m.now_ms(), 15);
        let s = SystemClock::default();
        let a = s.now_ms();
        s.advance(60_000);
        assert!(s.now_ms() >= a + 60_000);
    }
}
