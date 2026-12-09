//! Persistence policy layer: enforces incognito mode and sensitive-memory confirmation
//! on top of the raw `Database`. UI/agent code should go through this, not `Database` directly.
use super::{memory::*, Database};
use crate::{AyoError, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct Persistence {
    db: Arc<Database>,
    incognito: AtomicBool,
}

impl Persistence {
    /// Incognito always starts off (it never survives a restart).
    pub fn new(db: Arc<Database>) -> Self { Self { db, incognito: AtomicBool::new(false) } }
    pub fn db(&self) -> &Arc<Database> { &self.db }
    pub fn set_incognito(&self, on: bool) { self.incognito.store(on, Ordering::SeqCst); }
    pub fn is_incognito(&self) -> bool { self.incognito.load(Ordering::SeqCst) }

    /// Save a memory. Refused in incognito; sensitive-looking content needs `user_confirmed`.
    pub fn save_memory(&self, new: NewMemory, user_confirmed: bool) -> Result<SaveOutcome> {
        if self.is_incognito() { return Err(AyoError::PermissionDenied("incognito mode is on: new memories are not saved".into())); }
        if looks_sensitive(&new.content) && !user_confirmed {
            return Err(AyoError::NotApproved("this memory looks sensitive (credentials, financial or health data); confirm to store it".into()));
        }
        self.db.save_memory(new)
    }

    /// Start a conversation; `None` in incognito (nothing is persisted).
    pub fn start_conversation(&self, title: Option<&str>) -> Result<Option<String>> {
        if self.is_incognito() { return Ok(None); }
        self.db.create_conversation(title).map(Some)
    }

    /// Persist a message; returns `false` (and stores nothing) in incognito or without a conversation.
    pub fn record_message(&self, conversation_id: Option<&str>, role: &str, content: &str, reasoning: Option<&str>) -> Result<bool> {
        match (self.is_incognito(), conversation_id) {
            (false, Some(id)) => { self.db.append_message(id, role, content, reasoning)?; Ok(true) }
            _ => Ok(false),
        }
    }

    /// Memory context for a prompt. Still readable in incognito (reading is not retention),
    /// but usage counters are not updated.
    pub fn prompt_context(&self, query: &str, max_chars: usize) -> Result<String> {
        let (text, ids) = self.db.context_for_prompt(query, max_chars)?;
        if !self.is_incognito() { self.db.touch_memories(&ids)?; }
        Ok(text)
    }
}
