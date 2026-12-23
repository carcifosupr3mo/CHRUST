//! URL bar input resolution and fuzzy matching.

/// Motori di ricerca: (id, nome, modello URL con `%s`).
pub const ENGINES: [(&str, &str, &str); 5] = [
    ("google", "Google", "https://www.google.com/search?q=%s"),
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("bing", "Bing", "https://www.bing.com/search?q=%s"),
    (
        "brave",
        "Brave Search",
        "https://search.brave.com/search?q=%s",
    ),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q=%s"),
];

/// Scorciatoie rapide: (chiave, descrizione, home, modello di ricerca con `%s`). Sempre parole
/// intere: una sigla come "yt" rubava ricerche normali ("yt dlp").
pub const SHORTCUTS: [(&str, &str, &str, &str); 7] = [
    (
        "youtube",
        "YouTube",
        "https://www.youtube.com",
        "https://www.youtube.com/results?search_query=%s",
    ),
    (
        "gmail",
        "Gmail",
        "https://mail.google.com",
        "https://mail.google.com/mail/u/0/#search/%s",
    ),
    (
        "drive",
        "Drive",
        "https://drive.google.com",
        "https://drive.google.com/drive/search?q=%s",
    ),
    (
        "calendar",
        "Calendar",
        "https://calendar.google.com",
        "https://calendar.google.com/calendar/u/0/r/search?q=%s",
    ),
    (
        "maps",
        "Maps",
        "https://maps.google.com",
        "https://www.google.com/maps/search/%s",
    ),
    (
        "github",
        "GitHub",
        "https://github.com",
        "https://github.com/search?q=%s",
    ),
    (
        "g",
        "Google",
        "https://www.google.com",
        "https://www.google.com/search?q=%s",
    ),
];

pub fn engine_name(id: &str) -> &'static str {
    ENGINES
        .iter()
        .find(|e| e.0 == id)
        .map_or("il motore personalizzato", |e| e.1)
}

fn engine_template(id: &str, custom: &str) -> String {
    if id == "custom" && custom.contains("%s") {
        return custom.to_string();
    }
    ENGINES
        .iter()
        .find(|e| e.0 == id)
        .map_or(ENGINES[0].2, |e| e.2)
        .to_string()
}

/// Nome breve di un sito (host senza `www.`), per le tessere della Home.
pub fn host_label(url: &str) -> String {
    crate::safe_text::url_authority(url)
        .trim_start_matches("www.")
        .to_string()
}

/// True se l'input e' un indirizzo (non una ricerca).
pub fn is_address(input: &str) -> bool {
    let s = input.trim();
    !s.is_empty() && (s.contains("://") || looks_like_host(s) || is_local_host(s))
}

/// Converts what the user typed into a URL to load (motore Google).
pub fn resolve(input: &str) -> String {
    resolve_with(input, "google", "")
}

/// URL di ricerca sul motore scelto: il testo e' sempre una query (mai un URL).
pub fn search_url(query: &str, engine: &str, custom: &str) -> String {
    engine_template(engine, custom).replace("%s", &encode(query.trim()))
}

/// Scorciatoie personali (parola, link), impostate dall'app dalle impostazioni.
static USER_SHORTCUTS: std::sync::RwLock<Vec<(String, String)>> =
    std::sync::RwLock::new(Vec::new());

/// Riga "parola link" valida -> (parola minuscola, link). Solo link http(s) e parole senza spazi.
pub fn parse_user_shortcut(line: &str) -> Option<(String, String)> {
    let (key, url) = line.trim().split_once(char::is_whitespace)?;
    let key = key.trim().to_lowercase();
    let mut url = url.trim().to_string();
    if !url.contains("://") && url.contains('.') && !url.contains(' ') {
        url = format!("https://{url}");
    }
    let ok_key = !key.is_empty()
        && key.chars().count() <= 24
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
    let lower = url.to_ascii_lowercase();
    let ok_url = (lower.starts_with("https://") || lower.starts_with("http://"))
        && url.len() <= 2048
        && !url.chars().any(char::is_whitespace);
    (ok_key && ok_url).then_some((key, url))
}

pub fn set_user_shortcuts(lines: &[String]) {
    let list = lines
        .iter()
        .filter_map(|l| parse_user_shortcut(l))
        .collect();
    if let Ok(mut g) = USER_SHORTCUTS.write() {
        *g = list;
    }
}

