//! Gruppo "identita": due account dello stesso sito affiancati, identita' temporanee, accessi
//! conservati al cambio di workspace.

use super::super::{Action, BrowserApp, SelfTest, TabId, nav, shot};
use super::{loaded, until};

const TITLE: &str = "Fixture Cookie";

/// Cookie visti dalla pagina, chiesti con `eval_cb` e letti quando arriva la risposta.
fn cookies(app: &mut BrowserApp, id: TabId) -> Option<String> {
    let i = app.res.evals.iter().position(|(t, _, _)| *t == id)?;
    Some(app.res.evals.remove(i).2)
}

fn ask_cookies(app: &BrowserApp, id: TabId) {
    let _ = app.engine.eval_cb(id, "document.cookie", 1);
}

fn identity_of(app: &BrowserApp, id: TabId) -> String {
    app.model
        .tab(id)
        .map(|t| t.identity.clone())
        .unwrap_or_default()
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let page = t.fixtures.url("/cookie.html");
    let (a, b) = (t.memo.tab, t.memo.other);
    match t.step {
        0 => {
            app.cmd("identity_create", "Lavoro");
            nav(app, &page);
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            if until(t, loaded(app, a, TITLE), "prima_scheda", String::new()) {
                // cookie di sessione, senza scadenza: come molti accessi
                let _ = app.engine.eval(a, "document.cookie='conto=personale'");
                let work = app.model.identities[0].id.clone();
                app.apply(Action::ReopenAs {
                    tab: a,
                    identity: work,
                    beside: true,
                });
                t.memo.other = app.model.tabs.last().map_or(0, |x| x.id);
            }
        }
        2 => {
            let ok = loaded(app, b, TITLE) && app.engine.is_visible(a) && app.engine.is_visible(b);
            if ok && !t.settled(10) {
                return;
            }
            let detail = format!("{:?}", app.engine.profile_of(b));
            if until(t, ok, "due_identita_affiancate", detail) {
                let _ = app.engine.eval(b, "document.cookie='conto=lavoro'");
                ask_cookies(app, a);
                ask_cookies(app, b);
            }
        }
        3 => {
            if app.res.evals.len() < 2 {
                until(t, false, "cookie_separati", "nessuna risposta".into());
                return;
            }
            let (ca, cb) = (cookies(app, a), cookies(app, b));
            let has = |c: &Option<String>, v: &str| c.as_deref().is_some_and(|c| c.contains(v));
            t.check(
                "cookie_separati",
                has(&ca, "conto=personale")
                    && !has(&ca, "lavoro")
                    && has(&cb, "conto=lavoro")
                    && !has(&cb, "personale"),
                format!("{ca:?} {cb:?}"),
            );
            shot(t, app, "identita_affiancate.png");
            // il collegamento aperto dalla scheda di lavoro resta nell'identita' di lavoro
            let _ = app.engine.eval(b, "window.open('/page1.html','_blank')");
            t.next();
        }
        4 => {
            let new = app.model.active;
            let ok = new != a && new != b && loaded(app, new, "Fixture Pagina 1");
            let same = identity_of(app, new) == identity_of(app, b);
            if until(t, ok && same, "i_link_ereditano_l_identita", String::new()) {
                app.apply(Action::CloseTab(new));
                app.apply(Action::ReopenAs {
                    tab: b,
                    identity: "new".into(),
                    beside: true,
                });
                t.memo.temp = app.model.tabs.last().map_or(0, |x| x.id);
            }
        }
        5 => {
            let tmp = t.memo.temp;
            let ok = loaded(app, tmp, TITLE);
            if until(t, ok, "identita_temporanea_aperta", identity_of(app, tmp)) {
                let _ = app
                    .engine
                    .eval(tmp, "document.cookie='segreto=1;max-age=99999'");
                ask_cookies(app, tmp);
                app.save_session();
            }
        }
        6 => {
            let tmp = t.memo.temp;
            let Some(c) = cookies(app, tmp) else {
                until(t, false, "temporanea_isolata", "nessuna risposta".into());
                return;
            };
            t.check(
                "temporanea_isolata",
                c.contains("segreto") && !c.contains("conto"),
                c,
            );
            let session =
                std::fs::read_to_string(app.paths.root().join("session.json")).unwrap_or_default();
            t.check(
                "temporanea_mai_nella_sessione",
                session.contains("cookie.html")
                    && !session.contains("tmp-")
                    && session.contains(&identity_of(app, b)),
                "",
            );
            t.memo.text = identity_of(app, tmp);
            app.apply(Action::CloseTab(tmp));
            let gone = app.model.identities.iter().all(|i| i.id != t.memo.text);
            t.check(
                "temporanea_sparisce_alla_chiusura",
                gone && !app
                    .model
                    .closed
                    .iter()
                    .any(|c| c.tab.identity == t.memo.text),
                "",
            );
            t.next();
        }
        7 => {
            if !t.settled(25) {
                return;
            }
            let dir = app
                .paths
                .profile_dir("Personale")
                .join("EBWebView")
                .join(&t.memo.text);
            t.check(
                "temporanea_non_lascia_cartelle",
                !dir.exists(),
                dir.display().to_string(),
            );
            // cambio di workspace e ritorno: i cookie senza scadenza ci sono ancora
            app.apply(Action::NewWorkspace);
            t.next();
        }
        8 => {
            if !t.settled(25) {
                return;
            }
            let kept: Vec<_> = app
                .keepers
                .iter()
                .filter_map(|k| app.engine.profile_of(*k).map(str::to_string))
                .collect();
            let frozen = app.keepers.iter().all(|k| app.engine.is_frozen(*k));
            t.check(
                "una_pagina_ferma_per_profilo",
                kept.len() == 2 && frozen,
                format!("{kept:?} ferme={frozen}"),
            );
            app.apply(Action::WorkspaceNth(1));
            app.apply(Action::Activate(a));
            app.model.open_in_split(b);
            t.next();
        }
        9 => {
            let ok = loaded(app, a, TITLE) && loaded(app, b, TITLE);
            if ok && !t.settled(15) {
                return;
            }
            if until(t, ok, "ritorno_nel_workspace", String::new()) {
                app.res.evals.clear();
                ask_cookies(app, a);
                ask_cookies(app, b);
            }
        }
        10 => {
            if app.res.evals.len() < 2 {
                until(t, false, "accessi_di_sessione_conservati", String::new());
                return;
            }
            let (ca, cb) = (cookies(app, a), cookies(app, b));
            t.check(
                "accessi_di_sessione_conservati",
                ca.as_deref().is_some_and(|c| c.contains("personale"))
                    && cb.as_deref().is_some_and(|c| c.contains("lavoro")),
                format!("{ca:?} {cb:?}"),
            );
            // riapertura al posto: stessa pagina, altro account
            app.apply(Action::ReopenAs {
                tab: b,
                identity: String::new(),
                beside: false,
            });
            t.next();
        }
        11 => {
            let ok = loaded(app, b, TITLE) && identity_of(app, b).is_empty();
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "riapri_come_workspace", String::new()) {
                app.res.evals.clear();
                ask_cookies(app, b);
            }
        }
        12 => {
            let Some(c) = cookies(app, b) else {
                until(t, false, "riapri_come_cambia_account", String::new());
                return;
            };
            t.check("riapri_come_cambia_account", c.contains("personale"), c);
            let work = app.model.identities[0].id.clone();
            app.apply(Action::ReopenAs {
                tab: b,
                identity: work,
                beside: false,
            });
            t.next();
        }
        13 => {
            let ok = loaded(app, b, TITLE) && !identity_of(app, b).is_empty();
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "di_nuovo_identita_lavoro", String::new()) {
                let id = identity_of(app, b);
                let data = app.identity_data(&id);
                t.check("dati_dell_identita_sul_disco", data.is_dir(), "");
                // senza una sua scheda viva i cookie non si possono eliminare: si dice, e
                // l'identita' resta invece di sparire lasciandoli sul disco
                app.engine.close_tab(b);
                app.cmd("identity_delete", &id);
                t.check(
                    "eliminazione_a_meta_rifiutata",
                    !app.model.identities.is_empty() && data.is_dir() && app.shell.notice.is_some(),
                    "",
                );
                t.memo.text = id;
                app.apply(Action::Recover(b));
            }
        }
        14 => {
            if !app.engine.has_tab(b) || !t.settled(25) {
                return;
            }
            let id = t.memo.text.clone();
            app.cmd("identity_delete", &id);
            t.check(
                "eliminare_un_identita_chiude_le_sue_schede",
                app.model.identities.is_empty() && app.model.tab(b).is_none(),
                "",
            );
            t.next();
        }
        15 => {
            let id = t.memo.text.clone();
            let left = std::fs::read_dir(app.identity_data(&id).join("Network"))
                .is_ok_and(|d| d.count() > 0);
            until(t, !left, "cookie_eliminati_dal_disco", String::new());
        }
        _ => {
            if t.settled(20) {
                let alive = app.engine.has_tab(a) || app.model.tab(a).is_some();
                t.check("le_altre_schede_restano", alive, "");
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
