//! Progetti: tutto il materiale di un lavoro in un posto solo.
//!
//! Le schede di un progetto aperto sono quelle del gruppo con il suo nome: si aggiungono e si
//! tolgono come in ogni gruppo. Chiuderlo salva le schede nel database e ne libera la memoria.

use super::BrowserApp;
use super::tools::when;
use crate::features::host_of;
use crate::mdexport;
use engine::TabId;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use storage::{ArchiveDoc, ProjectItem, ProjectNote, ProjectRow, now_ms};
use ui::Action;
use ui::model::{NEWTAB_URL, READER_URL, TabModel, Tool};
use ui::reader::Doc;
use ui::sheet::{Button, Card, Field, Part, Row, Sheet, Tone};

/// Le modifiche a una nota si salvano quando si smette di scrivere.
const PAUSE: Duration = Duration::from_millis(700);
const FOUND: usize = 12;

#[derive(Default)]
pub(crate) struct Projects {
    pub(crate) list: Vec<ProjectRow>,
    /// Progetto mostrato nella pagina.
    pub(crate) shown: String,
    pub(crate) notes: Vec<ProjectNote>,
    pub(crate) items: Vec<ProjectItem>,
    /// Nota aperta nell'editor.
    note: String,
    /// Nota modificata e non ancora salvata, con l'ora dell'ultimo tasto.
    unsaved: Option<(String, Instant)>,
    /// Materiale trovato da aggiungere.
    found: Vec<ProjectItem>,
    find: String,
    pub(crate) error: String,
}

