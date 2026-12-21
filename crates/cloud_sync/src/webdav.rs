//! Pacchetto su un server WebDAV: NAS, Nextcloud, server di casa.
//!
//! Il server vede solo un file cifrato. La password dell'account WebDAV viaggia nell'intestazione
//! HTTP, quindi `http://` e' ammesso solo verso indirizzi della rete di casa.

use crate::transport::{
    Blob, Expect, MAX_SIZE, Result, Transport, TransportError, content_tag, known_name,
};
use base64::Engine;
use std::net::IpAddr;
use std::time::Duration;
use ureq::http::{Request, Response, Uri};
use ureq::tls::{RootCerts, TlsConfig};

pub struct WebDav {
    /// Cartella, con la barra finale.
    base: String,
    auth: Option<String>,
    agent: ureq::Agent,
}

/// Host della rete di casa: loopback, indirizzi privati, nomi senza dominio pubblico.
pub fn home_host(host: &str) -> bool {
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local(),
            IpAddr::V6(v) => {
                v.is_loopback()
                    || (v.segments()[0] & 0xfe00) == 0xfc00
                    || (v.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    !host.is_empty()
        && !host.ends_with('.')
        && (!host.contains('.')
            || [
                ".local",
                ".lan",
                ".home",
                ".home.arpa",
                ".internal",
                ".fritz.box",
                ".localhost",
            ]
            .iter()
            .any(|s| host.ends_with(s)))
}

fn encode_path(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@%".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = b
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Nomi nostri tra gli `<href>` di una risposta PROPFIND, qualunque sia il prefisso XML.
fn names_in(xml: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in xml.split('<').skip(1) {
        let Some((tag, text)) = part.split_once('>') else {
            continue;
        };
        let tag = tag.split_whitespace().next().unwrap_or("");
        if !tag
            .rsplit(':')
            .next()
            .is_some_and(|t| t.eq_ignore_ascii_case("href"))
            || tag.starts_with('/')
        {
            continue;
        }
        let name = decode(text.trim().rsplit('/').next().unwrap_or(""));
        if known_name(&name) && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

impl WebDav {
    pub fn new(url: &str, user: &str, password: &str) -> Result<Self> {
        let bad = |m: &str| Err(TransportError::Refused(m.into()));
        let url = url.trim();
        let Some((scheme, rest)) = url.split_once("://") else {
            return bad("l'indirizzo deve iniziare con https://");
        };
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        if authority.contains('@') || url.contains(['?', '#', '\\']) {
            return bad("indirizzo non valido: nome utente e password vanno nei loro campi");
        }
        let scheme = scheme.to_ascii_lowercase();
        let base = format!(
            "{scheme}://{authority}/{}",
            encode_path(path.trim_end_matches('/'))
        );
        let Some(host) = base
            .parse::<Uri>()
            .ok()
            .and_then(|u| u.host().map(str::to_string))
        else {
            return bad("indirizzo non valido");
        };
        let home = home_host(&host);
        if scheme != "https" && !(scheme == "http" && home) {
            return bad(
                "fuori dalla rete di casa serve https://, altrimenti la password viaggerebbe in chiaro",
            );
        }
        if user.contains(':') || user.chars().any(char::is_control) {
            return bad("nome utente non valido");
        }
        let auth = (!user.is_empty()).then(|| {
            let raw = format!("{user}:{password}");
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(raw)
            )
        });
        let mut config = ureq::Agent::config_builder()
            // un rimando porterebbe password e pacchetto altrove
            .max_redirects(0)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(120)))
            .user_agent("Chrust")
            // i certificati validi sono quelli di Windows, compresi quelli aggiunti dall'utente
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            );
        if home {
            config = config.proxy(None);
        }
        Ok(Self {
            base: if base.ends_with('/') {
                base
            } else {
                format!("{base}/")
            },
            auth,
            agent: config.build().into(),
        })
    }

    fn send(
        &self,
        method: &str,
        name: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<Response<ureq::Body>> {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("{}{name}", self.base));
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        if let Some(a) = &self.auth {
            req = req.header("Authorization", a);
        }
        let fail = |e: ureq::Error| {
            TransportError::Unreachable(match e {
                ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
                    "certificato del server non valido per Windows".into()
                }
                ureq::Error::Timeout(_) => "il server non risponde".into(),
                e => format!("server non raggiungibile ({e})"),
            })
        };
        let wrong = |_| TransportError::Other("richiesta non valida".into());
        let r = if body.is_empty() {
            self.agent.run(req.body(()).map_err(wrong)?)
        } else {
            self.agent.run(req.body(body).map_err(wrong)?)
        }
        .map_err(fail)?;
        match r.status().as_u16() {
            401 => Err(TransportError::Refused(
                "nome utente o password del server non validi".into(),
            )),
            403 => Err(TransportError::Refused(
                "il server non permette di usare questa cartella".into(),
            )),
            507 => Err(TransportError::Refused("spazio esaurito sul server".into())),
            300..=399 => Err(TransportError::Refused(
                "il server rimanda a un altro indirizzo: scrivi quello definitivo".into(),
            )),
            500..=599 => Err(TransportError::Unreachable(format!(
                "errore del server ({})",
                r.status().as_u16()
            ))),
            _ => Ok(r),
        }
    }

    fn check(name: &str) -> Result<()> {
        if known_name(name) {
            Ok(())
        } else {
            Err(TransportError::Other("nome non ammesso".into()))
        }
    }

    /// Crea la cartella se manca (solo l'ultimo livello, come prevede WebDAV).
    pub fn create(&self) -> Result<()> {
        let r = self.send(
            "PROPFIND",
            "",
            &[("Depth", "0"), ("Content-Type", "application/xml")],
            PROPS,
        )?;
        match r.status().as_u16() {
            200..=299 => Ok(()),
            404 => match self.send("MKCOL", "", &[], &[])?.status().as_u16() {
                200..=299 | 405 => Ok(()),
                s => Err(TransportError::Refused(format!(
                    "cartella non creata sul server ({s}): creala tu e riprova"
                ))),
            },
            s => Err(TransportError::Refused(format!(
                "a questo indirizzo non c'e' un server WebDAV ({s})"
            ))),
        }
    }
}

