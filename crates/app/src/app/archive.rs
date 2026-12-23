//! Archivio offline e modalita' lettura.
//!
//! Una pagina salvata e' una copia MHTML completa (`archive\<uid>.mhtml`) piu' il suo testo nel
//! database. La copia si apre in un profilo usa e getta, senza script e senza rete; il testo si
//! legge con la pagina nativa `chrust://lettura/<uid>`.

use super::BrowserApp;
use super::tools::when;
use crate::features::host_of;
use crate::textdiff::{self, Change};
use common::paths::AppPaths;
use engine::TabId;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use storage::{ArchiveDoc, ArchiveRow, now_ms};
use ui::Action;
use ui::model::{COPY_URL, READER_URL, Tool};
use ui::reader::Doc;
use ui::sheet::{Button, Card, Field, Part, Row, Sheet, Tone};

pub(super) const TAG_TEXT: u64 = 9_130;
pub(super) const TAG_COPY: u64 = 9_131;
pub(super) const TAG_READ: u64 = 9_132;
/// Copia piu' grande accettata (la risposta e' testo JSON).
const MAX_COPY: usize = 96 * 1024 * 1024;
const LISTED: usize = 60;
/// Righe mostrate in un confronto.
const DIFF_LINES: usize = 400;

/// Testo principale della pagina, un tipo e un paragrafo alla volta. Niente valori dei campi.
const READ_JS: &str = r#"(()=>{
// alcuni siti copiano la password scritta nell'attributo `value`: per il tempo della copia si toglie
if(!window.__chrustHold){const h=[...document.querySelectorAll('input[value]')].filter(e=>e.type==='password'||/cc-|one-time/.test(e.autocomplete||'')||(window.__chrustPw&&window.__chrustPw(e))).map(e=>[e,e.getAttribute('value')]);
h.forEach(([e])=>e.removeAttribute('value'));window.__chrustHold=h;setTimeout(()=>{(window.__chrustHold||[]).forEach(([e,v])=>e.setAttribute('value',v));window.__chrustHold=null},6000)}
const KIND={H1:'1',H2:'2',H3:'3',H4:'3',H5:'3',H6:'3',P:'p',LI:'l',BLOCKQUOTE:'q',PRE:'c',FIGCAPTION:'q',DT:'3',DD:'p',TD:'p',TH:'3'};
const SKIP='nav,aside,footer,script,style,noscript,template,form,button,select,textarea,svg,[role=navigation],[role=banner],[role=complementary],[aria-hidden=true],[hidden]';
const seen=e=>!e.checkVisibility||e.checkVisibility();
const len=e=>(e.innerText||'').trim().length;
let root=[...document.querySelectorAll('article')].sort((a,b)=>len(b)-len(a))[0];
if(!root||len(root)<400)root=document.querySelector('main,[role=main]')||root;
if(!root||len(root)<400){
const score=new Map();
for(const p of [...document.querySelectorAll('p,pre,blockquote')].slice(0,4000)){
if(p.closest(SKIP)||!seen(p))continue;const n=len(p);if(n<25)continue;
let e=p.parentElement;for(let k=1;e&&k<=4;k*=2,e=e.parentElement)score.set(e,(score.get(e)||0)+n/k)}
const best=[...score].sort((a,b)=>b[1]-a[1])[0];
if(best&&len(best[0])>=400)root=best[0];else root=document.body}
const out=[],kinds=[];let total=0;
const add=(k,t)=>{t=t.replace(/\r/g,'').replace(/[ \t\u00a0]+/g,' ').replace(/ ?\n ?/g,'\n').replace(/\n\n+/g,'\n').trim();
if(!t||total>400000)return;if(k==='l')t='\u2022 '+t;total+=t.length;out.push(t);kinds.push(k)};
const inner=e=>[...e.children].some(c=>KIND[c.tagName]||c.querySelector('h1,h2,h3,h4,h5,h6,p,li,blockquote,pre'));
const walk=e=>{for(const n of e.childNodes){
if(n.nodeType===3){const t=n.nodeValue.trim();if(t.length>1)add('p',t);continue}
if(n.nodeType!==1||n.matches(SKIP)||!seen(n))continue;
const k=KIND[n.tagName];
if(k==='c'){add('c',n.innerText);continue}
if(inner(n)){walk(n);continue}
add(k||'p',n.innerText||'')}};
if(root)walk(root);
const meta=n=>document.querySelector(`meta[property="${n}"]`)?.content;
return JSON.stringify({url:location.href,title:(meta('og:title')||document.title||'').slice(0,300),text:out.join('\n\n'),kinds:kinds.join('')})})()"#;

