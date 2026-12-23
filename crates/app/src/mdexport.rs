//! Esportazione in una cartella Markdown (compatibile con Obsidian) che non sovrascrive mai un
//! file modificato a mano: `.chrust.json` ricorda l'impronta di cio' che Chrust ha scritto.

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

const MANIFEST: &str = ".chrust.json";

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub written: usize,
    pub same: usize,
    /// File modificati a mano: intatti; la versione nuova, se diversa, sta accanto.
    pub kept: Vec<String>,
}

fn print(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Nome accettato da Windows e da Obsidian (niente caratteri dei collegamenti).
pub fn file_name(title: &str) -> String {
    let s: String = title
        .chars()
        .map(|c| if "[]#^|".contains(c) { ' ' } else { c })
        .collect();
    crate::webapps::clean_name(&s)
}

/// Nomi diversi tra loro anche senza badare alle maiuscole.
pub fn distinct(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut used: Vec<String> = Vec::new();
    names
        .into_iter()
        .map(|n| {
            let mut out = n.clone();
            let mut i = 2;
            while used.contains(&out.to_lowercase()) {
                out = format!("{n} {i}");
                i += 1;
            }
            used.push(out.to_lowercase());
            out
        })
        .collect()
}

/// Scrive i file (percorso relativo, contenuto) in `dir`.
pub fn write(dir: &Path, files: &[(String, String)]) -> Result<Report> {
    std::fs::create_dir_all(dir).context("cartella non creata")?;
    let list = dir.join(MANIFEST);
    let mut known: BTreeMap<String, String> = match std::fs::read(&list) {
        // elenco rovinato: ogni file gia' presente conta come tuo
        Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
        Err(_) => BTreeMap::new(),
    };
    let mut r = Report::default();
    for (rel, text) in files {
        if rel
            .split('/')
            .any(|p| p.is_empty() || p == ".." || p == ".")
            || rel.contains([':', '\\'])
        {
            bail!("nome non valido: {rel}");
        }
        let path = dir.join(rel);
        let mine = print(text.as_bytes());
        let on_disk = match std::fs::read(&path) {
            Ok(b) => Some(print(&b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // illeggibile non vuol dire assente: non si tocca
            Err(_) => Some(String::new()),
        };
        let before = known.get(rel).cloned();
        match on_disk {
            Some(d) if d == mine => r.same += 1,
            Some(d) if before.as_ref() != Some(&d) => {
                // modificato a mano, o non l'ha scritto Chrust
                r.kept.push(rel.clone());
                if before.as_ref() == Some(&mine) {
                    continue; // da parte di Chrust non c'e' niente di nuovo
                }
                let beside = path.with_extension("da Chrust.md");
                put(&beside, text, &known, dir)?;
                let name = beside
                    .strip_prefix(dir)
                    .map(|p| p.display().to_string().replace('\\', "/"))
                    .unwrap_or_default();
                known.insert(name, mine.clone());
            }
            _ => {
                common::fsutil::write_atomic(
                    &{
                        std::fs::create_dir_all(path.parent().unwrap_or(dir))?;
                        path
                    },
                    text.as_bytes(),
                )
                .with_context(|| format!("{rel} non scritto"))?;
                r.written += 1;
            }
        }
        known.insert(rel.clone(), mine);
    }
    common::fsutil::write_atomic(&list, &serde_json::to_vec_pretty(&known)?)?;
    Ok(r)
}

/// La copia accanto: se anche quella e' stata modificata a mano, un altro nome.
fn put(path: &Path, text: &str, known: &BTreeMap<String, String>, dir: &Path) -> Result<()> {
    let ours = |p: &Path| {
        let rel = p
            .strip_prefix(dir)
            .map(|p| p.display().to_string().replace('\\', "/"))
            .unwrap_or_default();
        match std::fs::read(p) {
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            Ok(b) => known.get(&rel) == Some(&print(&b)) || b == text.as_bytes(),
        }
    };
    let mut at = path.to_path_buf();
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for i in 2..100 {
        if ours(&at) {
            break;
        }
        at = path.with_file_name(format!("{stem} {i}.md"));
    }
    common::fsutil::write_atomic(&at, text.as_bytes()).context("copia accanto non scritta")?;
    Ok(())
}

/// Testo di una pagina archiviata in Markdown, con le evidenziazioni di Obsidian (`==...==`).
pub fn from_page(text: &str, kinds: &str, marks: &[(usize, usize)]) -> String {
    let mut out = String::new();
    let mut at = 0usize;
    let mut list = false;
    for (p, kind) in text
        .split("\n\n")
        .zip(kinds.bytes().chain(std::iter::repeat(b'p')))
    {
        let chars: Vec<char> = p.chars().collect();
        let mut line = String::new();
        let mut open = false;
        for (i, c) in chars.iter().enumerate() {
            let on = marks.iter().any(|(s, e)| (*s..*e).contains(&(at + i)));
            // un'evidenziazione non attraversa gli a capo
            if on && *c != '\n' && !open {
                line += "==";
                open = true;
            } else if open && (!on || *c == '\n') {
                line += "==";
                open = false;
            }
            if kind != b'c' && matches!(c, '\\' | '<' | '*' | '_' | '`' | '[' | ']') {
                line.push('\\');
            }
            line.push(*c);
        }
        if open {
            line += "==";
        }
        at += chars.len() + 2;
        if !out.is_empty() {
            // le voci di un elenco restano unite
            out += if list && kind == b'l' { "\n" } else { "\n\n" };
        }
        list = kind == b'l';
        out += &match kind {
            b'1' => format!("# {line}"),
            b'2' => format!("## {line}"),
            b'3' => format!("### {line}"),
            b'l' => format!("- {}", line.replacen("• ", "", 1)),
            b'q' => format!("> {}", line.replace('\n', "\n> ")),
            b'c' => format!("```\n{}\n```", p.replace("```", "'''")),
            _ if line.starts_with(['#', '>', '-', '+']) => format!("\\{line}"),
            _ => line,
        };
    }
    out
}

/// Collegamento Markdown a un indirizzo.
pub fn link(title: &str, url: &str) -> String {
    let t: String = title
        .chars()
        .map(|c| if "[]<>\\`\n\r".contains(c) { ' ' } else { c })
        .collect();
    let u = url
        .replace(' ', "%20")
        .replace('(', "%28")
        .replace(')', "%29")
        .replace(['<', '>', '\n', '\r'], "");
    // il file finisce in altri programmi, che aprono i collegamenti con cio' che Windows
    // associa allo schema: solo pagine web, file locali e note accanto
    let low = u.to_ascii_lowercase();
    let known = ["https://", "http://", "file:///"];
    if !known.iter().any(|s| low.starts_with(s)) && u.contains(':') {
        return t.trim().to_string();
    }
    format!("[{}]({u})", if t.trim().is_empty() { &u } else { t.trim() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("chrust-md-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn file(rel: &str, text: &str) -> (String, String) {
        (rel.into(), text.into())
    }

    #[test]
    fn files_edited_by_hand_are_never_overwritten() {
        let d = folder("mano");
        let read = |n: &str| std::fs::read_to_string(d.join(n)).unwrap_or_default();
        let r = write(&d, &[file("Note/a.md", "uno"), file("b.md", "bi")]).unwrap();
        assert_eq!((r.written, r.kept.len()), (2, 0));
        // il primo lo modifica l'utente, il secondo no
        std::fs::write(d.join("Note/a.md"), "uno, mio").unwrap();
        // Chrust non ha novita': non succede nulla
        let r = write(&d, &[file("Note/a.md", "uno"), file("b.md", "bi")]).unwrap();
        assert_eq!((r.written, r.same, r.kept.len()), (0, 1, 1));
        assert!(!d.join("Note/a.da Chrust.md").exists());
        // novita' da entrambe le parti: la versione nuova sta accanto
        let r = write(&d, &[file("Note/a.md", "due"), file("b.md", "bi 2")]).unwrap();
        assert_eq!(
            (r.written, r.kept.as_slice()),
            (1, ["Note/a.md".to_string()].as_slice())
        );
        assert_eq!(read("Note/a.md"), "uno, mio");
        assert_eq!(read("Note/a.da Chrust.md"), "due");
        assert_eq!(read("b.md"), "bi 2");
        // la copia accanto e' di Chrust: si aggiorna; se la tocca l'utente, se ne fa un'altra
        write(&d, &[file("Note/a.md", "tre")]).unwrap();
        assert_eq!(read("Note/a.da Chrust.md"), "tre");
        std::fs::write(d.join("Note/a.da Chrust.md"), "anche questa mia").unwrap();
        write(&d, &[file("Note/a.md", "quattro")]).unwrap();
        assert_eq!(read("Note/a.da Chrust.md"), "anche questa mia");
        assert_eq!(read("Note/a.da Chrust 2.md"), "quattro");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn files_that_were_already_there_and_a_broken_list_count_as_yours() {
        let d = folder("prima");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.md"), "mio").unwrap();
        write(&d, &[file("a.md", "x")]).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("a.md")).unwrap(), "mio");
        write(&d, &[file("b.md", "x")]).unwrap();
        std::fs::write(d.join(MANIFEST), "{rotto").unwrap();
        write(&d, &[file("b.md", "y")]).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("b.md")).unwrap(), "x");
        // mai fuori dalla cartella
        assert!(write(&d, &[file("../fuori.md", "x")]).is_err());
        assert!(write(&d, &[file("C:/fuori.md", "x")]).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pages_become_markdown_with_highlights() {
        let text = "Titolo\n\nUn *testo* lungo\n\n• uno\n\n• due\n\nlet a = 1;\n\n# non un titolo";
        // "testo* lungo" e oltre il paragrafo
        let md = from_page(text, "1pllcp", &[(12, 24)]);
        assert_eq!(
            md,
            "# Titolo\n\nUn \\*==testo\\* lungo==\n\n- uno\n- due\n\n```\nlet a = 1;\n```\n\n\\# non un titolo"
        );
        // un tag scritto nella pagina resta testo, anche con la barra davanti
        assert_eq!(from_page("\\<img src=x>", "p", &[]), "\\\\\\<img src=x>");
        assert!(!link("<img src=x>", "https://x.example/").contains('<'));
        assert_eq!(link("Calc", "ms-calculator:"), "Calc");
        assert_eq!(link("X", "javascript:alert(1)"), "X");
        assert_eq!(link("Nota", "Note/Idee.md"), "[Nota](Note/Idee.md)");
        assert_eq!(
            link("A [b]", "https://x.example/a (1)"),
            "[A  b](https://x.example/a%20%281%29)"
        );
        assert_eq!(
            distinct(["a".into(), "A".into(), "b".into()]),
            ["a", "A 2", "b"]
        );
        assert_eq!(file_name("Idee: [[link]] #1"), "Idee link 1");
    }
}
