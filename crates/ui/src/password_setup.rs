//! "Vuoi importare le tue password?": nel benvenuto e, da solo, dalle Impostazioni.
//!
//! Si sceglie dove tenerle (RustPass, da installare con un si', o l'archivio di Chrust) e da dove
//! prenderle. I file li esporta la persona; nell'anteprima ci sono solo conteggi, mai password.

use crate::actions::Action;
use crate::pages::VaultStatus;
use crate::theme::Palette as Colors;
use crate::widgets;
use egui::{RichText, Ui, Vec2};

/// RustPass su questo PC, installato da Chrust.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum RustPassState {
    #[default]
    Missing,
    /// Cosa si sta facendo e, durante il download, quanto manca (0..1).
    Working(String, Option<f32>),
    Ready {
        version: String,
        /// Versione nuova pubblicata.
        update: Option<String>,
    },
    Failed(String),
}

/// Anteprima di un file di password: soli conteggi.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CsvPreview {
    pub file: String,
    pub new: usize,
    pub same: usize,
    /// Stesso sito e utente, password diversa: resta quella dell'archivio.
    pub different: usize,
    /// Gia' presenti, ma il file ha una nota diversa: resta solo li'.
    pub notes: usize,
    pub skipped: usize,
    /// Colonne con dati che non entrano nell'archivio.
    pub lost: Vec<String>,
}

impl CsvPreview {
    /// Dopo l'importazione nel file non resta nulla che non sia anche nell'archivio.
    pub fn complete(&self) -> bool {
        self.different == 0 && self.notes == 0 && self.skipped == 0 && self.lost.is_empty()
    }
}

#[derive(Debug, Clone, Default)]
pub struct SetupView {
    pub rustpass: RustPassState,
    pub vault: VaultStatus,
    pub preview: Option<CsvPreview>,
    /// Password importate dall'ultimo file.
    pub imported: Option<usize>,
    /// Il file e' ancora li', in chiaro, e si puo' proporre di eliminarlo.
    pub can_delete: bool,
    /// Il file e' ancora li' ma contiene altro: lo elimina la persona.
    pub keeps: bool,
    pub note: String,
    pub error: String,
}

/// (nome, tre passaggi per esportare).
const SOURCES: [(&str, [&str; 3]); 6] = [
    (
        "Google Chrome",
        [
            "In Chrome apri chrome://password-manager/settings.",
            "Accanto a \"Esporta password\" premi \"Scarica file\" e conferma con Windows.",
            "Salva il file CSV, poi sceglilo qui sotto.",
        ],
    ),
    (
        "Microsoft Edge",
        [
            "In Edge apri edge://wallet/passwords.",
            "Dal menu con i tre puntini scegli \"Esporta password\" e conferma con Windows.",
            "Salva il file CSV, poi sceglilo qui sotto.",
        ],
    ),
    (
        "Mozilla Firefox",
        [
            "In Firefox apri about:logins.",
            "Dal menu con i tre puntini scegli \"Esporta password\" e conferma.",
            "Salva il file CSV, poi sceglilo qui sotto.",
        ],
    ),
    (
        "Google Password Manager",
        [
            "Apri passwords.google.com e accedi al tuo account.",
            "Entra nelle impostazioni (l'ingranaggio) e scegli \"Esporta password\".",
            "Salva il file CSV, poi sceglilo qui sotto.",
        ],
    ),
    (
        "Bitwarden",
        [
            "In Bitwarden apri Strumenti, poi \"Esporta cassaforte\".",
            "Come formato scegli .csv, non quello cifrato, e conferma.",
            "Salva il file CSV, poi sceglilo qui sotto.",
        ],
    ),
    (
        "Altro file CSV",
        [
            "Nell'altro programma cerca \"Esporta\" e scegli il formato CSV.",
            "La prima riga deve avere i nomi delle colonne: sito, utente e password.",
            "Salva il file, poi sceglilo qui sotto.",
        ],
    ),
];

/// Cio' che la persona sta scegliendo.
#[derive(Default)]
pub struct Setup {
    in_chrust: bool,
    source: Option<usize>,
    master: String,
    confirm: String,
}

impl std::fmt::Debug for Setup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Setup")
            .field("source", &self.source)
            .finish()
    }
}

fn go(name: &str) -> Action {
    Action::cmd(name, "")
}

fn line(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.label(RichText::new(text).size(13.0).color(color));
    ui.add_space(4.0);
}

impl Setup {
    pub fn debug_choose(&mut self, in_chrust: bool, source: Option<usize>) {
        (self.in_chrust, self.source) = (in_chrust, source);
    }

