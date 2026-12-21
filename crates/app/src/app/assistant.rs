//! Assistente locale: riassumere, fare domande, confrontare schede, cercare nella memoria.
//!
//! Il testo che il modello leggera' si vede prima di inviarlo. La risposta e' solo testo: non
//! contiene collegamenti cliccabili e nulla di cio' che scrive il modello viene eseguito.

use super::BrowserApp;
use super::tools::TAG_ASSISTANT;
use crate::features::host_of;
use engine::TabId;
use local_ai::{AiError, Endpoint, Source};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use ui::Action;
use ui::model::Tool;
use ui::sheet::{Button, Card, Field, Part, Row, Sheet, Tone};

/// Schede confrontabili insieme.
const MAX_COMPARE: usize = 5;

#[derive(Debug, Clone, PartialEq)]
enum Task {
    Page(String),
    Compare(String),
    Memory(String),
}

#[derive(Default)]
pub(crate) struct Assistant {
    server: Option<(Endpoint, String)>,
    models: Vec<String>,
    pub(crate) status: String,
    checking: bool,
    /// Cosa si sta per chiedere e con quali testi (ancora da confermare).
    pub(crate) pending: Option<(String, Vec<Source>)>,
    cite: bool,
    show_text: bool,
    /// Schede di cui si aspetta il testo.
    waiting: Vec<TabId>,
    collected: Vec<Source>,
    task: Option<Task>,
    refused: Option<String>,
    pub(crate) question: String,
    pub(crate) answer: String,
    /// Fonti dell'ultima risposta: (titolo, indirizzo).
    sources: Vec<(String, String)>,
    pub(crate) running: bool,
    cancel: Arc<AtomicBool>,
    /// Scheda mostrata nel pannello all'ultimo disegno.
    pub(super) seen_tab: Option<TabId>,
}

/// Testo visibile della pagina; `refused` se contiene campi password o di pagamento.
const READ_PAGE: &str = r"(function(){
if(document.querySelector('input[type=password],[autocomplete*=cc-],[autocomplete*=one-time]')||(window.__chrustState&&window.__chrustState().sensitive))
return {refused:true,title:document.title};
var root=document.querySelector('article')||document.querySelector('main,[role=main]');
var text=root?root.innerText:'';if(text.length<400&&document.body)text=document.body.innerText;
return {url:location.href,title:document.title,text:text.replace(/[ \t]+/g,' ').replace(/\n\s*\n+/g,'\n').slice(0,200000)}})()";

impl BrowserApp {
    // ---- collegamento -------------------------------------------------------------------

    pub(super) fn assistant_connect(&mut self) {
        if self.assistant.checking || !self.feat.settings.assistant {
            return;
        }
        self.assistant.checking = true;
        self.assistant.status = "Cerco un server locale...".into();
        let url = self.feat.settings.assistant_url.clone();
        self.later(
            "assistente-prova",
            move || {
                if url.trim().is_empty() {
                    return local_ai::detect()
                        .map(|(e, name, m)| (e, name.to_string(), m))
                        .ok_or(AiError::Offline);
                }
                let e = Endpoint::parse(&url)?;
                local_ai::models(&e).map(|m| (e, "server locale".to_string(), m))
            },
            |app, r| {
                app.assistant.checking = false;
                match r {
                    Ok((e, name, models)) => {
                        app.assistant.status = format!("Collegato a {name} ({})", e.url());
                        app.assistant.server = Some((e, name));
                        if !models.contains(&app.feat.settings.assistant_model) {
                            app.feat.settings.assistant_model = models[0].clone();
                            app.feat.save();
                        }
                        app.assistant.models = models;
                    }
                    Err(e) => {
                        app.assistant.server = None;
                        app.assistant.models.clear();
                        app.assistant.status = e.to_string();
                    }
                }
                app.tool_changed(Tool::Assistant);
            },
        );
        self.tool_changed(Tool::Assistant);
    }

