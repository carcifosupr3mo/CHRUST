//! Regole automatiche: eventi del browser, applicazione delle azioni, registro ed editor.
//!
//! La decisione sta nel crate `rules`. Qui le azioni ammesse diventano le stesse operazioni
//! disponibili nei menu. In modalita' sicura nessuna regola viene valutata.

use super::BrowserApp;
use super::tools::when;
use crate::features::host_of;
use engine::TabId;
use resource_mgr::Clock;
use rules::{Act, Conditions, Event, Guard, Now, Rule, Verdict, When, clock, parse_clock};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use storage::now_ms;
use ui::Action;
use ui::model::Tool;
use ui::sheet::{Button, Card, Part, Row, Sheet, Tone};

const MAX_LOG: usize = 200;
const DAYS: [&str; 7] = ["lun", "mar", "mer", "gio", "ven", "sab", "dom"];

#[derive(Default)]
pub(crate) struct Automation {
    pub(crate) rules: Vec<Rule>,
    unknown: Vec<Value>,
    guard: Guard,
    /// (ora, regola, spiegazione, azione)
    pub(crate) log: Vec<(i64, String, String, String)>,
    /// Regola aperta nell'editor ("" = nuova).
    editing: Option<String>,
    /// Esito dell'ultima prova a vuoto.
    trial: Vec<Verdict>,
    last_minute: Option<u16>,
    /// RAM gia' segnalata come bassa: si riarma quando risale.
    ram_low: bool,
    /// Ultimo sito visto in ogni scheda.
    pub(super) hosts: HashMap<TabId, String>,
    /// Siti che le regole scuriscono o proteggono dall'ibernazione, fino alla chiusura.
    pub(super) dark: HashSet<String>,
    pub(super) awake: HashSet<String>,
    /// La regola in corso riguarda una scheda temporanea: il sito non si scrive da nessuna parte.
    private: bool,
}

/// Dove deve aprirsi un sito secondo le regole.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Route {
    pub identity: Option<String>,
    pub workspace: Option<String>,
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Primo nome libero in `dir`: un file spostato non ne sostituisce mai un altro.
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = name
        .rsplit_once('.')
        .map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    (1..10_000)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Sposta un file finito. Tra dischi diversi si copia e poi si elimina: la copia di Windows
/// conserva l'origine "da Internet" del file.
fn move_file(from: &Path, folder: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let to = free_name(folder, &file_name(from));
    if std::fs::rename(from, &to).is_err() {
        std::fs::copy(from, &to)?;
        std::fs::remove_file(from)?;
    }
    Ok(to)
}

/// (minuto del giorno, giorno della settimana 1 = lunedi') dell'ora locale.
pub(super) fn local_clock(ms: i64, tz_min: i32) -> (u16, u8) {
    let min = ms.div_euclid(60_000) + i64::from(tz_min);
    let day = min.div_euclid(1440);
    // il primo gennaio 1970 era giovedi'
    (
        (min.rem_euclid(1440)) as u16,
        ((day + 3).rem_euclid(7) + 1) as u8,
    )
}

impl BrowserApp {
    fn rules_path(&self) -> PathBuf {
        self.paths.root().join("rules.json")
    }

    pub(super) fn load_rules(&mut self) {
        let text = std::fs::read_to_string(self.rules_path()).unwrap_or_default();
        if !text.is_empty() && serde_json::from_str::<Vec<serde_json::Value>>(&text).is_err() {
            super::sync::lost_locally(self.paths.root(), &["rule:", "rules-order"]);
        }
        (self.auto.rules, self.auto.unknown) = rules::parse_list(&text);
        self.apply_routes();
    }

    /// Tutte le regole, comprese quelle che questa versione non capisce.
    pub(super) fn rule_values(&self) -> Vec<serde_json::Value> {
        serde_json::from_str(&rules::to_json(&self.auto.rules, &self.auto.unknown))
            .unwrap_or_default()
    }

    pub(super) fn set_rule_values(&mut self, list: Vec<serde_json::Value>) {
        let text = serde_json::Value::Array(list).to_string();
        (self.auto.rules, self.auto.unknown) = rules::parse_list(&text);
        self.auto.editing = None;
        self.save_rules();
    }

    pub(super) fn save_rules(&mut self) {
        let text = rules::to_json(&self.auto.rules, &self.auto.unknown);
        if let Err(e) = common::fsutil::write_atomic(&self.rules_path(), text.as_bytes()) {
            self.shell.notice = Some(format!("Regole non salvate: {e}"));
        }
        crate::health::keep(&self.paths, "rules.json");
        self.apply_routes();
        self.tool_changed(Tool::Rules);
    }

    fn rules_on(&self) -> bool {
        self.feat.settings.rules && !crate::startup::safe_mode() && !self.auto.rules.is_empty()
    }

