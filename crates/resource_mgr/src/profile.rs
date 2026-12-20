//! Automatic hardware profile (§5.5.1).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Eco,
    Balanced,
    Workstation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    /// Idle time before a tab is frozen (soft suspend).
    pub soft_ms: u64,
    /// Idle time before a tab is hibernated (WebView destroyed).
    pub hard_ms: u64,
    /// RAM cap for Chrust + WebView2 processes.
    pub ram_cap_mb: u64,
}

const MIN: u64 = 60_000;

impl Profile {
    /// Eco: <= 4 logical threads or <= 16 GB. Workstation: >= 32 GB and >= 8 threads.
    pub fn detect(logical_threads: usize, ram_gb: u64) -> Self {
        if logical_threads <= 4 || ram_gb <= 16 {
            Profile::Eco
        } else if ram_gb >= 32 && logical_threads >= 8 {
            Profile::Workstation
        } else {
            Profile::Balanced
        }
    }

    pub fn thresholds(self) -> Thresholds {
        match self {
            Profile::Eco => Thresholds {
                soft_ms: 3 * MIN,
                hard_ms: 10 * MIN,
                ram_cap_mb: 2 * 1024,
            },
            Profile::Balanced => Thresholds {
                soft_ms: 5 * MIN,
                hard_ms: 20 * MIN,
                ram_cap_mb: 4 * 1024,
            },
            Profile::Workstation => Thresholds {
                soft_ms: 10 * MIN,
                hard_ms: 45 * MIN,
                ram_cap_mb: 8 * 1024,
            },
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Profile::Eco => "Eco",
            Profile::Balanced => "Bilanciato",
            Profile::Workstation => "Workstation",
        }
    }

    /// Worker threads for the background runtime (2 on weak machines).
    pub fn worker_threads(self) -> usize {
        match self {
            Profile::Eco => 2,
            _ => 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_matches_spec_table() {
        assert_eq!(Profile::detect(4, 16), Profile::Eco); // i3 7th gen, 16 GB
        assert_eq!(Profile::detect(16, 16), Profile::Eco);
        assert_eq!(Profile::detect(4, 64), Profile::Eco);
        assert_eq!(Profile::detect(8, 24), Profile::Balanced);
        assert_eq!(Profile::detect(8, 32), Profile::Workstation);
        assert_eq!(Profile::detect(16, 64), Profile::Workstation);
    }

    #[test]
    fn thresholds_match_spec_table() {
        let t = Profile::Eco.thresholds();
        assert_eq!(
            (t.soft_ms, t.hard_ms, t.ram_cap_mb),
            (180_000, 600_000, 2048)
        );
        let t = Profile::Balanced.thresholds();
        assert_eq!(
            (t.soft_ms, t.hard_ms, t.ram_cap_mb),
            (300_000, 1_200_000, 4096)
        );
        let t = Profile::Workstation.thresholds();
        assert_eq!(
            (t.soft_ms, t.hard_ms, t.ram_cap_mb),
            (600_000, 2_700_000, 8192)
        );
    }
}
