//! Phase 3 features: ad blocker, userscripts, dark mode, persisted settings.

use adblock_ext::darkmode::{DarkMode, FORCE_DARK_SCRIPT};
use adblock_ext::userscript;
use adblock_ext::{AdBlocker, blocker};
use common::paths::AppPaths;
use common::settings::Settings;
use std::path::PathBuf;
use std::sync::Arc;

const EASYLIST: &str = include_str!("../../../assets/filters/easylist.txt");
const EASYPRIVACY: &str = include_str!("../../../assets/filters/easyprivacy.txt");
const UBLOCK: &str = include_str!("../../../assets/filters/ublock-filters.txt");

/// Adapter: the engine only knows the `RequestFilter` trait.
pub struct BlockFilter(pub Arc<AdBlocker>);

impl engine::RequestFilter for BlockFilter {
    fn should_block(&self, url: &str, source_url: &str, kind: &str) -> bool {
        self.0.should_block(url, source_url, kind)
    }
}

/// Liste scaricate (`dl-*.txt`) se presenti, altrimenti quelle incorporate.
pub const LIST_FILES: [(&str, &str, &str); 3] = [
    (
        "dl-easylist.txt",
        "EasyList",
        "https://easylist.to/easylist/easylist.txt",
    ),
    (
        "dl-easyprivacy.txt",
        "EasyPrivacy",
        "https://easylist.to/easylist/easyprivacy.txt",
    ),
    (
        "dl-ublock.txt",
        "uBlock filters",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
    ),
];

/// Costruisce (o carica dalla cache) il motore e lo installa nel blocker.
pub fn build_engine_from_dir(dir: &std::path::Path, blocker: &AdBlocker) {
    let _ = std::fs::create_dir_all(dir);
    let user = std::fs::read_to_string(dir.join("user.txt")).unwrap_or_default();
    let pick = |file: &str, embedded: &'static str| -> String {
        std::fs::read_to_string(dir.join(file))
            .ok()
            .filter(|t| t.len() > 10_000)
            .unwrap_or_else(|| embedded.to_string())
    };
    let easylist = pick(LIST_FILES[0].0, EASYLIST);
    let easyprivacy = pick(LIST_FILES[1].0, EASYPRIVACY);
    let ublock = pick(LIST_FILES[2].0, UBLOCK);
    let cache = dir.join(engine_file(&[&easylist, &easyprivacy, &ublock, &user]));
    let t0 = std::time::Instant::now();
    let engine = blocker::load_or_build(
        &cache,
        [
            easylist.as_str(),
            easyprivacy.as_str(),
            ublock.as_str(),
            user.as_str(),
        ],
    );
    blocker.set_engine(engine);
    // i motori di liste che non si usano piu'
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("engine-") && name.ends_with(".dat") && e.path() != cache {
            let _ = std::fs::remove_file(e.path());
        }
    }
    tracing::info!("adblock ready in {} ms", t0.elapsed().as_millis());
}

/// Nome del motore gia' pronto: dipende dal contenuto delle liste, non solo dalla lunghezza, e
/// dalla versione di Chrust.
fn engine_file(lists: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(env!("CARGO_PKG_VERSION"));
    for l in lists {
        h.update((l.len() as u64).to_le_bytes());
        h.update(l);
    }
    let id: String = h
        .finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("engine-{id}.dat")
}

#[cfg(test)]
#[test]
fn a_list_of_the_same_length_is_another_engine() {
    let a = engine_file(&["x", "||a.test^"]);
    assert_ne!(a, engine_file(&["x", "||b.test^"]));
    assert_ne!(a, engine_file(&["x|", "|a.test^"]));
    assert_eq!(a, engine_file(&["x", "||a.test^"]));
}

pub struct Features {
    pub settings: Settings,
    /// Ultime impostazioni salvate da questa finestra (base per salvare solo le modifiche).
    saved: std::cell::RefCell<Settings>,
    pub settings_path: PathBuf,
    pub settings_error: Option<String>,
    pub adblock: Arc<AdBlocker>,
    pub script_count: usize,
    pub css_count: usize,
}

pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit('@').next().unwrap_or(host);
    // `[2001:db8::1]:8080`: i due punti fanno parte dell'indirizzo
    let host = match host.find(']') {
        Some(end) if host.starts_with('[') => &host[..=end],
        _ => host.split(':').next().unwrap_or(host),
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

impl Features {
    pub fn load(paths: &AppPaths) -> Self {
        let settings_path = paths.settings();
        let (settings, settings_error) = Settings::load(&settings_path);
        // il file illeggibile verrebbe sovrascritto dai default al primo salvataggio: copia
        let settings_error =
            settings_error.map(|e| match Settings::preserve_invalid(&settings_path) {
                Some(copy) => format!("{e} (copia del file originale: {})", copy.display()),
                None => e,
            });
        let adblock = Arc::new(AdBlocker::new());
        adblock.set_disabled_sites(settings.adblock_disabled_sites.clone());
        Self {
            saved: std::cell::RefCell::new(settings.clone()),
            settings,
            settings_path,
            settings_error,
            adblock,
            script_count: 0,
            css_count: 0,
        }
    }

    /// Builds (or loads from cache) the filter engine on a worker thread.
    /// Parte sempre: l'interruttore globale e' a runtime (`AdBlocker::set_enabled`).
    pub fn start_adblock_worker(&self, paths: &AppPaths, waker: impl Fn() + Send + 'static) {
        self.adblock.set_enabled(self.settings.adblock_enabled);
        let blocker = self.adblock.clone();
        let dir = paths.filters();
        std::thread::Builder::new()
            .name("adblock-init".into())
            .spawn(move || {
                build_engine_from_dir(&dir, &blocker);
                waker();
            })
            .ok();
    }

    /// Usa `ws` come workspace attivo solo in questa finestra (non conta come modifica).
    /// 1 se il blocco annunci ha i suoi filtri, 0 altrimenti.
    pub fn filters_ready(&self) -> usize {
        usize::from(self.adblock.is_ready())
    }

    pub fn start_in_workspace(&mut self, ws: &str) {
        let Some(w) = self.settings.workspaces.iter().find(|w| w.id == ws) else {
            return;
        };
        let prefs = w.prefs.clone();
        self.settings.active_workspace = ws.to_string();
        self.settings.apply_workspace(&prefs);
        *self.saved.borrow_mut() = self.settings.clone();
    }

    /// Salva le impostazioni cambiate da questa finestra (non quelle di un'altra finestra).
    /// Identita' creata in un'altra finestra dopo l'avvio di questa: si legge dal disco.
    pub fn learn_identity(&mut self, id: &str) -> Option<common::settings::IdentityDef> {
        let new = Settings::load(&self.settings_path)
            .0
            .identities
            .into_iter()
            .find(|i| i.id == id)?;
        // anche nella base: non e' una modifica di questa finestra
        self.saved.borrow_mut().identities.push(new.clone());
        self.settings.identities.push(new.clone());
        Some(new)
    }

    pub fn save(&self) {
        let base = self.saved.borrow().clone();
        match self.settings.save_changes(&base, &self.settings_path) {
            Ok(()) => *self.saved.borrow_mut() = self.settings.clone(),
            Err(e) => tracing::warn!("cannot save settings: {e}"),
        }
    }

    pub fn dark_mode(&self) -> DarkMode {
        match self.settings.dark_mode.as_str() {
            "auto" => DarkMode::Auto,
            "force" => DarkMode::Force,
            _ => DarkMode::Off,
        }
    }

    pub fn set_dark_mode(&mut self, m: DarkMode) {
        self.settings.dark_mode = match m {
            DarkMode::Off => "off",
            DarkMode::Auto => "auto",
            DarkMode::Force => "force",
        }
        .into();
        self.save();
    }

    /// Whether site `host` is darkened (global mode or per-site list).
    pub fn dark_for(&self, host: &str) -> bool {
        adblock_ext::darkmode::applies(self.dark_mode(), &self.settings.dark_mode_sites, host)
    }

    /// Userscripts + user CSS + forced dark script, as "document created" scripts.
    /// In modalita' sicura nessuno script dell'utente viene caricato.
    pub fn extra_scripts(&mut self, paths: &AppPaths) -> Vec<String> {
        if crate::startup::safe_mode() {
            (self.script_count, self.css_count) = (0, 0);
            return Vec::new();
        }
        // spenti dalla persona, oppure arrivati da un altro PC e non ancora accesi qui
        let st = &self.settings;
        let disabled = &[&st.disabled_userscripts[..], &st.pending_scripts[..]].concat();
        let scripts = userscript::load_scripts(&paths.userscripts(), disabled);
        let css = userscript::load_css(&paths.usercss(), disabled);
        self.script_count = scripts.len();
        self.css_count = css.len();
        let mut v = userscript::init_scripts(&scripts, &css);
        if self.dark_mode() == DarkMode::Force {
            v.push(FORCE_DARK_SCRIPT.to_string());
        }
        v
    }

    /// Toggles the ad blocker for `host`; returns true when it is now disabled.
    pub fn toggle_site(&mut self, host: &str) -> bool {
        let list = &mut self.settings.adblock_disabled_sites;
        let off = if let Some(i) = list.iter().position(|h| h == host) {
            list.remove(i);
            false
        } else {
            list.push(host.to_string());
            true
        };
        self.adblock
            .set_disabled_sites(self.settings.adblock_disabled_sites.clone());
        self.save();
        off
    }

    /// JS injected in a page: cosmetic filtering CSS and scriptlets.
    pub fn cosmetic_js(&self, page_url: &str) -> Option<String> {
        let c = self.adblock.cosmetic(page_url)?;
        let mut js = String::new();
        if !c.css.is_empty() {
            js.push_str(&format!(
                "(function(){{var s=document.createElement('style');s.setAttribute('data-chrust','cosmetic');s.textContent={};(document.head||document.documentElement).appendChild(s)}})();",
                userscript::json_string(&c.css)
            ));
        }
        if !c.script.is_empty() {
            js.push_str(&format!(
                "try{{(0,eval)({})}}catch(e){{}};",
                userscript::json_string(&c.script)
            ));
        }
        (!js.is_empty()).then_some(js)
    }
}
