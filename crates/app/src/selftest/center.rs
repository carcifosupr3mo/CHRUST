//! Gruppo "comando": scorciatoie premute davvero dentro una pagina e piani del centro di comando.

use super::super::{Action, BrowserApp, SelfTest, nav, shot};
use super::{loaded, until};
use ui::model::NativePage;

/// Tasti inviati alla finestra della pagina con il focus: (Ctrl, Maiusc, Alt, tasto virtuale).
const PRESSES: [(&str, bool, bool, bool, u16); 7] = [
    ("Ctrl+virgola", true, false, false, 0xBC),
    ("Ctrl+Maiusc+O", true, true, false, b'O' as u16),
    ("Ctrl+Maiusc+L", true, true, false, b'L' as u16),
    ("Ctrl+Maiusc+V", true, true, false, b'V' as u16),
    ("Maiusc+Esc", false, true, false, 0x1B),
    ("Ctrl+N", true, false, false, b'N' as u16),
    ("Ctrl+K", true, false, false, b'K' as u16),
];

fn open_page(app: &BrowserApp) -> Option<NativePage> {
    app.model.active_tab().and_then(|t| t.native_page())
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    let page = t.fixtures.url("/editor.html");
    match t.step {
        0 => {
            nav(app, &page);
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            if !loaded(app, id, "Fixture Editor") {
                until(t, false, "editor_aperto", String::new());
                return;
            }
            // il focus vero serve per simulare la tastiera: senza (schermo bloccato) si salta
            let n = t.memo.other as usize;
            if n >= PRESSES.len() {
                t.memo.other = 0;
                t.goto(3);
                return;
            }
            app.model.activate(id);
            app.shell.palette.close();
            app.shell.monitor_open = false;
            let _ = app.engine.focus(id);
            if t.settled(8) {
                let (_, c, s, a, vk) = PRESSES[n];
                t.memo.temp = app.detached.len() as u64;
                t.memo.text = format!("{:?}", app.model.layout);
                if !app.engine.debug_key(id, c, s, a, vk) {
                    t.check("tastiera_simulata", false, "la finestra non ha il focus");
                    t.goto(3);
                    return;
                }
                t.next();
            }
        }
        2 => {
            let n = t.memo.other as usize;
            let ok = match n {
                0 => open_page(app) == Some(NativePage::Settings),
                1 => open_page(app) == Some(NativePage::Bookmarks),
                2 => open_page(app) == Some(NativePage::Passwords),
                3 => format!("{:?}", app.model.layout) != t.memo.text,
                4 => app.shell.monitor_open,
                5 => app.detached.len() as u64 > t.memo.temp,
                _ => app.shell.palette.open,
            };
            let name = format!("dalla_pagina_{}", PRESSES[n].0);
            if until(t, ok, &name, String::new()) {
                for c in &mut app.detached {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                t.memo.other += 1;
                t.goto(1);
            }
        }
        3 => {
            app.model.activate(id);
            app.shell.palette.close();
            app.shell.sidebar_open = false;
            let _ = app.engine.focus(id);
            let _ = app
                .engine
                .eval(id, "document.getElementById('editor').focus()");
            if t.settled(15) {
                let sent = app.engine.debug_key(id, true, false, false, b'B' as u16)
                    && app.engine.debug_key(id, true, false, false, b'K' as u16);
                t.check("tasti_inviati_all_editor", sent, "");
                t.next();
            }
        }
        4 => {
            if t.settled(12) {
                app.res.evals.clear();
                let _ = app.engine.eval_cb(id, "visti.join('')", 1);
                t.next();
            }
        }
        5 => {
            let Some((_, _, seen)) = app.res.evals.pop() else {
                until(
                    t,
                    false,
                    "editor_tiene_ctrl_b_e_k",
                    "nessuna risposta".into(),
                );
                return;
            };
            t.check(
                "editor_tiene_ctrl_b_e_k",
                seen.contains("bk") && !app.shell.palette.open && !app.shell.sidebar_open,
                seen,
            );
            // frase di comando: anteprima, esecuzione, annulla
            app.apply(Action::NewWorkspace);
            let ws = app.model.active_ws.clone();
            app.cmd("ws_rename", &format!("{ws}\tLavoro\t#0E7490"));
            app.apply(Action::WorkspaceNth(1));
            app.shell.palette.show();
            app.shell.palette.query = format!("apri {page} in vista divisa nel workspace Lavoro");
            t.memo.text = ws;
            t.next();
        }
        6 => {
            if !t.settled(12) {
                return;
            }
            shot(t, app, "comando_anteprima.png");
            let plan = app.shell.first_result(&app.model);
            let ok = matches!(&plan, Some(Action::RunPlan(s)) if s.len() == 2);
            t.check("piano_mostrato_prima", ok, format!("{plan:?}"));
            app.shell.palette.close();
            if let Some(a) = plan {
                app.apply(a);
            }
            t.next();
        }
        7 => {
            let ok = app.model.active_ws == t.memo.text
                && app.model.split.is_some()
                && app.model.tabs.iter().any(|x| x.url == page);
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "piano_eseguito", String::new()) {
                shot(t, app, "comando_eseguito.png");
                app.cmd("center_undo", "");
            }
        }
        8 => {
            let ok = app.model.active_ws != t.memo.text && app.model.tab(id).is_some();
            let left = app
                .model
                .parked
                .get(&t.memo.text)
                .is_some_and(|p| p.tabs.iter().any(|x| x.url == page));
            if until(t, ok && !left, "piano_annullato", String::new()) {
                // ricerca unica: la cronologia risponde dal database
                app.shell.palette.show();
                app.shell.palette.query = "fixture editor".into();
            }
        }
        _ => {
            let n = app.shell.palette.feed.history.len();
            if until(t, n > 0, "la_cronologia_risponde", format!("{n}")) {
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
