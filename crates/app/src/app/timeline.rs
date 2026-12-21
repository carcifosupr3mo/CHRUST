//! Macchina del tempo: istantanee di finestre, workspace, schede, gruppi e vista divisa.
//!
//! Si registra solo quando qualcosa cambia: appena lo stato resta fermo per qualche secondo e
//! subito prima di chiudere schede non ancora registrate. Le finestre aggiuntive (altri
//! processi) scrivono il loro stato in `windows\<uid>.json`. Le identita' temporanee non
//! entrano mai: `tabs_json` le esclude.

use super::BrowserApp;
use super::tools::when;
use crate::single_instance::process_alive;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use storage::TimelineRow;
use ui::model::Tool;
use ui::sheet::{Button, Card, Part, Row, Sheet, Tone};
use ui::shell::InfoBar;

/// Lo stato deve restare fermo cosi' a lungo prima di essere registrato.
const STABLE: Duration = Duration::from_secs(10);
/// Modifiche continue: si registra comunque almeno ogni tanto.
const MAX_WAIT: Duration = Duration::from_secs(120);
/// Schede chiuse di fila oltre le quali si propone di annullare.
const MANY_CLOSED: usize = 3;

#[derive(Default)]
pub(crate) struct TimelineState {
    /// Impronta e schede dell'ultima istantanea.
    last: u64,
    last_uids: HashSet<String>,
    last_id: Option<i64>,
    /// Stato cambiato e non ancora registrato: (impronta, da quando ferma, prima modifica).
    changing: Option<(u64, Instant, Instant)>,
    rows: Vec<TimelineRow>,
    /// Istantanea aperta nella pagina.
    open: Option<(i64, Value)>,
    /// Stato precedente all'ultimo ripristino.
    undo: Option<i64>,
    /// Finestre aperte da un ripristino (per annullarlo).
    opened: Vec<std::process::Child>,
    /// Chiusure recenti: quante e da quando.
    closed: Option<(usize, Instant)>,
    /// Questa finestra aggiuntiva, nel file che descrive il suo stato.
    pub(super) window_uid: String,
}

fn tabs_of(entry: &Value) -> &[Value] {
    entry["tabs"].as_array().map_or(&[], Vec::as_slice)
}

/// Tutte le schede del documento: (workspace, scheda), poi quelle delle altre finestre.
fn all_tabs(doc: &Value) -> impl Iterator<Item = &Value> {
    let own = doc["ws"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values().flat_map(|e| tabs_of(e).iter()));
    let others = doc["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|w| tabs_of(&w["tabs"]).iter());
    own.chain(others)
}

fn is_blank(tab: &Value) -> bool {
    tab["url"].as_str() == Some(ui::model::NEWTAB_URL)
}

/// Schede vere (non pagine vuote) e finestre aggiuntive.
fn count(doc: &Value) -> (usize, usize) {
    (
        all_tabs(doc).filter(|t| !is_blank(t)).count(),
        doc["windows"].as_array().map_or(0, Vec::len),
    )
}

fn uids(doc: &Value) -> HashSet<String> {
    all_tabs(doc)
        .filter(|t| !is_blank(t))
        .filter_map(|t| t["uid"].as_str().map(str::to_string))
        .collect()
}

/// Cio' che conta per dire "e' cambiato qualcosa": non titoli, scorrimento o scheda attiva,
/// che cambiano di continuo.
fn fingerprint(doc: &Value) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let tab = |t: &Value, h: &mut std::collections::hash_map::DefaultHasher| {
        for k in ["url", "group", "identity", "custom_title"] {
            t[k].as_str().unwrap_or("").hash(h);
        }
        t["pinned"].as_bool().hash(h);
    };
    for (ws, e) in doc["ws"].as_object().into_iter().flatten() {
        ws.hash(&mut h);
        for t in tabs_of(e).iter().filter(|t| !is_blank(t)) {
            tab(t, &mut h);
        }
        e["split"]["others"].to_string().hash(&mut h);
    }
    for w in doc["windows"].as_array().into_iter().flatten() {
        w["uid"].as_str().hash(&mut h);
        for t in tabs_of(&w["tabs"]).iter().filter(|t| !is_blank(t)) {
            tab(t, &mut h);
        }
    }
    h.finish()
}

