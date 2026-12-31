//! `settings.toml`: every setting takes effect immediately and is saved atomically.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub use toml::Table as Prefs;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceDef {
    /// Stable id, also the WebView2 profile name (letters, digits, `-`).
    pub id: String,
    pub name: String,
    pub color: [u8; 3],
    /// Short symbol shown next to the name.
    pub icon: String,
    /// Impostazioni proprie del workspace (avvio, Home, ricerca): vedi `WORKSPACE_KEYS`.
    #[serde(skip_serializing_if = "toml::Table::is_empty")]
    pub prefs: toml::Table,
}

impl Default for WorkspaceDef {
    fn default() -> Self {
        Self::personal()
    }
}

impl WorkspaceDef {
    /// Icone vettoriali selezionabili per un workspace (nome -> etichetta).
    pub const ICONS: [(&'static str, &'static str); 8] = [
        ("briefcase", "Valigetta"),
        ("home", "Casa"),
        ("code", "Codice"),
        ("star", "Stella"),
        ("globe", "Globo"),
        ("shield", "Scudo"),
        ("book", "Libro"),
        ("bolt", "Fulmine"),
    ];

    /// Colori selezionabili per un workspace.
    pub const COLORS: [[u8; 3]; 8] = [
        [0x1D, 0x4E, 0xD8],
        [0xB4, 0x53, 0x09],
        [0x15, 0x80, 0x3D],
        [0x7E, 0x22, 0xCE],
        [0xBE, 0x18, 0x5D],
        [0x0E, 0x74, 0x90],
        [0xDC, 0x26, 0x26],
        [0x47, 0x55, 0x69],
    ];

    pub fn has_safe_id(&self) -> bool {
        (1..=64).contains(&self.id.len())
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }

    pub fn personal() -> Self {
        Self {
            id: "personale".into(),
            name: "Personale".into(),
            color: [0x1D, 0x4E, 0xD8],
            icon: "P".into(),
            prefs: toml::Table::new(),
        }
    }
}

/// Identita': profilo WebView2 (cookie e accessi propri) assegnabile a singole schede.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct IdentityDef {
    /// Id stabile e nome del profilo WebView2: `id-` seguito da lettere e cifre.
    pub id: String,
    pub name: String,
    pub color: [u8; 3],
}

impl IdentityDef {
    /// Prefisso delle identita' temporanee, che non finiscono mai su disco.
    pub const TEMP: &'static str = "tmp-";

    /// Prefisso delle identita' nate per un sito usa e getta: valgono solo su questo PC.
    pub const SITE: &'static str = "id-sito";

    pub fn new(name: &str, color: [u8; 3]) -> Self {
        Self {
            id: format!("id-{}", &crate::new_uid()[..12]),
            name: name.trim().chars().take(40).collect(),
            color,
        }
    }

    pub fn temporary(name: &str) -> Self {
        Self {
            id: format!("{}{}", Self::TEMP, &crate::new_uid()[..12]),
            name: name.into(),
            color: [0x6B, 0x72, 0x80],
        }
    }

    pub fn is_temp_id(id: &str) -> bool {
        id.starts_with(Self::TEMP)
    }

    pub fn has_safe_id(&self) -> bool {
        self.id.strip_prefix("id-").is_some_and(|r| {
            (1..=48).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_alphanumeric())
        })
    }
}

/// Impostazioni separate per ogni workspace: cambiarle in uno non tocca gli altri.
pub const WORKSPACE_KEYS: [&str; 15] = [
    "startup",
    "startup_url",
    "newtab_blank",
    "search_engine",
    "search_custom",
    "home_bg",
    "home_dim",
    "home_show_clock",
    "home_show_sites",
    "home_show_stats",
    "home_sites",
    "home_greeting",
    "home_search_placeholder",
    "url_placeholder",
    "theme_from_wallpaper",
];

/// Voci che riguardano questo PC e non si sincronizzano: percorsi, limiti di memoria, schermo,
/// stato interno, memoria personale. Quelle dei workspace viaggiano con il loro workspace.
/// Anche le protezioni restano di ogni PC: un altro PC (o chi ne ha preso il posto) non deve
/// poterle spegnere qui, ne' decidere quali cartelle e quali script valgono su questo.
pub const LOCAL_KEYS: [&str; 44] = [
    "popup_sites",
    "https_only",
    "fraud_shield",
    "trusted_sites",
    "auto_update",
    "update_guard",
    "safe_mode_auto",
    "ask_download_path",
    "adblock_enabled",
    "adblock_disabled_sites",
    "tracking_prevention",
    "vault_lock_minutes",
    "rustpass_autofill",
    "rule_folders",
    "pending_scripts",
    "workspaces",
    "active_workspace",
    "identities",
    "web_accounts",
    "restore_session",
    "download_dir",
    "onboarded",
    "low_ram_checked",
    "filters_updated",
    "start_with_windows",
    "resource_profile",
    "soft_minutes",
    "hard_minutes",
    "ram_limit_mb",
    "ultra_ram",
    "hw_accel",
    "ui_scale",
    "extensions",
    "web_apps",
    "memory",
    "memory_mb",
    "memory_days",
    "memory_excluded",
    "timeline",
    "predictor",
    "claude",
    "claude_apps",
    "claude_model",
    "claude_sites",
];

