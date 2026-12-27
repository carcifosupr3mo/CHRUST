//! Aggiornamenti annullabili: la versione precedente sorveglia l'avvio della nuova.
//!
//! 1. Chrust (vecchio) scambia gli eseguibili, scrive `update\pending.json` e avvia se stesso,
//!    ora chiamato `Chrust.exe.old`, con `--watch-update`.
//! 2. Il sorvegliante attende la chiusura, copia database e impostazioni, avvia la nuova versione.
//! 3. La nuova versione, dopo alcuni secondi di funzionamento regolare, cancella `pending.json`:
//!    e' la conferma. Se invece si chiude, si blocca o va in crash, il sorvegliante rimette
//!    programma e dati di prima e riapre Chrust con le sue schede.
//! 4. Se il sorvegliante non c'e' piu' (PC spento a meta'), dopo tre avvii non confermati e' la
//!    nuova versione stessa a chiedere il ripristino. Un ripristino interrotto riprende al primo
//!    avvio: `pending.json` sparisce solo quando programma e dati sono al loro posto.

use anyhow::{Context, Result, bail};
use common::paths::AppPaths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Tempo massimo concesso alla nuova versione per confermare di funzionare.
const TRIAL: Duration = Duration::from_secs(180);
/// Avvii non confermati oltre i quali la nuova versione rinuncia da sola.
const MAX_STARTS: u32 = 3;
/// Avvii che il sorvegliante concede a una versione che si chiude subito.
const WATCHED_STARTS: u32 = 2;
/// Copie dei dati conservate dopo gli aggiornamenti riusciti.
const KEEP_COPIES: usize = 2;

/// File di dati copiati prima di un aggiornamento, oltre al database. Un test controlla che
/// ogni file usato dal programma stia qui o tra quelli esclusi di proposito.
const DATA_FILES: [&str; 15] = [
    "settings.toml",
    "theme.toml",
    "session.json",
    "session.bak.json",
    "vault.bin",
    "vault.bin.bak",
    // insieme a impostazioni e regole: da solo farebbe sembrare nuove le voci vecchie, che la
    // sincronizzazione manderebbe agli altri PC
    "sync_state.json",
    "rules.json",
    "extensions.json",
    "apps.json",
    "procedure.bin",
    "siti.bin",
    "sites.json",
    "da-eliminare.json",
    "filters/user.txt",
];

/// Non si copiano: (file, motivo).
#[cfg(test)]
const NOT_COPIED: [(&str, &str); 13] = [
    ("rustpass.bin", "quale voce usare: si richiede con un clic"),
    (
        "vault.key",
        "chiave: in una copia riaprirebbe l'archivio dopo aver spento Windows Hello",
    ),
    ("sync.key", "chiave: resta solo quella in uso"),
    ("Chrust.db", "copiato a parte, con l'API di SQLite"),
    (
        "memoria.db",
        "indice locale fino a centinaia di MB, senza migrazioni",
    ),
    ("instance.lock", "vale solo per il processo in corso"),
    ("session.lock", "blocco tra finestre, sempre vuoto"),
    ("profilo.uso", "vale solo per il processo in corso"),
    ("webview.pid", "vale solo per il processo in corso"),
    ("avvio.txt", "conta gli avvii falliti, non e' un dato"),
    ("ripara.txt", "richiesta di controllo al prossimo avvio"),
    (
        "prova-scrittura.tmp",
        "dura un istante, durante l'autodiagnosi",
    ),
    ("no-install-prompt", "risposta a una domanda gia' fatta"),
];

/// Vero mentre questa versione deve ancora dimostrare di funzionare.
static ON_TRIAL: AtomicBool = AtomicBool::new(false);

pub fn on_trial() -> bool {
    ON_TRIAL.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub from: String,
    pub to: String,
    pub exe: PathBuf,
    /// Vecchio eseguibile, rinominato.
    pub old: PathBuf,
    pub sha256: String,
    pub signature: String,
    /// Copia dei dati fatta prima del primo avvio della nuova versione.
    pub copy: Option<PathBuf>,
    pub starts: u32,
    /// Processo sorvegliante, se c'e'.
    #[serde(default)]
    pub watcher: Option<u32>,
    /// Ripristino iniziato: da completare anche dopo uno spegnimento.
    #[serde(default)]
    pub restoring: bool,
}

