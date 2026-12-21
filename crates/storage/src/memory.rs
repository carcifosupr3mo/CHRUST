//! Memoria personale: indice a testo pieno delle pagine lette, in un database a parte.
//!
//! Il file (`memoria.db`) non e' cifrato: lo legge chi puo' usare questo account Windows.

use crate::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

/// Testo conservato per pagina.
pub const MAX_TEXT: usize = 40_000;

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryHit {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub at: i64,
    /// Estratto attorno alle parole trovate, racchiuse tra `[` e `]`.
    pub excerpt: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MemoryStats {
    pub pages: i64,
    pub text_bytes: i64,
}

pub struct Memory {
    conn: Connection,
}

/// Parole cercate -> espressione FTS5: tutte presenti, l'ultima anche incompleta.
fn match_expr(query: &str, any: bool) -> Option<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 1 || w.chars().all(|c| c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .take(16)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(if any { " OR " } else { " " }))
}

impl Memory {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // il testo eliminato non deve restare leggibile nelle pagine libere del file
        conn.pragma_update(None, "secure_delete", "ON")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS pages(
                id INTEGER PRIMARY KEY, url TEXT NOT NULL UNIQUE, host TEXT NOT NULL,
                title TEXT NOT NULL, text TEXT NOT NULL, at INTEGER NOT NULL, size INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS pages_at ON pages(at);
             CREATE INDEX IF NOT EXISTS pages_host ON pages(host);
             CREATE VIRTUAL TABLE IF NOT EXISTS pages_fts USING fts5(title, text,
                content='pages', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
             CREATE TRIGGER IF NOT EXISTS pages_ai AFTER INSERT ON pages BEGIN
                INSERT INTO pages_fts(rowid, title, text) VALUES (new.id, new.title, new.text); END;
             CREATE TRIGGER IF NOT EXISTS pages_ad AFTER DELETE ON pages BEGIN
                INSERT INTO pages_fts(pages_fts, rowid, title, text)
                    VALUES('delete', old.id, old.title, old.text); END;
             CREATE TRIGGER IF NOT EXISTS pages_au AFTER UPDATE OF title, text ON pages BEGIN
                INSERT INTO pages_fts(pages_fts, rowid, title, text)
                    VALUES('delete', old.id, old.title, old.text);
                INSERT INTO pages_fts(rowid, title, text) VALUES (new.id, new.title, new.text); END;",
        )?;
        Ok(Self { conn })
    }

    /// Aggiunge o aggiorna una pagina.
    pub fn remember(
        &mut self,
        url: &str,
        host: &str,
        title: &str,
        text: &str,
        at: i64,
    ) -> Result<()> {
        let text: String = text.chars().take(MAX_TEXT).collect();
        let size = (text.len() + title.len()) as i64;
        let same: Option<bool> = self
            .conn
            .query_row(
                "SELECT text = ?2 AND title = ?3 FROM pages WHERE url = ?1",
                params![url, text, title],
                |r| r.get(0),
            )
            .optional()?;
        match same {
            // pagina invariata: si aggiorna solo la data, senza toccare l'indice
            Some(true) => self
                .conn
                .execute("UPDATE pages SET at = ?2 WHERE url = ?1", params![url, at])?,
            Some(false) => self.conn.execute(
                "UPDATE pages SET title = ?2, text = ?3, at = ?4, size = ?5 WHERE url = ?1",
                params![url, title, text, at, size],
            )?,
            None => self.conn.execute(
                "INSERT INTO pages(url, host, title, text, at, size) VALUES(?1,?2,?3,?4,?5,?6)",
                params![url, host, title, text, at, size],
            )?,
        };
        Ok(())
    }

