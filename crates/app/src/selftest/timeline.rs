//! Gruppo "tempo": venti schede e una finestra chiuse per errore, recuperate anche dopo un
//! riavvio, e ripristino annullato.

use super::super::{Action, BrowserApp, SelfTest, TabId, shot};
use super::until;
use std::time::Duration;
use ui::model::Tool;

const TABS: usize = 20;

fn web_tabs(app: &BrowserApp) -> Vec<String> {
    app.model
        .tabs
        .iter()
        .filter(|t| !t.is_native())
        .map(|t| format!("{} [{}]", t.url, t.group))
        .collect()
}

fn windows_alive(app: &mut BrowserApp) -> usize {
    app.timeline_windows_open()
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    match t.step {
        0 => {
            for i in 0..TABS {
                let u = t.fixtures.url_on(&format!("s{i}"), "/page1.html");
                let id = app.open_url(&u, true);
                if i % 2 == 0 {
                    app.model.set_group(id, "Pari");
                }
            }
            // una scheda temporanea non deve comparire da nessuna parte
            let u = t.fixtures.url("/cookie.html");
            let tmp = app.open_url(&u, true);
            app.apply(Action::ReopenAs {
                tab: tmp,
                identity: "new".into(),
                beside: false,
            });
            let w = t.fixtures.url("/page2.html");
            let opened = app.open_new_window(&w, None);
            t.check("finestra_aggiuntiva_avviata", opened, "");
            t.memo.text = format!("{:?}", &web_tabs(app)[..TABS]);
            t.next();
        }
        1 => {
            let ok = windows_alive(app) == 1 && t.step_started.elapsed() > Duration::from_secs(4);
            if until(t, ok, "la_finestra_descrive_il_suo_stato", String::new()) {
                // chiusura per errore: prima le schede, una alla volta, poi la finestra
                let ids: Vec<TabId> = app
                    .model
                    .tabs
                    .iter()
                    .filter(|x| !x.is_native() && !x.is_temporary())
                    .map(|x| x.id)
                    .collect();
                for id in ids {
                    app.apply(Action::CloseTab(id));
                }
                for c in &mut app.detached {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
        }
        2 => {
            let ok = app.timeline_last_id().is_some() && app.shell.has_info_bar("time_closed");
            if ok && !t.settled(5) {
                return;
            }
            if until(t, ok, "avviso_dopo_molte_chiusure", String::new()) {
                shot(t, app, "tempo_avviso.png");
                app.apply(Action::OpenPage(Tool::Timeline.page()));
            }
        }
        3 => {
            if !t.settled(12) {
                return;
            }
            shot(t, app, "tempo_pagina.png");
            let id = app.timeline_last_id().unwrap_or(0).to_string();
            app.cmd("time_open", &id);
            t.next();
        }
        4 => {
            if !t.settled(12) {
                return;
            }
            shot(t, app, "tempo_dettaglio.png");
            // come dopo un riavvio: la memoria della sessione e' vuota, resta il database
            app.debug_forget_timeline();
            let first = app.model.tabs.iter().filter(|x| !x.is_native()).count();
            t.check("chiuse_davvero", first <= 1, format!("{first}"));
            app.cmd("time_last_saved", "");
            t.next();
        }
        5 => {
            let now = web_tabs(app);
            let ok = format!("{now:?}") == t.memo.text;
            let detail = format!("{} schede", now.len());
            if until(t, ok, "venti_schede_come_prima", detail) {
                let temp = app.model.tabs.iter().any(|x| x.is_temporary());
                t.check("nessuna_scheda_temporanea", !temp, "");
            }
        }
        6 => {
            let n = windows_alive(app);
            if until(t, n == 1, "finestra_riaperta", format!("{n}")) {
                let has = app
                    .timeline_window_urls()
                    .iter()
                    .any(|u| u.ends_with("/page2.html"));
                t.check("finestra_con_le_sue_schede", has, "");
                app.cmd("time_undo", "");
            }
        }
        7 => {
            let left = web_tabs(app).len();
            let ok = left == 0 && windows_alive(app) == 0;
            if until(t, ok, "ripristino_annullato", format!("{left} schede")) {
                // le modifiche si registrano da sole quando lo stato si ferma
                let u = t.fixtures.url("/index.html");
                app.open_url(&u, false);
                t.memo.other = app.timeline_rows() as u64;
            }
        }
        _ => {
            let n = app.timeline_rows() as u64;
            if until(
                t,
                n > t.memo.other,
                "istantanea_automatica_a_stato_fermo",
                format!("{n}"),
            ) {
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
