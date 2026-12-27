//! Accessi compilati da soli con le voci di RustPass: alla persona resta da premere Invio.
//!
//! `auto.js` avvisa quando compare un passo di accesso; qui si decide se e con quale voce. Manca il
//! clic che negli altri casi fa da conferma, quindi ogni controllo si ripete subito prima di
//! scrivere: scheda in uso, stesso documento, stessa origine, connessione protetta, nessun avviso
//! dello scudo anti-truffa. A decidere se la voce e' del sito resta RustPass.

use super::BrowserApp;
use crate::rustpass_link::{self as link, EXTENSION_ID, Fault};
use engine::TabId;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use ui::rustpass::{Card, CardKind, Login, Status};
use zeroize::Zeroizing;

pub(super) const TAG_WATCH: u64 = 9_171;
pub(super) const TAG_WRITE: u64 = 9_172;
const AUTO_JS: &str = include_str!("auto.js");
const RETRY: Duration = Duration::from_secs(1);
/// Dopo "Sblocca" o "Autorizza": quanto si aspetta la persona prima di smettere di chiedere.
const PATIENCE: Duration = Duration::from_secs(120);
/// Tra l'utente e la password possono esserci altre pagine, non una giornata.
const STEPS: Duration = Duration::from_secs(600);
/// Quante volte si riprova nello stesso documento se cambia proprio mentre si scrive.
const TRIES: u8 = 3;

#[derive(Default)]
pub(crate) struct AutoFill {
    seq: u64,
    tabs: HashMap<TabId, Watch>,
    /// Sito -> voce scelta l'ultima volta dalla persona.
    chosen: BTreeMap<String, String>,
    /// Voce usata per il primo passaggio: (sito, voce, quando).
    steps: HashMap<TabId, (String, String, Instant)>,
    /// Schede la cui pagina ha ricevuto una password: li' ogni clic di Claude va confermato.
    filled: HashSet<TabId>,
    asked: Option<Instant>,
    /// Fino a quando richiedere da soli se RustPass e' pronto.
    until: Option<Instant>,
    /// La persona ha chiuso l'avviso: fino a quando RustPass non torna pronto si tace.
    muted: bool,
    /// Ultimo gesto della persona quando si e' chiesta una password.
    fed: Option<u32>,
}

/// Un documento sotto osservazione.
struct Watch {
    token: u64,
    origin: String,
    site: String,
    seen: Option<Seen>,
    busy: bool,
    tries: u8,
}

/// Passo di accesso trovato nella pagina.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    /// C'e' un campo password da riempire.
    password: bool,
    /// Utente gia' scritto nel campo.
    user: String,
    /// Utenti che la pagina mostra altrove.
    others: Vec<String>,
    /// Campo, in pixel della pagina a schermo: x, y, larghezza, altezza.
    spot: [f32; 4],
}

impl Seen {
    fn read(v: &Value) -> Option<Self> {
        let text = |v: &Value| v.as_str().map(str::to_string);
        let mut spot = [0.0; 4];
        for (i, n) in spot.iter_mut().enumerate() {
            *n = v["campo"][i].as_f64().filter(|n| n.is_finite())? as f32;
        }
        Some(Self {
            password: match v["passo"].as_str()? {
                "utente" => false,
                "password" | "tutto" => true,
                _ => return None,
            },
            user: text(&v["utente"])?,
            others: v["altri"].as_array()?.iter().filter_map(text).collect(),
            spot,
        })
    }
}

#[derive(Debug, PartialEq)]
enum Pick {
    One(Login),
    Ask(Vec<Login>),
    /// L'accesso in corso e' di un altro utente.
    Nobody,
}

/// Quale voce del sito usare. Nel dubbio si chiede, non si indovina.
fn pick(items: Vec<Login>, seen: &Seen, before: Option<&str>, chosen: Option<&str>) -> Pick {
    let is = |i: &Login, u: &str| !i.user.is_empty() && i.user.eq_ignore_ascii_case(u.trim());
    let written = !seen.user.trim().is_empty();
    let shown = if written {
        std::slice::from_ref(&seen.user)
    } else {
        &seen.others[..]
    };
    let named = |i: &Login| shown.iter().any(|u| is(i, u));
    // la pagina mostra l'indirizzo di qualcun altro: vale solo la voce del passaggio di prima, se
    // il suo utente non e' un indirizzo e quindi non si puo' confrontare
    let other = shown.iter().any(|u| u.contains('@'))
        && (before.is_none() || items.iter().all(|i| i.user.contains('@')));
    let items = if items.iter().any(named) {
        items.into_iter().filter(named).collect()
    } else if written || other {
        return Pick::Nobody;
    } else {
        items
    };
    let of = |id: Option<&str>| items.iter().find(|i| Some(i.id.as_str()) == id);
    let one = match &items[..] {
        [] => return Pick::Nobody,
        [only] => Some(only),
        _ => of(before).or_else(|| of(chosen)),
    };
    match one {
        Some(i) => Pick::One(i.clone()),
        None => Pick::Ask(items),
    }
}

