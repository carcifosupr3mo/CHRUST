//! Importers for Chrome / Edge: profiles, bookmarks (JSON), history (SQLite copy), passwords (CSV).
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use storage::{ImportedBookmark, ImportedVisit};

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("file not readable: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("history database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("invalid CSV: {0}")]
    Csv(String),
}

pub type Result<T> = std::result::Result<T, ImportError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Edge,
}

impl Browser {
    pub fn label(self) -> &'static str {
        match self {
            Browser::Chrome => "Google Chrome",
            Browser::Edge => "Microsoft Edge",
        }
    }

    /// `User Data` folder under `%LOCALAPPDATA%`.
    pub fn user_data_dir(self, local_app_data: &Path) -> PathBuf {
        match self {
            Browser::Chrome => local_app_data
                .join("Google")
                .join("Chrome")
                .join("User Data"),
            Browser::Edge => local_app_data
                .join("Microsoft")
                .join("Edge")
                .join("User Data"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub browser: Browser,
    /// Directory name, e.g. `Default` or `Profile 1`.
    pub dir: String,
    pub name: String,
    pub path: PathBuf,
}

/// Lists the profiles found in `user_data` (from `Local State`), `Default` first.
pub fn detect_profiles(browser: Browser, user_data: &Path) -> Vec<Profile> {
    let mut out = Vec::new();
    if let Ok(text) = std::fs::read_to_string(user_data.join("Local State"))
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(map) = v["profile"]["info_cache"].as_object()
    {
        for (dir, info) in map {
            let path = user_data.join(dir);
            if path.is_dir() {
                out.push(Profile {
                    browser,
                    dir: dir.clone(),
                    name: info["name"].as_str().unwrap_or(dir).to_string(),
                    path,
                });
            }
        }
    }
    out.sort_by(|a, b| (a.dir != "Default", &a.dir).cmp(&(b.dir != "Default", &b.dir)));
    out
}

/// Parses the `Local State` text only (used by tests and when the profile folders are absent).
pub fn profile_names(local_state: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(local_state) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = v["profile"]["info_cache"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(d, i)| (d.clone(), i["name"].as_str().unwrap_or(d).to_string()))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| (a.0 != "Default", &a.0).cmp(&(b.0 != "Default", &b.0)));
    out
}

// ---- bookmarks ----------------------------------------------------------------------

fn walk(node: &serde_json::Value, path: &mut Vec<String>, out: &mut Vec<ImportedBookmark>) {
    match node["type"].as_str() {
        Some("url") => {
            let url = node["url"].as_str().unwrap_or("");
            if url.starts_with("http://") || url.starts_with("https://") {
                out.push(ImportedBookmark {
                    folder: path.clone(),
                    title: node["name"].as_str().unwrap_or(url).to_string(),
                    url: url.to_string(),
                });
            }
        }
        Some("folder") => {
            path.push(node["name"].as_str().unwrap_or("Cartella").to_string());
            if let Some(kids) = node["children"].as_array() {
                for k in kids {
                    walk(k, path, out);
                }
            }
            path.pop();
        }
        _ => {}
    }
}

/// Parses a Chrome/Edge `Bookmarks` JSON file (javascript:/chrome: links are skipped).
pub fn parse_bookmarks(json: &str) -> Result<Vec<ImportedBookmark>> {
    let v: serde_json::Value = serde_json::from_str(json)?;
    let mut out = Vec::new();
    if let Some(roots) = v["roots"].as_object() {
        for key in ["bookmark_bar", "other", "synced"] {
            if let Some(root) = roots.get(key) {
                walk(root, &mut Vec::new(), &mut out);
            }
        }
    }
    Ok(out)
}

// ---- history ------------------------------------------------------------------------

/// Chrome stores microseconds since 1601-01-01.
fn webkit_to_unix_ms(t: i64) -> i64 {
    t / 1000 - 11_644_473_600_000
}

/// Reads `urls` from a history database. The file is copied to the temp dir first so it
/// works while the browser is running (and is never modified).
pub fn read_history(history_db: &Path, tmp_dir: &Path, limit: usize) -> Result<Vec<ImportedVisit>> {
    std::fs::create_dir_all(tmp_dir)?;
    let copy = tmp_dir.join(format!("chrust-import-history-{}.db", std::process::id()));
    std::fs::copy(history_db, &copy)?;
    let result = (|| -> Result<Vec<ImportedVisit>> {
        let conn = rusqlite::Connection::open_with_flags(
            &copy,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut st = conn.prepare(
            "SELECT url, title, visit_count, last_visit_time FROM urls
             WHERE hidden = 0 AND (url LIKE 'http://%' OR url LIKE 'https://%')
             ORDER BY last_visit_time DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], |r| {
            Ok(ImportedVisit {
                url: r.get(0)?,
                title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                visits: r.get(2)?,
                last_visit_ms: webkit_to_unix_ms(r.get(3)?),
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    })();
    let _ = std::fs::remove_file(&copy);
    let _ = std::fs::remove_file(copy.with_extension("db-wal"));
    result
}

// ---- passwords (CSV exported from Chrome/Edge) ------------------------------------------

#[derive(Clone, PartialEq)]
pub struct ImportedCredential {
    pub name: String,
    pub url: String,
    pub username: String,
    pub password: String,
    pub note: String,
}

impl std::fmt::Debug for ImportedCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportedCredential")
            .field("url", &self.url)
            .field("username", &self.username)
            .field("password", &"***")
            .finish()
    }
}

/// RFC 4180 parser (quotes, doubled quotes, commas and newlines inside quoted fields).
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' => quoted = true,
                ',' => row.push(std::mem::take(&mut field)),
                '\r' => {}
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|r| !(r.len() == 1 && r[0].is_empty()));
    rows
}

/// Contenuto di un file di password, qualunque programma l'abbia scritto.
#[derive(Debug, Default)]
pub struct PasswordFile {
    pub items: Vec<ImportedCredential>,
    /// Righe senza sito o senza password: restano fuori.
    pub skipped: usize,
    /// Colonne con dati che non entrano (per esempio i codici a due fattori).
    pub lost: Vec<String>,
}

const NAME: &[&str] = &["name", "title", "titolo", "nome", "account"];
const URL: &[&str] = &[
    "url",
    "login_uri",
    "website",
    "web site",
    "login url",
    "uri",
    "sito",
    "sito web",
    "indirizzo",
];
const USER: &[&str] = &[
    "username",
    "login_username",
    "user name",
    "login name",
    "login",
    "user",
    "utente",
    "nome utente",
    "email",
];
const PASSWORD: &[&str] = &["password", "login_password"];
const NOTE: &[&str] = &["note", "notes", "extra", "comments", "commenti"];
/// Colonne di servizio di Firefox e Bitwarden: non c'e' niente da perdere.
const FIREFOX: &[&str] = &[
    "httprealm",
    "formactionorigin",
    "guid",
    "timecreated",
    "timelastused",
    "timepasswordchanged",
];
const BITWARDEN: &[&str] = &["favorite", "type", "reprompt"];
/// Un export vero sta ben sotto: oltre, il file non e' quello giusto.
pub const MAX_PASSWORD_FILE: u64 = 10 * 1024 * 1024;

/// CSV di Chrome, Edge, Google, Firefox, Bitwarden e di chi usa nomi di colonne simili.
pub fn parse_password_csv(text: &str) -> Result<PasswordFile> {
    let bad = |s: &str| Err(ImportError::Csv(s.into()));
    if !text.matches('"').count().is_multiple_of(2) {
        return bad("virgolette non chiuse: il file e' incompleto o rovinato");
    }
    let rows = parse_csv(text);
    let Some(header) = rows.first() else {
        return bad("file vuoto");
    };
    let header: Vec<String> = header.iter().map(|h| h.trim().to_lowercase()).collect();
    let col = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| header.iter().position(|h| h == n))
    };
    let (Some(url), Some(user), Some(password)) = (col(URL), col(USER), col(PASSWORD)) else {
        return bad("mancano le colonne con sito, utente e password");
    };
    let (name, note) = (col(NAME), col(NOTE));
    let has = |n: &str| header.iter().any(|h| h == n);
    let bitwarden = has("login_uri") && has("login_password");
    let service = if bitwarden {
        BITWARDEN
    } else if has("guid") && has("timepasswordchanged") {
        FIREFOX
    } else {
        &[]
    };
    let used = [Some(url), Some(user), Some(password), name, note];
    let mut out = PasswordFile::default();
    for (i, h) in header.iter().enumerate() {
        let data = || {
            let cell = |r: &Vec<String>| r.get(i).is_some_and(|v| !v.trim().is_empty());
            rows[1..].iter().any(cell)
        };
        if !used.contains(&Some(i)) && !service.contains(&h.as_str()) && data() {
            let clean = h.chars().filter(|c| !c.is_control()).take(40).collect();
            out.lost.push(clean);
        }
    }
    for r in &rows[1..] {
        let get = |i: Option<usize>| i.and_then(|i| r.get(i)).cloned().unwrap_or_default();
        let mut c = ImportedCredential {
            name: get(name),
            url: get(Some(url)).trim().to_string(),
            username: get(Some(user)),
            password: get(Some(password)),
            note: get(note),
        };
        if bitwarden && let Some((first, rest)) = split_urls(&c.url) {
            c.note = format!("{}\nAltri indirizzi: {rest}", c.note)
                .trim()
                .to_string();
            c.url = first;
        }
        // "esempio.it" senza schema: oggi vuol dire https
        if !c.url.contains("://") && c.url.contains('.') && !c.url.contains([' ', '@']) {
            c.url = format!("https://{}", c.url);
        }
        // un a capo qui vuol dire virgolette sbilanciate: il campo ha inghiottito la riga dopo
        let broken = [&c.name, &c.url, &c.username, &c.password]
            .iter()
            .any(|f| f.contains(['\n', '\r']));
        if r.len() != header.len() || broken || c.url.is_empty() || c.password.is_empty() {
            out.skipped += 1;
        } else {
            out.items.push(c);
        }
    }
    Ok(out)
}

