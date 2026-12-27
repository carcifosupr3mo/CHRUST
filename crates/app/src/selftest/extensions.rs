//! Gruppo "estensioni": aggiunta, effetto sulle pagine, API disponibili, separazione tra
//! identita', spegnimento, aggiornamento e rimozione.
//!
//! Con `CHRUST_TEST_EXTENSIONS=<cartella>` prova anche le estensioni vere che contiene.

use super::super::{BrowserApp, STEP_TIMEOUT, SelfTest, shot};
use super::{loaded, until};
use serde_json::json;
use std::path::PathBuf;
use ui::Action;
use ui::model::Tool;
use ui::rustpass::ExtOpen;

const TAG: u64 = 7_700;

fn fixture(name: &str) -> PathBuf {
    std::env::current_dir()
        .unwrap_or_default()
        .join("tests/fixtures/estensioni")
        .join(name)
}

/// Attributo dell'elemento radice della pagina, letto con `eval_cb` (`TAG`).
fn ask(app: &BrowserApp, t: &SelfTest, js: &str) {
    let _ = app.engine.eval_cb(t.memo.tab, js, TAG);
}

fn answer(app: &mut BrowserApp) -> Option<String> {
    let i = app.res.evals.iter().rposition(|e| e.1 == TAG)?;
    Some(app.res.evals.remove(i).2)
}

fn install(app: &mut BrowserApp, dir: &std::path::Path, profiles: &[&str]) {
    app.extension_review(dir);
    let mut form = serde_json::Map::new();
    for p in profiles {
        form.insert(format!("in:{p}"), json!("true"));
    }
    app.cmd("ext_install", &serde_json::Value::Object(form).to_string());
}

fn page_of(open: &ExtOpen) -> Option<String> {
    match open {
        ExtOpen::Page(url) => Some(url.clone()),
        _ => None,
    }
}

/// Tutte le estensioni installate hanno un id e nessun errore.
fn ready(app: &BrowserApp, n: usize) -> bool {
    !app.exts.busy
        && app.exts.list.len() == n
        && app.exts.list.iter().all(|e| !e.id.is_empty())
        && app.exts.error.is_empty()
}

