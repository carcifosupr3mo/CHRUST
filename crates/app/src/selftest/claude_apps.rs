//! Gruppo "app_claude": Chrust si collega a una finta app Claude e a un finto Claude Code, e la
//! finta app (`app_claude_finta.py`) lo comanda con il ponte scritto nella sua configurazione.

use super::super::{BrowserApp, SelfTest, shot};
use super::until;
use crate::fixtures;
use serde_json::{Value, json};
use std::path::PathBuf;
use ui::claude::Ready;

const HOST: &str = "127.0.0.1";
const APP: &str = "app\\claude_desktop_config.json";
const CODE: &str = "code\\.claude.json";

fn dir(app: &BrowserApp) -> PathBuf {
    app.paths.root().join("finte")
}

fn config(app: &BrowserApp, file: &str) -> Value {
    let text = std::fs::read_to_string(dir(app).join(file)).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

fn run(app: &BrowserApp, calls: &Value) -> bool {
    let d = dir(app);
    let _ = std::fs::remove_file(d.join("risposte.txt"));
    let script = fixtures::find_fixture_dir().map(|f| f.join("app_claude_finta.py"));
    let errors = std::fs::File::create(d.join("errori.txt"));
    let (Some(script), Ok(errors)) = (script, errors) else {
        return false;
    };
    std::fs::write(d.join("chiamate.json"), calls.to_string()).is_ok()
        && std::process::Command::new("python")
            .arg("-I")
            .arg(script)
            .args([d.join(APP), d.join("chiamate.json"), d.join("risposte.txt")])
            .stderr(errors)
            .spawn()
            .is_ok()
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let text = std::fs::read_to_string(dir(app).join("risposte.txt")).unwrap_or_default();
    let r: Vec<String> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let starts = |i: usize, s: &str| r.get(i).is_some_and(|x| x.starts_with(s));
    let has = |i: usize, s: &str| r.get(i).is_some_and(|x| x.contains(s));
    let errors = std::fs::read_to_string(dir(app).join("errori.txt")).unwrap_or_default();
    let seen = || {
        let short: Vec<String> = r.iter().map(|x| x.chars().take(200).collect()).collect();
        format!("{short:?} {errors}")
    };
    let title = app.shell.claude.ask.as_ref().map(|a| a.title.clone());
    let asks = |s: &str| title.as_ref().is_some_and(|a| a.contains(s));
    match t.step {
        0 => {
            let d = dir(app);
            let _ = std::fs::create_dir_all(d.join("app"));
            let old = json!({"preferences": {"tema": "scuro"}});
            let _ = std::fs::write(d.join(APP), old.to_string());
            app.cmd("claude_toggle", "");
            app.shell.claude.show_options = true;
            app.cmd("claude_apps", "on");
            t.next();
        }
        1 => {
            let c = &app.shell.claude;
            let ok = !c.apps_busy && c.apps.len() == 2 && c.apps.iter().all(|a| a.1 == Ok(true));
            if ok && !t.settled(12) {
                return;
            }
            let detail = format!("{:?}", c.apps);
            if until(t, ok, "collegate_app_e_claude_code", detail) {
                shot(t, app, "app_claude_collegata.png");
                let (a, c) = (config(app, APP), config(app, CODE));
                let entry = &a["mcpServers"]["chrust"];
                t.check(
                    "configurazioni_giuste_e_resto_intatto",
                    a["preferences"]["tema"] == "scuro"
                        && entry["args"][1] == "app"
                        && entry["args"] == c["mcpServers"]["chrust"]["args"],
                    format!("{a} {c}"),
                );
            }
        }
        2 => {
            // la foto di prima si scatta su un disegno successivo: poi si chiude l'ingranaggio
            if !t.settled(10) {
                return;
            }
            app.shell.claude.show_options = false;
            fixtures::clear_notes();
            let u = t.fixtures.url("/procedura.html?elimina");
            let other = t.fixtures.url_on("altro", "/page1.html");
            let calls = json!([
                ["list_tabs", {}],
                ["open_url", {"url": u}],
                ["read_page", {}],
                ["click", {"ref": "@Elimina tutto"}],
                ["confirm_click", {"ref": "@Elimina tutto", "site": HOST, "button": "Elimina tutto", "context": "@"}],
                ["open_url", {"url": other}, "annulla"],
                ["open_url", {"url": other}],
                ["list_tabs", {}],
            ]);
            t.check("finta_app_avviata", run(app, &calls), "");
            t.next();
        }
        3 => {
            // il pannello puo' non avere un accesso suo: la domanda si deve vedere lo stesso
            app.shell.claude.ready = Ready::Login;
            let ok = asks(HOST);
            if ok && !t.settled(12) {
                return;
            }
            if until(t, ok, "sito_nuovo_chiesto_subito", seen()) {
                shot(t, app, "app_claude_permesso.png");
                t.check("niente_aperto_prima_del_si", r.len() == 1, seen());
            }
        }
        4 => {
            if t.settled(10) {
                app.cmd("agent_yes", "");
                t.next();
            }
        }
        5 => {
            if until(
                t,
                asks("Elimina tutto"),
                "conferma_chiesta_da_chrust",
                seen(),
            ) {
                t.check(
                    "dopo_il_si_apre_e_legge",
                    starts(1, "SI ") && starts(2, "SI ") && has(2, "Elimina tutto"),
                    seen(),
                );
                t.check("clic_che_cancella_fermo", starts(3, "NO "), seen());
                app.cmd("agent_no", "");
            }
        }
        6 => {
            // la prima richiesta per l'altro sito la annulla Claude; la seconda resta
            let ok = has(5, "ANNULLATA") && asks("altro.localhost");
            if until(t, ok, "annullata_da_claude", seen()) {
                t.check(
                    "un_no_non_cancella",
                    starts(4, "NO ") && !fixtures::notes().iter().any(|n| n == "eliminato"),
                    seen(),
                );
            }
        }
        7 => {
            // piu' del secondo che serve alla finta app e ai controlli della finestra
            if t.step_started.elapsed() > std::time::Duration::from_secs(2) {
                t.check(
                    "annullare_non_apre_niente",
                    asks("altro.localhost")
                        && !app.model.all_tabs().any(|x| x.url.contains("altro."))
                        && app.shell.claude.sites.len() == 1,
                    format!("{:?}", app.shell.claude.sites),
                );
                app.cmd("agent_stop", "");
                t.next();
            }
        }
        8 => {
            // subito dopo "Ferma" si rifiuta e basta
            let ok = starts(6, "NO ") && starts(7, "NO ");
            if until(t, ok, "ferma_ferma_anche_l_app", seen()) {
                app.agent_resume();
                let u = t.fixtures.url("/page2.html?nuova=1");
                let calls = json!([["list_tabs", {}], ["open_url", {"url": u}]]);
                t.check("seconda_sessione", run(app, &calls), "");
            }
        }
        9 => {
            if until(t, asks("di nuovo"), "dopo_ferma_decide_la_persona", seen()) {
                app.cmd("agent_yes", "");
            }
        }
        10 => {
            // il sito e' gia' consentito, ma che cosa sappia questa conversazione non si sa
            let ok = starts(0, "SI ") && has(0, HOST) && asks("Aprire questo indirizzo");
            if until(
                t,
                ok,
                "conversazione_nuova_chiede_prima_di_portare_dati",
                seen(),
            ) {
                app.cmd("claude_apps", "off");
            }
        }
        11 => {
            let ok = starts(1, "NO ") && title.is_none();
            if until(t, ok, "scollegare_ferma_la_richiesta_aperta", seen()) {
                t.check(
                    "indirizzo_mai_aperto",
                    !app.model.all_tabs().any(|x| x.url.contains("nuova=1")),
                    "",
                );
            }
        }
        _ => {
            let ok = !app.shell.claude.apps_busy;
            if until(t, ok, "scollegate", String::new()) {
                let (a, c) = (config(app, APP), config(app, CODE));
                t.check(
                    "voci_tolte_e_resto_intatto",
                    a["preferences"]["tema"] == "scuro"
                        && a["mcpServers"]["chrust"].is_null()
                        && c["mcpServers"]["chrust"].is_null()
                        && !app.feat.settings.claude_apps,
                    format!("{a} {c}"),
                );
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
