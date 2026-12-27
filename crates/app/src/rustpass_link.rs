//! Collegamento con RustPass, il gestore di password: chiede le voci al programma aperto sul suo
//! canale locale (`docs/PROTOCOLLO_ESTENSIONE.md` di RustPass, sezione 8).
//!
//! Le password arrivano solo per la voce scelta e solo per il sito a cui appartiene: lo decide
//! RustPass. Qui non si scrivono mai su disco, nei log o nei messaggi.

use serde::Deserialize;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};
use ui::rustpass::Login;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::PWSTR;
use zeroize::Zeroizing;

/// Estensione "RustPass": la sua chiave e' fissa, quindi anche il suo id.
pub(crate) const EXTENSION_ID: &str = "ikkamiijakdhfljlmlkkbgjlbhieakhm";

const LIMIT: Duration = Duration::from_secs(2);
/// Quanto RustPass puo' mandare al massimo in una risposta.
const MAX_REPLY: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    NotRunning,
    Locked,
    Consent,
    /// Versione di RustPass che non conosce queste richieste.
    Outdated,
    OtherSite,
    Failed,
}

pub(crate) struct Found {
    pub(crate) items: Vec<Login>,
    pub(crate) total: usize,
}

pub(crate) struct Credentials {
    pub(crate) user: String,
    pub(crate) password: Zeroizing<String>,
}

#[derive(Deserialize)]
struct Reply {
    ok: bool,
    error: Option<String>,
    #[serde(default)]
    items: Vec<Item>,
    #[serde(default)]
    total: usize,
    user: Option<String>,
    password: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    title: String,
    user: String,
    host: String,
    here: bool,
}

/// Nome del sito cosi' come RustPass lo accetta: `None` per IPv6 e altri nomi insoliti, che
/// valgono come sito sconosciuto.
pub(crate) fn site_name(host: &str) -> Option<String> {
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let host = host.to_ascii_lowercase();
    (host.len() <= 253 && host.split('.').all(label)).then_some(host)
}

/// Voci del sito, oppure con un testo quelle trovate in tutto il vault. Mai password.
pub(crate) fn list(query: &str, site: Option<&str>) -> Result<Found, Fault> {
    let query = query.trim();
    let mut ask = serde_json::json!({"v": 1, "cmd": "list"});
    if !query.is_empty() {
        ask["query"] = query.into();
    }
    if let Some(site) = site {
        ask["domain"] = site.into();
    }
    let reply = exchange(&ask)?;
    let items = reply
        .items
        .into_iter()
        .map(|i| Login {
            id: i.id,
            title: ui::safe_text::clean(&i.title),
            user: ui::safe_text::clean(&i.user),
            host: i.host,
            here: i.here,
        })
        .collect();
    Ok(Found {
        items,
        total: reply.total,
    })
}

pub(crate) fn fill(id: &str, site: &str) -> Result<Credentials, Fault> {
    let ask = serde_json::json!({"v": 1, "cmd": "fill", "id": id, "domain": site});
    let reply = exchange(&ask)?;
    Ok(Credentials {
        password: Zeroizing::new(reply.password.ok_or(Fault::Failed)?),
        user: reply.user.unwrap_or_default(),
    })
}

/// Fa comparire RustPass: per sbloccarlo, autorizzare Chrust o aggiungere una voce.
pub(crate) fn open(site: Option<&str>) -> Result<(), Fault> {
    let mut ask = serde_json::json!({"v": 1, "cmd": "open"});
    if let Some(site) = site {
        ask["domain"] = site.into();
    }
    exchange(&ask).map(drop)
}

/// Da chiamare fuori dal thread della finestra: dura al massimo due secondi, qualunque cosa
/// faccia il server.
fn exchange(ask: &serde_json::Value) -> Result<Reply, Fault> {
    let message = ask.to_string();
    let name = pipe_name().ok_or(Fault::NotRunning)?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("rustpass".into())
        .spawn(move || {
            let _ = tx.send(talk(&name, message.as_bytes()));
        })
        .map_err(|_| Fault::Failed)?;
    let raw = rx.recv_timeout(LIMIT).unwrap_or(Err(Fault::Failed))?;
    // un errore di lettura non si riporta: potrebbe citare il contenuto
    let mut reply: Reply = serde_json::from_slice(&raw).map_err(|_| Fault::Failed)?;
    if reply.ok {
        return Ok(reply);
    }
    Err(match reply.error.take().as_deref() {
        Some("locked") => Fault::Locked,
        Some("consent") => Fault::Consent,
        Some("bad_request") => Fault::Outdated,
        Some("other_site") => Fault::OtherSite,
        _ => Fault::Failed,
    })
}

