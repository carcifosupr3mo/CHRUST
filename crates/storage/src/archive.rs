//! Pagine salvate per intero: schede dell'archivio e ricerca nel loro testo. Le copie complete
//! (MHTML) stanno accanto, nella cartella `archive`.

use crate::memory::match_expr;
use crate::{Db, Result};
use rusqlite::{OptionalExtension, Row, params};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArchiveRow {
    pub uid: String,
    pub url: String,
    pub title: String,
    pub host: String,
    pub at: i64,
    /// Dimensione della copia; 0 = solo testo.
    pub bytes: i64,
    /// Estratto con le parole cercate, o l'inizio del testo.
    pub excerpt: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArchiveDoc {
    pub row: ArchiveRow,
    /// Paragrafi separati da una riga vuota.
    pub text: String,
    /// Tipo di ogni paragrafo, un carattere ciascuno.
    pub kinds: String,
    /// Evidenziazioni (JSON).
    pub marks: String,
}

pub(crate) const SCHEMA: &str = "CREATE TABLE archive(
        id INTEGER PRIMARY KEY, uid TEXT NOT NULL UNIQUE, url TEXT NOT NULL, title TEXT NOT NULL,
        host TEXT NOT NULL, at INTEGER NOT NULL, bytes INTEGER NOT NULL, text TEXT NOT NULL,
        kinds TEXT NOT NULL, marks TEXT NOT NULL DEFAULT '[]');
     CREATE INDEX archive_url ON archive(url, at);
     CREATE VIRTUAL TABLE archive_fts USING fts5(title, text, content='archive', content_rowid='id',
        tokenize='unicode61 remove_diacritics 2');
     CREATE TRIGGER archive_ai AFTER INSERT ON archive BEGIN
        INSERT INTO archive_fts(rowid, title, text) VALUES (new.id, new.title, new.text); END;
     CREATE TRIGGER archive_ad AFTER DELETE ON archive BEGIN
        INSERT INTO archive_fts(archive_fts, rowid, title, text) VALUES('delete', old.id, old.title, old.text); END;";

const COLUMNS: &str = "a.uid, a.url, a.title, a.host, a.at, a.bytes";

fn row(r: &Row) -> rusqlite::Result<ArchiveRow> {
    Ok(ArchiveRow {
        uid: r.get(0)?,
        url: r.get(1)?,
        title: r.get(2)?,
        host: r.get(3)?,
        at: r.get(4)?,
        bytes: r.get(5)?,
        excerpt: r.get(6)?,
    })
}

