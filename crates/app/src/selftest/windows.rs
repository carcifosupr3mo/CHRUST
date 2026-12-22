//! Gruppo "finestre": una seconda finestra vera (altro processo) vede e modifica le stesse
//! schede, e un gruppo con nome resta salvato quando si chiude.

use super::super::{Action, BrowserApp, SelfTest, shot};
use super::until;
use std::time::Duration;
use ui::model::Tool;

const GROUP: &str = "Ufficio";

fn on_disk(app: &BrowserApp) -> String {
    std::fs::read_to_string(app.paths.root().join("session.json")).unwrap_or_default()
}

fn has(app: &BrowserApp, page: &str) -> bool {
    app.model.tabs.iter().any(|t| t.url.ends_with(page))
}

fn kill_children(app: &mut BrowserApp) {
    for c in &mut app.detached {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn shot_child(t: &mut SelfTest, app: &BrowserApp, name: &str) {
    let win = app
        .detached
        .last()
        .map(std::process::Child::id)
        .and_then(crate::winstyle::visible_window_of);
    let ok =
        win.is_some_and(|h| engine::capture::capture_window_png(h, &t.shots.join(name)).is_ok());
    t.check(&format!("screenshot_{name}"), ok, "");
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    match t.step {
        0 => {
            app.load_shared();
            // un workspace non in uso, con le sue schede
            let ws = app.model.add_workspace("Lavoro", [21, 128, 61]);
            app.save_workspaces();
            for i in 0..3 {
                let u = t.fixtures.url_on(&format!("lavoro{i}"), "/page1.html");
                app.model.insert_shared(&ws, &u, Some(""));
            }
            for i in 0..4 {
                let u = t.fixtures.url_on(&format!("ufficio{i}"), "/page1.html");
                let id = app.open_url(&u, true);
                app.model.set_group(id, GROUP);
            }
            let w = t.fixtures.url("/page2.html");
            let opened = app.open_new_window(&w, None);
            t.check("seconda_finestra_avviata", opened, "");
            t.next();
        }
        1 => {
            // la scheda aperta nella seconda finestra compare anche qui, da sola
            let ok = has(app, "/page2.html");
            if until(t, ok, "scheda_aperta_altrove_visibile_qui", String::new()) {
                let doc = on_disk(app);
                let kept = (0..3).all(|i| doc.contains(&format!("lavoro{i}")))
                    && (0..4).all(|i| doc.contains(&format!("ufficio{i}")));
                t.check("la_seconda_finestra_non_cancella_niente", kept, "");
                t.check(
                    "la_scheda_in_uso_qui_non_cambia",
                    app.model
                        .active_tab()
                        .is_some_and(|x| !x.url.ends_with("/page2.html")),
                    "",
                );
            }
        }
        2 => {
            // modifiche fatte qui: nome del gruppo, titolo scelto, una scheda chiusa
            if t.step_started.elapsed() < Duration::from_secs(4) {
                return;
            }
            app.apply(Action::RenameGroup {
                from: GROUP.into(),
                to: "Ufficio Nord".into(),
            });
            let ids: Vec<_> = app
                .model
                .tabs
                .iter()
                .filter(|x| x.group == "Ufficio Nord")
                .map(|x| x.id)
                .collect();
            t.check(
                "gruppo_rinominato",
                ids.len() == 4,
                format!("{}", ids.len()),
            );
            app.cmd("tab_rename", &format!("{}\tScheda col mio nome", ids[0]));
            app.apply(Action::CloseTab(ids[3]));
            app.save_session();
            t.next();
        }
        3 => {
            if t.step_started.elapsed() < Duration::from_secs(3) {
                return;
            }
            shot_child(t, app, "finestre_seconda.png");
            shot(t, app, "finestre_prima.png");
            t.next();
        }
        4 => {
            if !t.settled(10) {
                return;
            }
            // la seconda finestra finisce all'improvviso: le sue schede restano
            kill_children(app);
            app.save_session();
            let doc = on_disk(app);
            t.check(
                "schede_salve_se_una_finestra_finisce",
                doc.contains("/page2.html") && doc.contains("ufficio0") && doc.contains("lavoro2"),
                "",
            );
            // chiudere il gruppo non lo cancella
            let ids: Vec<_> = app
                .model
                .tabs
                .iter()
                .filter(|x| x.group == "Ufficio Nord")
                .map(|x| x.id)
                .collect();
            for id in ids {
                app.apply(Action::CloseTab(id));
            }
            app.save_session();
            let closed = app.model.closed_groups();
            t.check(
                "gruppo_chiuso_resta_salvato",
                closed == ["Ufficio Nord"] && !has(app, "ufficio0/page1.html"),
                format!("{closed:?}"),
            );
            app.shell.sidebar_open = false;
            t.next();
        }
        5 => {
            if !t.settled(10) {
                return;
            }
            shot(t, app, "finestre_gruppo_salvato.png");
            app.apply(Action::OpenGroup("Ufficio Nord".into()));
            let back: Vec<String> = app
                .model
                .tabs
                .iter()
                .filter(|x| x.group == "Ufficio Nord")
                .map(|x| x.display_title())
                .collect();
            t.check(
                "gruppo_riaperto_con_i_suoi_siti",
                back.len() == 3 && back.iter().any(|x| x == "Scheda col mio nome"),
                format!("{back:?}"),
            );
            app.apply(Action::RenameGroup {
                from: "Ufficio Nord".into(),
                to: String::new(),
            });
            app.save_session();
            t.check(
                "gruppo_sciolto_non_resta_salvato",
                app.model.saved_groups.is_empty(),
                "",
            );
            // "Indietro" fino alla pagina vuota: la scheda resta, qui e nel documento
            let tab = app.model.active;
            let u = t.fixtures.url("/page1.html?vuota");
            app.navigate_tab(tab, &u);
            app.save_session();
            app.navigate_tab(tab, ui::model::NEWTAB_URL);
            app.save_session();
            let uid = app.model.tab(tab).map(|x| x.uid.clone());
            t.check(
                "scheda_tornata_vuota_resta_aperta",
                uid.as_ref().is_some_and(|u| on_disk(app).contains(u)),
                "",
            );
            // un nome gia' usato da un gruppo chiuso: i siti si uniscono, non si perdono
            for i in 0..3 {
                let u = t.fixtures.url_on(&format!("nota{i}"), "/page1.html");
                let id = app.open_url(&u, true);
                app.apply(Action::SetGroup(id, "Note".into()));
            }
            app.save_session();
            let ids: Vec<_> = app
                .model
                .tabs
                .iter()
                .filter(|x| x.group == "Note")
                .map(|x| x.id)
                .collect();
            for id in ids {
                app.apply(Action::CloseTab(id));
            }
            app.save_session();
            let u = t.fixtures.url_on("altra", "/page1.html");
            let id = app.open_url(&u, true);
            app.apply(Action::SetGroup(id, "Note".into()));
            app.save_session();
            let n = app.model.tabs.iter().filter(|x| x.group == "Note").count();
            let saved: usize = app
                .model
                .saved_groups
                .iter()
                .filter(|((_, g), _)| g == "Note")
                .map(|(_, l)| l.len())
                .sum();
            t.check(
                "gruppo_salvato_mai_sovrascritto",
                n == 4 && saved == 4,
                format!("{n} {saved}"),
            );
            app.apply(Action::OpenPage(Tool::Timeline.page()));
            t.next();
        }
        _ => {
            if t.settled(10) {
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
