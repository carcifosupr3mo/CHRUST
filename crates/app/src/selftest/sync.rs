//! Gruppo "sincronia": Chrust e un secondo PC simulato si scambiano dati attraverso Google Drive
//! (server finto che conserva davvero i file): modifiche fatte senza rete, file corrotto,
//! cronologia cancellata, versioni precedenti, password sbagliata.

use super::super::{Action, BrowserApp, SelfTest, shot};
use super::until;
use cloud_sync::transport::{
    Blob, Expect, MAIN, Result, Transport, TransportError, content_tag, exchange, join,
};
use cloud_sync::{Bookmark, Bundle, Record, SyncKey, Visit};
use google_hub::mock::AppData;
use serde_json::json;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use ui::google::AccountState;
use ui::model::Tool;
use vault::KdfParams;

const PASSWORD: &str = "Frase di prova 2026";
static DRIVE: OnceLock<Arc<Mutex<AppData>>> = OnceLock::new();

/// La cartella di Drive, vista direttamente (senza passare da HTTP).
struct Shared;

fn drive_files() -> MutexGuard<'static, AppData> {
    DRIVE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

impl Transport for Shared {
    fn read(&mut self, name: &str) -> Result<Option<Blob>> {
        Ok(drive_files().read(name).map(|data| Blob {
            tag: content_tag(&data),
            data,
        }))
    }
    fn write(&mut self, name: &str, data: &[u8], expect: Expect<'_>) -> Result<()> {
        let current = self.read(name)?.map(|b| b.tag);
        let ok = match expect {
            Expect::Any => true,
            Expect::Absent => current.is_none(),
            Expect::Tag(t) => current.as_deref() == Some(t),
        };
        if !ok {
            return Err(TransportError::Conflict);
        }
        drive_files().write(name, data.to_vec());
        Ok(())
    }
    fn list(&mut self) -> Result<Vec<String>> {
        Ok(drive_files().names())
    }
    fn delete(&mut self, name: &str) -> Result<()> {
        drive_files().delete(name);
        Ok(())
    }
}

/// Il secondo PC: solo il suo pacchetto locale e la chiave.
struct Other {
    key: SyncKey,
    data: Bundle,
}

fn other(data: Bundle) -> Option<Other> {
    let key = join(&mut Shared, PASSWORD, KdfParams::for_profile("eco")).ok()?;
    Some(Other { key, data })
}

