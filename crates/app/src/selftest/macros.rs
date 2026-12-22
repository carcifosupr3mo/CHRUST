//! Gruppo "azioni": registra 10 passaggi con gesti veri, li ripete 20 volte e verifica gli
//! arresti: elemento mancante, elemento cambiato, sito non approvato, campo segreto, conferme.

use super::super::{BrowserApp, STEP_TIMEOUT, SelfTest, nav, shot};
use super::until;
use crate::app::Phase;
use crate::fixtures;
use serde_json::{Value, json};

const TAG: u64 = 7_950;
/// Gesti da registrare: (selettore, che cosa fare).
const GESTURES: [(&str, &str); 11] = [
    ("#nome", "testo:Ada Lovelace"),
    ("#posta", "testo:ada@example.com"),
    ("#citta", "scegli:to"),
    ("#novita + span", "clic"),
    ("[value=corriere]", "clic"),
    ("#avanti", "clic"),
    ("#note", "testo:Consegna al mattino"),
    ("#altro", "clic"),
    ("#extra", "testo:Citofono 3"),
    // password: non si registra
    ("#chiave", "testo:segretissima"),
    ("#invia", "clic"),
];

fn count(what: &str) -> usize {
    fixtures::notes()
        .iter()
        .filter(|n| n.starts_with(what))
        .count()
}

fn page(app: &BrowserApp, part: &str) -> bool {
    app.model
        .active_tab()
        .is_some_and(|t| t.url.contains(part) && !t.loading && t.title == "Fixture Procedura")
}

fn send(app: &BrowserApp, tab: u64, method: &str, p: &Value) {
    let _ = app.engine.devtools(tab, method, &p.to_string(), 0);
}

/// Risultato di una ripetizione avviata.
fn outcome(app: &BrowserApp) -> Option<(bool, String)> {
    app.macros
        .outcome
        .clone()
        .filter(|_| app.macros.run.is_none())
}