    pub(super) fn assistant_opened(&mut self) {
        if self.assistant.server.is_none() {
            self.assistant_connect();
        }
    }

    // ---- raccolta dei testi --------------------------------------------------------------

    /// Scheda web a cui si riferisce "la pagina": quella attiva o, se l'assistente e' aperto a
    /// tutta pagina, l'ultima scheda web usata.
    fn assistant_page(&self) -> Option<TabId> {
        let web = |t: &&ui::model::TabModel| !t.is_native();
        self.model
            .active_tab()
            .filter(web)
            .or_else(|| {
                self.model
                    .tabs
                    .iter()
                    .filter(web)
                    .max_by_key(|t| t.last_used_ms)
            })
            .map(|t| t.id)
    }

    fn collect(&mut self, task: Task, tabs: Vec<TabId>) {
        self.assistant.collected.clear();
        self.assistant.pending = None;
        self.assistant.refused = None;
        self.assistant.waiting.clear();
        for id in tabs {
            let Some(t) = self.model.tab(id) else {
                continue;
            };
            let name: String = t.display_title().chars().take(60).collect();
            let why = if t.is_temporary() {
                Some("e' una scheda temporanea")
            } else if self.password_tab(id) {
                Some("contiene un campo password")
            } else if t.is_native() {
                Some("non e' una pagina web")
            } else if !self.engine.has_tab(id) {
                Some("e' ibernata: aprila e riprova")
            } else {
                None
            };
            match why {
                Some(w) => self.assistant.refused = Some(format!("«{name}» non viene letta: {w}.")),
                None if self.engine.eval_cb(id, READ_PAGE, TAG_ASSISTANT).is_ok() => {
                    self.assistant.waiting.push(id);
                }
                None => {}
            }
        }
        self.assistant.task = Some(task);
        if self.assistant.waiting.is_empty() {
            self.assistant.task = None;
        }
        self.tool_changed(Tool::Assistant);
    }

    /// Risposta di `READ_PAGE`.
    pub(super) fn assistant_text(&mut self, tab: TabId, json: &str) {
        let a = &mut self.assistant;
        let Some(i) = a.waiting.iter().position(|w| *w == tab) else {
            return;
        };
        a.waiting.remove(i);
        let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        let title = v["title"].as_str().unwrap_or("").to_string();
        if v["refused"] == true {
            a.refused = Some(format!(
                "«{title}» non viene letta: contiene campi password o di pagamento."
            ));
        } else if let Some(text) = v["text"].as_str().filter(|t| !t.trim().is_empty()) {
            a.collected.push(Source {
                title,
                url: v["url"].as_str().unwrap_or("").to_string(),
                text: text.to_string(),
            });
        }
        if a.waiting.is_empty() {
            let sources = std::mem::take(&mut a.collected);
            match a.task.take() {
                Some(Task::Page(q) | Task::Compare(q)) if !sources.is_empty() => {
                    self.ready(q, sources, false);
                }
                _ => {}
            }
        }
        self.tool_changed(Tool::Assistant);
    }

    /// Testi pronti: si mostrano; partono solo con la conferma (o se l'utente l'ha tolta).
    fn ready(&mut self, question: String, mut sources: Vec<Source>, cite: bool) {
        let budget = self.feat.settings.assistant_chars as usize / sources.len().max(1);
        for s in &mut sources {
            s.text = local_ai::clean(&s.text).chars().take(budget).collect();
        }
        self.assistant.cite = cite;
        self.assistant.show_text = false;
        self.assistant.pending = Some((question, sources));
        if !self.feat.settings.assistant_confirm {
            self.assistant_send();
        }
    }