const PROPS: &[u8] = br#"<?xml version="1.0" encoding="utf-8"?><propfind xmlns="DAV:"><prop><getetag/></prop></propfind>"#;

impl Transport for WebDav {
    fn read(&mut self, name: &str) -> Result<Option<Blob>> {
        Self::check(name)?;
        let mut r = self.send(
            "GET",
            name,
            &[
                ("Cache-Control", "no-cache"),
                ("Accept-Encoding", "identity"),
            ],
            &[],
        )?;
        match r.status().as_u16() {
            200 => {}
            404 | 410 => return Ok(None),
            s => {
                return Err(TransportError::Other(format!(
                    "risposta inattesa del server ({s})"
                )));
            }
        }
        let etag = r
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let data = r
            .body_mut()
            .with_config()
            .limit(MAX_SIZE)
            .read_to_vec()
            .map_err(|_| TransportError::Unreachable("lettura interrotta".into()))?;
        // un ETag debole non vale per If-Match: si confronta il contenuto
        let tag = etag
            .filter(|t| t.starts_with('"'))
            .unwrap_or_else(|| content_tag(&data));
        Ok(Some(Blob { data, tag }))
    }

    fn write(&mut self, name: &str, data: &[u8], expect: Expect<'_>) -> Result<()> {
        Self::check(name)?;
        let mut headers = vec![("Content-Type", "application/octet-stream")];
        match expect {
            Expect::Any => {}
            Expect::Absent => headers.push(("If-None-Match", "*")),
            Expect::Tag(t) if t.starts_with("sha:") => {
                if self.read(name)?.is_none_or(|b| content_tag(&b.data) != t) {
                    return Err(TransportError::Conflict);
                }
            }
            Expect::Tag(t) => headers.push(("If-Match", t)),
        }
        match self.send("PUT", name, &headers, data)?.status().as_u16() {
            200..=299 => Ok(()),
            412 | 423 => Err(TransportError::Conflict),
            404 | 409 => Err(TransportError::Unreachable(
                "la cartella sul server non c'e' piu'".into(),
            )),
            s => Err(TransportError::Refused(format!(
                "il server ha rifiutato la scrittura ({s})"
            ))),
        }
    }

    fn list(&mut self) -> Result<Vec<String>> {
        let mut r = self.send(
            "PROPFIND",
            "",
            &[("Depth", "1"), ("Content-Type", "application/xml")],
            PROPS,
        )?;
        match r.status().as_u16() {
            200..=299 => {}
            404 => {
                return Err(TransportError::Unreachable(
                    "la cartella sul server non c'e' piu'".into(),
                ));
            }
            s => {
                return Err(TransportError::Other(format!(
                    "il server non elenca la cartella ({s})"
                )));
            }
        }
        let xml = r
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .map_err(|_| TransportError::Unreachable("lettura interrotta".into()))?;
        Ok(names_in(&xml))
    }

