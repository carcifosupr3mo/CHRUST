//! Gruppo "archivio": salvataggio completo, copia aperta senza rete e senza script, confronto tra
//! due versioni, lettura con evidenziazioni, ricerca da Ctrl+K, eliminazione.

use super::super::{BrowserApp, SelfTest, nav, shot, title_of};
use super::{loaded, until};
use crate::fixtures;
use serde_json::{Value, json};
use ui::model::{COPY_URL, READER_URL, Tool};
use ui::sheet::Tone;

const TITLE: &str = "Fixture Archivio";
const TAG: u64 = 7_900;

fn answer(app: &mut BrowserApp) -> Option<Value> {
    let i = app.res.evals.iter().rposition(|e| e.1 == TAG)?;
    serde_json::from_str(&app.res.evals.remove(i).2).ok()
}

/// Cio' che serve del DOM della copia.
#[derive(Default)]
struct Dom {
    text: String,
    marks: usize,
    image: i64,
    link: i64,
}

impl Dom {
    fn read(&mut self, n: &Value) {
        self.text += n["nodeValue"].as_str().unwrap_or("");
        let id = n["nodeId"].as_i64().unwrap_or(0);
        match n["nodeName"].as_str().unwrap_or("") {
            "IMG" => self.image = id,
            "A" => self.link = id,
            "I" => self.marks += 1,
            _ => {}
        }
        for c in n["children"].as_array().into_iter().flatten() {
            self.read(c);
        }
    }
}

