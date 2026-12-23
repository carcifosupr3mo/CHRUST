//! Lettura di un'estensione Chromium scompattata: chi e', cosa chiede e con quali rischi, copia
//! controllata nella cartella di Chrust. Nessuna estensione viene eseguita da qui.
#![forbid(unsafe_code)]

use serde_json::Value;
use std::path::{Component, Path, PathBuf};

const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 300 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Manifest {
    /// Identificativo fissato dal campo `key`, se c'e'.
    pub key_id: Option<String>,
    pub name: String,
    pub version: String,
    pub description: String,
    pub permissions: Vec<String>,
    /// Permessi che l'estensione puo' chiedere in seguito.
    pub optional: Vec<String>,
    /// Siti su cui puo' leggere e modificare le pagine.
    pub hosts: Vec<String>,
    /// Pagine interne, relative alla cartella.
    pub popup: Option<String>,
    pub options: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    High,
    Medium,
    Low,
}

/// Chrome ammette commenti `//` nel manifest.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut in_string, mut escaped) = (false, false);
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if in_string {
            in_string = escaped || c != '"';
            escaped = !escaped && c == '\\';
        } else if c == '"' {
            in_string = true;
        } else if c == '/' && it.peek() == Some(&'/') {
            for c in it.by_ref() {
                if c == '\n' {
                    break;
                }
            }
            out.push('\n');
            continue;
        }
        out.push(c);
    }
    out
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&strip_comments(text.trim_start_matches('\u{feff}')))
        .map_err(|e| format!("{} non valido: {e}", path.display()))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// Testo da mostrare: senza caratteri di controllo o che invertono la scrittura.
fn shown(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(*c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
        })
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Pagina interna: percorso relativo dentro l'estensione, con eventuale `?` o `#`.
fn inner_page(v: &Value) -> Option<String> {
    let p = v.as_str()?.trim_start_matches('/');
    let file = p.split(['?', '#']).next().unwrap_or("");
    let safe = !file.is_empty()
        && !p.contains(['\\', ':', '\n', '\r'])
        && Path::new(file)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    safe.then(|| p.to_string())
}