pub fn user_shortcuts() -> Vec<(String, String)> {
    USER_SHORTCUTS.read().map(|g| g.clone()).unwrap_or_default()
}

/// Come `resolve`, con il motore di ricerca scelto dall'utente.
pub fn resolve_with(input: &str, engine: &str, custom: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return crate::model::NEWTAB_URL.to_string();
    }
    // scorciatoie personali: "email" apre il link; con `%s` nel link, "email fattura" ci cerca
    {
        let (key, rest) = match s.split_once(' ') {
            Some((k, r)) => (k, r.trim()),
            None => (s, ""),
        };
        let key = key.to_lowercase();
        if let Some((_, url)) = user_shortcuts().into_iter().find(|(k, _)| *k == key) {
            if url.contains("%s") {
                return if rest.is_empty() {
                    url.split("%s").next().map_or(url.clone(), |base| {
                        // solo la parte prima della ricerca: di solito la home del sito
                        base.split(['?', '#']).next().unwrap_or(base).to_string()
                    })
                } else {
                    url.replace("%s", &encode(rest))
                };
            }
            if rest.is_empty() {
                return url;
            }
        }
    }
    // Scorciatoie: "youtube gatti", "drive report", "github rust" oppure la sola chiave ("gmail").
    let (key, rest) = match s.split_once(' ') {
        Some((k, r)) => (k, r.trim()),
        None => (s, ""),
    };
    if let Some(sc) = SHORTCUTS
        .iter()
        .find(|e| e.0 == key.to_ascii_lowercase() && e.0 != "g")
    {
        return if rest.is_empty() {
            sc.2.to_string()
        } else {
            sc.3.replace("%s", &encode(rest))
        };
    }
    // solo schemi che si aprono in una scheda: `javascript:`, `data:` e gli altri (scritti,
    // incollati o salvati in un segnalibro arrivato da fuori) diventano una ricerca
    if let Some((scheme, _)) = s.split_once("://") {
        let known = [
            "https",
            "http",
            "chrust",
            "file",
            "chrome-extension",
            "view-source:https",
            "view-source:http",
        ];
        if known.iter().any(|k| scheme.eq_ignore_ascii_case(k)) {
            return s.to_string();
        }
    }
    if s.eq_ignore_ascii_case("localhost") || s.to_ascii_lowercase().starts_with("localhost:") {
        return format!("http://{s}");
    }
    if looks_like_host(s) {
        let scheme = if is_local_host(s) { "http" } else { "https" };
        return format!("{scheme}://{s}");
    }
    engine_template(engine, custom).replace("%s", &encode(s))
}

fn is_local_host(s: &str) -> bool {
    let host = s.split(['/', '?', '#']).next().unwrap_or(s);
    let host = host.split(':').next().unwrap_or(host);
    host == "localhost" || host == "127.0.0.1" || host == "[::1]"
}

fn looks_like_host(s: &str) -> bool {
    if s.contains(' ') {
        return false;
    }
    let host = s.split(['/', '?', '#']).next().unwrap_or(s);
    let host = host.rsplit('@').next().unwrap_or(host);
    let name = host.split(':').next().unwrap_or(host);
    if name == "localhost" {
        return true;
    }
    if name.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    name.contains('.')
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-')
}

