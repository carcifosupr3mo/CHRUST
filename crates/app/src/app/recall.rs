//! Memoria personale del web: ritrovare una pagina ricordando di cosa parlava.
//!
//! Spenta finche' l'utente non la accende dalla sua pagina, dopo la spiegazione. Il testo
//! principale delle pagine lette entra in `memoria.db` su un thread dedicato; niente lascia il PC.

use super::BrowserApp;
use super::tools::when;
use crate::features::host_of;
use crossbeam_channel::{Sender, unbounded};
use engine::TabId;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};
use storage::{Memory, MemoryHit, MemoryStats, now_ms};
use ui::Action;
use ui::model::Tool;
use ui::sheet::{Button, Card, Field, Part, Row, Sheet, Tone};

/// Tempo passato su una pagina prima che valga la pena ricordarla.
const READ_TIME: Duration = Duration::from_secs(8);
const DAY_MS: i64 = 24 * 3_600_000;
pub(super) const RESULTS: usize = 40;

/// Siti mai ricordati: posta, banche e pagamenti, archivi di password, sanita'.
const NEVER: [&str; 30] = [
    "mail.google.com",
    "outlook.live.com",
    "outlook.office.com",
    "outlook.office365.com",
    "mail.yahoo.com",
    "mail.proton.me",
    "webmail.aruba.it",
    "mail.libero.it",
    "mail.tiscali.it",
    "web.whatsapp.com",
    "web.telegram.org",
    "messenger.com",
    "teams.microsoft.com",
    "app.slack.com",
    "discord.com",
    "paypal.com",
    "stripe.com",
    "satispay.com",
    "nexi.it",
    "postepay.it",
    "revolut.com",
    "wise.com",
    "accounts.google.com",
    "login.microsoftonline.com",
    "login.live.com",
    "bitwarden.com",
    "1password.com",
    "lastpass.com",
    "fascicolosanitario.gov.it",
    "inps.it",
];

/// Parole che nel nome del sito indicano posta o banca.
const NEVER_WORDS: [&str; 14] = [
    "webmail",
    "bank",
    "banca",
    "banco",
    "credit",
    "poste",
    "unicredit",
    "intesasanpaolo",
    "fineco",
    "raiffeisen",
    "postfinance",
    "assicura",
    "insurance",
    "wallet",
];

fn matches_domain(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|h| h.ends_with('.'))
}

/// Motivo per cui un sito non entra mai nella memoria, indipendentemente dal contenuto.
pub(super) fn excluded(url: &str, own: &[String]) -> Option<&'static str> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Some("non e' una pagina web");
    }
    let host = host_of(url);
    let bare = host.trim_start_matches("www.");
    if host.is_empty()
        || !host.contains('.')
        || host.ends_with(".local")
        || host.parse::<std::net::IpAddr>().is_ok()
    {
        return Some("rete interna");
    }
    if own.iter().any(|d| matches_domain(&host, d)) {
        return Some("escluso da te");
    }
    if bare.starts_with("mail.")
        || NEVER.iter().any(|d| matches_domain(&host, d))
        || NEVER_WORDS.iter().any(|w| bare.contains(w))
    {
        return Some("posta, banca o accesso");
    }
    let path = url.to_ascii_lowercase();
    if ["login", "signin", "checkout", "password", "oauth", "/cart"]
        .iter()
        .any(|w| path.contains(w))
    {
        return Some("pagina di accesso o acquisto");
    }
    None
}

/// Testo principale della pagina; `null` se contiene campi password o di pagamento.
const READ_PAGE: &str = r"(function(){
if(window.__chrustState&&window.__chrustState().sensitive)return null;
if(document.querySelector('input[type=password],[autocomplete*=cc-],[autocomplete*=one-time]'))return null;
var root=document.querySelector('article')||document.querySelector('main,[role=main]');
var text=root?root.innerText:'';
if(text.length<400&&document.body)text=document.body.innerText;
return {url:location.href,title:document.title,text:text.replace(/[ \t]+/g,' ').replace(/\n\s*\n+/g,'\n').slice(0,40000)}})()";

type Job = Box<dyn FnOnce(&mut Memory) + Send>;

