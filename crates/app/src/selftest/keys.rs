//! Gruppo "tasti": la modifica delle scorciatoie nelle Impostazioni e la chiave di RustPass nella
//! barra, chiare e scure.

use super::super::{BrowserApp, SelfTest, shot};
use ui::Action;
use ui::model::{NativePage, ThemeMode};
use ui::rustpass::ExtOpen;

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    if t.step > 0 && !t.settled(8) {
        return;
    }
    let editor = &mut app.shell.settings_state.keys;
    match t.step {
        0 => {
            app.apply(Action::OpenPage(NativePage::Settings));
            app.shell.settings_state.debug_select("shortcuts", 0.0);
            app.model.theme = ThemeMode::Dark;
            // lasciata da una versione precedente: non conta e torna Ctrl+virgola
            app.feat
                .settings
                .shortcuts
                .push(common::settings::ShortcutDef {
                    action: "settings".into(),
                    keys: "Ctrl+ControlLeft".into(),
                });
            app.settings_set("shortcut:history", "Ctrl+Maiusc+Y");
            app.settings_set("shortcut:downloads", "");
            app.settings_set("shortcut:find", "Ctrl+ControlLeft");
        }
        1 => {
            let st = app.feat.settings.clone();
            let keys = |id| ui::shortcuts::effective_binding(&st, id);
            let got = ["settings", "history", "downloads", "find"].map(keys);
            t.check(
                "combinazioni_salvate",
                got == ["Ctrl+Comma", "Ctrl+Maiusc+Y", "", "Ctrl+F"],
                format!("{got:?}"),
            );
            shot(t, app, "tasti_elenco.png");
        }
        2 => editor.debug_edit("back", None),
        3 => {
            let on = editor.capturing(&app.ctx);
            t.check("in_attesa_dei_tasti", on, "");
            shot(t, app, "tasti_modifica.png");
        }
        4 => editor.debug_edit("back", Some("Ctrl+T")),
        5 => shot(t, app, "tasti_gia_usata.png"),
        6 => app.model.theme = ThemeMode::Light,
        7 => {
            shot(t, app, "tasti_chiaro.png");
            app.shell.extensions = vec![("RustPass".into(), ExtOpen::Passwords)];
            app.shell.debug_popup("rustpass");
        }
        8 => {
            t.check("riquadro_sotto_la_chiave", app.shell.rustpass_open(), "");
            shot(t, app, "tasti_chiave.png");
        }
        _ => {
            t.finish();
            return;
        }
    }
    t.next();
}