    /// Pagine piu' pertinenti; se nessuna contiene tutte le parole, quelle che ne hanno qualcuna.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<MemoryHit>> {
        let (Some(all), Some(any)) = (match_expr(query, false), match_expr(query, true)) else {
            return Ok(Vec::new());
        };
        let found = self.run_search(&all, limit)?;
        if found.is_empty() && all != any {
            return self.run_search(&any, limit);
        }
        Ok(found)
    }

    fn run_search(&self, expr: &str, limit: usize) -> Result<Vec<MemoryHit>> {
        // prima i migliori (il titolo pesa di piu'), poi l'estratto solo per quelli
        let mut st = self.conn.prepare_cached(
            "SELECT p.id, p.url, p.title, p.at, snippet(pages_fts, 1, '[', ']', '…', 28)
             FROM pages_fts JOIN pages p ON p.id = pages_fts.rowid
             WHERE pages_fts MATCH ?1 ORDER BY bm25(pages_fts, 6.0, 1.0) LIMIT ?2",
        )?;
        let rows = st.query_map(params![expr, limit as i64], |r| {
            Ok(MemoryHit {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                at: r.get(3)?,
                excerpt: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Testo intero di una pagina (per l'assistente locale).
    pub fn text(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT text FROM pages WHERE id = ?1", [id], |r| r.get(0))
            .optional()?)
    }

    pub fn stats(&self) -> Result<MemoryStats> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(size), 0) FROM pages",
            [],
            |r| {
                Ok(MemoryStats {
                    pages: r.get(0)?,
                    text_bytes: r.get(1)?,
                })
            },
        )?)
    }

    pub fn forget_url(&mut self, url: &str) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM pages WHERE url = ?1", [url])?)
    }

    /// Un sito e i suoi sottodomini.
    pub fn forget_host(&mut self, host: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM pages WHERE host = ?1 OR host LIKE '%.' || ?1",
            [host],
        )?)
    }

    pub fn forget_since(&mut self, since_ms: i64) -> Result<usize> {
        let n = self
            .conn
            .execute("DELETE FROM pages WHERE at >= ?1", [since_ms])?;
        self.compact()?;
        Ok(n)
    }

    fn compact(&mut self) -> Result<()> {
        self.conn
            .execute("INSERT INTO pages_fts(pages_fts) VALUES('optimize')", [])?;
        self.conn.execute_batch("VACUUM")?;
        Ok(())
    }

    /// Elimina le pagine scadute, poi le piu' vecchie finche' il testo rientra nel limite.
    pub fn prune(&mut self, max_bytes: i64, older_than: i64) -> Result<usize> {
        let mut n = self
            .conn
            .execute("DELETE FROM pages WHERE at < ?1", [older_than])?;
        n += self.conn.execute(
            "DELETE FROM pages WHERE id IN (
                SELECT id FROM (SELECT id, SUM(size) OVER (ORDER BY at DESC, id DESC) AS total FROM pages)
                WHERE total > ?1)",
            [max_bytes],
        )?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_page_from_what_it_was_about() {
        let mut m = Memory::open_in_memory().unwrap();
        m.remember(
            "https://cucina.example/pane",
            "cucina.example",
            "Ricette della nonna",
            "Per il pane a lievitazione naturale serve un lievito madre ben rinfrescato e molta pazienza.",
            10,
        )
        .unwrap();
        m.remember(
            "https://auto.example/",
            "auto.example",
            "Motori",
            "Cambio dell'olio e città: perché farlo.",
            20,
        )
        .unwrap();
        let r = m.search("lievito madre", 10).unwrap();
        assert_eq!(r.len(), 1);
        assert!(
            r[0].excerpt.contains("[lievito] [madre]"),
            "{}",
            r[0].excerpt
        );
        // senza accenti, parole incomplete, punteggiatura e virgolette
        assert_eq!(m.search("citta perche", 10).unwrap()[0].title, "Motori");
        assert_eq!(m.search("lievitaz", 10).unwrap().len(), 1);
        assert!(m.search("\"'); DROP TABLE pages; --", 10).is_ok());
        assert!(m.search("  \" ", 10).unwrap().is_empty());
        // nessuna pagina ha tutte le parole: si propongono quelle che ne hanno alcune
        assert_eq!(m.search("olio lievito", 10).unwrap().len(), 2);
        // aggiornamento della stessa pagina
        m.remember(
            "https://auto.example/",
            "auto.example",
            "Motori",
            "Gomme",
            30,
        )
        .unwrap();
        assert!(m.search("olio", 10).unwrap().is_empty());
        assert_eq!(m.stats().unwrap().pages, 2);
        assert_eq!(m.forget_url("https://auto.example/").unwrap(), 1);
        assert!(m.search("gomme", 10).unwrap().is_empty());
    }

    #[test]
    fn limits_expiry_and_site_removal() {
        let mut m = Memory::open_in_memory().unwrap();
        for i in 0..10 {
            let host = if i % 2 == 0 {
                "a.example"
            } else {
                "b.a.example"
            };
            m.remember(
                &format!("https://{host}/{i}"),
                host,
                "t",
                &"x".repeat(99),
                i,
            )
            .unwrap();
        }
        assert_eq!(m.prune(10_000, 3).unwrap(), 3);
        // restano le piu' recenti entro lo spazio
        assert_eq!(m.prune(350, 0).unwrap(), 4);
        assert_eq!(m.stats().unwrap().pages, 3);
        assert_eq!(m.forget_host("ltra.example").unwrap(), 0);
        assert_eq!(m.forget_host("a.example").unwrap(), 3);
    }

    #[test]
    fn deleted_text_does_not_survive_in_the_file() {
        let dir = std::env::temp_dir().join(format!("chrust-mem-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("memoria.db");
        let mut m = Memory::open(&p).unwrap();
        m.remember("https://a.example/", "a.example", "t", "segretissimo", 1)
            .unwrap();
        m.forget_since(0).unwrap();
        drop(m);
        let raw = std::fs::read(&p).unwrap();
        assert!(!raw.windows(12).any(|w| w == b"segretissimo"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 10.000 pagine verosimili: ogni ricerca entro 200 ms (richiesta della funzione).
    #[test]
    fn ten_thousand_pages_answer_within_200_ms() {
        const WORDS: [&str; 40] = [
            "casa", "lavoro", "pane", "treno", "rust", "memoria", "strada", "montagna", "mare",
            "libro", "scuola", "tempo", "luce", "acqua", "vento", "fiume", "citta", "paese",
            "musica", "film", "gioco", "sport", "cucina", "ricetta", "viaggio", "aereo", "nave",
            "albero", "fiore", "gatto", "cane", "uomo", "donna", "bambino", "festa", "giorno",
            "notte", "sole", "luna", "stella",
        ];
        let mut m = Memory::open_in_memory().unwrap();
        m.conn.execute_batch("BEGIN").unwrap();
        let mut seed = 12345u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize
        };
        for i in 0..10_000 {
            let text: Vec<String> = (0..220)
                .map(|_| {
                    let n = next();
                    if n % 5 == 0 {
                        format!("{}{}", WORDS[n % 40], n % 3000)
                    } else {
                        WORDS[n % 40].to_string()
                    }
                })
                .collect();
            m.remember(
                &format!("https://sito{}.example/{i}", i % 300),
                "x",
                &format!("Pagina {i} su {}", WORDS[next() % 40]),
                &text.join(" "),
                i,
            )
            .unwrap();
        }
        m.conn.execute_batch("COMMIT").unwrap();
        for q in [
            "rust memoria",
            "gatto notte luna",
            "treno123",
            "ca",
            "pagina 77",
        ] {
            let t0 = std::time::Instant::now();
            let n = m.search(q, 30).unwrap().len();
            let ms = t0.elapsed().as_millis();
            println!("{q}: {n} risultati in {ms} ms");
            assert!(ms < 200, "{q}: {ms} ms");
        }
    }
}
