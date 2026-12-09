use super::Database;
use crate::{AyoError, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversationSummary { pub id: String, pub title: String, pub created_at: i64, pub updated_at: i64, pub message_count: i64 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredMessage { pub id: i64, pub role: String, pub content: String, pub reasoning: Option<String>, pub created_at: i64 }

fn title_from(text: &str) -> String {
    let t: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { "New conversation".into() } else if t.chars().count() > 60 { t.chars().take(59).collect::<String>() + "…" } else { t }
}

impl Database {
    pub fn create_conversation(&self, title: Option<&str>) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = self.now();
        self.conn().execute("INSERT INTO conversations(id,title,created_at,updated_at) VALUES(?1,?2,?3,?3)", params![id, title_from(title.unwrap_or("")), now])?;
        Ok(id)
    }

    pub fn append_message(&self, conversation_id: &str, role: &str, content: &str, reasoning: Option<&str>) -> Result<i64> {
        if !matches!(role, "user" | "assistant" | "system" | "tool") { return Err(AyoError::InvalidInput(format!("invalid role '{role}'"))); }
        let now = self.now();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("INSERT INTO messages(conversation_id,role,content,reasoning,created_at) VALUES(?1,?2,?3,?4,?5)", params![conversation_id, role, content, reasoning, now])
            .map_err(|e| AyoError::InvalidInput(format!("cannot append message: {e}")))?;
        let id = tx.last_insert_rowid();
        // First user message names an untitled conversation.
        tx.execute("UPDATE conversations SET updated_at=?1, title=CASE WHEN title='New conversation' AND ?2='user' THEN ?3 ELSE title END WHERE id=?4",
            params![now, role, title_from(content), conversation_id])?;
        tx.commit()?;
        Ok(id)
    }

    pub fn list_conversations(&self, limit: usize) -> Result<Vec<ConversationSummary>> {
        let conn = self.conn();
        let mut st = conn.prepare("SELECT c.id, c.title, c.created_at, c.updated_at, (SELECT COUNT(*) FROM messages m WHERE m.conversation_id=c.id) FROM conversations c ORDER BY c.updated_at DESC, c.rowid DESC LIMIT ?1")?;
        let rows = st.query_map([limit as i64], |r| Ok(ConversationSummary { id: r.get(0)?, title: r.get(1)?, created_at: r.get(2)?, updated_at: r.get(3)?, message_count: r.get(4)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn conversation_messages(&self, conversation_id: &str) -> Result<Vec<StoredMessage>> {
        let conn = self.conn();
        let mut st = conn.prepare("SELECT id, role, content, reasoning, created_at FROM messages WHERE conversation_id=?1 ORDER BY id")?;
        let rows = st.query_map([conversation_id], |r| Ok(StoredMessage { id: r.get(0)?, role: r.get(1)?, content: r.get(2)?, reasoning: r.get(3)?, created_at: r.get(4)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn rename_conversation(&self, id: &str, title: &str) -> Result<bool> {
        Ok(self.conn().execute("UPDATE conversations SET title=?1 WHERE id=?2", params![title_from(title), id])? > 0)
    }

    pub fn delete_conversation(&self, id: &str) -> Result<bool> {
        Ok(self.conn().execute("DELETE FROM conversations WHERE id=?1", [id])? > 0)
    }

    pub fn conversation_exists(&self, id: &str) -> Result<bool> {
        Ok(self.conn().query_row("SELECT 1 FROM conversations WHERE id=?1", [id], |_| Ok(())).optional()?.is_some())
    }
}
