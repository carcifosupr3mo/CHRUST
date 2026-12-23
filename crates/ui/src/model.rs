//! Browser model: tabs, layout, split view. Pure logic, no windowing.

use common::settings::{IdentityDef, WorkspaceDef};
use std::collections::{BTreeMap, HashMap, VecDeque};

pub type TabId = u64;
pub const NEWTAB_URL: &str = "chrust://newtab";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativePage {
    NewTab,
    History,
    Bookmarks,
    Downloads,
    Passwords,
    Google,
    Settings,
    /// Modalita' lettura (`crate::reader`): l'indirizzo dice quale testo.
    Reader,
    /// Pagine descritte dall'app come elenco di schede (`crate::sheet`).
    Tool(Tool),
}

/// Strumenti con una pagina propria.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Timeline,
    Memory,
    Rules,
    Sync,
    Extensions,
    Apps,
    Archive,
    Projects,
    Macros,
    Sites,
    Media,
    Health,
}

/// Copia completa di una pagina salvata: `chrust://copia/<uid>` (una WebView isolata).
pub const COPY_URL: &str = "chrust://copia/";
/// Testo di una pagina in modalita' lettura: `chrust://lettura/<uid>` (pagina nativa).
pub const READER_URL: &str = "chrust://lettura/";

/// (strumento, indirizzo, titolo, descrizione breve)
pub const TOOLS: [(Tool, &str, &str, &str); 12] = [
    (
        Tool::Timeline,
        "chrust://timeline",
        "Macchina del tempo",
        "Torna a com'era il browser: schede, gruppi, finestre",
    ),
    (
        Tool::Memory,
        "chrust://memory",
        "Memoria personale",
        "Ritrova una pagina ricordando di cosa parlava",
    ),
    (
        Tool::Rules,
        "chrust://rules",
        "Regole automatiche",
        "Quando succede qualcosa, Chrust agisce da solo",
    ),
    (
        Tool::Sync,
        "chrust://sync",
        "Sincronizzazione",
        "Gli stessi dati su piu' PC, cifrati, con Google Drive",
    ),
    (
        Tool::Extensions,
        "chrust://extensions",
        "Estensioni",
        "Aggiungi, spegni e rimuovi estensioni Chromium",
    ),
    (
        Tool::Apps,
        "chrust://apps",
        "Siti come app",
        "Un sito nel menu Start, con finestra e accessi suoi",
    ),
    (
        Tool::Archive,
        "chrust://archive",
        "Archivio",
        "Pagine salvate per intero, da leggere anche senza Internet",
    ),
    (
        Tool::Projects,
        "chrust://projects",
        "Progetti",
        "Schede, note e materiale di un lavoro, da aprire e chiudere insieme",
    ),
    (
        Tool::Macros,
        "chrust://macros",
        "Registratore di azioni",
        "Registra una sequenza ripetitiva su un sito e ripetila",
    ),
    (
        Tool::Sites,
        "chrust://sites",
        "Dati dei siti",
        "Quanto a lungo un sito puo' ricordarsi di te, tracker e permessi",
    ),
    (
        Tool::Media,
        "chrust://media",
        "Centro multimediale",
        "Audio e video di tutte le schede: pausa, volume e mini-player",
    ),
    (
        Tool::Health,
        "chrust://health",
        "Autodiagnosi",
        "Controlla e ripara i file di Chrust, rapporto da condividere",
    ),
];

impl Tool {
    fn entry(self) -> &'static (Tool, &'static str, &'static str, &'static str) {
        TOOLS.iter().find(|t| t.0 == self).unwrap_or(&TOOLS[0])
    }

    pub fn url(self) -> &'static str {
        self.entry().1
    }

    pub fn title(self) -> &'static str {
        self.entry().2
    }

    pub fn summary(self) -> &'static str {
        self.entry().3
    }

    pub fn page(self) -> NativePage {
        NativePage::Tool(self)
    }
}

