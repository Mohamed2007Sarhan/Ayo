//! Persistent memory: categories, dedupe, FTS5 search, expiry, links (Lore Web graph), export/import.
use super::Database;
use crate::{AyoError, Result};
use regex::Regex;
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

pub const MAX_CONTENT_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Category { Core, Recent, Active, Archive }

impl Category {
    pub fn as_str(&self) -> &'static str {
        match self { Category::Core => "core", Category::Recent => "recent", Category::Active => "active", Category::Archive => "archive" }
    }
    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s { "core" => Category::Core, "recent" => Category::Recent, "active" => Category::Active, "archive" => Category::Archive,
            o => return Err(AyoError::InvalidInput(format!("unknown memory category '{o}'"))) })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub id: String,
    pub category: Category,
    pub content: String,
    pub tags: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_accessed_at: Option<i64>,
    pub access_count: i64,
    pub expires_at: Option<i64>,
    pub sensitive: bool,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewMemory {
    pub category: Option<Category>,
    pub content: String,
    pub tags: Vec<String>,
    pub expires_at: Option<i64>,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryPatch {
    pub content: Option<String>,
    pub category: Option<Category>,
    pub tags: Option<Vec<String>>,
    /// `Some(None)` clears the expiry.
    pub expires_at: Option<Option<i64>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SaveOutcome { pub id: String, pub created: bool }

#[derive(Debug, Clone)]
pub struct SearchHit { pub memory: Memory, /// bm25 score, lower is better.
    pub score: f64 }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphNode { pub id: String, pub label: String, pub category: Category }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphEdge { pub src: String, pub dst: String, pub relation: String }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Graph { pub nodes: Vec<GraphNode>, pub edges: Vec<GraphEdge> }

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Export { version: u32, memories: Vec<Memory>, links: Vec<GraphEdge> }

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ImportReport { pub added: usize, pub skipped_duplicates: usize, pub links_added: usize }

const COLS: &str = "m.id, m.category, m.content, m.tags, m.created_at, m.updated_at, m.last_accessed_at, m.access_count, m.expires_at, m.sensitive, m.source";

fn row_to_memory(r: &Row<'_>) -> rusqlite::Result<Memory> {
    let cat: String = r.get(1)?;
    let tags: String = r.get(3)?;
    Ok(Memory {
        id: r.get(0)?,
        category: Category::parse(&cat).map_err(|e| rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))))?,
        content: r.get(2)?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
        created_at: r.get(4)?,
        updated_at: r.get(5)?,
        last_accessed_at: r.get(6)?,
        access_count: r.get(7)?,
        expires_at: r.get(8)?,
        sensitive: r.get::<_, i64>(9)? != 0,
        source: r.get(10)?,
    })
}

/// Dedupe key: case/whitespace/trailing-punctuation insensitive.
pub fn content_hash(content: &str) -> String {
    let norm = content.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let norm = norm.trim_end_matches(['.', '!', '?', ' ']);
    hex::encode(Sha256::digest(norm.as_bytes()))
}

fn validate(content: &str, tags: &[String]) -> Result<(String, Vec<String>)> {
    let content = content.trim();
    if content.is_empty() { return Err(AyoError::InvalidInput("memory content is empty".into())); }
    if content.chars().count() > MAX_CONTENT_CHARS { return Err(AyoError::InvalidInput(format!("memory is longer than {MAX_CONTENT_CHARS} characters"))); }
    if tags.len() > 16 { return Err(AyoError::InvalidInput("at most 16 tags per memory".into())); }
    let mut clean: Vec<String> = Vec::new();
    for t in tags {
        let t = t.trim().to_lowercase();
        if t.is_empty() { continue; }
        if t.chars().count() > 40 { return Err(AyoError::InvalidInput("tag longer than 40 characters".into())); }
        if !clean.contains(&t) { clean.push(t); }
    }
    Ok((content.to_string(), clean))
}