/// Schede di un progetto lette dal suo JSON.
fn saved_tabs(p: &ProjectRow) -> Vec<Value> {
    serde_json::from_str::<Value>(&p.tabs)
        .ok()
        .and_then(|v| v["tabs"].as_array().cloned())
        .unwrap_or_default()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Testo Markdown di una nota nei tipi di paragrafo della modalita' lettura.
fn preview(text: &str) -> (String, String) {
    let (mut out, mut kinds): (Vec<String>, String) = Default::default();
    let mut code: Option<Vec<&str>> = None;
    let mut plain: Vec<&str> = Vec::new();
    let mut push = |out: &mut Vec<String>, k: char, t: String| {
        if !t.trim().is_empty() {
            out.push(t);
            kinds.push(k);
        }
    };
    for l in text.lines().chain([""]) {
        if l.trim_start().starts_with("```") {
            match code.take() {
                Some(c) => push(&mut out, 'c', c.join("\n").replace("\n\n", "\n \n")),
                None => {
                    push(&mut out, 'p', std::mem::take(&mut plain).join("\n"));
                    code = Some(Vec::new());
                }
            }
            continue;
        }
        if let Some(c) = &mut code {
            c.push(l);
            continue;
        }
        let t = l.trim();
        let head = [("### ", '3'), ("## ", '2'), ("# ", '1'), ("> ", 'q')]
            .iter()
            .find_map(|(m, k)| t.strip_prefix(m).map(|r| (*k, r.to_string())))
            .or_else(|| {
                let r = t.strip_prefix("- ").or(t.strip_prefix("* "))?;
                Some(('l', format!("• {r}")))
            });
        if t.is_empty() || head.is_some() {
            push(&mut out, 'p', std::mem::take(&mut plain).join("\n"));
        }
        match head {
            Some((k, t)) => push(&mut out, k, t),
            None if !t.is_empty() => plain.push(t),
            None => {}
        }
    }
    if let Some(c) = code {
        let c = c.join("\n");
        push(&mut out, 'c', c.trim_end().replace("\n\n", "\n \n"));
    }
    (out.join("\n\n"), kinds)
}

impl Projects {
    pub(super) fn id_named(&self, name: &str) -> Option<String> {
        let p = self.list.iter().find(|p| p.name == name)?;
        Some(p.id.clone())
    }
}

/// Cio' che sparisce con un progetto, una nota o un elemento: anche dalle copie di sicurezza.
const PROJECT_TABLES: &[&str] = &["projects", "project_notes", "project_items"];

impl BrowserApp {
    pub(crate) fn load_projects(&mut self) {
        self.query(
            |db| db.projects(),
            |app, list| {
                app.projects.list = list;
                app.projects_changed();
            },
        );
    }

    fn projects_changed(&mut self) {
        self.shell.palette.projects = self
            .projects
            .list
            .iter()
            .map(|p| (p.id.clone(), p.name.clone(), self.project_open(&p.name)))
            .collect();
        self.tool_changed(Tool::Projects);
    }

    fn project(&self, id: &str) -> Option<&ProjectRow> {
        self.projects.list.iter().find(|p| p.id == id)
    }

    /// Aperto = c'e' almeno una scheda nel suo gruppo.
    pub(crate) fn project_open(&self, name: &str) -> bool {
        self.model.all_tabs().any(|t| t.group == name)
    }

    /// Progetto a cui appartiene una scheda.
    fn project_of(&self, tab: TabId) -> Option<String> {
        if !self.feat.settings.projects {
            return None;
        }
        let group = &self.model.all_tabs().find(|t| t.id == tab)?.group;
        let p = self.projects.list.iter().find(|p| p.name == *group)?;
        Some(p.id.clone())
    }

    pub(super) fn projects_command(&mut self, name: &str, arg: &str) {
        self.projects.error.clear();
        self.note_flush();
        let shown = self.projects.shown.clone();
        match name {
            "project_enabled" => {
                self.feat.settings.projects = arg == "true";
                self.feat.save();
                self.refresh_settings_view();
            }
            "project_create" => self.project_create(arg),
            "project_show" => self.project_show(arg),
            "project_list" => {
                self.projects.shown.clear();
                self.projects.note.clear();
                self.projects.found.clear();
            }
            "project_open" => self.project_start(arg),
            "project_close" => self.project_stop(arg, false),
            "project_close_all" => self.project_stop(arg, true),
            "project_rename" => self.project_rename(arg),
            "project_delete" => self.project_delete(arg),
            "project_note_new" => {
                let n = ProjectNote {
                    id: common::new_uid(),
                    title: format!("Nota {}", self.projects.notes.len() + 1),
                    text: String::new(),
                    at: now_ms(),
                };
                self.projects.note.clone_from(&n.id);
                self.note_save(n);
            }
            "project_note_edit" => self.projects.note = arg.to_string(),
            "project_note_title" => {
                let id = self.projects.note.clone();
                let v: Value = serde_json::from_str(arg).unwrap_or_default();
                let title = v[format!("note_title:{id}")].as_str().unwrap_or("").trim();
                if let Some(mut n) = self.projects.notes.iter().find(|n| n.id == id).cloned()
                    && !title.is_empty()
                {
                    n.title = title.chars().take(120).collect();
                    self.note_save(n);
                }
            }
            "project_note_preview" => self.note_preview(),
            "project_note_delete" => {
                let id = arg.to_string();
                self.projects.notes.retain(|n| n.id != id);
                self.projects.note.clear();
                self.query(move |db| db.project_note_delete(&id), |_, ()| {});
                self.erased(PROJECT_TABLES);
            }
            "project_add_page" => {
                let page = self.last_web_tab();
                match page.and_then(|t| self.model.tab(t)) {
                    Some(t) => {
                        let (url, title) = (super::strip_userinfo(&t.url), t.display_title());
                        self.project_add(&shown, "segnalibro", &url, &title);
                    }
                    None => self.projects.error = "Apri prima una pagina web".into(),
                }
            }
            "project_find" => {
                self.projects.find = arg.to_string();
                self.project_search(arg);
                return;
            }
            "project_add" | "project_remove" => {
                let p: Vec<&str> = arg.splitn(3, '\t').collect();
                let [kind, target, title] = p[..] else { return };
                if name == "project_add" {
                    self.project_add(&shown, kind, target, title);
                    self.projects
                        .found
                        .retain(|f| f.kind != kind || f.target != target);
                } else {
                    let (kind, target) = (kind.to_string(), target.to_string());
                    self.projects
                        .items
                        .retain(|i| i.kind != kind || i.target != target);
                    self.query(
                        move |db| db.project_item_remove(&shown, &kind, &target),
                        |_, ()| {},
                    );
                    self.erased(PROJECT_TABLES);
                }
            }
            "project_item" => self.project_item_open(arg),
            "project_export" => {
                let owner = self.hwnd.unwrap_or_default();
                let title = "Cartella in cui esportare (per esempio il tuo archivio di Obsidian)";
                if let Some(dir) = crate::dialogs::pick_folder(owner, title) {
                    self.project_export(arg, dir);
                }
            }
            "project_export_again" => {
                let dir = self.project(arg).map(|p| PathBuf::from(&p.folder));
                if let Some(dir) = dir.filter(|d| !d.as_os_str().is_empty()) {
                    self.project_export(arg, dir);
                }
            }
            _ => {}
        }
        self.projects_changed();
    }

    // ---- creazione, apertura, chiusura -------------------------------------------------------

    /// `arg`: modulo con `project_name` e `project_tabs` (`all`, `one`, `none`).
    fn project_create(&mut self, arg: &str) {
        let v: Value = serde_json::from_str(arg).unwrap_or_default();
        let name: String = v["project_name"]
            .as_str()
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(60)
            .collect();
        if name.is_empty() {
            self.projects.error = "Scrivi il nome del progetto".into();
            return;
        }
        let same = |n: &str| n.to_lowercase() == name.to_lowercase();
        if self.projects.list.iter().any(|p| same(&p.name)) {
            self.projects.error = "C'e' gia' un progetto con questo nome".into();
            return;
        }
        let take: Vec<TabId> = match v["project_tabs"].as_str() {
            Some("all") => self
                .model
                .tabs
                .iter()
                .filter(|t| !t.is_native() && !t.is_temporary())
                .map(|t| t.id)
                .collect(),
            Some("one") => self.last_web_tab().into_iter().collect(),
            _ => Vec::new(),
        };
        for t in take {
            self.model.set_group(t, &name);
        }
        self.session_dirty = true;
        let mut p = ProjectRow {
            id: common::new_uid(),
            name,
            at: now_ms(),
            ..Default::default()
        };
        p.tabs = self.project_tabs(&p.name).unwrap_or_default();
        let id = p.id.clone();
        self.project_save(p);
        self.project_show(&id);
    }

    fn project_save(&mut self, p: ProjectRow) {
        match self.projects.list.iter_mut().find(|x| x.id == p.id) {
            Some(x) => *x = p.clone(),
            None => {
                self.projects.list.push(p.clone());
                self.projects.list.sort_by_key(|p| p.name.to_lowercase());
            }
        }
        self.query(
            move |db| Ok(db.project_save(&p).map_err(|e| e.to_string())),
            |app, r| {
                if let Err(e) = r {
                    app.projects.error = format!("Progetto non salvato: {e}");
                    app.load_projects();
                }
            },
        );
    }

    fn project_show(&mut self, id: &str) {
        self.projects.shown = id.to_string();
        self.projects.note.clear();
        self.projects.found.clear();
        self.projects.find.clear();
        self.projects.notes.clear();
        self.projects.items.clear();
        self.project_reload();
    }

    pub(super) fn project_reload(&mut self) {
        let id = self.projects.shown.clone();
        if id.is_empty() {
            return;
        }
        let ask = id.clone();
        self.query(
            move |db| Ok((db.project_notes(&ask)?, db.project_items(&ask)?)),
            move |app, (notes, items)| {
                if app.projects.shown == id && app.projects.unsaved.is_none() {
                    app.projects.notes = notes;
                    app.projects.items = items;
                    app.tool_changed(Tool::Projects);
                }
            },
        );
    }

    /// Schede aperte del progetto, con il workspace in cui stanno; `None` se non ce ne sono.
    fn project_tabs(&self, name: &str) -> Option<String> {
        let here = |list: &[TabModel]| -> Vec<TabModel> {
            list.iter()
                .filter(|t| t.group == name && !t.is_temporary() && t.url != NEWTAB_URL)
                .cloned()
                .collect()
        };
        let found = std::iter::once((&self.model.active_ws, &self.model.tabs, self.model.active))
            .chain(
                self.model
                    .parked
                    .iter()
                    .map(|(w, p)| (w, &p.tabs, p.active)),
            )
            .map(|(ws, tabs, active)| (ws, here(tabs), active))
            .find(|(_, tabs, _)| !tabs.is_empty());
        let (ws, tabs, active) = found?;
        // chiudendo dalla pagina dei progetti la scheda attiva e' quella: vale l'ultima usata
        let active = tabs
            .iter()
            .max_by_key(|t| (t.id == active, t.last_used_ms))
            .map_or(active, |t| t.id);
        let mut v = Self::tabs_json(&tabs, active);
        v["ws"] = json!(ws);
        Some(v.to_string())
    }

    /// Le schede dei progetti aperti seguono la sessione: anche dopo un'interruzione ci sono.
    /// Un progetto rimasto senza schede conserva le ultime che aveva.
    pub(super) fn projects_sync(&mut self) {
        if !self.feat.settings.projects || crate::is_secondary_window() {
            return;
        }
        let changed: Vec<ProjectRow> = self
            .projects
            .list
            .iter()
            .filter_map(|p| {
                let tabs = self.project_tabs(&p.name).filter(|t| *t != p.tabs)?;
                Some(ProjectRow {
                    tabs,
                    at: now_ms(),
                    ..p.clone()
                })
            })
            .collect();
        for p in changed {
            self.project_save(p);
        }
    }

    fn project_start(&mut self, id: &str) {
        let Some(p) = self.project(id).cloned() else {
            return;
        };
        // gia' aperto: si va alle sue schede
        let open = self
            .model
            .all_tabs()
            .find(|t| t.group == p.name)
            .map(|t| t.id);
        if let Some(tab) = open {
            let ws = self
                .model
                .parked
                .iter()
                .find(|(_, w)| w.tabs.iter().any(|t| t.id == tab))
                .map(|(w, _)| w.clone());
            if let Some(ws) = ws {
                self.switch_workspace(&ws);
            }
            self.model.activate(tab);
            return;
        }
        let v: Value = serde_json::from_str(&p.tabs).unwrap_or_default();
        // il workspace di prima: le schede ritrovano i loro accessi
        if let Some(ws) = v["ws"].as_str()
            && ws != self.model.active_ws
            && self.model.workspaces.iter().any(|w| w.id == ws)
        {
            self.switch_workspace(ws);
        }
        let mut tabs = saved_tabs(&p);
        for t in &mut tabs {
            t["group"] = json!(p.name);
        }
        if tabs.is_empty() {
            let new = self.open_url(NEWTAB_URL, false);
            self.model.set_group(new, &p.name);
        } else {
            let blank = self.lone_blank_tab();
            let mut ws = serde_json::Map::new();
            ws.insert(
                self.model.active_ws.clone(),
                json!({"active": v["active"], "tabs": tabs}),
            );
            let split = self.model.split.take();
            self.apply_session(&json!({ "ws": ws }), true, false);
            self.model.split = split;
            let active = self.model.active;
            self.model.activate(active);
            if let Some(b) = blank {
                self.close_tab(b);
            }
        }
        self.session_dirty = true;
        self.shell.notice = Some(format!("Progetto \"{}\" aperto", p.name));
    }

    /// Una scheda nuova e vuota, unica del workspace: il progetto prende il suo posto.
    fn lone_blank_tab(&self) -> Option<TabId> {
        match &self.model.tabs[..] {
            [t] if t.url == NEWTAB_URL && t.group.is_empty() => Some(t.id),
            _ => None,
        }
    }

    /// Salva le schede e le chiude, liberando la memoria.
    fn project_stop(&mut self, id: &str, sure: bool) {
        let Some(mut p) = self.project(id).cloned() else {
            return;
        };
        let tabs: Vec<TabModel> = self
            .model
            .all_tabs()
            .filter(|t| t.group == p.name)
            .cloned()
            .collect();
        if tabs.is_empty() {
            return;
        }
        let writing = tabs.iter().filter(|t| t.dirty).count();
        if writing > 0 && !sure {
            self.shell.info_bar(ui::shell::InfoBar::new(
                "project_dirty",
                &format!(
                    "In {} del progetto c'e' del testo non inviato, che andrebbe perso.",
                    plural(writing, "scheda", "schede")
                ),
                &[("Chiudi lo stesso", Action::cmd("project_close_all", id))],
            ));
            return;
        }
        if let Some(now) = self.project_tabs(&p.name) {
            p.tabs = now;
            p.at = now_ms();
        }
        let name = p.name.clone();
        self.project_save(p);
        // la macchina del tempo ha comunque l'istantanea; l'avviso "hai chiuso molte schede" no
        self.timeline_before_close(tabs.len());
        self.shell.close_info_bar("time_closed");
        for t in &tabs {
            if self.model.tab(t.id).is_some() {
                self.close_quietly(t.id);
            } else {
                for w in self.model.parked.values_mut() {
                    w.tabs.retain(|x| x.id != t.id);
                }
                self.engine.close_tab(t.id);
            }
        }
        self.session_dirty = true;
        self.shell.notice = Some(format!(
            "Progetto \"{name}\" chiuso: {} al sicuro",
            plural(tabs.len(), "scheda", "schede")
        ));
    }

    /// `arg`: modulo con `project_rename:<id>` e `arg` = id.
    fn project_rename(&mut self, arg: &str) {
        let v: Value = serde_json::from_str(arg).unwrap_or_default();
        let id = v["arg"].as_str().unwrap_or("").to_string();
        let name: String = v[format!("project_rename:{id}")]
            .as_str()
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(60)
            .collect();
        let Some(mut p) = self.project(&id).cloned() else {
            return;
        };
        let taken = self
            .projects
            .list
            .iter()
            .any(|o| o.id != id && o.name.to_lowercase() == name.to_lowercase());
        if name.is_empty() || taken {
            self.projects.error = "Nome vuoto o gia' usato".into();
            return;
        }
        self.model.rename_group(&p.name, &name);
        for w in self.model.parked.values_mut() {
            for t in w.tabs.iter_mut().filter(|t| t.group == p.name) {
                t.group.clone_from(&name);
            }
        }
        p.name = name;
        self.session_dirty = true;
        self.project_save(p);
    }

    /// Le schede aperte restano: si elimina il progetto, non il lavoro in corso.
    fn project_delete(&mut self, id: &str) {
        self.projects.list.retain(|p| p.id != id);
        self.projects.shown.clear();
        self.projects.note.clear();
        let id = id.to_string();
        self.query(move |db| db.project_delete(&id), |_, ()| {});
        self.erased(PROJECT_TABLES);
    }

    // ---- materiale ---------------------------------------------------------------------------

    fn project_add(&mut self, project: &str, kind: &str, target: &str, title: &str) {
        let (p, k, t, n) = (
            project.to_string(),
            kind.to_string(),
            target.to_string(),
            title.chars().take(300).collect::<String>(),
        );
        self.query(
            move |db| Ok(db.project_item_add(&p, &k, &t, &n).is_ok()),
            |app, _| app.project_reload(),
        );
    }

    /// Un download o una pagina archiviata partiti da una scheda del progetto ne fanno parte.
    pub(super) fn project_collect(&mut self, tab: TabId, kind: &str, target: &str, title: &str) {
        if let Some(p) = self.project_of(tab) {
            self.project_add(&p, kind, target, title);
        }
    }

    fn project_search(&mut self, q: &str) {
        let q = q.trim().to_lowercase();
        self.projects.found.clear();
        if q.chars().count() < 2 {
            self.tool_changed(Tool::Projects);
            return;
        }
        let item = |kind: &str, target: &str, title: &str| ProjectItem {
            kind: kind.into(),
            target: target.into(),
            title: title.into(),
            at: 0,
        };
        let has = |a: &str, b: &str| a.to_lowercase().contains(&q) || b.to_lowercase().contains(&q);
        let data = &self.shell.data;
        let mut found: Vec<ProjectItem> = data
            .bookmarks
            .iter()
            .filter_map(|b| Some((b.url.as_deref()?, b)))
            .filter(|(u, b)| has(u, &b.title))
            .map(|(u, b)| item("segnalibro", u, &b.title))
            .take(FOUND)
            .collect();
        found.extend(
            data.downloads
                .iter()
                .filter(|d| !d.path.is_empty() && has(&d.path, ""))
                .map(|d| item("download", &d.path, file_label(&d.path)))
                .take(FOUND),
        );
        self.projects.found = found;
        let asked = q.clone();
        self.query(
            move |db| db.archive_find(&q, FOUND),
            move |app, rows| {
                if app.projects.find.trim().to_lowercase() == asked {
                    app.projects.found.extend(rows.iter().map(|r| ProjectItem {
                        kind: "archivio".into(),
                        target: r.uid.clone(),
                        title: r.title.clone(),
                        at: r.at,
                    }));
                }
                app.tool_changed(Tool::Projects);
            },
        );
    }

    fn project_item_open(&mut self, arg: &str) {
        let Some((kind, target)) = arg.split_once('\t') else {
            return;
        };
        match kind {
            "segnalibro" if crate::webapps::is_web(target) => {
                let group = self
                    .project(&self.projects.shown)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                let id = self.open_url(target, false);
                self.model.set_group(id, &group);
            }
            "download" => self.apply(Action::DownloadReveal(target.to_string())),
            "archivio" => self.archive_command("archive_read", target),
            _ => {}
        }
    }

    // ---- note --------------------------------------------------------------------------------

    /// Testo della nota aperta, a ogni tasto.
    pub(super) fn note_typed(&mut self, text: &str) {
        let id = self.projects.note.clone();
        if let Some(n) = self.projects.notes.iter_mut().find(|n| n.id == id)
            && n.text != text
        {
            n.text = text.to_string();
            self.projects.unsaved = Some((id, Instant::now()));
            self.ctx.request_repaint_after(PAUSE);
        }
    }

    pub(super) fn projects_tick(&mut self) {
        match &self.projects.unsaved {
            Some((_, at)) if at.elapsed() >= PAUSE => self.note_flush(),
            Some((_, at)) => self
                .ctx
                .request_repaint_after(PAUSE.saturating_sub(at.elapsed())),
            None => {}
        }
    }

    /// Salva adesso la nota modificata.
    pub(super) fn note_flush(&mut self) {
        let Some((id, _)) = self.projects.unsaved.take() else {
            return;
        };
        if let Some(mut n) = self.projects.notes.iter().find(|n| n.id == id).cloned() {
            n.at = now_ms();
            self.note_save(n);
        }
    }

    fn note_save(&mut self, n: ProjectNote) {
        let project = self.projects.shown.clone();
        match self.projects.notes.iter_mut().find(|x| x.id == n.id) {
            Some(x) => *x = n.clone(),
            None => self.projects.notes.push(n.clone()),
        }
        self.query(
            move |db| {
                Ok(db
                    .project_note_save(&project, &n)
                    .map_err(|e| e.to_string()))
            },
            |app, r| {
                if let Err(e) = r {
                    app.projects.error = format!("Nota non salvata: {e}");
                    app.tool_changed(Tool::Projects);
                }
            },
        );
    }

    fn note_preview(&mut self) {
        let id = self.projects.note.clone();
        let Some(n) = self.projects.notes.iter().find(|n| n.id == id) else {
            return;
        };
        let title = n.title.clone();
        let (text, kinds) = preview(&n.text);
        let uid = format!("nota{id}");
        let doc = Doc {
            uid: uid.clone(),
            title: n.title.clone(),
            host: "nota del progetto".into(),
            text,
            kinds,
            ..Default::default()
        };
        self.shell.readers.insert(uid.clone(), doc);
        let tab = self.open_url(&format!("{READER_URL}{uid}"), false);
        if let Some(t) = self.model.tab_mut(tab) {
            t.title = title;
        }
    }

    // ---- esportazione ------------------------------------------------------------------------

    pub(crate) fn project_export(&mut self, id: &str, dir: PathBuf) {
        self.projects_sync();
        let Some(mut p) = self.project(id).cloned() else {
            return;
        };
        p.folder = dir.display().to_string();
        self.project_save(p.clone());
        let ask = p.id.clone();
        self.query(
            move |db| {
                let items = db.project_items(&ask)?;
                let pages: Vec<ArchiveDoc> = items
                    .iter()
                    .filter(|i| i.kind == "archivio")
                    .filter_map(|i| db.archive_get(&i.target).ok().flatten())
                    .collect();
                Ok((db.project_notes(&ask)?, items, pages))
            },
            move |app, (notes, items, pages)| {
                app.later(
                    "esportazione",
                    move || {
                        let files = export_files(&p, &notes, &items, &pages);
                        let to = dir.join(mdexport::file_name(&p.name));
                        mdexport::write(&to, &files)
                    },
                    |app, r| {
                        match r {
                            Ok(r) => {
                                let mut text = format!(
                                    "Progetto esportato: {} file scritti, {} gia' uguali",
                                    r.written, r.same
                                );
                                if !r.kept.is_empty() {
                                    text += &format!(
                                        ". Modificati da te e lasciati intatti: {}",
                                        r.kept.join(", ")
                                    );
                                }
                                app.shell.notice = Some(text);
                            }
                            Err(e) => app.projects.error = format!("Non esportato: {e:#}"),
                        }
                        app.projects_changed();
                    },
                );
            },
        );
    }

    // ---- pagina ------------------------------------------------------------------------------

    pub(super) fn projects_sheet(&mut self) -> Sheet {
        let mut first = Card::new("", "").with(Part::Toggle {
            cmd: "project_enabled".into(),
            label: "Progetti".into(),
            hint: "Spenti, le schede restano normali gruppi; note ed elenchi si conservano".into(),
            on: self.feat.settings.projects,
        });
        if !self.projects.error.is_empty() {
            first = first.with(Part::Lines(vec![(Tone::Bad, self.projects.error.clone())]));
        }
        let mut cards = vec![first];
        if self.feat.settings.projects {
            match self.project(&self.projects.shown).cloned() {
                Some(p) => self.project_cards(&p, &mut cards),
                None => self.project_list_cards(&mut cards),
            }
        }
        Sheet {
            intro: "Schede, note, segnalibri, download e pagine salvate di un lavoro, insieme. Chiudere un progetto libera la memoria; riaprirlo rimette tutto com'era.".into(),
            cards,
        }
    }

    fn project_list_cards(&self, cards: &mut Vec<Card>) {
        let mut mine = Card::new("I tuoi progetti", "");
        if self.projects.list.is_empty() {
            mine = mine.with(Part::Note("Nessun progetto per ora.".into()));
        }
        for p in &self.projects.list {
            let open = self.project_open(&p.name);
            mine = mine.row(Row {
                label: p.name.clone(),
                hint: format!(
                    "{} · {}",
                    plural(saved_tabs(p).len(), "scheda", "schede"),
                    when(p.at)
                ),
                badge: open.then(|| (Tone::Good, "aperto".to_string())),
                open: Some(Action::cmd("project_show", &p.id)),
                buttons: vec![
                    open_button(p, open),
                    Button::cmd("Dettagli", "project_show", &p.id),
                ],
                ..Default::default()
            });
        }
        cards.push(mine);
        cards.push(
            Card::new("Nuovo progetto", "")
                .field("project_name", "Nome", "Per esempio: Tesi", "")
                .with(Part::Choice {
                    id: "project_tabs".into(),
                    label: "Schede".into(),
                    options: vec![
                        ("all".into(), "Tutte quelle aperte qui".into()),
                        ("one".into(), "Solo l'ultima usata".into()),
                        ("none".into(), "Nessuna".into()),
                    ],
                    value: "all".into(),
                })
                .with(Part::Buttons(vec![
                    Button::cmd("Crea progetto", "project_create", "")
                        .primary()
                        .form(),
                ])),
        );
    }

    fn project_cards(&self, p: &ProjectRow, cards: &mut Vec<Card>) {
        let open = self.project_open(&p.name);
        let id = &p.id;
        let mut buttons = vec![
            open_button(p, open).primary(),
            Button::cmd("Esporta per Obsidian", "project_export", id),
        ];
        if !p.folder.is_empty() {
            buttons.push(Button::cmd("Esporta di nuovo", "project_export_again", id));
        }
        buttons.push(
            Button::cmd("Elimina progetto", "project_delete", id).confirm(
                "Eliminare il progetto con le sue note? Schede aperte, segnalibri, file scaricati e pagine archiviate restano.",
            ),
        );
        buttons.push(Button::cmd("Tutti i progetti", "project_list", ""));
        let state = if open {
            "Aperto: le sue schede sono nel gruppo con lo stesso nome"
        } else {
            "Chiuso: nessuna memoria occupata"
        };
        let mut head = Card::new(&p.name, state)
            .field(&format!("project_rename:{id}"), "Nome", "", &p.name)
            .with(Part::Buttons(vec![
                Button::cmd("Rinomina", "project_rename", id).form(),
            ]))
            .with(Part::Buttons(buttons));
        if !p.folder.is_empty() {
            head = head.with(Part::Note(format!("Esportato in {}", p.folder)));
        }
        cards.push(head);

        let current = self.project_tabs(&p.name);
        let shown = ProjectRow {
            tabs: current.unwrap_or_else(|| p.tabs.clone()),
            ..p.clone()
        };
        let mut tabs = Card::new("Schede", "");
        let list = saved_tabs(&shown);
        if list.is_empty() {
            tabs = tabs.with(Part::Note(
                "Nessuna. Apri il progetto e aggiungi schede al suo gruppo.".into(),
            ));
        }
        for t in list.iter().take(40) {
            let url = t["url"].as_str().unwrap_or("");
            let title = t["title"].as_str().filter(|s| !s.is_empty()).unwrap_or(url);
            tabs = tabs.row(Row {
                label: title.into(),
                hint: host_of(url),
                ..Default::default()
            });
        }
        cards.push(tabs);
        cards.push(self.notes_card());
        cards.push(self.items_card());
    }

    fn notes_card(&self) -> Card {
        let mut card = Card::new("Note", "Testo in Markdown, salvato mentre scrivi");
        let editing = &self.projects.note;
        for n in &self.projects.notes {
            if n.id == *editing {
                card = card
                    .with(Part::Separator)
                    .field(&format!("note_title:{}", n.id), "Titolo", "", &n.title)
                    .with(Part::Field(Field {
                        id: format!("note_text:{}", n.id),
                        label: "Testo".into(),
                        value: n.text.clone(),
                        lines: 14,
                        live: "project_note_text".into(),
                        ..Default::default()
                    }))
                    .with(Part::Buttons(vec![
                        Button::cmd("Cambia titolo", "project_note_title", "").form(),
                        Button::cmd("Anteprima", "project_note_preview", ""),
                        Button::cmd("Chiudi nota", "project_note_edit", ""),
                        Button::cmd("Elimina nota", "project_note_delete", &n.id)
                            .confirm("Eliminare questa nota? Non si puo' annullare."),
                    ]))
                    .with(Part::Separator);
            } else {
                card = card.row(Row {
                    label: n.title.clone(),
                    hint: n
                        .text
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("vuota")
                        .chars()
                        .take(90)
                        .collect(),
                    open: Some(Action::cmd("project_note_edit", &n.id)),
                    buttons: vec![Button::cmd("Scrivi", "project_note_edit", &n.id)],
                    ..Default::default()
                });
            }
        }
        card.with(Part::Buttons(vec![Button::cmd(
            "Nuova nota",
            "project_note_new",
            "",
        )]))
    }

    fn items_card(&self) -> Card {
        let mut card = Card::new(
            "Materiale",
            "I download e le pagine archiviate dalle schede del progetto si aggiungono da soli",
        );
        for i in &self.projects.items {
            let arg = format!("{}\t{}\t{}", i.kind, i.target, i.title);
            let open = Action::cmd("project_item", format!("{}\t{}", i.kind, i.target));
            card = card.row(Row {
                label: i.title.clone(),
                hint: format!("{} · {}", i.kind, place(i)),
                open: Some(open.clone()),
                buttons: vec![
                    Button::act("Apri", open),
                    Button::cmd("Togli", "project_remove", arg),
                ],
                ..Default::default()
            });
        }
        card = card
            .with(Part::Buttons(vec![Button::cmd(
                "Aggiungi la pagina aperta",
                "project_add_page",
                "",
            )]))
            .with(Part::Field(Field {
                id: "project_find".into(),
                label: "Aggiungi altro".into(),
                hint: "Cerca tra segnalibri, download e pagine archiviate".into(),
                value: self.projects.find.clone(),
                live: "project_find".into(),
                ..Default::default()
            }));
        for f in &self.projects.found {
            let have = |i: &ProjectItem| i.kind == f.kind && i.target == f.target;
            if self.projects.items.iter().any(have) {
                continue;
            }
            let arg = format!("{}\t{}\t{}", f.kind, f.target, f.title);
            card = card.row(Row {
                label: f.title.clone(),
                hint: format!("{} · {}", f.kind, place(f)),
                buttons: vec![Button::cmd("Aggiungi", "project_add", arg)],
                ..Default::default()
            });
        }
        card
    }
}

fn open_button(p: &ProjectRow, open: bool) -> Button {
    if open {
        Button::cmd("Chiudi", "project_close", &p.id)
    } else {
        Button::cmd("Apri", "project_open", &p.id)
    }
}

fn file_label(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn place(i: &ProjectItem) -> String {
    match i.kind.as_str() {
        "segnalibro" => host_of(&i.target),
        "download" => i.target.clone(),
        _ => when(i.at),
    }
}

/// I file dell'esportazione: indice, una nota per file, una pagina archiviata per file.
fn export_files(
    p: &ProjectRow,
    notes: &[ProjectNote],
    items: &[ProjectItem],
    pages: &[ArchiveDoc],
) -> Vec<(String, String)> {
    let note_names = mdexport::distinct(notes.iter().map(|n| mdexport::file_name(&n.title)));
    let page_names = mdexport::distinct(pages.iter().map(|d| {
        let day = when(d.row.at);
        let day = day.split(' ').next().unwrap_or("");
        mdexport::file_name(&format!("{} {day}", d.row.title))
    }));
    let mut index = format!("# {}\n", p.name);
    let mut section = |title: &str, lines: Vec<String>| {
        if !lines.is_empty() {
            index += &format!("\n## {title}\n\n{}\n", lines.join("\n"));
        }
    };
    section(
        "Note",
        note_names
            .iter()
            .map(|n| format!("- [[Note/{n}|{n}]]"))
            .collect(),
    );
    section(
        "Schede",
        saved_tabs(p)
            .iter()
            .filter_map(|t| Some((t["title"].as_str()?, t["url"].as_str()?)))
            .filter(|(_, u)| crate::webapps::is_web(u))
            .map(|(t, u)| format!("- {}", mdexport::link(t, u)))
            .collect(),
    );
    let of = |kind: &'static str| items.iter().filter(move |i| i.kind == kind);
    section(
        "Segnalibri",
        of("segnalibro")
            .filter(|i| crate::webapps::is_web(&i.target))
            .map(|i| format!("- {}", mdexport::link(&i.title, &i.target)))
            .collect(),
    );
    section(
        "Download",
        of("download")
            .map(|i| {
                let url = url::Url::from_file_path(&i.target).map(|u| u.to_string());
                match url {
                    Ok(u) => format!("- {}", mdexport::link(&i.title, &u)),
                    Err(()) => format!("- {}", i.title),
                }
            })
            .collect(),
    );
    section(
        "Pagine archiviate",
        page_names
            .iter()
            .map(|n| format!("- [[Pagine/{n}|{n}]]"))
            .collect(),
    );
    let mut files = vec![(format!("{}.md", mdexport::file_name(&p.name)), index)];
    for (n, name) in notes.iter().zip(&note_names) {
        files.push((format!("Note/{name}.md"), n.text.clone()));
    }
    for (d, name) in pages.iter().zip(&page_names) {
        let marks: Vec<(usize, usize)> = serde_json::from_str(&d.marks).unwrap_or_default();
        files.push((
            format!("Pagine/{name}.md"),
            format!(
                "---\nurl: {}\nsalvata: {}\n---\n\n{}\n",
                json!(Some(&d.row.url).filter(|u| crate::webapps::is_web(u))),
                json!(when(d.row.at)),
                mdexport::from_page(&d.text, &d.kinds, &marks)
            ),
        ));
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_previewed_with_the_right_kinds() {
        let (text, kinds) = preview(
            "# Titolo\nriga uno\nriga due\n\n- voce\n* altra\n> detto\n```\nlet a;\n\nb\n```\nfine",
        );
        assert_eq!(kinds, "1pllqcp");
        assert_eq!(text.split("\n\n").count(), kinds.len());
        assert!(text.contains("riga uno\nriga due"));
        assert!(text.ends_with("fine"));
        // blocco di codice mai chiuso: niente va perso
        let (text, kinds) = preview("```\nresta");
        assert_eq!((text.as_str(), kinds.as_str()), ("resta", "c"));
        assert_eq!(preview(""), (String::new(), String::new()));
    }

    #[test]
    fn export_has_index_notes_and_pages() {
        let p = ProjectRow {
            id: "p".into(),
            name: "Tesi: bozza".into(),
            tabs: json!({"tabs": [
                {"title": "Uno", "url": "https://a.example/"},
                {"title": "Interna", "url": "chrust://history"}
            ]})
            .to_string(),
            ..Default::default()
        };
        let note = |t: &str| ProjectNote {
            id: t.into(),
            title: t.into(),
            text: "testo".into(),
            at: 0,
        };
        let bookmark = |target: &str| ProjectItem {
            kind: "segnalibro".into(),
            target: target.into(),
            title: "Segno".into(),
            at: 0,
        };
        let items = [
            ProjectItem {
                kind: "download".into(),
                target: "C:\\Scaricati\\a b.pdf".into(),
                title: "a b.pdf".into(),
                at: 0,
            },
            bookmark("https://b.example/"),
            bookmark("file:///C:/Windows/System32/calc.exe"),
            bookmark("javascript://%0Aalert(1)"),
        ];
        let f = export_files(&p, &[note("Idee"), note("idee")], &items, &[]);
        let names: Vec<&str> = f.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(names, ["Tesi bozza.md", "Note/Idee.md", "Note/idee 2.md"]);
        assert!(f[0].1.contains("- [[Note/Idee|Idee]]"));
        assert!(f[0].1.contains("- [Uno](https://a.example/)"));
        assert!(!f[0].1.contains("chrust://"));
        assert!(f[0].1.contains("(file:///C:/Scaricati/a%20b.pdf)"));
        // un segnalibro arrivato da fuori con un altro schema non diventa un collegamento
        assert!(f[0].1.contains("- [Segno](https://b.example/)"));
        assert!(!f[0].1.contains("calc.exe") && !f[0].1.contains("javascript:"));
    }
}
