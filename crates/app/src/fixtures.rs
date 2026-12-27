//! Tiny HTTP server for `tests/fixtures/` (self-test only, loopback, read-only).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};

pub struct FixtureServer {
    pub port: u16,
}

/// Locates `tests/fixtures` starting from the cwd and the executable, walking upwards.
pub fn find_fixture_dir() -> Option<PathBuf> {
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(p) = exe.parent()
    {
        starts.push(p.to_path_buf());
    }
    for s in starts {
        let mut cur: Option<&Path> = Some(&s);
        while let Some(d) = cur {
            let cand = d.join("tests").join("fixtures");
            // solo le pagine di prova del progetto, non una cartella omonima piu' in alto
            if ["claude_finto.py", "truffa.html", "index.html"]
                .iter()
                .all(|f| cand.join(f).is_file())
            {
                return Some(cand);
            }
            cur = d.parent();
        }
    }
    None
}

impl FixtureServer {
    pub fn start(dir: PathBuf) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        std::thread::Builder::new()
            .name("fixture-server".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let dir = dir.clone();
                    std::thread::spawn(move || serve(stream, &dir));
                }
            })?;
        Ok(Self { port })
    }

    /// URL on a distinct `*.localhost` site: Chromium gives each site its own renderer.
    pub fn url_on(&self, host: &str, path: &str) -> String {
        format!("http://{host}.localhost:{}{}", self.port, path)
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }
}

/// Cio' che le pagine di prova raccontano (`/nota?testo`) e gli ordini per loro (`/ordine`).
static NOTES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
static ORDERS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

pub fn notes() -> Vec<String> {
    NOTES.lock().map(|n| n.clone()).unwrap_or_default()
}

pub fn clear_notes() {
    if let Ok(mut n) = NOTES.lock() {
        n.clear();
    }
}

/// JavaScript per la pagina di prova che si presenta come `who` (`/ordine?who`).
pub fn order(who: &str, js: &str) {
    if let Ok(mut o) = ORDERS.lock() {
        o.push((who.to_string(), js.to_string()));
    }
}

/// Richieste arrivate dall'ultima `take_hits`.
static HITS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
static OFFLINE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn take_hits() -> Vec<String> {
    HITS.lock()
        .map(|mut h| std::mem::take(&mut *h))
        .unwrap_or_default()
}