/// Estensioni vere nella cartella `CHRUST_TEST_EXTENSIONS` (una sottocartella ciascuna). Al
/// secondo avvio con lo stesso profilo (`CHRUST_SELFTEST_DIR`) devono funzionare da subito.
pub(super) fn drive_real(t: &mut SelfTest, app: &mut BrowserApp) {
    const EFFECTS: &str = "(function(){return {scuro:document.querySelectorAll('.darkreader').length,tasti:!!document.getElementById('vimium-hint-marker-container')}})()";
    let id = t.memo.tab;
    let ws = app.model.active_ws.clone();
    let dirs: Vec<PathBuf> = std::env::var_os("CHRUST_TEST_EXTENSIONS")
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| extensions::locate(p).is_some())
        .collect();
    match t.step {
        0 => {
            // la prova riguarda le estensioni, non il blocco annunci di Chrust
            app.settings_set("adblock_enabled", "false");
            t.memo.text = if app.exts.list.is_empty() {
                "prima volta".into()
            } else {
                "dopo il riavvio".into()
            };
            let u = t.fixtures.url("/link.html");
            t.memo.tab = app.open_url(&u, false);
            t.next();
        }
        1 => {
            if app.model.tab(id).is_none_or(|x| x.loading) || !t.settled(10) {
                return;
            }
            // la pagina si comporta come se avesse il fuoco, anche con la finestra dietro altre
            let _ = app.engine.devtools(
                id,
                "Emulation.setFocusEmulationEnabled",
                "{\"enabled\":true}",
                0,
            );
            if t.memo.text != "prima volta" {
                let _ = app.engine.reload(id);
                t.goto(20);
                return;
            }
            t.next();
        }
        2 => {
            let done = app.exts.list.len();
            if !ready(app, done) || !t.settled(10) {
                if t.step_started.elapsed() > STEP_TIMEOUT {
                    t.check("installazione", false, app.exts.error.clone());
                    t.finish();
                }
                return;
            }
            match dirs.get(done) {
                Some(d) => {
                    install(app, d, &[&ws]);
                    t.settle = 0;
                    t.goto(3);
                }
                None => {
                    t.check("estensioni_installate", done >= 3, format!("{done}"));
                    let _ = app.engine.reload(id);
                    t.goto(20);
                }
            }
        }
        3 => {
            if !app.exts.busy && t.settled(20) {
                t.goto(2);
            }
        }
        20 => {
            if app.model.tab(id).is_none_or(|x| x.loading) || !t.settled(50) {
                return;
            }
            // Vimium: "f" mostra le etichette dei collegamenti
            for kind in ["keyDown", "keyUp"] {
                let key = json!({"type": kind, "key": "f", "code": "KeyF", "text": "f",
                    "windowsVirtualKeyCode": 0x46});
                let _ = app
                    .engine
                    .devtools(id, "Input.dispatchKeyEvent", &key.to_string(), 0);
            }
            t.next();
        }
        21 => {
            if t.settled(30) {
                ask(app, t, EFFECTS);
                shot(t, app, "estensioni_vere.png");
                t.next();
            }
        }
        22 => {
            let Some(a) = answer(app) else {
                return;
            };
            let v: serde_json::Value = serde_json::from_str(&a).unwrap_or_default();
            t.memo.numbers.push(1.0);
            if v["tasti"] != true && t.memo.numbers.len() < 5 {
                // appena installata puo' servire ricaricare la pagina piu' di una volta
                let _ = app.engine.reload(id);
                t.goto(20);
                return;
            }
            let when = t.memo.text.clone();
            t.check(
                "dark_reader_scurisce",
                v["scuro"].as_u64() > Some(0),
                format!("{when}: {a}"),
            );
            t.check(
                "vimium_risponde_ai_tasti",
                v["tasti"] == true,
                format!("{when}: {a}"),
            );
            let page = app
                .shell
                .extensions
                .iter()
                .find(|e| e.0.starts_with("uBlock"))
                .and_then(|e| page_of(&e.1));
            t.memo.tab = app.open_url(&page.unwrap_or_default(), false);
            t.next();
        }
        23 => {
            if app.model.tab(id).is_none_or(|x| x.loading) || !t.settled(40) {
                return;
            }
            let _ = app.engine.eval(
                id,
                "chrome.declarativeNetRequest.testMatchOutcome({url:'https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js',type:'script',initiator:'https://example.org'}).then(function(r){window.__r='regole '+r.matchedRules.length},function(e){window.__r=String(e)})",
            );
            t.next();
        }
        24 => {
            if t.settled(30) {
                ask(app, t, "String(window.__r)");
                shot(t, app, "estensioni_vere_ublock.png");
                t.next();
            }
        }
        _ => {
            let Some(a) = answer(app) else {
                return;
            };
            t.check(
                "ublock_lite_blocca",
                a.contains("regole ") && !a.contains("regole 0"),
                format!("{}: {a}", t.memo.text),
            );
            t.check("no_crash", true, "");
            t.finish();
        }
    }
}