    fn ask_memory(&mut self, q: String) {
        if !self.feat.settings.memory {
            self.assistant.refused =
                Some("La memoria personale e' spenta: accendila dalla sua pagina.".into());
            return;
        }
        self.assistant.task = Some(Task::Memory(q.clone()));
        let words = q.clone();
        self.with_memory(
            move |m| {
                let hits = m.search(&words, 5)?;
                let mut out = Vec::new();
                for h in hits {
                    out.push(Source {
                        title: h.title,
                        url: h.url,
                        text: m.text(h.id)?.unwrap_or_default(),
                    });
                }
                Ok(out)
            },
            move |app, sources| {
                app.assistant.task = None;
                if sources.is_empty() {
                    app.assistant.refused =
                        Some("Nella memoria personale non c'e' nulla su questo.".into());
                } else {
                    app.ready(q, sources, true);
                }
                app.tool_changed(Tool::Assistant);
            },
        );
    }

    // ---- domanda e risposta --------------------------------------------------------------

    fn assistant_send(&mut self) {
        let Some((question, sources)) = self.assistant.pending.take() else {
            return;
        };
        let Some((endpoint, _)) = self.assistant.server.clone() else {
            self.assistant.refused = Some("Nessun modello collegato.".into());
            self.assistant.pending = Some((question, sources));
            return;
        };
        let model = self.feat.settings.assistant_model.clone();
        let messages = local_ai::messages(&question, &sources, self.assistant.cite);
        let cancel = Arc::new(AtomicBool::new(false));
        let a = &mut self.assistant;
        a.cancel = cancel.clone();
        a.question = question;
        a.answer.clear();
        a.sources = sources
            .iter()
            .map(|s| (s.title.clone(), s.url.clone()))
            .collect();
        a.running = true;
        let answer = self.answer();
        let mine = self.assistant.cancel.clone();
        let spawned = std::thread::Builder::new()
            .name("assistente".into())
            .spawn(move || {
                let mut buffer = String::new();
                let mut last = Instant::now();
                let deliver = |text: String| {
                    let mine = mine.clone();
                    answer(Box::new(move |app: &mut Self| {
                        // una domanda nuova ha gia' sostituito questa
                        if Arc::ptr_eq(&app.assistant.cancel, &mine) {
                            app.assistant.answer.push_str(&text);
                            app.tool_changed(Tool::Assistant);
                        }
                    }));
                };
                let r = local_ai::ask(&endpoint, &model, &messages, &cancel, |t| {
                    buffer.push_str(t);
                    if last.elapsed() > Duration::from_millis(80) {
                        last = Instant::now();
                        deliver(std::mem::take(&mut buffer));
                    }
                });
                deliver(buffer);
                let mine = mine.clone();
                answer(Box::new(move |app: &mut Self| {
                    if !Arc::ptr_eq(&app.assistant.cancel, &mine) {
                        return;
                    }
                    app.assistant.running = false;
                    if let Err(e) = r {
                        app.assistant.answer.push_str(&format!("\n({e})"));
                        if e == AiError::Offline {
                            app.assistant.server = None;
                            app.assistant.status = e.to_string();
                        }
                    }
                    app.tool_changed(Tool::Assistant);
                }));
            });
        if spawned.is_err() {
            self.assistant.running = false;
        }
    }

