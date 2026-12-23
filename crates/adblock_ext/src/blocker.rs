//! Network blocking and cosmetic filtering on top of the `adblock` engine.

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use std::collections::HashSet;
use std::path::Path;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Only Google Workspace & authentication web apps bypass filtering so complex editors/calls
/// never break; YouTube (`youtube.com`) and Google Search (`www.google.com`) stay actively filtered.
const SAFE_SUFFIXES: [&str; 8] = [
    "accounts.google.com",
    "mail.google.com",
    "docs.google.com",
    "drive.google.com",
    "meet.google.com",
    "calendar.google.com",
    "contacts.google.com",
    "keep.google.com",
];

pub struct AdBlocker {
    engine: RwLock<Option<Engine>>,
    disabled_sites: RwLock<HashSet<String>>,
    pub blocked_total: AtomicU64,
    /// Interruttore globale (applicato a runtime, senza riavvio).
    enabled: AtomicBool,
}

pub struct CosmeticResult {
    /// CSS hiding the ad containers.
    pub css: String,
    /// Scriptlets to run in the page.
    pub script: String,
}

fn host_of(url: &str) -> &str {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit('@').next().unwrap_or(host);
    host.split(':').next().unwrap_or(host)
}

fn host_matches(host: &str, suffix: &str) -> bool {
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

impl Default for AdBlocker {
    fn default() -> Self {
        Self::new()
    }
}

impl AdBlocker {
    pub fn new() -> Self {
        Self {
            engine: RwLock::new(None),
            disabled_sites: RwLock::new(HashSet::new()),
            blocked_total: AtomicU64::new(0),
            enabled: AtomicBool::new(true),
        }
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn is_ready(&self) -> bool {
        self.engine.read().map(|e| e.is_some()).unwrap_or(false)
    }

    pub fn set_engine(&self, e: Engine) {
        if let Ok(mut g) = self.engine.write() {
            *g = Some(e);
        }
    }

    pub fn set_disabled_sites(&self, sites: impl IntoIterator<Item = String>) {
        if let Ok(mut g) = self.disabled_sites.write() {
            *g = sites.into_iter().map(|s| s.to_ascii_lowercase()).collect();
        }
    }

    pub fn disabled_sites(&self) -> Vec<String> {
        self.disabled_sites
            .read()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// True when filtering is off for the page (user whitelist or safety list).
    pub fn bypass(&self, page_url: &str) -> bool {
        if !self.enabled() {
            return true;
        }
        let host = host_of(page_url).to_ascii_lowercase();
        if SAFE_SUFFIXES.iter().any(|s| host_matches(&host, s)) {
            return true;
        }
        self.disabled_sites
            .read()
            .map(|g| g.iter().any(|d| host_matches(&host, d)))
            .unwrap_or(false)
    }

    /// Hot path: called for every network request, must stay well under 0.1 ms.
    pub fn should_block(&self, url: &str, source_url: &str, request_type: &str) -> bool {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return false;
        }
        if self.bypass(source_url) {
            return false;
        }
        let Ok(guard) = self.engine.read() else {
            return false;
        };
        let Some(engine) = guard.as_ref() else {
            return false;
        };
        let source = if source_url.is_empty() {
            url
        } else {
            source_url
        };
        let Ok(req) = Request::new(url, source, request_type, "GET") else {
            return false;
        };
        let blocked = engine.check_network_request(&req).should_block();
        if blocked {
            self.blocked_total.fetch_add(1, Ordering::Relaxed);
        }
        blocked
    }

    /// Cosmetic CSS + scriptlets for a page URL (injected at DOMContentLoaded).
    pub fn cosmetic(&self, page_url: &str) -> Option<CosmeticResult> {
        if self.bypass(page_url)
            || !(page_url.starts_with("http://") || page_url.starts_with("https://"))
        {
            return None;
        }
        let guard = self.engine.read().ok()?;
        let engine = guard.as_ref()?;
        let res = engine.url_cosmetic_resources(page_url);
        if res.hide_selectors.is_empty() && res.injected_script.is_empty() {
            return None;
        }
        let mut css = String::new();
        for sel in res.hide_selectors.iter().filter(|s| safe_selector(s)) {
            css.push_str(sel);
            css.push_str("{display:none!important}\n");
        }
        Some(CosmeticResult {
            css,
            script: res.injected_script,
        })
    }
}

impl AdBlocker {
    /// Generic hiding rules for the classes/ids found in the page (EasyList `##.ad` rules).
    pub fn generic_selectors(
        &self,
        page_url: &str,
        classes: &[String],
        ids: &[String],
    ) -> Vec<String> {
        if self.bypass(page_url) {
            return Vec::new();
        }
        let Ok(guard) = self.engine.read() else {
            return Vec::new();
        };
        let Some(engine) = guard.as_ref() else {
            return Vec::new();
        };
        let res = engine.url_cosmetic_resources(page_url);
        if res.generichide {
            return Vec::new();
        }
        let mut list = engine.hidden_class_id_selectors(classes, ids, &res.exceptions);
        list.retain(|s| safe_selector(s));
        list
    }
}

/// Un selettore di una lista puo' solo scegliere elementi da nascondere. Il testo finisce in un
/// foglio di stile della pagina: con una graffa, un commento o una `@regola` potrebbe aggiungere
/// stili propri, che caricano immagini da un altro sito e leggono i campi dei moduli.
fn safe_selector(s: &str) -> bool {
    let head = s.trim_start();
    let slashes = s.bytes().rev().take_while(|b| *b == b'\\').count();
    !head.is_empty()
        && s.len() <= 4096
        && !s.contains(['{', '}'])
        && !s.contains("/*")
        && !s.chars().any(char::is_control)
        && !["@", "<!--", "-->"].iter().any(|p| head.starts_with(p))
        && slashes % 2 == 0
}

/// Builds an engine from raw list texts (EasyList syntax). Slow: call on a worker thread.
pub fn build_engine<'a>(lists: impl IntoIterator<Item = &'a str>) -> Engine {
    let mut set = FilterSet::new(false);
    for l in lists {
        set.add_filter_list(l.to_string(), ParseOptions::default());
    }
    Engine::new_with_filter_set(set)
}

/// Loads the serialized engine from `cache` if present and valid, otherwise builds it and
/// writes the cache (instant start on the next run).
pub fn load_or_build<'a>(cache: &Path, lists: impl IntoIterator<Item = &'a str>) -> Engine {
    if let Ok(bytes) = std::fs::read(cache) {
        let mut e = Engine::default();
        if e.deserialize(&bytes).is_ok() {
            tracing::info!("adblock engine loaded from cache");
            return e;
        }
        tracing::warn!("adblock cache invalid, rebuilding");
    }
    let e = build_engine(lists);
    if let Err(err) = std::fs::write(cache, e.serialize()) {
        tracing::warn!("cannot write adblock cache: {err}");
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_rules_cannot_add_styles_to_pages() {
        for ok in [
            ".ad-banner",
            "#ad > div:first-child",
            "[style=\"width:300px;height:250px;\"]",
            "a[href^=\"https://ads.example/\"]",
        ] {
            assert!(safe_selector(ok), "{ok}");
        }
        for bad in [
            "x{}input[name=csrf][value^=a]{background:url(https://evil.example/a)}y",
            "@import url(//x.test/a.css);b",
            " <!--@import url(//x.test/a.css);b",
            "a/*",
            "a\nb",
            "a\\",
            "",
        ] {
            assert!(!safe_selector(bad), "{bad}");
        }
        let e = build_engine([
            "example.test##a{}*{background:url(https://x.test/)}\nexample.test##.vero\n",
        ]);
        let b = AdBlocker::default();
        b.set_engine(e);
        let css = b
            .cosmetic("https://example.test/")
            .map(|c| c.css)
            .unwrap_or_default();
        assert!(css.contains(".vero") && !css.contains("x.test"), "{css}");
    }

    const LIST: &str = "||ads.example.test^\n||tracker.test^$third-party\n@@||ads.example.test/allowed.js\nexample.test##.banner-ad\n";

    fn blocker() -> AdBlocker {
        let b = AdBlocker::new();
        b.set_engine(build_engine([LIST]));
        b
    }

    #[test]
    fn blocks_and_allows_known_urls() {
        let b = blocker();
        assert!(b.should_block(
            "https://ads.example.test/banner.gif",
            "https://site.test/",
            "image"
        ));
        assert!(!b.should_block(
            "https://ads.example.test/allowed.js",
            "https://site.test/",
            "script"
        ));
        assert!(!b.should_block(
            "https://site.test/index.html",
            "https://site.test/",
            "document"
        ));
        assert!(b.should_block("https://tracker.test/p.js", "https://site.test/", "script"));
        // third-party only rule: first party request is fine.
        assert!(!b.should_block(
            "https://tracker.test/p.js",
            "https://tracker.test/",
            "script"
        ));
    }

    #[test]
    fn per_site_disable_and_safety_whitelist() {
        let b = blocker();
        b.set_disabled_sites(["site.test".to_string()]);
        assert!(!b.should_block(
            "https://ads.example.test/banner.gif",
            "https://site.test/",
            "image"
        ));
        assert!(!b.should_block(
            "https://ads.example.test/banner.gif",
            "https://sub.site.test/",
            "image"
        ));
        assert!(b.should_block(
            "https://ads.example.test/banner.gif",
            "https://other.test/",
            "image"
        ));
        // Google Workspace apps are never filtered, while YouTube and Search do block ads.
        assert!(!b.should_block(
            "https://ads.example.test/x.gif",
            "https://mail.google.com/mail",
            "image"
        ));
        assert!(!b.should_block(
            "https://ads.example.test/x.gif",
            "https://docs.google.com/document/d/1",
            "image"
        ));
        assert!(b.should_block(
            "https://ads.example.test/x.gif",
            "https://www.youtube.com/watch",
            "image"
        ));
    }

    #[test]
    fn cosmetic_css() {
        let b = blocker();
        let c = b
            .cosmetic("https://example.test/page")
            .expect("cosmetic rules");
        assert!(c.css.contains(".banner-ad{display:none!important}"));
        assert!(b.cosmetic("https://mail.google.com/").is_none());
    }

    #[test]
    fn not_ready_means_nothing_blocked() {
        let b = AdBlocker::new();
        assert!(!b.is_ready());
        assert!(!b.should_block("https://ads.example.test/", "https://x.test/", "image"));
    }

    #[test]
    fn serialize_roundtrip_cache() {
        let dir = std::env::temp_dir().join(format!("chrust-ab-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("engine.dat");
        let _ = load_or_build(&cache, [LIST]);
        assert!(cache.exists());
        let b = AdBlocker::new();
        b.set_engine(load_or_build(&cache, std::iter::empty()));
        assert!(b.should_block("https://ads.example.test/a.gif", "https://s.test/", "image"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn matching_speed_is_well_under_a_millisecond() {
        let b = blocker();
        let t = std::time::Instant::now();
        for _ in 0..1000 {
            let _ = b.should_block(
                "https://cdn.site.test/app.js",
                "https://site.test/",
                "script",
            );
        }
        // Debug build, tiny list: generous bound (release target is < 0.1 ms with full lists).
        assert!(t.elapsed().as_millis() < 500);
    }
}
