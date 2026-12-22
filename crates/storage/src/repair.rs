//! Controllo e recupero di un database danneggiato.

use crate::{Db, Result};
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, params_from_iter};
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

/// Toglie da una copia di sicurezza le pagine che nella cronologia non ci sono piu'.
pub fn forget_missing(copy: &Path, live: &Path) -> Result<()> {
    let c = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    c.busy_timeout(Duration::from_secs(5))?;
    c.execute("ATTACH DATABASE ?1 AS vivo", [live.to_string_lossy()])?;
    c.execute_batch(
        "PRAGMA secure_delete = ON;
         DELETE FROM history WHERE url NOT IN (SELECT url FROM vivo.history);
         DETACH DATABASE vivo;",
    )?;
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
