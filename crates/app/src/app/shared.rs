//! Tutte le finestre mostrano gli stessi workspace, schede e gruppi.
//!
//! Il documento condiviso e' `session.json` (`shared_session`). Ogni finestra vi scrive solo cio'
//! che ha cambiato e applica al proprio modello cio' che hanno cambiato le altre. Restano di
//! ciascuna finestra: la scheda in uso, la vista divisa, le pagine vuote e le Impostazioni.
//! Le finestre delle app (`--app`) e le identita' temporanee non partecipano.

use super::BrowserApp;
use crate::shared_session::{self as shared, Changed, Delta};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ui::model::TabId;
use ui::model::{NEWTAB_URL, SavedTab, Split, TabModel, TabState};

/// Titoli, indirizzi e scorrimento cambiano di continuo: si salvano insieme dopo un attimo.
const PAGE_DELAY: Duration = Duration::from_secs(2);
/// Sessione non scritta (file occupato, disco pieno): si riprova dopo questo tempo.
const RETRY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct SharedState {
    /// Stato di questa finestra all'ultimo scambio.
    mine: Value,
    /// Documento condiviso all'ultimo scambio.
    seen: Value,
    /// Il file e' cambiato (lo dice `watch_session`).
    changed: Arc<AtomicBool>,
    /// Scheda in uso e vista divisa salvate, com'erano all'avvio.
    last: Option<(TabId, Option<Split>)>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn group_key(ws: &str, name: &str) -> String {
    // l'id di un workspace non contiene mai '/'
    format!("{ws}/{name}")
}

fn saved_json(list: &[SavedTab]) -> Value {
    list.iter()
        .map(|t| {
            json!({"url": t.url, "title": t.title, "custom_title": t.custom_title,
                   "identity": t.identity, "pinned": t.pinned})
        })
        .collect::<Vec<_>>()
        .into()
}

fn saved_from(v: &Value) -> Vec<SavedTab> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|t| SavedTab {
            url: text(&t["url"]),
            title: text(&t["title"]),
            custom_title: text(&t["custom_title"]),
            identity: text(&t["identity"]),
            pinned: t["pinned"] == true,
        })
        .filter(|t| !t.url.is_empty())
        .collect()
}

/// Dopo ogni unione: indici ricavati dagli uid e gruppi con nome salvati con i loro siti.
/// Dipende solo dal documento, quindi ogni finestra ottiene lo stesso risultato.
fn settle(doc: &mut Value) {
    let mut groups: Vec<(String, Value)> = Vec::new();
    for (ws, e) in doc["ws"].as_object_mut().into_iter().flatten() {
        let list = e["tabs"].as_array().cloned().unwrap_or_default();
        let at = |u: &Value| list.iter().position(|t| u.is_string() && t["uid"] == *u);
        let active = at(&e["active_uid"]).unwrap_or_else(|| {
            let old = e["active"].as_u64().unwrap_or(0) as usize;
            old.min(list.len().saturating_sub(1))
        });
        e["active"] = json!(active);
        if let Some(uids) = e["split"]["uids"].as_array().cloned() {
            let others: Vec<usize> = uids.iter().filter_map(at).collect();
            if others.len() == uids.len() && !others.is_empty() {
                e["split"]["others"] = json!(others);
            } else if let Some(m) = e.as_object_mut() {
                m.remove("split");
            }
        }
        let mut names: Vec<&str> = Vec::new();
        for g in list.iter().filter_map(|t| t["group"].as_str()) {
            if !g.is_empty() && !names.contains(&g) {
                names.push(g);
            }
        }
        for g in names {
            let tabs: Vec<Value> = list
                .iter()
                .filter(|t| t["group"] == g && t["url"] != NEWTAB_URL)
                .cloned()
                .collect();
            if !tabs.is_empty() {
                groups.push((group_key(ws, g), saved_json(&saved_from(&json!(tabs)))));
            }
        }
    }
    if !doc["groups"].is_object() {
        doc["groups"] = json!({});
    }
    for (k, v) in groups {
        doc["groups"][k] = v;
    }
}

impl BrowserApp {
    /// Le finestre delle app hanno una pagina sola e non partecipano.
    fn shares_session(&self) -> bool {
        crate::webapps::current().is_none()
    }

