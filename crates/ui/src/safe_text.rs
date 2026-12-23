//! Testo scelto da una pagina (nomi di file, host, nomi utente, indirizzi) mostrato dentro
//! l'interfaccia di Chrust: non deve poter nascondere cio' che conta ne' spingere via i pulsanti.

/// Caratteri invisibili o che cambiano il verso del testo: con questi un nome di file mostra
/// un'estensione finta e un indirizzo un dominio che non e' il suo.
pub fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{17B4}'
                | '\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202F}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// Una riga sola, senza caratteri ingannevoli; gli spazi ripetuti diventano uno.
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len().min(4096));
    let mut space = false;
    for c in s.chars() {
        let blank = c.is_whitespace();
        if is_deceptive(c) && !blank {
            continue;
        }
        if blank {
            space = !out.is_empty();
        } else {
            if std::mem::take(&mut space) {
                out.push(' ');
            }
            out.push(c);
        }
    }
    out
}

/// Al massimo `max` caratteri tenendo l'inizio e la fine: di un nome di file resta visibile
/// l'estensione vera.
pub fn elide_middle(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max || max < 5 {
        return s.to_string();
    }
    let tail = (max - 1) / 2;
    let head = max - 1 - tail;
    let start: String = s.chars().take(head).collect();
    let end: String = s.chars().skip(n - tail).collect();
    format!("{start}…{end}")
}

/// Al massimo `max` caratteri tenendo la fine: di un host resta visibile il dominio vero.
pub fn elide_start(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max || max < 2 {
        return s.to_string();
    }
    let end: String = s.chars().skip(n - (max - 1)).collect();
    format!("…{end}")
}

/// Al massimo `max` caratteri tenendo l'inizio.
pub fn elide_end(s: &str, max: usize) -> String {
    if s.chars().count() <= max || max < 2 {
        return s.to_string();
    }
    let start: String = s.chars().take(max - 1).collect();
    format!("{start}…")
}

/// `host` o `host:porta` di un indirizzo, senza le credenziali: in
/// `https://banca.it@truffa.example/` il sito e' `truffa.example`.
pub fn url_authority(url: &str) -> &str {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let auth = rest.split(['/', '?', '#', '\\']).next().unwrap_or(rest);
    auth.rsplit('@').next().unwrap_or(auth)
}

/// Il solo host di un indirizzo (un indirizzo IPv6 resta tra parentesi quadre).
pub fn url_host(url: &str) -> &str {
    let auth = url_authority(url);
    match auth.find(']') {
        Some(end) if auth.starts_with('[') => &auth[..=end],
        _ => auth.split(':').next().unwrap_or(auth),
    }
}

/// Connessione che nessuno sulla rete puo' leggere: `https`, oppure questo stesso PC.
/// `http://localhost.truffa.example/` non e' questo PC.
pub fn is_secure_url(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let auth = rest.split(['/', '?', '#', '\\']).next().unwrap_or(rest);
    let host = url_host(url);
    let port = auth.strip_prefix(host).unwrap_or("x");
    let port_ok = port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()));
    !auth.contains('@') && port_ok && matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// Indirizzo web che si puo' aprire da dati salvati o arrivati da fuori.
pub fn is_web_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// "Apri immagine in una nuova scheda": l'indirizzo lo sceglie la pagina, quindi solo immagini
/// da un sito o scritte dentro la pagina (non `data:text/html`, `file:` o pagine interne).
pub fn is_openable_image(src: &str) -> bool {
    let head: String = src
        .chars()
        .take(16)
        .collect::<String>()
        .to_ascii_lowercase();
    head.starts_with("https://")
        || head.starts_with("http://")
        || (head.starts_with("data:image/") && !head.starts_with("data:image/svg"))
}

/// Un indirizzo come lo si mostra: senza credenziali e mai lunghissimo.
pub fn display_url(url: &str) -> String {
    let shown = match url.split_once("://") {
        Some((scheme, rest)) => {
            let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
            match rest[..end].rfind('@') {
                Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
                None => url.to_string(),
            }
        }
        None => url.to_string(),
    };
    if shown.len() <= 2048 {
        return shown;
    }
    elide_end(&shown, 2048)
}

