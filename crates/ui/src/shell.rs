//! Barre del browser, schede, popover e pagine native.

mod chrome;
pub(crate) mod popups;
mod rustpass;

pub(crate) use chrome::avatar;

use crate::actions::{Action, KeyOutcome};
use crate::icons;
use crate::model::{Model, SplitDir, TabId, TabLayout, TabModel};
use crate::palette::{self, Palette};
use crate::shortcuts::{self, Binding};
use crate::theme::{self, Palette as Colors};
use egui::{Align2, CornerRadius, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2, pos2};

const R: u8 = 3;
const SPLIT_GAP: f32 = 6.0;

/// Stato di un download mostrato nel popup della barra degli strumenti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DlState {
    Running,
    Done,
    Failed,
    Cancelled,
}

/// Una riga del popup dei download (`popup-download.png`).
#[derive(Debug, Clone)]
pub struct DlRow {
    pub url: String,
    pub path: String,
    pub received: u64,
    pub total: Option<u64>,
    pub state: DlState,
    /// Secondi (orologio egui) all'avvio, per stimare il tempo rimanente.
    pub started: f64,
}

impl DlRow {
    pub fn name(&self) -> String {
        std::path::Path::new(&self.path)
            .file_name()
            .map_or_else(|| self.path.clone(), |n| n.to_string_lossy().into_owned())
    }

    /// Frazione scaricata (0..=1), se la dimensione totale e' nota.
    pub fn fraction(&self) -> Option<f32> {
        self.total
            .filter(|t| *t > 0)
            .map(|t| (self.received as f64 / t as f64).clamp(0.0, 1.0) as f32)
    }
}

/// Dimensione leggibile in italiano: "48 KB", "12,4 MB", "1,2 GB".
pub fn fmt_bytes(b: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let f = b as f64;
    let s = if f < MB {
        format!("{} KB", b.div_ceil(1024))
    } else if f < MB * 1024.0 {
        format!("{:.1} MB", f / MB)
    } else {
        format!("{:.1} GB", f / MB / 1024.0)
    };
    s.replace('.', ",")
}

fn is_key_down(e: &egui::Event) -> bool {
    matches!(e, egui::Event::Key { pressed: true, .. })
}

/// Avviso con pulsanti sotto la barra degli strumenti: la pagina scende, non viene coperta.
/// Un avviso con lo stesso `id` prende il posto del precedente.
#[derive(Debug, Clone, PartialEq)]
pub struct InfoBar {
    pub id: String,
    pub text: String,
    pub buttons: Vec<(String, Action)>,
}

impl InfoBar {
    pub fn new(id: &str, text: &str, buttons: &[(&str, Action)]) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            buttons: buttons
                .iter()
                .map(|(l, a)| ((*l).to_string(), a.clone()))
                .collect(),
        }
    }
}

/// Sito che ne imita un altro: la sua pagina resta coperta finche' l'utente non decide.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fraud {
    /// Indirizzo come si legge.
    pub host: String,
    /// Indirizzo com'e' scritto davvero (`xn--...` se contiene altri alfabeti).
    pub raw: String,
    /// Dominio vero a cui somiglia; vuoto se non si sa.
    pub real: String,
    pub reasons: Vec<String>,
}

/// Barra del registratore di azioni: finche' lavora, "Ferma" e' sempre in vista.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunBar {
    pub text: String,
    /// Scritta del pulsante di arresto.
    pub stop: String,
    /// Comando di arresto; vuoto = quello del registratore di azioni.
    pub stop_cmd: String,
    pub buttons: Vec<(String, Action)>,
    pub warn: bool,
}

/// Barra della finestra di un sito usato come app.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppBar {
    pub name: String,
    /// Host della pagina aperta adesso, non quello dell'app.
    pub host: String,
    pub secure: bool,
    /// La pagina non fa parte del sito dell'app.
    pub outside: bool,
    pub can_back: bool,
    pub loading: bool,
}

/// What the shell reports back each frame.
#[derive(Debug, Default)]
pub struct ShellOutput {
    pub actions: Vec<Action>,
    /// Rectangles (egui points) where each visible tab's page must be placed.
    pub panes: Vec<(TabId, Rect)>,
    /// True when an egui overlay covers the page: all WebViews must be hidden (§3.4 fallback).
    pub covering: bool,
    /// Save this palette to theme.toml.
    pub theme_save: Option<Colors>,
    /// Remove theme.toml (back to the built-in light/dark switch).
    pub theme_reset: bool,
    /// Riporta il focus Win32 sulla finestra principale (WebView2 lo ruba al suo HWND figlio).
    pub refocus_parent: bool,
    /// Zone libere della barra in alto (punti egui): l'app le rende barra del titolo nativa.
    pub caption: Vec<Rect>,
    /// Scheda non attiva sotto il mouse: l'app ne prepara la pagina per un cambio immediato.
    pub hover_tab: Option<TabId>,
}

