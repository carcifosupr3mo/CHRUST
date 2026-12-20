//! Actor: the SQLite connection lives on one worker thread; callers send closures.

use crate::db::Db;
use crate::{Result, StorageError};
use crossbeam_channel::{Sender, unbounded};
use std::path::Path;

type Job = Box<dyn FnOnce(&mut Db) + Send>;

#[derive(Clone)]
pub struct Storage {
    tx: Sender<Job>,
}

impl Storage {
    /// Opens the database on a dedicated thread.
    pub fn open(path: &Path) -> Result<Self> {
        let db = Db::open(path)?;
        Self::spawn(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::spawn(Db::open_in_memory()?)
    }

    fn spawn(mut db: Db) -> Result<Self> {
        let (tx, rx) = unbounded::<Job>();
        std::thread::Builder::new()
            .name("storage".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(&mut db);
                }
            })
            .map_err(StorageError::Io)?;
        Ok(Self { tx })
    }

    /// Fire and forget.
    pub fn exec(&self, f: impl FnOnce(&mut Db) + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
    }

    /// Runs `f` on the worker; `done` is called on the worker with the result.
    pub fn query_async<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Db) -> T + Send + 'static,
        done: impl FnOnce(T) + Send + 'static,
    ) {
        let _ = self.tx.send(Box::new(move |db| done(f(db))));
    }

    /// Blocking round trip (tests, shutdown paths).
    pub fn query<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Db) -> T + Send + 'static,
    ) -> Result<T> {
        let (rtx, rrx) = crossbeam_channel::bounded(1);
        self.tx
            .send(Box::new(move |db| {
                let _ = rtx.send(f(db));
            }))
            .map_err(|_| StorageError::Stopped)?;
        rrx.recv().map_err(|_| StorageError::Stopped)
    }
}