/// Attesa prima di ripetere la richiesta: a pagina appena aperta il motore a volte la perde.
const PATIENCE: Duration = Duration::from_secs(5);

struct Half {
    /// Indirizzo della scheda al momento della richiesta: quello noto a Chrust, mai quello che
    /// la pagina dichiara di avere.
    url: String,
    asked: Instant,
    again: bool,
    text: Option<String>,
    copy: Option<Result<String, String>>,
    /// Evidenziazioni messe prima di salvare.
    marks: Vec<(usize, usize)>,
}

#[derive(Default)]
pub(crate) struct Archive {
    pub(crate) list: Vec<ArchiveRow>,
    total: (i64, i64),
    query: String,
    pub(crate) error: String,
    /// Salvataggi in corso, per scheda.
    saving: HashMap<TabId, Half>,
    /// Confronto mostrato nella pagina: (titolo, righe).
    pub(crate) diff: Option<(String, Vec<(Tone, String)>)>,
    /// Letture di pagine non salvate: numero progressivo e scheda di partenza.
    live: u64,
    live_tab: HashMap<String, TabId>,
    /// Letture chieste e non ancora arrivate: scheda e indirizzo che aveva.
    live_asked: HashMap<TabId, String>,
    loading: Option<String>,
}

/// Cio' che la pagina ha risposto a `READ_JS`.
pub(crate) struct Read {
    pub url: String,
    pub title: String,
    pub text: String,
    pub kinds: String,
}

/// Risposta di `Runtime.evaluate`: un testo JSON dentro JSON. Tipi e paragrafi devono tornare.
pub(crate) fn parse_read(reply: &str) -> Option<Read> {
    let v: Value = serde_json::from_str(reply).ok()?;
    let v: Value = serde_json::from_str(v["result"]["value"].as_str()?).ok()?;
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let r = Read {
        url: s("url"),
        title: s("title").split_whitespace().collect::<Vec<_>>().join(" "),
        text: s("text"),
        kinds: s("kinds"),
    };
    let ok = r.kinds.bytes().all(|b| b"123plqc".contains(&b))
        && r.text.split("\n\n").count() == r.kinds.len()
        && !r.text.is_empty();
    ok.then_some(r)
}

fn valid_uid(uid: &str) -> bool {
    !uid.is_empty() && uid.len() <= 40 && uid.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Copia completa della pagina `uid`; mai fuori dalla cartella.
pub(crate) fn copy_file(paths: &AppPaths, uid: &str) -> Option<PathBuf> {
    valid_uid(uid).then(|| paths.root().join("archive").join(format!("{uid}.mhtml")))
}

fn marks_of(json: &str) -> Vec<(usize, usize)> {
    serde_json::from_str(json).unwrap_or_default()
}

pub(super) fn mb(bytes: i64) -> String {
    if bytes < 1024 * 1024 {
        format!("{} KB", (bytes + 1023) / 1024)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0).replace('.', ",")
    }
}

