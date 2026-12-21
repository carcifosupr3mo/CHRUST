//! Freeze / hibernate decisions (§5.5.2). Pure functions over tab snapshots.

use crate::profile::Thresholds;

pub type TabId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabRun {
    Active,
    Frozen,
    Hibernated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    Freeze,
    Hibernate,
}

/// Everything the policy needs to know about a tab.
#[derive(Debug, Clone)]
pub struct TabSnapshot {
    pub id: TabId,
    pub url: String,
    pub run: TabRun,
    /// Shown on screen right now (also in Split View).
    pub visible: bool,
    pub pinned: bool,
    pub last_used_ms: u64,
    pub audio_playing: bool,
    /// Camera / microphone / screen sharing in use.
    pub media_capture: bool,
    /// Form with unsent edits.
    pub dirty: bool,
    pub downloading: bool,
    /// New-tab page / crashed page: no WebView, nothing to do.
    pub native_page: bool,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub thresholds: Thresholds,
    /// Domains that are never suspended (default: meet.google.com).
    pub whitelist: Vec<String>,
    /// Pinned tabs may be frozen but never hibernated unless this is set.
    pub hibernate_pinned: bool,
    /// Free RAM percentage under which pressure mode kicks in.
    pub pressure_free_pct: f64,
    /// A tab unused for less than this is spared by pressure mode.
    pub pressure_idle_ms: u64,
    /// Tabs playing audio are never suspended (default: true).
    pub protect_audio: bool,
}

impl Config {
    pub fn new(thresholds: Thresholds) -> Self {
        Self {
            thresholds,
            whitelist: vec!["meet.google.com".into()],
            hibernate_pinned: false,
            pressure_free_pct: 10.0,
            pressure_idle_ms: 120_000,
            protect_audio: true,
        }
    }
}

pub fn host_of(url: &str) -> &str {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit('@').next().unwrap_or(host);
    host.split(':').next().unwrap_or(host)
}

pub fn is_whitelisted(url: &str, whitelist: &[String]) -> bool {
    let h = host_of(url).to_ascii_lowercase();
    whitelist.iter().any(|w| {
        let w = w.to_ascii_lowercase();
        h == w || h.ends_with(&format!(".{w}"))
    })
}

/// Hard exclusions: such a tab is never suspended nor hibernated.
fn protected(t: &TabSnapshot, cfg: &Config) -> bool {
    t.visible
        || t.native_page
        || (t.audio_playing && cfg.protect_audio)
        || t.media_capture
        || t.dirty
        || t.downloading
        || is_whitelisted(&t.url, &cfg.whitelist)
}

pub fn can_freeze(t: &TabSnapshot, cfg: &Config) -> bool {
    t.run == TabRun::Active && !protected(t, cfg)
}

pub fn can_hibernate(t: &TabSnapshot, cfg: &Config) -> bool {
    t.run != TabRun::Hibernated && !protected(t, cfg) && (!t.pinned || cfg.hibernate_pinned)
}

/// Idle-time based transitions.
pub fn plan_idle(tabs: &[TabSnapshot], now_ms: u64, cfg: &Config) -> Vec<(TabId, Transition)> {
    let mut out = Vec::new();
    for t in tabs {
        let idle = now_ms.saturating_sub(t.last_used_ms);
        if idle >= cfg.thresholds.hard_ms && can_hibernate(t, cfg) {
            out.push((t.id, Transition::Hibernate));
        } else if idle >= cfg.thresholds.soft_ms && can_freeze(t, cfg) {
            out.push((t.id, Transition::Freeze));
        }
    }
    out
}

/// RAM cap: hibernate eligible tabs, least recently used first, until the estimated
/// total drops under 90 % of the cap. `per_tab_mb` is the estimated cost of a live tab.
/// Le schede probabili (`likely` >= 0,35) sono le ultime a essere ibernate.
pub fn plan_ram_cap(
    tabs: &[TabSnapshot],
    total_mb: f64,
    per_tab_mb: f64,
    cfg: &Config,
    likely: &std::collections::HashMap<TabId, f32>,
) -> Vec<TabId> {
    let cap = cfg.thresholds.ram_cap_mb as f64;
    if total_mb <= cap {
        return vec![];
    }
    let target = cap * 0.9;
    let mut candidates: Vec<&TabSnapshot> = tabs.iter().filter(|t| can_hibernate(t, cfg)).collect();
    let probable = |t: &TabSnapshot| {
        likely
            .get(&t.id)
            .is_some_and(|c| *c >= crate::habits::MIN_CHANCE)
    };
    candidates.sort_by_key(|t| (probable(t), t.last_used_ms));
    let mut remaining = total_mb;
    let mut out = Vec::new();
    for t in candidates {
        if remaining <= target {
            break;
        }
        out.push(t.id);
        remaining -= per_tab_mb;
    }
    out
}

