//! Account Google su un thread dedicato: OAuth, polling di Gmail e Calendar, Drive, Tasks, sync.

use cloud_sync::folder::Folder;
use cloud_sync::transport::{
    Blob, Expect, Transport, TransportError, content_tag, exchange, join, lasting, version_name,
    versions,
};
use cloud_sync::webdav::WebDav;
use cloud_sync::{Bundle, DeviceTabs, SyncKey, Wipe};
use crossbeam_channel::{Receiver, Sender, unbounded};
use google_hub::calendar::Event as CalEvent;
use google_hub::gmail::ThreadSummary;
use google_hub::http::Http;
use google_hub::oauth::{self, ClientCreds, Loopback, Tokens};
use google_hub::tasks::{Task, TaskList};
use google_hub::{Api, Endpoints, GoogleError, calendar, drive, gmail, tasks};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::{BookmarkRow, ImportedVisit, Storage, now_ms};
use ui::google::AccountState;
use vault::KdfParams;

const MAIL_INTERVAL: Duration = Duration::from_secs(120);
const CALENDAR_INTERVAL: Duration = Duration::from_secs(600);
const MINIMIZED_INTERVAL: Duration = Duration::from_secs(900);
const CONSENT_TIMEOUT: Duration = Duration::from_secs(300);
const NOTE_FILE: &str = "chrust-note.md";
const HISTORY_DAYS_MS: i64 = 90 * 86_400_000;

/// Dove sta il pacchetto cifrato.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Place {
    #[default]
    Drive,
    Folder(String),
    WebDav {
        url: String,
        user: String,
        password: String,
        /// Reti in cui e' stata attivata (vuoto con https): in http la password del server non
        /// parte verso una rete sconosciuta che usa gli stessi indirizzi.
        #[serde(default)]
        networks: Vec<String>,
    },
}

impl Place {
    fn plain_http(&self) -> bool {
        matches!(self, Place::WebDav { url, .. } if !url.trim().to_ascii_lowercase().starts_with("https:"))
    }

    /// La rete attuale e' una di quelle di allora.
    fn at_home(&self, now: impl FnOnce() -> Vec<String>) -> bool {
        match self {
            Place::WebDav { networks, .. } if self.plain_http() && !networks.is_empty() => {
                now().iter().any(|n| networks.contains(n))
            }
            _ => true,
        }
    }

    fn label(&self) -> String {
        match self {
            Place::Drive => "Google Drive".into(),
            Place::Folder(p) => format!("Cartella {p}"),
            Place::WebDav { url, .. } => format!("Server {url}"),
        }
    }
}

/// Parti del bundle che solo il thread UI puo leggere.
pub struct LocalExtra {
    pub records: BTreeMap<String, String>,
    pub vault: Option<Vec<vault::Entry>>,
    pub tabs: Vec<(String, String)>,
    pub device_name: String,
}

pub enum Cmd {
    SetWorkspace(String),
    Connect {
        client_id: String,
        client_secret: String,
    },
    ConnectDone {
        ws: String,
        result: Result<Tokens, String>,
        creds: ClientCreds,
    },
    Disconnect,
    Refresh,
    MarkRead(String),
    Archive(String),
    Search(String),
    TaskAdd {
        list: String,
        title: String,
    },
    TaskComplete {
        list: String,
        task: String,
    },
    TaskDelete {
        list: String,
        task: String,
    },
    NoteSave(String),
    SyncEnable {
        place: Place,
        master: String,
    },
    SyncDisable,
    Sync(Box<LocalExtra>),
    /// Elenco delle versioni precedenti.
    SyncVersions,
    /// Riporta i dati di una versione, poi sincronizza.
    SyncRestore {
        ms: i64,
        here: bool,
        extra: Box<LocalExtra>,
    },
    Minimized(bool),
    Tz(i32),
}

pub enum Event {
    Status {
        ws: String,
        state: AccountState,
        email: String,
        error: Option<String>,
    },
    Mail {
        ws: String,
        unread: u32,
        threads: Option<Vec<ThreadSummary>>,
    },
    Calendar {
        ws: String,
        events: Vec<CalEvent>,
    },
    Tasks {
        ws: String,
        lists: Vec<(TaskList, Vec<Task>)>,
    },
    Drive {
        ws: String,
        files: Vec<drive::DriveFile>,
    },
    Note {
        ws: String,
        text: String,
    },
    ClientId(String),
    OpenConsent(String),
    Toast(String),
    SyncState {
        enabled: bool,
        status: String,
        place: String,
    },
    /// Una sincronizzazione e' finita, riuscita o no.
    SyncDone,
    /// (data, su questo PC), dalla piu' recente.
    SyncVersions(Vec<(i64, bool)>),
    Synced {
        merged: Box<Bundle>,
        device_id: String,
    },
}

pub struct Cloud {
    tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
}