/// Indirizzo senza frammento: due versioni della stessa pagina.
fn page_of(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

impl BrowserApp {
    pub(super) fn archive_command(&mut self, name: &str, arg: &str) {
        self.archive.error.clear();
        match name {
            "archive_enabled" => {
                self.feat.settings.archive = arg == "true";
                self.feat.save();
                self.refresh_settings_view();
            }
            "archive_save" => {
                let tab = self.focused_tab();
                self.archive_save(tab, Vec::new());
            }
            "archive_live" => self.read_live(),
            "archive_keep" => self.archive_keep(arg, Vec::new()),
            "archive_open" => {
                if copy_file(&self.paths, arg).is_some_and(|f| f.is_file()) {
                    self.open_url(&format!("{COPY_URL}{arg}"), false);
                } else {
                    self.archive.error = "La copia completa non c'e': resta il testo".into();
                }
            }
            "archive_read" => {
                let (uid, find) = arg.split_once('\t').unwrap_or((arg, ""));
                if valid_uid(uid) {
                    self.shell.reader.find = Some(find.to_string()).filter(|f| !f.is_empty());
                    self.open_url(&format!("{READER_URL}{uid}"), false);
                }
            }
            "archive_file" => {
                if let Some(f) = copy_file(&self.paths, arg) {
                    self.apply(Action::DownloadReveal(f.display().to_string()));
                }
            }
            "archive_delete" => self.archive_delete(arg),
            "archive_search" => {
                self.archive.query = arg.to_string();
                self.archive_reload();
                return;
            }
            "archive_compare" => self.archive_compare(arg),
            "archive_compare_close" => self.archive.diff = None,
            "archive_mark" => self.archive_mark(arg),
            _ => {}
        }
        self.tool_changed(Tool::Archive);
    }

    // ---- salvataggio -------------------------------------------------------------------------

    /// Salva la pagina della scheda: testo e copia completa, chiesti insieme al motore.
    pub(crate) fn archive_save(&mut self, tab: TabId, marks: Vec<(usize, usize)>) {
        if !self.feat.settings.archive {
            self.shell.notice = Some("L'archivio e' spento: si accende da chrust://archive".into());
            return;
        }
        let web = self
            .model
            .tab(tab)
            .is_some_and(|t| !t.is_native() && crate::webapps::is_web(&t.url));
        if !web || !self.engine.has_tab(tab) {
            self.shell.notice = Some("Apri prima la pagina web da salvare".into());
            return;
        }
        if self.archive.saving.contains_key(&tab) {
            return;
        }
        let url = self.tab_address(tab).unwrap_or_default();
        self.archive.saving.insert(
            tab,
            Half {
                url,
                asked: Instant::now(),
                again: false,
                text: None,
                copy: None,
                marks,
            },
        );
        self.ask_page(tab);
    }

    /// Salvataggi senza risposta: si chiede un'altra volta, poi si rinuncia dicendolo.
    pub(super) fn archive_tick(&mut self) {
        if self.archive.saving.is_empty() {
            return;
        }
        self.ctx.request_repaint_after(PATIENCE / 4);
        let late: Vec<TabId> = self
            .archive
            .saving
            .iter()
            .filter(|(_, h)| h.asked.elapsed() > PATIENCE * if h.again { 6 } else { 1 })
            .map(|(t, _)| *t)
            .collect();
        for tab in late {
            match self.archive.saving.get_mut(&tab) {
                Some(h) if !h.again => {
                    h.again = true;
                    h.asked = Instant::now();
                    tracing::info!("archivio: la scheda {tab} non risponde, richiesta ripetuta");
                    self.ask_page(tab);
                }
                _ => {
                    self.archive.saving.remove(&tab);
                    self.shell.notice =
                        Some("Pagina non salvata: non risponde. Ricaricala e riprova".into());
                }
            }
        }
    }

    fn ask_page(&mut self, tab: TabId) {
        let read = json!({"expression": READ_JS, "returnByValue": true}).to_string();
        let asked = self
            .engine
            .devtools(tab, "Runtime.evaluate", &read, TAG_TEXT)
            .and_then(|()| {
                let how = json!({"format": "mhtml"}).to_string();
                self.engine
                    .devtools(tab, "Page.captureSnapshot", &how, TAG_COPY)
            });
        if let Err(e) = asked {
            self.archive.saving.remove(&tab);
            self.shell.notice = Some(format!("Pagina non salvata: {e}"));
        }
    }

    /// Risposte del motore per salvataggi e letture.
    pub(super) fn archive_reply(&mut self, tab: TabId, tag: u64, result: Result<String, String>) {
        tracing::debug!("archivio: risposta {tag} dalla scheda {tab}");
        if tag == TAG_READ {
            self.live_ready(tab, result);
            return;
        }
        let Some(half) = self.archive.saving.get_mut(&tab) else {
            return;
        };
        if tag == TAG_TEXT {
            half.text = Some(result.unwrap_or_default());
        } else {
            half.copy = Some(result);
        }
        if half.text.is_none() || half.copy.is_none() {
            return;
        }
        let Some(half) = self.archive.saving.remove(&tab) else {
            return;
        };
        let back = "(window.__chrustHold||[]).forEach(([e,v])=>e.setAttribute('value',v));window.__chrustHold=null";
        let _ = self.engine.eval(tab, back);
        // la scheda e' andata altrove mentre si salvava: il testo non e' di quell'indirizzo
        let url = half.url.clone();
        if !self
            .tab_address(tab)
            .is_some_and(|now| crate::snapshot::same_page(&now, &url))
        {
            self.shell.notice = Some("Pagina non salvata: la scheda ha cambiato pagina".into());
            return;
        }
        let title = self
            .model
            .tab(tab)
            .map(|t| t.title.clone())
            .unwrap_or_default();
        let paths = self.paths.clone();
        self.later(
            "archivio",
            move || write_page(&paths, half, url, title),
            move |app, made| match made {
                Ok(doc) => app.archive_store(doc, Some(tab)),
                Err(e) => app.shell.notice = Some(format!("Pagina non salvata: {e}")),
            },
        );
    }

    /// `tab`: la scheda salvata; se fa parte di un progetto, la pagina entra nel suo materiale.
    fn archive_store(&mut self, doc: ArchiveDoc, tab: Option<TabId>) {
        let (uid, title) = (doc.row.uid.clone(), doc.row.title.clone());
        let bytes = doc.row.bytes;
        let paths = self.paths.clone();
        let file = uid.clone();
        self.query(
            move |db| {
                let r = db.archive_add(&doc);
                if r.is_err()
                    && let Some(f) = copy_file(&paths, &file)
                {
                    // senza la sua scheda la copia sarebbe un file dimenticato
                    let _ = std::fs::remove_file(f);
                }
                Ok(r.map_err(|e| e.to_string()))
            },
            move |app, r| match r {
                Ok(()) => {
                    if let Some(tab) = tab {
                        app.project_collect(tab, "archivio", &uid, &title);
                    }
                    app.shell.info_bar(ui::shell::InfoBar::new(
                        "archive_saved",
                        &format!("Pagina salvata ({}): {title}", mb(bytes)),
                        &[
                            ("Leggi", Action::cmd("archive_read", &uid)),
                            ("Archivio", Action::OpenPage(Tool::Archive.page())),
                        ],
                    ));
                    app.archive_reload();
                }
                Err(e) => app.shell.notice = Some(format!("Pagina non salvata: {e}")),
            },
        );
    }

    fn archive_delete(&mut self, uid: &str) {
        let Some(f) = copy_file(&self.paths, uid) else {
            return;
        };
        let open: Vec<TabId> = self
            .model
            .all_tabs()
            .filter(|t| {
                t.url == format!("{COPY_URL}{uid}") || t.url == format!("{READER_URL}{uid}")
            })
            .map(|t| t.id)
            .collect();
        for t in open {
            self.close_tab(t);
        }
        self.shell.readers.remove(uid);
        self.archive.diff = None;
        if let Err(e) = std::fs::remove_file(&f)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            self.archive.error = format!("Copia non eliminata: {e}");
            return;
        }
        let id = uid.to_string();
        self.query(
            move |db| db.archive_delete(&id),
            |app, _| app.archive_reload(),
        );
        self.erased(&["archive"]);
    }

    // ---- lettura -----------------------------------------------------------------------------

    /// Modalita' lettura della scheda attiva; per una copia, il suo testo.
    fn read_live(&mut self) {
        let tab = self.focused_tab();
        let Some(url) = self.model.tab(tab).map(|t| t.url.clone()) else {
            return;
        };
        if let Some(uid) = url.strip_prefix(COPY_URL) {
            let uid = uid.to_string();
            self.archive_command("archive_read", &uid);
            return;
        }
        let read = json!({"expression": READ_JS, "returnByValue": true}).to_string();
        let asked = self.tab_address(tab).filter(|_| {
            self.engine
                .devtools(tab, "Runtime.evaluate", &read, TAG_READ)
                .is_ok()
        });
        match asked {
            Some(u) => {
                self.archive.live_asked.insert(tab, u);
            }
            None => self.shell.notice = Some("Apri prima una pagina web da leggere".into()),
        }
    }

    /// Indirizzo web della scheda come lo conosce Chrust, senza credenziali.
    fn tab_address(&self, tab: TabId) -> Option<String> {
        let t = self.model.tab(tab).filter(|t| !t.is_native())?;
        Some(super::strip_userinfo(&t.url)).filter(|u| crate::webapps::is_web(u))
    }

    fn live_ready(&mut self, tab: TabId, result: Result<String, String>) {
        // l'indirizzo e' quello della scheda quando si e' chiesto, non quello detto dalla pagina
        let asked = self.archive.live_asked.remove(&tab);
        let here = self.tab_address(tab);
        let Some(url) = asked.filter(|u| {
            here.as_deref()
                .is_some_and(|now| crate::snapshot::same_page(now, u))
        }) else {
            return;
        };
        let read = result.ok().and_then(|r| parse_read(&r));
        let Some(mut r) = read.filter(|r| r.text.chars().count() > 80) else {
            self.shell.notice = Some("In questa pagina non c'e' un testo da leggere".into());
            return;
        };
        r.url = url;
        self.archive.live += 1;
        let uid = format!("pagina{}", self.archive.live);
        self.archive.live_tab.insert(uid.clone(), tab);
        let doc = Doc {
            uid: uid.clone(),
            host: host_of(&r.url),
            title: r.title,
            url: r.url,
            text: r.text,
            kinds: r.kinds,
            ..Default::default()
        };
        self.shell.readers.insert(uid.clone(), doc);
        self.open_from(tab, &format!("{READER_URL}{uid}"), false);
    }

    /// Le letture aperte hanno il loro testo; quelle chiuse lo lasciano.
    pub(super) fn refresh_readers(&mut self) {
        if self.shell.readers.is_empty()
            && !self
                .model
                .tabs
                .iter()
                .any(|t| t.url.starts_with(READER_URL))
        {
            return;
        }
        let open: Vec<String> = self
            .model
            .all_tabs()
            .filter_map(|t| t.url.strip_prefix(READER_URL).map(str::to_string))
            .collect();
        self.shell.readers.retain(|k, _| open.contains(k));
        self.archive.live_tab.retain(|k, _| open.contains(k));
        let wanted = self
            .model
            .visible_tabs()
            .iter()
            .filter_map(|id| {
                let url = &self.model.tab(*id)?.url;
                url.strip_prefix(READER_URL).map(str::to_string)
            })
            .find(|u| !self.shell.readers.contains_key(u));
        let Some(uid) = wanted else {
            return;
        };
        if self.archive.loading.as_ref() == Some(&uid) || !valid_uid(&uid) {
            return;
        }
        self.archive.loading = Some(uid.clone());
        let ask = uid.clone();
        self.query(
            move |db| db.archive_get(&ask),
            move |app, d| {
                app.archive.loading = None;
                let Some(d) = d else {
                    let gone = Doc {
                        uid: uid.clone(),
                        title: "Questa lettura non c'e' piu'".into(),
                        text: "Le pagine lette senza salvarle non restano dopo la chiusura. Riapri il sito, oppure cerca nell'archivio.".into(),
                        kinds: "p".into(),
                        ..Default::default()
                    };
                    app.shell.readers.insert(uid, gone);
                    return;
                };
                let copy = copy_file(&app.paths, &uid).is_some_and(|f| f.is_file());
                for t in &mut app.model.tabs {
                    if t.url == format!("{READER_URL}{uid}") {
                        t.title.clone_from(&d.row.title);
                    }
                }
                app.shell.readers.insert(uid, reader_doc(d, copy));
            },
        );
    }

    /// Salva la pagina di una lettura non ancora salvata. Se la scheda di partenza non c'e' piu'
    /// (o e' cambiata) resta il testo gia' letto.
    fn archive_keep(&mut self, uid: &str, marks: Vec<(usize, usize)>) {
        let Some(doc) = self.shell.readers.get(uid).cloned() else {
            return;
        };
        if !self.feat.settings.archive {
            self.shell.notice = Some("L'archivio e' spento: si accende da chrust://archive".into());
            return;
        }
        let from = self.archive.live_tab.get(uid).copied().filter(|t| {
            self.engine.has_tab(*t)
                && self
                    .model
                    .tab(*t)
                    .is_some_and(|x| page_of(&x.url) == page_of(&doc.url))
        });
        if let Some(t) = from {
            self.archive_save(t, marks);
            return;
        }
        let made = ArchiveDoc {
            row: ArchiveRow {
                uid: common::new_uid(),
                host: doc.host,
                url: doc.url,
                title: doc.title,
                at: now_ms(),
                bytes: 0,
                excerpt: String::new(),
            },
            text: doc.text,
            kinds: doc.kinds,
            marks: serde_json::to_string(&marks).unwrap_or_default(),
        };
        self.archive_store(made, None);
    }

    /// `arg`: lettura, inizio, fine, aggiungi o togli.
    fn archive_mark(&mut self, arg: &str) {
        let p: Vec<&str> = arg.split('\t').collect();
        let [uid, start, end, on] = p[..] else { return };
        let (Ok(start), Ok(end)) = (start.parse::<usize>(), end.parse::<usize>()) else {
            return;
        };
        let Some(doc) = self.shell.readers.get_mut(uid) else {
            return;
        };
        let end = end.min(doc.text.chars().count());
        doc.marks = ui::reader::mark(&doc.marks, start..end, on == "true");
        let marks = doc.marks.clone();
        if doc.saved.is_empty() {
            self.archive_keep(uid, marks);
            return;
        }
        let (uid, text) = (
            uid.to_string(),
            serde_json::to_string(&marks).unwrap_or_default(),
        );
        self.query(move |db| db.archive_mark(&uid, &text), |_, ()| {});
    }

    // ---- confronto ---------------------------------------------------------------------------

    /// `arg`: versione vecchia e versione nuova della stessa pagina.
    fn archive_compare(&mut self, arg: &str) {
        let Some((a, b)) = arg.split_once('\t') else {
            return;
        };
        let (a, b) = (a.to_string(), b.to_string());
        self.query(
            move |db| Ok((db.archive_get(&a)?, db.archive_get(&b)?)),
            |app, (a, b)| {
                let (Some(a), Some(b)) = (a, b) else { return };
                let (mut plus, mut minus) = (0, 0);
                let mut lines = Vec::new();
                for ch in textdiff::paragraphs(&a.text, &b.text) {
                    let line = match ch {
                        Change::Added(t) => {
                            plus += 1;
                            (Tone::Good, format!("+ {t}"))
                        }
                        Change::Removed(t) => {
                            minus += 1;
                            (Tone::Bad, format!("- {t}"))
                        }
                        Change::Same(t) => (Tone::Dim, t),
                        Change::Skipped(n) => (Tone::Dim, format!("… {n} paragrafi uguali …")),
                    };
                    lines.push(line);
                }
                if lines.len() > DIFF_LINES {
                    lines.truncate(DIFF_LINES);
                    lines.push((
                        Tone::Warn,
                        "Il confronto continua: mostrato solo l'inizio".into(),
                    ));
                }
                let head = if plus + minus == 0 {
                    "Il testo e' identico".to_string()
                } else {
                    format!("paragrafi aggiunti: {plus}, tolti: {minus}")
                };
                let title = format!("Dal {} al {}: {head}", when(a.row.at), when(b.row.at));
                app.archive.diff = Some((title, lines));
                app.tool_changed(Tool::Archive);
            },
        );
    }

    // ---- pagina ------------------------------------------------------------------------------

    pub(crate) fn archive_reload(&mut self) {
        let q = self.archive.query.clone();
        self.query(
            move |db| Ok((db.archive_find(&q, LISTED)?, db.archive_total()?)),
            |app, (list, total)| {
                app.archive.list = list;
                app.archive.total = total;
                app.tool_changed(Tool::Archive);
            },
        );
    }

    pub(super) fn archive_sheet(&mut self) -> Sheet {
        let on = self.feat.settings.archive;
        let mut first = Card::new("", "").with(Part::Toggle {
            cmd: "archive_enabled".into(),
            label: "Archivio delle pagine".into(),
            hint: "Spento non salva pagine nuove; quelle salvate restano".into(),
            on,
        });
        if !self.archive.error.is_empty() {
            first = first.with(Part::Lines(vec![(Tone::Bad, self.archive.error.clone())]));
        }
        first = first.with(Part::Buttons(vec![
            Button::cmd("Salva la pagina aperta", "archive_save", "").primary(),
        ]));
        let mut cards = vec![first];
        if let Some((title, lines)) = &self.archive.diff {
            cards.push(
                Card::new("Confronto", title)
                    .with(Part::Lines(lines.clone()))
                    .with(Part::Buttons(vec![Button::cmd(
                        "Chiudi confronto",
                        "archive_compare_close",
                        "",
                    )])),
            );
        }
        let (n, bytes) = self.archive.total;
        let mut list = Card::new("Pagine salvate", &format!("{n} pagine, {}", mb(bytes))).with(
            Part::Field(Field {
                id: "archive_query".into(),
                label: "Cerca".into(),
                hint: "Parole della pagina, titolo o indirizzo".into(),
                value: self.archive.query.clone(),
                live: "archive_search".into(),
                ..Default::default()
            }),
        );
        if self.archive.list.is_empty() {
            list = list.with(Part::Note("Nessuna pagina.".into()));
        }
        for r in &self.archive.list {
            // la versione salvata subito prima della stessa pagina
            let older = self
                .archive
                .list
                .iter()
                .filter(|o| o.at < r.at && page_of(&o.url) == page_of(&r.url))
                .max_by_key(|o| o.at);
            let mut buttons = vec![Button::cmd("Leggi", "archive_read", &r.uid)];
            if r.bytes > 0 {
                buttons.push(Button::cmd("Copia completa", "archive_open", &r.uid));
                buttons.push(Button::cmd("Mostra il file", "archive_file", &r.uid));
            }
            if let Some(o) = older {
                let arg = format!("{}\t{}", o.uid, r.uid);
                buttons.push(Button::cmd("Cosa e' cambiato", "archive_compare", arg));
            }
            buttons.push(
                Button::cmd("Elimina", "archive_delete", &r.uid)
                    .confirm("Eliminare questa pagina salvata? Non si puo' annullare."),
            );
            list = list.row(Row {
                label: r.title.clone(),
                hint: format!(
                    "{} · {} · {}",
                    r.host,
                    when(r.at),
                    if r.bytes > 0 {
                        mb(r.bytes)
                    } else {
                        "solo testo".into()
                    }
                ),
                open: Some(Action::cmd("archive_read", &r.uid)),
                buttons,
                ..Default::default()
            });
        }
        cards.push(list);
        Sheet {
            intro: "Le pagine importanti non spariscono piu': la copia completa resta su questo PC e si apre anche senza Internet, isolata, senza script e senza rete.".into(),
            cards,
        }
    }

    // ---- copie aperte ------------------------------------------------------------------------

    /// La barra sopra una copia dice da dove viene e quando e' stata salvata.
    pub(super) fn copy_bar_tick(&mut self) {
        let tab = self.focused_tab();
        let uid = self
            .model
            .tab(tab)
            .and_then(|t| t.url.strip_prefix(COPY_URL))
            .map(str::to_string);
        let Some(uid) = uid else {
            self.shell.page_bar = None;
            return;
        };
        if self.shell.page_bar.as_ref().is_some_and(|b| b.id == uid) {
            return;
        }
        self.shell.page_bar = Some(ui::shell::InfoBar::new(
            &uid,
            "Copia salvata, senza rete e senza script",
            &[],
        ));
        let ask = uid.clone();
        self.query(
            move |db| db.archive_get(&ask),
            move |app, d| {
                let Some(d) = d else { return };
                for t in &mut app.model.tabs {
                    if t.url == format!("{COPY_URL}{uid}") && t.title.is_empty() {
                        t.title.clone_from(&d.row.title);
                    }
                }
                if app.shell.page_bar.as_ref().is_some_and(|b| b.id == uid) {
                    app.shell.page_bar = Some(ui::shell::InfoBar::new(
                        &uid,
                        &format!(
                            "Copia del {}, senza rete e senza script · {}",
                            when(d.row.at),
                            d.row.url.chars().take(90).collect::<String>()
                        ),
                        // copie salvate da versioni che credevano all'indirizzo della pagina
                        &[
                            ("Leggi", Action::cmd("archive_read", &uid)),
                            (
                                "Pagina vera",
                                Action::Navigate {
                                    input: d.row.url.clone(),
                                    new_tab: true,
                                    split: false,
                                },
                            ),
                        ][..1 + usize::from(crate::webapps::is_web(&d.row.url))],
                    ));
                }
            },
        );
    }

    /// Clic su un collegamento dentro una copia: la rete resta chiusa finche' non lo si chiede.
    pub(super) fn offline_link(&mut self, url: &str) {
        if !crate::webapps::is_web(url) {
            return;
        }
        self.shell.info_bar(ui::shell::InfoBar::new(
            "offline_link",
            &format!("Questo collegamento porta su Internet: {}", host_of(url)),
            &[(
                "Apri in una scheda",
                Action::Navigate {
                    input: url.to_string(),
                    new_tab: true,
                    split: false,
                },
            )],
        ));
    }
}

