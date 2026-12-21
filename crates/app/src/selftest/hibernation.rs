//! Gruppo "ibernazione": immagine subito, scorrimento, campi, indietro/avanti.

use super::super::{Action, BrowserApp, SelfTest, TabId, nav, shot, title_of};
use super::{loaded, until};
use std::time::Duration;
use ui::model::TabState;

/// Stato della pagina chiesto con `request_state`, quando arriva.
fn page_state(app: &mut BrowserApp, id: TabId) -> Option<serde_json::Value> {
    let json = app.res.last_state.remove(&id)?;
    serde_json::from_str(&json).ok()
}

/// Etichetta della risposta con lo stato della pagina, cioe' cio' che l'ibernazione salva.
const PAGE_STATE: u64 = 7_701;

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let long = t.fixtures.url("/lungo.html");
    let id = t.memo.tab;
    match t.step {
        0 => {
            nav(app, &long);
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            let ok = loaded(app, id, "Fixture Pagina lunga");
            if until(t, ok, "pagina_aperta", title_of(app, id)) {
                let _ = app.engine.eval(
                    id,
                    "history.pushState({},'','/lungo.html?due');\
                     var w=function(i,v){var e=document.getElementById(i);e.value=v;e.dispatchEvent(new Event('input',{bubbles:true}))};\
                     w('nome','Mario Rossi');w('nota','riga 1\\nriga 2');w('cf','RSSMRA80A01H501U');\
                     document.getElementById('citta').selectedIndex=1;document.getElementById('spunta').checked=true;\
                     document.getElementById('lista').scrollTop=600;scrollTo(0,1400);",
                );
            }
        }
        2 => {
            let m = app.model.tab(id);
            let ok = m.is_some_and(|m| {
                m.url.ends_with("?due") && m.can_back() && m.scroll.1 > 1300.0 && m.dirty
            });
            let detail = format!(
                "{:?}",
                m.map(|m| (&m.url, &m.nav_history, m.scroll, m.dirty))
            );
            // la pagina ha il tempo di disegnarsi dopo lo scorrimento
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "indirizzo_e_scorrimento_seguiti", detail) {
                let p1 = t.fixtures.url("/page1.html");
                t.memo.other = app.open_url(&p1, false);
            }
        }
        3 => {
            let Some(tab) = app.model.tab(id) else { return };
            let saved = app.snapshots.load(&tab.uid, &tab.url);
            let ok = saved.as_ref().is_some_and(|(_, j)| !j.is_empty());
            let size = saved.as_ref().map_or(0, |(_, j)| j.len());
            if !until(
                t,
                ok,
                "immagine_salvata_lasciando_la_scheda",
                format!("{size} byte"),
            ) {
                return;
            }
            let Some((state, jpeg)) = saved else { return };
            let colors = image::load_from_memory(&jpeg)
                .map(|i| {
                    let i = i.to_rgb8();
                    let mut seen = std::collections::HashSet::new();
                    seen.extend(i.pixels().step_by(997).map(|p| p.0.map(|c| c / 16)));
                    seen.len()
                })
                .unwrap_or(0);
            t.check(
                "immagine_non_vuota",
                colors > 5,
                format!("{colors} colori diversi"),
            );
            let values: Vec<&str> = state.fields.iter().map(|f| f.2.as_str()).collect();
            t.check(
                "campi_salvati_senza_dati_sensibili",
                values.contains(&"Mario Rossi")
                    && values.contains(&"Milano")
                    && !values.iter().any(|v| v.contains("RSSMRA")),
                format!("{values:?}"),
            );
        }
        4 => {
            // il codice fiscale non si puo' rimettere: anche a richiesta la scheda resta viva
            if !t.settled(15) {
                return;
            }
            app.apply(Action::HibernateTab(id));
            t.next();
        }
        5 => {
            if !t.settled(15) {
                return;
            }
            let alive = app.engine.has_tab(id);
            t.check("dati_non_ripristinabili_proteggono", alive, "");
            let _ = app
                .engine
                .eval(id, "document.getElementById('cf').value=''");
            app.apply(Action::HibernateTab(id));
            t.next();
        }
        6 => {
            let ok = !app.engine.has_tab(id)
                && app
                    .model
                    .tab(id)
                    .is_some_and(|m| m.state == TabState::Hibernated);
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "ibernata_a_richiesta", String::new()) {
                app.wake.image_ms = None;
                app.apply(Action::Activate(id));
            }
        }
        7 => {
            let ms = app.wake.image_ms;
            let ok = ms.is_some_and(|m| m <= 100);
            if ms.is_some() {
                // la pagina vera sta ancora caricando: sullo schermo c'e' l'immagine
                if app.shell.previews.contains_key(&id) {
                    shot(t, app, "risveglio_immagine.png");
                }
                t.check("immagine_entro_100_ms", ok, format!("{ms:?} ms"));
                t.next();
            } else {
                until(t, false, "immagine_entro_100_ms", "nessuna immagine".into());
            }
        }
        8 => {
            let ready = !app.wake.is_waking(id) && app.engine.has_tab(id);
            let shown = app.shell.previews.contains_key(&id);
            if until(
                t,
                ready && !shown,
                "pagina_vera_al_posto_dell_immagine",
                String::new(),
            ) {
                app.res.last_state.remove(&id);
                let _ = app.engine.request_state(id);
            }
        }
        9 => {
            let Some(v) = page_state(app, id) else {
                until(t, false, "stato_ripristinato", "nessuna risposta".into());
                return;
            };
            let text = v["fields"].to_string();
            let ok = v["y"].as_f64().is_some_and(|y| (y - 1400.0).abs() < 5.0)
                && v["inner"][1]
                    .as_f64()
                    .is_some_and(|y| (y - 600.0).abs() < 5.0)
                && text.contains("Mario Rossi")
                && text.contains("riga 2")
                && text.contains("Milano");
            t.check(
                "stato_ripristinato",
                ok,
                format!("y={} riquadro={} {text}", v["y"], v["inner"]),
            );
            shot(t, app, "risveglio_pagina.png");
            app.apply(Action::Back);
            t.next();
        }
        10 => {
            let url = app.engine.url(id).unwrap_or_default();
            let ok = url == long && loaded(app, id, "Fixture Pagina lunga");
            if until(t, ok, "indietro_dopo_ibernazione", url) {
                app.apply(Action::Forward);
            }
        }
        11 => {
            let url = app.engine.url(id).unwrap_or_default();
            let ok = url.ends_with("?due") && loaded(app, id, "Fixture Pagina lunga");
            if until(t, ok, "avanti_dopo_ibernazione", url) {
                let _ = app.engine.eval(id, "scrollTo(0,900)");
            }
        }
        12 => {
            let ok = app
                .model
                .tab(id)
                .is_some_and(|m| (m.scroll.1 - 900.0).abs() < 5.0);
            if !until(t, ok, "scorrimento_seguito_dal_vivo", String::new()) {
                return;
            }
            // come un riavvio: la sessione si rilegge dal disco in un modello vuoto
            t.memo.text = format!(
                "{:?}",
                app.model.tab(id).map(|m| (&m.nav_history, m.nav_idx))
            );
            app.save_session();
            let ids: Vec<TabId> = app.model.tabs.iter().map(|x| x.id).collect();
            let blank = app.model.open(ui::model::NEWTAB_URL, true);
            for old in ids {
                app.apply(Action::CloseTab(old));
            }
            app.restore_session(true, false);
            app.apply(Action::CloseTab(blank));
            t.memo.tab = app
                .model
                .tabs
                .iter()
                .find(|x| x.url.ends_with("?due"))
                .map_or(0, |x| x.id);
            app.apply(Action::Activate(t.memo.tab));
        }
        13 => {
            let nav = format!(
                "{:?}",
                app.model.tab(id).map(|m| (&m.nav_history, m.nav_idx))
            );
            let ready = app.engine.has_tab(id)
                && !app.wake.is_waking(id)
                && loaded(app, id, "Fixture Pagina lunga");
            if ready && !t.settled(20) {
                return;
            }
            let same = nav == t.memo.text;
            if until(
                t,
                ready && same,
                "cronologia_della_scheda_dopo_riavvio",
                nav,
            ) {
                app.res.last_state.remove(&id);
                let _ = app.engine.request_state(id);
            }
        }
        14 => {
            let Some(v) = page_state(app, id) else {
                until(
                    t,
                    false,
                    "scorrimento_dopo_riavvio",
                    "nessuna risposta".into(),
                );
                return;
            };
            let y = v["y"].as_f64().unwrap_or(0.0);
            t.check(
                "scorrimento_dopo_riavvio",
                (y - 900.0).abs() < 5.0,
                format!("y={y}"),
            );
            app.apply(Action::Back);
            t.next();
        }
        15 => {
            let url = app.engine.url(id).unwrap_or_default();
            if until(t, url == long, "indietro_dopo_riavvio", url) {
                // pagina intatta (con un menu a tendina): dopo il risveglio non risulta compilata
                let u = t.fixtures.url_on("intatta", "/lungo.html");
                t.memo.other = app.open_url(&u, false);
                t.goto(30);
            }
        }
        30 => {
            let id = t.memo.other;
            let ok = loaded(app, id, "Fixture Pagina lunga");
            if ok && !t.settled(8) {
                return;
            }
            if until(t, ok, "pagina_intatta_aperta", String::new()) {
                app.open_url(ui::model::NEWTAB_URL, false);
            }
        }
        31 => {
            if t.settled(20) {
                app.hibernate_tab(t.memo.other);
                t.next();
            }
        }
        32 => {
            let id = t.memo.other;
            if until(
                t,
                !app.engine.has_tab(id),
                "pagina_intatta_ibernata",
                String::new(),
            ) {
                app.apply(Action::Activate(id));
            }
        }
        33 => {
            let id = t.memo.other;
            let ready = loaded(app, id, "Fixture Pagina lunga") && !app.wake.is_waking(id);
            if ready && !t.settled(25) {
                return;
            }
            let dirty = app.model.tab(id).is_some_and(|m| m.dirty);
            if until(
                t,
                ready && !dirty,
                "il_risveglio_non_la_rende_compilata",
                format!("compilata={dirty}"),
            ) {
                let u = t.fixtures.url("/modulo.html");
                t.memo.tab = app.open_url(&u, false);
                t.goto(16);
            }
        }
        16 => {
            let ok = loaded(app, id, "Fixture Pagamento");
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "pagina_con_password_aperta", String::new()) {
                let _ = app.engine.eval(
                    id,
                    "[['intestatario','Mario'],['numero','4111 1111 1111 1111'],['carta','5500000000000004'],['pw','segretissima'],['nascosto','y']]\
                     .forEach(function(p){document.getElementById(p[0]).value=p[1]});",
                );
            }
        }
        17 => {
            if t.settled(10) {
                app.open_url(ui::model::NEWTAB_URL, false);
                t.next();
            }
        }
        18 => {
            let Some(tab) = app.model.tab(id) else { return };
            let saved = app.snapshots.load(&tab.uid, &tab.url);
            let detail = format!("{:?}", saved.as_ref().map(|(s, j)| (&s.fields, j.len())));
            let ok = saved.as_ref().is_some_and(|(s, j)| {
                j.is_empty() && s.fields.len() == 1 && s.fields[0].2 == "Mario"
            });
            // un salvataggio sbagliato non deve passare solo perche' non e' ancora arrivato
            if saved.is_some() && !ok {
                t.check("mai_password_carte_codici_nascosti", false, detail);
                t.finish();
            } else if until(t, ok, "mai_password_carte_codici_nascosti", detail) {
                let on_disk = std::fs::read_dir(app.paths.thumbnails())
                    .map(|d| {
                        d.flatten()
                            .filter_map(|e| std::fs::read(e.path()).ok())
                            .any(|b| b.windows(5).any(|w| w == b"Mario"))
                    })
                    .unwrap_or(true);
                t.check("file_cifrati_su_disco", !on_disk, "");
                // "mostra password" su un campo riempito senza toccarlo e senza un nome che lo
                // tradisca: diventa di testo, ma resta una password
                let _ = app.engine.eval(
                    id,
                    "document.querySelectorAll('input').forEach(function(e){if(e.type==='password'){e.value='visibile';e.removeAttribute('name');e.id='campo';e.type='text'}else e.remove()})",
                );
                t.goto(40);
            }
        }
        40 => {
            if t.settled(8) {
                let _ = app.engine.eval_cb(id, "window.__chrustState()", PAGE_STATE);
                t.next();
            }
        }
        41 => {
            let Some(i) = app.res.evals.iter().position(|e| e.1 == PAGE_STATE) else {
                return;
            };
            let state = app.res.evals.remove(i).2;
            t.check(
                "password_resa_visibile_mai_fotografata",
                state.contains("\"sensitive\":true") && !state.contains("visibile"),
                state,
            );
            app.settings_set("hibernate_previews", "false");
            t.goto(19);
        }
        19 => {
            let empty = std::fs::read_dir(app.paths.thumbnails()).is_ok_and(|d| d.count() == 0);
            if until(t, empty, "spegnendola_i_file_spariscono", String::new()) {
                t.check("no_crash", true, "");
                t.finish();
            }
        }
        _ => {
            if t.step_started.elapsed() > Duration::from_secs(1) {
                t.finish();
            }
        }
    }
}
