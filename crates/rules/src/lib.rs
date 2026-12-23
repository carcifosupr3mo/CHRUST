//! Regole automatiche: QUANDO succede qualcosa, SE valgono le condizioni, ALLORA agisci.
//!
//! Qui c'e' solo la decisione, senza effetti: quali regole scattano e perche'. Le azioni sono un
//! elenco chiuso: nessuna esegue programmi, invia dati, legge password o abbassa protezioni.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Minuti dalla mezzanotte.
pub type Minute = u16;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum When {
    /// Si apre uno di questi siti (o un loro sottodominio); elenco vuoto = qualunque sito.
    Site { domains: Vec<String> },
    /// A quest'ora, nei giorni indicati (1 = lunedi'; vuoto = tutti).
    Clock { at: Minute, days: Vec<u8> },
    /// Si entra in un workspace (vuoto = qualunque).
    Workspace { id: String },
    /// La RAM libera scende sotto questa percentuale.
    LowRam { below: u8 },
    /// Finisce un download con una di queste estensioni (vuoto = tutte).
    Download { extensions: Vec<String> },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conditions {
    /// Solo in questo workspace.
    pub workspace: Option<String>,
    /// Solo in questa fascia oraria (puo' passare la mezzanotte).
    pub between: Option<(Minute, Minute)>,
    /// Solo in questi giorni (1 = lunedi').
    pub days: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Act {
    Identity { id: String },
    Workspace { id: String },
    Mute,
    DarkSite,
    DarkTheme { on: bool },
    Split,
    KeepAwake,
    HibernateInactive,
    MoveDownload { folder: String },
}

impl Act {
    /// L'azione ha senso per questo evento?
    pub fn fits(&self, when: &When) -> bool {
        match self {
            Act::Identity { .. } | Act::DarkSite | Act::Split | Act::KeepAwake => {
                matches!(when, When::Site { .. })
            }
            Act::MoveDownload { .. } => matches!(when, When::Download { .. }),
            Act::Workspace { .. } => {
                matches!(when, When::Site { .. } | When::Clock { .. })
            }
            Act::Mute | Act::DarkTheme { .. } | Act::HibernateInactive => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Modalita' di prova: scrive nel registro cosa farebbe, senza farlo.
    #[serde(default)]
    pub trial: bool,
    pub when: When,
    #[serde(default)]
    pub only_if: Conditions,
    pub then: Vec<Act>,
}

impl Rule {
    /// Perche' la regola non si puo' salvare.
    pub fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("Dai un nome alla regola".into());
        }
        if self.then.is_empty() {
            return Some("Scegli almeno un'azione".into());
        }
        if let Some(a) = self.then.iter().find(|a| !a.fits(&self.when)) {
            return Some(format!("L'azione {a:?} non vale per questo evento"));
        }
        match &self.when {
            When::Site { domains } => {
                if domains.is_empty()
                    && self
                        .then
                        .iter()
                        .any(|a| matches!(a, Act::Identity { .. } | Act::Workspace { .. }))
                {
                    return Some("Indica almeno un sito".into());
                }
                if let Some(d) = domains.iter().find(|d| !valid_domain(d)) {
                    return Some(format!("Sito non valido: {d}"));
                }
            }
            When::Clock { at, .. } if *at >= 1440 => return Some("Ora non valida".into()),
            When::LowRam { below } if !(1..=90).contains(below) => {
                return Some("Percentuale di RAM non valida".into());
            }
            _ => {}
        }
        for a in &self.then {
            if let Act::MoveDownload { folder } = a
                && !local_folder(folder)
            {
                return Some(
                    "La cartella deve essere su un disco di questo PC (es. D:\\Foto)".into(),
                );
            }
        }
        None
    }
}

fn valid_domain(d: &str) -> bool {
    d.contains('.')
        && d.len() <= 253
        && d.split('.').all(|p| {
            !p.is_empty() && p.len() <= 63 && p.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
}

/// Una cartella come la si confronta: `C:/Scuola/` e `c:\scuola` sono la stessa.
pub fn folder_key(f: &str) -> String {
    let k = f.trim().replace('/', "\\").to_lowercase();
    let cut = k.trim_end_matches('\\');
    // `c:\` resta `c:\`
    if cut.len() <= 2 { k } else { cut.to_string() }
}

/// `X:\...` senza risalite: mai condivisioni di rete, che porterebbero i file fuori dal PC.
fn local_folder(f: &str) -> bool {
    let b = f.as_bytes();
    b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/')
        && !f.split(['\\', '/']).any(|p| p == "..")
}

/// Cosa e' appena successo.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Site {
        host: String,
    },
    /// Orologio: minuto attuale (l'app lo invia una volta per minuto).
    Clock,
    Workspace {
        id: String,
    },
    LowRam {
        free_pct: f64,
    },
    Download {
        file: String,
    },
}

/// Situazione al momento dell'evento.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Now {
    pub minute: Minute,
    /// 1 = lunedi'.
    pub weekday: u8,
    pub workspace: String,
}

pub fn clock(m: Minute) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// "8:30" -> minuti dalla mezzanotte.
pub fn parse_clock(s: &str) -> Option<Minute> {
    let (h, m) = s.trim().split_once([':', '.'])?;
    let (h, m): (Minute, Minute) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn in_domain(host: &str, domain: &str) -> bool {
    let d = domain.trim_start_matches("www.");
    host == d || host.strip_suffix(d).is_some_and(|h| h.ends_with('.'))
}

/// L'evento corrisponde? `Ok` con la spiegazione, `Err` con il motivo per cui no.
fn event_matches(when: &When, event: &Event, now: &Now) -> Result<String, String> {
    match (when, event) {
        (When::Site { domains }, Event::Site { host }) => {
            if domains.is_empty() {
                return Ok(format!("hai aperto {host}"));
            }
            match domains.iter().find(|d| in_domain(host, d)) {
                Some(d) => Ok(format!("hai aperto {host} (sito {d})")),
                None => Err(format!("{host} non e' tra i siti della regola")),
            }
        }
        (When::Clock { at, days }, Event::Clock) => {
            if *at != now.minute {
                return Err(format!("non sono le {}", clock(*at)));
            }
            if !days.is_empty() && !days.contains(&now.weekday) {
                return Err("non e' uno dei giorni scelti".into());
            }
            Ok(format!("sono le {}", clock(*at)))
        }
        (When::Workspace { id: want }, Event::Workspace { id }) => {
            if want.is_empty() || want == id {
                Ok(format!("sei entrato nel workspace {id}"))
            } else {
                Err(format!("il workspace e' {id}"))
            }
        }
        (When::LowRam { below }, Event::LowRam { free_pct }) => {
            if *free_pct < f64::from(*below) {
                Ok(format!("RAM libera al {free_pct:.0}%, sotto il {below}%"))
            } else {
                Err(format!("RAM libera al {free_pct:.0}%"))
            }
        }
        (When::Download { extensions }, Event::Download { file }) => {
            let ext = file.rsplit_once('.').map_or("", |(_, e)| e).to_lowercase();
            if extensions.is_empty() || extensions.contains(&ext) {
                Ok(format!("e' finito il download di {file}"))
            } else {
                Err(format!("il file e' .{ext}"))
            }
        }
        _ => Err("e' un altro tipo di evento".into()),
    }
}

fn conditions_hold(c: &Conditions, now: &Now) -> Result<Vec<String>, String> {
    let mut why = Vec::new();
    if let Some(w) = &c.workspace {
        if *w != now.workspace {
            return Err(format!("vale solo nel workspace {w}"));
        }
        why.push(format!("sei nel workspace {w}"));
    }
    if let Some((from, to)) = c.between {
        let inside = if from <= to {
            (from..to).contains(&now.minute)
        } else {
            now.minute >= from || now.minute < to
        };
        let span = format!("{}-{}", clock(from), clock(to));
        if !inside {
            return Err(format!("vale solo tra le {span}"));
        }
        why.push(format!("e' nella fascia {span}"));
    }
    if !c.days.is_empty() {
        if !c.days.contains(&now.weekday) {
            return Err("non e' uno dei giorni scelti".into());
        }
        why.push("e' un giorno scelto".into());
    }
    Ok(why)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub rule: String,
    pub name: String,
    pub fires: bool,
    pub trial: bool,
    /// Spiegazione leggibile, sia quando scatta sia quando no.
    pub why: String,
    pub then: Vec<Act>,
}

/// Valuta tutte le regole attive, nell'ordine in cui sono elencate.
pub fn evaluate(rules: &[Rule], event: &Event, now: &Now) -> Vec<Verdict> {
    rules
        .iter()
        .filter(|r| r.enabled)
        .map(|r| {
            let verdict = event_matches(&r.when, event, now).and_then(|first| {
                conditions_hold(&r.only_if, now).map(|mut more| {
                    more.insert(0, first);
                    more.join(", ")
                })
            });
            let (fires, why) = match verdict {
                Ok(w) => (true, w),
                Err(w) => (false, w),
            };
            Verdict {
                rule: r.id.clone(),
                name: r.name.clone(),
                fires,
                trial: r.trial,
                why,
                then: r.then.clone(),
            }
        })
        .collect()
}

/// Protezione dai cicli: una regola che scatta troppe volte in poco tempo sullo stesso oggetto
/// viene fermata fino al prossimo avvio (o finche' non la si modifica).
#[derive(Debug, Default)]
pub struct Guard {
    recent: HashMap<(String, String), Vec<u64>>,
    stopped: HashMap<String, String>,
}

/// Scatti ammessi per la stessa regola e lo stesso oggetto nella finestra di tempo.
const MAX_FIRES: usize = 5;
const WINDOW_MS: u64 = 20_000;

impl Guard {
    /// `subject`: sito, workspace o file su cui la regola agisce. False se e' un ciclo.
    pub fn allow(&mut self, rule: &str, subject: &str, now_ms: u64) -> bool {
        if self.stopped.contains_key(rule) {
            return false;
        }
        let list = self
            .recent
            .entry((rule.to_string(), subject.to_string()))
            .or_default();
        list.retain(|t| now_ms.saturating_sub(*t) < WINDOW_MS);
        list.push(now_ms);
        if list.len() > MAX_FIRES {
            self.stopped.insert(
                rule.to_string(),
                format!("scattata {} volte di fila su {subject}", list.len()),
            );
            return false;
        }
        true
    }

    pub fn stopped(&self, rule: &str) -> Option<&str> {
        self.stopped.get(rule).map(String::as_str)
    }

    pub fn reset(&mut self, rule: &str) {
        self.stopped.remove(rule);
        self.recent.retain(|(r, _), _| r != rule);
    }
}

/// Legge le regole una per una: una voce non valida (o di una versione futura) non fa perdere le
/// altre. Restituisce le regole e le voci da conservare cosi' come sono.
pub fn parse_list(text: &str) -> (Vec<Rule>, Vec<serde_json::Value>) {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str(text) else {
        return (Vec::new(), Vec::new());
    };
    let (mut rules, mut unknown) = (Vec::new(), Vec::new());
    for v in list {
        match serde_json::from_value::<Rule>(v.clone()) {
            Ok(r) if r.problem().is_none() => rules.push(r),
            _ => unknown.push(v),
        }
    }
    (rules, unknown)
}

pub fn to_json(rules: &[Rule], unknown: &[serde_json::Value]) -> String {
    let mut list: Vec<serde_json::Value> = rules
        .iter()
        .filter_map(|r| serde_json::to_value(r).ok())
        .collect();
    list.extend(unknown.iter().cloned());
    serde_json::to_string_pretty(&list).unwrap_or_else(|_| "[]".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(when: When, then: Vec<Act>) -> Rule {
        Rule {
            id: "r1".into(),
            name: "Prova".into(),
            enabled: true,
            trial: false,
            when,
            only_if: Conditions::default(),
            then,
        }
    }

    fn work() -> Rule {
        rule(
            When::Site {
                domains: vec!["github.com".into(), "azienda.example".into()],
            },
            vec![Act::Identity { id: "id-1".into() }],
        )
    }

    fn at(h: Minute, m: Minute, day: u8, ws: &str) -> Now {
        Now {
            minute: h * 60 + m,
            weekday: day,
            workspace: ws.into(),
        }
    }

    fn site(h: &str) -> Event {
        Event::Site { host: h.into() }
    }

    #[test]
    fn work_sites_match_with_their_subdomains_only() {
        let r = [work()];
        let now = at(9, 0, 1, "personale");
        for h in ["github.com", "gist.github.com", "azienda.example"] {
            let v = evaluate(&r, &site(h), &now);
            assert!(v[0].fires, "{h}");
            assert!(v[0].why.contains(h));
        }
        for h in [
            "notgithub.com",
            "github.com.truffa.example",
            "azienda.example.org",
        ] {
            let v = evaluate(&r, &site(h), &now);
            assert!(!v[0].fires, "{h}");
            assert!(!v[0].why.is_empty());
        }
        let mut off = work();
        off.enabled = false;
        assert!(evaluate(&[off], &site("github.com"), &now).is_empty());
    }

    #[test]
    fn conditions_explain_themselves() {
        let mut r = work();
        r.only_if = Conditions {
            workspace: Some("lavoro".into()),
            between: Some((8 * 60, 18 * 60)),
            days: vec![1, 2, 3, 4, 5],
        };
        let one =
            |now: &Now| evaluate(std::slice::from_ref(&r), &site("github.com"), now).remove(0);
        assert!(one(&at(9, 0, 1, "lavoro")).fires);
        assert!(one(&at(9, 0, 1, "personale")).why.contains("lavoro"));
        assert!(one(&at(18, 0, 1, "lavoro")).why.contains("08:00-18:00"));
        assert!(!one(&at(9, 0, 7, "lavoro")).fires);
        // fascia che passa la mezzanotte
        let mut night = work();
        night.only_if.between = Some((22 * 60, 6 * 60));
        let f = |h| {
            evaluate(
                std::slice::from_ref(&night),
                &site("github.com"),
                &at(h, 0, 1, ""),
            )[0]
            .fires
        };
        assert!(f(23) && f(3) && !f(12));
    }

    #[test]
    fn other_events() {
        let now = at(18, 30, 5, "lavoro");
        let clock_rule = rule(
            When::Clock {
                at: 18 * 60 + 30,
                days: vec![5],
            },
            vec![Act::DarkTheme { on: true }],
        );
        assert!(evaluate(std::slice::from_ref(&clock_rule), &Event::Clock, &now)[0].fires);
        assert!(!evaluate(&[clock_rule], &Event::Clock, &at(18, 31, 5, ""))[0].fires);
        let ram = rule(When::LowRam { below: 15 }, vec![Act::HibernateInactive]);
        let low = |p| {
            evaluate(
                std::slice::from_ref(&ram),
                &Event::LowRam { free_pct: p },
                &now,
            )[0]
            .fires
        };
        assert!(low(9.0) && !low(40.0));
        let dl = rule(
            When::Download {
                extensions: vec!["pdf".into()],
            },
            vec![Act::MoveDownload {
                folder: "D:\\Documenti".into(),
            }],
        );
        let done = |f: &str| {
            evaluate(
                std::slice::from_ref(&dl),
                &Event::Download { file: f.into() },
                &now,
            )[0]
            .fires
        };
        assert!(done("Fattura.PDF") && !done("foto.jpg") && !done("pdf"));
    }

    #[test]
    fn dangerous_or_meaningless_rules_are_refused() {
        assert_eq!(work().problem(), None);
        let folder = |f: &str| {
            rule(
                When::Download { extensions: vec![] },
                vec![Act::MoveDownload { folder: f.into() }],
            )
            .problem()
        };
        assert_eq!(folder("D:\\Foto"), None);
        for bad in [
            "\\\\server\\condivisa",
            "//server/x",
            "Foto",
            "",
            "C:\\a\\..\\b",
            "C:",
        ] {
            assert!(folder(bad).is_some(), "{bad}");
        }
        // identita' per ogni sito del mondo, o su un evento senza sito
        assert!(
            rule(
                When::Site { domains: vec![] },
                vec![Act::Identity { id: "x".into() }]
            )
            .problem()
            .is_some()
        );
        assert!(
            rule(When::LowRam { below: 10 }, vec![Act::Split])
                .problem()
                .is_some()
        );
        for d in ["", "senza-punto", "a..b", "a b.it", "http://x.it"] {
            let r = rule(
                When::Site {
                    domains: vec![d.into()],
                },
                vec![Act::Mute],
            );
            assert!(r.problem().is_some(), "{d}");
        }
    }

    #[test]
    fn loops_are_stopped_and_can_be_reset() {
        let mut g = Guard::default();
        for i in 0..MAX_FIRES as u64 {
            assert!(g.allow("r1", "github.com", i * 100));
        }
        // stessa regola, altro sito: indipendente
        assert!(g.allow("r1", "altro.example", 600));
        assert!(!g.allow("r1", "github.com", 700));
        assert!(g.stopped("r1").is_some());
        assert!(!g.allow("r1", "altro.example", 800), "ferma ovunque");
        assert!(g.allow("r2", "github.com", 800));
        g.reset("r1");
        assert!(g.allow("r1", "github.com", 900));
        // uso normale, distanziato nel tempo: mai fermata
        for i in 0..50u64 {
            assert!(g.allow("r3", "github.com", i * WINDOW_MS));
        }
    }

    #[test]
    fn unknown_rules_survive_a_save() {
        let text = format!(
            "[{}, {{\"id\":\"x\",\"tipo_futuro\":1}}]",
            serde_json::to_string(&work()).unwrap()
        );
        let (rules, unknown) = parse_list(&text);
        assert_eq!((rules.len(), unknown.len()), (1, 1));
        let (again, left) = parse_list(&to_json(&rules, &unknown));
        assert_eq!(again, rules);
        assert_eq!(left, unknown);
        assert_eq!(parse_list("rotto").0.len(), 0);
    }

    #[test]
    fn clock_text() {
        assert_eq!(parse_clock(" 8:05 "), Some(485));
        assert_eq!(parse_clock("18.30"), Some(1110));
        for bad in ["24:00", "8", "x:y", "8:60", ""] {
            assert_eq!(parse_clock(bad), None, "{bad}");
        }
        assert_eq!(clock(485), "08:05");
    }
}
