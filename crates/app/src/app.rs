//! The browser application: glues model + shell (egui) + engine (WebView2) + resource manager.

use crate::features::{BlockFilter, Features, host_of};
use crate::resources::Resources;
use crate::selftest::SelfTest;
use adblock_ext::darkmode::{DarkMode, FORCE_DARK_SCRIPT};
use common::paths::AppPaths;
use crossbeam_channel::Receiver;
use engine::{Engine, EngineEvent, PxRect, TabId, TabOptions};
use resource_mgr::Clock;
use resource_mgr::policy::{self, TabRun, TabSnapshot, Transition};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use ui::actions::{Action, ZoomOp};
use ui::model::{Model, NEWTAB_URL, TabState};
use ui::monitor::{ResRow, ResourceInfo};
use ui::{Shell, ShellOutput};

mod agent;
mod archive;
mod autofill;
mod automation;
mod background;
mod center;
pub(crate) mod claude;
mod ext;
mod extensions;
mod gweb;
mod health;
mod identity;
mod macros;
mod media;
mod passwords;
mod predictor;
mod projects;
mod recall;
mod rustpass;
mod shared;
mod shield;
mod sites;
pub(crate) mod sync;
mod timeline;
mod tools;
mod update;
mod waking;
mod webapps;
pub(crate) use archive::copy_file;
pub(crate) use center::toml_table;
pub(crate) use macros::Phase;
pub(crate) use sites::Keep;
pub(crate) use sync::lost_locally;
pub(crate) use tools::when;
pub(crate) use webapps::LINKS_JS;

struct PendingLogin {
    /// Scheda che ha mostrato la richiesta: se si chiude, la richiesta decade.
    tab: TabId,
    asked: Instant,
    url: String,
    user: String,
    pass: zeroize::Zeroizing<String>,
}

/// Quanto resta in attesa una richiesta "Salvare la password?".
const LOGIN_PROMPT_LIFE: Duration = Duration::from_secs(180);

fn is_secure_context(url: &str) -> bool {
    ui::safe_text::is_secure_url(url)
}

/// Un indirizzo come lo ricorda una scheda: senza credenziali (finirebbero in cronologia,
/// sessione e barra) e senza un frammento smisurato, che una pagina puo' allungare a piacere.
fn tidy_url(url: &str) -> String {
    const LONG: usize = 32 * 1024;
    let url = strip_userinfo(url);
    match url.split_once('#') {
        Some((page, _)) if url.len() > LONG => page.to_string(),
        _ => url,
    }
}