/// Ultimo file scritto in una copia: senza, la copia e' incompleta e non si usa.
const COPY_DONE: &str = "copia-completa";

fn update_dir(paths: &AppPaths) -> PathBuf {
    paths.root().join("update")
}

fn pending_path(paths: &AppPaths) -> PathBuf {
    update_dir(paths).join("pending.json")
}

fn blocked_path(paths: &AppPaths) -> PathBuf {
    update_dir(paths).join("versioni-difettose.txt")
}

/// Toglie `name` da ogni copia dei dati: cio' che si e' spento non torna con un ripristino.
pub fn forget_in_copies(root: &Path, name: &str) {
    let dirs = std::fs::read_dir(root.join("backup"));
    for e in dirs.into_iter().flatten().flatten() {
        let dir = e.file_name().to_string_lossy().into_owned();
        if dir.starts_with("aggiornamento-") || dir.starts_with("scartati-") {
            let _ = std::fs::remove_file(e.path().join(name));
        }
    }
}

/// Il programma di questa installazione, anche quando gira la copia rinominata `.old`.
fn program_path(paths: &AppPaths) -> Option<PathBuf> {
    if cfg!(test) {
        return Some(paths.root().join(common::EXE_NAME));
    }
    let exe = std::env::current_exe().ok()?;
    let name = exe.file_name()?.to_string_lossy().into_owned();
    let cut = name
        .to_lowercase()
        .find(".exe.old")
        .map_or(name.len(), |i| i + 4);
    Some(exe.with_file_name(&name[..cut]))
}

impl Pending {
    pub fn load(paths: &AppPaths) -> Option<Self> {
        let p: Self = serde_json::from_slice(&std::fs::read(pending_path(paths)).ok()?).ok()?;
        p.credible(paths, &program_path(paths)?).then_some(p)
    }

    /// Da questo file dipende quale programma si avvia e quali dati si rimettono al loro posto:
    /// deve parlare di questa installazione e delle sue copie, o non vale niente.
    fn credible(&self, paths: &AppPaths, program: &Path) -> bool {
        let low = |p: &Path| p.to_string_lossy().to_lowercase();
        let version = |v: &str| {
            v.len() <= 32
                && v.split('.').count() >= 2
                && v.split('.')
                    .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        };
        let old_ok = low(&self.old)
            .strip_prefix(&format!("{}.old", low(program)))
            .is_some_and(|rest| {
                rest.is_empty()
                    || rest
                        .strip_prefix('.')
                        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            });
        let copy_ok = self.copy.as_ref().is_none_or(|c| {
            c.parent()
                .is_some_and(|d| low(d) == low(&paths.root().join("backup")))
                && c.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("aggiornamento-"))
        });
        low(&self.exe) == low(program)
            && old_ok
            && copy_ok
            && version(&self.from)
            && version(&self.to)
    }

    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        std::fs::create_dir_all(update_dir(paths))?;
        let text = serde_json::to_vec_pretty(self)?;
        common::fsutil::write_atomic(&pending_path(paths), &text)
            .context("registrazione dell'aggiornamento")
    }

    /// Copia i dati una sola volta: un secondo avvio non deve copiare dati gia' migrati.
    fn ensure_copy(&mut self, paths: &AppPaths) -> Result<()> {
        if self.copy.is_none() {
            self.copy = Some(copy_data(
                paths,
                &format!("aggiornamento-{}-{}", self.from, stamp()),
            )?);
            self.save(paths)?;
        }
        Ok(())
    }
}

fn stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Diario degli aggiornamenti: il sorvegliante non usa il log del browser.
fn note(paths: &AppPaths, text: &str) {
    use std::io::Write;
    tracing::info!("aggiornamento: {text}");
    let file = paths.logs().join("aggiornamenti.log");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::remove_file(&file);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        let _ = writeln!(f, "{} {text}", stamp());
    }
}

