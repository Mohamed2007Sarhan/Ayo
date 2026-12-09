//! Workspace: notes, tasks, reminders and saved outputs, all in the local SQLite database.
use super::Database;
use crate::timeutil::{add_month, DAY};
use crate::{AyoError, Result};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

fn esc_like(q: &str) -> String { format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")) }
fn new_id() -> String { uuid::Uuid::new_v4().to_string() }
fn need(s: &str, what: &str, max: usize) -> Result<String> {
    let t = s.trim();
    if t.is_empty() { return Err(AyoError::InvalidInput(format!("{what} is empty"))); }
    if t.chars().count() > max { return Err(AyoError::InvalidInput(format!("{what} is longer than {max} characters"))); }
    Ok(t.to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note { pub id: String, pub title: String, pub body: String, pub folder: String, pub pinned: bool, pub project: Option<String>, pub created_at: i64, pub updated_at: i64 }
#[derive(Debug, Clone, Default, Deserialize)]
pub struct NotePatch { pub title: Option<String>, pub body: Option<String>, pub folder: Option<String>, pub pinned: Option<bool>, pub project: Option<Option<String>> }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task { pub id: String, pub title: String, pub notes: String, pub priority: i64, pub due_at: Option<i64>, pub done_at: Option<i64>, pub project: Option<String>, pub created_at: i64, pub updated_at: i64 }
#[derive(Debug, Clone, Default, Deserialize)]
pub struct NewTask { pub title: String, #[serde(default)] pub notes: String, #[serde(default = "mid")] pub priority: i64, pub due_at: Option<i64>, pub project: Option<String> }
fn mid() -> i64 { 1 }
#[derive(Debug, Clone, Default, Deserialize)]
pub struct TaskFilter { #[serde(default)] pub include_done: bool, pub project: Option<String>, pub search: Option<String> }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reminder { pub id: String, pub title: String, pub body: String, pub due_at: i64, pub recur: String, pub task_id: Option<String>, pub enabled: bool, pub fired_at: Option<i64>, pub created_at: i64 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Output { pub id: String, pub name: String, pub kind: String, pub path: String, pub task_id: Option<String>, pub summary: Option<String>, pub created_at: i64 }

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchItem { pub kind: &'static str, pub id: String, pub title: String, pub snippet: String }

fn note_row(r: &Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note { id: r.get(0)?, title: r.get(1)?, body: r.get(2)?, folder: r.get(3)?, pinned: r.get::<_, i64>(4)? != 0, project: r.get(5)?, created_at: r.get(6)?, updated_at: r.get(7)? })
}
const NOTE_COLS: &str = "id,title,body,folder,pinned,project,created_at,updated_at";
fn task_row(r: &Row<'_>) -> rusqlite::Result<Task> {
    Ok(Task { id: r.get(0)?, title: r.get(1)?, notes: r.get(2)?, priority: r.get(3)?, due_at: r.get(4)?, done_at: r.get(5)?, project: r.get(6)?, created_at: r.get(7)?, updated_at: r.get(8)? })
}
const TASK_COLS: &str = "id,title,notes,priority,due_at,done_at,project,created_at,updated_at";
fn rem_row(r: &Row<'_>) -> rusqlite::Result<Reminder> {
    Ok(Reminder { id: r.get(0)?, title: r.get(1)?, body: r.get(2)?, due_at: r.get(3)?, recur: r.get(4)?, task_id: r.get(5)?, enabled: r.get::<_, i64>(6)? != 0, fired_at: r.get(7)?, created_at: r.get(8)? })
}
const REM_COLS: &str = "id,title,body,due_at,recur,task_id,enabled,fired_at,created_at";

impl Database {
    // ---------- notes ----------
    pub fn create_note(&self, title: &str, body: &str, folder: &str, project: Option<&str>) -> Result<Note> {
        let title = need(title, "title", 200)?;
        if body.chars().count() > 200_000 { return Err(AyoError::InvalidInput("note body is too long".into())); }
        let (id, now) = (new_id(), self.now());
        self.conn().execute("INSERT INTO notes(id,title,body,folder,project,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)", params![id, title, body, folder.trim(), project, now])?;
        self.get_note(&id)?.ok_or_else(|| AyoError::Database("note vanished".into()))
    }
    pub fn get_note(&self, id: &str) -> Result<Option<Note>> {
        Ok(self.conn().query_row(&format!("SELECT {NOTE_COLS} FROM notes WHERE id=?1"), [id], note_row).optional()?)
    }
    pub fn update_note(&self, id: &str, p: NotePatch) -> Result<Note> {
        let cur = self.get_note(id)?.ok_or_else(|| AyoError::InvalidInput("note not found".into()))?;
        let title = need(p.title.as_deref().unwrap_or(&cur.title), "title", 200)?;
        let body = p.body.unwrap_or(cur.body);
        let project = match p.project { Some(v) => v, None => cur.project };
        self.conn().execute("UPDATE notes SET title=?1, body=?2, folder=?3, pinned=?4, project=?5, updated_at=?6 WHERE id=?7",
            params![title, body, p.folder.as_deref().map(str::trim).unwrap_or(&cur.folder), p.pinned.unwrap_or(cur.pinned), project, self.now(), id])?;
        self.get_note(id)?.ok_or_else(|| AyoError::Database("note vanished".into()))
    }
    pub fn delete_note(&self, id: &str) -> Result<bool> { Ok(self.conn().execute("DELETE FROM notes WHERE id=?1", [id])? > 0) }
    /// Pinned first, then most recently updated.
    pub fn list_notes(&self, folder: Option<&str>, limit: usize) -> Result<Vec<Note>> {
        let c = self.conn();
        let mut st = c.prepare(&format!("SELECT {NOTE_COLS} FROM notes WHERE (?1 IS NULL OR folder=?1) ORDER BY pinned DESC, updated_at DESC LIMIT ?2"))?;
        let rows = st.query_map(params![folder, limit as i64], note_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn search_notes(&self, q: &str, limit: usize) -> Result<Vec<Note>> {
        if q.trim().is_empty() { return Ok(vec![]); }
        let c = self.conn();
        let mut st = c.prepare(&format!("SELECT {NOTE_COLS} FROM notes WHERE title LIKE ?1 ESCAPE '\\' OR body LIKE ?1 ESCAPE '\\' ORDER BY pinned DESC, updated_at DESC LIMIT ?2"))?;
        let rows = st.query_map(params![esc_like(q.trim()), limit as i64], note_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---------- tasks ----------
    pub fn create_task(&self, t: NewTask) -> Result<Task> {
        let title = need(&t.title, "title", 300)?;
        if !(0..=3).contains(&t.priority) { return Err(AyoError::InvalidInput("priority must be 0 (low) to 3 (urgent)".into())); }
        let (id, now) = (new_id(), self.now());
        self.conn().execute("INSERT INTO tasks(id,title,notes,priority,due_at,project,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?7)", params![id, title, t.notes, t.priority, t.due_at, t.project, now])?;
        self.get_task(&id)?.ok_or_else(|| AyoError::Database("task vanished".into()))
    }
    pub fn get_task(&self, id: &str) -> Result<Option<Task>> {
        Ok(self.conn().query_row(&format!("SELECT {TASK_COLS} FROM tasks WHERE id=?1"), [id], task_row).optional()?)
    }
    pub fn update_task(&self, id: &str, t: NewTask) -> Result<Task> {
        self.get_task(id)?.ok_or_else(|| AyoError::InvalidInput("task not found".into()))?;
        let title = need(&t.title, "title", 300)?;
        if !(0..=3).contains(&t.priority) { return Err(AyoError::InvalidInput("priority must be 0 to 3".into())); }
        self.conn().execute("UPDATE tasks SET title=?1, notes=?2, priority=?3, due_at=?4, project=?5, updated_at=?6 WHERE id=?7", params![title, t.notes, t.priority, t.due_at, t.project, self.now(), id])?;
        self.get_task(id)?.ok_or_else(|| AyoError::Database("task vanished".into()))
    }
    pub fn set_task_done(&self, id: &str, done: bool) -> Result<Task> {
        let now = self.now();
        let n = self.conn().execute("UPDATE tasks SET done_at=?1, updated_at=?2 WHERE id=?3", params![if done { Some(now) } else { None }, now, id])?;
        if n == 0 { return Err(AyoError::InvalidInput("task not found".into())); }
        self.get_task(id)?.ok_or_else(|| AyoError::Database("task vanished".into()))
    }
    pub fn delete_task(&self, id: &str) -> Result<bool> { Ok(self.conn().execute("DELETE FROM tasks WHERE id=?1", [id])? > 0) }
    /// Open tasks first; by priority (urgent first), then soonest due date (undated last).
    pub fn list_tasks(&self, f: &TaskFilter) -> Result<Vec<Task>> {
        let c = self.conn();
        let mut st = c.prepare(&format!(
            "SELECT {TASK_COLS} FROM tasks WHERE (?1 OR done_at IS NULL) AND (?2 IS NULL OR project=?2) AND (?3 IS NULL OR title LIKE ?3 ESCAPE '\\' OR notes LIKE ?3 ESCAPE '\\') \
             ORDER BY (done_at IS NOT NULL), priority DESC, (due_at IS NULL), due_at ASC, created_at ASC"))?;
        let like = f.search.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(esc_like);
        let rows = st.query_map(params![f.include_done, f.project, like], task_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    /// Open tasks that are overdue or due within `horizon_secs`.
    pub fn tasks_due_soon(&self, now: i64, horizon_secs: i64) -> Result<Vec<Task>> {
        let c = self.conn();
        let mut st = c.prepare(&format!("SELECT {TASK_COLS} FROM tasks WHERE done_at IS NULL AND due_at IS NOT NULL AND due_at <= ?1 ORDER BY due_at"))?;
        let rows = st.query_map([now + horizon_secs], task_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---------- reminders ----------
    pub fn create_reminder(&self, title: &str, body: &str, due_at: i64, recur: &str, task_id: Option<&str>) -> Result<Reminder> {
        let title = need(title, "title", 300)?;
        if !["none", "daily", "weekly", "monthly"].contains(&recur) { return Err(AyoError::InvalidInput("recur must be none, daily, weekly or monthly".into())); }
        let (id, now) = (new_id(), self.now());
        self.conn().execute("INSERT INTO reminders(id,title,body,due_at,recur,task_id,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![id, title, body, due_at, recur, task_id, now])
            .map_err(|e| AyoError::InvalidInput(format!("cannot create reminder: {e}")))?;
        self.get_reminder(&id)?.ok_or_else(|| AyoError::Database("reminder vanished".into()))
    }
    pub fn get_reminder(&self, id: &str) -> Result<Option<Reminder>> {
        Ok(self.conn().query_row(&format!("SELECT {REM_COLS} FROM reminders WHERE id=?1"), [id], rem_row).optional()?)
    }
    pub fn list_reminders(&self, include_disabled: bool) -> Result<Vec<Reminder>> {
        let c = self.conn();
        let mut st = c.prepare(&format!("SELECT {REM_COLS} FROM reminders WHERE (?1 OR enabled=1) ORDER BY due_at"))?;
        let rows = st.query_map([include_disabled], rem_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn delete_reminder(&self, id: &str) -> Result<bool> { Ok(self.conn().execute("DELETE FROM reminders WHERE id=?1", [id])? > 0) }
    pub fn due_reminders(&self, now: i64) -> Result<Vec<Reminder>> {
        let c = self.conn();
        let mut st = c.prepare(&format!("SELECT {REM_COLS} FROM reminders WHERE enabled=1 AND due_at<=?1 ORDER BY due_at"))?;
        let rows = st.query_map([now], rem_row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    /// Record that a reminder fired: one-shot reminders are disabled; recurring ones move to the next future occurrence
    /// (so a laptop that slept for a week fires once, not seven times).
    pub fn mark_reminder_fired(&self, id: &str, now: i64) -> Result<()> {
        let r = self.get_reminder(id)?.ok_or_else(|| AyoError::InvalidInput("reminder not found".into()))?;
        let mut next = r.due_at;
        let mut guard = 0;
        let step = |t: i64| match r.recur.as_str() { "daily" => t + DAY, "weekly" => t + 7 * DAY, "monthly" => add_month(t), _ => t };
        if r.recur != "none" { while next <= now && guard < 10_000 { next = step(next); guard += 1; } }
        let c = self.conn();
        if r.recur == "none" { c.execute("UPDATE reminders SET fired_at=?1, enabled=0 WHERE id=?2", params![now, id])?; }
        else { c.execute("UPDATE reminders SET fired_at=?1, due_at=?2 WHERE id=?3", params![now, next, id])?; }
        Ok(())
    }

    // ---------- outputs ----------
    pub fn record_output(&self, name: &str, kind: &str, path: &str, task_id: Option<&str>, summary: Option<&str>) -> Result<Output> {
        let (id, now) = (new_id(), self.now());
        let name = need(name, "name", 300)?;
        self.conn().execute("INSERT INTO outputs(id,name,kind,path,task_id,summary,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![id, name, kind, path, task_id, summary, now])?;
        Ok(Output { id, name, kind: kind.into(), path: path.into(), task_id: task_id.map(Into::into), summary: summary.map(Into::into), created_at: now })
    }
    pub fn list_outputs(&self, limit: usize) -> Result<Vec<Output>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT id,name,kind,path,task_id,summary,created_at FROM outputs ORDER BY created_at DESC, rowid DESC LIMIT ?1")?;
        let rows = st.query_map([limit as i64], |r| Ok(Output { id: r.get(0)?, name: r.get(1)?, kind: r.get(2)?, path: r.get(3)?, task_id: r.get(4)?, summary: r.get(5)?, created_at: r.get(6)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn delete_output_record(&self, id: &str) -> Result<bool> { Ok(self.conn().execute("DELETE FROM outputs WHERE id=?1", [id])? > 0) }

    // ---------- cross-workspace search ----------
    pub fn workspace_search(&self, q: &str, limit: usize) -> Result<Vec<SearchItem>> {
        if q.trim().is_empty() { return Ok(vec![]); }
        let snip = |s: &str| -> String { let t: String = s.split_whitespace().collect::<Vec<_>>().join(" "); if t.chars().count() > 120 { t.chars().take(119).collect::<String>() + "…" } else { t } };
        let mut out: Vec<SearchItem> = self.search_notes(q, limit)?.into_iter().map(|n| SearchItem { kind: "note", snippet: snip(&n.body), title: n.title, id: n.id }).collect();
        let tasks = self.list_tasks(&TaskFilter { include_done: true, project: None, search: Some(q.into()) })?;
        out.extend(tasks.into_iter().take(limit).map(|t| SearchItem { kind: "task", snippet: snip(&t.notes), title: t.title, id: t.id }));
        let like = esc_like(q.trim());
        if !q.trim().is_empty() {
            let c = self.conn();
            let mut st = c.prepare("SELECT id,name,COALESCE(summary,'') FROM outputs WHERE name LIKE ?1 ESCAPE '\\' OR summary LIKE ?1 ESCAPE '\\' LIMIT ?2")?;
            let rows = st.query_map(params![like, limit as i64], |r| Ok(SearchItem { kind: "output", id: r.get(0)?, title: r.get(1)?, snippet: r.get::<_, String>(2)? }))?;
            for r in rows { out.push(r?); }
        }
        Ok(out)
    }
}
