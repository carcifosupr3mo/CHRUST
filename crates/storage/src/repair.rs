//! Controllo e recupero di un database danneggiato.

use crate::{Db, Result};
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params_from_iter};
use std::path::Path;
use std::time::Duration;

/// Tabelle con i dati dell'utente; gli indici di ricerca si rifanno da soli.
const TABLES: [&str; 11] = [
    "history",
    "bookmarks",
    "downloads",
    "kv",
    "site_zoom",
    "permissions",
    "timeline",
    "archive",
    "projects",
    "project_notes",
    "project_items",
];

fn read_only(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    c.busy_timeout(Duration::from_secs(3))?;
    c.pragma_update(None, "query_only", true)?;
    Ok(c)
}

/// Il database si apre e si legge? `deep`: controlla ogni pagina del file.
pub fn database_ok(path: &Path, deep: bool) -> bool {
    let look = || -> rusqlite::Result<bool> {
        let c = read_only(path)?;
        let tables: i64 = c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
        if tables == 0 {
            // file vuoto: un database nuovo, non uno rovinato
            return Ok(std::fs::metadata(path).is_ok_and(|m| m.len() == 0));
        }
        c.query_row(
            "SELECT count(*) FROM (SELECT 1 FROM history LIMIT 1)",
            [],
            |_| Ok(()),
        )?;
        if !deep {
            return Ok(true);
        }
        let said: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        Ok(said == "ok")
    };
    match look() {
        Ok(ok) => ok,
        // occupato da un'altra finestra: non e' un danno
        Err(rusqlite::Error::SqliteFailure(e, _)) => matches!(
            e.code,
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
        ),
        Err(_) => false,
    }
}

/// Tabelle da cui cio' che si elimina deve sparire anche nelle copie, con cio' che identifica
/// una riga: resta lo stesso anche dopo un recupero, a differenza del numero di riga.
const FORGETTABLE: [(&str, &str); 7] = [
    ("history", "url"),
    ("timeline", "at"),
    ("archive", "uid"),
    (
        "downloads",
        "url || char(31) || path || char(31) || started_at",
    ),
    ("project_notes", "id"),
    (
        "project_items",
        "project || char(31) || kind || char(31) || target",
    ),
    ("projects", "id"),
];

/// Toglie da una copia di sicurezza le righe di `tables` che nel database non ci sono piu'.
/// Le tabelle che la copia (piu' vecchia) o il database non hanno si saltano.
pub fn forget_missing(copy: &Path, live: &Path, tables: &[&str]) -> Result<()> {
    let c = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    c.busy_timeout(Duration::from_secs(5))?;
    c.execute("ATTACH DATABASE ?1 AS vivo", [live.to_string_lossy()])?;
    c.execute_batch("PRAGMA secure_delete = ON;")?;
    let has = |schema: &str, table: &str| -> Result<bool> {
        let sql =
            format!("SELECT 1 FROM {schema}.sqlite_master WHERE type = 'table' AND name = ?1");
        Ok(c.query_row(&sql, [table], |_| Ok(())).optional()?.is_some())
    };
    for (table, key) in FORGETTABLE.iter().filter(|(t, _)| tables.contains(t)) {
        if has("main", table)? && has("vivo", table)? {
            c.execute(
                &format!(
                    "DELETE FROM main.{table} WHERE {key} NOT IN (SELECT {key} FROM vivo.{table})"
                ),
                [],
            )?;
        }
    }
    c.execute_batch("DETACH DATABASE vivo;")?;
    // nemmeno nel registro delle scritture della copia
    let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    Ok(())
}

/// Righe di dati nel database, 0 se non si legge.
pub fn database_rows(path: &Path) -> usize {
    let Ok(c) = read_only(path) else { return 0 };
    TABLES
        .iter()
        .filter_map(|t| {
            c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .ok()
        })
        .map(|n| usize::try_from(n).unwrap_or(0))
        .sum()
}

/// Copia in un database nuovo (`fresh`, che non deve esistere) ogni riga ancora leggibile di
/// `broken`. Restituisce quante ne ha salvate.
pub fn salvage(broken: &Path, fresh: &Path) -> Result<usize> {
    let new = Db::open(fresh)?;
    let Ok(old) = read_only(broken) else {
        return Ok(0);
    };
    // le note di un progetto illeggibile non devono far perdere le altre
    new.conn.pragma_update(None, "foreign_keys", false)?;
    let mut saved = 0;
    for t in TABLES {
        // una tabella illeggibile non ferma le altre
        saved += copy_table(&old, &new.conn, t).unwrap_or(0);
    }
    new.conn.execute_batch(
        "DELETE FROM project_notes WHERE project NOT IN (SELECT id FROM projects);
         DELETE FROM project_items WHERE project NOT IN (SELECT id FROM projects);",
    )?;
    new.conn.pragma_update(None, "foreign_keys", true)?;
    Ok(saved)
}

