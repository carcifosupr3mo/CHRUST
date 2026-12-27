//! Estensioni Chromium: aggiunta da una cartella, permessi spiegati prima, attivazione separata
//! per workspace e identita'.
//!
//! Chrust tiene una copia propria dell'estensione, cosi' cio' che gira e' cio' che si e'
//! approvato. L'elenco (`extensions.json`) e' la verita': a ogni avvio, alla prima scheda di un
//! profilo, WebView2 viene riallineato.

use super::BrowserApp;
use engine::ExtensionInfo;
use extensions::{COMPATIBILITY, Manifest, Risk};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use ui::Action;
use ui::model::Tool;
use ui::rustpass::ExtOpen;
use ui::sheet::{Button, Card, Part, Row, Sheet, Tone};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Installed {
    /// Nome della cartella sotto `extensions\`.
    pub(crate) uid: String,
    pub(crate) name: String,
    pub(crate) version: String,
    /// Profilo WebView2 -> attiva.
    pub(crate) profiles: BTreeMap<String, bool>,
    /// Id assegnato dal motore (dipende dalla cartella, quindi e' lo stesso in ogni profilo).
    pub(crate) id: String,
    /// Profili che hanno ancora la versione precedente.
    outdated: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Extensions {
    pub(crate) list: Vec<Installed>,
    /// In attesa di conferma: cartella scelta, manifest.
    pub(crate) review: Option<(PathBuf, Manifest)>,
    /// Profili gia' riallineati in questa sessione.
    aligned: HashSet<String>,
    pub(crate) error: String,
    pub(crate) busy: bool,
    /// Scheda a cui si riferisce l'elenco del popup.
    pub(super) seen_tab: Option<engine::TabId>,
}

fn file(root: &Path) -> PathBuf {
    root.join("extensions.json")
}

impl BrowserApp {
    fn ext_dir(&self, uid: &str) -> PathBuf {
        self.paths.root().join("extensions").join(uid)
    }

    pub(super) fn load_extensions(&mut self) {
        self.exts.list = std::fs::read_to_string(file(self.paths.root()))
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<Installed>>(&t).ok())
            .unwrap_or_default();
        self.exts
            .list
            .retain(|e| !e.uid.is_empty() && e.uid.bytes().all(|b| b.is_ascii_alphanumeric()));
        // un elenco ripristinato puo' citare estensioni i cui file non ci sono piu'
        let base = self.paths.root().join("extensions");
        self.exts
            .list
            .retain(|e| base.join(&e.uid).join("manifest.json").is_file());
        self.extensions_changed();
        if crate::is_secondary_window() {
            return;
        }
        // cartelle di estensioni rimosse mentre il motore le usava
        let known: HashSet<String> = self.exts.list.iter().map(|e| e.uid.clone()).collect();
        for e in std::fs::read_dir(self.paths.root().join("extensions"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if !known.contains(e.file_name().to_string_lossy().as_ref()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    fn save_extensions(&mut self) {
        if let Ok(t) = serde_json::to_string_pretty(&self.exts.list)
            && let Err(e) = common::fsutil::write_atomic(&file(self.paths.root()), t.as_bytes())
        {
            self.exts.error = format!("Elenco non salvato: {e}");
        }
        crate::health::keep(&self.paths, "extensions.json");
        self.extensions_changed();
    }

    /// Voci del popup Estensioni per la scheda attiva.
    pub(super) fn extensions_changed(&mut self) {
        let profile = self.current_profile();
        self.shell.extensions = self
            .exts
            .list
            .iter()
            .filter(|e| e.profiles.get(&profile) == Some(&true) && !e.id.is_empty())
            .map(|e| (e.name.clone(), self.ext_open(e)))
            .collect();
        self.tool_changed(Tool::Extensions);
    }

    fn current_profile(&self) -> String {
        self.model
            .active_tab()
            .filter(|t| !t.is_native())
            .map_or_else(|| self.model.active_ws.clone(), |t| self.profile_of(t))
    }

    fn ext_open(&self, e: &Installed) -> ExtOpen {
        if e.id == crate::rustpass_link::EXTENSION_ID {
            return ExtOpen::Passwords;
        }
        self.ext_page(e, false)
            .map_or(ExtOpen::Nothing, ExtOpen::Page)
    }

    /// Indirizzo della finestrella (o delle opzioni) di un'estensione.
    fn ext_page(&self, e: &Installed, options: bool) -> Option<String> {
        let m = extensions::read(&self.ext_dir(&e.uid)).ok()?;
        let page = if options {
            m.options
        } else {
            m.popup.or(m.options)
        }?;
        (!e.id.is_empty()).then(|| format!("chrome-extension://{}/{page}", e.id))
    }

    /// Workspace e identita' in cui si puo' attivare: (profilo, nome).
    pub(super) fn ext_profiles(&self) -> Vec<(String, String)> {
        let ws = self
            .model
            .workspaces
            .iter()
            .map(|w| (w.id.clone(), format!("Workspace {}", w.name)));
        let ids = self
            .feat
            .settings
            .identities
            .iter()
            .map(|i| (i.id.clone(), format!("Identita' {}", i.name)));
        ws.chain(ids).collect()
    }

    // ---- allineamento con WebView2 ---------------------------------------------------------

    /// E' nata una scheda: la prima di ogni profilo riallinea le sue estensioni.
    pub(super) fn extensions_tab_created(&mut self, profile: &str, private: bool) {
        if private || !self.engine.extensions_on() || !self.exts.aligned.insert(profile.into()) {
            return;
        }
        if let Err(e) = self.engine.list_extensions(profile) {
            tracing::warn!("estensioni: {e}");
        }
    }

    pub(super) fn extensions_listed(&mut self, profile: &str, present: &[ExtensionInfo]) {
        let mut add = Vec::new();
        for e in &self.exts.list {
            let want = e.profiles.get(profile).copied();
            let found = present.iter().find(|p| p.id == e.id && !e.id.is_empty());
            match (want, found) {
                (Some(true), None) => add.push(self.ext_dir(&e.uid)),
                (Some(_), Some(_)) if e.outdated.iter().any(|p| p == profile) => {
                    add.push(self.ext_dir(&e.uid));
                }
                (Some(on), Some(p)) if p.enabled != on => {
                    let _ = self.engine.enable_extension(profile, &p.id, on);
                }
                _ => {}
            }
        }
        for dir in add {
            let _ = self.engine.add_extension(profile, &dir);
        }
        for p in present {
            let known = self
                .exts
                .list
                .iter()
                .any(|e| e.id == p.id && e.profiles.contains_key(profile));
            if !known {
                let _ = self.engine.remove_extension(profile, &p.id);
            }
        }
    }

    /// L'estensione gia' installata che `m` sostituirebbe. Per il motore conta la chiave, per la
    /// persona il nome: se non indicano la stessa, l'installazione si rifiuta.
    fn extension_replaced(&self, m: &extensions::Manifest) -> Result<Option<Installed>, String> {
        let same_key = |e: &&Installed| {
            m.key_id.as_ref().is_some_and(|k| {
                *k == e.id
                    || extensions::read(&self.ext_dir(&e.uid))
                        .is_ok_and(|x| x.key_id.as_ref() == Some(k))
            })
        };
        let by_key = self.exts.list.iter().find(same_key);
        let by_name = self.exts.list.iter().find(|e| e.name == m.name);
        match (by_key, by_name) {
            (Some(k), Some(n)) if k.uid == n.uid => Ok(Some(k.clone())),
            (Some(k), _) => Err(format!(
                "usa la stessa chiave di «{}», gia' installata: ne prenderebbe il posto e i dati. Se e' voluto, rimuovi prima quella",
                k.name
            )),
            (None, n) => Ok(n.cloned()),
        }
    }

    pub(super) fn extension_added(
        &mut self,
        profile: &str,
        dir: &Path,
        result: Result<ExtensionInfo, String>,
    ) {
        let uid = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // due voci non possono avere lo stesso identificativo: la seconda ha preso il posto
        // della prima. Si toglie, e quella vera torna al suo posto
        if let Ok(info) = &result
            && let Some(first) = self
                .exts
                .list
                .iter()
                .find(|e| e.id == info.id && e.uid != uid)
                .cloned()
        {
            tracing::warn!("estensione in conflitto con «{}»: tolta", first.name);
            self.exts.error = format!(
                "L'estensione voleva prendere il posto di «{}»: e' stata tolta.",
                first.name
            );
            self.exts.list.retain(|e| e.uid != uid);
            let _ = std::fs::remove_dir_all(self.ext_dir(&uid));
            let _ = self
                .engine
                .add_extension(profile, &self.ext_dir(&first.uid));
            self.save_extensions();
            return;
        }
        let Some(e) = self.exts.list.iter_mut().find(|e| e.uid == uid) else {
            return;
        };
        match result {
            Ok(info) => {
                e.id = info.id.clone();
                e.outdated.retain(|p| p != profile);
                let on = e.profiles.get(profile).copied().unwrap_or(false);
                if info.enabled != on {
                    let _ = self.engine.enable_extension(profile, &info.id, on);
                }
                tracing::info!("estensione «{}» pronta in {profile}", e.name);
            }
            Err(why) => {
                tracing::warn!("estensione «{}» rifiutata: {why}", e.name);
                self.exts.error = format!("«{}» non e' stata accettata dal motore: {why}", e.name);
            }
        }
        self.save_extensions();
    }

    // ---- comandi ----------------------------------------------------------------------------

    pub(crate) fn extension_review(&mut self, chosen: &Path) {
        self.exts.error.clear();
        self.exts.review = None;
        match extensions::locate(chosen)
            .ok_or_else(|| "qui non c'e' un file manifest.json".to_string())
            .and_then(|d| extensions::read(&d).map(|m| (d, m)))
            .and_then(|r| self.extension_replaced(&r.1).map(|_| r))
        {
            Ok(r) => self.exts.review = Some(r),
            Err(e) => self.exts.error = format!("Non si puo' aggiungere: {e}."),
        }
        self.tool_changed(Tool::Extensions);
    }

    pub(super) fn extension_install(&mut self, form: &serde_json::Value) {
        // una copia alla volta: due insieme installerebbero due volte la stessa estensione
        if self.exts.busy {
            return;
        }
        let Some((from, m)) = self.exts.review.take() else {
            return;
        };
        // stessa estensione gia' presente: si aggiorna nella stessa cartella, cosi' tiene i dati
        let old = match self.extension_replaced(&m) {
            Ok(old) => old,
            Err(e) => {
                self.exts.error = format!("Non si puo' aggiungere: {e}.");
                return;
            }
        };
        // valgono le caselle di adesso: dove non e' spuntata si spegne, anche se prima era attiva
        let had = |id: &str| old.as_ref().is_some_and(|o| o.profiles.contains_key(id));
        let profiles: BTreeMap<String, bool> = self
            .ext_profiles()
            .into_iter()
            .map(|(id, _)| {
                let on = form[format!("in:{id}")] == "true";
                (id, on)
            })
            .filter(|(id, on)| *on || had(id))
            .collect();
        if !profiles.values().any(|on| *on) {
            self.exts.error = "Scegli almeno un workspace o un'identita'.".into();
            self.exts.review = Some((from, m));
            return;
        }
        let uid = old
            .as_ref()
            .map_or_else(|| common::new_uid()[..12].to_string(), |e| e.uid.clone());
        let dir = self.ext_dir(&uid);
        let fresh = dir.with_extension("nuova");
        self.exts.busy = true;
        self.later(
            "estensione-copia",
            move || {
                let _ = std::fs::remove_dir_all(&fresh);
                extensions::copy(&from, &fresh)?;
                // cio' che si installa e' cio' che si e' letto e approvato
                if extensions::read(&fresh)? != m {
                    let _ = std::fs::remove_dir_all(&fresh);
                    return Err("la cartella e' cambiata nel frattempo".to_string());
                }
                if dir.exists() {
                    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
                }
                std::fs::rename(&fresh, &dir).map_err(|e| e.to_string())?;
                Ok(m)
            },
            move |app, r| {
                app.exts.busy = false;
                match r {
                    Ok(m) => app.extension_copied(uid, m, profiles),
                    Err(e) => app.exts.error = format!("Installazione non riuscita: {e}."),
                }
                app.tool_changed(Tool::Extensions);
            },
        );
    }

    fn extension_copied(&mut self, uid: String, m: Manifest, profiles: BTreeMap<String, bool>) {
        let at = self.exts.list.iter().position(|e| e.uid == uid);
        let mut e = at.map_or_else(Installed::default, |i| self.exts.list[i].clone());
        e.outdated = e.profiles.keys().cloned().collect();
        e.profiles.extend(profiles);
        (e.uid, e.name, e.version) = (uid, m.name, m.version);
        let (dir, all) = (self.ext_dir(&e.uid), e.profiles.clone());
        match at {
            Some(i) => self.exts.list[i] = e,
            None => self.exts.list.push(e),
        }
        self.save_extensions();
        for p in all.keys() {
            // i profili senza schede aperte si allineano alla loro prossima scheda
            if self.engine.add_extension(p, &dir).is_err() {
                self.exts.aligned.remove(p);
            }
        }
        self.shell.notice = Some(
            "Estensione installata. Ricarica le pagine aperte; se non parte subito, ricarica ancora o riavvia Chrust."
                .into(),
        );
    }

    fn extension_set(&mut self, uid: &str, profile: &str, on: bool) {
        let dir = self.ext_dir(uid);
        let Some(e) = self.exts.list.iter_mut().find(|e| e.uid == uid) else {
            return;
        };
        let before = e.profiles.insert(profile.into(), on);
        let id = e.id.clone();
        let r = match before {
            None if on => self.engine.add_extension(profile, &dir),
            _ => self.engine.enable_extension(profile, &id, on),
        };
        if r.is_err() {
            self.exts.aligned.remove(profile);
        }
        self.save_extensions();
    }

    fn extension_remove(&mut self, uid: &str) {
        let Some(i) = self.exts.list.iter().position(|e| e.uid == uid) else {
            return;
        };
        let e = self.exts.list.remove(i);
        for p in e.profiles.keys() {
            if self.engine.remove_extension(p, &e.id).is_err() {
                self.exts.aligned.remove(p);
            }
        }
        // la cartella serve al motore finche' non ha finito: si elimina al prossimo avvio
        self.save_extensions();
    }

    pub(super) fn extensions_command(&mut self, name: &str, arg: &str) {
        let mut parts = name.split('|');
        match parts.next().unwrap_or("") {
            "ext_enabled" => {
                self.feat.settings.extensions = arg == "true";
                self.feat.save();
            }
            "ext_choose" => {
                let owner = self.hwnd.unwrap_or(0);
                if let Some(dir) =
                    crate::dialogs::pick_folder(owner, "Cartella dell'estensione scompattata")
                {
                    self.extension_review(&dir);
                }
            }
            "ext_install" => {
                let form = serde_json::from_str(arg).unwrap_or_default();
                self.exts.error.clear();
                self.extension_install(&form);
            }
            "ext_cancel" => self.exts.review = None,
            "ext_set" => {
                if let (Some(uid), Some(p)) = (parts.next(), parts.next()) {
                    self.extension_set(uid, p, arg == "true");
                }
            }
            "ext_remove" => self.extension_remove(arg),
            _ => {}
        }
        self.tool_changed(Tool::Extensions);
    }

    // ---- pagina ------------------------------------------------------------------------------

    pub(super) fn extensions_sheet(&self) -> Sheet {
        let st = &self.feat.settings;
        let mut sheet = Sheet {
            intro: "Estensioni Chromium scompattate, scelte da te da una cartella. Non e' il Chrome Web Store: non tutte funzionano.".into(),
            cards: Vec::new(),
        };
        let tone = |r: Risk| match r {
            Risk::High => Tone::Bad,
            Risk::Medium => Tone::Warn,
            Risk::Low => Tone::Dim,
        };
        if !st.extensions || !self.engine.extensions_on() {
            let why = if crate::startup::safe_mode() {
                "In modalita' sicura le estensioni sono in pausa."
            } else if st.extensions {
                "Attive dal prossimo avvio."
            } else {
                "Spente: quelle installate restano, ma non girano."
            };
            let mut card = Card::new("Estensioni", why).toggle(
                "ext_enabled",
                "Consenti le estensioni",
                "La modifica vale dal prossimo avvio",
                st.extensions,
            );
            if st.extensions && !crate::startup::safe_mode() {
                card = card.buttons(vec![
                    Button::cmd("Riavvia ora", "restart_normal", "").primary(),
                ]);
            }
            sheet.cards.push(card);
            return sheet;
        }
        if let Some((dir, m)) = &self.exts.review {
            let mut card = Card::new(&format!("{} {}", m.name, m.version), &m.description)
                .with(Part::Note(format!("Da {}", dir.display())))
                .with(Part::Text("Potra':".into()))
                .with(Part::Lines(
                    extensions::explain(m)
                        .into_iter()
                        .map(|(r, t)| (tone(r), t))
                        .collect(),
                ))
                .with(Part::Note(
                    "Aggiungila solo se ti fidi di chi l'ha scritta. Chrust non controlla il suo codice.".into(),
                ))
                .with(Part::Separator)
                .with(Part::Text("Attiva in:".into()));
            let here = self.current_profile();
            let old = self.exts.list.iter().find(|e| e.name == m.name);
            if let Some(o) = old {
                card = card.with(Part::Lines(vec![(
                    Tone::Warn,
                    format!(
                        "Sostituisce \"{} {}\", gia' installata: ne prende i dati e i permessi qui sopra valgono dove resta spuntata.",
                        o.name, o.version
                    ),
                )]));
            }
            for (id, label) in self.ext_profiles() {
                card = card.with(Part::Check {
                    on: old.map_or(id == here, |o| o.profiles.get(&id) == Some(&true)),
                    id: format!("in:{id}"),
                    label,
                });
            }
            sheet.cards.push(card.buttons(vec![
                Button::cmd("Installa", "ext_install", "").form().primary(),
                Button::cmd("Annulla", "ext_cancel", ""),
            ]));
        } else {
            let mut card = Card::new(
                "Aggiungi un'estensione",
                "Scompatta il file .zip dell'estensione, poi scegli la cartella che contiene manifest.json. Per aggiornarla, ripeti con la versione nuova.",
            );
            if self.exts.busy {
                card = card.with(Part::Note("Copia in corso...".into()));
            }
            sheet.cards.push(card.buttons(vec![
                Button::cmd("Scegli la cartella", "ext_choose", "").primary(),
            ]));
        }
        if !self.exts.error.is_empty() {
            sheet.cards.push(
                Card::default().with(Part::Lines(vec![(Tone::Bad, self.exts.error.clone())])),
            );
        }
        let names = self.ext_profiles();
        for e in &self.exts.list {
            let mut card = Card::new(&format!("{} {}", e.name, e.version), "");
            for (id, label) in &names {
                card = card.toggle(
                    &format!("ext_set|{}|{id}", e.uid),
                    label,
                    "",
                    e.profiles.get(id) == Some(&true),
                );
            }
            let mut buttons = Vec::new();
            for (options, label) in [(false, "Apri"), (true, "Opzioni")] {
                if let Some(url) = self.ext_page(e, options) {
                    buttons.push(Button::act(
                        label,
                        Action::Navigate {
                            input: url,
                            new_tab: true,
                            split: false,
                        },
                    ));
                }
            }
            buttons.push(
                Button::cmd("Rimuovi", "ext_remove", e.uid.clone())
                    .confirm("Si eliminano anche i dati salvati dall'estensione."),
            );
            sheet.cards.push(card.buttons(buttons));
        }
        let mut compat = Card::new(
            "Compatibilita'",
            "Cosa funziona, misurato con un'estensione di prova. Le schede temporanee non usano mai estensioni.",
        );
        for (what, ok, note) in COMPATIBILITY {
            let mut row = Row::new(what, note);
            row.badge = Some(if ok {
                (Tone::Good, "Funziona".into())
            } else {
                (Tone::Dim, "No".into())
            });
            compat = compat.row(row);
        }
        sheet.cards.push(compat);
        sheet.cards.push(Card::new("Opzioni", "").toggle(
            "ext_enabled",
            "Consenti le estensioni",
            "La modifica vale dal prossimo avvio",
            true,
        ));
        sheet
    }
}