fn reader_doc(d: ArchiveDoc, copy: bool) -> Doc {
    let len = d.text.chars().count();
    Doc {
        uid: d.row.uid,
        title: d.row.title,
        url: d.row.url,
        host: d.row.host,
        saved: when(d.row.at),
        text: d.text,
        kinds: d.kinds,
        marks: marks_of(&d.marks)
            .into_iter()
            .filter(|(s, e)| s < e && *e <= len)
            .collect(),
        copy,
    }
}

/// Scrive la copia e prepara la scheda per il database (su un thread suo).
fn write_page(
    paths: &AppPaths,
    half: Half,
    url: String,
    title: String,
) -> Result<ArchiveDoc, String> {
    let reply = half
        .copy
        .unwrap_or_else(|| Err("nessuna risposta".into()))?;
    if reply.len() > MAX_COPY {
        return Err("la pagina e' troppo grande".into());
    }
    let v: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    let data = v["data"].as_str().unwrap_or("");
    if data.is_empty() {
        return Err("il motore non ha dato una copia".into());
    }
    let read = half.text.as_deref().and_then(parse_read);
    // l'indirizzo resta quello della scheda: lo script gira dentro la pagina, che puo' fargli
    // dichiarare quello di un altro sito
    let (title, text, kinds) = match read {
        Some(r) => (
            if r.title.is_empty() { title } else { r.title },
            r.text,
            r.kinds,
        ),
        // immagini, PDF e pagine senza testo: resta la copia
        None => (title, "(nessun testo in questa pagina)".into(), "p".into()),
    };
    let uid = common::new_uid();
    let file = copy_file(paths, &uid).ok_or("nome non valido")?;
    std::fs::create_dir_all(file.parent().unwrap_or(&file)).map_err(|e| e.to_string())?;
    common::fsutil::write_atomic(&file, data.as_bytes()).map_err(|e| e.to_string())?;
    let len = text.chars().count();
    let marks: Vec<(usize, usize)> = half.marks.into_iter().filter(|m| m.1 <= len).collect();
    Ok(ArchiveDoc {
        row: ArchiveRow {
            uid,
            host: host_of(&url),
            url,
            title: title.chars().take(300).collect(),
            at: now_ms(),
            bytes: data.len() as i64,
            excerpt: String::new(),
        },
        text,
        kinds,
        marks: serde_json::to_string(&marks).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_with_mismatched_paragraphs_are_refused() {
        let reply = |text: &str, kinds: &str| {
            let inner = json!({"url": "https://a.example/", "title": " Uno  due ", "text": text, "kinds": kinds});
            json!({"result": {"value": inner.to_string()}}).to_string()
        };
        let r = parse_read(&reply("a\n\nb", "1p")).unwrap();
        assert_eq!((r.title.as_str(), r.kinds.as_str()), ("Uno due", "1p"));
        assert!(parse_read(&reply("a\n\nb", "1")).is_none());
        assert!(parse_read(&reply("a", "x")).is_none());
        assert!(parse_read(&reply("", "")).is_none());
        assert!(parse_read("{}").is_none());
    }

    #[test]
    fn copies_never_leave_their_folder() {
        let p = AppPaths::with_root(std::env::temp_dir().join("chrust-arch"));
        assert!(copy_file(&p, "..\\x").is_none());
        assert!(copy_file(&p, "").is_none());
        assert!(copy_file(&p, "ab12").is_some_and(|f| f.ends_with("archive\\ab12.mhtml")));
        assert_eq!(page_of("https://a.b/c#d"), "https://a.b/c");
        assert_eq!(mb(500), "1 KB");
        assert_eq!(mb(1_572_864), "1,5 MB");
    }
}
