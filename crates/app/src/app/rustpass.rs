//! Riquadro "RustPass": password del sito aperto, ricerca delle altre e compilazione dei campi.
//!
//! Il motore non puo' aprire la finestrella di un'estensione ne' avvisarla del clic, quindi il
//! riquadro e' di Chrust, che parla con il programma RustPass (`rustpass_link`).

use super::BrowserApp;
use crate::rustpass_link::{self as link, Fault};
use engine::TabId;
use std::time::{Duration, Instant};
use ui::Action;
use ui::rustpass::Status;
use zeroize::Zeroizing;

pub(super) const TAG_FILL: u64 = 9_170;
const FILL_JS: &str = include_str!("fill.js");
/// Mentre si aspetta che la persona sblocchi RustPass o autorizzi Chrust.
const RETRY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct RustPass {
    /// Scheda e origine per cui il riquadro e' stato aperto: la compilazione vale solo li'.
    target: Option<(TabId, String)>,
    /// Aumenta a ogni richiesta: una risposta superata si butta.
    turn: u64,
    asked: Option<Instant>,
    waiting: bool,
}

impl BrowserApp {
    pub(super) fn rustpass_command(&mut self, name: &str, arg: &str) {
        match name {
            "rustpass_open" => self.rustpass_open(),
            "rustpass_search" => self.rustpass_ask(),
            "rustpass_fill" => self.rustpass_fill(arg),
            "rustpass_app" => {
                let site = link::site_name(&self.shell.rustpass.site);
                self.later(
                    "rustpass",
                    move || link::open(site.as_deref()),
                    |app, r| {
                        if let Err(e) = r {
                            app.rustpass_failed(e);
                        }
                    },
                );
            }
            "rustpass_site" if link::site_name(arg).is_some() => {
                self.shell.close_popovers();
                self.apply(Action::Navigate {
                    input: format!("https://{arg}/"),
                    new_tab: true,
                    split: false,
                });
            }
            _ => {}
        }
    }

    /// Scheda in uso e indirizzo vero della sua pagina, se e' un sito.
    fn rustpass_page(&self) -> Option<(TabId, String)> {
        // in vista divisa, il riquadro che si sta usando
        let id = self.model.focused_tab();
        self.model.tab(id).filter(|t| !t.is_native())?;
        let url = self.engine.url(id).ok()?;
        ui::safe_text::is_web_url(&url).then_some((id, url))
    }

    fn rustpass_open(&mut self) {
        self.rustpass.target = None;
        let panel = &mut self.shell.rustpass;
        panel.site.clear();
        panel.safe = false;
        if let Some((id, url)) = self.rustpass_page()
            && let Some(origin) = vault::normalize_origin(&url)
        {
            self.shell.rustpass.site = ui::safe_text::url_host(&url).to_ascii_lowercase();
            self.shell.rustpass.safe = super::is_secure_context(&url) && !self.cert_trouble(&url);
            self.rustpass.target = Some((id, origin));
        }
        self.rustpass_ask();
    }

    fn rustpass_ask(&mut self) {
        self.rustpass.turn += 1;
        self.rustpass.waiting = true;
        self.rustpass.asked = Some(Instant::now());
        let turn = self.rustpass.turn;
        let query = self.shell.rustpass.query.clone();
        let site = link::site_name(&self.shell.rustpass.site);
        self.later(
            "rustpass",
            move || link::list(&query, site.as_deref()),
            move |app, r| {
                if app.rustpass.turn != turn {
                    return;
                }
                app.rustpass.waiting = false;
                match r {
                    Ok(found) => {
                        let panel = &mut app.shell.rustpass;
                        panel.status = Status::Ready;
                        app.autofill_unmute();
                        let panel = &mut app.shell.rustpass;
                        panel.items = found.items;
                        panel.total = found.total;
                    }
                    Err(e) => app.rustpass_failed(e),
                }
            },
        );
    }

    fn rustpass_failed(&mut self, fault: Fault) {
        let panel = &mut self.shell.rustpass;
        panel.items.clear();
        panel.status = match fault {
            Fault::NotRunning => Status::NotRunning,
            Fault::Locked => Status::Locked,
            Fault::Consent => Status::Consent,
            Fault::Outdated => Status::Outdated,
            Fault::OtherSite | Fault::Failed => Status::Failed,
        };
    }

