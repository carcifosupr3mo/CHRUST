//! Process metrics: RAM of the Chrust process tree and system free memory.

use std::collections::HashMap;
use sysinfo::{MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Snapshot {
    /// Working set of Chrust.exe plus its WebView2 descendants.
    pub tree_mb: f64,
    /// Working set of Chrust.exe alone (the shell).
    pub shell_mb: f64,
    /// Number of `msedgewebview2.exe` processes in the tree.
    pub webview_procs: usize,
    pub free_pct: f64,
    pub total_mb: f64,
    /// CPU usage of the shell process in percent of one core (0..100*cores).
    pub shell_cpu_pct: f32,
}

/// Abstraction so that the policy can be tested without a real system.
pub trait ProcessInspector {
    fn snapshot(&mut self, root_pid: u32) -> Snapshot;
}

pub struct SysinfoInspector {
    sys: System,
}

impl SysinfoInspector {
    pub fn new() -> Option<Self> {
        Some(Self {
            sys: System::new().ok()?,
        })
    }
}

impl SysinfoInspector {
    /// Per-process breakdown `(name, pid, MB)` of the tree below `root`, biggest first.
    pub fn breakdown(&mut self, root: u32) -> Vec<(String, u32, f64)> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        let procs = self.sys.processes();
        let tree = descendants(
            procs
                .iter()
                .map(|(p, pr)| (p.as_u32(), pr.parent().map(|x| x.as_u32()))),
            root,
        );
        let mut v: Vec<(String, u32, f64)> = tree
            .into_iter()
            .filter_map(|pid| {
                procs.get(&Pid::from_u32(pid)).map(|p| {
                    (
                        p.name().to_string_lossy().to_string(),
                        pid,
                        p.memory() as f64 / 1_048_576.0,
                    )
                })
            })
            .collect();
        v.sort_by(|a, b| b.2.total_cmp(&a.2));
        v
    }
}

impl ProcessInspector for SysinfoInspector {
    fn snapshot(&mut self, root_pid: u32) -> Snapshot {
        self.sys
            .refresh_memory_specifics(MemoryRefreshKind::everything());
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );
        let total = self.sys.total_memory() as f64;
        let free = self.sys.available_memory() as f64;
        let procs = self.sys.processes();
        let tree = descendants(
            procs
                .iter()
                .map(|(p, pr)| (p.as_u32(), pr.parent().map(|x| x.as_u32()))),
            root_pid,
        );
        let mut s = Snapshot {
            free_pct: if total > 0.0 {
                free / total * 100.0
            } else {
                100.0
            },
            total_mb: total / 1_048_576.0,
            ..Default::default()
        };
        for pid in tree {
            if let Some(p) = procs.get(&Pid::from_u32(pid)) {
                let mb = p.memory() as f64 / 1_048_576.0;
                s.tree_mb += mb;
                if pid == root_pid {
                    s.shell_mb = mb;
                    s.shell_cpu_pct = p.cpu_usage();
                } else if p
                    .name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("msedgewebview2")
                {
                    s.webview_procs += 1;
                }
            }
        }
        s
    }
}

/// All pids that descend from `root` (including `root`), given `(pid, parent)` pairs.
pub fn descendants(pairs: impl Iterator<Item = (u32, Option<u32>)>, root: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, parent) in pairs {
        if let Some(p) = parent {
            children.entry(p).or_default().push(pid);
        }
    }
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        if let Some(c) = children.get(&out[i]) {
            for &ch in c {
                if !out.contains(&ch) {
                    out.push(ch);
                }
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_tree() {
        let pairs = vec![
            (1, None),
            (2, Some(1)),
            (3, Some(2)),
            (4, Some(9)),
            (5, Some(1)),
        ];
        let mut d = descendants(pairs.into_iter(), 1);
        d.sort();
        assert_eq!(d, vec![1, 2, 3, 5]);
    }

    #[test]
    fn real_snapshot_of_this_process() {
        let mut i = SysinfoInspector::new().expect("sysinfo available");
        let s = i.snapshot(std::process::id());
        assert!(s.shell_mb > 0.0);
        assert!(s.total_mb > 100.0);
        assert!(s.free_pct > 0.0 && s.free_pct <= 100.0);
    }
}
