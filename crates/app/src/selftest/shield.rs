//! Gruppo "scudo": una pagina di accesso su un dominio che ne imita un altro resta coperta, con
//! motivo e confronto; i siti veri e quelli approvati si aprono come sempre.
//!
//! I domini di prova sono `<dominio>.localhost`, che il motore risolve sul PC.

use super::super::{BrowserApp, SelfTest, nav, shot};
use super::until;
use crate::fixtures;

const TITLE: &str = "Fixture Login";

fn ready(app: &BrowserApp, host: &str) -> bool {
    app.model
        .active_tab()
        .is_some_and(|t| !t.loading && t.url.contains(host) && t.title == TITLE)
}

fn go(t: &SelfTest, app: &mut BrowserApp, host: &str) {
    nav(app, &t.fixtures.url_on(host, "/login.html"));
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let tab = app.model.active;
    let bar = format!("shield{tab}");
    let fraud = app.shell.frauds.get(&tab).cloned();
    match t.step {
        0 => {
            app.apply(ui::Action::VaultCreate("Scudo-Prova-2026!".into()));
            // un uso normale: qualche pagina in cronologia
            app.query(
                |db| {
                    for i in 0..40 {
                        db.history_visit(&format!("https://sito{i}.example/"), "Sito", 1000 + i)?;
                    }
                    Ok(())
                },
                |_, ()| {},
            );
            t.next();
        }
        1 => {
            // la chiave si calcola su un altro thread: la voce si aggiunge ad archivio aperto
            if app.lib.vault_count() == Some(0) {
                app.apply(ui::Action::VaultAdd {
                    name: "PayPal".into(),
                    url: "https://www.paypal.com/signin".into(),
                    username: "io@example.com".into(),
                    password: "x-Finta-1".into(),
                    note: String::new(),
                });
            }
            let ok = app.shield.known == ["paypal.com"];
            if until(
                t,
                ok,
                "impara_i_siti_dall_archivio",
                format!("{:?}", app.shield.known),
            ) {
                let raw = std::fs::read(app.paths.root().join("siti.bin")).unwrap_or_default();
                t.check(
                    "elenco_cifrato_sul_disco",
                    !raw.is_empty() && !String::from_utf8_lossy(&raw).contains("paypal"),
                    "",
                );
                // da bloccato lo scudo continua a sapere quali sono i siti veri
                app.apply(ui::Action::VaultLock);
                fixtures::take_hits();
                go(t, app, "paypa1.com");
            }
        }
        2 => {
            if until(t, fraud.is_some(), "imitazione_riconosciuta", String::new()) {
                let f = fraud.unwrap_or_default();
                t.check(
                    "confronto_con_il_sito_vero",
                    f.host == "paypa1.com" && f.real == "paypal.com" && !f.reasons.is_empty(),
                    format!("{f:?}"),
                );
            }
        }
        3 => {
            if t.settle == 10 {
                shot(t, app, "scudo.png");
            }
            if !t.settled(16) {
                return;
            }
            t.check(
                "pagina_coperta",
                app.engine.has_tab(tab) && !app.engine.is_visible(tab),
                "",
            );
            // solo pagine del server di prova: lo scudo non chiede niente a nessuno
            let hits = fixtures::take_hits();
            t.check(
                "nessuna_richiesta_in_piu",
                hits.iter()
                    .all(|h| h.starts_with("/login.html") || h.contains("favicon")),
                format!("{hits:?}"),
            );
            app.cmd("shield_trust", &tab.to_string());
            t.next();
        }
        4 => {
            let ok = fraud.is_none() && app.engine.is_visible(tab);
            if until(t, ok, "approvato_si_vede", String::new()) {
                go(t, app, "paypa1.com");
                t.settle = 0;
            }
        }
        5 => {
            if !ready(app, "paypa1.com") || !t.settled(50) {
                return;
            }
            t.check("approvato_non_avvisa_piu", fraud.is_none(), "");
            go(t, app, "www.paypal.com");
            t.next();
        }
        6 => {
            if !ready(app, "www.paypal.com") || !t.settled(50) {
                return;
            }
            t.check(
                "sito_vero_senza_avvisi",
                fraud.is_none() && !app.shell.has_info_bar(&bar),
                "",
            );
            go(t, app, "nuovo-negozio.com");
            t.next();
        }
        7 => {
            let ok = app.shell.has_info_bar(&bar);
            if until(t, ok, "prima_volta_solo_un_avviso", String::new()) {
                t.check(
                    "senza_coprire_la_pagina",
                    fraud.is_none() && app.engine.is_visible(tab),
                    "",
                );
                app.settings_set("fraud_shield", "false");
                go(t, app, "secure-paypal.net");
            }
        }
        8 => {
            if !ready(app, "secure-paypal.net") || !t.settled(50) {
                return;
            }
            t.check("spento_non_avvisa", fraud.is_none(), "");
            app.settings_set("fraud_shield", "true");
            // arrivando da un'altra pagina, "Torna indietro" ci riporta li'
            nav(app, &t.fixtures.url("/page1.html"));
            t.next();
        }
        9 => {
            let ok = app
                .model
                .active_tab()
                .is_some_and(|x| x.url.ends_with("/page1.html") && !x.loading);
            if until(t, ok, "pagina_di_partenza", String::new()) {
                let to = t.fixtures.url_on("paypal.com.verifica.net", "/login.html");
                let _ = app.engine.load_url(tab, &to);
            }
        }
        10 => {
            if until(
                t,
                fraud.is_some(),
                "nome_vero_nel_posto_sbagliato",
                String::new(),
            ) {
                app.cmd("shield_back", &tab.to_string());
            }
        }
        // una pagina che fa di tutto per non farsi scoprire: messaggi bloccati, password in un
        // riquadro nascosto dentro la pagina e comparsa solo dopo
        11 => {
            let back = app
                .model
                .active_tab()
                .is_some_and(|x| x.url.ends_with("/page1.html"));
            if until(t, fraud.is_none() && back, "torna_indietro", String::new()) {
                let to = t.fixtures.url_on("paypal-verifica.com", "/truffa.html");
                let _ = app.engine.load_url(tab, &to);
                t.memo.numbers = vec![0.0];
            }
        }
        12 => {
            // coperta dal primo momento, e poi sempre
            if fraud.is_some() {
                t.memo.numbers[0] += 1.0;
            } else if t.memo.numbers[0] > 0.0 {
                t.check("mai_scoperta_dalla_pagina", false, "");
                t.finish();
                return;
            }
            if t.step_started.elapsed().as_secs() < 5 {
                return;
            }
            let loaded = app
                .model
                .active_tab()
                .is_some_and(|x| x.url.contains("/truffa.html"));
            t.check(
                "mai_scoperta_dalla_pagina",
                loaded && t.memo.numbers[0] > 20.0 && !app.engine.is_visible(tab),
                format!("{:?}", t.memo.numbers),
            );
            app.cmd("shield_back", &tab.to_string());
            t.next();
        }
        _ => {
            let detail = app.model.active_tab().map_or(String::new(), |x| {
                format!("{} {:?} {}", x.url, x.nav_history, x.nav_idx)
            });
            let ok = fraud.is_none()
                && app
                    .model
                    .active_tab()
                    .is_some_and(|x| x.url.ends_with("/page1.html"));
            if until(t, ok, "torna_indietro_ancora", detail) {
                t.finish();
            }
        }
    }
}