    /// Stato di questa finestra, senza cio' che resta suo.
    fn shared_doc(&self) -> Value {
        let mut doc = self.session_doc();
        // una scheda gia' condivisa lo resta anche se torna alla pagina vuota ("Indietro"):
        // toglierla dal documento vorrebbe dire chiuderla in ogni finestra, questa compresa
        let known = shared::uids(&self.shared.seen);
        for (_, e) in doc["ws"].as_object_mut().into_iter().flatten() {
            if let Some(list) = e["tabs"].as_array_mut() {
                list.retain(|t| {
                    !shared::is_local(t) || t["uid"].as_str().is_some_and(|u| known.contains(u))
                });
            }
        }
        doc["groups"] = self
            .model
            .saved_groups
            .iter()
            .map(|((ws, name), tabs)| (group_key(ws, name), saved_json(tabs)))
            .collect::<Map<_, _>>()
            .into();
        doc["workspaces"] = self
            .model
            .workspaces
            .iter()
            .map(|w| {
                let v = json!({"name": w.name, "color": w.color, "icon": w.icon});
                (w.id.clone(), v)
            })
            .collect::<Map<_, _>>()
            .into();
        doc
    }

    /// Voci di questa finestra che il prossimo avvio ritrova: vale l'ultima che ha salvato.
    fn window_part(&self, doc: &mut Value) {
        let mine = self.session_doc();
        doc["version"] = mine["version"].clone();
        doc["active_ws"] = mine["active_ws"].clone();
        doc["collapsed_groups"] = mine["collapsed_groups"].clone();
        let uid = |id| {
            let t = self.model.tab(id).filter(|t| !t.is_temporary())?;
            Some(t.uid.clone())
        };
        let ws = &self.model.active_ws;
        if !doc["ws"][ws].is_object() {
            return;
        }
        let entry = &mut doc["ws"][ws];
        if let Some(u) = uid(self.model.active) {
            entry["active_uid"] = json!(u);
        }
        match (&self.model.split, &mine["ws"][ws]["split"]) {
            (Some(s), v) if v.is_object() => {
                let mut v = v.clone();
                v["uids"] = json!(s.others.iter().map(|&o| uid(o)).collect::<Vec<_>>());
                entry["split"] = v;
            }
            _ => {
                if let Some(m) = entry.as_object_mut() {
                    m.remove("split");
                }
            }
        }
    }

    // ---- avvio ----------------------------------------------------------------------------

    /// Carica le schede di tutti i workspace, qualunque sia la pagina di avvio: "Nuova scheda"
    /// e "Pagina specifica" ne aggiungono una, non tolgono le altre.
    pub(crate) fn load_shared(&mut self) {
        if !self.shares_session() {
            return;
        }
        let path = self.session_path();
        let none = json!({"ws": {}});
        let start = shared::read(&path)
            .or_else(|| {
                tracing::warn!("session.json assente o illeggibile: uso la copia di sicurezza");
                shared::read(&self.session_backup_path())
            })
            .unwrap_or_else(|| none.clone());
        let mut adopted = Vec::new();
        let prepare = |doc: &mut Value| {
            if !crate::is_secondary_window() {
                adopted = self.adopt_old_windows(doc);
            }
            self.complete_workspaces(doc);
            settle(doc);
        };
        // si riscrive subito: le altre finestre devono trovare gli stessi uid
        let doc = match shared::commit(&path, &none, &none, &start, prepare) {
            Ok(c) => {
                for file in adopted {
                    let _ = std::fs::remove_file(file);
                }
                c.doc
            }
            Err(e) => {
                tracing::warn!("sessione letta ma non aggiornata: {e}");
                let mut doc = start;
                settle(&mut doc);
                doc
            }
        };
        self.add_workspaces(&doc);
        self.apply_session(&doc, true, true);
        self.read_groups(&doc);
        self.remember_active();
        self.shared.seen = doc;
        self.shared.mine = self.shared_doc();
        self.watch_session();
    }

    /// Scheda in uso e vista divisa appena rilette: servono a `show_last_active`.
    fn remember_active(&mut self) {
        if let Some(t) = self.model.active_tab() {
            self.shared.last = Some((t.id, self.model.split.clone()));
        }
    }

    /// Prove: come l'avvio dopo un aggiornamento, per il workspace in uso.
    pub(crate) fn debug_restart(&mut self) {
        self.restore_session(true, false);
        self.remember_active();
    }