impl Db {
    pub fn archive_add(&mut self, d: &ArchiveDoc) -> Result<()> {
        let r = &d.row;
        let marks = if d.marks.is_empty() { "[]" } else { &d.marks };
        self.conn.execute(
            "INSERT INTO archive(uid, url, title, host, at, bytes, text, kinds, marks)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                r.uid, r.url, r.title, r.host, r.at, r.bytes, d.text, d.kinds, marks
            ],
        )?;
        Ok(())
    }

    /// Pagine che contengono le parole cercate, o le piu' recenti se `query` e' vuota.
    pub fn archive_find(&self, query: &str, limit: usize) -> Result<Vec<ArchiveRow>> {
        let q = query.trim();
        if q.is_empty() {
            let sql = format!(
                "SELECT {COLUMNS}, substr(a.text, 1, 160) FROM archive a ORDER BY a.at DESC LIMIT ?1"
            );
            let mut st = self.conn.prepare_cached(&sql)?;
            let rows = st.query_map([limit as i64], row)?;
            return Ok(rows.collect::<std::result::Result<_, _>>()?);
        }
        let mut out: Vec<ArchiveRow> = Vec::new();
        if let Some(expr) = match_expr(q, false) {
            let sql = format!(
                "SELECT {COLUMNS}, snippet(archive_fts, 1, '[', ']', '…', 24)
                 FROM archive_fts JOIN archive a ON a.id = archive_fts.rowid
                 WHERE archive_fts MATCH ?1 ORDER BY bm25(archive_fts, 6.0, 1.0) LIMIT ?2"
            );
            let mut st = self.conn.prepare_cached(&sql)?;
            let rows = st.query_map(params![expr, limit as i64], row)?;
            out = rows.collect::<std::result::Result<_, _>>()?;
        }
        if out.len() < limit {
            // anche l'indirizzo: chi ricorda il sito, non le parole
            let sql = format!(
                "SELECT {COLUMNS}, substr(a.text, 1, 160) FROM archive a
                 WHERE instr(lower(a.url), lower(?1)) > 0 ORDER BY a.at DESC LIMIT ?2"
            );
            let mut st = self.conn.prepare_cached(&sql)?;
            for r in st.query_map(params![q, limit as i64], row)? {
                let r = r?;
                if out.len() < limit && !out.iter().any(|x| x.uid == r.uid) {
                    out.push(r);
                }
            }
        }
        Ok(out)
    }

    pub fn archive_get(&self, uid: &str) -> Result<Option<ArchiveDoc>> {
        let sql =
            format!("SELECT {COLUMNS}, '', a.text, a.kinds, a.marks FROM archive a WHERE uid = ?1");
        Ok(self
            .conn
            .query_row(&sql, [uid], |r| {
                Ok(ArchiveDoc {
                    row: row(r)?,
                    text: r.get(7)?,
                    kinds: r.get(8)?,
                    marks: r.get(9)?,
                })
            })
            .optional()?)
    }

    pub fn archive_mark(&mut self, uid: &str, marks: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE archive SET marks = ?2 WHERE uid = ?1",
            params![uid, marks],
        )?;
        Ok(())
    }

    pub fn archive_delete(&mut self, uid: &str) -> Result<bool> {
        let gone = self
            .conn
            .execute("DELETE FROM archive WHERE uid = ?1", [uid])?
            > 0;
        self.scrub();
        Ok(gone)
    }

    /// (pagine, byte delle copie)
    pub fn archive_total(&self) -> Result<(i64, i64)> {
        Ok(self.conn.query_row(
            "SELECT count(*), coalesce(sum(bytes), 0) FROM archive",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(uid: &str, url: &str, title: &str, text: &str, at: i64) -> ArchiveDoc {
        ArchiveDoc {
            row: ArchiveRow {
                uid: uid.into(),
                url: url.into(),
                title: title.into(),
                host: "example.com".into(),
                at,
                bytes: 10,
                excerpt: String::new(),
            },
            text: text.into(),
            kinds: "p".into(),
            marks: String::new(),
        }
    }

    #[test]
    fn saved_pages_are_found_by_text_title_and_address() {
        let mut db = Db::open_in_memory().unwrap();
        let u = "https://example.com/contratto";
        db.archive_add(&doc(
            "a",
            u,
            "Contratto",
            "clausola di recesso entro trenta giorni",
            1,
        ))
        .unwrap();
        db.archive_add(&doc("b", u, "Contratto", "clausola cambiata", 2))
            .unwrap();
        db.archive_add(&doc("c", "https://example.com/altro", "Città", "niente", 3))
            .unwrap();
        // due versioni della stessa pagina convivono
        let all = db.archive_find("", 10).unwrap();
        assert_eq!(
            all.iter().map(|r| r.uid.as_str()).collect::<Vec<_>>(),
            ["c", "b", "a"]
        );
        let hit = db.archive_find("recesso giorni", 10).unwrap();
        assert_eq!(hit[0].uid, "a");
        assert!(hit[0].excerpt.contains("[recesso]"), "{}", hit[0].excerpt);
        assert_eq!(db.archive_find("citta", 10).unwrap()[0].uid, "c");
        assert_eq!(db.archive_find("com/contr", 10).unwrap().len(), 2);
        assert!(db.archive_find("'); DROP TABLE archive; --", 10).is_ok());
        assert_eq!(db.archive_total().unwrap(), (3, 30));
    }

    #[test]
    fn marks_stay_and_deleted_pages_leave_the_index() {
        let mut db = Db::open_in_memory().unwrap();
        db.archive_add(&doc("a", "https://example.com/", "Uno", "parola rara", 1))
            .unwrap();
        db.archive_mark("a", "[[0,6]]").unwrap();
        assert_eq!(db.archive_get("a").unwrap().unwrap().marks, "[[0,6]]");
        assert!(db.archive_get("z").unwrap().is_none());
        assert!(db.archive_delete("a").unwrap());
        assert!(!db.archive_delete("a").unwrap());
        assert!(db.archive_find("rara", 10).unwrap().is_empty());
    }
}