pub struct Shell {
    pub url_text: String,
    url_editing: bool,
    /// La persona ha scritto nella barra da quando mostra l'indirizzo della pagina.
    url_dirty: bool,
    /// Siti il cui certificato non era valido in questa sessione: niente lucchetto, anche se
    /// la persona ha scelto di proseguire.
    pub insecure_hosts: std::collections::HashSet<String>,
    focus_url: bool,
    /// Estensioni attive nella scheda in uso: (nome, cosa aprire).
    pub extensions: Vec<(String, crate::rustpass::ExtOpen)>,
    pub rustpass: crate::rustpass::Panel,
    pub rustpass_card: Option<crate::rustpass::Card>,
    last_synced: (TabId, String),
    pub palette: Palette,
    pub find_open: bool,
    find_text: String,
    focus_find: bool,
    pub fullscreen: bool,
    pub privacy: crate::privacy::Privacy,
    /// Avviso "a schermo intero" e fino a quando mostrarlo.
    fs_notice: Option<(String, std::time::Instant)>,
    pub system_dark: bool,
    pub notice: Option<String>,
    /// Popup "Aggiornamento disponibile" / avanzamento download.
    pub update: Option<UpdateView>,
    pub monitor_open: bool,
    pub theme_editor_open: bool,
    pop: popups::Pop,
    pop_anchor: Rect,
    /// Menu immagine aperto: (indirizzo dell'immagine, comandi nativi disponibili).
    pub image_menu: Option<(String, Vec<String>)>,
    /// Download di questa sessione (piu' recente per ultimo), per il pulsante e il popup.
    pub dl_rows: Vec<DlRow>,
    /// Un download e' appena partito: il popup dei download si apre da solo.
    pub dl_autopen: bool,
    /// "Solo HTTPS": (scheda, indirizzo http, host) del sito che non risponde in HTTPS.
    pub https_prompt: Option<(TabId, String, String)>,
    tools_open: bool,
    profile_ws_open: bool,
    pub collapsed_groups: std::collections::HashSet<String>,
    group_edit: String,
    /// (gruppo, id massimo noto): la prossima scheda creata entra nel gruppo.
    new_tab_group: Option<(String, TabId)>,
    right_collapsed: bool,
    pub dark_mode_label: &'static str,
    pub blocked_total: u64,
    pub res: crate::monitor::ResourceInfo,
    omnibox_rect: Rect,
    pub home: crate::newtab::HomeState,
    home_covering: bool,
    sugg: crate::suggest::SuggUi,
    sugs: Vec<crate::suggest::Sug>,
    /// Suggerimenti live (Google Autocomplete) per `live_for`.
    pub live: Vec<String>,
    pub live_for: String,
    release_url_focus: bool,
    sugg_debug: bool,
    kb_prev: bool,
    refocus_next: bool,
    shield_btn_rect: Rect,
    menu_btn_rect: Rect,
    ext_btn_rect: Rect,
    key_btn_rect: Rect,
    tab_rects: Vec<(TabId, Rect)>,
    drag_from: Option<usize>,
    /// Ultima posizione del puntatore durante il trascinamento di una scheda.
    drag_last: Option<Pos2>,
    pub data: crate::pages::PagesData,
    pub google: crate::google::GoogleView,
    pub settings: crate::settings_page::SettingsView,
    pub settings_state: crate::settings_page::SettingsState,
    google_state: crate::google::GoogleState,
    pub sidebar_open: bool,
    /// Il pannello destro mostra Claude invece di Google.
    pub right_claude: bool,
    pub claude: crate::claude::ClaudeState,
    /// Testo della richiesta di salvataggio credenziali; le credenziali restano nell'app.
    pub login_prompt: Option<String>,
    /// Sito che chiede il permesso di inviare notifiche: (scheda, host).
    pub permission_prompt: Option<(crate::model::TabId, String)>,
    /// Download di file eseguibili in attesa di conferma: (id download, nome file), in ordine.
    pub download_prompts: Vec<(u64, String)>,
    info_bars: Vec<InfoBar>,
    /// Contenuto delle pagine degli strumenti, preparato dall'app.
    pub sheets: std::collections::HashMap<crate::model::Tool, crate::sheet::Sheet>,
    pub sheet_images: std::collections::HashMap<String, egui::TextureHandle>,
    /// Testi aperti in modalita' lettura, per identificativo.
    pub readers: std::collections::HashMap<String, crate::reader::Doc>,
    pub reader: crate::reader::ReaderState,
    /// Barra fissa sopra la pagina attiva (copie salvate).
    pub page_bar: Option<InfoBar>,
    pub run_bar: Option<RunBar>,
    pub frauds: std::collections::HashMap<TabId, Fraud>,
    /// Presente solo nella finestra di un'app: niente schede ne' barre del browser.
    pub app_bar: Option<AppBar>,
    pub sheet_state: crate::sheet::SheetState,
    /// Immagini delle pagine che si stanno risvegliando, disegnate finche' la pagina e' pronta.
    pub previews: std::collections::HashMap<TabId, egui::TextureHandle>,
    /// (id, utente) delle credenziali compilabili nella pagina attiva.
    pub fill_options: Vec<(String, String)>,
    fill_picker_open: bool,
    pages: crate::pages::PagesState,
    /// (titolo, url), forniti dall'app.
    pub top_sites: Vec<(String, String)>,
    applied: Option<(Colors, u8)>,
    ws_target: String,
    ws_edit: String,
    ws_icon: String,
    ws_color: [u8; 3],
    tab_target: TabId,
    edit_fresh: bool,
    /// Solo self-test: forza l'apertura di un menu contestuale ("tab", "workspace", "toolbar").
    debug_menu: Option<String>,
    /// Benvenuto guidato del primo avvio (aperto dall'app se `!settings.onboarded`).
    pub onboarding: crate::onboarding::Onboarding,
    pub passwords: crate::password_setup::SetupView,
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Shell {
    pub fn new() -> Self {
        Self {
            url_text: String::new(),
            url_editing: false,
            url_dirty: false,
            insecure_hosts: Default::default(),
            focus_url: false,
            extensions: Vec::new(),
            rustpass: Default::default(),
            rustpass_card: None,
            last_synced: (0, String::new()),
            palette: Palette::default(),
            find_open: false,
            find_text: String::new(),
            focus_find: false,
            fullscreen: false,
            privacy: Default::default(),
            fs_notice: None,
            system_dark: false,
            notice: None,
            update: None,
            monitor_open: false,
            theme_editor_open: false,
            pop: popups::Pop::None,
            pop_anchor: Rect::NOTHING,
            image_menu: None,
            dl_rows: Vec::new(),
            dl_autopen: false,
            https_prompt: None,
            tools_open: false,
            profile_ws_open: false,
            collapsed_groups: Default::default(),
            group_edit: String::new(),
            new_tab_group: None,
            right_collapsed: false,
            dark_mode_label: "Spento",
            blocked_total: 0,
            res: Default::default(),
            omnibox_rect: Rect::NOTHING,
            home: Default::default(),
            home_covering: false,
            sugg: Default::default(),
            sugs: Vec::new(),
            live: Vec::new(),
            live_for: String::new(),
            release_url_focus: false,
            sugg_debug: false,
            kb_prev: false,
            refocus_next: false,
            shield_btn_rect: Rect::NOTHING,
            menu_btn_rect: Rect::NOTHING,
            ext_btn_rect: Rect::NOTHING,
            key_btn_rect: Rect::NOTHING,
            tab_rects: Vec::new(),
            drag_from: None,
            drag_last: None,
            data: crate::pages::PagesData::default(),
            google: crate::google::GoogleView::default(),
            settings: crate::settings_page::SettingsView::default(),
            settings_state: crate::settings_page::SettingsState::default(),
            google_state: crate::google::GoogleState::default(),
            sidebar_open: false,
            right_claude: false,
            claude: Default::default(),
            login_prompt: None,
            permission_prompt: None,
            download_prompts: Vec::new(),
            info_bars: Vec::new(),
            sheets: Default::default(),
            sheet_images: Default::default(),
            app_bar: None,
            run_bar: None,
            frauds: Default::default(),
            readers: Default::default(),
            reader: Default::default(),
            page_bar: None,
            sheet_state: Default::default(),
            previews: Default::default(),
            fill_options: Vec::new(),
            fill_picker_open: false,
            pages: crate::pages::PagesState::default(),
            top_sites: Vec::new(),
            applied: None,
            ws_target: String::new(),
            ws_edit: String::new(),
            ws_icon: String::new(),
            ws_color: [0; 3],
            tab_target: 0,
            edit_fresh: false,
            debug_menu: None,
            onboarding: Default::default(),
            passwords: Default::default(),
        }
    }

    /// Il certificato di questo sito non era valido.
    pub(crate) fn bad_cert(&self, url: &str) -> bool {
        self.insecure_hosts
            .contains(crate::safe_text::url_host(url))
    }

    /// Connessione cifrata con un certificato valido, oppure una pagina di Chrust.
    pub(crate) fn tab_secure(&self, t: &TabModel) -> bool {
        t.is_native() || (crate::safe_text::is_secure_url(&t.url) && !self.bad_cert(&t.url))
    }

    pub fn info_bar(&mut self, bar: InfoBar) {
        match self.info_bars.iter_mut().find(|b| b.id == bar.id) {
            Some(b) => *b = bar,
            None => self.info_bars.push(bar),
        }
    }

    /// C'e' un avviso con questo nome?
    pub fn has_info_bar(&self, id: &str) -> bool {
        self.info_bars.iter().any(|b| b.id == id)
    }

    pub fn close_info_bar(&mut self, id: &str) {
        self.info_bars.retain(|b| b.id != id);
    }

    /// La prossima apertura delle Impostazioni mostra la sezione `title`.
    pub fn show_settings_section(&mut self, title: &str) {
        self.settings_state.go_to(title);
    }

    pub fn request_url_focus(&mut self) {
        self.focus_url = true;
    }

    pub fn apply_pasted_text(&mut self, ctx: &egui::Context, home: bool, text: String) {
        let clean = text.replace(['\r', '\n'], " ").trim().to_string();
        if home {
            self.home.set_search(ctx, clean);
        } else {
            self.url_text = clean;
            self.focus_url = true;
        }
        self.refocus_next = true;
    }

    /// Selftest: primo risultato del centro di comando per il testo attuale.
    pub fn first_result(&self, model: &Model) -> Option<Action> {
        let sources = palette::Sources {
            model,
            st: &self.settings.st,
            bookmarks: &self.data.bookmarks,
            downloads: &self.data.downloads,
            feed: &self.palette.feed,
            projects: &self.palette.projects,
        };
        palette::results(&sources, &self.palette.query)
            .into_iter()
            .next()
            .map(|i| i.action)
    }

    /// Combinazioni attive (predefinite e scelte dall'utente), per finestra e pagine.
    pub fn bindings(&self) -> Vec<Binding> {
        shortcuts::bindings(&self.settings.st)
    }

    /// Tasto premuto dentro una pagina: stessa tabella della finestra.
    pub fn handle_page_key(
        &mut self,
        vk: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
    ) -> Option<Action> {
        // sotto la schermata di privacy non agisce nessun'altra scorciatoia
        if self.privacy.locked() {
            return None;
        }
        let list = self.bindings();
        let id = shortcuts::from_page(&list, vk, ctrl, shift, alt)?
            .id
            .clone();
        self.run_shortcut(&id)
    }

    /// Esegue cio' che riguarda la finestra o restituisce l'azione per l'app.
    fn run_shortcut(&mut self, id: &str) -> Option<Action> {
        if id == "monitor" {
            self.close_popovers();
            self.monitor_open = !self.monitor_open;
            self.refocus_next = true;
            return None;
        }
        match shortcuts::outcome(id)? {
            KeyOutcome::Do(a) => Some(a),
            KeyOutcome::OpenPalette => {
                self.close_popovers();
                self.palette.show();
                self.refocus_next = true;
                None
            }
            KeyOutcome::OpenFind => {
                self.open_find();
                None
            }
        }
    }

    /// Mostra l'avviso "Connessione non sicura" sopra la pagina (`area` = zona della pagina).
    pub fn open_https_prompt(&mut self, tab: TabId, url: String, host: String, area: Rect) {
        self.https_prompt = Some((tab, url, host));
        self.pop = popups::Pop::Https;
        self.pop_anchor = area;
    }

    /// Nome del popover aperto ("None" se nessuno), per il selftest.
    pub fn popup_name(&self) -> String {
        format!("{:?}", self.pop)
    }

    pub fn close_popovers(&mut self) {
        self.pop = popups::Pop::None;
        self.image_menu = None;
        self.tools_open = false;
        self.profile_ws_open = false;
    }

    fn open_find(&mut self) {
        self.find_open = true;
        self.focus_find = true;
        self.refocus_next = true;
    }

    fn consume_shortcuts(&mut self, ui: &egui::Ui, out: &mut Vec<Action>) {
        if self.settings_state.capturing(ui.ctx())
            || !ui.input(|i| i.events.iter().any(is_key_down))
        {
            return;
        }
        let mut list = self.bindings();
        // prima quelle con piu' modificatori: `consume_key` ignora i modificatori in eccesso
        list.sort_by_key(|b| {
            let m = b.mods;
            std::cmp::Reverse(usize::from(m.command) + usize::from(m.alt) + usize::from(m.shift))
        });
        let fired: Vec<String> = ui.input_mut(|i| {
            list.iter()
                .filter(|b| i.consume_key(b.mods, b.key))
                .map(|b| b.id.clone())
                .collect()
        });
        for id in fired {
            if let Some(a) = self.run_shortcut(&id) {
                out.push(a);
            }
        }
    }

    /// Draws the whole chrome and returns what the application must do.
    /// Registrazione o ripetizione in corso, con il pulsante per fermarla.
    fn run_bar_ui(&self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) {
        let Some(bar) = &self.run_bar else {
            return;
        };
        let red = egui::Color32::from_rgb(0xC6, 0x28, 0x28);
        egui::Panel::top("run_bar")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(c.surface_hover)
                    .stroke(Stroke::new(1.0, if bar.warn { c.accent } else { c.border }))
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    // per primo: resta in vista anche in una finestra stretta
                    let stop = egui::RichText::new(&bar.stop).color(egui::Color32::WHITE);
                    let stop = ui.add(egui::Button::new(stop).fill(red));
                    crate::a11y::button(&stop, &bar.stop);
                    if stop.clicked() {
                        let cmd = if bar.stop_cmd.is_empty() {
                            "macro_stop"
                        } else {
                            &bar.stop_cmd
                        };
                        out.actions.push(Action::cmd(cmd, ""));
                    }
                    for (label, action) in &bar.buttons {
                        if ui.button(label).clicked() {
                            out.actions.push(action.clone());
                        }
                    }
                    ui.label(egui::RichText::new(&bar.text).size(12.5).color(c.text));
                });
            });
    }

    /// Le due barre in alto della finestra normale.
    fn top_bars(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Model,
        colors: &Colors,
        chrome: egui::Color32,
        out: &mut ShellOutput,
    ) {
        // 1. barra superiore unificata stile Chrome (~38 px: selettore workspace + schede + controlli finestra)
        egui::Panel::top("ws_strip")
            .exact_size(chrome::WS_STRIP_H)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(chrome::ws_strip_fill(colors)))
            .show(ui, |ui| self.workspace_strip(ui, model, colors, out));

        // 2. barra di navigazione unificata (~44 px, fusa con la scheda attiva sopra)
        egui::Panel::top("toolbar")
            .exact_size(chrome::TOOLBAR_H)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(chrome))
            .show(ui, |ui| {
                self.toolbar(ui, model, colors, out);
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        pos2(r.left(), r.bottom() - 0.5),
                        pos2(r.right(), r.bottom() - 0.5),
                    ],
                    Stroke::new(1.0, colors.border),
                );
            });
    }

    /// Mostra o toglie la schermata di privacy.
    pub fn toggle_privacy(&mut self) {
        self.privacy.toggle();
        if self.privacy.locked() {
            self.close_popovers();
            self.palette.close();
            self.refocus_next = true;
        }
    }

    /// Al posto di tutta la finestra: niente barre, titoli o pagine, e nessun comando.
    fn privacy_screen(&mut self, ui: &mut egui::Ui, model: &Model) -> ShellOutput {
        let ctx = ui.ctx().clone();
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        let accent = model
            .ui_cfg
            .accent
            .unwrap_or_else(|| theme::palette(model.theme, true).accent);
        self.privacy.show(ui, accent);
        // la tastiera deve stare nella finestra, o la combinazione per uscire non arriva
        let back = ctx.input(|i| {
            i.pointer.any_pressed()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::WindowFocused(true)))
        });
        self.kb_prev = false;
        ShellOutput {
            panes: self.privacy.panes.clone(),
            covering: true,
            refocus_parent: std::mem::take(&mut self.refocus_next) || back,
            ..Default::default()
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, model: &mut Model) -> ShellOutput {
        if ui.input(shortcuts::privacy_chord) {
            self.toggle_privacy();
        }
        if self.privacy.locked() {
            return self.privacy_screen(ui, model);
        }
        let out = self.show_window(ui, model);
        self.privacy.panes.clone_from(&out.panes);
        out
    }

    fn show_window(&mut self, ui: &mut egui::Ui, model: &mut Model) -> ShellOutput {
        let mut out = ShellOutput::default();
        // Palette esatta dei mockup (accento #2563EB / #60A5FA): niente accento di Windows.
        // anteprima dell'editor tema > colori della foto della Home > tema/preset scelto
        let colors = if self.theme_editor_open {
            model.custom_theme.or(model.wallpaper_theme)
        } else {
            model.wallpaper_theme.or(model.custom_theme)
        }
        .unwrap_or_else(|| theme::palette(model.theme, self.system_dark));
        // colore principale scelto nelle impostazioni: vale su qualunque tema
        let mut colors = colors;
        if let Some(a) = model.ui_cfg.accent {
            colors.accent = a;
        }
        let applied = (colors, model.ui_cfg.corner_radius);
        if self.applied != Some(applied) {
            theme::apply(ui.ctx(), &colors, model.ui_cfg.corner_radius);
            self.applied = Some(applied);
        }
        // il benvenuto e' modale: nessuna scorciatoia agisce sotto di lui (Invio/Esc li gestisce lui)
        let modal = self.onboarding.open;
        if !modal {
            self.consume_shortcuts(ui, &mut out.actions);
        }

        if !modal && ui.input(|i| i.key_pressed(Key::Escape)) {
            if self.pop != popups::Pop::None {
                self.close_popovers();
            } else if self.monitor_open {
                self.monitor_open = false;
            } else if self.palette.open {
                self.palette.close();
            } else if self.fullscreen {
                out.actions.push(Action::ToggleFullscreen);
            }
        }

        // nuova scheda creata da "Nuova scheda nel gruppo": assegna il gruppo
        if let Some((g, max_id)) = self.new_tab_group.clone()
            && let Some(id) = model
                .tabs
                .iter()
                .map(|t| t.id)
                // solo quella appena aperta qui: ne possono arrivare anche da altre finestre
                .find(|id| *id > max_id && *id == model.active)
        {
            model.set_group(id, &g);
            self.new_tab_group = None;
        }

        if !self.fullscreen {
            let chrome = chrome::chrome_fill(&colors);
            let web_app = self.app_bar.clone();
            if let Some(app) = &web_app {
                egui::Panel::top("app_strip")
                    .exact_size(chrome::WS_STRIP_H)
                    .show_separator_line(false)
                    .frame(egui::Frame::new().fill(chrome::ws_strip_fill(&colors)))
                    .show(ui, |ui| self.app_strip(ui, app, &colors, &mut out));
            } else {
                self.top_bars(ui, model, &colors, chrome, &mut out);
            }

            if self.login_prompt.is_some()
                || self.permission_prompt.is_some()
                || !self.download_prompts.is_empty()
                || (self.fill_picker_open && !self.fill_options.is_empty())
            {
                egui::Panel::top("info_bar")
                    .exact_size(26.0)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(colors.surface_hover)
                            .stroke(Stroke::new(1.0, colors.border))
                            .inner_margin(egui::Margin::symmetric(10, 3)),
                    )
                    .show(ui, |ui| self.prompt_bar(ui, &colors, &mut out));
            }
            if let Some(bar) = self.info_bars.first().cloned() {
                egui::Panel::top("notice_bar")
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(colors.surface_hover)
                            .stroke(Stroke::new(1.0, colors.border))
                            .inner_margin(egui::Margin::symmetric(12, 5)),
                    )
                    .show(ui, |ui| self.notice_bar(ui, &bar, &colors, &mut out));
            }

            self.run_bar_ui(ui, &colors, &mut out);
            if let Some(bar) = &self.page_bar {
                egui::Panel::top("page_bar")
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(colors.surface)
                            .stroke(Stroke::new(1.0, colors.border))
                            .inner_margin(egui::Margin::symmetric(12, 5)),
                    )
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(&bar.text).size(12.5).color(colors.text));
                            for (label, action) in &bar.buttons {
                                if ui.button(label).clicked() {
                                    out.actions.push(action.clone());
                                }
                            }
                        });
                    });
            }

            // 3. sidebar sinistra solo se l'utente attiva le schede verticali (in orizzontale sono già nella top bar)
            if model.layout == TabLayout::Vertical && web_app.is_none() {
                egui::Panel::left("tabs_v")
                    .exact_size(chrome::SIDEBAR_W)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(colors.bg)
                            .inner_margin(egui::Margin::symmetric(10, 6)),
                    )
                    .show(ui, |ui| self.sidebar_tabs(ui, model, &colors, &mut out));
            }

            // 4. pannello laterale destro "Google & Assistente"
            if web_app.is_none() {
                // apertura/chiusura/compattazione animate (~160 ms); a riposo nessun repaint
                let ctx = ui.ctx().clone();
                let open_t = ctx.animate_bool_with_time(
                    egui::Id::NULL.with("right_open"),
                    self.sidebar_open,
                    0.16,
                );
                let target = if self.right_collapsed {
                    chrome::RIGHT_COLLAPSED_W
                } else if self.right_claude {
                    chrome::CLAUDE_W
                } else {
                    chrome::RIGHT_W
                };
                let full =
                    ctx.animate_value_with_time(egui::Id::NULL.with("right_w"), target, 0.16);
                if open_t > 0.001 {
                    let w = (full * open_t).max(1.0);
                    let pad = if self.right_collapsed { 4 } else { 12 };
                    egui::Panel::right("google_sidebar")
                        .exact_size(w)
                        .show_separator_line(false)
                        .frame(
                            egui::Frame::new()
                                .fill(colors.bg)
                                .inner_margin(egui::Margin::symmetric(pad, 8)),
                        )
                        .show(ui, |ui| {
                            if open_t < 0.999 {
                                ui.set_clip_rect(ui.max_rect());
                            }
                            self.right_panel(ui, model, &colors, &mut out)
                        });
                }
            }

            if model.bookmarks_bar && web_app.is_none() {
                egui::Panel::top("bookmarks_bar")
                    .exact_size(26.0)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(colors.bg)
                            .inner_margin(egui::Margin::symmetric(12, 2)),
                    )
                    .show(ui, |ui| self.bookmarks_bar(ui, &colors, &mut out));
            }

            if self.find_open {
                egui::Panel::bottom("findbar")
                    .exact_size(36.0)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(colors.surface)
                            .stroke(Stroke::new(1.0, colors.border))
                            .inner_margin(egui::Margin::symmetric(12, 5)),
                    )
                    .show(ui, |ui| self.find_bar(ui, &colors, &mut out));
            }
        }

        if self.fullscreen {
            self.run_bar_ui(ui, &colors, &mut out);
        }

        let mut content = Rect::NOTHING;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(colors.bg))
            .show(ui, |ui| {
                content = ui.max_rect();
            });
        self.layout_panes(ui, model, content, &colors, &mut out);

        // Overlays (always set `out.covering = true` so WebView2 child HWNDs never clip them)
        let show_sugg = self.omnibox_dropdown(ui, &colors, &mut out);
        let pop_covering = self.popovers(ui, model, &colors, &mut out);
        if !pop_covering && !self.palette.open {
            self.rustpass_card_ui(ui.ctx(), colors.dark, &mut out);
        }
        if self.palette.open {
            self.palette_ui(ui, model, &colors, &mut out);
        }
        if self.monitor_open {
            self.monitor_open =
                crate::monitor::show(ui.ctx(), &self.res, &colors, &mut out.actions);
        }
        self.settings_state.appearance.drawer_open = self.theme_editor_open;
        let r = self.settings_state.appearance.drawer(
            ui.ctx(),
            &colors,
            model,
            &self.settings.st,
            &mut self.home,
            &mut out.actions,
        );
        self.theme_editor_open = self.settings_state.appearance.drawer_open;
        let drawer_visible = r.visible;
        if let Some(p) = r.preview {
            model.custom_theme = Some(p);
        }
        out.theme_save = r.save_theme;
        out.theme_reset = r.reset_theme;
        if r.reset_theme {
            model.custom_theme = None;
        }
        if r.prefs_changed {
            out.actions.push(Action::SaveUiPrefs);
        }

        // Subtle dismissible toast notice (bottom-right, only covers when no WebView or overlay active)
        if self.notice.is_some()
            && (out
                .panes
                .iter()
                .all(|(id, _)| model.tab(*id).is_some_and(|t| t.is_native()))
                || drawer_visible
                || pop_covering)
        {
            self.notice_toast(ui, &colors);
        }
        if self.update.is_some() {
            self.update_card(ui, &colors, &mut out.actions);
        }
        self.fullscreen_notice(ui, &colors);

        let onboarding_open = self.onboarding.open;
        if onboarding_open {
            let st = self.settings.st.clone();
            self.passwords.vault = self.data.vault_status;
            if self.data.vault_status != crate::pages::VaultStatus::Unlocked {
                // per esempio "password errata"
                self.passwords.note = self.data.message.clone().unwrap_or_default();
            }
            let r = self.onboarding.show(
                ui.ctx(),
                &colors,
                model,
                &st,
                (&self.data.import_sources, &self.passwords),
                &mut out.actions,
            );
            if r.theme_reset {
                model.custom_theme = None;
                out.theme_reset = true;
            }
            if r.prefs_changed {
                out.actions.push(Action::SaveUiPrefs);
            }
        }

        out.covering = self.palette.open
            || onboarding_open
            || show_sugg
            || self.home_covering
            || self.monitor_open
            || drawer_visible
            || pop_covering
            || Self::egui_popup_open(ui.ctx());

        // Il campo URL cede il focus quando si apre un popover.
        if std::mem::take(&mut self.release_url_focus) {
            ui.ctx().memory_mut(|m| m.surrender_focus(chrome::url_id()));
        }
        // Focus Win32: WebView2 (HWND figlio) lo ruba; lo riportiamo sulla finestra eframe
        // quando egui deve ricevere la tastiera.
        let ctx = ui.ctx();
        if !self.fullscreen {
            window_resize_grips(ctx);
        }
        let wants_kb = ctx.egui_wants_keyboard_input();
        let win_regained = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::WindowFocused(true)))
        });
        let click_in_shell = ctx.input(|i| i.pointer.any_pressed())
            && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
                !out.panes
                    .iter()
                    .any(|(id, r)| r.contains(p) && model.tab(*id).is_some_and(|t| !t.is_native()))
            });
        if (wants_kb && (!self.kb_prev || win_regained))
            || click_in_shell
            || std::mem::take(&mut self.refocus_next)
        {
            out.refocus_parent = true;
        }
        self.kb_prev = wants_kb;
        out
    }

    /// Solo per il self-test: apre un menu contestuale senza clic ("" = chiude).
    /// Apre il menu immagine nel punto `at` (punti della finestra).
    pub fn open_image_menu(&mut self, src: String, commands: Vec<String>, at: Pos2) {
        self.close_popovers();
        self.pop = popups::Pop::ImageMenu;
        self.pop_anchor = Rect::from_min_size(at, Vec2::ZERO);
        self.image_menu = Some((src, commands));
    }

    pub fn debug_context_menu(&mut self, kind: &str) {
        self.debug_menu = (!kind.is_empty()).then(|| kind.to_string());
    }

    /// Popup del menu contestuale di `resp`; in modalita' debug si apre da solo sulla risposta.
    pub(crate) fn ctx_popup<'a>(&self, resp: &egui::Response, kind: &str) -> egui::Popup<'a> {
        let p = egui::Popup::context_menu(resp);
        if self.debug_menu.as_deref() == Some(kind) {
            p.at_position(resp.rect.center()).open(true)
        } else {
            p
        }
    }

    /// True se un qualunque menu contestuale, sottomenu, ComboBox o popup di egui e aperto:
    /// le WebView (HWND figli Win32) devono nascondersi o taglierebbero il menu.
    pub fn egui_popup_open(ctx: &egui::Context) -> bool {
        // `Popup::is_any_open` legge `memory.any_popup_open()`; `ctx.any_popup_open()` guarda i layer.
        egui::Popup::is_any_open(ctx) || ctx.any_popup_open()
    }

    /// Il pannello di Claude e' a schermo.
    pub fn claude_shown(&self) -> bool {
        self.sidebar_open && self.right_claude && !self.right_collapsed
    }

    pub fn show_claude(&mut self) {
        self.sidebar_open = true;
        self.right_claude = true;
        self.right_collapsed = false;
    }

    /// Pannello destro: Claude, Google, oppure ridotto a una barra stretta.
    fn right_panel(&mut self, ui: &mut egui::Ui, model: &Model, c: &Colors, out: &mut ShellOutput) {
        if self.right_collapsed {
            let r = Rect::from_min_size(ui.max_rect().min, Vec2::new(28.0, 28.0));
            if crate::glyphs::button(
                ui,
                r,
                "rp_expand",
                crate::glyphs::Glyph::Sparkle,
                c.accent,
                c.surface_hover,
                None,
                "Espandi il pannello",
            ) {
                self.right_collapsed = false;
            }
            return;
        }
        if self.right_claude {
            if self.claude.show(ui, c, &mut out.actions) {
                self.sidebar_open = false;
            }
            return;
        }
        let tab = model.active_tab();
        let pc = crate::google::PanelCtx {
            blocked: tab.map_or(0, |t| t.blocked),
            secure: tab.is_some_and(|t| self.tab_secure(t)),
            dark_label: self.dark_mode_label,
        };
        match self
            .google_state
            .assistant_panel(ui, &self.google, c, &pc, &mut out.actions)
        {
            Some(crate::google::PanelCmd::Close) => out.actions.push(Action::GoogleToggleSidebar),
            Some(crate::google::PanelCmd::Collapse) => self.right_collapsed = true,
            Some(crate::google::PanelCmd::FindInPage) => self.open_find(),
            Some(crate::google::PanelCmd::Search(q)) => {
                self.palette.show();
                self.refocus_next = true;
                self.palette.query = q;
            }
            None => {}
        }
    }

    fn notice_bar(&mut self, ui: &mut egui::Ui, bar: &InfoBar, c: &Colors, out: &mut ShellOutput) {
        let more = self.info_bars.len() - 1;
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&bar.text).size(12.5).color(c.text));
            for (label, action) in &bar.buttons {
                if ui.button(label).clicked() {
                    out.actions.push(action.clone());
                    close = true;
                }
            }
            if ui.button("Chiudi avviso").clicked() {
                close = true;
            }
            if more > 0 {
                ui.label(
                    egui::RichText::new(format!("+{more}"))
                        .size(11.5)
                        .color(c.text_dim),
                );
            }
        });
        if close {
            self.close_info_bar(&bar.id);
        }
    }

    fn prompt_bar(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) {
        ui.horizontal_centered(|ui| {
            // la conferma di un eseguibile ha la precedenza: il download resta sospeso finche'
            // l'utente non sceglie
            if let Some((id, name)) = self.download_prompts.first().cloned() {
                crate::glyphs::draw(
                    ui.painter(),
                    egui::Rect::from_center_size(
                        ui.cursor().left_center() + egui::vec2(8.0, 0.0),
                        egui::Vec2::splat(14.0),
                    ),
                    c.text,
                    crate::glyphs::Glyph::ShieldOutline,
                );
                ui.add_space(20.0);
                // il nome lo sceglie il sito: resta una riga, con l'estensione vera in vista
                let name = crate::safe_text::elide_middle(&crate::safe_text::clean(&name), 48);
                let more = self.download_prompts.len() - 1;
                ui.label(
                    egui::RichText::new(format!(
                        "\u{201C}{name}\u{201D} e' un file eseguibile e puo' danneggiare il computer. Scaricarlo?{}",
                        if more > 0 {
                            format!(" (+{more} in attesa)")
                        } else {
                            String::new()
                        }
                    ))
                    .color(c.text),
                );
                if ui.button("Annulla").clicked() {
                    out.actions.push(Action::AnswerDownload { id, allow: false });
                    self.download_prompts.remove(0);
                }
                if ui.button("Scarica comunque").clicked() {
                    out.actions.push(Action::AnswerDownload { id, allow: true });
                    self.download_prompts.remove(0);
                }
            } else if let Some((tab, host)) = self.permission_prompt.clone() {
                crate::glyphs::draw(
                    ui.painter(),
                    egui::Rect::from_center_size(
                        ui.cursor().left_center() + egui::vec2(8.0, 0.0),
                        egui::Vec2::splat(14.0),
                    ),
                    c.text,
                    crate::glyphs::Glyph::Globe,
                );
                ui.add_space(20.0);
                let host = crate::safe_text::elide_start(&crate::safe_text::clean(&host), 48);
                ui.label(
                    egui::RichText::new(format!("{host} vuole inviarti notifiche")).color(c.text),
                );
                if ui.button("Consenti").clicked() {
                    out.actions
                        .push(Action::AnswerNotifications { tab, allow: true });
                    self.permission_prompt = None;
                }
                if ui.button("Blocca").clicked() {
                    out.actions
                        .push(Action::AnswerNotifications { tab, allow: false });
                    self.permission_prompt = None;
                }
            } else if let Some(text) = self.login_prompt.clone() {
                ui.label(egui::RichText::new(text).color(c.text));
                if ui.button("Salva").clicked() {
                    out.actions.push(Action::VaultSavePending);
                    self.login_prompt = None;
                }
                if ui.button("Ignora").clicked() {
                    out.actions.push(Action::VaultDismissPending);
                    self.login_prompt = None;
                }
            } else {
                ui.label(egui::RichText::new("Compila con:").color(c.text));
                for (id, user) in self.fill_options.clone() {
                    if ui
                        .button(if user.is_empty() {
                            "(senza utente)"
                        } else {
                            &user
                        })
                        .clicked()
                    {
                        out.actions.push(Action::VaultFillWith(id));
                        self.fill_picker_open = false;
                    }
                }
                if ui.button("Annulla").clicked() {
                    self.fill_picker_open = false;
                }
            }
        });
    }

    fn bookmarks_bar(&self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for b in self.data.bookmarks.iter().filter(|b| b.parent.is_none()) {
                let label = if b.title.is_empty() {
                    b.url.clone().unwrap_or_default()
                } else {
                    b.title.clone()
                };
                match &b.url {
                    Some(url) => {
                        if ui
                            .add(
                                egui::Button::new(egui::RichText::new(label).color(c.text))
                                    .frame(false),
                            )
                            .on_hover_text(url)
                            .clicked()
                        {
                            out.actions.push(Action::Navigate {
                                input: url.clone(),
                                new_tab: false,
                                split: false,
                            });
                        }
                    }
                    None => {
                        ui.menu_button(label, |ui| {
                            for child in self
                                .data
                                .bookmarks
                                .iter()
                                .filter(|x| x.parent.as_deref() == Some(&b.id))
                            {
                                if let Some(url) = &child.url
                                    && ui
                                        .button(if child.title.is_empty() {
                                            url
                                        } else {
                                            &child.title
                                        })
                                        .clicked()
                                {
                                    out.actions.push(Action::Navigate {
                                        input: url.clone(),
                                        new_tab: false,
                                        split: false,
                                    });
                                    ui.close();
                                }
                            }
                        });
                    }
                }
            }
        });
    }

    // ---- schede ---------------------------------------------------------------------

    fn find_bar(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) {
        ui.horizontal_centered(|ui| {
            ui.label(
                egui::RichText::new("Trova nella pagina:")
                    .size(12.5)
                    .color(c.text_dim),
            );
            let r = ui.add(egui::TextEdit::singleline(&mut self.find_text).desired_width(240.0));
            if self.focus_find {
                r.request_focus();
                self.focus_find = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let fwd = !ui.input(|i| i.modifiers.shift);
                out.actions.push(Action::FindNext {
                    text: self.find_text.clone(),
                    forward: fwd,
                });
                r.request_focus();
            }
            if ui.button("Precedente").clicked() {
                out.actions.push(Action::FindNext {
                    text: self.find_text.clone(),
                    forward: false,
                });
            }
            if ui.button("Successivo").clicked() {
                out.actions.push(Action::FindNext {
                    text: self.find_text.clone(),
                    forward: true,
                });
            }
            if icons::icon_button(
                ui,
                Vec2::splat(24.0),
                6,
                false,
                c.accent,
                c.surface_hover,
                "Chiudi ricerca (Esc)",
                |p, rect, col| icons::close_x(p, rect, col, 3.8),
                c.text_dim,
            ) || (r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)))
            {
                self.find_open = false;
                out.actions.push(Action::FindClose);
            }
        });
    }

    // ---- Content & Native Pages -----------------------------------------------------

    /// Nuova scheda nativa (nessuna WebView): vedi `crate::newtab`.
    fn newtab_page(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        model: &Model,
        c: &Colors,
        out: &mut ShellOutput,
    ) {
        let tabs: Vec<(TabId, String, String)> = model
            .tabs
            .iter()
            .map(|t| (t.id, t.title.clone(), t.url.clone()))
            .collect();
        let live: &[String] = if !self.live_for.is_empty() {
            &self.live
        } else {
            &[]
        };
        let input = crate::newtab::HomeInput {
            st: &self.settings.st,
            tz_offset_min: self.data.tz_offset_min,
            blocked: self.blocked_total,
            tabs: model.tabs.len(),
            saved_mb: self.res.saved_mb,
            sources: crate::suggest::Sources {
                tabs: &tabs,
                bookmarks: &self.data.bookmarks,
                history: &self.data.history,
                live,
                engine: &self.settings.st.search_engine,
                engine_custom: &self.settings.st.search_custom,
            },
            blank: model.ui_cfg.newtab_blank,
        };
        // i controlli della Home non escono mai dal riquadro
        let mut home_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        home_ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        let r = self
            .home
            .show(&mut home_ui, rect, &input, c, &mut out.actions);
        self.home_covering = r.covering;
    }

    /// Dropdown dei suggerimenti della barra indirizzi. Restituisce true se e' visibile.
    fn omnibox_dropdown(&mut self, ui: &mut egui::Ui, c: &Colors, out: &mut ShellOutput) -> bool {
        if !self.sugg.open || self.sugs.is_empty() {
            return false;
        }
        let (rect, picked) = crate::suggest::draw(
            ui.ctx(),
            ui.scope_id().with("url_suggestions"),
            c,
            self.omnibox_rect,
            &self.sugs,
            self.sugg.selected,
        );
        self.sugg.rect = rect;
        if let Some(p) = picked {
            let alt = ui.input(|i| i.modifiers.alt || i.modifiers.command);
            if let Some(s) = self.sugs.get(p.index).cloned() {
                self.apply_suggestion(s, alt, out);
            }
            self.sugg.close();
            self.url_editing = false;
            self.last_synced = (0, String::new());
        }
        true
    }

    fn apply_suggestion(&mut self, s: crate::suggest::Sug, new_tab: bool, out: &mut ShellOutput) {
        if let crate::suggest::SugKind::Tab(tab) = s.kind
            && !new_tab
        {
            out.actions.push(Action::Activate(tab));
        } else {
            out.actions.push(Action::Navigate {
                input: s.target,
                new_tab,
                split: false,
            });
        }
    }

    fn palette_ui(&mut self, ui: &mut egui::Ui, model: &Model, c: &Colors, out: &mut ShellOutput) {
        if self.palette.asked != self.palette.query {
            self.palette.asked.clone_from(&self.palette.query);
            out.actions
                .push(Action::cmd("center_query", self.palette.query.clone()));
        }
        let results = palette::results(
            &palette::Sources {
                model,
                st: &self.settings.st,
                bookmarks: &self.data.bookmarks,
                downloads: &self.data.downloads,
                feed: &self.palette.feed,
                projects: &self.palette.projects,
            },
            &self.palette.query,
        );
        if !results.is_empty() {
            self.palette.selected = self.palette.selected.min(results.len() - 1);
        }
        let (down, up, enter, mods) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Enter),
                i.modifiers,
            )
        });
        if down && self.palette.selected + 1 < results.len() {
            self.palette.selected += 1;
        }
        if up && self.palette.selected > 0 {
            self.palette.selected -= 1;
        }
        let mut chosen: Option<usize> = None;
        let width = 660.0_f32.min(ui.ctx().content_rect().width() - 32.0);
        egui::Window::new("palette")
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 82.0))
            .default_width(width)
            .frame(
                egui::Frame::popup(ui.style())
                    .fill(c.surface)
                    .stroke(Stroke::new(1.2, c.accent.gamma_multiply(0.75)))
                    .corner_radius(CornerRadius::same(R))
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    icons::search(ui.painter(), ir, c.accent);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.palette.query)
                            .frame(egui::Frame::NONE)
                            .font(FontId::proportional(15.0))
                            .hint_text(
                                "Cerca ovunque o scrivi un comando: apri GitHub in vista divisa",
                            )
                            .desired_width(width - 60.0),
                    );
                    if self.palette.just_opened {
                        r.request_focus();
                        self.palette.just_opened = false;
                    }
                    if r.changed() {
                        self.palette.selected = 0;
                    }
                });
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
                for (i, item) in results.iter().enumerate() {
                    let sel = i == self.palette.selected;
                    let tall = item.kind == palette::Kind::Plan && item.label.len() > 60;
                    let (rect, resp) = ui.allocate_exact_size(
                        Vec2::new(width - 28.0, if tall { 44.0 } else { 30.0 }),
                        Sense::click(),
                    );
                    crate::a11y::choice(
                        &resp,
                        &format!("{}: {}", item.kind.label(), item.label),
                        sel,
                    );
                    if sel || resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(R),
                            if sel {
                                c.accent.gamma_multiply(0.22)
                            } else {
                                c.surface_hover
                            },
                        );
                    }
                    let p = ui.painter();
                    let plan = item.kind == palette::Kind::Plan;
                    p.text(
                        pos2(rect.left() + 10.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        item.kind.label(),
                        FontId::proportional(10.8),
                        if plan { c.accent } else { c.text_dim },
                    );
                    let hint: String = item.hint.chars().take(28).collect();
                    let hint = p.layout_no_wrap(hint, FontId::proportional(11.2), c.text_dim);
                    let text = Rect::from_min_max(
                        pos2(rect.left() + 88.0, rect.top()),
                        pos2(rect.right() - hint.size().x - 20.0, rect.bottom()),
                    );
                    let mut job = egui::text::LayoutJob::simple(
                        item.label.clone(),
                        FontId::proportional(13.2),
                        if sel || plan { c.accent } else { c.text },
                        text.width().max(40.0),
                    );
                    // il piano si legge per intero, il resto sta su una riga
                    job.wrap.max_rows = if plan { 2 } else { 1 };
                    let g = p.layout_job(job);
                    p.galley(
                        pos2(text.left(), rect.center().y - g.size().y / 2.0),
                        g,
                        c.text,
                    );
                    p.galley(
                        pos2(
                            rect.right() - 10.0 - hint.size().x,
                            rect.center().y - hint.size().y / 2.0,
                        ),
                        hint,
                        c.text_dim,
                    );
                    if resp.clicked() {
                        chosen = Some(i);
                    }
                }
            });
        if enter && !results.is_empty() {
            chosen = Some(self.palette.selected);
        }
        if let Some(i) = chosen {
            let mut action = results[i].action.clone();
            if let Action::Navigate { new_tab, split, .. } = &mut action {
                *new_tab |= mods.command;
                *split = mods.shift;
            }
            self.palette.close();
            if action == Action::cmd("open_find", "") {
                self.open_find();
            } else {
                out.actions.push(action);
            }
        }
    }

    /// Una pagina e' passata a schermo intero (o ne e' uscita). La barra degli indirizzi non si
    /// vede piu' e la pagina potrebbe disegnarne una finta: per qualche secondo Chrust dice chi
    /// occupa lo schermo e come uscirne.
    pub fn page_fullscreen(&mut self, on: bool, host: &str) {
        self.fullscreen = on;
        self.fs_notice = on.then(|| {
            let host = crate::safe_text::elide_start(&crate::safe_text::clean(host), 60);
            (
                format!("{host} è a schermo intero · premi Esc per uscire"),
                std::time::Instant::now() + std::time::Duration::from_secs(5),
            )
        });
    }

    fn fullscreen_notice(&mut self, ui: &egui::Ui, c: &Colors) {
        let Some((text, until)) = self.fs_notice.clone() else {
            return;
        };
        let now = std::time::Instant::now();
        if !self.fullscreen || now >= until {
            self.fs_notice = None;
            return;
        }
        ui.ctx().request_repaint_after(until - now);
        // area in primo piano: la WebView viene ritagliata sotto, la pagina non puo' coprirla
        egui::Area::new(ui.scope_id().with("fullscreen_notice"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 24.0))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.border))
                    .corner_radius(CornerRadius::same(R))
                    .inner_margin(egui::Margin::symmetric(16, 10))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(egui::RichText::new(text).size(13.5).color(c.text))
                                .extend(),
                        );
                    });
            });
    }

    fn notice_toast(&mut self, ui: &mut egui::Ui, c: &Colors) {
        let Some(msg) = self.notice.clone() else {
            return;
        };
        let mut dismiss = false;
        egui::Area::new(ui.scope_id().with("notice_toast"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -16.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.accent.gamma_multiply(0.6)))
                    .corner_radius(CornerRadius::same(R))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&msg).size(12.2).color(c.text));
                            if icons::icon_button(
                                ui,
                                Vec2::splat(20.0),
                                5,
                                false,
                                c.accent,
                                c.surface_hover,
                                "Chiudi notifica",
                                |p, r, col| icons::close_x(p, r, col, 3.4),
                                c.text_dim,
                            ) {
                                dismiss = true;
                            }
                        });
                    });
            });
        if dismiss {
            self.notice = None;
        }
    }

    /// Popup aggiornamento (in alto a destra, sopra la pagina: l'area viene ritagliata dalla
    /// WebView come per gli altri popup).
    fn update_card(&mut self, ui: &mut egui::Ui, c: &Colors, actions: &mut Vec<Action>) {
        use crate::widgets::{primary_button, secondary_button};
        let Some(view) = self.update.clone() else {
            return;
        };
        egui::Area::new(ui.scope_id().with("update_card"))
            .order(egui::Order::Foreground)
            .anchor(Align2::RIGHT_TOP, Vec2::new(-16.0, 92.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(c.surface)
                    .stroke(Stroke::new(1.0, c.accent.gamma_multiply(0.6)))
                    .corner_radius(CornerRadius::same(R + 3))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(300.0);
                        ui.spacing_mut().item_spacing.y = 6.0;
                        let title = |ui: &mut egui::Ui, t: &str| {
                            ui.label(egui::RichText::new(t).size(13.5).strong().color(c.text));
                        };
                        let dim = |ui: &mut egui::Ui, t: &str| {
                            ui.label(egui::RichText::new(t).size(12.0).color(c.text_dim));
                        };
                        match &view {
                            UpdateView::Available { version, notes } => {
                                title(ui, "Aggiornamento disponibile");
                                dim(ui, &format!("Chrust {version} è pronto da installare."));
                                if !notes.trim().is_empty() {
                                    let short: String = notes.chars().take(220).collect();
                                    ui.label(
                                        egui::RichText::new(short.trim())
                                            .size(11.5)
                                            .color(c.text),
                                    );
                                }
                                dim(
                                    ui,
                                    "Al termine Chrust si riavvia e riapre le schede dove le avevi lasciate.",
                                );
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if primary_button(ui, c, "Aggiorna ora").clicked() {
                                        actions.push(Action::UpdateInstall);
                                    }
                                    if secondary_button(ui, c, "Più tardi").clicked() {
                                        actions.push(Action::UpdateLater);
                                    }
                                });
                            }
                            UpdateView::Downloading {
                                version,
                                done,
                                total,
                            } => {
                                title(ui, &format!("Download di Chrust {version}"));
                                let frac = if *total > 0 {
                                    (*done as f32 / *total as f32).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
                                let text = if *total > 0 {
                                    format!(
                                        "{:.1} / {:.1} MB  ({:.0}%)",
                                        mb(*done),
                                        mb(*total),
                                        frac * 100.0
                                    )
                                } else {
                                    format!("{:.1} MB", mb(*done))
                                };
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .desired_width(300.0)
                                        .desired_height(8.0)
                                        .fill(c.accent)
                                        .corner_radius(CornerRadius::same(4)),
                                );
                                dim(ui, &text);
                                if secondary_button(ui, c, "Annulla").clicked() {
                                    actions.push(Action::UpdateCancel);
                                }
                            }
                            UpdateView::Restarting { version } => {
                                title(ui, &format!("Installazione di Chrust {version}"));
                                dim(ui, "Riavvio in corso: le schede verranno riaperte...");
                            }
                            UpdateView::Failed { message } => {
                                title(ui, "Aggiornamento non riuscito");
                                ui.label(egui::RichText::new(message).size(12.0).color(c.danger()));
                                ui.horizontal(|ui| {
                                    if primary_button(ui, c, "Riprova").clicked() {
                                        actions.push(Action::UpdateInstall);
                                    }
                                    if secondary_button(ui, c, "Chiudi").clicked() {
                                        actions.push(Action::UpdateLater);
                                    }
                                });
                            }
                        }
                    });
            });
    }
}

