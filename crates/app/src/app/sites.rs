//! Siti usa e getta e pannello del sito: quanto a lungo un sito puo' ricordarsi di te.
//!
//! Un sito a tempo vive in un'identita' solo sua (funzione delle identita'): alla scadenza se ne
//! elimina il profilo intero, quindi non resta nulla e gli altri siti non si toccano. "Fino alla
//! chiusura della scheda" usa un'identita' temporanea, che esiste solo in memoria.
//! I dati gia' lasciati nel profilo di tutti si puliscono uno per uno: cookie del dominio e
//! archiviazione dei suoi indirizzi.

use super::BrowserApp;
use super::automation::Route;
use super::tools::when;
use crate::features::host_of;
use crate::webapps::site;
use common::settings::{IdentityDef, WorkspaceDef};
use engine::TabId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use storage::now_ms;
use ui::Action;
use ui::model::Tool;
use ui::sheet::{Button, Card, Part, Row, Sheet, Tone};

pub(super) const TAG_COOKIES: u64 = 9_150;
pub(super) const TAG_USAGE: u64 = 9_151;
pub(super) const TAG_CLEAN: u64 = 9_152;
const DAY: i64 = 24 * 3_600_000;
const DAYS: [u32; 4] = [1, 7, 30, 90];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Keep {
    /// Dominio registrabile.
    pub(crate) site: String,
    /// 0 = fino alla chiusura della scheda.
    pub(crate) days: u32,
    /// Identita' in cui vive il sito a tempo.
    pub(crate) identity: String,
    /// Inizio del periodo in corso.
    pub(crate) since: i64,
    /// Quando e' stato avvisato della scadenza; 0 = non ancora.
    pub(crate) warned: i64,
}

impl Keep {
    pub(crate) fn until(&self) -> i64 {
        self.since + i64::from(self.days) * DAY
    }

    /// Da avvisare: l'ultimo giorno, o subito se il PC era spento.
    fn to_warn(&self, now: i64) -> bool {
        self.days > 0
            && self.warned == 0
            && now >= self.until() - DAY.min(self.until() - self.since)
    }

    /// Da eliminare: scaduto e avvisato da almeno un giorno (o dal giorno prima).
    fn to_wipe(&self, now: i64) -> bool {
        self.days > 0 && self.warned > 0 && now >= self.until().max(self.warned + DAY)
    }
}

/// Pulizia dei dati di un sito dentro un profilo condiviso.
struct Clean {
    profile: String,
    site: String,
    origins: BTreeSet<String>,
    tab: Option<TabId>,
    asked: bool,
    at: Instant,
    tries: u8,
}

/// Cio' che il sito aperto ha lasciato, per il pannello.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Traces {
    pub(crate) host: String,
    /// Origine a cui si riferiscono i permessi mostrati.
    origin: String,
    tab: TabId,
    pub(crate) cookies: Option<usize>,
    pub(crate) bytes: Option<u64>,
    /// (tipo, consentito)
    pub(crate) permissions: Vec<(i32, bool)>,
}

#[derive(Default)]
pub(crate) struct Sites {
    pub(crate) list: Vec<Keep>,
    cleaning: Vec<Clean>,
    pub(crate) traces: Traces,
    /// Schede usa e getta in cui e' stato fatto un accesso.
    logged: HashSet<TabId>,
    /// Schede di cui si e' gia' chiesto se chiuderle.
    asked: HashSet<TabId>,
    checked: Option<Instant>,
}

/// Nome italiano dei permessi di WebView2.
fn permission_name(kind: i32) -> &'static str {
    match kind {
        1 => "Microfono",
        2 => "Fotocamera",
        3 => "Posizione",
        4 => "Notifiche",
        5 => "Altri sensori",
        6 => "Lettura degli appunti",
        7 => "Download multipli",
        8 => "Lettura e scrittura di file",
        9 => "Riproduzione automatica",
        10 => "Caratteri installati",
        11 => "Tasti MIDI",
        12 => "Gestione delle finestre",
        _ => "Altro permesso",
    }
}