fn describe(tabs: usize, windows: usize) -> String {
    let t = if tabs == 1 { "scheda" } else { "schede" };
    match windows {
        0 => format!("{tabs} {t}"),
        1 => format!("{tabs} {t}, 1 altra finestra"),
        n => format!("{tabs} {t}, altre {n} finestre"),
    }
}

impl BrowserApp {
    fn windows_dir(&self) -> PathBuf {
        self.paths.root().join("windows")
    }

    // ---- finestre aggiuntive ------------------------------------------------------------

    /// Finestra aggiuntiva: scrive il proprio stato perche' la principale lo registri.
    pub(super) fn publish_window(&self, closed: bool) {
        let uid = &self.timeline.window_uid;
        if uid.is_empty() || !self.feat.settings.timeline {
            return;
        }
        let tabs = Self::tabs_json(&self.model.tabs, self.model.active);
        let doc = json!({
            "uid": uid, "pid": std::process::id(), "closed": closed,
            "ws": self.model.active_ws, "tabs": tabs,
        });
        let _ = std::fs::create_dir_all(self.windows_dir());
        let _ = common::fsutil::write_atomic(
            &self.windows_dir().join(format!("{uid}.json")),
            doc.to_string().as_bytes(),
        );
    }

    /// Stato delle altre finestre: (aperte, chiuse da poco). I file delle chiuse vengono tolti.
    fn read_windows(&self) -> (Vec<Value>, Vec<Value>) {
        let (mut open, mut closed) = (Vec::new(), Vec::new());
        let Ok(list) = std::fs::read_dir(self.windows_dir()) else {
            return (open, closed);
        };
        for e in list.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".json") || name.starts_with("apri-") {
                continue;
            }
            let Some(w) = std::fs::read(e.path())
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            else {
                continue;
            };
            let pid = w["pid"].as_u64().and_then(|p| u32::try_from(p).ok());
            if w["closed"] == true || !pid.is_some_and(process_alive) {
                let _ = std::fs::remove_file(e.path());
                closed.push(w);
            } else {
                open.push(w);
            }
        }
        open.sort_by(|a, b| a["uid"].as_str().cmp(&b["uid"].as_str()));
        (open, closed)
    }

    /// Questa finestra nasce da un ripristino: `apri-<uid>.json` contiene le sue schede.
    pub fn restore_window(&mut self, uid: &str) {
        if uid.len() != 32 || !uid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return;
        }
        let file = self.windows_dir().join(format!("apri-{uid}.json"));
        let doc = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        let _ = std::fs::remove_file(&file);
        let Some(doc) = doc else { return };
        let before: Vec<_> = self.model.tabs.iter().map(|t| t.id).collect();
        let mut ws = serde_json::Map::new();
        ws.insert(self.model.active_ws.clone(), doc["tabs"].clone());
        self.apply_session(&json!({ "ws": ws }), true, false);
        if self.model.tabs.len() > before.len() {
            for id in before {
                self.close_tab(id);
            }
            self.model.closed.clear();
        }
        // la finestra riprende il nome che aveva: quello provvisorio dell'avvio sparisce
        let mine = format!("{}.json", self.timeline.window_uid);
        let _ = std::fs::remove_file(self.windows_dir().join(mine));
        self.timeline.window_uid = uid.to_string();
        self.publish_window(false);
    }

    fn open_window(&mut self, w: &Value) -> bool {
        let Some(uid) = w["uid"].as_str().filter(|u| u.len() == 32) else {
            return false;
        };
        let file = self.windows_dir().join(format!("apri-{uid}.json"));
        let _ = std::fs::create_dir_all(self.windows_dir());
        if common::fsutil::write_atomic(&file, w.to_string().as_bytes()).is_err() {
            return false;
        }
        let ws = w["ws"].as_str().unwrap_or("");
        let args = self.engine.browser_args_in_use();
        match crate::spawn_restored_window(self.paths.root(), &args, uid, ws) {
            Ok(child) => {
                self.timeline.opened.push(child);
                true
            }
            Err(e) => {
                tracing::warn!("finestra non riaperta: {e}");
                false
            }
        }
    }

    // ---- registrazione ------------------------------------------------------------------

    fn timeline_doc(&self, windows: Vec<Value>) -> Value {
        let mut doc = self.session_doc();
        doc["windows"] = Value::Array(windows);
        // nome e colore: un workspace eliminato si puo' ricreare
        doc["names"] = self
            .model
            .workspaces
            .iter()
            .map(|w| json!({"id": w.id, "name": w.name, "color": w.color, "icon": w.icon}))
            .collect();
        doc
    }

    fn timeline_on(&self) -> bool {
        self.feat.settings.timeline && !crate::is_secondary_window()
    }

    /// Registra `doc` se diverso dall'ultima istantanea. Restituisce true se l'ha fatto.
    fn record(&mut self, doc: &Value, kind: &'static str) -> bool {
        let print = fingerprint(doc);
        let (tabs, windows) = count(doc);
        if print == self.timeline.last && kind == "auto" || tabs + windows == 0 {
            return false;
        }
        self.timeline.last = print;
        self.timeline.last_uids = uids(doc);
        self.timeline.changing = None;
        let body = doc.to_string();
        self.query(
            move |db| db.timeline_add(kind, tabs, windows, &describe(tabs, windows), &body),
            move |app, id| {
                if kind == "auto" {
                    app.timeline.last_id = Some(id);
                } else {
                    app.timeline.undo = Some(id);
                }
                app.timeline_reload();
            },
        );
        true
    }

    /// Ogni pochi secondi (con le metriche): registra lo stato quando si e' fermato.
    pub(super) fn timeline_tick(&mut self) {
        if !self.timeline_on() || self.test.is_some() && !self.timeline.window_uid.is_empty() {
            return;
        }
        let (open, closed) = self.read_windows();
        if !closed.is_empty() {
            // finestra chiusa prima di essere registrata: entra in un'ultima istantanea
            let lost: Vec<Value> = closed
                .into_iter()
                .filter(|w| {
                    tabs_of(&w["tabs"]).iter().any(|t| {
                        !is_blank(t)
                            && t["uid"]
                                .as_str()
                                .is_some_and(|u| !self.timeline.last_uids.contains(u))
                    })
                })
                .collect();
            if !lost.is_empty() {
                let all = open.iter().cloned().chain(lost).collect();
                let doc = self.timeline_doc(all);
                self.record(&doc, "auto");
            }
        }
        let doc = self.timeline_doc(open);
        let print = fingerprint(&doc);
        if print == self.timeline.last {
            self.timeline.changing = None;
            return;
        }
        let now = Instant::now();
        match self.timeline.changing {
            Some((p, still, first)) if p == print => {
                if still.elapsed() >= STABLE || first.elapsed() >= MAX_WAIT {
                    self.record(&doc, "auto");
                }
            }
            Some((_, _, first)) => self.timeline.changing = Some((print, now, first)),
            None => self.timeline.changing = Some((print, now, now)),
        }
    }

    /// Prima di chiudere schede: se quelle aperte non sono gia' al sicuro in un'istantanea,
    /// se ne registra una. Chiudendone venti di fila resta la prima, con tutte.
    pub(super) fn timeline_before_close(&mut self, closing: usize) {
        if closing == 0 || !self.timeline_on() {
            return;
        }
        let doc = self.timeline_doc(self.read_windows().0);
        if !uids(&doc).is_subset(&self.timeline.last_uids) {
            self.record(&doc, "auto");
        }
        let (n, since) = match self.timeline.closed {
            Some((n, t)) if t.elapsed() < Duration::from_secs(20) => (n + closing, t),
            _ => (closing, Instant::now()),
        };
        self.timeline.closed = Some((n, since));
        if n >= MANY_CLOSED {
            self.shell.info_bar(InfoBar::new(
                "time_closed",
                &format!("Hai chiuso {n} schede."),
                &[
                    ("Riaprile tutte", ui::Action::cmd("time_last", "")),
                    (
                        "Macchina del tempo",
                        ui::Action::OpenPage(Tool::Timeline.page()),
                    ),
                ],
            ));
        }
    }

    pub(super) fn timeline_reload(&mut self) {
        self.query(
            |db| db.timeline(),
            |app, rows| {
                app.timeline.rows = rows;
                app.tool_changed(Tool::Timeline);
            },
        );
    }

    // ---- ripristino ---------------------------------------------------------------------

    fn with_snapshot(&mut self, id: i64, then: impl FnOnce(&mut Self, Value) + Send + 'static) {
        self.query(
            move |db| db.timeline_body(id),
            move |app, body| match body.and_then(|b| serde_json::from_str(&b).ok()) {
                Some(doc) => then(app, doc),
                None => app.shell.notice = Some("Istantanea non piu' disponibile".into()),
            },
        );
    }

    /// Lo stato attuale va in un'istantanea "restore": e' cio' che riporta "Annulla".
    fn save_undo(&mut self) {
        let doc = self.timeline_doc(self.read_windows().0);
        self.timeline.undo = None;
        self.record(&doc, "restore");
    }

    fn ensure_workspace(&mut self, doc: &Value, ws: &str) -> bool {
        if self.model.workspaces.iter().any(|w| w.id == ws) {
            return true;
        }
        let Some(def) = doc["names"]
            .as_array()
            .and_then(|l| l.iter().find(|n| n["id"] == ws))
        else {
            return false;
        };
        let color = |i: usize| def["color"][i].as_u64().unwrap_or(0) as u8;
        let w = common::settings::WorkspaceDef {
            id: ws.to_string(),
            name: def["name"].as_str().unwrap_or(ws).to_string(),
            color: [color(0), color(1), color(2)],
            icon: def["icon"].as_str().unwrap_or("briefcase").to_string(),
            prefs: Default::default(),
        };
        if !w.has_safe_id() {
            return false;
        }
        self.model.workspaces.push(w);
        self.save_workspaces();
        true
    }

    /// Toglie le schede del workspace `ws` (senza passare dalle schede riapribili).
    fn clear_workspace(&mut self, ws: &str) {
        let ids: Vec<_> = if ws == self.model.active_ws {
            self.model.split = None;
            std::mem::take(&mut self.model.tabs)
        } else {
            self.model
                .parked
                .remove(ws)
                .map(|p| p.tabs)
                .unwrap_or_default()
        }
        .into_iter()
        .map(|t| t.id)
        .collect();
        for id in ids {
            self.engine.close_tab(id);
            self.wake.forget(id);
            self.shell.previews.remove(&id);
            self.res.pending_hibernate.remove(&id);
        }
        self.keepers.retain(|k| self.engine.has_tab(*k));
    }

    fn restore_workspace(&mut self, doc: &Value, ws: &str) -> bool {
        if !self.ensure_workspace(doc, ws) {
            return false;
        }
        self.clear_workspace(ws);
        let mut one = doc.clone();
        one["ws"] = json!({ ws: doc["ws"][ws].clone() });
        self.apply_session(&one, true, true);
        if self.model.tabs.is_empty() {
            self.model.open(ui::model::NEWTAB_URL, false);
        }
        true
    }

    fn restore_all(&mut self, doc: &Value) {
        let list: Vec<String> = doc["ws"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        // i workspace nati dopo restano, ma vuoti: le loro schede sono nell'istantanea di prima
        let extra: Vec<String> = self
            .model
            .parked
            .keys()
            .filter(|w| !list.contains(w))
            .cloned()
            .collect();
        for ws in extra {
            self.clear_workspace(&ws);
        }
        for ws in &list {
            self.restore_workspace(doc, ws);
        }
        if let Some(active) = doc["active_ws"].as_str() {
            self.switch_workspace(active);
        }
        let open: HashSet<String> = self
            .read_windows()
            .0
            .iter()
            .filter_map(|w| w["uid"].as_str().map(str::to_string))
            .collect();
        for w in doc["windows"].as_array().cloned().unwrap_or_default() {
            if !w["uid"].as_str().is_some_and(|u| open.contains(u)) {
                self.open_window(&w);
            }
        }
    }

    fn restored(&mut self, what: &str) {
        self.session_dirty = true;
        self.timeline.closed = None;
        self.shell.close_info_bar("time_closed");
        self.shell.info_bar(InfoBar::new(
            "time_undo",
            &format!("Ripristino completato: {what}."),
            &[("Annulla il ripristino", ui::Action::cmd("time_undo", ""))],
        ));
        self.tool_changed(Tool::Timeline);
    }

    pub(super) fn timeline_command(&mut self, name: &str, arg: &str) {
        let mut parts = arg.splitn(3, '\t');
        let id: i64 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        let (a, b) = (
            parts.next().unwrap_or("").to_string(),
            parts.next().unwrap_or("").to_string(),
        );
        match name {
            "time_enabled" => {
                self.feat.settings.timeline = arg == "true";
                self.feat.save();
                self.tool_changed(Tool::Timeline);
            }
            "time_open" => self.with_snapshot(id, move |app, doc| {
                app.load_tab_images(&doc);
                app.timeline.open = Some((id, doc));
                app.tool_changed(Tool::Timeline);
            }),
            "time_close" => {
                self.timeline.open = None;
                self.shell.sheet_images.clear();
                self.tool_changed(Tool::Timeline);
            }
            "time_all" => self.with_snapshot(id, |app, doc| {
                app.save_undo();
                app.restore_all(&doc);
                let (t, w) = count(&doc);
                app.restored(&describe(t, w));
            }),
            "time_last" => {
                if let Some(id) = self.timeline.last_id {
                    self.timeline_command("time_all", &id.to_string());
                }
            }
            // l'istantanea automatica piu' recente con piu' schede di adesso
            "time_last_saved" => {
                let now = count(&self.timeline_doc(self.read_windows().0));
                self.query(
                    |db| db.timeline(),
                    move |app, rows| {
                        let better = rows.iter().find(|r| {
                            r.kind == "auto" && r.tabs + r.windows > (now.0 + now.1) as i64
                        });
                        match better {
                            Some(r) => app.timeline_command("time_all", &r.id.to_string()),
                            None => {
                                app.shell.notice =
                                    Some("Non c'e' un momento con piu' schede di adesso".into());
                            }
                        }
                    },
                );
            }
            "time_ws" => self.with_snapshot(id, move |app, doc| {
                app.save_undo();
                if app.restore_workspace(&doc, &a) {
                    app.switch_workspace(&a);
                    app.restored("un workspace");
                }
            }),
            "time_tab" => self.with_snapshot(id, move |app, doc| {
                let i: usize = b.parse().unwrap_or(usize::MAX);
                let Some(tab) = tabs_of(&doc["ws"][&a]).get(i).cloned() else {
                    return;
                };
                app.open_saved_tab(&tab);
            }),
            "time_window" => self.with_snapshot(id, move |app, doc| {
                let w = doc["windows"]
                    .as_array()
                    .and_then(|l| l.iter().find(|w| w["uid"] == a.as_str()))
                    .cloned();
                if w.is_some_and(|w| app.open_window(&w)) {
                    app.shell.notice = Some("Finestra riaperta".into());
                }
            }),
            "time_undo" => {
                let Some(id) = self.timeline.undo.take() else {
                    self.shell.notice = Some("Non c'e' nulla da annullare".into());
                    return;
                };
                for mut c in std::mem::take(&mut self.timeline.opened) {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                self.with_snapshot(id, |app, doc| {
                    app.restore_all(&doc);
                    app.shell.close_info_bar("time_undo");
                    app.shell.notice = Some("Ripristino annullato".into());
                    app.session_dirty = true;
                });
            }
            "time_clear" => {
                self.lib.storage.exec(|db| {
                    let _ = db.timeline_clear();
                });
                self.timeline.open = None;
                self.timeline.undo = None;
                self.timeline.last_id = None;
                self.timeline.last = 0;
                self.timeline.last_uids.clear();
                self.timeline_reload();
            }
            _ => {}
        }
    }

    /// Una sola scheda del passato, aggiunta a quelle aperte.
    fn open_saved_tab(&mut self, tab: &Value) {
        let mut ws = serde_json::Map::new();
        ws.insert(
            self.model.active_ws.clone(),
            json!({"active": 0, "tabs": [tab]}),
        );
        let split = self.model.split.take();
        let known: HashSet<_> = self.model.tabs.iter().map(|t| t.id).collect();
        self.apply_session(&json!({ "ws": ws }), true, false);
        self.model.split = split;
        // la stessa scheda puo' essere ancora aperta: due non possono avere la stessa immagine
        let new = self
            .model
            .tabs
            .iter()
            .find(|t| !known.contains(&t.id))
            .map(|t| t.id);
        if let Some(id) = new {
            if let Some(t) = self.model.tab_mut(id) {
                t.uid = common::new_uid();
            }
            self.model.activate(id);
            self.session_dirty = true;
        }
    }

    /// Immagini (se ci sono ancora) delle prime schede dell'istantanea aperta.
    fn load_tab_images(&mut self, doc: &Value) {
        self.shell.sheet_images.clear();
        let tabs: Vec<(String, String)> = all_tabs(doc)
            .filter_map(|t| Some((t["uid"].as_str()?.into(), t["url"].as_str()?.into())))
            .take(40)
            .collect();
        for (uid, url) in tabs {
            if self.shell.sheet_images.len() >= 12 {
                break;
            }
            if let Some((_, jpeg)) = self.snapshots.load(&uid, &url)
                && let Some(tex) = self.decode_image(&uid, &jpeg)
            {
                self.shell.sheet_images.insert(uid, tex);
            }
        }
    }

    // ---- selftest -----------------------------------------------------------------------

    pub(crate) fn timeline_windows_open(&mut self) -> usize {
        self.read_windows().0.len()
    }

    pub(crate) fn timeline_window_urls(&self) -> Vec<String> {
        self.read_windows()
            .0
            .iter()
            .flat_map(|w| tabs_of(&w["tabs"]))
            .filter_map(|t| t["url"].as_str().map(str::to_string))
            .collect()
    }

    pub(crate) fn timeline_last_id(&self) -> Option<i64> {
        self.timeline.last_id
    }

    pub(crate) fn timeline_rows(&self) -> usize {
        self.timeline.rows.len()
    }

    /// Come un riavvio: resta solo cio' che e' nel database.
    pub(crate) fn debug_forget_timeline(&mut self) {
        self.timeline = TimelineState::default();
    }

    // ---- pagina -------------------------------------------------------------------------

    pub(super) fn timeline_sheet(&mut self) -> Sheet {
        let mut sheet = Sheet {
            intro: "Chrust ricorda com'erano finestre, workspace, schede e gruppi. Scegli un momento e riportalo indietro: tutto, un workspace o una sola scheda. Ogni ripristino si puo' annullare.".into(),
            cards: Vec::new(),
        };
        if self.timeline.undo.is_some() {
            sheet
                .cards
                .push(Card::new("Ultimo ripristino", "").buttons(vec![
                    Button::cmd("Annulla il ripristino", "time_undo", "").primary(),
                ]));
        }
        if let Some((id, doc)) = &self.timeline.open {
            sheet.cards.push(self.snapshot_card(*id, doc));
        }
        let mut list = Card::new("Linea del tempo", "");
        if self.timeline.rows.is_empty() {
            list = list.with(Part::Note(
                "Ancora nessuna istantanea: la prima arriva dopo qualche secondo d'uso.".into(),
            ));
        }
        let mut day = String::new();
        for (i, r) in self.timeline.rows.iter().enumerate() {
            let stamp = when(r.at);
            let (d, hour) = stamp.split_once(' ').unwrap_or((&stamp, ""));
            if d != day {
                day = d.to_string();
                list = list.with(Part::Note(day.clone()));
            }
            // differenza rispetto al momento precedente
            let change = self.timeline.rows.get(i + 1).map_or(0, |p| r.tabs - p.tabs);
            let hint = match (r.kind.as_str(), change) {
                ("restore", _) => "prima di un ripristino".to_string(),
                (_, 0) => String::new(),
                (_, n) if n > 0 => format!("+{n}"),
                (_, n) => format!("{n}"),
            };
            let id = r.id.to_string();
            list = list.row(
                Row::new(format!("{hour}   {}", r.summary), hint)
                    .open(ui::Action::cmd("time_open", id.clone()))
                    .button(Button::cmd("Vedi", "time_open", id.clone()))
                    .button(Button::cmd("Ripristina", "time_all", id).primary()),
            );
        }
        sheet.cards.push(list);
        sheet.cards.push(
            Card::new("Opzioni", "")
                .toggle(
                    "time_enabled",
                    "Registra le istantanee",
                    "Restano su questo PC, nello stesso database della cronologia. Le schede temporanee non vengono mai registrate",
                    self.feat.settings.timeline,
                )
                .buttons(vec![
                    Button::cmd("Cancella tutte le istantanee", "time_clear", "")
                        .confirm("Cancellare la linea del tempo?"),
                ]),
        );
        sheet
    }

    fn snapshot_card(&self, id: i64, doc: &Value) -> Card {
        let at = self
            .timeline
            .rows
            .iter()
            .find(|r| r.id == id)
            .map_or(String::new(), |r| when(r.at));
        let (tabs, windows) = count(doc);
        let mut card =
            Card::new(&format!("Com'era: {at}"), &describe(tabs, windows)).buttons(vec![
                Button::cmd("Ripristina tutto", "time_all", id.to_string()).primary(),
                Button::cmd("Chiudi", "time_close", ""),
            ]);
        let label = |t: &Value| {
            let s = |k: &str| t[k].as_str().unwrap_or("").to_string();
            let title = [s("custom_title"), s("title"), s("url")]
                .into_iter()
                .find(|x| !x.is_empty())
                .unwrap_or_default();
            (title, s("url"), s("uid"))
        };
        for (ws, entry) in doc["ws"].as_object().into_iter().flatten() {
            let name = doc["names"]
                .as_array()
                .and_then(|l| l.iter().find(|n| n["id"] == ws.as_str()))
                .and_then(|n| n["name"].as_str())
                .unwrap_or(ws);
            card = card.with(Part::Separator).row(
                Row::new(format!("Workspace {name}"), "")
                    .badge(Tone::Dim, &tabs_of(entry).len().to_string())
                    .button(Button::cmd(
                        "Ripristina workspace",
                        "time_ws",
                        format!("{id}\t{ws}"),
                    )),
            );
            for (i, t) in tabs_of(entry)
                .iter()
                .enumerate()
                .filter(|(_, t)| !is_blank(t))
            {
                let (title, url, uid) = label(t);
                let mut row = Row::new(title, url).button(Button::cmd(
                    "Riapri scheda",
                    "time_tab",
                    format!("{id}\t{ws}\t{i}"),
                ));
                row.image = Some(uid);
                card = card.row(row);
            }
        }
        for w in doc["windows"].as_array().into_iter().flatten() {
            let list = tabs_of(&w["tabs"]);
            let titles: Vec<String> = list.iter().map(|t| label(t).0).collect();
            let uid = w["uid"].as_str().unwrap_or("");
            card = card.with(Part::Separator).row(
                Row::new("Altra finestra", titles.join(" · "))
                    .badge(Tone::Dim, &list.len().to_string())
                    .button(Button::cmd(
                        "Riapri finestra",
                        "time_window",
                        format!("{id}\t{uid}"),
                    )),
            );
        }
        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(urls: &[&str]) -> Value {
        let tabs: Vec<Value> = urls
            .iter()
            .map(|u| json!({"url": u, "uid": u, "title": "t", "group": "", "pinned": false}))
            .collect();
        json!({"ws": {"a": {"active": 0, "tabs": tabs}}, "windows": []})
    }

    #[test]
    fn only_real_changes_make_a_new_snapshot() {
        let a = doc(&["https://a.example/", "https://b.example/"]);
        let mut b = a.clone();
        b["ws"]["a"]["active"] = json!(1);
        b["ws"]["a"]["tabs"][0]["title"] = json!("(3) nuovo titolo");
        b["ws"]["a"]["tabs"][0]["scroll_y"] = json!(900);
        assert_eq!(fingerprint(&a), fingerprint(&b));
        // una pagina vuota in piu' non e' un cambiamento
        let c = doc(&[
            "https://a.example/",
            "https://b.example/",
            "chrust://newtab",
        ]);
        assert_eq!(fingerprint(&a), fingerprint(&c));
        assert_eq!(count(&c), (2, 0));
        for (k, v) in [
            ("group", json!("Lavoro")),
            ("pinned", json!(true)),
            ("url", json!("https://c.example/")),
        ] {
            let mut d = a.clone();
            d["ws"]["a"]["tabs"][1][k] = v;
            assert_ne!(fingerprint(&a), fingerprint(&d), "{k}");
        }
        let mut w = a.clone();
        w["windows"] =
            json!([{"uid": "w1", "tabs": {"tabs": [{"url": "https://w.example/", "uid": "w"}]}}]);
        assert_ne!(fingerprint(&a), fingerprint(&w));
        assert_eq!(count(&w), (3, 1));
        assert!(uids(&a).is_subset(&uids(&w)));
    }

    #[test]
    fn summaries_read_naturally() {
        assert_eq!(describe(1, 0), "1 scheda");
        assert_eq!(describe(20, 1), "20 schede, 1 altra finestra");
        assert_eq!(describe(5, 2), "5 schede, altre 2 finestre");
    }
}