/// Stato del popup di aggiornamento, impostato dall'app.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateView {
    Available {
        version: String,
        notes: String,
    },
    Downloading {
        version: String,
        done: u64,
        total: u64,
    },
    Restarting {
        version: String,
    },
    Failed {
        message: String,
    },
}

/// Bordi e angoli di ridimensionamento per finestra senza barra del titolo di sistema.
fn window_resize_grips(ctx: &egui::Context) {
    use egui::{CursorIcon, ResizeDirection};
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if is_max {
        return;
    }
    let r = ctx.content_rect();
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let edge = 5.0;
    let corner = 11.0;
    // Evita conflitti col pulsante Chiudi in alto a destra (solo sui 3 px estremi del bordo).
    let left_c = p.x - r.left() < corner;
    let right_c = r.right() - p.x < corner;
    let top_c = p.y - r.top() < corner;
    let bot_c = r.bottom() - p.y < corner;
    let left_e = p.x - r.left() < edge;
    let right_e = r.right() - p.x < edge;
    let top_e = p.y - r.top() < 4.0;
    let bot_e = r.bottom() - p.y < edge;

    let hit = if left_e && top_c || top_e && left_c {
        Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe))
    } else if right_e && top_c || top_e && right_c {
        Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw))
    } else if left_e && bot_c || bot_e && left_c {
        Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw))
    } else if right_e && bot_c || bot_e && right_c {
        Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe))
    } else if left_e {
        Some((ResizeDirection::West, CursorIcon::ResizeHorizontal))
    } else if right_e {
        Some((ResizeDirection::East, CursorIcon::ResizeHorizontal))
    } else if top_e {
        Some((ResizeDirection::North, CursorIcon::ResizeVertical))
    } else if bot_e {
        Some((ResizeDirection::South, CursorIcon::ResizeVertical))
    } else {
        None
    };

    if let Some((dir, icon)) = hit {
        ctx.set_cursor_icon(icon);
        if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }
}

