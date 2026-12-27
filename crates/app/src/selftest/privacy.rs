//! Gruppo "privacy": la schermata di privacy copre pagina, barre e titolo, va a schermo intero e
//! alla fine rimette tutto com'era.

use super::super::{BrowserApp, SelfTest, nav, shot};
use super::{loaded, until};
use std::time::Duration;

/// Secondi dal blocco a cui fotografare l'occhio: in alto a sinistra, in basso a destra, fisso su
/// chi guarda, a sinistra.
const SHOTS: [f32; 4] = [1.3, 4.9, 6.0, 6.8];

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let id = t.memo.tab;
    let locked = app.shell.privacy.locked();
    match t.step {
        0 => {
            nav(app, &t.fixtures.url("/editor.html"));
            t.memo.tab = app.model.active;
            t.next();
        }
        1 => {
            let ok = loaded(app, id, "Fixture Editor") && app.engine.is_visible(id);
            if until(t, ok, "pagina_visibile", String::new()) {
                app.shell.palette.show();
            }
        }
        2 => {
            if !t.settled(8) {
                return;
            }
            // senza il focus vero (desktop nascosto) la tastiera non si puo' simulare
            let keys = app
                .engine
                .debug_keys(id, true, true, false, &[0x20, b'P' as u16]);
            if !keys {
                app.shell.toggle_privacy();
            }
            t.memo.text = format!("tasti veri: {keys}");
            t.next();
        }
        3 => {
            let detail = format!("{}, titolo {:?}", t.memo.text, app.last_title);
            let ok = locked
                && !app.engine.is_visible(id)
                && !app.shell.palette.open
                && app.sent_fullscreen
                && app.last_title == common::APP_NAME;
            until(t, ok, "tutto_coperto_a_schermo_intero", detail);
        }
        4 => {
            // le altre scorciatoie non agiscono, la scheda resta quella in uso
            let action = app
                .shell
                .handle_page_key('T' as u32, true, false, false)
                .is_none();
            t.check(
                "nessun_comando_mentre_e_coperto",
                action && app.visible_ids() == [id] && !app.shell.fullscreen,
                "",
            );
            t.memo.other = 0;
            t.next();
        }
        5 => {
            let n = t.memo.other as usize;
            if n == SHOTS.len() {
                app.shell.toggle_privacy();
                t.next();
            } else if t.step_started.elapsed() >= Duration::from_secs_f32(SHOTS[n]) {
                shot(t, app, &format!("privacy_{n}.png"));
                t.memo.other += 1;
            }
        }
        _ => {
            let ok = !locked
                && app.engine.is_visible(id)
                && !app.sent_fullscreen
                && app.last_title.contains("Fixture Editor");
            if until(t, ok, "tutto_torna_come_prima", app.last_title.clone()) {
                t.finish();
            }
        }
    }
}
