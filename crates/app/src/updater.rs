//! Aggiornamento automatico da GitHub Releases.
//!
//! 1. Un thread controlla l'ultima release (all'avvio e ogni 6 ore, o su richiesta).
//! 2. Se la versione e' piu' nuova, l'app mostra il popup; "Aggiorna ora" scarica `Chrust.exe`
//!    accanto all'eseguibile in uso, verificando dimensione, intestazione PE e SHA-256.
//! 3. L'exe in uso viene rinominato in `.old` (Windows lo consente anche se e' in esecuzione),
//!    il nuovo prende il suo posto e viene avviato con `--after-update --wait-pid <pid>`:
//!    attende la chiusura di questo processo e riapre le schede salvate.

use anyhow::{Context, Result, bail};
use crossbeam_channel::{Receiver, Sender, unbounded};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Repository ufficiale da cui arrivano gli aggiornamenti.
pub const REPO: &str = "carcifosupr3mo/CHRUST";
/// Nome dell'eseguibile pubblicato in ogni release.
pub const ASSET: &str = "Chrust.exe";
/// File con lo SHA-256 dell'eseguibile (`<hex>  Chrust.exe`).
pub const SUM_ASSET: &str = "Chrust.exe.sha256";
const MIN_EXE: u64 = 1024 * 1024;
const MAX_EXE: u64 = 256 * 1024 * 1024;
const RECHECK: Duration = Duration::from_secs(6 * 3600);
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(4);

/// Indirizzi da cui leggere la release (diversi solo nel selftest).
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub latest_api: String,
    /// Prefisso obbligatorio per gli URL dei file da scaricare.
    pub download_prefix: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            latest_api: format!("https://api.github.com/repos/{REPO}/releases/latest"),
            download_prefix: format!("https://github.com/{REPO}/releases/download/"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub exe_url: String,
    pub size: u64,
    /// SHA-256 dichiarato dall'API (campo `digest`), se presente.
    pub sha256: Option<String>,
    /// URL del file `.sha256`, se pubblicato.
    pub sum_url: Option<String>,
}

#[derive(Debug)]
pub enum Msg {
    Available(Release),
    UpToDate {
        manual: bool,
    },
    CheckFailed {
        manual: bool,
        error: String,
    },
    Progress {
        done: u64,
        total: u64,
    },
    /// File scaricato e il suo SHA-256 verificato (ricontrollato prima di installarlo).
    Downloaded(PathBuf, String),
    DownloadFailed(String),
}

pub struct Updater {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    wake: Arc<dyn Fn() + Send + Sync>,
    endpoints: Endpoints,
    /// Richieste di controllo al thread periodico (true = chiesto dall'utente).
    poke: Option<Sender<bool>>,
    auto: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    pub downloading: bool,
}

impl Updater {
    /// `periodic`: avvia il thread che controlla all'avvio e ogni 6 ore (spento nel selftest).
    pub fn new(wake: impl Fn() + Send + Sync + 'static, auto: bool, periodic: bool) -> Self {
        let (tx, rx) = unbounded();
        let mut me = Self {
            tx,
            rx,
            wake: Arc::new(wake),
            endpoints: Endpoints::default(),
            poke: None,
            auto: Arc::new(AtomicBool::new(auto)),
            cancel: Arc::new(AtomicBool::new(false)),
            downloading: false,
        };
        if periodic {
            me.start_periodic();
        }
        me
    }

    fn start_periodic(&mut self) {
        let (poke_tx, poke_rx) = unbounded::<bool>();
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let auto = self.auto.clone();
        let ep = self.endpoints.clone();
        let spawned = std::thread::Builder::new()
            .name("updater".into())
            .spawn(move || {
                let mut manual = match poke_rx.recv_timeout(FIRST_CHECK_DELAY) {
                    Ok(m) => m,
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => false,
                    Err(_) => return,
                };
                loop {
                    if manual || auto.load(Ordering::Relaxed) {
                        let _ = tx.send(check_msg(&ep, manual));
                        wake();
                    }
                    manual = match poke_rx.recv_timeout(RECHECK) {
                        Ok(m) => m,
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => false,
                        Err(_) => return,
                    };
                }
            });
        match spawned {
            Ok(_) => self.poke = Some(poke_tx),
            Err(e) => tracing::warn!("updater thread: {e}"),
        }
    }