fn close_on_outside_click(ui: &egui::Ui, popup: Rect, trigger: Rect, flag: &mut bool) {
    if !*flag || popup == Rect::NOTHING {
        return;
    }
    let clicked_pos: Option<Pos2> = ui.ctx().input(|i| {
        if i.pointer.any_pressed() {
            i.pointer.interact_pos()
        } else {
            None
        }
    });
    if let Some(p) = clicked_pos
        && !popup.contains(p)
        && !trigger.contains(p)
    {
        *flag = false;
    }
}

/// "This tab has crashed" page with a reload button (§3.12).
fn crash_page(ui: &mut egui::Ui, rect: Rect, t: &TabModel, c: &Colors, out: &mut ShellOutput) {
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    child.painter().rect_filled(rect, 0.0, c.bg);
    child.add_space((rect.height() * 0.3).min(220.0));
    child.label(
        egui::RichText::new("Questa scheda si è arrestata")
            .size(24.0)
            .strong()
            .color(c.text),
    );
    child.add_space(8.0);
    child.label(egui::RichText::new(crate::safe_text::short_url(&t.url)).color(c.text_dim));
    child.add_space(16.0);
    if child.button("Ricarica scheda").clicked() {
        out.actions.push(Action::Recover(t.id));
    }
}

/// Lettere di `a` che non si ritrovano, nello stesso ordine, in `b`.
fn differing(a: &str, b: &str) -> Vec<bool> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let w = b.len() + 1;
    let mut t = vec![0u16; (a.len() + 1) * w];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            t[i * w + j] = if a[i] == b[j] {
                t[(i + 1) * w + j + 1] + 1
            } else {
                t[(i + 1) * w + j].max(t[i * w + j + 1])
            };
        }
    }
    let mut out = vec![true; a.len()];
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out[i] = false;
            i += 1;
            j += 1;
        } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Avviso dello scudo al posto della pagina: motivo, confronto tra i due indirizzi e scelta.
