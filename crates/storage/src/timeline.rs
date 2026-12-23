//! Istantanee del browser (macchina del tempo): poche righe di JSON, solo quando cambia qualcosa.

use crate::Result;
use crate::db::{Db, now_ms};
use rusqlite::{OptionalExtension, params};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// Istantanee conservate in tutto.
const MAX_ROWS: usize = 400;

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineRow {
    pub id: i64,
    pub at: i64,
    /// "auto" | "restore" (stato prima di un ripristino, per annullarlo)
    pub kind: String,
    pub tabs: i64,
    pub windows: i64,
    pub summary: String,
}

/// Quali istantanee eliminare: tutte quelle di oggi restano, poi una all'ora per una settimana,
/// una al giorno per due mesi. `rows`: (id, ora) dalla piu' recente.
fn to_drop(rows: &[(i64, i64)], now: i64) -> Vec<i64> {
    let mut drop = Vec::new();
    let mut last_slot = None;
    let mut kept = 0usize;
    for (id, at) in rows {
        let age = now - at;
        let slot = match age {
            a if a < DAY => None,
            a if a < 7 * DAY => Some((0, at / HOUR)),
            a if a < 60 * DAY => Some((1, at / DAY)),
            _ => {
                drop.push(*id);
                continue;
            }
        };
        if (slot.is_some() && slot == last_slot) || kept >= MAX_ROWS {
            drop.push(*id);
            continue;
        }
        last_slot = slot;
        kept += 1;
    }
    drop
}

impl Db {
    pub fn timeline_add(
        &mut self,
        kind: &str,
        tabs: usize,
        windows: usize,
        summary: &str,
        body: &str,
    ) -> Result<i64> {
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO timeline(at, kind, tabs, windows, summary, body) VALUES(?1,?2,?3,?4,?5,?6)",
            params![now, kind, tabs as i64, windows as i64, summary, body],
        )?;
        let id = self.conn.last_insert_rowid();
        let rows: Vec<(i64, i64)> = {
            let mut st = self
                .conn
                .prepare("SELECT id, at FROM timeline ORDER BY at DESC, id DESC")?;
            let r = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            r.collect::<std::result::Result<_, _>>()?
        };
        for old in to_drop(&rows, now) {
            self.conn
                .execute("DELETE FROM timeline WHERE id = ?1", [old])?;
        }
        Ok(id)
    }

    /// Dalla piu' recente.
    pub fn timeline(&self) -> Result<Vec<TimelineRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, at, kind, tabs, windows, summary FROM timeline ORDER BY at DESC, id DESC",
        )?;
        let rows = st.query_map([], |r| {
            Ok(TimelineRow {
                id: r.get(0)?,
                at: r.get(1)?,
                kind: r.get(2)?,
                tabs: r.get(3)?,
                windows: r.get(4)?,
                summary: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn timeline_body(&self, id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT body FROM timeline WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn timeline_clear(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM timeline", [])?;
        self.scrub();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_snapshots_are_thinned_not_lost() {
        let now = 100 * DAY;
        // una ogni 10 minuti per 70 giorni, dalla piu' recente
        let rows: Vec<(i64, i64)> = (0..70 * 24 * 6).map(|i| (i, now - i * 600_000)).collect();
        let gone: std::collections::HashSet<i64> = to_drop(&rows, now).into_iter().collect();
        let left: Vec<i64> = rows
            .iter()
            .filter(|r| !gone.contains(&r.0))
            .map(|r| now - r.1)
            .collect();
        assert!(left.len() <= MAX_ROWS);
        assert_eq!(left.iter().filter(|a| **a < DAY).count(), 144);
        let week = left.iter().filter(|a| **a >= DAY && **a < 7 * DAY).count();
        assert!((143..=146).contains(&week), "{week}");
        assert!(left.iter().any(|a| *a > 50 * DAY));
        assert!(left.iter().all(|a| *a < 60 * DAY));
    }

    #[test]
    fn snapshots_roundtrip() {
        let mut d = Db::open_in_memory().unwrap();
        let a = d
            .timeline_add("auto", 3, 1, "3 schede", "{\"a\":1}")
            .unwrap();
        let b = d.timeline_add("restore", 1, 0, "1 scheda", "{}").unwrap();
        let list = d.timeline().unwrap();
        assert_eq!(list.iter().map(|r| r.id).collect::<Vec<_>>(), [b, a]);
        assert_eq!((list[1].tabs, list[1].windows), (3, 1));
        assert_eq!(d.timeline_body(a).unwrap().as_deref(), Some("{\"a\":1}"));
        assert!(d.timeline_body(999).unwrap().is_none());
        d.timeline_clear().unwrap();
        assert!(d.timeline().unwrap().is_empty());
    }
}
