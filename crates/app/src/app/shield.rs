//! Scudo anti-truffa: controlla, solo sul PC, i siti che chiedono una password.
//!
//! I domini dell'archivio password servono da riferimento anche con l'archivio bloccato: restano in
//! `siti.bin`, cifrato con DPAPI. L'archivio, gia' prima, non compila mai un sito che somiglia.

use super::BrowserApp;
use crate::features::host_of;
use crate::lookalike::{self, Level, Reason};
use crate::webapps::site;
use engine::TabId;
use std::path::PathBuf;
use ui::Action;
use ui::model::NEWTAB_URL;
use ui::shell::{Fraud, InfoBar};

/// Sotto questo numero di pagine in cronologia "mai visitato" non vuol dire nulla.
const ENOUGH_HISTORY: i64 = 30;
/// Visite fatte adesso: non provano che il sito fosse gia' conosciuto.
const NOW_MS: i64 = 10 * 60_000;

#[derive(Default)]
pub(crate) struct Shield {
    /// Domini registrabili dell'archivio password.
    pub(crate) known: Vec<String>,
    /// Voci dell'archivio all'ultimo aggiornamento.
    learned: Option<usize>,
}

/// L'ultima pagina web visitata nella scheda prima di arrivare sul sito di `here`, saltando gli
/// altri siti falsi: a una truffa si arriva spesso passando da un'altra.
fn page_before(
    history: &[String],
    at: usize,
    here: &str,
    fake: impl Fn(&str) -> bool,
) -> Option<String> {
    let place = site(&host_of(here));
    history
        .iter()
        .take(at + 1)
        .rev()
        .find(|u| {
            let host = host_of(u);
            crate::webapps::is_web(u) && site(&host) != place && !fake(u)
        })
        .cloned()
}

#[cfg(test)]
#[test]
fn going_back_leaves_the_fake_site() {
    let h = |l: &[&str]| -> Vec<String> { l.iter().map(|s| s.to_string()).collect() };
    let bad = "https://paypal.com.verifica.example/login";
    let list = h(&[
        "https://prima.example/a",
        "https://buona.example/",
        bad,
        bad,
    ]);
    let fake = |url: &str| url.contains("paypa1");
    let back = |at| page_before(&list, at, bad, fake);
    assert_eq!(back(3).as_deref(), Some("https://buona.example/"));
    // la voce del sito falso non e' ancora in cronologia
    assert_eq!(back(1).as_deref(), Some("https://buona.example/"));
    assert_eq!(
        page_before(&h(&["chrust://newtab", bad]), 1, bad, fake),
        None
    );
    assert_eq!(page_before(&[], 0, bad, fake), None);
    // arrivati da un altro sito falso: si salta anche quello
    let chain = h(&["https://buona.example/", "https://paypa1.example/", bad]);
    let out = page_before(&chain, 2, bad, fake);
    assert_eq!(out.as_deref(), Some("https://buona.example/"));
}

impl BrowserApp {
    fn shield_file(&self) -> PathBuf {
        self.paths.root().join("siti.bin")
    }