fn fraud_page(
    ui: &mut egui::Ui,
    rect: Rect,
    tab: TabId,
    f: &Fraud,
    c: &Colors,
    out: &mut ShellOutput,
) {
    let red = egui::Color32::from_rgb(0xC6, 0x28, 0x28);
    ui.painter().rect_filled(rect, 0.0, c.surface);
    let w = (rect.width() - 48.0).clamp(200.0, 620.0);
    let x = rect.center().x - w / 2.0;
    let top = rect.top() + (rect.height() * 0.14).min(90.0);
    let col = Rect::from_min_max(pos2(x, top), pos2(x + w, rect.bottom()));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(col));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut ui;
    ui.label(
        egui::RichText::new("Questo sito potrebbe essere falso")
            .size(24.0)
            .strong()
            .color(red),
    );
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(
            "Non scrivere password o altri dati finche' non hai controllato l'indirizzo.",
        )
        .size(14.0)
        .color(c.text),
    );
    ui.add_space(14.0);
    for r in &f.reasons {
        ui.label(egui::RichText::new(r).size(13.5).color(c.text));
    }
    ui.add_space(14.0);
    let font = |s: f32| egui::FontId::monospace(s);
    let row = |ui: &mut egui::Ui, name: &str, job: egui::text::LayoutJob| {
        ui.horizontal(|ui| {
            ui.add_sized(
                [120.0, 26.0],
                egui::Label::new(egui::RichText::new(name).size(12.5).color(c.text_dim)),
            );
            ui.label(job);
        });
    };
    let mut open = egui::text::LayoutJob::default();
    let marks = differing(&f.host, &f.real);
    for (ch, bad) in f.host.chars().zip(marks) {
        let bad = bad && !f.real.is_empty();
        open.append(
            &ch.to_string(),
            0.0,
            egui::TextFormat {
                font_id: font(18.0),
                color: if bad { egui::Color32::WHITE } else { c.text },
                background: if bad { red } else { egui::Color32::TRANSPARENT },
                ..Default::default()
            },
        );
    }
    row(ui, "Aperto adesso", open);
    if !f.real.is_empty() {
        let real = egui::text::LayoutJob::simple_singleline(f.real.clone(), font(18.0), c.text);
        row(ui, "Sito vero", real);
    }
    if f.raw != f.host {
        ui.label(
            egui::RichText::new(format!("Scritto davvero cosi': {}", f.raw))
                .size(12.0)
                .color(c.text_dim),
        );
    }
    ui.add_space(20.0);
    let id = tab.to_string();
    ui.horizontal_wrapped(|ui| {
        if crate::widgets::primary_button(ui, c, "Torna indietro").clicked() {
            out.actions.push(Action::cmd("shield_back", &id));
        }
        if !f.real.is_empty()
            && crate::widgets::secondary_button(ui, c, &format!("Vai a {}", f.real)).clicked()
        {
            out.actions.push(Action::cmd("shield_real", &id));
        }
    });
    ui.add_space(26.0);
    if ui
        .link(
            egui::RichText::new("Ho controllato: e' il sito giusto, mostra la pagina")
                .size(12.0)
                .color(c.text_dim),
        )
        .clicked()
    {
        out.actions.push(Action::cmd("shield_trust", &id));
    }
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(
            "Il controllo avviene solo su questo PC: nessun indirizzo viene inviato.",
        )
        .size(11.5)
        .color(c.text_dim),
    );
}

