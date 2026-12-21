//! Sincronizzazione tra PC, lato finestra: quali voci partono, come si applicano quelle che
//! arrivano, pagina "Sincronizzazione".
//!
//! Il trasporto (Drive, cartella, WebDAV) e la cifratura stanno in `cloud` e `cloud_sync`.

use super::BrowserApp;
use super::tools::when;
use crate::cloud::{Cmd, LocalExtra, Place};
use cloud_sync::records::safe_file_name;
use cloud_sync::{Bundle, Record, Shadow};
use common::settings::{IdentityDef, Prefs, WorkspaceDef, from_text, to_text};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ui::model::Tool;
use ui::sheet::{Button, Card, Field, Part, Row, Sheet, Tone};

/// Uno script piu' grande resta su questo PC.
const MAX_FILE: u64 = 1024 * 1024;
const RULE_ORDER: &str = "rules-order";

#[derive(Default)]
pub(crate) struct SyncState {
    /// Voci inviate con la sincronizzazione in corso.
    sent: Option<BTreeMap<String, String>>,
    /// Dove sono i dati, da mostrare.
    pub(super) place: String,
    /// (data, su questo PC)
    pub(crate) versions: Vec<(i64, bool)>,
    pub(crate) last_ok: Option<i64>,
}

pub(crate) fn shadow_path(root: &Path) -> PathBuf {
    root.join("sync_state.json")
}

pub(crate) fn load_shadow(root: &Path) -> Shadow {
    std::fs::read_to_string(shadow_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_shadow(root: &Path, s: &Shadow) {
    if let Ok(t) = serde_json::to_string(s)
        && let Err(e) = common::fsutil::write_atomic(&shadow_path(root), t.as_bytes())
    {
        tracing::warn!("stato della sincronizzazione non salvato: {e}");
    }
}

/// Un archivio locale si e' rovinato ed e' ripartito da zero: alla prossima sincronizzazione
/// valgono i dati degli altri PC, non i valori predefiniti di questo.
pub(crate) fn lost_locally(root: &Path, prefixes: &[&str]) {
    if !shadow_path(root).is_file() {
        return;
    }
    let mut s = load_shadow(root);
    for p in prefixes {
        s.forget(p);
    }
    save_shadow(root, &s);
}

/// Lo sfondo scelto da un file esiste solo su questo PC.
fn local_background(prefs: &Prefs) -> bool {
    prefs
        .get("home_bg")
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.starts_with("file:"))
}

fn read_files(dir: &Path, prefix: &str, ext: &str, out: &mut BTreeMap<String, String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if safe_file_name(&name, ext)
            && e.metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE)
            && let Ok(text) = std::fs::read_to_string(e.path())
        {
            out.insert(format!("{prefix}{name}"), text);
        }
    }
}

impl BrowserApp {
    /// Le voci di questo PC che si sincronizzano, una per una.
    pub(crate) fn sync_records(&self) -> BTreeMap<String, String> {
        let st = &self.feat.settings;
        let mut out: BTreeMap<String, String> = st
            .shared_values()
            .into_iter()
            .map(|(k, v)| (format!("set:{k}"), v))
            .collect();
        for w in &self.model.workspaces {
            let mut w = w.clone();
            if w.id == self.model.active_ws {
                w.prefs = st.workspace_snapshot();
            }
            if local_background(&w.prefs) {
                w.prefs.remove("home_bg");
            }
            if let Some(t) = to_text(&w) {
                out.insert(format!("ws:{}", w.id), t);
            }
        }
        for i in &st.identities {
            if let Some(t) = to_text(i) {
                out.insert(format!("identity:{}", i.id), t);
            }
        }
        let mut order = Vec::new();
        for v in self.rule_values() {
            if let Some(id) = v["id"].as_str() {
                order.push(id.to_string());
                out.insert(format!("rule:{id}"), v.to_string());
            }
        }
        if let Ok(t) = serde_json::to_string(&order) {
            out.insert(RULE_ORDER.into(), t);
        }
        read_files(&self.paths.userscripts(), "script:", ".js", &mut out);
        read_files(&self.paths.usercss(), "css:", ".css", &mut out);
        if let Ok(t) = std::fs::read_to_string(self.paths.theme()) {
            out.insert("theme".into(), t);
        }
        out
    }

