//! Gruppi di prove indipendenti (`--selftest --group <nome>`): ognuno parte da un profilo vuoto,
//! in un processo suo, quindi si possono eseguire insieme.

#[path = "webapps.rs"]
mod webapps;

#[path = "archive.rs"]
mod archive;

#[path = "projects.rs"]
mod projects;

#[path = "macros.rs"]
mod macros;

#[path = "shield.rs"]
mod shield;

#[path = "sites.rs"]
mod sites;

#[path = "keys.rs"]
mod keys;
#[path = "privacy.rs"]
mod privacy;

#[path = "rustpass.rs"]
mod rustpass;

#[path = "autofill.rs"]
mod autofill;

#[path = "passwords.rs"]
mod passwords;

#[path = "media.rs"]
mod media;

#[path = "health.rs"]
mod health;

#[path = "extensions.rs"]
mod extensions;

#[path = "sync.rs"]
mod sync;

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

#[path = "windows.rs"]
mod windows;

#[path = "claude.rs"]
mod claude;
#[path = "claude_apps.rs"]
mod claude_apps;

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
        "popup" => popups(t, app),
        "identita" => identity::drive(t, app),
        "app" => webapps::drive(t, app),
        "archivio" => archive::drive(t, app),
        "progetti" => projects::drive(t, app),
        "azioni" => macros::drive(t, app),
        "scudo" => shield::drive(t, app),
        "siti" => sites::drive(t, app),
        "media" => media::drive(t, app),
        "privacy" => privacy::drive(t, app),
        "tasti" => keys::drive(t, app),
        "rustpass" => rustpass::drive(t, app),
        "password" => passwords::drive(t, app),
        "rustpass_auto" => autofill::drive(t, app),
        "guasti" => health::drive(t, app),
        "estensioni" => extensions::drive(t, app),
        "sicura" => safe_mode(t, app),
        "estensioni_vere" => extensions::drive_real(t, app),
        "sincronia" => sync::drive(t, app),
        "predittivo" => predictor::drive(t, app),
        "regole" => rules::drive(t, app),
        "comando" => center::drive(t, app),
        "memoria" => recall::drive(t, app),
        "tempo" => timeline::drive(t, app),
        "finestre" => windows::drive(t, app),
        "claude" => claude::drive(t, app),
        "app_claude" => claude_apps::drive(t, app),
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

/// Avvio dopo tre avvii interrotti, su un profilo che ha estensioni, script e regole
/// (`scripts/prova_estensioni.py`): niente di tutto cio' deve girare, e nulla va perso.
fn safe_mode(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    match t.step {
        0 => {
            t.check(
                "modalita_sicura_automatica",
                crate::startup::safe_mode() && app.shell.has_info_bar("safe_mode"),
                "",
            );
            t.check(
                "estensioni_in_pausa",
                !app.engine.extensions_on() && !app.exts.list.is_empty(),
                format!("{} installate", app.exts.list.len()),
            );
            t.check(
                "script_in_pausa",
                app.feat.script_count == 0
                    && std::fs::read_dir(app.paths.userscripts()).is_ok_and(|d| d.count() > 0),
                "",
            );
            t.check(
                "regole_in_pausa",
                !app.auto.rules.is_empty() && app.feat.settings.rules,
                format!("{} regole conservate", app.auto.rules.len()),
            );
            let u = t.fixtures.url("/link.html");
            t.memo.tab = app.open_url(&u, false);
            t.next();
        }
        1 => {
            if app.model.tab(id).is_none_or(|x| x.loading) || !t.settled(50) {
                return;
            }
            let _ = app.engine.eval_cb(
                id,
                "document.querySelectorAll('.darkreader').length+' '+document.documentElement.getAttribute('data-prova')",
                7_702,
            );
            t.next();
        }
        _ => {
            let Some((_, _, a)) = app.res.evals.iter().rfind(|e| e.1 == 7_702).cloned() else {
                return;
            };
            t.check("pagina_intatta", a.contains("0 null"), a);
            t.check(
                "nessuna_regola_scattata",
                app.auto.log.is_empty() && app.model.tab(id).is_some_and(|x| !x.muted),
                "",
            );
            t.finish();
        }
    }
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

/// Finestre che una pagina apre da sola, e quelle che nascono da un clic.
fn popups(t: &mut SelfTest, app: &mut BrowserApp) {
    let tabs =
        |app: &BrowserApp| -> Vec<String> { app.model.all_tabs().map(|x| x.url.clone()).collect() };
    let alone = |app: &BrowserApp| tabs(app).iter().filter(|u| u.contains("page1")).count();
    let id = app.model.active;
    match t.step {
        0 => {
            nav(app, &t.fixtures.url("/finestre.html"));
            t.next();
        }
        1 => {
            let done = app
                .model
                .tab(id)
                .is_some_and(|x| x.title.ends_with("provate"))
                || alone(app) > 0;
            if done && !t.settled(20) {
                return;
            }
            if until(t, done, "pagina_che_apre_finestre", String::new()) {
                let told = app.shell.has_info_bar(&format!("popup{id}"));
                t.check(
                    "finestre_non_richieste_bloccate",
                    alone(app) == 0 && told,
                    format!("avviso={told} {:?}", tabs(app)),
                );
                // uno script di Chrust nella pagina non deve valere come un clic della persona
                let js = "setTimeout(()=>window.open('/page1.html?dopo-uno-script'),100)";
                let _ = app.engine.eval(id, js);
            }
        }
        2 => {
            if t.settled(40) {
                t.check(
                    "gli_script_di_chrust_non_sono_un_clic",
                    alone(app) == 0,
                    format!("{:?}", tabs(app)),
                );
                super::eval_gesture(app, id, "window.open('/page2.html','_blank')");
                t.next();
            }
        }
        _ => {
            let ok = tabs(app).iter().any(|u| u.ends_with("/page2.html"));
            if until(
                t,
                ok,
                "finestra_chiesta_con_un_clic",
                format!("{:?}", tabs(app)),
            ) {
                t.finish();
            }
        }
    }
}