impl Other {
    fn sync(&mut self) -> bool {
        match exchange(
            &mut Shared,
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
            let Some(m) = &t.mock else {
                t.check("google_di_prova", false, "");
                t.finish();
                return;
            };
            let _ = DRIVE.set(m.appdata());
            app.apply(Action::GoogleConnect {
                client_id: "cid-test".into(),
                client_secret: "secret-test".into(),
            });
            add_bookmark(app, "primo-a");
            let _ = std::fs::write(scripts.join("mio.user.js"), "// script del primo PC\n");
            app.cmd("identity_create", "Lavoro di prova");
            app.apply(Action::OpenPage(Tool::Sync.page()));
            t.goto(20);
        }
        20 => {
            let ok = app.shell.google.state == AccountState::Connected;
            if until(t, ok, "account_google_collegato", String::new()) {
                app.cmd("sync_enable", &json!({ "master": PASSWORD }).to_string());
                t.goto(1);
            }
        }
        1 => {
            let ok = synced(t, app);
            if until(t, ok, "primo_pc_collegato", status(app)) {
                let files = drive_files().names();
                let clear = files.iter().filter_map(|n| drive_files().read(n)).any(|d| {
                    let text = String::from_utf8_lossy(&d);
                    text.contains("primo-a") || text.contains("bookmarks")
                });
                t.check(
                    "drive_vede_solo_dati_cifrati",
                    files.iter().any(|n| n == MAIN) && !clear,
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
                // intanto il primo PC lavora senza Drive
                drive_files().refuse = true;
                add_bookmark(app, "offline-a");
                app.settings_set("https_only", "true");
                let _ = std::fs::remove_file(scripts.join("mio.user.js"));
                OTHER.with(|o| *o.borrow_mut() = Some(b));
                app.cmd("sync_now", "");
            }
        }
        2 => {
            let ok = status(app).starts_with("non riuscita");
            if until(t, ok, "drive_assente_dati_intatti", status(app)) {
                t.check(
                    "modifiche_senza_rete_conservate",
                    bookmarks(app).contains(&"offline-a".to_string())
                        && app.feat.settings.https_only,
                    "",
                );
                // al ritorno la prima scrittura del primo PC resta a meta'
                drive_files().refuse = false;
                let sent = OTHER.with(|o| o.borrow_mut().as_mut().is_some_and(Other::sync));
                t.check("secondo_pc_ha_inviato", sent, "");
                drive_files().truncate = Some(MAIN.into());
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
                // e intanto il file su Drive si rovina
                let mut d = drive_files().read(MAIN).unwrap_or_default();
                d.truncate(d.len() / 3);
                drive_files().write(MAIN, d);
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
                // l'altro PC scrive tra la nostra lettura e la nostra scrittura
                let theirs = OTHER.with(|o| {
                    let mut o = o.borrow_mut();
                    let b = o.as_mut()?;
                    b.sync();
                    b.data.bookmarks.push(Bookmark {
                        uuid: "da-b-2".into(),
                        parent: None,
                        title: "nel-mezzo-b".into(),
                        url: Some("https://nel-mezzo-b.example/".into()),
                        position: 10,
                        updated_at: storage::now_ms(),
                        deleted: false,
                    });
                    cloud_sync::seal(&b.data, &b.key).ok()
                });
                let mut d = drive_files();
                d.intruder = theirs.map(|t| (MAIN.into(), t));
                // e su Drive c'e' un secondo file con lo stesso nome, rotto
                d.add(MAIN, b"doppione illeggibile".to_vec());
                drop(d);
                add_bookmark(app, "nel-mezzo-a");
                sync(t, app);
                t.goto(50);
            }
        }
        50 => {
            let ok = synced(t, app);
            if until(t, ok, "scrittura_contemporanea", status(app)) {
                let here = bookmarks(app);
                let main = drive_files().read(MAIN).unwrap_or_default();
                let there = OTHER.with(|o| {
                    let o = o.borrow();
                    let b = o.as_ref()?;
                    cloud_sync::open(&main, &b.key).ok()
                });
                let both = |has: &dyn Fn(&str) -> bool| has("nel-mezzo-a") && has("nel-mezzo-b");
                t.check(
                    "nessuno_dei_due_perde_nulla",
                    drive_files().intruder.is_none()
                        && both(&|n| here.iter().any(|h| h == n))
                        && there
                            .is_some_and(|d| both(&|n| d.bookmarks.iter().any(|b| b.title == n))),
                    format!("{here:?}"),
                );
                // cronologia cancellata mentre la sincronizzazione e' in corso
                app.lib
                    .record_visit("https://in-corso.example/", "In corso");
                drive_files().slow = std::time::Duration::from_millis(400);
                sync(t, app);
            }
        }
        51 => {
            if t.step_started.elapsed().as_millis() < 600 {
                return;
            }
            t.check(
                "sincronizzazione_ancora_in_corso",
                !synced(t, app) && visited(app, "https://in-corso.example/"),
                "",
            );
            app.apply(Action::HistoryClear);
            t.next();
        }
        52 => {
            let ok = synced(t, app);
            if until(t, ok, "sincronizzazione_lenta_finita", status(app)) {
                drive_files().slow = std::time::Duration::ZERO;
                t.check(
                    "cancellata_durante_non_torna",
                    !visited(app, "https://in-corso.example/"),
                    "",
                );
                sync(t, app);
            }
        }
        53 => {
            let ok = synced(t, app);
            if until(t, ok, "sincronizzazione_successiva", status(app)) {
                t.check(
                    "neanche_alla_sincronizzazione_dopo",
                    !visited(app, "https://in-corso.example/"),
                    "",
                );
                let copies = std::fs::read_dir(app.paths.root().join("backup").join("sync"))
                    .map_or(0, |d| d.count());
                t.memo.cold.0 = copies as u32;
                // Drive non risponde: l'elenco delle versioni lo dice
                drive_files().refuse = true;
                app.cmd("sync_versions", "");
            }
        }
        54 => {
            let ok = app.sync.versions_error.is_some();
            if until(t, ok, "versioni_non_leggibili_segnalate", String::new()) {
                drive_files().refuse = false;
                sync(t, app);
            }
        }
        55 => {
            let ok = synced(t, app);
            if until(t, ok, "sincronizzazione_senza_novita", status(app)) {
                let copies = std::fs::read_dir(app.paths.root().join("backup").join("sync"))
                    .map_or(0, |d| d.count());
                t.check(
                    "nessuna_copia_se_nulla_cambia",
                    copies as u32 == t.memo.cold.0,
                    format!("{copies}"),
                );
                app.cmd("sync_off", "");
                t.goto(8);
            }
        }
        8 => {
            let ok = !app.shell.google.sync_enabled;
            if until(t, ok, "disattivata", status(app)) {
                t.check(
                    "chiave_eliminata",
                    !app.paths.root().join("sync.key").exists(),
                    "",
                );
                let wrong = json!({ "master": "password sbagliata" });
                app.cmd("sync_enable", &wrong.to_string());
            }
        }
        _ => {
            let ok = status(app).contains("diversa");
            if until(t, ok, "password_sbagliata_rifiutata", status(app)) {
                let good = Shared.read(MAIN).ok().flatten().is_some_and(|b| {
                    OTHER.with(|o| {
                        o.borrow()
                            .as_ref()
                            .is_some_and(|p| cloud_sync::open(&b.data, &p.key).is_ok())
                    })
                });
                t.check(
                    "dati_condivisi_intatti",
                    good && !app.shell.google.sync_enabled,
                    "",
                );
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}

thread_local! {
    static OTHER: std::cell::RefCell<Option<Other>> = const { std::cell::RefCell::new(None) };
}
