//! Abitudini: quali siti si aprono dopo quali altri, e in quali ore. Solo conteggi, nessuna IA.
//!
//! La previsione serve a preparare la scheda che probabilmente verra' aperta e a ibernare prima
//! quelle improbabili. Ogni numero si puo' spiegare ("dopo gmail apri github 8 volte su 10").

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Probabilita' minima per preparare una scheda.
pub const MIN_CHANCE: f32 = 0.35;
/// Passaggi osservati prima di fidarsi di un sito di partenza.
const MIN_SEEN: f32 = 3.0;
/// Peso delle osservazioni vecchie a ogni nuova: le abitudini cambiano.
const DECAY: f32 = 0.96;
const MAX_SITES: usize = 200;
const MAX_NEXT: usize = 12;
const SLOTS: usize = 48;

/// Ora del giorno, distinta tra giorni feriali e fine settimana. `weekday`: 1 = lunedi'.
pub fn slot(hour: u8, weekday: u8) -> usize {
    usize::from(hour.min(23)) + if weekday >= 6 { 24 } else { 0 }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Site {
    /// Sito aperto subito dopo -> quante volte (con invecchiamento).
    next: HashMap<String, f32>,
    /// Aperture per fascia oraria.
    hours: Vec<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    sites: HashMap<String, Site>,
    /// Aperture totali per fascia oraria.
    hours: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub id: u64,
    pub chance: f32,
    pub why: String,
}

impl Habits {
    pub fn is_empty(&self) -> bool {
        self.sites.is_empty()
    }

    /// Un passaggio da `from` a `to` nella fascia `slot`.
    pub fn learn(&mut self, from: Option<&str>, to: &str, slot: usize) {
        if to.is_empty() || slot >= SLOTS {
            return;
        }
        self.hours.resize(SLOTS, 0.0);
        self.hours[slot] += 1.0;
        let site = self.sites.entry(to.to_string()).or_default();
        site.hours.resize(SLOTS, 0.0);
        site.hours[slot] += 1.0;
        if let Some(from) = from.filter(|f| !f.is_empty() && *f != to) {
            let next = &mut self.sites.entry(from.to_string()).or_default().next;
            for n in next.values_mut() {
                *n *= DECAY;
            }
            *next.entry(to.to_string()).or_insert(0.0) += 1.0;
            if next.len() > MAX_NEXT
                && let Some(least) = next
                    .iter()
                    .min_by(|a, b| a.1.total_cmp(b.1))
                    .map(|(k, _)| k.clone())
            {
                next.remove(&least);
            }
        }
        if self.sites.len() > MAX_SITES
            && let Some(least) = self
                .sites
                .iter()
                .min_by(|a, b| weight(a.1).total_cmp(&weight(b.1)))
                .map(|(k, _)| k.clone())
        {
            self.sites.remove(&least);
        }
    }

    /// Probabilita' che dopo `from`, a quest'ora, si apra `to`.
    pub fn chance(&self, from: &str, to: &str, slot: usize) -> f32 {
        self.explain(from, to, slot).0
    }

    fn explain(&self, from: &str, to: &str, slot: usize) -> (f32, String) {
        let next = self.sites.get(from).map(|s| &s.next);
        let seen: f32 = next.map_or(0.0, |n| n.values().sum());
        let times = next.and_then(|n| n.get(to)).copied().unwrap_or(0.0);
        // poche osservazioni: si crede in proporzione
        let trust = (seen / MIN_SEEN).min(1.0);
        let follow = if seen > 0.0 {
            times / seen * trust
        } else {
            0.0
        };
        let here = self
            .sites
            .get(to)
            .and_then(|s| s.hours.get(slot))
            .copied()
            .unwrap_or(0.0);
        let all = self.hours.get(slot).copied().unwrap_or(0.0);
        let by_hour = if all >= 5.0 { here / all } else { 0.0 };
        let why = if times > 0.0 {
            format!(
                "dopo {from} apri {to} {} volte su {}",
                times.round().max(1.0),
                seen.round().max(1.0)
            )
        } else {
            format!("a quest'ora apri spesso {to}")
        };
        (0.8 * follow + 0.2 * by_hour, why)
    }

    /// Schede piu' probabili tra `tabs` (id, sito), dalla piu' probabile, sopra la soglia.
    pub fn guess(&self, from: &str, tabs: &[(u64, String)], slot: usize) -> Vec<Guess> {
        let mut out: Vec<Guess> = tabs
            .iter()
            .filter(|(_, host)| host != from)
            .map(|(id, host)| {
                let (chance, why) = self.explain(from, host, slot);
                Guess {
                    id: *id,
                    chance,
                    why,
                }
            })
            .filter(|g| g.chance >= MIN_CHANCE)
            .collect();
        out.sort_by(|a, b| b.chance.total_cmp(&a.chance));
        // piu' schede dello stesso sito: non si sa quale, se ne prepara una sola
        out.dedup_by(|a, b| a.why == b.why);
        out
    }
}

fn weight(s: &Site) -> f32 {
    s.hours.iter().sum::<f32>() + s.next.values().sum::<f32>()
}

/// Confronto tra previsioni e realta': se indovina poco il motore si mette in pausa da solo.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Score {
    pub hits: u32,
    pub misses: u32,
    /// Attese (ms) delle schede ibernate aperte senza preparazione: quante e totale.
    pub cold: (u32, u64),
    /// Attese delle schede preparate.
    pub warm: (u32, u64),
}