/// Stato della memoria: il database vive sul suo thread solo quando serve.
pub(crate) struct Recall {
    tx: Option<Sender<Job>>,
    /// Scheda in lettura: indirizzo e da quando.
    reading: Option<(TabId, String, Instant)>,
    /// Pagine gia' ricordate in questa sessione.
    done: HashMap<String, i64>,
    query: String,
    pub(crate) hits: Vec<MemoryHit>,
    pub(crate) stats: MemoryStats,
    /// Tempo di lettura richiesto (il selftest lo accorcia).
    pub(crate) read_time: Duration,
    /// Millisecondi dell'ultima ricerca.
    pub(crate) took_ms: u128,
    asked_at: Option<Instant>,
}

impl Default for Recall {
    fn default() -> Self {
        Self {
            tx: None,
            reading: None,
            done: HashMap::new(),
            query: String::new(),
            hits: Vec::new(),
            stats: MemoryStats::default(),
            read_time: READ_TIME,
            took_ms: 0,
            asked_at: None,
        }
    }
}

fn start(path: &Path) -> Option<Sender<Job>> {
    let mut m = match Memory::open(path) {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!("memoria personale: {e}");
            return None;
        }
    };
    let (tx, rx) = unbounded::<Job>();
    std::thread::Builder::new()
        .name("memoria".into())
        .spawn(move || {
            while let Ok(job) = rx.recv() {
                job(&mut m);
            }
        })
        .ok()?;
    Some(tx)
}

impl BrowserApp {
    fn memory_path(&self) -> std::path::PathBuf {
        self.paths.root().join("memoria.db")
    }

