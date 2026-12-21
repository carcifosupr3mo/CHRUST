//! Gruppo "memoria": spenta all'inizio, ricorda le pagine lette, mai quelle private.

use super::super::{Action, BrowserApp, SelfTest, shot};
use super::{loaded, until};
use std::time::Duration;
use ui::model::Tool;

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    let db = app.paths.root().join("memoria.db");
    let title = "Il pane di una volta";
    match t.step {
        0 => {
            app.recall.read_time = Duration::from_millis(300);
            let u = t.fixtures.url_on("articoli", "/articolo.html");
            t.memo.tab = app.open_url(&u, false);
            t.next();
        }
        1 => {
            if loaded(app, id, title) && t.step_started.elapsed() < Duration::from_secs(7) {
                return;
            }
            if until(t, loaded(app, id, title), "pagina_letta", String::new()) {
                t.check("spenta_non_crea_nulla", !db.exists(), "");
                app.apply(Action::OpenPage(Tool::Memory.page()));
            }
        }
        2 => {
            if t.settled(12) {
                shot(t, app, "memoria_spenta.png");
                app.cmd("memory_on", "");
                // una pagina con password e una scheda temporanea, poi l'articolo
                let u = t.fixtures.url_on("accesso", "/modulo.html");
                app.open_url(&u, false);
                t.next();
            }
        }
        3 => {
            if t.step_started.elapsed() > Duration::from_secs(7) {
                let u = t.fixtures.url_on("privato", "/articolo.html");
                let tmp = app.open_url(&u, false);
                app.apply(Action::ReopenAs {
                    tab: tmp,
                    identity: "new".into(),
                    beside: false,
                });
                t.next();
            }
        }
        4 => {
            if t.step_started.elapsed() > Duration::from_secs(7) {
                app.apply(Action::Activate(id));
                t.next();
            }
        }
        5 => {
            let n = app.recall.stats.pages;
            if until(t, n == 1, "solo_la_pagina_giusta_ricordata", format!("{n}")) {
                app.apply(Action::OpenPage(Tool::Memory.page()));
                app.cmd("memory_search", "lievito refrattaria");
            }
        }
        6 => {
            let hits = &app.recall.hits;
            let ok = hits.len() == 1 && hits[0].excerpt.contains("[lievito]");
            let detail = format!("{hits:?}");
            if ok && !t.settled(8) {
                return;
            }
            if until(t, ok, "ritrovata_dal_contenuto", detail) {
                let u = hits_host(app);
                t.check("mai_schede_temporanee", u == "articoli.localhost", u);
                shot(t, app, "memoria_ricerca.png");
                app.cmd("clear_data", "history");
            }
        }
        7 => {
            let n = app.recall.stats.pages;
            if until(t, n == 0, "cancellata_con_la_cronologia", format!("{n}")) {
                app.cmd("memory_search", "lievito");
            }
        }
        _ => {
            if t.settled(20) {
                t.check("nulla_resta_nell_indice", app.recall.hits.is_empty(), "");
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}

fn hits_host(app: &BrowserApp) -> String {
    app.recall
        .hits
        .first()
        .map(|h| crate::features::host_of(&h.url))
        .unwrap_or_default()
}