    pub(super) fn load_shield(&mut self) {
        self.shield.known = std::fs::read(self.shield_file())
            .ok()
            .and_then(|b| vault::dpapi::unprotect(&b).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
    }

    /// Archivio appena sbloccato, o cambiato: i suoi domini diventano il riferimento.
    pub(super) fn shield_learn(&mut self) {
        let Some(entries) = self.lib.vault_entries() else {
            self.shield.learned = None;
            return;
        };
        let mut sites: Vec<String> = entries
            .iter()
            .filter(|e| !e.deleted)
            .map(|e| site(&host_of(&e.origin)))
            .filter(|s| !s.is_empty())
            .collect();
        sites.sort();
        sites.dedup();
        self.shield.learned = self.lib.vault_count();
        if sites == self.shield.known {
            return;
        }
        let saved = serde_json::to_vec(&sites)
            .ok()
            .and_then(|b| vault::dpapi::protect(&b).ok())
            .map(|b| common::fsutil::write_atomic(&self.shield_file(), &b));
        if !matches!(saved, Some(Ok(()))) {
            tracing::warn!("domini dell'archivio non salvati per lo scudo");
        }
        self.shield.known = sites;
    }

    pub(super) fn shield_tick(&mut self) {
        if self.lib.vault_count() != self.shield.learned {
            self.shield_learn();
        }
    }

    /// Host come lo giudica lo scudo e se la connessione e' cifrata.
    fn shield_host(&self, url: &str) -> (String, bool) {
        let host = host_of(url);
        // le pagine del selftest stanno su `<dominio>.localhost`
        if crate::is_selftest()
            && let Some(h) = host.strip_suffix(".localhost")
        {
            return (h.to_string(), true);
        }
        (host, url.starts_with("https://"))
    }

    /// La scheda ha aperto `url`. Un'imitazione si copre subito, dal solo indirizzo: la pagina non
    /// puo' impedirlo, ritardarlo o toglierlo, qualunque cosa faccia con i suoi campi.
    pub(super) fn shield_navigated(&mut self, tab: TabId, url: &str) {
        let (host, https) = self.shield_host(url);
        if self.shell.frauds.get(&tab).is_some_and(|f| f.raw == host) {
            return;
        }
        self.shield_clear(tab);
        if !self.feat.settings.fraud_shield
            || !crate::webapps::is_web(url)
            || self.feat.settings.trusted_sites.contains(&site(&host))
        {
            return;
        }
        if let Some(v) = self.shield_fake(&host, https) {
            self.shield_cover(tab, &host, &v);
        }
    }

    /// Il giudizio che copre una pagina: `host` si spaccia per un altro sito.
    fn shield_fake(&self, host: &str, https: bool) -> Option<lookalike::Verdict> {
        lookalike::check(host, https, &self.shield.known, true).filter(|v| v.level == Level::Danger)
    }

    /// `host` imita un sito conosciuto?
    pub(super) fn shield_danger(&self, host: &str) -> bool {
        let (host, _) = self.shield_host(&format!("https://{host}/"));
        self.feat.settings.fraud_shield
            && !self.feat.settings.trusted_sites.contains(&site(&host))
            && lookalike::check(&host, true, &self.shield.known, true)
                .is_some_and(|v| v.level == Level::Danger)
    }

    fn shield_cover(&mut self, tab: TabId, host: &str, v: &lookalike::Verdict) {
        tracing::info!("scudo: pagina coperta ({:?})", v.reasons);
        self.engine.set_editing(tab, false);
        self.shell.frauds.insert(
            tab,
            Fraud {
                host: lookalike::readable(host),
                raw: host.to_string(),
                real: v.real.clone().unwrap_or_default(),
                reasons: v.reasons.iter().map(|r| r.text().to_string()).collect(),
            },
        );
        self.ctx.request_repaint();
    }

    /// La pagina chiede una password: se il sito e' nuovo o in chiaro si avvisa.
    pub(super) fn shield_check(&mut self, tab: TabId) {
        self.shield_judge(tab, |_, _| {});
    }

    /// Come `shield_check`; `done` riceve `true` se la pagina e' stata segnalata, o se nel
    /// frattempo e' cambiata.
    pub(super) fn shield_judge(
        &mut self,
        tab: TabId,
        done: impl FnOnce(&mut Self, bool) + Send + 'static,
    ) {
        if !self.feat.settings.fraud_shield {
            return done(self, false);
        }
        self.shield_learn();
        let url = self.engine.url(tab).unwrap_or_default();
        if !crate::webapps::is_web(&url) {
            return done(self, false);
        }
        let (host, https) = self.shield_host(&url);
        let place = site(&host);
        if self.feat.settings.trusted_sites.contains(&place) {
            return done(self, false);
        }
        let real_place = if self.test.is_some() {
            host_of(&url)
        } else {
            place
        };
        self.query(
            move |db| {
                let old = db.history_count()? < ENOUGH_HISTORY
                    || db.history_knows(&real_place, storage::now_ms() - NOW_MS)?;
                Ok(old)
            },
            move |app, seen| {
                let flagged = app.shield_verdict(tab, &url, &host, https, seen);
                done(app, flagged);
            },
        );
    }

    fn shield_verdict(
        &mut self,
        tab: TabId,
        url: &str,
        host: &str,
        https: bool,
        seen: bool,
    ) -> bool {
        // nel frattempo la scheda puo' essere andata altrove
        if self.engine.url(tab).ok().as_deref().map(host_of) != Some(host_of(url)) {
            return true;
        }
        let Some(v) = lookalike::check(host, https, &self.shield.known, seen) else {
            return false;
        };
        let shown = lookalike::readable(host);
        let place = site(host);
        if v.level == Level::Danger {
            self.shield_cover(tab, host, &v);
            return true;
        }
        // un solo avviso alla volta, con il motivo piu' serio per primo
        let text = v.reasons.iter().map(Reason::text).collect::<Vec<_>>();
        self.shell.info_bar(InfoBar::new(
            &format!("shield{tab}"),
            &format!(
                "{shown}: {} Controlla l'indirizzo prima di scrivere.",
                text.join(" ")
            ),
            &[(
                "E' il sito giusto",
                Action::cmd("shield_trust", format!("{tab}\t{place}")),
            )],
        ));
        true
    }

    /// La scheda ha cambiato pagina: il giudizio di prima non vale piu'.
    pub(super) fn shield_clear(&mut self, tab: TabId) {
        self.shell.frauds.remove(&tab);
        self.shell.close_info_bar(&format!("shield{tab}"));
    }

    /// Finestra chiesta da una pagina senza un gesto della persona: un avviso solo per scheda,
    /// cosi' una raffica non produce nulla.
    pub(super) fn popup_blocked(&mut self, tab: TabId, url: &str) {
        let Some(from) = self.model.tab(tab).map(|t| host_of(&t.url)) else {
            return;
        };
        if !crate::webapps::is_web(url) || !self.visible_ids().contains(&tab) {
            return;
        }
        let shown = |h: &str| ui::safe_text::elide_start(&ui::safe_text::clean(h), 40);
        let arg = format!("{tab}\t{from}\t{url}");
        self.shell.info_bar(ui::shell::InfoBar::new(
            &format!("popup{tab}"),
            &format!(
                "{} voleva aprire una finestra: {}",
                shown(&from),
                shown(&host_of(url))
            ),
            &[
                ("Apri", Action::cmd("shield_popup", &arg)),
                ("Consenti sempre", Action::cmd("shield_popups", &arg)),
            ],
        ));
    }

    pub(super) fn shield_command(&mut self, name: &str, arg: &str) {
        let (tab, rest) = arg.split_once('\t').unwrap_or((arg, ""));
        let tab: TabId = tab.parse().unwrap_or(0);
        match name {
            // il sito approvato non si controlla piu'
            "shield_trust" => {
                let place = if rest.is_empty() {
                    self.shell.frauds.get(&tab).map(|f| site(&f.raw))
                } else {
                    Some(rest.to_string())
                };
                let list = &mut self.feat.settings.trusted_sites;
                if let Some(p) = place.filter(|p| !p.is_empty() && !list.contains(p)) {
                    list.push(p);
                    self.feat.save();
                    self.refresh_settings_view();
                }
                self.shield_clear(tab);
                // la persona si fida: gli accessi rimasti in sospeso si possono compilare
                self.autofill_left(tab);
                self.autofill_page(tab);
            }
            "shield_back" => {
                self.shield_clear(tab);
                // l'ultima pagina di un altro sito, dalla cronologia di Chrust: quella del motore un
                // istante dopo l'arrivo puo' non essere aggiornata, e il sito puo' riempirla di
                // voci sue per non lasciar uscire
                let before = self.model.tab(tab).and_then(|t| {
                    let fake = |url: &str| {
                        let (host, https) = self.shield_host(url);
                        self.shield_fake(&host, https).is_some()
                    };
                    page_before(&t.nav_history, t.nav_idx, &t.url, fake)
                });
                if let Some(url) = before {
                    self.navigate_tab(tab, &url);
                } else {
                    // nessuna pagina prima: al suo posto una scheda nuova
                    self.open_url(NEWTAB_URL, false);
                    self.close_tab(tab);
                }
            }
            "shield_real" => {
                let real = self.shell.frauds.get(&tab).map(|f| f.real.clone());
                if let Some(r) = real.filter(|r| !r.is_empty()) {
                    self.shield_clear(tab);
                    self.open_from(tab, &format!("https://{r}/"), false);
                    self.close_tab(tab);
                }
            }
            "shield_popups" | "shield_popup" => {
                // "scheda\thost\tindirizzo": la finestra bloccata si apre con la stessa
                // identita' della scheda che l'ha chiesta
                let mut parts = arg.splitn(3, '\t');
                let tab: TabId = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0);
                let place = site(parts.next().unwrap_or(""));
                let url = parts.next().unwrap_or("").to_string();
                if name == "shield_popups" && !place.is_empty() {
                    // da ora il sito puo' aprire finestre da solo
                    let list = &mut self.feat.settings.popup_sites;
                    if !list.contains(&place) {
                        list.push(place);
                    }
                    self.engine.set_popup_sites(list);
                    self.feat.save();
                    self.refresh_settings_view();
                }
                if crate::webapps::is_web(&url) && self.model.tab(tab).is_some() {
                    self.open_from(tab, &url, false);
                }
            }
            "shield_popups_forget" => {
                self.feat.settings.popup_sites.clear();
                self.engine.set_popup_sites(&[]);
                self.feat.save();
                self.refresh_settings_view();
                self.shell.notice = Some("I popup sono di nuovo bloccati ovunque".into());
            }
            "shield_forget" => {
                self.feat.settings.trusted_sites.clear();
                self.feat.save();
                self.refresh_settings_view();
                self.shell.notice = Some("Siti approvati dimenticati".into());
            }
            _ => {}
        }
    }
}