    /// Lavoro sul thread della memoria, con risposta su quello della finestra. Il database si
    /// apre al primo uso, e non viene creato se la memoria e' spenta e il file non c'e'.
    pub(super) fn with_memory<T: Send + 'static>(
        &mut self,
        ask: impl FnOnce(&mut Memory) -> storage::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        if self.recall.tx.is_none() {
            if !self.feat.settings.memory && !self.memory_path().exists() {
                return;
            }
            self.recall.tx = start(&self.memory_path());
        }
        let Some(tx) = &self.recall.tx else { return };
        let answer = self.answer();
        let _ = tx.send(Box::new(move |m| match ask(m) {
            Ok(r) => answer(Box::new(move |app: &mut Self| done(app, r))),
            Err(e) => tracing::warn!("memoria personale: {e}"),
        }));
    }

    /// Ogni pochi secondi: la pagina in primo piano e' stata letta abbastanza a lungo?
    pub(super) fn memory_tick(&mut self) {
        if !self.feat.settings.memory {
            return;
        }
        let Some(t) = self.model.active_tab() else {
            return;
        };
        let (id, url) = (t.id, t.url.clone());
        let ready = !t.is_native()
            && !t.is_temporary()
            && !t.loading
            && !t.crashed
            && !self.password_tab(id)
            && !self.window_hidden()
            && self.engine.has_tab(id);
        match &self.recall.reading {
            Some((i, u, since)) if *i == id && *u == url => {
                let fresh = self
                    .recall
                    .done
                    .get(&url)
                    .is_none_or(|t| now_ms() - t > DAY_MS);
                if ready && fresh && since.elapsed() >= self.recall.read_time {
                    self.recall.done.insert(url.clone(), now_ms());
                    if excluded(&url, &self.feat.settings.memory_excluded).is_none() {
                        let _ = self.engine.eval_cb(id, READ_PAGE, super::tools::TAG_MEMORY);
                    }
                }
            }
            _ => self.recall.reading = Some((id, url, Instant::now())),
        }
    }

    /// Risposta di `READ_PAGE`.
    pub(super) fn memory_page(&mut self, tab: TabId, json: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
            return;
        };
        let (Some(url), Some(text)) = (v["url"].as_str(), v["text"].as_str()) else {
            return;
        };
        // nel frattempo la scheda puo' essere cambiata, o la memoria spenta
        let still = self.feat.settings.memory
            && self
                .model
                .tab(tab)
                .is_some_and(|t| !t.is_temporary() && crate::snapshot::same_page(&t.url, url));
        if !still
            || text.trim().len() < 80
            || excluded(url, &self.feat.settings.memory_excluded).is_some()
        {
            return;
        }
        let url = url.split('#').next().unwrap_or(url).to_string();
        let title: String = v["title"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(300)
            .collect();
        let (host, text) = (host_of(&url), text.to_string());
        let max = i64::from(self.feat.settings.memory_mb) * 1024 * 1024;
        let oldest = now_ms() - i64::from(self.feat.settings.memory_days) * DAY_MS;
        self.with_memory(
            move |m| {
                m.remember(&url, &host, &title, &text, now_ms())?;
                m.prune(max, oldest)?;
                m.stats()
            },
            |app, stats| {
                app.recall.stats = stats;
                app.tool_changed(Tool::Memory);
            },
        );
    }

    pub(super) fn memory_opened(&mut self) {
        self.with_memory(
            |m| m.stats(),
            |app, stats| {
                app.recall.stats = stats;
                app.tool_changed(Tool::Memory);
            },
        );
    }

    fn memory_search(&mut self, query: &str) {
        self.recall.query = query.to_string();
        self.recall.asked_at = Some(Instant::now());
        let q = query.to_string();
        self.with_memory(
            move |m| Ok((m.search(&q, RESULTS)?, q)),
            |app, (hits, q)| {
                // risposta a una ricerca superata da quella nuova
                if q != app.recall.query {
                    return;
                }
                app.recall.hits = hits;
                app.recall.took_ms = app.recall.asked_at.map_or(0, |t| t.elapsed().as_millis());
                app.tool_changed(Tool::Memory);
            },
        );
    }

    /// Cancella dalla memoria cio' che si cancella dalla cronologia.
    pub(super) fn memory_forget_url(&mut self, url: &str) {
        let url = url.split('#').next().unwrap_or(url).to_string();
        self.recall.done.remove(&url);
        self.with_memory(move |m| m.forget_url(&url), |app, _| app.memory_opened());
    }

    pub(super) fn memory_clear(&mut self) {
        self.recall.done.clear();
        self.recall.hits.clear();
        self.with_memory(
            |m| m.forget_since(0),
            |app, _| {
                app.recall.stats = MemoryStats::default();
                app.tool_changed(Tool::Memory);
            },
        );
    }

    pub(super) fn memory_command(&mut self, name: &str, arg: &str) {
        match name {
            "memory_on" => {
                self.feat.settings.memory = true;
                self.feat.save();
                self.memory_opened();
            }
            "memory_off" => {
                self.feat.settings.memory = false;
                self.feat.save();
                self.recall.reading = None;
            }
            "memory_search" => self.memory_search(arg),
            "memory_forget" => {
                self.recall.hits.retain(|h| h.url != arg);
                self.memory_forget_url(arg);
            }
            "memory_exclude" => {
                let host = host_of(arg);
                let host = host.trim_start_matches("www.").to_string();
                let list = &mut self.feat.settings.memory_excluded;
                if !host.is_empty() && !list.contains(&host) {
                    list.push(host.clone());
                    self.feat.save();
                }
                self.recall
                    .hits
                    .retain(|h| !matches_domain(&host_of(&h.url), &host));
                self.with_memory(move |m| m.forget_host(&host), |app, _| app.memory_opened());
            }
            "memory_include" => {
                self.feat.settings.memory_excluded.retain(|d| d != arg);
                self.feat.save();
            }
            "memory_limits" => {
                let v: serde_json::Value = serde_json::from_str(arg).unwrap_or_default();
                let num = |k: &str| v[k].as_str().and_then(|s| s.trim().parse::<u32>().ok());
                let st = &mut self.feat.settings;
                if let Some(mb) = num("mb") {
                    st.memory_mb = mb.clamp(10, 2000);
                }
                if let Some(d) = num("days") {
                    st.memory_days = d.clamp(1, 3650);
                }
                self.feat.save();
                let max = i64::from(self.feat.settings.memory_mb) * 1024 * 1024;
                let oldest = now_ms() - i64::from(self.feat.settings.memory_days) * DAY_MS;
                self.with_memory(move |m| m.prune(max, oldest), |app, _| app.memory_opened());
            }
            "memory_clear" => self.memory_clear(),
            _ => {}
        }
        self.tool_changed(Tool::Memory);
    }

    // ---- pagina -------------------------------------------------------------------------

    pub(super) fn memory_sheet(&self) -> Sheet {
        let st = &self.feat.settings;
        let mut sheet = Sheet {
            intro: "Ritrova una pagina ricordando solo di cosa parlava.".into(),
            cards: Vec::new(),
        };
        if !st.memory {
            sheet.cards.push(
                Card::new("E' spenta: ecco cosa succede se la accendi", "")
                    .with(Part::Lines(vec![
                        (Tone::Plain, "Chrust conserva su questo PC il testo delle pagine che leggi per almeno 8 secondi, con indirizzo e data. Nulla viene inviato altrove.".into()),
                        (Tone::Plain, "Non entrano mai: schede temporanee, pagine con campi password o di pagamento, posta, chat, banche, pagine di accesso, reti interne e i siti che escludi tu.".into()),
                        (Tone::Warn, "L'archivio non e' cifrato: chi usa il tuo account Windows, o un programma avviato da te, puo' leggerlo.".into()),
                        (Tone::Plain, "Si cancella insieme alla cronologia, dopo la scadenza che scegli o con un clic qui.".into()),
                    ]))
                    .buttons(vec![
                        Button::cmd("Accendi la memoria", "memory_on", "").primary(),
                    ]),
            );
        }
        let has_data = self.recall.stats.pages > 0;
        if st.memory || has_data {
            let mut search = Card::new("Cerca", "").with(Part::Field(Field {
                id: "q".into(),
                hint: "Di cosa parlava? Per esempio: ricetta lievito madre".into(),
                value: self.recall.query.clone(),
                live: "memory_search".into(),
                ..Default::default()
            }));
            if !self.recall.query.trim().is_empty() {
                search = search.with(Part::Note(match self.recall.hits.len() {
                    0 => "Nessuna pagina trovata".into(),
                    1 => format!("1 pagina, {} ms", self.recall.took_ms),
                    n => format!("{n} pagine, {} ms", self.recall.took_ms),
                }));
            }
            for h in &self.recall.hits {
                let open = Action::Navigate {
                    input: h.url.clone(),
                    new_tab: true,
                    split: false,
                };
                let title = if h.title.is_empty() { &h.url } else { &h.title };
                search = search.with(Part::Separator).row(
                    Row::new(
                        title,
                        format!("{} · {}\n{}", host_of(&h.url), when(h.at), h.excerpt),
                    )
                    .open(open)
                    .button(Button::cmd("Dimentica", "memory_forget", h.url.clone()))
                    .button(
                        Button::cmd("Escludi il sito", "memory_exclude", h.url.clone())
                            .confirm("Escludere e dimenticare il sito?"),
                    ),
                );
            }
            sheet.cards.push(search);
        }
        if st.memory || has_data {
            let mb = self.recall.stats.text_bytes as f64 / 1_048_576.0;
            let mut options = Card::new(
                "Opzioni",
                &format!(
                    "{} pagine, {} MB di testo. Archivio non cifrato, solo su questo PC.",
                    self.recall.stats.pages,
                    format!("{mb:.1}").replace('.', ",")
                ),
            )
            .field(
                "mb",
                "Spazio massimo (MB di testo)",
                "",
                &st.memory_mb.to_string(),
            )
            .field(
                "days",
                "Giorni di conservazione",
                "",
                &st.memory_days.to_string(),
            )
            .buttons(vec![
                Button::cmd("Salva i limiti", "memory_limits", "").form(),
            ]);
            if !st.memory_excluded.is_empty() {
                options = options.with(Part::Note("Siti esclusi da te:".into()));
            }
            for d in &st.memory_excluded {
                options = options.row(Row::new(d, "").button(Button::cmd(
                    "Riammetti",
                    "memory_include",
                    d.clone(),
                )));
            }
            let mut buttons = vec![
                Button::cmd("Cancella tutta la memoria", "memory_clear", "")
                    .confirm("Cancellare tutte le pagine ricordate?"),
            ];
            if st.memory {
                buttons.insert(0, Button::cmd("Spegni la memoria", "memory_off", ""));
            }
            sheet
                .cards
                .push(options.with(Part::Separator).buttons(buttons));
        }
        sheet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_sites_are_never_remembered() {
        let own = vec!["miosito.example".to_string()];
        for url in [
            "https://mail.google.com/mail/u/0/",
            "https://www.paypal.com/it/home",
            "https://www.unicredit.it/",
            "https://online.bancaesempio.it/conti",
            "https://webmail.scuola.example/",
            "https://mail.azienda.example/",
            "https://miosito.example/a",
            "https://blog.miosito.example/a",
            "https://negozio.example/checkout/passo1",
            "https://sito.example/Login?next=/",
            "http://192.168.1.1/stato",
            "http://router/",
            "http://nas.local/",
            "chrust://history",
            "file:///C:/segreto.txt",
        ] {
            assert!(excluded(url, &own).is_some(), "{url}");
        }
        for url in [
            "https://it.wikipedia.org/wiki/Pane",
            "https://www.ilpost.it/2026/12/21/notizia/",
            "https://altromiosito.example/",
            "https://github.com/rust-lang/rust",
        ] {
            assert_eq!(excluded(url, &own), None, "{url}");
        }
    }
}
