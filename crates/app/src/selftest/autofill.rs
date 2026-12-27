//! Gruppo "rustpass_auto": accessi compilati da soli, con un RustPass finto e credenziali finte.
//!
//! "localhost" ha una voce sola, "127.0.0.1" ne ha due. Ogni caso apre `rustpass.html` con un
//! modulo diverso e controlla tutti i campi della pagina, trappole comprese.

use super::super::{BrowserApp, SelfTest, shot};
use super::rustpass::{LOGINS, PAGE, answer, fake, leaks, only, state};
use super::{loaded, until};
use crate::rustpass_link as link;
use serde_json::json;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use ui::Action;
use ui::model::ThemeMode;
use ui::rustpass::{CardKind, Status};
use ui::shell::InfoBar;

const ONE: (&str, &str) = LOGINS[0];
const TWO: (&str, &str) = LOGINS[1];
/// Abbondante: un campo valido si riempie in meno di un secondo.
const QUIET: Duration = Duration::from_millis(3500);

type Fields = &'static [(&'static str, &'static str)];

/// (nome della prova, caso della pagina, campi attesi).
const FILLED: [(&str, &str, Fields); 6] = [
    (
        "modulo_semplice",
        "semplice",
        &[("utente", ONE.0), ("password", ONE.1)],
    ),
    (
        "accesso_accanto_all_iscrizione",
        "normale",
        &[("utente", ONE.0), ("password", ONE.1)],
    ),
    (
        "campi_in_un_componente",
        "ombra",
        &[("utente", ONE.0), ("password", ONE.1)],
    ),
    (
        "modulo_comparso_dopo",
        "tardi",
        &[("utente", ONE.0), ("password", ONE.1)],
    ),
    (
        "utente_gia_scritto_uguale",
        "scritto_uguale",
        &[("utente", ONE.0), ("password", ONE.1)],
    ),
    // la newsletter in fondo alla stessa pagina resta vuota
    ("primo_passaggio", "utente", &[("utente", ONE.0)]),
];

const EMPTY: [(&str, &str, Fields); 9] = [
    ("modulo_verso_un_altro_sito_mai", "altrove", &[]),
    ("iscrizione_mai", "iscrizione", &[]),
    ("iscrizione_senza_indizi_mai", "iscrizione_nuova", &[]),
    ("cambio_password_mai", "cambio", &[]),
    ("newsletter_mai", "newsletter", &[]),
    ("contatti_mai", "contatti", &[]),
    ("campi_nascosti_mai", "nascosto", &[]),
    (
        "utente_di_un_altro_mai",
        "scritto",
        &[("utente", "carla@altro.test")],
    ),
    (
        "password_gia_scritta_resta",
        "scritta",
        &[("password", "a-mano")],
    ),
];

fn open(t: &mut SelfTest, app: &mut BrowserApp, host: &str, case: &str) {
    let u = t.fixtures.url(&format!("/rustpass.html?caso={case}"));
    t.memo.tab = app.open_url(&u.replace("127.0.0.1", host), false);
}

/// Aspetta che i campi siano questi, e che nessun modulo sia partito da solo.
fn becomes(t: &mut SelfTest, app: &mut BrowserApp, name: &str, want: Fields) -> bool {
    let v = answer(app).unwrap_or_default();
    let sent = v["eventi"].to_string().contains("inviato");
    let ok = only(&v, want) && !sent;
    if !ok && t.settled(8) {
        t.settle = 0;
        state(app, t.memo.tab);
    }
    until(t, ok, name, if ok { String::new() } else { v.to_string() })
}

/// Dopo un'attesa abbondante i campi sono ancora questi.
fn stays(t: &mut SelfTest, app: &mut BrowserApp, tab: u64, name: &str, want: Fields) -> bool {
    if t.step_started.elapsed() < QUIET {
        return false;
    }
    let Some(v) = answer(app) else {
        if t.settled(8) {
            t.settle = 0;
            state(app, tab);
        }
        return false;
    };
    let ok = only(&v, want);
    t.check(name, ok, if ok { String::new() } else { v.to_string() });
    t.next();
    true
}

fn status(app: &BrowserApp) -> Option<Status> {
    match app.shell.rustpass_card.as_ref()?.kind {
        CardKind::Status(s) => Some(s),
        CardKind::Choose(_) => None,
    }
}