    /// I siti con una destinazione propria vanno fermati prima che la pagina parta nel posto
    /// sbagliato: il motore conosce solo dominio e profilo atteso, decide poi `route_for`.
    pub(super) fn apply_routes(&mut self) {
        let mut routes = Vec::new();
        if self.rules_on() {
            for r in self.auto.rules.iter().filter(|r| r.enabled && !r.trial) {
                let When::Site { domains } = &r.when else {
                    continue;
                };
                let profile = r.then.iter().find_map(|a| match a {
                    Act::Identity { id } | Act::Workspace { id } => Some(id.clone()),
                    _ => None,
                });
                if let Some(p) = profile {
                    routes.extend(domains.iter().map(|d| (d.clone(), p.clone())));
                }
            }
        }
        // la scelta fatta per il sito vale piu' di una regola
        routes.splice(0..0, self.disposable_routes());
        self.engine.set_routes(routes);
    }

    fn now(&self) -> Now {
        let (minute, weekday) = local_clock(now_ms(), crate::library::tz_offset_minutes());
        Now {
            minute,
            weekday,
            workspace: self.model.active_ws.clone(),
        }
    }

    fn log_rule(&mut self, v: &Verdict, did: String) {
        let why = if self.auto.private {
            "in una scheda temporanea".to_string()
        } else {
            v.why.clone()
        };
        tracing::info!("regola «{}»: {why} -> {did}", v.name);
        self.auto.log.push((now_ms(), v.name.clone(), why, did));
        let extra = self.auto.log.len().saturating_sub(MAX_LOG);
        self.auto.log.drain(..extra);
        self.tool_changed(Tool::Rules);
    }

    /// Regole scattate per `event`, gia' filtrate dalla protezione dai cicli. Quelle in prova
    /// finiscono solo nel registro.
    fn fired(&mut self, event: &Event, subject: &str) -> Vec<Verdict> {
        if !self.rules_on() {
            return Vec::new();
        }
        let list = rules::evaluate(&self.auto.rules, event, &self.now());
        let mut out = Vec::new();
        for v in list.into_iter().filter(|v| v.fires) {
            if v.trial {
                let would: Vec<String> = v.then.iter().map(|a| self.describe_act(a)).collect();
                self.log_rule(&v, format!("in prova, avrebbe fatto: {}", would.join(", ")));
            } else if self
                .auto
                .guard
                .allow(&v.rule, subject, self.res.clock.now_ms())
            {
                out.push(v);
            } else if let Some(why) = self.auto.guard.stopped(&v.rule).map(str::to_string) {
                let last = self.auto.log.last().map(|l| l.3.clone());
                let text = format!("fermata: {why}");
                if last.as_ref() != Some(&text) {
                    self.log_rule(&v, text);
                }
            }
        }
        out
    }

    // ---- apertura di un sito ------------------------------------------------------------

    /// Identita' e workspace voluti dalle regole per `url`, se diversi da quelli della scheda.
    /// Le schede temporanee non vengono mai spostate altrove.
    pub(super) fn route_for(&mut self, tab: TabId, url: &str) -> Option<Route> {
        if !url.starts_with("http") {
            return None;
        }
        if self.keep_of(&host_of(url)).is_some() {
            return self.disposable_route(tab, url);
        }
        if !self.rules_on() {
            return None;
        }
        let t = self.model.tab(tab)?;
        if t.is_temporary() {
            return None;
        }
        let identity = t.identity.clone();
        let host = host_of(url);
        let verdicts = rules::evaluate(
            &self.auto.rules,
            &Event::Site { host: host.clone() },
            &self.now(),
        );
        let mut route = Route::default();
        let mut hits = Vec::new();
        for v in verdicts.into_iter().filter(|v| v.fires && !v.trial) {
            for a in &v.then {
                match a {
                    Act::Identity { id }
                        if *id != identity
                            && route.identity.is_none()
                            && self.model.identity(id).is_some() =>
                    {
                        route.identity = Some(id.clone());
                        hits.push((v.clone(), a.clone()));
                    }
                    Act::Workspace { id }
                        if *id != self.model.active_ws
                            && route.workspace.is_none()
                            && self.model.workspaces.iter().any(|w| w.id == *id) =>
                    {
                        route.workspace = Some(id.clone());
                        hits.push((v.clone(), a.clone()));
                    }
                    _ => {}
                }
            }
        }
        if route == Route::default() {
            return None;
        }
        for (v, a) in hits {
            if !self
                .auto
                .guard
                .allow(&v.rule, &host, self.res.clock.now_ms())
            {
                return None;
            }
            let did = self.describe_act(&a);
            self.log_rule(&v, did);
        }
        Some(route)
    }