fn confirming(app: &BrowserApp) -> bool {
    app.macros
        .run
        .as_ref()
        .is_some_and(|r| matches!(r.phase, Phase::Confirm(_)))
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let tab = t.memo.tab;
    let id = app
        .macros
        .list
        .first()
        .map(|m| m.id.clone())
        .unwrap_or_default();
    let start = |app: &mut BrowserApp, times: u32| {
        app.macros.outcome = None;
        let mut form = serde_json::Map::new();
        form.insert("arg".into(), json!(id));
        form.insert(format!("times:{id}"), json!(times.to_string()));
        app.cmd("macro_run", &Value::Object(form).to_string());
    };
    match t.step {
        0 => {
            nav(app, &t.fixtures.url("/procedura.html"));
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            if until(
                t,
                page(app, "/procedura.html"),
                "pagina_pronta",
                String::new(),
            ) {
                app.cmd("macro_record", "");
                t.check(
                    "registrazione_avviata",
                    app.shell.run_bar.is_some() || t.settle == 0,
                    "",
                );
                t.memo.cold = (0, 0);
            }
        }
        // gesti veri, uno alla volta: posizione, clic, testo
        2 => {
            let i = t.memo.cold.0 as usize;
            let Some((css, act)) = GESTURES.get(i).copied() else {
                t.goto(4);
                return;
            };
            if !t.settled(6) || app.model.tab(tab).is_none_or(|x| x.loading) {
                return;
            }
            let js = if let Some(v) = act.strip_prefix("scegli:") {
                // il menu a tendina si apre fuori dalla pagina: si usa la tastiera
                format!(
                    "(()=>{{const e=document.querySelector({css:?});e.focus();return {{fuoco:{v:?}}}}})()"
                )
            } else {
                format!(
                    "(()=>{{const e=document.querySelector({css:?});if(!e)return null;const r=e.getBoundingClientRect();return r.width?[r.x+r.width/2,r.y+r.height/2]:null}})()"
                )
            };
            let _ = app.engine.eval_cb(tab, &js, TAG);
            t.next();
        }
        3 => {
            let Some(k) = app.res.evals.iter().rposition(|e| e.1 == TAG) else {
                if t.step_started.elapsed() > STEP_TIMEOUT {
                    until(t, false, "posizione_di_un_elemento", String::new());
                }
                return;
            };
            let at: Value = serde_json::from_str(&app.res.evals.remove(k).2).unwrap_or_default();
            let i = t.memo.cold.0 as usize;
            if at.is_null() {
                // non c'e' ancora: la pagina lo mostra tra poco
                t.memo.cold.1 += 1;
                if t.memo.cold.1 > 100 {
                    until(t, false, "elemento_da_registrare", GESTURES[i].0.into());
                    t.finish();
                    return;
                }
                t.goto(2);
                return;
            }
            let act = GESTURES[i].1;
            if act.starts_with("scegli:") {
                for kind in ["keyDown", "keyUp"] {
                    send(
                        app,
                        tab,
                        "Input.dispatchKeyEvent",
                        &json!({"type": kind, "key": "ArrowDown", "code": "ArrowDown", "windowsVirtualKeyCode": 40}),
                    );
                }
            } else {
                for kind in ["mousePressed", "mouseReleased"] {
                    send(
                        app,
                        tab,
                        "Input.dispatchMouseEvent",
                        &json!({"type": kind, "x": at[0], "y": at[1], "button": "left", "clickCount": 1}),
                    );
                }
                if let Some(text) = act.strip_prefix("testo:") {
                    send(app, tab, "Input.insertText", &json!({ "text": text }));
                }
            }
            t.memo.cold = (t.memo.cold.0 + 1, 0);
            t.goto(2);
        }
        4 => {
            let ok = count("ricevuto") == 1 && page(app, "fine=1");
            if until(
                t,
                ok,
                "modulo_inviato_registrando",
                format!("{:?}", fixtures::notes()),
            ) {
                app.cmd("macro_stop", "");
            }
        }
        5 => {
            let steps = app
                .macros
                .list
                .first()
                .map(|m| m.steps.clone())
                .unwrap_or_default();
            let kinds: Vec<&str> = steps.iter().map(|s| s.kind.as_str()).collect();
            t.check(
                "dieci_gesti_registrati_e_la_password_no",
                kinds
                    == [
                        "scrivi", "scrivi", "scegli", "spunta", "spunta", "clic", "scrivi", "clic",
                        "scrivi", "tu", "clic",
                    ],
                format!("{kinds:?}"),
            );
            t.check(
                "nessuna_password_salvata",
                !steps.iter().any(|s| s.value.contains("segretissima")),
                "",
            );
            t.check(
                "invio_e_pagina_nuova_riconosciuti",
                steps.last().is_some_and(|s| s.send && s.nav)
                    && steps.get(5).is_some_and(|s| s.nav && !s.send),
                "",
            );
            let raw = std::fs::read(app.paths.root().join("procedure.bin")).unwrap_or_default();
            t.check(
                "file_cifrato",
                !raw.is_empty() && !String::from_utf8_lossy(&raw).contains("Lovelace"),
                format!("{} byte", raw.len()),
            );
            // il passaggio "tocca a te" si toglie; il nome diventa una variabile
            app.cmd("macro_step_del", "9");
            app.cmd("macro_step_var", "0");
            let m = &app.macros.list[0];
            t.check(
                "passaggi_modificabili_e_variabili",
                m.steps.len() == 10
                    && m.steps[0].value == "{{testo1}}"
                    && m.vars == [("testo1".to_string(), "Ada Lovelace".to_string())],
                "",
            );
            fixtures::clear_notes();
            t.next();
        }
        6 => {
            if t.settle == 6 {
                shot(t, app, "azioni.png");
            }
            if !t.settled(12) {
                return;
            }
            // senza la password la pagina accetta lo stesso: `?senza` la toglie
            start(app, 1);
            t.next();
        }
        7 => {
            if confirming(app) && t.settle < 100 {
                t.settle = 100;
                shot(t, app, "azioni_conferma.png");
                t.memo.numbers = vec![count("ricevuto") as f64];
            }
            if t.settle >= 100 {
                t.settle += 1;
            }
            if t.settle < 130 {
                if t.step_started.elapsed() > STEP_TIMEOUT {
                    until(t, false, "chiede_conferma", format!("{:?}", outcome(app)));
                }
                return;
            }
            t.check(
                "prima_di_inviare_chiede_e_aspetta",
                confirming(app) && count("ricevuto") == 0,
                "",
            );
            t.check(
                "ferma_sempre_in_vista",
                app.shell
                    .run_bar
                    .as_ref()
                    .is_some_and(|b| b.stop == "Ferma"),
                "",
            );
            // con la domanda aperta la scheda passa a un'altra pagina dello stesso sito
            let tab = app.macros.run.as_ref().map_or(0, |r| r.tab);
            let to = t.fixtures.url("/procedura.html?altra#due");
            let _ = app.engine.load_url(tab, &to);
            t.goto(70);
        }
        70 => {
            let tab = app.macros.run.as_ref().map_or(0, |r| r.tab);
            let there = app
                .model
                .tab(tab)
                .is_some_and(|x| x.url.contains("?altra") && !x.loading);
            if !there || !t.settled(20) {
                if t.step_started.elapsed() > STEP_TIMEOUT {
                    until(
                        t,
                        false,
                        "altra_pagina_con_la_domanda_aperta",
                        String::new(),
                    );
                    t.finish();
                }
                return;
            }
            app.cmd("macro_confirm", "");
            t.check(
                "la_conferma_vale_solo_per_quella_pagina",
                app.macros
                    .run
                    .as_ref()
                    .is_some_and(|r| r.phase == Phase::Look),
                "",
            );
            t.goto(71);
        }
        71 => {
            if !t.settled(40) {
                return;
            }
            t.check(
                "si_richiede_prima_di_premere",
                count("ricevuto") == 0 && confirming(app),
                format!("{:?}", outcome(app)),
            );
            app.cmd("macro_stop", "");
            t.check(
                "fermata_senza_inviare",
                outcome(app).is_some_and(|o| !o.0) && count("ricevuto") == 0,
                "",
            );
            start(app, 20);
            t.memo.numbers = vec![t.step_started.elapsed().as_secs_f64()];
            t.goto(8);
        }
        // 20 ripetizioni: la conferma la da' il selftest, come farebbe l'utente
        8 => {
            if confirming(app) {
                app.cmd("macro_confirm", "");
            }
            let end = outcome(app);
            if end.is_none() && t.step_started.elapsed().as_secs() < 90 {
                return;
            }
            let good = fixtures::notes()
                .iter()
                .filter(|n| {
                    *n == "ricevuto Ada Lovelace|ada@example.com|to|true|corriere|Consegna al mattino|Citofono 3"
                })
                .count();
            t.check(
                "venti_su_venti",
                good == 20 && count("ricevuto") == 20 && end.as_ref().is_some_and(|e| e.0),
                format!(
                    "{good} giuste in {} s, {end:?}",
                    t.step_started.elapsed().as_secs()
                ),
            );
            fixtures::clear_notes();
            // un pulsante sparisce: ne resta uno simile, che non va premuto
            app.macros.list[0].start = t.fixtures.url("/procedura.html?manca");
            start(app, 1);
            t.next();
        }
        9 => {
            let end = outcome(app);
            if until(t, end.is_some(), "si_ferma_se_manca", String::new()) {
                let (ok, text) = end.unwrap_or_default();
                t.check(
                    "spiega_dove_e_perche",
                    !ok && text.contains("passaggio 6") && text.contains("non c'e'"),
                    text,
                );
                t.check("nessun_tentativo_a_caso", count("simile") == 0, "");
                app.macros.list[0].start = t.fixtures.url("/procedura.html?segreto");
                start(app, 1);
            }
        }
        10 => {
            let end = outcome(app);
            if until(
                t,
                end.is_some(),
                "si_ferma_su_un_campo_segreto",
                String::new(),
            ) {
                let (ok, text) = end.unwrap_or_default();
                t.check(
                    "mai_scrivere_in_una_password",
                    !ok && text.contains("password") && count("scritto") == 0,
                    text,
                );
                app.macros.list[0].start = t.fixtures.url("/procedura.html?fuori");
                start(app, 1);
            }
        }
        11 => {
            let end = outcome(app);
            if until(
                t,
                end.is_some(),
                "si_ferma_fuori_dai_siti_approvati",
                String::new(),
            ) {
                let (ok, text) = end.unwrap_or_default();
                t.check(
                    "dice_quale_sito",
                    !ok && text.contains("siti approvati (altro.localhost)"),
                    text,
                );
                app.macros.list[0].start = t.fixtures.url("/procedura.html?elimina");
                start(app, 1);
            }
        }
        12 => {
            // il pulsante "Avanti" ora si chiama "Elimina": cambiato, non si preme
            let end = outcome(app);
            if until(
                t,
                end.is_some(),
                "si_ferma_se_il_pulsante_e_cambiato",
                String::new(),
            ) {
                let (ok, text) = end.unwrap_or_default();
                t.check(
                    "dice_come_e_cambiato",
                    !ok && text.contains("Elimina tutto") && count("eliminato") == 0,
                    text,
                );
                // la registrazione su un sito non approvato resta in silenzio
                app.macros.list[0].start = t.fixtures.url("/procedura.html");
                app.settings_set("macros", "false");
                start(app, 1);
                t.check("spento_non_parte", app.macros.run.is_none(), "");
                app.settings_set("macros", "true");
                start(app, 1);
                app.apply(ui::Action::NewTab);
            }
        }
        13 => {
            if !t.settled(40) {
                return;
            }
            let run = app.macros.run.as_ref();
            t.check(
                "in_pausa_se_la_scheda_non_si_vede",
                run.is_some_and(|r| r.i == 0 && r.phase == Phase::Open)
                    && app
                        .shell
                        .run_bar
                        .as_ref()
                        .is_some_and(|b| b.text.contains("in pausa")),
                format!("{:?}", run.map(|r| (r.i, r.phase.clone()))),
            );
            let tab = run.map_or(0, |r| r.tab);
            app.apply(ui::Action::CloseTab(tab));
            t.next();
        }
        _ => {
            if until(
                t,
                app.macros.run.is_none(),
                "chiudere_la_scheda_ferma_tutto",
                String::new(),
            ) {
                app.macros.list.clear();
                app.load_macros();
                t.check(
                    "procedure_rilette_dal_disco",
                    app.macros.list.len() == 1 && app.macros.list[0].steps.len() == 10,
                    app.macros.error.clone(),
                );
                t.finish();
            }
        }
    }
}
