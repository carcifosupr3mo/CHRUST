//! Centro di comando: ricerche nei database, esecuzione dei piani e "Annulla".

use super::BrowserApp;
use engine::TabId;
use ui::Action;
use ui::command::Step;
use ui::model::Split;
use ui::palette::describe;
use ui::shell::InfoBar;

/// Come tornare indietro da un passo; si applicano dall'ultimo al primo.
enum Undo {
    CloseTab(TabId),
    Reopen(usize),
    Workspace(String),
    RemoveWorkspace(String),
    Group(TabId, String),
    Pin(TabId),
    Mute(TabId),
    Split(Option<Split>),
    Identity(TabId, String),
    Zoom(TabId, f64),
    Setting(String, String),
    /// Finestra aperta dal piano (pid).
    Window(u32),
}

#[derive(Default)]
pub(crate) struct CenterState {
    undo: Vec<Undo>,
}

impl BrowserApp {
    /// Il testo del centro di comando e' cambiato: cronologia e memoria rispondono dopo.
    pub(super) fn center_query(&mut self, q: &str) {
        let q = q.trim().to_string();
        if q.chars().count() < 2 {
            return;
        }
        let text = q.clone();
        let asked = q.clone();
        self.query(
            move |db| db.history_search(&text, 12),
            move |app, rows| {
                if let Some(f) = app.center_feed(&asked) {
                    f.history = rows.into_iter().map(|r| (r.title, r.url)).collect();
                }
            },
        );
        let (text, asked) = (q.clone(), q.clone());
        self.query(
            move |db| db.archive_find(&text, 6),
            move |app, rows| {
                if let Some(f) = app.center_feed(&asked) {
                    f.archive = rows
                        .into_iter()
                        .map(|r| (r.uid, r.title, r.excerpt, super::tools::when(r.at)))
                        .collect();
                }
            },
        );
        if self.feat.settings.memory {
            let text = q.clone();
            self.with_memory(
                move |m| m.search(&text, 6),
                move |app, hits| {
                    if let Some(f) = app.center_feed(&q) {
                        f.memory = hits
                            .into_iter()
                            .map(|h| (h.title, h.url, h.excerpt))
                            .collect();
                    }
                },
            );
        }
    }

    /// Risultati per `q`, se nel frattempo il testo non e' cambiato.
    fn center_feed(&mut self, q: &str) -> Option<&mut ui::palette::Feed> {
        let p = &mut self.shell.palette;
        if p.query.trim() != q {
            return None;
        }
        if p.feed.query != q {
            p.feed = ui::palette::Feed {
                query: q.to_string(),
                ..Default::default()
            };
        }
        Some(&mut p.feed)
    }

    /// Scheda di un altro workspace scelta nei risultati.
    pub(super) fn go_to_tab(&mut self, arg: &str) {
        let Some((ws, id)) = arg.split_once('\t') else {
            return;
        };
        if let Ok(id) = id.parse() {
            self.switch_workspace(ws);
            self.model.activate(id);
        }
    }

    fn setting_value(&self, key: &str) -> Option<bool> {
        let t = toml_table(&self.feat.settings)?;
        t.get(key)?.as_bool()
    }

    fn run_step(&mut self, step: &Step, undo: &mut Vec<Undo>) {
        let tab = self.focused_tab();
        let split_before = self.model.split.clone();
        match step {
            Step::Open {
                target,
                split,
                window,
                identity,
                group,
                muted,
                pinned,
                ..
            } => {
                let url = ui::omnibox::resolve_with(
                    target,
                    &self.feat.settings.search_engine,
                    &self.feat.settings.search_custom,
                );
                if *window {
                    let id = self.open_url(&url, true);
                    undo.push(Undo::CloseTab(id));
                    if self.window_for_tab(id, None)
                        && let Some(c) = self.detached.last()
                    {
                        undo.push(Undo::Window(c.id()));
                    }
                    return;
                }
                let id = self.open_url(&url, *split);
                undo.push(Undo::CloseTab(id));
                let identity = match identity.as_deref() {
                    Some("new") => self.new_temp_identity(),
                    Some(i) => i.to_string(),
                    None => String::new(),
                };
                if let Some(t) = self.model.tab_mut(id) {
                    t.identity = identity;
                    t.muted = *muted;
                    if let Some(g) = group {
                        t.group.clone_from(g);
                    }
                }
                if *pinned {
                    self.model.toggle_pin(id);
                }
                if *split {
                    self.model.open_in_split(id);
                    undo.push(Undo::Split(split_before));
                }
            }
            Step::Workspace { id, .. } => {
                if *id != self.model.active_ws {
                    undo.push(Undo::Workspace(self.model.active_ws.clone()));
                    self.switch_workspace(id);
                }
            }
            Step::CreateWorkspace(name) => {
                undo.push(Undo::Workspace(self.model.active_ws.clone()));
                let id = self.model.add_workspace(name, [0x0E, 0x74, 0x90]);
                self.save_workspaces();
                undo.insert(undo.len() - 1, Undo::RemoveWorkspace(id.clone()));
                self.switch_workspace(&id);
            }
            Step::CloseTab => self.close_undoable(&[tab], undo),
            Step::CloseOthers => {
                let ids: Vec<TabId> = self
                    .model
                    .tabs
                    .iter()
                    .filter(|t| t.id != tab && !t.pinned)
                    .map(|t| t.id)
                    .collect();
                self.close_undoable(&ids, undo);
            }
            Step::CloseGroup(g) => {
                let ids: Vec<TabId> = self
                    .model
                    .tabs
                    .iter()
                    .filter(|t| t.group == *g)
                    .map(|t| t.id)
                    .collect();
                self.close_undoable(&ids, undo);
            }
            Step::Group(g) => {
                if let Some(t) = self.model.tab(tab) {
                    undo.push(Undo::Group(tab, t.group.clone()));
                }
                self.model.set_group(tab, g);
            }
            Step::Pin(on) => {
                if self.model.tab(tab).is_some_and(|t| t.pinned != *on) {
                    self.apply(Action::TogglePin(tab));
                    undo.push(Undo::Pin(tab));
                }
            }
            Step::Mute(on) => {
                if self.model.tab(tab).is_some_and(|t| t.muted != *on) {
                    self.apply(Action::ToggleMute(tab));
                    undo.push(Undo::Mute(tab));
                }
            }
            Step::Duplicate => {
                if let Some(id) = self.model.duplicate(tab) {
                    undo.push(Undo::CloseTab(id));
                }
            }
            Step::Reload => self.apply(Action::Reload { hard: false }),
            Step::Reopen => {
                if let Some(id) = self.model.reopen_closed() {
                    undo.push(Undo::CloseTab(id));
                }
            }
            Step::Bookmark => self.apply(Action::BookmarkToggle),
            Step::Hibernate => self.apply(Action::HibernateTab(tab)),
            Step::HibernateInactive => self.apply(Action::HibernateInactive),
            Step::Split(on) => {
                if self.model.split.is_some() != *on {
                    self.apply(Action::ToggleSplit);
                    undo.push(Undo::Split(split_before));
                }
            }
            Step::Identity { id, .. } => {
                if let Some(t) = self.model.tab(tab).filter(|t| !t.is_temporary()) {
                    undo.push(Undo::Identity(tab, t.identity.clone()));
                }
                self.reopen_as(tab, id, false);
            }
            Step::Zoom(p) => {
                if let Some(t) = self.model.tab_mut(tab) {
                    undo.push(Undo::Zoom(tab, t.zoom));
                    t.zoom = f64::from(*p) / 100.0;
                    let _ = self.engine.zoom(tab, f64::from(*p) / 100.0);
                }
            }
            Step::Switch { id, on, .. } => {
                if let Some(now) = self.setting_value(id).filter(|v| v != on) {
                    undo.push(Undo::Setting(id.clone(), now.to_string()));
                    self.settings_set(id, &on.to_string());
                }
            }
        }
    }