    /// Una pagina gia' aperta va verso un sito con una destinazione propria (il motore l'ha
    /// fermata): si apre dove dicono le regole, altrimenti la navigazione prosegue.
    pub(super) fn reroute(&mut self, tab: TabId, url: &str) {
        let Some(route) = self.route_for(tab, url) else {
            self.engine.allow_navigation(tab, url);
            let _ = self.engine.load_url(tab, url);
            return;
        };
        // scheda appena nata (nessuna pagina caricata): cambia lei; altrimenti la pagina di
        // partenza resta dov'e' e il sito si apre in una scheda nuova
        let shown = self.engine.url(tab).unwrap_or_default();
        let fresh = shown.is_empty() || shown.starts_with("about:");
        self.open_routed(tab, url, &route, fresh);
    }

    fn open_routed(&mut self, tab: TabId, url: &str, route: &Route, reuse: bool) {
        if let Some(ws) = &route.workspace {
            if reuse {
                self.close_tab(tab);
            }
            self.switch_workspace(ws);
            let id = self.open_url(url, false);
            self.agent_child(tab, id);
            if let Some(t) = self.model.tab_mut(id) {
                t.identity = route.identity.clone().unwrap_or_default();
            }
            return;
        }
        let identity = route.identity.clone().unwrap_or_default();
        if reuse {
            self.reopen_as(tab, &identity, false);
            if let Some(t) = self.model.tab_mut(tab) {
                t.url = url.to_string();
            }
        } else {
            let id = self.open_url(url, false);
            self.agent_child(tab, id);
            if let Some(t) = self.model.tab_mut(id) {
                t.identity = identity;
            }
        }
    }

    /// Prima di creare la pagina di `tab`: se le regole la vogliono altrove, si cambia subito.
    /// Restituisce true se la scheda non va creata qui.
    pub(super) fn route_before_open(&mut self, tab: TabId) -> bool {
        let Some(url) = self.model.tab(tab).map(|t| t.url.clone()) else {
            return false;
        };
        let Some(route) = self.route_for(tab, &url) else {
            return false;
        };
        if route.workspace.is_some() {
            self.open_routed(tab, &url, &route, true);
            return true;
        }
        if let (Some(i), Some(t)) = (route.identity, self.model.tab_mut(tab)) {
            t.identity = i;
        }
        false
    }

    /// Il sito e' stato aperto (nel posto giusto): azioni sulla scheda.
    pub(super) fn site_opened(&mut self, tab: TabId, url: &str) {
        if !self.rules_on() || !url.starts_with("http") {
            return;
        }
        let host = host_of(url);
        let known = self.auto.hosts.insert(tab, host.clone());
        // pagine dello stesso sito nella stessa scheda: la regola ha gia' agito
        if known.as_deref() == Some(host.as_str()) {
            return;
        }
        self.auto.private = self.model.tab(tab).is_some_and(|t| t.is_temporary());
        for v in self.fired(&Event::Site { host: host.clone() }, &host) {
            for a in &v.then {
                if matches!(a, Act::Identity { .. } | Act::Workspace { .. }) {
                    continue;
                }
                let did = self.describe_act(a);
                self.act(a, Some(tab), &host);
                self.log_rule(&v, did);
            }
        }
        self.auto.private = false;
    }

    pub(super) fn workspace_entered(&mut self, id: &str) {
        let event = Event::Workspace { id: id.to_string() };
        for v in self.fired(&event, id) {
            for a in &v.then {
                let did = self.describe_act(a);
                self.act(a, None, id);
                self.log_rule(&v, did);
            }
        }
    }

    /// Con le metriche (ogni 5 s): orologio e RAM.
    pub(super) fn rules_tick(&mut self) {
        if !self.rules_on() || crate::is_secondary_window() {
            return;
        }
        let minute = self.now().minute;
        if self.auto.last_minute.replace(minute) != Some(minute) {
            for v in self.fired(&Event::Clock, "orologio") {
                for a in &v.then {
                    let did = self.describe_act(a);
                    self.act(a, None, "");
                    self.log_rule(&v, did);
                }
            }
        }
        if !self.res.got_snapshot {
            return;
        }
        let free_pct = self.res.latest.free_pct;
        let event = Event::LowRam { free_pct };
        let low = rules::evaluate(&self.auto.rules, &event, &self.now())
            .iter()
            .any(|v| v.fires);
        if low && !self.auto.ram_low {
            for v in self.fired(&event, "ram") {
                for a in &v.then {
                    let did = self.describe_act(a);
                    self.act(a, None, "");
                    self.log_rule(&v, did);
                }
            }
        }
        self.auto.ram_low = low;
    }

