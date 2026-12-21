//! Gruppo "sincronia": Chrust e un secondo PC simulato si scambiano dati attraverso un vero
//! server WebDAV locale: modifiche fatte senza rete, file corrotto, cronologia cancellata,
//! versioni precedenti, cartella.

use super::super::{Action, BrowserApp, SelfTest, shot};
use super::until;
use cloud_sync::mock::DavServer;
use cloud_sync::transport::{MAIN, exchange, join};
use cloud_sync::webdav::WebDav;
use cloud_sync::{Bookmark, Bundle, Record, SyncKey, Visit};
use serde_json::json;
use std::sync::OnceLock;
use ui::model::Tool;
use vault::KdfParams;

const PASSWORD: &str = "Frase di prova 2026";
static SERVER: OnceLock<DavServer> = OnceLock::new();

/// Il secondo PC: solo il suo pacchetto locale e la chiave.
struct Other {
    key: SyncKey,
    dav: WebDav,
    data: Bundle,
}

fn other(data: Bundle) -> Option<Other> {
    let mut dav = WebDav::new(&SERVER.get()?.url("Chrust"), "io", "server").ok()?;
    let key = join(&mut dav, PASSWORD, KdfParams::for_profile("eco")).ok()?;
    Some(Other { key, dav, data })
}

impl Other {
    fn sync(&mut self) -> bool {
        match exchange(
            &mut self.dav,
            &self.key,
            &self.data,
            "pc-b",
            storage::now_ms(),
        ) {
            Ok(o) => {
                self.data = o.merged;
                true
            }
            Err(e) => {
                tracing::warn!("secondo PC: {e}");
                false
            }
        }
    }

    fn has_bookmark(&self, title: &str) -> bool {
        self.data
            .bookmarks
            .iter()
            .any(|b| b.title == title && !b.deleted)
    }
}

fn record(v: &str) -> Record {
    Record {
        updated_at: storage::now_ms(),
        value: Some(v.into()),
    }
}

fn add_bookmark(app: &BrowserApp, title: &str) {
    let (url, title) = (format!("https://{title}.example/"), title.to_string());
    let _ = app
        .lib
        .storage
        .query(move |db| db.bookmark_add(&title, Some(&url), None).map(|_| ()));
}

fn bookmarks(app: &BrowserApp) -> Vec<String> {
    app.lib
        .storage
        .query(|db| db.bookmarks().unwrap_or_default())
        .unwrap_or_default()
        .into_iter()
        .map(|b| b.title)
        .collect()
}

fn visited(app: &BrowserApp, url: &str) -> bool {
    app.lib
        .storage
        .query(|db| db.history_since(0).unwrap_or_default())
        .unwrap_or_default()
        .iter()
        .any(|h| h.url == url)
}

fn status(app: &BrowserApp) -> String {
    app.shell.google.sync_status.clone()
}

/// Sincronizzazione conclusa dopo l'ultimo `sync_now` del test.
fn synced(t: &SelfTest, app: &BrowserApp) -> bool {
    app.sync.last_ok.unwrap_or(0) > t.memo.numbers.last().map_or(0, |n| *n as i64)
        && status(app).starts_with("aggiornata")
}