fn host_letter(t: &TabModel) -> String {
    if t.is_native() {
        return "+".into();
    }
    let host = t.url.split("://").nth(1).unwrap_or(&t.url);
    let host = host.trim_start_matches("www.");
    match host.chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().to_string(),
        Some(_) => "•".to_string(),
        None => String::new(),
    }
}

/// Divide `content` in riquadri (uno per misura in `sizes`) e restituisce anche i divisori.
/// Lo spazio disponibile per i riquadri (senza divisori) e' `split_span`.
pub fn pane_rects(content: Rect, dir: SplitDir, sizes: &[f32]) -> (Vec<Rect>, Vec<Rect>) {
    let n = sizes.len().max(1);
    let span = split_span(content, dir, n);
    let vertical = dir == SplitDir::Vertical;
    let (mut panes, mut gaps) = (Vec::with_capacity(n), Vec::with_capacity(n - 1));
    let start = if vertical {
        content.left()
    } else {
        content.top()
    };
    let end = if vertical {
        content.right()
    } else {
        content.bottom()
    };
    let mut pos = start;
    let mut acc = 0.0;
    for (i, s) in sizes.iter().enumerate() {
        acc += s;
        let next = if i + 1 == n {
            end
        } else {
            (start + span * acc + SPLIT_GAP * i as f32).round()
        };
        let r = if vertical {
            Rect::from_min_max(pos2(pos, content.top()), pos2(next, content.bottom()))
        } else {
            Rect::from_min_max(pos2(content.left(), pos), pos2(content.right(), next))
        };
        panes.push(r);
        if i + 1 < n {
            gaps.push(if vertical {
                Rect::from_min_size(
                    pos2(next, content.top()),
                    Vec2::new(SPLIT_GAP, content.height()),
                )
            } else {
                Rect::from_min_size(
                    pos2(content.left(), next),
                    Vec2::new(content.width(), SPLIT_GAP),
                )
            });
        }
        pos = next + SPLIT_GAP;
    }
    (panes, gaps)
}