    pub(super) fn assistant_command(&mut self, name: &str, arg: &str) {
        let v: serde_json::Value = serde_json::from_str(arg).unwrap_or_default();
        let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        self.assistant.refused = None;
        match name {
            "ai_enabled" => {
                self.feat.settings.assistant = arg == "true";
                self.feat.save();
                if arg == "true" {
                    self.assistant_connect();
                } else {
                    self.assistant.cancel.store(true, Ordering::Relaxed);
                    self.assistant.server = None;
                    self.assistant.pending = None;
                }
            }
            "ai_confirm" => {
                self.feat.settings.assistant_confirm = arg == "true";
                self.feat.save();
            }
            "ai_connect" => {
                let url = text("url");
                if !url.is_empty()
                    && let Err(e) = Endpoint::parse(&url)
                {
                    self.assistant.status = e.to_string();
                } else {
                    self.feat.settings.assistant_url = url;
                    if !text("model").is_empty() {
                        self.feat.settings.assistant_model = text("model");
                    }
                    if let Ok(n) = text("chars").parse::<u32>() {
                        self.feat.settings.assistant_chars = n.clamp(2000, 200_000);
                    }
                    self.feat.save();
                    self.assistant_connect();
                }
            }
            "ai_summary" => {
                if let Some(id) = self.assistant_page() {
                    let q = "Riassumi il documento in massimo 6 punti, poi scrivi in una riga la conclusione.";
                    self.collect(Task::Page(q.into()), vec![id]);
                }
            }
            "ai_ask" => {
                let q = text("question");
                match (q.is_empty(), self.assistant_page()) {
                    (false, Some(id)) => self.collect(Task::Page(q), vec![id]),
                    (true, _) => self.assistant.refused = Some("Scrivi una domanda.".into()),
                    _ => self.assistant.refused = Some("Apri prima una pagina.".into()),
                }
            }
            "ai_memory" => {
                let q = text("question");
                if q.is_empty() {
                    self.assistant.refused = Some("Scrivi una domanda.".into());
                } else {
                    self.ask_memory(q);
                }
            }
            "ai_compare" => {
                let ids: Vec<TabId> = self
                    .model
                    .tabs
                    .iter()
                    .filter(|t| v[format!("tab{}", t.id)] == "true")
                    .map(|t| t.id)
                    .take(MAX_COMPARE)
                    .collect();
                if ids.len() < 2 {
                    self.assistant.refused = Some("Scegli almeno due schede.".into());
                } else {
                    let q = match text("question") {
                        q if q.is_empty() => "Confronta i documenti: cosa hanno in comune, in cosa differiscono, quale conviene leggere e perche'.".into(),
                        q => q,
                    };
                    self.collect(Task::Compare(q), ids);
                }
            }
            "ai_show" => self.assistant.show_text = !self.assistant.show_text,
            "ai_send" => self.assistant_send(),
            "ai_drop" => self.assistant.pending = None,
            "ai_stop" => self.assistant.cancel.store(true, Ordering::Relaxed),
            _ => {}
        }
        self.tool_changed(Tool::Assistant);
    }

    // ---- pagina e pannello ---------------------------------------------------------------

