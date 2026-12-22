//! Gruppo "progetti": schede, note, segnalibri, download e pagine archiviate di un lavoro;
//! chiusura con memoria liberata, riapertura ed esportazione che rispetta le modifiche a mano.
//!
//! Con `CHRUST_SELFTEST_DIR` si prova con un riavvio vero (`scripts/prova_progetti.py`): il primo
//! avvio finisce con il progetto chiuso, il secondo riparte da li'.

use super::super::{BrowserApp, SelfTest, nav, shot};
use super::until;
use serde_json::json;
use ui::Action;
use ui::model::Tool;

const NAME: &str = "Tesi di laurea";

fn in_project(app: &BrowserApp) -> Vec<(u64, String)> {
    app.model
        .tabs
        .iter()
        .filter(|t| t.group == NAME)
        .map(|t| (t.id, t.url.clone()))
        .collect()
}

fn ready(app: &BrowserApp, url: &str) -> bool {
    app.model
        .active_tab()
        .is_some_and(|t| t.url.ends_with(url) && !t.loading && !t.title.is_empty())
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = app
        .projects
        .list
        .first()
        .map(|p| p.id.clone())
        .unwrap_or_default();
    let kinds = |app: &BrowserApp| {
        let mut k: Vec<String> = app.projects.items.iter().map(|i| i.kind.clone()).collect();
        k.sort();
        k
    };
    let read = |dir: &std::path::Path, rel: &str| {
        std::fs::read_to_string(dir.join(rel)).unwrap_or_default()
    };
    match t.step {
        0 => {
            if !t.settled(15) {
                return;
            }
            if !id.is_empty() {
                t.check("progetto_dopo_il_riavvio", true, "");
                t.goto(20);
                return;
            }
            nav(app, &t.fixtures.url("/page1.html"));
            t.next();
        }
        1 => {
            if until(t, ready(app, "/page1.html"), "prima_scheda", String::new()) {
                app.open_url(&t.fixtures.url("/archivio.html"), false);
            }
        }
        2 => {
            if until(
                t,
                ready(app, "/archivio.html"),
                "seconda_scheda",
                String::new(),
            ) {
                let form = json!({"project_name": format!("  {NAME} "), "project_tabs": "all"});
                app.cmd("project_create", &form.to_string());
                t.check(
                    "progetto_creato_con_le_schede",
                    app.projects.list.len() == 1 && in_project(app).len() == 2,
                    app.projects.error.clone(),
                );
                app.cmd("project_create", &json!({"project_name": NAME}).to_string());
                t.check(
                    "nome_doppio_rifiutato",
                    app.projects.list.len() == 1 && !app.projects.error.is_empty(),
                    "",
                );
                // una nota scritta un tasto alla volta
                app.cmd("project_note_new", "");
                app.cmd("project_note_text", "# Id");
                app.cmd("project_note_text", "# Idee\n\nprima idea");
                app.cmd("project_add_page", "");
                // download e pagina archiviata partiti da una scheda del progetto
                app.cmd("archive_save", "");
                let dl = t.fixtures.url("/dl/photo.png");
                let tab = app.model.active;
                let _ = app.engine.eval(tab, &format!("location.href={dl:?}"));
            }
        }
        3 => {
            let k = kinds(app);
            let ok = k == ["archivio", "download", "segnalibro"];
            if ok && !t.settled(60) {
                return;
            }
            if until(t, ok, "materiale_raccolto_da_solo", format!("{k:?}")) {
                app.apply(Action::OpenPage(Tool::Projects.page()));
                t.settle = 0;
            }
        }
        4 => {
            if t.settle == 12 {
                shot(t, app, "progetti.png");
            }
            if !t.settled(18) {
                return;
            }
            let tabs = in_project(app);
            t.memo.numbers = vec![app.engine.tab_count() as f64];
            app.cmd("project_close", &id);
            t.check(
                "chiuso_senza_schede_ne_memoria",
                in_project(app).is_empty()
                    && tabs.len() == 2
                    && tabs.iter().all(|(x, _)| !app.engine.has_tab(*x))
                    && app.engine.tab_count() as f64 + 2.0 == t.memo.numbers[0],
                format!("{} -> {}", t.memo.numbers[0], app.engine.tab_count()),
            );
            t.check(
                "nessun_avviso_di_schede_perse",
                !app.shell.has_info_bar("time_closed"),
                "",
            );
            t.next();
        }
        5 => {
            if !t.settled(20) {
                return;
            }
            if std::env::var_os("CHRUST_SELFTEST_DIR").is_some() {
                t.finish();
                return;
            }
            // come dopo un riavvio: tutto si rilegge dal database
            app.projects = Default::default();
            app.load_projects();
            t.goto(20);
        }
        20 => {
            if until(t, !id.is_empty(), "progetto_riletto", String::new()) {
                app.cmd("project_open", &id);
                app.cmd("project_show", &id);
            }
        }
        21 => {
            let tabs = in_project(app);
            let ok = tabs.len() == 2
                && tabs[0].1.ends_with("/page1.html")
                && tabs[1].1.contains("/archivio.html")
                && app.projects.notes.len() == 1
                && app.projects.items.len() == 3;
            let detail = format!(
                "{tabs:?} {} note, {} elementi",
                app.projects.notes.len(),
                app.projects.items.len()
            );
            if until(t, ok, "riaperto_con_tutto", detail) {
                t.check(
                    "nota_salvata_mentre_si_scrive",
                    app.projects.notes[0].text == "# Idee\n\nprima idea",
                    app.projects.notes[0].text.clone(),
                );
                t.check(
                    "scheda_attiva_ritrovata",
                    app.model
                        .active_tab()
                        .is_some_and(|x| x.url.contains("/archivio.html")),
                    "",
                );
                let note = app.projects.notes[0].id.clone();
                app.cmd("project_note_edit", &note);
                app.cmd(
                    "project_note_title",
                    &json!({format!("note_title:{note}"): "Idee"}).to_string(),
                );
                app.project_export(&id, app.paths.root().join("esportati"));
                t.settle = 0;
            }
        }
        22 => {
            let dir = app.paths.root().join("esportati").join(NAME);
            let index = read(&dir, &format!("{NAME}.md"));
            let page = std::fs::read_dir(dir.join("Pagine"))
                .ok()
                .and_then(|mut d| d.next()?.ok())
                .map(|e| std::fs::read_to_string(e.path()).unwrap_or_default())
                .unwrap_or_default();
            let ok = !index.is_empty() && app.shell.notice.is_some();
            if until(t, ok, "esportato_in_markdown", app.projects.error.clone()) {
                t.check(
                    "indice_con_collegamenti",
                    index.contains("[[Note/Idee|Idee]]")
                        && index.contains("/page1.html)")
                        && index.contains("photo.png")
                        && index.contains("[[Pagine/"),
                    "",
                );
                t.check(
                    "pagina_archiviata_in_markdown",
                    page.starts_with("---\nurl: \"http") && page.contains("## Prezzo e durata"),
                    page.chars().take(80).collect::<String>(),
                );
                // l'utente modifica la nota in Obsidian, e intanto cambia anche in Chrust
                let _ = std::fs::write(dir.join("Note/Idee.md"), "la mia versione");
                app.shell.notice = None;
                app.cmd("project_note_text", "# Idee\n\nseconda idea");
                app.cmd("project_export_again", &id);
            }
        }
        23 => {
            let dir = app.paths.root().join("esportati").join(NAME);
            let ok = app
                .shell
                .notice
                .as_ref()
                .is_some_and(|n| n.contains("lasciati intatti"));
            let detail = app.shell.notice.clone().unwrap_or_default();
            if until(t, ok, "modifiche_a_mano_segnalate", detail) {
                t.check(
                    "file_modificato_a_mano_intatto",
                    read(&dir, "Note/Idee.md") == "la mia versione",
                    "",
                );
                t.check(
                    "versione_nuova_accanto",
                    read(&dir, "Note/Idee.da Chrust.md").contains("seconda idea"),
                    "",
                );
                app.cmd("project_note_preview", "");
                t.settle = 0;
            }
        }
        24 => {
            if t.settle == 10 {
                shot(t, app, "nota_anteprima.png");
            }
            if !t.settled(16) {
                return;
            }
            app.shell.palette.query = "tesi".into();
            let first = app.shell.first_result(&app.model);
            t.check(
                "si_apre_da_ctrl_k",
                first == Some(Action::cmd("project_open", &id)),
                format!("{first:?}"),
            );
            // testo non inviato: prima di chiudere si chiede
            let tab = in_project(app)[0].0;
            if let Some(x) = app.model.tab_mut(tab) {
                x.dirty = true;
            }
            app.cmd("project_close", &id);
            t.check(
                "testo_non_inviato_avvisa",
                in_project(app).len() == 2 && app.shell.has_info_bar("project_dirty"),
                "",
            );
            app.cmd("project_close_all", &id);
            t.check("chiusura_confermata", in_project(app).is_empty(), "");
            app.cmd("project_delete", &id);
            t.next();
        }
        25 => {
            if until(
                t,
                app.projects.list.is_empty(),
                "progetto_eliminato",
                String::new(),
            ) {
                app.archive_reload();
            }
        }
        _ => {
            // eliminare il progetto non tocca le pagine archiviate
            let kept = app.archive.list.len() == 1;
            if until(t, kept, "le_pagine_archiviate_restano", String::new()) {
                t.finish();
            }
        }
    }
}