/// Come `display_url`, ma di un host lunghissimo resta in vista la fine, cioe' il dominio vero:
/// l'inizio lo sceglie chi ha registrato il dominio, e puo' imitare un altro sito.
pub fn short_url(url: &str) -> String {
    const HOST_MAX: usize = 48;
    let full = display_url(url);
    let Some((scheme, rest)) = full.split_once("://") else {
        return full;
    };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    if rest[..end].chars().count() <= HOST_MAX {
        return full;
    }
    format!(
        "{scheme}://{}{}",
        elide_start(&rest[..end], HOST_MAX),
        &rest[end..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_hide_their_end() {
        // "fattura" + inversione del verso + "fdp.exe": a schermo sembrerebbe "fatturaexe.pdf"
        assert_eq!(clean("fattura\u{202E}fdp.exe"), "fatturafdp.exe");
        assert_eq!(clean(" a\n\tb \u{200B}c\u{E0041} "), "a b c");
        assert_eq!(clean("mario\u{00AD}@x.it"), "mario@x.it");
        let long = format!("relazione{}.pdf.exe", " ".repeat(200));
        let shown = elide_middle(&clean(&long), 24);
        assert!(
            shown.ends_with(".pdf.exe") && shown.chars().count() <= 24,
            "{shown}"
        );
        assert_eq!(elide_middle("corto.txt", 24), "corto.txt");
        let host = format!("accedi.banca.it.{}.truffa.example", "a".repeat(80));
        let shown = elide_start(&host, 30);
        assert!(shown.starts_with('…') && shown.ends_with(".truffa.example"));
        assert_eq!(shown.chars().count(), 30);
        assert_eq!(elide_end("abcdefgh", 4), "abc…");
    }
}

#[cfg(test)]
mod url_tests {
    use super::*;

    #[test]
    fn the_site_is_never_the_credentials() {
        assert_eq!(
            url_host("https://banca.it@truffa.example/a"),
            "truffa.example"
        );
        assert_eq!(url_authority("https://a.com:pw@b.com:8443/x"), "b.com:8443");
        assert_eq!(url_host("https://a.com:pw@b.com:8443/x"), "b.com");
        assert_eq!(url_host("http://[::1]:80/"), "[::1]");
        assert_eq!(url_host("esempio.it/pagina"), "esempio.it");
        assert_eq!(
            display_url("https://banca.it:x@truffa.example/a@b"),
            "https://truffa.example/a@b"
        );
        assert_eq!(display_url("https://a.test/p?q=1"), "https://a.test/p?q=1");
        assert_eq!(display_url("chrust://settings"), "chrust://settings");
        let huge = format!("https://a.test/#{}", "x".repeat(100_000));
        assert_eq!(display_url(&huge).chars().count(), 2048);
    }

    #[test]
    fn only_this_pc_is_secure_without_https() {
        for yes in [
            "https://example.org/a",
            "http://localhost",
            "http://localhost:3000/x",
            "http://127.0.0.1",
            "http://127.0.0.1/?a",
            "http://[::1]:8080/",
        ] {
            assert!(is_secure_url(yes), "{yes}");
        }
        for no in [
            "http://localhost.evil.example/",
            "http://127.0.0.1.evil.example/",
            "http://localhost:1@evil.example/",
            "http://localhostx/",
            "http://localhost:80a/",
            "http://example.org/",
            "data:text/html,x",
            "file:///C:/a.html",
            "",
        ] {
            assert!(!is_secure_url(no), "{no}");
        }
    }

    #[test]
    fn a_long_host_shows_its_real_domain() {
        let url = format!(
            "https://accedi.banca.it.{}.truffa.example/login?x=1",
            "a".repeat(90)
        );
        let shown = short_url(&url);
        assert!(shown.starts_with("https://…"), "{shown}");
        assert!(shown.contains(".truffa.example/login?x=1"), "{shown}");
        assert_eq!(short_url("https://a.test/x"), "https://a.test/x");
    }
}