    pub fn set_auto(&self, on: bool) {
        self.auto.store(on, Ordering::Relaxed);
    }

    /// Solo selftest: legge le release da un altro indirizzo.
    pub fn set_endpoints(&mut self, ep: Endpoints) {
        self.endpoints = ep;
    }

    /// Controllo immediato chiesto dall'utente (o dal selftest).
    pub fn check_now(&self) {
        if let Some(p) = &self.poke
            && p.send(true).is_ok()
        {
            return;
        }
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let ep = self.endpoints.clone();
        let _ = std::thread::Builder::new()
            .name("updater-check".into())
            .spawn(move || {
                let _ = tx.send(check_msg(&ep, true));
                wake();
            });
    }

    /// Scarica `rel` accanto a `exe` (file `<exe>.update`), verificandolo.
    pub fn download(&mut self, rel: Release, exe: PathBuf) {
        if self.downloading {
            return;
        }
        self.downloading = true;
        self.cancel.store(false, Ordering::Relaxed);
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let cancel = self.cancel.clone();
        let ep = self.endpoints.clone();
        let spawned = std::thread::Builder::new()
            .name("updater-download".into())
            .spawn(move || {
                let progress = |done, total| {
                    let _ = tx.send(Msg::Progress { done, total });
                    wake();
                };
                let msg = match download_release(&ep, &rel, &exe, &cancel, progress) {
                    Ok((p, h)) => Msg::Downloaded(p, h),
                    Err(e) => Msg::DownloadFailed(format!("{e:#}")),
                };
                let _ = tx.send(msg);
                wake();
            });
        if let Err(e) = spawned {
            self.downloading = false;
            let _ = self.tx.send(Msg::DownloadFailed(e.to_string()));
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn try_recv(&mut self) -> Option<Msg> {
        let m = self.rx.try_recv().ok()?;
        if matches!(m, Msg::Downloaded(..) | Msg::DownloadFailed(_)) {
            self.downloading = false;
        }
        Some(m)
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(format!("Chrust-Updater/{}", crate::install::VERSION))
        .build()
        .into()
}

fn check_msg(ep: &Endpoints, manual: bool) -> Msg {
    match fetch_latest(ep) {
        Ok(Some(rel)) => Msg::Available(rel),
        Ok(None) => Msg::UpToDate { manual },
        Err(e) => {
            tracing::info!("controllo aggiornamenti: {e:#}");
            Msg::CheckFailed {
                manual,
                error: format!("{e:#}"),
            }
        }
    }
}

fn fetch_latest(ep: &Endpoints) -> Result<Option<Release>> {
    let mut resp = agent(Duration::from_secs(20))
        .get(&ep.latest_api)
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("impossibile contattare GitHub (verifica la connessione)")?;
    let text = resp
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_string()
        .context("risposta di GitHub non leggibile")?;
    let json: serde_json::Value =
        serde_json::from_str(&text).context("risposta di GitHub non valida")?;
    parse_release(&json, crate::install::VERSION, &ep.download_prefix)
}

/// Estrae la release se e' piu' nuova di `current` e pubblica un `Chrust.exe` valido.
pub fn parse_release(
    json: &serde_json::Value,
    current: &str,
    prefix: &str,
) -> Result<Option<Release>> {
    if json["draft"].as_bool() == Some(true) || json["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let tag = json["tag_name"]
        .as_str()
        .context("release senza versione")?;
    let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    if !is_newer(&version, current) {
        return Ok(None);
    }
    let assets = json["assets"].as_array().context("release senza file")?;
    let find = |name: &str| assets.iter().find(|a| a["name"].as_str() == Some(name));
    let exe = find(ASSET).with_context(|| format!("la release {tag} non contiene {ASSET}"))?;
    let url_ok = |u: &str, name: &str| asset_url_ok(u, prefix, name);
    let exe_url = exe["browser_download_url"]
        .as_str()
        .filter(|u| url_ok(u, ASSET))
        .context("indirizzo di download non attendibile")?
        .to_string();
    let size = exe["size"].as_u64().unwrap_or(0);
    let sha256 = exe["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .and_then(parse_hex_digest);
    let sum_url = find(SUM_ASSET)
        .and_then(|a| a["browser_download_url"].as_str())
        .filter(|u| url_ok(u, SUM_ASSET))
        .map(str::to_string);
    if sha256.is_none() && sum_url.is_none() {
        bail!("la release {tag} non pubblica lo SHA-256 di {ASSET}");
    }
    let notes: String = json["body"]
        .as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(600)
        .collect();
    Ok(Some(Release {
        version,
        notes,
        exe_url,
        size,
        sha256,
        sum_url,
    }))
}

/// `<prefix><tag>/<name>` con un tag fatto solo di lettere, cifre, `.`, `-`, `_`.
fn asset_url_ok(url: &str, prefix: &str, name: &str) -> bool {
    let Some((tag, file)) = url.strip_prefix(prefix).and_then(|r| r.split_once('/')) else {
        return false;
    };
    file == name
        && !tag.is_empty()
        && tag.len() <= 64
        && !tag.contains("..")
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn version_tuple(v: &str) -> Option<Vec<u64>> {
    let core = v.split(['-', '+']).next()?;
    core.split('.').map(|p| p.trim().parse().ok()).collect()
}

/// `candidate` > `current` confrontando i numeri (1.10.0 > 1.9.3).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (version_tuple(candidate), version_tuple(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

/// Primi 64 caratteri esadecimali (formato `sha256sum`/`Get-FileHash`), in minuscolo.
pub fn parse_hex_digest(s: &str) -> Option<String> {
    let h: String = s.trim().chars().take(64).collect();
    (h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Percorso del file scaricato accanto all'eseguibile.
pub fn staged_path(exe: &Path) -> PathBuf {
    let name = exe
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ASSET.into());
    exe.with_file_name(format!("{name}.update"))
}

fn download_release(
    ep: &Endpoints,
    rel: &Release,
    exe: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(u64, u64),
) -> Result<(PathBuf, String)> {
    let agent = agent(Duration::from_secs(30 * 60));
    let expected = match &rel.sha256 {
        Some(h) => h.clone(),
        None => {
            let url = rel.sum_url.as_deref().context("SHA-256 mancante")?;
            if !asset_url_ok(url, &ep.download_prefix, SUM_ASSET) {
                bail!("indirizzo dello SHA-256 non attendibile");
            }
            let text = agent
                .get(url)
                .call()
                .context("download dello SHA-256 non riuscito")?
                .body_mut()
                .with_config()
                .limit(4096)
                .read_to_string()
                .context("SHA-256 non leggibile")?;
            parse_hex_digest(&text).context("file SHA-256 non valido")?
        }
    };
    if !asset_url_ok(&rel.exe_url, &ep.download_prefix, ASSET) {
        bail!("indirizzo di download non attendibile");
    }
    let mut resp = agent
        .get(&rel.exe_url)
        .call()
        .context("download dell'aggiornamento non riuscito")?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(rel.size);
    if total > MAX_EXE || (rel.size > 0 && total != rel.size) {
        bail!("dimensione dell'aggiornamento inattesa ({total} byte)");
    }
    let staged = staged_path(exe);
    let _ = std::fs::remove_file(&staged);
    let result = (|| -> Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)
            .with_context(|| format!("impossibile scrivere {}", staged.display()))?;
        let mut reader = resp.body_mut().with_config().limit(MAX_EXE).reader();
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut done: u64 = 0;
        let mut head = [0u8; 2];
        let mut last_report = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                bail!("download annullato");
            }
            let n = reader.read(&mut buf).context("connessione interrotta")?;
            if n == 0 {
                break;
            }
            if done < 2 {
                for (i, b) in buf[..n].iter().enumerate().take(2 - done as usize) {
                    head[done as usize + i] = *b;
                }
            }
            hasher.update(&buf[..n]);
            file.write_all(&buf[..n])
                .context("scrittura dell'aggiornamento")?;
            done += n as u64;
            if done - last_report >= 256 * 1024 {
                last_report = done;
                progress(done, total);
            }
        }
        file.flush()?;
        file.sync_all().ok();
        progress(done, total);
        if done < MIN_EXE || (total > 0 && done != total) || &head != b"MZ" {
            bail!("il file scaricato non e' un eseguibile valido");
        }
        let got = hex(&hasher.finalize());
        if got != expected {
            bail!("verifica SHA-256 fallita: file corrotto o manomesso");
        }
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&staged);
        return Err(e);
    }
    Ok((staged, expected))
}

fn file_sha256(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path).context("aggiornamento scaricato non leggibile")?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// Mette `staged` al posto di `exe` (il vecchio diventa `<exe>.old`, rimosso al prossimo avvio).
pub fn swap_in(staged: &Path, exe: &Path) -> Result<()> {
    let name = exe
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ASSET.into());
    let mut old = exe.with_file_name(format!("{name}.old"));
    let _ = std::fs::remove_file(&old);
    if std::fs::rename(exe, &old).is_err() {
        old = exe.with_file_name(format!("{name}.old.{}", std::process::id()));
        std::fs::rename(exe, &old)
            .context("impossibile sostituire l'eseguibile (cartella protetta o file in uso)")?;
    }
    if let Err(e) = std::fs::rename(staged, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(e).context("installazione dell'aggiornamento non riuscita");
    }
    Ok(())
}

/// Installa l'aggiornamento scaricato e avvia la nuova versione, che attende la chiusura di
/// questo processo e riapre le schede. Il chiamante deve poi uscire.
pub fn install_and_relaunch(staged: &Path, sha256: &str) -> Result<()> {
    let exe = std::env::current_exe().context("percorso dell'eseguibile")?;
    // il file potrebbe essere cambiato tra il download e il clic: si ricontrolla
    if file_sha256(staged)? != sha256 {
        bail!("verifica SHA-256 fallita: file corrotto o manomesso");
    }
    swap_in(staged, &exe)?;
    std::process::Command::new(&exe)
        .args([
            "--after-update",
            "--wait-pid",
            &std::process::id().to_string(),
        ])
        .spawn()
        .context("avvio della nuova versione non riuscito")?;
    Ok(())
}

/// Rimuove `.old` e download interrotti accanto all'eseguibile in uso.
pub fn cleanup_beside_exe() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else {
        return;
    };
    let name = name.to_string_lossy().to_string();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let f = e.file_name().to_string_lossy().to_string();
        let leftover = f
            .strip_prefix(&name)
            .is_some_and(|rest| rest == ".update" || rest.starts_with(".old"));
        if leftover {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Attende (al massimo `timeout`) che il processo `pid` termini.
pub fn wait_for_exit(pid: u32, timeout: Duration) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    if pid == std::process::id() {
        return;
    }
    // SAFETY: handle aperto con il solo diritto SYNCHRONIZE, usato e chiuso qui.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            return; // gia' terminato
        };
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let _ = WaitForSingleObject(h, ms);
        let _ = CloseHandle(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_json(tag: &str, prefix: &str) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag,
            "body": "Novita'\u{0007}: popup aggiornamenti",
            "assets": [
                {"name": "Chrust.exe", "size": 5_000_000,
                 "browser_download_url": format!("{prefix}{tag}/Chrust.exe")},
                {"name": "Chrust.exe.sha256", "size": 80,
                 "browser_download_url": format!("{prefix}{tag}/Chrust.exe.sha256")}
            ]
        })
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("1.10.0", "1.9.3"));
        assert!(is_newer("2.0", "1.99.99"));
        assert!(is_newer("1.3.0", "1.2.4"));
        assert!(!is_newer("1.2.4", "1.2.4"));
        assert!(!is_newer("1.2.0", "1.2.4"));
        assert!(!is_newer("abc", "1.0.0"));
        assert!(is_newer("1.3.0-beta", "1.2.0"));
    }

    #[test]
    fn newer_release_is_offered_with_checksum() {
        let ep = Endpoints::default();
        let r = parse_release(
            &release_json("v9.0.0", &ep.download_prefix),
            "1.3.0",
            &ep.download_prefix,
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.version, "9.0.0");
        assert!(r.exe_url.ends_with("/v9.0.0/Chrust.exe"));
        assert!(r.sum_url.is_some());
        assert!(!r.notes.contains('\u{0007}'));
        // stessa versione: niente popup
        let same = parse_release(
            &release_json("v1.3.0", &ep.download_prefix),
            "1.3.0",
            &ep.download_prefix,
        );
        assert!(same.unwrap().is_none());
    }

    #[test]
    fn foreign_urls_and_missing_checksum_are_refused() {
        let ep = Endpoints::default();
        let evil = release_json("v9.0.0", "https://evil.example/");
        assert!(parse_release(&evil, "1.0.0", &ep.download_prefix).is_err());
        let p = &ep.download_prefix;
        assert!(asset_url_ok(&format!("{p}v1.3.0/Chrust.exe"), p, ASSET));
        assert!(!asset_url_ok(&format!("{p}%2e%2e/x/Chrust.exe"), p, ASSET));
        assert!(!asset_url_ok(&format!("{p}v1/Other.exe"), p, ASSET));
        assert!(!asset_url_ok(&format!("{p}a/b/Chrust.exe"), p, ASSET));
        let mut no_sum = release_json("v9.0.0", &ep.download_prefix);
        no_sum["assets"].as_array_mut().unwrap().pop();
        assert!(parse_release(&no_sum, "1.0.0", &ep.download_prefix).is_err());
        // il campo digest dell'API basta come checksum
        no_sum["assets"][0]["digest"] = serde_json::json!(format!("sha256:{}", "AB".repeat(32)));
        let r = parse_release(&no_sum, "1.0.0", &ep.download_prefix)
            .unwrap()
            .unwrap();
        assert_eq!(r.sha256.as_deref(), Some("ab".repeat(32).as_str()));
        let mut pre = release_json("v9.0.0", &ep.download_prefix);
        pre["prerelease"] = serde_json::json!(true);
        assert!(
            parse_release(&pre, "1.0.0", &ep.download_prefix)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn digest_file_formats() {
        let h = "a".repeat(64);
        assert_eq!(
            parse_hex_digest(&format!("{h}  Chrust.exe\n")),
            Some(h.clone())
        );
        assert_eq!(parse_hex_digest(&h.to_uppercase()), Some(h));
        assert_eq!(parse_hex_digest("zz"), None);
    }

    #[test]
    fn swap_keeps_old_binary_and_cleanup_targets_only_leftovers() {
        let dir = std::env::temp_dir().join(format!("chrust-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Chrust.exe");
        std::fs::write(&exe, b"old").unwrap();
        let staged = staged_path(&exe);
        assert!(staged.ends_with("Chrust.exe.update"));
        std::fs::write(&staged, b"new").unwrap();
        swap_in(&staged, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(dir.join("Chrust.exe.old")).unwrap(), b"old");
        assert!(!staged.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
