//! Single instance: a second `Chrust.exe <url>` hands its URL to the running one.
//!
//! The first instance listens on a loopback port; port + random token live in
//! `instance.lock` (the token stops web pages from posting URLs to the port).

use common::paths::AppPaths;
use crossbeam_channel::Sender;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

/// I collegamenti di accesso aziendali (SAML) sono lunghi: il limite e' quello di Windows.
pub(crate) const MAX_URL: usize = 32 * 1024;

/// Finestra principale; le finestre delle app hanno ciascuna il proprio file.
const MAIN: &str = "instance.lock";

fn lock_file(paths: &AppPaths, name: &str) -> std::path::PathBuf {
    paths.root().join(name)
}

fn lock_path(paths: &AppPaths) -> std::path::PathBuf {
    paths.root().join("instance.lock")
}

/// 256 bit dal generatore crittografico del sistema (getrandom).
pub(crate) fn random_token() -> std::io::Result<String> {
    let raw =
        vault::container::random_bytes::<32>().map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(raw.iter().map(|b| format!("{b:02x}")).collect())
}

/// Confronto a tempo costante (nessuna informazione dai tempi di risposta).
pub(crate) fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Il processo `pid` e' ancora in esecuzione?
pub(crate) fn process_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: handle aperto in sola lettura dello stato, usato e chiuso qui.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
        let _ = CloseHandle(h);
        alive
    }
}

/// Il processo che ha scritto il file e' ancora quello? Windows riusa i numeri dei processi:
/// conta anche l'istante di creazione (assente nei file delle versioni fino alla 1.7.0).
fn writer_alive(pid: &str, created: Option<&str>) -> bool {
    let Ok(pid) = pid.trim().parse::<u32>() else {
        return false;
    };
    process_alive(pid)
        && created.is_none_or(|c| {
            c.trim().parse::<u64>().ok().is_some_and(|c| {
                crate::reaper::process_created(pid).is_none_or(|actual| actual == c)
            })
        })
}

/// Connessioni gestite contemporaneamente: un client lento non blocca le altre istanze.
const MAX_CLIENTS: usize = 8;
/// Tempo totale concesso a un client per inviare token e URL.
const CLIENT_BUDGET: Duration = Duration::from_millis(800);

/// Lettore con scadenza totale: prima di ogni lettura il timeout del socket viene ridotto al
/// tempo rimasto; a scadenza restituisce `TimedOut`.
pub(crate) struct DeadlineReader<'a>(pub &'a TcpStream, pub std::time::Instant);

impl std::io::Read for DeadlineReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.1.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.0.set_read_timeout(Some(left))?;
        (&mut &*self.0).read(buf)
    }
}

/// Tries to hand `url` (or an empty string = just focus) to a running instance.
/// Returns true if one accepted it.
pub fn forward_to_running(paths: &AppPaths, url: &str) -> bool {
    send(paths, MAIN, url)
}

/// Consegna `url` alla finestra che ascolta con il file `name`.
pub fn send(paths: &AppPaths, name: &str, url: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(lock_file(paths, name)) else {
        return false;
    };
    let mut lines = text.lines();
    let (Some(port), Some(token)) = (
        lines.next().and_then(|p| p.parse::<u16>().ok()),
        lines.next(),
    ) else {
        return false;
    };
    // istanza precedente gia' chiusa: niente attesa di una porta morta (~0,4 s a ogni avvio)
    // ne' indirizzo e token a un processo qualunque che ora ha lo stesso numero
    if let Some(pid) = lines.next()
        && !writer_alive(pid, lines.next())
    {
        return false;
    }
    let Ok(mut s) =
        TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(400))
    else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(800)));
    if writeln!(s, "{token}\n{url}").is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(s).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Processo che ha scritto il file `name`.
pub fn owner(paths: &AppPaths, name: &str) -> Option<u32> {
    let text = std::fs::read_to_string(lock_file(paths, name)).ok()?;
    text.lines().nth(2)?.trim().parse().ok()
}

/// La finestra principale e' aperta?
pub fn main_running(paths: &AppPaths) -> bool {
    let text = std::fs::read_to_string(lock_file(paths, MAIN)).unwrap_or_default();
    let mut lines = text.lines().skip(2);
    lines
        .next()
        .is_some_and(|pid| writer_alive(pid, lines.next()))
}

/// Starts the listener; accepted URLs are sent through `tx` and `wake` is called.
pub fn listen(
    paths: &AppPaths,
    tx: Sender<String>,
    wake: impl Fn() + Send + Sync + 'static,
) -> std::io::Result<()> {
    listen_as(paths, MAIN, tx, wake)
}