fn sync(t: &mut SelfTest, app: &mut BrowserApp) {
    t.memo
        .numbers
        .push(app.sync.last_ok.unwrap_or_default() as f64);
    app.cmd("sync_now", "");
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let scripts = app.paths.userscripts();
    match t.step {
        0 => {
            let Ok(s) = DavServer::start("io", "server") else {
                t.check("server_di_prova", false, "");
                t.finish();
                return;
            };
            let url = s.url("Chrust");
            let _ = SERVER.set(s);
            add_bookmark(app, "primo-a");
            let _ = std::fs::write(scripts.join("mio.user.js"), "// script del primo PC\n");
            app.cmd("identity_create", "Lavoro di prova");
            app.apply(Action::OpenPage(Tool::Sync.page()));
            app.cmd(
                "sync_enable",
                &json!({"place": "webdav", "url": url, "user": "io", "password": "server", "master": PASSWORD})
                    .to_string(),
            );
            t.next();
        }
        1 => {
            let ok = synced(t, app);
            if until(t, ok, "primo_pc_collegato", status(app)) {
                let files = SERVER.get().map(|s| s.files()).unwrap_or_default();
                let clear = files.values().any(|d| {
                    let text = String::from_utf8_lossy(d);
                    text.contains("primo-a") || text.contains("bookmarks")
                });
                t.check(
                    "server_vede_solo_dati_cifrati",
                    files.contains_key(MAIN) && !clear,
                    format!("{} file", files.len()),
                );
                // il secondo PC si unisce, poi modifica senza rete
                let Some(mut b) = other(Bundle::default()) else {
                    t.check("secondo_pc_collegato", false, "");
                    t.finish();
                    return;
                };
                let joined = b.sync() && b.has_bookmark("primo-a");
                t.check("secondo_pc_collegato", joined, "");
                b.data.bookmarks.push(Bookmark {
                    uuid: "da-b".into(),
                    parent: None,
                    title: "secondo-b".into(),
                    url: Some("https://secondo-b.example/".into()),
                    position: 9,
                    updated_at: storage::now_ms(),
                    deleted: false,
                });
                b.data.records.insert(
                    "script:suo.user.js".into(),
                    record("// script del secondo PC\n"),
                );
                b.data
                    .records
                    .insert("set:notifications".into(), record("v = false\n"));
                b.data.records.insert(
                    "rule:rb".into(),
                    record(
                        &json!({"id": "rb", "name": "Regola del secondo PC", "enabled": true,
                            "when": {"tipo": "site", "domains": ["example.com"]},
                            "then": [{"tipo": "mute"}]})
                        .to_string(),
                    ),
                );
                b.data.records.insert(
                    "script:..\\fuori.js".into(),
                    record("// non deve uscire dalla cartella\n"),
                );
                b.data.history.push(Visit {
                    url: "https://visto-da-b.example/".into(),
                    title: "Visto da B".into(),
                    visits: 1,
                    last_visit: storage::now_ms(),
                });
                // intanto il primo PC lavora senza server
                if let Some(s) = SERVER.get() {
                    s.set(|o| o.offline = true);
                }
                add_bookmark(app, "offline-a");
                app.settings_set("https_only", "true");
                let _ = std::fs::remove_file(scripts.join("mio.user.js"));
                OTHER.with(|o| *o.borrow_mut() = Some(b));
                app.cmd("sync_now", "");
            }
        }
        2 => {
            let ok = status(app).starts_with("non riuscita");
            if until(t, ok, "server_assente_dati_intatti", status(app)) {
                t.check(
                    "modifiche_senza_rete_conservate",
                    bookmarks(app).contains(&"offline-a".to_string())
                        && app.feat.settings.https_only,
                    "",
                );
                if let Some(s) = SERVER.get() {
                    s.set(|o| o.offline = false);
                }
                let sent = OTHER.with(|o| o.borrow_mut().as_mut().is_some_and(Other::sync));
                t.check("secondo_pc_ha_inviato", sent, "");
                sync(t, app);
            }
        }
        3 => {
            let ok = synced(t, app);
            if until(t, ok, "riallineamento", status(app)) {
                let here = bookmarks(app);
                let all = ["primo-a", "offline-a", "secondo-b"];
                t.check(
                    "primo_pc_ha_tutto",
                    all.iter().all(|b| here.iter().any(|h| h == b)) && here.len() == 3,
                    format!("{here:?}"),
                );
                t.check(
                    "impostazioni_unite_voce_per_voce",
                    app.feat.settings.https_only && !app.feat.settings.notifications,
                    "",
                );
                t.check(
                    "script_e_regole_arrivati",
                    scripts.join("suo.user.js").is_file()
                        && app.auto.rules.iter().any(|r| r.id == "rb"),
                    "",
                );
                t.check(
                    "nomi_pericolosi_ignorati",
                    !app.paths.root().join("fuori.js").exists(),
                    "",
                );
                t.check(
                    "cancellazione_non_annullata",
                    !scripts.join("mio.user.js").exists(),
                    "",
                );
                let (got, gone, ids) = OTHER.with(|o| {
                    let mut o = o.borrow_mut();
                    let Some(b) = o.as_mut() else {
                        return (false, false, false);
                    };
                    let r = &b.sync();
                    (
                        *r && all.iter().all(|t| b.has_bookmark(t)),
                        b.data
                            .records
                            .get("script:mio.user.js")
                            .is_some_and(|r| r.value.is_none()),
                        b.data.records.keys().any(|k| k.starts_with("identity:")),
                    )
                });
                t.check("secondo_pc_ha_tutto", got, "");
                t.check("cancellazione_arrivata_al_secondo", gone, "");
                t.check("identita_sincronizzate", ids, "");
                t.check(
                    "cronologia_arrivata",
                    visited(app, "https://visto-da-b.example/"),
                    "",
                );
                // cronologia cancellata qui: non deve tornare dal server
                app.apply(Action::HistoryClear);
                // e intanto il file sul server si rovina
                if let Some(s) = SERVER.get() {
                    let mut d = s.files().remove(MAIN).unwrap_or_default();
                    d.truncate(d.len() / 3);
                    s.put(MAIN, d);
                }
                sync(t, app);
            }
        }
        4 => {
            let ok = synced(t, app);
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "file_corrotto_ricostruito", status(app)) {
                t.check(
                    "file_corrotto_segnalato",
                    status(app).contains("rovinato"),
                    status(app),
                );
                t.check("dati_intatti_dopo_il_guasto", bookmarks(app).len() == 3, "");
                t.check(
                    "cronologia_cancellata_non_torna",
                    !visited(app, "https://visto-da-b.example/"),
                    "",
                );
                shot(t, app, "sincronia_pagina.png");
                app.cmd("sync_versions", "");
            }
        }
        5 => {
            let ok = !app.sync.versions.is_empty();
            if until(
                t,
                ok,
                "versioni_elencate",
                format!("{:?}", app.sync.versions),
            ) {
                let _ = app.lib.storage.query(|db| {
                    for b in db.bookmarks().unwrap_or_default() {
                        let _ = db.bookmark_remove(&b.uuid);
                    }
                });
                let _ = std::fs::remove_file(scripts.join("suo.user.js"));
                // la versione piu' recente contiene ancora tutto
                t.memo.text = app
                    .sync
                    .versions
                    .iter()
                    .find(|v| !v.1)
                    .map(|v| v.0.to_string())
                    .unwrap_or_default();
                sync(t, app);
            }
        }
        6 => {
            let ok = synced(t, app);
            if until(t, ok, "cancellazione_sincronizzata", status(app)) {
                t.check("segnalibri_cancellati", bookmarks(app).is_empty(), "");
                t.memo
                    .numbers
                    .push(app.sync.last_ok.unwrap_or_default() as f64);
                let ms = t.memo.text.clone();
                app.cmd("sync_restore", &ms);
            }
        }
        7 => {
            let ok = synced(t, app);
            if until(t, ok, "versione_riportata", status(app)) {
                t.check(
                    "segnalibri_e_script_tornati",
                    bookmarks(app).len() == 3 && scripts.join("suo.user.js").is_file(),
                    format!("{:?}", bookmarks(app)),
                );
                app.cmd("sync_off", "");
            }
        }
        8 => {
            let ok = !app.shell.google.sync_enabled;
            if until(t, ok, "disattivata", status(app)) {
                t.check(
                    "chiave_e_password_eliminate",
                    !app.paths.root().join("sync.key").exists()
                        && !app.paths.root().join("sync.place").exists(),
                    "",
                );
                t.memo
                    .numbers
                    .push(app.sync.last_ok.unwrap_or_default() as f64);
                let dir = app.paths.root().join("condivisa");
                app.cmd(
                    "sync_enable",
                    &json!({"place": "folder", "path": dir.to_string_lossy(), "master": PASSWORD})
                        .to_string(),
                );
            }
        }
        _ => {
            let ok = synced(t, app);
            if until(t, ok, "cartella_collegata", status(app)) {
                let dir = app.paths.root().join("condivisa");
                t.check("pacchetto_nella_cartella", dir.join(MAIN).is_file(), "");
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}

thread_local! {
    static OTHER: std::cell::RefCell<Option<Other>> = const { std::cell::RefCell::new(None) };
}