pub const SYNC_PASSWORD_SHORT: &str =
    "La password di sincronizzazione deve avere almeno 8 caratteri.";

/// La password che protegge cio' che va su Drive (password comprese): mai meno di 8 caratteri.
pub fn sync_password_ok(master: &str) -> bool {
    master.chars().count() >= 8
}

/// Il file delle impostazioni contiene gia' la voce `key` (false anche se il file manca).
pub fn file_has_key(path: &Path, key: &str) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.parse::<toml::Table>().ok())
        .is_some_and(|t| t.contains_key(key))
}

impl WorkspaceDef {
    /// Workspace ricevuto da un altro PC: pagina di avvio e motore di ricerca personale valgono
    /// solo se sono indirizzi web. Gli altri si tolgono e resta il valore predefinito.
    pub fn keep_web_addresses(&mut self) {
        let web = |s: &str| s.starts_with("https://") || s.starts_with("http://");
        let bad = |key: &str, v: &toml::Value| match (key, v.as_str().map(str::trim)) {
            (_, None) => true,
            (_, Some("")) => false,
            ("startup_url", Some(s)) => !web(s) && s.contains(':'),
            (_, Some(s)) => !web(s),
        };
        for key in ["startup_url", "search_custom"] {
            if self.prefs.get(key).is_some_and(|v| bad(key, v)) {
                self.prefs.remove(key);
            }
        }
    }
}

/// Il testo e' un file TOML leggibile.
pub fn is_toml(text: &str) -> bool {
    text.parse::<toml::Table>().is_ok()
}

/// Testo canonico di un valore, per confrontarlo e sincronizzarlo.
pub fn to_text<T: Serialize>(v: &T) -> Option<String> {
    toml::to_string(v).ok()
}

pub fn from_text<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    toml::from_str(text).ok()
}

/// Makes a profile-safe id from a display name.
pub fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "ws".into() } else { s }
}

/// Tessera della griglia "Siti rapidi" della Home.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeSite {
    pub name: String,
    pub url: String,
    pub pinned: bool,
}

impl HomeSite {
    pub fn new(name: &str, url: &str) -> Self {
        Self {
            name: name.into(),
            url: url.into(),
            pinned: false,
        }
    }
}

pub fn default_home_sites() -> Vec<HomeSite> {
    vec![
        HomeSite::new("Google", "https://www.google.com"),
        HomeSite::new("Gmail", "https://mail.google.com"),
        HomeSite::new("YouTube", "https://www.youtube.com"),
        HomeSite::new("Drive", "https://drive.google.com"),
        HomeSite::new("Calendar", "https://calendar.google.com"),
        HomeSite::new("Maps", "https://maps.google.com"),
    ]
}

