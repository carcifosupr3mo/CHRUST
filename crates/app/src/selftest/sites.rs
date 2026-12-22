//! Gruppo "siti": un sito usa e getta non lascia cookie ne' archiviazione, gli altri restano;
//! scadenza a giorni con avviso, permessi revocabili, conferma prima di uscire da un accesso.

use super::super::{BrowserApp, SelfTest, nav, shot};
use super::until;
use crate::fixtures;
use ui::Action;
use ui::model::Tool;

const DAY: i64 = 24 * 3_600_000;
const SITE: &str = "usa.localhost";

/// Cio' che la pagina ha trovato all'apertura: cookie, localStorage e IndexedDB.
fn found(host: &str) -> Vec<String> {
    fixtures::notes()
        .iter()
        .filter_map(|n| n.strip_prefix(&format!("{host}: ")).map(str::to_string))
        .collect()
}

fn go(t: &SelfTest, app: &mut BrowserApp, host: &str) {
    app.open_url(&t.fixtures.url_on(host, "/memoria.html"), false);
}

fn keep(app: &BrowserApp) -> crate::app::Keep {
    app.sites.list.first().cloned().unwrap_or_default()
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let (usa, altro) = (found("usa"), found("altro"));
    let last = |v: &[String]| v.last().cloned().unwrap_or_default();
    match t.step {
        0 => {
            nav(app, &t.fixtures.url_on("usa", "/memoria.html"));
            t.next();
        }
        1 => {
            if until(t, usa.len() == 1, "primo_sito", String::new()) {
                go(t, app, "altro");
            }
        }
        2 => {
            if until(t, altro.len() == 1, "secondo_sito", String::new()) {
                // tutti e due ricordano, come sempre
                go(t, app, "usa");
            }
        }
        3 => {
            if until(t, usa.len() == 2, "prima_ricorda", String::new()) {
                t.check("tutto_ritrovato", last(&usa) == "c l d", last(&usa));
                app.apply(Action::OpenPage(Tool::Sites.page()));
            }
        }
        4 => {
            let tr = app.sites.traces.clone();
            let ok = tr.host == SITE && tr.cookies == Some(1) && tr.bytes.is_some();
            if ok && t.settle < 12 {
                t.settle += 1;
                if t.settle == 8 {
                    shot(t, app, "siti.png");
                }
                return;
            }
            if until(t, ok, "pannello_con_i_dati_presenti", format!("{tr:?}")) {
                app.cmd("site_keep", &format!("{SITE}\t0"));
            }
        }
        // le schede del sito ripartono in un'identita' temporanea; il profilo di tutti e' pulito
        5 => {
            if t.settled(60) {
                fixtures::clear_notes();
                let clean = app
                    .model
                    .tabs
                    .iter()
                    .filter(|x| x.url.contains(SITE))
                    .map(|x| x.id)
                    .collect::<Vec<_>>();
                for id in clean {
                    app.apply(Action::CloseTab(id));
                }
                go(t, app, "usa");
                t.next();
            }
        }
        6 => {
            if until(t, usa.len() == 1, "usa_e_getta_si_apre", String::new()) {
                t.check("riparte_da_zero", last(&usa) == "niente", last(&usa));
                t.check(
                    "in_una_identita_temporanea",
                    app.model.active_tab().is_some_and(|x| x.is_temporary()),
                    "",
                );
                app.apply(Action::CloseActive);
                go(t, app, "usa");
            }
        }
        7 => {
            if until(t, usa.len() == 2, "riaperto", String::new()) {
                t.check(
                    "chiusa_la_scheda_non_resta_nulla",
                    last(&usa) == "niente",
                    last(&usa),
                );
                go(t, app, "altro");
            }
        }
        8 => {
            if until(t, altro.len() == 1, "l_altro_sito", String::new()) {
                t.check(
                    "gli_altri_ricordano_ancora",
                    last(&altro) == "c l d",
                    last(&altro),
                );
                // spento: il sito torna nel profilo di tutti, che dev'essere pulito
                app.settings_set("disposable_sites", "false");
                go(t, app, "usa");
            }
        }
        9 => {
            if until(t, usa.len() == 3, "nel_profilo_di_tutti", String::new()) {
                t.check(
                    "dati_di_prima_eliminati_dal_profilo",
                    last(&usa) == "niente"
                        && app.model.active_tab().is_some_and(|x| !x.is_temporary()),
                    last(&usa),
                );
                app.settings_set("disposable_sites", "true");
                app.cmd("site_keep", &format!("{SITE}\t7"));
                t.settle = 0;
            }
        }
        10 => {
            if t.settled(60) {
                fixtures::clear_notes();
                go(t, app, "usa");
                t.next();
            }
        }
        11 => {
            let k = keep(app);
            let here = app
                .model
                .active_tab()
                .is_some_and(|x| x.identity == k.identity && !k.identity.is_empty());
            if until(
                t,
                !usa.is_empty() && here,
                "sito_a_giorni",
                format!("{usa:?}"),
            ) {
                go(t, app, "usa");
                t.memo.numbers = vec![usa.len() as f64];
            }
        }
        12 => {
            let ok = usa.len() as f64 > t.memo.numbers[0] && last(&usa) == "c l d";
            if until(t, ok, "a_giorni_ricorda", format!("{usa:?}")) {
                // sette giorni dopo, con il PC spento nel frattempo: prima l'avviso
                let now = keep(app).since + 9 * DAY;
                app.sites_expire(now);
                t.check(
                    "alla_scadenza_prima_avvisa",
                    app.shell.has_info_bar(&format!("site_{SITE}")) && keep(app).warned == now,
                    "",
                );
                let id = keep(app).identity;
                app.sites_expire(now + DAY / 2);
                t.check("un_giorno_di_tempo", keep(app).identity == id, "");
                app.cmd("site_more", SITE);
                t.check(
                    "il_periodo_si_puo_rinnovare",
                    keep(app).warned == 0 && storage::now_ms() - keep(app).since < 60_000,
                    "",
                );
                t.memo.text = id;
                let now = keep(app).since + 9 * DAY;
                app.sites_expire(now);
                app.sites_expire(now + DAY);
                t.check(
                    "scaduto_cambia_identita",
                    keep(app).identity != t.memo.text && !keep(app).identity.is_empty(),
                    "",
                );
            }
        }
        13 => {
            let left = std::fs::read_dir(app.identity_data(&t.memo.text).join("Network"))
                .is_ok_and(|d| d.count() > 0);
            if until(t, !left, "dati_scaduti_eliminati_dal_disco", String::new()) {
                fixtures::clear_notes();
                go(t, app, "usa");
            }
        }
        14 => {
            if until(t, !usa.is_empty(), "nuovo_periodo", String::new()) {
                t.check("nuovo_periodo_da_zero", last(&usa) == "niente", last(&usa));
                // permessi: si vedono e si revocano dal pannello
                let id = app.model.active;
                let url = app.engine.url(id).unwrap_or_default();
                let _ = app.engine.set_permission(id, &url, 3, Some(true));
                t.memo.tab = id;
            }
        }
        15 => {
            if t.settled(15) {
                app.apply(Action::OpenPage(Tool::Sites.page()));
                t.next();
            }
        }
        16 => {
            let p = app.sites.traces.permissions.clone();
            if until(
                t,
                p == [(3, true)],
                "permesso_nel_pannello",
                format!("{p:?}"),
            ) {
                app.cmd("site_permission", "3");
            }
        }
        17 => {
            if t.settled(15) {
                app.model.activate(t.memo.tab);
                app.apply(Action::OpenPage(Tool::Sites.page()));
                t.next();
            }
        }
        18 => {
            if !t.settled(25) {
                return;
            }
            let p = app.sites.traces.permissions.clone();
            t.check("permesso_revocato", p.is_empty(), format!("{p:?}"));
            // accesso in una scheda usa e getta: chiudendola si viene avvisati
            app.cmd("site_keep", &format!("{SITE}\t0"));
            app.open_url(&t.fixtures.url_on("usa", "/login.html"), false);
            t.memo.tab = app.model.active;
            t.next();
        }
        19 => {
            let ok = app
                .model
                .tab(t.memo.tab)
                .is_some_and(|x| x.is_temporary() && !x.loading && !x.title.is_empty());
            if ok && !t.settled(10) {
                return;
            }
            if until(t, ok, "accesso_usa_e_getta", String::new()) {
                let _ = app.engine.eval(
                    t.memo.tab,
                    "document.querySelector('input[type=password]').value='x-Finta-1';document.dispatchEvent(new Event('submit'))",
                );
                t.settle = 0;
            }
        }
        20 => {
            if !t.settled(20) {
                return;
            }
            app.apply(Action::CloseTab(t.memo.tab));
            t.check(
                "prima_di_uscire_avvisa",
                app.model.tab(t.memo.tab).is_some() && app.shell.has_info_bar("site_hold"),
                "",
            );
            app.cmd("site_close", &t.memo.tab.to_string());
            t.check("poi_si_chiude", app.model.tab(t.memo.tab).is_none(), "");
            go(t, app, "altro");
            t.memo.numbers = vec![altro.len() as f64];
            t.next();
        }
        _ => {
            let ok = altro.len() as f64 > t.memo.numbers[0] && last(&altro) == "c l d";
            if until(t, ok, "alla_fine_gli_altri_ricordano", format!("{altro:?}")) {
                t.finish();
            }
        }
    }
}