impl Cloud {
    pub fn start(
        storage: Storage,
        root: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
        base_override: Option<String>,
    ) -> Self {
        let (tx, crx) = unbounded();
        let (etx, rx) = unbounded();
        let worker = Worker::new(
            storage,
            root,
            tx.clone(),
            etx,
            Arc::new(wake),
            base_override,
        );
        std::thread::Builder::new()
            .name("google".into())
            .spawn(move || worker.run(crx))
            .ok();
        Self { tx, rx }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
}

struct Account {
    tokens: Option<Tokens>,
    email: String,
    state: AccountState,
    history_id: Option<String>,
    last_mail: Option<Instant>,
    last_calendar: Option<Instant>,
    events: Vec<CalEvent>,
    notified: HashSet<String>,
    loaded: bool,
}

impl Account {
    fn new() -> Self {
        Self {
            tokens: None,
            email: String::new(),
            state: AccountState::Disconnected,
            history_id: None,
            last_mail: None,
            last_calendar: None,
            events: Vec::new(),
            notified: HashSet::new(),
            loaded: false,
        }
    }
}

struct Worker {
    http: Http,
    ep: Endpoints,
    test_mode: bool,
    storage: Storage,
    root: PathBuf,
    self_tx: Sender<Cmd>,
    events: Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
    accounts: HashMap<String, Account>,
    active: String,
    minimized: bool,
    tz_offset_min: i32,
    device_id: String,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn describe(e: &GoogleError) -> String {
    e.to_string()
}

impl Worker {
    fn new(
        storage: Storage,
        root: PathBuf,
        self_tx: Sender<Cmd>,
        events: Sender<Event>,
        wake: Arc<dyn Fn() + Send + Sync>,
        base_override: Option<String>,
    ) -> Self {
        let device_id = storage
            .query(|db| match db.kv_get("sync.device_id") {
                Ok(Some(v)) => v,
                _ => {
                    let id = vault::container::random_bytes::<8>()
                        .map(|b| hex(&b))
                        .unwrap_or_else(|_| now_ms().to_string());
                    let _ = db.kv_set("sync.device_id", &id);
                    id
                }
            })
            .unwrap_or_else(|_| "device".into());
        Self {
            http: Http::default(),
            test_mode: base_override.is_some(),
            ep: base_override
                .map(|b| Endpoints::all_on(&b))
                .unwrap_or_default(),
            storage,
            root,
            self_tx,
            events,
            wake,
            accounts: HashMap::new(),
            active: String::new(),
            minimized: false,
            tz_offset_min: 0,
            device_id,
        }
    }

    fn emit(&self, e: Event) {
        let _ = self.events.send(e);
        (self.wake)();
    }

    fn kv_get(&self, key: &str) -> Option<String> {
        let k = key.to_string();
        self.storage
            .query(move |db| db.kv_get(&k).ok().flatten())
            .ok()
            .flatten()
            .filter(|v| !v.is_empty())
    }

    fn kv_set(&self, key: &str, value: &str) {
        let (k, v) = (key.to_string(), value.to_string());
        self.storage.exec(move |db| {
            let _ = db.kv_set(&k, &v);
        });
    }

    fn protected_get(&self, key: &str) -> Option<String> {
        let blob = unhex(&self.kv_get(key)?)?;
        let plain = vault::dpapi::unprotect(&blob).ok()?;
        String::from_utf8(plain).ok()
    }

    fn protected_set(&self, key: &str, value: &str) {
        match vault::dpapi::protect(value.as_bytes()) {
            Ok(b) => self.kv_set(key, &hex(&b)),
            Err(e) => tracing::warn!("DPAPI: {e}"),
        }
    }

    fn creds(&self) -> Option<ClientCreds> {
        Some(ClientCreds {
            client_id: self.kv_get("google.client_id")?,
            client_secret: self.protected_get("google.client_secret")?,
        })
    }

    fn account(&mut self, ws: &str) -> &mut Account {
        if !self.accounts.contains_key(ws) {
            let mut a = Account::new();
            a.email = self
                .kv_get(&format!("google.{ws}.email"))
                .unwrap_or_default();
            a.state = if self.creds().is_none() {
                AccountState::NotConfigured
            } else if self.kv_get(&format!("google.{ws}.refresh")).is_some() {
                AccountState::Connected
            } else {
                AccountState::Disconnected
            };
            self.accounts.insert(ws.to_string(), a);
        }
        self.accounts
            .entry(ws.to_string())
            .or_insert_with(Account::new)
    }

    fn publish_status(&mut self, ws: &str, error: Option<String>) {
        let a = self.account(ws);
        let (state, email) = (a.state, a.email.clone());
        self.emit(Event::Status {
            ws: ws.to_string(),
            state,
            email,
            error,
        });
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        loop {
            match rx.recv_timeout(Duration::from_secs(20)) {
                Ok(cmd) => self.handle(cmd),
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => return,
            }
            self.poll_due();
        }
    }

    // ---- accesso -------------------------------------------------------------------