/// Copia database e file di dati in `backup\<name>\`.
pub fn copy_data(paths: &AppPaths, name: &str) -> Result<PathBuf> {
    let dir = paths.root().join("backup").join(name);
    std::fs::create_dir_all(&dir).with_context(|| format!("creazione di {}", dir.display()))?;
    if paths.db().exists() {
        let copy = dir.join("Chrust.db");
        if copy.exists() {
            std::fs::remove_file(&copy)?;
        }
        storage::copy_database(&paths.db(), &copy).context("copia del database")?;
    }
    for f in DATA_FILES {
        let src = paths.root().join(f);
        if src.is_file() {
            let dst = dir.join(f);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(&src, dst).with_context(|| format!("copia di {f}"))?;
        }
    }
    common::fsutil::write_atomic(&dir.join(COPY_DONE), b"").context("chiusura della copia")?;
    Ok(dir)
}

/// Rimette i dati della copia. Quelli sostituiti restano in `backup\scartati-<data>\`, cosi'
/// nulla va perso; i file nati dopo la copia vengono solo spostati li'.
pub fn restore_data(paths: &AppPaths, copy: &Path) -> Vec<String> {
    if !copy.join(COPY_DONE).is_file() {
        // copia sparita o incompleta: i dati attuali valgono di piu'
        return vec![format!("copia non utilizzabile: {}", copy.display())];
    }
    let aside = paths
        .root()
        .join("backup")
        .join(format!("scartati-{}", stamp()));
    let mut problems = Vec::new();
    let db = copy.join("Chrust.db");
    if db.exists()
        && let Err(e) = storage::restore_database(&db, &paths.db(), Some(&aside.join("Chrust.db")))
    {
        problems.push(format!("database: {e}"));
    }
    for f in DATA_FILES {
        let (src, live) = (copy.join(f), paths.root().join(f));
        let replace = || -> std::io::Result<()> {
            let new = match std::fs::read(&src) {
                Ok(b) => Some(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
            if live.exists() {
                if new.is_some() && std::fs::read(&live).ok() == new {
                    return Ok(());
                }
                let kept = aside.join(f);
                if let Some(parent) = kept.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&live, kept)?;
            }
            match new {
                Some(b) => common::fsutil::write_atomic(&live, &b),
                None if live.exists() => std::fs::remove_file(&live),
                None => Ok(()),
            }
        };
        if let Err(e) = replace() {
            problems.push(format!("{f}: {e}"));
        }
    }
    problems
}

/// Elimina le copie piu' vecchie di `prefix`, tenendone `keep`.
fn prune_copies(paths: &AppPaths, prefix: &str, keep: usize) {
    let Ok(list) = std::fs::read_dir(paths.root().join("backup")) else {
        return;
    };
    let mut dirs: Vec<(u64, PathBuf)> = list
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let time = name
                .strip_prefix(prefix)?
                .rsplit('-')
                .next()?
                .parse()
                .ok()?;
            e.path().is_dir().then(|| (time, e.path()))
        })
        .collect();
    dirs.sort();
    let extra = dirs.len().saturating_sub(keep);
    for (_, d) in dirs.into_iter().take(extra) {
        let _ = std::fs::remove_dir_all(d);
    }
}

pub fn is_blocked(paths: &AppPaths, version: &str) -> bool {
    std::fs::read_to_string(blocked_path(paths))
        .is_ok_and(|t| t.lines().any(|l| l.trim() == version))
}

/// Versione che non si e' avviata: non viene piu' proposta da sola.
fn block(paths: &AppPaths, version: &str) {
    if !is_blocked(paths, version) {
        let mut text = std::fs::read_to_string(blocked_path(paths)).unwrap_or_default();
        text.push_str(version);
        text.push('\n');
        let _ = common::fsutil::write_atomic(&blocked_path(paths), text.as_bytes());
    }
}

/// Cosa deve fare questo avvio.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    Normal,
    /// Primo avvio dopo un aggiornamento: va confermato con `confirm`.
    Trial,
    /// Questo processo deve chiudersi: il ripristino e' affidato alla vecchia versione.
    Leave,
}

/// Un sorvegliante e' al lavoro: solo la versione avviata da lui puo' aprire i dati.
pub fn being_watched(paths: &AppPaths) -> bool {
    Pending::load(paths)
        .and_then(|p| p.watcher)
        .is_some_and(crate::single_instance::process_alive)
}