/// Il server chiude ogni connessione senza rispondere, come un sito sparito.
pub fn set_offline(on: bool) {
    OFFLINE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// `/nota?...` e `/ordine`: risposta breve, mai in cache.
fn serve_talk(s: &mut TcpStream, target: &str) -> bool {
    let body = if let Some(text) = target.strip_prefix("/nota?") {
        let text = percent_encoding::percent_decode_str(text).decode_utf8_lossy();
        if let Ok(mut n) = NOTES.lock() {
            n.push(text.into_owned());
        }
        String::new()
    } else if let Some(who) = target.strip_prefix("/ordine?") {
        ORDERS
            .lock()
            .ok()
            .and_then(|mut o| {
                let i = o.iter().position(|(w, _)| w == who)?;
                Some(o.remove(i).1)
            })
            .unwrap_or_default()
    } else {
        return false;
    };
    let _ = write!(
        s,
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    true
}

fn serve(mut s: TcpStream, dir: &Path) {
    let mut buf = [0u8; 4096];
    let n = s.read(&mut buf).unwrap_or(0);
    if n == 0 {
        // connessione aperta in anticipo dal motore e mai usata: non e' una richiesta
        return;
    }
    let req = String::from_utf8_lossy(&buf[..n]);
    let target = req
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/");
    if let Ok(mut h) = HITS.lock()
        && h.len() < 1000
    {
        h.push(target.to_string());
    }
    if OFFLINE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if serve_talk(&mut s, target) {
        return;
    }
    let path = target.split(['?', '#']).next().unwrap_or("/");
    let rel = path.trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };
    // `/dl/<file>`: stesso file, ma come allegato (il browser lo scarica)
    let (rel, attachment) = match rel.strip_prefix("dl/") {
        Some(r) => (r, true),
        None => (rel, false),
    };
    // `/update/...`: release finta per il test dell'aggiornamento automatico
    if let Some(u) = rel.strip_prefix("update/") {
        serve_update(&mut s, u);
        return;
    }
    // No path traversal: only plain file names / sub-paths without `..`.
    let ok = !rel.contains("..") && !rel.contains(':') && !rel.contains('\\');
    let file = dir.join(rel);
    match (ok, std::fs::read(&file)) {
        (true, Ok(body)) => {
            let ctype = match file.extension().and_then(|e| e.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("js") => "application/javascript",
                Some("css") => "text/css",
                Some("csv") => "text/csv",
                Some("wav") => "audio/wav",
                Some("png") => "image/png",
                Some("json") => "application/json",
                _ => "application/octet-stream",
            };
            let disposition = if attachment {
                let name = rel.rsplit('/').next().unwrap_or(rel);
                format!("Content-Disposition: attachment; filename=\"{name}\"\r\n")
            } else {
                String::new()
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\n{disposition}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
        _ => {
            let _ = s.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    }
}

/// Chiave di firma creata per questo selftest: esiste solo in memoria.
pub fn test_key() -> Option<&'static release_sign::PrivateKey> {
    static KEY: std::sync::OnceLock<Option<release_sign::PrivateKey>> = std::sync::OnceLock::new();
    KEY.get_or_init(|| release_sign::PrivateKey::generate().ok())
        .as_ref()
}

fn serve_update(s: &mut TcpStream, path: &str) {
    use sha2::{Digest, Sha256};
    let port = s.local_addr().map(|a| a.port()).unwrap_or(0);
    let exe = || {
        std::env::current_exe()
            .and_then(std::fs::read)
            .unwrap_or_default()
    };
    // i file della release stanno sotto `<tag>/`: "bad" pubblica uno SHA-256 sbagliato (ma
    // firmato), "forged" una firma fatta con un'altra chiave
    let (tag, name) = path.rsplit_once('/').unwrap_or(("", path));
    // RustPass: quello vero se indicato, altrimenti un eseguibile solo di nome
    let rustpass = || {
        std::env::var_os("CHRUST_TEST_RUSTPASS_EXE")
            .and_then(|p| std::fs::read(p).ok())
            .unwrap_or_else(|| {
                // il menu Start vuole un programma vero, anche se non e' RustPass
                let tool = std::fs::read(common::sys::system_tool("where.exe"));
                [tool.unwrap_or_default(), vec![7; 1200 * 1024]].concat()
            })
    };
    let file = || match name.starts_with("rustpass") {
        true => rustpass(),
        false => exe(),
    };
    let sum = || match tag {
        "bad" => "0".repeat(64),
        _ => release_sign::to_hex(&Sha256::digest(file())),
    };
    let (ctype, body): (&str, Vec<u8>) = match name {
        "latest.json" | "bad.json" | "forged.json" | "senza.json" | "scambio.json"
        | "vecchia.json" => {
            let dir = match name {
                "bad.json" => "bad",
                "forged.json" => "forged",
                "scambio.json" => "scambio",
                _ => "v99.0.0",
            };
            let version = match name {
                "vecchia.json" => "v1.0.0",
                _ => "v99.0.0",
            };
            let size = std::env::current_exe()
                .and_then(std::fs::metadata)
                .map_or(0, |m| m.len());
            let base = format!("http://127.0.0.1:{port}/update/{dir}/");
            let mut json = serde_json::json!({
                "tag_name": version,
                "body": "Release di prova del selftest.",
                "assets": [
                    {"name": "Chrust.exe", "size": size,
                     "browser_download_url": format!("{base}Chrust.exe")},
                    {"name": "Chrust.exe.sig", "size": 150,
                     "browser_download_url": format!("{base}Chrust.exe.sig")},
                    {"name": "Chrust.exe.sha256", "size": 80,
                     "browser_download_url": format!("{base}Chrust.exe.sha256")}
                ]
            });
            if name != "senza.json"
                && let Some(list) = json["assets"].as_array_mut()
            {
                for f in ["rustpass.exe", "rustpass.exe.sha256", "rustpass.exe.sig"] {
                    let size = if f == "rustpass.exe" {
                        rustpass().len()
                    } else {
                        0
                    };
                    list.push(serde_json::json!({"name": f, "size": size,
                        "browser_download_url": format!("{base}{f}")}));
                }
            }
            ("application/json", json.to_string().into_bytes())
        }
        "Chrust.exe" => ("application/octet-stream", exe()),
        "Chrust.exe.sha256" => (
            "text/plain",
            format!("{}  Chrust.exe\n", sum()).into_bytes(),
        ),
        "rustpass.exe" => ("application/octet-stream", rustpass()),
        "rustpass.exe.sha256" => (
            "text/plain",
            format!("{}  rustpass.exe\n", sum()).into_bytes(),
        ),
        "rustpass.exe.sig" => {
            let other = (tag == "forged").then(|| release_sign::PrivateKey::generate().ok());
            let key = other.flatten();
            let key = key.as_ref().or(test_key());
            let sig = key.and_then(|k| match tag {
                "scambio" => k.sign("99.0.0", &sum()).ok(),
                _ => k.sign_file("rustpass.exe", "99.0.0", &sum()).ok(),
            });
            ("text/plain", sig.unwrap_or_default().into_bytes())
        }
        "Chrust.exe.sig" => {
            let key = if tag == "forged" {
                release_sign::PrivateKey::generate().ok()
            } else {
                None
            };
            let sig = key
                .as_ref()
                .or(test_key())
                .and_then(|k| k.sign("99.0.0", &sum()).ok())
                .unwrap_or_default();
            ("text/plain", sig.into_bytes())
        }
        _ => ("text/plain", Vec::new()),
    };
    let status = if body.is_empty() {
        "404 Not Found"
    } else {
        "200 OK"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(&body);
}