    fn api(&mut self, ws: &str) -> Result<Api, GoogleError> {
        let valid = self
            .account(ws)
            .tokens
            .as_ref()
            .filter(|t| t.expires_at_ms > now_ms())
            .map(|t| t.access.clone());
        if let Some(token) = valid {
            return Ok(Api::new(self.http.clone(), self.ep.clone(), token));
        }
        let refresh = self
            .protected_get(&format!("google.{ws}.refresh"))
            .ok_or(GoogleError::Unauthorized)?;
        let creds = self.creds().ok_or(GoogleError::Unauthorized)?;
        let t = oauth::refresh(&self.http, &self.ep, &creds, &refresh)?;
        let token = t.access.clone();
        self.account(ws).tokens = Some(t);
        Ok(Api::new(self.http.clone(), self.ep.clone(), token))
    }

    /// Esegue una chiamata; su 401 rinnova il token una volta, poi segnala "Riconnetti".
    fn call<T>(
        &mut self,
        ws: &str,
        f: impl Fn(&Api) -> Result<T, GoogleError>,
    ) -> Result<T, GoogleError> {
        for attempt in 0..2 {
            let r = self.api(ws).and_then(|api| f(&api));
            match r {
                Err(GoogleError::Unauthorized) if attempt == 0 => {
                    self.account(ws).tokens = None;
                }
                Err(GoogleError::Unauthorized) => {
                    self.account(ws).state = AccountState::Reconnect;
                    self.publish_status(
                        ws,
                        Some("Sessione scaduta o revocata: ricollega l'account".into()),
                    );
                    return Err(GoogleError::Unauthorized);
                }
                other => return other,
            }
        }
        Err(GoogleError::Unauthorized)
    }

    fn report<T>(&mut self, ws: &str, r: Result<T, GoogleError>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(GoogleError::Unauthorized) => None,
            Err(e) => {
                self.publish_status(ws, Some(describe(&e)));
                None
            }
        }
    }

    // ---- comandi -------------------------------------------------------------------

    fn handle(&mut self, cmd: Cmd) {
        let ws = self.active.clone();
        match cmd {
            Cmd::SetWorkspace(w) => {
                self.active = w.clone();
                if let Some(id) = self.kv_get("google.client_id") {
                    self.emit(Event::ClientId(id));
                }
                self.publish_status(&w, None);
                self.account(&w).last_mail = None;
                self.account(&w).last_calendar = None;
                self.account(&w).loaded = false;
                let on = self.sync_on();
                if on {
                    // attivata con una versione che non annotava le cancellazioni
                    self.kv_set(SYNC_ON, "1");
                }
                self.sync_state(on, "");
            }
            Cmd::Minimized(m) => self.minimized = m,
            Cmd::Tz(t) => self.tz_offset_min = t,
            Cmd::Connect {
                client_id,
                client_secret,
            } => self.start_connect(&ws, client_id, client_secret),
            Cmd::ConnectDone { ws, result, creds } => self.finish_connect(&ws, result, creds),
            Cmd::Disconnect => self.disconnect(&ws),
            Cmd::Refresh => {
                let a = self.account(&ws);
                a.last_mail = None;
                a.last_calendar = None;
                a.loaded = false;
            }
            Cmd::MarkRead(id) => self.mutate_mail(&ws, &id, false),
            Cmd::Archive(id) => self.mutate_mail(&ws, &id, true),
            Cmd::Search(q) => {
                let r = self.call(&ws, |api| drive::search(api, &q, 15));
                if let Some(files) = self.report(&ws, r) {
                    self.emit(Event::Drive { ws, files });
                }
            }
            Cmd::TaskAdd { list, title } => {
                let r = self.call(&ws, |api| tasks::add(api, &list, &title).map(|_| ()));
                self.report(&ws, r);
                self.load_tasks(&ws);
            }
            Cmd::TaskComplete { list, task } => {
                let r = self.call(&ws, |api| tasks::complete(api, &list, &task));
                self.report(&ws, r);
                self.load_tasks(&ws);
            }
            Cmd::TaskDelete { list, task } => {
                let r = self.call(&ws, |api| tasks::delete(api, &list, &task));
                self.report(&ws, r);
                self.load_tasks(&ws);
            }
            Cmd::NoteSave(text) => self.save_note(&ws, text),
            Cmd::SyncEnable { place, master } => self.enable_sync(&ws, place, &master),
            Cmd::SyncDisable => {
                for f in ["sync.key", "sync.place", "sync_state.json"] {
                    let _ = std::fs::remove_file(self.root.join(f));
                }
                self.kv_set(SYNC_ON, "0");
                self.kv_set(WIPES, "[]");
                self.sync_state(false, "");
            }
            Cmd::Sync(extra) => {
                let status = self.run_sync(&ws, *extra, None);
                self.emit(Event::SyncDone);
                self.sync_state(self.sync_on(), &status);
            }
            Cmd::SyncVersions => self.list_versions(&ws),
            Cmd::SyncRestore { ms, here, extra } => {
                let status = self.run_sync(&ws, *extra, Some((ms, here)));
                self.emit(Event::SyncDone);
                self.sync_state(self.sync_on(), &status);
                self.list_versions(&ws);
            }
        }
    }

