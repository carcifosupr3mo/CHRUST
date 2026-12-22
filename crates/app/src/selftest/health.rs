//! Gruppo "guasti": primo avvio che riempie il profilo, poi avvii con un file rovinato apposta
//! (`scripts/prova_guasti.py`). Chrust deve partire, dire che cosa ha sistemato e funzionare.
//!
//! `CHRUST_GUASTO`: nome del file rovinato; assente = prepara il profilo.

use super::super::{BrowserApp, SelfTest, nav, shot};
use super::until;
use crate::health::{self, State};
use ui::Action;
use ui::model::Tool;

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    let broken = std::env::var("CHRUST_GUASTO").unwrap_or_default();
    if broken.is_empty() {
        prepare(t, app);
    } else {
        after(t, app, &broken);
    }
}

fn prepare(t: &mut SelfTest, app: &mut BrowserApp) {
    match t.step {
        0 => {
            t.check(
                "profilo_nuovo_senza_riparazioni",
                health::fixed().is_empty(),
                format!("{:?}", health::fixed()),
            );
            app.query(
                |db| {
                    for i in 0..300 {
                        db.history_visit(&format!("https://sito{i}.example/"), "Un sito", 10 + i)?;
                    }
                    Ok(())
                },
                |_, ()| {},
            );
            app.settings_set("ui_scale", "110");
            app.settings_set("reader_size", "21");
            app.feat.save();
            app.apply(Action::VaultCreate("Guasti-Prova-2026!".into()));
            nav(app, &t.fixtures.url("/page1.html"));
            t.next();
        }
        1 => {
            let ok = app.lib.vault_count().is_some()
                && app
                    .model
                    .active_tab()
                    .is_some_and(|x| !x.loading && !x.title.is_empty());
            if until(t, ok, "profilo_riempito", String::new()) {
                app.apply(Action::VaultAdd {
                    name: "Prova".into(),
                    url: "https://prova.example/".into(),
                    username: "io".into(),
                    password: "x-Finta-1".into(),
                    note: String::new(),
                });
                // un file per ogni funzione che ne ha uno
                let root = app.paths.root().to_path_buf();
                for (f, text) in [
                    ("rules.json", "[]"),
                    ("extensions.json", "[]"),
                    ("apps.json", "[]"),
                    ("sites.json", "[]"),
                    ("sync_state.json", "{\"started\":false}"),
                    ("theme.toml", "# tema\n"),
                ] {
                    let _ = std::fs::write(root.join(f), text);
                }
                for f in ["procedure.bin", "siti.bin", "sync.key", "vault.key"] {
                    if let Ok(b) = vault::dpapi::protect(b"[]") {
                        let _ = std::fs::write(root.join(f), b);
                    }
                }
                app.save_session();
                // seconda scrittura: nasce anche la copia dell'archivio
                app.apply(Action::VaultAdd {
                    name: "Seconda".into(),
                    url: "https://seconda.example/".into(),
                    username: "io".into(),
                    password: "x-Finta-2".into(),
                    note: String::new(),
                });
            }
        }
        2 => {
            if !t.settled(20) {
                return;
            }
            health::remember(&app.paths);
            let good = health::good_dir(&app.paths);
            t.check(
                "copie_buone_fatte",
                good.join("Chrust.db").is_file() && good.join("settings.toml").is_file(),
                "",
            );
            app.apply(Action::OpenPage(Tool::Health.page()));
            t.next();
        }
        _ => {
            let c = app.health.checks.clone();
            let bad: Vec<_> = c.iter().filter(|c| c.state == State::Bad).collect();
            if !c.is_empty() && t.settle < 14 {
                t.settle += 1;
                if t.settle == 8 {
                    shot(t, app, "salute.png");
                }
                return;
            }
            let ok = c.len() > 10 && bad.is_empty();
            if until(t, ok, "tutto_a_posto", format!("{bad:?}")) {
                t.finish();
            }
        }
    }
}

fn after(t: &mut SelfTest, app: &mut BrowserApp, broken: &str) {
    match t.step {
        0 => {
            let done = health::fixed();
            let detail = format!("{done:?}");
            // un file che si rifa' da solo puo' non dire nulla
            let silent = ["memoria.db", "avvio.txt", "filtri"].contains(&broken);
            t.check("avviato", true, broken);
            t.check(
                "spiega_cosa_ha_recuperato",
                silent || (done.len() == 1 && app.shell.has_info_bar("health_fixed")),
                detail.clone(),
            );
            let aside = app.paths.root().join("backup").join("riparazioni");
            t.check(
                "originale_da_parte",
                silent || std::fs::read_dir(&aside).is_ok_and(|d| d.count() > 0),
                "",
            );
            if broken == "settings.toml" {
                t.check(
                    "impostazioni_ritrovate",
                    app.feat.settings.reader_size == 21,
                    format!("{}", app.feat.settings.reader_size),
                );
            }
            if broken == "vault.bin" {
                app.apply(Action::VaultUnlock("Guasti-Prova-2026!".into()));
            }
            app.query(
                |db| db.history_count(),
                |app, n| app.res.evals.push((0, 7_990, n.to_string())),
            );
            nav(app, &t.fixtures.url("/page2.html"));
            t.next();
        }
        1 => {
            let n: i64 = app
                .res
                .evals
                .iter()
                .find(|e| e.1 == 7_990)
                .and_then(|e| e.2.parse().ok())
                .unwrap_or(-1);
            if until(t, n >= 0, "database_utilizzabile", String::new()) {
                t.check("cronologia_ritrovata", n >= 200, format!("{n} voci"));
            }
        }
        2 => {
            let loaded = app.model.active_tab().is_some_and(|x| {
                !x.loading && x.url.ends_with("/page2.html") && !x.title.is_empty()
            });
            let vault = broken != "vault.bin" || app.lib.vault_count().is_some_and(|n| n > 0);
            if until(
                t,
                loaded && vault,
                "naviga_e_apre_l_archivio",
                String::new(),
            ) {
                app.health_run();
            }
        }
        _ => {
            let c = app.health.checks.clone();
            let bad: Vec<_> = c.iter().filter(|c| c.state == State::Bad).collect();
            if until(t, !c.is_empty(), "controllo_finito", String::new()) {
                t.check(
                    "nessun_problema_rimasto",
                    bad.is_empty(),
                    format!("{bad:?}"),
                );
                let report = app.health_report();
                t.check(
                    "rapporto_senza_dati_personali",
                    !report.contains("://")
                        && !report.contains(":\\")
                        && !report.contains("example"),
                    "",
                );
                t.finish();
            }
        }
    }
}
