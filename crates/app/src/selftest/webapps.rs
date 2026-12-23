//! Gruppo "app": due app dello stesso sito aperte dai collegamenti del menu Start (nella cartella
//! di prova), account separati, link esterni, spegnimento e rimozione pulita.

use super::super::{BrowserApp, SelfTest, nav, shot};
use super::{loaded, until};
use crate::fixtures;
use crate::webapps::{self, WebApp};
use serde_json::json;
use ui::Action;
use ui::model::Tool;

const TITLE: &str = "Fixture App";
const TAG: u64 = 7_800;

/// Doppio clic su un collegamento.
fn open_link(app: &BrowserApp, a: &WebApp) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};
    let Some(link) = webapps::link_path(&app.paths, a) else {
        return;
    };
    let path: Vec<u16> = link
        .display()
        .to_string()
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: stringhe UTF-16 terminate da zero, vive per tutta la chiamata.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(path.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// Account con cui si e' presentata ogni finestra aperta finora.
fn openings() -> Vec<String> {
    fixtures::notes()
        .iter()
        .filter_map(|n| n.strip_prefix("aperta ").map(str::to_string))
        .collect()
}

fn pid_of(app: &BrowserApp, a: &WebApp) -> Option<u32> {
    crate::single_instance::owner(&app.paths, &webapps::lock_name(&a.id))
}

fn has_tab(app: &BrowserApp, part: &str) -> bool {
    app.model.tabs.iter().any(|t| t.url.contains(part))
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    let list = app.webapps.list.clone();
    let link = |app: &BrowserApp, a: &WebApp| {
        webapps::link_path(&app.paths, a).is_some_and(|p| p.is_file())
    };
    match t.step {
        0 => {
            nav(app, &t.fixtures.url("/app.html"));
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            if until(t, loaded(app, id, TITLE), "sito_aperto", String::new()) {
                let form = json!({"app_name": "Prova: uno?", "app_identity": "new"});
                app.cmd("app_create", &form.to_string());
            }
        }
        2 => {
            let detail = app.webapps.error.clone();
            if until(t, list.len() == 1, "app_creata", detail) {
                let a = &list[0];
                t.check(
                    "collegamento_nel_menu_start",
                    link(app, a) && a.link == "Prova uno",
                    a.link.clone(),
                );
                let png = std::fs::read(webapps::png_path(&app.paths, &a.id)).unwrap_or_default();
                let colors = image::load_from_memory(&png)
                    .map(|i| i.to_rgba8().get_pixel(128, 128).0)
                    .unwrap_or_default();
                // photo.png della pagina, non l'icona di Chrust
                let own = image::load_from_memory(include_bytes!("../../assets/chrust_icon.png"))
                    .map(|i| {
                        i.resize_exact(256, 256, image::imageops::FilterType::CatmullRom)
                            .to_rgba8()
                            .get_pixel(128, 128)
                            .0
                    })
                    .unwrap_or_default();
                t.check(
                    "icona_del_sito",
                    colors[3] == 255 && colors != own,
                    format!("{colors:?}"),
                );
                t.check(
                    "identita_dedicata",
                    a.own_identity && app.model.identity(&a.identity).is_some(),
                    "",
                );
                // le finestre delle app aprono i collegamenti senza un clic vero (`ordine`)
                app.feat.settings.popup_sites = vec!["localhost".into(), "127.0.0.1".into()];
                app.feat.save();
                let form = json!({"app_name": "Prova uno", "app_identity": "new"});
                app.cmd("app_create", &form.to_string());
            }
        }
        3 => {
            if until(
                t,
                list.len() == 2,
                "seconda_app_dello_stesso_sito",
                String::new(),
            ) {
                t.check(
                    "collegamenti_distinti",
                    link(app, &list[1]) && list[1].link == "Prova uno 2",
                    list[1].link.clone(),
                );
                app.apply(Action::OpenPage(Tool::Apps.page()));
                fixtures::clear_notes();
                open_link(app, &list[0]);
                open_link(app, &list[1]);
            }
        }
        4 => {
            let seen = openings();
            if seen.len() >= 2 {
                shot(t, app, "app_pagina.png");
            }
            let detail = format!("{seen:?}");
            if until(t, seen.len() == 2, "due_app_aperte_dal_menu_start", detail) {
                t.check(
                    "account_diversi",
                    seen[0] != seen[1] && !seen.iter().any(|s| s.is_empty()),
                    format!("{seen:?}"),
                );
                // stesso collegamento: torna la finestra di prima
                open_link(app, &list[0]);
            }
        }
        5 => {
            // aspetto della barra di un'app, dentro e fuori dal suo sito
            let bar = |outside: bool| ui::shell::AppBar {
                name: "Posta di lavoro".into(),
                host: if outside {
                    "accounts.altro-sito.example".into()
                } else {
                    "mail.example.com".into()
                },
                secure: true,
                outside,
                can_back: outside,
                loading: false,
            };
            match t.settle {
                2 => app.shell.app_bar = Some(bar(false)),
                8 => shot(t, app, "app_barra.png"),
                12 => app.shell.app_bar = Some(bar(true)),
                18 => shot(t, app, "app_barra_fuori.png"),
                22 => app.shell.app_bar = None,
                _ => {}
            }
            if !t.settled(40) {
                return;
            }
            let n = openings().len();
            t.check("una_finestra_per_app", n == 2, format!("{n}"));
            let outside = t.fixtures.url_on("altrove", "/page1.html");
            let who = openings().first().cloned().unwrap_or_default();
            fixtures::order(&who, &format!("window.open({outside:?}, '_blank')"));
            t.next();
        }
        6 => {
            let ok = has_tab(app, "altrove.localhost");
            if until(
                t,
                ok,
                "link_esterno_nella_finestra_principale",
                String::new(),
            ) {
                let t0 = app.model.tabs.iter().find(|x| x.url.contains("altrove"));
                t.check(
                    "link_esterno_senza_l_identita_dell_app",
                    t0.is_some_and(|x| x.identity.is_empty()),
                    "",
                );
                let who = openings().first().cloned().unwrap_or_default();
                fixtures::order(&who, "window.open('/app.html?dentro', '_blank')");
            }
        }
        7 => {
            let seen = openings();
            let detail = format!("{seen:?}");
            if until(
                t,
                seen.len() == 3,
                "link_interno_in_una_finestra_dell_app",
                detail,
            ) {
                t.check(
                    "link_interno_stesso_account",
                    seen[..2].contains(&seen[2]),
                    format!("{seen:?}"),
                );
                t.check("nessuna_scheda_in_piu", !has_tab(app, "dentro"), "");
                // clic vero su un collegamento: lo intercetta lo script delle finestre delle app
                app.model.activate(id);
                let _ = app.engine.eval(id, crate::app::LINKS_JS);
            }
        }
        8 => {
            if !t.settled(8) {
                return;
            }
            let _ = app.engine.eval_cb(
                id,
                "(()=>{const r=document.getElementById('fuori').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()",
                TAG,
            );
            t.next();
        }
        9 => {
            let Some(i) = app.res.evals.iter().position(|e| e.1 == TAG) else {
                until(t, false, "posizione_del_collegamento", String::new());
                return;
            };
            let at: [f64; 2] = serde_json::from_str(&app.res.evals.remove(i).2).unwrap_or_default();
            for kind in ["mousePressed", "mouseReleased"] {
                let p = json!({"type": kind, "x": at[0], "y": at[1], "button": "left", "clickCount": 1});
                let _ = app
                    .engine
                    .devtools(id, "Input.dispatchMouseEvent", &p.to_string(), 0);
            }
            t.next();
        }
        10 => {
            let ok = has_tab(app, "clic.localhost");
            let stay = app
                .model
                .tab(id)
                .is_some_and(|x| x.url.contains("app.html"));
            if until(
                t,
                ok && stay,
                "clic_su_link_esterno_intercettato",
                String::new(),
            ) {
                app.settings_set("web_apps", "false");
                t.memo.numbers = vec![app.model.tabs.len() as f64];
                open_link(app, &list[1]);
            }
        }
        11 => {
            let ok = app.model.tabs.len() as f64 > t.memo.numbers[0]
                && app
                    .model
                    .active_tab()
                    .is_some_and(|x| x.url.contains("/app.html") && x.identity.is_empty());
            if until(t, ok, "spente_si_aprono_come_schede", String::new()) {
                app.settings_set("web_apps", "true");
                let pid = pid_of(app, &list[0]).unwrap_or(0);
                t.check(
                    "app_in_funzione",
                    crate::single_instance::process_alive(pid),
                    format!("{pid}"),
                );
                t.memo.cold.0 = pid;
                app.cmd("app_wipe", &list[0].id);
                t.memo.text = list[0].identity.clone();
                t.check(
                    "rimozione_pulita",
                    app.webapps.list.len() == 1
                        && !link(app, &list[0])
                        && !webapps::png_path(&app.paths, &list[0].id).exists()
                        && app.model.identity(&list[0].identity).is_none(),
                    app.webapps.error.clone(),
                );
            }
        }
        12 => {
            let gone = !crate::single_instance::process_alive(t.memo.cold.0);
            until(
                t,
                gone,
                "la_finestra_dell_app_rimossa_si_chiude",
                String::new(),
            );
        }
        13 => {
            let left = |id: &str| {
                std::fs::read_dir(app.identity_data(id).join("Network"))
                    .is_ok_and(|d| d.count() > 0)
            };
            let (first, other) = (left(&t.memo.text), left(&list[0].identity));
            let detail = format!("eliminata: {first}, altra: {other}");
            if until(
                t,
                !first && other,
                "dati_eliminati_solo_della_sua_app",
                detail,
            ) {
                t.memo.cold.0 = pid_of(app, &list[0]).unwrap_or(0);
                app.cmd("app_remove", &list[0].id);
                let folder = webapps::start_folder(&app.paths);
                t.check(
                    "cartella_del_menu_start_rimossa",
                    app.webapps.list.is_empty() && folder.is_some_and(|f| !f.exists()),
                    app.webapps.error.clone(),
                );
                t.check(
                    "senza_dati_l_identita_resta",
                    app.model.identity(&list[0].identity).is_some(),
                    "",
                );
            }
        }
        _ => {
            let gone = !crate::single_instance::process_alive(t.memo.cold.0);
            if until(
                t,
                gone,
                "anche_la_seconda_finestra_si_chiude",
                String::new(),
            ) {
                t.finish();
            }
        }
    }
}