impl BrowserApp {
    fn autofill_file(&self) -> PathBuf {
        self.paths.root().join("rustpass.bin")
    }

    pub(super) fn load_autofill(&mut self) {
        self.autofill.chosen = std::fs::read(self.autofill_file())
            .ok()
            .and_then(|b| vault::dpapi::unprotect(&b).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
    }

    /// La persona ha scelto questa voce: la prossima volta su questo sito si usa da sola. Su disco
    /// vanno il sito e il numero della voce, cifrati con DPAPI; mai utente o password.
    pub(super) fn autofill_chosen(&mut self, tab: TabId, site: &str, id: &str) {
        self.autofill
            .steps
            .insert(tab, (site.into(), id.into(), Instant::now()));
        if self.model.tab(tab).is_none_or(|t| t.is_temporary())
            || self.autofill.chosen.get(site).is_some_and(|c| c == id)
        {
            return;
        }
        self.autofill.chosen.insert(site.into(), id.into());
        let saved = serde_json::to_vec(&self.autofill.chosen)
            .ok()
            .and_then(|b| vault::dpapi::protect(&b).ok())
            .map(|b| common::fsutil::write_atomic(&self.autofill_file(), &b));
        if !matches!(saved, Some(Ok(()))) {
            tracing::warn!("scelta della voce di RustPass non salvata");
        }
    }

    /// Origine e sito della scheda, se li' si puo' compilare da soli.
    fn autofill_place(&self, tab: TabId) -> Option<(String, String)> {
        // nelle schede temporanee la persona non vuole farsi riconoscere: li' sceglie lei
        let t = self
            .model
            .tab(tab)
            .filter(|t| !t.is_native() && !t.is_temporary())?;
        let profile = self.profile_of(t);
        let mine = |e: &super::extensions::Installed| {
            e.id == EXTENSION_ID && e.profiles.get(&profile) == Some(&true)
        };
        if !self.feat.settings.rustpass_autofill || !self.exts.list.iter().any(mine) {
            return None;
        }
        let url = self.engine.url(tab).ok()?;
        if !super::is_secure_context(&url) || self.cert_trouble(&url) {
            return None;
        }
        let site = link::site_name(ui::safe_text::url_host(&url))?;
        Some((vault::normalize_origin(&url)?, site))
    }

    /// Lo scudo anti-truffa ha qualcosa da dire su questa pagina.
    fn autofill_flagged(&self, tab: TabId) -> bool {
        self.shell.frauds.contains_key(&tab) || self.shell.has_info_bar(&format!("shield{tab}"))
    }

    /// La pagina che si osservava e' ancora quella, in uso e senza impedimenti.
    fn autofill_ready(&self, tab: TabId) -> bool {
        let Some(w) = self.autofill.tabs.get(&tab) else {
            return false;
        };
        self.model.focused_tab() == tab
            && !self.shell.privacy.locked()
            && !self.agent_near(tab)
            && self.macros.run.as_ref().is_none_or(|r| r.tab != tab)
            && !self.autofill_flagged(tab)
            && self
                .autofill_place(tab)
                .is_some_and(|(origin, _)| origin == w.origin)
    }

    /// La scheda ha un documento pronto: lo si osserva, una volta sola.
    pub(super) fn autofill_page(&mut self, tab: TabId) {
        if self.autofill.tabs.contains_key(&tab) {
            return;
        }
        if let Some((origin, site)) = self.autofill_place(tab) {
            let w = Watch {
                token: 0,
                origin,
                site,
                seen: None,
                busy: false,
                tries: 0,
            };
            self.autofill.tabs.insert(tab, w);
            self.autofill_watch(tab, false);
        }
    }

    /// La scheda sta passando a un altro documento, o non va piu' osservata.
    pub(super) fn autofill_left(&mut self, tab: TabId) {
        self.autofill.tabs.remove(&tab);
        self.autofill.filled.remove(&tab);
        self.autofill_card_off(tab);
    }

    pub(super) fn autofill_filled(&self, tab: TabId) -> bool {
        self.autofill.filled.contains(&tab)
    }

    pub(super) fn autofill_mark(&mut self, tab: TabId) {
        self.autofill.filled.insert(tab);
    }

    fn autofill_card_off(&mut self, tab: TabId) {
        if self
            .shell
            .rustpass_card
            .as_ref()
            .is_some_and(|c| c.tab == tab)
        {
            self.shell.rustpass_card = None;
            self.autofill.until = None;
        }
    }

    /// RustPass e' di nuovo pronto: un prossimo blocco si puo' segnalare.
    pub(super) fn autofill_unmute(&mut self) {
        self.autofill.muted = false;
    }

    pub(super) fn autofill_switched(&mut self) {
        self.autofill.tabs.clear();
        self.shell.rustpass_card = None;
        self.autofill_page(self.model.focused_tab());
    }

    /// Aspetta il prossimo passo di accesso. `done`: quello appena visto non va piu' segnalato.
    fn autofill_watch(&mut self, tab: TabId, done: bool) {
        self.autofill.seq += 1;
        let token = self.autofill.seq;
        let Some(w) = self.autofill.tabs.get_mut(&tab) else {
            return;
        };
        (w.token, w.seen, w.busy) = (token, None, false);
        let origin = adblock_ext::userscript::json_string(&w.origin);
        let js = format!("{}('{token}',{origin},{done})", AUTO_JS.trim_end());
        let _ = self
            .engine
            .eval_isolated_with(tab, &js, TAG_WATCH, true, false);
    }

    pub(super) fn autofill_seen(&mut self, tab: TabId, result: &Result<String, String>) {
        let reply = result
            .as_ref()
            .ok()
            .and_then(|r| serde_json::from_str::<Value>(r).ok());
        let Some(w) = self.autofill.tabs.get_mut(&tab) else {
            return;
        };
        let Some(v) = reply.map(|mut v| v["result"]["value"].take()) else {
            // il documento e' cambiato proprio mentre ci si metteva in ascolto
            w.tries += 1;
            if w.tries <= TRIES {
                self.autofill_watch(tab, false);
            }
            return;
        };
        if v["token"].as_str() != Some(w.token.to_string().as_str()) {
            return;
        }
        w.seen = Seen::read(&v);
        let Some(spot) = w.seen.as_ref().map(|s| s.spot) else {
            return;
        };
        let at = self.autofill_spot(tab, spot);
        if let Some(c) = self.shell.rustpass_card.as_mut().filter(|c| c.tab == tab) {
            c.at = at;
        }
        self.ctx.request_repaint();
    }

    /// La pagina e' scorsa: l'elenco segue il campo.
    pub(super) fn autofill_moved(&mut self, tab: TabId) {
        if self
            .shell
            .rustpass_card
            .as_ref()
            .is_some_and(|c| c.tab == tab)
            && self.autofill.tabs.get(&tab).is_some_and(|w| !w.busy)
        {
            self.autofill_watch(tab, false);
        }
    }

    /// Dal campo, in pixel della pagina, ai punti della finestra.
    fn autofill_spot(&self, tab: TabId, [x, y, w, h]: [f32; 4]) -> egui::Rect {
        let pane = self.last_output.panes.iter().find(|(id, _)| *id == tab);
        let pane = pane.map_or(egui::Rect::ZERO, |(_, r)| *r);
        let at = pane.min + egui::vec2(x, y) / self.ppp;
        let end = at + egui::vec2(w, h) / self.ppp;
        egui::Rect::from_min_max(at.clamp(pane.min, pane.max), end.clamp(pane.min, pane.max))
    }

    /// Nessun lavoro finche' una pagina non ha segnalato un accesso.
    pub(super) fn autofill_tick(&mut self) {
        let tab = self.model.focused_tab();
        if let Some(other) = self.shell.rustpass_card.as_ref().map(|c| c.tab)
            && other != tab
        {
            self.autofill_card_off(other);
        }
        if self.autofill.tabs.is_empty() {
            return;
        }
        let (tabs, steps) = (&mut self.autofill.tabs, &mut self.autofill.steps);
        tabs.retain(|id, _| self.engine.has_tab(*id));
        steps.retain(|_, s| s.2.elapsed() < STEPS);
        if tabs.get(&tab).is_none_or(|w| w.busy || w.seen.is_none()) {
            return;
        }
        match self.shell.rustpass_card.as_ref().map(|c| &c.kind) {
            Some(CardKind::Choose(_)) => return,
            Some(CardKind::Status(_)) => {
                let since = self.autofill.asked.map_or(RETRY, |a| a.elapsed());
                if since < RETRY {
                    if self.autofill.until.is_some_and(|u| Instant::now() < u) {
                        self.ctx.request_repaint_after(RETRY - since);
                    }
                    return;
                }
            }
            None => {}
        }
        self.autofill_try(tab);
    }

    fn autofill_try(&mut self, tab: TabId) {
        if self.autofill_flagged(tab) {
            self.autofill_drop(tab);
            return;
        }
        if !self.autofill_ready(tab) {
            return;
        }
        let gesture = crate::winstyle::last_input();
        let fed = self.autofill.fed == Some(gesture);
        let front = self.hwnd.is_some_and(crate::winstyle::is_foreground);
        let Some(w) = self.autofill.tabs.get_mut(&tab) else {
            return;
        };
        let absent = !front || (fed && w.tries == 0);
        // Dare una password conta come uso di RustPass e ne rimanda il blocco: una pagina che si
        // ricarica da sola, senza nessuno davanti, non deve poterlo tenere aperto. Si riprende
        // quando la persona torna su Chrust.
        if absent && !crate::is_selftest() && w.seen.as_ref().is_some_and(|s| s.password) {
            return;
        }
        w.busy = true;
        self.autofill.asked = Some(Instant::now());
        let (token, site) = (w.token, w.site.clone());
        self.later(
            "rustpass",
            move || link::list("", Some(&site)),
            move |app, r| app.autofill_found(tab, token, r),
        );
    }

    /// La richiesta `token` e' ancora quella in corso.
    fn autofill_current(&mut self, tab: TabId, token: u64) -> Option<&mut Watch> {
        let w = self.autofill.tabs.get_mut(&tab);
        w.filter(|w| w.token == token)
    }

    /// Questo passo non si compila: si resta zitti fino alla prossima pagina.
    fn autofill_drop(&mut self, tab: TabId) {
        if let Some(w) = self.autofill.tabs.get_mut(&tab) {
            (w.seen, w.busy) = (None, false);
        }
        self.autofill_card_off(tab);
    }

    fn autofill_found(&mut self, tab: TabId, token: u64, r: Result<link::Found, Fault>) {
        let Some(w) = self.autofill_current(tab, token) else {
            return;
        };
        w.busy = false;
        let (seen, site) = (w.seen.clone().unwrap_or_default(), w.site.clone());
        let found = match r {
            Ok(found) => found,
            Err(e) => return self.autofill_failed(tab, e),
        };
        self.autofill.muted = false;
        self.autofill_card_off(tab);
        let items: Vec<Login> = found.items.into_iter().filter(|i| i.here).collect();
        if items.is_empty() {
            return self.autofill_drop(tab);
        }
        let before = self.autofill.steps.get(&tab).filter(|s| s.0 == site);
        let before = before.map(|s| s.1.as_str());
        let chosen = self.autofill.chosen.get(&site).map(String::as_str);
        match pick(items, &seen, before, chosen) {
            Pick::Nobody => self.autofill_watch(tab, true),
            Pick::One(login) => self.autofill_use(tab, token, login),
            Pick::Ask(items) if self.model.focused_tab() == tab => {
                self.autofill_card(tab, CardKind::Choose(items));
            }
            Pick::Ask(_) => {}
        }
    }

    fn autofill_failed(&mut self, tab: TabId, fault: Fault) {
        let status = match fault {
            Fault::NotRunning => Status::NotRunning,
            Fault::Locked => Status::Locked,
            Fault::Consent => Status::Consent,
            Fault::Outdated | Fault::OtherSite | Fault::Failed => return self.autofill_drop(tab),
        };
        if self.autofill.muted {
            return self.autofill_drop(tab);
        }
        if self.model.focused_tab() == tab {
            self.autofill_card(tab, CardKind::Status(status));
        }
    }

    fn autofill_card(&mut self, tab: TabId, kind: CardKind) {
        let Some(w) = self.autofill.tabs.get(&tab) else {
            return;
        };
        let at = self.autofill_spot(tab, w.seen.as_ref().map_or([0.0; 4], |s| s.spot));
        let site = w.site.clone();
        self.shell.rustpass_card = Some(Card {
            tab,
            at,
            site,
            kind,
        });
        self.ctx.request_repaint();
    }

    /// La voce c'e': prima il parere dello scudo, poi RustPass, poi la pagina.
    fn autofill_use(&mut self, tab: TabId, token: u64, login: Login) {
        let Some(w) = self.autofill_current(tab, token) else {
            return;
        };
        w.busy = true;
        self.shield_judge(tab, move |app, flagged| {
            if app.autofill_current(tab, token).is_none() {
                return;
            }
            if flagged {
                return app.autofill_drop(tab);
            }
            if !app.autofill_ready(tab) {
                return app.autofill_later(tab);
            }
            let Some(w) = app.autofill_current(tab, token) else {
                return;
            };
            // al primo passaggio basta l'utente: la password non si chiede nemmeno
            if w.seen.as_ref().is_some_and(|s| !s.password) {
                let (user, none) = (login.user.clone(), Zeroizing::default());
                return app.autofill_write(tab, token, &login.id, &user, &none);
            }
            let (id, site) = (login.id.clone(), w.site.clone());
            app.autofill.fed = Some(crate::winstyle::last_input());
            app.later(
                "rustpass",
                move || link::fill(&id, &site),
                move |app, r| {
                    if app.autofill_current(tab, token).is_none() {
                        return;
                    }
                    match r {
                        Ok(c) => app.autofill_write(tab, token, &login.id, &c.user, &c.password),
                        Err(e) => {
                            app.autofill_later(tab);
                            app.autofill_failed(tab, e);
                        }
                    }
                },
            );
        });
    }

    /// Adesso no: si riprende quando la persona torna su questa scheda.
    fn autofill_later(&mut self, tab: TabId) {
        if let Some(w) = self.autofill.tabs.get_mut(&tab) {
            w.busy = false;
        }
    }

    fn autofill_write(
        &mut self,
        tab: TabId,
        token: u64,
        id: &str,
        user: &str,
        pass: &Zeroizing<String>,
    ) {
        // tra la richiesta e la risposta la persona puo' aver cambiato scheda, sito o idea
        if !self.autofill_ready(tab) {
            return self.autofill_later(tab);
        }
        let Some(w) = self.autofill_current(tab, token) else {
            return;
        };
        let text = |s: &str| Zeroizing::new(adblock_ext::userscript::json_string(s));
        let (origin, site) = (text(&w.origin), w.site.clone());
        let js = Zeroizing::new(format!(
            "window.__chrustAuto?window.__chrustAuto.write('{token}',{},{},{}):'cambiata'",
            *origin,
            *text(user),
            *text(pass)
        ));
        self.autofill
            .steps
            .insert(tab, (site, id.into(), Instant::now()));
        if !pass.is_empty() {
            self.autofill_mark(tab);
        }
        let _ = self.engine.eval_isolated(tab, &js, TAG_WRITE);
    }

    pub(super) fn autofill_wrote(&mut self, tab: TabId, result: &Result<String, String>) {
        let v: Value = result
            .as_ref()
            .ok()
            .and_then(|r| serde_json::from_str(r).ok())
            .unwrap_or_default();
        let Some(w) = self.autofill.tabs.get_mut(&tab).filter(|w| w.busy) else {
            return;
        };
        match v["result"]["value"].as_str() {
            Some(done @ ("utente" | "password")) => {
                tracing::debug!("RustPass: compilato {done}");
                w.tries = 0;
                self.autofill_focus(tab);
                self.autofill_watch(tab, true);
            }
            Some("utente altrove" | "password altrove" | "nessuno") => {
                self.autofill_watch(tab, true);
            }
            _ => {
                w.tries += 1;
                if w.tries <= TRIES {
                    self.autofill_watch(tab, false);
                } else {
                    self.autofill_drop(tab);
                }
            }
        }
    }

    /// Cosi' basta premere Invio. Mai togliendo la tastiera a chi sta scrivendo altrove.
    fn autofill_focus(&self, tab: TabId) {
        if self.model.focused_tab() == tab
            && self.hwnd.is_some_and(crate::winstyle::is_foreground)
            && self.ctx.memory(|m| m.focused().is_none())
            && !self.last_output.covering
        {
            let _ = self.engine.focus(tab);
        }
    }

    pub(super) fn autofill_command(&mut self, name: &str, arg: &str) {
        let Some(card) = self.shell.rustpass_card.clone() else {
            return;
        };
        let tab = card.tab;
        match (name, card.kind) {
            ("rustpass_pick", CardKind::Choose(items)) => {
                let Some(login) = items.into_iter().find(|i| i.id == arg) else {
                    return;
                };
                self.autofill_card_off(tab);
                self.autofill_chosen(tab, &card.site, &login.id);
                if let Some(token) = self.autofill.tabs.get(&tab).map(|w| w.token) {
                    self.autofill_use(tab, token, login);
                }
            }
            ("rustpass_card_app", CardKind::Status(_)) => {
                self.autofill.until = Some(Instant::now() + PATIENCE);
                self.autofill.asked = Some(Instant::now());
                self.later("rustpass", move || link::open(Some(&card.site)), |_, _| {});
                self.ctx.request_repaint_after(RETRY);
            }
            ("rustpass_card_x", kind) => {
                self.autofill.muted = matches!(kind, CardKind::Status(_));
                self.autofill_drop(tab);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(id: &str, user: &str) -> Login {
        Login {
            id: id.into(),
            title: id.into(),
            user: user.into(),
            host: "sito.test".into(),
            here: true,
        }
    }

    fn seen(user: &str, others: &[&str]) -> Seen {
        Seen {
            password: true,
            user: user.into(),
            others: others.iter().map(|s| s.to_string()).collect(),
            ..Seen::default()
        }
    }

    #[test]
    fn quale_voce() {
        let (a, b) = (login("a", "mario@x.it"), login("b", "lucia@x.it"));
        let two = || vec![a.clone(), b.clone()];
        let one = |l: &Login| Pick::One(l.clone());
        // una sola voce, o la scelta gia' fatta; altrimenti si chiede
        let none = seen("", &[]);
        assert_eq!(pick(vec![a.clone()], &none, None, None), one(&a));
        assert_eq!(pick(two(), &none, None, None), Pick::Ask(two()));
        assert_eq!(pick(two(), &none, None, Some("b")), one(&b));
        assert_eq!(pick(two(), &none, None, Some("sparita")), Pick::Ask(two()));
        // il primo passaggio conta piu' della scelta di una volta
        assert_eq!(pick(two(), &none, Some("a"), Some("b")), one(&a));
        // l'utente scritto dalla persona, o mostrato dalla pagina, conta piu' di tutto
        let typed = seen(" Lucia@X.it ", &[]);
        assert_eq!(pick(two(), &typed, Some("a"), Some("a")), one(&b));
        let shown = seen("", &["aiuto@x.it", "lucia@x.it"]);
        assert_eq!(pick(two(), &shown, None, Some("a")), one(&b));
        // l'accesso di qualcun altro non riceve mai la password sbagliata
        for other in [seen("carla@x.it", &[]), seen("", &["carla@x.it"])] {
            assert_eq!(pick(vec![a.clone()], &other, None, Some("a")), Pick::Nobody);
        }
        let nick = login("n", "mario");
        let mail = seen("", &["qualcuno@x.it"]);
        assert_eq!(pick(vec![nick.clone()], &mail, None, None), Pick::Nobody);
        assert_eq!(pick(vec![nick.clone()], &mail, Some("n"), None), one(&nick));
        // un numero interno non dice nulla
        let odd = seen("", &["7731"]);
        assert_eq!(pick(vec![a.clone()], &odd, None, None), one(&a));
        assert_eq!(pick(vec![], &none, None, None), Pick::Nobody);
    }

    #[test]
    fn risposta_della_pagina() {
        let v = serde_json::json!({"passo": "tutto", "utente": "", "altri": [],
            "campo": [1.0, 2.0, 3.0, 4.0]});
        assert!(Seen::read(&v).is_some_and(|s| s.password && s.spot == [1.0, 2.0, 3.0, 4.0]));
        for bad in [
            Value::Null,
            serde_json::json!({"passo": "altro", "utente": "", "altri": [], "campo": [1, 2, 3, 4]}),
            serde_json::json!({"passo": "utente", "utente": "", "altri": [], "campo": [1, 2]}),
        ] {
            assert_eq!(Seen::read(&bad), None);
        }
    }
}