/// Rettangoli (punti egui) di popup, menu, finestre e avvisi visibili sopra le pagine.
fn overlay_rects(ctx: &egui::Context) -> Vec<egui::Rect> {
    ctx.memory(|m| {
        let mut v: Vec<egui::Rect> = m
            .areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|l| l.order != egui::Order::Background)
            .filter_map(|l| m.area_rect(l.id))
            .filter(|r| r.is_positive())
            .collect();
        // ordine stabile: il confronto tra frame non deve vedere cambi fittizi
        v.sort_by(|a, b| {
            (a.min.x, a.min.y, a.max.x, a.max.y)
                .partial_cmp(&(b.min.x, b.min.y, b.max.x, b.max.y))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        v
    })
}

/// PC con al massimo questa RAM: Ultra-Risparmio attivato al primo avvio (profilo automatico).
const LOW_RAM_GB: u64 = 8;

/// Una sola volta per profilo: sui PC con poca RAM e profilo "auto" attiva l'Ultra-Risparmio.
/// Restituisce true se le impostazioni sono cambiate (vanno salvate).
fn apply_low_ram_default(st: &mut common::settings::Settings, ram_gb: u64) -> bool {
    if st.low_ram_checked {
        return false;
    }
    st.low_ram_checked = true;
    if st.resource_profile == "auto" && ram_gb <= LOW_RAM_GB {
        st.ultra_ram = true;
    }
    true
}

fn download_failure_text(reason: Option<&str>) -> String {
    match reason {
        Some(r) => format!("Download non riuscito: {r}"),
        None => "Download non riuscito".to_string(),
    }
}

/// Solo indirizzi web ripetibili (niente `blob:`/`data:`, legati alla pagina che li ha creati).
fn can_retry_download(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && url.len() <= 8192
}

/// `href` di un messaggio `loc`, accettato solo se mittente e destinazione hanno la stessa
/// origine (schema + host + porta) dell'URL reale della WebView: `pushState` non puo' cambiare
/// origine, quindi qualsiasi altro valore e' un tentativo di falsificare barra e lucchetto.
fn validated_loc(real: &str, source: &str, href: &str) -> Option<String> {
    let origin = vault::normalize_origin(real)?;
    let same = |u: &str| vault::normalize_origin(u).as_deref() == Some(origin.as_str());
    (same(source) && same(href) && href.len() <= 2048).then(|| href.to_string())
}

pub struct BrowserApp {
    pub model: Model,
    pub shell: Shell,
    pub engine: Engine,
    pub paths: AppPaths,
    pub test: Option<SelfTest>,
    pub res: Resources,
    pub feat: Features,
    cosmetic_done: HashMap<TabId, String>,
    theme_mtime: Option<std::time::SystemTime>,
    pub hwnd: Option<isize>,
    pub last_output: ShellOutput,
    pub ppp: f32,
    pub window_px: (u32, u32),
    ext_urls: Receiver<String>,
    session_dirty: bool,
    /// Titolo, indirizzo o scorrimento cambiati dalla pagina: si salvano poco dopo.
    page_dirty: Option<std::time::Instant>,
    shared: shared::SharedState,
    pub(crate) agent: agent::Agent,
    pub(crate) claude: claude::Claude,
    /// Schede che hanno avviato i download in corso, per URL (in ordine di avvio).
    dl_owner: HashMap<String, Vec<TabId>>,
    /// Download eseguibili in attesa di conferma: id -> (URL, percorso proposto).
    dl_confirm: HashMap<u64, (String, std::path::PathBuf)>,
    /// Fini "interrotte" attese per download annullati dall'utente (gia' registrati).
    dl_suppress: HashMap<String, u32>,
    pub lib: crate::library::Library,
    password_tabs: std::collections::HashSet<TabId>,
    pending_login: Option<PendingLogin>,
    /// Schede aperte di recente da una pagina: (scheda di partenza, quando).
    opened_by_pages: Vec<(TabId, Instant)>,
    fill_key: Option<(TabId, String, bool, bool, usize)>,
    pub(crate) ctx: egui::Context,
    pub(crate) last_title: String,
    cloud: crate::cloud::Cloud,
    sync_enabled: bool,
    last_sync: std::time::Instant,
    was_minimized: bool,
    consent_tab: Option<TabId>,
    dark_title: Option<bool>,
    pub(crate) sent_fullscreen: bool,
    /// La schermata di privacy era aperta al frame precedente.
    was_private: bool,
    child_focused: bool,
    /// Aree egui sopra le pagine (punti) all'ultimo frame: buchi nelle WebView.
    pub(crate) overlay_holes: Vec<egui::Rect>,
    /// Zone barra del titolo nativa inviate a Windows all'ultimo frame (pixel).
    caption_px: Vec<[i32; 4]>,
    ext: ext::ExtState,
    gweb: gweb::WebState,
    bg: background::BgState,
    /// Controllo/download aggiornamenti da GitHub.
    pub updater: crate::updater::Updater,
    pub(crate) upd: update::UpdateState,
    /// Finestre aggiuntive aperte da questa (schede trascinate fuori).
    pub(crate) detached: Vec<std::process::Child>,
    /// Ultima finestra aperta da un nuovo avvio (al massimo una al secondo).
    last_relaunch_window: Option<std::time::Instant>,
    /// Scheda sotto il mouse e da quando (pre-apertura per un cambio scheda immediato).
    hover: Option<(TabId, std::time::Instant)>,
    /// Scheda ibernata da preparare al prossimo `sync_views`.
    prewarm: Option<TabId>,
    pub(crate) webapps: webapps::WebApps,
    pub(crate) archive: archive::Archive,
    pub(crate) projects: projects::Projects,
    pub(crate) macros: macros::Macros,
    pub(crate) shield: shield::Shield,
    pub(crate) sites: sites::Sites,
    pub(crate) media: media::Media,
    pub(crate) health: health::Health,
    /// Identita' eliminate di cui restano da cancellare i dati (serve una pagina di appoggio).
    wipes: Vec<identity::Wipe>,
    wipe_after: Option<u32>,
    /// Pagine di appoggio create finora: ognuna ha un numero suo.
    helpers: u64,
    /// Schede preparate al passaggio del mouse (selftest e diagnostica).
    pub prewarmed: u32,
    /// Selftest: scheda "sotto il mouse" simulata.
    pub(crate) test_hover: Option<TabId>,
    /// Primo frame disegnato: da qui si contano i secondi di funzionamento regolare.
    first_frame: Option<std::time::Instant>,
    healthy: bool,
    /// Pagine bloccate che l'utente ha scelto di aspettare.
    waiting_pages: HashMap<TabId, std::time::Instant>,
    /// Immagini e stato delle schede ibernate.
    pub(crate) snapshots: crate::snapshot::Snapshots,
    pub(crate) wake: waking::WakeState,
    /// Pagine tenute vive (ferme e mute) per non perdere gli accessi del loro profilo.
    pub(crate) keepers: Vec<TabId>,
    pub(crate) tasks: tools::Tasks,
    pub(crate) timeline: timeline::TimelineState,
    pub(crate) recall: recall::Recall,
    center: center::CenterState,
    pub(crate) auto: automation::Automation,
    pub(crate) predict: predictor::Predictor,
    pub(crate) sync: sync::SyncState,
    pub(crate) exts: extensions::Extensions,
    rustpass: rustpass::RustPass,
    pub(crate) autofill: autofill::AutoFill,
    passwords: passwords::Passwords,
    /// Scheda su cui e' aperto il menu immagine.
    image_tab: TabId,
}

/// Funzionamento regolare dopo il quale un avvio e' considerato riuscito.
const HEALTHY_AFTER: std::time::Duration = std::time::Duration::from_secs(8);

fn download_dir() -> std::path::PathBuf {
    directories::UserDirs::new()
        .and_then(|d| d.download_dir().map(|p| p.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir)
}

/// Aspetto dell'interfaccia secondo le impostazioni.
fn load_ui_prefs(model: &mut Model, st: &common::settings::Settings) {
    model.theme = match st.theme.as_str() {
        "light" => ui::ThemeMode::Light,
        "dark" => ui::ThemeMode::Dark,
        _ => ui::ThemeMode::System,
    };
    // Default stile Chrome (schede orizzontali in cima); "sidebar" attiva la sidebar verticale.
    model.layout = if st.tab_layout == "sidebar" {
        ui::TabLayout::Vertical
    } else {
        ui::TabLayout::Horizontal
    };
    model.bookmarks_bar = st.show_bookmarks_bar;
    model.ui_cfg = ui::model::UiConfig {
        density: match st.ui_density.as_str() {
            "compact" => ui::model::UiDensity::Compact,
            "comfortable" => ui::model::UiDensity::Comfortable,
            "normal" => ui::model::UiDensity::Normal,
            _ => ui::model::UiDensity::Compact,
        },
        corner_radius: st.corner_radius.min(16),
        show_home_button: st.show_home_button,
        show_ram_badge: st.show_ram_badge,
        newtab_blank: st.newtab_blank,
        accent: ui::model::parse_hex_color(&st.accent_color),
    };
}

impl BrowserApp {
    pub fn new(
        ctx: &egui::Context,
        paths: AppPaths,
        urls: Receiver<String>,
        test: Option<SelfTest>,
        initial_url: Option<String>,
        workspace: Option<&str>,
        show_tab: Option<&str>,
    ) -> Self {
        crate::winstyle::install_fonts(ctx);
        crate::mark_startup("font");
        let wake_ctx = ctx.clone();
        let mut feat = Features::load(&paths);
        if let Some(ws) = workspace {
            // finestra aggiuntiva riaperta nel suo workspace, senza cambiare quello delle altre
            feat.start_in_workspace(ws);
        }
        // le impostazioni principali sono quelle del workspace attivo: si memorizzano nel suo
        // profilo (migrazione: il primo avvio le assegna al workspace in uso)
        let snapshot = feat.settings.workspace_snapshot();
        let active_ws = feat.settings.active_workspace.clone();
        if let Some(w) = feat
            .settings
            .workspaces
            .iter_mut()
            .find(|w| w.id == active_ws)
        {
            w.prefs = snapshot;
        }
        let dl = if test.is_some() {
            // il selftest non scrive mai nella cartella Download dell'utente
            let d = paths.root().join("downloads");
            let _ = std::fs::create_dir_all(&d);
            d
        } else if feat.settings.download_dir.is_empty() {
            download_dir()
        } else {
            std::path::PathBuf::from(&feat.settings.download_dir)
        };
        let mut engine = Engine::new(paths.profile_dir("Personale"), dl, move || {
            wake_ctx.request_repaint()
        });
        crate::mark_startup("motore WebView");
        // stesso ambiente WebView2 delle finestre gia' aperte su questo profilo: quella che ha
        // aperto questa oppure, per le app avviate dal menu Start, il motore gia' in funzione
        let from_opener = std::env::var("CHRUST_ENGINE_ARGS")
            .ok()
            .filter(|_| crate::is_secondary_window())
            .map(|a| {
                let ext = std::env::var("CHRUST_ENGINE_EXTENSIONS").is_ok_and(|v| v == "1");
                (a, ext)
            });
        let shared = from_opener.or_else(|| crate::reaper::running(&paths));
        engine.set_extensions(match &shared {
            Some((_, ext)) => *ext,
            None => feat.settings.extensions && !crate::startup::safe_mode(),
        });
        if let Some((args, _)) = shared {
            engine.set_browser_args(Some(args));
        }
        crate::EXTENSIONS.store(engine.extensions_on(), std::sync::atomic::Ordering::Relaxed);
        let wake_ctx = ctx.clone();
        feat.start_adblock_worker(&paths, move || wake_ctx.request_repaint());
        engine.set_filter(std::sync::Arc::new(BlockFilter(feat.adblock.clone())));
        let mut scripts = feat.extra_scripts(&paths);
        if crate::webapps::current().is_some() {
            scripts.push(webapps::LINKS_JS.to_string());
        }
        engine.set_extra_scripts(scripts);
        let wake_ctx = ctx.clone();
        let res = Resources::new(move || wake_ctx.request_repaint());
        if test.is_none() && apply_low_ram_default(&mut feat.settings, res.ram_gb) {
            feat.save();
        }
        // il selftest scarica senza finestre modali
        engine.set_ask_download_path(feat.settings.ask_download_path && test.is_none());
        engine.set_https_only(feat.settings.https_only);
        engine.set_popup_sites(&feat.settings.popup_sites);
        // prova manuale dell'avviso "Connessione non sicura": una porta chiusa di 127.0.0.1
        // si comporta come un sito senza HTTPS (rende solo piu' severo "Solo HTTPS")
        if let Some(port) = std::env::var("CHRUST_HTTPS_TEST_PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
        {
            engine.set_https_test_port(port);
        }
        ui::omnibox::set_user_shortcuts(&feat.settings.omnibox_shortcuts);
        engine.set_tracking_level(tracking_level(&feat.settings.tracking_prevention));
        engine.set_ram_policy(engine::RamPolicy {
            ultra: feat.settings.ultra_ram || feat.settings.resource_profile == "eco",
            gpu: feat.settings.hw_accel,
            // il selftest riproduce un audio fixture senza clic
            autoplay: feat.settings.autoplay_media || test.is_some(),
            // nelle prove valgono sempre gli stessi processi, qualunque sia il PC
            ram_gb: if test.is_some() { 0 } else { res.ram_gb },
        });
        ctx.set_zoom_factor(f32::from(feat.settings.ui_scale.clamp(85, 125)) / 100.0);
        let wake_ctx = ctx.clone();
        let (lib, lib_warning) =
            crate::library::Library::new(&paths, "eco", move || wake_ctx.request_repaint());
        crate::mark_startup("database e archivio");
        let cloud_ctx = ctx.clone();
        let cloud = crate::cloud::Cloud::start(
            lib.storage.clone(),
            paths.root().to_path_buf(),
            move || cloud_ctx.request_repaint(),
            test.as_ref().and_then(|t| t.google_base()),
        );
        let mut model = Model::new();
        model.workspaces = feat.settings.workspaces.clone();
        model.active_ws = feat.settings.active_workspace.clone();
        model.identities = feat.settings.identities.clone();
        load_ui_prefs(&mut model, &feat.settings);
        model.system_accent = crate::winstyle::system_accent();
        let wake_ctx = ctx.clone();
        // la finestra aggiuntiva lascia aggiornamenti, sessione e tray alla principale
        let secondary = crate::is_secondary_window();
        let updater = crate::updater::Updater::new(
            move || wake_ctx.request_repaint(),
            feat.settings.auto_update && test.is_none() && !secondary,
            test.is_none() && !secondary,
        );
        let snapshots = crate::snapshot::Snapshots::new(paths.thumbnails());
        let mut app = Self {
            model,
            shell: Shell::new(),
            engine,
            paths,
            test,
            res,
            feat,
            cosmetic_done: HashMap::new(),
            theme_mtime: None,
            hwnd: None,
            last_output: ShellOutput::default(),
            ppp: 1.0,
            window_px: (0, 0),
            ext_urls: urls,
            session_dirty: false,
            page_dirty: None,
            shared: Default::default(),
            agent: Default::default(),
            claude: Default::default(),
            dl_owner: HashMap::new(),
            dl_confirm: HashMap::new(),
            dl_suppress: HashMap::new(),
            lib,
            password_tabs: std::collections::HashSet::new(),
            pending_login: None,
            opened_by_pages: Vec::new(),
            fill_key: None,
            ctx: ctx.clone(),
            last_title: String::new(),
            cloud,
            sync_enabled: false,
            last_sync: std::time::Instant::now(),
            was_minimized: false,
            consent_tab: None,
            dark_title: None,
            sent_fullscreen: false,
            was_private: false,
            child_focused: false,
            overlay_holes: Vec::new(),
            caption_px: Vec::new(),
            ext: ext::ExtState::new(),
            gweb: gweb::WebState {
                probe_due: true,
                ..Default::default()
            },
            bg: background::BgState::default(),
            updater,
            upd: update::UpdateState::default(),
            detached: Vec::new(),
            last_relaunch_window: None,
            hover: None,
            prewarm: None,
            prewarmed: 0,
            test_hover: None,
            first_frame: None,
            healthy: false,
            waiting_pages: HashMap::new(),
            snapshots,
            wake: Default::default(),
            keepers: Vec::new(),
            tasks: Default::default(),
            timeline: Default::default(),
            recall: Default::default(),
            center: Default::default(),
            auto: Default::default(),
            predict: Default::default(),
            sync: Default::default(),
            exts: Default::default(),
            rustpass: Default::default(),
            autofill: Default::default(),
            passwords: Default::default(),
            image_tab: 0,
            webapps: Default::default(),
            archive: Default::default(),
            projects: Default::default(),
            macros: Default::default(),
            shield: Default::default(),
            sites: Default::default(),
            media: Default::default(),
            health: Default::default(),
            wipes: Vec::new(),
            wipe_after: None,
            helpers: 0,
        };
        app.init_background();
        app.claude_apps_start();
        app.shell.onboarding.open =
            !app.feat.settings.onboarded && app.test.is_none() && !secondary;
        app.cloud
            .send(crate::cloud::Cmd::Tz(crate::cloud::tz_offset_minutes()));
        app.cloud
            .send(crate::cloud::Cmd::SetWorkspace(app.model.active_ws.clone()));
        app.passwords_refresh();
        app.poll_theme_file();
        app.load_cached_wallpaper_theme();
        if let Some(w) = lib_warning {
            app.shell.notice = Some(w);
        }
        if let Some(e) = app.feat.settings_error.take() {
            app.shell.notice = Some(format!("settings.toml non valido (uso i default): {e}"));
            sync::lost_locally(app.paths.root(), &["set:", "ws:", "identity:"]);
        }
        app.apply_shortcuts();
        app.load_rules();
        // regole nate prima che esistesse la conferma delle cartelle: erano gia' in uso qui
        if !secondary && !common::settings::file_has_key(&app.paths.settings(), "rule_folders") {
            app.confirm_rule_folders();
        }
        app.load_extensions();
        app.load_habits();
        app.load_webapps();
        app.load_projects();
        app.load_macros();
        app.load_shield();
        app.load_autofill();
        app.load_sites();
        if !secondary {
            app.health_started();
            app.load_wipes();
        }
        app.apply_resource_settings();
        crate::library::set_auto_lock_minutes(app.feat.settings.vault_lock_minutes);
        // ogni finestra parte dalle schede salvate, tutte: la pagina di avvio si aggiunge, non
        // ne toglie nessuna
        if app.test.is_none() {
            if !secondary {
                app.backup_session();
            }
            app.load_shared();
        }
        let restored = !app.model.tabs.is_empty();
        if crate::startup::safe_mode() {
            app.enter_safe_mode();
        } else if show_tab.is_some_and(|uid| app.show_tab(uid)) {
            app.model.split = None;
        } else if let Some(u) = initial_url {
            app.model.split = None;
            app.open_url(&u, false);
        } else if app.test.is_none() && !secondary {
            let start = app.feat.settings.startup.clone();
            let u = app.feat.settings.startup_url.trim().to_string();
            if start == "url" && !u.is_empty() {
                app.model.split = None;
                app.show_or_open(&ui::omnibox::resolve(&u));
            } else if start != "restore" && restored {
                app.model.split = None;
                app.model.open(NEWTAB_URL, false);
            }
        }
        if app.model.tabs.is_empty() {
            app.model.open(NEWTAB_URL, false);
        }
        app
    }

    pub fn password_tab(&self, id: TabId) -> bool {
        self.password_tabs.contains(&id)
    }

    pub fn shell_fill_options(&self) -> Vec<(String, String)> {
        self.shell.fill_options.clone()
    }

    pub fn shell_top_sites_len_is_zero(&self) -> bool {
        self.shell.top_sites.is_empty()
    }

    fn update_fill_options(&mut self) {
        let Some(t) = self.model.active_tab() else {
            return;
        };
        let key = (
            t.id,
            t.url.clone(),
            self.password_tabs.contains(&t.id),
            self.lib.vault_unlocked(),
            self.lib.data.vault_items.len(),
        );
        if self.fill_key.as_ref() == Some(&key) {
            return;
        }
        let safe = is_secure_context(&key.1) && !self.cert_trouble(&key.1);
        self.shell.fill_options = if key.2 && key.3 && safe {
            self.lib.vault_matches(&key.1)
        } else {
            Vec::new()
        };
        self.fill_key = Some(key);
    }

    // ---- session ---------------------------------------------------------------------

    fn session_path(&self) -> std::path::PathBuf {
        self.paths.root().join("session.json")
    }

    fn session_backup_path(&self) -> std::path::PathBuf {
        self.paths.root().join("session.bak.json")
    }

    /// All'avvio: copia di sicurezza della sessione prima che venga riscritta.
    fn backup_session(&self) {
        let Ok(text) = std::fs::read_to_string(self.session_path()) else {
            return;
        };
        if serde_json::from_str::<serde_json::Value>(&text).is_ok() {
            let _ = common::fsutil::write_atomic(&self.session_backup_path(), text.as_bytes());
        }
    }

    /// Prove: rilegge le schede salvate in un modello vuoto (solo l'attiva riceve una WebView:
    /// le altre restano ibernate, 0 MB). `active`: schede del workspace in uso; `parked`: quelle
    /// degli altri workspace.
    pub(crate) fn restore_session(&mut self, active: bool, parked: bool) {
        let read = |p: std::path::PathBuf| {
            std::fs::read_to_string(p)
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        };
        let Some(v) = read(self.session_path()).or_else(|| {
            tracing::warn!("session.json illeggibile: uso la copia di sicurezza");
            read(self.session_backup_path())
        }) else {
            return;
        };
        self.apply_session(&v, active, parked);
    }

    /// Aggiunge al modello le schede di un documento di sessione (anche da un'istantanea).
    pub(crate) fn apply_session(&mut self, v: &serde_json::Value, active: bool, parked: bool) {
        if let Some(list) = v["collapsed_groups"].as_array() {
            self.shell.collapsed_groups = list
                .iter()
                .filter_map(|g| g.as_str().map(str::to_string))
                .collect();
        }
        if let Some(cols) = v["group_colors"].as_object() {
            for (g, i) in cols {
                if let Some(i) = i
                    .as_u64()
                    .filter(|&i| (i as usize) < ui::model::GROUP_COLORS.len())
                {
                    self.model.group_colors.insert(g.clone(), i as u8);
                }
            }
        }
        let Some(map) = v["ws"].as_object() else {
            return;
        };
        for (ws, entry) in map {
            if !self.model.workspaces.iter().any(|w| &w.id == ws) {
                continue;
            }
            let is_active = *ws == self.model.active_ws;
            if (is_active && !active) || (!is_active && !parked) {
                continue;
            }
            let Some(tabs) = entry["tabs"].as_array() else {
                continue;
            };
            let active = entry["active"].as_u64().unwrap_or(0) as usize;
            let is_active_ws = *ws == self.model.active_ws;
            let mut ids = Vec::new();
            for t in tabs {
                let url = t["url"].as_str().unwrap_or(NEWTAB_URL);
                // la chiave della scheda in tutte le finestre: mai due uguali
                let uid = t["uid"]
                    .as_str()
                    .filter(|u| u.len() == 32 && self.model.find_uid(u).is_none())
                    .map(str::to_string);
                let id = if is_active_ws {
                    self.model.open(url, true)
                } else {
                    self.model.open_parked(ws, url).id
                };
                let m = if is_active_ws {
                    self.model.tab_mut(id)
                } else {
                    self.model
                        .parked
                        .get_mut(ws)
                        .and_then(|p| p.tabs.iter_mut().find(|t| t.id == id))
                };
                if let Some(m) = m {
                    m.title = t["title"].as_str().unwrap_or("").to_string();
                    m.custom_title = t["custom_title"].as_str().unwrap_or("").to_string();
                    m.pinned = t["pinned"].as_bool().unwrap_or(false);
                    m.group = t["group"].as_str().unwrap_or("").to_string();
                    // un'identita' eliminata non torna: la scheda usa quella del workspace
                    m.identity = t["identity"]
                        .as_str()
                        .filter(|i| self.feat.settings.identities.iter().any(|d| d.id == *i))
                        .unwrap_or("")
                        .to_string();
                    m.scroll = (
                        t["scroll_x"].as_f64().unwrap_or(0.0),
                        t["scroll_y"].as_f64().unwrap_or(0.0),
                    );
                    if let Some(uid) = uid {
                        m.uid = uid;
                    }
                    if let Some(nav) = t["nav"].as_array() {
                        let list = nav
                            .iter()
                            .filter_map(|u| u.as_str().map(str::to_string))
                            .collect();
                        m.restore_nav(list, t["nav_idx"].as_u64().unwrap_or(0) as usize);
                    }
                    if !m.is_native() {
                        m.state = TabState::Hibernated;
                    }
                }
                ids.push(id);
            }
            if let Some(id) = ids.get(active).copied() {
                if is_active_ws {
                    self.model.active = id;
                } else if let Some(p) = self.model.parked.get_mut(ws) {
                    p.active = id;
                }
            }
            // vista divisa del workspace in uso
            if is_active_ws && let Some(sp) = entry["split"].as_object() {
                let others: Vec<TabId> = sp
                    .get("others")
                    .and_then(|o| o.as_array())
                    .map(|o| {
                        o.iter()
                            .filter_map(|i| i.as_u64().and_then(|i| ids.get(i as usize).copied()))
                            .collect()
                    })
                    .unwrap_or_default();
                if !others.is_empty() {
                    let mut s = ui::model::Split::new(others[0]);
                    s.others = others;
                    s.equalize();
                    if let Some(sizes) = sp.get("sizes").and_then(|v| v.as_array()) {
                        let sizes: Vec<f32> = sizes
                            .iter()
                            .filter_map(|x| x.as_f64())
                            .map(|x| x as f32)
                            .collect();
                        if sizes.len() == s.panes() && sizes.iter().all(|x| *x > 0.0) {
                            s.sizes = sizes;
                        }
                    }
                    if sp.get("dir").and_then(|d| d.as_str()) == Some("horizontal") {
                        s.dir = ui::model::SplitDir::Horizontal;
                    }
                    self.model.split = Some(s);
                    self.model.normalize_split();
                }
            }
        }
    }

    /// Le schede delle identita' temporanee non finiscono mai su disco.
    fn tabs_json(tabs: &[ui::model::TabModel], active: TabId) -> serde_json::Value {
        let tabs: Vec<_> = tabs.iter().filter(|t| !t.is_temporary()).collect();
        let list: Vec<_> = tabs
            .iter()
            .map(|t| {
                serde_json::json!({
                    "url": t.url, "title": t.title, "custom_title": t.custom_title,
                    "pinned": t.pinned, "group": t.group,
                    "scroll_x": t.scroll.0, "scroll_y": t.scroll.1,
                    "identity": t.identity, "uid": t.uid, "nav": t.nav_history, "nav_idx": t.nav_idx,
                })
            })
            .collect();
        let idx = tabs.iter().position(|t| t.id == active).unwrap_or(0);
        serde_json::json!({"active": idx, "tabs": list})
    }

    /// Workspace, schede, gruppi e vista divisa di questa finestra.
    fn session_doc(&self) -> serde_json::Value {
        let mut ws = serde_json::Map::new();
        for (id, p) in &self.model.parked {
            ws.insert(id.clone(), Self::tabs_json(&p.tabs, p.active));
        }
        let mut current = Self::tabs_json(&self.model.tabs, self.model.active);
        if let Some(s) = &self.model.split {
            let idx = |id: TabId| {
                self.model
                    .tabs
                    .iter()
                    .filter(|t| !t.is_temporary())
                    .position(|t| t.id == id)
            };
            let others: Vec<usize> = s.others.iter().filter_map(|&o| idx(o)).collect();
            current["split"] = serde_json::json!({
                "others": others,
                "sizes": s.sizes,
                "dir": if s.dir == ui::model::SplitDir::Horizontal { "horizontal" } else { "vertical" },
            });
        }
        ws.insert(self.model.active_ws.clone(), current);
        let mut collapsed: Vec<&String> = self.shell.collapsed_groups.iter().collect();
        collapsed.sort();
        let colors: serde_json::Map<String, serde_json::Value> = self
            .model
            .group_colors
            .iter()
            .map(|(g, i)| (g.clone(), serde_json::json!(i)))
            .collect();
        serde_json::json!({
            "version": 3, "active_ws": self.model.active_ws, "ws": ws, "group_colors": colors,
            "collapsed_groups": collapsed,
        })
    }

    /// Avvio riuscito: finestra disegnata, pagina attiva creata e alcuni secondi senza problemi.
    /// Conferma l'aggiornamento in prova.
    fn check_healthy_start(&mut self, ctx: &egui::Context) {
        if self.healthy || self.test.is_some() || crate::is_secondary_window() {
            return;
        }
        let Some(t0) = self.first_frame else { return };
        let left = HEALTHY_AFTER.saturating_sub(t0.elapsed());
        let page_ready = self
            .model
            .active_tab()
            .is_none_or(|t| t.is_native() || t.crashed || self.engine.has_tab(t.id));
        if left.is_zero() && page_ready {
            self.healthy = true;
            crate::update_guard::confirm(&self.paths);
            crate::startup::succeeded(&self.paths);
            self.health_remember();
        } else {
            ctx.request_repaint_after(left.max(std::time::Duration::from_millis(500)));
        }
    }

    /// Modalita' sicura: le schede restano tutte, ma ferme; si parte da una pagina vuota.
    fn enter_safe_mode(&mut self) {
        self.model.split = None;
        self.model.open(NEWTAB_URL, false);
        self.shell.info_bar(ui::shell::InfoBar::new(
            "safe_mode",
            "Modalita' sicura: Chrust non si era avviato correttamente. Userscript, stili personali, regole ed estensioni sono in pausa; schede e dati ci sono tutti.",
            &[
                ("Riavvia normalmente", Action::cmd("restart_normal", "")),
                ("Apri i log", Action::OpenFolder("logs".into())),
            ],
        ));
    }

    /// La pagina non risponde: si aspetta o si chiude, decide l'utente.
    fn page_not_responding(&mut self, tab: TabId) {
        const QUIET: std::time::Duration = std::time::Duration::from_secs(30);
        if self
            .waiting_pages
            .get(&tab)
            .is_some_and(|t| t.elapsed() < QUIET)
        {
            return;
        }
        let Some(t) = self.model.tab(tab) else { return };
        let title: String = t.display_title().chars().take(50).collect();
        tracing::warn!("scheda {tab}: la pagina non risponde");
        self.shell.info_bar(ui::shell::InfoBar::new(
            &format!("hang{tab}"),
            &format!("\u{201C}{title}\u{201D} non risponde."),
            &[
                ("Attendi", Action::cmd("page_wait", tab.to_string())),
                ("Termina", Action::cmd("page_kill", tab.to_string())),
            ],
        ));
    }

    pub(crate) fn page_command(&mut self, name: &str, tab: TabId) {
        match name {
            "page_wait" => {
                self.waiting_pages.insert(tab, std::time::Instant::now());
            }
            "page_kill" => {
                self.waiting_pages.remove(&tab);
                self.engine.close_tab(tab);
                if let Some(t) = self.model.tab_mut(tab) {
                    t.crashed = true;
                    t.loading = false;
                }
            }
            _ => {
                let _ = self.engine.reload(tab);
            }
        }
    }

    /// Le pagine lasciano al browser le stesse combinazioni della finestra.
    pub(crate) fn apply_shortcuts(&mut self) {
        let list = ui::shortcuts::bindings(&self.feat.settings);
        let [a, b] = ui::shortcuts::PRIVACY_KEYS.map(ui::shortcuts::virtual_keys);
        let privacy = [(&a, &b), (&b, &a)].map(|(key, with)| engine::Reserved {
            key: engine::KeyPress {
                vk: key[0],
                mods: engine::Mods {
                    ctrl: true,
                    shift: true,
                    alt: false,
                },
            },
            yields_to_editor: false,
            with: Some(with[0]),
        });
        let reserved = list
            .iter()
            .flat_map(|b| {
                ui::shortcuts::virtual_keys(b.key)
                    .into_iter()
                    .map(|vk| engine::Reserved {
                        key: engine::KeyPress {
                            vk,
                            mods: engine::Mods {
                                ctrl: b.mods.command,
                                shift: b.mods.shift,
                                alt: b.mods.alt,
                            },
                        },
                        yields_to_editor: b.yields_to_editor(),
                        with: None,
                    })
            })
            .chain(privacy)
            .collect();
        self.engine.set_reserved_keys(reserved);
    }

    // ---- helpers ---------------------------------------------------------------------

    pub fn open_url(&mut self, url: &str, background: bool) -> TabId {
        // la finestra di un'app ha una pagina sola: il resto si apre altrove
        if !self.model.tabs.is_empty() && self.app_new_tab(url) {
            return self.model.active;
        }
        self.session_dirty = true;
        self.model.open(url, background)
    }

    /// Pagina di avvio: se e' gia' tra le schede si va li', senza aprirne una copia.
    fn show_or_open(&mut self, url: &str) {
        let open = self
            .model
            .tabs
            .iter()
            .find(|t| {
                crate::snapshot::same_page(&t.url, url)
                    || t.nav_history
                        .first()
                        .is_some_and(|u| crate::snapshot::same_page(u, url))
            })
            .map(|t| t.id);
        match open {
            Some(id) => self.model.activate(id),
            None => {
                self.open_url(url, false);
            }
        }
    }

    /// Scheda da mostrare in questa finestra (aperta da un'altra).
    fn show_tab(&mut self, uid: &str) -> bool {
        let Some((ws, id)) = self.model.find_uid(uid) else {
            return false;
        };
        self.switch_workspace(&ws);
        self.model.activate(id);
        true
    }

    /// Apre `url` per conto della scheda `from`: stessa identita', quindi stessi accessi (e
    /// nessuna traccia, se e' temporanea).
    fn open_from(&mut self, from: TabId, url: &str, background: bool) -> TabId {
        let identity = self.model.tab(from).map(|t| t.identity.clone());
        let id = self.open_url(url, background);
        if let (Some(t), Some(identity)) = (self.model.tab_mut(id), identity) {
            t.identity = identity;
        }
        self.agent_child(from, id);
        id
    }

    fn px(&self, r: egui::Rect) -> PxRect {
        PxRect {
            x: (r.min.x * self.ppp).round() as i32,
            y: (r.min.y * self.ppp).round() as i32,
            w: (r.width() * self.ppp).round().max(1.0) as u32,
            h: (r.height() * self.ppp).round().max(1.0) as u32,
        }
    }

    fn focused_tab(&self) -> TabId {
        self.model.focused_tab()
    }

    // ---- events from WebViews --------------------------------------------------------

    fn apply_engine_events(&mut self) {
        for ev in self.engine.drain_events() {
            match ev {
                EngineEvent::Navigated { tab, url } => {
                    let url = tidy_url(&url);
                    if let Some(t) = self.model.tab_mut(tab)
                        && !url.is_empty()
                        && !url.starts_with("about:blank")
                        // l'indirizzo di una copia e' quello di Chrust, non il file
                        && !t.url.starts_with(ui::model::COPY_URL)
                    {
                        if !t.is_temporary() && url.len() <= 8192 {
                            self.lib.record_visit(&url, &t.title);
                        }
                        t.push_nav(&url);
                        if !crate::snapshot::same_page(&t.url, &url) {
                            t.scroll = (0.0, 0.0);
                        }
                        t.url.clone_from(&url);
                        self.page_dirty.get_or_insert_with(std::time::Instant::now);
                        self.site_opened(tab, &url);
                        self.macro_navigated(tab, &url);
                        self.shield_navigated(tab, &url);
                        // la pagina che usava microfono o fotocamera non c'e' piu'
                        if let Some(t) = self.model.tab_mut(tab) {
                            t.media_capture = false;
                        }
                    }
                }
                EngineEvent::OfflineLink { url } => self.offline_link(&url),
                EngineEvent::Reroute { tab, url } => self.reroute(tab, &url),
                EngineEvent::Title { tab, title } => {
                    if let Some(t) = self.model.tab_mut(tab) {
                        if !t.is_temporary() {
                            self.lib.record_title(&t.url, &title);
                        }
                        t.title = title.clone();
                        self.page_dirty.get_or_insert_with(std::time::Instant::now);
                    }
                    self.on_gmail_title(tab, &title);
                }
                EngineEvent::Loading { tab, loading } => {
                    if !loading {
                        crate::mark_startup("prima pagina caricata");
                    }
                    if let Some(t) = self.model.tab_mut(tab) {
                        t.loading = loading;
                        if loading {
                            self.engine.set_editing(tab, false);
                            t.blocked = 0;
                            self.engine.reset_blocked(tab);
                        }
                    }
                    if loading {
                        self.cosmetic_done.remove(&tab);
                        self.autofill_left(tab);
                    } else if self
                        .model
                        .tab(tab)
                        .is_some_and(|t| gweb::is_google_url(&t.url))
                    {
                        // login/logout Google nel browser: ricontrolla i cookie di sessione
                        self.probe_google_web();
                    }
                    if !loading {
                        self.page_loaded(tab);
                        self.macro_page(tab);
                        self.autofill_page(tab);
                    }
                }
                EngineEvent::NewTab { url, from } => {
                    // il collegamento aperto da una scheda ne eredita l'identita'
                    if self.model.tab(from).is_some()
                        && (url.starts_with("http://") || url.starts_with("https://"))
                    {
                        if self.agent_refuses(from, &url) {
                            // aperta da un'azione di Claude verso un sito non consentito
                        } else if self.too_many_windows(from) {
                            self.shell.notice =
                                Some("Questa pagina apre troppe schede: richiesta ignorata".into());
                        } else {
                            self.open_from(from, &url, false);
                        }
                    }
                }
                EngineEvent::PopupBlocked { tab, url } => self.popup_blocked(tab, &url),
                EngineEvent::AgentBlocked { tab, host } => self.agent_blocked(tab, &host),
                EngineEvent::CertError { tab, url } => {
                    tracing::info!("scheda {tab}: certificato non valido");
                    let host = ui::safe_text::url_host(&url).to_ascii_lowercase();
                    if !host.is_empty() && self.shell.insecure_hosts.len() < 1000 {
                        self.shell.insecure_hosts.insert(host);
                        // niente password gia' pronte da compilare su quella pagina
                        self.fill_key = None;
                    }
                }
                EngineEvent::Ipc { tab, msg, source } => self.apply_ipc(tab, &msg, &source),
                EngineEvent::Blocked { tab, count } => {
                    if let Some(t) = self.model.tab_mut(tab) {
                        t.blocked = count;
                    }
                }
                EngineEvent::Eval { tab, tag, json } if tag == tools::TAG_MEMORY => {
                    self.memory_page(tab, &json);
                }
                EngineEvent::Eval { tab, tag, json } => {
                    self.res.evals.push((tab, tag, json));
                }
                EngineEvent::Key { chord: true, .. } => self.shell.toggle_privacy(),
                EngineEvent::Key { key, .. } => {
                    let m = key.mods;
                    if let Some(a) = self.shell.handle_page_key(key.vk, m.ctrl, m.shift, m.alt) {
                        self.apply(a);
                    }
                }
                EngineEvent::Audio { tab, playing } => {
                    self.media_audio(tab, playing);
                }
                EngineEvent::ImageMenu {
                    tab,
                    src,
                    commands,
                    at,
                } => {
                    // il menu compare sotto il puntatore; se il puntatore non e' sulla pagina
                    // (clic da tastiera) si usa il punto indicato da WebView2
                    let body = self
                        .last_output
                        .panes
                        .iter()
                        .find(|(id, _)| *id == tab)
                        .map(|(_, r)| *r);
                    let cursor = self
                        .hwnd
                        .and_then(crate::winstyle::cursor_in_client)
                        .map(|(x, y)| egui::pos2(x as f32 / self.ppp, y as f32 / self.ppp));
                    let at = match (cursor, body) {
                        (Some(p), Some(b)) if b.contains(p) => p,
                        (_, Some(b)) => b.min + egui::vec2(at.0 as f32, at.1 as f32) / self.ppp,
                        (Some(p), None) => p,
                        (None, None) => egui::pos2(200.0, 200.0),
                    };
                    tracing::debug!("menu immagine aperto in {at:?}");
                    self.image_tab = tab;
                    self.shell.open_image_menu(src, commands, at);
                    self.ctx.request_repaint();
                }
                EngineEvent::State { tab, json } => {
                    if self.res.pending_hibernate.remove(&tab) {
                        self.finalize_hibernate(tab, &json);
                    } else if self.leaving_state(tab, &json) {
                        // fotografia di una scheda appena lasciata
                    } else {
                        self.res.last_state.insert(tab, json);
                    }
                }
                EngineEvent::Preview { tab, jpeg } => self.leaving_image(tab, jpeg),
                EngineEvent::Crashed { tab, kind } => {
                    self.reveal(tab);
                    tracing::warn!("tab {tab} crashed (kind {kind})");
                    self.engine.close_tab(tab);
                    if let Some(t) = self.model.tab_mut(tab) {
                        t.crashed = true;
                        t.loading = false;
                    }
                }
                EngineEvent::FrameCrashed { tab } => {
                    // un riquadro (pubblicita', video incorporato...) non trascina la scheda
                    tracing::warn!("scheda {tab}: un riquadro della pagina si e' arrestato");
                    let id = format!("frame{tab}");
                    self.shell.info_bar(ui::shell::InfoBar::new(
                        &id,
                        "Una parte della pagina si e' arrestata. Il resto continua a funzionare.",
                        &[(
                            "Ricarica la pagina",
                            Action::cmd("page_reload", tab.to_string()),
                        )],
                    ));
                }
                EngineEvent::Unresponsive { tab } => self.page_not_responding(tab),
                EngineEvent::FullScreen { tab, on } => {
                    // solo la pagina che si sta guardando prende (o lascia) lo schermo
                    if self.visible_ids().contains(&tab) || !on {
                        let host = host_of(&self.engine.url(tab).unwrap_or_default());
                        self.shell.page_fullscreen(on, &host);
                    }
                }
                EngineEvent::GoogleSession { profile, signed_in } => {
                    self.on_google_session(&profile, signed_in);
                }
                EngineEvent::DevTools { tab, tag, result } => {
                    // chi aspetta un campo di accesso si interrompe a ogni cambio di pagina
                    if let Err(e) = &result
                        && tag != autofill::TAG_WATCH
                    {
                        tracing::warn!("DevTools {tag} nella scheda {tab}: {e}");
                    }
                    match tag {
                        macros::TAG_STEP => self.macro_reply(tab, result),
                        webapps::TAG_ICON => self.app_icon(tab, result.as_deref().unwrap_or("")),
                        rustpass::TAG_FILL => self.fill_reply(tab, &result),
                        autofill::TAG_WATCH => self.autofill_seen(tab, &result),
                        autofill::TAG_WRITE => self.autofill_wrote(tab, &result),
                        media::TAG_STATE | media::TAG_PIP => self.media_reply(tab, tag, &result),
                        sites::TAG_COOKIES..=sites::TAG_CLEAN => {
                            self.sites_reply(tab, tag, &result);
                        }
                        archive::TAG_TEXT..=archive::TAG_READ => {
                            self.archive_reply(tab, tag, result);
                        }
                        agent::TAG.. => self.agent_reply(tab, tag, result),
                        // risposte chieste dal selftest
                        1.. if self.test.is_some() => {
                            self.res.evals.push((tab, tag, result.unwrap_or_default()));
                        }
                        _ => {}
                    }
                }
                EngineEvent::Binding { tab, name, payload } => {
                    self.macro_step_in(tab, &name, &payload);
                }
                EngineEvent::Permissions { tab, origin, list } => {
                    self.site_permissions(tab, &origin, list);
                }
                EngineEvent::Extensions { profile, list } => {
                    self.extensions_listed(&profile, &list);
                }
                EngineEvent::ExtensionAdded {
                    profile,
                    dir,
                    result,
                } => self.extension_added(&profile, &dir, result),
                EngineEvent::HttpsUpgrade { tab, url } => {
                    tracing::info!("solo HTTPS: scheda {tab} portata su https");
                    let _ = self.engine.load_url(tab, &url);
                }
                EngineEvent::HttpsUnavailable { tab, url, host } => {
                    let area = self
                        .last_output
                        .panes
                        .iter()
                        .find(|(id, _)| *id == tab)
                        .or(self.last_output.panes.first())
                        .map_or(egui::Rect::NOTHING, |(_, r)| *r);
                    if tab == self.focused_tab() || self.model.visible_tabs().contains(&tab) {
                        self.shell.open_https_prompt(tab, url, host, area);
                    } else {
                        self.shell.notice =
                            Some(format!("{host} non offre una connessione sicura (HTTPS)"));
                    }
                }
                EngineEvent::WebNotification {
                    tab,
                    origin,
                    title,
                    body,
                } => self.on_web_notification(tab, &origin, &title, &body),
                EngineEvent::NotificationPermission { tab, origin } => {
                    // un'altra richiesta ancora aperta viene chiusa (negata senza salvare)
                    if let Some((old, _)) = self.shell.permission_prompt.take()
                        && old != tab
                    {
                        self.engine.answer_notification_permission(old, None);
                    }
                    self.shell.permission_prompt = Some((tab, host_of(&origin)));
                }
                EngineEvent::DownloadStarted { tab, url, path } => {
                    if let Some(t) = self.model.tab_mut(tab) {
                        t.downloads += 1;
                    }
                    if !self.model.tab(tab).is_some_and(|t| t.is_temporary()) {
                        self.lib.download_started(&url, &path.display().to_string());
                    }
                    self.dl_owner.entry(url.clone()).or_default().push(tab);
                    self.shell.dl_rows.push(ui::shell::DlRow {
                        url,
                        path: path.display().to_string(),
                        received: 0,
                        total: None,
                        state: ui::shell::DlState::Running,
                        started: self.ctx.input(|i| i.time),
                    });
                    if self.shell.dl_rows.len() > 30 {
                        self.shell.dl_rows.remove(0);
                    }
                    self.shell.dl_autopen = true;
                }
                EngineEvent::DownloadConfirm {
                    id,
                    url,
                    name,
                    path,
                    ..
                } => {
                    self.dl_confirm.insert(id, (url, path));
                    self.shell.download_prompts.push((id, name));
                    self.shell.notice = Some("Download sospeso: conferma richiesta".into());
                }
                EngineEvent::DownloadSaveAs { id, url, path, .. } => {
                    self.save_download_as(id, url, &path);
                }
                EngineEvent::DownloadFinished {
                    url,
                    mut path,
                    success,
                } => {
                    // fine di un download gia' annullato dall'utente: gia' registrato
                    if !success && let Some(n) = self.dl_suppress.get_mut(&url) {
                        *n -= 1;
                        if *n == 0 {
                            self.dl_suppress.remove(&url);
                        }
                        continue;
                    }
                    let reason = self.engine.take_download_reason(&url);
                    if success
                        && let Some(old) = &path
                        && let Some(new) = self.download_rules(old)
                    {
                        self.lib
                            .download_moved(&old.display().to_string(), &new.display().to_string());
                        path = Some(new);
                    }
                    self.lib.download_finished(
                        &url,
                        success,
                        path.as_ref().map(|p| p.display().to_string()).as_deref(),
                    );
                    if success && let (Some(tab), Some(p)) = (self.download_owner(&url), &path) {
                        let name = p.file_name().unwrap_or_default().to_string_lossy();
                        let (file, name) = (p.display().to_string(), name.into_owned());
                        self.project_collect(tab, "download", &file, &name);
                    }
                    self.release_download_owner(&url);
                    self.refresh_download_rows();
                    if let Some(row) = self
                        .shell
                        .dl_rows
                        .iter_mut()
                        .rev()
                        .find(|d| d.url == url && d.state == ui::shell::DlState::Running)
                    {
                        row.state = if success {
                            ui::shell::DlState::Done
                        } else {
                            ui::shell::DlState::Failed
                        };
                        if let Some(p) = &path {
                            row.path = p.display().to_string();
                        }
                        if success {
                            let size = std::fs::metadata(&row.path).map_or(0, |m| m.len());
                            row.received = row.received.max(size);
                            row.total = Some(row.received);
                        }
                    }
                    self.engine.prune_downloads();
                    self.shell.notice = Some(if success {
                        format!(
                            "Download completato: {}",
                            path.map(|p| p.display().to_string()).unwrap_or_default()
                        )
                    } else {
                        download_failure_text(reason)
                    });
                }
            }
        }
    }

    /// Aggiorna byte ricevuti/totali dei download in corso (solo mentre ce ne sono).
    fn refresh_download_rows(&mut self) {
        use ui::shell::DlState;
        if !self
            .shell
            .dl_rows
            .iter()
            .any(|d| d.state == DlState::Running)
        {
            return;
        }
        for (path, url, got, total) in self.engine.download_progress() {
            let path = path.display().to_string();
            let row = self
                .shell
                .dl_rows
                .iter_mut()
                .rev()
                .filter(|d| d.state == DlState::Running)
                .find(|d| d.path == path || (!url.is_empty() && d.url == url));
            if let Some(row) = row {
                row.path = path;
                row.received = got;
                row.total = total;
            }
        }
    }

    /// Toglie un download in corso dal contatore della scheda che lo ha avviato.
    /// Scheda che ha chiesto il download.
    fn download_owner(&self, url: &str) -> Option<TabId> {
        self.dl_owner.get(url)?.first().copied()
    }

    fn release_download_owner(&mut self, url: &str) {
        let Some(list) = self.dl_owner.get_mut(url) else {
            return;
        };
        let tab = (!list.is_empty()).then(|| list.remove(0));
        if list.is_empty() {
            self.dl_owner.remove(url);
        }
        if let Some(tab) = tab
            && let Some(t) = self.model.tab_mut(tab)
        {
            t.downloads = t.downloads.saturating_sub(1);
        }
    }

    /// Risposta alla conferma di un download eseguibile.
    fn answer_download(&mut self, id: u64, allow: bool) {
        let pending = self.dl_confirm.remove(&id);
        if allow
            && self.feat.settings.ask_download_path
            && let Some((url, path)) = pending
        {
            // confermato: come per gli altri file, si sceglie dove salvarlo
            self.save_download_as(id, url, &path);
            return;
        }
        let live = self.engine.answer_download(id, allow);
        self.engine.prune_downloads();
        if allow {
            self.shell.notice = Some(if live {
                "Download avviato".into()
            } else {
                "Download non piu' disponibile".into()
            });
            return;
        }
        if let Some((url, _)) = pending {
            self.download_cancelled_by_user(url);
        }
        self.shell.notice = Some("Download annullato".into());
    }

    /// Download annullato prima di iniziare: riga "annullato" e contatore della scheda.
    fn download_cancelled_by_user(&mut self, url: String) {
        self.lib.download_cancelled(&url);
        self.release_download_owner(&url);
        // WebView2 puo' segnalare in seguito la fine (interrotta) dello stesso download
        *self.dl_suppress.entry(url).or_insert(0) += 1;
    }

    /// "Salva con nome" di Windows per un download sospeso: salva dove sceglie l'utente,
    /// oppure annulla se la finestra viene chiusa.
    fn save_download_as(&mut self, id: u64, url: String, proposed: &std::path::Path) {
        let hwnd = self.hwnd.unwrap_or(0);
        let choice = crate::dialogs::save_file(hwnd, "Salva con nome", proposed);
        let live = self.engine.answer_download_to(id, choice.as_deref());
        self.engine.prune_downloads();
        crate::dialogs::focus_parent(hwnd);
        match choice {
            Some(p) if live => {
                if p != proposed {
                    self.lib
                        .download_moved(&proposed.display().to_string(), &p.display().to_string());
                }
                self.shell.notice = Some(format!("Download: {}", p.display()));
            }
            Some(_) => self.shell.notice = Some("Download non piu' disponibile".into()),
            None => {
                if live {
                    self.download_cancelled_by_user(url);
                }
                self.shell.notice = Some("Download annullato".into());
            }
        }
    }

    /// URL top-level reale della WebView, solo se il messaggio arriva dallo stesso frame.
    fn trusted_top_url(&self, tab: TabId, source: &str) -> Option<String> {
        let top = self.engine.url(tab).ok()?;
        let origin = vault::normalize_origin(&top)?;
        (vault::normalize_origin(source).as_deref() == Some(origin.as_str())).then_some(top)
    }

    fn apply_ipc(&mut self, tab: TabId, msg: &str, source: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) else {
            return;
        };
        // stato "modulo modificato"/"camera-microfono" solo dal documento attuale della scheda:
        // un messaggio tardivo della pagina precedente non deve proteggere la nuova
        let same_doc = matches!(
            v["t"].as_str(),
            Some("dirty" | "media" | "scroll" | "restored" | "edit")
        ) && self.trusted_top_url(tab, source).is_some();
        // titolo e script delle procedure: solo dal documento principale. Un riquadro di un
        // altro sito non riscrive il titolo della scheda che lo ospita
        let from_top =
            v["top"].as_bool() == Some(true) && self.trusted_top_url(tab, source).is_some();
        let on_screen = self.visible_ids().contains(&tab);
        let Some(t) = self.model.tab_mut(tab) else {
            return;
        };
        match v["t"].as_str() {
            Some("loc") => {
                // L'URL mostrato (barra, lucchetto) non puo' uscire dall'origine reale della WebView.
                let real = self.engine.url(tab).unwrap_or_default();
                if let Some(h) = v["href"]
                    .as_str()
                    .and_then(|h| validated_loc(&real, source, h))
                {
                    let kind = v["k"].as_str().unwrap_or("");
                    if v["top"].as_bool() == Some(true) {
                        t.moved_in_page(&h, kind);
                    }
                    if kind == "dom" {
                        self.wake.dom_ready.push(tab);
                    }
                    t.url = tidy_url(&h);
                    let url = t.url.clone();
                    if self.cosmetic_done.get(&tab) != Some(&url) {
                        self.cosmetic_done.insert(tab, url.clone());
                        if let Some(js) = self.feat.cosmetic_js(&url) {
                            let _ = self.engine.eval(tab, &js);
                        }
                    }
                }
                if let Some(title) = v["title"].as_str()
                    && !title.is_empty()
                    && from_top
                {
                    t.title = title.chars().take(256).collect();
                }
                if v["k"] == "dom" && from_top {
                    self.macro_page(tab);
                    self.autofill_page(tab);
                }
            }
            Some("cls") => {
                let url = t.url.clone();
                let list = |k: &str| -> Vec<String> {
                    v[k].as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str())
                                .take(4000)
                                .map(|s| s.to_string())
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let sel = self
                    .feat
                    .adblock
                    .generic_selectors(&url, &list("classes"), &list("ids"));
                if !sel.is_empty() {
                    let css: String = sel
                        .iter()
                        .map(|s| format!("{s}{{display:none!important}}\n"))
                        .collect();
                    let js = format!(
                        "(function(){{var s=document.createElement('style');s.setAttribute('data-chrust','generic');s.textContent={};(document.head||document.documentElement).appendChild(s)}})();",
                        adblock_ext::userscript::json_string(&css)
                    );
                    let _ = self.engine.eval(tab, &js);
                }
            }
            Some("gacct") => {
                let mut name = v["name"].as_str().unwrap_or("").to_string();
                let mut email = v["email"].as_str().unwrap_or("").to_string();
                if email.is_empty()
                    && let Some((n, e)) = v["label"].as_str().and_then(gweb::parse_aria_label)
                {
                    (name, email) = (n, e);
                }
                self.on_google_account(tab, &name, &email, source);
            }
            Some("gmail") => {
                let unread = v["unread"].as_u64().unwrap_or(0).min(999_999) as u32;
                let items = v["items"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|e| {
                                (
                                    e["f"].as_str().unwrap_or("").to_string(),
                                    e["s"].as_str().unwrap_or("").to_string(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.on_gmail_feed(tab, unread, items, source);
            }
            Some("scroll") if same_doc => {
                let at = |k: &str| v[k].as_f64().filter(|n| n.is_finite()).unwrap_or(0.0);
                t.scroll = (at("x"), at("y"));
                self.page_dirty.get_or_insert_with(std::time::Instant::now);
                self.page_settled(tab);
                self.autofill_moved(tab);
            }
            Some("edit") if same_doc => {
                self.engine
                    .set_editing(tab, v["v"].as_bool().unwrap_or(false));
            }
            Some("restored") if same_doc => self.reveal(tab),
            Some("dirty") if same_doc => t.dirty = v["v"].as_bool().unwrap_or(false),
            Some("media") if same_doc => t.media_capture = v["v"].as_bool().unwrap_or(false),
            Some("pw") => {
                let asks = v["v"].as_bool().unwrap_or(false);
                if asks {
                    // anche da un riquadro: conta la pagina che lo contiene
                    self.shield_check(tab);
                }
                if self.trusted_top_url(tab, source).is_none() {
                    return;
                }
                if asks {
                    self.password_tabs.insert(tab);
                } else {
                    self.password_tabs.remove(&tab);
                }
            }
            Some("login") => {
                let temporary = t.is_temporary();
                let Some(url) = self.trusted_top_url(tab, source) else {
                    return;
                };
                if temporary && v["pass"].as_str().is_some_and(|p| !p.is_empty()) {
                    self.site_login(tab);
                }
                // la richiesta nasce da un modulo inviato nella scheda che si sta usando: una
                // scheda di sfondo non la fa comparire ne' scalza quella di un altro sito
                if !is_secure_context(&url)
                    || temporary
                    || !on_screen
                    || !self.feat.settings.vault_save_prompt
                    || self.cert_trouble(&url)
                {
                    return;
                }
                let user: String = v["user"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !ui::safe_text::is_deceptive(*c))
                    .take(256)
                    .collect();
                let pass: zeroize::Zeroizing<String> = zeroize::Zeroizing::new(
                    v["pass"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(512)
                        .collect(),
                );
                if pass.is_empty()
                    || !self.lib.vault_unlocked()
                    || self.lib.vault_has_login(&url, &user, &pass)
                {
                    if !self.lib.vault_unlocked() && !pass.is_empty() {
                        self.shell.notice =
                            Some("Archivio password bloccato: credenziali non salvate".into());
                    }
                    return;
                }
                // il sito vero per primo; il nome utente, scelto dalla pagina, corto e ripulito
                let host = ui::safe_text::elide_start(&host_of(&url), 60);
                let shown = ui::safe_text::elide_end(&ui::safe_text::clean(&user), 32);
                let verb = if self.lib.vault_has_user(&url, &user) {
                    "aggiornare la password"
                } else {
                    "salvare la password"
                };
                self.shell.login_prompt = Some(if shown.is_empty() {
                    format!("{host}: {verb}?")
                } else {
                    format!("{host}: {verb} di {shown}?")
                });
                self.pending_login = Some(PendingLogin {
                    tab,
                    asked: Instant::now(),
                    url,
                    user,
                    pass,
                });
            }
            _ => {}
        }
    }

    /// Il certificato di questo sito non era valido: li' Chrust non compila ne' salva password,
    /// anche se la persona ha scelto di proseguire.
    fn cert_trouble(&self, url: &str) -> bool {
        let host = ui::safe_text::url_host(url).to_ascii_lowercase();
        self.shell.insecure_hosts.contains(&host)
    }

    /// Un gesto apre una finestra, non decine: oltre dieci in cinque secondi dalla stessa
    /// scheda si ignorano.
    fn too_many_windows(&mut self, from: TabId) -> bool {
        self.opened_by_pages
            .retain(|(_, at)| at.elapsed() < Duration::from_secs(5));
        let n = self.opened_by_pages.iter().filter(|x| x.0 == from).count();
        if n < 10 {
            self.opened_by_pages.push((from, Instant::now()));
        }
        n >= 10
    }

    /// La richiesta di salvare una password vale finche' la sua scheda e' aperta. Non conta dove
    /// e' andata: dopo l'invio di un modulo la pagina passa spesso a un altro indirizzo.
    fn login_still_valid(&self, p: &PendingLogin) -> bool {
        p.asked.elapsed() < LOGIN_PROMPT_LIFE
            && self.lib.vault_unlocked()
            && self.model.all_tabs().any(|t| t.id == p.tab)
    }

    /// Toglie la richiesta "Salvare la password?" rimasta appesa (scheda chiusa,
    /// archivio bloccato, tempo scaduto).
    pub(crate) fn drop_stale_login(&mut self) {
        if self
            .pending_login
            .as_ref()
            .is_some_and(|p| !self.login_still_valid(p))
        {
            self.pending_login = None;
            self.shell.login_prompt = None;
        }
    }

    // ---- resource management (§5.5) --------------------------------------------------

    pub(crate) fn visible_ids(&self) -> Vec<TabId> {
        self.last_output.panes.iter().map(|(id, _)| *id).collect()
    }

    /// Estimated RAM of one live tab: WebView2 total split among the live WebViews.
    pub fn est_tab_mb(&self) -> f64 {
        let live = self.engine.tab_count().max(1) as f64;
        ((self.res.latest.tree_mb - self.res.latest.shell_mb) / live).max(0.0)
    }

    pub fn snapshots(&self) -> Vec<TabSnapshot> {
        let visible = self.visible_ids();
        self.model
            .tabs
            .iter()
            .map(|t| TabSnapshot {
                id: t.id,
                url: t.url.clone(),
                run: match t.state {
                    TabState::Active => TabRun::Active,
                    TabState::Frozen => TabRun::Frozen,
                    TabState::Hibernated => TabRun::Hibernated,
                },
                visible: visible.contains(&t.id),
                pinned: t.pinned,
                last_used_ms: t.last_used_ms,
                audio_playing: t.audio,
                media_capture: t.media_capture,
                dirty: t.dirty,
                downloading: t.downloads > 0,
                native_page: t.is_native() || t.crashed,
            })
            .collect()
    }

    /// Applies idle thresholds, RAM cap and memory-pressure rules (§5.5.2).
    pub fn run_policy(&mut self) {
        let now = self.res.clock.now_ms();
        let snaps = self.snapshots();
        let cfg = &self.res.cfg;
        let mut plan: Vec<(TabId, Transition)> = policy::plan_idle(&snaps, now, cfg);
        let per_tab = self.est_tab_mb();
        let mut freed = 0usize;
        let likely = self.likely_tabs();
        for id in policy::plan_ram_cap(&snaps, self.res.latest.tree_mb, per_tab, cfg, &likely) {
            plan.push((id, Transition::Hibernate));
            freed += 1;
        }
        let free_pct = if self.res.got_snapshot {
            self.res.latest.free_pct
        } else {
            100.0
        };
        for id in policy::plan_pressure(&snaps, free_pct, now, cfg) {
            plan.push((id, Transition::Hibernate));
        }
        if freed > 0 {
            self.shell.notice = Some(format!("Liberati {:.0} MB", per_tab * freed as f64));
        }
        self.trim_keepers(free_pct);
        for (id, tr) in plan {
            match tr {
                Transition::Freeze => self.freeze_tab(id),
                Transition::Hibernate => self.hibernate_tab(id),
            }
        }
    }

    pub fn freeze_tab(&mut self, id: TabId) {
        let Some(t) = self.model.tab(id) else { return };
        if t.state != TabState::Active
            || !self.engine.has_tab(id)
            || self.visible_ids().contains(&id)
        {
            return;
        }
        match self.engine.freeze(id) {
            Ok(()) => {
                if let Some(t) = self.model.tab_mut(id) {
                    t.state = TabState::Frozen;
                }
            }
            Err(e) => tracing::warn!("freeze {id} failed: {e}"),
        }
    }

    /// Starts hibernation: first ask the page for its state, then destroy the WebView.
    pub fn hibernate_tab(&mut self, id: TabId) {
        if !self.engine.has_tab(id) || self.visible_ids().contains(&id) {
            return;
        }
        if self.res.pending_hibernate.contains(&id) {
            return;
        }
        match self.engine.request_state(id) {
            Ok(()) => {
                self.res.pending_hibernate.insert(id);
                let url = self.model.tab(id).map(|t| t.url.clone());
                self.wake.asked_url.insert(id, url.unwrap_or_default());
                let est = self.est_tab_mb();
                self.res.pending_est.insert(id, est);
            }
            Err(_) => self.finalize_hibernate(id, "null"),
        }
    }

    fn finalize_hibernate(&mut self, id: TabId, json: &str) {
        let state: serde_json::Value =
            serde_json::from_str(json).unwrap_or(serde_json::Value::Null);
        // la scheda e' passata a un'altra pagina mentre rispondeva: quei campi non sono suoi, e
        // al risveglio finirebbero al sito nuovo. Resta aperta, ci si riprova piu' tardi
        if let Some(from) = self.wake.asked_url.remove(&id)
            && let Some(t) = self.model.tab(id)
            && !crate::snapshot::same_page(&from, &t.url)
        {
            self.wake.asked.remove(&id);
            self.res.pending_est.remove(&id);
            return;
        }
        // A form edited since the last check protects the tab (§5.5.2). Se e' l'utente a
        // ibernarla, basta che ogni campo compilato si possa rimettere com'era.
        let asked = self.wake.asked.remove(&id);
        let safe = asked && self.feat.settings.hibernate_previews && state["lossless"] == true;
        if state["dirty"].as_bool() == Some(true) && !safe {
            if let Some(t) = self.model.tab_mut(id) {
                t.dirty = true;
            }
            if asked {
                self.shell.notice = Some(
                    "Scheda non ibernata: contiene dati compilati che andrebbero persi".into(),
                );
            }
            return;
        }
        let est = self
            .res
            .pending_est
            .remove(&id)
            .unwrap_or_else(|| self.est_tab_mb());
        if self.visible_ids().contains(&id) {
            return;
        }
        if let Some(t) = self.model.tab_mut(id) {
            t.scroll = (
                state["x"].as_f64().unwrap_or(0.0),
                state["y"].as_f64().unwrap_or(0.0),
            );
            t.state = TabState::Hibernated;
            t.loading = false;
            t.dirty = false;
        }
        self.hibernated(id, &state);
        self.engine.close_tab(id);
        self.res.saved_mb += est;
        self.session_dirty = true;
    }

    fn hibernate_inactive(&mut self) {
        let snaps = self.snapshots();
        for t in &snaps {
            if policy::can_hibernate(t, &self.res.cfg) {
                self.hibernate_tab(t.id);
            }
        }
    }

    fn resource_info(&self) -> ResourceInfo {
        let now = self.res.clock.now_ms();
        let est = self.est_tab_mb();
        let snaps = self.snapshots();
        let rows = self
            .model
            .tabs
            .iter()
            .map(|t| {
                let s = snaps.iter().find(|s| s.id == t.id);
                let protected = if t.audio {
                    Some("audio")
                } else if t.media_capture {
                    Some("camera/mic")
                } else if t.dirty {
                    Some("modulo")
                } else if t.downloads > 0 {
                    Some("download")
                } else if s.is_some_and(|s| s.visible) {
                    Some("visibile")
                } else if t.pinned {
                    Some("fissata")
                } else if policy::is_whitelisted(&t.url, &self.res.cfg.whitelist) {
                    Some("whitelist")
                } else {
                    None
                };
                ResRow {
                    id: t.id,
                    title: t.display_title(),
                    state: t.state,
                    est_mb: if self.engine.has_tab(t.id) { est } else { 0.0 },
                    idle_s: now.saturating_sub(t.last_used_ms) / 1000,
                    protected,
                }
            })
            .collect();
        ResourceInfo {
            profile: self.res.profile.name().to_string(),
            total_mb: self.res.latest.tree_mb,
            shell_mb: self.res.latest.shell_mb,
            saved_mb: self.res.saved_mb,
            cap_mb: self.res.cfg.thresholds.ram_cap_mb,
            free_pct: self.res.latest.free_pct,
            shell_cpu: self.res.latest.shell_cpu_pct,
            webview_procs: self.res.latest.webview_procs,
            predictor: self.predictor_report(),
            rows,
        }
    }

    // ---- actions ---------------------------------------------------------------------

    pub fn apply(&mut self, action: Action) {
        self.session_dirty = true;
        let focused = self.focused_tab();
        match action {
            Action::NewTab => {
                self.model.open(NEWTAB_URL, false);
                self.shell.request_url_focus();
            }
            Action::CloseTab(id) => {
                if !self.site_hold(id) {
                    self.close_tab(id);
                }
            }
            Action::NewWindow => {
                self.open_new_window(NEWTAB_URL, None);
            }
            Action::ImageMenu { cmd, src } => self.image_command(cmd, src),
            Action::HttpsAllow { tab, url, host } => {
                self.engine.allow_http(&host);
                let _ = self.engine.load_url(tab, &url);
                self.shell.notice = Some(format!("{host} aperto senza HTTPS fino alla chiusura"));
            }
            Action::DetachTab(id) => self.detach_tab(id),
            Action::CloseActive => {
                if !self.site_hold(focused) {
                    self.close_tab(focused);
                }
            }
            Action::ReopenTab => {
                self.model.reopen_closed();
            }
            Action::Activate(id) => self.model.activate(id),
            Action::Quit => {
                let ctx = self.ctx.clone();
                self.quit(&ctx);
            }
            Action::AnswerNotifications { tab, allow } => {
                self.engine.answer_notification_permission(tab, Some(allow));
            }
            Action::AnswerDownload { id, allow } => self.answer_download(id, allow),
            Action::DownloadCancel(path) => {
                let p = std::path::PathBuf::from(&path);
                if self.engine.cancel_download(&p) {
                    if let Some(row) = self
                        .shell
                        .dl_rows
                        .iter_mut()
                        .rev()
                        .find(|d| d.path == path && d.state == ui::shell::DlState::Running)
                    {
                        row.state = ui::shell::DlState::Cancelled;
                    }
                    let url = self.lib.download_url_for(&path);
                    self.lib.download_cancelled_path(&path);
                    if let Some(url) = url {
                        self.release_download_owner(&url);
                        *self.dl_suppress.entry(url).or_insert(0) += 1;
                    }
                    self.shell.notice = Some("Download annullato".into());
                } else {
                    self.shell.notice = Some("Il download non e' piu' in corso".into());
                }
            }
            Action::DownloadRetry(url) => {
                if !can_retry_download(&url) {
                    self.shell.notice = Some("Questo download non puo' essere ripetuto".into());
                } else {
                    // la scheda attiva richiede di nuovo il file: un allegato parte come download
                    // senza lasciare la pagina. Mai su una scheda con un modulo non salvato
                    // (se il server risponde con una pagina la si perderebbe): nuova scheda.
                    let active = self.model.active;
                    let dirty = self.model.tab(active).is_some_and(|t| t.dirty);
                    if !dirty
                        && self.engine.has_tab(active)
                        && self.engine.load_url(active, &url).is_ok()
                    {
                        self.shell.notice = Some("Download riavviato".into());
                    } else {
                        self.model.open(&url, false);
                        self.shell.notice = Some("Download riavviato in una nuova scheda".into());
                    }
                }
            }
            Action::NextTab => self.model.next(),
            Action::PrevTab => self.model.prev(),
            Action::NthTab(n) => self.model.select_nth(n),
            Action::Navigate {
                input,
                new_tab,
                split,
            } => {
                if !new_tab && !split {
                    self.agent_released(focused);
                }
                let url = ui::omnibox::resolve_with(
                    &input,
                    &self.feat.settings.search_engine,
                    &self.feat.settings.search_custom,
                );
                if split {
                    if self.model.split.is_none() {
                        self.model.toggle_split();
                    }
                    // nel riquadro secondario con il focus (o nell'ultimo)
                    let target = self.model.split.as_mut().map(|s| {
                        let j = if s.focus > 0 {
                            s.focus - 1
                        } else {
                            s.others.len() - 1
                        };
                        s.focus = j + 1;
                        s.others[j]
                    });
                    if let Some(t) = target {
                        self.navigate_tab(t, &url);
                    }
                } else if new_tab {
                    self.model.open(&url, false);
                } else {
                    self.navigate_tab(focused, &url);
                }
            }
            Action::Back => {
                self.step_history(focused, true);
            }
            Action::Forward => {
                self.step_history(focused, false);
            }
            Action::Reload { hard } => {
                self.agent_released(focused);
                if self.engine.has_tab(focused) {
                    if hard {
                        let _ = self.engine.eval(focused, "location.reload(true)");
                    } else {
                        let _ = self.engine.reload(focused);
                    }
                }
            }
            Action::Stop => {
                let _ = self.engine.stop(focused);
            }
            Action::Home => {
                // la casetta porta alla pagina di avvio del workspace, altrimenti a Google
                let home =
                    home_target(&self.feat.settings.startup, &self.feat.settings.startup_url);
                self.navigate_tab(focused, &home);
            }
            Action::ToggleTheme => {
                use ui::ThemeMode::*;
                let dark_now = ui::theme::palette(self.model.theme, self.shell.system_dark).dark;
                self.model.theme = if dark_now { Light } else { Dark };
                self.model.custom_theme = None;
                let _ = std::fs::remove_file(self.paths.theme());
                self.theme_mtime = None;
                self.save_ui_prefs();
            }
            Action::ToggleLayout => {
                self.model.toggle_layout();
                self.save_ui_prefs();
            }
            Action::ToggleSplit => {
                self.model.toggle_split();
            }
            Action::SwapSplit => self.model.swap_split(),
            Action::AddSplitPane => {
                self.model.add_split_pane();
            }
            Action::ClosePane(i) => self.model.close_pane(i),
            Action::OpenInSplit(id) => self.model.open_in_split(id),
            Action::DuplicateTab(id) => {
                self.model.duplicate(id);
            }
            Action::RunPlan(steps) => self.run_plan(&steps),
            Action::ReopenAs {
                tab,
                identity,
                beside,
            } => self.reopen_as(tab, &identity, beside),
            Action::TogglePin(id) => self.model.toggle_pin(id),
            Action::ToggleMute(id) => {
                self.model.toggle_mute(id);
                let muted = self.model.tab(id).is_some_and(|t| t.muted);
                if self.engine.has_tab(id) {
                    let _ = self.engine.set_muted(id, muted);
                }
            }
            Action::CloseOthers(id) => {
                self.timeline_before_close(self.model.tabs.len().saturating_sub(1));
                for gone in self.model.close_others(id) {
                    self.engine.close_tab(gone);
                }
                self.drop_unused_temp_identities();
            }
            Action::CloseRight(id) => {
                let i = self.model.index_of(id).unwrap_or(0);
                self.timeline_before_close(self.model.tabs.len().saturating_sub(i + 1));
                for gone in self.model.close_right(id) {
                    self.engine.close_tab(gone);
                }
                self.drop_unused_temp_identities();
            }
            Action::MoveTab { from, to } => self.model.move_tab(from, to),
            Action::DevTools => {
                let _ = self.engine.open_devtools(focused);
            }
            Action::Print => {
                let _ = self.engine.print(focused);
            }
            Action::ViewSource => {
                if let Some(t) = self.model.tab(focused)
                    && !t.is_native()
                {
                    let src = format!("view-source:{}", t.url);
                    self.model.open(&src, false);
                }
            }
            Action::Zoom(op) => self.zoom(focused, op),
            Action::FindNext { text, forward } => {
                if !text.is_empty() {
                    // nel mondo isolato: la pagina non puo' sostituire `find` e leggere cio' che
                    // si cerca
                    let what = serde_json::Value::from(text).to_string();
                    let js = format!("window.find({what}, false, {}, true)", !forward);
                    let _ = self.engine.eval_isolated(focused, &js, 0);
                }
            }
            Action::FindClose => {
                let _ = self
                    .engine
                    .eval(focused, "getSelection().removeAllRanges()");
                let _ = self.engine.focus(focused);
            }
            Action::ToggleFullscreen => self.shell.fullscreen = !self.shell.fullscreen,
            Action::FocusUrlBar => self.shell.request_url_focus(),
            Action::Recover(id) => {
                if let Some(t) = self.model.tab_mut(id) {
                    t.crashed = false;
                }
            }
            Action::FreezeTab(id) => self.freeze_tab(id),
            Action::HibernateTab(id) => {
                self.wake.asked.insert(id);
                self.hibernate_tab(id);
            }
            Action::HibernateInactive => self.hibernate_inactive(),
            Action::OpenMonitor => self.shell.monitor_open = true,
            Action::SwitchWorkspace(id) => self.switch_workspace(&id),
            Action::WorkspaceNth(n) => {
                if let Some(w) = self.model.workspaces.get(n.saturating_sub(1)) {
                    let id = w.id.clone();
                    self.switch_workspace(&id);
                }
            }
            Action::NewWorkspace => {
                const COLORS: [[u8; 3]; 5] = [
                    [0xB4, 0x53, 0x09],
                    [0x15, 0x80, 0x3D],
                    [0x7E, 0x22, 0xCE],
                    [0xBE, 0x18, 0x5D],
                    [0x0E, 0x74, 0x90],
                ];
                let n = self.model.workspaces.len();
                let id = self
                    .model
                    .add_workspace(&format!("Workspace {}", n + 1), COLORS[n % COLORS.len()]);
                self.save_workspaces();
                self.switch_workspace(&id);
            }
            Action::ToggleShield => {
                let host = self
                    .model
                    .active_tab()
                    .map(|t| host_of(&t.url))
                    .unwrap_or_default();
                if !host.is_empty() {
                    let off = self.feat.toggle_site(&host);
                    self.shell.notice = Some(if off {
                        format!("Blocco pubblicità disattivato su {host}")
                    } else {
                        format!("Blocco pubblicità attivo su {host}")
                    });
                    let id = self.model.active;
                    let _ = self.engine.reload(id);
                }
            }
            Action::CycleDarkMode => self.cycle_dark_mode(),
            Action::OpenThemeEditor => self.shell.theme_editor_open = true,
            Action::OpenUserScriptsFolder => {
                let dir = self.paths.userscripts();
                let _ = std::fs::create_dir_all(&dir);
                let _ = common::sys::open_with_explorer(&dir);
            }
            Action::ReloadUserScripts => {
                let scripts = self.feat.extra_scripts(&self.paths);
                self.engine.set_extra_scripts(scripts);
                self.shell.notice = Some(format!(
                    "Userscript: {} - CSS: {} (validi per le nuove schede)",
                    self.feat.script_count, self.feat.css_count
                ));
            }
            Action::SaveUiPrefs => self.save_ui_prefs(),
            // `apply` ha gia' segnato la sessione da salvare
            Action::SaveSession => {}
            Action::SetGroup(id, group) => self.model.set_group(id, &group),
            Action::RenameGroup { from, to } => self.rename_group(&from, &to),
            Action::OpenGroup(name) => self.open_group(&name),
            Action::ForgetGroup(name) => self.forget_group(&name),
            a @ (Action::UpdateInstall
            | Action::UpdateLater
            | Action::UpdateCancel
            | Action::UpdateCheckNow) => self.update_action(&a),
            Action::OpenPage(page) => {
                self.lib.page_opened(page);
                if let ui::model::NativePage::Tool(t) = page {
                    self.tool_opened(t);
                }
                let on_blank = self
                    .model
                    .tab(focused)
                    .is_some_and(|t| t.native_page() == Some(ui::model::NativePage::NewTab));
                if on_blank {
                    self.navigate_tab(focused, page.url());
                } else if let Some(existing) = self
                    .model
                    .tabs
                    .iter()
                    .find(|t| t.native_page() == Some(page))
                    .map(|t| t.id)
                {
                    self.model.active = existing;
                } else {
                    self.model.open(page.url(), false);
                }
            }
            Action::SettingsSet { key, value } => self.settings_set(&key, &value),
            Action::Cmd { name, arg } => self.cmd(&name, &arg),
            Action::SuggestFetch(q) => self.suggest_fetch(q),
            Action::OpenAppearance => self.shell.theme_editor_open = true,
            Action::OpenFolder(kind) => self.open_folder(&kind),
            Action::GoogleToggleSidebar => {
                let shown = self.shell.sidebar_open && !self.shell.right_claude;
                self.shell.sidebar_open = !shown;
                self.shell.right_claude = false;
            }
            Action::GoogleConnect {
                client_id,
                client_secret,
            } => self.cloud.send(crate::cloud::Cmd::Connect {
                client_id,
                client_secret,
            }),
            Action::GoogleDisconnect => self.cloud.send(crate::cloud::Cmd::Disconnect),
            Action::GoogleRefresh => self.cloud.send(crate::cloud::Cmd::Refresh),
            Action::GmailMarkRead(id) => self.cloud.send(crate::cloud::Cmd::MarkRead(id)),
            Action::GmailArchive(id) => self.cloud.send(crate::cloud::Cmd::Archive(id)),
            Action::DriveSearch(q) => self.cloud.send(crate::cloud::Cmd::Search(q)),
            Action::TaskAdd { list, title } => {
                self.cloud.send(crate::cloud::Cmd::TaskAdd { list, title })
            }
            Action::TaskComplete { list, task } => self
                .cloud
                .send(crate::cloud::Cmd::TaskComplete { list, task }),
            Action::TaskDelete { list, task } => self
                .cloud
                .send(crate::cloud::Cmd::TaskDelete { list, task }),
            Action::NoteSave(text) => self.cloud.send(crate::cloud::Cmd::NoteSave(text)),
            // stessi controlli da ogni pagina: lunghezza della password, finestra principale
            Action::SyncEnable(master) => {
                let arg = serde_json::json!({ "master": master }).to_string();
                self.sync_command("sync_enable", &arg);
            }
            Action::SyncNow => self.sync_now(),
            Action::SyncDisable => self.sync_command("sync_off", ""),
            Action::VaultSavePending => {
                self.shell.login_prompt = None;
                if let Some(p) = self
                    .pending_login
                    .take()
                    .filter(|p| self.login_still_valid(p))
                {
                    self.shell.notice =
                        Some(match self.lib.vault_save_login(&p.url, &p.user, &p.pass) {
                            Ok(()) => "Credenziali salvate".into(),
                            Err(e) => format!("Credenziali non salvate: {e}"),
                        });
                }
            }
            Action::VaultDismissPending => {
                self.shell.login_prompt = None;
                self.pending_login = None;
            }
            Action::VaultFillWith(id) => {
                let url = self.engine.url(focused).unwrap_or_default();
                let allowed = is_secure_context(&url)
                    && !self.cert_trouble(&url)
                    && self.lib.vault_matches(&url).iter().any(|(i, _)| *i == id);
                if allowed
                    && let Some(origin) = vault::normalize_origin(&url)
                    && let Some((user, pass)) = self.lib.vault_credentials(&id)
                {
                    self.fill_login(focused, &origin, &user, &pass);
                }
            }
            Action::ToggleBookmarksBar => {
                self.model.bookmarks_bar = !self.model.bookmarks_bar;
                self.save_ui_prefs();
            }
            Action::ClipboardPaste { home, go } => {
                if let Some(raw) = crate::dialogs::read_clipboard_text(self.hwnd.unwrap_or(0)) {
                    let clean = raw.replace(['\r', '\n'], " ").trim().to_string();
                    if go && !clean.is_empty() {
                        self.apply(Action::Navigate {
                            input: clean,
                            new_tab: false,
                            split: false,
                        });
                    } else {
                        self.shell.apply_pasted_text(&self.ctx, home, raw);
                    }
                }
            }
            other => {
                // la memoria personale segue le cancellazioni della cronologia
                match &other {
                    Action::HistoryClear => {
                        self.memory_clear();
                        self.forget_habits();
                        // le istantanee contengono gli stessi indirizzi della cronologia: da
                        // qui passano la pagina Cronologia, "Cancella dati" e la sincronizzazione
                        self.timeline_command("time_clear", "");
                    }
                    Action::HistoryDelete(id) => {
                        let url = self.lib.data.history.iter().find(|h| h.id == *id);
                        if let Some(url) = url.map(|h| h.url.clone()) {
                            self.memory_forget_url(&url);
                        }
                    }
                    _ => {}
                }
                let (url, title) = self
                    .model
                    .tab(focused)
                    .map(|t| (t.url.clone(), t.title.clone()))
                    .unwrap_or_default();
                let env = crate::library::Env {
                    ctx: &self.ctx,
                    hwnd: self.hwnd.unwrap_or(0),
                    url: &url,
                    title: &title,
                };
                if let Some(n) = self.lib.handle(&other, &env) {
                    self.shell.notice = Some(n);
                }
                match other {
                    Action::HistoryClear | Action::HistoryDelete(_) => {
                        self.erased(crate::health::HISTORY);
                    }
                    Action::DownloadsClear => self.erased(&["downloads"]),
                    _ => {}
                }
            }
        }
    }

    /// Dopo una cancellazione dell'utente in `tables`: anche le copie di sicurezza la dimenticano.
    pub(crate) fn erased(&self, tables: &'static [&'static str]) {
        // in coda al database, quindi a cancellazione avvenuta
        self.query(
            |_| Ok(()),
            move |app, ()| {
                let paths = app.paths.clone();
                app.later(
                    "copie-ripulite",
                    move || crate::health::forget(&paths, tables),
                    |_, ()| {},
                );
            },
        );
    }

    fn apply_dark_scripts(&mut self) {
        let scripts = self.feat.extra_scripts(&self.paths);
        self.engine.set_extra_scripts(scripts);
    }

    fn open_folder(&self, kind: &str) {
        let (target, is_file) = match kind {
            "data" => (self.paths.root().to_path_buf(), false),
            "userscripts" => (self.paths.userscripts(), false),
            "usercss" => (self.paths.usercss(), false),
            "logs" => (self.paths.logs(), false),
            "settings" => (self.paths.settings(), true),
            "theme" => (self.paths.theme(), true),
            _ => return,
        };
        if !is_file {
            let _ = std::fs::create_dir_all(&target);
        } else if !target.exists() {
            let _ = std::fs::write(&target, "");
        }
        let program = if is_file {
            "notepad.exe"
        } else {
            "explorer.exe"
        };
        if let Err(e) = std::process::Command::new(common::sys::system_tool(program))
            .arg(&target)
            .spawn()
        {
            tracing::warn!("apertura di {} non riuscita: {e}", target.display());
        }
    }

    fn poll_cloud(&mut self) {
        use crate::cloud::Event;
        self.shell.google.now_ms = storage::now_ms();
        self.shell.google.tz_offset_min = crate::cloud::tz_offset_minutes();
        let active = self.model.active_ws.clone();
        while let Ok(ev) = self.cloud.rx.try_recv() {
            let g = &mut self.shell.google;
            match ev {
                Event::Status {
                    ws,
                    state,
                    email,
                    error,
                } if ws == active => {
                    g.state = state;
                    g.email = email;
                    g.error = error;
                    if state != ui::google::AccountState::Connected {
                        g.unread = 0;
                        g.threads.clear();
                        g.events.clear();
                    }
                }
                Event::Mail {
                    ws,
                    unread,
                    threads,
                } if ws == active => {
                    g.unread = unread;
                    if let Some(list) = threads {
                        g.threads = list
                            .into_iter()
                            .map(|t| ui::google::ThreadItem {
                                url: google_hub::gmail::thread_url(&g.email, &t.id),
                                id: t.id,
                                from: t.from,
                                subject: t.subject,
                                snippet: t.snippet,
                                date_ms: t.date_ms,
                                unread: t.unread,
                            })
                            .collect();
                    }
                }
                Event::Calendar { ws, events } if ws == active => {
                    g.events = events
                        .into_iter()
                        .map(|e| ui::google::EventItem {
                            summary: e.summary,
                            start_ms: e.start_ms,
                            end_ms: e.end_ms,
                            all_day: e.all_day,
                            meet_url: e.meet_url,
                            link: e.link,
                        })
                        .collect();
                }
                Event::Tasks { ws, lists } if ws == active => {
                    g.task_lists = lists
                        .into_iter()
                        .map(|(l, t)| ui::google::TaskListItem {
                            id: l.id,
                            title: l.title,
                            tasks: t
                                .into_iter()
                                .filter(|x| !x.done)
                                .map(|x| ui::google::TaskItem {
                                    id: x.id,
                                    title: x.title,
                                })
                                .collect(),
                        })
                        .collect();
                }
                Event::Drive { ws, files } if ws == active => {
                    g.drive = files
                        .into_iter()
                        .map(|f| ui::google::FileItem {
                            name: f.name,
                            link: f.link,
                            mime: f.mime,
                        })
                        .collect();
                }
                Event::Note { ws, text } if ws == active => {
                    g.note = text;
                    g.note_revision += 1;
                }
                Event::ClientId(id) => g.client_id = id,
                Event::OpenConsent(url) => {
                    let id = self.open_url(&url, false);
                    self.consent_tab = Some(id);
                }
                Event::Toast(msg) => {
                    if self.feat.settings.notifications {
                        self.notify_toast(msg);
                    }
                }
                Event::SyncState {
                    enabled,
                    status,
                    account,
                } => {
                    self.sync.account = account;
                    let started = enabled && !self.sync_enabled;
                    self.sync_enabled = enabled;
                    g.sync_enabled = enabled;
                    g.sync_status = status;
                    if started {
                        self.sync_now();
                    }
                    self.tool_changed(ui::model::Tool::Sync);
                }
                Event::SyncDone => self.sync_done(),
                Event::SyncVersions { list, error } => {
                    self.sync.versions = list;
                    self.sync.versions_error = error;
                    self.tool_changed(ui::model::Tool::Sync);
                }
                Event::Synced { merged, device_id } => self.apply_synced(&merged, &device_id),
                _ => {}
            }
        }
        if self.sync_enabled && self.last_sync.elapsed() >= std::time::Duration::from_secs(600) {
            self.sync_now();
        }
    }

    /// Hot reload of `theme.toml`: a broken file keeps the previous theme and shows the error.
    fn poll_theme_file(&mut self) {
        let path = self.paths.theme();
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime == self.theme_mtime {
            return;
        }
        self.theme_mtime = mtime;
        let Some(_) = mtime else {
            self.model.custom_theme = None;
            return;
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => match ui::theme::Palette::from_toml(&text) {
                Ok(p) => self.model.custom_theme = Some(p),
                Err(e) => {
                    self.shell.notice = Some(format!(
                        "theme.toml non valido (tema precedente mantenuto): {e}"
                    ));
                }
            },
            Err(e) => tracing::warn!("cannot read theme.toml: {e}"),
        }
    }

    fn save_theme(&mut self, p: ui::theme::Palette) {
        let path = self.paths.theme();
        if let Err(e) = common::fsutil::write_atomic(&path, p.to_toml().as_bytes()) {
            tracing::warn!("cannot save theme.toml: {e}");
        }
        self.theme_mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    }

    pub(crate) fn save_workspaces(&mut self) {
        self.feat.settings.workspaces = self.model.workspaces.clone();
        self.feat.settings.active_workspace = self.model.active_ws.clone();
        self.feat.save();
    }

    /// Le impostazioni sono cambiate tutte insieme (sincronizzazione, ripristino): effetti subito,
    /// senza riavviare.
    fn settings_replaced(&mut self) {
        let st = self.feat.settings.clone();
        load_ui_prefs(&mut self.model, &st);
        self.engine.set_https_only(st.https_only);
        self.engine.set_popup_sites(&st.popup_sites);
        self.engine
            .set_tracking_level(tracking_level(&st.tracking_prevention));
        ui::omnibox::set_user_shortcuts(&st.omnibox_shortcuts);
        self.feat.adblock.set_enabled(st.adblock_enabled);
        self.feat
            .adblock
            .set_disabled_sites(st.adblock_disabled_sites.clone());
        crate::library::set_auto_lock_minutes(st.vault_lock_minutes);
        if self.test.is_none() {
            self.engine.set_ask_download_path(st.ask_download_path);
            self.updater.set_auto(st.auto_update);
        }
        self.apply_shortcuts();
        self.apply_resource_settings();
        self.apply_dark_scripts();
        self.after_workspace_settings_changed();
    }

    fn save_ui_prefs(&mut self) {
        self.feat.settings.theme = match self.model.theme {
            ui::ThemeMode::Light => "light".into(),
            ui::ThemeMode::Dark => "dark".into(),
            ui::ThemeMode::System => "system".into(),
        };
        self.feat.settings.tab_layout = match self.model.layout {
            ui::TabLayout::Horizontal => "strip".into(),
            ui::TabLayout::Vertical => "sidebar".into(),
        };
        self.feat.settings.ui_density = match self.model.ui_cfg.density {
            ui::model::UiDensity::Compact => "compact".into(),
            ui::model::UiDensity::Normal => "normal".into(),
            ui::model::UiDensity::Comfortable => "comfortable".into(),
        };
        self.feat.settings.corner_radius = self.model.ui_cfg.corner_radius;
        self.feat.settings.show_home_button = self.model.ui_cfg.show_home_button;
        self.feat.settings.show_ram_badge = self.model.ui_cfg.show_ram_badge;
        self.feat.settings.show_bookmarks_bar = self.model.bookmarks_bar;
        self.feat.settings.newtab_blank = self.model.ui_cfg.newtab_blank;
        self.feat.settings.accent_color = self
            .model
            .ui_cfg
            .accent
            .map(|c| format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b()))
            .unwrap_or_default();
        self.feat.save();
    }

    /// Parks the current tabs (their WebViews are destroyed) and shows another workspace.
    pub fn switch_workspace(&mut self, id: &str) {
        if id == self.model.active_ws || !self.model.workspaces.iter().any(|w| w.id == id) {
            return;
        }
        self.cloud
            .send(crate::cloud::Cmd::SetWorkspace(id.to_string()));
        // impostazioni del workspace che si lascia -> suo profilo; poi quelle del nuovo
        let leaving = self.model.active_ws.clone();
        let snapshot = self.feat.settings.workspace_snapshot();
        if let Some(w) = self.model.workspaces.iter_mut().find(|w| w.id == leaving) {
            w.prefs = snapshot;
        }
        let first_visit = self.model.parked.get(id).is_none_or(|p| p.tabs.is_empty());
        let last_used = self.last_used();
        let leaving_tabs = self.model.switch_workspace(id);
        self.keep_or_close(&leaving_tabs, &last_used);
        let prefs = self
            .model
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.prefs.clone())
            .unwrap_or_default();
        self.feat.settings.apply_workspace(&prefs);
        let snapshot = self.feat.settings.workspace_snapshot();
        if let Some(w) = self.model.workspaces.iter_mut().find(|w| w.id == id) {
            w.prefs = snapshot;
        }
        self.after_workspace_settings_changed();
        self.workspace_entered(id);
        // primo ingresso: pagina di avvio propria di questo workspace
        if first_visit && self.feat.settings.startup == "url" {
            let u = self.feat.settings.startup_url.trim().to_string();
            if !u.is_empty() && self.model.tabs.len() == 1 {
                let target = ui::omnibox::resolve(&u);
                if let Some(t) = self.model.tabs.first_mut() {
                    t.url = target;
                }
            }
        }
        self.save_workspaces();
        self.refresh_settings_view();
        self.session_dirty = true;
    }

    /// Applica all'interfaccia le impostazioni appena caricate dal workspace.
    fn after_workspace_settings_changed(&mut self) {
        self.model.ui_cfg.newtab_blank = self.feat.settings.newtab_blank;
        self.ext.wallpaper_palette = None;
        self.model.wallpaper_theme = None;
        self.load_cached_wallpaper_theme();
        self.refresh_settings_view();
    }

    /// Dark mode for websites: Off -> Auto (prefers-color-scheme) -> Force (+ inversion).
    fn cycle_dark_mode(&mut self) {
        let next = match self.feat.dark_mode() {
            DarkMode::Off => DarkMode::Auto,
            DarkMode::Auto => DarkMode::Force,
            DarkMode::Force => DarkMode::Off,
        };
        self.feat.set_dark_mode(next);
        let scripts = self.feat.extra_scripts(&self.paths);
        self.engine.set_extra_scripts(scripts);
        let ids: Vec<TabId> = self.model.tabs.iter().map(|t| t.id).collect();
        for id in ids {
            if !self.engine.has_tab(id) {
                continue;
            }
            let _ = self
                .engine
                .set_dark(id, (next != DarkMode::Off).then_some(true));
            let js = if next == DarkMode::Force {
                FORCE_DARK_SCRIPT.to_string()
            } else {
                "document.querySelectorAll('style[data-chrust=forcedark]').forEach(function(e){e.remove()})"
                    .to_string()
            };
            let _ = self.engine.eval(id, &js);
        }
        self.shell.notice = Some(
            match next {
                DarkMode::Off => "Dark mode siti: spento",
                DarkMode::Auto => "Dark mode siti: automatico",
                DarkMode::Force => "Dark mode siti: forzato",
            }
            .to_string(),
        );
    }

    fn zoom(&mut self, id: TabId, op: ZoomOp) {
        let Some(t) = self.model.tab_mut(id) else {
            return;
        };
        t.zoom = match op {
            ZoomOp::In => (t.zoom + 0.1).min(5.0),
            ZoomOp::Out => (t.zoom - 0.1).max(0.25),
            ZoomOp::Reset => 1.0,
        };
        let (z, host, temporary) = (t.zoom, host_of(&t.url), t.is_temporary());
        if !temporary {
            self.lib.set_zoom(&host, z);
        }
        let _ = self.engine.zoom(id, z);
    }

    /// Loads `url` in tab `id`: native new-tab pages get a WebView on demand.
    pub(crate) fn navigate_tab(&mut self, id: TabId, url: &str) {
        self.navigate_tab_inner(id, url, true);
    }

    fn navigate_tab_inner(&mut self, id: TabId, url: &str, record: bool) {
        let Some(t) = self.model.tab_mut(id) else {
            return;
        };
        let had_view = self.engine.has_tab(id);
        if record {
            t.push_nav(url);
        }
        t.url = url.to_string();
        t.title.clear();
        t.scroll = (0.0, 0.0);
        if !record {
            t.view_jumped();
        }
        let native = ui::model::NativePage::from_url(url).is_some();
        if native {
            t.loading = false;
        }
        self.reveal(id);
        if !native && had_view {
            let _ = self.engine.load_url(id, url);
        } else if native && had_view {
            self.engine.close_tab(id);
        }
    }

    fn step_history(&mut self, id: TabId, back: bool) {
        let Some(t) = self.model.tab_mut(id) else {
            return;
        };
        let was_native = t.is_native();
        let target = if back {
            t.step_back()
        } else {
            t.step_forward()
        };
        let Some(target) = target else {
            return;
        };
        let target_native = ui::model::NativePage::from_url(&target).is_some();
        if !was_native && !target_native && self.engine.has_tab(id) {
            // la WebView conosce solo le pagine aperte da quando esiste (non quelle di prima di
            // un'ibernazione o di un riavvio)
            let known = self.model.tab(id).is_some_and(|t| t.in_view(t.nav_idx));
            let can_wv = known
                && if back {
                    self.engine.can_go_back(id)
                } else {
                    self.engine.can_go_forward(id)
                };
            if can_wv {
                if let Some(t) = self.model.tab_mut(id) {
                    t.nav_jumping = true;
                }
                let res = if back {
                    self.engine.go_back(id)
                } else {
                    self.engine.go_forward(id)
                };
                if res.is_ok() {
                    return;
                }
                if let Some(t) = self.model.tab_mut(id) {
                    t.nav_jumping = false;
                }
            }
        }
        self.navigate_tab_inner(id, &target, false);
    }

    /// Voce scelta nel menu immagine: copia e salvataggio usano i comandi nativi di WebView2
    /// (immagine vera negli appunti, finestra "Salva con nome" di Windows).
    fn image_command(&mut self, cmd: ui::actions::ImageCmd, src: String) {
        use ui::actions::ImageCmd;
        let tab = self.image_tab;
        let native = match cmd {
            ImageCmd::Save => Some("saveImageAs"),
            ImageCmd::Copy => Some("copyImage"),
            _ => None,
        };
        if let Some(name) = native {
            tracing::debug!("menu immagine: {name}");
            if self.engine.context_command(name) {
                if cmd == ImageCmd::Copy {
                    self.shell.notice = Some("Immagine copiata".into());
                }
            } else {
                self.shell.notice = Some("Questa immagine non si puo' copiare o salvare".into());
            }
            return;
        }
        self.engine.dismiss_context_menu();
        match cmd {
            ImageCmd::Open if ui::safe_text::is_openable_image(&src) => {
                self.open_from(tab, &src, true);
            }
            ImageCmd::CopyAddress => self.apply(Action::CopyText(src)),
            ImageCmd::Search if src.starts_with("http://") || src.starts_with("https://") => {
                let url = format!(
                    "https://lens.google.com/uploadbyurl?url={}",
                    percent_encode(&src)
                );
                self.open_from(tab, &url, false);
            }
            _ => {}
        }
    }

    /// Sposta la scheda in una nuova finestra Chrust, dove e' stato rilasciato il puntatore.
    pub(crate) fn detach_tab(&mut self, id: TabId) {
        if self.model.tabs.len() < 2 {
            return;
        }
        let Some(t) = self.model.tab(id) else {
            return;
        };
        if t.is_temporary() {
            // un altro processo non puo' condividere un profilo che esiste solo in memoria
            self.shell.notice =
                Some("Una scheda temporanea non si puo' spostare in un'altra finestra".into());
            return;
        }
        let scale = (self.ppp / self.ctx.zoom_factor()).max(0.5);
        let pos = crate::winstyle::cursor_pos().map(|(x, y)| {
            (
                (x as f32 / scale - 90.0).max(0.0),
                (y as f32 / scale - 18.0).max(0.0),
            )
        });
        if self.window_for_tab(id, pos) {
            tracing::info!("scheda {id} mostrata in una nuova finestra");
            // la scheda e' di tutte le finestre: qui resta nell'elenco, ferma (0 MB)
            if self.model.active == id {
                let i = self.model.index_of(id).unwrap_or(0);
                let near = if i + 1 < self.model.tabs.len() {
                    i + 1
                } else {
                    i - 1
                };
                let near = self.model.tabs[near].id;
                self.model.activate(near);
            }
            if let Some(s) = self.model.split.as_mut() {
                s.others.retain(|o| *o != id);
            }
            self.model.normalize_split();
            self.engine.close_tab(id);
            self.wake.forget(id);
            self.res.pending_hibernate.remove(&id);
            if let Some(t) = self.model.tab_mut(id)
                && !t.is_native()
            {
                t.state = TabState::Hibernated;
            }
        }
    }

    /// Nuova finestra che mostra la scheda `id`, gia' condivisa tra le finestre.
    pub(crate) fn window_for_tab(&mut self, id: TabId, pos: Option<(f32, f32)>) -> bool {
        let Some(t) = self.model.tab(id) else {
            return false;
        };
        let (uid, identity) = (t.uid.clone(), t.identity.clone());
        // indirizzi enormi o legati a questa pagina non passano a un altro processo
        let lower = t.url.to_ascii_lowercase();
        let tied = t.url.len() > 4096
            || ["blob:", "data:", "javascript:"]
                .iter()
                .any(|p| lower.starts_with(p));
        let url = if tied {
            NEWTAB_URL.to_string()
        } else {
            strip_userinfo(&t.url)
        };
        // la nuova finestra la cerca nel documento condiviso
        self.save_session();
        self.spawn_window(&url, pos, &identity, (!tied).then_some(uid.as_str()))
    }

    /// Nuova finestra Chrust (processo sullo stesso profilo e sullo stesso motore WebView2).
    pub(crate) fn open_new_window(&mut self, url: &str, pos: Option<(f32, f32)>) -> bool {
        self.save_session();
        self.spawn_window(url, pos, "", None)
    }

    fn spawn_window(
        &mut self,
        url: &str,
        pos: Option<(f32, f32)>,
        identity: &str,
        tab: Option<&str>,
    ) -> bool {
        let ws = self.model.active_ws.clone();
        let args = self.engine.browser_args_in_use();
        self.detached
            .retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        match crate::spawn_window(self.paths.root(), &args, url, pos, identity, &ws, tab) {
            Ok(child) => {
                tracing::info!("nuova finestra (pid {})", child.id());
                self.detached.push(child);
                true
            }
            Err(e) => {
                tracing::warn!("nuova finestra non aperta: {e}");
                self.shell.notice = Some(format!("Nuova finestra non aperta: {e}"));
                false
            }
        }
    }

    fn close_tab(&mut self, id: TabId) {
        if self
            .model
            .tab(id)
            .is_some_and(|t| !t.is_native() && !t.is_temporary())
        {
            self.timeline_before_close(1);
        }
        self.close_quietly(id);
    }

    /// Chiude la scheda senza contarla tra quelle chiuse per sbaglio.
    fn close_quietly(&mut self, id: TabId) {
        self.model.close(id);
        self.engine.close_tab(id);
        self.res.pending_hibernate.remove(&id);
        self.drop_unused_temp_identities();
        self.waiting_pages.remove(&id);
        self.auto.hosts.remove(&id);
        self.wake.forget(id);
        self.shell.previews.remove(&id);
        self.shell.close_info_bar(&format!("hang{id}"));
        self.shell.close_info_bar(&format!("frame{id}"));
        if self.model.tabs.is_empty() {
            self.model.open(NEWTAB_URL, false);
        }
    }

    // ---- frame -----------------------------------------------------------------------

    /// Mouse fermo per un attimo su una scheda ibernata: la sua pagina si prepara (nascosta),
    /// cosi' il clic la mostra subito. Mai in Ultra-Risparmio RAM.
    pub(crate) fn track_hover(&mut self, ctx: &egui::Context, hovered: Option<TabId>) {
        const DELAY: std::time::Duration = std::time::Duration::from_millis(180);
        let Some(id) = hovered else {
            self.hover = None;
            return;
        };
        match self.hover {
            Some((h, since)) if h == id => {
                if since.elapsed() >= DELAY && self.prewarm.is_none() {
                    let wanted = !self.engine.ram_policy().ultra
                        && !self.engine.has_tab(id)
                        && self.model.tab(id).is_some_and(|t| {
                            t.state == TabState::Hibernated && !t.is_native() && !t.crashed
                        });
                    if wanted {
                        self.prewarm = Some(id);
                        ctx.request_repaint();
                    }
                }
            }
            _ => {
                self.hover = Some((id, std::time::Instant::now()));
                ctx.request_repaint_after(DELAY + std::time::Duration::from_millis(10));
            }
        }
    }

    /// Crea la WebView della scheda con profilo, tema, zoom e silenzio che le spettano.
    fn create_view(&mut self, id: TabId, frame: &eframe::Frame, px: PxRect) -> bool {
        if self.engine.busy() {
            // si riprova appena WebView2 ha finito: crearla adesso resterebbe in attesa per sempre
            self.ctx
                .request_repaint_after(std::time::Duration::from_millis(5));
            return false;
        }
        if self.route_before_open(id) {
            return false;
        }
        let Some(t) = self.model.tab(id) else {
            return false;
        };
        let (url, muted) = (t.url.clone(), t.muted);
        let zoom = if (t.zoom - 1.0).abs() < f64::EPSILON {
            self.lib.zoom_for(&host_of(&url))
        } else {
            t.zoom
        };
        let host = host_of(&url);
        let dark = match self.feat.dark_mode() {
            DarkMode::Off if !self.feat.dark_for(&host) && !self.auto.dark.contains(&host) => None,
            _ => Some(true),
        };
        let copy = t.url.strip_prefix(ui::model::COPY_URL).map(|uid| {
            archive::copy_file(&self.paths, uid)
                .filter(|f| f.is_file())
                .and_then(|f| url::Url::from_file_path(f).ok())
                .map_or_else(|| "about:blank".to_string(), |u| u.to_string())
        });
        let opts = match copy {
            // niente cookie, script o rete: una copia non puo' parlare con nessuno
            Some(_) => TabOptions {
                profile: "archivio".into(),
                private: true,
                offline: true,
                dark: None,
            },
            None => TabOptions {
                profile: self.profile_of(t),
                private: t.is_temporary(),
                dark,
                offline: false,
            },
        };
        let url = copy.unwrap_or(url);
        if let Err(e) = self.engine.create_tab(id, frame, &url, px, &opts) {
            tracing::error!("cannot create WebView: {e}");
            return false;
        }
        if let Some(t) = self.model.tab_mut(id) {
            t.view_created();
        }
        if self.engine.tab_count() == 1
            && let Some(pid) = self.engine.browser_pid()
        {
            let (args, ext) = (
                self.engine.browser_args_in_use(),
                self.engine.extensions_on(),
            );
            crate::reaper::note(&self.paths, pid, &args, ext);
        }
        self.extensions_tab_created(&opts.profile, opts.private);
        if muted {
            let _ = self.engine.set_muted(id, true);
        }
        if (zoom - 1.0).abs() > f64::EPSILON {
            let _ = self.engine.zoom(id, zoom);
        }
        true
    }

    /// Creates missing WebViews for visible tabs (waking hibernated ones) and places everything.
    fn sync_views(&mut self, frame: &eframe::Frame) {
        let out = std::mem::take(&mut self.last_output);
        self.run_wipes(frame);
        self.sites_tick(frame);
        // dentro una chiamata di WebView2 non si creano pagine: la preparazione aspetta
        let prewarm = match self.prewarm {
            Some(_) if self.engine.busy() => None,
            _ => self.prewarm.take(),
        };
        if let Some(id) = prewarm
            && !self.engine.has_tab(id)
            && let Some((_, rect)) = out.panes.first()
        {
            let px = self.px(*rect);
            self.prepare_wake(id, false);
            if self.create_view(id, frame, px) {
                let now = self.res.clock.now_ms();
                if let Some(m) = self.model.tab_mut(id) {
                    // pronta ma nascosta: se non viene aperta il gestore risorse la congela
                    // e poi la iberna come ogni altra scheda in background
                    m.state = TabState::Active;
                    m.last_used_ms = now;
                }
                self.prewarmed += 1;
                tracing::debug!("scheda {id} preparata al passaggio del mouse");
            }
        }
        let now = self.res.clock.now_ms();
        let mut placements = Vec::new();
        for (id, rect) in &out.panes {
            let Some(t) = self.model.tab(*id) else {
                continue;
            };
            if t.is_native() || t.crashed {
                continue;
            }
            let px = self.px(*rect);
            if !self.engine.has_tab(*id) {
                // prima l'immagine salvata: la creazione della WebView blocca la finestra per
                // un attimo e deve avvenire quando l'immagine e' gia' a schermo
                if self.prepare_wake(*id, true) {
                    continue;
                }
                if !self.create_view(*id, frame, px) {
                    continue;
                }
                self.cover_while_waking(*id);
            } else {
                self.show_prepared(*id);
            }
            if let Some(m) = self.model.tab_mut(*id) {
                m.state = TabState::Active;
                m.last_used_ms = now;
            }
            placements.push((*id, px));
        }
        // Popup e menu egui sopra le pagine: la WebView viene ritagliata sotto di essi
        // (resta visibile intorno). Solo un overlay senza area egui nasconde tutto.
        let holes: Vec<PxRect> = self
            .overlay_holes
            .iter()
            .map(|r| self.px(r.expand(1.0)))
            .collect();
        if out.covering && (holes.is_empty() || self.shell.privacy.locked()) {
            self.engine.hide_all();
        } else {
            self.snapshot_leaving(&placements);
            self.engine.layout(&placements);
            self.engine.clip_views(&holes);
        }
        self.last_output = out;
    }
}

impl eframe::App for BrowserApp {
    /// Eseguito da eframe anche a finestra nascosta (in quel caso `ui()` non gira).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.background_tick(ctx);
        self.check_healthy_start(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        crate::mark_startup("primo frame");
        self.first_frame.get_or_insert_with(std::time::Instant::now);
        #[cfg(feature = "update-test")]
        crate::updater::simulate_fault("finestra", &self.paths);
        let ctx = ui.ctx().clone();
        self.ppp = ctx.pixels_per_point();
        let screen = ctx.content_rect();
        self.window_px = (
            (screen.width() * self.ppp).round() as u32,
            (screen.height() * self.ppp).round() as u32,
        );
        if self.hwnd.is_none() {
            self.hwnd = engine::capture::hwnd_of(frame).ok();
            if let Some(h) = self.hwnd {
                crate::winstyle::set_rounded_corners(h);
                crate::winstyle::install_native_caption(h, &ctx);
            }
        }
        self.shell.system_dark = ctx.system_theme() == Some(egui::Theme::Dark);
        if let Some(h) = self.hwnd {
            let dark = ctx.global_style().visuals.dark_mode;
            if self.dark_title != Some(dark) {
                self.dark_title = Some(dark);
                crate::winstyle::set_dark_title(h, dark);
            }
        }

        while let Ok(url) = self.ext_urls.try_recv() {
            if crate::webapps::current().is_some() {
                // avviata di nuovo dal menu Start, o rimossa mentre era aperta
                if url == "close" {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    self.show_window(&ctx);
                }
            } else if !url.is_empty() {
                // link aperto da un altro programma: scheda in questa finestra
                self.open_url(&url, false);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else if self.window_hidden() {
                // Chrust era nell'area di notifica o ridotto a icona: torna la finestra
                self.show_window(&ctx);
            } else if self
                .last_relaunch_window
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1))
            {
                // Chrust gia' aperto e avviato di nuovo: un'altra finestra, come negli altri browser
                self.last_relaunch_window = Some(std::time::Instant::now());
                self.open_new_window(NEWTAB_URL, None);
            }
        }
        self.apply_engine_events();
        // barra di avanzamento dei download: ridisegno solo mentre un download e' in corso
        if self
            .shell
            .dl_rows
            .iter()
            .any(|d| d.state == ui::shell::DlState::Running)
        {
            self.refresh_download_rows();
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        let polled = self.res.poll();
        if polled {
            // schede in background: memoria al minimo e working set dei renderer ridotto
            self.engine.housekeeping();
            if self.gweb.probe_due {
                self.gweb.probe_due = false;
                self.probe_google_web();
            }
        }
        if polled {
            self.timeline_tick();
            self.memory_tick();
            self.rules_tick();
            self.predictor_housekeeping();
        }
        if polled && self.test.is_none() {
            self.run_policy();
        }
        if polled || self.shell.monitor_open {
            self.shell.res = self.resource_info();
        }
        self.shell.blocked_total = self
            .feat
            .adblock
            .blocked_total
            .load(std::sync::atomic::Ordering::Relaxed);
        self.shell.dark_mode_label = match self.feat.dark_mode() {
            DarkMode::Off => "Spento",
            DarkMode::Auto => "Auto",
            DarkMode::Force => "Forzato",
        };

        self.poll_theme_file();
        self.ext_poll(&ctx);
        self.poll_cloud();
        self.poll_updates(&ctx);
        // menu immagine chiuso senza scelta (clic fuori, Esc): WebView2 non resta in attesa
        if self.shell.image_menu.is_none() && self.engine.has_context_menu() {
            self.engine.dismiss_context_menu();
        }
        if self.shell.settings.data_dir.is_empty() {
            self.refresh_settings_view();
        }
        if let Some(n) = self.lib.tick(&ctx) {
            self.shell.notice = Some(n);
        }
        if self.lib.dirty {
            self.shell.data = self.lib.data.clone();
            self.shell.top_sites = self.lib.top_sites.clone();
            self.lib.dirty = false;
        }
        self.tick_waking(&ctx);
        self.run_finished_tasks();
        self.refresh_tools();
        self.update_fill_options();
        let host = self
            .model
            .active_tab()
            .map(|t| host_of(&t.url))
            .unwrap_or_default();
        let off = !self.feat.settings.adblock_enabled || self.feat.adblock.bypass(&host);
        if let Some(t) = self.model.tab_mut(self.model.active) {
            t.shield_off = off;
        }

        let out = self.shell.show(ui, &mut self.model);
        if let Some(p) = out.theme_save {
            self.save_theme(p);
        }
        if out.theme_reset {
            let _ = std::fs::remove_file(self.paths.theme());
            self.theme_mtime = None;
        }
        if let Some(h) = self.hwnd {
            if out.refocus_parent {
                crate::dialogs::focus_parent(h);
                self.child_focused = false;
            } else {
                let child_now = crate::dialogs::child_has_focus(h);
                if child_now && !self.child_focused && ctx.egui_wants_keyboard_input() {
                    // L'utente ha cliccato dentro la pagina WebView2: cediamo il focus egui
                    // cosi' Ctrl+C / Ctrl+V lavorano puliti dentro la pagina web.
                    ctx.memory_mut(|m| {
                        if let Some(f) = m.focused() {
                            m.surrender_focus(f);
                        }
                    });
                }
                self.child_focused = child_now;
            }
        }
        self.track_hover(&ctx, out.hover_tab.or(self.test_hover));
        self.predictor_tick(&ctx);
        if self.exts.seen_tab.replace(self.model.active) != Some(self.model.active) {
            self.extensions_changed();
        }
        let actions = out.actions.clone();
        self.last_output = out;
        for a in actions {
            if self.app_allows(&a) {
                self.apply(a);
            }
        }
        self.app_window_tick();
        self.copy_bar_tick();
        self.archive_tick();
        self.projects_tick();
        self.macros_tick();
        self.agent_tick();
        self.claude_tick();
        self.shield_tick();
        self.media_tick();
        self.rustpass_tick();
        self.autofill_tick();
        self.passwords_tick();
        self.refresh_readers();
        let holes = overlay_rects(&ctx);
        if holes != self.overlay_holes {
            // le aree chiuse spariscono dall'elenco al frame successivo
            ctx.request_repaint();
            self.overlay_holes = holes;
        }
        // barra del titolo nativa, tranne dove un popup/menu egui ci sta sopra
        let caption: Vec<[i32; 4]> = self
            .last_output
            .caption
            .iter()
            .filter(|r| !self.overlay_holes.iter().any(|h| h.intersects(**r)))
            .map(|r| {
                let p = self.px(*r);
                [p.x, p.y, p.x + p.w as i32, p.y + p.h as i32]
            })
            .collect();
        if caption != self.caption_px {
            crate::winstyle::set_caption_rects(caption.clone());
            self.caption_px = caption;
        }
        self.sync_views(frame);
        let private = self.shell.privacy.locked();
        if self.was_private != private {
            self.was_private = private;
            if private {
                // resterebbe sopra la schermata di privacy
                self.close_mini_players();
            } else {
                let _ = self.engine.focus(self.model.active);
            }
        }
        if self.sent_fullscreen != (self.shell.fullscreen || private) {
            self.sent_fullscreen = self.shell.fullscreen || private;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.sent_fullscreen));
        }

        let title = match self.model.active_tab() {
            // il nome della pagina si leggerebbe nella barra delle applicazioni
            _ if private => common::APP_NAME.to_string(),
            Some(t) if let Some(app) = crate::webapps::current() => {
                format!("{} — {}", t.display_title(), app.name)
            }
            Some(t) => format!("{} — {}", t.display_title(), common::APP_NAME),
            None => common::APP_NAME.to_string(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }

        if let Some(mut t) = self.test.take() {
            crate::selftest::drive(&mut t, self, &ctx, frame);
            if t.finished {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            self.test = Some(t);
        }
        self.session_flush(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        apply_low_ram_default, can_retry_download, download_failure_text, is_secure_context,
        validated_loc,
    };

    #[test]
    fn low_ram_pc_gets_ultra_saver_once() {
        let mut st = common::settings::Settings::default();
        assert!(apply_low_ram_default(&mut st, 8));
        assert!(st.ultra_ram && st.low_ram_checked);
        // la scelta dell'utente resta: niente riattivazione ai riavvii successivi
        st.ultra_ram = false;
        assert!(!apply_low_ram_default(&mut st, 8));
        assert!(!st.ultra_ram);
        let mut big = common::settings::Settings::default();
        assert!(apply_low_ram_default(&mut big, 16));
        assert!(!big.ultra_ram);
        let mut custom = common::settings::Settings {
            resource_profile: "custom".into(),
            ..Default::default()
        };
        apply_low_ram_default(&mut custom, 4);
        assert!(!custom.ultra_ram);
    }

    #[test]
    fn failed_downloads_explain_why_and_only_web_urls_retry() {
        assert_eq!(
            download_failure_text(Some(engine::engine::interrupt_reason_text(6))),
            "Download non riuscito: bloccato da SmartScreen: file pericoloso"
        );
        assert_eq!(download_failure_text(None), "Download non riuscito");
        assert!(can_retry_download("https://a.test/f.zip"));
        assert!(!can_retry_download("blob:https://a.test/123"));
        assert!(!can_retry_download("data:text/plain,x"));
        assert!(!can_retry_download("file:///C:/x"));
        assert!(!can_retry_download("javascript:alert(1)"));
    }

    #[test]
    fn loc_cannot_leave_the_real_origin() {
        let real = "http://evil.test/login";
        // spoofing verso un'altra origine o verso https: rifiutato
        assert_eq!(
            validated_loc(real, real, "https://accounts.google.com/"),
            None
        );
        assert_eq!(validated_loc(real, real, "https://evil.test/a"), None);
        assert_eq!(
            validated_loc(real, real, "http://evil.test@bank.com/"),
            None
        );
        // mittente di un'altra origine (iframe) rifiutato
        assert_eq!(
            validated_loc(real, "http://other.test/", "http://evil.test/x"),
            None
        );
        // pagine non web: nessun loc accettato
        assert_eq!(
            validated_loc("about:blank", "about:blank", "about:blank"),
            None
        );
        // pushState/hash sulla stessa origine: accettato
        assert_eq!(
            validated_loc(real, real, "http://evil.test/app#/inbox").as_deref(),
            Some("http://evil.test/app#/inbox")
        );
        assert_eq!(
            validated_loc("https://a.test:443/", "https://a.test/", "https://A.test/x").as_deref(),
            Some("https://A.test/x")
        );
    }

    #[test]
    fn secure_context_rejects_userinfo_tricks() {
        assert!(is_secure_context("https://example.org/a"));
        assert!(is_secure_context("http://localhost:3000/x"));
        assert!(is_secure_context("http://127.0.0.1"));
        assert!(!is_secure_context("http://localhost:1@evil.com/"));
        assert!(!is_secure_context("http://localhost.evil.com/"));
        assert!(!is_secure_context("http://example.org/"));
    }
}

/// Livello WebView2 della protezione dal tracciamento (1 base, 2 bilanciata, 3 rigorosa).
fn tracking_level(name: &str) -> i32 {
    match name {
        "basic" => 1,
        "strict" => 3,
        _ => 2,
    }
}

/// Destinazione della casetta: l'URL di "All'avvio" se e' impostato, altrimenti Google.
fn home_target(startup: &str, startup_url: &str) -> String {
    let u = startup_url.trim();
    if startup == "url" && !u.is_empty() {
        ui::omnibox::resolve(u)
    } else {
        "https://www.google.com/".to_string()
    }
}

/// Codifica un valore da mettere in un parametro di un indirizzo.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Toglie `utente:password@` dall'indirizzo: la riga di comando di un processo e' visibile
/// agli altri programmi del PC.
fn strip_userinfo(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => url.to_string(),
    }
}

#[cfg(test)]
mod detach_tests {
    use super::home_target;

    #[test]
    fn credentials_never_reach_the_command_line() {
        use super::strip_userinfo as s;
        assert_eq!(s("https://u:p@host.test/a@b"), "https://host.test/a@b");
        assert_eq!(s("https://host.test/x?y=a@b"), "https://host.test/x?y=a@b");
        assert_eq!(s("chrust://newtab"), "chrust://newtab");
    }

    #[test]
    fn home_button_goes_to_startup_url_or_google() {
        assert_eq!(
            home_target("url", " https://lavoro.test/portale "),
            "https://lavoro.test/portale"
        );
        assert_eq!(home_target("url", "  "), "https://www.google.com/");
        assert_eq!(
            home_target("restore", "https://lavoro.test/"),
            "https://www.google.com/"
        );
    }

    #[test]
    fn image_search_url_is_encoded() {
        assert_eq!(
            super::percent_encode("https://a.test/x y.png?a=1&b=2"),
            "https%3A%2F%2Fa.test%2Fx%20y.png%3Fa%3D1%26b%3D2"
        );
    }
}
