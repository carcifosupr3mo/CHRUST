//! Cronologia, segnalibri, download, importazione e archivio password per conto dell'interfaccia.

use common::paths::AppPaths;
use crossbeam_channel::{Receiver, Sender, unbounded};
use importer::Browser;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::{BookmarkRow, DownloadRow, HistoryRow, Storage, now_ms};
use ui::Action;
use ui::pages::{
    BookmarkItem, DownloadItem, HistoryItem, ImportSource, PagesData, VaultItem, VaultStatus,
};
use ui::password_setup::CsvPreview;
use vault::hello::{UserVerifier, WindowsHello, verify_async};
use vault::{KdfParams, Vault};

const CLIPBOARD_CLEAR: Duration = Duration::from_secs(30);
static AUTO_LOCK_SECS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(15 * 60);

/// Timeout di blocco automatico della cassaforte (Impostazioni > Password).
pub fn set_auto_lock_minutes(minutes: u32) {
    AUTO_LOCK_SECS.store(
        u64::from(minutes.clamp(1, 240)) * 60,
        std::sync::atomic::Ordering::Relaxed,
    );
}
const HISTORY_LIMIT: usize = 500;

enum Event {
    History(Vec<HistoryRow>),
    TopSites(Vec<HistoryRow>),
    Bookmarks(Vec<BookmarkRow>),
    BookmarkState { url: String, id: Option<String> },
    Downloads(Vec<DownloadRow>),
    Imported(String),
    VaultReady(Result<Vault, String>),
    HelloAvailable(bool),
    Zooms(Vec<(String, f64)>),
}

pub struct Env<'a> {
    pub ctx: &'a egui::Context,
    pub hwnd: isize,
    pub url: &'a str,
    pub title: &'a str,
}

pub struct Library {
    pub storage: Storage,
    pub data: PagesData,
    pub top_sites: Vec<(String, String)>,
    pub dirty: bool,
    vault: Option<Vault>,
    /// File di password dell'ultima anteprima.
    csv: Option<(PathBuf, Stamp)>,
    vault_path: PathBuf,
    key_path: PathBuf,
    kdf_profile: String,
    hello: Arc<WindowsHello>,
    hello_tx: std::sync::mpsc::Sender<bool>,
    hello_rx: std::sync::mpsc::Receiver<bool>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
    history_query: String,
    clipboard_clear_at: Option<Instant>,
    /// Numero degli appunti dopo aver copiato una password: si svuotano solo se e' ancora quello.
    clipboard_secret: Option<u32>,
    pending_bookmark_url: Option<String>,
    zoom_cache: std::collections::HashMap<String, f64>,
}

pub fn tz_offset_minutes() -> i32 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tzi = TIME_ZONE_INFORMATION::default();
    // SAFETY: `tzi` e un parametro di uscita valido per la durata della chiamata.
    let kind = unsafe { GetTimeZoneInformation(&mut tzi) };
    let bias = tzi.Bias
        + if kind == 2 {
            tzi.DaylightBias
        } else {
            tzi.StandardBias
        };
    -bias
}

fn import_sources() -> Vec<ImportSource> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return Vec::new();
    };
    let local = PathBuf::from(local);
    let mut out = Vec::new();
    for (browser, key) in [(Browser::Chrome, "chrome"), (Browser::Edge, "edge")] {
        for p in importer::detect_profiles(browser, &browser.user_data_dir(&local)) {
            out.push(ImportSource {
                browser: key.into(),
                profile_dir: p.dir.clone(),
                label: format!("{} - {}", browser.label(), p.name),
            });
        }
    }
    out
}