/// Lunghezza totale dei riquadri lungo la direzione della divisione (divisori esclusi).
pub fn split_span(content: Rect, dir: SplitDir, panes: usize) -> f32 {
    let total = if dir == SplitDir::Vertical {
        content.width()
    } else {
        content.height()
    };
    (total - SPLIT_GAP * panes.saturating_sub(1) as f32).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La combinazione vera, dalla finestra: servono tutti e quattro i tasti, e la schermata non
    /// lascia passare altri comandi.
    #[test]
    fn privacy_needs_the_whole_combination() {
        let ctx = egui::Context::default();
        let (mut shell, mut model) = (Shell::new(), Model::new());
        let mut press = |shell: &mut Shell, keys: &[Key], shift: bool| {
            let modifiers = egui::Modifiers {
                ctrl: true,
                command: true,
                shift,
                ..Default::default()
            };
            let mut actions = Vec::new();
            for down in [true, false] {
                let events = keys
                    .iter()
                    .map(|k| egui::Event::Key {
                        key: *k,
                        physical_key: None,
                        pressed: down,
                        repeat: false,
                        modifiers,
                    })
                    .collect();
                let input = egui::RawInput {
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    actions.extend(shell.show(ui, &mut model).actions);
                });
                out.textures_delta.clear();
            }
            actions
        };
        press(&mut shell, &[Key::P], true);
        press(&mut shell, &[Key::Space], true);
        press(&mut shell, &[Key::Space, Key::P], false);
        assert!(!shell.privacy.locked());
        press(&mut shell, &[Key::Space, Key::P], true);
        assert!(shell.privacy.locked());
        assert!(press(&mut shell, &[Key::T], false).is_empty());
        press(&mut shell, &[Key::Escape], false);
        assert!(shell.privacy.locked());
        std::thread::sleep(std::time::Duration::from_millis(550));
        press(&mut shell, &[Key::P, Key::Space], true);
        assert!(!shell.privacy.locked());
        assert!(press(&mut shell, &[Key::T], false).contains(&Action::NewTab));
    }

    /// Dall'elenco delle estensioni, un clic su RustPass apre il riquadro sotto lo stesso pulsante
    /// e non una scheda. Poi una voce del sito, una di un altro sito e una pagina non protetta.
    #[test]
    fn rustpass_opens_a_small_panel_under_the_button() {
        use crate::rustpass::{ExtOpen, Login, Status};
        let ctx = egui::Context::default();
        let (mut shell, mut model) = (Shell::new(), Model::new());
        // un clic (se c'e' un punto), poi i testi a schermo
        let mut step = |shell: &mut Shell, at: Option<Pos2>| {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let events = at.map_or_else(Vec::new, |p| {
                vec![
                    egui::Event::PointerMoved(p),
                    button(p, true),
                    button(p, false),
                ]
            });
            let (mut actions, mut texts) = (Vec::new(), Vec::new());
            for e in events.into_iter().map(Some).chain([None, None]) {
                let input = egui::RawInput {
                    events: e.into_iter().collect(),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    actions.extend(shell.show(ui, &mut model).actions);
                });
                out.textures_delta.clear();
                texts.clear();
                for s in &out.shapes {
                    if let egui::Shape::Text(t) = &s.shape {
                        let at = t.galley.rect.translate(t.pos.to_vec2());
                        texts.push((t.galley.text().to_string(), at));
                    }
                }
            }
            (actions, texts)
        };
        let find = |texts: &[(String, Rect)], what: &str| {
            let hit = texts.iter().find(|t| t.0.contains(what));
            hit.unwrap_or_else(|| panic!("manca {what} in {texts:?}")).1
        };
        let has = |actions: &[Action], name: &str, arg: &str| {
            actions.contains(&Action::Cmd {
                name: name.into(),
                arg: arg.into(),
            })
        };

        let anchor = Rect::from_min_size(pos2(1000.0, 50.0), Vec2::splat(26.0));
        shell.extensions = vec![("RustPass".into(), ExtOpen::Passwords)];
        shell.pop = popups::Pop::Ext;
        shell.pop_anchor = anchor;
        let (_, texts) = step(&mut shell, None);
        let (actions, texts) = step(&mut shell, Some(find(&texts, "RustPass").center()));
        assert!(shell.rustpass_open() && has(&actions, "rustpass_open", ""));
        assert!(!actions.iter().any(|a| matches!(a, Action::Navigate { .. })));
        let title = find(&texts, "Chiedo a RustPass");
        assert!(title.top() > anchor.bottom() && title.top() < anchor.bottom() + 90.0);
        assert!(title.left() > anchor.right() - 340.0 && title.right() < anchor.right());

        let login = |id: &str, user: &str, host: &str, here| Login {
            id: id.into(),
            title: user.into(),
            user: user.into(),
            host: host.into(),
            here,
        };
        shell.rustpass.status = Status::Ready;
        shell.rustpass.site = "sito.test".into();
        shell.rustpass.safe = true;
        shell.rustpass.total = 2;
        shell.rustpass.items = vec![
            login("1", "mario", "sito.test", true),
            login("2", "carla", "altro.test", false),
        ];
        let (_, texts) = step(&mut shell, None);
        find(&texts, "sito.test");
        let (mario, carla) = (find(&texts, "mario"), find(&texts, "carla"));
        let (actions, _) = step(&mut shell, Some(mario.center()));
        assert!(has(&actions, "rustpass_fill", "1"));
        let (actions, _) = step(&mut shell, Some(carla.center()));
        assert!(has(&actions, "rustpass_site", "altro.test"));
        assert!(!has(&actions, "rustpass_fill", "2"));

        // connessione non protetta: la voce si vede ma non si inserisce
        shell.rustpass.safe = false;
        let (_, texts) = step(&mut shell, None);
        find(&texts, "Connessione non protetta");
        let (actions, _) = step(&mut shell, Some(find(&texts, "mario").center()));
        assert!(shell.rustpass_open() && !has(&actions, "rustpass_fill", "1"));

        // la chiave nella barra apre lo stesso riquadro sotto di se' e lo richiude
        shell.close_popovers();
        step(&mut shell, None);
        let key = shell.key_btn_rect;
        let (actions, texts) = step(&mut shell, Some(key.center()));
        assert!(shell.rustpass_open() && has(&actions, "rustpass_open", ""));
        assert!(find(&texts, "Chiedo a RustPass").top() > key.bottom());
        step(&mut shell, Some(key.center()));
        assert!(!shell.rustpass_open());
        // senza RustPass propone di installarlo
        shell.extensions.clear();
        let (actions, _) = step(&mut shell, Some(key.center()));
        assert!(!shell.rustpass_open() && has(&actions, "pw_setup", ""));
    }

    #[test]
    fn split_rects_tile_the_content() {
        let content = Rect::from_min_size(pos2(0.0, 80.0), Vec2::new(1000.0, 600.0));
        let (p, g) = pane_rects(content, SplitDir::Vertical, &[0.5, 0.5]);
        assert_eq!(p[0].left(), 0.0);
        assert_eq!(p[0].right(), g[0].left());
        assert_eq!(g[0].right(), p[1].left());
        assert_eq!(p[1].right(), 1000.0);
        let (p, g) = pane_rects(content, SplitDir::Horizontal, &[0.25, 0.75]);
        assert_eq!(p[0].bottom(), g[0].top());
        assert_eq!(g[0].bottom(), p[1].top());
        assert_eq!(p[1].bottom(), 680.0);
        // quattro riquadri: affiancati senza buchi ne' sovrapposizioni
        let (p, g) = pane_rects(content, SplitDir::Vertical, &[0.25; 4]);
        assert_eq!((p.len(), g.len()), (4, 3));
        for i in 0..3 {
            assert_eq!(p[i].right(), g[i].left());
            assert_eq!(g[i].right(), p[i + 1].left());
            assert!((p[i].width() - 245.5).abs() <= 1.0, "{}", p[i].width());
        }
        assert_eq!(p[3].right(), 1000.0);
    }
}