fn file_exists(app: &BrowserApp, uid: &str) -> bool {
    crate::app::copy_file(&app.paths, uid).is_some_and(|f| f.is_file())
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    let list = app.archive.list.clone();
    let uid = t.memo.text.clone();
    match t.step {
        0 => {
            nav(app, &t.fixtures.url("/archivio.html"));
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            if until(
                t,
                loaded(app, id, TITLE),
                "pagina_da_salvare",
                String::new(),
            ) {
                app.cmd("archive_save", "");
            }
        }
        2 => {
            let detail = app.shell.notice.clone().unwrap_or_default();
            if until(t, list.len() == 1, "pagina_salvata", detail) {
                let r = &list[0];
                let file = crate::app::copy_file(&app.paths, &r.uid)
                    .and_then(|f| std::fs::read_to_string(f).ok())
                    .unwrap_or_default();
                t.check(
                    "copia_completa_con_immagini",
                    file.starts_with("From:")
                        && file.contains("image/png")
                        && r.bytes == file.len() as i64,
                    format!("{} byte", file.len()),
                );
                t.check(
                    "data_e_indirizzo",
                    r.url.ends_with("/archivio.html") && storage::now_ms() - r.at < 60_000,
                    r.url.clone(),
                );
                t.memo.text = r.uid.clone();
                // la pagina cambia: un paragrafo in piu', uno diverso
                let _ = app.engine.eval(
                    id,
                    "document.querySelector('#prezzo').textContent='Il prezzo ora e di 12 euro al mese, con obbligo di un anno.';
                     document.querySelector('article').insertAdjacentHTML('beforeend','<p>Clausola aggiunta dopo la firma del contratto.</p>')",
                );
            }
        }
        3 => {
            if t.settled(10) {
                app.cmd("archive_save", "");
                t.next();
            }
        }
        4 => {
            if until(t, list.len() == 2, "seconda_versione", String::new()) {
                app.cmd("archive_compare", &format!("{}\t{}", uid, list[0].uid));
            }
        }
        5 => {
            let diff = app.archive.diff.clone();
            if until(t, diff.is_some(), "confronto_pronto", String::new()) {
                let (title, lines) = diff.unwrap_or_default();
                let has = |tone: Tone, part: &str| {
                    lines.iter().any(|(k, l)| *k == tone && l.contains(part))
                };
                t.check(
                    "differenze_tra_versioni",
                    has(Tone::Good, "12 euro")
                        && has(Tone::Bad, "9 euro")
                        && has(Tone::Good, "Clausola aggiunta")
                        && title.contains("aggiunti: 2, tolti: 1"),
                    title,
                );
                app.apply(ui::Action::OpenPage(Tool::Archive.page()));
            }
        }
        6 => {
            if t.settle == 12 {
                shot(t, app, "archivio.png");
            }
            if !t.settled(18) {
                return;
            }
            // da qui il sito non risponde piu'
            fixtures::set_offline(true);
            fixtures::take_hits();
            app.cmd("archive_open", &uid);
            t.memo.other = app.model.active;
            t.next();
        }
        7 => {
            let copy = t.memo.other;
            let ok = loaded(app, copy, TITLE) && app.engine.has_tab(copy);
            if ok && !t.settled(15) {
                return;
            }
            let detail = title_of(app, copy);
            if until(t, ok, "copia_aperta_senza_internet", detail) {
                // gli script non girano, nemmeno quelli del selftest: si guarda il DOM
                let how = r#"{"depth":-1}"#;
                let _ = app.engine.devtools(copy, "DOM.getDocument", how, TAG);
            }
        }
        8 => {
            let Some(v) = answer(app) else {
                until(t, false, "lettura_della_copia", String::new());
                return;
            };
            let copy = t.memo.other;
            let mut d = Dom::default();
            d.read(&v["root"]);
            if d.link == 0 {
                // risposta arrivata prima del documento
                if t.step_started.elapsed() < super::super::STEP_TIMEOUT {
                    let how = r#"{"depth":-1}"#;
                    let _ = app.engine.devtools(copy, "DOM.getDocument", how, TAG);
                    return;
                }
            }
            t.check(
                "copia_uguale_alla_pagina",
                d.text.contains("9 euro") && !d.text.contains("12 euro"),
                "",
            );
            // lo script della pagina aggiunge un segno a ogni esecuzione: resta quello salvato
            t.check("script_mai_eseguiti", d.marks == 1, format!("{}", d.marks));
            t.check(
                "profilo_isolato",
                app.engine.profile_of(copy) == Some("archivio"),
                format!("{:?}", app.engine.profile_of(copy)),
            );
            // un'immagine presa dalla rete: deve restare vuota, senza arrivare al server
            let out = t.fixtures.url("/photo.png?fuga");
            let p = json!({"nodeId": d.image, "name": "src", "value": out});
            let _ = app
                .engine
                .devtools(copy, "DOM.setAttributeValue", &p.to_string(), 0);
            let p = json!({"nodeId": d.link});
            let _ = app
                .engine
                .devtools(copy, "DOM.getBoxModel", &p.to_string(), TAG);
            t.check(
                "indirizzo_di_chrust",
                app.model
                    .tab(copy)
                    .is_some_and(|x| x.url == format!("{COPY_URL}{uid}")),
                "",
            );
            t.check(
                "barra_con_data",
                app.shell
                    .page_bar
                    .as_ref()
                    .is_some_and(|b| b.text.starts_with("Copia del")),
                "",
            );
            t.memo.numbers = vec![app.model.tabs.len() as f64];
            t.next();
        }
        9 => {
            if let Some(v) = answer(app) {
                let q = &v["model"]["content"];
                let at = |i: usize| q[i].as_f64().unwrap_or(0.0);
                let (x, y) = ((at(0) + at(4)) / 2.0, (at(1) + at(5)) / 2.0);
                for kind in ["mousePressed", "mouseReleased"] {
                    let p =
                        json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1});
                    let _ = app.engine.devtools(
                        t.memo.other,
                        "Input.dispatchMouseEvent",
                        &p.to_string(),
                        0,
                    );
                }
            }
            if t.settle == 22 {
                shot(t, app, "copia.png");
            }
            if !t.settled(28) {
                return;
            }
            let hits = fixtures::take_hits();
            t.check(
                "nessuna_richiesta_di_rete",
                hits.is_empty(),
                format!("{hits:?}"),
            );
            t.check(
                "collegamenti_fermati",
                app.shell.has_info_bar("offline_link")
                    && app.model.tabs.len() as f64 == t.memo.numbers[0],
                "",
            );
            app.shell.close_info_bar("offline_link");
            app.cmd("archive_read", &uid);
            t.next();
        }
        10 => {
            let doc = app.shell.readers.get(&uid).cloned();
            if doc.is_some() && !t.settled(10) {
                return;
            }
            if until(t, doc.is_some(), "lettura_senza_internet", String::new()) {
                let doc = doc.unwrap_or_default();
                t.check(
                    "solo_il_contenuto",
                    doc.kinds.starts_with('1')
                        && doc.text.contains("9 euro")
                        && !doc.text.contains("Menu del sito")
                        && !doc.text.contains("segreto-digitato"),
                    doc.text.chars().take(120).collect::<String>(),
                );
                app.cmd("archive_mark", &format!("{uid}\t0\t9\ttrue"));
                app.settings_set("reader_size", "20");
                t.settle = 0;
            }
        }
        11 => {
            if t.settle == 12 {
                shot(t, app, "lettura.png");
            }
            if !t.settled(18) {
                return;
            }
            // si richiude e si riapre: l'evidenziazione viene dal database
            app.apply(ui::Action::CloseActive);
            app.shell.readers.clear();
            app.cmd("archive_read", &uid);
            t.next();
        }
        12 => {
            let marks = app.shell.readers.get(&uid).map(|d| d.marks.clone());
            let ok = marks.as_deref() == Some(&[(0, 9)]);
            if until(t, ok, "evidenziazione_conservata", format!("{marks:?}")) {
                app.shell.palette.open = true;
                app.shell.palette.query = "obbligo mese".into();
                app.cmd("center_query", "obbligo mese");
            }
        }
        13 => {
            let found = app.shell.palette.feed.archive.clone();
            if until(
                t,
                !found.is_empty(),
                "si_ritrova_da_ctrl_k",
                format!("{found:?}"),
            ) {
                app.shell.palette.close();
                fixtures::set_offline(false);
                nav(app, &t.fixtures.url("/articolo.html"));
                t.memo.other = app.model.active;
            }
        }
        14 => {
            let from = t.memo.other;
            let ok = app
                .model
                .tab(from)
                .is_some_and(|x| !x.loading && !x.title.is_empty());
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "altra_pagina", String::new()) {
                app.cmd("archive_live", "");
            }
        }
        15 => {
            let live = app
                .shell
                .readers
                .values()
                .find(|d| d.saved.is_empty())
                .cloned();
            let here = app
                .model
                .active_tab()
                .is_some_and(|x| x.url.starts_with(READER_URL));
            let ok = live.is_some() && here;
            if until(t, ok, "lettura_di_una_pagina_aperta", String::new()) {
                let uid = live.unwrap_or_default().uid;
                // evidenziare una pagina non salvata la salva
                app.cmd("archive_mark", &format!("{uid}\t2\t6\ttrue"));
            }
        }
        16 => {
            let detail = app.shell.notice.clone().unwrap_or_default();
            if until(t, list.len() == 3, "evidenziare_salva_la_pagina", detail) {
                app.cmd("archive_read", &list[0].uid);
                t.memo.text = list[0].uid.clone();
            }
        }
        17 => {
            let marks = app.shell.readers.get(&uid).map(|d| d.marks.clone());
            let ok = marks.as_deref() == Some(&[(2, 6)]);
            if until(
                t,
                ok,
                "evidenziazione_salvata_con_la_pagina",
                format!("{marks:?}"),
            ) {
                t.check("copia_presente", file_exists(app, &uid), "");
                app.cmd("archive_delete", &uid);
            }
        }
        18 => {
            let gone = list.len() == 2 && !file_exists(app, &uid);
            if until(t, gone, "eliminazione_completa", String::new()) {
                t.check(
                    "schede_della_pagina_eliminata_chiuse",
                    !app.model.tabs.iter().any(|x| x.url.ends_with(&uid)),
                    "",
                );
                app.settings_set("archive", "false");
                app.model.activate(t.memo.other);
                app.shell.notice = None;
                app.cmd("archive_save", "");
                t.check(
                    "spento_non_salva",
                    app.shell
                        .notice
                        .as_ref()
                        .is_some_and(|n| n.contains("spento")),
                    "",
                );
            }
        }
        _ => {
            if t.settled(5) {
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