impl Library {
    /// Se il database non si apre, usa uno temporaneo e restituisce il motivo.
    pub fn new(
        paths: &AppPaths,
        kdf_profile: &str,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> (Self, Option<String>) {
        let (storage, warning) = match Storage::open(&paths.db()) {
            Ok(s) => (s, None),
            Err(e) => match Storage::open_in_memory() {
                Ok(s) => (
                    s,
                    Some(format!("Database non apribile ({e}): dati temporanei")),
                ),
                Err(e) => {
                    tracing::error!("storage: {e}");
                    std::process::exit(1);
                }
            },
        };
        // istanza unica: nessun download puo' essere ancora in corso dall'avvio precedente
        storage.exec(|db| log_err(db.downloads_mark_interrupted().map(|_| ())));
        let (tx, rx) = unbounded();
        let (hello_tx, hello_rx) = std::sync::mpsc::channel();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let vault_path = paths.vault();
        let status = if Vault::exists(&vault_path) {
            VaultStatus::Locked
        } else {
            VaultStatus::Missing
        };
        let key_path = paths.root().join("vault.key");
        let hello = Arc::new(WindowsHello);
        {
            let (hello, tx, wake) = (hello.clone(), tx.clone(), wake.clone());
            std::thread::Builder::new()
                .name("hello-probe".into())
                .spawn(move || {
                    let _ = tx.send(Event::HelloAvailable(hello.available()));
                    wake();
                })
                .ok();
        }
        let lib = Self {
            storage,
            data: PagesData {
                tz_offset_min: tz_offset_minutes(),
                vault_status: status,
                import_sources: import_sources(),
                hello_enabled: key_path.is_file(),
                ..PagesData::default()
            },
            top_sites: Vec::new(),
            dirty: true,
            vault: None,
            csv: None,
            vault_path,
            key_path,
            kdf_profile: kdf_profile.to_string(),
            hello,
            hello_tx,
            hello_rx,
            tx,
            rx,
            wake,
            history_query: String::new(),
            clipboard_clear_at: None,
            clipboard_secret: None,
            pending_bookmark_url: None,
            zoom_cache: std::collections::HashMap::new(),
        };
        lib.load_zooms();
        lib.refresh_bookmarks();
        lib.refresh_top_sites();
        (lib, warning)
    }

    fn load_zooms(&self) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        self.storage.query_async(
            |db| db.zoom_all().unwrap_or_default(),
            move |rows| {
                let _ = tx.send(Event::Zooms(rows));
                wake();
            },
        );
    }

    pub fn zoom_for(&self, host: &str) -> f64 {
        self.zoom_cache.get(host).copied().unwrap_or(1.0)
    }

    pub fn set_zoom(&mut self, host: &str, zoom: f64) {
        if host.is_empty() {
            return;
        }
        if (zoom - 1.0).abs() < 1e-6 {
            self.zoom_cache.remove(host);
        } else {
            self.zoom_cache.insert(host.to_string(), zoom);
        }
        let host = host.to_string();
        self.storage
            .exec(move |db| log_err(db.zoom_set(&host, zoom)));
    }

    // ---- scritture dal browser -------------------------------------------------------

