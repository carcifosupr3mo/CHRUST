//! Resource manager glue: worker thread for metrics, policy configuration, counters.

use crossbeam_channel::{Receiver, Sender};
use resource_mgr::metrics::{ProcessInspector, Snapshot, SysinfoInspector};
use resource_mgr::{Config, Profile, SystemClock};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub const METRICS_INTERVAL: Duration = Duration::from_secs(5);

pub struct Resources {
    pub clock: SystemClock,
    pub cfg: Config,
    pub profile: Profile,
    pub latest: Snapshot,
    /// Sum of the estimated RAM of tabs at the moment they were hibernated (§5.5.2).
    pub saved_mb: f64,
    /// Hibernations waiting for the page state (scroll, dirty) to arrive.
    pub pending_hibernate: HashSet<u64>,
    /// RAM estimate taken when the hibernation was requested (before other tabs die).
    pub pending_est: HashMap<u64, f64>,
    /// Scroll positions to restore once a re-created tab finishes loading.
    pub pending_scroll: HashMap<u64, (f64, f64)>,
    /// Last page state answers, keyed by tab (used by the self-test).
    pub last_state: HashMap<u64, String>,
    /// Results of `Engine::eval_cb` (tab, tag, json), consumed by the self-test.
    pub evals: Vec<(u64, u64, String)>,
    pub got_snapshot: bool,
    /// Number of snapshots received so far (the self-test waits for it to grow).
    pub seq: u64,
    /// RAM fisica totale (GB, arrotondata).
    pub ram_gb: u64,
    rx: Receiver<Snapshot>,
    probe_tx: Sender<()>,
}

impl Resources {
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let ram_gb = {
            let mut s = SysinfoInspector::new();
            s.as_mut().map_or(16, |i| {
                (i.snapshot(std::process::id()).total_mb / 1024.0).round() as u64
            })
        };
        let profile = Profile::detect(threads, ram_gb);
        let cfg = Config::new(profile.thresholds());
        tracing::info!(
            "hardware profile: {} ({threads} threads, {ram_gb} GB)",
            profile.name()
        );

        let (tx, rx) = crossbeam_channel::unbounded();
        let (probe_tx, probe_rx) = crossbeam_channel::unbounded::<()>();
        let spawned = std::thread::Builder::new()
            .name("metrics".into())
            .spawn(move || {
                let Some(mut inspector) = SysinfoInspector::new() else {
                    tracing::warn!("sysinfo unavailable: metrics disabled");
                    return;
                };
                let pid = std::process::id();
                loop {
                    // Wakes up every 5 s, or immediately when a probe is requested.
                    match probe_rx.recv_timeout(METRICS_INTERVAL) {
                        Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                        Ok(()) | Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                    }
                    if tx.send(inspector.snapshot(pid)).is_err() {
                        break;
                    }
                    wake();
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("cannot start metrics thread: {e}");
        }
        Self {
            clock: SystemClock::default(),
            cfg,
            profile,
            ram_gb,
            latest: Snapshot::default(),
            saved_mb: 0.0,
            pending_hibernate: HashSet::new(),
            pending_est: HashMap::new(),
            pending_scroll: HashMap::new(),
            last_state: HashMap::new(),
            evals: Vec::new(),
            got_snapshot: false,
            seq: 0,
            rx,
            probe_tx,
        }
    }

    /// Requests an immediate metrics snapshot from the worker.
    pub fn probe(&self) {
        let _ = self.probe_tx.send(());
    }

    /// Returns true if a fresh snapshot arrived.
    pub fn poll(&mut self) -> bool {
        let mut fresh = false;
        while let Ok(s) = self.rx.try_recv() {
            self.latest = s;
            self.got_snapshot = true;
            self.seq += 1;
            fresh = true;
        }
        fresh
    }
}
