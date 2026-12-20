use crate::http::{Body, Endpoints, GoogleError, Http, Result, check};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ClientCreds {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn generate() -> Result<Self> {
        let mut raw = [0u8; 64];
        getrandom::fill(&mut raw).map_err(|e| GoogleError::Auth(e.to_string()))?;
        Ok(Self::from_verifier(&URL_SAFE_NO_PAD.encode(raw)))
    }

    pub fn from_verifier(verifier: &str) -> Self {
        Self {
            verifier: verifier.to_string(),
            challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        }
    }
}

pub fn random_state() -> Result<String> {
    let mut raw = [0u8; 24];
    getrandom::fill(&mut raw).map_err(|e| GoogleError::Auth(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(raw))
}

pub fn auth_url(
    ep: &Endpoints,
    client_id: &str,
    redirect: &str,
    challenge: &str,
    state: &str,
) -> String {
    let scope = crate::SCOPES.join(" ");
    let q = crate::query(&[
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("response_type", "code"),
        ("scope", &scope),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", state),
        ("access_type", "offline"),
        ("prompt", "consent"),
    ]);
    format!("{}?{q}", ep.auth)
}

/// Server HTTP minimale in ascolto su `127.0.0.1` per il redirect OAuth.
pub struct Loopback {
    listener: TcpListener,
    pub port: u16,
}

impl Loopback {
    pub fn bind() -> Result<Self> {
        let listener =
            TcpListener::bind(("127.0.0.1", 0)).map_err(|e| GoogleError::Auth(e.to_string()))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| GoogleError::Auth(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| GoogleError::Auth(e.to_string()))?
            .port();
        Ok(Self { listener, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Attende il codice di autorizzazione; ignora richieste senza codice o con `state` errato.
    pub fn wait_for_code(&self, state: &str, timeout: Duration) -> Result<String> {
        let deadline = Instant::now() + timeout;
        loop {
            if Instant::now() >= deadline {
                return Err(GoogleError::Auth(
                    "tempo scaduto in attesa dell'autorizzazione".into(),
                ));
            }
            let mut stream = match self.listener.accept() {
                Ok((s, _)) => s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                Err(e) => return Err(GoogleError::Auth(e.to_string())),
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let target = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("");
            let params = parse_query(target.split_once('?').map(|(_, q)| q).unwrap_or(""));
            let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
            let (status, text, result) = if get("state").as_deref() != Some(state) {
                ("400 Bad Request", "Richiesta non valida.", None)
            } else if let Some(err) = get("error") {
                (
                    "200 OK",
                    "Autorizzazione negata. Puoi chiudere questa scheda.",
                    Some(Err(err)),
                )
            } else if let Some(code) = get("code") {
                (
                    "200 OK",
                    "Autorizzazione completata. Puoi chiudere questa scheda.",
                    Some(Ok(code)),
                )
            } else {
                ("400 Bad Request", "Richiesta non valida.", None)
            };
            let page =
                format!("<!doctype html><meta charset=utf-8><title>Chrust</title><p>{text}</p>");
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            );
            match result {
                Some(Ok(code)) => return Ok(code),
                Some(Err(e)) => return Err(GoogleError::Auth(e)),
                None => {}
            }
        }
    }
}

pub fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (crate::decode(k), crate::decode(v))
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    pub expires_at_ms: i64,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn parse_tokens(v: &serde_json::Value, previous_refresh: Option<&str>) -> Result<Tokens> {
    let access = v["access_token"]
        .as_str()
        .ok_or_else(|| GoogleError::Parse("access_token mancante".into()))?
        .to_string();
    let secs = v["expires_in"].as_i64().unwrap_or(3600);
    Ok(Tokens {
        access,
        refresh: v["refresh_token"]
            .as_str()
            .map(str::to_string)
            .or_else(|| previous_refresh.map(str::to_string)),
        expires_at_ms: now_ms() + (secs - 60).max(0) * 1000,
    })
}

fn token_request(
    http: &Http,
    ep: &Endpoints,
    form: Vec<(String, String)>,
) -> Result<serde_json::Value> {
    let r = http.send("POST", &ep.token, &[], &Body::Form(form))?;
    if r.status == 400 || r.status == 401 {
        let v = r.json().unwrap_or_default();
        let code = v["error"].as_str().unwrap_or("invalid_request");
        return if code == "invalid_grant" {
            Err(GoogleError::Unauthorized)
        } else {
            Err(GoogleError::Auth(format!(
                "{code}: {}",
                v["error_description"].as_str().unwrap_or("")
            )))
        };
    }
    check(r)?.json()
}

pub fn exchange_code(
    http: &Http,
    ep: &Endpoints,
    creds: &ClientCreds,
    code: &str,
    verifier: &str,
    redirect: &str,
) -> Result<Tokens> {
    let v = token_request(
        http,
        ep,
        vec![
            ("grant_type".into(), "authorization_code".into()),
            ("code".into(), code.into()),
            ("code_verifier".into(), verifier.into()),
            ("redirect_uri".into(), redirect.into()),
            ("client_id".into(), creds.client_id.clone()),
            ("client_secret".into(), creds.client_secret.clone()),
        ],
    )?;
    parse_tokens(&v, None)
}

pub fn refresh(
    http: &Http,
    ep: &Endpoints,
    creds: &ClientCreds,
    refresh_token: &str,
) -> Result<Tokens> {
    let v = token_request(
        http,
        ep,
        vec![
            ("grant_type".into(), "refresh_token".into()),
            ("refresh_token".into(), refresh_token.into()),
            ("client_id".into(), creds.client_id.clone()),
            ("client_secret".into(), creds.client_secret.clone()),
        ],
    )?;
    parse_tokens(&v, Some(refresh_token))
}

pub fn revoke(http: &Http, ep: &Endpoints, token: &str) -> Result<()> {
    check(http.send(
        "POST",
        &ep.revoke,
        &[],
        &Body::Form(vec![("token".into(), token.into())]),
    )?)
    .map(|_| ())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub email: String,
    pub name: String,
}

pub fn userinfo(api: &crate::Api) -> Result<Profile> {
    let v = api.get_json(&api.ep.userinfo)?;
    Ok(Profile {
        email: v["email"]
            .as_str()
            .ok_or_else(|| GoogleError::Parse("email mancante".into()))?
            .to_string(),
        name: v["name"].as_str().unwrap_or_default().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_example() {
        let p = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(p.challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn generated_verifier_is_valid() {
        let p = Pkce::generate().unwrap();
        assert!((43..=128).contains(&p.verifier.len()));
        assert!(
            p.verifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_ne!(p, Pkce::generate().unwrap());
    }

    #[test]
    fn auth_url_contains_pkce_and_scopes() {
        let u = auth_url(
            &Endpoints::default(),
            "cid",
            "http://127.0.0.1:1234",
            "chal",
            "st",
        );
        assert!(u.contains("code_challenge=chal&code_challenge_method=S256"));
        assert!(u.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A1234"));
        assert!(u.contains("gmail.modify"));
        assert!(u.contains("access_type=offline"));
    }

    #[test]
    fn loopback_returns_code_and_rejects_wrong_state() {
        let lb = Loopback::bind().unwrap();
        let port = lb.port;
        let t = std::thread::spawn(move || {
            for path in [
                "/?code=bad&state=other",
                "/favicon.ico",
                "/?code=abc%2F1&state=good",
            ] {
                let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut out = String::new();
                let _ = s.read_to_string(&mut out);
            }
        });
        let code = lb.wait_for_code("good", Duration::from_secs(5)).unwrap();
        assert_eq!(code, "abc/1");
        t.join().unwrap();
    }

    #[test]
    fn loopback_times_out() {
        let lb = Loopback::bind().unwrap();
        assert!(lb.wait_for_code("s", Duration::from_millis(150)).is_err());
    }
}