    pub fn record_visit(&self, url: &str, title: &str) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        let (url, title) = (url.to_string(), title.to_string());
        self.storage
            .exec(move |db| log_err(db.history_visit(&url, &title, now_ms())));
    }

    pub fn record_title(&self, url: &str, title: &str) {
        if title.is_empty() || !url.starts_with("http") {
            return;
        }
        let (url, title) = (url.to_string(), title.to_string());
        self.storage
            .exec(move |db| log_err(db.history_set_title(&url, &title)));
    }

    pub fn download_started(&self, url: &str, path: &str) {
        let (url, path) = (url.to_string(), path.to_string());
        self.storage
            .exec(move |db| log_err(db.download_add(&url, &path).map(|_| ())));
    }

    pub fn download_finished(&self, url: &str, ok: bool, path: Option<&str>) {
        let (url, path) = (url.to_string(), path.map(str::to_string));
        let state = if ok { "done" } else { "failed" };
        self.storage
            .exec(move |db| log_err(db.download_finish(&url, state, path.as_deref())));
        self.refresh_downloads();
    }

    /// Download in corso spostato in un'altra cartella dalla finestra "Salva con nome".
    pub fn download_moved(&self, old: &str, new: &str) {
        let (old, new) = (old.to_string(), new.to_string());
        self.storage
            .exec(move |db| log_err(db.download_set_path(&old, &new)));
        self.refresh_downloads();
    }

    /// URL di un download dell'elenco, dal suo percorso finale.
    pub fn download_url_for(&self, path: &str) -> Option<String> {
        self.data
            .downloads
            .iter()
            .find(|d| d.path == path)
            .map(|d| d.url.clone())
    }

    /// Download in corso annullato dall'elenco (riga individuata dal percorso).
    pub fn download_cancelled_path(&self, path: &str) {
        let path = path.to_string();
        self.storage
            .exec(move |db| log_err(db.download_finish("", "cancelled", Some(&path))));
        self.refresh_downloads();
    }

    /// Download annullato dall'utente prima di iniziare (file eseguibile non confermato).
    pub fn download_cancelled(&self, url: &str) {
        let url = url.to_string();
        self.storage
            .exec(move |db| log_err(db.download_finish(&url, "cancelled", None)));
        self.refresh_downloads();
    }

    pub fn vault_matches(&self, page_url: &str) -> Vec<(String, String)> {
        self.vault
            .as_ref()
            .map(|v| {
                v.find_for_origin(page_url)
                    .into_iter()
                    .map(|e| (e.id.clone(), e.username.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn vault_credentials(&mut self, id: &str) -> Option<(String, String)> {
        let v = self.vault.as_mut()?;
        v.touch();
        v.get(id).map(|e| (e.username.clone(), e.password.clone()))
    }

    pub fn reload_after_sync(&self) {
        self.refresh_bookmarks();
        self.refresh_history();
        self.refresh_top_sites();
    }

    pub fn vault_entries(&self) -> Option<Vec<vault::Entry>> {
        self.vault.as_ref().map(|v| v.all_records().to_vec())
    }

    pub fn vault_merge(&mut self, remote: Vec<vault::Entry>) -> usize {
        let n = self
            .vault
            .as_mut()
            .and_then(|v| v.merge_records(remote).ok())
            .unwrap_or(0);
        if n > 0 {
            self.refresh_vault_view();
        }
        n
    }

    /// Quante voci ha l'archivio aperto (anche eliminate); `None` se e' bloccato.
    pub fn vault_count(&self) -> Option<usize> {
        self.vault.as_ref().map(|v| v.all_records().len())
    }

    pub fn vault_unlocked(&self) -> bool {
        self.vault.is_some()
    }

    pub fn vault_save_login(
        &mut self,
        url: &str,
        username: &str,
        password: &str,
    ) -> Result<(), String> {
        let v = self.vault.as_mut().ok_or("archivio bloccato")?;
        v.add("", url, username, password, "")
            .map_err(|e| e.to_string())?;
        self.refresh_vault_view();
        Ok(())
    }

    pub fn vault_has_login(&self, url: &str, username: &str, password: &str) -> bool {
        self.vault.as_ref().is_some_and(|v| {
            v.find_for_origin(url)
                .iter()
                .any(|e| e.username == username && e.password == password)
        })
    }

    /// C'e' gia' una password salvata per questo utente su questo sito (salvarne un'altra la
    /// sostituisce).
    pub fn vault_has_user(&self, url: &str, username: &str) -> bool {
        self.vault.as_ref().is_some_and(|v| {
            v.find_for_origin(url)
                .iter()
                .any(|e| e.username == username)
        })
    }

    // ---- aggiornamento dati ----------------------------------------------------------

    fn refresh_history(&self) {
        let (q, tx, wake) = (
            self.history_query.clone(),
            self.tx.clone(),
            self.wake.clone(),
        );
        self.storage.query_async(
            move |db| {
                let r = if q.trim().is_empty() {
                    db.history_recent(HISTORY_LIMIT)
                } else {
                    db.history_search(&q, HISTORY_LIMIT)
                };
                r.unwrap_or_default()
            },
            move |rows| {
                let _ = tx.send(Event::History(rows));
                wake();
            },
        );
    }

    pub fn refresh_top_sites(&self) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        self.storage.query_async(
            |db| db.history_top_sites(12).unwrap_or_default(),
            move |rows| {
                let _ = tx.send(Event::TopSites(rows));
                wake();
            },
        );
    }

    pub fn refresh_bookmarks(&self) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        self.storage.query_async(
            |db| db.bookmarks().unwrap_or_default(),
            move |rows| {
                let _ = tx.send(Event::Bookmarks(rows));
                wake();
            },
        );
    }

    pub fn refresh_downloads(&self) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        self.storage.query_async(
            |db| db.downloads(200).unwrap_or_default(),
            move |rows| {
                let _ = tx.send(Event::Downloads(rows));
                wake();
            },
        );
    }

    pub fn page_opened(&self, page: ui::model::NativePage) {
        use ui::model::NativePage::*;
        match page {
            History => self.refresh_history(),
            Bookmarks => self.refresh_bookmarks(),
            Downloads => self.refresh_downloads(),
            NewTab => self.refresh_top_sites(),
            Passwords | Google | Settings | Reader | Tool(_) => {}
        }
    }

    fn refresh_vault_view(&mut self) {
        self.data.vault_items.clear();
        if let Some(v) = &self.vault {
            let weak: std::collections::HashSet<String> = v.weak_ids().into_iter().collect();
            let dup: std::collections::HashSet<String> =
                v.duplicate_groups().into_iter().flatten().collect();
            self.data.vault_items = v
                .entries()
                .into_iter()
                .map(|e| VaultItem {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    origin: e.origin.clone(),
                    username: e.username.clone(),
                    weak: weak.contains(&e.id),
                    duplicate: dup.contains(&e.id),
                })
                .collect();
            self.data
                .vault_items
                .sort_by(|a, b| a.origin.cmp(&b.origin));
        }
        self.data.vault_status = match (&self.vault, Vault::exists(&self.vault_path)) {
            (Some(_), _) => VaultStatus::Unlocked,
            (None, true) => VaultStatus::Locked,
            (None, false) => VaultStatus::Missing,
        };
        self.dirty = true;
    }

    /// Da chiamare a ogni frame: raccoglie i risultati dei thread di lavoro e applica i timer.
    pub fn tick(&mut self, ctx: &egui::Context) -> Option<String> {
        let mut notice = None;
        while let Ok(ev) = self.rx.try_recv() {
            self.dirty = true;
            match ev {
                Event::History(rows) => {
                    self.data.history = rows
                        .into_iter()
                        .map(|r| HistoryItem {
                            id: r.id,
                            title: r.title,
                            url: r.url,
                            last_visit_ms: r.last_visit,
                            visits: r.visits,
                        })
                        .collect();
                }
                Event::TopSites(rows) => {
                    self.top_sites = rows.into_iter().map(|r| (r.title, r.url)).collect();
                }
                Event::Bookmarks(rows) => {
                    self.data.bookmarks = rows
                        .into_iter()
                        .map(|b| BookmarkItem {
                            id: b.uuid,
                            parent: b.parent,
                            title: b.title,
                            url: b.url,
                        })
                        .collect();
                }
                Event::BookmarkState { url, id } => {
                    self.pending_bookmark_url = None;
                    notice = Some(if id.is_some() {
                        format!("Segnalibro aggiunto: {url}")
                    } else {
                        format!("Segnalibro rimosso: {url}")
                    });
                    self.refresh_bookmarks();
                }
                Event::Downloads(rows) => {
                    self.data.downloads = rows
                        .into_iter()
                        .map(|d| DownloadItem {
                            url: d.url,
                            path: d.path,
                            state: d.state,
                            started_ms: d.started_at,
                        })
                        .collect();
                }
                Event::Imported(msg) => {
                    self.data.message = Some(msg.clone());
                    notice = Some(msg);
                    self.refresh_bookmarks();
                    self.refresh_top_sites();
                    self.refresh_history();
                }
                Event::VaultReady(Ok(v)) => {
                    self.data.message = v.restored_from_backup().then(|| {
                        "Il file dell'archivio era danneggiato: ripristinato dalla copia di sicurezza"
                            .to_string()
                    });
                    self.vault = Some(v);
                    self.refresh_vault_view();
                }
                Event::VaultReady(Err(e)) => {
                    self.data.message = Some(e);
                    self.refresh_vault_view();
                }
                Event::HelloAvailable(on) => self.data.hello_available = on,
                Event::Zooms(rows) => self.zoom_cache.extend(rows),
            }
        }
        while let Ok(ok) = self.hello_rx.try_recv() {
            self.dirty = true;
            if ok {
                self.unlock_with_hello_key();
            } else {
                self.data.message = Some("Verifica Windows Hello non riuscita".into());
            }
        }
        notice.or(self.timers(ctx))
    }

    /// Password da togliere dagli appunti e archivio da bloccare per inattivita'. Va chiamata
    /// anche a finestra nascosta, quando `tick` non gira: altrimenti chi copia una password e
    /// manda Chrust nell'area di notifica la lascia negli appunti, con l'archivio aperto.
    pub fn timers(&mut self, ctx: &egui::Context) -> Option<String> {
        let mut notice = None;
        if let Some(at) = self.clipboard_clear_at {
            if Instant::now() >= at {
                match self.clipboard_secret.take() {
                    Some(seq) => crate::dialogs::clear_clipboard_if_unchanged(seq),
                    None => ctx.copy_text(String::new()),
                }
                self.clipboard_clear_at = None;
            } else {
                ctx.request_repaint_after(at - Instant::now());
            }
        }
        if let Some(v) = &self.vault {
            if v.idle_exceeded(Duration::from_secs(
                AUTO_LOCK_SECS.load(std::sync::atomic::Ordering::Relaxed),
            )) {
                self.lock();
                notice = Some("Archivio password bloccato per inattivita".into());
            } else {
                ctx.request_repaint_after(Duration::from_secs(30));
            }
        }
        notice
    }

    /// La sessione di Windows si e' bloccata: archivio chiuso e password via dagli appunti.
    pub fn session_locked(&mut self) {
        if let Some(seq) = self.clipboard_secret.take() {
            crate::dialogs::clear_clipboard_if_unchanged(seq);
            self.clipboard_clear_at = None;
        }
        if self.vault.is_some() {
            self.lock();
        }
    }

    /// Password negli appunti: fuori dalla cronologia di Windows, via dopo 30 secondi.
    fn copy_secret(&mut self, env: &Env<'_>, text: &str) -> String {
        self.clipboard_secret = crate::dialogs::write_clipboard_secret(env.hwnd, text);
        if self.clipboard_secret.is_none() {
            // appunti occupati da un altro programma: almeno la copia normale
            env.ctx.copy_text(text.to_string());
        }
        self.clipboard_clear_at = Some(Instant::now() + CLIPBOARD_CLEAR);
        env.ctx.request_repaint_after(CLIPBOARD_CLEAR);
        "Password copiata (cancellazione dopo 30 s)".into()
    }

    pub fn lock(&mut self) {
        self.vault = None;
        self.data.generated = None;
        self.refresh_vault_view();
    }

    fn unlock_with_hello_key(&mut self) {
        let (path, key_path, tx, wake) = (
            self.vault_path.clone(),
            self.key_path.clone(),
            self.tx.clone(),
            self.wake.clone(),
        );
        std::thread::Builder::new()
            .name("vault-unlock".into())
            .spawn(move || {
                let result = std::fs::read(&key_path)
                    .map_err(|e| format!("chiave Windows Hello non leggibile: {e}"))
                    .and_then(|blob| Vault::key_from_protected(&blob).map_err(|e| e.to_string()))
                    .and_then(|key| Vault::unlock_with_key(&path, key).map_err(|e| e.to_string()));
                let _ = tx.send(Event::VaultReady(result));
                wake();
            })
            .ok();
    }

    // ---- azioni ----------------------------------------------------------------------

    /// Gestisce le azioni di questo modulo. Restituisce un avviso da mostrare, se presente.
    pub fn handle(&mut self, action: &Action, env: &Env<'_>) -> Option<String> {
        match action {
            Action::HistoryQuery(q) => {
                self.history_query = q.clone();
                self.refresh_history();
            }
            Action::HistoryDelete(id) => {
                let id = *id;
                self.storage.exec(move |db| {
                    let url = db.history_url(id).ok().flatten();
                    log_err(db.history_delete(id));
                    if let Some(u) = url {
                        crate::cloud::note_wipe(db, Some(&u));
                    }
                });
                self.data.history.retain(|h| h.id != id);
                self.dirty = true;
                self.refresh_top_sites();
            }
            Action::HistoryClear => {
                self.storage.exec(|db| {
                    log_err(db.history_delete_since(0).map(|_| ()));
                    crate::cloud::note_wipe(db, None);
                });
                self.data.history.clear();
                self.top_sites.clear();
                self.dirty = true;
            }
            Action::BookmarkToggle => return self.toggle_bookmark(env),
            Action::BookmarkRemove(id) => {
                let id = id.clone();
                self.storage
                    .exec(move |db| log_err(db.bookmark_remove(&id)));
                self.refresh_bookmarks();
            }
            Action::BookmarkRename { id, title } => {
                let (id, title) = (id.clone(), title.clone());
                self.storage
                    .exec(move |db| log_err(db.bookmark_rename(&id, &title)));
                self.refresh_bookmarks();
            }
            Action::BookmarkAddFolder(name) => {
                let name = name.trim().to_string();
                self.storage
                    .exec(move |db| log_err(db.bookmark_add(&name, None, None).map(|_| ())));
                self.refresh_bookmarks();
            }
            Action::DownloadsClear => {
                self.storage.exec(|db| log_err(db.downloads_clear()));
                self.data.downloads.clear();
                self.dirty = true;
            }
            Action::DownloadReveal(path) => {
                let _ = std::process::Command::new(common::sys::system_tool("explorer.exe"))
                    .arg(format!("/select,{path}"))
                    .spawn();
            }
            Action::DownloadOpen(path) => {
                let p = std::path::Path::new(path);
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
                // solo file completati registrati qui, mai eseguibili (vanno aperti da Esplora)
                let known = self
                    .data
                    .downloads
                    .iter()
                    .any(|d| d.path == *path && d.state == "done");
                if !known || name.is_none_or(|n| common::files::is_risky_file(&n)) {
                    return Some("Apri non disponibile per questo file: usa Mostra".into());
                }
                if !p.is_file() {
                    return Some("File non trovato: spostato o eliminato".into());
                }
                if let Err(e) = common::sys::open_with_explorer(p) {
                    return Some(format!("Apertura non riuscita: {e}"));
                }
            }
            Action::ImportBrowser {
                browser,
                profile_dir,
                bookmarks,
                history,
            } => self.import_browser(browser, profile_dir, *bookmarks, *history),
            Action::CopyText(text) => {
                crate::dialogs::write_clipboard_text(env.hwnd, text);
                env.ctx.copy_text(text.clone());
                self.clipboard_clear_at = None;
                self.clipboard_secret = None;
                return Some("Copiato negli appunti".into());
            }
            a => return self.handle_vault(a, env),
        }
        None
    }

    fn toggle_bookmark(&mut self, env: &Env<'_>) -> Option<String> {
        if !env.url.starts_with("http") {
            return None;
        }
        let (url, title) = (env.url.to_string(), env.title.to_string());
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        self.pending_bookmark_url = Some(url.clone());
        self.storage.query_async(
            {
                let url = url.clone();
                move |db| {
                    let existing = db.bookmark_for_url(&url).ok().flatten();
                    match existing {
                        Some(b) => {
                            let _ = db.bookmark_remove(&b.uuid);
                            None
                        }
                        None => {
                            let t = if title.is_empty() { url.clone() } else { title };
                            db.bookmark_add(&t, Some(&url), None).ok()
                        }
                    }
                }
            },
            move |id| {
                let _ = tx.send(Event::BookmarkState { url, id });
                wake();
            },
        );
        None
    }

    fn import_browser(&mut self, browser: &str, profile_dir: &str, bookmarks: bool, history: bool) {
        if !self
            .data
            .import_sources
            .iter()
            .any(|s| s.browser == browser && s.profile_dir == profile_dir)
        {
            return;
        }
        let Some(local) = std::env::var_os("LOCALAPPDATA") else {
            return;
        };
        let browser = if browser == "edge" {
            Browser::Edge
        } else {
            Browser::Chrome
        };
        let profile = browser
            .user_data_dir(std::path::Path::new(&local))
            .join(profile_dir);
        let (storage, tx, wake) = (self.storage.clone(), self.tx.clone(), self.wake.clone());
        let tmp = std::env::temp_dir().join("Chrust-import");
        std::thread::Builder::new()
            .name("import".into())
            .spawn(move || {
                let mut msg = Vec::new();
                if bookmarks {
                    match std::fs::read_to_string(profile.join("Bookmarks"))
                        .map_err(importer::ImportError::from)
                        .and_then(|t| importer::parse_bookmarks(&t))
                    {
                        Ok(items) => {
                            let n = storage
                                .query(move |db| db.import_bookmarks(&items).unwrap_or(0))
                                .unwrap_or(0);
                            msg.push(format!("{n} segnalibri"));
                        }
                        Err(e) => msg.push(format!("segnalibri non importati: {e}")),
                    }
                }
                if history {
                    match importer::read_history(&profile.join("History"), &tmp, 20_000) {
                        Ok(items) => {
                            let n = storage
                                .query(move |db| db.import_history(&items).unwrap_or(0))
                                .unwrap_or(0);
                            msg.push(format!("{n} voci di cronologia"));
                        }
                        Err(e) => msg.push(format!("cronologia non importata: {e}")),
                    }
                }
                let _ = std::fs::remove_dir_all(&tmp);
                let _ = tx.send(Event::Imported(format!("Importati: {}", msg.join(", "))));
                wake();
            })
            .ok();
    }

    fn handle_vault(&mut self, action: &Action, env: &Env<'_>) -> Option<String> {
        match action {
            Action::VaultCreate(master) | Action::VaultUnlock(master) => {
                let create = matches!(action, Action::VaultCreate(_));
                if create && !vault::master_acceptable(master) {
                    self.data.message = Some(
                        "Password principale troppo debole: usa almeno 8 caratteri misti (lettere, numeri, simboli) o una frase lunga".into(),
                    );
                    self.dirty = true;
                    return None;
                }
                let (master, path, profile, tx, wake) = (
                    zeroize::Zeroizing::new(master.clone()),
                    self.vault_path.clone(),
                    self.kdf_profile.clone(),
                    self.tx.clone(),
                    self.wake.clone(),
                );
                self.data.message = Some("Derivazione della chiave in corso".into());
                self.dirty = true;
                std::thread::Builder::new()
                    .name("vault-kdf".into())
                    .spawn(move || {
                        let r = if create {
                            Vault::create(&path, &master, KdfParams::for_profile(&profile))
                        } else {
                            Vault::unlock(&path, &master)
                        }
                        .map_err(|e| match e {
                            vault::VaultError::WrongPasswordOrTampered => {
                                "Password errata o file modificato".to_string()
                            }
                            e => e.to_string(),
                        });
                        let _ = tx.send(Event::VaultReady(r));
                        wake();
                    })
                    .ok();
            }
            Action::VaultFillWith(_) | Action::VaultSavePending | Action::VaultDismissPending => {}
            Action::VaultHello => {
                let v: Arc<dyn UserVerifier> = self.hello.clone();
                verify_async(
                    v,
                    env.hwnd,
                    "Sblocco archivio password Chrust".into(),
                    self.hello_tx.clone(),
                    {
                        let wake = self.wake.clone();
                        move || wake()
                    },
                );
            }
            Action::VaultLock => self.lock(),
            Action::VaultSetHello(on) => {
                let result = if *on {
                    match &self.vault {
                        Some(v) => v
                            .protected_key()
                            .map_err(|e| e.to_string())
                            .and_then(|blob| {
                                std::fs::write(&self.key_path, blob).map_err(|e| e.to_string())
                            }),
                        None => Err("archivio bloccato".into()),
                    }
                } else {
                    // anche dalle copie fatte prima degli aggiornamenti: spento vuol dire spento
                    if let Some(root) = self.key_path.parent() {
                        crate::update_guard::forget_in_copies(root, "vault.key");
                    }
                    match std::fs::remove_file(&self.key_path) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                        _ => Ok(()),
                    }
                };
                match result {
                    Ok(()) => self.data.hello_enabled = self.key_path.is_file(),
                    Err(e) => self.data.message = Some(format!("Windows Hello: {e}")),
                }
                self.dirty = true;
            }
            Action::VaultAdd {
                name,
                url,
                username,
                password,
                note,
            } => {
                let r = self.with_vault(|v| v.add(name, url, username, password, note).map(|_| ()));
                self.vault_result(r, "Voce salvata");
            }
            Action::VaultDelete(id) => {
                let r = self.with_vault(|v| v.remove(id).map(|_| ()));
                self.vault_result(r, "Voce eliminata");
            }
            Action::VaultCopy { id, password } => {
                let value = self.vault.as_mut().and_then(|v| {
                    v.touch();
                    v.get(id).map(|e| {
                        if *password {
                            e.password.clone()
                        } else {
                            e.username.clone()
                        }
                    })
                });
                if let Some(text) = value {
                    if *password {
                        return Some(self.copy_secret(env, &text));
                    }
                    crate::dialogs::write_clipboard_text(env.hwnd, &text);
                    env.ctx.copy_text(text);
                    self.clipboard_clear_at = None;
                    self.clipboard_secret = None;
                    return Some("Nome utente copiato negli appunti".into());
                }
            }
            // la password appena generata diventera' quella vera di un account
            Action::CopySecret(text) => return Some(self.copy_secret(env, text)),
            Action::VaultGenerate { length, symbols } => {
                let opts = vault::generator::GenOptions {
                    length: usize::from(*length),
                    symbols: *symbols,
                    ..Default::default()
                };
                self.data.generated = vault::generator::generate(opts).ok();
                self.dirty = true;
            }
            _ => {}
        }
        None
    }

    fn with_vault<T>(
        &mut self,
        f: impl FnOnce(&mut Vault) -> Result<T, vault::VaultError>,
    ) -> Result<T, String> {
        let v = self.vault.as_mut().ok_or("archivio bloccato")?;
        v.touch();
        f(v).map_err(|e| e.to_string())
    }

    fn vault_result(&mut self, r: Result<(), String>, ok: &str) {
        self.data.message = Some(match r {
            Ok(()) => ok.to_string(),
            Err(e) => e,
        });
        self.refresh_vault_view();
    }

    /// Anteprima di un file di password: soli conteggi. Il contenuto non resta in memoria.
    pub fn csv_preview(&mut self, path: &std::path::Path) -> Result<CsvPreview, String> {
        self.csv = None;
        let (stamp, file) = read_csv(path)?;
        let vault = self.vault.as_ref().ok_or("archivio bloccato")?;
        let mut out = CsvPreview {
            file: path
                .file_name()
                .map(|n| ui::safe_text::elide_end(&ui::safe_text::clean(&n.to_string_lossy()), 40))
                .unwrap_or_default(),
            skipped: file.skipped,
            lost: file.lost.iter().map(|l| ui::safe_text::clean(l)).collect(),
            ..CsvPreview::default()
        };
        count(&compare(vault, &file.items), &mut out);
        self.csv = Some((path.to_path_buf(), stamp));
        Ok(out)
    }

    /// Importa il file dell'anteprima, se nel frattempo non e' cambiato. Dice quante password ha
    /// aggiunto e se nel file non resta nulla che non sia anche nell'archivio: l'archivio puo'
    /// essere cambiato dopo l'anteprima, quindi si riconta.
    pub fn csv_import(&mut self) -> Result<(usize, bool), String> {
        let (path, before) = self.csv.clone().ok_or("nessun file scelto")?;
        let (now, file) = read_csv(&path)?;
        if now != before {
            return Err("il file e' cambiato dopo l'anteprima: sceglilo di nuovo".into());
        }
        let vault = self.vault.as_ref().ok_or("archivio bloccato")?;
        let known = compare(vault, &file.items);
        let mut now = CsvPreview {
            skipped: file.skipped,
            lost: file.lost.clone(),
            ..CsvPreview::default()
        };
        count(&known, &mut now);
        let items: Vec<_> = file
            .items
            .into_iter()
            .zip(known)
            .filter(|(_, k)| *k == Known::New)
            .map(|(c, _)| (c.name, c.url, c.username, c.password, c.note))
            .collect();
        let n = self.with_vault(|v| v.import(&items))?;
        self.refresh_vault_view();
        Ok((n, now.complete() && n == now.new))
    }

    /// Elimina il CSV importato, solo se e' ancora quello.
    pub fn csv_delete(&mut self) -> Result<(), String> {
        let (path, before) = self.csv.take().ok_or("nessun file da eliminare")?;
        if stamp(&path)? != before {
            return Err("Il file CSV e' cambiato dopo l'importazione: non l'ho eliminato.".into());
        }
        importer::secure_delete(&path)
            .map_err(|_| "Il file CSV non si e' eliminato: e' ancora li', in chiaro.".to_string())
    }

    pub fn csv_forget(&mut self) {
        self.csv = None;
    }
}

