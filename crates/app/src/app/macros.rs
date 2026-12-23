//! Registratore di azioni: registra clic, testo e navigazione su siti approvati e li ripete.
//!
//! Regole che non si possono spegnere: solo i domini approvati; mai password, codici, pagamenti o
//! CAPTCHA; conferma prima di ogni invio o eliminazione; se un elemento manca o e' ambiguo ci si
//! ferma. Niente avvii automatici: parte solo da un comando dell'utente.

use super::BrowserApp;
use crate::features::host_of;
use engine::TabId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ui::Action;
use ui::model::{TabState, Tool};
use ui::sheet::{Button, Card, Field, Part, Row, Sheet, Tone};
use ui::shell::RunBar;

pub(super) const TAG_STEP: u64 = 9_140;
/// Funzione del mondo isolato che manda i passaggi.
const BINDING: &str = "__chrustStep";
pub(super) const COMMON_JS: &str = include_str!("macros.js");
const RECORD_JS: &str = include_str!("macros_rec.js");
const RUN_JS: &str = include_str!("macros_run.js");

/// Quanto si aspetta un elemento prima di fermarsi.
const PATIENCE: Duration = Duration::from_secs(10);
/// Quanto si aspetta una pagina nuova.
const PAGE: Duration = Duration::from_secs(20);
const RETRY: Duration = Duration::from_millis(150);
const MAX_STEPS: usize = 200;
const MAX_TEXT: usize = 2000;
const MAX_TIMES: u32 = 50;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Sign {
    c: String,
    s: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Target {
    tag: String,
    #[serde(rename = "type")]
    kind: String,
    pub(crate) text: String,
    label: String,
    css: Vec<Sign>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Step {
    /// `vai`, `clic`, `scrivi`, `scegli`, `spunta`, `invio`, `aspetta`, `tu`.
    pub(crate) kind: String,
    pub(crate) target: Target,
    pub(crate) value: String,
    /// Durante la registrazione dopo questo passaggio e' arrivata una pagina nuova.
    pub(crate) nav: bool,
    pub(crate) send: bool,
    pub(crate) kill: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Macro {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) start: String,
    /// Host approvati, uno per uno.
    pub(crate) sites: Vec<String>,
    pub(crate) identity: String,
    pub(crate) steps: Vec<Step>,
    /// Variabili e valore proposto.
    pub(crate) vars: Vec<(String, String)>,
}

struct Recording {
    tab: TabId,
    key: String,
    mac: Macro,
    last: Option<Instant>,
    /// Sito raggiunto e non approvato: qui non si registra.
    outside: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Phase {
    /// Aspetta la pagina di partenza.
    Open,
    /// Cerca l'elemento senza toccarlo.
    Look,
    /// Domanda all'utente prima di un invio o di un'eliminazione.
    Confirm(String),
    Act,
    /// Rilegge cio' che ha scritto.
    Check,
    /// Aspetta che la pagina abbia finito; `true` = deve arrivarne una nuova.
    Settle(bool),
    /// Un passaggio che spetta all'utente.
    Human(String),
}

/// Domanda all'utente: vale per quell'elemento, in quella pagina, e basta.
#[derive(Debug, Clone, PartialEq)]
struct Asked {
    name: String,
    url: String,
    navs: u32,
}

pub(crate) struct Run {
    pub(crate) tab: TabId,
    mac: Macro,
    vals: HashMap<String, String>,
    pub(crate) i: usize,
    pub(crate) phase: Phase,
    seq: u64,
    asked: Option<Instant>,
    next: Instant,
    until: Instant,
    navs: u32,
    navs_before: u32,
    /// Cio' che l'utente ha approvato: elemento, pagina e numero di navigazioni.
    confirmed: Option<Asked>,
    asked_about: Option<Asked>,
    done: u32,
    times: u32,
    why: String,
}

#[derive(Default)]
pub(crate) struct Macros {
    pub(crate) list: Vec<Macro>,
    pub(crate) shown: String,
    /// Passaggio aperto nell'editor.
    step: Option<usize>,
    rec: Option<Recording>,
    pub(crate) run: Option<Run>,
    seq: u64,
    pub(crate) error: String,
    /// Esito dell'ultima ripetizione: (riuscita, testo).
    pub(crate) outcome: Option<(bool, String)>,
}

fn file(root: &Path) -> PathBuf {
    root.join("procedure.bin")
}

/// Testo con i valori delle variabili `{{nome}}`; una variabile senza valore e' un errore.
fn fill(text: &str, vals: &HashMap<String, String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(a) = rest.find("{{") {
        let Some(len) = rest[a..].find("}}") else {
            break;
        };
        let name = rest[a + 2..a + len].trim();
        out += &rest[..a];
        out += vals
            .get(name)
            .ok_or_else(|| format!("la variabile \"{name}\" non ha un valore"))?;
        rest = &rest[a + len + 2..];
    }
    Ok(out + rest)
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

impl Target {
    fn name(&self) -> String {
        let n = if self.text.is_empty() {
            &self.label
        } else {
            &self.text
        };
        if n.is_empty() {
            let c = self.css.first().map_or(self.tag.as_str(), |c| &c.c);
            short(c, 50)
        } else {
            format!("\"{}\"", short(n, 50))
        }
    }

    fn valid(&self) -> bool {
        !self.tag.is_empty()
            && self.tag.len() <= 40
            && self.text.len() <= 600
            && self.label.len() <= 600
            && !self.css.is_empty()
            && self.css.len() <= 14
            && self.css.iter().all(|c| c.c.len() <= 1500)
    }
}

impl Step {
    fn describe(&self) -> String {
        let t = self.target.name();
        match self.kind.as_str() {
            "vai" => format!("Vai a {}", short(&self.value, 80)),
            "clic" => format!("Premi {t}"),
            "scrivi" => format!("Scrivi in {t}"),
            "scegli" => format!("Scegli in {t}"),
            "spunta" if self.value == "true" => format!("Spunta {t}"),
            "spunta" => format!("Togli la spunta a {t}"),
            "invio" => format!("Premi Invio in {t}"),
            "aspetta" => format!("Aspetta {} millisecondi", self.value),
            _ => format!("Tocca a te: {}", self.value),
        }
    }

    /// Un passaggio arrivato dalla pagina: forma e misure controllate.
    fn accepted(&self) -> bool {
        let known = ["clic", "scrivi", "scegli", "spunta", "invio"].contains(&self.kind.as_str());
        (known && self.target.valid() || self.kind == "tu") && self.value.len() <= MAX_TEXT * 4
    }
}

/// Spiegazione di un arresto.
fn reason(why: &str, now: &str) -> String {
    match why {
        "manca" => "l'elemento non c'e' in questa pagina".into(),
        "ambiguo" => "piu' elementi corrispondono e non si puo' sapere quale".into(),
        "cambiato" => format!("l'elemento e' cambiato: ora e' \"{}\"", short(now, 60)),
        "spento" => "l'elemento e' disattivato".into(),
        "coperto" => "l'elemento e' coperto da altro".into(),
        "riquadro" => "il clic cadrebbe in un riquadro di un altro sito: fallo tu".into(),
        "altrove" => "la scheda e' passata a un altro sito".into(),
        "opzione" => "la voce da scegliere non c'e' piu'".into(),
        "fuoco" => "il campo non accetta la scrittura".into(),
        "segreto" => "e' un campo per password o codici: questi li scrivi solo tu".into(),
        "pagamento" => "e' una pagina di pagamento".into(),
        _ => "la pagina non risponde".into(),
    }
}

impl Macros {
    /// Sta registrando o ripetendo.
    pub(super) fn working(&self) -> bool {
        self.run.is_some() || self.rec.is_some()
    }
}

impl BrowserApp {
    // ---- file --------------------------------------------------------------------------------

    pub(crate) fn load_macros(&mut self) {
        let f = file(self.paths.root());
        let Ok(raw) = std::fs::read(&f) else { return };
        let list = vault::dpapi::unprotect(&raw)
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Macro>>(&b).ok());
        match list {
            Some(l) => self.macros.list = l,
            None => {
                let _ = std::fs::copy(&f, f.with_extension("bin.rovinato"));
                self.macros.error =
                    "Le procedure salvate non si leggono: il file resta da parte".into();
            }
        }
    }

    fn save_macros(&mut self) {
        let done = serde_json::to_vec(&self.macros.list)
            .map_err(|e| e.to_string())
            .and_then(|b| vault::dpapi::protect(&b).map_err(|e| e.to_string()))
            .and_then(|b| {
                common::fsutil::write_atomic(&file(self.paths.root()), &b)
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = done {
            self.macros.error = format!("Procedure non salvate: {e}");
        }
        crate::health::keep(&self.paths, "procedure.bin");
        self.tool_changed(Tool::Macros);
    }

    fn macro_mut(&mut self, id: &str) -> Option<&mut Macro> {
        self.macros.list.iter_mut().find(|m| m.id == id)
    }

    // ---- comandi -----------------------------------------------------------------------------

    pub(super) fn macros_command(&mut self, name: &str, arg: &str) {
        self.macros.error.clear();
        let shown = self.macros.shown.clone();
        match name {
            "macro_enabled" => {
                self.feat.settings.macros = arg == "true";
                if arg != "true" {
                    self.macros.rec = None;
                    self.macro_end(false, "Fermata: il registratore e' stato spento".into());
                }
                self.feat.save();
                self.refresh_settings_view();
            }
            "macro_record" => self.macro_record(),
            "macro_approve" => {
                if let Some(r) = &mut self.macros.rec
                    && !r.outside.is_empty()
                {
                    let host = std::mem::take(&mut r.outside);
                    r.mac.sites.push(host);
                    let tab = r.tab;
                    self.macro_page(tab);
                }
            }
            "macro_stop" => {
                self.macro_record_end(true);
                self.macro_end(false, "Fermata da te".into());
            }
            "macro_discard" => self.macro_record_end(false),
            "macro_run" => self.macro_start(arg),
            "macro_confirm" => {
                let tab = self.macros.run.as_ref().map_or(0, |r| r.tab);
                let url = self.engine.url(tab).unwrap_or_default();
                if let Some(r) = &mut self.macros.run
                    && matches!(r.phase, Phase::Confirm(_))
                {
                    // la pagina e' cambiata con la domanda aperta: si guarda e si chiede di nuovo
                    let same = r
                        .asked_about
                        .take()
                        .filter(|a| a.url == url && a.navs == r.navs);
                    r.phase = if same.is_some() {
                        Phase::Act
                    } else {
                        Phase::Look
                    };
                    r.confirmed = same;
                    r.until = Instant::now() + PATIENCE;
                }
            }
            "macro_continue" => {
                if let Some(r) = &mut self.macros.run
                    && matches!(r.phase, Phase::Human(_))
                {
                    let own = r.mac.steps.get(r.i).is_some_and(|s| s.kind == "tu");
                    r.until = Instant::now() + PATIENCE;
                    if own {
                        r.phase = Phase::Settle(false);
                    } else {
                        r.phase = Phase::Look;
                    }
                }
            }
            "macro_show" => {
                self.macros.shown = arg.to_string();
                self.macros.step = None;
            }
            "macro_delete" => {
                self.macros.list.retain(|m| m.id != arg);
                self.macros.shown.clear();
                self.save_macros();
            }
            "macro_rename" => {
                let v: Value = serde_json::from_str(arg).unwrap_or_default();
                let name = v[format!("macro_name:{shown}")]
                    .as_str()
                    .unwrap_or("")
                    .trim();
                if let Some(m) = self.macro_mut(&shown)
                    && !name.is_empty()
                {
                    m.name = name.chars().take(80).collect();
                    self.save_macros();
                }
            }
            "macro_step" => self.macros.step = arg.parse().ok(),
            "macro_step_close" => self.macros.step = None,
            "macro_step_up" | "macro_step_down" | "macro_step_del" => {
                self.macro_move(name, arg.parse().unwrap_or(usize::MAX));
            }
            "macro_step_save" => self.macro_step_save(arg),
            "macro_step_var" => self.macro_step_var(arg.parse().unwrap_or(usize::MAX)),
            "macro_step_wait" => {
                if let Some(m) = self.macro_mut(&shown)
                    && m.steps.len() < MAX_STEPS
                {
                    m.steps.push(Step {
                        kind: "aspetta".into(),
                        value: "1000".into(),
                        ..Default::default()
                    });
                    self.save_macros();
                }
            }
            _ => {}
        }
        self.tool_changed(Tool::Macros);
    }

    fn macro_move(&mut self, what: &str, i: usize) {
        let shown = self.macros.shown.clone();
        self.macros.step = None;
        let Some(m) = self.macro_mut(&shown).filter(|m| i < m.steps.len()) else {
            return;
        };
        match what {
            "macro_step_up" if i > 0 => m.steps.swap(i, i - 1),
            "macro_step_down" if i + 1 < m.steps.len() => m.steps.swap(i, i + 1),
            "macro_step_del" => {
                m.steps.remove(i);
            }
            _ => return,
        }
        self.save_macros();
    }

    fn macro_step_save(&mut self, arg: &str) {
        let v: Value = serde_json::from_str(arg).unwrap_or_default();
        let shown = self.macros.shown.clone();
        let Some(i) = v["arg"].as_str().and_then(|a| a.parse::<usize>().ok()) else {
            return;
        };
        let field = |k: &str| v[format!("{k}:{shown}:{i}")].as_str().map(str::to_string);
        let (value, ask) = (field("step_value"), field("step_ask"));
        let Some(m) = self.macro_mut(&shown) else {
            return;
        };
        let sites = m.sites.clone();
        let Some(s) = m.steps.get_mut(i) else { return };
        if let Some(value) = value {
            let host = host_of(&value);
            let ok = match s.kind.as_str() {
                "vai" => crate::webapps::is_web(&value) && sites.contains(&host),
                "aspetta" => value.trim().parse::<u64>().is_ok_and(|n| n <= 60_000),
                "spunta" => ["true", "false"].contains(&value.as_str()),
                _ => value.len() <= MAX_TEXT * 4,
            };
            if !ok {
                self.macros.error = match s.kind.as_str() {
                    "vai" => "L'indirizzo deve stare in un sito approvato".into(),
                    "aspetta" => "Scrivi i millisecondi, al massimo 60000".into(),
                    _ => "Valore non accettato".into(),
                };
                return;
            }
            s.value = value;
        }
        // si puo' aggiungere una conferma, mai togliere quella di un invio o di un'eliminazione
        if s.kind == "clic" && !s.kill && ask.as_deref() == Some("true") {
            s.send = true;
        }
        let value = s.value.clone();
        for name in names_in(&value) {
            if !m.vars.iter().any(|(n, _)| *n == name) {
                m.vars.push((name, String::new()));
            }
        }
        self.macros.step = None;
        self.save_macros();
    }

    /// Il testo del passaggio diventa una variabile, chiesta a ogni avvio.
    fn macro_step_var(&mut self, i: usize) {
        let shown = self.macros.shown.clone();
        let Some(m) = self.macro_mut(&shown) else {
            return;
        };
        let n = (1..)
            .map(|n| format!("testo{n}"))
            .find(|n| !m.vars.iter().any(|(v, _)| v == n))
            .unwrap_or_default();
        if let Some(s) = m.steps.get_mut(i).filter(|s| s.kind == "scrivi") {
            let old = std::mem::replace(&mut s.value, format!("{{{{{n}}}}}"));
            m.vars.push((n, old));
            self.macros.step = None;
            self.save_macros();
        }
    }

    // ---- registrazione -----------------------------------------------------------------------

    fn macro_record(&mut self) {
        if !self.feat.settings.macros {
            self.macros.error = "Il registratore e' spento".into();
            return;
        }
        if self.macros.rec.is_some() || self.macros.run.is_some() {
            return;
        }
        let tab = self.last_web_tab().and_then(|id| self.model.tab(id));
        let Some(t) = tab.filter(|t| !t.is_temporary()) else {
            self.macros.error =
                "Apri prima il sito su cui registrare, in una scheda non temporanea".into();
            return;
        };
        let (tab, url, identity) = (t.id, super::strip_userinfo(&t.url), t.identity.clone());
        let host = host_of(&url);
        self.macros.rec = Some(Recording {
            tab,
            key: common::new_uid(),
            mac: Macro {
                id: common::new_uid(),
                name: format!("Procedura su {}", host.trim_start_matches("www.")),
                start: url,
                sites: vec![host],
                identity,
                ..Default::default()
            },
            last: None,
            outside: String::new(),
        });
        self.macros.outcome = None;
        self.model.activate(tab);
        self.macro_page(tab);
    }

    fn macro_record_end(&mut self, keep: bool) {
        let Some(r) = self.macros.rec.take() else {
            return;
        };
        // la pagina smette di ascoltare
        let _ = self
            .engine
            .eval_isolated(r.tab, "window.__chrustRec=null", 0);
        if !keep {
            return;
        }
        if r.mac.steps.is_empty() {
            self.shell.notice = Some("Nessun passaggio registrato".into());
            return;
        }
        self.macros.shown.clone_from(&r.mac.id);
        self.macros.list.push(r.mac);
        self.save_macros();
        self.apply(Action::OpenPage(Tool::Macros.page()));
    }

    /// Host della pagina che il motore ha davvero aperto; vuoto finche' non e' una pagina web.
    fn page_host(&self, tab: TabId) -> String {
        let url = self.engine.url(tab).unwrap_or_default();
        if crate::webapps::is_web(&url) {
            host_of(&url)
        } else {
            String::new()
        }
    }

    /// Una pagina della scheda e' pronta: ci si mette in ascolto, se il sito e' approvato.
    pub(super) fn macro_page(&mut self, tab: TabId) {
        let host = self.page_host(tab);
        if self.macros.run.as_ref().is_some_and(|r| r.tab == tab) && !host.is_empty() {
            // da subito si tiene conto dei campi che nascono password e poi si mostrano
            let _ = self
                .engine
                .eval_isolated(tab, &format!("(()=>{{{COMMON_JS}}})()"), 0);
        }
        let Some(r) = self.macros.rec.as_mut().filter(|r| r.tab == tab) else {
            return;
        };
        if host.is_empty() {
            return;
        }
        if !r.mac.sites.contains(&host) {
            r.outside = host;
            return;
        }
        r.outside.clear();
        let js = format!(
            "(()=>{{const KEY={};{COMMON_JS}\n{RECORD_JS}}})()",
            json!(r.key)
        );
        if let Err(e) = self.engine.listen_isolated(tab, BINDING) {
            tracing::warn!("registratore non in ascolto: {e}");
        }
        let _ = self.engine.eval_isolated(tab, &js, 0);
    }

    /// Passaggio arrivato dal mondo isolato della pagina.
    pub(super) fn macro_step_in(&mut self, tab: TabId, name: &str, payload: &str) {
        if name != BINDING || payload.len() > 64 * 1024 {
            return;
        }
        let v: Value = serde_json::from_str(payload).unwrap_or_default();
        let host = self.page_host(tab);
        let Some(r) = self.macros.rec.as_mut().filter(|r| r.tab == tab) else {
            return;
        };
        if v["key"].as_str() != Some(r.key.as_str())
            || !r.mac.sites.contains(&host)
            || r.mac.steps.len() >= MAX_STEPS
        {
            return;
        }
        let Ok(s) = serde_json::from_value::<Step>(v["step"].clone()) else {
            return;
        };
        if !s.accepted() {
            return;
        }
        r.last = Some(Instant::now());
        // riscrivere nello stesso campo sostituisce il testo di prima
        if let Some(p) = r.mac.steps.last_mut()
            && s.kind == "scrivi"
            && p.kind == "scrivi"
            && p.target == s.target
        {
            p.value = s.value;
            return;
        }
        if s.kind == "tu" && r.mac.steps.last() == Some(&s) {
            return;
        }
        r.mac.steps.push(s);
    }

    /// La scheda ha caricato un altro indirizzo.
    pub(super) fn macro_navigated(&mut self, tab: TabId, url: &str) {
        if let Some(r) = self.macros.run.as_mut().filter(|r| r.tab == tab) {
            r.navs += 1;
        }
        let Some(r) = self.macros.rec.as_mut().filter(|r| r.tab == tab) else {
            return;
        };
        let after_a_step = r.last.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        match r.mac.steps.last_mut() {
            // conseguenza dell'ultimo gesto
            Some(s) if after_a_step && ["clic", "invio", "scegli"].contains(&s.kind.as_str()) => {
                s.nav = true;
            }
            Some(s) if s.kind == "vai" && s.value == url => {}
            _ => {
                let first = r.mac.steps.is_empty() && url == r.mac.start;
                if !first && r.mac.sites.contains(&host_of(url)) {
                    r.mac.steps.push(Step {
                        kind: "vai".into(),
                        value: super::strip_userinfo(url),
                        nav: true,
                        ..Default::default()
                    });
                }
            }
        }
    }

    // ---- ripetizione -------------------------------------------------------------------------

    /// `arg`: modulo con `arg` = id, `var:<id>:<nome>` e `times:<id>`.
    fn macro_start(&mut self, arg: &str) {
        let v: Value = serde_json::from_str(arg).unwrap_or_else(|_| json!({ "arg": arg }));
        let id = v["arg"].as_str().unwrap_or(arg).to_string();
        if !self.feat.settings.macros || self.macros.run.is_some() || self.macros.rec.is_some() {
            return;
        }
        let Some(mac) = self.macros.list.iter().find(|m| m.id == id).cloned() else {
            return;
        };
        let start_host = host_of(&mac.start);
        if mac.steps.is_empty() || !mac.sites.contains(&start_host) {
            self.macros.error = "La procedura e' vuota o parte da un sito non approvato".into();
            return;
        }
        if !mac.identity.is_empty() && self.model.identity(&mac.identity).is_none() {
            self.macros.error = "L'identita' con cui era stata registrata non c'e' piu'".into();
            return;
        }
        let vals: HashMap<String, String> = mac
            .vars
            .iter()
            .map(|(n, d)| {
                let typed = v[format!("var:{id}:{n}")].as_str();
                (n.clone(), typed.unwrap_or(d).to_string())
            })
            .collect();
        for s in &mac.steps {
            if let Err(e) = fill(&s.value, &vals) {
                self.macros.error = format!("Non parte: {e}");
                return;
            }
        }
        let times = v[format!("times:{id}")]
            .as_str()
            .and_then(|t| t.trim().parse::<u32>().ok())
            .unwrap_or(1)
            .clamp(1, MAX_TIMES);
        let tab = self.open_url(&mac.start, false);
        if let Some(t) = self.model.tab_mut(tab) {
            t.identity.clone_from(&mac.identity);
        }
        let now = Instant::now();
        self.macros.outcome = None;
        self.macros.run = Some(Run {
            tab,
            mac,
            vals,
            i: 0,
            phase: Phase::Open,
            seq: 0,
            asked: None,
            next: now,
            until: now + PAGE,
            navs: 0,
            navs_before: 0,
            confirmed: None,
            asked_about: None,
            done: 0,
            times,
            why: String::new(),
        });
    }

    fn macro_end(&mut self, ok: bool, text: String) {
        let Some(r) = self.macros.run.take() else {
            return;
        };
        let _ = self.engine.devtools(
            r.tab,
            "Emulation.setFocusEmulationEnabled",
            r#"{"enabled":false}"#,
            0,
        );
        tracing::info!("procedura: {}", if ok { "finita" } else { "fermata" });
        self.shell.notice = Some(text.clone());
        self.macros.outcome = Some((ok, text));
        self.tool_changed(Tool::Macros);
    }

    /// Si ferma spiegando a quale passaggio e perche'.
    fn macro_fail(&mut self, why: &str) {
        let Some(r) = &self.macros.run else { return };
        let what = r
            .mac
            .steps
            .get(r.i)
            .map_or_else(|| "partenza".to_string(), Step::describe);
        let text = format!("Fermata al passaggio {} ({what}): {why}", r.i + 1);
        self.macro_end(false, text);
    }

    /// Fa avanzare registrazione e ripetizione; la barra con "Ferma" resta sempre visibile.
    pub(super) fn macros_tick(&mut self) {
        if self.macros.run.is_none() && self.macros.rec.is_none() {
            self.shell.run_bar = None;
            return;
        }
        self.ctx.request_repaint_after(RETRY / 2);
        if let Some(r) = &self.macros.rec
            && self.model.tab(r.tab).is_none()
        {
            self.macro_record_end(true);
        }
        self.macro_advance();
        self.shell.run_bar = self.macro_bar();
    }

    fn macro_bar(&self) -> Option<RunBar> {
        if let Some(r) = &self.macros.rec {
            let mut bar = RunBar {
                text: format!(
                    "Registrazione su {}: {} passaggi",
                    r.mac.sites.join(", "),
                    r.mac.steps.len()
                ),
                stop: "Ferma e salva".into(),
                buttons: vec![("Butta via".into(), Action::cmd("macro_discard", ""))],
                warn: false,
                ..Default::default()
            };
            if !r.outside.is_empty() {
                bar.text = format!("{} non e' approvato: qui non registro", r.outside);
                bar.warn = true;
                bar.buttons.insert(
                    0,
                    (
                        format!("Approva {}", short(&r.outside, 40)),
                        Action::cmd("macro_approve", ""),
                    ),
                );
            }
            return Some(bar);
        }
        let r = self.macros.run.as_ref()?;
        let turn = if r.times > 1 {
            format!(" (giro {} di {})", r.done + 1, r.times)
        } else {
            String::new()
        };
        let mut bar = RunBar {
            text: format!(
                "{}{turn}: passaggio {} di {}",
                r.mac.name,
                (r.i + 1).min(r.mac.steps.len()),
                r.mac.steps.len()
            ),
            stop: "Ferma".into(),
            buttons: Vec::new(),
            warn: false,
            ..Default::default()
        };
        let site = self.page_host(r.tab);
        match &r.phase {
            Phase::Confirm(what) => {
                bar.warn = true;
                bar.text = format!("Premere {what} su {site}?");
                bar.buttons = vec![("Si', premi".into(), Action::cmd("macro_confirm", ""))];
            }
            Phase::Human(why) => {
                bar.warn = true;
                bar.text = format!("Tocca a te ({why}) su {site}, poi continua");
                bar.buttons = vec![("Continua".into(), Action::cmd("macro_continue", ""))];
            }
            _ if !self.model.visible_tabs().contains(&r.tab) => {
                bar.text += " · in pausa: torna alla sua scheda";
                bar.buttons = vec![("Vai alla scheda".into(), Action::Activate(r.tab))];
            }
            _ => {}
        }
        Some(bar)
    }

    fn macro_advance(&mut self) {
        let Some(r) = &self.macros.run else { return };
        let (tab, now) = (r.tab, Instant::now());
        let Some(t) = self.model.tab(tab) else {
            self.macro_end(false, "Fermata: la sua scheda e' stata chiusa".into());
            return;
        };
        let (loading, crashed) = (t.loading, t.crashed);
        let ready = self.engine.has_tab(tab) && t.state != TabState::Hibernated && !loading;
        if crashed {
            self.macro_fail("la pagina si e' interrotta");
            return;
        }
        // la pagina deve essere davanti a chi l'ha avviata
        if !self.model.visible_tabs().contains(&tab) {
            if let Some(r) = &mut self.macros.run {
                r.until = now + PATIENCE;
            }
            return;
        }
        let host = self.page_host(tab);
        let ready = ready && !host.is_empty();
        let Some(r) = &mut self.macros.run else {
            return;
        };
        if !host.is_empty() && !r.mac.sites.contains(&host) {
            let why = format!("la pagina e' uscita dai siti approvati ({host})");
            self.macro_fail(&why);
            return;
        }
        if now < r.next {
            return;
        }
        match r.phase.clone() {
            Phase::Confirm(_) | Phase::Human(_) => {}
            Phase::Open => {
                if ready && r.navs > r.navs_before {
                    let _ = self.engine.devtools(
                        tab,
                        "Emulation.setFocusEmulationEnabled",
                        r#"{"enabled":true}"#,
                        0,
                    );
                    self.macro_enter(0);
                } else if now > r.until {
                    self.macro_fail("la pagina di partenza non si e' caricata");
                }
            }
            Phase::Settle(nav) => {
                if ready && (!nav || r.navs > r.navs_before) {
                    let next = r.i + 1;
                    self.macro_enter(next);
                } else if now > r.until {
                    self.macro_fail(if nav {
                        "non e' arrivata la pagina che era arrivata registrando"
                    } else {
                        "la pagina non finisce di caricare"
                    });
                }
            }
            Phase::Look | Phase::Act | Phase::Check => {
                if now > r.until {
                    let why = r.why.clone();
                    let why = why.split('\t').collect::<Vec<_>>();
                    let text = reason(why.first().unwrap_or(&""), why.get(1).unwrap_or(&""));
                    self.macro_fail(&text);
                    return;
                }
                // una domanda alla volta; dopo 3 secondi senza risposta la si ripete
                let waiting = r
                    .asked
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(3));
                if ready && !waiting {
                    self.macro_ask();
                }
            }
        }
    }

    /// Comincia il passaggio `i`, o il giro successivo.
    fn macro_enter(&mut self, i: usize) {
        let now = Instant::now();
        let Some(r) = &mut self.macros.run else {
            return;
        };
        r.i = i;
        r.until = now + PATIENCE;
        r.next = now;
        r.asked = None;
        r.confirmed = None;
        r.why.clear();
        r.navs_before = r.navs;
        let tab = r.tab;
        let Some(s) = r.mac.steps.get(i).cloned() else {
            r.done += 1;
            if r.done >= r.times {
                let text = if r.times > 1 {
                    format!("Procedura finita: {} giri", r.times)
                } else {
                    "Procedura finita".into()
                };
                self.macro_end(true, text);
                return;
            }
            r.i = 0;
            r.phase = Phase::Open;
            r.until = now + PAGE;
            let start = r.mac.start.clone();
            let _ = self.engine.load_url(tab, &start);
            return;
        };
        let value = fill(&s.value, &r.vals).unwrap_or_default();
        match s.kind.as_str() {
            "tu" => r.phase = Phase::Human(value),
            "aspetta" => {
                r.next = now + Duration::from_millis(value.trim().parse().unwrap_or(0));
                r.until = r.next + PATIENCE;
                r.phase = Phase::Settle(false);
            }
            "vai" => {
                let host = host_of(&value);
                if !crate::webapps::is_web(&value) || !r.mac.sites.contains(&host) {
                    self.macro_fail("l'indirizzo non e' in un sito approvato");
                    return;
                }
                r.phase = Phase::Settle(true);
                r.until = now + PAGE;
                let _ = self.engine.load_url(tab, &value);
            }
            _ => r.phase = Phase::Look,
        }
    }

    fn macro_ask(&mut self) {
        self.macros.seq += 1;
        let seq = self.macros.seq;
        let Some(r) = &mut self.macros.run else {
            return;
        };
        let Some(s) = r.mac.steps.get(r.i) else {
            return;
        };
        let step = json!({
            "kind": s.kind, "target": s.target,
            "value": fill(&s.value, &r.vals).unwrap_or_default(),
        });
        r.seq = seq;
        r.asked = Some(Instant::now());
        let (tab, look, check) = (r.tab, r.phase == Phase::Look, r.phase == Phase::Check);
        let (hosts, sure) = (json!(r.mac.sites), r.confirmed.is_some());
        let js = format!(
            "(()=>{{const SEQ={seq},STEP={step},LOOK={look},CHECK={check},HOSTS={hosts},SURE={sure};{COMMON_JS}\n{RUN_JS}}})()"
        );
        let _ = self.engine.eval_isolated(tab, &js, TAG_STEP);
    }

    /// La pagina ha risposto: si agisce, si chiede conferma, si riprova o ci si ferma.
    pub(super) fn macro_reply(&mut self, tab: TabId, result: Result<String, String>) {
        let reply: Value = result
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| serde_json::from_str(v["result"]["value"].as_str()?).ok())
            .unwrap_or_default();
        let url = self.engine.url(tab).unwrap_or_default();
        let host = self.page_host(tab);
        let Some(r) = self.macros.run.as_mut().filter(|r| r.tab == tab) else {
            return;
        };
        if reply["seq"].as_u64() != Some(r.seq) || r.asked.is_none() {
            // pagina cambiata mentre rispondeva: si richiede tra poco
            if reply.is_null() && r.asked.take().is_some() {
                r.next = Instant::now() + RETRY;
            }
            return;
        }
        r.asked = None;
        // la pagina che ha risposto dev'essere quella approvata: puo' essere cambiata nel frattempo
        let from = reply["host"].as_str().unwrap_or("").to_ascii_lowercase();
        if !r.mac.sites.contains(&host) || !r.mac.sites.contains(&from) {
            r.next = Instant::now() + RETRY;
            return;
        }
        let name = short(reply["name"].as_str().unwrap_or(""), 60);
        let here = Asked {
            name: name.clone(),
            url: url.clone(),
            navs: r.navs,
        };
        if reply["ok"] != true {
            let why = reply["why"].as_str().unwrap_or("");
            r.why = format!("{why}\t{}", reply["now"].as_str().unwrap_or(""));
            match why {
                "segreto" | "pagamento" => {
                    let text = reason(why, "");
                    self.macro_fail(&text);
                }
                "captcha" => r.phase = Phase::Human("controllo anti-robot".into()),
                "" if r.phase == Phase::Check => {
                    self.macro_fail("il campo non ha accettato il testo");
                }
                _ => r.next = Instant::now() + RETRY,
            }
            return;
        }
        let Some(s) = r.mac.steps.get(r.i).cloned() else {
            return;
        };
        match r.phase {
            Phase::Look => {
                // decide la pagina di adesso; cio' che si sapeva registrando vale comunque
                let ask = reply["send"] == true || reply["kill"] == true || s.send || s.kill;
                r.phase = if ask {
                    let what = if s.kind == "invio" {
                        format!("Invio in \"{name}\"")
                    } else {
                        format!("\"{name}\"")
                    };
                    r.asked_about = Some(here);
                    Phase::Confirm(what)
                } else {
                    Phase::Act
                };
            }
            Phase::Act => {
                let sends = reply["send"] == true || reply["kill"] == true || s.send || s.kill;
                let same = r.confirmed.as_ref() == Some(&here);
                if sends && !same {
                    // il pulsante e' cambiato dopo la conferma: si richiede
                    r.phase = Phase::Look;
                    r.confirmed = None;
                    return;
                }
                self.macro_gesture(tab, &s, &reply);
            }
            Phase::Check => {
                r.phase = Phase::Settle(false);
                r.until = Instant::now() + PATIENCE;
            }
            _ => {}
        }
    }

    /// I gesti passano dal motore, come quelli veri.
    fn macro_gesture(&mut self, tab: TabId, s: &Step, reply: &Value) {
        let send = |app: &Self, method: &str, p: Value| {
            let _ = app.engine.devtools(tab, method, &p.to_string(), 0);
        };
        if reply["done"] != true {
            match s.kind.as_str() {
                "clic" | "spunta" => {
                    let (x, y) = (reply["x"].as_f64(), reply["y"].as_f64());
                    let (Some(x), Some(y)) = (x, y) else { return };
                    for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
                        let button = if kind == "mouseMoved" { "none" } else { "left" };
                        send(
                            self,
                            "Input.dispatchMouseEvent",
                            json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": 1}),
                        );
                    }
                }
                "invio" => {
                    for kind in ["keyDown", "keyUp"] {
                        send(
                            self,
                            "Input.dispatchKeyEvent",
                            json!({"type": kind, "key": "Enter", "code": "Enter",
                                "text": if kind == "keyDown" { "\r" } else { "" },
                                "windowsVirtualKeyCode": 13}),
                        );
                    }
                }
                _ => {}
            }
        }
        let now = Instant::now();
        let Some(r) = &mut self.macros.run else {
            return;
        };
        r.next = now + Duration::from_millis(120);
        if ["scrivi", "spunta"].contains(&s.kind.as_str()) && !s.nav {
            r.phase = Phase::Check;
            r.until = now + Duration::from_secs(3);
        } else {
            r.phase = Phase::Settle(s.nav);
            r.until = now + PAGE;
        }
    }

    // ---- pagina ------------------------------------------------------------------------------

    pub(super) fn macros_sheet(&mut self) -> Sheet {
        let on = self.feat.settings.macros;
        let mut first = Card::new("", "").with(Part::Toggle {
            cmd: "macro_enabled".into(),
            label: "Registratore di azioni".into(),
            hint: "Spento, le procedure salvate restano ma non partono".into(),
            on,
        });
        if !self.macros.error.is_empty() {
            first = first.with(Part::Lines(vec![(Tone::Bad, self.macros.error.clone())]));
        }
        if let Some((ok, text)) = &self.macros.outcome {
            let tone = if *ok { Tone::Good } else { Tone::Warn };
            first = first.with(Part::Lines(vec![(tone, text.clone())]));
        }
        let mut cards = vec![first];
        if on {
            let host = self
                .last_web_tab()
                .and_then(|t| self.model.tab(t))
                .map(|t| host_of(&t.url));
            let mut new = Card::new(
                "Nuova procedura",
                "Password, codici, pagamenti e controlli anti-robot non si registrano: in quei punti la procedura si ferma e tocca a te.",
            );
            new = match host {
                Some(h) => new.with(Part::Buttons(vec![
                    Button::cmd(&format!("Registra su {}", short(&h, 40)), "macro_record", "")
                        .primary()
                        .confirm(&format!(
                            "Approvi {h} per questa procedura? Funzionera' solo li' e sui siti che approverai mentre registri."
                        )),
                ])),
                None => new.with(Part::Note("Apri prima il sito in una scheda.".into())),
            };
            cards.push(new);
        }
        let shown = self.macros.list.iter().find(|m| m.id == self.macros.shown);
        if let Some(m) = shown {
            self.macro_cards(m, &mut cards);
        }
        let mut list = Card::new("Procedure", "");
        if self.macros.list.is_empty() {
            list = list.with(Part::Note("Nessuna procedura.".into()));
        }
        for m in self
            .macros
            .list
            .iter()
            .filter(|m| m.id != self.macros.shown)
        {
            list = list.row(Row {
                label: m.name.clone(),
                hint: format!("{} passaggi · {}", m.steps.len(), m.sites.join(", ")),
                open: Some(Action::cmd("macro_show", &m.id)),
                buttons: vec![Button::cmd("Apri", "macro_show", &m.id)],
                ..Default::default()
            });
        }
        cards.push(list);
        Sheet {
            intro: "Registra una sequenza ripetitiva su un sito e rifalla con un clic. Prima di ogni invio o eliminazione chiede conferma; se un elemento manca si ferma.".into(),
            cards,
        }
    }

    fn macro_cards(&self, m: &Macro, cards: &mut Vec<Card>) {
        let id = &m.id;
        let mut run = Card::new(&m.name, &format!("Siti approvati: {}", m.sites.join(", ")));
        for (n, d) in &m.vars {
            run = run.field(&format!("var:{id}:{n}"), n, "Valore per questa volta", d);
        }
        run = run
            .field(&format!("times:{id}"), "Quante volte", "Da 1 a 50", "1")
            .with(Part::Buttons(vec![
                Button::cmd("Avvia", "macro_run", id).primary().form(),
                Button::cmd("Elimina", "macro_delete", id).confirm("Eliminare questa procedura?"),
                Button::cmd("Chiudi", "macro_show", ""),
            ]))
            .field(&format!("macro_name:{id}"), "Nome", "", &m.name)
            .with(Part::Buttons(vec![
                Button::cmd("Rinomina", "macro_rename", "").form(),
            ]));
        cards.push(run);
        let mut steps = Card::new("Passaggi", &format!("Parte da {}", short(&m.start, 90)));
        for (i, s) in m.steps.iter().enumerate() {
            let n = i.to_string();
            let mut hint = match s.kind.as_str() {
                "scrivi" | "scegli" => format!("\"{}\"", short(&s.value, 60)),
                _ => String::new(),
            };
            if s.send || s.kill {
                hint += if hint.is_empty() { "" } else { " · " };
                hint += "chiede conferma";
            }
            steps = steps.row(Row {
                label: format!("{}. {}", i + 1, s.describe()),
                hint,
                badge: s.kill.then(|| (Tone::Bad, "elimina".to_string())),
                buttons: vec![
                    Button::cmd("Modifica", "macro_step", &n),
                    Button::cmd("Su", "macro_step_up", &n),
                    Button::cmd("Giu'", "macro_step_down", &n),
                    Button::cmd("Togli", "macro_step_del", &n),
                ],
                ..Default::default()
            });
            if self.macros.step == Some(i) {
                steps = steps.with(Part::Field(Field {
                    id: format!("step_value:{id}:{i}"),
                    label: "Valore".into(),
                    hint: "Testo, indirizzo o tempo. {{nome}} e' una variabile chiesta all'avvio"
                        .into(),
                    value: s.value.clone(),
                    ..Default::default()
                }));
                if s.kind == "clic" && !s.send && !s.kill {
                    steps = steps.with(Part::Check {
                        id: format!("step_ask:{id}:{i}"),
                        label: "Chiedi conferma prima di premere".into(),
                        on: false,
                    });
                }
                let mut b = vec![Button::cmd("Salva", "macro_step_save", &n).primary().form()];
                if s.kind == "scrivi" && names_in(&s.value).is_empty() {
                    b.push(Button::cmd("Rendi variabile", "macro_step_var", &n));
                }
                b.push(Button::cmd("Annulla", "macro_step_close", ""));
                steps = steps.with(Part::Buttons(b)).with(Part::Separator);
            }
        }
        steps = steps.with(Part::Buttons(vec![Button::cmd(
            "Aggiungi un'attesa",
            "macro_step_wait",
            "",
        )]));
        cards.push(steps);
    }
}

/// Variabili citate in un testo.
fn names_in(text: &str) -> Vec<String> {
    text.split("{{")
        .skip(1)
        .filter_map(|p| p.split_once("}}"))
        .map(|(n, _)| n.trim().to_string())
        .filter(|n| !n.is_empty() && n.chars().count() <= 40)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_are_filled_or_refused() {
        let v: HashMap<String, String> = [("nome".to_string(), "Ada {{x}}".to_string())].into();
        assert_eq!(fill("Ciao {{ nome }}!", &v).unwrap(), "Ciao Ada {{x}}!");
        assert!(fill("{{altro}}", &v).is_err());
        assert_eq!(fill("aperta {{ e basta", &v).unwrap(), "aperta {{ e basta");
        assert_eq!(names_in("{{a}} e {{ b }}{{}}"), ["a", "b"]);
    }

    #[test]
    fn steps_from_a_page_are_checked() {
        let ok = Step {
            kind: "clic".into(),
            target: Target {
                tag: "button".into(),
                css: vec![Sign {
                    c: "#a".into(),
                    s: true,
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(ok.accepted());
        // la pagina non puo' inserire navigazioni o attese
        for kind in ["vai", "aspetta", "altro", ""] {
            let s = Step {
                kind: kind.into(),
                ..ok.clone()
            };
            assert!(!s.accepted(), "{kind}");
        }
        let empty = Step {
            target: Target::default(),
            ..ok.clone()
        };
        assert!(!empty.accepted());
        let long = Step {
            value: "x".repeat(MAX_TEXT * 4 + 1),
            ..ok
        };
        assert!(!long.accepted());
    }

    #[test]
    fn no_rule_can_start_a_procedure() {
        // le azioni delle regole sono un elenco chiuso: nessuna parla di procedure
        let rules = include_str!("../../../rules/src/lib.rs").to_lowercase();
        assert!(!rules.contains("macro_run") && !rules.contains("procedur"));
        let auto = include_str!("automation.rs");
        assert!(!auto.contains("macro_") && !auto.contains("macros_command"));
    }
}