/// Bitwarden scrive piu' indirizzi nella stessa cella, separati da virgole.
fn split_urls(text: &str) -> Option<(String, String)> {
    let at = text.match_indices(',').map(|(i, _)| i);
    let cut = at.into_iter().find(|i| {
        let next = text[i + 1..].trim_start();
        next.split(',').next().is_some_and(|n| n.contains("://"))
    })?;
    let (first, rest) = (text[..cut].trim(), text[cut + 1..].trim());
    Some((first.to_string(), rest.to_string()))
}

/// Overwrites the file with zeros, then deletes it (best effort; SSDs may keep copies).
pub fn secure_delete(path: &Path) -> std::io::Result<()> {
    let len = std::fs::metadata(path)?.len() as usize;
    std::fs::write(path, vec![0u8; len])?;
    std::fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/chrome")
            .join(name);
        std::fs::read_to_string(p).unwrap()
    }

    /// Le esportazioni degli altri programmi, con dati finti.
    #[test]
    fn passwords_from_every_source() {
        let edge = "name,url,username,password,note\r\na.test,https://a.test/,anna,finta-1,\r\n";
        let google =
            "\u{feff}name,url,username,password,note\na.test,https://a.test/,anna,finta-1,\n";
        let firefox = "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"\n\"https://a.test\",\"anna\",\"finta-1\",,\"https://a.test\",\"{finto}\",\"1\",\"2\",\"3\"\n";
        let bitwarden = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,1,login,a.test,,,0,https://a.test,anna,finta-1,\n";
        let other = "Title,Website,Login,Password,Notes\na.test,https://a.test,anna,finta-1,\n";
        for csv in [edge, google, firefox, bitwarden, other] {
            let f = parse_password_csv(csv).unwrap();
            assert_eq!((f.items.len(), f.skipped), (1, 0), "{csv}");
            assert!(f.lost.is_empty(), "{csv}");
            let c = &f.items[0];
            assert_eq!((&*c.username, &*c.password), ("anna", "finta-1"));
            assert_eq!(c.url.trim_end_matches('/'), "https://a.test");
        }
    }

    #[test]
    fn what_stays_out_is_said() {
        let csv = "folder,type,name,notes,login_uri,login_username,login_password,login_totp\nCasa,login,Uno,nota,\"https://a.test/x,y,https://b.test\",anna,finta-1,seme\n,note,Appunto,testo,,,,\n";
        let f = parse_password_csv(csv).unwrap();
        assert_eq!((f.items.len(), f.skipped), (1, 1));
        assert_eq!(f.lost, ["folder", "login_totp"]);
        assert_eq!(f.items[0].url, "https://a.test/x,y");
        assert_eq!(f.items[0].note, "nota\nAltri indirizzi: https://b.test");
        // il nome di Chrome vale piu' degli altri
        let f = parse_password_csv("email,username,url,password\nm@x.test,anna,https://a.test,p\n");
        assert_eq!(f.unwrap().items[0].username, "anna");
    }

    #[test]
    fn broken_files_are_refused() {
        for bad in [
            "",
            "a,b\n1,2\n",
            "url,username,password\nhttps://a.test,u,\"finta\n",
        ] {
            assert!(parse_password_csv(bad).is_err(), "{bad}");
        }
        let short = "url,username,password\nhttps://a.test,u\n\"https://a.test\nx\",u,p\n";
        let f = parse_password_csv(short).unwrap();
        assert_eq!((f.items.len(), f.skipped), (0, 2));
    }

    #[test]
    fn profiles_from_local_state() {
        let p = profile_names(&fixture("Local_State.json"));
        assert_eq!(p[0], ("Default".to_string(), "Persona 1".to_string()));
        assert_eq!(p[1].1, "Lavoro");
        assert!(profile_names("not json").is_empty());
    }

    #[test]
    fn bookmarks_keep_folders_and_skip_non_http() {
        let b = parse_bookmarks(&fixture("Bookmarks.json")).unwrap();
        assert_eq!(b.len(), 4);
        let crates = b.iter().find(|x| x.title == "Crates").unwrap();
        assert_eq!(
            crates.folder,
            vec![
                "Barra dei preferiti".to_string(),
                "Sviluppo".into(),
                "Strumenti".into()
            ]
        );
        assert!(b.iter().all(|x| !x.url.starts_with("javascript:")));
        assert!(parse_bookmarks("{").is_err());
    }

    #[test]
    fn history_from_sqlite_copy() {
        let dir = std::env::temp_dir().join(format!("chrust-imp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("History");
        {
            let c = rusqlite::Connection::open(&src).unwrap();
            c.execute_batch(
                "CREATE TABLE urls(id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, typed_count INTEGER, last_visit_time INTEGER, hidden INTEGER DEFAULT 0);
                 INSERT INTO urls(url,title,visit_count,typed_count,last_visit_time,hidden) VALUES
                   ('https://www.rust-lang.org/','Rust',5,1,13300000000000000,0),
                   ('chrome://settings','Impostazioni',1,0,13300000000000000,0),
                   ('https://hidden.test/','Nascosto',1,0,13300000000000000,1);",
            )
            .unwrap();
        }
        let v = read_history(&src, &dir.join("tmp"), 100).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].visits, 5);
        // 13300000000000000 us since 1601 = 2022-02-... in unix ms
        assert_eq!(v[0].last_visit_ms, 13_300_000_000_000 - 11_644_473_600_000);
        assert!(src.exists(), "original untouched");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn csv_quotes_and_credentials() {
        let c = parse_password_csv(&fixture("passwords.csv")).unwrap().items;
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].password, "p@ss,word \"1\"");
        assert_eq!(c[0].note, "Nota di prova");
        assert_eq!(c[2].url, "http://localhost:3000/");
        assert!(format!("{:?}", c[0]).contains("***"));
        assert!(!format!("{:?}", c[0]).contains("p@ss"));
        assert!(parse_password_csv("a,b\n1,2").is_err());
        assert!(parse_password_csv("").is_err());
    }

    #[test]
    fn csv_multiline_field() {
        let rows = parse_csv("a,\"x\ny\",c\r\n1,2,3\r\n");
        assert_eq!(rows[0][1], "x\ny");
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn secure_delete_removes_file() {
        let p = std::env::temp_dir().join(format!("chrust-sd-{}.csv", std::process::id()));
        std::fs::write(&p, "secret").unwrap();
        secure_delete(&p).unwrap();
        assert!(!p.exists());
    }
}
