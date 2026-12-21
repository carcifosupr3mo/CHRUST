//! Gruppi di prove indipendenti (`--selftest --group <nome>`): ognuno parte da un profilo vuoto,
//! in un processo suo, quindi si possono eseguire insieme.

#[path = "extensions.rs"]
mod extensions;

#[path = "sync.rs"]
mod sync;

#[path = "assistant.rs"]
mod assistant;

#[path = "predictor.rs"]
mod predictor;

#[path = "rules.rs"]
mod rules;

#[path = "center.rs"]
mod center;

#[path = "recall.rs"]
mod recall;

#[path = "timeline.rs"]
mod timeline;

#[path = "hibernation.rs"]
mod hibernation;

#[path = "identity.rs"]
mod identity;

use super::{Action, BrowserApp, STEP_TIMEOUT, SelfTest, TabId, nav, shot, title_of};

/// Valori da ricordare tra un passo e l'altro.
#[derive(Default)]
pub(super) struct Memo {
    tab: TabId,
    other: TabId,
    temp: TabId,
    text: String,
    numbers: Vec<f64>,
    cold: (u32, u64),
    before: resource_mgr::habits::Score,
}

pub(super) fn drive_group(t: &mut SelfTest, app: &mut BrowserApp, group: &str) {
    match group {
        "crash" => crashes(t, app),
        "identita" => identity::drive(t, app),
        "estensioni" => extensions::drive(t, app),
        "estensioni_vere" => extensions::drive_real(t, app),
        "sincronia" => sync::drive(t, app),
        "assistente" => assistant::drive(t, app),
        "predittivo" => predictor::drive(t, app),
        "regole" => rules::drive(t, app),
        "comando" => center::drive(t, app),
        "memoria" => recall::drive(t, app),
        "tempo" => timeline::drive(t, app),
        "ibernazione" => hibernation::drive(t, app),
        _ => {
            t.check("gruppo_esistente", false, group);
            t.finish();
        }
    }
}

/// Aspetta `done`; allo scadere segna il controllo come fallito e termina il gruppo.
fn until(t: &mut SelfTest, done: bool, name: &str, detail: String) -> bool {
    if done {
        t.check(name, true, detail);
        t.next();
        return true;
    }
    if t.step_started.elapsed() > STEP_TIMEOUT {
        t.check(name, false, format!("tempo scaduto: {detail}"));
        t.finish();
    }
    false
}

fn loaded(app: &BrowserApp, id: TabId, title: &str) -> bool {
    title_of(app, id) == title && app.model.tab(id).is_some_and(|x| !x.loading)
}

fn crashes(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    let crashed = app.model.tab(id).is_some_and(|x| x.crashed);
    match t.step {
        0 => {
            let u = t.fixtures.url("/cornice.html");
            nav(app, &u);
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            let ok = loaded(app, id, "Fixture Cornice");
            if ok && !t.settled(15) {
                return;
            }
            if until(t, ok, "pagina_con_riquadro", title_of(app, id)) {
                let _ = app.engine.debug_kill_renderer(id, "s1.localhost");
            }
        }
        2 => {
            let ok = app.shell.has_info_bar(&format!("frame{id}"));
            if ok && !t.settled(5) {
                return;
            }
            if until(t, ok, "crash_di_un_riquadro_segnalato", String::new()) {
                t.check(
                    "crash_di_un_riquadro_non_chiude_la_scheda",
                    !crashed && app.engine.has_tab(id),
                    "",
                );
                shot(t, app, "avviso_riquadro.png");
                let _ = app.engine.debug_kill_renderer(id, "127.0.0.1");
            }
        }
        3 => {
            if until(t, crashed, "crash_della_pagina_segnalato", String::new()) {
                app.apply(Action::Recover(id));
            }
        }
        4 => {
            let ok = !crashed && app.engine.has_tab(id) && loaded(app, id, "Fixture Cornice");
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "scheda_ricaricata_dopo_il_crash", String::new()) {
                let _ = app
                    .engine
                    .eval(id, "setTimeout(function(){while(true){}},50)");
            }
        }
        5 => {
            // il motore se ne accorge solo se l'utente prova a usare la pagina
            if t.step_started.elapsed().as_millis() % 1000 < 45 {
                let _ = app.engine.debug_right_click(id, 100, 100);
            }
            let ok = app.shell.has_info_bar(&format!("hang{id}"));
            if until(t, ok, "pagina_bloccata_segnalata", String::new()) {
                t.check("pagina_bloccata_resta_aperta", !crashed, "");
                app.shell.close_info_bar(&format!("hang{id}"));
                app.cmd("page_wait", &id.to_string());
                t.settle = 0;
            }
        }
        6 => {
            // "Attendi": l'avviso non torna subito, anche se il motore insiste
            if t.step_started.elapsed().as_millis() % 1000 < 45 {
                let _ = app.engine.debug_right_click(id, 100, 100);
            }
            if t.step_started.elapsed().as_secs() < 7 {
                return;
            }
            let quiet = !app.shell.has_info_bar(&format!("hang{id}"));
            t.check("attendi_non_insiste", quiet, "");
            app.cmd("page_kill", &id.to_string());
            t.next();
        }
        7 => {
            let ok = crashed && !app.engine.has_tab(id);
            if until(t, ok, "termina_chiude_solo_la_pagina", String::new()) {
                app.apply(Action::Recover(id));
            }
        }
        _ => {
            let ok = !crashed && loaded(app, id, "Fixture Cornice");
            if until(t, ok, "pagina_terminata_si_ricarica", String::new()) {
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