    /// Download riuscito: restituisce il nuovo percorso se una regola l'ha spostato.
    pub(super) fn download_rules(&mut self, path: &Path) -> Option<PathBuf> {
        let file = file_name(path);
        let mut moved = None;
        for v in self.fired(&Event::Download { file: file.clone() }, &file) {
            for a in &v.then {
                if let Act::MoveDownload { folder } = a {
                    if moved.is_some() {
                        continue;
                    }
                    if !self.folder_confirmed(folder) {
                        self.log_rule(&v, "non spostato: cartella mai scelta su questo PC".into());
                        continue;
                    }
                    let did = match move_file(path, Path::new(folder)) {
                        Ok(to) => {
                            let text = format!("spostato in {}", to.display());
                            moved = Some(to);
                            text
                        }
                        Err(e) => format!("non spostato: {e}"),
                    };
                    self.log_rule(&v, did);
                } else {
                    let did = self.describe_act(a);
                    self.act(a, None, &file);
                    self.log_rule(&v, did);
                }
            }
        }
        moved
    }

    /// La cartella e' stata scelta su questo PC (salvando una regola da qui)?
    fn folder_confirmed(&self, folder: &str) -> bool {
        let key = rules::folder_key(folder);
        self.feat.settings.rule_folders.contains(&key)
    }

    /// Cartelle delle regole che questo PC non ha mai confermato.
    pub(super) fn unconfirmed_folders(&self) -> Vec<String> {
        let all = self.auto.rules.iter().flat_map(|r| &r.then);
        all.filter_map(|a| match a {
            Act::MoveDownload { folder } if !self.folder_confirmed(folder) => Some(folder.clone()),
            _ => None,
        })
        .collect()
    }

    /// Le cartelle di tutte le regole presenti diventano confermate: la persona le ha appena
    /// salvate da qui, oppure erano gia' in uso prima che esistesse la conferma.
    pub(super) fn confirm_rule_folders(&mut self) {
        let new: Vec<String> = self
            .unconfirmed_folders()
            .iter()
            .map(|f| rules::folder_key(f))
            .collect();
        self.feat.settings.rule_folders.extend(new);
        self.feat.settings.rule_folders.sort();
        self.feat.settings.rule_folders.dedup();
        self.feat.save();
    }

    /// Esegue un'azione ammessa. Qui passano solo operazioni gia' disponibili nei menu.
    fn act(&mut self, a: &Act, tab: Option<TabId>, host: &str) {
        match a {
            Act::Mute => {
                let ids: Vec<TabId> = match tab {
                    Some(t) => vec![t],
                    None => self.model.tabs.iter().map(|t| t.id).collect(),
                };
                for id in ids {
                    if self.model.tab(id).is_some_and(|t| !t.muted) {
                        self.apply(Action::ToggleMute(id));
                    }
                }
            }
            Act::DarkSite => {
                if !host.is_empty() {
                    self.auto.dark.insert(host.to_string());
                }
                if let Some(t) = tab {
                    let _ = self.engine.set_dark(t, Some(true));
                }
            }
            Act::DarkTheme { on } => {
                let dark = ui::theme::palette(self.model.theme, self.shell.system_dark).dark;
                if dark != *on {
                    self.apply(Action::ToggleTheme);
                }
            }
            Act::Split => {
                if let Some(t) = tab
                    && self.model.split.is_none()
                    && t == self.model.active
                    && self.model.tabs.len() > 1
                {
                    self.apply(Action::ToggleSplit);
                }
            }
            Act::KeepAwake => {
                if !host.is_empty() && self.auto.awake.insert(host.to_string()) {
                    self.apply_resource_settings();
                }
            }
            Act::HibernateInactive => self.apply(Action::HibernateInactive),
            Act::Workspace { id } => {
                let id = id.clone();
                self.switch_workspace(&id);
            }
            // gestite prima che la pagina si apra o alla fine del download
            Act::Identity { .. } | Act::MoveDownload { .. } => {}
        }
    }

    fn describe_act(&self, a: &Act) -> String {
        let identity = |id: &str| {
            self.model
                .identity(id)
                .map_or("(eliminata)".to_string(), |i| i.name.clone())
        };
        let ws = |id: &str| {
            self.model
                .workspaces
                .iter()
                .find(|w| w.id == id)
                .map_or("(eliminato)".to_string(), |w| w.name.clone())
        };
        match a {
            Act::Identity { id } => format!("identita' {}", identity(id)),
            Act::Workspace { id } => format!("workspace {}", ws(id)),
            Act::Mute => "silenzia".into(),
            Act::DarkSite => "sito scuro".into(),
            Act::DarkTheme { on: true } => "tema scuro".into(),
            Act::DarkTheme { on: false } => "tema chiaro".into(),
            Act::Split => "vista divisa".into(),
            Act::KeepAwake => "non ibernare".into(),
            Act::HibernateInactive => "iberna le schede inattive".into(),
            Act::MoveDownload { folder } => format!("sposta in {folder}"),
        }
    }

