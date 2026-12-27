//! `chrust://settings`: studio a due colonne (menu categorie + card), 100% nativo.

use crate::actions::Action;
use crate::appearance::{Appearance, AppearanceResult};
use crate::glyphs::{self, Glyph};
use crate::google::{AccountState, GoogleView};
use crate::model::{Model, NativePage};
use crate::newtab::HomeState;
use crate::omnibox;
use crate::pages::{PagesData, VaultStatus};
use crate::theme::Palette as Colors;
use crate::widgets;
use common::settings::Settings;
use egui::{
    Align2, Color32, CornerRadius, FontId, Key, Modifiers, Rect, RichText, Sense, Vec2, pos2,
};

#[derive(Debug, Clone, Default)]
pub struct ScriptItem {
    pub file: String,
    pub name: String,
    pub css: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SettingsView {
    /// Copia delle impostazioni correnti (fonte di verita': l'app).
    pub st: Settings,
    pub hardware_profile: String,
    pub data_dir: String,
    pub logs_dir: String,
    pub webview_version: String,
    pub app_version: String,
    pub exe_path: String,
    pub installed: bool,
    pub download_effective: String,
    pub scripts: Vec<ScriptItem>,
    /// (lista, stato) delle liste filtri.
    pub filters: Vec<(String, String)>,
    pub filters_busy: bool,
    pub adblock_ready: bool,
    pub error: Option<String>,
    pub message: Option<String>,
}

pub use crate::shortcuts::{SHORTCUTS, effective_binding, parse_binding};

/// Impostazioni che si accendono e spengono, raggiungibili dal centro di comando:
/// (chiave in `Settings`, etichetta).
pub const SWITCHES: &[(&str, &str)] = &[
    ("ask_download_path", "Chiedi dove salvare ogni file"),
    ("auto_update", "Controlla automaticamente gli aggiornamenti"),
    (
        "update_guard",
        "Torna indietro se un aggiornamento non parte",
    ),
    ("safe_mode_auto", "Modalita' sicura dopo tre avvii falliti"),
    ("notifications", "Notifiche di sistema"),
    ("close_to_tray", "Resta attivo nell'area di notifica"),
    ("start_with_windows", "Avvia con Windows"),
    ("ultra_ram", "Modalita' Ultra-Risparmio RAM"),
    ("hw_accel", "Usa accelerazione grafica quando disponibile"),
    ("autoplay_media", "Riproduci audio e video senza clic"),
    ("protect_audio", "Proteggi schede con audio"),
    ("protect_pinned", "Proteggi schede fissate"),
    ("hibernate_previews", "Ibernazione invisibile"),
    ("adblock_enabled", "Blocco annunci globale"),
    ("suggest_google", "Suggerimenti Google"),
    ("https_only", "Solo HTTPS"),
    ("fraud_shield", "Scudo anti-truffa"),
    ("claude", "Claude puo' usare i siti che consenti"),
    ("keep_sessions", "Conserva gli accessi cambiando Workspace"),
    ("vault_save_prompt", "Proponi di salvare le password"),
    (
        "rustpass_autofill",
        "Compila da solo gli accessi con RustPass",
    ),
    ("timeline", "Registra le istantanee"),
    ("rules", "Regole automatiche attive"),
    ("extensions", "Consenti le estensioni"),
    ("web_apps", "Siti come app"),
    ("archive", "Archivio delle pagine"),
    ("projects", "Progetti"),
    ("macros", "Registratore di azioni"),
    ("disposable_sites", "Siti usa e getta"),
    ("media_center", "Centro multimediale"),
    (
        "duck_in_calls",
        "Abbassa gli altri audio durante una chiamata",
    ),
    ("predictor", "Prepara le schede probabili"),
];

/// Titolo e parole chiave di ogni sezione.
pub fn sections() -> impl Iterator<Item = (&'static str, &'static str)> {
    CATS.iter().map(|c| (c.1, c.3))
}

fn format_binding(m: Modifiers, key: Key) -> String {
    let mut s = String::new();
    if m.command {
        s.push_str("Ctrl+");
    }
    if m.alt {
        s.push_str("Alt+");
    }
    if m.shift {
        s.push_str("Maiusc+");
    }
    s.push_str(key.name());
    s
}

fn pretty_binding(s: &str) -> String {
    s.replace("ArrowLeft", "Sinistra")
        .replace("ArrowRight", "Destra")
        .replace("Comma", ",")
        .replace("Escape", "Esc")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cat {
    General,
    Look,
    Perf,
    Privacy,
    Workspaces,
    Passwords,
    Google,
    Scripts,
    Shortcuts,
    System,
}

const CATS: [(Cat, &str, Glyph, &str); 10] = [
    (
        Cat::General,
        "Generale",
        Glyph::Gear,
        "avvio motore ricerca download browser predefinito importa",
    ),
    (
        Cat::Look,
        "Aspetto e Home",
        Glyph::Layers,
        "tema colori preset schede densita angoli sfondo home orologio",
    ),
    (
        Cat::Perf,
        "Schede e Prestazioni",
        Glyph::Chip,
        "ram cpu risorse sospendi iberna memoria whitelist",
    ),
    (
        Cat::Privacy,
        "Privacy e Blocco annunci",
        Glyph::ShieldCheck,
        "adblock annunci tracker dark mode cancella dati cronologia cookie",
    ),
    (
        Cat::Workspaces,
        "Workspace",
        Glyph::Briefcase,
        "profili spazi lavoro",
    ),
    (
        Cat::Passwords,
        "Password",
        Glyph::Key,
        "vault cassaforte dpapi hello csv",
    ),
    (
        Cat::Google,
        "Account Google e Sync",
        Glyph::Sync,
        "gmail drive oauth sincronizzazione client id",
    ),
    (
        Cat::Scripts,
        "Userscript e CSS",
        Glyph::Wrench,
        "script css estensioni",
    ),
    (
        Cat::Shortcuts,
        "Scorciatoie da tastiera",
        Glyph::Equalize,
        "tasti combinazioni",
    ),
    (
        Cat::System,
        "Sistema e Info",
        Glyph::Help,
        "versione webview percorsi log installazione",
    ),
];

pub struct SettingsState {
    cat: Cat,
    search: String,
    startup_url: String,
    custom_engine: String,
    synced: bool,
    wl_add: String,
    site_add: String,
    dark_add: String,
    sc_key: String,
    sc_url: String,
    ws_new_name: String,
    identity_new: String,
    /// Nomi in modifica, per id.
    identity_names: std::collections::HashMap<String, String>,
    /// Identita' di cui si sta confermando l'eliminazione.
    identity_delete: Option<String>,
    ws_new_color: Color32,
    ws_edit: Option<(String, String, Color32)>,
    client_id: String,
    client_secret: String,
    sync_pass: String,
    sc_search: String,
    capturing: Option<String>,
    clear_hist: bool,
    clear_dl: bool,
    clear_cache: bool,
    clear_confirm: bool,
    scroll_to: Option<f32>,
    pub appearance: Appearance,
}

impl SettingsState {
    /// Apre la sezione con questo titolo.
    pub fn go_to(&mut self, title: &str) {
        if let Some(c) = CATS.iter().find(|c| c.1 == title) {
            self.cat = c.0;
            self.search.clear();
        }
    }
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            cat: Cat::General,
            search: String::new(),
            startup_url: String::new(),
            custom_engine: String::new(),
            synced: false,
            wl_add: String::new(),
            site_add: String::new(),
            dark_add: String::new(),
            sc_key: String::new(),
            sc_url: String::new(),
            ws_new_name: String::new(),
            ws_new_color: Color32::from_rgb(0x16, 0xA3, 0x4A),
            ws_edit: None,
            identity_new: String::new(),
            identity_names: Default::default(),
            identity_delete: None,
            client_id: String::new(),
            client_secret: String::new(),
            sync_pass: String::new(),
            sc_search: String::new(),
            capturing: None,
            clear_hist: true,
            clear_dl: false,
            clear_cache: false,
            clear_confirm: false,
            scroll_to: None,
            appearance: Appearance::default(),
        }
    }
}

