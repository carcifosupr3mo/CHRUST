//! Dati personali rimasti in un eseguibile: nome utente e cartelle di chi l'ha compilato.
//!
//! I compilatori scrivono nei messaggi di errore il percorso dei sorgenti, e quelli delle librerie
//! stanno sotto `C:\Users\<nome>`. Si controlla prima di firmare: dopo la pubblicazione e' tardi.

/// Cartelle sotto `Users` che non sono di nessuno.
const NOBODY: [&str; 4] = ["public", "default", "default user", "all users"];

/// Chi sta compilando, dall'ambiente: non va scritto in nessun file del progetto.
pub fn me() -> Vec<String> {
    let mut out: Vec<String> = ["USERNAME", "COMPUTERNAME"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .collect();
    if let Ok(home) = std::env::var("USERPROFILE") {
        out.extend(home.rsplit(['\\', '/']).next().map(str::to_string));
        out.push(home);
    }
    // un nome cortissimo comparirebbe per caso
    out.retain(|n| n.chars().count() >= 4);
    out.sort();
    out.dedup();
    out
}

/// Motivi per non pubblicare `data`, senza ripetere i nomi trovati. Vuoto: si puo'.
pub fn find(data: &[u8], names: &[String]) -> Vec<String> {
    // il testo puo' essere in UTF-8 o in UTF-16, che comincia su un byte pari o dispari
    let wide = |from: usize| {
        let (pairs, _) = data.get(from..).unwrap_or_default().as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|p| u16::from_le_bytes(*p)).collect();
        String::from_utf16_lossy(&units)
    };
    let mut out = Vec::new();
    for text in [String::from_utf8_lossy(data).into_owned(), wide(0), wide(1)] {
        // tutte le barre uguali, e una sola: "C:\\\\Users" e "c:/users" sono la stessa cosa
        let text = plain(&text);
        for name in names {
            let n = text.matches(&plain(name)).count();
            if n > 0 {
                out.push(format!("{n} volte un nome di questo PC"));
            }
        }
        let n = homes(&text);
        if n > 0 {
            out.push(format!("{n} volte la cartella di una persona (Users)"));
        }
    }
    out.dedup();
    out
}

fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = if c == '\\' { '/' } else { c };
        if c != '/' || !out.ends_with('/') {
            out.push(c);
        }
    }
    out
}

/// `x:/users/<nome>/` con qualunque nome.
fn homes(text: &str) -> usize {
    const HEAD: &str = ":/users/";
    text.match_indices(HEAD)
        .filter(|(at, _)| text[..*at].ends_with(|c: char| c.is_ascii_lowercase()))
        .filter(|(at, _)| {
            let rest = &text[at + HEAD.len()..];
            let name: String = rest.chars().take_while(|c| *c != '/').take(64).collect();
            let ends = rest[name.len()..].starts_with('/');
            let readable = |c: char| !c.is_control() && c != char::REPLACEMENT_CHARACTER;
            ends && !name.is_empty() && name.chars().all(readable) && !NOBODY.contains(&&*name)
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_homes_are_found_in_every_form() {
        let names = vec!["fintonome".to_string(), "\u{c9}lodie".to_string()];
        let wide = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        for fine in [
            &b"src/main.rs cargo/registry C:\\Users\\Public\\x"[..],
            b"http://sito.test/users/qualcuno/x",
        ] {
            assert!(find(fine, &names).is_empty());
        }
        for bad in [
            b"..FintoNome..".to_vec(),
            b"\0C:\\Users\\altra persona\\.cargo\\x".to_vec(),
            b"d:/users/qualcuno/progetto".to_vec(),
            b"\"c:\\\\Users\\\\qualcuno\\\\x\"".to_vec(),
            "C:\\Users\\Niccol\u{f2}\\x".as_bytes().to_vec(),
            "x \u{e9}LODIE y".as_bytes().to_vec(),
            wide("a FINTONOME b"),
            [b"x".to_vec(), wide("C:\\Users\\Niccol\u{f2}\\a")].concat(),
            [b"x".to_vec(), wide("\u{c9}lodie")].concat(),
        ] {
            let said = find(&bad, &names);
            assert!(!said.is_empty(), "{bad:?}");
            assert!(!said.join(" ").to_lowercase().contains("fintonome"));
        }
    }

    #[test]
    fn my_name_comes_from_the_environment() {
        if let Ok(home) = std::env::var("USERPROFILE") {
            assert!(me().contains(&home));
        }
    }
}
