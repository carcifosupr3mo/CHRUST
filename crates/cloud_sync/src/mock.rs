//! Server WebDAV minimo su questo PC, per test e selftest.

use base64::Engine;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[derive(Default)]
pub struct State {
    files: HashMap<String, (Vec<u8>, u64)>,
    folder: bool,
    counter: u64,
    auth: Option<String>,
    /// Il server non dichiara ETag e ignora le condizioni.
    pub no_etag: bool,
    /// La prossima scrittura del pacchetto resta a meta'.
    pub truncate_next_main: bool,
    pub redirect: bool,
    /// Il server non accetta connessioni.
    pub offline: bool,
}

pub struct DavServer {
    port: u16,
    state: Arc<Mutex<State>>,
}

fn lock(s: &Mutex<State>) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DavServer {
    pub fn start(user: &str, password: &str) -> std::io::Result<Self> {
        let l = TcpListener::bind(("127.0.0.1", 0))?;
        let port = l.local_addr()?.port();
        let auth = (!user.is_empty()).then(|| {
            let raw = format!("{user}:{password}");
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(raw)
            )
        });
        let state = Arc::new(Mutex::new(State {
            auth,
            ..State::default()
        }));
        let st = state.clone();
        std::thread::Builder::new()
            .name("mock-webdav".into())
            .spawn(move || {
                for s in l.incoming().flatten() {
                    let st = st.clone();
                    std::thread::spawn(move || {
                        let _ = serve(s, &st);
                    });
                }
            })?;
        Ok(Self { port, state })
    }

    pub fn url(&self, folder: &str) -> String {
        format!("http://127.0.0.1:{}/{folder}", self.port)
    }

    pub fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut lock(&self.state));
    }

    /// Nome -> contenuto.
    pub fn files(&self) -> HashMap<String, Vec<u8>> {
        lock(&self.state)
            .files
            .iter()
            .map(|(k, v)| (k.clone(), v.0.clone()))
            .collect()
    }

    pub fn put(&self, name: &str, data: Vec<u8>) {
        let mut s = lock(&self.state);
        s.counter += 1;
        let n = s.counter;
        s.files.insert(name.into(), (data, n));
    }
}

fn serve(mut s: TcpStream, state: &Mutex<State>) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    if lock(state).offline {
        return Ok(());
    }
    let mut data = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    let (head, mut body) = loop {
        let n = s.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break (
                String::from_utf8_lossy(&data[..i]).into_owned(),
                data[i + 4..].to_vec(),
            );
        }
    };
    let header = |name: &str| {
        head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    };
    let len: usize = header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while body.len() < len {
        let n = s.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        body.extend_from_slice(&buf[..n]);
    }
    let mut first = head.split_whitespace();
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let name = path.rsplit('/').next().unwrap_or("").to_string();
    let mut st = lock(state);
    let mut etag = String::new();
    let (code, reply): (u16, Vec<u8>) = if st.auth.is_some() && header("authorization") != st.auth {
        (401, Vec::new())
    } else if st.redirect {
        (302, Vec::new())
    } else if method == "MKCOL" {
        let new = !std::mem::replace(&mut st.folder, true);
        (if new { 201 } else { 405 }, Vec::new())
    } else if method == "PROPFIND" {
        if st.folder {
            let list: String = st
                .files
                .keys()
                .map(|n| format!("<D:response><D:href>/d/{n}</D:href></D:response>"))
                .collect();
            let xml = format!(
                "<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\"><D:response><D:href>/d/</D:href></D:response>{list}</D:multistatus>"
            );
            (207, xml.into_bytes())
        } else {
            (404, Vec::new())
        }
    } else if !st.folder {
        (if method == "PUT" { 409 } else { 404 }, Vec::new())
    } else {
        let current = st.files.get(&name).map(|f| format!("\"v{}\"", f.1));
        match method {
            "GET" => match st.files.get(&name) {
                Some(f) => {
                    if !st.no_etag {
                        etag = format!("ETag: \"v{}\"\r\n", f.1);
                    }
                    (200, f.0.clone())
                }
                None => (404, Vec::new()),
            },
            "PUT" => {
                let blocked = !st.no_etag
                    && (header("if-match").is_some_and(|m| Some(m) != current)
                        || (header("if-none-match").is_some() && current.is_some()));
                if blocked {
                    (412, Vec::new())
                } else {
                    if name == crate::transport::MAIN && std::mem::take(&mut st.truncate_next_main)
                    {
                        body.truncate(body.len() / 2);
                    }
                    st.counter += 1;
                    let n = st.counter;
                    st.files.insert(name, (body, n));
                    (201, Vec::new())
                }
            }
            "DELETE" => {
                st.files.remove(&name);
                (204, Vec::new())
            }
            _ => (405, Vec::new()),
        }
    };
    drop(st);
    let place = if code == 302 {
        "Location: http://example.com/\r\n"
    } else {
        ""
    };
    s.write_all(
        format!(
            "HTTP/1.1 {code} X\r\n{etag}{place}Content-Length: {}\r\nConnection: close\r\n\r\n",
            reply.len()
        )
        .as_bytes(),
    )?;
    s.write_all(&reply)
}