fn talk(name: &str, message: &[u8]) -> Result<Zeroizing<Vec<u8>>, Fault> {
    let failed = |_| Fault::Failed;
    let mut pipe = connect(name)?;
    let pid = server(&pipe)
        .filter(|pid| user_of(*pid).is_some_and(|u| Some(u) == own_user()))
        .ok_or(Fault::Failed)?;
    // RustPass e' in background: senza questo permesso non potrebbe venire davanti
    // SAFETY: nessun puntatore; il permesso vale per il solo processo indicato.
    let _ = unsafe { AllowSetForegroundWindow(pid) };
    let length = u32::try_from(message.len()).map_err(|_| Fault::Failed)?;
    pipe.write_all(&length.to_le_bytes()).map_err(failed)?;
    pipe.write_all(message).map_err(failed)?;
    let mut length = [0; 4];
    pipe.read_exact(&mut length).map_err(failed)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > MAX_REPLY {
        return Err(Fault::Failed);
    }
    let mut reply = Zeroizing::new(vec![0; length]);
    pipe.read_exact(&mut reply).map_err(failed)?;
    Ok(reply)
}

fn connect(name: &str) -> Result<File, Fault> {
    let end = Instant::now() + LIMIT;
    loop {
        // il server puo' sapere chi siamo, non agire a nostro nome
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(format!(r"\\.\pipe\{name}"));
        match opened {
            Ok(pipe) => return Ok(pipe),
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(Fault::NotRunning),
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && Instant::now() < end =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return Err(Fault::Failed),
        }
    }
}

fn server(pipe: &File) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: handle valido finche' vive `pipe`; `pid` e' una variabile locale.
    unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle()), &mut pid) }.ok()?;
    Some(pid)
}

fn user_of(pid: u32) -> Option<String> {
    // SAFETY: handle aperto in sola lettura, usato e chiuso qui.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let user = sid(process);
        let _ = CloseHandle(process);
        user
    }
}

fn own_user() -> Option<String> {
    // SAFETY: pseudo-handle del processo, sempre valido e da non chiudere.
    sid(unsafe { GetCurrentProcess() })
}

/// Utente di un processo, come SID testuale.
fn sid(process: HANDLE) -> Option<String> {
    let mut token = HANDLE::default();
    // SAFETY: `process` e' valido; il token si chiude sotto.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    // u64: TOKEN_USER contiene un puntatore e va allineato
    let mut info = [0u64; 32];
    let mut used = 0;
    // SAFETY: il buffer e' lungo quanto dichiarato e resta vivo fino alla copia del testo.
    unsafe {
        let read = GetTokenInformation(
            token,
            TokenUser,
            Some(info.as_mut_ptr().cast()),
            size_of_val(&info) as u32,
            &mut used,
        );
        let _ = CloseHandle(token);
        read.ok()?;
        let user = &*info.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text).ok()?;
        let copy = text.to_string().ok();
        LocalFree(Some(HLOCAL(text.0.cast())));
        copy
    }
}

/// Canale di prova. Nelle prove quello vero non si usa mai.
static TEST_PIPE: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn use_test_pipe(name: Option<String>) {
    *TEST_PIPE.lock().unwrap_or_else(PoisonError::into_inner) = name;
}

fn pipe_name() -> Option<String> {
    let real = format!("rustpass-{}", own_user()?);
    if !crate::is_selftest() {
        return Some(real);
    }
    // una prova salva resoconti e immagini: mai con le voci vere
    let test = TEST_PIPE.lock().unwrap_or_else(PoisonError::into_inner);
    test.clone()
        .filter(|name| !name.eq_ignore_ascii_case(&real))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomi_dei_siti() {
        for ok in ["example.com", "localhost", "127.0.0.1", "xn--caff-8oa.it"] {
            assert_eq!(site_name(ok).as_deref(), Some(ok));
        }
        assert_eq!(site_name("Example.COM").as_deref(), Some("example.com"));
        for bad in ["", "[::1]", "example.com.", "a b.it", "a..it", "a_b.it"] {
            assert_eq!(site_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn utente_di_questo_processo() {
        let me = own_user().unwrap();
        assert!(me.starts_with("S-1-5-"), "{me}");
        assert_eq!(user_of(std::process::id()), Some(me));
        assert_eq!(user_of(u32::MAX), None);
    }

    #[test]
    fn canale_assente() {
        assert!(matches!(
            connect("rustpass-prova-che-non-esiste"),
            Err(Fault::NotRunning)
        ));
    }
}
