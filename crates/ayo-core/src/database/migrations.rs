//! Versioned schema migrations tracked with `PRAGMA user_version`.
//! Each migration runs in its own transaction; a failure leaves the DB at the previous version.
use crate::{AyoError, Result};
use rusqlite::Connection;

const V1: &str = r#"
CREATE TABLE memories (
    rid              INTEGER PRIMARY KEY AUTOINCREMENT,
    id               TEXT NOT NULL UNIQUE,
    category         TEXT NOT NULL CHECK (category IN ('core','recent','active','archive')),
    content          TEXT NOT NULL,
    content_hash     TEXT NOT NULL UNIQUE,
    tags             TEXT NOT NULL DEFAULT '[]',
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    last_accessed_at INTEGER,
    access_count     INTEGER NOT NULL DEFAULT 0,
    expires_at       INTEGER
);
CREATE INDEX idx_memories_category ON memories(category, updated_at DESC);

CREATE VIRTUAL TABLE memories_fts USING fts5(
    content, tags, content='memories', content_rowid='rid', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER memories_ai AFTER INSERT ON memories BEGIN
    INSERT INTO memories_fts(rowid, content, tags) VALUES (new.rid, new.content, new.tags);
END;
CREATE TRIGGER memories_ad AFTER DELETE ON memories BEGIN
    INSERT INTO memories_fts(memories_fts, rowid, content, tags) VALUES ('delete', old.rid, old.content, old.tags);
END;
CREATE TRIGGER memories_au AFTER UPDATE OF content, tags ON memories BEGIN
    INSERT INTO memories_fts(memories_fts, rowid, content, tags) VALUES ('delete', old.rid, old.content, old.tags);
    INSERT INTO memories_fts(rowid, content, tags) VALUES (new.rid, new.content, new.tags);
END;

CREATE TABLE memory_links (
    src        TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    dst        TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    relation   TEXT NOT NULL DEFAULT 'related',
    created_at INTEGER NOT NULL,
    PRIMARY KEY (src, dst, relation),
    CHECK (src <> dst)
);

CREATE TABLE conversations (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE messages (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    role            TEXT NOT NULL,
    content         TEXT NOT NULL,
    reasoning       TEXT,
    created_at      INTEGER NOT NULL
);
CREATE INDEX idx_messages_conv ON messages(conversation_id, id);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

const V2: &str = r#"
ALTER TABLE memories ADD COLUMN sensitive INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memories ADD COLUMN source TEXT;
CREATE INDEX idx_memories_expires ON memories(expires_at) WHERE expires_at IS NOT NULL;
"#;


const V3: &str = r#"
CREATE TABLE notes (
    id TEXT PRIMARY KEY, title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', folder TEXT NOT NULL DEFAULT '',
    pinned INTEGER NOT NULL DEFAULT 0, project TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
CREATE TABLE tasks (
    id TEXT PRIMARY KEY, title TEXT NOT NULL, notes TEXT NOT NULL DEFAULT '', priority INTEGER NOT NULL DEFAULT 1 CHECK (priority BETWEEN 0 AND 3),
    due_at INTEGER, done_at INTEGER, project TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
CREATE INDEX idx_tasks_due ON tasks(done_at, due_at);
CREATE TABLE reminders (
    id TEXT PRIMARY KEY, title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', due_at INTEGER NOT NULL,
    recur TEXT NOT NULL DEFAULT 'none' CHECK (recur IN ('none','daily','weekly','monthly')),
    task_id TEXT REFERENCES tasks(id) ON DELETE SET NULL, enabled INTEGER NOT NULL DEFAULT 1, fired_at INTEGER, created_at INTEGER NOT NULL
);
CREATE INDEX idx_reminders_due ON reminders(enabled, due_at);
CREATE TABLE outputs (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, path TEXT NOT NULL, task_id TEXT, summary TEXT, created_at INTEGER NOT NULL
);

CREATE TABLE lore_entities (
    id TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE, kind TEXT NOT NULL DEFAULT 'concept', description TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, UNIQUE(name, kind)
);
CREATE TABLE lore_facts (
    id TEXT PRIMARY KEY, entity_id TEXT NOT NULL REFERENCES lore_entities(id) ON DELETE CASCADE, text TEXT NOT NULL,
    source TEXT, memory_id TEXT REFERENCES memories(id) ON DELETE SET NULL, created_at INTEGER NOT NULL
);
CREATE TABLE lore_relations (
    id TEXT PRIMARY KEY, src TEXT NOT NULL REFERENCES lore_entities(id) ON DELETE CASCADE, dst TEXT NOT NULL REFERENCES lore_entities(id) ON DELETE CASCADE,
    relation TEXT NOT NULL, source TEXT, created_at INTEGER NOT NULL, UNIQUE(src, dst, relation), CHECK (src <> dst)
);

CREATE TABLE workflows (
    id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, description TEXT NOT NULL DEFAULT '', steps TEXT NOT NULL,
    confirm_each INTEGER NOT NULL DEFAULT 0, schedule TEXT, enabled INTEGER NOT NULL DEFAULT 1, learned INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
CREATE TABLE workflow_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT, workflow_id TEXT NOT NULL REFERENCES workflows(id) ON DELETE CASCADE,
    started_at INTEGER NOT NULL, finished_at INTEGER, status TEXT NOT NULL, log TEXT NOT NULL DEFAULT ''
);

CREATE TABLE translations (
    id INTEGER PRIMARY KEY AUTOINCREMENT, src_lang TEXT NOT NULL, dst_lang TEXT NOT NULL, source TEXT NOT NULL, result TEXT NOT NULL,
    domain TEXT NOT NULL DEFAULT 'general', created_at INTEGER NOT NULL
);
"#;

pub const MIGRATIONS: &[&str] = &[V1, V2, V3];

pub fn current_version(conn: &Connection) -> Result<usize> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    Ok(v as usize)
}

/// Apply migrations until the schema is at `target` (used by tests to simulate old databases).
pub fn migrate_to(conn: &mut Connection, target: usize) -> Result<()> {
    let cur = current_version(conn)?;
    if cur > MIGRATIONS.len() {
        return Err(AyoError::Database(format!(
            "database schema v{cur} is newer than this app supports (v{}). Update the app; refusing to modify it.",
            MIGRATIONS.len()
        )));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().take(target.min(MIGRATIONS.len())).skip(cur) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql).map_err(|e| AyoError::Database(format!("migration v{} failed: {e}", i + 1)))?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn migrate(conn: &mut Connection) -> Result<()> {
    migrate_to(conn, MIGRATIONS.len())
}
