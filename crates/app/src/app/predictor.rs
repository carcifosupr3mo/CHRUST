//! Motore risorse predittivo: prepara la scheda che probabilmente verra' aperta.
//!
//! La memoria usata non cresce: per preparare una scheda se ne iberna una improbabile, oppure si
//! resta entro il numero di pagine vive gia' raggiunto con le regole normali. Fermo a batteria, con poca memoria libera, in
//! Ultra-Risparmio e quando indovina poco. Valgono tutte le esclusioni del gestore risorse.

use super::BrowserApp;
use crate::features::host_of;
use engine::TabId;
use resource_mgr::habits::{Guess, Habits, Score, slot};
use resource_mgr::policy;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use storage::now_ms;
use ui::model::TabState;

/// Tempo su una scheda prima di preparare la successiva: chi scorre le schede non conta.
const DWELL: Duration = Duration::from_millis(1500);
/// Una scheda preparata e non aperta torna ibernata.
const UNUSED: Duration = Duration::from_secs(240);
/// Dopo il caricamento la scheda preparata si congela: niente CPU, risveglio immediato.
const FREEZE_AFTER: Duration = Duration::from_secs(8);
const KEY: &str = "habits";

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    habits: Habits,
    score: Score,
}

pub(crate) struct Predictor {
    habits: Habits,
    pub(crate) score: Score,
    /// Scheda attiva all'ultimo controllo e suo sito.
    current: Option<(TabId, String)>,
    due: Option<Instant>,
    /// Schede preparate: da quando e perche'.
    pub(crate) prepared: HashMap<TabId, (Instant, String)>,
    /// Attesa in corso: scheda, inizio, se era preparata.
    waiting: Option<(TabId, Instant, bool)>,
    /// Ultime decisioni, per il Monitor risorse.
    pub(crate) decisions: Vec<(i64, String)>,
    unsaved: bool,
    saved_at: Instant,
    /// Pagine vive raggiunte in questa sessione senza contare quelle preparate.
    peak_live: usize,
    /// Il selftest accorcia l'attesa.
    pub(crate) dwell: Duration,
    /// Selftest: impara e misura, ma non prepara nulla (confronto con le regole normali).
    pub(crate) debug_hold: bool,
}

impl Default for Predictor {
    fn default() -> Self {
        Self {
            habits: Habits::default(),
            score: Score::default(),
            current: None,
            due: None,
            prepared: HashMap::new(),
            waiting: None,
            decisions: Vec::new(),
            unsaved: false,
            saved_at: Instant::now(),
            peak_live: 0,
            dwell: DWELL,
            debug_hold: false,
        }
    }
}

/// Il PC sta usando la batteria?
fn on_battery() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: `s` e' un parametro di uscita valido per la durata della chiamata.
    unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.ACLineStatus == 0
}

impl BrowserApp {
    pub(super) fn load_habits(&mut self) {
        self.query(
            |db| db.kv_get(KEY),
            |app, text| {
                if let Some(s) = text.and_then(|t| serde_json::from_str::<Saved>(&t).ok()) {
                    app.predict.habits = s.habits;
                    app.predict.score = s.score;
                }
            },
        );
    }

    fn save_habits(&mut self) {
        let s = Saved {
            habits: self.predict.habits.clone(),
            score: self.predict.score.clone(),
        };
        self.predict.unsaved = false;
        self.predict.saved_at = Instant::now();
        if let Ok(text) = serde_json::to_string(&s) {
            self.lib.storage.exec(move |db| {
                if let Err(e) = db.kv_set(KEY, &text) {
                    tracing::warn!("abitudini non salvate: {e}");
                }
            });
        }
    }

    /// Le abitudini derivano dalla cronologia e si cancellano con lei.
    pub(super) fn forget_habits(&mut self) {
        self.predict.habits = Habits::default();
        self.predict.score = Score::default();
        self.predict.decisions.clear();
        self.save_habits();
    }

    fn now_slot(&self) -> usize {
        let (minute, weekday) =
            super::automation::local_clock(now_ms(), crate::library::tz_offset_minutes());
        slot((minute / 60) as u8, weekday)
    }

