use serde_json::Value;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum GoogleError {
    #[error("rete non raggiungibile: {0}")]
    Offline(String),
    #[error("token non valido o revocato")]
    Unauthorized,
    #[error("accesso negato: {0}")]
    Forbidden(String),
    #[error("quota superata")]
    RateLimited { retry_after: Option<u64> },
    #[error("errore HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("risposta non valida: {0}")]
    Parse(String),
    #[error("autorizzazione: {0}")]
    Auth(String),
}

pub type Result<T> = std::result::Result<T, GoogleError>;

/// Il pacchetto di sincronizzazione puo' superare i 10 MB predefiniti.
const MAX_BODY: u64 = 64 * 1024 * 1024;

const BASE_TIME: Duration = Duration::from_secs(30);

/// Tempo per l'intera richiesta: con una linea lenta (32 KB/s) un pacchetto di qualche MB ne
/// chiede piu' dei 30 secondi che bastano per le altre.
fn time_for(method: &str, url: &str, sent: usize) -> Duration {
    let download = method == "GET" && url.contains("alt=media");
    BASE_TIME + Duration::from_secs(sent as u64 / (32 * 1024) + if download { 150 } else { 0 })
}

#[derive(Debug, Clone)]
pub struct Endpoints {
    pub auth: String,
    pub token: String,
    pub revoke: String,
    pub userinfo: String,
    pub gmail: String,
    pub calendar: String,
    pub drive: String,
    pub drive_upload: String,
    pub tasks: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            userinfo: "https://openidconnect.googleapis.com/v1/userinfo".into(),
            gmail: "https://gmail.googleapis.com/gmail/v1".into(),
            calendar: "https://www.googleapis.com/calendar/v3".into(),
            drive: "https://www.googleapis.com/drive/v3".into(),
            drive_upload: "https://www.googleapis.com/upload/drive/v3".into(),
            tasks: "https://tasks.googleapis.com/tasks/v1".into(),
        }
    }
}

impl Endpoints {
    /// Tutti gli endpoint su un unico server (test).
    pub fn all_on(base: &str) -> Self {
        Self {
            auth: format!("{base}/auth"),
            token: format!("{base}/token"),
            revoke: format!("{base}/revoke"),
            userinfo: format!("{base}/userinfo"),
            gmail: format!("{base}/gmail"),
            calendar: format!("{base}/calendar"),
            drive: format!("{base}/drive"),
            drive_upload: format!("{base}/upload"),
            tasks: format!("{base}/tasks"),
        }
    }
}

pub enum Body {
    Empty,
    Json(Value),
    Form(Vec<(String, String)>),
    Bytes(Vec<u8>, String),
}

pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    pub retry_after: Option<u64>,
}

impl Response {
    pub fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.body).map_err(|e| GoogleError::Parse(e.to_string()))
    }
}

/// Politica di ripetizione per 429 e 5xx.
#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    pub attempts: u32,
    pub base_ms: u64,
    pub max_ms: u64,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            attempts: 4,
            base_ms: 500,
            max_ms: 30_000,
        }
    }
}

impl Backoff {
    /// Ritardo esponenziale con jitter pieno, oppure `Retry-After` se presente.
    pub fn delay(&self, attempt: u32, retry_after: Option<u64>) -> Duration {
        if let Some(s) = retry_after {
            return Duration::from_secs(s.min(self.max_ms / 1000 + 1));
        }
        let cap = self
            .base_ms
            .saturating_mul(1u64 << attempt.min(16))
            .min(self.max_ms);
        let mut r = [0u8; 8];
        let _ = getrandom::fill(&mut r);
        Duration::from_millis(if cap == 0 {
            0
        } else {
            u64::from_le_bytes(r) % (cap + 1)
        })
    }
}

#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
    pub backoff: Backoff,
}

impl Default for Http {
    fn default() -> Self {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(BASE_TIME))
            .build()
            .into();
        Self {
            agent,
            backoff: Backoff::default(),
        }
    }
}