/// System memory pressure: free RAM under the threshold -> hibernate every eligible tab
/// that was not used in the last `pressure_idle_ms`.
pub fn plan_pressure(tabs: &[TabSnapshot], free_pct: f64, now_ms: u64, cfg: &Config) -> Vec<TabId> {
    if free_pct >= cfg.pressure_free_pct {
        return vec![];
    }
    tabs.iter()
        .filter(|t| {
            can_hibernate(t, cfg) && now_ms.saturating_sub(t.last_used_ms) >= cfg.pressure_idle_ms
        })
        .map(|t| t.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{Clock, ManualClock};
    use crate::profile::Profile;

    fn tab(id: u64, last: u64) -> TabSnapshot {
        TabSnapshot {
            id,
            url: format!("https://site{id}.test/"),
            run: TabRun::Active,
            visible: false,
            pinned: false,
            last_used_ms: last,
            audio_playing: false,
            media_capture: false,
            dirty: false,
            downloading: false,
            native_page: false,
        }
    }

    fn cfg() -> Config {
        Config::new(Profile::Eco.thresholds()) // soft 3 min, hard 10 min
    }

    #[test]
    fn idle_thresholds_freeze_then_hibernate() {
        let clock = ManualClock::new(0);
        let tabs = vec![tab(1, 0)];
        let c = cfg();
        assert!(plan_idle(&tabs, clock.now_ms(), &c).is_empty());
        clock.advance(c.thresholds.soft_ms);
        assert_eq!(
            plan_idle(&tabs, clock.now_ms(), &c),
            vec![(1, Transition::Freeze)]
        );
        clock.advance(c.thresholds.hard_ms);
        assert_eq!(
            plan_idle(&tabs, clock.now_ms(), &c),
            vec![(1, Transition::Hibernate)]
        );
    }

    #[test]
    fn exclusions_are_respected() {
        let c = cfg();
        let now = 10_000_000;
        let mut visible = tab(1, 0);
        visible.visible = true;
        let mut audio = tab(2, 0);
        audio.audio_playing = true;
        let mut cam = tab(3, 0);
        cam.media_capture = true;
        let mut dirty = tab(4, 0);
        dirty.dirty = true;
        let mut dl = tab(5, 0);
        dl.downloading = true;
        let mut meet = tab(6, 0);
        meet.url = "https://meet.google.com/abc-defg".into();
        let mut newtab = tab(7, 0);
        newtab.native_page = true;
        let normal = tab(8, 0);
        let tabs = vec![visible, audio, cam, dirty, dl, meet, newtab, normal];
        let plan = plan_idle(&tabs, now, &c);
        assert_eq!(plan, vec![(8, Transition::Hibernate)]);
    }

    #[test]
    fn pinned_is_frozen_never_hibernated() {
        let mut c = cfg();
        let mut p = tab(1, 0);
        p.pinned = true;
        assert_eq!(
            plan_idle(&[p.clone()], 10_000_000, &c),
            vec![(1, Transition::Freeze)]
        );
        c.hibernate_pinned = true;
        assert_eq!(
            plan_idle(&[p], 10_000_000, &c),
            vec![(1, Transition::Hibernate)]
        );
    }

    #[test]
    fn whitelist_matches_subdomains_only_on_label_boundary() {
        let wl = vec!["meet.google.com".to_string()];
        assert!(is_whitelisted("https://meet.google.com/x", &wl));
        assert!(is_whitelisted("https://a.meet.google.com/x", &wl));
        assert!(!is_whitelisted("https://notmeet.google.com/x", &wl));
        assert!(!is_whitelisted("https://evil.test/meet.google.com", &wl));
    }

    #[test]
    fn ram_cap_hibernates_lru_until_under_90_percent() {
        let c = cfg(); // cap 2048 MB, target 1843.2
        let tabs = vec![tab(1, 300), tab(2, 100), tab(3, 200), tab(4, 400)];
        let none = std::collections::HashMap::new();
        assert!(plan_ram_cap(&tabs, 2000.0, 200.0, &c, &none).is_empty());
        // 2400 MB total: need to free > 556.8 MB -> 3 tabs at 200 MB, LRU order 2,3,1.
        assert_eq!(plan_ram_cap(&tabs, 2400.0, 200.0, &c, &none), vec![2, 3, 1]);
        // la scheda che probabilmente si aprira' tra poco e' l'ultima: qui si salva
        let likely = std::collections::HashMap::from([(2, 0.8), (3, 0.1)]);
        assert_eq!(
            plan_ram_cap(&tabs, 2400.0, 200.0, &c, &likely),
            vec![3, 1, 4]
        );
    }

    #[test]
    fn ram_cap_never_touches_protected_tabs() {
        let c = cfg();
        let mut v = tab(1, 0);
        v.visible = true;
        assert!(plan_ram_cap(&[v], 9000.0, 500.0, &c, &Default::default()).is_empty());
    }

    #[test]
    fn memory_pressure_spares_recently_used() {
        let c = cfg();
        let now = 1_000_000;
        let tabs = vec![tab(1, now - 130_000), tab(2, now - 60_000)];
        assert!(plan_pressure(&tabs, 12.0, now, &c).is_empty());
        assert_eq!(plan_pressure(&tabs, 9.0, now, &c), vec![1]);
    }

    #[test]
    fn host_parsing() {
        assert_eq!(host_of("https://user@a.b:8080/x?y"), "a.b");
        assert_eq!(host_of("http://127.0.0.1:3000/"), "127.0.0.1");
    }
}
