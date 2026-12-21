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

/// Cartella applicativa di Drive simulata: conserva davvero i file.
#[derive(Default)]
pub struct AppData {
    /// (id, nome, contenuto)
    files: Vec<(String, String, Vec<u8>)>,
    created: usize,
    on: bool,
    /// Drive rifiuta ogni richiesta.
    pub refuse: bool,
    /// La prossima scrittura del file con questo nome resta a meta'.
    pub truncate: Option<String>,
    /// Un altro PC scrive in questo file subito dopo la prossima lettura: (nome, contenuto).
    pub intruder: Option<(String, Vec<u8>)>,
    /// Attesa prima di ogni risposta.
    pub slow: std::time::Duration,
    /// File per pagina negli elenchi (0 = tutti).
    pub page: usize,
}

/// Nome e contenuto di una creazione `multipart/related`.
fn multipart(body: &[u8]) -> Option<(String, Vec<u8>)> {
    let find = |from: usize, what: &[u8]| {
        body[from..]
            .windows(what.len())
            .position(|w| w == what)
            .map(|i| from + i)
    };
    let edge = &body[..find(0, b"\r\n")?];
    let json = find(0, b"\r\n\r\n")? + 4;
    let second = find(json, edge)?;
    let data = find(second, b"\r\n\r\n")? + 4;
    let end = find(data, &[b"\r\n", edge, b"--"].concat())?;
    let v: serde_json::Value = serde_json::from_slice(&body[json..second - 2]).ok()?;
    Some((v["name"].as_str()?.to_string(), body[data..end].to_vec()))
}

impl AppData {
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        self.files.iter().find(|f| f.1 == name).map(|f| f.2.clone())
    }

    pub fn write(&mut self, name: &str, data: Vec<u8>) {
        match self.files.iter_mut().find(|f| f.1 == name) {
            Some(f) => f.2 = data,
            None => {
                self.add(name, data);
            }
        }
    }

    /// Un file in piu', anche se il nome c'e' gia'.
    pub fn add(&mut self, name: &str, data: Vec<u8>) -> String {
        self.created += 1;
        let id = format!("D{}", self.created);
        self.files.push((id.clone(), name.into(), data));
        id
    }

    pub fn delete(&mut self, name: &str) {
        self.files.retain(|f| f.1 != name);
    }

    pub fn names(&self) -> Vec<String> {
        self.files.iter().map(|f| f.1.clone()).collect()
    }

    /// Risposta di Drive, se la richiesta riguarda questa cartella.
    fn answer(
        &mut self,
        method: &str,
        path: &str,
        query: &str,
        body: &[u8],
    ) -> Option<(u16, Vec<u8>)> {
        let ours = path.starts_with("/drive/files/")
            || path.starts_with("/upload/files/")
            || path == "/upload/files"
            || (path == "/drive/files" && query.contains("appDataFolder"));
        if !self.on || !ours {
            return None;
        }
        if self.refuse {
            return Some((403, b"{}".to_vec()));
        }
        let id = path.rsplit('/').next().unwrap_or("");
        let at = self.files.iter().position(|f| f.0 == id);
        Some(match (method, at) {
            ("GET", None) if path == "/drive/files" => {
                let query = crate::decode(query);
                let wanted = query
                    .split_once("name = '")
                    .and_then(|(_, r)| r.split_once('\''))
                    .map(|(n, _)| n.to_string());
                let mut list: Vec<_> = self
                    .files
                    .iter()
                    .filter(|f| wanted.as_ref().is_none_or(|w| *w == f.1))
                    .map(|f| {
                        serde_json::json!({"id": f.0, "name": f.1, "size": f.2.len().to_string()})
                    })
                    .collect();
                let from: usize = query
                    .split_once("pageToken=")
                    .and_then(|(_, r)| r.split('&').next()?.parse().ok())
                    .unwrap_or(0);
                let mut reply = serde_json::json!({});
                if self.page > 0 && list.len() > from + self.page {
                    reply["nextPageToken"] = (from + self.page).to_string().into();
                    list.truncate(from + self.page);
                }
                reply["files"] = list.split_off(from.min(list.len())).into();
                (200, reply.to_string().into_bytes())
            }
            ("POST", None) => match multipart(body) {
                Some((name, mut data)) => {
                    if self.truncate.as_ref() == Some(&name) {
                        data.truncate(data.len() / 2);
                        self.truncate = None;
                    }
                    let id = self.add(&name, data);
                    (
                        200,
                        serde_json::json!({ "id": id }).to_string().into_bytes(),
                    )
                }
                None => (400, b"{}".to_vec()),
            },
            ("GET", Some(i)) => {
                let data = self.files[i].2.clone();
                if self
                    .intruder
                    .as_ref()
                    .is_some_and(|x| x.0 == self.files[i].1)
                    && let Some((_, new)) = self.intruder.take()
                {
                    self.files[i].2 = new;
                }
                (200, data)
            }
            ("PATCH", Some(i)) => {
                let mut data = body.to_vec();
                if self.truncate.as_ref() == Some(&self.files[i].1) {
                    data.truncate(data.len() / 2);
                    self.truncate = None;
                }
                self.files[i].2 = data;
                (200, b"{}".to_vec())
            }
            ("DELETE", Some(i)) => {
                self.files.remove(i);
                (204, Vec::new())
            }
            _ => (404, b"{}".to_vec()),
        })
    }
}

pub struct MockServer {
    pub base: String,
    appdata: Arc<Mutex<AppData>>,
    routes: Arc<Mutex<Routes>>,
    log: Arc<Mutex<Vec<Recorded>>>,
}

impl MockServer {
    pub fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let base = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let routes: Arc<Mutex<Routes>> = Arc::default();
        let log: Arc<Mutex<Vec<Recorded>>> = Arc::default();
        let appdata: Arc<Mutex<AppData>> = Arc::default();
        let (r, l, d) = (routes.clone(), log.clone(), appdata.clone());
        std::thread::Builder::new()
            .name("mock-google".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (r, l, d) = (r.clone(), l.clone(), d.clone());
                    std::thread::spawn(move || serve(stream, &r, &l, &d));
                }
            })?;
        Ok(Self {
            base,
            appdata,
            routes,
            log,
        })
    }

    /// Da qui Drive conserva i file della cartella applicativa. Restituisce la cartella.
    pub fn appdata(&self) -> Arc<Mutex<AppData>> {
        if let Ok(mut d) = self.appdata.lock() {
            d.on = true;
        }
        self.appdata.clone()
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

fn serve(
    mut s: std::net::TcpStream,
    routes: &Mutex<Routes>,
    log: &Mutex<Vec<Recorded>>,
    appdata: &Mutex<AppData>,
) {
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
    let raw = data[head_end..].to_vec();
    let body = String::from_utf8_lossy(&raw).into_owned();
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
    let slow = appdata.lock().map(|d| d.slow).unwrap_or_default();
    if path.contains("/files") && !slow.is_zero() {
        std::thread::sleep(slow);
    }
    let stored = appdata
        .lock()
        .ok()
        .and_then(|mut d| d.answer(&method, path, query, &raw));
    if let Some((status, reply)) = stored {
        let _ = write!(
            s,
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            reply.len()
        );
        let _ = s.write_all(&reply);
        return;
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