fn choices(app: &BrowserApp) -> usize {
    match app.shell.rustpass_card.as_ref().map(|c| &c.kind) {
        Some(CardKind::Choose(items)) => items.len(),
        _ => 0,
    }
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    match t.step {
        0 => {
            let dir = std::env::current_dir()
                .unwrap_or_default()
                .join("tests/fixtures/estensioni/rustpass");
            app.extension_review(&dir);
            let ws = app.model.active_ws.clone();
            app.cmd(
                "ext_install",
                &json!({format!("in:{ws}"): "true"}).to_string(),
            );
            fake::LOCALHOST.store(true, Relaxed);
            link::use_test_pipe(Some(fake::start()));
            app.model.theme = ThemeMode::Light;
            open(t, app, "localhost", "semplice");
            t.next();
        }
        // senza consenso, poi bloccato: un avviso accanto al campo, e nulla si apre da solo
        1 => {
            let ok = status(app) == Some(Status::Consent) && t.settled(20);
            if until(t, ok, "avviso_autorizza", String::new()) {
                shot(t, app, "auto_autorizza.png");
                t.check(
                    "nessuna_finestra_da_sola",
                    fake::OPENED.load(Relaxed) == 0,
                    "",
                );
            }
        }
        2 => {
            if t.settled(10) {
                app.cmd("rustpass_card_app", "");
                app.model.theme = ThemeMode::Dark;
                t.next();
            }
        }
        3 => {
            let ok = status(app) == Some(Status::Locked) && t.settled(20);
            if until(t, ok, "avviso_sblocca", String::new()) {
                shot(t, app, "auto_sblocca.png");
            }
        }
        4 => {
            if t.settled(10) {
                app.cmd("rustpass_card_app", "");
                t.next();
            }
        }
        5 => {
            let want = &[("utente", ONE.0), ("password", ONE.1)];
            if becomes(t, app, "dopo_lo_sblocco_compila", want) {
                t.check("avviso_sparito", app.shell.rustpass_card.is_none(), "");
                t.memo.numbers = vec![0.0];
                app.model.theme = ThemeMode::Light;
            }
        }
        // casi in cui i campi si riempiono da soli
        6 => {
            let i = t.memo.numbers[0] as usize;
            let Some((_, case, _)) = FILLED.get(i) else {
                t.memo.numbers = vec![0.0, f64::from(fake::FILLS.load(Relaxed))];
                t.step = 20;
                return;
            };
            open(t, app, "localhost", case);
            t.next();
        }
        7 => {
            let i = t.memo.numbers[0] as usize;
            let (name, _, want) = FILLED[i];
            if becomes(t, app, name, want) {
                shot(t, app, &format!("auto_{}.png", FILLED[i].1));
                if i == 0 {
                    // il cursore e' nel campo giusto: Invio manda il modulo
                    t.step = 10;
                } else {
                    t.memo.numbers[0] += 1.0;
                    t.step = 6;
                }
            }
        }
        10 => {
            if t.settled(20) {
                for kind in ["keyDown", "keyUp"] {
                    let key = json!({"type": kind, "key": "Enter", "code": "Enter",
                        "windowsVirtualKeyCode": 13, "text": if kind == "keyDown" { "\r" } else { "" }});
                    let _ = app
                        .engine
                        .devtools(id, "Input.dispatchKeyEvent", &key.to_string(), 0);
                }
                t.next();
            }
        }
        11 => {
            let v = answer(app).unwrap_or_default();
            let ok = v["eventi"].to_string().contains("inviato");
            if !ok && t.settled(8) {
                t.settle = 0;
                state(app, id);
            }
            let detail = format!("cursore in {}", v["fuoco"]);
            if until(t, ok, "basta_premere_invio", detail) {
                t.memo.numbers[0] = 1.0;
                t.step = 6;
            }
        }
        // casi in cui non si scrive nulla, e la password non si chiede nemmeno
        20 => {
            let i = t.memo.numbers[0] as usize;
            let Some((_, case, _)) = EMPTY.get(i) else {
                let same = f64::from(fake::FILLS.load(Relaxed)) == t.memo.numbers[1];
                t.check("password_mai_chieste_per_nulla", same, "");
                t.step = 30;
                return;
            };
            open(t, app, "localhost", case);
            t.next();
        }
        21 => {
            let i = t.memo.numbers[0] as usize;
            let (name, _, want) = EMPTY[i];
            if stays(t, app, id, name, want) {
                t.memo.numbers[0] += 1.0;
                t.step = 20;
            }
        }
        // due passaggi nella stessa pagina
        30 => {
            open(t, app, "localhost", "due_passi");
            t.next();
        }
        31 => {
            if becomes(t, app, "due_passi_utente", &[("utente", ONE.0)]) {
                let _ = app.engine.eval(id, "avanti()");
            }
        }
        32 => {
            let want = &[("password", ONE.1)];
            if becomes(t, app, "due_passi_password", want) {
                open(t, app, "localhost", "due_passi_altro");
            }
        }
        // al secondo passaggio la pagina mostra un altro utente
        33 => {
            if stays(t, app, id, "due_passi_di_un_altro_mai", &[]) {
                // in chiaro, fuori da questo PC: nessuna domanda a RustPass
                fake::ASKED.lock().unwrap().clear();
                open(t, app, "prova.localhost", "semplice");
            }
        }
        34 => {
            if stays(t, app, id, "senza_https_mai", &[]) {
                let asked = fake::ASKED.lock().unwrap().join(" ");
                t.check("senza_https_nessuna_domanda", asked.is_empty(), asked);
                fake::EMPTY.store(true, Relaxed);
                open(t, app, "localhost", "semplice");
            }
        }
        35 => {
            if stays(t, app, id, "sito_senza_voci", &[]) {
                t.check(
                    "sito_senza_voci_nessun_avviso",
                    app.shell.rustpass_card.is_none(),
                    "",
                );
                fake::EMPTY.store(false, Relaxed);
                open(t, app, "localhost", "semplice");
            }
        }
        // pagina segnalata dallo scudo
        36 => {
            app.shell
                .info_bar(InfoBar::new(&format!("shield{id}"), "Prova", &[]));
            if stays(t, app, id, "segnalata_dallo_scudo_mai", &[]) {
                app.shell.close_info_bar(&format!("shield{id}"));
                app.feat.settings.rustpass_autofill = false;
                open(t, app, "localhost", "semplice");
            }
        }
        37 => {
            if stays(t, app, id, "interruttore_spento", &[]) {
                app.feat.settings.rustpass_autofill = true;
                open(t, app, "127.0.0.1", "semplice");
            }
        }
        // piu' voci e nessuna scelta: si chiede accanto al campo, senza scrivere
        38 => {
            if stays(t, app, id, "piu_voci_non_indovina", &[]) {
                t.check(
                    "piu_voci_elenco",
                    choices(app) == 2,
                    choices(app).to_string(),
                );
                shot(t, app, "auto_scelta.png");
            }
        }
        39 => {
            if t.settled(10) {
                let c = app.shell.rustpass_card.clone().map(|c| c.kind);
                if let Some(CardKind::Choose(items)) = c
                    && let Some(i) = items.iter().find(|i| i.user == TWO.0)
                {
                    app.cmd("rustpass_pick", &i.id);
                }
                t.next();
            }
        }
        40 => {
            let want = &[("utente", TWO.0), ("password", TWO.1)];
            if becomes(t, app, "scelta_inserita", want) {
                open(t, app, "127.0.0.1", "semplice");
            }
        }
        41 => {
            let want = &[("utente", TWO.0), ("password", TWO.1)];
            if becomes(t, app, "ricorda_la_scelta", want) {
                t.memo.numbers = vec![f64::from(fake::FILLS.load(Relaxed))];
                t.memo.other = id;
                open(t, app, "localhost", "semplice");
            }
        }
        // RustPass sta rispondendo e la persona passa a un'altra scheda, o la pagina cambia sito
        42 => {
            let asked = f64::from(fake::FILLS.load(Relaxed)) > t.memo.numbers[0];
            if until(t, asked, "richiesta_partita", String::new()) {
                t.memo.temp = id;
                app.apply(Action::Activate(t.memo.other));
            }
        }
        43 => {
            if stays(t, app, t.memo.temp, "scheda_lasciata_resta_vuota", &[]) {
                app.apply(Action::Activate(t.memo.temp));
            }
        }
        44 => {
            let want = &[("utente", ONE.0), ("password", ONE.1)];
            if becomes(t, app, "al_ritorno_compila", want) {
                t.memo.numbers = vec![f64::from(fake::FILLS.load(Relaxed))];
                open(t, app, "localhost", "semplice");
            }
        }
        45 => {
            let asked = f64::from(fake::FILLS.load(Relaxed)) > t.memo.numbers[0];
            if until(t, asked, "seconda_richiesta_partita", String::new()) {
                fake::EMPTY.store(true, Relaxed);
                let u = t.fixtures.url("/rustpass.html?caso=semplice");
                let _ = app.engine.load_url(id, &u);
            }
        }
        46 => {
            if loaded(app, id, PAGE) && stays(t, app, id, "altro_sito_nella_stessa_scheda", &[]) {
                fake::EMPTY.store(false, Relaxed);
                open(t, app, "localhost", "semplice");
                app.agent_used(t.memo.tab);
            }
        }
        // scheda usata da Claude: solo quando la persona la riprende
        47 => {
            if stays(t, app, id, "scheda_di_claude_mai", &[]) {
                app.apply(Action::Reload { hard: false });
            }
        }
        48 => {
            let want = &[("utente", ONE.0), ("password", ONE.1)];
            if becomes(t, app, "ripresa_dalla_persona_compila", want) {
                // bloccato di nuovo: chiuso l'avviso, le pagine dopo restano in pace
                fake::OPENED.store(1, Relaxed);
                open(t, app, "localhost", "semplice");
            }
        }
        49 => {
            let ok = status(app) == Some(Status::Locked);
            if until(t, ok, "avviso_se_si_blocca", String::new()) {
                app.cmd("rustpass_card_x", "");
                open(t, app, "localhost", "semplice");
            }
        }
        50 => {
            if stays(t, app, id, "bloccato_mai", &[]) {
                t.check(
                    "avviso_chiuso_non_insiste",
                    app.shell.rustpass_card.is_none(),
                    "",
                );
                app.shell.close_popovers();
            }
        }
        _ => {
            if !t.settled(20) {
                return;
            }
            let mut found = Vec::new();
            leaks(app.paths.root(), &mut found);
            t.check(
                "nessuna_password_nei_file",
                found.is_empty(),
                format!("{found:?}"),
            );
            t.check("no_crash", true, "");
            link::use_test_pipe(None);
            t.finish();
        }
    }
}