/// Heuristic: does this text look like it contains secrets or highly personal data?
pub fn looks_sensitive(text: &str) -> bool {
    static R: OnceLock<Vec<Regex>> = OnceLock::new();
    let rs = R.get_or_init(|| {
        [
            r"(?i)\b(password|passwd|passphrase|pin code|api[ _-]?key|secret key|private key|seed phrase|recovery code|2fa)\b",
            r"\b(?:\d[ -]?){13,19}\b",
            r"\b\d{3}-\d{2}-\d{4}\b",
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
            r"(?i)\b(iban|social security|credit card|bank account|medical|diagnos(?:is|ed)|prescription)\b",
            r"nvapi-[A-Za-z0-9_\-]{10,}|sk-[A-Za-z0-9_\-]{16,}",
        ].iter().map(|p| Regex::new(p).unwrap()).collect()
    });
    rs.iter().any(|r| r.is_match(text))
}

/// Heuristic extraction of statements worth remembering ("remember that…", "I prefer…").
/// Returns *candidates only*; nothing is stored without the caller's approval.
pub fn extract_candidates(text: &str) -> Vec<String> {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| Regex::new(r"(?i)^(?:please\s+)?(?:remember(?: that)?|note that|keep in mind(?: that)?|my name is|i (?:prefer|always|never|usually|use|work on|am working on|live in|like|hate)|call me)\b").unwrap());
    text.split(|c| c == '.' || c == '\n' || c == '!' || c == '?')
        .map(str::trim)
        .filter(|s| s.chars().count() >= 8 && re.is_match(s))
        .map(String::from)
        .collect()
}

fn fts_query(q: &str) -> Option<String> {
    const STOP: &[&str] = &["the","and","for","are","but","not","you","all","can","has","have","was","what","when","where","which","who","how","does","did","his","her","its","with","this","that","from","they","them","about","into","your","use"];
    let mut toks: Vec<String> = Vec::new();
    for w in q.split(|c: char| !c.is_alphanumeric()) {
        let w = w.to_lowercase();
        if w.chars().count() >= 2 && !STOP.contains(&w.as_str()) && !toks.contains(&w) { toks.push(w); }
        if toks.len() >= 12 { break; }
    }
    if toks.is_empty() { None } else { Some(toks.iter().map(|t| format!("\"{t}\"*")).collect::<Vec<_>>().join(" OR ")) }
}