    fn describe_when(&self, r: &Rule) -> String {
        let mut s = match &r.when {
            When::Site { domains } if domains.is_empty() => "Quando si apre un sito".into(),
            When::Site { domains } => format!("Quando si apre {}", domains.join(", ")),
            When::Clock { at, days } => format!("Alle {}{}", clock(*at), describe_days(days)),
            When::Workspace { id } if id.is_empty() => "Quando cambia il workspace".into(),
            When::Workspace { id } => {
                format!(
                    "Entrando in {}",
                    self.describe_act(&Act::Workspace { id: id.clone() })
                )
            }
            When::LowRam { below } => format!("Quando la RAM libera scende sotto il {below}%"),
            When::Download { extensions } if extensions.is_empty() => {
                "Quando finisce un download".into()
            }
            When::Download { extensions } => {
                format!("Quando finisce un download .{}", extensions.join(", ."))
            }
        };
        if let Some(w) = &r.only_if.workspace {
            s.push_str(&format!(
                ", se sei nel {}",
                self.describe_act(&Act::Workspace { id: w.clone() })
            ));
        }
        if let Some((a, b)) = r.only_if.between {
            s.push_str(&format!(", tra le {} e le {}", clock(a), clock(b)));
        }
        s.push_str(&describe_days(&r.only_if.days));
        s
    }

    // ---- comandi della pagina -----------------------------------------------------------

    pub(super) fn rules_command(&mut self, name: &str, arg: &str) {
        match name {
            "rule_enabled" => {
                self.feat.settings.rules = arg == "true";
                self.feat.save();
                self.apply_routes();
            }
            "rule_new" => self.auto.editing = Some(String::new()),
            "rule_edit" => self.auto.editing = Some(arg.to_string()),
            "rule_cancel" => self.auto.editing = None,
            "rule_toggle" | "rule_trial" => {
                if let Some(r) = self.auto.rules.iter_mut().find(|r| r.id == arg) {
                    if name == "rule_toggle" {
                        r.enabled = !r.enabled;
                    } else {
                        r.trial = !r.trial;
                    }
                    self.auto.guard.reset(arg);
                    self.save_rules();
                }
            }
            "rule_delete" => {
                self.auto.rules.retain(|r| r.id != arg);
                self.auto.guard.reset(arg);
                self.auto.editing = None;
                self.save_rules();
            }
            "rule_up" => {
                if let Some(i) = self.auto.rules.iter().position(|r| r.id == arg)
                    && i > 0
                {
                    self.auto.rules.swap(i, i - 1);
                    self.save_rules();
                }
            }
            "rule_save" => self.save_rule_form(arg),
            "rule_try" => {
                let v: Value = serde_json::from_str(arg).unwrap_or_default();
                let host = host_of(v["try_url"].as_str().unwrap_or("").trim());
                self.auto.trial = if host.is_empty() {
                    Vec::new()
                } else {
                    rules::evaluate(&self.auto.rules, &Event::Site { host }, &self.now())
                };
            }
            "rule_log_clear" => self.auto.log.clear(),
            _ => {}
        }
        self.tool_changed(Tool::Rules);
    }

