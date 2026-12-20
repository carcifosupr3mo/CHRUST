//! Server HTTP locale con risposte programmate, per test e self-test (nessun accesso a Google).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Recorded {
    pub method: String,
    pub path: String,
    pub query: String,
    pub body: String,
    pub authorization: Option<String>,
}

type Routes = HashMap<(String, String), Vec<(u16, String)>>;

pub struct MockServer {
    pub base: String,
    routes: Arc<Mutex<Routes>>,
    log: Arc<Mutex<Vec<Recorded>>>,
}

impl MockServer {
    pub fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let base = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let routes: Arc<Mutex<Routes>> = Arc::default();
        let log: Arc<Mutex<Vec<Recorded>>> = Arc::default();
        let (r, l) = (routes.clone(), log.clone());
        std::thread::Builder::new()
            .name("mock-google".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (r, l) = (r.clone(), l.clone());
                    std::thread::spawn(move || serve(stream, &r, &l));
                }
            })?;
        Ok(Self { base, routes, log })
    }

    /// Accoda una risposta per `method path`; l'ultima viene ripetuta all'infinito.
    pub fn respond(&self, method: &str, path: &str, status: u16, body: &str) {
        if let Ok(mut r) = self.routes.lock() {
            r.entry((method.into(), path.into()))
                .or_default()
                .push((status, body.into()));
        }
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }
}

fn serve(mut s: std::net::TcpStream, routes: &Mutex<Routes>, log: &Mutex<Vec<Recorded>>) {
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let (head_end, content_len) = loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..pos]).to_lowercase();
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            break (pos + 4, len);
        }
    };
    while data.len() < head_end + content_len {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
    }
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let body = String::from_utf8_lossy(&data[head_end..]).into_owned();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let authorization = lines.find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case("authorization")
            .then(|| v.trim().to_string())
    });
    if let Ok(mut l) = log.lock() {
        l.push(Recorded {
            method: method.clone(),
            path: path.to_string(),
            query: query.to_string(),
            body,
            authorization,
        });
    }
    let (status, text) = routes
        .lock()
        .ok()
        .and_then(|mut r| {
            let q = r.get_mut(&(method, path.to_string()))?;
            Some(if q.len() > 1 {
                q.remove(0)
            } else {
                q.first()?.clone()
            })
        })
        .unwrap_or((404, "{}".into()));
    let _ = write!(
        s,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
}