/// Da chiamare all'avvio, prima di aprire il database. `after_update`: avviato dal
/// sorvegliante.
pub fn on_start(paths: &AppPaths, after_update: bool) -> Start {
    let Some(mut p) = Pending::load(paths) else {
        // un file illeggibile non deve lasciare l'aggiornamento in sospeso per sempre
        let _ = std::fs::remove_file(pending_path(paths));
        return Start::Normal;
    };
    let version = crate::install::VERSION;
    if p.restoring && p.from == version {
        // PC spento durante il ripristino: il programma e' gia' il vecchio, mancano i dati
        finish_restore(paths, &mut p);
        return Start::Normal;
    }
    if p.to != version {
        if after_update {
            // il file firmato come `to` contiene un'altra versione: il sorvegliante annulla
            note(paths, &format!("atteso {}, avviato {version}", p.to));
            return Start::Leave;
        }
        // scambio mai avvenuto, o altra versione installata a mano
        let _ = std::fs::remove_file(pending_path(paths));
        return Start::Normal;
    }
    p.starts += 1;
    if (p.restoring || p.starts > MAX_STARTS) && p.old.is_file() {
        let started = Command::new(&p.old)
            .args([
                "--restore-update",
                "--wait-pid",
                &std::process::id().to_string(),
            ])
            .spawn();
        if started.is_ok() {
            note(paths, "avvii falliti: chiesto il ripristino");
            return Start::Leave;
        }
    }
    if let Err(e) = p.save(paths).and_then(|()| p.ensure_copy(paths)) {
        note(paths, &format!("copia dei dati non riuscita: {e:#}"));
    }
    ON_TRIAL.store(true, Ordering::Relaxed);
    Start::Trial
}

/// La nuova versione funziona: l'aggiornamento e' definitivo.
pub fn confirm(paths: &AppPaths) {
    if ON_TRIAL.swap(false, Ordering::Relaxed) {
        let _ = std::fs::remove_file(pending_path(paths));
        // le versioni precedenti copiavano anche le chiavi
        for key in ["vault.key", "sync.key"] {
            forget_in_copies(paths.root(), key);
        }
        note(
            paths,
            &format!("versione {} confermata", crate::install::VERSION),
        );
        prune_copies(paths, "aggiornamento-", KEEP_COPIES);
        prune_copies(paths, "scartati-", KEEP_COPIES);
    }
}

/// Lo scambio non e' andato a buon fine: nessun aggiornamento in sospeso.
pub fn forget(paths: &AppPaths) {
    let _ = std::fs::remove_file(pending_path(paths));
}

/// Avvia il sorvegliante (la vecchia versione) dopo lo scambio degli eseguibili.
pub fn start_watch(pending: &Pending, paths: &AppPaths) -> Result<()> {
    pending.save(paths)?;
    let started = Command::new(&pending.old)
        .args([
            "--watch-update",
            "--wait-pid",
            &std::process::id().to_string(),
        ])
        .spawn();
    if let Err(e) = started {
        let _ = std::fs::remove_file(pending_path(paths));
        return Err(e).context("avvio del sorvegliante non riuscito");
    }
    note(
        paths,
        &format!("da {} a {}: scambio eseguito", pending.from, pending.to),
    );
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Confirmed,
    Exited(Option<i32>),
    Stuck,
}