    fn save_rule_form(&mut self, arg: &str) {
        let v: Value = serde_json::from_str(arg).unwrap_or_default();
        let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let on = |k: &str| v[k] == "true";
        let words = |k: &str| -> Vec<String> {
            text(k)
                .split([',', ' ', '\n', ';'])
                .map(|w| w.trim().trim_start_matches('.').to_lowercase())
                .filter(|w| !w.is_empty())
                .collect()
        };
        let days: Vec<u8> = (1..=7).filter(|d| on(&format!("day{d}"))).collect();
        let when = match text("event").as_str() {
            "clock" => match parse_clock(&text("at")) {
                Some(at) => When::Clock {
                    at,
                    days: days.clone(),
                },
                None => {
                    self.shell.notice = Some("Scrivi l'ora come 18:30".into());
                    return;
                }
            },
            "workspace" => When::Workspace { id: text("enter") },
            "ram" => When::LowRam {
                below: text("ram").parse().unwrap_or(0),
            },
            "download" => When::Download {
                extensions: words("ext"),
            },
            _ => When::Site {
                domains: words("domains")
                    .iter()
                    .map(|d| host_of(d).trim_start_matches("www.").to_string())
                    .collect(),
            },
        };
        let between = match (parse_clock(&text("from")), parse_clock(&text("to"))) {
            (Some(a), Some(b)) => Some((a, b)),
            _ if text("from").is_empty() && text("to").is_empty() => None,
            _ => {
                self.shell.notice = Some("Scrivi la fascia oraria come 8:00 e 18:00".into());
                return;
            }
        };
        let is_clock = matches!(when, When::Clock { .. });
        let only_if = Conditions {
            workspace: Some(text("if_ws")).filter(|w| !w.is_empty()),
            between,
            days: if is_clock { Vec::new() } else { days },
        };
        let mut then = Vec::new();
        if !text("do_identity").is_empty() {
            then.push(Act::Identity {
                id: text("do_identity"),
            });
        }
        if !text("do_ws").is_empty() {
            then.push(Act::Workspace { id: text("do_ws") });
        }
        for (k, a) in [
            ("do_mute", Act::Mute),
            ("do_dark_site", Act::DarkSite),
            ("do_split", Act::Split),
            ("do_awake", Act::KeepAwake),
            ("do_hibernate", Act::HibernateInactive),
        ] {
            if on(k) {
                then.push(a);
            }
        }
        match text("do_theme").as_str() {
            "dark" => then.push(Act::DarkTheme { on: true }),
            "light" => then.push(Act::DarkTheme { on: false }),
            _ => {}
        }
        if !text("do_folder").is_empty() {
            then.push(Act::MoveDownload {
                folder: text("do_folder"),
            });
        }
        // un'azione rimasta spuntata ma senza senso per l'evento scelto si ignora
        then.retain(|a| a.fits(&when));
        let id = v["arg"].as_str().unwrap_or("").to_string();
        let old = self.auto.rules.iter().position(|r| r.id == id);
        let rule = Rule {
            id: if old.is_some() { id } else { common::new_uid() },
            name: text("name").chars().take(60).collect(),
            enabled: old.is_none_or(|i| self.auto.rules[i].enabled),
            trial: on("trial"),
            when,
            only_if,
            then,
        };
        if let Some(p) = rule.problem() {
            self.shell.notice = Some(p);
            return;
        }
        self.auto.guard.reset(&rule.id);
        // salvata da qui: la sua cartella vale su questo PC
        if let Some(Act::MoveDownload { folder }) = rule
            .then
            .iter()
            .find(|a| matches!(a, Act::MoveDownload { .. }))
        {
            let key = rules::folder_key(folder);
            if !self.feat.settings.rule_folders.contains(&key) {
                self.feat.settings.rule_folders.push(key);
                self.feat.save();
            }
        }
        match old {
            Some(i) => self.auto.rules[i] = rule,
            None => self.auto.rules.push(rule),
        }
        self.auto.editing = None;
        self.save_rules();
    }

    // ---- pagina -------------------------------------------------------------------------

    pub(super) fn rules_sheet(&self) -> Sheet {
        let mut sheet = Sheet {
            intro: "Quando succede qualcosa, se valgono le condizioni, allora Chrust agisce. Le regole non possono eseguire programmi, inviare dati, leggere password o abbassare le protezioni.".into(),
            cards: Vec::new(),
        };
        if crate::startup::safe_mode() {
            sheet.cards.push(Card::new(
                "In pausa",
                "Chrust e' in modalita' sicura: nessuna regola viene applicata.",
            ));
        }
        if let Some(id) = &self.auto.editing {
            sheet.cards.push(self.rule_editor(id));
        }
        let mut list = Card::new("Le tue regole", "Valgono nell'ordine in cui sono elencate.");
        if self.auto.rules.is_empty() {
            list = list.with(Part::Note(
                "Nessuna regola. Per esempio: i siti di lavoro si aprono sempre con l'identita' Lavoro.".into(),
            ));
        }
        for r in &self.auto.rules {
            let acts: Vec<String> = r.then.iter().map(|a| self.describe_act(a)).collect();
            let (tone, state) = if let Some(why) = self.auto.guard.stopped(&r.id) {
                (Tone::Bad, format!("ferma: {why}"))
            } else if !r.enabled {
                (Tone::Dim, "spenta".into())
            } else if r.trial {
                (Tone::Warn, "in prova".into())
            } else {
                (Tone::Good, "attiva".into())
            };
            list = list.with(Part::Separator).row(
                Row::new(
                    &r.name,
                    format!("{} → {}", self.describe_when(r), acts.join(", ")),
                )
                .badge(tone, &state)
                .button(Button::cmd("Modifica", "rule_edit", r.id.clone()))
                .button(Button::cmd(
                    if r.enabled { "Spegni" } else { "Accendi" },
                    "rule_toggle",
                    r.id.clone(),
                )),
            );
        }
        list = list.buttons(vec![Button::cmd("Nuova regola", "rule_new", "").primary()]);
        sheet.cards.push(list);

        let mut trial = Card::new(
            "Prova senza agire",
            "Scrivi un indirizzo: vedi quali regole scatterebbero adesso, e perche' le altre no.",
        )
        .field("try_url", "", "https://github.com", "")
        .buttons(vec![Button::cmd("Prova", "rule_try", "").form()]);
        for v in &self.auto.trial {
            let acts: Vec<String> = v.then.iter().map(|a| self.describe_act(a)).collect();
            trial = trial.row(
                Row::new(
                    if v.fires {
                        format!("{} → {}", v.name, acts.join(", "))
                    } else {
                        v.name.clone()
                    },
                    v.why.clone(),
                )
                .badge(
                    if v.fires { Tone::Good } else { Tone::Dim },
                    if v.fires { "scatta" } else { "non scatta" },
                ),
            );
        }
        sheet.cards.push(trial);

        let mut log = Card::new("Registro", "Perche' ogni regola e' scattata.");
        if self.auto.log.is_empty() {
            log = log.with(Part::Note("Ancora niente.".into()));
        } else {
            log = log.buttons(vec![Button::cmd(
                "Svuota il registro",
                "rule_log_clear",
                "",
            )]);
        }
        for (at, name, why, did) in self.auto.log.iter().rev().take(60) {
            log = log.row(Row::new(
                format!("{}  {name} → {did}", when(*at)),
                format!("perche' {why}"),
            ));
        }
        sheet.cards.push(log);
        sheet.cards.push(Card::new("Opzioni", "").toggle(
            "rule_enabled",
            "Regole automatiche",
            "Spente, nessuna regola viene valutata",
            self.feat.settings.rules,
        ));
        sheet
    }