    fn start_connect(&mut self, ws: &str, client_id: String, client_secret: String) {
        let creds = ClientCreds {
            client_id,
            client_secret,
        };
        let lb = match Loopback::bind() {
            Ok(l) => l,
            Err(e) => return self.publish_status(ws, Some(describe(&e))),
        };
        let (pkce, state) = match (oauth::Pkce::generate(), oauth::random_state()) {
            (Ok(p), Ok(s)) => (p, s),
            _ => return self.publish_status(ws, Some("generatore casuale non disponibile".into())),
        };
        let redirect = lb.redirect_uri();
        let url = oauth::auth_url(
            &self.ep,
            &creds.client_id,
            &redirect,
            &pkce.challenge,
            &state,
        );
        self.account(ws).state = AccountState::Connecting;
        self.publish_status(ws, None);
        if self.test_mode {
            let (http, cb) = (
                self.http.clone(),
                format!("{redirect}/?code=test-code&state={state}"),
            );
            std::thread::spawn(move || {
                let _ = http.send("GET", &cb, &[], &google_hub::http::Body::Empty);
            });
        } else {
            self.emit(Event::OpenConsent(url));
        }
        let (tx, ep, http, ws) = (
            self.self_tx.clone(),
            self.ep.clone(),
            self.http.clone(),
            ws.to_string(),
        );
        let wake = self.wake.clone();
        std::thread::Builder::new()
            .name("oauth".into())
            .spawn(move || {
                let result = lb
                    .wait_for_code(&state, CONSENT_TIMEOUT)
                    .and_then(|code| {
                        oauth::exchange_code(&http, &ep, &creds, &code, &pkce.verifier, &redirect)
                    })
                    .map_err(|e| describe(&e));
                let _ = tx.send(Cmd::ConnectDone { ws, result, creds });
                wake();
            })
            .ok();
    }

    fn finish_connect(&mut self, ws: &str, result: Result<Tokens, String>, creds: ClientCreds) {
        match result {
            Ok(tokens) => {
                let Some(refresh) = tokens.refresh.clone() else {
                    self.account(ws).state = AccountState::Disconnected;
                    return self.publish_status(
                        ws,
                        Some("Google non ha restituito un refresh token".into()),
                    );
                };
                self.kv_set("google.client_id", &creds.client_id);
                self.protected_set("google.client_secret", &creds.client_secret);
                self.protected_set(&format!("google.{ws}.refresh"), &refresh);
                let api = Api::new(self.http.clone(), self.ep.clone(), tokens.access.clone());
                let email = oauth::userinfo(&api).map(|p| p.email).unwrap_or_default();
                self.kv_set(&format!("google.{ws}.email"), &email);
                let a = self.account(ws);
                a.tokens = Some(tokens);
                a.email = email;
                a.state = AccountState::Connected;
                a.last_mail = None;
                a.last_calendar = None;
                a.loaded = false;
                self.publish_status(ws, None);
                self.emit(Event::ClientId(creds.client_id));
            }
            Err(e) => {
                self.account(ws).state = AccountState::Disconnected;
                self.publish_status(ws, Some(e));
            }
        }
    }

    fn disconnect(&mut self, ws: &str) {
        if let Some(refresh) = self.protected_get(&format!("google.{ws}.refresh"))
            && let Err(e) = oauth::revoke(&self.http, &self.ep, &refresh)
        {
            tracing::warn!("revoca token: {e}");
        }
        self.kv_set(&format!("google.{ws}.refresh"), "");
        self.kv_set(&format!("google.{ws}.email"), "");
        self.accounts.remove(ws);
        self.account(ws);
        self.publish_status(ws, None);
        self.emit(Event::Mail {
            ws: ws.to_string(),
            unread: 0,
            threads: Some(Vec::new()),
        });
        self.emit(Event::Calendar {
            ws: ws.to_string(),
            events: Vec::new(),
        });
    }

    // ---- polling -------------------------------------------------------------------

    fn poll_due(&mut self) {
        let ws = self.active.clone();
        if ws.is_empty() {
            return;
        }
        let a = self.account(&ws);
        if a.state != AccountState::Connected {
            return;
        }
        let (mail_every, cal_every) = if self.minimized {
            (MINIMIZED_INTERVAL, MINIMIZED_INTERVAL)
        } else {
            (MAIL_INTERVAL, CALENDAR_INTERVAL)
        };
        let a = self.account(&ws);
        let mail_due = a.last_mail.is_none_or(|t| t.elapsed() >= mail_every);
        let cal_due = a.last_calendar.is_none_or(|t| t.elapsed() >= cal_every);
        let first = !a.loaded;
        if mail_due {
            self.poll_mail(&ws);
        }
        if cal_due {
            self.poll_calendar(&ws);
        }
        if first {
            self.load_tasks(&ws);
            self.load_note(&ws);
            if let Some(a) = self.accounts.get_mut(&ws) {
                a.loaded = true;
            }
        }
        self.notify_upcoming(&ws);
    }