/// Riassegnazione di una scorciatoia: id azione -> combinazione (es. "Ctrl+Maiusc+T").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ShortcutDef {
    pub action: String,
    pub keys: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "system" | "light" | "dark"
    pub theme: String,
    /// "vertical" (sidebar sinistra) | "strip" (schede orizzontali)
    pub tab_layout: String,
    /// "compact" | "normal" | "comfortable"
    pub ui_density: String,
    /// Raggio degli angoli in px (0..=16).
    pub corner_radius: u8,
    pub show_home_button: bool,
    pub show_ram_badge: bool,
    pub show_bookmarks_bar: bool,
    pub restore_session: bool,
    pub notifications: bool,
    /// Nuova scheda completamente vuota (senza ricerca e siti piu visitati).
    pub newtab_blank: bool,
    pub adblock_enabled: bool,
    pub adblock_disabled_sites: Vec<String>,
    /// "off" | "auto" | "force"
    pub dark_mode: String,
    pub dark_mode_sites: Vec<String>,
    pub disabled_userscripts: Vec<String>,
    pub hibernate_whitelist: Vec<String>,
    pub workspaces: Vec<WorkspaceDef>,
    pub active_workspace: String,
    pub identities: Vec<IdentityDef>,
    /// Cambiando workspace una pagina per profilo resta viva (ferma e muta), cosi' non si perdono
    /// gli accessi che durano solo fino alla chiusura.
    pub keep_sessions: bool,
    /// "restore" | "newtab" | "url"
    pub startup: String,
    pub startup_url: String,
    /// "google" | "duckduckgo" | "bing" | "brave" | "ecosia" | "custom"
    pub search_engine: String,
    /// URL personalizzato con `%s` (motore "custom").
    pub search_custom: String,
    /// Cartella download; vuota = cartella Download di Windows.
    pub download_dir: String,
    /// "Chiedi dove salvare ogni file": a ogni download si apre "Salva con nome" di Windows.
    pub ask_download_path: bool,
    /// Controllo automatico di nuove versioni su GitHub (popup "Aggiornamento disponibile").
    pub auto_update: bool,
    /// Dopo un aggiornamento la versione precedente resta di guardia: se la nuova non si avvia
    /// bene, torna lei con i dati di prima.
    pub update_guard: bool,
    /// Dopo tre avvii interrotti Chrust parte senza aggiunte (userscript, regole, estensioni).
    pub safe_mode_auto: bool,
    /// Ibernazione invisibile: immagine della pagina subito al clic, campi e scorrimento salvati.
    pub hibernate_previews: bool,
    /// Macchina del tempo: istantanee di finestre, workspace e schede quando cambiano.
    pub timeline: bool,
    /// Estensioni Chromium scompattate (vale dal prossimo avvio).
    pub extensions: bool,
    /// Siti come app nel menu Start.
    pub web_apps: bool,
    /// Registratore di azioni.
    pub macros: bool,
    /// Centro multimediale: l'audio continua cambiando workspace.
    pub media_center: bool,
    /// Durante una chiamata gli altri audio si abbassano.
    pub duck_in_calls: bool,
    /// Siti usa e getta (`chrust://sites`).
    pub disposable_sites: bool,
    /// Progetti: schede, note e materiale insieme.
    pub projects: bool,
    /// Pagine salvate per intero (`archive\\`).
    pub archive: bool,
    /// Modalita' lettura: "sans", "serif" o "mono".
    pub reader_font: String,
    pub reader_size: u8,
    /// Larghezza della colonna di testo.
    pub reader_width: u16,
    /// Motore risorse predittivo: prepara la scheda che probabilmente verra' aperta.
    pub predictor: bool,
    /// Regole automatiche (`rules.json`).
    pub rules: bool,
    /// Memoria personale: indice locale del testo delle pagine lette. Spenta finche' l'utente
    /// non la accende dalla sua pagina.
    pub memory: bool,
    pub memory_mb: u32,
    pub memory_days: u32,
    /// Siti che non entrano mai nella memoria (con i loro sottodomini).
    pub memory_excluded: Vec<String>,
    /// Con una foto come sfondo della Home, tutta l'interfaccia ne prende i colori.
    pub theme_from_wallpaper: bool,
    /// Suggerimenti live Google Autocomplete nella barra indirizzi: opt-in (GDPR/LPD), perche'
    /// invia a Google il testo digitato. Gli indirizzi non vengono mai inviati.
    pub suggest_google: bool,
    /// Scudo anti-truffa: avvisa se un sito che chiede una password ne imita un altro.
    pub fraud_shield: bool,
    /// Siti approvati dopo un avviso dello scudo.
    pub trusted_sites: Vec<String>,
    /// "Solo HTTPS": i siti pubblici aperti in http:// passano a https:// (avviso se non va).
    pub https_only: bool,
    /// Protezione dal tracciamento di WebView2: "basic" | "balanced" | "strict".
    pub tracking_prevention: String,
    /// Colore principale dell'interfaccia: "" (quello del tema) o "#RRGGBB".
    pub accent_color: String,
    /// Scorciatoie personali della barra indirizzi: righe "parola link" (es. "email https://mail.google.com").
    pub omnibox_shortcuts: Vec<String>,
    /// "" | "chrust-light" | "chrust-dark" | "nord" | "oled" | "sand" | "custom"
    pub theme_preset: String,
    /// "" (tema) | "preset:<id>" | "file:<nome in wallpapers\\>"
    pub home_bg: String,
    /// Oscuramento dello sfondo Home, 0..=80 (%).
    pub home_dim: u8,
    pub home_show_clock: bool,
    pub home_show_sites: bool,
    pub home_show_stats: bool,
    pub home_sites: Vec<HomeSite>,
    /// "auto" | "eco" | "balanced" | "workstation" | "custom"
    pub resource_profile: String,
    pub soft_minutes: u32,
    pub hard_minutes: u32,
    pub ram_limit_mb: u32,
    pub protect_audio: bool,
    pub protect_pinned: bool,
    /// Controllo automatico delle liste filtri (ultimo aggiornamento, secondi unix).
    pub filters_updated: u64,
    /// Proponi di salvare le password dopo l'invio di un modulo.
    pub vault_save_prompt: bool,
    /// Compila da soli gli accessi con le voci di RustPass.
    pub rustpass_autofill: bool,
    /// Minuti di inattivita' prima del blocco automatico della cassaforte.
    pub vault_lock_minutes: u32,
    pub shortcuts: Vec<ShortcutDef>,
    /// Scala di testo/UI in percento (85..=125, passo 5).
    pub ui_scale: u8,
    /// Claude puo' usare le pagine, dal pannello o dal telefono.
    pub claude: bool,
    /// Anche l'app Claude e il Claude Code di tutti i giorni comandano Chrust.
    pub claude_apps: bool,
    /// Modello del pannello (alias di Claude Code); vuoto = quello dell'account.
    pub claude_model: String,
    /// Siti che Claude puo' usare senza chiederlo ogni volta.
    pub claude_sites: Vec<String>,
    /// Siti che possono aprire finestre anche senza un clic.
    pub popup_sites: Vec<String>,
    /// Cartelle in cui una regola puo' spostare i download: solo quelle scelte su questo PC.
    pub rule_folders: Vec<String>,
    /// Script e stili arrivati da un altro PC e non ancora accesi qui (nomi dei file).
    pub pending_scripts: Vec<String>,
    /// Etichetta della pillola di Claude (vuota = solo icona).
    pub assistant_label: String,
    /// Saluto sopra la ricerca nella Home (vuoto = nessuno).
    pub home_greeting: String,
    /// Testo segnaposto della barra URL (vuoto = predefinito).
    pub url_placeholder: String,
    /// Testo segnaposto della ricerca nella Home (vuoto = predefinito).
    pub home_search_placeholder: String,
    /// Pulsanti della barra: ognuno puo' essere nascosto.
    pub tb_sidebar: bool,
    pub tb_shield: bool,
    pub tb_star: bool,
    pub tb_split: bool,
    pub tb_userscript: bool,
    pub tb_rustpass: bool,
    pub tb_settings: bool,
    pub tb_avatar: bool,
    pub tb_assistant: bool,
    /// Striscia dei workspace in alto.
    pub show_ws_strip: bool,
    /// Modalita' Ultra-Risparmio RAM (meno renderer, livello memoria basso anche sulla scheda attiva).
    pub ultra_ram: bool,
    /// Accelerazione grafica (processo GPU di WebView2). Spenta di default: il processo GPU
    /// occupa ~250-300 MB e il rendering software non aumenta la CPU a riposo.
    pub hw_accel: bool,
    /// Gia' valutata l'attivazione automatica dell'Ultra-Risparmio RAM sui PC con poca
    /// memoria: avviene una sola volta, poi decide l'utente.
    pub low_ram_checked: bool,
    /// Audio/video con suono senza un clic sulla pagina. Spento = policy standard di Chrome
    /// (l'audio parte dopo un'interazione con il sito, come nelle chat gia' usate).
    pub autoplay_media: bool,
    /// La X della finestra nasconde Chrust nell'area di notifica (chat e notifiche restano attive).
    pub close_to_tray: bool,
    /// Avvio automatico con Windows, nascosto nell'area di notifica.
    pub start_with_windows: bool,
    /// Primo avvio guidato gia' completato.
    pub onboarded: bool,
    /// Account Google rilevati dalla sessione web, uno per workspace.
    pub web_accounts: Vec<WebAccount>,
}