    /// Perche' adesso non si prepara nulla (`None` = si puo').
    fn predictor_paused(&self) -> Option<&'static str> {
        if !self.feat.settings.predictor {
            Some("spento nelle impostazioni")
        } else if self.engine.ram_policy().ultra {
            Some("in pausa: Ultra-Risparmio RAM")
        } else if self.predict.score.useless() {
            Some("in pausa: finora indovina poco, valgono le regole normali")
        } else if self.res.got_snapshot && self.res.latest.free_pct < 20.0 {
            Some("in pausa: poca memoria libera")
        } else if self.test.is_none() && on_battery() {
            Some("in pausa: il PC usa la batteria")
        } else {
            None
        }
    }

    fn decide(&mut self, text: String) {
        tracing::info!("predittivo: {text}");
        self.predict.decisions.push((now_ms(), text));
        let extra = self.predict.decisions.len().saturating_sub(40);
        self.predict.decisions.drain(..extra);
    }

    /// A ogni fotogramma: segue i cambi di scheda, misura le attese, prepara la prossima.
    pub(super) fn predictor_tick(&mut self, ctx: &egui::Context) {
        if !self.feat.settings.predictor || crate::is_secondary_window() {
            return;
        }
        self.follow_active_tab();
        self.measure_wait();
        let own = self
            .predict
            .prepared
            .keys()
            .filter(|id| self.engine.has_tab(**id))
            .count();
        let live = self.engine.tab_count().saturating_sub(own);
        self.predict.peak_live = self.predict.peak_live.max(live);
        if let Some(t) = self.predict.due {
            let left = t.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.predict.due = None;
                self.prepare_next();
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }

    fn follow_active_tab(&mut self) {
        let Some(t) = self.model.active_tab() else {
            return;
        };
        let (id, host) = (t.id, host_of(&t.url));
        let web = !t.is_native() && !t.is_temporary() && t.url.starts_with("http");
        let cold = web && !self.engine.has_tab(id);
        match &self.predict.current {
            Some((i, h)) if *i == id && *h == host => return,
            // stessa scheda, altro sito: e' navigazione, non un cambio di scheda
            Some((i, _)) if *i == id => {
                self.predict.current = Some((id, host));
                return;
            }
            _ => {}
        }
        let from = self.predict.current.replace((id, host.clone()));
        if !web {
            // una pagina di Chrust in mezzo non interrompe la sequenza
            if let Some(f) = from {
                self.predict.current = Some((id, f.1));
            }
            return;
        }
        let was_prepared = self.predict.prepared.remove(&id).is_some();
        if was_prepared {
            self.predict.score.hits += 1;
        }
        if cold || was_prepared {
            self.predict.waiting = Some((id, Instant::now(), was_prepared));
        }
        let at = self.now_slot();
        self.predict
            .habits
            .learn(from.as_ref().map(|f| f.1.as_str()), &host, at);
        self.predict.unsaved = true;
        self.predict.due = Some(Instant::now() + self.predict.dwell);
    }

    /// Dal clic alla pagina vera pronta, per schede preparate e non.
    fn measure_wait(&mut self) {
        let Some((id, since, warm)) = self.predict.waiting else {
            return;
        };
        let ready = self.engine.has_tab(id)
            && !self.wake.is_waking(id)
            && self.model.tab(id).is_some_and(|t| !t.loading);
        let gone = self.model.active != id;
        if ready {
            let ms = since.elapsed().as_millis() as u64;
            let s = &mut self.predict.score;
            let pair = if warm { &mut s.warm } else { &mut s.cold };
            pair.0 += 1;
            pair.1 += ms;
        }
        if ready || gone || since.elapsed() > Duration::from_secs(30) {
            self.predict.waiting = None;
        }
    }

    fn prepare_next(&mut self) {
        if self.predictor_paused().is_some() || self.window_hidden() || self.predict.debug_hold {
            return;
        }
        let Some((_, from)) = self.predict.current.clone() else {
            return;
        };
        let asleep: Vec<(TabId, String)> = self
            .model
            .tabs
            .iter()
            .filter(|t| {
                t.state == TabState::Hibernated
                    && !t.is_native()
                    && !t.is_temporary()
                    && !t.crashed
                    && !self.engine.has_tab(t.id)
            })
            .map(|t| (t.id, host_of(&t.url)))
            .collect();
        let at = self.now_slot();
        let Some(best) = self
            .predict
            .habits
            .guess(&from, &asleep, at)
            .into_iter()
            .next()
        else {
            return;
        };
        if self.prewarm.is_some() || !self.make_room(&best, &from, at) {
            return;
        }
        let title: String = self
            .model
            .tab(best.id)
            .map(|t| t.display_title().chars().take(40).collect())
            .unwrap_or_default();
        self.decide(format!("Preparo «{title}»: {}", best.why));
        self.predict
            .prepared
            .insert(best.id, (Instant::now(), best.why));
        self.prewarm = Some(best.id);
        self.ctx.request_repaint();
    }

    /// Memoria per una scheda in piu': tra quelle vive e idonee se ne iberna una improbabile,
    /// la usata piu' di recente. Le altre scadono da sole quando dicono le regole normali:
    /// ibernare la piu' vecchia, che stava per scadere, lascerebbe una pagina viva in piu'.
    /// Senza una da ibernare non si superano le pagine vive gia' viste senza questo motore.
    fn make_room(&mut self, best: &Guess, from: &str, at: usize) -> bool {
        let snaps = self.snapshots();
        let victim = snaps
            .iter()
            .filter(|t| {
                policy::can_hibernate(t, &self.res.cfg)
                    && !self.predict.prepared.contains_key(&t.id)
            })
            .map(|t| {
                let chance = self.predict.habits.chance(from, &host_of(&t.url), at);
                (t.id, chance, t.last_used_ms)
            })
            .filter(|(_, chance, _)| *chance < best.chance * 0.5)
            .max_by_key(|(_, _, used)| *used);
        if let Some((id, ..)) = victim {
            let title: String = self
                .model
                .tab(id)
                .map(|t| t.display_title().chars().take(40).collect())
                .unwrap_or_default();
            self.decide(format!("Iberno «{title}»: e' improbabile che serva adesso"));
            self.hibernate_tab(id);
            return true;
        }
        self.engine.tab_count() < self.predict.peak_live
    }

    /// Con le metriche: congela le schede preparate, riporta a riposo quelle non usate, salva.
    pub(super) fn predictor_housekeeping(&mut self) {
        let list: Vec<(TabId, Duration)> = self
            .predict
            .prepared
            .iter()
            .map(|(id, (t, _))| (*id, t.elapsed()))
            .collect();
        for (id, age) in list {
            let alive = self.engine.has_tab(id);
            if self.model.tab(id).is_none() || (!alive && age > Duration::from_secs(20)) {
                self.predict.prepared.remove(&id);
            } else if age > UNUSED {
                self.predict.prepared.remove(&id);
                self.predict.score.misses += 1;
                self.decide("Una scheda preparata non e' servita: torna ibernata".into());
                self.hibernate_tab(id);
            } else if age > FREEZE_AFTER && alive {
                self.freeze_tab(id);
            }
        }
        if self.predict.unsaved && self.predict.saved_at.elapsed() > Duration::from_secs(60) {
            self.save_habits();
        }
    }

    /// Probabilita' di apertura delle schede, per ibernare prima quelle improbabili.
    pub(super) fn likely_tabs(&self) -> HashMap<TabId, f32> {
        let Some((_, from)) = &self.predict.current else {
            return HashMap::new();
        };
        if !self.feat.settings.predictor || self.predict.habits.is_empty() {
            return HashMap::new();
        }
        let at = self.now_slot();
        self.model
            .tabs
            .iter()
            .map(|t| (t.id, self.predict.habits.chance(from, &host_of(&t.url), at)))
            .collect()
    }

    /// Righe del Monitor risorse.
    pub(super) fn predictor_report(&self) -> Vec<String> {
        let s = &self.predict.score;
        let mut out = vec![format!(
            "Motore predittivo: {}",
            self.predictor_paused().unwrap_or("attivo")
        )];
        let n = s.hits + s.misses;
        if n > 0 {
            out.push(format!(
                "Ha indovinato {} volte su {n}. La RAM non cresce: per ogni scheda preparata ne iberna una improbabile.",
                s.hits
            ));
        }
        match (Score::mean(s.cold), Score::mean(s.warm)) {
            (Some(c), Some(w)) => out.push(format!(
                "Attesa media: {w} ms per le schede preparate, {c} ms con le regole normali."
            )),
            (None, Some(w)) => {
                out.push(format!("Attesa media delle schede preparate: {w} ms."));
            }
            (Some(c), None) => {
                out.push(format!("Attesa media con le regole normali: {c} ms."));
            }
            _ => {}
        }
        out.extend(
            self.predict
                .decisions
                .iter()
                .rev()
                .take(4)
                .map(|(at, t)| format!("{}  {t}", super::tools::when(*at))),
        );
        out
    }
}