impl Database {
    pub fn save_memory(&self, new: NewMemory) -> Result<SaveOutcome> {
        let (content, tags) = validate(&new.content, &new.tags)?;
        let hash = content_hash(&content);
        let now = self.now();
        let conn = self.conn();
        if let Some((id, existing_tags, cat)) = conn.query_row("SELECT id, tags, category FROM memories WHERE content_hash = ?1", [&hash],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).optional()? {
            // Duplicate: merge tags, refresh timestamp, never create a second row.
            let mut merged: Vec<String> = serde_json::from_str(&existing_tags).unwrap_or_default();
            for t in tags { if !merged.contains(&t) { merged.push(t); } }
            let promote = new.category == Some(Category::Core) && cat != "core";
            conn.execute("UPDATE memories SET tags=?1, updated_at=?2, category=CASE WHEN ?3 THEN 'core' ELSE category END WHERE id=?4",
                params![serde_json::to_string(&merged)?, now, promote, id])?;
            return Ok(SaveOutcome { id, created: false });
        }
        let id = uuid::Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO memories(id,category,content,content_hash,tags,created_at,updated_at,expires_at,sensitive,source) VALUES(?1,?2,?3,?4,?5,?6,?6,?7,?8,?9)",
            params![id, new.category.unwrap_or(Category::Recent).as_str(), content, hash, serde_json::to_string(&tags)?, now, new.expires_at, looks_sensitive(&content), new.source],
        )?;
        Ok(SaveOutcome { id, created: true })
    }

    pub fn get_memory(&self, id: &str) -> Result<Option<Memory>> {
        Ok(self.conn().query_row(&format!("SELECT {COLS} FROM memories m WHERE m.id = ?1"), [id], row_to_memory).optional()?)
    }

    pub fn update_memory(&self, id: &str, patch: MemoryPatch) -> Result<Memory> {
        let cur = self.get_memory(id)?.ok_or_else(|| AyoError::InvalidInput(format!("no memory with id {id}")))?;
        let (content, tags) = validate(patch.content.as_deref().unwrap_or(&cur.content), patch.tags.as_deref().unwrap_or(&cur.tags))?;
        let hash = content_hash(&content);
        let now = self.now();
        {
            let conn = self.conn();
            if let Some(other) = conn.query_row("SELECT id FROM memories WHERE content_hash=?1 AND id<>?2", params![hash, id], |r| r.get::<_, String>(0)).optional()? {
                return Err(AyoError::InvalidInput(format!("another memory ({other}) already has this content")));
            }
            let expires = match patch.expires_at { Some(v) => v, None => cur.expires_at };
            conn.execute(
                "UPDATE memories SET content=?1, content_hash=?2, tags=?3, category=?4, expires_at=?5, sensitive=?6, updated_at=?7 WHERE id=?8",
                params![content, hash, serde_json::to_string(&tags)?, patch.category.unwrap_or(cur.category).as_str(), expires, looks_sensitive(&content), now, id],
            )?;
        }
        self.get_memory(id)?.ok_or_else(|| AyoError::Database("memory vanished during update".into()))
    }

    pub fn delete_memory(&self, id: &str) -> Result<bool> {
        Ok(self.conn().execute("DELETE FROM memories WHERE id=?1", [id])? > 0)
    }

    pub fn list_memories(&self, category: Option<Category>, limit: usize) -> Result<Vec<Memory>> {
        let conn = self.conn();
        let now = self.now();
        let sql = format!("SELECT {COLS} FROM memories m WHERE (?1 IS NULL OR m.category=?1) AND (m.expires_at IS NULL OR m.expires_at > ?2) ORDER BY m.updated_at DESC, m.rid DESC LIMIT ?3");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params![category.map(|c| c.as_str()), now, limit as i64], row_to_memory)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Full-text search (BM25, prefix matching). Expired memories are excluded.
    pub fn search_memories(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let Some(q) = fts_query(query) else { return Ok(vec![]) };
        let now = self.now();
        let conn = self.conn();
        let sql = format!("SELECT {COLS}, bm25(memories_fts) AS score FROM memories_fts JOIN memories m ON m.rid = memories_fts.rowid \
             WHERE memories_fts MATCH ?1 AND (m.expires_at IS NULL OR m.expires_at > ?2) ORDER BY score LIMIT ?3");
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map(params![q, now, limit as i64], |r| Ok(SearchHit { memory: row_to_memory(r)?, score: r.get(11)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Record that memories were used (feeds ageing). Call after injecting them into a prompt.
    pub fn touch_memories(&self, ids: &[String]) -> Result<()> {
        let now = self.now();
        let conn = self.conn();
        for id in ids {
            conn.execute("UPDATE memories SET last_accessed_at=?1, access_count=access_count+1 WHERE id=?2", params![now, id])?;
        }
        Ok(())
    }

    /// Build a prompt-ready context block: all core memories + the best search hits, within a size budget.
    /// Sensitive memories are never injected automatically.
    pub fn context_for_prompt(&self, query: &str, max_chars: usize) -> Result<(String, Vec<String>)> {
        let mut picked: Vec<Memory> = self.list_memories(Some(Category::Core), 50)?.into_iter().filter(|m| !m.sensitive).collect();
        for h in self.search_memories(query, 8)? {
            if !h.memory.sensitive && !picked.iter().any(|m| m.id == h.memory.id) { picked.push(h.memory); }
        }
        let (mut out, mut ids) = (String::new(), vec![]);
        for m in picked {
            let line = format!("- {}\n", m.content);
            if out.chars().count() + line.chars().count() > max_chars { break; }
            out.push_str(&line);
            ids.push(m.id);
        }
        Ok((out, ids))
    }

    /// Delete expired memories; returns how many were removed.
    pub fn purge_expired(&self) -> Result<usize> {
        Ok(self.conn().execute("DELETE FROM memories WHERE expires_at IS NOT NULL AND expires_at <= ?1", [self.now()])?)
    }

    /// Move `recent` memories untouched for `older_than_secs` into the archive.
    pub fn archive_stale(&self, older_than_secs: i64) -> Result<usize> {
        let cutoff = self.now() - older_than_secs;
        Ok(self.conn().execute(
            "UPDATE memories SET category='archive' WHERE category='recent' AND COALESCE(last_accessed_at, updated_at) < ?1", [cutoff])?)
    }

    // ----- links / Lore Web -----

    pub fn link_memories(&self, a: &str, b: &str, relation: &str) -> Result<()> {
        if a == b { return Err(AyoError::InvalidInput("cannot link a memory to itself".into())); }
        let rel = relation.trim();
        let rel = if rel.is_empty() { "related" } else { rel };
        let (src, dst) = if a < b { (a, b) } else { (b, a) }; // undirected: store canonical order
        let conn = self.conn();
        conn.execute("INSERT OR IGNORE INTO memory_links(src,dst,relation,created_at) VALUES(?1,?2,?3,?4)", params![src, dst, rel, self.now()])
            .map_err(|e| AyoError::InvalidInput(format!("cannot link: {e}")))?;
        Ok(())
    }

    pub fn unlink_memories(&self, a: &str, b: &str) -> Result<usize> {
        let (src, dst) = if a < b { (a, b) } else { (b, a) };
        Ok(self.conn().execute("DELETE FROM memory_links WHERE src=?1 AND dst=?2", [src, dst])?)
    }

    pub fn graph(&self) -> Result<Graph> {
        let conn = self.conn();
        let now = self.now();
        let mut st = conn.prepare("SELECT id, content, category FROM memories WHERE expires_at IS NULL OR expires_at > ?1 ORDER BY rid")?;
        let nodes = st.query_map([now], |r| {
            let content: String = r.get(1)?;
            let cat: String = r.get(2)?;
            let label: String = if content.chars().count() > 48 { content.chars().take(47).collect::<String>() + "…" } else { content };
            Ok(GraphNode { id: r.get(0)?, label, category: Category::parse(&cat).unwrap_or(Category::Recent) })
        })?.collect::<std::result::Result<Vec<_>, _>>()?;
        let mut st = conn.prepare("SELECT src, dst, relation FROM memory_links")?;
        let edges = st.query_map([], |r| Ok(GraphEdge { src: r.get(0)?, dst: r.get(1)?, relation: r.get(2)? }))?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(Graph { nodes, edges })
    }

    // ----- export / import -----

    pub fn export_memories_json(&self) -> Result<String> {
        let memories = {
            let conn = self.conn();
            let mut st = conn.prepare(&format!("SELECT {COLS} FROM memories m ORDER BY m.rid"))?;
            let rows = st.query_map([], row_to_memory)?;
            rows.collect::<std::result::Result<Vec<_>, _>>()?
        };
        let links = self.graph()?.edges;
        Ok(serde_json::to_string_pretty(&Export { version: 1, memories, links })?)
    }

    pub fn import_memories_json(&self, json: &str) -> Result<ImportReport> {
        let ex: Export = serde_json::from_str(json).map_err(|e| AyoError::InvalidInput(format!("not a valid AYO memory export: {e}")))?;
        if ex.version != 1 { return Err(AyoError::InvalidInput(format!("unsupported export version {}", ex.version))); }
        let mut report = ImportReport::default();
        let mut idmap = std::collections::HashMap::new();
        for m in ex.memories {
            let hash = content_hash(&m.content);
            let existing: Option<String> = self.conn().query_row("SELECT id FROM memories WHERE content_hash=?1", [&hash], |r| r.get(0)).optional()?;
            if let Some(id) = existing { idmap.insert(m.id, id); report.skipped_duplicates += 1; continue; }
            let out = self.save_memory(NewMemory { category: Some(m.category), content: m.content, tags: m.tags, expires_at: m.expires_at, source: m.source })?;
            idmap.insert(m.id, out.id);
            report.added += 1;
        }
        for e in ex.links {
            if let (Some(a), Some(b)) = (idmap.get(&e.src), idmap.get(&e.dst)) {
                if self.link_memories(a, b, &e.relation).is_ok() { report.links_added += 1; }
            }
        }
        Ok(report)
    }
}