    pub(super) fn assistant_sheet(&self) -> Sheet {
        let a = &self.assistant;
        let st = &self.feat.settings;
        let mut sheet = Sheet {
            intro: "Un modello sul tuo PC legge le pagine per te. Il testo non esce dal computer; l'assistente risponde soltanto, non clicca e non compila nulla.".into(),
            cards: Vec::new(),
        };
        if !st.assistant {
            sheet.cards.push(Card::new("Assistente spento", "").toggle(
                "ai_enabled",
                "Assistente locale",
                "Serve un programma come Ollama o LM Studio in esecuzione su questo PC",
                false,
            ));
            return sheet;
        }
        if a.server.is_none() {
            sheet.cards.push(
                Card::new("Collega un modello", &a.status)
                    .with(Part::Note(
                        "Avvia Ollama, LM Studio o un server compatibile OpenAI con almeno un modello, poi premi Cerca. Sono ammessi solo indirizzi di questo PC.".into(),
                    ))
                    .buttons(vec![Button::cmd("Cerca", "ai_connect", "").form().primary()]),
            );
        } else {
            let page = self
                .assistant_page()
                .and_then(|id| self.model.tab(id))
                .map(|t| t.display_title().chars().take(60).collect::<String>());
            let mut ask = Card::new("Chiedi", page.as_deref().unwrap_or("Nessuna pagina aperta"))
                .with(Part::Field(Field {
                    id: "question".into(),
                    hint: "Domanda sulla pagina o sulla memoria".into(),
                    lines: 2,
                    ..Default::default()
                }))
                .buttons(vec![
                    Button::cmd("Riassumi la pagina", "ai_summary", "").primary(),
                    Button::cmd("Chiedi alla pagina", "ai_ask", "").form(),
                    Button::cmd("Cerca nella memoria", "ai_memory", "").form(),
                ]);
            if let Some(r) = &a.refused {
                ask = ask.with(Part::Lines(vec![(Tone::Warn, r.clone())]));
            }
            sheet.cards.push(ask);
        }
        if let Some((q, sources)) = &a.pending {
            let total: usize = sources.iter().map(|s| s.text.chars().count()).sum();
            let mut card = Card::new(
                "Ecco cosa leggera' il modello",
                &format!("{total} caratteri. Domanda: {q}"),
            );
            for s in sources {
                card = card.row(Row::new(
                    &s.title,
                    format!("{} · {} caratteri", host_of(&s.url), s.text.chars().count()),
                ));
                if a.show_text {
                    card = card.with(Part::Note(s.text.chars().take(6000).collect()));
                }
            }
            sheet.cards.push(card.buttons(vec![
                Button::cmd("Invia al modello", "ai_send", "").primary(),
                Button::cmd(
                    if a.show_text {
                        "Nascondi il testo"
                    } else {
                        "Mostra il testo"
                    },
                    "ai_show",
                    "",
                ),
                Button::cmd("Annulla", "ai_drop", ""),
            ]));
        }
        if a.running || !a.answer.is_empty() {
            let mut card = Card::new(
                if a.running { "Risposta..." } else { "Risposta" },
                &a.question,
            )
            .with(Part::Text(a.answer.trim().to_string()));
            if a.running {
                card = card.buttons(vec![Button::cmd("Ferma", "ai_stop", "")]);
            } else {
                card = card.buttons(vec![Button::act(
                    "Copia",
                    Action::CopyText(a.answer.clone()),
                )]);
            }
            if !a.sources.is_empty() {
                card = card.with(Part::Separator).with(Part::Note("Fonti".into()));
            }
            for (i, (title, url)) in a.sources.iter().enumerate() {
                card = card.row(Row::new(format!("[{}] {title}", i + 1), host_of(url)).open(
                    Action::Navigate {
                        input: url.clone(),
                        new_tab: true,
                        split: false,
                    },
                ));
            }
            sheet.cards.push(card.with(Part::Note(
                "Un modello puo' sbagliare: controlla le fonti prima di fidarti.".into(),
            )));
        }
        if a.server.is_some() {
            let mut card = Card::new(
                "Confronta schede",
                "Scegli da due a cinque schede aperte; la domanda qui sopra e' facoltativa.",
            );
            for t in self
                .model
                .tabs
                .iter()
                .filter(|t| !t.is_native() && !t.is_temporary() && self.engine.has_tab(t.id))
            {
                card = card.with(Part::Check {
                    id: format!("tab{}", t.id),
                    label: t.display_title().chars().take(60).collect(),
                    on: false,
                });
            }
            sheet
                .cards
                .push(card.buttons(vec![Button::cmd("Confronta", "ai_compare", "").form()]));
        }
        let mut options = Card::new("Modello e opzioni", &a.status).field(
            "url",
            "Indirizzo del server (vuoto = cerca da solo)",
            "http://127.0.0.1:11434",
            &st.assistant_url,
        );
        if !a.models.is_empty() {
            options = options.with(Part::Choice {
                id: "model".into(),
                label: "Modello".into(),
                options: a.models.iter().map(|m| (m.clone(), m.clone())).collect(),
                value: st.assistant_model.clone(),
            });
        }
        sheet.cards.push(
            options
                .field(
                    "chars",
                    "Testo massimo per domanda (caratteri)",
                    "24000",
                    &st.assistant_chars.to_string(),
                )
                .buttons(vec![Button::cmd("Salva e prova", "ai_connect", "").form()])
                .toggle(
                    "ai_confirm",
                    "Mostra il testo prima di inviarlo",
                    "Spento: parte subito, ma le fonti restano visibili",
                    st.assistant_confirm,
                )
                .toggle("ai_enabled", "Assistente locale", "", true),
        );
        sheet
    }
}