impl Http {
    fn once(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: &Body,
    ) -> Result<Response> {
        let mut b = ureq::http::Request::builder().method(method).uri(url);
        for (k, v) in headers {
            b = b.header(*k, v.as_str());
        }
        let (bytes, ctype) = match body {
            Body::Empty => (Vec::new(), None),
            Body::Json(v) => (
                v.to_string().into_bytes(),
                Some("application/json".to_string()),
            ),
            Body::Form(f) => (
                f.iter()
                    .map(|(k, v)| format!("{}={}", crate::encode(k), crate::encode(v)))
                    .collect::<Vec<_>>()
                    .join("&")
                    .into_bytes(),
                Some("application/x-www-form-urlencoded".to_string()),
            ),
            Body::Bytes(d, t) => (d.clone(), Some(t.clone())),
        };
        if let Some(t) = ctype {
            b = b.header("Content-Type", t);
        }
        let time = time_for(method, url, bytes.len());
        let req = b
            .body(bytes)
            .map_err(|e| GoogleError::Parse(e.to_string()))?;
        let req = self
            .agent
            .configure_request(req)
            .timeout_global(Some(time))
            .build();
        let mut resp = self
            .agent
            .run(req)
            .map_err(|e| GoogleError::Offline(e.to_string()))?;
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse().ok());
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_vec()
            .map_err(|e| GoogleError::Offline(e.to_string()))?;
        Ok(Response {
            status,
            body,
            retry_after,
        })
    }

    /// Esegue la richiesta ripetendola con backoff su 429 e 5xx.
    pub fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: &Body,
    ) -> Result<Response> {
        let mut attempt = 0;
        loop {
            let r = self.once(method, url, headers, body)?;
            let retryable = r.status == 429 || (500..600).contains(&r.status);
            if !retryable || attempt + 1 >= self.backoff.attempts {
                return Ok(r);
            }
            std::thread::sleep(self.backoff.delay(attempt, r.retry_after));
            attempt += 1;
        }
    }
}

pub fn check(r: Response) -> Result<Response> {
    match r.status {
        200..=299 => Ok(r),
        401 => Err(GoogleError::Unauthorized),
        429 => Err(GoogleError::RateLimited {
            retry_after: r.retry_after,
        }),
        403 => {
            let text = String::from_utf8_lossy(&r.body).into_owned();
            if text.contains("rateLimitExceeded") || text.contains("userRateLimitExceeded") {
                Err(GoogleError::RateLimited { retry_after: None })
            } else {
                Err(GoogleError::Forbidden(text.chars().take(300).collect()))
            }
        }
        status => Err(GoogleError::Http {
            status,
            body: String::from_utf8_lossy(&r.body).chars().take(300).collect(),
        }),
    }
}

fn check_r(r: Result<Response>) -> Result<Response> {
    check(r?)
}

/// Chiamate autenticate con un access token.
pub struct Api {
    pub http: Http,
    pub ep: Endpoints,
    token: String,
}

impl Api {
    pub fn new(http: Http, ep: Endpoints, access_token: String) -> Self {
        Self {
            http,
            ep,
            token: access_token,
        }
    }

    fn auth(&self) -> Vec<(&'static str, String)> {
        vec![("Authorization", format!("Bearer {}", self.token))]
    }

    pub fn get_json(&self, url: &str) -> Result<Value> {
        check_r(self.http.send("GET", url, &self.auth(), &Body::Empty))?.json()
    }

    pub fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        Ok(check_r(self.http.send("GET", url, &self.auth(), &Body::Empty))?.body)
    }

    pub fn send_json(&self, method: &str, url: &str, body: Value) -> Result<Value> {
        let r = check_r(self.http.send(method, url, &self.auth(), &Body::Json(body)))?;
        if r.body.is_empty() {
            return Ok(Value::Null);
        }
        r.json()
    }

    pub fn send_bytes(
        &self,
        method: &str,
        url: &str,
        data: Vec<u8>,
        content_type: &str,
    ) -> Result<Value> {
        let r = check_r(self.http.send(
            method,
            url,
            &self.auth(),
            &Body::Bytes(data, content_type.to_string()),
        ))?;
        r.json()
    }

    pub fn delete(&self, url: &str) -> Result<()> {
        check_r(self.http.send("DELETE", url, &self.auth(), &Body::Empty)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_transfers_get_more_time() {
        assert_eq!(time_for("GET", "/files?q=x", 0), BASE_TIME);
        assert!(time_for("PATCH", "/files/1", 4 * 1024 * 1024) > Duration::from_secs(120));
        assert!(time_for("GET", "/files/1?alt=media", 0) > Duration::from_secs(120));
    }

    #[test]
    fn backoff_is_bounded_and_honours_retry_after() {
        let b = Backoff::default();
        for attempt in 0..10 {
            assert!(b.delay(attempt, None) <= Duration::from_millis(b.max_ms));
        }
        assert_eq!(b.delay(0, Some(2)), Duration::from_secs(2));
        assert!(b.delay(0, Some(10_000)) <= Duration::from_secs(31));
    }

    #[test]
    fn status_mapping() {
        let r = |status, body: &str| Response {
            status,
            body: body.as_bytes().to_vec(),
            retry_after: Some(3),
        };
        assert!(matches!(check(r(401, "")), Err(GoogleError::Unauthorized)));
        assert!(matches!(
            check(r(429, "")),
            Err(GoogleError::RateLimited {
                retry_after: Some(3)
            })
        ));
        assert!(matches!(
            check(r(403, "rateLimitExceeded")),
            Err(GoogleError::RateLimited { .. })
        ));
        assert!(matches!(
            check(r(403, "nope")),
            Err(GoogleError::Forbidden(_))
        ));
        assert!(matches!(
            check(r(500, "x")),
            Err(GoogleError::Http { status: 500, .. })
        ));
        assert!(check(r(200, "{}")).is_ok());
    }
}