/// Dimensione e data: se cambiano, il file non e' piu' quello dell'anteprima.
type Stamp = (u64, Option<std::time::SystemTime>);

fn stamp(path: &std::path::Path) -> Result<Stamp, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| "il file non si legge")?;
    if !meta.is_file() {
        return Err("percorso non valido (collegamento o cartella)".into());
    }
    Ok((meta.len(), meta.modified().ok()))
}

fn read_csv(path: &std::path::Path) -> Result<(Stamp, importer::PasswordFile), String> {
    let stamp = stamp(path)?;
    if stamp.0 > importer::MAX_PASSWORD_FILE {
        return Err("il file e' troppo grande per essere un elenco di password".into());
    }
    let text = std::fs::read_to_string(path).map(zeroize::Zeroizing::new);
    let text = text.map_err(|_| "il file non e' un testo leggibile")?;
    let file = importer::parse_password_csv(&text).map_err(|e| match e {
        importer::ImportError::Csv(why) => why,
        _ => "il file non si legge".into(),
    })?;
    Ok((stamp, file))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    New,
    Same,
    /// Stessa password, ma con una nota che nell'archivio non c'e'.
    OtherNote,
    Different,
    /// Indirizzo di un'app o illeggibile: l'archivio non lo accetta.
    Unusable,
}

