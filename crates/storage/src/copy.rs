//! Copie di sicurezza del database e loro ripristino.

use crate::Result;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn sidecar(db: &Path, suffix: &str) -> PathBuf {
    let mut p = db.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}

/// Copia coerente di `src` in `dst` (che non deve esistere), anche se un'altra finestra lo sta
/// usando. Un database danneggiato, che SQLite non sa leggere, viene copiato byte per byte.
pub fn copy_database(src: &Path, dst: &Path) -> Result<()> {
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let vacuum = || -> Result<()> {
        let conn = Connection::open_with_flags(src, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute("VACUUM INTO ?1", [dst.to_string_lossy()])?;
        Ok(())
    };
    if vacuum().is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(dst);
    std::fs::copy(src, dst)?;
    for s in ["-wal", "-shm"] {
        let side = sidecar(src, s);
        if side.exists() {
            std::fs::copy(side, sidecar(dst, s))?;
        }
    }
    Ok(())
}

/// Rimette `copy` al posto di `live`. Il database sostituito resta in `set_aside`, se indicato.
pub fn restore_database(copy: &Path, live: &Path, set_aside: Option<&Path>) -> Result<()> {
    if let Some(aside) = set_aside
        && live.exists()
    {
        // senza la copia di cio' che si sostituisce (disco pieno) non si sostituisce nulla
        copy_database(live, aside)?;
    }
    // un'altra finestra puo' tenerlo aperto: SQLite sostituisce il contenuto in una transazione
    let through_sqlite = || -> Result<()> {
        let mut conn = Connection::open(live)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.restore("main", copy, None::<fn(rusqlite::backup::Progress)>)?;
        Ok(())
    };
    if through_sqlite().is_ok() {
        return Ok(());
    }
    // file danneggiato: SQLite non riesce ad aprirlo, si sostituiscono i file
    for s in ["-wal", "-shm"] {
        let side = sidecar(live, s);
        if side.exists() {
            std::fs::remove_file(side)?;
        }
    }
    let tmp = sidecar(live, ".tmp");
    std::fs::copy(copy, &tmp)?;
    std::fs::rename(&tmp, live)?;
    for s in ["-wal", "-shm"] {
        let side = sidecar(copy, s);
        if side.exists() {
            std::fs::copy(side, sidecar(live, s))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("chrust-copy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn restore_brings_back_the_copy_even_while_open() {
        let d = dir("open");
        let (live, copy) = (d.join("Chrust.db"), d.join("backup").join("copia.db"));
        let mut db = Db::open(&live).unwrap();
        db.history_visit("https://a.example/", "A", 1).unwrap();
        copy_database(&live, &copy).unwrap();
        db.history_visit("https://b.example/", "B", 2).unwrap();
        // `db` resta aperto, come farebbe un'altra finestra
        let aside = d.join("scartato.db");
        restore_database(&copy, &live, Some(&aside)).unwrap();
        assert_eq!(db.history_count().unwrap(), 1);
        assert_eq!(Db::open(&aside).unwrap().history_count().unwrap(), 2);
        drop(db);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_database_is_replaced() {
        let d = dir("broken");
        let (live, copy) = (d.join("Chrust.db"), d.join("copia.db"));
        let mut db = Db::open(&live).unwrap();
        db.history_visit("https://a.example/", "A", 1).unwrap();
        copy_database(&live, &copy).unwrap();
        drop(db);
        std::fs::write(&live, vec![0x5A; 40_000]).unwrap();
        assert!(Db::open(&live).is_err());
        restore_database(&copy, &live, Some(&d.join("rotto.db"))).unwrap();
        assert_eq!(Db::open(&live).unwrap().history_count().unwrap(), 1);
        assert_eq!(std::fs::read(d.join("rotto.db")).unwrap().len(), 40_000);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_schema_is_copied_before_migrating() {
        let d = dir("schema");
        let live = d.join("Chrust.db");
        {
            let conn = Connection::open(&live).unwrap();
            conn.execute_batch(
                "CREATE TABLE history(id INTEGER PRIMARY KEY, url TEXT NOT NULL UNIQUE,
                    title TEXT NOT NULL DEFAULT '', visits INTEGER NOT NULL DEFAULT 1,
                    last_visit INTEGER NOT NULL);
                 INSERT INTO history(url, last_visit) VALUES('https://vecchio.example/', 5);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let db = Db::open(&live).unwrap();
        assert!(db.schema_version().unwrap() > 1);
        assert_eq!(db.history_count().unwrap(), 1);
        let copy = Connection::open(d.join("backup").join("Chrust-schema-1.db")).unwrap();
        let v: i64 = copy
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 1, "la copia deve avere lo schema di prima");
        drop((db, copy));
        let _ = std::fs::remove_dir_all(&d);
    }
}
