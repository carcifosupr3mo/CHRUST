//! Schema, migrations and queries.

use crate::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRow {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visits: i64,
    pub last_visit: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BookmarkRow {
    pub uuid: String,
    /// Parent folder uuid; `None` = root.
    pub parent: Option<String>,
    pub title: String,
    /// `None` = folder.
    pub url: Option<String>,
    pub position: i64,
    pub updated_at: i64,
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DownloadRow {
    pub id: i64,
    pub url: String,
    pub path: String,
    /// "progress" | "done" | "failed" | "cancelled"
    pub state: String,
    pub started_at: i64,
}

#[derive(Debug, Clone)]
pub struct ImportedBookmark {
    /// Folder path from the root, e.g. `["Barra dei preferiti", "Lavoro"]`.
    pub folder: Vec<String>,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct ImportedVisit {
    pub url: String,
    pub title: String,
    pub visits: i64,
    pub last_visit_ms: i64,
}

pub struct Db {
    pub(crate) conn: Connection,
}

const SCHEMA_VERSION: i64 = 5;

fn new_uuid() -> String {
    // 128 random bits from the OS-seeded hasher: unique enough for record ids.
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::with_capacity(32);
    for _ in 0..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(now_ms() as u128);
        h.write_usize(out.len());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        // piu' finestre (processi) sullo stesso profilo: si attende invece di fallire
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::copy_before_migration(&conn, path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // cio' che si elimina (cronologia, istantanee, pagine salvate, note) non deve restare
        // leggibile nelle pagine libere del file
        conn.pragma_update(None, "secure_delete", "ON")?;
        Self::init(conn)
    }

    /// Gli indici di ricerca tolgono davvero le parole delle righe eliminate, invece di
    /// segnarle soltanto come cancellate. L'impostazione resta scritta nel database.
    fn secure_search(&self) {
        for table in ["history_fts", "archive_fts"] {
            let on = self
                .conn
                .query_row(
                    &format!("SELECT v FROM {table}_config WHERE k = 'secure-delete'"),
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .optional();
            // tabella assente (schema piu' vecchio in una copia): niente da fare
            if matches!(on, Ok(v) if v != Some(1)) {
                let set = format!("INSERT INTO {table}({table}, rank) VALUES('secure-delete', 1)");
                if let Err(e) = self.conn.execute(&set, []) {
                    eprintln!("indice {table}: {e}");
                }
            }
        }
    }

    /// Dopo una cancellazione: il registro delle scritture non conserva le pagine di prima.
    pub(crate) fn scrub(&self) {
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }

    /// Schema piu' vecchio di questa versione: copia del database accanto all'originale
    /// (`backup\\Chrust-schema-<n>.db`) prima di cambiarlo. Senza copia non si migra.
    fn copy_before_migration(conn: &Connection, path: &Path) -> Result<()> {
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let Some(dir) = path.parent().filter(|_| (1..SCHEMA_VERSION).contains(&v)) else {
            return Ok(());
        };
        let copy = dir.join("backup").join(format!("Chrust-schema-{v}.db"));
        if copy.exists() {
            std::fs::remove_file(&copy)?;
        }
        crate::copy_database(path, &copy)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut db = Self { conn };
        db.migrate()?;
        db.secure_search();
        Ok(db)
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    fn migrate(&mut self) -> Result<()> {
        let mut v = self.schema_version()?;
        while v < SCHEMA_VERSION {
            let tx = self.conn.transaction()?;
            match v {
                0 => tx.execute_batch(
                    "CREATE TABLE history(
                        id INTEGER PRIMARY KEY, url TEXT NOT NULL UNIQUE, title TEXT NOT NULL DEFAULT '',
                        visits INTEGER NOT NULL DEFAULT 1, last_visit INTEGER NOT NULL);
                     CREATE INDEX history_last ON history(last_visit DESC);
                     CREATE VIRTUAL TABLE history_fts USING fts5(title, url, content='history', content_rowid='id', tokenize='unicode61');
                     CREATE TRIGGER history_ai AFTER INSERT ON history BEGIN
                        INSERT INTO history_fts(rowid, title, url) VALUES (new.id, new.title, new.url); END;
                     CREATE TRIGGER history_ad AFTER DELETE ON history BEGIN
                        INSERT INTO history_fts(history_fts, rowid, title, url) VALUES('delete', old.id, old.title, old.url); END;
                     CREATE TRIGGER history_au AFTER UPDATE ON history BEGIN
                        INSERT INTO history_fts(history_fts, rowid, title, url) VALUES('delete', old.id, old.title, old.url);
                        INSERT INTO history_fts(rowid, title, url) VALUES (new.id, new.title, new.url); END;
                     CREATE TABLE bookmarks(
                        uuid TEXT PRIMARY KEY, parent TEXT, title TEXT NOT NULL, url TEXT,
                        position INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0);
                     CREATE TABLE downloads(
                        id INTEGER PRIMARY KEY, url TEXT NOT NULL, path TEXT NOT NULL DEFAULT '',
                        state TEXT NOT NULL, started_at INTEGER NOT NULL);
                     CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
                )?,
                1 => tx.execute_batch(
                    "CREATE TABLE site_zoom(host TEXT PRIMARY KEY, zoom REAL NOT NULL, updated_at INTEGER NOT NULL);
                     CREATE TABLE permissions(origin TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL,
                        updated_at INTEGER NOT NULL, PRIMARY KEY(origin, kind));",
                )?,
                2 => tx.execute_batch(
                    "CREATE TABLE timeline(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL,
                        tabs INTEGER NOT NULL, windows INTEGER NOT NULL, summary TEXT NOT NULL, body TEXT NOT NULL);
                     CREATE INDEX timeline_at ON timeline(at DESC);",
                )?,
                3 => tx.execute_batch(crate::archive::SCHEMA)?,
                4 => tx.execute_batch(crate::projects::SCHEMA)?,
                _ => {}
            }
            v += 1;
            tx.pragma_update(None, "user_version", v)?;
            tx.commit()?;
        }
        Ok(())
    }

    // ---- history -----------------------------------------------------------------

    pub fn history_visit(&mut self, url: &str, title: &str, ts: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO history(url, title, visits, last_visit) VALUES(?1, ?2, 1, ?3)
             ON CONFLICT(url) DO UPDATE SET visits = visits + 1, last_visit = ?3,
                title = CASE WHEN ?2 <> '' THEN ?2 ELSE title END",
            params![url, title, ts],
        )?;
        Ok(())
    }

    /// Updates the title of an already recorded URL (the title often arrives after the visit).
    pub fn history_set_title(&mut self, url: &str, title: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE history SET title = ?2 WHERE url = ?1 AND title <> ?2",
            params![url, title],
        )?;
        Ok(())
    }

    fn row_to_history(r: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryRow> {
        Ok(HistoryRow {
            id: r.get(0)?,
            url: r.get(1)?,
            title: r.get(2)?,
            visits: r.get(3)?,
            last_visit: r.get(4)?,
        })
    }

    pub fn history_recent(&self, limit: usize) -> Result<Vec<HistoryRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, url, title, visits, last_visit FROM history ORDER BY last_visit DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], Self::row_to_history)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Full-text prefix search over title and URL; falls back to recents for an empty query.
    pub fn history_search(&self, query: &str, limit: usize) -> Result<Vec<HistoryRow>> {
        let terms: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .map(|t| format!("\"{t}\"*"))
            .collect();
        if terms.is_empty() {
            return self.history_recent(limit);
        }
        let mut st = self.conn.prepare(
            "SELECT h.id, h.url, h.title, h.visits, h.last_visit FROM history_fts f
             JOIN history h ON h.id = f.rowid WHERE history_fts MATCH ?1
             ORDER BY h.visits DESC, h.last_visit DESC LIMIT ?2",
        )?;
        let rows = st.query_map(params![terms.join(" "), limit as i64], Self::row_to_history)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn history_top_sites(&self, limit: usize) -> Result<Vec<HistoryRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, url, title, visits, last_visit FROM history WHERE url NOT LIKE 'chrust://%'
             ORDER BY visits DESC, last_visit DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], Self::row_to_history)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn history_delete(&mut self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM history WHERE id = ?1", [id])?;
        self.scrub();
        Ok(())
    }

    /// Deletes everything visited at or after `since_ms` (0 = all). Returns the row count.
    pub fn history_delete_since(&mut self, since_ms: i64) -> Result<usize> {
        let n = if since_ms <= 0 {
            // tutto davvero: anche una riga con una data rovinata
            self.conn.execute("DELETE FROM history", [])?
        } else {
            self.conn
                .execute("DELETE FROM history WHERE last_visit >= ?1", [since_ms])?
        };
        self.scrub();
        Ok(n)
    }

    /// Cancella le visite di un periodo, o di un solo indirizzo fino a `to`.
    pub fn history_delete_between(
        &mut self,
        from: i64,
        to: i64,
        url: Option<&str>,
    ) -> Result<usize> {
        let n = self.conn.execute(
            "DELETE FROM history WHERE last_visit BETWEEN ?1 AND ?2 AND (?3 IS NULL OR url = ?3)",
            params![from, to, url],
        )?;
        self.scrub();
        Ok(n)
    }

    pub fn history_url(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT url FROM history WHERE id = ?1", [id], |r| r.get(0))
            .optional()?)
    }

    /// Origini (`schema://host:porta`) del sito presenti in cronologia.
    pub fn history_origins(&self, site: &str) -> Result<Vec<String>> {
        let mut out = std::collections::BTreeSet::new();
        let mut st = self
            .conn
            .prepare_cached("SELECT url FROM history WHERE instr(url, ?1) > 0")?;
        let mut rows = st.query([site])?;
        while let Some(r) = rows.next()? {
            let url: String = r.get(0)?;
            let Some((scheme, rest)) = url.split_once("://") else {
                continue;
            };
            let place = rest.split(['/', '?', '#']).next().unwrap_or("");
            let host = place.split(':').next().unwrap_or("");
            let mine = host == site || host.strip_suffix(site).is_some_and(|h| h.ends_with('.'));
            if mine && matches!(scheme, "http" | "https") && out.len() < 200 {
                out.insert(format!("{scheme}://{place}"));
            }
        }
        Ok(out.into_iter().collect())
    }

    /// Il sito (dominio registrabile) era gia' stato visitato prima di `before`?
    pub fn history_knows(&self, site: &str, before: i64) -> Result<bool> {
        if site.is_empty() {
            return Ok(false);
        }
        // l'host finisce con `site`: `//site` o `.site`, seguito da porta, percorso o fine
        let mut st = self.conn.prepare_cached(
            "SELECT url FROM history WHERE instr(url, ?1) > 0 AND (last_visit < ?2 OR visits > 2)",
        )?;
        let mut rows = st.query(params![site, before])?;
        while let Some(r) = rows.next()? {
            let url: String = r.get(0)?;
            let host = url.split_once("://").map_or("", |(_, u)| {
                u.split(['/', '?', '#', ':']).next().unwrap_or("")
            });
            if host == site || host.strip_suffix(site).is_some_and(|h| h.ends_with('.')) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn history_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))?)
    }

    pub fn import_history(&mut self, items: &[ImportedVisit]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        {
            let mut st = tx.prepare(
                "INSERT INTO history(url, title, visits, last_visit) VALUES(?1, ?2, ?3, ?4)
                 ON CONFLICT(url) DO UPDATE SET visits = visits + excluded.visits,
                    last_visit = MAX(last_visit, excluded.last_visit)",
            )?;
            for it in items {
                st.execute(params![
                    it.url,
                    it.title,
                    it.visits.max(1),
                    it.last_visit_ms
                ])?;
                n += 1;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    // ---- bookmarks -----------------------------------------------------------------

    fn row_to_bookmark(r: &rusqlite::Row<'_>) -> rusqlite::Result<BookmarkRow> {
        Ok(BookmarkRow {
            uuid: r.get(0)?,
            parent: r.get(1)?,
            title: r.get(2)?,
            url: r.get(3)?,
            position: r.get(4)?,
            updated_at: r.get(5)?,
            deleted: r.get::<_, i64>(6)? != 0,
        })
    }

    const BM_COLS: &'static str = "uuid, parent, title, url, position, updated_at, deleted";

    /// Live (not deleted) bookmarks and folders, ordered by folder then position.
    pub fn bookmarks(&self) -> Result<Vec<BookmarkRow>> {
        let sql = format!(
            "SELECT {} FROM bookmarks WHERE deleted = 0 ORDER BY parent IS NOT NULL, parent, position, title",
            Self::BM_COLS
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map([], Self::row_to_bookmark)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Every record including tombstones (sync).
    pub fn bookmarks_all(&self) -> Result<Vec<BookmarkRow>> {
        let sql = format!("SELECT {} FROM bookmarks", Self::BM_COLS);
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map([], Self::row_to_bookmark)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn bookmark_for_url(&self, url: &str) -> Result<Option<BookmarkRow>> {
        let sql = format!(
            "SELECT {} FROM bookmarks WHERE url = ?1 AND deleted = 0 LIMIT 1",
            Self::BM_COLS
        );
        Ok(self
            .conn
            .query_row(&sql, [url], Self::row_to_bookmark)
            .optional()?)
    }

    fn next_position(&self, parent: Option<&str>) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM bookmarks WHERE parent IS ?1 AND deleted = 0",
            [parent],
            |r| r.get(0),
        )?)
    }

    pub fn bookmark_add(
        &mut self,
        title: &str,
        url: Option<&str>,
        parent: Option<&str>,
    ) -> Result<String> {
        let uuid = new_uuid();
        let pos = self.next_position(parent)?;
        self.conn.execute(
            "INSERT INTO bookmarks(uuid, parent, title, url, position, updated_at, deleted) VALUES(?1,?2,?3,?4,?5,?6,0)",
            params![uuid, parent, title, url, pos, now_ms()],
        )?;
        Ok(uuid)
    }

    /// Soft delete (tombstone) of a bookmark or a folder with its contents.
    pub fn bookmark_remove(&mut self, uuid: &str) -> Result<()> {
        let now = now_ms();
        let tx = self.conn.transaction()?;
        let mut pending = vec![uuid.to_string()];
        while let Some(id) = pending.pop() {
            tx.execute(
                "UPDATE bookmarks SET deleted = 1, updated_at = ?2 WHERE uuid = ?1",
                params![id, now],
            )?;
            let mut st =
                tx.prepare("SELECT uuid FROM bookmarks WHERE parent = ?1 AND deleted = 0")?;
            let kids: Vec<String> = st
                .query_map([&id], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?;
            pending.extend(kids);
        }
        tx.commit()?;
        Ok(())
    }

    pub fn bookmark_rename(&mut self, uuid: &str, title: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE bookmarks SET title = ?2, updated_at = ?3 WHERE uuid = ?1",
            params![uuid, title, now_ms()],
        )?;
        Ok(())
    }

    pub fn bookmark_move(&mut self, uuid: &str, parent: Option<&str>, position: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE bookmarks SET parent = ?2, position = ?3, updated_at = ?4 WHERE uuid = ?1",
            params![uuid, parent, position, now_ms()],
        )?;
        Ok(())
    }

    /// Finds or creates the nested folders of `path` and returns the last folder uuid.
    fn ensure_folder_path(&mut self, path: &[String]) -> Result<Option<String>> {
        let mut parent: Option<String> = None;
        for name in path {
            let existing: Option<String> = self
                .conn
                .query_row(
                    "SELECT uuid FROM bookmarks WHERE parent IS ?1 AND title = ?2 AND url IS NULL AND deleted = 0",
                    params![parent, name],
                    |r| r.get(0),
                )
                .optional()?;
            parent = Some(match existing {
                Some(u) => u,
                None => self.bookmark_add(name, None, parent.as_deref())?,
            });
        }
        Ok(parent)
    }

    /// Imports bookmarks keeping the folder structure; skips URLs already present in the folder.
    pub fn import_bookmarks(&mut self, items: &[ImportedBookmark]) -> Result<usize> {
        let mut n = 0;
        for it in items {
            let parent = self.ensure_folder_path(&it.folder)?;
            let dup: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM bookmarks WHERE parent IS ?1 AND url = ?2 AND deleted = 0)",
                params![parent, it.url],
                |r| r.get(0),
            )?;
            if !dup {
                self.bookmark_add(&it.title, Some(&it.url), parent.as_deref())?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// Replaces/creates a record coming from another device if it is newer (last writer wins).
    pub fn bookmark_upsert_if_newer(&mut self, b: &BookmarkRow) -> Result<bool> {
        let local: Option<i64> = self
            .conn
            .query_row(
                "SELECT updated_at FROM bookmarks WHERE uuid = ?1",
                [&b.uuid],
                |r| r.get(0),
            )
            .optional()?;
        if local.is_some_and(|l| l >= b.updated_at) {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO bookmarks(uuid, parent, title, url, position, updated_at, deleted) VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(uuid) DO UPDATE SET parent=?2, title=?3, url=?4, position=?5, updated_at=?6, deleted=?7",
            params![b.uuid, b.parent, b.title, b.url, b.position, b.updated_at, b.deleted as i64],
        )?;
        Ok(true)
    }

    // ---- downloads ------------------------------------------------------------------

    pub fn download_add(&mut self, url: &str, path: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO downloads(url, path, state, started_at) VALUES(?1, ?2, 'progress', ?3)",
            params![url, path, now_ms()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The user chose another destination ("Salva con nome") for an in-progress download.
    pub fn download_set_path(&mut self, old: &str, new: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE downloads SET path = ?2
             WHERE id = (SELECT id FROM downloads WHERE path = ?1 AND state = 'progress'
                         ORDER BY id DESC LIMIT 1)",
            params![old, new],
        )?;
        Ok(())
    }

    /// Closes an in-progress download of `url`: the row with the same final `path` when known
    /// (paths are unique per session), otherwise the oldest in-progress row of that URL.
    pub fn download_finish(&mut self, url: &str, state: &str, path: Option<&str>) -> Result<()> {
        let by_path = match path {
            Some(p) => self.conn.execute(
                "UPDATE downloads SET state = ?2
                 WHERE id = (SELECT id FROM downloads WHERE path = ?1 AND state = 'progress'
                             ORDER BY id DESC LIMIT 1)",
                params![p, state],
            )?,
            None => 0,
        };
        if by_path == 0 {
            self.conn.execute(
                "UPDATE downloads SET state = ?2, path = COALESCE(?3, path)
                 WHERE id = (SELECT id FROM downloads WHERE url = ?1 AND state = 'progress'
                             ORDER BY id ASC LIMIT 1)",
                params![url, state, path],
            )?;
        }
        Ok(())
    }

    /// Downloads left "in progress" by a previous run (crash, forced exit) can never finish:
    /// marks them as interrupted so they can be cleared from the list.
    pub fn downloads_mark_interrupted(&mut self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE downloads SET state = 'failed' WHERE state = 'progress'",
            [],
        )?)
    }

    pub fn downloads(&self, limit: usize) -> Result<Vec<DownloadRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, url, path, state, started_at FROM downloads ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], |r| {
            Ok(DownloadRow {
                id: r.get(0)?,
                url: r.get(1)?,
                path: r.get(2)?,
                state: r.get(3)?,
                started_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn downloads_clear(&mut self) -> Result<()> {
        self.conn
            .execute("DELETE FROM downloads WHERE state <> 'progress'", [])?;
        self.scrub();
        Ok(())
    }

    // ---- zoom, permissions, key/value ---------------------------------------------------

    pub fn zoom_set(&mut self, host: &str, zoom: f64) -> Result<()> {
        if (zoom - 1.0).abs() < 1e-6 {
            self.conn
                .execute("DELETE FROM site_zoom WHERE host = ?1", [host])?;
        } else {
            self.conn.execute(
                "INSERT INTO site_zoom(host, zoom, updated_at) VALUES(?1, ?2, ?3)
                 ON CONFLICT(host) DO UPDATE SET zoom = ?2, updated_at = ?3",
                params![host, zoom, now_ms()],
            )?;
        }
        Ok(())
    }

    /// Visite con `last_visit >= since_ms`, per la sincronizzazione.
    pub fn history_since(&self, since_ms: i64) -> Result<Vec<HistoryRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, url, title, visits, last_visit FROM history
             WHERE last_visit >= ?1 AND url NOT LIKE 'chrust://%'",
        )?;
        let rows = st.query_map([since_ms], Self::row_to_history)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Unione senza gonfiare i contatori: tiene il massimo di visite e l'ultima visita.
    pub fn history_merge(&mut self, items: &[ImportedVisit]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare(
                "INSERT INTO history(url, title, visits, last_visit) VALUES(?1, ?2, ?3, ?4)
                 ON CONFLICT(url) DO UPDATE SET
                    title = CASE WHEN excluded.last_visit > last_visit AND excluded.title <> ''
                                 THEN excluded.title ELSE title END,
                    visits = MAX(visits, excluded.visits),
                    last_visit = MAX(last_visit, excluded.last_visit)",
            )?;
            for it in items {
                st.execute(params![
                    it.url,
                    it.title,
                    it.visits.max(1),
                    it.last_visit_ms
                ])?;
            }
        }
        tx.commit()?;
        Ok(items.len())
    }

    /// (origine, tipo, stato, aggiornato il)
    pub fn permissions_all(&self) -> Result<Vec<(String, String, String, i64)>> {
        let mut st = self
            .conn
            .prepare("SELECT origin, kind, state, updated_at FROM permissions")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn permission_upsert_if_newer(
        &mut self,
        origin: &str,
        kind: &str,
        state: &str,
        updated_at: i64,
    ) -> Result<bool> {
        let local: Option<i64> = self
            .conn
            .query_row(
                "SELECT updated_at FROM permissions WHERE origin = ?1 AND kind = ?2",
                [origin, kind],
                |r| r.get(0),
            )
            .optional()?;
        if local.is_some_and(|l| l >= updated_at) {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO permissions(origin, kind, state, updated_at) VALUES(?1,?2,?3,?4)
             ON CONFLICT(origin, kind) DO UPDATE SET state = ?3, updated_at = ?4",
            params![origin, kind, state, updated_at],
        )?;
        Ok(true)
    }

    pub fn zoom_all(&self) -> Result<Vec<(String, f64)>> {
        let mut st = self.conn.prepare("SELECT host, zoom FROM site_zoom")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn zoom_get(&self, host: &str) -> Result<Option<f64>> {
        Ok(self
            .conn
            .query_row("SELECT zoom FROM site_zoom WHERE host = ?1", [host], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn permission_set(&mut self, origin: &str, kind: &str, state: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO permissions(origin, kind, state, updated_at) VALUES(?1,?2,?3,?4)
             ON CONFLICT(origin, kind) DO UPDATE SET state = ?3, updated_at = ?4",
            params![origin, kind, state, now_ms()],
        )?;
        Ok(())
    }

    pub fn permission_get(&self, origin: &str, kind: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT state FROM permissions WHERE origin = ?1 AND kind = ?2",
                params![origin, kind],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn kv_set(&mut self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO kv(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    /// Chiavi con un valore non vuoto che iniziano con `prefix`.
    pub fn kv_keys(&self, prefix: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT key FROM kv WHERE substr(key, 1, length(?1)) = ?1 AND value <> '' ORDER BY key",
        )?;
        let rows = st.query_map([prefix], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn kv_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        Db::open_in_memory().unwrap()
    }

    #[test]
    fn migrations_set_version() {
        assert_eq!(db().schema_version().unwrap(), SCHEMA_VERSION);
    }

    /// Cio' che si cancella non resta leggibile nel file: ne' nella tabella, ne' nell'indice
    /// di ricerca, ne' nel registro delle scritture.
    #[test]
    fn deleted_history_does_not_survive_in_the_file() {
        let dir = std::env::temp_dir().join(format!("chrust-db-wipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("Chrust.db");
        let found = |word: &[u8]| {
            ["Chrust.db", "Chrust.db-wal"].iter().any(|f| {
                std::fs::read(dir.join(f))
                    .unwrap_or_default()
                    .windows(word.len())
                    .any(|w| w == word)
            })
        };
        let mut d = Db::open(&p).unwrap();
        for i in 0..40 {
            d.history_visit(&format!("https://altro{i}.example/"), "pagina", i)
                .unwrap();
        }
        d.history_visit("https://segretissimo.example/", "riservatona", 100)
            .unwrap();
        d.history_visit("https://unasola.example/", "singolarina", 200)
            .unwrap();
        d.scrub();
        assert!(found(b"segretissimo") && found(b"singolarina"));
        // una riga sola, con il database ancora aperto
        let id = d.history_recent(1).unwrap()[0].id;
        d.history_delete(id).unwrap();
        assert!(!found(b"singolarina") && !found(b"unasola"));
        assert!(found(b"segretissimo"));
        d.history_delete_since(0).unwrap();
        assert!(!found(b"segretissimo") && !found(b"riservatona"));
        drop(d);
        assert!(!found(b"segretissimo") && !found(b"riservatona"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_visits_and_fts_search() {
        let mut d = db();
        d.history_visit(
            "https://www.rust-lang.org/",
            "Rust Programming Language",
            1000,
        )
        .unwrap();
        d.history_visit("https://www.rust-lang.org/", "", 2000)
            .unwrap();
        d.history_visit("https://news.example.com/a", "Notizie del giorno", 1500)
            .unwrap();
        let r = d.history_recent(10).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].visits, 2);
        assert_eq!(r[0].title, "Rust Programming Language");
        assert_eq!(d.history_search("rust prog", 10).unwrap().len(), 1);
        assert_eq!(
            d.history_search("notiz", 10).unwrap()[0].url,
            "https://news.example.com/a"
        );
        assert_eq!(d.history_search("example.com", 10).unwrap().len(), 1);
        assert!(d.history_search("inesistente", 10).unwrap().is_empty());
        d.history_set_title("https://news.example.com/a", "Titolo nuovo")
            .unwrap();
        assert_eq!(d.history_search("nuovo", 10).unwrap().len(), 1);
    }

    #[test]
    fn a_site_is_known_only_from_earlier_visits() {
        let mut db = Db::open_in_memory().unwrap();
        db.history_visit("https://www.banca.example/a", "A", 100)
            .unwrap();
        db.history_visit("https://altro.example/?u=falsa.example", "B", 100)
            .unwrap();
        db.history_visit("https://falsa.example/login", "C", 900)
            .unwrap();
        assert!(db.history_knows("banca.example", 500).unwrap());
        // citato in un altro indirizzo, o visitato solo adesso: non e' conosciuto
        assert!(!db.history_knows("falsa.example", 500).unwrap());
        assert!(!db.history_knows("anca.example", 500).unwrap());
        assert!(!db.history_knows("", 500).unwrap());
        db.history_visit("http://m.banca.example:8080/x", "D", 5)
            .unwrap();
        assert_eq!(
            db.history_origins("banca.example").unwrap(),
            ["http://m.banca.example:8080", "https://www.banca.example"]
        );
        assert_eq!(
            db.history_origins("falsa.example").unwrap(),
            ["https://falsa.example"]
        );
    }

    #[test]
    fn history_delete_ranges() {
        let mut d = db();
        d.history_visit("https://a.test/", "A", 100).unwrap();
        d.history_visit("https://b.test/", "B", 5000).unwrap();
        assert_eq!(d.history_delete_since(1000).unwrap(), 1);
        assert_eq!(d.history_count().unwrap(), 1);
        let id = d.history_recent(1).unwrap()[0].id;
        d.history_delete(id).unwrap();
        assert_eq!(d.history_count().unwrap(), 0);
        assert!(d.history_search("A", 5).unwrap().is_empty());
    }

    #[test]
    fn kv_keys_by_prefix() {
        let mut db = Db::open_in_memory().unwrap();
        for (k, v) in [
            ("google.a.refresh", "x"),
            ("google.b.refresh", ""),
            ("altro", "x"),
        ] {
            db.kv_set(k, v).unwrap();
        }
        assert_eq!(db.kv_keys("google.").unwrap(), ["google.a.refresh"]);
    }

    #[test]
    fn history_delete_by_period_or_address() {
        let mut db = Db::open_in_memory().unwrap();
        for (u, t) in [("https://a", 10), ("https://b", 20), ("https://c", 30)] {
            db.history_visit(u, "", t).unwrap();
        }
        assert_eq!(
            db.history_delete_between(0, 30, Some("https://a")).unwrap(),
            1
        );
        assert_eq!(db.history_delete_between(0, 25, None).unwrap(), 1);
        let left = db.history_recent(10).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(
            db.history_url(left[0].id).unwrap().as_deref(),
            Some("https://c")
        );
    }

    #[test]
    fn bookmarks_tree_and_tombstones() {
        let mut d = db();
        let f = d.bookmark_add("Lavoro", None, None).unwrap();
        let b = d
            .bookmark_add("Rust", Some("https://rust-lang.org"), Some(&f))
            .unwrap();
        d.bookmark_add("Root", Some("https://root.test"), None)
            .unwrap();
        assert_eq!(d.bookmarks().unwrap().len(), 3);
        assert!(
            d.bookmark_for_url("https://rust-lang.org")
                .unwrap()
                .is_some()
        );
        d.bookmark_remove(&f).unwrap();
        assert_eq!(d.bookmarks().unwrap().len(), 1);
        let all = d.bookmarks_all().unwrap();
        assert!(all.iter().find(|x| x.uuid == b).unwrap().deleted);
    }

    #[test]
    fn import_creates_folders_and_skips_duplicates() {
        let mut d = db();
        let items = vec![
            ImportedBookmark {
                folder: vec!["Barra".into(), "Dev".into()],
                title: "Rust".into(),
                url: "https://rust-lang.org".into(),
            },
            ImportedBookmark {
                folder: vec!["Barra".into()],
                title: "Home".into(),
                url: "https://home.test".into(),
            },
        ];
        assert_eq!(d.import_bookmarks(&items).unwrap(), 2);
        assert_eq!(d.import_bookmarks(&items).unwrap(), 0);
        let all = d.bookmarks().unwrap();
        assert_eq!(all.iter().filter(|b| b.url.is_none()).count(), 2);
    }

    #[test]
    fn last_writer_wins() {
        let mut d = db();
        let id = d
            .bookmark_add("Vecchio", Some("https://x.test"), None)
            .unwrap();
        let mut remote = d.bookmarks().unwrap()[0].clone();
        remote.title = "Nuovo".into();
        remote.updated_at += 10;
        assert!(d.bookmark_upsert_if_newer(&remote).unwrap());
        remote.title = "Ancora piu vecchio".into();
        remote.updated_at -= 100;
        assert!(!d.bookmark_upsert_if_newer(&remote).unwrap());
        assert_eq!(d.bookmarks().unwrap()[0].title, "Nuovo");
        assert_eq!(d.bookmarks().unwrap()[0].uuid, id);
    }

    #[test]
    fn same_url_downloads_close_the_right_row() {
        let mut d = db();
        let u = "https://x.test/f.zip";
        d.download_add(u, "C:/f.zip").unwrap();
        d.download_add(u, "C:/f (1).zip").unwrap();
        // il secondo finisce per primo: si chiude la sua riga (per percorso)
        d.download_finish(u, "done", Some("C:/f (1).zip")).unwrap();
        let rows = d.downloads(10).unwrap();
        let state = |p: &str| rows.iter().find(|r| r.path == p).unwrap().state.clone();
        assert_eq!(state("C:/f (1).zip"), "done");
        assert_eq!(state("C:/f.zip"), "progress");
        // fallimento senza percorso: la riga piu' vecchia ancora in corso
        d.download_finish(u, "cancelled", None).unwrap();
        assert_eq!(d.downloads(10).unwrap()[1].state, "cancelled");
        // orfani di un avvio precedente
        d.download_add("https://y.test/g", "C:/g").unwrap();
        assert_eq!(d.downloads_mark_interrupted().unwrap(), 1);
        d.downloads_clear().unwrap();
        assert!(d.downloads(10).unwrap().is_empty());
    }

    #[test]
    fn save_as_moves_the_in_progress_row() {
        let mut d = db();
        let u = "https://x.test/sfondo.jpg";
        d.download_add(u, "C:/Download/sfondo.jpg").unwrap();
        d.download_set_path("C:/Download/sfondo.jpg", "D:/Immagini/mare.jpg")
            .unwrap();
        // la fine riportata da WebView2 con il nuovo percorso chiude la stessa riga
        d.download_finish(u, "done", Some("D:/Immagini/mare.jpg"))
            .unwrap();
        let rows = d.downloads(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, "D:/Immagini/mare.jpg");
        assert_eq!(rows[0].state, "done");
    }

    #[test]
    fn downloads_zoom_permissions_kv() {
        let mut d = db();
        d.download_add("https://x.test/f.zip", "C:/f.zip").unwrap();
        d.download_finish("https://x.test/f.zip", "done", None)
            .unwrap();
        assert_eq!(d.downloads(10).unwrap()[0].state, "done");
        d.downloads_clear().unwrap();
        assert!(d.downloads(10).unwrap().is_empty());
        d.zoom_set("a.test", 1.5).unwrap();
        assert_eq!(d.zoom_get("a.test").unwrap(), Some(1.5));
        d.zoom_set("a.test", 1.0).unwrap();
        assert_eq!(d.zoom_get("a.test").unwrap(), None);
        d.permission_set("https://a.test", "camera", "allow")
            .unwrap();
        assert_eq!(
            d.permission_get("https://a.test", "camera")
                .unwrap()
                .as_deref(),
            Some("allow")
        );
        d.kv_set("k", "v").unwrap();
        assert_eq!(d.kv_get("k").unwrap().as_deref(), Some("v"));
    }

    #[test]
    fn actor_roundtrip() {
        let s = crate::Storage::open_in_memory().unwrap();
        s.exec(|d| {
            let _ = d.history_visit("https://a.test/", "A", 1);
        });
        let n = s.query(|d| d.history_count().unwrap_or(-1)).unwrap();
        assert_eq!(n, 1);
    }
}