    fn rule_editor(&self, id: &str) -> Card {
        let r = self.auto.rules.iter().find(|r| r.id == id);
        let pick = |list: Vec<(String, String)>, first: &str| {
            let mut v = vec![(String::new(), first.to_string())];
            v.extend(list);
            v
        };
        let ws: Vec<(String, String)> = self
            .model
            .workspaces
            .iter()
            .map(|w| (w.id.clone(), w.name.clone()))
            .collect();
        let identities: Vec<(String, String)> = self
            .feat
            .settings
            .identities
            .iter()
            .map(|i| (i.id.clone(), i.name.clone()))
            .collect();
        let choice =
            |id: &str, label: &str, options: Vec<(String, String)>, value: String| Part::Choice {
                id: id.into(),
                label: label.into(),
                options,
                value,
            };
        let check = |id: &str, label: &str, on: bool| Part::Check {
            id: id.into(),
            label: label.into(),
            on,
        };
        let has = |a: &Act| r.is_some_and(|r| r.then.contains(a));
        let (mut domains, mut at, mut enter, mut ram, mut ext) = (
            String::new(),
            String::new(),
            String::new(),
            "15".to_string(),
            String::new(),
        );
        let mut days: Vec<u8> = r.map(|r| r.only_if.days.clone()).unwrap_or_default();
        let kind = match r.map(|r| &r.when) {
            Some(When::Clock { at: a, days: d }) => {
                at = clock(*a);
                days.clone_from(d);
                "clock"
            }
            Some(When::Workspace { id }) => {
                enter.clone_from(id);
                "workspace"
            }
            Some(When::LowRam { below }) => {
                ram = below.to_string();
                "ram"
            }
            Some(When::Download { extensions }) => {
                ext = extensions.join(", ");
                "download"
            }
            Some(When::Site { domains: d }) => {
                domains = d.join(", ");
                "site"
            }
            None => "site",
        };
        let events = [
            ("site", "Si apre un sito"),
            ("clock", "A una certa ora"),
            ("workspace", "Cambia il workspace"),
            ("ram", "La RAM libera e' poca"),
            ("download", "Finisce un download"),
        ]
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .to_vec();
        let cond = r.map(|r| r.only_if.clone()).unwrap_or_default();
        let span = cond
            .between
            .map_or((String::new(), String::new()), |(a, b)| {
                (clock(a), clock(b))
            });
        let mut identity = String::new();
        let mut to_ws = String::new();
        let mut folder = String::new();
        for a in r.map(|r| r.then.as_slice()).unwrap_or(&[]) {
            match a {
                Act::Identity { id } => identity.clone_from(id),
                Act::Workspace { id } => to_ws.clone_from(id),
                Act::MoveDownload { folder: f } => folder.clone_from(f),
                _ => {}
            }
        }
        let theme = if has(&Act::DarkTheme { on: true }) {
            "dark"
        } else if has(&Act::DarkTheme { on: false }) {
            "light"
        } else {
            ""
        };
        let mut card = Card::new(
            if r.is_some() {
                "Modifica la regola"
            } else {
                "Nuova regola"
            },
            "",
        )
        .field(
            "name",
            "Nome",
            "Siti di lavoro",
            r.map_or("", |r| r.name.as_str()),
        )
        .with(Part::Separator)
        .with(choice("event", "QUANDO", events, kind.into()))
        .only_if(
            "event",
            &["site"],
            Card::default().field("domains", "Siti", "github.com, azienda.it", &domains),
        )
        .only_if(
            "event",
            &["clock"],
            Card::default().field("at", "Ora", "18:30", &at),
        )
        .only_if(
            "event",
            &["workspace"],
            Card::default().with(choice(
                "enter",
                "Workspace in cui si entra",
                pick(ws.clone(), "Qualunque"),
                enter,
            )),
        )
        .only_if(
            "event",
            &["ram"],
            Card::default().field("ram", "RAM libera sotto il (%)", "15", &ram),
        )
        .only_if(
            "event",
            &["download"],
            Card::default().field("ext", "Tipi di file", "pdf, zip (vuoto = tutti)", &ext),
        )
        .with(Part::Separator)
        .with(choice(
            "if_ws",
            "SE sei nel workspace",
            pick(ws.clone(), "Qualunque"),
            cond.workspace.unwrap_or_default(),
        ))
        .field("from", "SE e' dopo le (facoltativo)", "8:00", &span.0)
        .field("to", "e prima delle", "18:00", &span.1)
        .with(Part::Note(
            "SE e' uno di questi giorni (nessuno = tutti):".into(),
        ));
        for (i, d) in DAYS.iter().enumerate() {
            let n = i as u8 + 1;
            card = card.with(check(&format!("day{n}"), d, days.contains(&n)));
        }
        card.with(Part::Separator)
            .with(Part::Text("ALLORA".into()))
            .only_if(
                "event",
                &["site"],
                Card::default()
                    .with(choice(
                        "do_identity",
                        "Aprilo con l'identita'",
                        pick(identities, "Non cambiare"),
                        identity,
                    ))
                    .with(check(
                        "do_dark_site",
                        "Scurisci il sito",
                        has(&Act::DarkSite),
                    ))
                    .with(check(
                        "do_split",
                        "Attiva la vista divisa",
                        has(&Act::Split),
                    ))
                    .with(check(
                        "do_awake",
                        "Non ibernare il sito",
                        has(&Act::KeepAwake),
                    )),
            )
            .only_if(
                "event",
                &["site", "clock"],
                Card::default().with(choice(
                    "do_ws",
                    "Passa al workspace",
                    pick(ws, "Non cambiare"),
                    to_ws,
                )),
            )
            .with(choice(
                "do_theme",
                "Tema del browser",
                [("", "Non cambiare"), ("dark", "Scuro"), ("light", "Chiaro")]
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .to_vec(),
                theme.into(),
            ))
            .with(check("do_mute", "Silenzia", has(&Act::Mute)))
            .with(check(
                "do_hibernate",
                "Iberna le schede inattive",
                has(&Act::HibernateInactive),
            ))
            .only_if(
                "event",
                &["download"],
                Card::default().field(
                    "do_folder",
                    "Sposta il download in",
                    "D:\\Documenti\\Fatture",
                    &folder,
                ),
            )
            .with(Part::Separator)
            .with(check(
                "trial",
                "Modalita' di prova: scrivi nel registro cosa faresti, senza farlo",
                r.is_some_and(|r| r.trial),
            ))
            .buttons({
                let mut b = vec![
                    Button::cmd("Salva", "rule_save", id).form().primary(),
                    Button::cmd("Annulla", "rule_cancel", ""),
                ];
                if r.is_some() {
                    b.push(Button::cmd("Sposta su", "rule_up", id));
                    b.push(
                        Button::cmd("Elimina", "rule_delete", id).confirm("Eliminare la regola?"),
                    );
                }
                b
            })
    }

