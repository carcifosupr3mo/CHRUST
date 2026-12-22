//! Gruppo "media": tre schede che suonano controllate insieme, mini-player che resta cambiando
//! workspace, audio abbassato durante una chiamata e poi ripristinato.

use super::super::{BrowserApp, SelfTest, nav, shot};
use super::until;
use ui::Action;
use ui::model::Tool;

/// Finestre sempre in primo piano e visibili del motore: il mini-player.
fn mini_player(app: &BrowserApp) -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindowVisible,
        WS_EX_TOPMOST,
    };
    struct Look {
        pid: u32,
        found: bool,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        // SAFETY: `l` e' il puntatore passato qui sotto, valido per tutta l'enumerazione.
        let look = unsafe { &mut *(l.0 as *mut Look) };
        let mut pid = 0u32;
        // SAFETY: `h` arriva dall'enumerazione; `pid` e' un puntatore valido.
        unsafe {
            GetWindowThreadProcessId(h, Some(&mut pid));
            let top = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            if pid == look.pid && top && IsWindowVisible(h).as_bool() {
                look.found = true;
            }
        }
        true.into()
    }
    let mut look = Look {
        pid: app.engine.browser_pid().unwrap_or(0),
        found: false,
    };
    // SAFETY: `look` vive per tutta la chiamata, che e' sincrona.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut look as isize)) };
    look.found
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let ids: Vec<u64> = t.memo.numbers.iter().map(|n| *n as u64).collect();
    let get = |app: &BrowserApp, i: usize| {
        ids.get(i)
            .and_then(|t| app.media.tabs.get(t))
            .cloned()
            .unwrap_or_default()
    };
    let near = |a: f64, b: f64| (a - b).abs() < 0.003;
    match t.step {
        0 => {
            app.apply(Action::NewWorkspace);
            let first = app.model.workspaces[0].id.clone();
            app.apply(Action::SwitchWorkspace(first));
            nav(app, &t.fixtures.url("/video.html?1"));
            let a = app.model.active;
            let b = app.open_url(&t.fixtures.url("/video.html?2"), false);
            t.memo.numbers = vec![a as f64, b as f64];
            t.next();
        }
        1 => {
            // una scheda alla volta: la pagina nasce quando si vede
            if app.media.tabs.len() < 2 {
                if t.settled(30) {
                    t.settle = 0;
                    let other = ids.iter().find(|i| !app.media.tabs.contains_key(i));
                    app.model.activate(other.copied().unwrap_or(ids[0]));
                }
                if t.step_started.elapsed() > super::STEP_TIMEOUT {
                    until(t, false, "prime_due_schede", String::new());
                }
                return;
            }
            let c = app.open_url(&t.fixtures.url("/video.html?3"), false);
            t.memo.numbers.push(c as f64);
            t.next();
        }
        2 => {
            let ok = app.media.tabs.len() == 3 && app.media.tabs.values().all(|p| p.playing);
            if until(
                t,
                ok,
                "tre_schede_in_riproduzione",
                format!("{:?}", app.media.tabs),
            ) {
                app.apply(Action::OpenPage(Tool::Media.page()));
            }
        }
        3 => {
            let ok = (0..3).all(|i| get(app, i).title == format!("Traccia {}", i + 1));
            if ok && t.settle < 20 {
                t.settle += 1;
                if t.settle == 14 {
                    shot(t, app, "media.png");
                }
                return;
            }
            if until(t, ok, "elenco_con_i_titoli", String::new()) {
                app.cmd("media_pause", &ids[0].to_string());
                app.cmd("media_volume", &format!("{}\t40", ids[1]));
            }
        }
        4 => {
            let (a, b, c) = (get(app, 0), get(app, 1), get(app, 2));
            // il volume del sito e' 0,05: il nostro lo moltiplica
            let ok =
                !a.playing && b.playing && near(b.real, 0.02) && c.playing && near(c.real, 0.05);
            let detail = format!("{} {} {}", a.playing, b.real, c.real);
            if until(t, ok, "pausa_e_volume_della_scheda_giusta", detail) {
                app.cmd("media_play", &ids[0].to_string());
                app.cmd("media_pip", &ids[2].to_string());
            }
        }
        5 => {
            let ok = get(app, 0).playing && get(app, 2).pip;
            if until(
                t,
                ok,
                "riprende_e_mini_player_aperto",
                app.media.error.clone(),
            ) {
                t.check("mini_player_in_primo_piano", mini_player(app), "");
                let other = app
                    .model
                    .workspaces
                    .iter()
                    .find(|w| w.id != app.model.active_ws)
                    .map(|w| w.id.clone())
                    .unwrap_or_default();
                app.apply(Action::SwitchWorkspace(other));
            }
        }
        6 => {
            if !t.settled(120) {
                return;
            }
            t.check(
                "cambiando_workspace_il_mini_player_resta",
                get(app, 2).pip && mini_player(app) && app.engine.has_tab(ids[2]),
                format!("{:?}", get(app, 2)),
            );
            t.check(
                "e_tutte_suonano_ancora",
                ids.iter().all(|i| app.engine.has_tab(*i)) && (0..3).all(|i| get(app, i).playing),
                "",
            );
            // si comandano anche da qui
            app.cmd("media_pause", &ids[1].to_string());
            app.apply(Action::OpenPage(Tool::Media.page()));
            t.next();
        }
        7 => {
            let ok = !get(app, 1).playing && get(app, 1).pip == get(app, 0).pip;
            if ok && !t.settled(60) {
                return;
            }
            if until(t, ok, "comandi_da_un_altro_workspace", String::new()) {
                app.cmd("media_play", &ids[1].to_string());
                app.cmd("media_go", &ids[1].to_string());
                t.check(
                    "salto_alla_scheda",
                    app.model.active == ids[1] && app.model.tab(ids[2]).is_some(),
                    "",
                );
                // una chiamata in un'altra scheda
                app.open_url(&t.fixtures.url("/page1.html"), false);
                t.memo.tab = app.model.active;
            }
        }
        8 => {
            let ok = app
                .model
                .tab(t.memo.tab)
                .is_some_and(|x| !x.loading && !x.title.is_empty())
                && get(app, 1).playing;
            if ok && !t.settled(20) {
                return;
            }
            if until(t, ok, "pagina_della_chiamata", String::new()) {
                let _ = app.engine.eval(
                    t.memo.tab,
                    "window.ipc.postMessage(JSON.stringify({t:'media',v:true}))",
                );
            }
        }
        9 => {
            let (b, c) = (get(app, 1).real, get(app, 2).real);
            let ok = app.media.ducked.len() == 3 && near(b, 0.004) && near(c, 0.01);
            if until(
                t,
                ok,
                "durante_la_chiamata_si_abbassano",
                format!("{b} {c}"),
            ) {
                let _ = app.engine.eval(
                    t.memo.tab,
                    "window.ipc.postMessage(JSON.stringify({t:'media',v:false}))",
                );
            }
        }
        10 => {
            let (b, c) = (get(app, 1).real, get(app, 2).real);
            let ok = app.media.ducked.is_empty() && near(b, 0.02) && near(c, 0.05);
            if until(
                t,
                ok,
                "finita_la_chiamata_tornano_come_prima",
                format!("{b} {c}"),
            ) {
                let _ = app.engine.eval(
                    ids[0],
                    "document.querySelector('video').disablePictureInPicture=true",
                );
                app.cmd("media_pip", &ids[0].to_string());
            }
        }
        11 => {
            let e = app.media.error.clone();
            if until(
                t,
                e.contains("non lo permette"),
                "la_scelta_del_sito_si_rispetta",
                e,
            ) {
                app.cmd("media_pip", &ids[2].to_string());
                app.apply(Action::CloseTab(ids[0]));
            }
        }
        _ => {
            let ok = app.media.tabs.len() == 2 && !get(app, 2).pip && !mini_player(app);
            let detail = format!("{:?}", app.media.tabs.keys());
            if until(t, ok, "mini_player_chiuso_e_scheda_tolta", detail) {
                t.finish();
            }
        }
    }
}
