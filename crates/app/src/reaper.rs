//! Il motore WebView2 termina con l'ultima finestra di Chrust.
//!
//! Di norma WebView2 si chiude da solo. Non sempre: una pagina invisibile creata da
//! un'estensione lo tiene vivo, con la sua memoria e i file del profilo bloccati. Qui si ricorda
//! quale processo e' il nostro e, se nessun altro Chrust usa lo stesso profilo, lo si chiude.

use common::paths::AppPaths;
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::core::PWSTR;

const FILE_SHARE_READ: u32 = 1;
static IN_USE: Mutex<Option<File>> = Mutex::new(None);

fn lock_file(paths: &AppPaths) -> PathBuf {
    paths.root().join("profilo.uso")
}

fn note_file(paths: &AppPaths) -> PathBuf {
    paths.root().join("webview.pid")
}

/// Handle di processo chiuso da solo.
struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: handle valido, posseduto da questa struttura.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    fn open(pid: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        // SAFETY: apre un handle con i soli diritti chiesti.
        unsafe { OpenProcess(rights, false, pid) }.ok().map(Self)
    }

    fn created(&self) -> Option<u64> {
        let mut t = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut t;
        // SAFETY: handle valido e puntatori di uscita validi.
        unsafe { GetProcessTimes(self.0, created, exited, kernel, user) }.ok()?;
        Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
    }

    fn is_webview(&self) -> bool {
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        // SAFETY: buffer valido della lunghezza indicata.
        let ok = unsafe {
            QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n)
        };
        ok.is_ok()
            && String::from_utf16_lossy(&buf[..n as usize])
                .to_ascii_lowercase()
                .ends_with("\\msedgewebview2.exe")
    }

    /// true se e' terminato entro `wait`.
    fn ended(&self, wait: Duration) -> bool {
        // SAFETY: handle valido con diritto SYNCHRONIZE.
        unsafe { WaitForSingleObject(self.0, wait.as_millis() as u32) != WAIT_TIMEOUT }
    }
}

/// Istante di creazione del processo `pid`: con il numero lo identifica davvero.
pub fn process_created(pid: u32) -> Option<u64> {
    Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?.created()
}

/// Nessun altro processo Chrust usa questo profilo. L'uso e' un file aperto in lettura
/// condivisa: anche un processo morto male lo rilascia.
fn alone(paths: &AppPaths) -> bool {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(lock_file(paths))
        .is_ok()
}

fn enter(paths: &AppPaths) {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(lock_file(paths));
    if let (Ok(f), Ok(mut slot)) = (f, IN_USE.lock()) {
        *slot = Some(f);
    }
}

fn leave() {
    if let Ok(mut slot) = IN_USE.lock() {
        *slot = None;
    }
}

/// Il processo principale del motore di questo profilo.
pub fn note(paths: &AppPaths, pid: u32, args: &str, extensions: bool) {
    let created = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|p| p.created());
    if let Some(c) = created {
        let _ = std::fs::write(note_file(paths), format!("{pid} {c}\n{extensions}\n{args}"));
    }
}

/// Il motore di questo profilo e' gia' in funzione (un'altra finestra): argomenti e supporto alle
/// estensioni con cui e' partito. Tutte le finestre devono usare gli stessi.
pub fn running(paths: &AppPaths) -> Option<(String, bool)> {
    let text = std::fs::read_to_string(note_file(paths)).ok()?;
    let mut lines = text.splitn(3, '\n');
    let (pid, created) = lines.next()?.split_once(' ')?;
    let created: u64 = created.trim().parse().ok()?;
    let p = Process::open(pid.parse().ok()?, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let extensions = lines.next()?.trim() == "true";
    let args = lines.next()?.to_string();
    (p.created() == Some(created) && p.is_webview()).then_some((args, extensions))
}

/// Chiude il motore annotato, se entro `wait` non ha finito da solo. Mai un altro processo:
/// contano numero, momento di creazione e nome del programma.
fn close(paths: &AppPaths, wait: Duration) {
    let text = std::fs::read_to_string(note_file(paths)).unwrap_or_default();
    let mut parts = text.split_whitespace();
    let (Some(pid), Some(created)) = (
        parts.next().and_then(|v| v.parse::<u32>().ok()),
        parts.next().and_then(|v| v.parse::<u64>().ok()),
    ) else {
        return;
    };
    let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
    let ours =
        Process::open(pid, rights).filter(|p| p.created() == Some(created) && p.is_webview());
    if let Some(p) = ours
        && !p.ended(wait)
        // nel frattempo potrebbe essersi aperto un altro Chrust, che ora usa quel motore
        && alone(paths)
    {
        tracing::warn!("motore WebView2 {pid} ancora vivo: chiuso");
        // SAFETY: handle valido con diritto di terminazione, del processo appena verificato.
        let _ = unsafe { TerminateProcess(p.0, 0) };
        p.ended(Duration::from_secs(2));
    }
    if alone(paths) {
        let _ = std::fs::remove_file(note_file(paths));
    }
}

/// All'avvio: elimina il motore rimasto da una chiusura precedente, poi segna il profilo in uso.
pub fn start(paths: &AppPaths) {
    if alone(paths) {
        close(paths, Duration::ZERO);
    }
    enter(paths);
}

/// Alla fine, con la finestra gia' chiusa.
pub fn finish(paths: &AppPaths) {
    leave();
    if alone(paths) {
        close(paths, Duration::from_secs(3));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_noted_webview_process_is_ever_closed() {
        let dir = std::env::temp_dir().join(format!("chrust-reaper-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = AppPaths::with_root(&dir);
        // un processo qualunque con numero e ora giusti, ma che non e' il motore
        let mut other = std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        note(&paths, other.id(), "--prova", true);
        assert!(running(&paths).is_none());
        assert!(note_file(&paths).is_file());
        start(&paths);
        assert!(
            other.try_wait().unwrap().is_none(),
            "processo estraneo chiuso"
        );
        // il profilo risulta in uso finche' questo processo lo tiene
        assert!(!alone(&paths));
        finish(&paths);
        assert!(alone(&paths));
        assert!(other.try_wait().unwrap().is_none());
        other.kill().unwrap();
        other.wait().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