    /// La pagina per cui il riquadro e' aperto e' ancora quella in uso, con la stessa origine.
    fn rustpass_target(&self) -> Option<(TabId, String)> {
        let (id, origin) = self.rustpass.target.clone()?;
        let (now, url) = self.rustpass_page()?;
        let same = now == id && vault::normalize_origin(&url).as_ref() == Some(&origin);
        (same && super::is_secure_context(&url) && !self.cert_trouble(&url)).then_some((id, origin))
    }

    fn rustpass_fill(&mut self, id: &str) {
        let known = |i: &ui::rustpass::Login| i.id == id && i.here;
        if !self.shell.rustpass.items.iter().any(known) {
            return;
        }
        let Some(target) = self.rustpass_target() else {
            return;
        };
        let Some(site) = link::site_name(&self.shell.rustpass.site) else {
            return;
        };
        let (id, entry, place) = (id.to_string(), id.to_string(), site.clone());
        self.shell.rustpass.note.clear();
        self.later(
            "rustpass",
            move || link::fill(&id, &place),
            move |app, r| {
                // la persona puo' aver chiuso il riquadro, o averlo gia' riaperto su un altro
                // sito: la risposta vale solo per la scheda e l'origine della scelta
                if app.rustpass_target().as_ref() != Some(&target) {
                    return;
                }
                match r {
                    Ok(login) => {
                        app.autofill_chosen(target.0, &site, &entry);
                        app.fill_login(target.0, &target.1, &login.user, &login.password);
                    }
                    Err(e) => app.rustpass_failed(e),
                }
            },
        );
    }

    /// Scrive utente e password nei campi di accesso; l'esito arriva a `fill_reply`.
    pub(super) fn fill_login(&mut self, tab: TabId, origin: &str, user: &str, pass: &str) {
        let text = |s: &str| Zeroizing::new(adblock_ext::userscript::json_string(s));
        let (user, pass) = (text(user), text(pass));
        let js = Zeroizing::new(format!(
            "{}({},{},{})",
            FILL_JS.trim_end(),
            *text(origin),
            *user,
            *pass
        ));
        self.autofill_mark(tab);
        let _ = self.engine.eval_isolated(tab, &js, TAG_FILL);
    }

    pub(super) fn fill_reply(&mut self, tab: TabId, result: &Result<String, String>) {
        let v: serde_json::Value = result
            .as_ref()
            .ok()
            .and_then(|r| serde_json::from_str(r).ok())
            .unwrap_or_default();
        let note = match v["result"]["value"].as_str() {
            Some("tutto") => "",
            Some("solo_utente") if self.feat.settings.rustpass_autofill => "",
            Some("solo_utente") => {
                "Inserito l'utente. Quando il sito chiede la password, riapri il riquadro."
            }
            Some("solo_password") => "Inserita la password. L'utente scrivilo tu.",
            Some("altrove") => "La pagina e' cambiata: riprova.",
            _ => {
                "In questa pagina non trovo i campi di accesso. Apri la pagina di accesso e riprova."
            }
        };
        let done = matches!(
            v["result"]["value"].as_str(),
            Some("tutto" | "solo_utente" | "solo_password")
        );
        if self.shell.rustpass_open() {
            if done {
                self.shell.close_popovers();
            } else {
                self.shell.rustpass.note = note.into();
                return;
            }
        }
        if !note.is_empty() {
            self.shell.notice = Some(note.into());
        }
        if done && self.model.focused_tab() == tab {
            let _ = self.engine.focus(tab);
        }
    }

    /// A riquadro chiuso non resta nulla in memoria. Aperto, si aggiorna da solo finche' RustPass
    /// non e' pronto e si chiude se la persona passa ad altro.
    pub(super) fn rustpass_tick(&mut self) {
        if !self.shell.rustpass_open() {
            if self.rustpass.asked.take().is_some() {
                self.shell.rustpass = ui::rustpass::Panel::default();
                self.rustpass.target = None;
                self.rustpass.turn += 1;
                self.rustpass.waiting = false;
            }
            return;
        }
        let Some(asked) = self.rustpass.asked else {
            return;
        };
        let origin = |app: &Self| {
            app.rustpass_page()
                .and_then(|(id, url)| Some((id, vault::normalize_origin(&url)?)))
        };
        if origin(self) != self.rustpass.target {
            self.shell.close_popovers();
            return;
        }
        let pending = matches!(
            self.shell.rustpass.status,
            Status::NotRunning | Status::Locked | Status::Consent
        );
        if !pending || self.rustpass.waiting {
            return;
        }
        if asked.elapsed() >= RETRY {
            self.rustpass_ask();
        } else {
            self.ctx.request_repaint_after(RETRY - asked.elapsed());
        }
    }
}