fn count(known: &[Known], out: &mut CsvPreview) {
    for kind in known {
        *match kind {
            Known::New => &mut out.new,
            Known::Same => &mut out.same,
            Known::OtherNote => &mut out.notes,
            Known::Different => &mut out.different,
            Known::Unusable => &mut out.skipped,
        } += 1;
    }
}

/// Confronta con l'archivio e con le righe precedenti: una password gia' salvata non si tocca.
fn compare(vault: &Vault, items: &[importer::ImportedCredential]) -> Vec<Known> {
    let mut seen: std::collections::HashMap<(String, &str), (&str, &str)> = vault
        .entries()
        .into_iter()
        .map(|e| ((e.origin.clone(), &*e.username), (&*e.password, &*e.note)))
        .collect();
    items
        .iter()
        .map(|c| {
            let Some(origin) = vault::normalize_origin(&c.url) else {
                return Known::Unusable;
            };
            let key = (origin, &*c.username);
            match seen.get(&key) {
                Some((p, _)) if **p != *c.password => Known::Different,
                Some((_, note)) if !c.note.trim().is_empty() && **note != *c.note => {
                    Known::OtherNote
                }
                Some(_) => Known::Same,
                None => {
                    seen.insert(key, (&c.password, &c.note));
                    Known::New
                }
            }
        })
        .collect()
}

fn log_err<T>(r: Result<T, storage::StorageError>) {
    if let Err(e) = r {
        tracing::warn!("storage: {e}");
    }
}
