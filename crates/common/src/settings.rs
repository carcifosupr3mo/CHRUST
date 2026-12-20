//! `settings.toml`: every setting takes effect immediately and is saved atomically.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceDef {
    /// Stable id, also the WebView2 profile name (letters, digits, `-`).
    pub id: String,
    pub name: String,
    pub color: [u8; 3],
    /// Short symbol shown next to the name.
    pub icon: String,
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
        }
    }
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
    /// Suggerimenti live Google Autocomplete nella barra indirizzi: opt-in (GDPR/LPD), perche'
    /// invia a Google il testo digitato. Gli indirizzi non vengono mai inviati.
    pub suggest_google: bool,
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
    /// Minuti di inattivita' prima del blocco automatico della cassaforte.
    pub vault_lock_minutes: u32,
    pub shortcuts: Vec<ShortcutDef>,
    /// Scala di testo/UI in percento (85..=125, passo 5).
    pub ui_scale: u8,
    /// Etichetta della pillola Assistente (vuota = solo icona).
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
            startup: "restore".into(),
            startup_url: String::new(),
            search_engine: "google".into(),
            search_custom: String::new(),
            download_dir: String::new(),
            ask_download_path: true,
            auto_update: true,
            suggest_google: false,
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
            vault_lock_minutes: 15,
            shortcuts: vec![],
            ui_scale: 100,
            assistant_label: "Assistente".into(),
            home_greeting: String::new(),
            url_placeholder: String::new(),
            home_search_placeholder: String::new(),
            tb_sidebar: true,
            tb_shield: true,
            tb_star: true,
            tb_split: true,
            tb_userscript: true,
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
                    s.home_dim = s.home_dim.min(80);
                    s.corner_radius = s.corner_radius.min(16);
                    s.ui_scale = (s.ui_scale.clamp(85, 125) / 5) * 5;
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

    /// Atomic save (temp file + rename).
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).map_err(|e| Error::Other(e.to_string()))?;
        crate::fsutil::write_atomic(path, text.as_bytes()).map_err(|e| Error::io(path, e))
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

#[cfg(test)]
mod tests {
    use super::*;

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
        });
        s2.save(&p).unwrap();
        let (s3, err) = Settings::load(&p);
        assert!(err.is_none());
        assert_eq!(s3, s2);
        let _ = std::fs::remove_dir_all(dir);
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
        assert_eq!(
            (d.ui_scale, d.assistant_label.as_str()),
            (100, "Assistente")
        );
        let _ = std::fs::remove_dir_all(dir);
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