fn set(key: &str, value: impl Into<String>) -> Action {
    Action::SettingsSet {
        key: key.into(),
        value: value.into(),
    }
}

fn lines(list: &[String]) -> String {
    list.join("\n")
}

fn hex_of(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

/// Password in un campo con lo stesso stile di `widgets::text_field`.
fn password_field(ui: &mut egui::Ui, c: &Colors, text: &mut String, width: f32) {
    let id = ui.next_auto_id();
    egui::Frame::new()
        .fill(c.tab_inactive)
        .stroke(egui::Stroke::new(1.0, c.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .id(id.with("pw"))
                    .password(true)
                    .frame(egui::Frame::NONE)
                    .desired_width(width - 22.0),
            );
        });
}

impl SettingsState {
    /// Solo per il self-test: seleziona una categoria e imposta lo scorrimento.
    pub fn debug_select(&mut self, name: &str, scroll: f32) {
        self.cat = match name {
            "look" => Cat::Look,
            "perf" => Cat::Perf,
            "privacy" => Cat::Privacy,
            "workspaces" => Cat::Workspaces,
            "passwords" => Cat::Passwords,
            "google" => Cat::Google,
            "scripts" => Cat::Scripts,
            "shortcuts" => Cat::Shortcuts,
            "system" => Cat::System,
            _ => Cat::General,
        };
        self.scroll_to = Some(scroll);
    }

    /// True mentre si cattura una nuova scorciatoia (le altre vanno sospese).
    pub fn capturing(&self) -> bool {
        self.capturing.is_some()
    }

