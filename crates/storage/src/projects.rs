//! Progetti: schede, note Markdown ed elenco di segnalibri, download e pagine archiviate.

use crate::{Db, Result, now_ms};
use rusqlite::params;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectRow {
    pub id: String,
    pub name: String,
    /// Schede (JSON) com'erano l'ultima volta che il progetto era aperto.
    pub tabs: String,
    /// Cartella dell'ultima esportazione.
    pub folder: String,
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectNote {
    pub id: String,
    pub title: String,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectItem {
    /// `segnalibro`, `download` o `archivio`.
    pub kind: String,
    /// Indirizzo, percorso o identificativo della pagina archiviata.
    pub target: String,
    pub title: String,
    pub at: i64,
}

pub(crate) const SCHEMA: &str = "CREATE TABLE projects(
        id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, tabs TEXT NOT NULL DEFAULT '',
        folder TEXT NOT NULL DEFAULT '', at INTEGER NOT NULL);
     CREATE TABLE project_notes(
        id TEXT PRIMARY KEY, project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
        title TEXT NOT NULL, text TEXT NOT NULL DEFAULT '', at INTEGER NOT NULL);
     CREATE INDEX project_notes_of ON project_notes(project);
     CREATE TABLE project_items(
        project TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE, kind TEXT NOT NULL,
        target TEXT NOT NULL, title TEXT NOT NULL, at INTEGER NOT NULL,
        PRIMARY KEY(project, kind, target));";

impl Db {
    pub fn projects(&self) -> Result<Vec<ProjectRow>> {
        let mut st = self
            .conn
            .prepare_cached("SELECT id, name, tabs, folder, at FROM projects ORDER BY name")?;
        let rows = st.query_map([], |r| {
            Ok(ProjectRow {
                id: r.get(0)?,
                name: r.get(1)?,
                tabs: r.get(2)?,
                folder: r.get(3)?,
                at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Crea il progetto o ne aggiorna nome, schede e cartella.
    pub fn project_save(&mut self, p: &ProjectRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO projects(id, name, tabs, folder, at) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(id) DO UPDATE SET name = ?2, tabs = ?3, folder = ?4, at = ?5",
            params![p.id, p.name, p.tabs, p.folder, p.at],
        )?;
        Ok(())
    }

    /// Elimina il progetto con note ed elenco; segnalibri, file e pagine archiviate restano.
    pub fn project_delete(&mut self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM projects WHERE id = ?1", [id])?;
        self.scrub();
        Ok(())
    }

    pub fn project_notes(&self, project: &str) -> Result<Vec<ProjectNote>> {
        let mut st = self.conn.prepare_cached(
            "SELECT id, title, text, at FROM project_notes WHERE project = ?1 ORDER BY title COLLATE NOCASE, id",
        )?;
        let rows = st.query_map([project], |r| {
            Ok(ProjectNote {
                id: r.get(0)?,
                title: r.get(1)?,
                text: r.get(2)?,
                at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn project_note_save(&mut self, project: &str, n: &ProjectNote) -> Result<()> {
        self.conn.execute(
            "INSERT INTO project_notes(id, project, title, text, at) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(id) DO UPDATE SET title = ?3, text = ?4, at = ?5",
            params![n.id, project, n.title, n.text, n.at],
        )?;
        Ok(())
    }

    pub fn project_note_delete(&mut self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM project_notes WHERE id = ?1", [id])?;
        self.scrub();
        Ok(())
    }

    /// Dal piu' recente.
    pub fn project_items(&self, project: &str) -> Result<Vec<ProjectItem>> {
        let mut st = self.conn.prepare_cached(
            "SELECT kind, target, title, at FROM project_items WHERE project = ?1 ORDER BY at DESC, target",
        )?;
        let rows = st.query_map([project], |r| {
            Ok(ProjectItem {
                kind: r.get(0)?,
                target: r.get(1)?,
                title: r.get(2)?,
                at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn project_item_add(
        &mut self,
        project: &str,
        kind: &str,
        target: &str,
        title: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO project_items(project, kind, target, title, at) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(project, kind, target) DO UPDATE SET title = ?4",
            params![project, kind, target, title, now_ms()],
        )?;
        Ok(())
    }

    pub fn project_item_remove(&mut self, project: &str, kind: &str, target: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM project_items WHERE project = ?1 AND kind = ?2 AND target = ?3",
            params![project, kind, target],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_keeps_everything_and_leaves_nothing_behind() {
        let mut db = Db::open_in_memory().unwrap();
        let mut p = ProjectRow {
            id: "p1".into(),
            name: "Tesi".into(),
            tabs: "{}".into(),
            folder: String::new(),
            at: 1,
        };
        db.project_save(&p).unwrap();
        // lo stesso nome, anche con maiuscole diverse, non puo' indicare due progetti
        let twin = ProjectRow {
            id: "p2".into(),
            name: "TESI".into(),
            ..p.clone()
        };
        assert!(db.project_save(&twin).is_err());
        p.tabs = "{\"tabs\":[]}".into();
        db.project_save(&p).unwrap();
        assert_eq!(db.projects().unwrap(), [p]);
        let n = ProjectNote {
            id: "n1".into(),
            title: "Idee".into(),
            text: "# Uno".into(),
            at: 2,
        };
        db.project_note_save("p1", &n).unwrap();
        assert!(
            db.project_note_save(
                "sparito",
                &ProjectNote {
                    id: "n2".into(),
                    ..n.clone()
                }
            )
            .is_err()
        );
        db.project_item_add("p1", "segnalibro", "https://a.example/", "A")
            .unwrap();
        db.project_item_add("p1", "segnalibro", "https://a.example/", "Nuovo titolo")
            .unwrap();
        assert_eq!(db.project_items("p1").unwrap().len(), 1);
        assert_eq!(db.project_items("p1").unwrap()[0].title, "Nuovo titolo");
        db.project_delete("p1").unwrap();
        assert!(db.project_notes("p1").unwrap().is_empty());
        assert!(db.project_items("p1").unwrap().is_empty());
    }
}