    /// Selftest: aggiunge una regola come farebbe l'editor.
    pub(crate) fn debug_rule(&mut self, fields: Value) {
        let mut all = json!({"event": "site", "arg": ""});
        if let (Some(a), Some(b)) = (all.as_object_mut(), fields.as_object()) {
            a.extend(b.clone());
        }
        self.rules_command("rule_save", &all.to_string());
    }

    pub(crate) fn rules_command_test(&mut self, name: &str, fields: &Value) {
        self.rules_command(name, &fields.to_string());
    }
}

fn describe_days(days: &[u8]) -> String {
    if days.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = days
        .iter()
        .filter_map(|d| DAYS.get(usize::from(*d).wrapping_sub(1)).copied())
        .collect();
    format!(" ({})", names.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_clock_knows_the_weekday() {
        // 21 dicembre 2026, 22:15 in Italia (UTC+1): lunedi'
        let ms = 1_797_887_700_000;
        assert_eq!(local_clock(ms, 60), (22 * 60 + 15, 1));
        // un'ora e tre quarti dopo e' martedi'
        assert_eq!(local_clock(ms + 6_300_000, 60), (0, 2));
        assert_eq!(local_clock(0, 0), (0, 4));
    }

    #[test]
    fn moving_a_download_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("chrust-rule-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let to = dir.join("Fatture");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("a.pdf"), "vecchio").unwrap();
        std::fs::write(dir.join("a.pdf"), "nuovo").unwrap();
        let new = move_file(&dir.join("a.pdf"), &to).unwrap();
        assert_eq!(new, to.join("a (1).pdf"));
        assert_eq!(
            std::fs::read_to_string(to.join("a.pdf")).unwrap(),
            "vecchio"
        );
        assert!(!dir.join("a.pdf").exists());
        assert_eq!(free_name(&to, "senza"), to.join("senza"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