/// Account Google letto dalla sessione web del workspace (nessun OAuth).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WebAccount {
    pub workspace: String,
    pub name: String,
    pub email: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            tab_layout: "strip".into(),
            ui_density: "compact".into(),
            corner_radius: 3,
            show_home_button: true,
            show_ram_badge: false,
            show_bookmarks_bar: false,
            restore_session: true,
            notifications: true,
            newtab_blank: false,
            adblock_enabled: true,
            adblock_disabled_sites: vec![],
            dark_mode: "off".into(),
            dark_mode_sites: vec![],
            disabled_userscripts: vec![],
            hibernate_whitelist: vec!["meet.google.com".into()],
            workspaces: vec![WorkspaceDef::personal()],
            active_workspace: "personale".into(),
            identities: vec![],
            keep_sessions: true,
            startup: "restore".into(),
            startup_url: String::new(),
            search_engine: "google".into(),
            search_custom: String::new(),
            download_dir: String::new(),
            ask_download_path: true,
            auto_update: true,
            update_guard: true,
            safe_mode_auto: true,
            hibernate_previews: true,
            timeline: true,
            extensions: true,
            web_apps: true,
            macros: true,
            media_center: true,
            duck_in_calls: true,
            disposable_sites: true,
            projects: true,
            archive: true,
            reader_font: "serif".into(),
            reader_size: 18,
            reader_width: 720,
            predictor: true,
            rules: true,
            memory: false,
            memory_mb: 200,
            memory_days: 365,
            memory_excluded: vec![],
            theme_from_wallpaper: true,
            suggest_google: false,
            fraud_shield: true,
            trusted_sites: Vec::new(),
            https_only: true,
            tracking_prevention: "balanced".into(),
            accent_color: String::new(),
            omnibox_shortcuts: Vec::new(),
            theme_preset: String::new(),
            home_bg: "preset:aurora".into(),
            home_dim: 30,
            home_show_clock: true,
            home_show_sites: true,
            home_show_stats: false,
            home_sites: default_home_sites(),
            resource_profile: "auto".into(),
            soft_minutes: 5,
            hard_minutes: 20,
            ram_limit_mb: 4096,
            protect_audio: true,
            protect_pinned: true,
            filters_updated: 0,
            vault_save_prompt: true,
            rustpass_autofill: true,
            vault_lock_minutes: 15,
            shortcuts: vec![],
            ui_scale: 100,
            claude: true,
            claude_apps: false,
            claude_model: "sonnet".into(),
            claude_sites: Vec::new(),
            popup_sites: Vec::new(),
            rule_folders: Vec::new(),
            pending_scripts: Vec::new(),
            assistant_label: "Claude".into(),
            home_greeting: String::new(),
            url_placeholder: String::new(),
            home_search_placeholder: String::new(),
            tb_sidebar: true,
            tb_shield: true,
            tb_star: true,
            tb_split: true,
            tb_userscript: true,
            tb_rustpass: true,
            tb_settings: true,
            tb_avatar: true,
            tb_assistant: true,
            show_ws_strip: true,
            ultra_ram: false,
            hw_accel: false,
            low_ram_checked: false,
            autoplay_media: false,
            close_to_tray: true,
            start_with_windows: false,
            onboarded: false,
            web_accounts: vec![],
        }
    }
}