    /// Una password scritta e non usata non deve restare in memoria.
    pub fn forget(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.master);
        zeroize::Zeroize::zeroize(&mut self.confirm);
        self.source = None;
    }

    /// `true` se la persona risponde "No, comincio da zero".
    pub fn show(
        &mut self,
        ui: &mut Ui,
        c: &Colors,
        v: &SetupView,
        actions: &mut Vec<Action>,
    ) -> bool {
        widgets::section_label(ui, c, "DOVE TENERLE");
        let place = if self.in_chrust { "chrust" } else { "rustpass" };
        let places = [("rustpass", "In RustPass"), ("chrust", "In Chrust")];
        if let Some(p) = widgets::segmented(ui, c, "pw_place", &places, place) {
            self.in_chrust = p == "chrust";
            self.source = None;
        }
        ui.add_space(10.0);
        if self.in_chrust {
            self.chrust(ui, c, v, actions);
        } else {
            rustpass(ui, c, &v.rustpass, actions);
        }
        if !v.error.is_empty() && self.in_chrust {
            ui.add_space(6.0);
            line(ui, &v.error, c.danger());
        }
        if v.preview.is_some() || v.imported.is_some() || self.source.is_some() {
            return false;
        }
        ui.add_space(10.0);
        widgets::secondary_button(ui, c, "No, comincio da zero").clicked()
    }

    fn chrust(&mut self, ui: &mut Ui, c: &Colors, v: &SetupView, actions: &mut Vec<Action>) {
        if let Some(n) = v.imported {
            return imported(ui, c, v, n, actions);
        }
        if let Some(p) = &v.preview {
            return preview(ui, c, p, actions);
        }
        let Some(i) = self.source else {
            widgets::section_label(ui, c, "DA DOVE");
            egui::Grid::new("pw_sources")
                .num_columns(3)
                .spacing(Vec2::splat(8.0))
                .show(ui, |ui| {
                    for (i, (name, _)) in SOURCES.iter().enumerate() {
                        if widgets::secondary_button(ui, c, name).clicked() {
                            self.source = Some(i);
                        }
                        if i % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
            return;
        };
        let (name, steps) = SOURCES[i.min(SOURCES.len() - 1)];
        ui.label(RichText::new(name).size(15.0).strong().color(c.text));
        ui.add_space(4.0);
        for (n, step) in steps.iter().enumerate() {
            line(ui, &format!("{}. {step}", n + 1), c.text);
        }
        line(
            ui,
            "Il file e' in chiaro: chiunque lo apra legge le password. Prima di importare vedi un'anteprima, alla fine ti propongo di eliminarlo.",
            c.text_dim,
        );
        ui.add_space(4.0);
        if v.vault == VaultStatus::Unlocked {
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, c, "Scegli il file CSV...").clicked() {
                    actions.push(go("pw_pick"));
                }
                self.back(ui, c);
            });
            return;
        }
        let create = v.vault == VaultStatus::Missing;
        line(
            ui,
            if create {
                "Prima crea l'archivio: scegli una password principale di almeno 8 caratteri. Se la dimentichi non si recupera."
            } else {
                "Prima sblocca l'archivio con la password principale."
            },
            c.text,
        );
        widgets::password_field(ui, c, &mut self.master, "Password principale", 300.0);
        if create {
            ui.add_space(4.0);
            widgets::password_field(ui, c, &mut self.confirm, "Ripeti la password", 300.0);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let long = self.master.chars().count() >= 8;
            let ok = !self.master.is_empty() && (!create || (long && self.master == self.confirm));
            ui.add_enabled_ui(ok, |ui| {
                let text = if create { "Crea archivio" } else { "Sblocca" };
                if widgets::primary_button(ui, c, text).clicked() {
                    let master = std::mem::take(&mut self.master);
                    zeroize::Zeroize::zeroize(&mut self.confirm);
                    actions.push(if create {
                        Action::VaultCreate(master)
                    } else {
                        Action::VaultUnlock(master)
                    });
                }
            });
            self.back(ui, c);
        });
        if !v.note.is_empty() {
            ui.add_space(4.0);
            line(ui, &v.note, c.text_dim);
        }
    }

    fn back(&mut self, ui: &mut Ui, c: &Colors) {
        if widgets::secondary_button(ui, c, "Cambia fonte").clicked() {
            self.forget();
        }
    }
}

