pub mod conversations;
pub mod lore;
pub mod workspace;
pub mod memory;
pub mod migrations;
pub mod service;

pub use conversations::{ConversationSummary, StoredMessage};
pub use memory::*;
pub use lore::{ApplyReport, Entity, EntityDetail, Extraction, Fact, LoreGraph, Relation};
pub use workspace::{Note, NotePatch, NewTask, Output, Reminder, SearchItem, Task, TaskFilter};
pub use service::Persistence;

use crate::Result;
use rusqlite::Connection;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0))
}

/// SQLite database handle. Methods are synchronous; call from `spawn_blocking` in async code.
pub struct Database {
    conn: Mutex<Connection>,
    pub(crate) clock: Clock,
}

impl Database {
    fn init(mut conn: Connection, clock: Clock) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        migrations::migrate(&mut conn)?;
        Ok(Self { conn: Mutex::new(conn), clock })
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::init(conn, system_clock())
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, system_clock())
    }

    /// Test hook: deterministic clock.
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock must not brick the app; the connection itself is still valid.
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn now(&self) -> i64 { (self.clock)() }

    pub fn schema_version(&self) -> Result<usize> { migrations::current_version(&self.conn()) }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self.conn().query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [key, value])?;
        Ok(())
    }

    /// Permanently delete all user data (memories, links, conversations). Settings are kept.
    pub fn wipe_user_data(&self) -> Result<()> {
        let conn = self.conn();
        conn.execute_batch("DELETE FROM memory_links; DELETE FROM memories; DELETE FROM messages; DELETE FROM conversations;")?;
        conn.execute("INSERT INTO memories_fts(memories_fts) VALUES('rebuild')", [])?;
        Ok(())
    }
}