impl Settings {
    /// Valori attuali delle impostazioni per-workspace.
    pub fn workspace_snapshot(&self) -> toml::Table {
        let Ok(toml::Value::Table(all)) = toml::Value::try_from(self) else {
            return toml::Table::new();
        };
        all.into_iter()
            .filter(|(k, _)| WORKSPACE_KEYS.contains(&k.as_str()))
            .collect()
    }

    /// Carica le impostazioni di un workspace: i valori mai scelti tornano a quelli predefiniti
    /// (un workspace nuovo non eredita la pagina di avvio o lo sfondo di un altro).
    pub fn apply_workspace(&mut self, prefs: &toml::Table) {
        let defaults = Settings::default().workspace_snapshot();
        let Ok(toml::Value::Table(mut all)) = toml::Value::try_from(&*self) else {
            return;
        };
        for key in WORKSPACE_KEYS {
            if let Some(v) = prefs.get(key).or_else(|| defaults.get(key)) {
                all.insert(key.to_string(), v.clone());
            }
        }
        match toml::Value::Table(all).try_into::<Settings>() {
            Ok(s) => *self = s,
            Err(e) => tracing::warn!("impostazioni del workspace non valide: {e}"),
        }
        self.home_dim = self.home_dim.min(80);
    }

    /// Le voci sincronizzabili, ognuna come testo.
    pub fn shared_values(&self) -> BTreeMap<String, String> {
        let Ok(toml::Value::Table(all)) = toml::Value::try_from(self) else {
            return BTreeMap::new();
        };
        all.into_iter()
            .filter(|(k, _)| {
                !LOCAL_KEYS.contains(&k.as_str()) && !WORKSPACE_KEYS.contains(&k.as_str())
            })
            .filter_map(|(k, v)| {
                let text = to_text(&toml::Table::from_iter([("v".to_string(), v)]))?;
                Some((k, text))
            })
            .collect()
    }

    /// Queste impostazioni con le voci ricevute da un altro PC. Una voce non valida o che non si
    /// sincronizza viene ignorata senza toccare le altre.
    pub fn with_shared(&self, values: &[(&str, &str)]) -> Self {
        let mut out = self.clone();
        for (k, text) in values {
            let Some(v) = from_text::<toml::Table>(text).and_then(|mut t| t.remove("v")) else {
                continue;
            };
            let Ok(toml::Value::Table(mut all)) = toml::Value::try_from(&out) else {
                continue;
            };
            if LOCAL_KEYS.contains(k) || WORKSPACE_KEYS.contains(k) || !all.contains_key(*k) {
                continue;
            }
            all.insert((*k).to_string(), v);
            if let Ok(s) = toml::Value::Table(all).try_into::<Settings>() {
                out = s;
            }
        }
        out.tidy();
        out
    }

    /// Valori fuori scala riportati nei limiti.
    fn tidy(&mut self) {
        self.home_dim = self.home_dim.min(80);
        self.corner_radius = self.corner_radius.min(16);
        self.ui_scale = (self.ui_scale.clamp(85, 125) / 5) * 5;
        self.identities.retain(IdentityDef::has_safe_id);
    }

    pub fn is_valid_toml(text: &str) -> bool {
        toml::from_str::<Settings>(text)
            .is_ok_and(|s| s.workspaces.iter().all(WorkspaceDef::has_safe_id))
    }