impl NativePage {
    pub fn from_url(url: &str) -> Option<Self> {
        if let Some(t) = TOOLS.iter().find(|t| t.1 == url) {
            return Some(Self::Tool(t.0));
        }
        if url.starts_with(READER_URL) {
            return Some(Self::Reader);
        }
        match url {
            "" | "chrust://newtab" => Some(Self::NewTab),
            "chrust://history" => Some(Self::History),
            "chrust://bookmarks" => Some(Self::Bookmarks),
            "chrust://downloads" => Some(Self::Downloads),
            "chrust://passwords" => Some(Self::Passwords),
            "chrust://google" => Some(Self::Google),
            "chrust://settings" => Some(Self::Settings),
            _ => None,
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            Self::NewTab => "chrust://newtab",
            Self::History => "chrust://history",
            Self::Bookmarks => "chrust://bookmarks",
            Self::Downloads => "chrust://downloads",
            Self::Passwords => "chrust://passwords",
            Self::Google => "chrust://google",
            Self::Settings => "chrust://settings",
            Self::Reader => READER_URL,
            Self::Tool(t) => t.url(),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::NewTab => "Nuova scheda",
            Self::History => "Cronologia",
            Self::Bookmarks => "Segnalibri",
            Self::Downloads => "Download",
            Self::Passwords => "Password",
            Self::Google => "Account Google",
            Self::Settings => "Impostazioni",
            Self::Reader => "Lettura",
            Self::Tool(t) => t.title(),
        }
    }
}
const CLOSED_STACK: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabLayout {
    /// Sidebar sinistra nascosta: schede in orizzontale sotto la barra di navigazione.
    Horizontal,
    /// Sidebar sinistra con schede verticali raggruppate.
    #[default]
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiDensity {
    #[default]
    Compact,
    Normal,
    Comfortable,
}

/// Colori principali proposti nelle impostazioni (nome, RGB).
pub const ACCENTS: [(&str, [u8; 3]); 8] = [
    ("Blu", [0x25, 0x63, 0xEB]),
    ("Viola", [0x7C, 0x3A, 0xED]),
    ("Rosa", [0xDB, 0x27, 0x77]),
    ("Rosso", [0xDC, 0x26, 0x26]),
    ("Arancione", [0xEA, 0x58, 0x0C]),
    ("Verde", [0x16, 0xA3, 0x4A]),
    ("Verde acqua", [0x0D, 0x94, 0x88]),
    ("Grafite", [0x64, 0x74, 0x8B]),
];

/// "#RRGGBB" -> colore (None se vuoto o non valido).
pub fn parse_hex_color(s: &str) -> Option<egui::Color32> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(egui::Color32::from_rgb(
        (v >> 16) as u8,
        (v >> 8) as u8,
        v as u8,
    ))
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiConfig {
    pub density: UiDensity,
    pub corner_radius: u8,
    pub show_home_button: bool,
    pub show_ram_badge: bool,
    pub newtab_blank: bool,
    /// Colore principale scelto dall'utente (None = quello del tema).
    pub accent: Option<egui::Color32>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            density: UiDensity::Compact,
            corner_radius: 3,
            show_home_button: true,
            show_ram_badge: false,
            newtab_blank: false,
            accent: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDir {
    /// Side by side.
    Vertical,
    /// One above the other.
    Horizontal,
}

/// Vista divisa con un numero qualsiasi di riquadri; il primo mostra sempre la scheda attiva.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub dir: SplitDir,
    /// Schede dei riquadri dopo il primo, in ordine.
    pub others: Vec<TabId>,
    /// Frazione di spazio di ogni riquadro (uno per riquadro, somma 1).
    pub sizes: Vec<f32>,
    /// Riquadro con il focus (0 = il primo).
    pub focus: usize,
}

/// Frazione minima di un riquadro quando si trascina un divisore.
pub const MIN_PANE: f32 = 0.08;

impl Split {
    pub fn new(other: TabId) -> Self {
        Self {
            dir: SplitDir::Vertical,
            others: vec![other],
            sizes: vec![0.5, 0.5],
            focus: 0,
        }
    }

    pub fn panes(&self) -> usize {
        self.others.len() + 1
    }

    /// Tutti i riquadri della stessa misura.
    pub fn equalize(&mut self) {
        let n = self.panes();
        self.sizes = vec![1.0 / n as f32; n];
    }

    /// Primo riquadro grande (`main`), gli altri si dividono il resto.
    pub fn main_side(&mut self, main: f32) {
        let n = self.panes();
        let rest = (1.0 - main) / (n - 1).max(1) as f32;
        self.sizes = (0..n).map(|i| if i == 0 { main } else { rest }).collect();
    }

    /// Sposta `delta` (frazione) dal riquadro `i + 1` al riquadro `i` (divisore `i`).
    pub fn resize(&mut self, i: usize, delta: f32) {
        if i + 1 >= self.sizes.len() {
            return;
        }
        let pair = self.sizes[i] + self.sizes[i + 1];
        let a = (self.sizes[i] + delta).clamp(MIN_PANE, (pair - MIN_PANE).max(MIN_PANE));
        self.sizes[i] = a;
        self.sizes[i + 1] = pair - a;
    }

    /// Misure coerenti col numero di riquadri (dopo aggiunte o chiusure).
    fn fix_sizes(&mut self) {
        let n = self.panes();
        if self.sizes.len() != n {
            self.equalize();
        }
        let sum: f32 = self.sizes.iter().sum();
        if sum > 0.0 {
            for s in &mut self.sizes {
                *s /= sum;
            }
        }
        self.focus = self.focus.min(n - 1);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabState {
    #[default]
    Active,
    Frozen,
    Hibernated,
}

#[derive(Debug, Clone)]
pub struct TabModel {
    pub id: TabId,
    /// Identificatore stabile tra un avvio e l'altro (nome dell'anteprima su disco).
    pub uid: String,
    pub url: String,
    pub title: String,
    /// Titolo fisso scelto dall'utente (vuoto = titolo automatico della pagina).
    pub custom_title: String,
    pub loading: bool,
    pub pinned: bool,
    pub muted: bool,
    pub dirty: bool,
    /// Renderer crashed: the shell shows the "tab crashed" page instead of the WebView.
    pub crashed: bool,
    /// Audio currently playing (protects the tab from suspension).
    pub audio: bool,
    /// Camera / microphone / screen sharing active.
    pub media_capture: bool,
    /// Downloads started by this tab and not finished.
    pub downloads: u32,
    /// Last time the tab was on screen (ms, resource-manager clock).
    pub last_used_ms: u64,
    /// Scroll position saved at hibernation, restored after reload.
    pub scroll: (f64, f64),
    pub zoom: f64,
    pub state: TabState,
    /// Requests blocked by the ad blocker in the current page.
    pub blocked: u32,
    /// Ad blocker disabled for this tab's site.
    pub shield_off: bool,
    /// Identita' della scheda (vuota = quella del workspace).
    pub identity: String,
    /// Nome del gruppo nella sidebar (vuoto = gruppo predefinito).
    pub group: String,
    /// Cronologia di navigazione per questa scheda (include pagine chrust:// e URL web).
    pub nav_history: Vec<String>,
    /// Indice corrente in `nav_history`.
    pub nav_idx: usize,
    /// Vero mentre stiamo eseguendo Back/Forward sulla cronologia della scheda.
    pub nav_jumping: bool,
    /// Parte di `nav_history` che anche la WebView attuale conosce (indici compresi): fuori da
    /// qui indietro/avanti riaprono l'indirizzo salvato.
    in_view: Option<(usize, usize)>,
}

/// Pagine ricordate per ogni scheda.
const MAX_NAV: usize = 50;

impl TabModel {
    fn new(id: TabId, url: &str) -> Self {
        Self {
            id,
            uid: common::new_uid(),
            url: url.to_string(),
            title: String::new(),
            custom_title: String::new(),
            loading: false,
            pinned: false,
            muted: false,
            dirty: false,
            crashed: false,
            audio: false,
            media_capture: false,
            downloads: 0,
            last_used_ms: 0,
            scroll: (0.0, 0.0),
            zoom: 1.0,
            state: TabState::Active,
            blocked: 0,
            shield_off: false,
            identity: String::new(),
            group: String::new(),
            nav_history: vec![url.to_string()],
            nav_idx: 0,
            nav_jumping: false,
            in_view: None,
        }
    }

    pub fn can_back(&self) -> bool {
        self.nav_idx > 0
    }

    pub fn can_forward(&self) -> bool {
        self.nav_idx + 1 < self.nav_history.len()
    }

    pub fn push_nav(&mut self, url: &str) {
        if url.is_empty() || url.starts_with("about:blank") {
            return;
        }
        if self.nav_jumping {
            self.nav_jumping = false;
            self.landed_on(url);
            return;
        }
        if self.nav_history.get(self.nav_idx).map(String::as_str) == Some(url) {
            return;
        }
        self.nav_history.truncate(self.nav_idx + 1);
        self.nav_history.push(url.to_string());
        self.nav_idx = self.nav_history.len() - 1;
        if let Some((_, hi)) = &mut self.in_view {
            *hi = self.nav_idx;
        }
        let extra = self.nav_history.len().saturating_sub(MAX_NAV);
        if extra > 0 {
            self.nav_history.drain(..extra);
            self.nav_idx -= extra;
            self.in_view = self
                .in_view
                .map(|(lo, hi)| (lo.saturating_sub(extra), hi - extra));
        }
    }

    /// Dopo indietro/avanti la pagina arrivata puo' non essere quella attesa (rimandi, voci
    /// saltate dal motore): l'indice segue la pagina vera.
    fn landed_on(&mut self, url: &str) {
        if self.nav_history.get(self.nav_idx).map(String::as_str) == Some(url) {
            return;
        }
        let near = (0..self.nav_history.len())
            .filter(|&i| self.nav_history[i] == url)
            .min_by_key(|&i| i.abs_diff(self.nav_idx));
        match near {
            Some(i) => self.nav_idx = i,
            None => {
                if let Some(e) = self.nav_history.get_mut(self.nav_idx) {
                    *e = url.to_string();
                }
            }
        }
    }

    /// Cambio di indirizzo senza ricaricare la pagina (`pushState`, `replaceState`, ritorno).
    pub fn moved_in_page(&mut self, url: &str, kind: &str) {
        match kind {
            "push" => {
                self.nav_jumping = false;
                self.push_nav(url);
            }
            "replace" => {
                if let Some(e) = self.nav_history.get_mut(self.nav_idx) {
                    *e = url.to_string();
                }
            }
            "pop" if !self.nav_jumping => {
                let is = |i: Option<usize>| {
                    i.is_some_and(|i| self.nav_history.get(i).map(String::as_str) == Some(url))
                };
                if is(self.nav_idx.checked_sub(1)) {
                    self.nav_idx -= 1;
                } else if is(self.nav_idx.checked_add(1)) {
                    self.nav_idx += 1;
                } else {
                    self.push_nav(url);
                }
            }
            "pop" => self.push_nav(url),
            _ => {}
        }
    }

    /// La WebView e' appena nata: conosce solo la pagina attuale.
    pub fn view_created(&mut self) {
        self.in_view = Some((self.nav_idx, self.nav_idx));
    }

    /// La pagina alla posizione attuale e' stata riaperta dal suo indirizzo.
    pub fn view_jumped(&mut self) {
        if self.in_view.is_some() {
            self.view_created();
        }
    }

    /// La voce `idx` si raggiunge con indietro/avanti della WebView.
    pub fn in_view(&self, idx: usize) -> bool {
        self.in_view
            .is_some_and(|(lo, hi)| (lo..=hi).contains(&idx))
    }

    /// Cronologia salvata con la sessione: accettata solo se contiene la pagina attuale.
    pub fn restore_nav(&mut self, list: Vec<String>, idx: usize) {
        let ok = list.len() <= MAX_NAV
            && list.get(idx).is_some_and(|u| *u == self.url)
            && list.iter().all(|u| !u.is_empty() && u.len() <= 8192);
        if ok {
            self.nav_history = list;
            self.nav_idx = idx;
            self.in_view = None;
        }
    }

    pub fn step_back(&mut self) -> Option<String> {
        if self.nav_idx == 0 {
            return None;
        }
        self.nav_idx -= 1;
        self.nav_history.get(self.nav_idx).cloned()
    }

    pub fn step_forward(&mut self) -> Option<String> {
        if self.nav_idx + 1 >= self.nav_history.len() {
            return None;
        }
        self.nav_idx += 1;
        self.nav_history.get(self.nav_idx).cloned()
    }

    pub fn native_page(&self) -> Option<NativePage> {
        NativePage::from_url(&self.url)
    }

    /// Scheda di un'identita' temporanea: niente cronologia, sessione, immagini o password.
    pub fn is_temporary(&self) -> bool {
        common::settings::IdentityDef::is_temp_id(&self.identity)
    }

    /// Pagina disegnata da egui: nessuna WebView.
    pub fn is_native(&self) -> bool {
        self.native_page().is_some()
    }

    pub fn display_title(&self) -> String {
        if !self.custom_title.is_empty() {
            self.custom_title.clone()
        } else if let Some(p) = self
            .native_page()
            .filter(|p| *p != NativePage::Reader || self.title.is_empty())
        {
            p.title().into()
        } else if self.title.is_empty() {
            // mai le credenziali dell'indirizzo, mai un indirizzo smisurato
            crate::safe_text::elide_end(&crate::safe_text::display_url(&self.url), 200)
        } else {
            self.title.clone()
        }
    }
}

#[derive(Debug, Clone)]
pub struct ClosedTab {
    pub tab: TabModel,
    pub index: usize,
}

/// Tabs of a workspace that is not on screen: they have no WebView (0 MB).
#[derive(Debug, Default)]
pub struct ParkedWs {
    pub tabs: Vec<TabModel>,
    pub active: TabId,
}

/// Scheda di un gruppo salvato.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SavedTab {
    pub url: String,
    pub title: String,
    pub custom_title: String,
    pub identity: String,
    pub pinned: bool,
}

#[derive(Debug, Default)]
pub struct Model {
    pub workspaces: Vec<WorkspaceDef>,
    pub active_ws: String,
    /// Identita' salvate, seguite da quelle temporanee ancora aperte.
    pub identities: Vec<IdentityDef>,
    pub parked: HashMap<String, ParkedWs>,
    pub tabs: Vec<TabModel>,
    pub active: TabId,
    pub closed: VecDeque<ClosedTab>,
    /// Schede chiuse che non si possono piu' riaprire: la loro immagine su disco va cancellata.
    pub forgotten: Vec<String>,
    pub layout: TabLayout,
    pub theme: ThemeMode,
    /// Palette loaded from `theme.toml` (overrides `theme` when set).
    pub custom_theme: Option<crate::theme::Palette>,
    /// Palette ricavata dalla foto di sfondo della Home (se l'opzione e' attiva).
    pub wallpaper_theme: Option<crate::theme::Palette>,
    /// Accento di Windows (RGB), se leggibile.
    pub system_accent: Option<[u8; 3]>,
    pub split: Option<Split>,
    pub bookmarks_bar: bool,
    pub sidebar_open: bool,
    pub ui_cfg: UiConfig,
    /// Colore scelto per un gruppo (indice in `GROUP_COLORS`); senza scelta deriva dal nome.
    pub group_colors: HashMap<String, u8>,
    /// Gruppi con nome e i loro siti, per (workspace, nome): restano anche a schede chiuse.
    pub saved_groups: BTreeMap<(String, String), Vec<SavedTab>>,
    next_id: TabId,
}

/// Colori dei gruppi di schede (come Chrome).
pub const GROUP_COLORS: [(&str, [u8; 3]); 9] = [
    ("Grigio", [0x5F, 0x63, 0x68]),
    ("Blu", [0x1A, 0x73, 0xE8]),
    ("Rosso", [0xD9, 0x30, 0x25]),
    ("Giallo", [0xF9, 0xAB, 0x00]),
    ("Verde", [0x1E, 0x8E, 0x3E]),
    ("Rosa", [0xD0, 0x18, 0x84]),
    ("Viola", [0x93, 0x34, 0xE6]),
    ("Ciano", [0x00, 0x7B, 0x83]),
    ("Arancione", [0xFA, 0x90, 0x3E]),
];

impl Model {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            bookmarks_bar: false,
            ..Default::default()
        }
    }

    pub fn identity(&self, id: &str) -> Option<&IdentityDef> {
        self.identities
            .iter()
            .find(|i| !id.is_empty() && i.id == id)
    }

    /// Schede di un workspace, in uso o no.
    pub fn tabs_in(&self, ws: &str) -> &[TabModel] {
        if ws == self.active_ws {
            &self.tabs
        } else {
            self.parked.get(ws).map_or(&[], |p| &p.tabs)
        }
    }

    /// Come `tabs_in`, da modificare; un workspace ancora senza schede ne riceve l'elenco.
    pub fn tabs_in_mut(&mut self, ws: &str) -> &mut Vec<TabModel> {
        if ws == self.active_ws {
            &mut self.tabs
        } else {
            &mut self.parked.entry(ws.to_string()).or_default().tabs
        }
    }

    /// Workspace e id della scheda con questo uid.
    pub fn find_uid(&self, uid: &str) -> Option<(String, TabId)> {
        if let Some(t) = self.tabs.iter().find(|t| t.uid == uid) {
            return Some((self.active_ws.clone(), t.id));
        }
        self.parked
            .iter()
            .find_map(|(w, p)| Some((w.clone(), p.tabs.iter().find(|t| t.uid == uid)?.id)))
    }

    /// Scheda aperta in un'altra finestra: entra ferma (0 MB) dopo quella con uid `after`,
    /// senza cambiare la scheda in uso.
    pub fn insert_shared(&mut self, ws: &str, url: &str, after: Option<&str>) -> &mut TabModel {
        let id = self.next_id;
        self.next_id += 1;
        let mut t = TabModel::new(id, url);
        if !t.is_native() {
            t.state = TabState::Hibernated;
        }
        let list = self.tabs_in_mut(ws);
        let at = match after {
            None => 0,
            Some(u) => list
                .iter()
                .position(|t| t.uid == u)
                .map_or(list.len(), |i| i + 1),
        };
        list.insert(at, t);
        if ws != self.active_ws
            && let Some(p) = self.parked.get_mut(ws)
            && p.tabs.len() == 1
        {
            p.active = id;
        }
        &mut self.tabs_in_mut(ws)[at]
    }

    /// Nome per un gruppo nuovo, diverso da quelli aperti e da quelli salvati.
    pub fn new_group_name(&self) -> String {
        let taken = |n: &str| {
            self.tabs.iter().any(|t| t.group == n) || self.saved_groups.keys().any(|(_, g)| g == n)
        };
        (1..)
            .map(|i| format!("Gruppo {i}"))
            .find(|n| !taken(n))
            .unwrap_or_default()
    }

    /// Gruppi salvati del workspace in uso che ora non hanno schede aperte.
    pub fn closed_groups(&self) -> Vec<String> {
        self.saved_groups
            .iter()
            .filter(|((w, g), tabs)| {
                *w == self.active_ws && !tabs.is_empty() && !self.tabs.iter().any(|t| t.group == *g)
            })
            .map(|((_, g), _)| g.clone())
            .collect()
    }

    /// Tutte le schede, anche quelle dei workspace non attivi.
    pub fn all_tabs(&self) -> impl Iterator<Item = &TabModel> {
        self.tabs
            .iter()
            .chain(self.parked.values().flat_map(|p| p.tabs.iter()))
    }

    pub fn active_workspace(&self) -> Option<&WorkspaceDef> {
        self.workspaces.iter().find(|w| w.id == self.active_ws)
    }

    /// Switches workspace: the current tabs are parked, the target's are restored (an empty
    /// workspace gets a new-tab page). Returns the ids whose WebViews must be closed.
    pub fn switch_workspace(&mut self, id: &str) -> Vec<TabId> {
        if id == self.active_ws || !self.workspaces.iter().any(|w| w.id == id) {
            return Vec::new();
        }
        let old_ids: Vec<TabId> = self.tabs.iter().map(|t| t.id).collect();
        let mut tabs = std::mem::take(&mut self.tabs);
        for t in &mut tabs {
            if !t.is_native() {
                t.state = TabState::Hibernated;
            }
        }
        let leaving = std::mem::replace(&mut self.active_ws, id.to_string());
        self.parked.insert(
            leaving,
            ParkedWs {
                tabs,
                active: self.active,
            },
        );
        self.split = None;
        match self.parked.remove(id) {
            Some(p) if !p.tabs.is_empty() => {
                self.tabs = p.tabs;
                self.active = if self.tabs.iter().any(|t| t.id == p.active) {
                    p.active
                } else {
                    self.tabs[0].id
                };
            }
            _ => {
                self.open(NEWTAB_URL, false);
            }
        }
        old_ids
    }

    /// Adds a workspace (id made unique) and returns its id.
    /// Creates a tab directly inside a parked (not shown) workspace; used by session restore.
    pub fn open_parked(&mut self, ws: &str, url: &str) -> &mut TabModel {
        let id = self.next_id;
        self.next_id += 1;
        let p = self.parked.entry(ws.to_string()).or_default();
        p.tabs.push(TabModel::new(id, url));
        let last = p.tabs.len() - 1;
        if last == 0 {
            p.active = id;
        }
        &mut p.tabs[last]
    }

    pub fn add_workspace(&mut self, name: &str, color: [u8; 3]) -> String {
        let base = common::settings::slug(name);
        let mut id = base.clone();
        let mut n = 2;
        while self.workspaces.iter().any(|w| w.id == id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let icon = name.chars().next().map(|c| c.to_uppercase().to_string());
        self.workspaces.push(WorkspaceDef {
            id: id.clone(),
            name: name.to_string(),
            color,
            icon: icon.unwrap_or_else(|| "W".into()),
            prefs: Default::default(),
        });
        id
    }

    /// Rinomina un workspace. Nome vuoto = ignorato.
    pub fn rename_workspace(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        match self.workspaces.iter_mut().find(|w| w.id == id) {
            Some(w) if !name.is_empty() => {
                w.name = name.chars().take(40).collect();
                true
            }
            _ => false,
        }
    }

    /// Imposta icona (`WorkspaceDef::ICONS`) e colore di un workspace.
    pub fn style_workspace(&mut self, id: &str, icon: &str, color: [u8; 3]) -> bool {
        let valid = WorkspaceDef::ICONS.iter().any(|(n, _)| *n == icon);
        match self.workspaces.iter_mut().find(|w| w.id == id) {
            Some(w) => {
                if valid {
                    w.icon = icon.to_string();
                }
                w.color = color;
                true
            }
            None => false,
        }
    }

    /// Sposta un workspace: `delta` -1 (su), 1 (giu); `to_top` lo fissa in cima.
    pub fn move_workspace(&mut self, id: &str, delta: i32, to_top: bool) -> bool {
        let Some(i) = self.workspaces.iter().position(|w| w.id == id) else {
            return false;
        };
        let j = if to_top {
            0
        } else {
            (i as i32 + delta).clamp(0, self.workspaces.len() as i32 - 1) as usize
        };
        if i == j {
            return false;
        }
        let w = self.workspaces.remove(i);
        self.workspaces.insert(j, w);
        true
    }

    /// Titolo personalizzato di una scheda (vuoto = automatico), anche nei workspace parcheggiati.
    pub fn set_custom_title(&mut self, tab: TabId, title: &str) -> bool {
        let title: String = title.trim().chars().take(80).collect();
        let found = self
            .tabs
            .iter_mut()
            .chain(self.parked.values_mut().flat_map(|p| p.tabs.iter_mut()))
            .find(|t| t.id == tab);
        match found {
            Some(t) => {
                t.custom_title = title;
                true
            }
            None => false,
        }
    }

    pub fn tab(&self, id: TabId) -> Option<&TabModel> {
        self.tabs.iter().find(|t| t.id == id)
    }
    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut TabModel> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    pub fn active_tab(&self) -> Option<&TabModel> {
        self.tab(self.active)
    }
    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Opens a tab and activates it unless `background`. Pinned tabs stay grouped first.
    pub fn open(&mut self, url: &str, background: bool) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(TabModel::new(id, url));
        if !background || self.tabs.len() == 1 {
            self.active = id;
        }
        id
    }

    pub fn open_with_id(&mut self, id: TabId, url: &str) {
        self.next_id = self.next_id.max(id + 1);
        self.tabs.push(TabModel::new(id, url));
    }

    /// Closes a tab; remembers it for "reopen". Returns the new active tab, if any.
    pub fn close(&mut self, id: TabId) -> Option<TabId> {
        let idx = self.index_of(id)?;
        let t = self.tabs.remove(idx);
        if !t.is_native() && !t.is_temporary() {
            self.closed.push_back(ClosedTab { tab: t, index: idx });
            while self.closed.len() > CLOSED_STACK {
                if let Some(old) = self.closed.pop_front() {
                    self.forgotten.push(old.tab.uid);
                }
            }
        }
        if let Some(pos) = self
            .split
            .as_ref()
            .and_then(|s| s.others.iter().position(|&o| o == id))
        {
            self.close_pane(pos + 1);
        } else if self.active == id && self.split.is_some() {
            self.close_pane(0);
        }
        if self.tabs.len() < 2 {
            self.split = None;
        }
        if self.active == id {
            let next = self
                .tabs
                .get(idx)
                .or_else(|| self.tabs.last())
                .map(|t| t.id);
            self.active = next.unwrap_or(0);
        }
        self.normalize_split();
        Some(self.active)
    }

    pub fn reopen_closed(&mut self) -> Option<TabId> {
        // riaperta intanto da un'altra finestra o da un'istantanea: non ce ne sono due uguali
        while let Some(c) = self.closed.back()
            && self.find_uid(&c.tab.uid).is_some()
        {
            self.closed.pop_back();
        }
        let c = self.closed.pop_back()?;
        let id = self.open(&c.tab.url, false);
        if let Some(t) = self.tab_mut(id) {
            // stessa scheda di prima: titolo, gruppo, scorrimento, indietro/avanti
            *t = TabModel {
                id,
                loading: false,
                crashed: false,
                audio: false,
                media_capture: false,
                dirty: false,
                downloads: 0,
                state: TabState::Hibernated,
                nav_jumping: false,
                in_view: None,
                ..c.tab
            };
        }
        let from = self.tabs.len() - 1;
        let to = c.index.min(from);
        self.move_tab(from, to);
        Some(id)
    }

    pub fn duplicate(&mut self, id: TabId) -> Option<TabId> {
        let (url, title, zoom, identity) = {
            let t = self.tab(id)?;
            (t.url.clone(), t.title.clone(), t.zoom, t.identity.clone())
        };
        let new = self.open(&url, false);
        if let Some(t) = self.tab_mut(new) {
            t.title = title;
            t.zoom = zoom;
            t.identity = identity;
        }
        Some(new)
    }

    pub fn toggle_pin(&mut self, id: TabId) {
        let Some(idx) = self.index_of(id) else { return };
        let pinned = !self.tabs[idx].pinned;
        self.tabs[idx].pinned = pinned;
        let t = self.tabs.remove(idx);
        let pins = self.tabs.iter().filter(|t| t.pinned).count();
        // Pinned tabs go to the end of the pinned group; unpinned ones right after it.
        self.tabs.insert(pins, t);
    }

    pub fn toggle_mute(&mut self, id: TabId) {
        if let Some(t) = self.tab_mut(id) {
            t.muted = !t.muted;
        }
    }

    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || from == to {
            return;
        }
        let t = self.tabs.remove(from);
        let to = to.min(self.tabs.len());
        self.tabs.insert(to, t);
    }

    /// Closes every unpinned tab except `keep`.
    pub fn close_others(&mut self, keep: TabId) -> Vec<TabId> {
        let ids: Vec<_> = self
            .tabs
            .iter()
            .filter(|t| t.id != keep && !t.pinned)
            .map(|t| t.id)
            .collect();
        for id in &ids {
            self.close(*id);
        }
        self.active = keep;
        ids
    }

    pub fn close_right(&mut self, of: TabId) -> Vec<TabId> {
        let Some(idx) = self.index_of(of) else {
            return vec![];
        };
        let ids: Vec<_> = self.tabs[idx + 1..]
            .iter()
            .filter(|t| !t.pinned)
            .map(|t| t.id)
            .collect();
        for id in &ids {
            self.close(*id);
        }
        ids
    }

    fn step(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        if n == 0 {
            return;
        }
        let cur = self.index_of(self.active).unwrap_or(0) as isize;
        self.active = self.tabs[(cur + delta).rem_euclid(n) as usize].id;
    }
    pub fn next(&mut self) {
        self.step(1);
    }
    pub fn prev(&mut self) {
        self.step(-1);
    }
    /// `n` is 1-based; 9 selects the last tab (browser convention).
    pub fn select_nth(&mut self, n: usize) {
        if self.tabs.is_empty() {
            return;
        }
        let idx = if n >= 9 {
            self.tabs.len() - 1
        } else {
            (n - 1).min(self.tabs.len() - 1)
        };
        self.active = self.tabs[idx].id;
    }

    pub fn toggle_layout(&mut self) {
        self.layout = match self.layout {
            TabLayout::Horizontal => TabLayout::Vertical,
            TabLayout::Vertical => TabLayout::Horizontal,
        };
    }

    /// Enables Split View pairing the active tab with the next one (or a new tab).
    pub fn toggle_split(&mut self) -> Option<TabId> {
        if self.split.is_some() {
            self.split = None;
            return None;
        }
        let other = self
            .tabs
            .iter()
            .find(|t| t.id != self.active)
            .map(|t| t.id)
            .unwrap_or_else(|| self.open(NEWTAB_URL, true));
        self.split = Some(Split::new(other));
        Some(other)
    }

    /// Aggiunge un riquadro con una nuova scheda (crea la vista divisa se serve).
    pub fn add_split_pane(&mut self) -> TabId {
        if self.split.is_none() {
            let id = self.open(NEWTAB_URL, true);
            self.split = Some(Split::new(id));
            return id;
        }
        let id = self.open(NEWTAB_URL, true);
        self.open_in_split(id);
        id
    }

    /// Mostra `id` in un nuovo riquadro (o porta il focus al riquadro che gia' la mostra).
    pub fn open_in_split(&mut self, id: TabId) {
        if id == self.active || self.tab(id).is_none() {
            return;
        }
        match self.split.as_mut() {
            Some(s) => {
                if let Some(pos) = s.others.iter().position(|&o| o == id) {
                    s.focus = pos + 1;
                    return;
                }
                s.others.push(id);
                s.equalize();
                s.focus = s.panes() - 1;
            }
            None => self.split = Some(Split::new(id)),
        }
    }

    /// Chiude il riquadro `pane` senza chiudere la sua scheda.
    pub fn close_pane(&mut self, pane: usize) {
        let Some(s) = self.split.as_mut() else {
            return;
        };
        if pane == 0 {
            self.active = s.others.remove(0);
        } else if pane <= s.others.len() {
            s.others.remove(pane - 1);
        } else {
            return;
        }
        if s.sizes.len() > pane {
            s.sizes.remove(pane);
        }
        if s.others.is_empty() {
            self.split = None;
        } else {
            s.fix_sizes();
        }
    }

    /// Scheda del riquadro con il focus.
    pub fn focused_tab(&self) -> TabId {
        match &self.split {
            Some(s) if s.focus > 0 => s.others.get(s.focus - 1).copied().unwrap_or(self.active),
            _ => self.active,
        }
    }

    /// Attiva una scheda: se e' gia' in un riquadro, porta li' il focus.
    pub fn activate(&mut self, id: TabId) {
        if self.tab(id).is_none() {
            return;
        }
        if let Some(s) = self.split.as_mut()
            && let Some(pos) = s.others.iter().position(|&o| o == id)
        {
            s.focus = pos + 1;
            return;
        }
        if let Some(s) = self.split.as_mut() {
            s.focus = 0;
        }
        self.active = id;
    }

    /// Tiene coerente la vista divisa: niente schede doppie o chiuse nei riquadri.
    pub fn normalize_split(&mut self) {
        let active = self.active;
        let ids: Vec<TabId> = self.tabs.iter().map(|t| t.id).collect();
        let Some(s) = self.split.as_mut() else {
            return;
        };
        let before = s.others.len();
        let mut seen = vec![active];
        s.others.retain(|o| {
            let keep = ids.contains(o) && !seen.contains(o);
            seen.push(*o);
            keep
        });
        if s.others.is_empty() {
            self.split = None;
        } else if s.others.len() != before {
            s.equalize();
            s.fix_sizes();
        }
    }

    /// Gruppi nell'ordine della prima scheda che li usa; `""` e' il gruppo predefinito.
    pub fn group_names(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for t in &self.tabs {
            if !v.contains(&t.group) {
                v.push(t.group.clone());
            }
        }
        v
    }

    /// Sposta la scheda in un gruppo, accanto alle altre schede dello stesso gruppo.
    pub fn set_group(&mut self, id: TabId, group: &str) {
        let Some(from) = self.index_of(id) else {
            return;
        };
        let mut t = self.tabs.remove(from);
        t.group = group.trim().to_string();
        let to = self
            .tabs
            .iter()
            .rposition(|o| o.group == t.group)
            .map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(to, t);
    }

    pub fn rename_group(&mut self, from: &str, to: &str) {
        let to = to.trim();
        for t in self.tabs.iter_mut().filter(|t| t.group == from) {
            t.group = to.to_string();
        }
        // il gruppo salvato segue il nome; senza nome non e' piu' un gruppo
        if from != to
            && let Some(tabs) = self
                .saved_groups
                .remove(&(self.active_ws.clone(), from.to_string()))
            && !to.is_empty()
        {
            self.saved_groups
                .entry((self.active_ws.clone(), to.to_string()))
                .or_insert(tabs);
        }
        if let Some(col) = self.group_colors.remove(from)
            && !to.is_empty()
        {
            self.group_colors.insert(to.to_string(), col);
        }
    }

    /// Indice del colore del gruppo: quello scelto, altrimenti uno stabile ricavato dal nome
    /// (mai il grigio, riservato a chi lo sceglie).
    pub fn group_color_index(&self, group: &str) -> usize {
        if let Some(&i) = self.group_colors.get(group) {
            return usize::from(i) % GROUP_COLORS.len();
        }
        let h = group.bytes().fold(2166136261u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16777619)
        });
        1 + (h as usize % (GROUP_COLORS.len() - 1))
    }

    pub fn group_color(&self, group: &str) -> [u8; 3] {
        GROUP_COLORS[self.group_color_index(group)].1
    }

    /// Scambia il riquadro con il focus con il primo (dal primo: col secondo).
    pub fn swap_split(&mut self) {
        if let Some(s) = self.split.as_mut() {
            let j = s.focus.saturating_sub(1).min(s.others.len() - 1);
            std::mem::swap(&mut self.active, &mut s.others[j]);
            s.focus = 0;
        }
    }

    /// Tabs that are on screen right now (never eligible for hibernation).
    pub fn visible_tabs(&self) -> Vec<TabId> {
        let mut v = vec![self.active];
        if let Some(s) = &self.split {
            v.extend(s.others.iter().copied());
        }
        v
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    fn tab(url: &str) -> TabModel {
        TabModel::new(1, url)
    }

    #[test]
    fn in_page_moves_follow_the_real_position() {
        let mut t = tab("https://v.example/");
        t.view_created();
        t.moved_in_page("https://v.example/a", "push");
        t.moved_in_page("https://v.example/b", "push");
        t.moved_in_page("https://v.example/b2", "replace");
        assert_eq!(t.nav_history.len(), 3);
        assert_eq!(t.nav_history[2], "https://v.example/b2");
        // indietro dal pulsante del mouse o dalla pagina: nessuna voce nuova
        t.moved_in_page("https://v.example/a", "pop");
        assert_eq!((t.nav_idx, t.can_forward()), (1, true));
        t.moved_in_page("https://v.example/b2", "pop");
        assert_eq!(t.nav_idx, 2);
        // un'ancora nuova e' una pagina in piu'
        t.moved_in_page("https://v.example/b2#c", "pop");
        assert_eq!((t.nav_idx, t.nav_history.len()), (3, 4));
        assert!(t.in_view(0) && t.in_view(3));
    }

    #[test]
    fn after_waking_only_the_current_page_is_in_the_view() {
        let mut t = tab("https://a.example/");
        t.push_nav("https://b.example/");
        t.push_nav("https://c.example/");
        t.view_created();
        assert!(t.in_view(2) && !t.in_view(1));
        // indietro: si riapre l'indirizzo, e la WebView riparte da li'
        assert_eq!(t.step_back().as_deref(), Some("https://b.example/"));
        t.view_jumped();
        assert!(t.in_view(1) && !t.in_view(2) && !t.in_view(0));
        t.push_nav("https://d.example/");
        assert_eq!(t.nav_history.len(), 3);
        assert!(t.in_view(1) && t.in_view(2));
    }

    #[test]
    fn redirects_on_back_do_not_shift_the_index() {
        let mut t = tab("https://a.example/");
        t.push_nav("https://b.example/");
        t.push_nav("https://c.example/");
        t.step_back();
        t.nav_jumping = true;
        t.push_nav("https://b.example/nuovo");
        assert_eq!(t.nav_idx, 1);
        assert_eq!(t.nav_history[1], "https://b.example/nuovo");
        t.step_back();
        t.nav_jumping = true;
        // il motore ha saltato una voce
        t.push_nav("https://c.example/");
        assert_eq!(t.nav_idx, 2);
    }

    #[test]
    fn saved_history_is_bounded_and_checked() {
        let mut t = tab("https://p.example/0");
        t.view_created();
        for i in 1..80 {
            t.push_nav(&format!("https://p.example/{i}"));
        }
        assert_eq!(t.nav_history.len(), MAX_NAV);
        assert_eq!(t.nav_history[t.nav_idx], "https://p.example/79");
        assert!(t.in_view(0) && t.in_view(t.nav_idx));
        let mut r = tab("https://p.example/79");
        r.restore_nav(t.nav_history.clone(), t.nav_idx);
        assert!(r.can_back() && !r.in_view(r.nav_idx));
        // indice sbagliato o pagina diversa: si tiene solo la pagina attuale
        let mut r = tab("https://p.example/79");
        r.restore_nav(t.nav_history.clone(), 3);
        r.restore_nav(t.nav_history, 900);
        assert!(!r.can_back());
    }

    #[test]
    fn reopened_tab_keeps_group_history_and_scroll() {
        let mut m = Model::new();
        m.open(NEWTAB_URL, false);
        let id = m.open("https://a.example/", false);
        let uid = {
            let t = m.tab_mut(id).unwrap();
            t.push_nav("https://a.example/2");
            t.url = "https://a.example/2".into();
            t.group = "Lavoro".into();
            t.scroll = (0.0, 700.0);
            t.audio = true;
            t.uid.clone()
        };
        m.close(id);
        let back = m.reopen_closed().unwrap();
        let t = m.tab(back).unwrap();
        assert_eq!((t.group.as_str(), t.scroll.1), ("Lavoro", 700.0));
        assert!(t.can_back() && !t.audio && t.uid == uid);
        // oltre le 25 riapribili, l'immagine della scheda va cancellata
        for i in 0..CLOSED_STACK + 1 {
            let id = m.open(&format!("https://x.example/{i}"), false);
            m.close(id);
        }
        assert_eq!(m.forgotten.len(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_customization() {
        let mut m = Model::new();
        m.workspaces = vec![WorkspaceDef::personal()];
        m.active_ws = "personale".into();
        let b = m.add_workspace("Lavoro", [1, 2, 3]);
        let c = m.add_workspace("Svago", [4, 5, 6]);
        assert!(m.rename_workspace(&b, "  Ufficio "));
        assert_eq!(m.workspaces[1].name, "Ufficio");
        assert!(!m.rename_workspace(&b, "   "));
        assert!(m.style_workspace(&b, "bolt", [9, 9, 9]));
        assert_eq!(m.workspaces[1].icon, "bolt");
        assert_eq!(m.workspaces[1].color, [9, 9, 9]);
        assert!(m.style_workspace(&b, "inesistente", [8, 8, 8]));
        assert_eq!(m.workspaces[1].icon, "bolt");
        assert!(m.move_workspace(&c, -1, false));
        assert_eq!(m.workspaces[1].id, c);
        assert!(m.move_workspace(&b, 0, true));
        assert_eq!(m.workspaces[0].id, b);
        assert!(!m.move_workspace(&b, -1, false));
    }

    #[test]
    fn custom_tab_title() {
        let mut m = Model::new();
        m.workspaces = vec![WorkspaceDef::personal()];
        m.active_ws = "personale".into();
        let id = m.open("https://example.com", false);
        m.tab_mut(id).unwrap().title = "Esempio".into();
        assert_eq!(m.tab(id).unwrap().display_title(), "Esempio");
        assert!(m.set_custom_title(id, "  Mio titolo "));
        assert_eq!(m.tab(id).unwrap().display_title(), "Mio titolo");
        assert!(m.set_custom_title(id, ""));
        assert_eq!(m.tab(id).unwrap().display_title(), "Esempio");
    }

    fn model3() -> (Model, TabId, TabId, TabId) {
        let mut m = Model::new();
        let a = m.open("https://a.test/", false);
        let b = m.open("https://b.test/", false);
        let c = m.open("https://c.test/", false);
        (m, a, b, c)
    }

    #[test]
    fn group_colors_are_stable_and_follow_renames() {
        let mut m = Model::new();
        let a = m.group_color_index("Lavoro");
        assert_eq!(a, m.group_color_index("Lavoro"));
        assert_ne!(a, 0);
        let id = m.open("https://a.test/", false);
        m.set_group(id, "Lavoro");
        m.group_colors.insert("Lavoro".into(), 2);
        m.rename_group("Lavoro", "Scuola");
        assert_eq!(m.group_color_index("Scuola"), 2);
        assert!(!m.group_colors.contains_key("Lavoro"));
    }

    #[test]
    fn workspaces_park_and_restore_tabs() {
        let (mut m, a, _, _) = model3();
        m.workspaces = vec![WorkspaceDef::personal()];
        m.active_ws = "personale".into();
        let w = m.add_workspace("Lavoro", [1, 2, 3]);
        assert_eq!(w, "lavoro");
        assert_eq!(m.add_workspace("Lavoro", [1, 2, 3]), "lavoro-2");
        let closed = m.switch_workspace("lavoro");
        assert_eq!(closed.len(), 3);
        assert_eq!(m.tabs.len(), 1);
        assert!(m.tabs[0].is_native());
        m.open("https://w.test/", false);
        let closed = m.switch_workspace("personale");
        assert_eq!(closed.len(), 2);
        assert_eq!(m.tabs.len(), 3);
        assert_eq!(m.tab(a).map(|t| t.state), Some(TabState::Hibernated));
        assert!(m.switch_workspace("inesistente").is_empty());
        assert_eq!(m.active_ws, "personale");
    }

    #[test]
    fn open_activates_and_background_does_not() {
        let (mut m, _, _, c) = model3();
        assert_eq!(m.active, c);
        let d = m.open("https://d.test/", true);
        assert_eq!(m.active, c);
        assert_ne!(d, c);
    }

    #[test]
    fn close_picks_neighbor_and_reopen_restores_position() {
        let (mut m, a, b, c) = model3();
        m.active = b;
        m.close(b);
        assert_eq!(m.active, c);
        let r = m.reopen_closed().unwrap();
        assert_eq!(m.tabs[1].id, r);
        assert_eq!(m.tabs[1].url, "https://b.test/");
        assert_eq!(m.tabs[0].id, a);
    }

    #[test]
    fn closed_stack_is_bounded_and_newtab_not_remembered() {
        let mut m = Model::new();
        for i in 0..40 {
            let id = m.open(&format!("https://x{i}.test/"), false);
            m.close(id);
        }
        assert_eq!(m.closed.len(), 25);
        let n = m.open(NEWTAB_URL, false);
        m.close(n);
        assert_eq!(m.closed.len(), 25);
    }

    #[test]
    fn pin_groups_tabs_first_and_close_others_spares_pinned() {
        let (mut m, a, b, c) = model3();
        m.toggle_pin(c);
        assert_eq!(m.tabs[0].id, c);
        let closed = m.close_others(b);
        assert_eq!(closed, vec![a]);
        assert!(m.tab(c).is_some());
    }

    #[test]
    fn close_right() {
        let (mut m, a, b, c) = model3();
        let gone = m.close_right(a);
        assert_eq!(gone, vec![b, c]);
        assert_eq!(m.tabs.len(), 1);
    }

    #[test]
    fn navigation_wraps_and_nth() {
        let (mut m, a, _, c) = model3();
        m.next();
        assert_eq!(m.active, a);
        m.prev();
        assert_eq!(m.active, c);
        m.select_nth(1);
        assert_eq!(m.active, a);
        m.select_nth(9);
        assert_eq!(m.active, c);
    }

    #[test]
    fn split_view_visible_and_cleanup() {
        let (mut m, a, b, _) = model3();
        m.active = a;
        let other = m.toggle_split().unwrap();
        assert_eq!(other, b);
        assert_eq!(m.visible_tabs(), vec![a, b]);
        m.swap_split();
        assert_eq!(m.active, b);
        m.close(a);
        assert!(m.split.is_none());
    }

    #[test]
    fn split_view_takes_any_number_of_panes() {
        let (mut m, a, b, c) = model3();
        m.active = a;
        m.open_in_split(b);
        m.open_in_split(c);
        let d = m.add_split_pane();
        assert_eq!(m.visible_tabs(), vec![a, b, c, d]);
        let s = m.split.clone().unwrap();
        assert_eq!(s.sizes.len(), 4);
        assert!((s.sizes.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert_eq!(m.focused_tab(), d);
        // trascinare un divisore non rende un riquadro piu' piccolo del minimo
        let sp = m.split.as_mut().unwrap();
        sp.resize(0, 5.0);
        assert!(sp.sizes[1] >= MIN_PANE - 1e-4);
        assert!((sp.sizes.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        // attivare una scheda gia' visibile sposta solo il focus
        m.activate(b);
        assert_eq!(m.active, a);
        assert_eq!(m.focused_tab(), b);
        // chiudere riquadri e schede
        m.close_pane(2);
        assert_eq!(m.visible_tabs(), vec![a, b, d]);
        m.close(d);
        assert_eq!(m.visible_tabs(), vec![a, b]);
        m.close_pane(0);
        assert_eq!(m.active, b);
        assert!(m.split.is_none());
    }

    #[test]
    fn duplicate_copies_url() {
        let (mut m, _, _, c) = model3();
        let d = m.duplicate(c).unwrap();
        assert_eq!(m.tab(d).unwrap().url, "https://c.test/");
        assert_eq!(m.active, d);
    }

    #[test]
    fn groups_split_and_rename() {
        let (mut m, a, b, c) = model3();
        m.set_group(c, "Design");
        m.set_group(a, "Design");
        assert_eq!(m.group_names(), vec!["".to_string(), "Design".to_string()]);
        assert_eq!(m.tabs.last().map(|t| t.group.as_str()), Some("Design"));
        m.rename_group("Design", "Ricerca");
        assert_eq!(m.tab(a).unwrap().group, "Ricerca");
        m.active = a;
        m.open_in_split(b);
        assert_eq!(m.split.as_ref().map(|s| s.others.clone()), Some(vec![b]));
        m.open_in_split(c);
        assert_eq!(m.split.as_ref().map(|s| s.others.clone()), Some(vec![b, c]));
        m.open_in_split(a);
        assert_eq!(m.split.as_ref().map(|s| s.others.clone()), Some(vec![b, c]));
    }
}