    fn poll_mail(&mut self, ws: &str) {
        if let Some(a) = self.accounts.get_mut(ws) {
            a.last_mail = Some(Instant::now());
        }
        let known = self.account(ws).history_id.clone();
        let r = self.call(ws, |api| -> Result<_, GoogleError> {
            let mut new_messages = 0;
            let mut full = known.is_none();
            let mut latest = known.clone();
            if let Some(h) = &known {
                match gmail::history_since(api, h)? {
                    Some(d) => {
                        new_messages = d.new_messages;
                        full = full || d.new_messages > 0;
                        if !d.latest_history_id.is_empty() {
                            latest = Some(d.latest_history_id);
                        }
                    }
                    None => full = true,
                }
            }
            if full {
                latest = Some(gmail::profile_history_id(api)?);
            }
            let unread = gmail::unread_count(api)?;
            let threads = if full {
                Some(gmail::inbox_threads(api, 20)?)
            } else {
                None
            };
            Ok((unread, threads, latest, new_messages))
        });
        let Some((unread, threads, latest, new_messages)) = self.report(ws, r) else {
            return;
        };
        let was_first = self.account(ws).history_id.is_none();
        self.account(ws).history_id = latest;
        self.emit(Event::Mail {
            ws: ws.to_string(),
            unread,
            threads,
        });
        if new_messages > 0 && !was_first {
            self.emit(Event::Toast(format!(
                "{new_messages} nuovi messaggi in Gmail"
            )));
        }
    }

    fn day_bounds(&self) -> (i64, i64) {
        let off = i64::from(self.tz_offset_min) * 60_000;
        let day = 86_400_000;
        let start = (now_ms() + off).div_euclid(day) * day - off;
        (start, start + 2 * day)
    }

    fn poll_calendar(&mut self, ws: &str) {
        if let Some(a) = self.accounts.get_mut(ws) {
            a.last_calendar = Some(Instant::now());
        }
        let (from, to) = self.day_bounds();
        let r = self.call(ws, |api| calendar::events_between(api, from, to));
        if let Some(events) = self.report(ws, r) {
            self.account(ws).events.clone_from(&events);
            self.emit(Event::Calendar {
                ws: ws.to_string(),
                events,
            });
        }
    }

    fn notify_upcoming(&mut self, ws: &str) {
        let now = now_ms();
        let due: Vec<(String, String)> = self
            .account(ws)
            .events
            .iter()
            .filter(|e| !e.all_day && e.start_ms > now && e.start_ms - now <= 300_000)
            .map(|e| (e.id.clone(), e.summary.clone()))
            .collect();
        for (id, summary) in due {
            if self.account(ws).notified.insert(id) {
                self.emit(Event::Toast(format!("Tra 5 minuti: {summary}")));
            }
        }
    }

    fn mutate_mail(&mut self, ws: &str, id: &str, archive: bool) {
        let r = self.call(ws, |api| {
            if archive {
                gmail::archive(api, id)
            } else {
                gmail::mark_read(api, id)
            }
        });
        if self.report(ws, r).is_some() {
            self.account(ws).history_id = None;
            self.poll_mail(ws);
        }
    }

    fn load_tasks(&mut self, ws: &str) {
        let r = self.call(ws, |api| -> Result<_, GoogleError> {
            let mut out = Vec::new();
            for l in tasks::lists(api)? {
                let t = tasks::tasks(api, &l.id)?;
                out.push((l, t));
            }
            Ok(out)
        });
        if let Some(lists) = self.report(ws, r) {
            self.emit(Event::Tasks {
                ws: ws.to_string(),
                lists,
            });
        }
    }

    fn load_note(&mut self, ws: &str) {
        let r = self.call(ws, |api| -> Result<Option<String>, GoogleError> {
            match drive::appdata_find(api, NOTE_FILE)? {
                Some(id) => Ok(Some(
                    String::from_utf8_lossy(&drive::appdata_read(api, &id)?).into_owned(),
                )),
                None => Ok(None),
            }
        });
        if let Some(Some(text)) = self.report(ws, r) {
            self.emit(Event::Note {
                ws: ws.to_string(),
                text,
            });
        }
    }

    fn save_note(&mut self, ws: &str, text: String) {
        let r = self.call(ws, |api| {
            let existing = drive::appdata_find(api, NOTE_FILE)?;
            drive::appdata_write(
                api,
                NOTE_FILE,
                existing.as_deref(),
                text.clone().into_bytes(),
            )
            .map(|_| ())
        });
        if self.report(ws, r).is_some() {
            self.emit(Event::Toast("Nota salvata su Drive".into()));
        }
    }

    // ---- sincronizzazione ----------------------------------------------------------

    fn sync_params() -> KdfParams {
        KdfParams::for_profile("eco")
    }

    fn load_sync_key(&self) -> Option<SyncKey> {
        let blob = std::fs::read(self.root.join("sync.key")).ok()?;
        let plain = vault::dpapi::unprotect(&blob).ok()?;
        let (header, len) = vault::container::Header::decode(&plain).ok()?;
        let key: [u8; 32] = plain.get(len..len + 32)?.try_into().ok()?;
        Some(SyncKey {
            header,
            key: zeroize_box(key),
        })
    }

    fn store_sync_key(&self, key: &SyncKey) -> Result<(), String> {
        let mut plain = key.header.encode();
        plain.extend_from_slice(&key.key[..]);
        let blob = vault::dpapi::protect(&plain).map_err(|e| e.to_string())?;
        std::fs::write(self.root.join("sync.key"), blob).map_err(|e| e.to_string())
    }