const STATE: &str = "(function(){var d=document.documentElement;return {sonda:d.getAttribute('data-sonda'),bottone:d.getAttribute('data-bottone'),esito:d.getAttribute('data-esito')}})()";

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    let ws = app.model.active_ws.clone();
    match t.step {
        0 => {
            app.extension_review(&fixture("inesistente"));
            t.check(
                "cartella_sbagliata_rifiutata",
                app.exts.review.is_none() && !app.exts.error.is_empty(),
                app.exts.error.clone(),
            );
            let u = t.fixtures.url("/page1.html");
            t.memo.tab = app.open_url(&u, false);
            app.cmd("identity_create", "Seconda");
            t.next();
        }
        1 => {
            let ok = loaded(app, id, "Fixture Pagina 1");
            if until(t, ok, "pagina_aperta", String::new()) {
                app.extension_review(&fixture("sonda"));
                app.apply(Action::OpenPage(Tool::Extensions.page()));
            }
        }
        2 => {
            if !t.settled(12) {
                return;
            }
            shot(t, app, "estensioni_permessi.png");
            t.check(
                "permessi_spiegati_prima",
                app.exts.review.is_some() && app.exts.list.is_empty(),
                "",
            );
            install(app, &fixture("sonda"), &[&ws]);
            t.next();
        }
        3 => {
            let ok = ready(app, 1);
            if until(t, ok, "estensione_installata", app.exts.error.clone()) {
                let u = t.fixtures.url("/page1.html?sonda=1");
                t.memo.tab = app.open_url(&u, false);
            }
        }
        4 => {
            if let Some(a) = answer(app) {
                t.memo.text = a;
            }
            let v: serde_json::Value = serde_json::from_str(&t.memo.text).unwrap_or_default();
            let ok = v["esito"].is_string();
            if !ok && t.settled(12) {
                t.settle = 0;
                ask(app, t, STATE);
            }
            if until(t, ok, "script_e_servizio_in_funzione", t.memo.text.clone()) {
                let r: serde_json::Value =
                    serde_json::from_str(v["esito"].as_str().unwrap_or("")).unwrap_or_default();
                let mut works = 0;
                for (k, v) in r.as_object().into_iter().flatten() {
                    let ok = v == "ok";
                    works += usize::from(ok);
                    tracing::info!("API {k}: {v}");
                    let known = extensions::COMPATIBILITY.iter().find(|c| c.0 == k);
                    if known.is_none_or(|c| c.1 != ok) {
                        t.check(
                            &format!("compatibilita_{k}"),
                            false,
                            format!("elenco non aggiornato: {v}"),
                        );
                    }
                }
                t.check("api_funzionanti", works >= 10, format!("{works}"));
                // la scorciatoia dichiarata dall'estensione: Alt+Maiusc+9
                let _ = app.engine.debug_key(id, false, true, true, 0x39);
                install(app, &fixture("bottone"), &[&ws]);
            }
        }
        5 => {
            let ok = ready(app, 2);
            if until(t, ok, "seconda_estensione", app.exts.error.clone()) {
                let _ = app
                    .engine
                    .eval(id, "document.dispatchEvent(new Event('sonda-eventi'))");
                t.goto(30);
            }
        }
        30 => {
            if t.settled(20) {
                ask(
                    app,
                    t,
                    "document.documentElement.getAttribute('data-eventi')",
                );
                t.next();
            }
        }
        31 => {
            let Some(a) = answer(app) else {
                return;
            };
            // solo informativo: serve la finestra in primo piano
            tracing::info!("eventi della sonda: {a}");
            t.check("eventi_della_sonda", a.contains("nav"), a);
            // identita' diversa: nessuna delle due
            let other = app.feat.settings.identities[0].id.clone();
            app.apply(Action::ReopenAs {
                tab: id,
                identity: other,
                beside: false,
            });
            t.goto(6);
        }
        6 => {
            if !loaded(app, id, "Fixture Pagina 1") || !t.settled(20) {
                return;
            }
            ask(app, t, STATE);
            t.next();
        }
        7 => {
            let Some(a) = answer(app) else {
                return;
            };
            t.check("altra_identita_senza_estensioni", !a.contains("attiva"), a);
            let u = t.fixtures.url("/page2.html");
            t.memo.tab = app.open_url(&u, false);
            t.next();
        }
        8 => {
            if !loaded(app, id, "Fixture Pagina 2") || !t.settled(20) {
                return;
            }
            ask(app, t, STATE);
            t.next();
        }
        9 => {
            let Some(a) = answer(app) else {
                return;
            };
            t.check(
                "due_estensioni_insieme",
                a.contains("attiva") && a.contains("2.1"),
                a,
            );
            shot(t, app, "estensioni_pagina.png");
            // spenta: la prossima pagina non la vede piu'
            let uid = app.exts.list[1].uid.clone();
            app.cmd(&format!("ext_set|{uid}|{ws}"), "false");
            t.next();
        }
        10 => {
            if t.settled(15) {
                let _ = app.engine.reload(id);
                t.next();
            }
        }
        11 => {
            if !t.settled(40) {
                return;
            }
            ask(app, t, STATE);
            t.next();
        }
        12 => {
            let Some(a) = answer(app) else {
                return;
            };
            t.check(
                "spenta_senza_toccare_l_altra",
                a.contains("attiva") && !a.contains("2.1"),
                a,
            );
            let page = app.shell.extensions.iter().find_map(|e| page_of(&e.1));
            t.memo.tab = app.open_url(&page.unwrap_or_default(), false);
            t.next();
        }
        13 => {
            let ok = loaded(app, id, "Sonda pronta");
            if until(t, ok, "finestrella_apribile", super::title_of(app, id)) {
                app.apply(Action::OpenPage(Tool::Extensions.page()));
            }
        }
        14 => {
            if !t.settled(12) {
                return;
            }
            shot(t, app, "estensioni_elenco.png");
            let uid = app.exts.list[0].uid.clone();
            app.cmd("ext_remove", &uid);
            let u = t.fixtures.url("/page1.html");
            t.memo.tab = app.open_url(&u, false);
            t.next();
        }
        15 => {
            if !loaded(app, id, "Fixture Pagina 1") || !t.settled(25) {
                return;
            }
            let _ = app.engine.reload(id);
            t.next();
        }
        16 => {
            if !t.settled(40) {
                return;
            }
            ask(app, t, STATE);
            t.next();
        }
        17 => {
            let Some(a) = answer(app) else {
                return;
            };
            t.check("rimossa", !a.contains("attiva"), a);
            t.next();
        }
        _ => {
            t.check("no_crash", true, "");
            t.finish();
        }
    }
}