/// Percent-encodes a query component.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Fuzzy subsequence score: `None` if `needle` is not a subsequence of `hay`.
/// Higher is better (consecutive runs and word starts are rewarded).
pub fn fuzzy_score(needle: &str, hay: &str) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    let hay: Vec<char> = hay.chars().flat_map(|c| c.to_lowercase()).collect();
    let mut score = 0i32;
    let mut hi = 0usize;
    let mut prev_match: Option<usize> = None;
    for n in needle.chars().flat_map(|c| c.to_lowercase()) {
        let mut found = None;
        while hi < hay.len() {
            if hay[hi] == n {
                found = Some(hi);
                hi += 1;
                break;
            }
            hi += 1;
        }
        let pos = found?;
        score += 10;
        if prev_match.is_some_and(|p| p + 1 == pos) {
            score += 15;
        }
        if pos == 0 || matches!(hay[pos - 1], ' ' | '/' | '.' | '-' | '_' | ':') {
            score += 8;
        }
        score -= (pos as i32) / 8;
        prev_match = Some(pos);
    }
    Some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_and_shortcuts() {
        assert!(
            resolve_with("rust lang", "duckduckgo", "")
                .starts_with("https://duckduckgo.com/?q=rust")
        );
        assert!(resolve_with("rust", "bing", "").contains("bing.com"));
        assert_eq!(
            resolve_with("x y", "custom", "https://s.example/?q=%s"),
            "https://s.example/?q=x%20y".replace("%20", "+")
        );
        assert!(resolve_with("youtube cats", "google", "").contains("youtube.com/results"));
        // le sigle sono ricerche normali
        assert!(resolve_with("yt dlp", "google", "").contains("google.com/search?q=yt+dlp"));
        assert!(resolve_with("gh cli", "google", "").contains("google.com/search?q=gh+cli"));
        assert_eq!(
            resolve_with("gmail", "google", ""),
            "https://mail.google.com"
        );
        assert_eq!(resolve_with("", "google", ""), crate::model::NEWTAB_URL);
        // schemi che eseguono codice o aprono altri programmi: mai aperti, si cercano
        for bad in [
            "javascript:fetch('https://x.example/'+document.cookie)",
            "JavaScript://%0Aalert(1)",
            "data:text/html,<a href=https://x.example/>",
            "edge://settings",
            "ms-settings://x",
            "vbscript:x://",
        ] {
            let got = resolve_with(bad, "google", "");
            assert!(got.starts_with("https://www.google.com/search?q="), "{got}");
        }
        for good in [
            "HTTPS://a.example/x",
            "file:///C:/a.html",
            "chrust://history",
            "view-source:https://a.example/?t=1",
        ] {
            assert_eq!(resolve_with(good, "google", ""), good);
        }
    }

    #[test]
    fn urls_and_searches() {
        assert_eq!(resolve("https://a.b/c"), "https://a.b/c");
        assert_eq!(resolve("example.com/x"), "https://example.com/x");
        assert_eq!(resolve("localhost:8080/a"), "http://localhost:8080/a");
        assert_eq!(resolve("127.0.0.1:9/x"), "http://127.0.0.1:9/x");
        assert_eq!(
            resolve("rust lang"),
            "https://www.google.com/search?q=rust+lang"
        );
        assert_eq!(resolve("café"), "https://www.google.com/search?q=caf%C3%A9");
        assert_eq!(resolve(""), crate::model::NEWTAB_URL);
    }

    #[test]
    fn search_shortcuts() {
        assert_eq!(
            resolve("youtube cats & dogs"),
            "https://www.youtube.com/results?search_query=cats+%26+dogs"
        );
        assert!(resolve("drive report").starts_with("https://drive.google.com/"));
        assert!(resolve("maps rome").contains("google.com/maps"));
        assert!(resolve("gmail invoice").contains("mail.google.com"));
    }

    #[test]
    fn fuzzy() {
        assert!(fuzzy_score("gml", "Gmail inbox").is_some());
        assert!(fuzzy_score("xyz", "Gmail inbox").is_none());
        let a = fuzzy_score("mail", "Gmail inbox").unwrap();
        let b = fuzzy_score("mail", "my archive index lines").unwrap();
        assert!(a > b);
        assert_eq!(fuzzy_score("", "anything"), Some(0));
    }

    #[test]
    fn user_shortcuts_open_their_link() {
        assert_eq!(
            super::parse_user_shortcut("Email  mail.google.com"),
            Some(("email".into(), "https://mail.google.com".into()))
        );
        assert_eq!(super::parse_user_shortcut("x javascript:alert(1)"), None);
        assert_eq!(super::parse_user_shortcut("due parole https://a.it"), None);
        assert_eq!(super::parse_user_shortcut("solo"), None);
        super::set_user_shortcuts(&[
            "email https://mail.google.com".into(),
            "wiki https://it.wikipedia.org/w/index.php?search=%s".into(),
        ]);
        assert_eq!(resolve("email"), "https://mail.google.com");
        assert_eq!(resolve("EMAIL"), "https://mail.google.com");
        assert_eq!(
            resolve("wiki gatti neri"),
            "https://it.wikipedia.org/w/index.php?search=gatti+neri"
        );
        assert_eq!(resolve("wiki"), "https://it.wikipedia.org/w/index.php");
        // "email fattura" senza %s nel link: ricerca normale
        assert!(resolve("email fattura").contains("google.com/search"));
        super::set_user_shortcuts(&[]);
    }
}