/// La cartella con `manifest.json`: quella scelta o la sua unica sottocartella.
pub fn locate(dir: &Path) -> Option<PathBuf> {
    if dir.join("manifest.json").is_file() {
        return Some(dir.to_path_buf());
    }
    let mut found = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("manifest.json").is_file());
    match (found.next(), found.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

pub fn read(dir: &Path) -> Result<Manifest, String> {
    let m = read_json(&dir.join("manifest.json"))?;
    match m["manifest_version"].as_i64() {
        Some(3) => {}
        Some(2) => {
            return Err("e' scritta per il vecchio formato (manifest 2), che il motore non accetta piu': cerca una versione \"MV3\"".into());
        }
        _ => return Err("manifest.json non e' quello di un'estensione".into()),
    }
    if !m["theme"].is_null() {
        return Err("e' un tema di Chrome: i colori di Chrust si cambiano in Aspetto".into());
    }
    let locale = m["default_locale"].as_str().unwrap_or("en");
    let texts: Vec<Value> = ["it", locale, "en"]
        .iter()
        .filter(|l| l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .filter_map(|l| read_json(&dir.join("_locales").join(l).join("messages.json")).ok())
        .collect();
    let text = |v: &Value| -> String {
        let raw = v.as_str().unwrap_or("");
        let Some(key) = raw
            .strip_prefix("__MSG_")
            .and_then(|k| k.strip_suffix("__"))
        else {
            return raw.to_string();
        };
        texts
            .iter()
            .filter_map(Value::as_object)
            .find_map(|t| {
                t.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .and_then(|(_, v)| v["message"].as_str())
            })
            .unwrap_or(raw)
            .to_string()
    };
    let name = shown(&text(&m["name"]), 80);
    let version = shown(m["version"].as_str().unwrap_or(""), 30);
    if name.is_empty() || version.is_empty() {
        return Err("manca il nome o la versione nel manifest".into());
    }
    let mut hosts = strings(&m["host_permissions"]);
    for c in m["content_scripts"].as_array().into_iter().flatten() {
        hosts.extend(strings(&c["matches"]));
    }
    // nel manifest 3 i siti stanno a parte, ma `activeTab` e simili restano tra i permessi
    let (sites, permissions): (Vec<_>, Vec<_>) = strings(&m["permissions"])
        .into_iter()
        .partition(|p| p.contains("://") || p == "<all_urls>");
    hosts.extend(sites);
    hosts.sort();
    hosts.dedup();
    let mut optional = strings(&m["optional_permissions"]);
    optional.extend(strings(&m["optional_host_permissions"]));
    Ok(Manifest {
        key_id: key_id(&m["key"])?,
        name,
        version,
        description: shown(&text(&m["description"]), 300),
        permissions,
        optional,
        hosts,
        popup: inner_page(&m["action"]["default_popup"]),
        options: inner_page(&m["options_ui"]["page"]).or_else(|| inner_page(&m["options_page"])),
    })
}

/// L'identificativo che il motore ricava dal campo `key` del manifest: due cartelle con la stessa
/// chiave sono, per lui, la stessa estensione, con gli stessi dati. Una chiave che non si capisce
/// non si accetta: non si saprebbe di chi prende il posto.
fn key_id(key: &Value) -> Result<Option<String>, String> {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    if key.is_null() {
        return Ok(None);
    }
    let bad = || "il campo \"key\" del manifest non e' valido".to_string();
    let text: String = key
        .as_str()
        .ok_or_else(bad)?
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let raw = base64::engine::general_purpose::STANDARD
        .decode(text)
        .ok()
        .filter(|r| !r.is_empty())
        .ok_or_else(bad)?;
    let id = Sha256::digest(&raw)
        .iter()
        .take(16)
        .flat_map(|b| [b >> 4, b & 15])
        .map(|n| char::from(b'a' + n))
        .collect();
    Ok(Some(id))
}

/// Un modello di indirizzi che vale per qualunque sito, o per tutti quelli di un dominio di
/// primo livello (`*://*.com/*`).
fn everywhere(pattern: &str) -> bool {
    const TWO_LEVELS: [&str; 10] = [
        "co.uk", "org.uk", "gov.uk", "com.au", "com.br", "co.jp", "co.in", "com.tr", "com.mx",
        "co.za",
    ];
    if pattern == "<all_urls>" {
        return true;
    }
    let Some((_, rest)) = pattern.split_once("://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("").to_ascii_lowercase();
    host == "*"
        || host
            .strip_prefix("*.")
            .is_some_and(|d| !d.contains('.') || TWO_LEVELS.contains(&d))
}

/// Cosa puo' fare, dal piu' delicato, in parole semplici.
pub fn explain(m: &Manifest) -> Vec<(Risk, String)> {
    let mut out: Vec<(Risk, String)> = Vec::new();
    if m.hosts.iter().any(|h| everywhere(h)) {
        out.push((
            Risk::High,
            "Leggere e modificare tutto cio' che vedi e scrivi su qualsiasi sito, password comprese"
                .into(),
        ));
    } else if !m.hosts.is_empty() {
        // tutti: in "e altri 4" potrebbe nascondersi la banca
        let list: Vec<String> = m.hosts.iter().map(|h| shown(h, 80)).collect();
        out.push((
            Risk::Medium,
            format!("Leggere e modificare le pagine di: {}", list.join(", ")),
        ));
    }
    let explained = |p: &str| -> (Risk, String) {
        let (r, t) = match p {
            "nativeMessaging" => (Risk::High, "Comunicare con programmi installati sul PC"),
            "debugger" => (
                Risk::High,
                "Controllare le schede come farebbe uno sviluppatore",
            ),
            "proxy" => (Risk::High, "Far passare la navigazione da un altro server"),
            "cookies" => (
                Risk::High,
                "Leggere i cookie, cioe' gli accessi ai siti permessi",
            ),
            "webRequest" | "webRequestBlocking" | "webRequestAuthProvider" => (
                Risk::Medium,
                "Osservare gli indirizzi richiesti dalle pagine",
            ),
            "privacy" | "contentSettings" => {
                (Risk::Medium, "Cambiare impostazioni di privacy del motore")
            }
            "management" => (Risk::Medium, "Vedere e gestire le altre estensioni"),
            "history" => (Risk::Medium, "Leggere la cronologia del motore"),
            "browsingData" => (Risk::Medium, "Cancellare dati di navigazione"),
            "bookmarks" => (
                Risk::Medium,
                "Leggere i segnalibri del motore (non quelli di Chrust)",
            ),
            "downloads" | "downloads.open" => (Risk::Medium, "Avviare e gestire download"),
            "tabs" | "webNavigation" | "topSites" | "sessions" => {
                (Risk::Medium, "Conoscere indirizzo e titolo delle schede")
            }
            "clipboardRead" => (Risk::Medium, "Leggere cio' che hai copiato"),
            "desktopCapture" | "tabCapture" | "pageCapture" => {
                (Risk::Medium, "Registrare il contenuto delle schede")
            }
            "geolocation" => (Risk::Medium, "Conoscere la tua posizione"),
            "identity" | "identity.email" => (Risk::Medium, "Usare un accesso con account"),
            "scripting" | "userScripts" => {
                (Risk::Low, "Eseguire script nelle pagine dei siti permessi")
            }
            "activeTab" => (Risk::Low, "Leggere la scheda attiva quando la usi"),
            "declarativeNetRequest"
            | "declarativeNetRequestWithHostAccess"
            | "declarativeNetRequestFeedback" => {
                (Risk::Low, "Bloccare o modificare richieste senza leggerle")
            }
            "storage" | "unlimitedStorage" => (Risk::Low, "Salvare dati propri sul PC"),
            "alarms" | "idle" | "offscreen" | "power" => (Risk::Low, "Lavorare in secondo piano"),
            "contextMenus" | "sidePanel" | "search" | "fontSettings" | "tts" => {
                (Risk::Low, "Aggiungere funzioni all'interfaccia")
            }
            "notifications" => (Risk::Low, "Mostrare notifiche"),
            "clipboardWrite" => (Risk::Low, "Copiare testo negli appunti"),
            _ => {
                return (
                    Risk::Medium,
                    format!("Permesso \u{ab}{}\u{bb}", shown(p, 40)),
                );
            }
        };
        (r, t.to_string())
    };
    out.extend(m.permissions.iter().map(|p| explained(p)));
    if !m.optional.is_empty() {
        let wide = m.optional.iter().any(|p| everywhere(p));
        // gli stessi giudizi dei permessi chiesti subito: "facoltativo" non vuol dire innocuo
        let mut serious: Vec<String> = m
            .optional
            .iter()
            .filter(|p| !p.contains("://") && *p != "<all_urls>")
            .map(|p| explained(p))
            .filter(|(r, _)| *r == Risk::High)
            .map(|(_, t)| t.to_lowercase())
            .collect();
        serious.sort();
        serious.dedup();
        if wide {
            serious.insert(0, "l'accesso a tutti i siti".into());
        }
        out.push(if serious.is_empty() {
            (
                Risk::Low,
                "In seguito potrebbe chiedere altri permessi".into(),
            )
        } else {
            (
                Risk::High,
                format!("In seguito potrebbe chiedere: {}", serious.join("; ")),
            )
        });
    }
    out.sort();
    out.dedup();
    out
}

/// Copia l'estensione in `to`, che non deve esistere. Niente collegamenti a file esterni; in caso
/// di errore non resta nulla.
pub fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let r = copy_into(from, to);
    if r.is_err() {
        let _ = std::fs::remove_dir_all(to);
    }
    r
}

fn copy_into(from: &Path, to: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("copia non riuscita: {e}");
    if to.exists() {
        return Err("la cartella di destinazione esiste gia'".into());
    }
    let (mut files, mut bytes) = (0usize, 0u64);
    let mut stack = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((src, dst)) = stack.pop() {
        std::fs::create_dir_all(&dst).map_err(fail)?;
        for e in std::fs::read_dir(&src).map_err(fail)? {
            let e = e.map_err(fail)?;
            let kind = e.file_type().map_err(fail)?;
            let name = e.file_name();
            let text = name.to_string_lossy();
            // cartelle di lavoro che non fanno parte dell'estensione
            if text == ".git" || text == "node_modules" {
                continue;
            }
            if kind.is_symlink() {
                return Err(format!("contiene un collegamento ({text}): non ammesso"));
            }
            if kind.is_dir() {
                stack.push((e.path(), dst.join(&name)));
                continue;
            }
            files += 1;
            bytes += e.metadata().map_err(fail)?.len();
            if files > MAX_FILES || bytes > MAX_BYTES {
                return Err("e' troppo grande per essere un'estensione".into());
            }
            std::fs::copy(e.path(), dst.join(&name)).map_err(fail)?;
        }
    }
    Ok(())
}

/// Cosa funziona dentro WebView2, misurato con l'estensione "Sonda" del selftest
/// (motore 159): (funzione, esito, nota).
pub const COMPATIBILITY: [(&str, bool, &str); 31] = [
    ("storage.local", true, ""),
    ("storage.session", true, ""),
    ("storage.sync", true, "Resta su questo PC"),
    ("i18n", true, ""),
    ("tabs.query", true, ""),
    ("tabs.query (scheda attiva)", true, ""),
    ("tabs.sendMessage", true, ""),
    ("windows.getAll", true, ""),
    ("scripting.executeScript", true, ""),
    ("scripting.insertCSS", true, ""),
    ("declarativeNetRequest", true, ""),
    ("webRequest (lettura)", true, ""),
    ("webNavigation", true, ""),
    ("cookies", true, ""),
    ("alarms", true, ""),
    (
        "contextMenus (registrazione)",
        true,
        "Accettata; non verificato se le voci compaiono",
    ),
    (
        "action.setBadgeText",
        true,
        "Accettato, ma il numero non si vede: Chrust non ha un pulsante per ogni estensione",
    ),
    (
        "commands (elenco)",
        true,
        "Le scorciatoie si leggono; non verificato se partono",
    ),
    (
        "notifications",
        true,
        "Accettate; non verificato se compaiono",
    ),
    (
        "history",
        true,
        "La cronologia del motore, non quella di Chrust",
    ),
    (
        "bookmarks",
        true,
        "I segnalibri del motore, non quelli di Chrust",
    ),
    ("downloads", true, ""),
    ("idle", true, ""),
    ("management.getSelf", true, ""),
    ("identity.getRedirectURL", true, ""),
    ("offscreen", true, ""),
    ("runtime.openOptionsPage", true, ""),
    (
        "tabs.create",
        false,
        "Le estensioni non possono aprire schede",
    ),
    (
        "windows.create",
        false,
        "Le estensioni non possono aprire finestre",
    ),
    (
        "action.openPopup",
        false,
        "La finestrella si apre dal popup Estensioni o da questa pagina, in una scheda",
    ),
    (
        "sidePanel.open",
        false,
        "Non c'e' un pannello laterale per le estensioni",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("chrust-ext-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn manifest(d: &Path, text: &str) {
        std::fs::write(d.join("manifest.json"), text).unwrap();
    }

    #[test]
    fn reads_names_pages_and_comments() {
        let d = dir("leggi");
        std::fs::create_dir_all(d.join("_locales/en")).unwrap();
        std::fs::write(
            d.join("_locales/en/messages.json"),
            r#"{"appname":{"message":"Prova\u202e gnp"}}"#,
        )
        .unwrap();
        manifest(
            &d,
            "\u{feff}{ // commento\n\"manifest_version\":3,\"name\":\"__MSG_appName__\",\"version\":\"1.2\",
            \"description\":\"vedi http://x.example // non un commento\",\"default_locale\":\"en\",
            \"permissions\":[\"storage\",\"cookies\",\"*://*.example.com/*\"],
            \"content_scripts\":[{\"matches\":[\"https://b.example/*\"],\"js\":[\"a.js\"]}],
            \"action\":{\"default_popup\":\"/pages/popup.html?x=1\"},\"options_page\":\"..\\\\fuori.html\"}",
        );
        let m = read(&d).unwrap();
        assert_eq!((m.name.as_str(), m.version.as_str()), ("Prova gnp", "1.2"));
        assert!(m.description.ends_with("// non un commento"));
        assert_eq!(m.popup.as_deref(), Some("pages/popup.html?x=1"));
        assert_eq!(m.options, None);
        assert_eq!(m.permissions, ["storage", "cookies"]);
        assert_eq!(m.hosts, ["*://*.example.com/*", "https://b.example/*"]);
        let e = explain(&m);
        assert_eq!(e[0].0, Risk::High);
        assert!(e.iter().any(|(_, t)| t.contains("b.example")));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn wide_access_is_always_first() {
        for p in ["<all_urls>", "*://*/*", "https://*/*"] {
            let m = Manifest {
                hosts: vec!["https://a.example/*".into(), p.into()],
                permissions: vec!["storage".into(), "inventato".into()],
                ..Manifest::default()
            };
            let e = explain(&m);
            assert!(e[0].1.contains("qualsiasi sito"), "{p}");
            assert!(
                e.iter()
                    .any(|(r, t)| *r == Risk::Medium && t.contains("inventato"))
            );
        }
        assert!(!everywhere("*://*.example.com/*"));
        for p in [
            "*://*.com/*",
            "https://*:8443/*",
            "*://*.it/",
            "*://*.co.uk/*",
        ] {
            assert!(everywhere(p), "{p}");
        }
        for optional in ["debugger", "*://*.com/*", "nativeMessaging"] {
            let m = Manifest {
                optional: vec![optional.into()],
                ..Manifest::default()
            };
            assert_eq!(explain(&m)[0].0, Risk::High, "{optional}");
        }
    }

    #[test]
    fn the_key_decides_who_the_extension_is() {
        // valore noto: SHA-256("chiave") = b0..., prime 16 coppie, da 0-f ad a-p
        let id = |k: &str| key_id(&Value::from(k));
        let a = id("Y2hpYXZl").unwrap().unwrap();
        assert!(a.len() == 32 && a.bytes().all(|b| (b'a'..=b'p').contains(&b)));
        assert_eq!(id(" Y2hp\nYXZl ").unwrap().unwrap(), a);
        assert_ne!(id("Y2hpYXZm").unwrap().unwrap(), a);
        assert_eq!(key_id(&Value::Null).unwrap(), None);
        for bad in ["", "non base64!", "-----BEGIN PUBLIC KEY-----"] {
            assert!(id(bad).is_err(), "{bad}");
        }
        assert!(key_id(&Value::from(3)).is_err());
    }

    #[test]
    fn refuses_what_is_not_a_modern_extension() {
        let d = dir("rifiuta");
        assert!(read(&d).is_err());
        for bad in [
            "{",
            "[]",
            r#"{"manifest_version":2,"name":"a","version":"1"}"#,
            r#"{"manifest_version":3,"version":"1"}"#,
            r#"{"manifest_version":3,"name":"a","version":"1","theme":{}}"#,
        ] {
            manifest(&d, bad);
            assert!(read(&d).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn copies_only_the_extension() {
        let d = dir("copia");
        let src = d.join("scaricata/interna");
        std::fs::create_dir_all(src.join("js")).unwrap();
        std::fs::create_dir_all(src.join(".git")).unwrap();
        std::fs::write(src.join(".git/config"), "x").unwrap();
        std::fs::write(src.join("js/a.js"), "1").unwrap();
        manifest(&src, r#"{"manifest_version":3,"name":"a","version":"1"}"#);
        assert_eq!(locate(&d.join("scaricata")), Some(src.clone()));
        let to = d.join("dest");
        copy(&src, &to).unwrap();
        assert!(to.join("js/a.js").is_file() && !to.join(".git").exists());
        // mai sopra una cartella esistente
        assert!(copy(&src, &to).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_bundled_probes_are_valid() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/estensioni");
        let probe = read(&base.join("sonda")).unwrap();
        assert_eq!(probe.popup.as_deref(), Some("popup.html"));
        assert_eq!(explain(&probe)[0].0, Risk::High);
        assert_eq!(read(&base.join("bottone")).unwrap().version, "2.1");
    }
}