    /// Missing or unreadable file -> defaults (the parse error is returned for the UI).
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Err(_) => (Self::default(), None),
            Ok(text) => match toml::from_str::<Settings>(&text) {
                Ok(s) if !s.workspaces.iter().all(WorkspaceDef::has_safe_id) => (
                    Self::default(),
                    Some("identificatore di workspace non valido".into()),
                ),
                Ok(mut s) => {
                    // migrazione: il vecchio `restore_session = false` diventa "newtab"
                    if !s.restore_session && s.startup == "restore" {
                        s.startup = "newtab".into();
                    }
                    // fino alla 1.6.0 il pulsante apriva il pannello Google & Assistente
                    if s.assistant_label == "Assistente" {
                        s.assistant_label = "Claude".into();
                    }
                    s.tidy();
                    if s.workspaces.is_empty() {
                        s.workspaces.push(WorkspaceDef::personal());
                    }
                    if !s.workspaces.iter().any(|w| w.id == s.active_workspace) {
                        s.active_workspace = s.workspaces[0].id.clone();
                    }
                    (s, None)
                }
                Err(e) => (Self::default(), Some(e.to_string())),
            },
        }
    }

    /// Il testo di un file di impostazioni che si puo' usare cosi' com'e'.
    pub fn readable(text: &str) -> bool {
        toml::from_str::<Settings>(text)
            .is_ok_and(|s| s.workspaces.iter().all(WorkspaceDef::has_safe_id))
    }

    /// Atomic save (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).map_err(|e| Error::Other(e.to_string()))?;
        crate::fsutil::write_atomic(path, text.as_bytes()).map_err(|e| Error::io(path, e))
    }

    /// Salva solo le voci cambiate rispetto a `base` (l'ultimo stato salvato da questa
    /// finestra): le modifiche fatte nel frattempo da un'altra finestra di Chrust restano.
    pub fn save_changes(&self, base: &Settings, path: &Path) -> Result<()> {
        let disk = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str::<Settings>(&t).ok());
        let (Some(disk), Ok(toml::Value::Table(cur)), Ok(toml::Value::Table(old))) = (
            disk,
            toml::Value::try_from(self),
            toml::Value::try_from(base),
        ) else {
            return self.save(path);
        };
        let Ok(toml::Value::Table(mut merged)) = toml::Value::try_from(&disk) else {
            return self.save(path);
        };
        for (k, v) in cur {
            if old.get(&k) == Some(&v) {
                continue;
            }
            // elenchi con un id: si uniscono voce per voce. Una finestra che non conosce ancora
            // un workspace creato altrove non deve cancellarlo
            let lists = (old.get(&k), &v, merged.get(&k));
            let v = match lists {
                (
                    Some(toml::Value::Array(o)),
                    toml::Value::Array(c),
                    Some(toml::Value::Array(d)),
                ) if ["workspaces", "identities"].contains(&k.as_str()) => {
                    toml::Value::Array(merge_by_id(o, c, d))
                }
                _ => v,
            };
            merged.insert(k, v);
        }
        match toml::Value::Table(merged).try_into::<Settings>() {
            Ok(s) => s.save(path),
            Err(_) => self.save(path),
        }
    }

    /// Copia di un `settings.toml` non leggibile, prima che il primo salvataggio lo
    /// sostituisca con i valori predefiniti: restituisce il percorso della copia.
    pub fn preserve_invalid(path: &Path) -> Option<std::path::PathBuf> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".invalido-{stamp}"));
        let copy = std::path::PathBuf::from(name);
        std::fs::copy(path, &copy).ok().map(|_| copy)
    }
}

