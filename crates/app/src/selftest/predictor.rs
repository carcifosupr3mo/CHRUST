//! Gruppo "predittivo": stessa sequenza di quattro schede con le regole normali e con il motore
//! predittivo; confronta attese, pagine vive e RAM. Il limite simulato lascia vive due pagine:
//! con le regole normali quella attuale e la precedente, con il motore quella attuale e la
//! prossima.

use super::super::{Action, BrowserApp, SelfTest, shot};
use super::until;
use std::time::Duration;
use ui::model::TabState;

const TABS: usize = 4;
/// Giri della sequenza: misura senza motore, apprendimento, misura con il motore.
const PLAIN: usize = 2;
const LEARN: usize = 3;
const SMART: usize = 2;

fn total(rounds: usize) -> usize {
    rounds * TABS
}

pub(super) fn drive(t: &mut SelfTest, app: &mut BrowserApp) {
    // numbers: [picco schede vive senza, con, picco RAM senza, con]
    let ids: Vec<u64> = t.tabs.clone();
    let n = t.memo.other as usize;
    let smart = n >= total(PLAIN + LEARN);
    match t.step {
        0 => {
            app.feat.settings.predictor = true;
            app.predict.dwell = Duration::from_millis(200);
            t.memo.numbers = vec![0.0; 4];
            for i in 0..TABS {
                let u = t.fixtures.url_on(&format!("s{i}"), "/lungo.html");
                let id = app.open_url(&u, true);
                if let Some(m) = app.model.tab_mut(id) {
                    m.state = TabState::Hibernated;
                }
                t.tabs.push(id);
            }
            t.next();
        }
        1 => {
            if n >= total(PLAIN + LEARN + SMART) {
                t.goto(5);
                return;
            }
            // nella prima parte il motore impara ma non prepara nulla
            app.predict.debug_hold = n < total(PLAIN);
            if n == total(PLAIN + LEARN) {
                t.memo.before = app.predict.score.clone();
            }
            app.apply(Action::Activate(ids[n % TABS]));
            t.next();
        }
        2 => {
            // pagina pronta: poi il tempo passa e le regole normali ibernano quella lasciata
            let id = ids[n % TABS];
            let ready = app.engine.has_tab(id)
                && !app.wake.is_waking(id)
                && app.model.tab(id).is_some_and(|m| !m.loading);
            if !ready {
                if t.step_started.elapsed() > Duration::from_secs(15) {
                    until(t, false, "scheda_pronta", String::new());
                    t.finish();
                }
                return;
            }
            if t.step_started.elapsed() < Duration::from_millis(700) {
                return;
            }
            // a ogni passo trascorrono sei decimi della soglia di ibernazione: le regole normali
            // tengono viva la scheda precedente e ibernano quella prima ancora
            let hard = app.res.cfg.thresholds.hard_ms;
            app.res.clock.advance(hard * 6 / 10);
            app.run_policy();
            app.res.probe();
            t.next();
        }
        3 => {
            if t.step_started.elapsed() < Duration::from_millis(900) {
                return;
            }
            let k = usize::from(smart);
            if smart || n < total(PLAIN) {
                let live = app.engine.tab_count() as f64;
                let nums = &mut t.memo.numbers;
                nums[k] = nums[k].max(live);
                nums[2 + k] = nums[2 + k].max(app.res.latest.tree_mb);
            }
            if n + 1 == total(PLAIN) {
                // attese con le regole normali
                t.memo.cold = app.predict.score.cold;
            }
            t.memo.other += 1;
            t.goto(1);
        }
        5 => {
            let s = app.predict.score.clone();
            let mean = |p: (u32, u64)| p.1 as f64 / f64::from(p.0.max(1));
            let plain = mean(t.memo.cold);
            // tutte le attese della parte con il motore, anche quelle non indovinate
            let old = &t.memo.before;
            let all = (
                s.cold.0 + s.warm.0 - old.cold.0 - old.warm.0,
                s.cold.1 + s.warm.1 - old.cold.1 - old.warm.1,
            );
            let hits = s.hits - old.hits;
            let with = mean(all);
            t.check(
                "sequenza_imparata",
                hits as usize >= total(SMART) - 2,
                format!("{hits} su {}", total(SMART)),
            );
            t.check(
                "attese_ridotte",
                all.0 > 0 && with < plain * 0.6,
                format!("media {plain:.0} ms senza, {with:.0} ms con"),
            );
            let m = t.memo.numbers.clone();
            t.check(
                "stesse_schede_vive",
                m[1] <= m[0],
                format!("picco {} senza, {} con", m[0], m[1]),
            );
            t.check(
                // il 5 % e' il rumore tra due misure uguali
                "ram_non_superiore_a_prima",
                m[3] <= m[2] * 1.05,
                format!("picco {:.0} MB senza, {:.0} MB con", m[2], m[3]),
            );
            app.shell.monitor_open = true;
            t.next();
        }
        _ => {
            if t.settled(12) {
                shot(t, app, "predittivo_monitor.png");
                app.shell.monitor_open = false;
                let report = app.shell.res.predictor.join(" | ");
                t.check(
                    "decisioni_spiegate",
                    report.contains("Preparo") && report.contains("Attesa media"),
                    report,
                );
                t.check("no_crash", true, "");
                t.finish();
            }
        }
    }
}