/// Attende conferma, uscita o scadenza. La conferma vale anche se il processo e' gia' uscito.
fn observe(child: &mut Child, confirmed: impl Fn() -> bool, limit: Duration) -> Outcome {
    let t0 = Instant::now();
    loop {
        let exit = child.try_wait().ok().flatten();
        if confirmed() {
            return Outcome::Confirmed;
        }
        if let Some(status) = exit {
            return Outcome::Exited(status.code());
        }
        if t0.elapsed() >= limit {
            return Outcome::Stuck;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Processo sorvegliante: `Chrust.exe.old --watch-update --wait-pid <vecchio processo>`.
pub fn watch(paths: &AppPaths, parent: Option<u32>) -> Result<()> {
    let mut p = Pending::load(paths).context("nessun aggiornamento da sorvegliare")?;
    p.watcher = Some(std::process::id());
    p.save(paths)?;
    if let Some(pid) = parent
        && !crate::updater::wait_for_exit(pid, Duration::from_secs(60))
    {
        // Chrust non si e' chiuso: resta aperto lui, con il suo programma
        put_back_exe(&p)?;
        let _ = std::fs::remove_file(pending_path(paths));
        bail!("la versione in uso non si e' chiusa: aggiornamento annullato");
    }
    if let Err(e) = p.ensure_copy(paths) {
        note(paths, &format!("copia dei dati non riuscita: {e:#}"));
        // nulla e' ancora stato migrato: si torna indietro senza toccare i dati
        return roll_back(paths, &mut p);
    }
    // firmato e davvero piu' nuovo: un vecchio eseguibile, anche se firmato, non torna cosi'
    let intact = crate::updater::check_signed_file(&p.exe, &p.to, &p.sha256, &p.signature)
        .and_then(|()| {
            if crate::updater::is_newer(&p.to, &p.from) {
                Ok(())
            } else {
                bail!("non e' piu' nuovo della versione {}", p.from)
            }
        });
    if let Err(e) = intact {
        note(paths, &format!("nuovo eseguibile rifiutato: {e:#}"));
        return roll_back(paths, &mut p);
    }
    let confirmed = || !pending_path(paths).exists();
    for attempt in 1..=WATCHED_STARTS {
        let mut child = match Command::new(&p.exe).arg("--after-update").spawn() {
            Ok(c) => c,
            Err(e) => {
                note(paths, &format!("la versione {} non parte: {e}", p.to));
                break;
            }
        };
        match observe(&mut child, confirmed, TRIAL) {
            Outcome::Confirmed => return Ok(()),
            Outcome::Exited(code) => note(
                paths,
                &format!(
                    "la versione {} si e' chiusa (avvio {attempt}, codice {code:?})",
                    p.to
                ),
            ),
            Outcome::Stuck => {
                note(paths, &format!("la versione {} non risponde", p.to));
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    // la nuova versione puo' aver aggiunto il numero di avvii
    let mut p = Pending::load(paths).unwrap_or(p);
    roll_back(paths, &mut p)
}

/// Ripristino chiesto dalla nuova versione: `Chrust.exe.old --restore-update --wait-pid <pid>`.
pub fn restore(paths: &AppPaths, requester: Option<u32>) -> Result<()> {
    let mut p = Pending::load(paths).context("nessun aggiornamento da annullare")?;
    if let Some(pid) = requester {
        crate::updater::wait_for_exit(pid, Duration::from_secs(30));
    }
    roll_back(paths, &mut p)
}

fn retry<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let t0 = Instant::now();
    loop {
        match f() {
            Err(_) if t0.elapsed() < Duration::from_secs(10) => {
                std::thread::sleep(Duration::from_millis(250));
            }
            r => return r,
        }
    }
}

/// Il vecchio eseguibile torna al suo posto; quello nuovo resta come `<exe>.difettoso`.
fn put_back_exe(p: &Pending) -> Result<()> {
    if !p.old.is_file() {
        bail!("il vecchio eseguibile non c'e' piu': {}", p.old.display());
    }
    let mut bad = p.exe.as_os_str().to_owned();
    bad.push(".difettoso");
    let bad = PathBuf::from(bad);
    if p.exe.exists() {
        let _ = std::fs::remove_file(&bad);
        retry(|| std::fs::rename(&p.exe, &bad)).context("spostamento della nuova versione")?;
    }
    if let Err(e) = retry(|| std::fs::rename(&p.old, &p.exe)) {
        let _ = std::fs::rename(&bad, &p.exe);
        return Err(e).context("ripristino della versione precedente");
    }
    Ok(())
}

/// Rimette i dati e chiude l'aggiornamento. Se qualcosa non riesce (file bloccati) si riprova
/// ai prossimi avvii, per un numero limitato di volte.
fn finish_restore(paths: &AppPaths, p: &mut Pending) {
    block(paths, &p.to);
    let problems = match &p.copy {
        Some(copy) => restore_data(paths, copy),
        None => Vec::new(),
    };
    for problem in &problems {
        note(paths, &format!("ripristino dati: {problem}"));
    }
    p.starts += 1;
    if problems.is_empty() || p.starts > 2 * MAX_STARTS {
        let _ = std::fs::remove_file(pending_path(paths));
        note(
            paths,
            &format!("ripristinata la versione {} con i suoi dati", p.from),
        );
    } else {
        let _ = p.save(paths);
    }
}

fn roll_back(paths: &AppPaths, p: &mut Pending) -> Result<()> {
    p.restoring = true;
    p.watcher = Some(std::process::id());
    p.save(paths)?;
    // PC spento tra i due passaggi: il vecchio programma e' gia' tornato
    if p.old.is_file() || !p.exe.is_file() {
        put_back_exe(p)?;
    }
    finish_restore(paths, p);
    Command::new(&p.exe)
        .args(["--update-failed", &p.to])
        .spawn()
        .context("riavvio della versione precedente")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> AppPaths {
        let d = std::env::temp_dir().join(format!("chrust-guard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let p = AppPaths::with_root(d);
        p.ensure().unwrap();
        p
    }

    fn pending(paths: &AppPaths, to: &str) -> Pending {
        Pending {
            from: "1.0.0".into(),
            to: to.into(),
            exe: paths.root().join("Chrust.exe"),
            old: paths.root().join("Chrust.exe.old"),
            sha256: "00".repeat(32),
            signature: String::new(),
            copy: None,
            starts: 0,
            watcher: None,
            restoring: false,
        }
    }

    #[test]
    fn data_comes_back_and_replaced_files_are_kept() {
        let paths = temp("data");
        let settings = paths.settings();
        std::fs::write(&settings, "theme = \"dark\"\n").unwrap();
        std::fs::write(paths.root().join("session.json"), "{\"v\":1}").unwrap();
        storage::Db::open(&paths.db())
            .unwrap()
            .history_visit("https://a.example/", "A", 1)
            .unwrap();
        let copy = copy_data(&paths, "aggiornamento-1.0.0-10").unwrap();
        // la nuova versione cambia tutto e crea un file che prima non c'era
        std::fs::write(&settings, "nuovo formato").unwrap();
        std::fs::remove_file(paths.root().join("session.json")).unwrap();
        std::fs::write(paths.vault(), b"vault nuovo").unwrap();
        storage::Db::open(&paths.db())
            .unwrap()
            .history_visit("https://b.example/", "B", 2)
            .unwrap();
        assert!(restore_data(&paths, &copy).is_empty());
        assert_eq!(
            std::fs::read_to_string(&settings).unwrap(),
            "theme = \"dark\"\n"
        );
        assert!(paths.root().join("session.json").exists());
        assert!(!paths.vault().exists());
        assert_eq!(
            storage::Db::open(&paths.db())
                .unwrap()
                .history_count()
                .unwrap(),
            1
        );
        let aside = std::fs::read_dir(paths.root().join("backup"))
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with("scartati-"))
            .unwrap()
            .path();
        assert_eq!(
            std::fs::read(aside.join("vault.bin")).unwrap(),
            b"vault nuovo"
        );
        assert_eq!(
            std::fs::read(aside.join("settings.toml")).unwrap(),
            b"nuovo formato"
        );
        let _ = std::fs::remove_dir_all(paths.root());
    }

    /// Nomi dati a `root.join("...")` nel codice, esclusi i test.
    fn files_in_use(dir: &Path, out: &mut std::collections::BTreeSet<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                if e.file_name() != "selftest" {
                    files_in_use(&path, out);
                }
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]\nmod ").next().unwrap();
            for part in ["root().join(\"", "root.join(\""] {
                for after in code.split(part).skip(1) {
                    out.insert(after.split('"').next().unwrap().to_string());
                }
            }
        }
    }

    #[test]
    fn a_foreign_pending_file_is_not_followed() {
        let paths = temp("estraneo");
        let good = pending(&paths, crate::install::VERSION);
        good.save(&paths).unwrap();
        assert!(Pending::load(&paths).is_some());
        let elsewhere = std::env::temp_dir().join("altro");
        let bad = [
            Pending {
                old: elsewhere.join("Chrust.exe.old"),
                ..pending(&paths, "2.0.0")
            },
            Pending {
                old: paths.root().join("calc.exe"),
                ..pending(&paths, "2.0.0")
            },
            Pending {
                exe: elsewhere.join("Chrust.exe"),
                ..pending(&paths, "2.0.0")
            },
            Pending {
                copy: Some(elsewhere.clone()),
                ..pending(&paths, "2.0.0")
            },
            Pending {
                copy: Some(paths.root().join("backup\\aggiornamento-1\\..\\..\\altro")),
                ..pending(&paths, "2.0.0")
            },
            pending(&paths, "2.0.0 testo"),
        ];
        for mut p in bad {
            p.starts = 99;
            p.restoring = true;
            p.save(&paths).unwrap();
            assert!(!being_watched(&paths));
            assert_eq!(on_start(&paths, false), Start::Normal);
            assert!(!pending_path(&paths).exists());
        }
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn copies_never_hold_keys() {
        let paths = temp("chiavi");
        for f in ["vault.key", "sync.key", "settings.toml"] {
            std::fs::write(paths.root().join(f), "x").unwrap();
        }
        drop(storage::Db::open(&paths.db()).unwrap());
        let copy = copy_data(&paths, "aggiornamento-1.0.0-1").unwrap();
        assert!(copy.join("settings.toml").exists());
        assert!(!copy.join("vault.key").exists() && !copy.join("sync.key").exists());
        // copie delle versioni precedenti
        std::fs::write(copy.join("vault.key"), "x").unwrap();
        forget_in_copies(paths.root(), "vault.key");
        assert!(!copy.join("vault.key").exists() && copy.join("settings.toml").exists());
        assert!(paths.root().join("vault.key").exists());
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn every_data_file_is_copied_or_left_out_on_purpose() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut used = std::collections::BTreeSet::new();
        files_in_use(&base.join("src"), &mut used);
        files_in_use(&base.join("../common/src"), &mut used);
        // cartelle: contenuti ricreabili o dell'utente, che un aggiornamento non trasforma
        used.retain(|n| n.contains('.') || NOT_COPIED.iter().any(|x| x.0 == n));
        assert!(
            used.contains("rules.json") && used.contains("settings.toml"),
            "{used:?}"
        );
        for n in &used {
            assert!(
                DATA_FILES.contains(&n.as_str()) || NOT_COPIED.iter().any(|x| x.0 == n),
                "{n}: aggiungilo a DATA_FILES o, con il motivo, a NOT_COPIED"
            );
        }
    }

    #[test]
    fn trial_ends_only_with_a_confirmation() {
        let paths = temp("trial");
        assert_eq!(on_start(&paths, false), Start::Normal);
        pending(&paths, crate::install::VERSION)
            .save(&paths)
            .unwrap();
        assert_eq!(on_start(&paths, true), Start::Trial);
        let p = Pending::load(&paths).unwrap();
        assert_eq!(p.starts, 1);
        assert!(p.copy.as_ref().is_some_and(|c| c.is_dir()));
        assert_eq!(on_start(&paths, false), Start::Trial);
        assert_eq!(
            Pending::load(&paths).unwrap().copy,
            p.copy,
            "una sola copia"
        );
        confirm(&paths);
        assert!(Pending::load(&paths).is_none());
        // firmato con un numero diverso da quello del programma: non vale come conferma
        pending(&paths, "99.0.0").save(&paths).unwrap();
        assert_eq!(on_start(&paths, true), Start::Leave);
        assert!(Pending::load(&paths).is_some());
        // scambio mai avvenuto: il programma di prima lo dimentica
        assert_eq!(on_start(&paths, false), Start::Normal);
        assert!(Pending::load(&paths).is_none());
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn interrupted_restore_is_completed_at_the_next_start() {
        let paths = temp("resume");
        std::fs::write(paths.settings(), "theme = \"dark\"\n").unwrap();
        let copy = copy_data(&paths, "aggiornamento-1.0.0-10").unwrap();
        std::fs::write(paths.settings(), "a meta'").unwrap();
        let mut p = pending(&paths, "99.0.0");
        p.from = crate::install::VERSION.into();
        p.copy = Some(copy);
        p.restoring = true;
        p.save(&paths).unwrap();
        assert_eq!(on_start(&paths, false), Start::Normal);
        assert_eq!(
            std::fs::read_to_string(paths.settings()).unwrap(),
            "theme = \"dark\"\n"
        );
        assert!(is_blocked(&paths, "99.0.0"));
        assert!(Pending::load(&paths).is_none());
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn an_incomplete_copy_never_replaces_the_data() {
        let paths = temp("half");
        std::fs::write(paths.vault(), b"password").unwrap();
        let half = paths.root().join("backup").join("aggiornamento-1.0.0-5");
        std::fs::create_dir_all(&half).unwrap();
        assert_eq!(restore_data(&paths, &half).len(), 1);
        assert_eq!(restore_data(&paths, &half.join("sparita")).len(), 1);
        assert_eq!(std::fs::read(paths.vault()).unwrap(), b"password");
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn other_starts_wait_for_a_living_watcher() {
        let paths = temp("watch");
        assert!(!being_watched(&paths));
        let mut p = pending(&paths, "2.0.0");
        p.watcher = Some(std::process::id());
        p.save(&paths).unwrap();
        assert!(being_watched(&paths));
        p.watcher = Some(4_000_000_000);
        p.save(&paths).unwrap();
        assert!(!being_watched(&paths));
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn old_program_goes_back_in_place() {
        let paths = temp("exe");
        let p = pending(&paths, "2.0.0");
        std::fs::write(&p.exe, b"nuovo").unwrap();
        assert!(put_back_exe(&p).is_err(), "senza .old non si tocca nulla");
        assert_eq!(std::fs::read(&p.exe).unwrap(), b"nuovo");
        std::fs::write(&p.old, b"vecchio").unwrap();
        put_back_exe(&p).unwrap();
        assert_eq!(std::fs::read(&p.exe).unwrap(), b"vecchio");
        assert_eq!(
            std::fs::read(paths.root().join("Chrust.exe.difettoso")).unwrap(),
            b"nuovo"
        );
        let _ = std::fs::remove_dir_all(paths.root());
    }

    #[test]
    fn observer_sees_exit_confirmation_and_hang() {
        let spawn = |script: &str| Command::new("cmd").args(["/C", script]).spawn().unwrap();
        let mut c = spawn("exit 7");
        assert_eq!(
            observe(&mut c, || false, Duration::from_secs(20)),
            Outcome::Exited(Some(7))
        );
        let mut c = spawn("exit 0");
        assert_eq!(
            observe(&mut c, || true, Duration::from_secs(20)),
            Outcome::Confirmed
        );
        let mut c = spawn("ping 127.0.0.1 -n 6 >nul");
        assert_eq!(
            observe(&mut c, || false, Duration::from_millis(300)),
            Outcome::Stuck
        );
        let _ = c.kill();
        let _ = c.wait();
    }

    #[test]
    fn bad_versions_are_remembered_and_old_copies_pruned() {
        let paths = temp("block");
        std::fs::create_dir_all(update_dir(&paths)).unwrap();
        block(&paths, "1.6.0");
        block(&paths, "1.6.0");
        assert!(is_blocked(&paths, "1.6.0") && !is_blocked(&paths, "1.6.1"));
        assert_eq!(
            std::fs::read_to_string(blocked_path(&paths)).unwrap(),
            "1.6.0\n"
        );
        for t in [5, 30, 20] {
            std::fs::create_dir_all(paths.root().join(format!("backup/aggiornamento-1.0.0-{t}")))
                .unwrap();
        }
        std::fs::create_dir_all(paths.root().join("backup/mia-copia")).unwrap();
        prune_copies(&paths, "aggiornamento-", 2);
        let left = |n: &str| paths.root().join("backup").join(n).exists();
        assert!(!left("aggiornamento-1.0.0-5"));
        assert!(left("aggiornamento-1.0.0-20") && left("aggiornamento-1.0.0-30"));
        assert!(left("mia-copia"));
        let _ = std::fs::remove_dir_all(paths.root());
    }
}