fn preview(ui: &mut Ui, c: &Colors, p: &CsvPreview, actions: &mut Vec<Action>) {
    let title = format!("Anteprima di {}", p.file);
    ui.label(RichText::new(title).size(15.0).strong().color(c.text));
    ui.add_space(4.0);
    line(ui, &format!("Password nuove: {}", p.new), c.text);
    if p.same > 0 {
        let text = format!("Gia' presenti, saltate: {}", p.same);
        line(ui, &text, c.text_dim);
    }
    if p.different > 0 {
        let text = format!(
            "Gia' presenti con un'altra password, NON importate: {}",
            p.different
        );
        line(ui, &text, c.warning());
    }
    if p.notes > 0 {
        let text = format!(
            "Gia' presenti con un'altra nota, che non entra: {}",
            p.notes
        );
        line(ui, &text, c.warning());
    }
    if p.skipped > 0 {
        let text = format!(
            "Righe senza un sito web o senza password, saltate: {}",
            p.skipped
        );
        line(ui, &text, c.warning());
    }
    if !p.lost.is_empty() {
        let text = format!("Dati che non entrano nell'archivio: {}", p.lost.join(", "));
        line(ui, &text, c.warning());
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(p.new > 0, |ui| {
            let text = format!("Importa {} password", p.new);
            if widgets::primary_button(ui, c, &text).clicked() {
                actions.push(go("pw_import"));
            }
        });
        if widgets::secondary_button(ui, c, "Annulla").clicked() {
            actions.push(go("pw_drop"));
        }
    });
}

fn imported(ui: &mut Ui, c: &Colors, v: &SetupView, n: usize, actions: &mut Vec<Action>) {
    let title = format!("Importate {n} password");
    ui.label(RichText::new(title).size(15.0).strong().color(c.ok()));
    ui.add_space(4.0);
    if !v.note.is_empty() {
        line(ui, &v.note, c.text);
    }
    if v.can_delete {
        line(
            ui,
            "Il file CSV e' ancora li', in chiaro: chiunque lo apra legge le password. Lo elimino, senza passare dal cestino?",
            c.text,
        );
        ui.horizontal(|ui| {
            if widgets::primary_button(ui, c, "Elimina il file").clicked() {
                actions.push(go("pw_delete"));
            }
            if widgets::secondary_button(ui, c, "Tienilo").clicked() {
                actions.push(go("pw_keep"));
            }
        });
    } else {
        if v.keeps {
            line(
                ui,
                "Il file CSV contiene ancora dati che non sono nell'archivio, quindi non lo elimino. E' in chiaro: controllalo e poi eliminalo tu.",
                c.warning(),
            );
        }
        if widgets::secondary_button(ui, c, "Importa un altro file").clicked() {
            actions.push(go("pw_drop"));
        }
    }
}

fn rustpass(ui: &mut Ui, c: &Colors, state: &RustPassState, actions: &mut Vec<Action>) {
    line(
        ui,
        "RustPass e' un gestore di password separato: tiene tutto cifrato su questo PC, e Chrust lo usa per compilare gli accessi.",
        c.text,
    );
    match state {
        RustPassState::Missing => {
            line(
                ui,
                "Si scarica da GitHub, circa 11 MB. Firma e impronta si controllano prima di installarlo.",
                c.text_dim,
            );
            ui.add_space(4.0);
            if widgets::primary_button(ui, c, "Installa RustPass").clicked() {
                actions.push(go("pw_install"));
            }
        }
        RustPassState::Working(text, done) => {
            line(ui, text, c.text);
            if let Some(done) = done {
                ui.add(egui::ProgressBar::new(*done).desired_width(300.0));
                ui.add_space(6.0);
                if widgets::secondary_button(ui, c, "Annulla").clicked() {
                    actions.push(go("pw_cancel"));
                }
            }
        }
        RustPassState::Ready { version, update } => {
            line(
                ui,
                &format!("RustPass e' installato (con Chrust {version})."),
                c.ok(),
            );
            line(
                ui,
                "La prima volta crei la master password e scegli da dove importare. Se lo usi gia': Altro, Importa le password.",
                c.text_dim,
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, c, "Apri RustPass").clicked() {
                    actions.push(go("pw_open"));
                }
                if update.is_some() && widgets::secondary_button(ui, c, "Aggiorna").clicked() {
                    actions.push(go("pw_install"));
                }
            });
        }
        RustPassState::Failed(why) => {
            line(
                ui,
                &format!("RustPass non e' stato installato: {why}"),
                c.danger(),
            );
            line(ui, "Chrust funziona anche senza.", c.text_dim);
            ui.add_space(4.0);
            if widgets::secondary_button(ui, c, "Riprova").clicked() {
                actions.push(go("pw_install"));
            }
        }
    }
}
