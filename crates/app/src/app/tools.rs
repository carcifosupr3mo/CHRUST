//! Lavori in secondo piano con risposta sul thread della finestra, e pagine degli strumenti.

use super::BrowserApp;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::HashSet;
use storage::Db;
use ui::model::{NativePage, Tool};
use ui::sheet::Sheet;

pub(super) type Finish = Box<dyn FnOnce(&mut BrowserApp) + Send>;

/// Etichetta delle risposte di `Engine::eval_cb` destinate alla memoria personale.
pub(super) const TAG_MEMORY: u64 = 9_001;

pub(crate) struct Tasks {
    tx: Sender<Finish>,
    rx: Receiver<Finish>,
    /// Pagine da ridisegnare con dati nuovi.
    stale: HashSet<Tool>,
}

impl Default for Tasks {
    fn default() -> Self {
        let (tx, rx) = unbounded();
        Self {
            tx,
            rx,
            stale: HashSet::new(),
        }
    }
}

impl BrowserApp {
    /// Esegue `work` su un thread suo; `done` riceve il risultato sul thread della finestra.
    pub(crate) fn later<T: Send + 'static>(
        &self,
        name: &str,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let (tx, ctx) = (self.tasks.tx.clone(), self.ctx.clone());
        let spawned = std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let r = work();
                let _ = tx.send(Box::new(move |app: &mut Self| done(app, r)));
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!("lavoro {name} non avviato: {e}");
        }
    }

    /// Interroga il database sul suo thread; `done` riceve il risultato su quello della finestra.
    pub(crate) fn query<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&mut Db) -> storage::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let (tx, ctx) = (self.tasks.tx.clone(), self.ctx.clone());
        self.lib.storage.exec(move |db| match ask(db) {
            Ok(r) => {
                let _ = tx.send(Box::new(move |app: &mut Self| done(app, r)));
                ctx.request_repaint();
            }
            Err(e) => tracing::warn!("database: {e}"),
        });
    }

    /// Consegna un risultato al thread della finestra da qualunque altro thread.
    pub(super) fn answer(&self) -> impl Fn(Finish) + Send + 'static {
        let (tx, ctx) = (self.tasks.tx.clone(), self.ctx.clone());
        move |f| {
            let _ = tx.send(f);
            ctx.request_repaint();
        }
    }

    pub(super) fn run_finished_tasks(&mut self) {
        while let Ok(f) = self.tasks.rx.try_recv() {
            f(self);
        }
    }

    /// I dati di `tool` sono cambiati: se la pagina e' aperta si aggiorna.
    pub(crate) fn tool_changed(&mut self, tool: Tool) {
        self.tasks.stale.insert(tool);
        self.ctx.request_repaint();
    }

    /// Prepara le pagine degli strumenti visibili: la prima volta e quando i dati cambiano.
    pub(super) fn refresh_tools(&mut self) {
        let visible: Vec<Tool> = self
            .model
            .visible_tabs()
            .iter()
            .filter_map(|id| match self.model.tab(*id)?.native_page()? {
                NativePage::Tool(t) => Some(t),
                _ => None,
            })
            .collect();
        for t in visible {
            if self.tasks.stale.remove(&t) || !self.shell.sheets.contains_key(&t) {
                let sheet = self.tool_sheet(t);
                self.shell.sheets.insert(t, sheet);
            }
        }
    }

    fn tool_sheet(&mut self, tool: Tool) -> Sheet {
        match tool {
            Tool::Timeline => self.timeline_sheet(),
            Tool::Memory => self.memory_sheet(),
            Tool::Rules => self.rules_sheet(),
            Tool::Sync => self.sync_sheet(),
            Tool::Extensions => self.extensions_sheet(),
            Tool::Apps => self.apps_sheet(),
            Tool::Archive => self.archive_sheet(),
            Tool::Projects => self.projects_sheet(),
            Tool::Macros => self.macros_sheet(),
            Tool::Sites => self.sites_sheet(),
            Tool::Media => self.media_sheet(),
            Tool::Health => self.health_sheet(),
        }
    }

    /// Una pagina strumento e' stata aperta: dati freschi.
    pub(super) fn tool_opened(&mut self, tool: Tool) {
        match tool {
            Tool::Timeline => self.timeline_reload(),
            Tool::Memory => self.memory_opened(),
            Tool::Rules | Tool::Extensions | Tool::Apps | Tool::Macros | Tool::Media => {}
            Tool::Sync => self.sync_opened(),
            Tool::Archive => self.archive_reload(),
            Tool::Projects => self.project_reload(),
            Tool::Sites => self.sites_opened(),
            Tool::Health => self.health_run(),
        }
        self.tool_changed(tool);
    }

    /// Comandi delle pagine degli strumenti: false se il nome non e' di nessuno.
    pub(super) fn tool_command(&mut self, name: &str, arg: &str) -> bool {
        match name.split('_').next().unwrap_or("") {
            "time" => self.timeline_command(name, arg),
            "memory" => self.memory_command(name, arg),
            "rule" => self.rules_command(name, arg),
            "sync" => self.sync_command(name, arg),
            "ext" => self.extensions_command(name, arg),
            "app" => self.apps_command(name, arg),
            "archive" => self.archive_command(name, arg),
            // a ogni tasto: senza ridisegnare la pagina, o il cursore salterebbe
            "project" if name == "project_note_text" => self.note_typed(arg),
            "project" => self.projects_command(name, arg),
            "macro" => self.macros_command(name, arg),
            "shield" => self.shield_command(name, arg),
            "site" => self.sites_command(name, arg),
            "media" => self.media_command(name, arg),
            "health" => self.health_command(name, arg),
            "claude" => self.claude_command(name, arg),
            "agent" => self.agent_command(name, arg),
            "pw" => self.passwords_command(name, arg),
            "rustpass" => {
                self.rustpass_command(name, arg);
                self.autofill_command(name, arg);
            }
            _ => return false,
        }
        true
    }
}

/// Ora locale leggibile di un istante in millisecondi.
pub(crate) fn when(ms: i64) -> String {
    ui::pages::format_time(ms, crate::library::tz_offset_minutes())
}
