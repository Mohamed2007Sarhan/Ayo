//! Lore Web: entities, facts and relationships with source attribution, linkable to memories.
use super::{looks_sensitive, Database};
use crate::{AyoError, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity { pub id: String, pub name: String, pub kind: String, pub description: String, pub created_at: i64, pub updated_at: i64 }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fact { pub id: String, pub entity_id: String, pub text: String, pub source: Option<String>, pub memory_id: Option<String>, pub created_at: i64 }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Relation { pub id: String, pub src: String, pub dst: String, pub relation: String, pub source: Option<String>, pub created_at: i64 }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityDetail { pub entity: Entity, pub facts: Vec<Fact>, pub relations: Vec<Relation> }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoreNode { pub id: String, pub name: String, pub kind: String, pub fact_count: i64 }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LoreGraph { pub nodes: Vec<LoreNode>, pub edges: Vec<Relation> }

fn clean(s: &str, what: &str, max: usize) -> Result<String> {
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() { return Err(AyoError::InvalidInput(format!("{what} is empty"))); }
    if t.chars().count() > max { return Err(AyoError::InvalidInput(format!("{what} is longer than {max} characters"))); }
    Ok(t)
}
fn nid() -> String { uuid::Uuid::new_v4().to_string() }
fn ent_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Entity> { Ok(Entity { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, description: r.get(3)?, created_at: r.get(4)?, updated_at: r.get(5)? }) }
const E: &str = "id,name,kind,description,created_at,updated_at";

impl Database {
    /// Create or find (case-insensitive name + kind). Returns (entity, created).
    pub fn upsert_entity(&self, name: &str, kind: &str, description: &str) -> Result<(Entity, bool)> {
        let name = clean(name, "name", 120)?;
        let kind = clean(if kind.trim().is_empty() { "concept" } else { kind }, "kind", 40)?.to_lowercase();
        let now = self.now();
        {
            let c = self.conn();
            if let Some(e) = c.query_row(&format!("SELECT {E} FROM lore_entities WHERE name=?1 AND kind=?2"), params![name, kind], ent_row).optional()? {
                if e.description.is_empty() && !description.trim().is_empty() {
                    c.execute("UPDATE lore_entities SET description=?1, updated_at=?2 WHERE id=?3", params![description.trim(), now, e.id])?;
                }
                drop(c);
                return Ok((self.get_entity(&e.id)?.unwrap(), false));
            }
            let id = nid();
            c.execute("INSERT INTO lore_entities(id,name,kind,description,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?5)", params![id, name, kind, description.trim(), now])?;
        }
        let e = self.conn().query_row(&format!("SELECT {E} FROM lore_entities WHERE name=?1 AND kind=?2"), params![name, kind], ent_row)?;
        Ok((e, true))
    }
    pub fn get_entity(&self, id: &str) -> Result<Option<Entity>> {
        Ok(self.conn().query_row(&format!("SELECT {E} FROM lore_entities WHERE id=?1"), [id], ent_row).optional()?)
    }
    pub fn update_entity(&self, id: &str, name: &str, kind: &str, description: &str) -> Result<Entity> {
        let (name, kind) = (clean(name, "name", 120)?, clean(kind, "kind", 40)?.to_lowercase());
        let n = self.conn().execute("UPDATE lore_entities SET name=?1, kind=?2, description=?3, updated_at=?4 WHERE id=?5", params![name, kind, description.trim(), self.now(), id])
            .map_err(|e| AyoError::InvalidInput(format!("cannot update entity (duplicate name/kind?): {e}")))?;
        if n == 0 { return Err(AyoError::InvalidInput("entity not found".into())); }
        self.get_entity(id)?.ok_or_else(|| AyoError::Database("entity vanished".into()))
    }
    pub fn delete_entity(&self, id: &str) -> Result<bool> { Ok(self.conn().execute("DELETE FROM lore_entities WHERE id=?1", [id])? > 0) }

    pub fn add_fact(&self, entity_id: &str, text: &str, source: Option<&str>, memory_id: Option<&str>) -> Result<Fact> {
        let text = clean(text, "fact", 1000)?;
        if looks_sensitive(&text) { return Err(AyoError::NotApproved("this fact looks sensitive (credentials, financial or health data) and is not stored in Lore Web".into())); }
        let (id, now) = (nid(), self.now());
        self.conn().execute("INSERT INTO lore_facts(id,entity_id,text,source,memory_id,created_at) VALUES(?1,?2,?3,?4,?5,?6)", params![id, entity_id, text, source, memory_id, now])
            .map_err(|e| AyoError::InvalidInput(format!("cannot add fact: {e}")))?;
        Ok(Fact { id, entity_id: entity_id.into(), text, source: source.map(Into::into), memory_id: memory_id.map(Into::into), created_at: now })
    }
    pub fn delete_fact(&self, id: &str) -> Result<bool> { Ok(self.conn().execute("DELETE FROM lore_facts WHERE id=?1", [id])? > 0) }

    pub fn add_relation(&self, src: &str, dst: &str, relation: &str, source: Option<&str>) -> Result<Relation> {
        let relation = clean(relation, "relation", 60)?.to_lowercase();
        if src == dst { return Err(AyoError::InvalidInput("an entity cannot be related to itself".into())); }
        let (id, now) = (nid(), self.now());
        self.conn().execute("INSERT OR IGNORE INTO lore_relations(id,src,dst,relation,source,created_at) VALUES(?1,?2,?3,?4,?5,?6)", params![id, src, dst, relation, source, now])
            .map_err(|e| AyoError::InvalidInput(format!("cannot add relation: {e}")))?;
        let c = self.conn();
        Ok(c.query_row("SELECT id,src,dst,relation,source,created_at FROM lore_relations WHERE src=?1 AND dst=?2 AND relation=?3", params![src, dst, relation],
            |r| Ok(Relation { id: r.get(0)?, src: r.get(1)?, dst: r.get(2)?, relation: r.get(3)?, source: r.get(4)?, created_at: r.get(5)? }))?)
    }
    pub fn delete_relation(&self, id: &str) -> Result<bool> { Ok(self.conn().execute("DELETE FROM lore_relations WHERE id=?1", [id])? > 0) }

    pub fn entity_detail(&self, id: &str) -> Result<Option<EntityDetail>> {
        let Some(entity) = self.get_entity(id)? else { return Ok(None) };
        let c = self.conn();
        let mut st = c.prepare("SELECT id,entity_id,text,source,memory_id,created_at FROM lore_facts WHERE entity_id=?1 ORDER BY created_at, rowid")?;
        let facts = st.query_map([id], |r| Ok(Fact { id: r.get(0)?, entity_id: r.get(1)?, text: r.get(2)?, source: r.get(3)?, memory_id: r.get(4)?, created_at: r.get(5)? }))?.collect::<std::result::Result<Vec<_>, _>>()?;
        let mut st = c.prepare("SELECT id,src,dst,relation,source,created_at FROM lore_relations WHERE src=?1 OR dst=?1 ORDER BY created_at")?;
        let relations = st.query_map([id], |r| Ok(Relation { id: r.get(0)?, src: r.get(1)?, dst: r.get(2)?, relation: r.get(3)?, source: r.get(4)?, created_at: r.get(5)? }))?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(Some(EntityDetail { entity, facts, relations }))
    }

    /// The real stored graph (no decoration): every entity and relation.
    pub fn lore_graph(&self) -> Result<LoreGraph> {
        let c = self.conn();
        let mut st = c.prepare("SELECT e.id,e.name,e.kind,(SELECT COUNT(*) FROM lore_facts f WHERE f.entity_id=e.id) FROM lore_entities e ORDER BY e.created_at, e.rowid")?;
        let nodes = st.query_map([], |r| Ok(LoreNode { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, fact_count: r.get(3)? }))?.collect::<std::result::Result<Vec<_>, _>>()?;
        let mut st = c.prepare("SELECT id,src,dst,relation,source,created_at FROM lore_relations ORDER BY created_at, rowid")?;
        let edges = st.query_map([], |r| Ok(Relation { id: r.get(0)?, src: r.get(1)?, dst: r.get(2)?, relation: r.get(3)?, source: r.get(4)?, created_at: r.get(5)? }))?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(LoreGraph { nodes, edges })
    }

    /// Search entity names/descriptions and fact text.
    pub fn lore_search(&self, q: &str, limit: usize) -> Result<Vec<Entity>> {
        let t = q.trim();
        if t.is_empty() { return Ok(vec![]); }
        let like = format!("%{}%", t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let c = self.conn();
        let mut st = c.prepare(&format!("SELECT {E} FROM lore_entities WHERE name LIKE ?1 ESCAPE '\\' OR description LIKE ?1 ESCAPE '\\' OR id IN (SELECT entity_id FROM lore_facts WHERE text LIKE ?1 ESCAPE '\\') ORDER BY name LIMIT ?2"))?;
        let rows = st.query_map(params![like, limit as i64], ent_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

/// Knowledge extracted from text (by the model or any other source), validated before storing.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct Extraction {
    #[serde(default)] pub entities: Vec<ExEntity>,
    #[serde(default)] pub facts: Vec<ExFact>,
    #[serde(default)] pub relations: Vec<ExRelation>,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ExEntity { pub name: String, #[serde(default)] pub kind: String, #[serde(default)] pub description: String }
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ExFact { pub entity: String, pub text: String }
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ExRelation { pub from: String, pub to: String, pub relation: String }
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApplyReport { pub entities: usize, pub facts: usize, pub relations: usize, pub skipped: usize }

/// Parse the model's JSON reply, tolerating markdown fences and surrounding prose.
pub fn parse_extraction(reply: &str) -> Result<Extraction> {
    let (a, b) = (reply.find('{'), reply.rfind('}'));
    let (Some(a), Some(b)) = (a, b) else { return Err(AyoError::Protocol("no JSON object in the model reply".into())) };
    if b < a { return Err(AyoError::Protocol("malformed JSON in the model reply".into())); }
    serde_json::from_str(&reply[a..=b]).map_err(|e| AyoError::Protocol(format!("extraction JSON did not match the expected shape: {e}")))
}

impl Database {
    /// Store an extraction with source attribution. Sensitive facts and invalid items are skipped, never stored.
    pub fn apply_extraction(&self, ex: &Extraction, source: &str) -> Result<ApplyReport> {
        let mut rep = ApplyReport::default();
        let mut ids = std::collections::HashMap::<String, String>::new();
        let mut ensure = |db: &Database, name: &str, kind: &str, desc: &str, rep: &mut ApplyReport| -> Option<String> {
            let key = name.trim().to_lowercase();
            if let Some(id) = ids.get(&key) { return Some(id.clone()); }
            match db.upsert_entity(name, kind, desc) {
                Ok((e, created)) => { if created { rep.entities += 1; } ids.insert(key, e.id.clone()); Some(e.id) }
                Err(_) => { rep.skipped += 1; None }
            }
        };
        for e in &ex.entities { ensure(self, &e.name, &e.kind, &e.description, &mut rep); }
        for f in &ex.facts {
            match ensure(self, &f.entity, "", "", &mut rep) {
                Some(id) => match self.add_fact(&id, &f.text, Some(source), None) { Ok(_) => rep.facts += 1, Err(_) => rep.skipped += 1 },
                None => rep.skipped += 1,
            }
        }
        for r in &ex.relations {
            if r.from.trim().eq_ignore_ascii_case(r.to.trim()) { rep.skipped += 1; continue; } // no orphan entities from invalid relations
            let (a, b) = (ensure(self, &r.from, "", "", &mut rep), ensure(self, &r.to, "", "", &mut rep));
            match (a, b) { (Some(a), Some(b)) => match self.add_relation(&a, &b, &r.relation, Some(source)) { Ok(_) => rep.relations += 1, Err(_) => rep.skipped += 1 }, _ => rep.skipped += 1 }
        }
        Ok(rep)
    }
}
