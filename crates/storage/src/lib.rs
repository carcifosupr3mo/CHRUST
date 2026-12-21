//! SQLite storage (WAL, FTS5, versioned migrations) with a worker-thread actor.
#![forbid(unsafe_code)]

mod actor;
mod copy;
mod db;

pub use actor::Storage;
pub use copy::{copy_database, restore_database};
pub use db::{BookmarkRow, Db, DownloadRow, HistoryRow, ImportedBookmark, ImportedVisit, now_ms};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("storage worker stopped")]
    Stopped,
}

pub type Result<T> = std::result::Result<T, StorageError>;