    fn sync_on(&self) -> bool {
        self.root.join("sync.key").is_file()
    }

    fn sync_state(&self, enabled: bool, status: &str) {
        self.emit(Event::SyncState {
            enabled,
            status: status.into(),
            place: if enabled {
                self.place().label()
            } else {
                String::new()
            },
        });
    }

    /// Posto scelto; prima della 1.6 era sempre Drive.
    fn place(&self) -> Place {
        std::fs::read(self.root.join("sync.place"))
            .ok()
            .and_then(|b| vault::dpapi::unprotect(&b).ok())
            .and_then(|p| serde_json::from_slice(&p).ok())
            .unwrap_or_default()
    }

    /// Contiene la password del server: cifrato con DPAPI come la chiave.
    fn store_place(&self, place: &Place) -> Result<(), String> {
        let plain = serde_json::to_vec(place).map_err(|e| e.to_string())?;
        let blob = vault::dpapi::protect(&plain).map_err(|e| e.to_string())?;
        common::fsutil::write_atomic(&self.root.join("sync.place"), &blob)
            .map_err(|e| e.to_string())
    }

    fn transport<'a>(
        &'a mut self,
        ws: &'a str,
        place: &Place,
    ) -> Result<Box<dyn Transport + 'a>, TransportError> {
        Ok(match place {
            Place::Drive => Box::new(DriveFiles {
                worker: self,
                ws,
                ids: HashMap::new(),
            }),
            Place::Folder(p) => Box::new(Folder::new(p)?),
            Place::WebDav {
                url,
                user,
                password,
                ..
            } => {
                if !place.at_home(crate::network::connected) {
                    return Err(TransportError::Unreachable(
                        "non sei nella rete del server: riprovo quando torni".into(),
                    ));
                }
                Box::new(WebDav::new(url, user, password)?)
            }
        })
    }

    fn enable_sync(&mut self, ws: &str, mut place: Place, master: &str) {
        if place.plain_http()
            && let Place::WebDav { networks, .. } = &mut place
        {
            *networks = crate::network::connected();
        }
        let key = (|| {
            match &place {
                Place::Drive => {}
                Place::Folder(p) => Folder::new(p)?.create()?,
                Place::WebDav {
                    url,
                    user,
                    password,
                    ..
                } => WebDav::new(url, user, password)?.create()?,
            }
            let mut t = self.transport(ws, &place)?;
            join(t.as_mut(), master, Self::sync_params())
        })();
        let done = match key {
            Ok(k) => self
                .store_place(&place)
                .and_then(|()| self.store_sync_key(&k)),
            Err(cloud_sync::SyncError::Undecryptable) => {
                Err("Password diversa da quella usata sugli altri PC".into())
            }
            Err(e) => Err(e.to_string()),
        };
        match done {
            Ok(()) => {
                self.kv_set(SYNC_ON, "1");
                self.sync_state(true, "attiva");
            }
            Err(e) => self.sync_state(false, &e),
        }
    }

    fn local_bundle(&self, extra: LocalExtra) -> Bundle {
        let since = now_ms() - HISTORY_DAYS_MS;
        let (bookmarks, history, perms, wipes) = self
            .storage
            .query(move |db| {
                (
                    db.bookmarks_all().unwrap_or_default(),
                    db.history_since(since).unwrap_or_default(),
                    db.permissions_all().unwrap_or_default(),
                    read_wipes(db),
                )
            })
            .unwrap_or_default();
        let mut b = Bundle {
            bookmarks: bookmarks
                .into_iter()
                .map(|r| cloud_sync::Bookmark {
                    uuid: r.uuid,
                    parent: r.parent,
                    title: r.title,
                    url: r.url,
                    position: r.position,
                    updated_at: r.updated_at,
                    deleted: r.deleted,
                })
                .collect(),
            history: history
                .into_iter()
                .map(|h| cloud_sync::Visit {
                    url: h.url,
                    title: h.title,
                    visits: h.visits,
                    last_visit: h.last_visit,
                })
                .collect(),
            permissions: perms
                .into_iter()
                .map(|(origin, kind, state, updated_at)| cloud_sync::Permission {
                    origin,
                    kind,
                    state,
                    updated_at,
                })
                .collect(),
            vault: extra.vault,
            records: crate::app::sync::load_shadow(&self.root).stamp(&extra.records, now_ms()),
            wipes,
            ..Bundle::default()
        };
        b.devices.insert(
            self.device_id.clone(),
            DeviceTabs {
                name: extra.device_name,
                updated_at: now_ms(),
                tabs: extra.tabs,
            },
        );
        b
    }

    /// Copie di questo PC, fatte prima di applicare cio' che arriva dagli altri.
    fn copies(&self) -> Result<Folder, TransportError> {
        let dir = self.root.join("backup").join("sync");
        let f = Folder::new(&dir.to_string_lossy())?;
        f.create()?;
        Ok(f)
    }

    fn list_versions(&mut self, ws: &str) {
        if !self.sync_on() {
            return self.emit(Event::SyncVersions(Vec::new()));
        }
        let mut all: Vec<(i64, bool)> = self
            .copies()
            .and_then(|mut f| versions(&mut f))
            .unwrap_or_default()
            .into_iter()
            .map(|ms| (ms, true))
            .collect();
        let place = self.place();
        let there = self
            .transport(ws, &place)
            .and_then(|mut t| versions(t.as_mut()));
        match there {
            Ok(v) => all.extend(v.into_iter().map(|ms| (ms, false))),
            Err(e) => tracing::warn!("versioni della sincronizzazione: {e}"),
        }
        all.sort_unstable_by(|a, b| b.cmp(a));
        self.emit(Event::SyncVersions(all));
    }

    /// Restituisce lo stato da mostrare.
    fn run_sync(&mut self, ws: &str, extra: LocalExtra, restore: Option<(i64, bool)>) -> String {
        let Some(key) = self.load_sync_key() else {
            return "chiave non leggibile: disattiva e riattiva".into();
        };
        self.sync_state(true, "sincronizzazione in corso");
        let mut local = self.local_bundle(extra);
        let before = local.clone();
        let place = self.place();
        let device = self.device_id.clone();
        let result = (|| {
            if let Some((ms, here)) = restore {
                let name = version_name(ms);
                let blob = if here {
                    self.copies()?.read(&name)?
                } else {
                    self.transport(ws, &place)?.read(&name)?
                };
                let blob = blob
                    .ok_or_else(|| TransportError::Other("quella versione non c'e' piu'".into()))?;
                local.bring_back(&cloud_sync::open(&blob.data, &key)?, now_ms());
            }
            let mut t = self.transport(ws, &place)?;
            exchange(t.as_mut(), &key, &local, &device, now_ms())
        })();
        let out = match result {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!("sincronizzazione non riuscita: {e}");
                return format!("non riuscita, i dati di questo PC sono intatti: {e}");
            }
        };
        if let Err(e) = self.keep_copy(&before, &out.merged, &key) {
            // senza copia di sicurezza non si cambia nulla qui
            return format!("copia di sicurezza non riuscita: {e}");
        }
        self.apply_to_storage(&out.merged, &before.wipes);
        self.emit(Event::Synced {
            merged: Box::new(out.merged),
            device_id: device,
        });
        if out.repaired {
            "aggiornata; il file condiviso era rovinato ed e' stato ricostruito".into()
        } else {
            "aggiornata".into()
        }
    }

    /// Copia dei dati di questo PC, solo se sta per cambiare qualcosa di duraturo.
    fn keep_copy(
        &self,
        before: &Bundle,
        merged: &Bundle,
        key: &SyncKey,
    ) -> Result<(), cloud_sync::SyncError> {
        let mut after = lasting(merged);
        if before.vault.is_none() {
            after.vault = None;
        }
        // date a parte: conta il contenuto
        let mut now = lasting(before);
        for (k, r) in &mut now.records {
            if let Some(m) = after.records.get(k) {
                r.updated_at = m.updated_at;
            }
        }
        if after == now {
            return Ok(());
        }
        let mut f = self.copies()?;
        let ms = now_ms();
        f.write(
            &version_name(ms),
            &cloud_sync::seal(before, key)?,
            Expect::Any,
        )?;
        for old in cloud_sync::transport::expired(&versions(&mut f)?, ms) {
            let _ = f.delete(&version_name(old));
        }
        Ok(())
    }

    fn apply_to_storage(&self, merged: &Bundle, known: &[Wipe]) {
        let bookmarks: Vec<BookmarkRow> = merged
            .bookmarks
            .iter()
            .map(|b| BookmarkRow {
                uuid: b.uuid.clone(),
                parent: b.parent.clone(),
                title: b.title.clone(),
                url: b.url.clone(),
                position: b.position,
                updated_at: b.updated_at,
                deleted: b.deleted,
            })
            .collect();
        let visits: Vec<ImportedVisit> = merged
            .history
            .iter()
            .map(|v| ImportedVisit {
                url: v.url.clone(),
                title: v.title.clone(),
                visits: v.visits,
                last_visit_ms: v.last_visit,
            })
            .collect();
        let perms = merged.permissions.clone();
        let wipes = merged.wipes.clone();
        // solo le cancellazioni nuove per questo PC: una cronologia importata dopo resta
        let news: Vec<Wipe> = wipes
            .iter()
            .filter(|w| !known.contains(w))
            .cloned()
            .collect();
        let _ = self.storage.query(move |db| {
            for w in &news {
                apply_wipe(db, w);
            }
            if let Ok(t) = serde_json::to_string(&wipes) {
                let _ = db.kv_set(WIPES, &t);
            }
            for b in &bookmarks {
                let _ = db.bookmark_upsert_if_newer(b);
            }
            let _ = db.history_merge(&visits);
            for p in &perms {
                let _ = db.permission_upsert_if_newer(&p.origin, &p.kind, &p.state, p.updated_at);
            }
        });
    }
}