    fn sync_extra(&mut self) -> LocalExtra {
        let records = self.sync_records();
        self.sync.sent = Some(records.clone());
        LocalExtra {
            records,
            vault: self.lib.vault_entries(),
            tabs: self
                .model
                .tabs
                .iter()
                .filter(|t| !t.is_native() && !t.is_temporary() && t.url.starts_with("http"))
                .map(|t| (t.title.clone(), t.url.clone()))
                .collect(),
            device_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into()),
        }
    }

    pub(super) fn sync_now(&mut self) {
        // una alla volta: le voci inviate servono per applicare la risposta
        if !self.sync_enabled || crate::is_secondary_window() || self.sync.sent.is_some() {
            return;
        }
        self.last_sync = std::time::Instant::now();
        let extra = self.sync_extra();
        self.cloud.send(Cmd::Sync(Box::new(extra)));
    }

    /// Fine di una sincronizzazione, riuscita o no.
    pub(super) fn sync_done(&mut self) {
        self.sync.sent = None;
        let open = |t: &ui::model::TabModel| t.native_page() == Some(Tool::Sync.page());
        if self.model.active_tab().is_some_and(open) {
            self.cloud.send(Cmd::SyncVersions);
        }
        self.tool_changed(Tool::Sync);
    }

    pub(super) fn apply_synced(&mut self, merged: &Bundle, device_id: &str) {
        if let Some(entries) = &merged.vault {
            self.lib.vault_merge(entries.clone());
        }
        let sent = self.sync.sent.take().unwrap_or_default();
        self.apply_records(&merged.records, &sent);
        self.shell.google.devices = merged
            .devices
            .iter()
            .filter(|(id, _)| id.as_str() != device_id)
            .map(|(_, d)| ui::google::DeviceItem {
                name: d.name.clone(),
                tabs: d.tabs.clone(),
            })
            .collect();
        self.lib.reload_after_sync();
        self.sync.last_ok = Some(storage::now_ms());
        self.tool_changed(Tool::Sync);
    }

    /// Applica le voci diverse da quelle locali. Quelle modificate qui dopo l'invio restano come
    /// sono e partiranno la prossima volta.
    fn apply_records(
        &mut self,
        merged: &BTreeMap<String, Record>,
        sent: &BTreeMap<String, String>,
    ) {
        let here = self.sync_records();
        let busy = |k: &str| here.get(k) != sent.get(k);
        let news: Vec<(&str, Option<&str>)> = merged
            .iter()
            .filter(|(k, r)| !busy(k) && here.get(*k) != r.value.as_ref())
            .map(|(k, r)| (k.as_str(), r.value.as_deref()))
            .collect();
        if !news.is_empty() {
            tracing::info!("sincronizzazione: {} voci aggiornate", news.len());
            self.apply_settings_records(&news);
            self.apply_rule_records(&news);
            self.apply_file_records(&news);
        }
        let mut aligned = self.sync_records();
        for k in here.keys().chain(sent.keys()).filter(|k| busy(k)) {
            match sent.get(k) {
                Some(v) => aligned.insert(k.clone(), v.clone()),
                None => aligned.remove(k),
            };
        }
        save_shadow(self.paths.root(), &Shadow::aligned(merged, &aligned));
    }

    fn apply_settings_records(&mut self, news: &[(&str, Option<&str>)]) {
        let values: Vec<(&str, &str)> = news
            .iter()
            .filter_map(|(k, v)| Some((k.strip_prefix("set:")?, (*v)?)))
            .collect();
        let mut changed = !values.is_empty();
        if changed {
            self.feat.settings = self.feat.settings.with_shared(&values);
        }
        // un'identita' o un workspace cancellati altrove qui restano: hanno accessi e schede
        for (k, v) in news {
            if let (true, Some(i)) = (
                k.starts_with("identity:"),
                v.and_then(from_text::<IdentityDef>),
            ) && i.has_safe_id()
            {
                changed = true;
                let list = &mut self.feat.settings.identities;
                match list.iter_mut().find(|x| x.id == i.id) {
                    Some(x) => *x = i,
                    None => list.push(i),
                }
            }
        }
        let mut entered = None;
        for (k, v) in news {
            let (true, Some(mut w)) = (k.starts_with("ws:"), v.and_then(from_text::<WorkspaceDef>))
            else {
                continue;
            };
            if !w.has_safe_id() {
                continue;
            }
            changed = true;
            let active = w.id == self.model.active_ws;
            let snapshot = self.feat.settings.workspace_snapshot();
            match self.model.workspaces.iter_mut().find(|x| x.id == w.id) {
                Some(x) => {
                    let mine = if active { &snapshot } else { &x.prefs };
                    if local_background(mine)
                        && !w.prefs.contains_key("home_bg")
                        && let Some(bg) = mine.get("home_bg")
                    {
                        w.prefs.insert("home_bg".into(), bg.clone());
                    }
                    if active {
                        entered = Some(w.prefs.clone());
                    }
                    *x = w;
                }
                None => self.model.workspaces.push(w),
            }
        }
        if let Some(prefs) = entered {
            self.feat.settings.apply_workspace(&prefs);
        }
        if changed {
            self.sync_identities();
            self.save_workspaces();
            self.settings_replaced();
        }
    }

    fn apply_rule_records(&mut self, news: &[(&str, Option<&str>)]) {
        if !news
            .iter()
            .any(|(k, _)| k.starts_with("rule:") || *k == RULE_ORDER)
        {
            return;
        }
        let mut list = self.rule_values();
        for (k, v) in news {
            let Some(id) = k.strip_prefix("rule:") else {
                continue;
            };
            let new = v
                .and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok())
                .filter(|v| v["id"].as_str() == Some(id));
            let at = list.iter().position(|x| x["id"].as_str() == Some(id));
            match (at, new, v) {
                (Some(i), Some(n), _) => list[i] = n,
                (None, Some(n), _) => list.push(n),
                (Some(i), None, None) => {
                    list.remove(i);
                }
                _ => {}
            }
        }
        let order: Option<Vec<String>> = news
            .iter()
            .find(|(k, _)| *k == RULE_ORDER)
            .and_then(|(_, v)| serde_json::from_str((*v)?).ok());
        if let Some(order) = order {
            list.sort_by_key(|v| {
                order
                    .iter()
                    .position(|id| v["id"].as_str() == Some(id))
                    .unwrap_or(usize::MAX)
            });
        }
        self.set_rule_values(list);
    }

    fn apply_file_records(&mut self, news: &[(&str, Option<&str>)]) {
        let mut scripts = false;
        for (k, v) in news {
            let path = if let Some(n) = k.strip_prefix("script:") {
                safe_file_name(n, ".js").then(|| self.paths.userscripts().join(n))
            } else if let Some(n) = k.strip_prefix("css:") {
                safe_file_name(n, ".css").then(|| self.paths.usercss().join(n))
            } else if *k == "theme" {
                v.is_some_and(|t| ui::theme::Palette::from_toml(t).is_ok())
                    .then(|| self.paths.theme())
            } else {
                continue;
            };
            let Some(path) = path else {
                tracing::warn!("sincronizzazione: voce non applicabile");
                continue;
            };
            scripts |= *k != "theme";
            let r = match v {
                Some(t) => common::fsutil::write_atomic(&path, t.as_bytes()),
                None => std::fs::remove_file(&path),
            };
            if let Err(e) = r {
                tracing::warn!("sincronizzazione: file non aggiornato: {e}");
            }
        }
        if scripts {
            self.apply_dark_scripts();
            self.refresh_settings_view();
        }
    }

    // ---- pagina ---------------------------------------------------------------------------

    pub(super) fn sync_opened(&mut self) {
        self.cloud.send(Cmd::SyncVersions);
    }

    pub(super) fn sync_command(&mut self, name: &str, arg: &str) {
        let v: serde_json::Value = serde_json::from_str(arg).unwrap_or_default();
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        match name {
            "sync_enable" => {
                if crate::is_secondary_window() {
                    self.shell.notice =
                        Some("Attivala dalla finestra principale di Chrust.".into());
                    return;
                }
                let place = match text("place").as_str() {
                    "folder" => Place::Folder(text("path").trim().into()),
                    "webdav" => Place::WebDav {
                        url: text("url").trim().into(),
                        user: text("user").trim().into(),
                        password: text("password"),
                        networks: Vec::new(),
                    },
                    _ => Place::Drive,
                };
                let master = text("master");
                if master.chars().count() < 8 {
                    self.shell.google.sync_status =
                        "La password di sincronizzazione deve avere almeno 8 caratteri.".into();
                } else {
                    self.shell.google.sync_status = "Collegamento in corso...".into();
                    self.cloud.send(Cmd::SyncEnable { place, master });
                }
            }
            "sync_now" => self.sync_now(),
            "sync_off" => self.cloud.send(Cmd::SyncDisable),
            "sync_versions" => self.cloud.send(Cmd::SyncVersions),
            "sync_restore" => {
                let here = arg.strip_prefix("qui:");
                if let Ok(ms) = here.unwrap_or(arg).parse()
                    && self.sync_enabled
                    && self.sync.sent.is_none()
                {
                    let extra = Box::new(self.sync_extra());
                    self.cloud.send(Cmd::SyncRestore {
                        ms,
                        here: here.is_some(),
                        extra,
                    });
                }
            }
            _ => {}
        }
        self.tool_changed(Tool::Sync);
    }

    pub(super) fn sync_sheet(&self) -> Sheet {
        let g = &self.shell.google;
        let mut sheet = Sheet {
            intro: "Gli stessi dati su piu' PC, cifrati qui prima di partire. Chi conserva il file, Google o il tuo server, non puo' leggerlo.".into(),
            cards: Vec::new(),
        };
        if self.sync_enabled {
            let last = self
                .sync
                .last_ok
                .map(|t| format!(" Ultima riuscita: {}.", when(t)))
                .unwrap_or_default();
            sheet.cards.push(Card::new("Attiva", "").row(Row {
                label: self.sync.place.clone(),
                hint: format!("{}.{last}", g.sync_status),
                buttons: vec![
                    Button::cmd("Sincronizza", "sync_now", "").primary(),
                    Button::cmd("Disattiva", "sync_off", "").confirm(
                        "Questo PC smette di sincronizzare. I dati restano qui e nel posto scelto.",
                    ),
                ],
                ..Row::default()
            }));
        } else {
            let mut card = Card::new("Attiva la sincronizzazione", "")
                .with(Part::Choice {
                    id: "place".into(),
                    label: "Dove tenere i dati".into(),
                    options: vec![
                        ("folder".into(), "Cartella o rete".into()),
                        ("webdav".into(), "Server WebDAV".into()),
                        ("drive".into(), "Google Drive".into()),
                    ],
                    value: "folder".into(),
                })
                .only_if(
                    "place",
                    &["folder"],
                    Card::default()
                        .field(
                            "path",
                            "Cartella",
                            "D:\\Chrust oppure \\\\nas\\chrust",
                            "",
                        )
                        .with(Part::Note(
                            "Vanno bene un disco di rete, una chiavetta o una cartella gia' allineata da un altro programma.".into(),
                        )),
                )
                .only_if(
                    "place",
                    &["webdav"],
                    Card::default()
                        .field(
                            "url",
                            "Indirizzo della cartella",
                            "https://nas.example.com/remote.php/dav/files/nome/Chrust",
                            "",
                        )
                        .field("user", "Nome utente", "", "")
                        .with(Part::Field(Field {
                            id: "password".into(),
                            label: "Password del server (meglio una password per app)".into(),
                            secret: true,
                            ..Field::default()
                        }))
                        .with(Part::Note(
                            "Preferisci https://. Con http:// la password del server viaggia in chiaro, quindi Chrust sincronizza solo nella rete in cui lo attivi; i dati restano sempre cifrati.".into(),
                        )),
                )
                .only_if(
                    "place",
                    &["drive"],
                    Card::default().with(Part::Note(
                        "Serve l'account Google collegato in Impostazioni.".into(),
                    )),
                )
                .with(Part::Field(Field {
                    id: "master".into(),
                    label: "Password di sincronizzazione".into(),
                    hint: "La stessa su tutti i PC, almeno 8 caratteri".into(),
                    secret: true,
                    ..Field::default()
                }))
                .with(Part::Note(
                    "Senza questa password i dati non si possono leggere, neanche da noi: conservala.".into(),
                ))
                .buttons(vec![
                    Button::cmd("Attiva", "sync_enable", "").form().primary(),
                ]);
            if !g.sync_status.is_empty() {
                card = card.with(Part::Lines(vec![(Tone::Warn, g.sync_status.clone())]));
            }
            sheet.cards.push(card);
        }
        sheet.cards.push(Card::new("Cosa si sincronizza", "").with(Part::Lines(vec![
            (Tone::Plain, "Segnalibri, cronologia degli ultimi 90 giorni, permessi dei siti, schede aperte".into()),
            (Tone::Plain, "Password (solo con l'archivio sbloccato)".into()),
            (Tone::Plain, "Impostazioni, tema, workspace, identita', regole, userscript e CSS".into()),
            (Tone::Dim, "Mai: cookie e accessi, immagini delle schede, memoria personale, schede temporanee, limiti di RAM di questo PC".into()),
        ])));
        if self.sync_enabled {
            let mut card = Card::new(
                "Versioni precedenti",
                "Riportano cio' che e' stato cancellato o cambiato. Le aggiunte successive restano.",
            );
            if self.sync.versions.is_empty() {
                card = card.with(Part::Note("Ancora nessuna versione.".into()));
            }
            for (ms, here) in self.sync.versions.iter().take(20) {
                let arg = if *here {
                    format!("qui:{ms}")
                } else {
                    ms.to_string()
                };
                card = card.row(Row {
                    label: when(*ms),
                    hint: if *here {
                        "Copia di questo PC prima di una sincronizzazione".into()
                    } else {
                        "Nel posto condiviso".into()
                    },
                    buttons: vec![
                        Button::cmd("Riporta", "sync_restore", arg)
                            .confirm("I dati di quella data tornano su tutti i PC."),
                    ],
                    ..Row::default()
                });
            }
            sheet.cards.push(card.buttons(vec![Button::cmd(
                "Aggiorna elenco",
                "sync_versions",
                "",
            )]));
        }
        sheet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_archive_is_forgotten_only_where_sync_exists() {
        let dir = std::env::temp_dir().join(format!("chrust-shadow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        lost_locally(&dir, &["set:"]);
        assert!(!shadow_path(&dir).exists());
        let rec = |v: &str| Record {
            updated_at: 5,
            value: Some(v.into()),
        };
        let merged = BTreeMap::from([("set:a".to_string(), rec("1"))]);
        let here = BTreeMap::from([("set:a".to_string(), "1".to_string())]);
        save_shadow(&dir, &Shadow::aligned(&merged, &here));
        lost_locally(&dir, &["set:"]);
        let after = BTreeMap::from([("set:a".to_string(), "predefinito".to_string())]);
        let r = load_shadow(&dir).stamp(&after, 100);
        assert_eq!(r["set:a"].updated_at, cloud_sync::records::NEWCOMER);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
