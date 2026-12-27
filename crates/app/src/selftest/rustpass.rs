//! Gruppo "rustpass": il riquadro delle password dall'inizio alla fine, con credenziali finte.
//!
//! Da solo usa un RustPass finto. Con `CHRUST_TEST_RUSTPASS=<nome del canale>`
//! (`scripts/prova_rustpass.py`) parla con il servizio vero di RustPass, su un vault finto.

use super::super::{BrowserApp, STEP_TIMEOUT, SelfTest, shot};
use super::{loaded, until};
use crate::rustpass_link::{self as link, EXTENSION_ID};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use ui::Action;
use ui::model::ThemeMode;
use ui::rustpass::{ExtOpen, Status};

const TAG: u64 = 7_800;
pub(super) const PAGE: &str = "Fixture RustPass";
/// (utente, password): le stesse del servizio di prova di RustPass (`ipc.rs`).
pub(super) const LOGINS: [(&str, &str); 2] = [
    ("mario.finto", "Finta#Uno-1"),
    ("lucia.finta", "Finta'Due\"\\-2"),
];

pub(super) fn state(app: &BrowserApp, tab: u64) {
    let js = "({stato:window.stato,eventi:window.eventi,fuoco:(document.activeElement||{}).id})";
    let _ = app.engine.eval_cb(tab, js, TAG);
}

pub(super) fn answer(app: &mut BrowserApp) -> Option<Value> {
    let i = app.res.evals.iter().rposition(|e| e.1 == TAG)?;
    serde_json::from_str(&app.res.evals.remove(i).2).ok()
}

fn open_panel(app: &mut BrowserApp) {
    let mut actions = Vec::new();
    // come dal pulsante: prima l'elenco delle estensioni, poi il riquadro allo stesso posto
    app.shell.debug_popup("ext");
    app.shell.open_rustpass(&mut actions);
    for a in actions {
        app.apply(a);
    }
}

/// Prima voce con questo utente, come se la persona la scegliesse.
fn choose(app: &mut BrowserApp, user: &str) -> bool {
    let id = |i: &&ui::rustpass::Login| i.user == user;
    let Some(id) = app
        .shell
        .rustpass
        .items
        .iter()
        .find(id)
        .map(|i| i.id.clone())
    else {
        return false;
    };
    app.apply(Action::Cmd {
        name: "rustpass_fill".into(),
        arg: id,
    });
    true
}

/// Solo questi campi sono scritti; tutti gli altri, trappole comprese, restano vuoti.
pub(super) fn only(v: &Value, expected: &[(&str, &str)]) -> bool {
    let fields = v["stato"].as_object();
    fields.is_some_and(|f| {
        f.iter().all(|(k, v)| {
            let want = expected.iter().find(|e| e.0 == k).map_or("", |e| e.1);
            v == want
        }) && expected.iter().all(|e| f.contains_key(e.0))
    })
}