const SYNC_ON: &str = "sync.on";
const WIPES: &str = "sync.wipes";

fn read_wipes(db: &storage::Db) -> Vec<Wipe> {
    db.kv_get(WIPES)
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Annota una cancellazione di cronologia, perche' non torni dagli altri PC. Di un indirizzo si
/// tiene solo l'impronta; senza sincronizzazione non si annota nulla.
pub fn note_wipe(db: &mut storage::Db, url: Option<&str>) {
    if db.kv_get(SYNC_ON).ok().flatten().as_deref() != Some("1") {
        return;
    }
    let mut list = read_wipes(db);
    list.push(Wipe {
        from: 0,
        to: now_ms(),
        url: url.map(cloud_sync::records::fingerprint),
    });
    if let Ok(t) = serde_json::to_string(&list) {
        let _ = db.kv_set(WIPES, &t);
    }
}

fn apply_wipe(db: &mut storage::Db, w: &Wipe) {
    let Some(hash) = &w.url else {
        let _ = db.history_delete_between(w.from, w.to, None);
        return;
    };
    let urls = db.history_since(w.from).unwrap_or_default();
    if let Some(h) = urls
        .iter()
        .find(|h| cloud_sync::records::fingerprint(&h.url) == *hash)
    {
        let _ = db.history_delete_between(w.from, w.to, Some(&h.url));
    }
}

/// Cartella applicativa nascosta di Drive. Non ha scritture condizionate: si ricontrolla il
/// contenuto subito prima, e `exchange` lo rilegge subito dopo.
struct DriveFiles<'a> {
    worker: &'a mut Worker,
    ws: &'a str,
    ids: HashMap<String, String>,
}

