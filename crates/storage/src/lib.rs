//! SQLite storage (WAL, FTS5, versioned migrations) with a worker-thread actor.
#![forbid(unsafe_code)]

mod actor;
mod archive;
mod copy;
mod db;
mod memory;
mod projects;
mod repair;
mod timeline;

pub use actor::Storage;
pub use archive::{ArchiveDoc, ArchiveRow};
pub use copy::{copy_database, restore_database};
pub use db::{BookmarkRow, Db, DownloadRow, HistoryRow, ImportedBookmark, ImportedVisit, now_ms};
pub use memory::{Memory, MemoryHit, MemoryStats};
pub use projects::{ProjectItem, ProjectNote, ProjectRow};
pub use repair::{database_ok, database_rows, forget_missing, salvage};
pub use timeline::TimelineRow;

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
