//! Gruppo "regole": i siti di lavoro si aprono sempre con l'identita' Lavoro, senza interventi.

use super::super::{Action, BrowserApp, SelfTest, nav, shot};
use super::{loaded, until};
use serde_json::json;
use ui::model::Tool;

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let (a, b) = (t.memo.tab, t.memo.other);
    let work = app
        .model
        .identities
        .first()
        .map(|i| i.id.clone())
        .unwrap_or_default();
    match t.step {
        0 => {
            app.cmd("identity_create", "Lavoro");
            let id = app.model.identities[0].id.clone();
            app.debug_rule(
                json!({"name": "Siti di lavoro", "domains": "s1.localhost", "do_identity": id}),
            );
            app.debug_rule(json!({"name": "Prova", "domains": "s2.localhost", "do_mute": "true", "trial": "true"}));
            app.debug_rule(json!({"name": "Silenzio", "domains": "s2.localhost", "do_awake": "true", "do_mute": "true"}));
            let folder = app.paths.root().join("spostati").display().to_string();
            app.debug_rule(
                json!({"name": "Pagine", "event": "download", "ext": "html", "do_folder": folder}),
            );
            app.debug_rule(
                json!({"name": "Rete", "event": "download", "do_folder": "\\\\server\\x"}),
            );
            t.check(
                "regole_salvate_e_pericolose_rifiutate",
                app.auto.rules.len() == 4,
                format!("{}", app.auto.rules.len()),
            );
            // sito scritto nella barra: la pagina nasce gia' con l'identita' giusta
            let u = t.fixtures.url_on("s1", "/cookie.html");
            nav(app, &u);
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            let ok =
                loaded(app, a, "Fixture Cookie") && app.engine.profile_of(a) == Some(work.as_str());
            let detail = format!("{:?}", app.engine.profile_of(a));
            if until(t, ok, "sito_di_lavoro_con_identita_lavoro", detail) {
                let u = t.fixtures.url("/link.html");
                t.memo.other = app.open_url(&u, false);
            }
        }
        2 => {
            let ok = loaded(app, b, "Fixture Link");
            if ok && !t.settled(8) {
                return;
            }
            if until(t, ok, "pagina_personale", String::new()) {
                let _ = app
                    .engine
                    .eval(b, "document.getElementById('lavoro').click()");
            }
        }
        3 => {
            let new = app.model.active;
            let ok = new != b
                && new != a
                && loaded(app, new, "Fixture Cookie")
                && app.engine.profile_of(new) == Some(work.as_str());
            if until(t, ok, "link_verso_il_lavoro_cambia_identita", String::new()) {
                t.check(
                    "la_pagina_di_partenza_resta",
                    loaded(app, b, "Fixture Link")
                        && app.engine.profile_of(b) != Some(work.as_str()),
                    "",
                );
                let u = t.fixtures.url_on("s2", "/page1.html");
                t.memo.temp = app.open_url(&u, false);
            }
        }
        4 => {
            let c = t.memo.temp;
            let ok = loaded(app, c, "Fixture Pagina 1")
                && app.model.tab(c).is_some_and(|x| x.muted)
                && app.res.cfg.whitelist.iter().any(|h| h == "s2.localhost");
            if until(t, ok, "silenzia_e_non_ibernare", String::new()) {
                let log = &app.auto.log;
                let tried = log
                    .iter()
                    .any(|l| l.1 == "Prova" && l.3.contains("in prova"));
                let why = log
                    .iter()
                    .any(|l| l.1 == "Siti di lavoro" && l.2.contains("s1.localhost"));
                t.check("registro_con_il_perche", tried && why, format!("{log:?}"));
                app.rules_command_test("rule_try", &json!({"try_url": "http://s1.localhost/x"}));
                app.apply(Action::OpenPage(Tool::Rules.page()));
            }
        }
        5 => {
            if !t.settled(12) {
                return;
            }
            shot(t, app, "regole_pagina.png");
            app.cmd("rule_new", "");
            t.next();
        }
        6 => {
            if !t.settled(12) {
                return;
            }
            shot(t, app, "regole_editor.png");
            app.cmd("rule_cancel", "");
            app.engine.set_ask_download_path(false);
            let u = t.fixtures.url("/dl/page2.html");
            app.open_url(&u, false);
            t.next();
        }
        7 => {
            let to = app.paths.root().join("spostati").join("page2.html");
            let listed = app
                .lib
                .data
                .downloads
                .iter()
                .any(|d| d.state == "done" && d.path == to.display().to_string());
            let ok = to.is_file() && listed;
            if until(
                t,
                ok,
                "download_spostato_dalla_regola",
                to.display().to_string(),
            ) {
                // spente: nessun effetto
                app.settings_set("rules", "false");
                let u = t.fixtures.url_on("s1", "/page1.html");
                t.memo.tab = app.open_url(&u, false);
            }
        }
        _ => {
            let ok = loaded(app, a, "Fixture Pagina 1");
            if until(t, ok, "regole_spente", String::new()) {
                let p = app.engine.profile_of(a).map(str::to_string);
                t.check(
                    "spente_non_cambiano_identita",
                    p.as_deref() != Some(work.as_str()),
                    format!("{p:?}"),
                );
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