impl DriveFiles<'_> {
    fn call<T>(&mut self, f: impl Fn(&Api) -> Result<T, GoogleError>) -> Result<T, TransportError> {
        self.worker.call(self.ws, f).map_err(|e| match e {
            GoogleError::Unauthorized => {
                TransportError::Refused("account Google non collegato".into())
            }
            GoogleError::Offline(_) | GoogleError::RateLimited { .. } => {
                TransportError::Unreachable(e.to_string())
            }
            e => TransportError::Other(e.to_string()),
        })
    }

    fn id(&mut self, name: &str) -> Result<Option<String>, TransportError> {
        if let Some(id) = self.ids.get(name) {
            return Ok(Some(id.clone()));
        }
        let id = self.call(|api| drive::appdata_find(api, name))?;
        if let Some(id) = &id {
            self.ids.insert(name.into(), id.clone());
        }
        Ok(id)
    }
}

impl Transport for DriveFiles<'_> {
    fn read(&mut self, name: &str) -> Result<Option<Blob>, TransportError> {
        let Some(id) = self.id(name)? else {
            return Ok(None);
        };
        let data = self.call(|api| drive::appdata_read(api, &id))?;
        Ok(Some(Blob {
            tag: content_tag(&data),
            data,
        }))
    }

    fn write(&mut self, name: &str, data: &[u8], expect: Expect<'_>) -> Result<(), TransportError> {
        let ok = match expect {
            Expect::Any => true,
            Expect::Absent => self.id(name)?.is_none(),
            Expect::Tag(t) => self.read(name)?.is_some_and(|b| b.tag == t),
        };
        if !ok {
            return Err(TransportError::Conflict);
        }
        let id = self.id(name)?;
        self.call(|api| drive::appdata_write(api, name, id.as_deref(), data.to_vec()))
            .map(|_| ())
    }

    fn list(&mut self) -> Result<Vec<String>, TransportError> {
        let files = self.call(drive::appdata_list)?;
        self.ids = files.into_iter().map(|(id, name)| (name, id)).collect();
        Ok(self.ids.keys().cloned().collect())
    }

    fn delete(&mut self, name: &str) -> Result<(), TransportError> {
        if let Some(id) = self.id(name)? {
            self.call(|api| drive::appdata_delete(api, &id))?;
            self.ids.remove(name);
        }
        Ok(())
    }
}

fn zeroize_box(key: [u8; 32]) -> vault::container::KeyBytes {
    zeroize::Zeroizing::new(key)
}

pub fn tz_offset_minutes() -> i32 {
    crate::library::tz_offset_minutes()
}

#[cfg(test)]
mod tests {
    use super::Place;

    #[test]
    fn plain_http_only_in_the_network_where_it_was_enabled() {
        let dav = |url: &str, nets: &[&str]| Place::WebDav {
            url: url.into(),
            user: "io".into(),
            password: "x".into(),
            networks: nets.iter().map(|n| (*n).to_string()).collect(),
        };
        let cafe = || vec!["bar".to_string()];
        assert!(!dav("http://nas/x", &["casa"]).at_home(cafe));
        assert!(!dav("http://nas/x", &["casa"]).at_home(Vec::new));
        assert!(dav("http://nas/x", &["casa", "bar"]).at_home(cafe));
        assert!(dav("https://nas.example.com/x", &["casa"]).at_home(cafe));
        assert!(Place::Drive.at_home(cafe));
        assert!(!format!("{:?}", crate::network::connected()).contains("password"));
    }
}