impl Score {
    pub fn mean(pair: (u32, u64)) -> Option<u64> {
        (pair.0 > 0).then(|| pair.1 / u64::from(pair.0))
    }

    /// Troppe schede preparate per niente: non vale la pena.
    pub fn useless(&self) -> bool {
        let n = self.hits + self.misses;
        n >= 12 && f64::from(self.hits) / f64::from(n) < 0.35
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trained(sequence: &[&str], times: usize) -> Habits {
        let mut h = Habits::default();
        let mut last: Option<&str> = None;
        for _ in 0..times {
            for s in sequence {
                h.learn(last, s, slot(9, 1));
                last = Some(s);
            }
        }
        h
    }

    #[test]
    fn a_repeated_sequence_is_learned() {
        let h = trained(&["gmail", "github", "calendario"], 4);
        let tabs = [
            (1, "gmail".to_string()),
            (2, "github".to_string()),
            (3, "calendario".to_string()),
        ];
        let g = h.guess("gmail", &tabs, slot(9, 1));
        assert_eq!(g[0].id, 2);
        assert!(g[0].chance > 0.7, "{g:?}");
        assert!(g[0].why.contains("dopo gmail apri github"));
        assert_eq!(h.guess("github", &tabs, slot(9, 1))[0].id, 3);
        // mai la pagina in cui si e' gia'
        assert!(h.guess("gmail", &tabs[..1], slot(9, 1)).is_empty());
    }

    #[test]
    fn random_use_predicts_nothing() {
        let sites: Vec<String> = (0..12).map(|i| format!("sito{i}")).collect();
        let mut h = Habits::default();
        let mut seed = 7u64;
        let mut last = 0;
        for _ in 0..600 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let n = (seed >> 33) as usize % sites.len();
            h.learn(Some(&sites[last]), &sites[n], slot(9, 1));
            last = n;
        }
        let tabs: Vec<(u64, String)> = sites
            .iter()
            .enumerate()
            .map(|(i, s)| (i as u64, s.clone()))
            .collect();
        let guesses: usize = sites
            .iter()
            .map(|s| h.guess(s, &tabs, slot(9, 1)).len())
            .sum();
        assert!(guesses <= 1, "{guesses} previsioni dal caso");
    }

    #[test]
    fn one_visit_is_not_a_habit_and_habits_change() {
        let mut h = Habits::default();
        h.learn(None, "a", 0);
        h.learn(Some("a"), "b", 0);
        assert!(h.chance("a", "b", 0) < MIN_CHANCE);
        for _ in 0..10 {
            h.learn(Some("a"), "b", 0);
        }
        assert!(h.chance("a", "b", 0) > 0.7);
        for _ in 0..25 {
            h.learn(Some("a"), "c", 0);
        }
        assert!(h.chance("a", "c", 0) > h.chance("a", "b", 0) * 2.0);
    }

    #[test]
    fn data_stays_small_and_roundtrips() {
        let mut h = Habits::default();
        for i in 0..1000 {
            h.learn(Some("centro"), &format!("s{i}"), i % SLOTS);
        }
        assert!(h.sites.len() <= MAX_SITES);
        assert!(h.sites["centro"].next.len() <= MAX_NEXT);
        let json = serde_json::to_string(&h).unwrap();
        assert!(json.len() < 200_000, "{}", json.len());
        let back: Habits = serde_json::from_str(&json).unwrap();
        // l'ordine delle somme puo' cambiare: conta il valore, non l'ultimo bit
        let diff = back.chance("centro", "s999", 0) - h.chance("centro", "s999", 0);
        assert!(diff.abs() < 1e-4, "{diff}");
        assert!(serde_json::from_str::<Habits>("{}").unwrap().is_empty());
    }

    #[test]
    fn it_gives_up_when_it_guesses_badly() {
        let mut s = Score {
            hits: 2,
            misses: 9,
            ..Default::default()
        };
        assert!(!s.useless(), "troppo presto per giudicare");
        s.misses = 10;
        assert!(s.useless());
        s.hits = 10;
        assert!(!s.useless());
        assert_eq!(Score::mean((4, 1000)), Some(250));
        assert_eq!(Score::mean((0, 0)), None);
    }
}