/// Elenca le password finte rimaste nei file del profilo. Mai il loro testo nel resoconto.
pub(super) fn leaks(dir: &Path, found: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.is_dir() {
            leaks(&path, found);
        } else if let Ok(bytes) = std::fs::read(&path) {
            let has = |s: &[u8]| bytes.windows(s.len()).any(|w| w == s);
            let wide = |s: &str| {
                s.encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>()
            };
            if LOGINS
                .iter()
                .any(|l| has(l.1.as_bytes()) || has(&wide(l.1)))
            {
                found.push(path);
            }
        }
    }
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    let ready = app.shell.rustpass.status == Status::Ready && !app.shell.rustpass.items.is_empty();
    match t.step {
        0 => {
            let dir = std::env::current_dir()
                .unwrap_or_default()
                .join("tests/fixtures/estensioni/rustpass");
            // qui ogni voce la sceglie la persona
            app.feat.settings.rustpass_autofill = false;
            app.extension_review(&dir);
            let ws = app.model.active_ws.clone();
            app.cmd(
                "ext_install",
                &json!({format!("in:{ws}"): "true"}).to_string(),
            );
            t.memo.tab = app.open_url(&t.fixtures.url("/rustpass.html"), false);
            t.next();
        }
        1 => {
            let open = app.shell.extensions.first().map(|e| e.1.clone());
            let ok = loaded(app, id, PAGE)
                && app.exts.list.first().is_some_and(|e| e.id == EXTENSION_ID)
                && open == Some(ExtOpen::Passwords);
            if until(t, ok, "estensione_riconosciuta", app.exts.error.clone()) {
                link::use_test_pipe(None);
                // meta' delle immagini in scuro, meta' in chiaro
                app.model.theme = ThemeMode::Dark;
                open_panel(app);
            }
        }
        2 => {
            let ok = app.shell.rustpass.status == Status::NotRunning && t.settled(8);
            if until(t, ok, "dice_che_rustpass_e_chiuso", String::new()) {
                shot(t, app, "rustpass_chiuso.png");
                let real = std::env::var("CHRUST_TEST_RUSTPASS").ok();
                t.memo.text = if real.is_some() { "vero" } else { "finto" }.into();
                link::use_test_pipe(Some(real.unwrap_or_else(fake::start)));
                t.memo.numbers.clear();
            }
        }
        // si aggiorna da solo: prima manca il consenso, poi (con quello finto) lo sblocco
        3 => {
            let status = app.shell.rustpass.status;
            let step = match status {
                Status::Consent => 1.0,
                Status::Locked => 2.0,
                _ => 0.0,
            };
            if step > 0.0 && t.memo.numbers.last() != Some(&step) {
                if !t.settled(8) {
                    return;
                }
                t.settle = 0;
                shot(t, app, &format!("rustpass_{status:?}.png").to_lowercase());
                t.memo.numbers.push(step);
                app.model.theme = ThemeMode::Light;
                app.cmd("rustpass_app", "");
                return;
            }
            let want: &[f64] = if t.memo.text == "vero" {
                &[1.0]
            } else {
                &[1.0, 2.0]
            };
            let ok = ready && t.memo.numbers == want;
            let detail = format!("RustPass {}: {status:?}", t.memo.text);
            until(t, ok, "consenso_sblocco_e_voci", detail);
        }
        4 => {
            if t.settled(24) {
                app.model.theme = ThemeMode::Dark;
                app.shell.rustpass.query = "banca".into();
                app.cmd("rustpass_search", "");
                t.next();
                return;
            }
            // la foto si prende al disegno successivo: si cambia qualcosa solo dopo
            if t.settle != 9 {
                return;
            }
            shot(t, app, "rustpass_voci.png");
            let panel = &app.shell.rustpass;
            let users: Vec<_> = panel.items.iter().map(|i| i.user.clone()).collect();
            let ok =
                panel.items.len() == 2 && panel.total == 3 && panel.items.iter().all(|i| i.here);
            t.check("solo_le_voci_del_sito", ok, users.join(", "));
        }
        5 => {
            let items = &app.shell.rustpass.items;
            let ok = items.len() == 1 && !items[0].here && t.settled(8);
            if until(t, ok, "cerca_le_altre", String::new()) {
                shot(t, app, "rustpass_ricerca.png");
                // di un altro sito: chiederla non deve scrivere nulla
                choose(app, "carla");
            }
        }
        6 => {
            if t.settled(30) {
                state(app, id);
                t.next();
            }
        }
        7 => {
            let Some(v) = answer(app) else {
                return;
            };
            t.check("altro_sito_mai_inserito", only(&v, &[]), v.to_string());
            app.shell.rustpass.query.clear();
            app.cmd("rustpass_search", "");
            t.next();
        }
        8 => {
            if ready && app.shell.rustpass.items.len() == 2 {
                choose(app, LOGINS[0].0);
                t.next();
            }
        }
        // campi giusti, con gli eventi: gli altri moduli e le trappole restano vuoti
        9 => fields(
            t,
            app,
            "campi_giusti",
            &[("utente", LOGINS[0].0), ("password", LOGINS[0].1)],
        ),
        10 => {
            let ok = !app.shell.rustpass_open() && app.shell.rustpass.items.is_empty();
            if until(t, ok, "riquadro_chiuso_e_vuoto", String::new()) {
                shot(t, app, "rustpass_inserita.png");
                reopen(t, app, "ombra");
            }
        }
        11 => pick(t, app, 1),
        12 => fields(
            t,
            app,
            "campi_in_un_componente_e_caratteri_speciali",
            &[("utente", LOGINS[1].0), ("password", LOGINS[1].1)],
        ),
        13 => {
            reopen(t, app, "utente");
            t.next();
        }
        14 => pick(t, app, 0),
        15 => fields(t, app, "accesso_in_due_pagine", &[("utente", LOGINS[0].0)]),
        16 => {
            reopen(t, app, "vuota");
            t.next();
        }
        17 => pick(t, app, 0),
        18 => {
            let ok = app.shell.rustpass_open() && !app.shell.rustpass.note.is_empty();
            if until(
                t,
                ok,
                "dice_se_mancano_i_campi",
                app.shell.rustpass.note.clone(),
            ) {
                shot(t, app, "rustpass_senza_campi.png");
            }
        }
        // scelta la voce, la persona passa subito a un'altra scheda dello stesso sito
        19 => {
            if !app.shell.rustpass.note.is_empty() {
                if t.settled(16) {
                    t.settle = 0;
                    app.shell.close_popovers();
                    reopen(t, app, "normale");
                }
            } else if !app.shell.rustpass_open() {
                if loaded(app, id, PAGE) && t.settled(10) {
                    open_panel(app);
                }
            } else if ready && choose(app, LOGINS[0].0) {
                t.memo.other = id;
                t.memo.tab = app.open_url(&t.fixtures.url("/rustpass.html?altra"), false);
                t.next();
            }
        }
        20 => {
            if loaded(app, id, PAGE) && t.settled(40) {
                state(app, t.memo.other);
                t.next();
            }
        }
        21 => {
            let Some(v) = answer(app) else {
                return;
            };
            t.check("non_nella_scheda_lasciata", only(&v, &[]), v.to_string());
            state(app, id);
            t.next();
        }
        22 => {
            let Some(v) = answer(app) else {
                return;
            };
            t.check("non_nella_scheda_nuova", only(&v, &[]), v.to_string());
            // stesso computer, altro nome: per RustPass e per il browser e' un altro sito
            let u = t
                .fixtures
                .url("/rustpass.html")
                .replace("127.0.0.1", "localhost");
            t.memo.tab = app.open_url(&u, false);
            t.next();
        }
        23 => {
            if !app.shell.rustpass_open() {
                if loaded(app, id, PAGE) && t.settled(10) {
                    open_panel(app);
                }
                return;
            }
            let panel = &app.shell.rustpass;
            let ok = panel.status == Status::Ready && panel.site == "localhost";
            let empty = panel.items.is_empty();
            if ok {
                t.check("altro_sito_senza_voci", empty, "");
                t.memo.temp = id;
                t.settle = 0;
                t.next();
            }
        }
        24 => {
            if t.settled(24) {
                app.shell.close_popovers();
                app.apply(Action::Activate(t.memo.other));
                t.next();
            } else if t.settle == 9 {
                shot(t, app, "rustpass_altro_sito.png");
            }
        }
        // risposta in ritardo: scelta la voce su un sito, il riquadro si riapre su un altro
        25 => {
            if !app.shell.rustpass_open() {
                if t.settled(10) {
                    open_panel(app);
                }
            } else if ready && choose(app, LOGINS[0].0) {
                app.shell.close_popovers();
                app.apply(Action::Activate(t.memo.temp));
                open_panel(app);
                t.next();
            }
        }
        26 => {
            if t.settled(60) {
                state(app, t.memo.temp);
                t.next();
            }
        }
        27 => {
            let Some(v) = answer(app) else {
                return;
            };
            t.check("risposta_in_ritardo_scartata", only(&v, &[]), "");
            app.shell.close_popovers();
            app.apply(Action::NewTab);
            t.next();
        }
        // dalla Nuova scheda, senza nessun sito aperto: il riquadro si apre e resta aperto
        28 => {
            if !t.settled(15) {
                return;
            }
            if t.settle == 16 {
                open_panel(app);
            } else if t.settle == 60 {
                shot(t, app, "rustpass_nuova_scheda.png");
            } else if t.settle > 75 {
                let ok = app.shell.rustpass_open() && app.shell.rustpass.status == Status::Ready;
                t.check("si_apre_dalla_nuova_scheda", ok, "");
                app.shell.close_popovers();
                t.next();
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
    if t.step_started.elapsed() > STEP_TIMEOUT + STEP_TIMEOUT / 4 {
        t.check(&format!("passo_{}", t.step), false, "tempo scaduto");
        t.finish();
    }
}

fn reopen(t: &mut SelfTest, app: &mut BrowserApp, case: &str) {
    let u = t.fixtures.url(&format!("/rustpass.html?caso={case}"));
    t.memo.tab = app.open_url(&u, false);
}

/// Apre il riquadro sulla pagina appena caricata e sceglie una voce.
fn pick(t: &mut SelfTest, app: &mut BrowserApp, login: usize) {
    if !app.shell.rustpass_open() {
        if loaded(app, t.memo.tab, PAGE) && t.settled(10) {
            open_panel(app);
        }
    } else if app.shell.rustpass.status == Status::Ready && choose(app, LOGINS[login].0) {
        t.next();
    }
}

fn fields(t: &mut SelfTest, app: &mut BrowserApp, name: &str, expected: &[(&str, &str)]) {
    let v = answer(app).unwrap_or_default();
    // il modulo non si invia mai da solo
    let sent = v["eventi"].to_string().contains("inviato");
    let ok = only(&v, expected) && !sent;
    if !ok && t.settled(8) {
        t.settle = 0;
        state(app, t.memo.tab);
    }
    let detail = if ok { String::new() } else { v.to_string() };
    until(t, ok, name, detail);
}

/// RustPass finto: chiede il consenso, poi lo sblocco, poi risponde con voci finte.
pub(super) mod fake {
    use super::LOGINS;
    use serde_json::{Value, json};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::windows::io::FromRawHandle;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE,
    };
    use windows::core::HSTRING;

    /// 0: manca il consenso, 1: bloccato, poi pronto.
    pub(in super::super) static OPENED: AtomicU32 = AtomicU32::new(0);
    /// "localhost" ha una voce.
    pub(in super::super) static LOCALHOST: AtomicBool = AtomicBool::new(false);
    /// Nessun sito ha voci.
    pub(in super::super) static EMPTY: AtomicBool = AtomicBool::new(false);
    /// Password chieste.
    pub(in super::super) static FILLS: AtomicU32 = AtomicU32::new(0);
    /// Siti di cui si e' chiesto qualcosa.
    pub(in super::super) static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    pub(in super::super) fn start() -> String {
        let name = format!("chrust-prova-rustpass-{}", std::process::id());
        let path = HSTRING::from(format!(r"\\.\pipe\{name}"));
        // SAFETY: nome valido per tutta la chiamata, nessun descrittore di sicurezza.
        let pipe = unsafe {
            CreateNamedPipeW(
                &path,
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                None,
            )
        };
        let raw = pipe.0 as isize;
        std::thread::spawn(move || serve(HANDLE(raw as _)));
        name
    }

    fn serve(pipe: HANDLE) {
        // SAFETY: l'handle e' nostro e da qui in poi lo possiede `file`.
        let mut file = unsafe { File::from_raw_handle(pipe.0) };
        loop {
            // SAFETY: handle valido finche' vive `file`, chiamate senza buffer.
            unsafe {
                if let Err(e) = ConnectNamedPipe(pipe, None)
                    && e.code() != ERROR_PIPE_CONNECTED.to_hresult()
                {
                    return;
                }
            }
            if let Some(ask) = read(&mut file) {
                let reply = answer(&ask).to_string();
                let _ = file.write_all(&(reply.len() as u32).to_le_bytes());
                let _ = file.write_all(reply.as_bytes());
                let _ = file.sync_all();
            }
            // SAFETY: come sopra.
            let _ = unsafe { DisconnectNamedPipe(pipe) };
        }
    }

    fn read(file: &mut File) -> Option<Value> {
        let mut length = [0; 4];
        file.read_exact(&mut length).ok()?;
        let mut body = vec![0; (u32::from_le_bytes(length) as usize).min(4096)];
        file.read_exact(&mut body).ok()?;
        serde_json::from_slice(&body).ok()
    }

    fn answer(ask: &Value) -> Value {
        let error = |code: &str| json!({"ok": false, "error": code});
        if ask["cmd"] == "open" {
            OPENED.fetch_add(1, Relaxed);
            return json!({"ok": true});
        }
        let site = ask["domain"].as_str().unwrap_or_default();
        ASKED.lock().unwrap().push(site.into());
        match OPENED.load(Relaxed) {
            0 => return error("consent"),
            1 => return error("locked"),
            _ => {}
        }
        let count = match site {
            _ if EMPTY.load(Relaxed) => 0,
            "127.0.0.1" => 2,
            s if LOCALHOST.load(Relaxed) && s.ends_with("localhost") => 1,
            _ => 0,
        };
        let id = |i: usize| format!("{i:032x}");
        match ask["cmd"].as_str() {
            Some("fill") => match (0..count).find(|i| ask["id"] == id(*i)) {
                Some(i) => {
                    FILLS.fetch_add(1, Relaxed);
                    // il tempo di cambiare sito mentre la risposta arriva
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    json!({"ok": true, "user": LOGINS[i].0, "password": LOGINS[i].1})
                }
                _ => error("other_site"),
            },
            Some("list") if ask["query"].is_string() => json!({"ok": true, "total": 3, "items": [
                {"id": id(2), "title": "Banca finta", "user": "carla",
                 "host": "banca-finta.test", "here": false}
            ]}),
            Some("list") if count > 0 => {
                let titles = ["Sito di prova", "Secondo utente"];
                let items: Vec<Value> = (0..count)
                    .map(|i| {
                        json!({"id": id(i), "title": titles[i], "user": LOGINS[i].0,
                            "host": site, "here": true})
                    })
                    .collect();
                json!({"ok": true, "total": 3, "items": items})
            }
            Some("list") => json!({"ok": true, "total": 3, "items": []}),
            _ => error("bad_request"),
        }
    }
}