/// Unisce a `disk` cio' che e' cambiato da `old` a `cur`, per id: voci nuove, tolte e campi
/// modificati. Una voce tolta altrove resta tolta.
fn merge_by_id(old: &[toml::Value], cur: &[toml::Value], disk: &[toml::Value]) -> Vec<toml::Value> {
    fn id(v: &toml::Value) -> &str {
        v.get("id").and_then(toml::Value::as_str).unwrap_or("")
    }
    fn find<'a>(l: &'a [toml::Value], k: &str) -> Option<&'a toml::Value> {
        l.iter().find(|v| id(v) == k)
    }
    let mut out: Vec<toml::Value> = Vec::new();
    for d in disk {
        let mut d = d.clone();
        match (find(old, id(&d)), find(cur, id(&d))) {
            (Some(_), None) => continue,
            (before, Some(toml::Value::Table(now))) => {
                if let toml::Value::Table(t) = &mut d {
                    for (k, v) in now {
                        if before.is_some_and(|b| b.get(k) != Some(v)) {
                            t.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            _ => {}
        }
        out.push(d);
    }
    for c in cur {
        if find(old, id(c)).is_none() && find(disk, id(c)).is_none() {
            out.push(c.clone());
        }
    }
    // riordinate in questa finestra: vale il suo ordine, le altre in coda
    let order = |l: &[toml::Value], other: &[toml::Value]| -> Vec<String> {
        l.iter()
            .map(|v| id(v).to_string())
            .filter(|k| find(other, k).is_some())
            .collect()
    };
    if order(old, cur) != order(cur, old) {
        out.sort_by_key(|v| {
            cur.iter()
                .position(|c| id(c) == id(v))
                .unwrap_or(usize::MAX)
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_with_an_old_list_keeps_workspaces_created_elsewhere() {
        let dir = std::env::temp_dir().join(format!("chrust-set-ws-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        let ws = |id: &str, name: &str| WorkspaceDef {
            id: id.into(),
            name: name.into(),
            ..WorkspaceDef::personal()
        };
        let base = Settings {
            workspaces: vec![ws("a", "A"), ws("b", "B")],
            ..Default::default()
        };
        base.save(&path).unwrap();
        // una finestra crea un workspace, l'altra (ferma alla lista vecchia) ne cambia un altro
        let mut one = base.clone();
        one.workspaces.push(ws("lavoro", "Lavoro"));
        one.save_changes(&base, &path).unwrap();
        let mut two = base.clone();
        two.workspaces[0].name = "Casa".into();
        two.workspaces.remove(1);
        two.save_changes(&base, &path).unwrap();
        let end = Settings::load(&path).0.workspaces;
        let names: Vec<&str> = end.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Casa", "Lavoro"]);
        // riordino
        let base = Settings::load(&path).0;
        let mut three = base.clone();
        three.workspaces.reverse();
        three.save_changes(&base, &path).unwrap();
        assert_eq!(Settings::load(&path).0.workspaces[0].id, "lavoro");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("chrust-set-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.toml");
        let (s, err) = Settings::load(&p);
        assert!(err.is_none());
        assert!(s.adblock_enabled);
        let mut s2 = s.clone();
        s2.dark_mode = "force".into();
        s2.workspaces.push(WorkspaceDef {
            id: "lavoro".into(),
            name: "Lavoro".into(),
            color: [1, 2, 3],
            icon: "L".into(),
            prefs: toml::Table::new(),
        });
        s2.save(&p).unwrap();
        let (s3, err) = Settings::load(&p);
        assert!(err.is_none());
        assert_eq!(s3, s2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn shared_values_travel_one_by_one() {
        let all = toml::Table::try_from(Settings::default()).unwrap();
        for k in LOCAL_KEYS.iter().chain(&WORKSPACE_KEYS) {
            assert!(all.contains_key(*k), "{k} non esiste piu'");
        }
        let a = Settings {
            dark_mode: "force".into(),
            omnibox_shortcuts: vec!["m https://mail.example/".into()],
            download_dir: "D:\\Solo qui".into(),
            ..Settings::default()
        };
        let shared = a.shared_values();
        assert!(!shared.contains_key("download_dir") && !shared.contains_key("memory"));
        let list: Vec<(&str, &str)> = shared
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let b = Settings {
            download_dir: "E:\\Altrove".into(),
            ..Settings::default()
        }
        .with_shared(&list);
        assert_eq!(b.dark_mode, "force");
        assert_eq!(b.omnibox_shortcuts, a.omnibox_shortcuts);
        assert_eq!(b.download_dir, "E:\\Altrove");
        assert_eq!(b.shared_values(), shared);
        // voci rovinate, sconosciute o riservate: ignorate una per una
        let c = b.with_shared(&[
            ("dark_mode", "v = 3"),
            ("https_only", "v = ["),
            ("inventata", "v = 1"),
            ("download_dir", "v = 'C:/'"),
            ("notifications", "v = false"),
        ]);
        assert!(!c.notifications);
        assert_eq!(c.shared_values().len(), shared.len());
        assert_eq!((c.dark_mode, c.download_dir), (b.dark_mode, b.download_dir));
    }

    /// Un altro PC non spegne le protezioni di questo, ne' sceglie cartelle e script.
    #[test]
    fn protections_do_not_travel() {
        let shared = Settings::default().shared_values();
        let attack = [
            ("https_only", "v = false"),
            ("fraud_shield", "v = false"),
            ("trusted_sites", "v = ['truffa.example']"),
            ("auto_update", "v = false"),
            ("update_guard", "v = false"),
            ("safe_mode_auto", "v = false"),
            ("ask_download_path", "v = false"),
            ("adblock_enabled", "v = false"),
            ("adblock_disabled_sites", "v = ['*']"),
            ("tracking_prevention", "v = 'none'"),
            ("vault_lock_minutes", "v = 0"),
            ("rustpass_autofill", "v = false"),
            ("rule_folders", "v = ['c:\\\\']"),
            ("pending_scripts", "v = []"),
        ];
        for (k, _) in attack {
            assert!(!shared.contains_key(k), "{k} viaggia ancora");
        }
        let mine = Settings {
            pending_scripts: vec!["a.js".into()],
            ..Settings::default()
        };
        assert_eq!(mine.with_shared(&attack), mine);
    }

    #[test]
    fn workspaces_from_elsewhere_keep_only_web_addresses() {
        let prefs = |start: &str, search: &str| {
            let mut w = WorkspaceDef::personal();
            w.prefs.insert("startup_url".into(), start.into());
            w.prefs.insert("search_custom".into(), search.into());
            w.keep_web_addresses();
            (
                w.prefs.contains_key("startup_url"),
                w.prefs.contains_key("search_custom"),
            )
        };
        assert_eq!(
            prefs("https://a.test/", "https://s.test/?q=%s"),
            (true, true)
        );
        assert_eq!(prefs("scuola.test", ""), (true, true));
        assert_eq!(
            prefs("file:///C:/x.html", "javascript:alert(1)//%s"),
            (false, false)
        );
        assert_eq!(prefs("javascript:alert(1)", "s.test/?q=%s"), (false, false));
    }

    #[test]
    fn partial_and_broken_files() {
        let dir = std::env::temp_dir().join(format!("chrust-set2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.toml");
        std::fs::write(&p, "dark_mode = \"auto\"\n").unwrap();
        let (s, err) = Settings::load(&p);
        assert!(err.is_none());
        assert_eq!(s.dark_mode, "auto");
        assert!(!s.workspaces.is_empty());
        std::fs::write(&p, "dark_mode = [[[").unwrap();
        let (s, err) = Settings::load(&p);
        assert!(err.is_some());
        assert_eq!(s, Settings::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn customization_fields_roundtrip_and_clamp() {
        let dir = std::env::temp_dir().join(format!("chrust-set3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.toml");
        std::fs::write(
            &p,
            "ui_scale = 200\ntb_star = false\nassistant_label = \"Google\"\nultra_ram = true\n",
        )
        .unwrap();
        let (s, err) = Settings::load(&p);
        assert!(err.is_none());
        assert_eq!(s.ui_scale, 125);
        assert!(!s.tb_star && s.tb_sidebar && s.show_ws_strip);
        assert_eq!(s.assistant_label, "Google");
        assert!(s.ultra_ram);
        let mut s2 = s.clone();
        s2.web_accounts.push(WebAccount {
            workspace: "personale".into(),
            name: "Mario".into(),
            email: "m@example.org".into(),
        });
        s2.save(&p).unwrap();
        assert_eq!(Settings::load(&p).0, s2);
        let d = Settings::default();
        assert_eq!((d.ui_scale, d.assistant_label.as_str()), (100, "Claude"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn identity_ids_are_safe_profile_names() {
        let a = IdentityDef::new("  Lavoro  ", [1, 2, 3]);
        assert!(a.has_safe_id() && a.name == "Lavoro");
        assert_ne!(a.id, IdentityDef::new("Lavoro", [1, 2, 3]).id);
        let t = IdentityDef::temporary("Temporanea");
        assert!(IdentityDef::is_temp_id(&t.id) && !t.has_safe_id());
        for bad in ["", "id-", "id-..\\x", "personale", "id-a b"] {
            let d = IdentityDef {
                id: bad.into(),
                ..Default::default()
            };
            assert!(!d.has_safe_id(), "{bad}");
        }
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Lavoro & Co."), "lavoro---co");
        assert_eq!(slug("???"), "ws");
    }
}

#[cfg(test)]
mod safe_id_tests {
    use super::*;

    #[test]
    fn rejects_path_like_workspace_ids() {
        let mut w = WorkspaceDef::personal();
        assert!(w.has_safe_id());
        for bad in ["", "..\\x", "a/b", "a b", &"x".repeat(65)] {
            w.id = bad.into();
            assert!(!w.has_safe_id(), "{bad}");
        }
    }
}

#[cfg(test)]
mod workspace_prefs_tests {
    use super::*;

    #[test]
    fn two_windows_do_not_undo_each_others_settings() {
        let dir = std::env::temp_dir().join(format!("chrust-2win-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.toml");
        Settings::default().save(&p).unwrap();
        let (a0, _) = Settings::load(&p);
        let (b0, _) = Settings::load(&p);
        // finestra A cambia il tema, poi la finestra B cambia la ricerca
        let mut a = a0.clone();
        a.theme = "dark".into();
        a.save_changes(&a0, &p).unwrap();
        let mut b = b0.clone();
        b.search_engine = "bing".into();
        b.save_changes(&b0, &p).unwrap();
        let (now, err) = Settings::load(&p);
        assert!(err.is_none());
        assert_eq!(
            now.theme, "dark",
            "B non deve annullare il tema scelto in A"
        );
        assert_eq!(now.search_engine, "bing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspaces_keep_their_own_startup_and_home() {
        let mut s = Settings {
            startup: "url".into(),
            startup_url: "https://scuola.test/".into(),
            home_bg: "file:a.jpg".into(),
            dark_mode: "force".into(),
            ..Default::default()
        };
        let scuola = s.workspace_snapshot();
        assert_eq!(scuola.get("startup").and_then(|v| v.as_str()), Some("url"));
        assert!(!scuola.contains_key("dark_mode"));
        // workspace mai personalizzato: valori predefiniti, non quelli dell'altro
        s.apply_workspace(&toml::Table::new());
        assert_eq!(s.startup, "restore");
        assert!(s.startup_url.is_empty());
        assert_eq!(s.home_bg, Settings::default().home_bg);
        assert_eq!(s.dark_mode, "force", "le impostazioni globali restano");
        // ritorno al primo: tutto come prima
        s.apply_workspace(&scuola);
        assert_eq!(s.startup_url, "https://scuola.test/");
        assert_eq!(s.home_bg, "file:a.jpg");
        // le preferenze sopravvivono al salvataggio su file
        let dir = std::env::temp_dir().join(format!("chrust-wsp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.toml");
        s.workspaces[0].prefs = scuola.clone();
        s.save(&p).unwrap();
        let (back, err) = Settings::load(&p);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(back.workspaces[0].prefs, scuola);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