    fn delete(&mut self, name: &str) -> Result<()> {
        Self::check(name)?;
        match self.send("DELETE", name, &[], &[])?.status().as_u16() {
            200..=299 | 404 => Ok(()),
            s => Err(TransportError::Other(format!("non eliminato ({s})"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::DavServer;
    use crate::transport::tests::{KEY, ids, with};
    use crate::transport::{MAIN, exchange, versions};

    #[test]
    fn plain_http_only_at_home() {
        for ok in [
            "https://cloud.example.com/remote.php/dav/files/io/Chrust",
            "http://192.168.1.10:5005/chrust",
            "http://nas/chrust",
            "http://nas.local/",
            "http://[fd00::1]:80/x",
        ] {
            assert!(WebDav::new(ok, "io", "x").is_ok(), "{ok}");
        }
        for bad in [
            "http://cloud.example.com/",
            "http://8.8.8.8/",
            "ftp://nas/",
            "nas/chrust",
            "https://io:segreta@cloud.example.com/",
            "https://cloud.example.com/?x=1",
            "http://192.168.1.10.example.com/",
            "",
        ] {
            assert!(WebDav::new(bad, "io", "x").is_err(), "{bad}");
        }
        assert!(WebDav::new("https://a.example/", "a:b", "x").is_err());
        let d = WebDav::new("https://a.example/Mia cartella/", "", "").unwrap();
        assert_eq!(d.base, "https://a.example/Mia%20cartella/");
    }

    #[test]
    fn only_our_names_are_read_from_a_listing() {
        let xml = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">
<d:response><d:href>/dav/Chrust/</d:href></d:response>
<d:response><d:href>/dav/Chrust/chrust-sync.bin</d:href></d:response>
<D:response><D:href xml:lang="it">http://nas/dav/chrust%2Dsync-12.bin</D:href></D:response>
<d:response><d:href>/dav/Chrust/foto.jpg</d:href></d:response>
<d:response><d:href>/dav/Chrust/..%2Fchrust-sync-1.bin</d:href></d:response></d:multistatus>"#;
        assert_eq!(names_in(xml), ["chrust-sync.bin", "chrust-sync-12.bin"]);
    }

    #[test]
    fn exchange_over_a_real_server() {
        let s = DavServer::start("io", "segreta").unwrap();
        let mut dav = WebDav::new(&s.url("casa/Chrust"), "io", "segreta").unwrap();
        assert!(matches!(dav.list(), Err(TransportError::Unreachable(_))));
        dav.create().unwrap();
        dav.create().unwrap();
        exchange(&mut dav, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        let r = exchange(&mut dav, &KEY, &with("due", 2), "pc2", 2000).unwrap();
        assert_eq!(ids(&r.merged), ["due", "uno"]);
        assert_eq!(versions(&mut dav).unwrap(), [2000, 1000]);
        // il server non vede mai dati in chiaro
        assert!(
            s.files()
                .values()
                .all(|d| !d.windows(7).any(|w| w == b"example"))
        );
        // ETag superato: conflitto, non sovrascrittura
        let old = dav.read(MAIN).unwrap().unwrap();
        exchange(&mut dav, &KEY, &with("tre", 3), "pc3", 3000).unwrap();
        assert!(old.tag.starts_with('"'));
        assert_eq!(
            dav.write(MAIN, b"x", Expect::Tag(&old.tag)),
            Err(TransportError::Conflict)
        );
        assert_eq!(
            dav.write(MAIN, b"x", Expect::Absent),
            Err(TransportError::Conflict)
        );
    }

    #[test]
    fn servers_without_etags_or_with_truncated_writes_still_converge() {
        let s = DavServer::start("", "").unwrap();
        s.set(|o| {
            o.no_etag = true;
            o.truncate_next_main = true;
        });
        let mut dav = WebDav::new(&s.url("x"), "", "").unwrap();
        dav.create().unwrap();
        exchange(&mut dav, &KEY, &with("uno", 1), "pc1", 1000).unwrap();
        let r = exchange(&mut dav, &KEY, &with("due", 2), "pc2", 2000).unwrap();
        assert_eq!(ids(&r.merged), ["due", "uno"]);
        assert!(crate::open(&s.files()[MAIN], &KEY).is_ok());
    }

    #[test]
    fn clear_errors() {
        let s = DavServer::start("io", "segreta").unwrap();
        let mut wrong = WebDav::new(&s.url("x"), "io", "sbagliata").unwrap();
        assert!(matches!(
            wrong.read(MAIN),
            Err(TransportError::Refused(m)) if m.contains("password")
        ));
        s.set(|o| o.redirect = true);
        let mut dav = WebDav::new(&s.url("x"), "io", "segreta").unwrap();
        assert!(matches!(
            dav.read(MAIN),
            Err(TransportError::Refused(m)) if m.contains("rimanda")
        ));
        assert!(dav.read("../altro").is_err());
        drop(s);
        let mut gone = WebDav::new("http://127.0.0.1:9/x", "", "").unwrap();
        assert!(matches!(
            gone.read(MAIN),
            Err(TransportError::Unreachable(_))
        ));
    }
}