    fn close_undoable(&mut self, ids: &[TabId], undo: &mut Vec<Undo>) {
        let mut n = 0;
        self.timeline_before_close(ids.len());
        for id in ids {
            // le pagine native e le schede temporanee non si riaprono
            let back = self
                .model
                .tab(*id)
                .is_some_and(|t| !t.is_native() && !t.is_temporary());
            self.close_tab(*id);
            n += usize::from(back);
        }
        if n > 0 {
            undo.push(Undo::Reopen(n));
        }
    }

    pub(super) fn run_plan(&mut self, steps: &[Step]) {
        let mut undo = Vec::new();
        for s in steps {
            tracing::info!("centro di comando: {}", s.describe());
            self.run_step(s, &mut undo);
        }
        let can_undo = !undo.is_empty();
        self.center.undo = undo;
        self.session_dirty = true;
        let done = format!("Fatto: {}.", describe(steps));
        if can_undo {
            let kept: Vec<String> = steps
                .iter()
                .filter(|s| !s.reversible())
                .map(Step::describe)
                .collect();
            let note = if kept.is_empty() {
                String::new()
            } else {
                format!(" Non si annulla: {}.", kept.join(", "))
            };
            self.shell.info_bar(InfoBar::new(
                "center_undo",
                &format!("{done}{note}"),
                &[("Annulla", Action::cmd("center_undo", ""))],
            ));
        } else {
            self.shell.notice = Some(done);
        }
    }

    pub(super) fn center_undo(&mut self) {
        let list = std::mem::take(&mut self.center.undo);
        if list.is_empty() {
            self.shell.notice = Some("Non c'e' nulla da annullare".into());
            return;
        }
        for u in list.into_iter().rev() {
            match u {
                Undo::CloseTab(id) => {
                    if self.model.tab(id).is_some() {
                        self.close_tab(id);
                    }
                }
                Undo::Reopen(n) => {
                    for _ in 0..n {
                        self.model.reopen_closed();
                    }
                }
                Undo::Workspace(id) => self.switch_workspace(&id),
                Undo::RemoveWorkspace(id) => self.cmd("ws_delete", &id),
                Undo::Group(id, g) => self.model.set_group(id, &g),
                Undo::Pin(id) => self.apply(Action::TogglePin(id)),
                Undo::Mute(id) => self.apply(Action::ToggleMute(id)),
                Undo::Split(s) => {
                    self.model.split = s;
                    self.model.normalize_split();
                }
                Undo::Identity(id, i) => self.reopen_as(id, &i, false),
                Undo::Zoom(id, z) => {
                    if let Some(t) = self.model.tab_mut(id) {
                        t.zoom = z;
                    }
                    let _ = self.engine.zoom(id, z);
                }
                Undo::Setting(k, v) => self.settings_set(&k, &v),
                Undo::Window(pid) => {
                    if let Some(c) = self.detached.iter_mut().find(|c| c.id() == pid) {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                }
            }
        }
        self.shell.close_info_bar("center_undo");
        self.shell.notice = Some("Comando annullato".into());
        self.session_dirty = true;
    }
}

pub(crate) fn toml_table(
    st: &common::settings::Settings,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    match serde_json::to_value(st).ok()? {
        serde_json::Value::Object(m) => Some(m),
        _ => None,
    }
}