    /// I workspace delle impostazioni che il documento non elenca ancora.
    fn complete_workspaces(&self, doc: &mut Value) {
        if !doc["workspaces"].is_object() {
            doc["workspaces"] = json!({});
        }
        for w in &self.model.workspaces {
            if doc["workspaces"][&w.id].is_null() {
                doc["workspaces"][&w.id] =
                    json!({"name": w.name, "color": w.color, "icon": w.icon});
            }
        }
    }

    /// Dopo un aggiornamento: la scheda e la vista divisa di prima, al posto della pagina vuota.
    pub(super) fn show_last_active(&mut self) {
        let Some((id, split)) = self.shared.last.take() else {
            return;
        };
        if self.model.tab(id).is_none() || self.model.active == id {
            return;
        }
        let blank = self
            .model
            .active_tab()
            .filter(|t| t.url == NEWTAB_URL)
            .map(|t| t.id);
        self.model.activate(id);
        if let Some(b) = blank {
            self.model.close(b);
        }
        self.model.split = split;
        self.model.normalize_split();
    }

    /// Le finestre aggiuntive delle versioni fino alla 1.6.0 tenevano le loro schede in
    /// `windows\<uid>.json`: quelle interrotte (non chiuse dall'utente) entrano nella sessione.
    /// Restituisce i file da togliere quando la sessione e' al sicuro su disco.
    fn adopt_old_windows(&self, doc: &mut Value) -> Vec<PathBuf> {
        let mut done = Vec::new();
        let dir = self.paths.root().join("windows");
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let file = e.path();
            if file.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let w: Value = std::fs::read(&file)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            let pid = w["pid"].as_u64().and_then(|p| u32::try_from(p).ok());
            if pid.is_some_and(crate::single_instance::process_alive) && w["closed"] != true {
                continue;
            }
            if w["closed"] == false {
                self.merge_window(doc, &w);
            }
            done.push(file);
        }
        done
    }

    /// Aggiunge a `doc` le schede di una finestra di prima, nel suo workspace.
    pub(super) fn merge_window(&self, doc: &mut Value, w: &Value) {
        let ws = text(&w["ws"]);
        if !self.model.workspaces.iter().any(|x| x.id == ws) {
            return;
        }
        let tabs: Vec<Value> = w["tabs"]["tabs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| !shared::is_local(t))
            .cloned()
            .collect();
        if tabs.is_empty() {
            return;
        }
        let mut more = json!({"ws": {}});
        more["ws"][ws] = json!({"tabs": tabs});
        shared::normalize(&mut more);
        // in coda alle schede che ci sono gia'
        let mut d = shared::delta(&json!({"ws": {}}), &more);
        if let Some(first) = d.added.first_mut() {
            first.after = Some(String::new());
        }
        shared::apply(&d, doc);
    }

    /// Workspace creati in un'altra finestra dopo l'ultimo salvataggio delle impostazioni.
    fn add_workspaces(&mut self, doc: &Value) {
        for (id, v) in doc["workspaces"].as_object().into_iter().flatten() {
            if !self.model.workspaces.iter().any(|w| w.id == *id) {
                self.set_workspace(id, v);
            }
        }
    }

    fn set_workspace(&mut self, id: &str, v: &Value) {
        let color = |i: usize| v["color"][i].as_u64().unwrap_or(0) as u8;
        let color = [color(0), color(1), color(2)];
        let (name, icon) = (text(&v["name"]), text(&v["icon"]));
        if name.is_empty() {
            return;
        }
        if let Some(w) = self.model.workspaces.iter_mut().find(|w| w.id == id) {
            (w.name, w.icon, w.color) = (name, icon, color);
        } else {
            let w = common::settings::WorkspaceDef {
                id: id.to_string(),
                name,
                color,
                icon,
                // Home, pagina di avvio e ricerca scelte nell'altra finestra
                prefs: common::settings::Settings::load(&self.paths.settings())
                    .0
                    .workspaces
                    .into_iter()
                    .find(|w| w.id == id)
                    .map(|w| w.prefs)
                    .unwrap_or_default(),
            };
            if w.has_safe_id() {
                self.model.workspaces.push(w);
            }
        }
    }

    fn read_groups(&mut self, doc: &Value) {
        self.model.saved_groups = doc["groups"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| {
                let (ws, name) = k.split_once('/')?;
                Some(((ws.to_string(), name.to_string()), saved_from(v)))
            })
            .collect();
    }

    /// Un thread aspetta (senza consumare CPU) che un file della cartella dati venga sostituito
    /// e sveglia la finestra solo se e' `session.json`.
    fn watch_session(&self) {
        let (root, path) = (self.paths.root().to_path_buf(), self.session_path());
        let (flag, ctx) = (self.shared.changed.clone(), self.ctx.clone());
        let started = std::thread::Builder::new()
            .name("sessione".into())
            .spawn(move || {
                let stamp = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
                let mut last = stamp(&path);
                let ended = crate::winstyle::watch_renames(&root, || {
                    let now = stamp(&path);
                    if now != last {
                        last = now;
                        flag.store(true, Ordering::Release);
                        ctx.request_repaint();
                    }
                });
                tracing::warn!("sessione: controllo delle altre finestre finito: {ended:?}");
            });
        if let Err(e) = started {
            tracing::warn!("sessione: controllo delle altre finestre non avviato: {e}");
        }
    }

    // ---- scambio --------------------------------------------------------------------------

    /// Salva le modifiche di questa finestra. Le finestre delle app non salvano sessione.
    pub fn save_session(&mut self) {
        if self.shares_session() && !self.exchange(true) {
            self.session_dirty = true;
            self.ctx.request_repaint_after(RETRY);
        }
    }

    /// Fine di ogni passaggio: salva se serve. Non durante un trascinamento, che ricorda le
    /// posizioni delle schede: l'unione con le altre finestre le potrebbe spostare.
    pub(super) fn session_flush(&mut self, ctx: &egui::Context) {
        if self.test.is_some() {
            return;
        }
        let wait = self
            .page_dirty
            .map(|t| PAGE_DELAY.saturating_sub(t.elapsed()));
        if self.session_dirty || wait.is_some_and(|w| w.is_zero()) {
            if ctx.input(|i| i.pointer.any_down()) {
                return;
            }
            self.session_dirty = false;
            self.page_dirty = None;
            self.save_session();
            self.projects_sync();
        } else if let Some(w) = wait {
            ctx.request_repaint_after(w);
        }
    }

    /// A ogni passaggio, anche a finestra nascosta: riceve le modifiche delle altre finestre.
    pub(crate) fn shared_tick(&mut self, ctx: &egui::Context) {
        if !self.shared.changed.load(Ordering::Acquire) || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.shared.changed.store(false, Ordering::Release);
        if self.shares_session() && !self.exchange(false) {
            self.shared.changed.store(true, Ordering::Release);
            ctx.request_repaint_after(RETRY);
        }
    }

    /// `own`: scrive anche scheda in uso e vista divisa. Solo per modifiche nate qui: se lo
    /// facesse chi riceve, due finestre si risponderebbero all'infinito.
    fn exchange(&mut self, own: bool) -> bool {
        self.rejoin_groups();
        let mine = self.shared_doc();
        let SharedState {
            mine: before, seen, ..
        } = &self.shared;
        let done = shared::commit(&self.session_path(), before, &mine, seen, |doc| {
            if own {
                self.window_part(doc);
            }
            self.complete_workspaces_once(doc);
            settle(doc);
        });
        match done {
            Ok(c) => {
                let mut news = shared::delta(&self.shared.seen, &c.doc);
                if c.replaced {
                    news.removed.clear();
                }
                self.receive(&news);
                self.read_groups(&c.doc);
                self.shared.seen = c.doc;
                self.shared.mine = self.shared_doc();
                true
            }
            Err(e) => {
                tracing::warn!("sessione non salvata: {e}");
                false
            }
        }
    }

    /// Una scheda e' finita in un gruppo salvato e chiuso (stesso nome, da qualunque comando):
    /// il gruppo si riapre con i suoi siti. Altrimenti il salvataggio li sostituirebbe con
    /// quell'unica scheda.
    fn rejoin_groups(&mut self) {
        let open = |doc: &Value, ws: &str, name: &str| {
            doc["ws"][ws]["tabs"]
                .as_array()
                .is_some_and(|l| l.iter().any(|t| t["group"] == name))
        };
        let missing: Vec<(String, String, SavedTab)> = self
            .model
            .saved_groups
            .iter()
            .filter(|((ws, name), _)| {
                !self.shared.seen["groups"][group_key(ws, name)].is_null()
                    && !open(&self.shared.seen, ws, name)
            })
            .flat_map(|((ws, name), saved)| {
                let tabs = self.model.tabs_in(ws);
                let here: HashSet<&str> = tabs
                    .iter()
                    .filter(|t| t.group == *name)
                    .map(|t| t.url.as_str())
                    .collect();
                saved
                    .iter()
                    .filter(move |s| !here.is_empty() && !here.contains(s.url.as_str()))
                    .map(|s| (ws.clone(), name.clone(), s.clone()))
            })
            .collect();
        for (ws, name, s) in missing {
            let last = self
                .model
                .tabs_in(&ws)
                .iter()
                .rfind(|t| t.group == name)
                .map(|t| t.uid.clone());
            let t = self.model.insert_shared(&ws, &s.url, last.as_deref());
            t.group = name;
            t.title = s.title;
            t.custom_title = s.custom_title;
            t.identity = s.identity;
            t.pinned = s.pinned;
        }
    }

    /// Un file di una versione vecchia non elenca i workspace.
    fn complete_workspaces_once(&self, doc: &mut Value) {
        if !doc["workspaces"].is_object() {
            self.complete_workspaces(doc);
        }
    }

    /// Applica al modello le modifiche arrivate dal documento condiviso. Quelle nate qui ci
    /// sono gia': non hanno effetto.
    fn receive(&mut self, d: &Delta) {
        for (map, key, value) in &d.maps {
            match (*map, value) {
                ("workspaces", Some(v)) => self.set_workspace(key, v),
                ("workspaces", None) if self.model.workspaces.len() > 1 => {
                    let other = self.model.workspaces.iter().find(|w| w.id != *key);
                    if *key == self.model.active_ws
                        && let Some(id) = other.map(|w| w.id.clone())
                    {
                        self.switch_workspace(&id);
                    }
                    self.model.workspaces.retain(|w| w.id != *key);
                    self.model.parked.remove(key);
                    self.save_workspaces();
                }
                ("group_colors", Some(v)) => {
                    if let Some(i) = v.as_u64().and_then(|i| u8::try_from(i).ok()) {
                        self.model.group_colors.insert(key.clone(), i);
                    }
                }
                ("group_colors", None) => {
                    self.model.group_colors.remove(key);
                }
                _ => {}
            }
        }
        for a in &d.added {
            let uid = text(&a.tab["uid"]);
            let known = self.model.workspaces.iter().any(|w| w.id == a.ws);
            if !known || self.model.find_uid(&uid).is_some() {
                continue;
            }
            let url = text(&a.tab["url"]);
            self.model
                .insert_shared(&a.ws, &url, a.after.as_deref())
                .uid = uid.clone();
            self.fill_tab(&a.ws, &uid, &a.tab);
        }
        for uid in &d.removed {
            self.closed_elsewhere(uid);
        }
        for c in &d.changed {
            self.changed_elsewhere(c);
        }
        for (ws, order) in &d.order {
            for uid in order {
                if let Some((from, id)) = self.model.find_uid(uid)
                    && from != *ws
                {
                    self.engine.close_tab(id);
                    let list = self.model.tabs_in_mut(&from);
                    if let Some(i) = list.iter().position(|t| t.id == id) {
                        let mut t = list.remove(i);
                        t.state = TabState::Hibernated;
                        self.model.tabs_in_mut(ws).push(t);
                    }
                }
            }
            shared::reorder(self.model.tabs_in_mut(ws), order, |t: &TabModel| &t.uid);
        }
        self.after_receive();
    }

    /// La scheda in uso e i riquadri devono esistere ancora.
    fn after_receive(&mut self) {
        if self.model.tabs.is_empty() {
            self.model.open(NEWTAB_URL, false);
        }
        if self.model.active_tab().is_none() {
            let first = self.model.tabs[0].id;
            self.model.active = first;
        }
        self.model.normalize_split();
    }

    /// Chiusa in un'altra finestra: si chiude anche qui, salvo testo non inviato.
    fn closed_elsewhere(&mut self, uid: &str) {
        let Some((ws, id)) = self.model.find_uid(uid) else {
            return;
        };
        let busy = self
            .model
            .tabs_in(&ws)
            .iter()
            .find(|t| t.id == id)
            .is_some_and(|t| t.dirty || t.media_capture || t.downloads > 0);
        if busy && self.engine.has_tab(id) {
            self.shell.notice = Some(
                "Una scheda chiusa in un'altra finestra resta aperta qui: ha testo non inviato, una chiamata o un download in corso"
                    .into(),
            );
            return;
        }
        if ws == self.model.active_ws {
            self.close_quietly(id);
        } else {
            self.engine.close_tab(id);
            if let Some(p) = self.model.parked.get_mut(&ws) {
                p.tabs.retain(|t| t.id != id);
                if p.active == id {
                    p.active = p.tabs.first().map_or(0, |t| t.id);
                }
            }
        }
    }

    fn changed_elsewhere(&mut self, c: &Changed) {
        let Some((ws, id)) = self.model.find_uid(&c.uid) else {
            return;
        };
        let live = self.engine.has_tab(id);
        let seen_here = self.visible_ids().contains(&id);
        let Some(t) = self.model.tabs_in(&ws).iter().find(|t| t.id == id) else {
            return;
        };
        let busy = t.dirty || t.audio || t.media_capture || t.downloads > 0;
        // la pagina aperta qui non si tocca: chi guarda o scrive non la vede saltare altrove
        let keep_page = live && (seen_here || busy || !c.moved || t.url == c.url);
        if live && !keep_page {
            // in secondo piano: alla prossima visita si apre dove l'altra finestra l'ha lasciata
            self.engine.close_tab(id);
            self.wake.forget(id);
            self.res.pending_hibernate.remove(&id);
        }
        let set: Map<String, Value> = shared::applicable(c, &t.url.clone())
            .filter(|(k, _)| !keep_page || !shared::PAGE.contains(k))
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect();
        self.fill_tab(&ws, &c.uid, &Value::Object(set));
        if live
            && !keep_page
            && let Some(t) = self.model.tab_mut(id)
        {
            t.state = TabState::Hibernated;
        }
    }

    /// Scrive nella scheda le voci presenti in `v` (le altre restano come sono).
    pub(super) fn fill_tab(&mut self, ws: &str, uid: &str, v: &Value) {
        if let Some(i) = v["identity"].as_str().filter(|i| !i.is_empty())
            && self.model.identity(i).is_none()
            && let Some(new) = self.feat.learn_identity(i)
        {
            self.model.identities.insert(0, new);
        }
        let identities = &self.feat.settings.identities;
        let Some(t) = self.model.tabs_in_mut(ws).iter_mut().find(|t| t.uid == uid) else {
            return;
        };
        let has = |k: &str| v.get(k).is_some();
        if has("url") {
            t.url = text(&v["url"]);
        }
        if has("title") {
            t.title = text(&v["title"]);
        }
        if has("custom_title") {
            t.custom_title = text(&v["custom_title"]);
        }
        if has("pinned") {
            t.pinned = v["pinned"] == true;
        }
        if has("group") {
            t.group = text(&v["group"]);
        }
        if has("identity") {
            // un'identita' eliminata non torna: la scheda usa quella del workspace
            t.identity = v["identity"]
                .as_str()
                .filter(|i| identities.iter().any(|d| d.id == *i))
                .unwrap_or("")
                .to_string();
        }
        if has("scroll_x") || has("scroll_y") {
            t.scroll = (
                v["scroll_x"].as_f64().unwrap_or(t.scroll.0),
                v["scroll_y"].as_f64().unwrap_or(t.scroll.1),
            );
        }
        if let Some(nav) = v["nav"].as_array() {
            let list = nav
                .iter()
                .filter_map(|u| u.as_str().map(str::to_string))
                .collect();
            let idx = v["nav_idx"].as_u64().map_or(t.nav_idx, |i| i as usize);
            t.restore_nav(list, idx);
        }
    }

    // ---- gruppi ---------------------------------------------------------------------------

    /// Nuovo nome per un gruppo del workspace in uso; vuoto = le schede restano, senza gruppo.
    pub(super) fn rename_group(&mut self, from: &str, to: &str) {
        let to: String = to.trim().chars().take(60).collect();
        if from == to {
            return;
        }
        // un progetto e' legato al suo gruppo dal nome: cambiano insieme
        let project = self.projects.id_named(from);
        if let Some(id) = project.filter(|_| !to.is_empty()) {
            let form = json!({"arg": id, format!("project_rename:{id}"): to});
            self.cmd("project_rename", &form.to_string());
        }
        self.model.rename_group(from, &to);
        if self.shell.collapsed_groups.remove(from) && !to.is_empty() {
            self.shell.collapsed_groups.insert(to);
        }
    }

    // ---- gruppi salvati -------------------------------------------------------------------

    /// Riapre un gruppo chiuso con tutti i suoi siti; la prima scheda diventa quella in uso.
    pub(super) fn open_group(&mut self, name: &str) {
        let key = (self.model.active_ws.clone(), name.to_string());
        let open = self
            .model
            .tabs
            .iter()
            .find(|t| t.group == name)
            .map(|t| t.id);
        if let Some(id) = open {
            self.model.activate(id);
            return;
        }
        let Some(list) = self.model.saved_groups.get(&key).cloned() else {
            return;
        };
        let known: HashSet<String> = self
            .feat
            .settings
            .identities
            .iter()
            .map(|i| i.id.clone())
            .collect();
        let mut first = None;
        for s in list {
            let id = self.open_url(&s.url, true);
            if let Some(t) = self.model.tab_mut(id) {
                t.title = s.title;
                t.custom_title = s.custom_title;
                t.pinned = s.pinned;
                t.group = name.to_string();
                if known.contains(&s.identity) {
                    t.identity = s.identity;
                }
                if !t.is_native() {
                    t.state = TabState::Hibernated;
                }
            }
            first = first.or(Some(id));
        }
        self.shell.collapsed_groups.remove(name);
        if let Some(id) = first {
            self.model.activate(id);
        }
        self.session_dirty = true;
    }

    pub(super) fn forget_group(&mut self, name: &str) {
        self.model
            .saved_groups
            .remove(&(self.model.active_ws.clone(), name.to_string()));
        self.session_dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(uid: &str, url: &str, group: &str) -> Value {
        json!({"uid": uid, "url": url, "title": "T", "custom_title": "", "pinned": false,
               "group": group, "identity": ""})
    }

    #[test]
    fn named_groups_are_saved_and_outlive_their_tabs() {
        let mut doc = json!({"ws": {"lavoro": {"active": 0, "tabs": [
            tab("a", "https://a/", "Ufficio"), tab("b", "https://b/", ""), tab("c", "https://c/", "Ufficio")]}}});
        settle(&mut doc);
        assert_eq!(doc["groups"]["lavoro/Ufficio"].as_array().unwrap().len(), 2);
        assert_eq!(doc["groups"].as_object().unwrap().len(), 1);
        // chiuse tutte insieme: il gruppo resta com'era
        doc["ws"]["lavoro"]["tabs"] = json!([tab("b", "https://b/", "")]);
        settle(&mut doc);
        assert_eq!(doc["groups"]["lavoro/Ufficio"].as_array().unwrap().len(), 2);
        // una scheda vuota nel gruppo non cancella i siti salvati
        doc["ws"]["lavoro"]["tabs"] = json!([tab("n", NEWTAB_URL, "Ufficio")]);
        settle(&mut doc);
        assert_eq!(doc["groups"]["lavoro/Ufficio"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn active_tab_and_split_follow_the_uid_when_the_order_changes() {
        let mut doc = json!({"ws": {"w": {"active": 0, "active_uid": "c",
            "split": {"others": [0], "uids": ["a"], "sizes": [1.0, 1.0], "dir": "vertical"},
            "tabs": [tab("b", "https://b/", ""), tab("a", "https://a/", ""), tab("c", "https://c/", "")]}}});
        settle(&mut doc);
        assert_eq!(doc["ws"]["w"]["active"], 2);
        assert_eq!(doc["ws"]["w"]["split"]["others"], json!([1]));
        doc["ws"]["w"]["tabs"].as_array_mut().unwrap().remove(1);
        settle(&mut doc);
        assert!(doc["ws"]["w"]["split"].is_null());
        assert_eq!(doc["ws"]["w"]["active"], 1);
    }

    #[test]
    fn settling_twice_changes_nothing() {
        let mut doc = json!({"ws": {"w": {"active": 9, "tabs": [tab("a", "https://a/", "G")]}}});
        settle(&mut doc);
        let once = doc.clone();
        settle(&mut doc);
        assert_eq!(doc, once);
    }
}