/// Come `listen`, per la finestra di un'app: accetta anche `close`.
pub fn listen_as(
    paths: &AppPaths,
    name: &str,
    tx: Sender<String>,
    wake: impl Fn() + Send + Sync + 'static,
) -> std::io::Result<()> {
    use std::io::Read;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let token: Arc<str> = random_token()?.into();
    let app = name != MAIN;
    common::fsutil::write_atomic(
        &lock_file(paths, name),
        format!(
            "{port}\n{token}\n{}\n{}\n",
            std::process::id(),
            crate::reaper::process_created(std::process::id()).unwrap_or(0)
        )
        .as_bytes(),
    )?;
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
    let busy = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if busy.load(Ordering::Acquire) >= MAX_CLIENTS {
                    continue; // troppe connessioni aperte: questa viene chiusa subito
                }
                busy.fetch_add(1, Ordering::AcqRel);
                let (token, tx, wake, slot) =
                    (token.clone(), tx.clone(), wake.clone(), busy.clone());
                let spawned = std::thread::Builder::new()
                    .name("single-instance-client".into())
                    .spawn(move || {
                        let mut stream = stream;
                        // al massimo token + URL + due a capo, entro una scadenza totale:
                        // un client che manda un byte alla volta non tiene occupato lo slot
                        let limit = (token.len() + MAX_URL + 4) as u64;
                        let deadline = std::time::Instant::now() + CLIENT_BUDGET;
                        let mut reader =
                            BufReader::new(DeadlineReader(&stream, deadline).take(limit));
                        let (mut t, mut u) = (String::new(), String::new());
                        let ok = reader.read_line(&mut t).is_ok()
                            && reader.read_line(&mut u).is_ok()
                            && same_token(t.trim(), &token)
                            && u.len() <= MAX_URL;
                        let u = u.trim().to_string();
                        // solo pagine web e documenti (o niente = porta avanti la finestra)
                        if ok
                            && (u.is_empty()
                                || app && u == "close"
                                || crate::outside_address(&u).is_some())
                        {
                            let _ = tx.send(u);
                            wake();
                            let _ = stream.write_all(b"ok\n");
                        }
                        slot.fetch_sub(1, Ordering::AcqRel);
                    });
                if spawned.is_err() {
                    busy.fetch_sub(1, Ordering::AcqRel);
                }
            }
        })?;
    Ok(())
}

/// Questa istanza non riceve piu' indirizzi.
pub fn stop(paths: &AppPaths) {
    let ours = std::fs::read_to_string(lock_path(paths))
        .is_ok_and(|t| t.lines().nth(2) == Some(std::process::id().to_string().as_str()));
    if ours {
        let _ = std::fs::remove_file(lock_path(paths));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dead_instance_is_skipped_without_waiting() {
        let dir = std::env::temp_dir().join(format!("chrust-si-dead-{}", std::process::id()));
        let paths = AppPaths::with_root(&dir);
        paths.ensure().unwrap();
        assert!(process_alive(std::process::id()));
        // PID che non puo' esistere (i PID di Windows sono multipli di 4)
        std::fs::write(lock_path(&paths), "9\ntoken\n4294967291\n").unwrap();
        let t = std::time::Instant::now();
        assert!(!forward_to_running(&paths, "https://a.test/"));
        assert!(t.elapsed() < Duration::from_millis(100));
        // stesso numero, altro processo: Windows riusa i PID
        let me = std::process::id();
        std::fs::write(lock_path(&paths), format!("9\ntoken\n{me}\n1\n")).unwrap();
        assert!(!main_running(&paths));
        let born = crate::reaper::process_created(me).unwrap();
        std::fs::write(lock_path(&paths), format!("9\ntoken\n{me}\n{born}\n")).unwrap();
        assert!(main_running(&paths));
        // file di una versione precedente: solo il numero
        std::fs::write(lock_path(&paths), format!("9\ntoken\n{me}\n")).unwrap();
        assert!(main_running(&paths));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn second_instance_hands_over_url_and_bad_token_is_refused() {
        let dir = std::env::temp_dir().join(format!("chrust-si-{}", std::process::id()));
        let paths = AppPaths::with_root(&dir);
        paths.ensure().unwrap();
        assert!(!forward_to_running(&paths, "https://a.test/"));
        let (tx, rx) = crossbeam_channel::unbounded();
        listen(&paths, tx, || {}).unwrap();
        assert!(forward_to_running(&paths, "https://a.test/"));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            "https://a.test/"
        );
        // javascript: / file: URLs are rejected.
        assert!(!forward_to_running(&paths, "javascript:alert(1)"));
        // Wrong token.
        let text = std::fs::read_to_string(lock_path(&paths)).unwrap();
        let port: u16 = text.lines().next().unwrap().parse().unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        writeln!(s, "wrong\nhttps://evil.test/").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
        // client lenti che tengono aperta la connessione non bloccano gli altri
        let idle: Vec<_> = (0..3)
            .map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap())
            .collect();
        assert!(forward_to_running(&paths, "https://b.test/"));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            "https://b.test/"
        );
        drop(idle);
        // client che invia un byte alla volta: la connessione viene chiusa entro la scadenza
        let mut slow = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let start = std::time::Instant::now();
        let _ = slow.set_read_timeout(Some(Duration::from_secs(5)));
        let mut closed = false;
        for _ in 0..40 {
            if slow.write_all(b"a").is_err() {
                closed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            let mut b = [0u8; 1];
            slow.set_nonblocking(true).unwrap();
            if matches!(std::io::Read::read(&mut slow, &mut b), Ok(0)) {
                closed = true;
                break;
            }
            slow.set_nonblocking(false).unwrap();
        }
        assert!(closed && start.elapsed() < Duration::from_secs(3));
        assert!(same_token("abc", "abc") && !same_token("abc", "abd") && !same_token("a", "ab"));
        let t = random_token().unwrap();
        assert_eq!(t.len(), 64);
        assert_ne!(t, random_token().unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}