fn period(days: u32) -> String {
    match days {
        0 => "fino alla chiusura della scheda".into(),
        1 => "per 1 giorno".into(),
        n => format!("per {n} giorni"),
    }
}

/// Il cookie e' del sito: `.example.com`, `www.example.com`.
fn of_site(domain: &str, place: &str) -> bool {
    let d = domain.trim_start_matches('.');
    d == place || d.strip_suffix(place).is_some_and(|h| h.ends_with('.'))
}

impl BrowserApp {
    fn sites_file(&self) -> PathBuf {
        self.paths.root().join("sites.json")
    }

    pub(super) fn load_sites(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.sites_file()) else {
            return;
        };
        match serde_json::from_str::<Vec<Keep>>(&text) {
            Ok(l) => {
                self.sites.list = l;
                self.sites
                    .list
                    .retain(|k| !k.site.is_empty() && k.days <= 3650);
            }
            Err(e) => {
                tracing::warn!("elenco dei siti usa e getta illeggibile: {e}");
                let _ = std::fs::copy(
                    self.sites_file(),
                    self.sites_file().with_extension("json.rovinato"),
                );
                self.shell.notice = Some(
                    "L'elenco dei siti usa e getta non si legge: per ora ricordano come gli altri"
                        .into(),
                );
            }
        }
        self.apply_routes();
    }

    fn save_sites(&mut self) {
        let done = serde_json::to_vec_pretty(&self.sites.list)
            .map_err(|e| e.to_string())
            .and_then(|b| {
                common::fsutil::write_atomic(&self.sites_file(), &b).map_err(|e| e.to_string())
            });
        if let Err(e) = done {
            self.shell.notice = Some(format!("Scelta non salvata: {e}"));
        }
        crate::health::keep(&self.paths, "sites.json");
        self.apply_routes();
        self.tool_changed(Tool::Sites);
    }

    pub(super) fn keep_of(&self, host: &str) -> Option<&Keep> {
        if !self.feat.settings.disposable_sites {
            return None;
        }
        let place = site(host);
        self.sites.list.iter().find(|k| k.site == place)
    }

    /// Siti da fermare prima che partano nel profilo sbagliato: (dominio, profilo atteso).
    pub(super) fn disposable_routes(&self) -> Vec<(String, String)> {
        if !self.feat.settings.disposable_sites {
            return Vec::new();
        }
        self.sites
            .list
            .iter()
            .map(|k| {
                let want = if k.days == 0 {
                    engine::ANY_TEMPORARY.to_string()
                } else {
                    k.identity.clone()
                };
                (k.site.clone(), want)
            })
            .collect()
    }

    /// Dove va aperto un sito usa e getta, se la scheda non e' gia' al posto giusto.
    pub(super) fn disposable_route(&mut self, tab: TabId, url: &str) -> Option<Route> {
        let k = self.keep_of(&host_of(url))?.clone();
        let t = self.model.tab(tab)?;
        // una scheda temporanea non lascia comunque nulla
        if t.is_temporary() || (k.days > 0 && t.identity == k.identity) {
            return None;
        }
        let identity = if k.days == 0 {
            self.new_temp_identity()
        } else {
            self.model.identity(&k.identity)?;
            k.identity
        };
        Some(Route {
            identity: Some(identity),
            workspace: None,
        })
    }

    // ---- comandi -----------------------------------------------------------------------------

    pub(super) fn sites_command(&mut self, name: &str, arg: &str) {
        match name {
            "site_enabled" => {
                self.feat.settings.disposable_sites = arg == "true";
                self.feat.save();
                self.apply_routes();
                self.refresh_settings_view();
            }
            // sito e giorni ("always" = ricorda sempre)
            "site_keep" => {
                if let Some((place, how)) = arg.split_once('\t') {
                    self.site_keep(place, how.parse().ok());
                }
            }
            "site_more" => {
                if let Some(k) = self.sites.list.iter_mut().find(|k| k.site == arg) {
                    (k.since, k.warned) = (now_ms(), 0);
                    self.save_sites();
                }
            }
            "site_wipe" => self.site_wipe(arg),
            "site_clear" => {
                let tab = self.last_web_tab();
                if let Some((tab, host)) = tab
                    .and_then(|t| self.model.tab(t))
                    .map(|t| (t.id, host_of(&t.url)))
                {
                    let profile = self.model.tab(tab).map(|t| self.profile_of(t));
                    self.clean_site(&site(&host), profile.unwrap_or_default());
                    self.shell.notice = Some(format!("Elimino i dati di {}", site(&host)));
                }
            }
            // revoca di un permesso del sito aperto
            "site_permission" => {
                let tr = self.sites.traces.clone();
                if let (Ok(kind), true) = (arg.parse::<i32>(), self.engine.has_tab(tr.tab)) {
                    if let Err(e) = self.engine.set_permission(tr.tab, &tr.origin, kind, None) {
                        self.shell.notice = Some(format!("Permesso non revocato: {e}"));
                    }
                    self.sites.traces.permissions.retain(|(k, _)| *k != kind);
                }
            }
            "site_close" => {
                if let Ok(tab) = arg.parse::<TabId>() {
                    self.sites.asked.insert(tab);
                    self.apply(Action::CloseTab(tab));
                }
            }
            _ => {}
        }
        self.tool_changed(Tool::Sites);
    }

    /// `days`: `None` = ricorda sempre.
    fn site_keep(&mut self, place: &str, days: Option<u32>) {
        if place.is_empty() || !self.feat.settings.disposable_sites {
            return;
        }
        let old = self.sites.list.iter().find(|k| k.site == place).cloned();
        self.sites.list.retain(|k| k.site != place);
        // l'identita' di prima finisce con la scelta di prima
        if let Some(o) = old.filter(|o| !o.identity.is_empty()) {
            self.wipe_identity(&o.identity, None);
        }
        let Some(days) = days else {
            self.save_sites();
            return;
        };
        let mut k = Keep {
            site: place.to_string(),
            days,
            since: now_ms(),
            ..Default::default()
        };
        if days > 0 {
            k.identity = self.site_identity(place, days);
        }
        self.sites.list.push(k);
        self.sites.list.sort_by(|a, b| a.site.cmp(&b.site));
        self.save_sites();
        // cio' che il sito aveva gia' lasciato nei profili di tutti
        let here: Vec<(TabId, String)> = self
            .model
            .tabs
            .iter()
            .filter(|t| !t.is_native() && !t.is_temporary() && site(&host_of(&t.url)) == place)
            .map(|t| (t.id, self.profile_of(t)))
            .collect();
        // ovunque possa aver lasciato qualcosa, non solo dove e' aperto adesso
        let own = |id: &String| !id.starts_with(IdentityDef::SITE) && !IdentityDef::is_temp_id(id);
        let mut profiles: BTreeSet<String> = self
            .model
            .workspaces
            .iter()
            .map(|w| w.id.clone())
            .chain(self.model.identities.iter().map(|i| i.id.clone()))
            .filter(own)
            .filter(|id| self.identity_data(id).exists())
            .collect();
        profiles.extend(here.iter().map(|(_, p)| p.clone()));
        // le sue schede aperte ripartono al posto giusto, senza dati
        for (tab, _) in here {
            self.engine.close_tab(tab);
        }
        for p in profiles {
            self.clean_site(place, p);
        }
    }

    fn site_identity(&mut self, place: &str, days: u32) -> String {
        let n = self.feat.settings.identities.len();
        let color = WorkspaceDef::COLORS[(n + 1) % WorkspaceDef::COLORS.len()];
        let mut i = IdentityDef::new(&format!("{place} ({days} g)"), color);
        i.id = i.id.replacen("id-", IdentityDef::SITE, 1);
        let id = i.id.clone();
        self.feat.settings.identities.push(i);
        self.feat.save();
        self.sync_identities();
        self.refresh_settings_view();
        id
    }

    /// Elimina adesso tutto cio' che un sito a tempo ha lasciato, e ricomincia il periodo.
    fn site_wipe(&mut self, place: &str) {
        let Some(k) = self.sites.list.iter().find(|k| k.site == place).cloned() else {
            return;
        };
        if k.days == 0 {
            return;
        }
        self.wipe_identity(&k.identity, None);
        let new = self.site_identity(place, k.days);
        if let Some(x) = self.sites.list.iter_mut().find(|x| x.site == place) {
            x.identity = new;
            (x.since, x.warned) = (now_ms(), 0);
        }
        self.shell.close_info_bar(&format!("site_{place}"));
        self.save_sites();
        self.shell.notice = Some(format!("{place}: cookie, accessi e dati eliminati"));
    }

    // ---- scadenze ----------------------------------------------------------------------------

    /// Una volta al minuto: avvisi e scadenze.
    pub(super) fn sites_tick(&mut self, frame: &eframe::Frame) {
        self.clean_step(frame);
        let due = self
            .sites
            .checked
            .is_none_or(|t| t.elapsed() > Duration::from_secs(60));
        if !due || crate::is_secondary_window() || !self.feat.settings.disposable_sites {
            return;
        }
        self.sites.checked = Some(Instant::now());
        self.sites_expire(now_ms());
    }

    pub(crate) fn sites_expire(&mut self, now: i64) {
        let list = self.sites.list.clone();
        for k in list {
            // identita' eliminata a mano dalle impostazioni: se ne prepara un'altra
            if k.days > 0 && self.model.identity(&k.identity).is_none() {
                let new = self.site_identity(&k.site, k.days);
                if let Some(x) = self.sites.list.iter_mut().find(|x| x.site == k.site) {
                    x.identity = new;
                    (x.since, x.warned) = (now, 0);
                }
                self.save_sites();
                continue;
            }
            if k.to_wipe(now) {
                self.site_wipe(&k.site);
            } else if k.to_warn(now) {
                // mai usato in questo periodo: non c'e' nessun accesso da perdere
                let used = self.identity_data(&k.identity).exists();
                if let Some(x) = self.sites.list.iter_mut().find(|x| x.site == k.site) {
                    if used {
                        x.warned = now;
                    } else {
                        (x.since, x.warned) = (now, 0);
                    }
                }
                self.save_sites();
                if used {
                    self.shell.info_bar(ui::shell::InfoBar::new(
                        &format!("site_{}", k.site),
                        &format!(
                            "{} scade: entro un giorno elimino cookie e accessi, dovrai rientrare.",
                            k.site
                        ),
                        &[
                            (
                                &format!("Tieni {}", period(k.days).replace("per ", "altri ")),
                                Action::cmd("site_more", &k.site),
                            ),
                            ("Elimina ora", Action::cmd("site_wipe", &k.site)),
                        ],
                    ));
                }
            }
        }
    }

    // ---- accessi nelle schede usa e getta ----------------------------------------------------

    pub(super) fn site_login(&mut self, tab: TabId) {
        self.sites.logged.insert(tab);
    }

    /// Chiudere questa scheda farebbe uscire da un sito usa e getta: una volta si chiede.
    pub(super) fn site_hold(&mut self, tab: TabId) -> bool {
        let Some((host, identity)) = self
            .model
            .tab(tab)
            .filter(|t| t.is_temporary())
            .map(|t| (host_of(&t.url), t.identity.clone()))
        else {
            return false;
        };
        let last = self
            .model
            .all_tabs()
            .filter(|t| t.identity == identity)
            .count()
            == 1;
        let throwaway = self.keep_of(&host).is_some_and(|k| k.days == 0);
        if !last || !throwaway || !self.sites.logged.contains(&tab) || !self.sites.asked.insert(tab)
        {
            self.sites.logged.remove(&tab);
            return false;
        }
        self.shell.info_bar(ui::shell::InfoBar::new(
            "site_hold",
            &format!(
                "Chiudendo esci da {}: cookie e dati vengono eliminati.",
                site(&host)
            ),
            &[("Chiudi", Action::cmd("site_close", tab.to_string()))],
        ));
        true
    }

    // ---- pulizia nel profilo di tutti --------------------------------------------------------

    fn clean_site(&mut self, place: &str, profile: String) {
        let (p, place) = (place.to_string(), place.to_string());
        self.query(
            move |db| db.history_origins(&p),
            move |app, origins| {
                let mut origins: BTreeSet<String> = origins.into_iter().collect();
                for scheme in ["https", "http"] {
                    origins.insert(format!("{scheme}://{place}"));
                    origins.insert(format!("{scheme}://www.{place}"));
                }
                app.sites.cleaning.push(Clean {
                    profile,
                    site: place,
                    origins,
                    tab: None,
                    asked: false,
                    at: Instant::now() + Duration::from_millis(300),
                    tries: 0,
                });
                app.ctx.request_repaint();
            },
        );
    }

    /// Un passo alla volta, da una pagina vuota di appoggio nello stesso profilo.
    fn clean_step(&mut self, frame: &eframe::Frame) {
        if self.sites.cleaning.is_empty() || self.engine.busy() {
            return;
        }
        self.ctx.request_repaint_after(Duration::from_millis(100));
        let now = Instant::now();
        let Some(i) = self.sites.cleaning.iter().position(|c| c.at <= now) else {
            return;
        };
        let (tab, asked) = (self.sites.cleaning[i].tab, self.sites.cleaning[i].asked);
        match (tab, asked) {
            (None, _) => {
                self.helpers += 1;
                let id = TabId::MAX - self.helpers;
                let profile = self.sites.cleaning[i].profile.clone();
                let c = &mut self.sites.cleaning[i];
                match self.engine.helper_tab(frame, id, &profile) {
                    Ok(()) => {
                        c.tab = Some(id);
                        c.at = now + Duration::from_millis(100);
                    }
                    Err(e) => {
                        c.tries += 1;
                        c.at = now + Duration::from_secs(1);
                        if c.tries > 3 {
                            let place = c.site.clone();
                            self.sites.cleaning.remove(i);
                            tracing::warn!("pulizia di {place} non riuscita: {e}");
                            self.shell.notice = Some(format!(
                                "I dati di {place} non sono stati eliminati: riprova"
                            ));
                        }
                    }
                }
            }
            (Some(tab), false) => {
                let c = &mut self.sites.cleaning[i];
                c.asked = true;
                // se la risposta non arriva la pagina di appoggio si chiude comunque
                c.at = now + Duration::from_secs(8);
                let _ = self
                    .engine
                    .devtools(tab, "Network.getAllCookies", "{}", TAG_CLEAN);
            }
            (Some(tab), true) => {
                self.engine.close_tab(tab);
                self.sites.cleaning.remove(i);
                self.tool_changed(Tool::Sites);
            }
        }
    }

    /// Risposte del motore: cookie presenti e spazio usato.
    pub(super) fn sites_reply(&mut self, tab: TabId, tag: u64, result: &Result<String, String>) {
        let v: Value = result
            .as_ref()
            .ok()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default();
        match tag {
            TAG_CLEAN => {
                let Some(c) = self.sites.cleaning.iter_mut().find(|c| c.tab == Some(tab)) else {
                    return;
                };
                c.at = Instant::now() + Duration::from_millis(600);
                let (place, origins) = (c.site.clone(), c.origins.clone());
                let mut n = 0;
                for k in v["cookies"].as_array().into_iter().flatten() {
                    let domain = k["domain"].as_str().unwrap_or("");
                    if !of_site(domain, &place) {
                        continue;
                    }
                    n += 1;
                    let mut p = json!({"name": k["name"], "domain": domain, "path": k["path"]});
                    if !k["partitionKey"].is_null() {
                        p["partitionKey"] = k["partitionKey"].clone();
                    }
                    let _ = self
                        .engine
                        .devtools(tab, "Network.deleteCookies", &p.to_string(), 0);
                }
                let known = origins.len();
                for o in origins {
                    let p = json!({"origin": o, "storageTypes": "all"});
                    let _ =
                        self.engine
                            .devtools(tab, "Storage.clearDataForOrigin", &p.to_string(), 0);
                }
                tracing::info!("pulizia di un sito: {n} cookie, {known} indirizzi");
            }
            TAG_COOKIES if self.sites.traces.tab == tab => {
                self.sites.traces.cookies = v["cookies"].as_array().map(Vec::len);
                self.tool_changed(Tool::Sites);
            }
            TAG_USAGE if self.sites.traces.tab == tab => {
                self.sites.traces.bytes = v["usage"].as_f64().map(|b| b as u64);
                self.tool_changed(Tool::Sites);
            }
            _ => {}
        }
    }

    pub(super) fn site_permissions(&mut self, tab: TabId, origin: &str, list: Vec<(i32, bool)>) {
        if self.sites.traces.tab == tab && host_of(origin) == self.sites.traces.host {
            self.sites.traces.permissions = list;
            self.tool_changed(Tool::Sites);
        }
    }

    // ---- pannello ----------------------------------------------------------------------------

    /// Dati del sito aperto per ultimo, chiesti al motore.
    pub(super) fn sites_opened(&mut self) {
        let Some((tab, url)) = self
            .last_web_tab()
            .and_then(|t| self.model.tab(t))
            .map(|t| (t.id, t.url.clone()))
        else {
            self.sites.traces = Traces::default();
            return;
        };
        let origin = url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
        self.sites.traces = Traces {
            host: host_of(&url),
            origin: origin.clone(),
            tab,
            ..Default::default()
        };
        if !self.engine.has_tab(tab) {
            return;
        }
        let urls = json!({ "urls": [url] }).to_string();
        let _ = self
            .engine
            .devtools(tab, "Network.getCookies", &urls, TAG_COOKIES);
        let ask = json!({ "origin": origin }).to_string();
        let _ = self
            .engine
            .devtools(tab, "Storage.getUsageAndQuota", &ask, TAG_USAGE);
        let _ = self.engine.ask_permissions(tab, &origin);
    }

    pub(super) fn sites_sheet(&mut self) -> Sheet {
        let on = self.feat.settings.disposable_sites;
        let mut cards = vec![Card::new("", "").with(Part::Toggle {
            cmd: "site_enabled".into(),
            label: "Siti usa e getta".into(),
            hint: "Spento, tutti i siti ricordano sempre; le scelte restano in elenco".into(),
            on,
        })];
        let tr = self.sites.traces.clone();
        if tr.host.is_empty() {
            cards.push(Card::new(
                "Sito aperto",
                "Apri un sito in una scheda, poi torna qui.",
            ));
        } else {
            cards.push(self.site_card(&tr, on));
        }
        let mut list = Card::new("Siti con una durata", "");
        if self.sites.list.is_empty() {
            list = list.with(Part::Note("Nessuno: tutti ricordano sempre.".into()));
        }
        for k in &self.sites.list {
            let hint = if k.days == 0 {
                "Ricorda fino alla chiusura della scheda".to_string()
            } else {
                format!("Ricorda {} · scade il {}", period(k.days), when(k.until()))
            };
            let mut buttons = Vec::new();
            if k.days > 0 {
                buttons.push(
                    Button::cmd("Elimina ora", "site_wipe", &k.site).confirm(&format!(
                        "Eliminare cookie, accessi e dati di {}? Dovrai accedere di nuovo.",
                        k.site
                    )),
                );
                buttons.push(Button::cmd("Ricomincia il periodo", "site_more", &k.site));
            }
            buttons.push(
                Button::cmd("Ricorda sempre", "site_keep", format!("{}\talways", k.site)).confirm(
                    "Il sito tornera' tra gli altri del workspace. Cio' che ha lasciato finora viene eliminato: dovrai accedere di nuovo.",
                ),
            );
            list = list.row(Row {
                label: k.site.clone(),
                hint,
                buttons,
                ..Default::default()
            });
        }
        cards.push(list);
        Sheet {
            intro: "Decidi quanto a lungo un sito puo' ricordarsi di te. Alla scadenza spariscono i suoi cookie, i suoi dati e quelli dei tracker che conteneva; gli altri siti non si toccano.".into(),
            cards,
        }
    }

    fn site_card(&self, tr: &Traces, on: bool) -> Card {
        let place = site(&tr.host);
        let blocked = self.model.tab(tr.tab).map_or(0, |t| t.blocked);
        let unknown = || "la pagina e' ibernata, aprila per saperlo".to_string();
        let mut card = Card::new(&tr.host, "Il sito aperto per ultimo")
            .row(Row {
                label: "Tracker e annunci bloccati".into(),
                hint: format!("{blocked} in questa pagina"),
                ..Default::default()
            })
            .row(Row {
                label: "Cookie".into(),
                hint: tr
                    .cookies
                    .map_or_else(unknown, |n| format!("{n} per questa pagina")),
                ..Default::default()
            })
            .row(Row {
                label: "Dati salvati".into(),
                hint: tr
                    .bytes
                    .map_or_else(unknown, |b| super::archive::mb(b as i64)),
                buttons: vec![
                    Button::cmd("Elimina cookie e dati", "site_clear", "").confirm(&format!(
                        "Eliminare cookie e dati di {place} in questo workspace? Se hai fatto l'accesso dovrai rifarlo. Gli altri siti non si toccano."
                    )),
                ],
                ..Default::default()
            });
        for (kind, allowed) in &tr.permissions {
            card = card.row(Row {
                label: permission_name(*kind).into(),
                hint: if *allowed { "consentito" } else { "negato" }.into(),
                badge: allowed.then(|| (Tone::Warn, "permesso".to_string())),
                buttons: vec![Button::cmd("Revoca", "site_permission", kind.to_string())],
                ..Default::default()
            });
        }
        if tr.permissions.is_empty() {
            card = card.with(Part::Note("Nessun permesso concesso o negato.".into()));
        }
        if !on {
            return card;
        }
        let now = self.keep_of(&tr.host).map(|k| k.days);
        card = card.with(Part::Separator).with(Part::Text(match now {
            None => format!("{place} ricorda sempre."),
            Some(d) => format!("{place} ricorda {}.", period(d)),
        }));
        let question = format!(
            "Cio' che {place} ha gia' lasciato in questo workspace viene eliminato: se hai fatto l'accesso dovrai rifarlo. Continuare?"
        );
        let mut buttons = Vec::new();
        if now != Some(0) {
            buttons.push(
                Button::cmd(
                    "Fino alla chiusura della scheda",
                    "site_keep",
                    format!("{place}\t0"),
                )
                .confirm(&question),
            );
        }
        for d in DAYS.iter().filter(|d| now != Some(**d)) {
            let label = if *d == 1 {
                "1 giorno".to_string()
            } else {
                format!("{d} giorni")
            };
            buttons
                .push(Button::cmd(&label, "site_keep", format!("{place}\t{d}")).confirm(&question));
        }
        card.with(Part::Buttons(buttons))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_is_never_deleted_without_a_day_of_notice() {
        let k = Keep {
            site: "a.example".into(),
            days: 7,
            since: 0,
            ..Default::default()
        };
        assert!(!k.to_warn(5 * DAY) && !k.to_wipe(5 * DAY));
        // ultimo giorno: si avvisa
        assert!(k.to_warn(6 * DAY) && !k.to_wipe(6 * DAY));
        // PC spento per un mese: prima l'avviso, poi un giorno di tempo
        assert!(k.to_warn(40 * DAY) && !k.to_wipe(40 * DAY));
        let told = Keep {
            warned: 40 * DAY,
            ..k.clone()
        };
        assert!(!told.to_warn(40 * DAY) && !told.to_wipe(40 * DAY + DAY - 1));
        assert!(told.to_wipe(41 * DAY));
        // avvisato in tempo: scade quando deve
        let told = Keep {
            warned: 6 * DAY,
            ..k.clone()
        };
        assert!(!told.to_wipe(7 * DAY - 1) && told.to_wipe(7 * DAY));
        // un solo giorno: si avvisa subito, si elimina dopo un giorno
        let one = Keep { days: 1, ..k };
        assert!(one.to_warn(0) && !one.to_wipe(DAY));
        // fino alla chiusura: nessuna scadenza a tempo
        assert!(!Keep::default().to_warn(DAY) && !Keep::default().to_wipe(DAY));
    }

    #[test]
    fn cookies_of_other_sites_are_left_alone() {
        assert!(of_site(".example.com", "example.com"));
        assert!(of_site("www.example.com", "example.com"));
        assert!(!of_site("badexample.com", "example.com"));
        assert!(!of_site("example.com.altro.net", "example.com"));
    }
}