fn copy_table(old: &Connection, new: &Connection, t: &str) -> rusqlite::Result<usize> {
    let columns: Vec<String> = {
        let mut st = new.prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))?;
        let r = st.query_map([], |r| r.get(0))?;
        r.collect::<rusqlite::Result<_>>()?
    };
    // un database piu' vecchio puo' non avere tutte le colonne
    let have: Vec<String> = {
        let mut st = old.prepare(&format!("SELECT * FROM {t} LIMIT 0"))?;
        let names = st.column_names().map(str::to_string).collect();
        drop(st.query([])?);
        names
    };
    let cols: Vec<&String> = columns.iter().filter(|c| have.contains(c)).collect();
    let list = cols
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(",");
    let marks = vec!["?"; cols.len()].join(",");
    let put = format!("INSERT OR IGNORE INTO {t}({list}) VALUES({marks})");
    let mut put = new.prepare(&put)?;
    let mut saved = 0;
    // la lettura si ferma alla prima pagina rovinata: si riparte dall'altro capo
    new.execute_batch("BEGIN")?;
    for order in ["ASC", "DESC"] {
        let sql = format!("SELECT {list} FROM {t} NOT INDEXED ORDER BY rowid {order}");
        let Ok(mut st) = old.prepare(&sql) else {
            break;
        };
        let Ok(mut rows) = st.query([]) else { break };
        let mut whole = false;
        loop {
            match rows.next() {
                Ok(Some(r)) => {
                    let vals: rusqlite::Result<Vec<Value>> =
                        (0..cols.len()).map(|i| r.get(i)).collect();
                    if let Ok(v) = vals {
                        saved += put.execute(params_from_iter(v)).unwrap_or(0);
                    }
                }
                Ok(None) => {
                    whole = true;
                    break;
                }
                Err(_) => break,
            }
        }
        if whole {
            break;
        }
    }
    new.execute_batch("COMMIT")?;
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_forget_what_was_deleted() {
        let dir = std::env::temp_dir().join(format!("chrust-forget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (live, copy) = (dir.join("Chrust.db"), dir.join("copia.db"));
        let d = Db::open(&live).unwrap();
        d.conn
            .execute_batch(
                "INSERT INTO history(url, title, visits, last_visit) VALUES('https://a.test/', 'a', 1, 1);
                 INSERT INTO timeline(at, kind, tabs, windows, summary, body) VALUES(5, 'k', 1, 1, 's', 'istantaneasegreta');
                 INSERT INTO archive(uid, url, title, host, at, bytes, text, kinds)
                    VALUES('u1', 'https://a.test/', 't', 'a.test', 1, 1, 'paginasegreta', 'p');
                 INSERT INTO downloads(url, path, state, started_at) VALUES('https://a.test/f', 'C:\\f', 'done', 1);
                 INSERT INTO projects(id, name, at) VALUES('p1', 'Progetto', 1);
                 INSERT INTO project_notes(id, project, title, text, at) VALUES('n1', 'p1', 'nota', 'notasegreta', 1);
                 INSERT INTO project_items(project, kind, target, title, at) VALUES('p1', 'segnalibro', 'https://a.test/', 't', 1);",
            )
            .unwrap();
        d.scrub();
        std::fs::copy(&live, &copy).unwrap();
        d.conn
            .execute_batch(
                "DELETE FROM history; DELETE FROM timeline; DELETE FROM archive;
                 DELETE FROM downloads; DELETE FROM project_notes; DELETE FROM project_items;",
            )
            .unwrap();
        let count = |table: &str| {
            let c = Connection::open(&copy).unwrap();
            let sql = format!("SELECT count(*) FROM {table}");
            c.query_row(&sql, [], |r| r.get::<_, i64>(0)).unwrap()
        };
        // solo le tabelle chieste
        forget_missing(&copy, &live, &["timeline"]).unwrap();
        assert_eq!((count("timeline"), count("history")), (0, 1));
        let all: Vec<&str> = FORGETTABLE.iter().map(|t| t.0).collect();
        forget_missing(&copy, &live, &all).unwrap();
        for (table, _) in FORGETTABLE {
            let left = i64::from(table == "projects");
            assert_eq!(count(table), left, "{table}");
        }
        let raw = std::fs::read(&copy).unwrap();
        for word in ["istantaneasegreta", "paginasegreta", "notasegreta"] {
            assert!(
                !raw.windows(word.len()).any(|w| w == word.as_bytes()),
                "{word}"
            );
        }
        // una copia con lo schema piu' vecchio non ha tutte le tabelle: non e' un errore
        Connection::open(&copy)
            .unwrap()
            .execute_batch("DROP TABLE project_notes; DROP TABLE timeline;")
            .unwrap();
        forget_missing(&copy, &live, &all).unwrap();
        drop(d);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