    /// Disegna l'intera pagina dentro `rect`.
    #[allow(clippy::too_many_arguments)]
    pub fn page(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        v: &SettingsView,
        c: &Colors,
        model: &mut Model,
        home: &mut HomeState,
        data: &PagesData,
        google: &GoogleView,
        actions: &mut Vec<Action>,
    ) -> AppearanceResult {
        if !self.synced {
            self.startup_url.clone_from(&v.st.startup_url);
            self.custom_engine.clone_from(&v.st.search_custom);
            self.synced = true;
        }
        ui.painter().rect_filled(rect, 0.0, c.bg);
        let left_w = (rect.width() * 0.4).clamp(190.0, 220.0);
        let left = Rect::from_min_size(rect.min, Vec2::new(left_w, rect.height()));
        ui.painter().rect_filled(left, 0.0, c.surface);
        ui.painter().line_segment(
            [left.right_top(), left.right_bottom()],
            egui::Stroke::new(1.0, c.border),
        );
        self.menu(ui, left, c);

        let right = Rect::from_min_max(pos2(left.right() + 20.0, rect.top() + 6.0), rect.max)
            .shrink2(Vec2::new(8.0, 0.0));
        let mut res = AppearanceResult::default();
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("settings_right")
                .max_rect(right)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let col_w = (right.width() - 24.0).min(760.0);
        let title = CATS
            .iter()
            .find(|x| x.0 == self.cat)
            .map_or("Impostazioni", |x| x.1);
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("settings_scroll", self.cat as u8))
            .auto_shrink(false);
        if let Some(off) = self.scroll_to.take() {
            area = area.vertical_scroll_offset(off);
        }
        area.show(&mut child, |ui| {
            ui.set_max_width(col_w);
            ui.set_min_width(col_w);
            ui.add_space(14.0);
            ui.label(RichText::new(title).size(21.0).strong().color(c.text));
            ui.add_space(8.0);
            if let Some(e) = &v.error {
                ui.label(RichText::new(e).color(c.accent));
            }
            if let Some(m) = &v.message {
                ui.label(RichText::new(m).color(c.accent));
            }
            match self.cat {
                Cat::General => self.general(ui, v, c, data, actions),
                Cat::Look => {
                    widgets::card(ui, c, |ui| {
                        res = self
                            .appearance
                            .content(ui, c, model, &v.st, home, actions, true);
                    });
                }
                Cat::Perf => self.perf(ui, v, c, actions),
                Cat::Privacy => self.privacy(ui, v, c, actions),
                Cat::Workspaces => self.workspaces(ui, v, c, actions),
                Cat::Passwords => self.passwords(ui, v, c, data, actions),
                Cat::Google => self.google(ui, c, google, actions),
                Cat::Scripts => self.scripts(ui, v, c, actions),
                Cat::Shortcuts => self.shortcuts(ui, v, c, actions),
                Cat::System => self.system(ui, v, c, actions),
            }
            ui.add_space(24.0);
        });
        res
    }

    fn menu(&mut self, ui: &mut egui::Ui, left: Rect, c: &Colors) {
        let inner = left.shrink2(Vec2::new(12.0, 12.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("settings_menu")
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let ui = &mut child;
        let before = self.search.clone();
        widgets::search_pill(
            ui,
            c,
            &mut self.search,
            "Cerca impostazioni...",
            inner.width(),
        );
        ui.add_space(10.0);
        let q = self.search.trim().to_ascii_lowercase();
        let matches = |label: &str, kw: &str| {
            q.is_empty() || label.to_ascii_lowercase().contains(&q) || kw.contains(&q)
        };
        if self.search != before
            && !q.is_empty()
            && !CATS.iter().any(|x| x.0 == self.cat && matches(x.1, x.3))
            && let Some(f) = CATS.iter().find(|x| matches(x.1, x.3))
        {
            self.cat = f.0;
        }
        let mut any = false;
        for (cat, label, glyph, kw) in CATS {
            if !matches(label, kw) {
                continue;
            }
            any = true;
            let (r, resp) = ui.allocate_exact_size(Vec2::new(inner.width(), 36.0), Sense::click());
            let sel = self.cat == cat;
            crate::a11y::choice(&resp, label, sel);
            let t = ui.ctx().animate_bool_with_time(resp.id, sel, 0.16);
            let hv = ui
                .ctx()
                .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
            let p = ui.painter();
            if t > 0.0 {
                p.rect_filled(r, CornerRadius::same(8), c.accent.gamma_multiply(0.16 * t));
                p.rect_filled(
                    Rect::from_center_size(
                        pos2(r.left() + 2.0, r.center().y),
                        Vec2::new(3.0, 18.0 * t),
                    ),
                    CornerRadius::same(2),
                    c.accent,
                );
            } else if hv > 0.0 {
                p.rect_filled(r, CornerRadius::same(8), c.surface_hover.gamma_multiply(hv));
            }
            let fg = c.text_dim.lerp_to_gamma(c.accent, t);
            glyphs::draw(
                p,
                Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0)),
                fg,
                glyph,
            );
            let p = &p.with_clip_rect(r.intersect(p.clip_rect()));
            p.text(
                pos2(r.left() + 38.0, r.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(13.0),
                c.text.lerp_to_gamma(c.accent, t * 0.4),
            );
            if resp.clicked() {
                self.cat = cat;
            }
        }
        if !any {
            ui.label(RichText::new("Nessun risultato").color(c.text_dim));
        }
    }

    // ------------------------------------------------------------------ Generale
    fn general(
        &mut self,
        ui: &mut egui::Ui,
        v: &SettingsView,
        c: &Colors,
        data: &PagesData,
        actions: &mut Vec<Action>,
    ) {
        let st = &v.st;
        widgets::card(ui, c, |ui| {
            let ws_name = st
                .workspaces
                .iter()
                .find(|w| w.id == st.active_workspace)
                .map_or("attivo", |w| w.name.as_str());
            let hint = format!(
                "Cosa aprire quando avvii Chrust. Avvio, Home e ricerca valgono solo per il workspace \"{ws_name}\""
            );
            widgets::card_title(ui, c, "Avvio", Some(&hint));
            if let Some(x) = widgets::segmented(
                ui,
                c,
                "startup",
                &[
                    ("restore", "Ripristina schede"),
                    ("newtab", "Apri Nuova Scheda"),
                    ("url", "Apri URL specifico"),
                ],
                &st.startup,
            ) {
                actions.push(set("startup", x));
            }
            if st.startup == "url" {
                ui.add_space(8.0);
                let r = widgets::text_field(
                    ui,
                    c,
                    &mut self.startup_url,
                    "https://esempio.it",
                    ui.available_width().min(420.0),
                    false,
                );
                if r.lost_focus() {
                    actions.push(set("startup_url", self.startup_url.clone()));
                }
            }
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Motore di ricerca predefinito",
                Some("Usato dalla barra indirizzi e dalla Home"),
            );
            let mut opts: Vec<(&str, &str)> = omnibox::ENGINES.iter().map(|e| (e.0, e.1)).collect();
            opts.push(("custom", "Personalizzato"));
            if let Some(x) = widgets::segmented(ui, c, "engine", &opts, &st.search_engine) {
                actions.push(set("search_engine", x));
            }
            if st.search_engine == "custom" {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("URL di ricerca; usa %s al posto della query")
                        .size(11.5)
                        .color(c.text_dim),
                );
                let r = widgets::text_field(
                    ui,
                    c,
                    &mut self.custom_engine,
                    "https://esempio.it/?q=%s",
                    ui.available_width().min(520.0),
                    false,
                );
                if r.lost_focus() {
                    actions.push(set("search_custom", self.custom_engine.clone()));
                }
                if !self.custom_engine.contains("%s") {
                    ui.label(RichText::new("Manca %s: verra' usato Google.").color(c.accent));
                }
            }
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Download", None);
            widgets::row(
                ui,
                c,
                "Cartella download",
                Some(&v.download_effective),
                |ui| {
                    if widgets::secondary_button(ui, c, "Sfoglia...").clicked() {
                        actions.push(Action::cmd("pick_download_dir", ""));
                    }
                },
            );
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "ask_download_path",
                "Chiedi dove salvare ogni file",
                Some("Prima di ogni download si apre \"Salva con nome\" di Windows"),
                st.ask_download_path,
            ) {
                actions.push(set("ask_download_path", x.to_string()));
            }
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Aggiornamenti", None);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "auto_update",
                "Controlla automaticamente gli aggiornamenti",
                Some("Quando esce una nuova versione compare un avviso per installarla"),
                st.auto_update,
            ) {
                actions.push(set("auto_update", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "update_guard",
                "Torna indietro se un aggiornamento non parte",
                Some(
                    "La versione precedente resta di guardia: se la nuova non si avvia, riprende il suo posto con i tuoi dati e le schede",
                ),
                st.update_guard,
            ) {
                actions.push(set("update_guard", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "safe_mode_auto",
                "Modalita' sicura dopo tre avvii falliti",
                Some("Chrust riparte senza userscript, stili personali, regole ed estensioni"),
                st.safe_mode_auto,
            ) {
                actions.push(set("safe_mode_auto", x.to_string()));
            }
            widgets::row(
                ui,
                c,
                &format!("Versione installata: {}", v.app_version),
                None,
                |ui| {
                    if widgets::secondary_button(ui, c, "Cerca aggiornamenti").clicked() {
                        actions.push(Action::UpdateCheckNow);
                    }
                },
            );
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Notifiche e browser predefinito", None);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "notifications",
                "Notifiche di sistema",
                Some("Messaggi dei siti (WhatsApp, Telegram...), nuove email e prossimi eventi"),
                st.notifications,
            ) {
                actions.push(set("notifications", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "close_to_tray",
                "Resta attivo nell'area di notifica",
                Some(
                    "La X nasconde la finestra: chat e notifiche continuano. Per uscire: menu > Esci",
                ),
                st.close_to_tray,
            ) {
                actions.push(set("close_to_tray", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "start_with_windows",
                "Avvia con Windows",
                Some("Parte nascosto nell'area di notifica all'accesso"),
                st.start_with_windows,
            ) {
                actions.push(set("start_with_windows", x.to_string()));
            }
            widgets::separator(ui, c);
            widgets::row(
                ui,
                c,
                "Browser predefinito",
                Some("Apre le Impostazioni di Windows"),
                |ui| {
                    if widgets::secondary_button(ui, c, "Imposta Chrust come predefinito").clicked()
                    {
                        actions.push(Action::cmd("set_default_browser", ""));
                    }
                },
            );
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Importa da Chrome / Edge / CSV",
                Some("Segnalibri, cronologia e password dagli altri browser"),
            );
            ui.horizontal_wrapped(|ui| {
                if data.import_sources.is_empty() {
                    ui.label(
                        RichText::new("Nessun profilo Chrome o Edge trovato.").color(c.text_dim),
                    );
                }
                for s in &data.import_sources {
                    if widgets::secondary_button(ui, c, &format!("Importa da {}", s.label))
                        .clicked()
                    {
                        actions.push(Action::ImportBrowser {
                            browser: s.browser.clone(),
                            profile_dir: s.profile_dir.clone(),
                            bookmarks: true,
                            history: true,
                        });
                    }
                }
                if widgets::primary_button(ui, c, "Importa password...").clicked() {
                    actions.push(Action::cmd("pw_setup", ""));
                }
            });
        });
    }

    // ------------------------------------------------------------ Schede e prestazioni
    fn perf(&mut self, ui: &mut egui::Ui, v: &SettingsView, c: &Colors, actions: &mut Vec<Action>) {
        let st = &v.st;
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Profilo risorse",
                Some(&format!("Hardware rilevato: {}", v.hardware_profile)),
            );
            if let Some(x) = widgets::segmented(
                ui,
                c,
                "res_profile",
                &[
                    ("auto", "Automatico"),
                    ("eco", "Eco"),
                    ("balanced", "Bilanciato"),
                    ("workstation", "Workstation"),
                    ("custom", "Personalizzato"),
                ],
                &st.resource_profile,
            ) {
                actions.push(set("resource_profile", x));
            }
            ui.add_space(6.0);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "ultra_ram",
                "Modalita' Ultra-Risparmio RAM",
                Some(
                    "Meno processi renderer e memoria al minimo anche sulla scheda attiva (i processi si applicano al prossimo avvio)",
                ),
                st.ultra_ram,
            ) {
                actions.push(set("ultra_ram", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "hw_accel",
                "Usa accelerazione grafica quando disponibile",
                Some(
                    "Attivala solo per video e giochi pesanti: il processo GPU occupa ~250-300 MB (si applica al prossimo avvio)",
                ),
                st.hw_accel,
            ) {
                actions.push(set("hw_accel", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "autoplay_media",
                "Riproduci audio e video senza clic",
                Some(
                    "Spento come in Chrome: i siti suonano dopo che hai interagito con la pagina (si applica al prossimo avvio)",
                ),
                st.autoplay_media,
            ) {
                actions.push(set("autoplay_media", x.to_string()));
            }
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Soglie",
                Some("Applicate subito al gestore delle risorse"),
            );
            for (key, label, hint, val, lo, hi, suffix) in [
                (
                    "soft_minutes",
                    "Soft Suspend",
                    "Minuti di inattivita' prima di congelare la scheda",
                    st.soft_minutes,
                    1,
                    60,
                    " min",
                ),
                (
                    "hard_minutes",
                    "Hard Unload (0 MB)",
                    "Minuti prima di liberare del tutto la WebView",
                    st.hard_minutes,
                    5,
                    240,
                    " min",
                ),
                (
                    "ram_limit_mb",
                    "Limite massimo RAM",
                    "Oltre il tetto le schede meno usate vengono ibernate",
                    st.ram_limit_mb,
                    512,
                    16384,
                    " MB",
                ),
            ] {
                let mut x = val;
                widgets::row(ui, c, label, Some(hint), |ui| {
                    ui.spacing_mut().slider_width = 170.0;
                    let r = ui.add(egui::Slider::new(&mut x, lo..=hi).suffix(suffix));
                    let done = r.drag_stopped()
                        || (r.changed() && !r.dragged() && !r.has_focus())
                        || r.lost_focus();
                    if done && x != val {
                        actions.push(set(key, x.to_string()));
                    }
                });
            }
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Protezioni", None);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "protect_audio",
                "Proteggi schede con audio",
                Some("Non sospendere mai una scheda che riproduce audio"),
                st.protect_audio,
            ) {
                actions.push(set("protect_audio", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "protect_pinned",
                "Proteggi schede fissate",
                Some("Le schede fissate possono essere solo congelate, non ibernate"),
                st.protect_pinned,
            ) {
                actions.push(set("protect_pinned", x.to_string()));
            }
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Domini esclusi",
                Some("Mai sospesi (es. meet.google.com)"),
            );
            self.domain_list(
                ui,
                c,
                &st.hibernate_whitelist,
                "hibernate_whitelist",
                |s| &mut s.wl_add,
                actions,
            );
            ui.add_space(8.0);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "hibernate_previews",
                "Ibernazione invisibile",
                Some(
                    "Al ritorno su una scheda ibernata la pagina appare subito com'era, con scorrimento e campi compilati (mai password, carte o codici). Le immagini sono cifrate e restano su questo PC",
                ),
                st.hibernate_previews,
            ) {
                actions.push(set("hibernate_previews", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "predictor",
                "Prepara le schede probabili",
                Some(
                    "Impara su questo PC quali schede apri in sequenza e in quali ore, prepara la prossima e iberna prima le improbabili, senza usare piu' RAM. Fermo a batteria e con poca memoria. Le spiegazioni sono nel Monitor risorse",
                ),
                st.predictor,
            ) {
                actions.push(set("predictor", x.to_string()));
            }
            if widgets::primary_button(ui, c, "Iberna subito le schede inattive").clicked() {
                actions.push(Action::HibernateInactive);
            }
        });
    }

    // -------------------------------------------------------------------- Privacy
    fn privacy(
        &mut self,
        ui: &mut egui::Ui,
        v: &SettingsView,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        let st = &v.st;
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Blocco annunci", None);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "adblock_enabled",
                "Blocco annunci globale",
                Some("Si applica subito, senza riavviare il browser"),
                st.adblock_enabled,
            ) {
                actions.push(set("adblock_enabled", x.to_string()));
            }
            widgets::separator(ui, c);
            ui.label(RichText::new("Liste filtri").size(13.0).color(c.text));
            ui.add_space(2.0);
            if v.filters.is_empty() {
                ui.label(RichText::new("Liste incorporate").color(c.text_dim));
            }
            for (name, status) in &v.filters {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).color(c.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(status).size(12.0).color(c.text_dim));
                    });
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!v.filters_busy, |ui| {
                    let label = if v.filters_busy {
                        "Aggiornamento in corso..."
                    } else {
                        "Aggiorna liste ora"
                    };
                    if widgets::primary_button(ui, c, label).clicked() {
                        actions.push(Action::cmd("update_filters", ""));
                    }
                });
                if widgets::secondary_button(ui, c, "Apri user.txt").clicked() {
                    actions.push(Action::OpenFolder("usertxt".into()));
                }
            });
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Siti esclusi dal blocco", None);
            self.domain_list(
                ui,
                c,
                &st.adblock_disabled_sites,
                "adblock_sites",
                |s| &mut s.site_add,
                actions,
            );
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Dark Mode siti", Some("Scurisce le pagine web"));
            if let Some(x) = widgets::segmented(
                ui,
                c,
                "dark_mode",
                &[
                    ("off", "Spento"),
                    ("auto", "Automatico"),
                    ("force", "Forzato"),
                ],
                &st.dark_mode,
            ) {
                actions.push(set("dark_mode", x));
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("Eccezioni: siti sempre scuri")
                    .size(12.0)
                    .color(c.text_dim),
            );
            self.domain_list(
                ui,
                c,
                &st.dark_mode_sites,
                "dark_sites",
                |s| &mut s.dark_add,
                actions,
            );
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Barra indirizzi", None);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "suggest_google",
                "Suggerimenti Google",
                Some(
                    "Disattivato di default. Se attivo invia a Google le ricerche digitate (mai gli indirizzi) per i suggerimenti live",
                ),
                st.suggest_google,
            ) {
                actions.push(set("suggest_google", x.to_string()));
            }
        });
        self.shortcuts_card(ui, c, &st.omnibox_shortcuts, actions);
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Navigazione sicura", None);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "https_only",
                "Solo HTTPS",
                Some(
                    "I siti aperti in http:// passano alla versione sicura https://. Se un sito non la offre, Chrust chiede prima di aprirlo (router e reti interne esclusi)",
                ),
                st.https_only,
            ) {
                actions.push(set("https_only", x.to_string()));
            }
            ui.add_space(6.0);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "fraud_shield",
                "Scudo anti-truffa",
                Some(
                    "Copre le pagine che chiedono una password imitando un sito che conosci. Si aggiunge a SmartScreen; il controllo avviene solo su questo PC",
                ),
                st.fraud_shield,
            ) {
                actions.push(set("fraud_shield", x.to_string()));
            }
            if !st.trusted_sites.is_empty()
                && widgets::secondary_button(
                    ui,
                    c,
                    &format!("Dimentica i siti approvati ({})", st.trusted_sites.len()),
                )
                .clicked()
            {
                actions.push(Action::cmd("shield_forget", ""));
            }
            if !st.popup_sites.is_empty()
                && widgets::secondary_button(
                    ui,
                    c,
                    &format!("Blocca di nuovo i popup ({})", st.popup_sites.len()),
                )
                .clicked()
            {
                actions.push(Action::cmd("shield_popups_forget", ""));
            }
            ui.add_space(6.0);
            widgets::row(
                ui,
                c,
                "Protezione dal tracciamento",
                Some(
                    "Rigorosa blocca piu' tracker tra siti, ma qualche sito potrebbe funzionare male",
                ),
                |_| {},
            );
            if let Some(x) = widgets::segmented(
                ui,
                c,
                "tracking_prevention",
                &[
                    ("basic", "Base"),
                    ("balanced", "Bilanciata"),
                    ("strict", "Rigorosa"),
                ],
                &st.tracking_prevention,
            ) {
                actions.push(set("tracking_prevention", x));
            }
        });
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Cancella dati di navigazione",
                Some("Operazione irreversibile"),
            );
            for (id, label, val) in [
                ("clr_h", "Cronologia", &mut self.clear_hist),
                ("clr_d", "Download", &mut self.clear_dl),
                (
                    "clr_c",
                    "Cache e cookie del workspace attivo",
                    &mut self.clear_cache,
                ),
            ] {
                let mut changed = false;
                widgets::row(ui, c, label, None, |ui| {
                    changed = widgets::switch(ui, c, id, val);
                });
                if changed {
                    self.clear_confirm = false;
                }
            }
            ui.add_space(6.0);
            let any = self.clear_hist || self.clear_dl || self.clear_cache;
            ui.add_enabled_ui(any, |ui| {
                let label = if self.clear_confirm {
                    "Conferma cancellazione"
                } else {
                    "Cancella dati"
                };
                if widgets::primary_button(ui, c, label).clicked() {
                    if self.clear_confirm {
                        let mut parts = Vec::new();
                        if self.clear_hist {
                            parts.push("history");
                        }
                        if self.clear_dl {
                            parts.push("downloads");
                        }
                        if self.clear_cache {
                            parts.push("cache");
                        }
                        actions.push(Action::cmd("clear_data", parts.join(",")));
                        self.clear_confirm = false;
                    } else {
                        self.clear_confirm = true;
                    }
                }
            });
        });
    }

    /// Scorciatoie personali della barra indirizzi: parola + link.
    fn shortcuts_card(
        &mut self,
        ui: &mut egui::Ui,
        c: &Colors,
        list: &[String],
        actions: &mut Vec<Action>,
    ) {
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Scorciatoie della barra indirizzi",
                Some(
                    "Scrivi la parola nella barra e premi Invio: si apre il link. Con %s nel link, \"parola testo\" cerca il testo sul sito",
                ),
            );
            let mut remove = None;
            if list.is_empty() {
                ui.label(
                    RichText::new("Nessuna scorciatoia personale. Gia' pronte: youtube, gmail, drive, calendar, maps, github")
                        .size(12.0)
                        .color(c.text_dim),
                );
            }
            for (i, line) in list.iter().enumerate() {
                let Some((key, url)) = crate::omnibox::parse_user_shortcut(line) else {
                    continue;
                };
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [120.0, 22.0],
                        egui::Label::new(RichText::new(&key).strong().color(c.text)).truncate(),
                    );
                    let w = (ui.available_width() - 90.0).max(80.0);
                    ui.add_sized(
                        [w, 22.0],
                        egui::Label::new(RichText::new(&url).size(12.0).color(c.text_dim))
                            .truncate(),
                    );
                    if widgets::secondary_button(ui, c, "Rimuovi").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                let mut l = list.to_vec();
                l.remove(i);
                actions.push(set("omnibox_shortcuts", lines(&l)));
            }
            ui.add_space(6.0);
            let mut add = false;
            ui.horizontal(|ui| {
                let r1 = widgets::text_field(ui, c, &mut self.sc_key, "email", 110.0, false);
                let r2 = widgets::text_field(
                    ui,
                    c,
                    &mut self.sc_url,
                    "https://mail.google.com",
                    (ui.available_width() - 100.0).clamp(140.0, 360.0),
                    false,
                );
                let enter =
                    (r1.lost_focus() || r2.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
                add = widgets::secondary_button(ui, c, "Aggiungi").clicked() || enter;
            });
            if add && !self.sc_key.trim().is_empty() && !self.sc_url.trim().is_empty() {
                let line = format!("{} {}", self.sc_key.trim(), self.sc_url.trim());
                match crate::omnibox::parse_user_shortcut(&line) {
                    Some((key, url)) => {
                        let mut l: Vec<String> = list
                            .iter()
                            .filter(|x| {
                                crate::omnibox::parse_user_shortcut(x).is_none_or(|(k, _)| k != key)
                            })
                            .cloned()
                            .collect();
                        l.push(format!("{key} {url}"));
                        actions.push(set("omnibox_shortcuts", lines(&l)));
                        self.sc_key.clear();
                        self.sc_url.clear();
                    }
                    None => {
                        ui.label(
                            RichText::new("Parola senza spazi e link che inizia con https://")
                                .size(12.0)
                                .color(c.danger()),
                        );
                    }
                }
            }
        });
    }

    /// Chip eliminabili + campo di aggiunta per una lista di domini.
    fn domain_list(
        &mut self,
        ui: &mut egui::Ui,
        c: &Colors,
        list: &[String],
        key: &str,
        buf: impl FnOnce(&mut Self) -> &mut String,
        actions: &mut Vec<Action>,
    ) {
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            if list.is_empty() {
                ui.label(RichText::new("Nessun sito").size(12.0).color(c.text_dim));
            }
            for (i, d) in list.iter().enumerate() {
                if widgets::chip(ui, c, d) {
                    remove = Some(i);
                }
            }
        });
        if let Some(i) = remove {
            let mut l = list.to_vec();
            l.remove(i);
            actions.push(set(key, lines(&l)));
        }
        ui.add_space(6.0);
        let b = buf(self);
        ui.horizontal(|ui| {
            let r = widgets::text_field(ui, c, b, "esempio.it", 220.0, false);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if (widgets::secondary_button(ui, c, "Aggiungi").clicked() || enter)
                && !b.trim().is_empty()
            {
                let mut l = list.to_vec();
                l.push(std::mem::take(b));
                actions.push(set(key, lines(&l)));
            }
        });
    }

    // ------------------------------------------------------------------ Workspace
    fn workspaces(
        &mut self,
        ui: &mut egui::Ui,
        v: &SettingsView,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        let st = &v.st;
        let many = st.workspaces.len() > 1;
        for w in &st.workspaces {
            let active = w.id == st.active_workspace;
            widgets::card(ui, c, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    ui.painter().circle_filled(
                        r.center(),
                        7.0,
                        Color32::from_rgb(w.color[0], w.color[1], w.color[2]),
                    );
                    ui.label(RichText::new(&w.name).size(14.0).strong().color(c.text));
                    if active {
                        widgets::badge(ui, "Attivo", c.ok(), c.ok().gamma_multiply(0.16));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if many && widgets::secondary_button(ui, c, "Elimina").clicked() {
                            actions.push(Action::cmd("ws_delete", w.id.clone()));
                        }
                        if widgets::secondary_button(ui, c, "Rinomina / Colore").clicked() {
                            self.ws_edit = Some((
                                w.id.clone(),
                                w.name.clone(),
                                Color32::from_rgb(w.color[0], w.color[1], w.color[2]),
                            ));
                        }
                        if !active && widgets::primary_button(ui, c, "Attiva").clicked() {
                            actions.push(Action::SwitchWorkspace(w.id.clone()));
                        }
                    });
                });
                if let Some((id, name, color)) = self.ws_edit.as_mut()
                    && *id == w.id
                {
                    ui.add_space(8.0);
                    let mut done = false;
                    let mut cancel = false;
                    ui.horizontal(|ui| {
                        widgets::text_field(ui, c, name, "Nome", 200.0, false);
                        widgets::swatch(ui, c, ("wsc", &w.id), color);
                        if widgets::primary_button(ui, c, "Salva").clicked() {
                            done = true;
                        }
                        if widgets::secondary_button(ui, c, "Annulla").clicked() {
                            cancel = true;
                        }
                    });
                    if done {
                        actions.push(Action::cmd(
                            "ws_rename",
                            format!("{id}\t{}\t{}", name.trim(), hex_of(*color)),
                        ));
                        self.ws_edit = None;
                    } else if cancel {
                        self.ws_edit = None;
                    }
                }
            });
        }
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "+ Nuovo Workspace",
                Some("Profilo isolato con cookie e sessioni propri"),
            );
            ui.horizontal(|ui| {
                let r = widgets::text_field(ui, c, &mut self.ws_new_name, "Nome", 220.0, false);
                widgets::swatch(ui, c, "ws_new_color", &mut self.ws_new_color);
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (widgets::primary_button(ui, c, "Crea").clicked() || enter)
                    && !self.ws_new_name.trim().is_empty()
                {
                    actions.push(Action::cmd(
                        "ws_create",
                        format!("{}\t{}", self.ws_new_name.trim(), hex_of(self.ws_new_color)),
                    ));
                    self.ws_new_name.clear();
                }
            });
        });
        self.identities(ui, st, c, actions);
    }

    /// Identita' per scheda: elenco, nome, colore, eliminazione.
    fn identities(
        &mut self,
        ui: &mut egui::Ui,
        st: &Settings,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "Identita'",
                Some(
                    "Piu' account dello stesso sito insieme: ogni identita' ha cookie e accessi suoi. Clic destro su una scheda, poi \"Riapri come...\" o \"Affianca come...\"",
                ),
            );
            for i in &st.identities {
                let mut color = Color32::from_rgb(i.color[0], i.color[1], i.color[2]);
                let asked = self.identity_delete.as_deref() == Some(i.id.as_str());
                ui.horizontal(|ui| {
                    let before = color;
                    widgets::swatch(ui, c, ("identity", &i.id), &mut color);
                    let name = self
                        .identity_names
                        .entry(i.id.clone())
                        .or_insert_with(|| i.name.clone());
                    let r = widgets::text_field(ui, c, name, "Nome", 200.0, false);
                    let renamed = r.lost_focus() && name.trim() != i.name;
                    if renamed || color != before {
                        actions.push(Action::cmd(
                            "identity_edit",
                            format!("{}\t{}\t{}", i.id, name.trim(), hex_of(color)),
                        ));
                    }
                    if asked {
                        ui.label(
                            RichText::new("Elimina anche accessi e dati dei siti?").color(c.text),
                        );
                        if widgets::primary_button(ui, c, "Elimina").clicked() {
                            actions.push(Action::cmd("identity_delete", i.id.clone()));
                            self.identity_delete = None;
                        }
                        if widgets::secondary_button(ui, c, "Annulla").clicked() {
                            self.identity_delete = None;
                        }
                    } else if widgets::secondary_button(ui, c, "Elimina...").clicked() {
                        self.identity_delete = Some(i.id.clone());
                    }
                });
            }
            ui.horizontal(|ui| {
                let r = widgets::text_field(
                    ui,
                    c,
                    &mut self.identity_new,
                    "Nome, per esempio Lavoro",
                    220.0,
                    false,
                );
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (widgets::primary_button(ui, c, "Aggiungi identita'").clicked() || enter)
                    && !self.identity_new.trim().is_empty()
                {
                    actions.push(Action::cmd("identity_create", self.identity_new.trim()));
                    self.identity_new.clear();
                }
            });
            widgets::separator(ui, c);
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "keep_sessions",
                "Conserva gli accessi cambiando Workspace",
                Some(
                    "Una pagina per profilo resta ferma in memoria, entro il limite RAM: gli accessi che valgono solo fino alla chiusura non si perdono",
                ),
                st.keep_sessions,
            ) {
                actions.push(set("keep_sessions", x.to_string()));
            }
        });
    }

    // ------------------------------------------------------------------- Password
    fn passwords(
        &mut self,
        ui: &mut egui::Ui,
        v: &SettingsView,
        c: &Colors,
        data: &PagesData,
        actions: &mut Vec<Action>,
    ) {
        let st = &v.st;
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Cassaforte", None);
            let (txt, col) = match data.vault_status {
                VaultStatus::Missing => ("Non ancora creata", c.text_dim),
                VaultStatus::Locked => ("Bloccata", c.accent),
                VaultStatus::Unlocked => ("Sbloccata", c.ok()),
            };
            widgets::row(
                ui,
                c,
                "Stato",
                Some("AES-256-GCM con chiave Argon2id; DPAPI e Windows Hello opzionali"),
                |ui| widgets::badge(ui, txt, col, col.gamma_multiply(0.16)),
            );
            widgets::separator(ui, c);
            widgets::row(
                ui,
                c,
                "Windows Hello",
                Some(if data.hello_available {
                    "Sblocco con impronta, volto o PIN"
                } else {
                    "Non disponibile su questo dispositivo"
                }),
                |ui| {
                    let mut on = data.hello_enabled;
                    ui.add_enabled_ui(data.hello_available, |ui| {
                        if widgets::switch(ui, c, "hello", &mut on) {
                            actions.push(Action::VaultSetHello(on));
                        }
                    });
                },
            );
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "vault_save_prompt",
                "Proponi di salvare le password",
                Some("Dopo l'invio di un modulo di accesso"),
                st.vault_save_prompt,
            ) {
                actions.push(set("vault_save_prompt", x.to_string()));
            }
            if let Some(x) = widgets::toggle_row(
                ui,
                c,
                "rustpass_autofill",
                "Compila da solo gli accessi con RustPass",
                Some("Riempie email e password dei siti salvati: tu premi Invio"),
                st.rustpass_autofill,
            ) {
                actions.push(set("rustpass_autofill", x.to_string()));
            }
            widgets::separator(ui, c);
            let mut m = st.vault_lock_minutes;
            widgets::row(
                ui,
                c,
                "Blocco automatico",
                Some("Minuti di inattivita' prima di bloccare la cassaforte"),
                |ui| {
                    ui.spacing_mut().slider_width = 150.0;
                    let r = ui.add(egui::Slider::new(&mut m, 1..=120).suffix(" min"));
                    if (r.drag_stopped() || (r.changed() && !r.dragged() && !r.has_focus()))
                        && m != st.vault_lock_minutes
                    {
                        actions.push(set("vault_lock_minutes", m.to_string()));
                    }
                },
            );
        });
        widgets::card(ui, c, |ui| {
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, c, "Apri Cassaforte").clicked() {
                    actions.push(Action::OpenPage(NativePage::Passwords));
                }
                if widgets::secondary_button(ui, c, "Importa password o installa RustPass...")
                    .clicked()
                {
                    actions.push(Action::cmd("pw_setup", ""));
                }
            });
        });
    }

    // --------------------------------------------------------------------- Google
    fn google(&mut self, ui: &mut egui::Ui, c: &Colors, g: &GoogleView, actions: &mut Vec<Action>) {
        if self.client_id.is_empty() && !g.client_id.is_empty() {
            self.client_id.clone_from(&g.client_id);
        }
        let (txt, col) = match g.state {
            AccountState::NotConfigured => ("Non configurato", c.text_dim),
            AccountState::Disconnected => ("Non collegato", c.text_dim),
            AccountState::Connecting => ("Autorizzazione in corso", c.accent),
            AccountState::Connected => ("Collegato", c.ok()),
            AccountState::Reconnect => ("Da ricollegare", c.accent),
        };
        crate::google::web_account_card(ui, g, c, actions);
        widgets::card(ui, c, |ui| {
            egui::CollapsingHeader::new(
                RichText::new("Opzioni avanzate sviluppatori (Sync API OAuth proprio)")
                    .size(12.5)
                    .color(c.text_dim),
            )
            .default_open(false)
            .show(ui, |ui| {
            widgets::row(
                ui,
                c,
                if g.email.is_empty() {
                    "Nessun account API collegato"
                } else {
                    &g.email
                },
                g.error.as_deref(),
                |ui| widgets::badge(ui, txt, col, col.gamma_multiply(0.16)),
            );
            let open_oauth = !matches!(
                g.state,
                AccountState::NotConfigured | AccountState::Disconnected
            ) || !self.client_id.trim().is_empty();
            egui::CollapsingHeader::new(
                RichText::new("Credenziali OAuth Google Cloud (opzionale)")
                    .size(13.0)
                    .color(c.text),
            )
            .default_open(open_oauth)
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Client ID OAuth (app desktop)")
                        .size(12.0)
                        .color(c.text_dim),
                );
                let w = ui.available_width().min(520.0);
                widgets::text_field(
                    ui,
                    c,
                    &mut self.client_id,
                    "xxxx.apps.googleusercontent.com",
                    w,
                    false,
                );
                ui.add_space(4.0);
                ui.label(RichText::new("Client Secret").size(12.0).color(c.text_dim));
                password_field(ui, c, &mut self.client_secret, w);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = !self.client_id.trim().is_empty() && !self.client_secret.trim().is_empty();
                    ui.add_enabled_ui(ok, |ui| {
                        if widgets::primary_button(ui, c, "Collega").clicked() {
                            actions.push(Action::GoogleConnect {
                                client_id: self.client_id.trim().to_string(),
                                client_secret: std::mem::take(&mut self.client_secret)
                                    .trim()
                                    .to_string(),
                            });
                        }
                    });
                    if matches!(g.state, AccountState::Connected | AccountState::Reconnect)
                        && widgets::secondary_button(ui, c, "Revoca e scollega").clicked()
                    {
                        actions.push(Action::GoogleDisconnect);
                    }
                    if widgets::secondary_button(ui, c, "Procedura guidata").clicked() {
                        actions.push(Action::OpenPage(NativePage::Google));
                    }
                });
                if self.client_id.trim().is_empty() || self.client_secret.trim().is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Inserisci Client ID e Client Secret per abilitare il collegamento API.")
                            .size(11.5)
                            .color(c.text_dim),
                    );
                }
            });
            ui.add_space(10.0);
            {
            widgets::card_title(
                ui,
                c,
                "Sincronizzazione cifrata",
                Some("Su Google Drive: Google conserva i dati ma non puo' leggerli"),
            );
            if widgets::secondary_button(ui, c, "Cosa si sincronizza e versioni precedenti").clicked() {
                actions.push(Action::OpenPage(crate::model::Tool::Sync.page()));
            }
            ui.add_space(6.0);
            if g.sync_enabled {
                widgets::row(
                    ui,
                    c,
                    "Sincronizzazione attiva",
                    Some(&g.sync_status),
                    |ui| {
                        if widgets::primary_button(ui, c, "Sincronizza ora").clicked() {
                            actions.push(Action::SyncNow);
                        }
                        if widgets::secondary_button(ui, c, "Disattiva").clicked() {
                            actions.push(Action::SyncDisable);
                        }
                    },
                );
            } else {
                ui.label(
                    RichText::new("Password di sincronizzazione")
                        .size(12.0)
                        .color(c.text_dim),
                );
                ui.horizontal(|ui| {
                    password_field(ui, c, &mut self.sync_pass, 260.0);
                    let ok = g.state == AccountState::Connected
                        && common::settings::sync_password_ok(&self.sync_pass);
                    ui.add_enabled_ui(ok, |ui| {
                        if widgets::primary_button(ui, c, "Attiva sync").clicked() {
                            actions.push(Action::SyncEnable(std::mem::take(&mut self.sync_pass)));
                        }
                    });
                });
                if g.state != AccountState::Connected {
                    ui.label(
                        RichText::new("Collega prima l'account Google.")
                            .size(12.0)
                            .color(c.text_dim),
                    );
                }
                if !g.sync_status.is_empty() {
                    ui.label(RichText::new(&g.sync_status).size(12.0).color(c.text_dim));
                }
            }
            }
            });
        });
    }

    // ------------------------------------------------------------------ Userscript
    fn scripts(
        &mut self,
        ui: &mut egui::Ui,
        v: &SettingsView,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        widgets::card(ui, c, |ui| {
            widgets::card_title(
                ui,
                c,
                "File installati",
                Some("*.user.js in userscripts\\, *.css in usercss\\"),
            );
            if v.scripts.is_empty() {
                ui.label(
                    RichText::new("Nessuno script o CSS: aggiungi file nelle cartelle dati.")
                        .color(c.text_dim),
                );
            }
            for (i, s) in v.scripts.iter().enumerate() {
                if i > 0 {
                    widgets::separator(ui, c);
                }
                let mut on = s.enabled;
                widgets::row(ui, c, &s.name, Some(&s.file), |ui| {
                    if widgets::switch(ui, c, ("us", &s.file), &mut on) {
                        actions.push(Action::cmd("userscript_toggle", s.file.clone()));
                    }
                    let (t, col) = if s.css {
                        (
                            "CSS",
                            if c.dark {
                                Color32::from_rgb(0xC4, 0xB5, 0xFD)
                            } else {
                                Color32::from_rgb(0x6D, 0x28, 0xD9)
                            },
                        )
                    } else {
                        ("JS", c.warning())
                    };
                    widgets::badge(ui, t, col, col.gamma_multiply(0.16));
                });
            }
        });
        widgets::card(ui, c, |ui| {
            ui.horizontal_wrapped(|ui| {
                if widgets::primary_button(ui, c, "Ricarica").clicked() {
                    actions.push(Action::ReloadUserScripts);
                }
                if widgets::secondary_button(ui, c, "Cartella userscript").clicked() {
                    actions.push(Action::OpenFolder("userscripts".into()));
                }
                if widgets::secondary_button(ui, c, "Cartella CSS").clicked() {
                    actions.push(Action::OpenFolder("usercss".into()));
                }
            });
        });
    }

    // ------------------------------------------------------------------ Scorciatoie
    fn shortcuts(
        &mut self,
        ui: &mut egui::Ui,
        v: &SettingsView,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        let st = &v.st;
        // cattura interattiva della nuova combinazione
        if let Some(id) = self.capturing.clone() {
            let ev = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            if let Some((key, m)) = ev {
                if key == Key::Escape {
                    self.capturing = None;
                } else {
                    actions.push(set(&format!("shortcut:{id}"), format_binding(m, key)));
                    self.capturing = None;
                }
                ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Key { .. })));
            }
        }
        widgets::card(ui, c, |ui| {
            ui.horizontal(|ui| {
                widgets::search_pill(ui, c, &mut self.sc_search, "Cerca scorciatoia...", 260.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::secondary_button(ui, c, "Ripristina predefinite").clicked() {
                        actions.push(Action::cmd("shortcut_reset", ""));
                    }
                });
            });
            ui.add_space(8.0);
            let q = self.sc_search.trim().to_ascii_lowercase();
            let mut first = true;
            for (id, label, _) in SHORTCUTS {
                let keys = effective_binding(st, id);
                if !q.is_empty()
                    && !label.to_ascii_lowercase().contains(&q)
                    && !keys.to_ascii_lowercase().contains(&q)
                {
                    continue;
                }
                if !first {
                    widgets::separator(ui, c);
                }
                first = false;
                let capturing = self.capturing.as_deref() == Some(*id);
                widgets::row(ui, c, label, None, |ui| {
                    if capturing {
                        if widgets::secondary_button(ui, c, "Annulla").clicked() {
                            self.capturing = None;
                        }
                        ui.label(RichText::new("Premi la combinazione...").color(c.accent));
                    } else {
                        if widgets::secondary_button(ui, c, "Modifica").clicked() {
                            self.capturing = Some((*id).to_string());
                        }
                        let custom = st.shortcuts.iter().any(|s| s.action == *id);
                        let txt = pretty_binding(&keys);
                        let g = ui.painter().layout_no_wrap(
                            txt.clone(),
                            FontId::monospace(12.5),
                            c.text,
                        );
                        let (r, _) =
                            ui.allocate_exact_size(g.size() + Vec2::new(18.0, 8.0), Sense::hover());
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(6),
                            if custom {
                                c.accent.gamma_multiply(0.16)
                            } else {
                                c.surface_hover
                            },
                        );
                        ui.painter().text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            txt,
                            FontId::monospace(12.5),
                            if custom { c.accent } else { c.text },
                        );
                    }
                });
            }
        });
    }

    // --------------------------------------------------------------------- Sistema
    fn system(
        &mut self,
        ui: &mut egui::Ui,
        v: &SettingsView,
        c: &Colors,
        actions: &mut Vec<Action>,
    ) {
        widgets::card(ui, c, |ui| {
            widgets::card_title(ui, c, "Informazioni", None);
            for (k, val) in [
                ("Versione Chrust", v.app_version.as_str()),
                ("Versione WebView2", v.webview_version.as_str()),
                ("Profilo hardware", v.hardware_profile.as_str()),
                ("Eseguibile", v.exe_path.as_str()),
                ("Cartella dati", v.data_dir.as_str()),
                ("Log", v.logs_dir.as_str()),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 20.0],
                        egui::Label::new(RichText::new(k).color(c.text_dim)),
                    );
                    ui.add(egui::Label::new(RichText::new(val).monospace().color(c.text)).wrap());
                });
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [150.0, 20.0],
                    egui::Label::new(RichText::new("Installazione").color(c.text_dim)),
                );
                let (t, col) = if v.installed {
                    ("Installato", c.ok())
                } else {
                    ("Versione portatile", c.text_dim)
                };
                widgets::badge(ui, t, col, col.gamma_multiply(0.16));
            });
        });
        widgets::card(ui, c, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (key, label) in [
                    ("data", "Cartella dati"),
                    ("settings", "settings.toml"),
                    ("theme", "theme.toml"),
                    ("logs", "Log"),
                ] {
                    if widgets::secondary_button(ui, c, label).clicked() {
                        actions.push(Action::OpenFolder(key.into()));
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_roundtrip() {
        let (m, k) = parse_binding("Ctrl+Maiusc+T").unwrap();
        assert!(m.command && m.shift && !m.alt);
        assert_eq!(k, Key::T);
        assert_eq!(format_binding(m, k), "Ctrl+Maiusc+T");
        let (_, k) = parse_binding("Ctrl+Comma").unwrap();
        assert_eq!(k, Key::Comma);
        assert!(parse_binding("Ctrl+").is_none());
    }

    #[test]
    fn all_defaults_parse_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (id, _, def) in SHORTCUTS {
            assert!(parse_binding(def).is_some(), "{id}");
            assert!(seen.insert(*def), "duplicato {def}");
        }
    }

    #[test]
    fn effective_prefers_override() {
        let mut st = Settings::default();
        assert_eq!(effective_binding(&st, "new_tab"), "Ctrl+T");
        st.shortcuts.push(common::settings::ShortcutDef {
            action: "new_tab".into(),
            keys: "Ctrl+Alt+N".into(),
        });
        assert_eq!(effective_binding(&st, "new_tab"), "Ctrl+Alt+N");
    }
}
