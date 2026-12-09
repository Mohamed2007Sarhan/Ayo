//! "Your Usual": user-defined workflows. Every step is an ordinary agent tool call, so workflows get exactly the same
//! validation, path policy, confirmation gate and audit as the agent. Includes scheduling and a pattern miner that proposes
//! workflows from repeated, user-authorised action sequences (never saved without approval; sensitive content is dropped).
use crate::agent::{ConfirmationGate, ConfirmationRequest, Risk, ToolExecutor};
use crate::database::{looks_sensitive, Database};
use crate::{AyoError, Result};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

pub const KNOWN_TOOLS: &[&str] = &["list_dir", "read_file", "search_files", "create_dir", "write_file", "move_path", "copy_path", "delete_path", "run_command", "open_app"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowStep {
    pub tool: String,
    pub args: Value,
    #[serde(default)] pub description: String,
    /// Failure recovery: keep going after this step fails (default: stop).
    #[serde(default)] pub continue_on_error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleKind { Daily, Weekly, Interval }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Schedule {
    pub kind: ScheduleKind,
    /// Minutes after local midnight (Daily/Weekly).
    pub time_min: Option<u32>,
    /// 0 = Monday … 6 = Sunday (Weekly).
    pub weekday: Option<u8>,
    pub every_minutes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: String, pub name: String, pub description: String, pub steps: Vec<WorkflowStep>,
    pub confirm_each: bool, pub schedule: Option<Schedule>, pub enabled: bool, pub learned: bool, pub created_at: i64, pub updated_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewWorkflow {
    pub name: String, #[serde(default)] pub description: String, pub steps: Vec<WorkflowStep>,
    #[serde(default)] pub confirm_each: bool, #[serde(default)] pub schedule: Option<Schedule>, #[serde(default = "yes")] pub enabled: bool, #[serde(default)] pub learned: bool,
}
fn yes() -> bool { true }

pub fn validate(w: &NewWorkflow) -> Result<()> {
    let n = w.name.trim();
    if n.is_empty() || n.chars().count() > 100 { return Err(AyoError::InvalidInput("workflow name must be 1-100 characters".into())); }
    if w.steps.is_empty() || w.steps.len() > 50 { return Err(AyoError::InvalidInput("a workflow needs 1-50 steps".into())); }
    for (i, s) in w.steps.iter().enumerate() {
        if !KNOWN_TOOLS.contains(&s.tool.as_str()) { return Err(AyoError::InvalidInput(format!("step {}: unknown tool '{}'", i + 1, s.tool.chars().take(40).collect::<String>()))); }
        if !s.args.is_object() { return Err(AyoError::InvalidInput(format!("step {}: arguments must be a JSON object", i + 1))); }
        if serde_json::to_string(&s.args)?.len() > 20_000 { return Err(AyoError::InvalidInput(format!("step {}: arguments are too large", i + 1))); }
    }
    if let Some(s) = &w.schedule {
        match s.kind {
            ScheduleKind::Daily | ScheduleKind::Weekly => { if s.time_min.map_or(true, |t| t >= 1440) { return Err(AyoError::InvalidInput("schedule needs a time of day".into())); } }
            ScheduleKind::Interval => { if s.every_minutes.map_or(true, |m| !(5..=10_080).contains(&m)) { return Err(AyoError::InvalidInput("interval must be 5 minutes to 7 days".into())); } }
        }
        if s.kind == ScheduleKind::Weekly && s.weekday.map_or(true, |d| d > 6) { return Err(AyoError::InvalidInput("weekly schedule needs a weekday 0-6".into())); }
    }
    Ok(())
}

fn row(r: &Row<'_>) -> rusqlite::Result<Workflow> {
    let steps: String = r.get(3)?;
    let sched: Option<String> = r.get(5)?;
    Ok(Workflow { id: r.get(0)?, name: r.get(1)?, description: r.get(2)?, steps: serde_json::from_str(&steps).unwrap_or_default(), confirm_each: r.get::<_, i64>(4)? != 0,
        schedule: sched.and_then(|s| serde_json::from_str(&s).ok()), enabled: r.get::<_, i64>(6)? != 0, learned: r.get::<_, i64>(7)? != 0, created_at: r.get(8)?, updated_at: r.get(9)? })
}
const COLS: &str = "id,name,description,steps,confirm_each,schedule,enabled,learned,created_at,updated_at";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunRecord { pub id: i64, pub workflow_id: String, pub started_at: i64, pub finished_at: Option<i64>, pub status: String, pub log: String }

impl Database {
    pub fn save_workflow(&self, w: NewWorkflow) -> Result<Workflow> {
        validate(&w)?;
        let (id, now) = (uuid::Uuid::new_v4().to_string(), self.now());
        self.conn().execute("INSERT INTO workflows(id,name,description,steps,confirm_each,schedule,enabled,learned,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
            params![id, w.name.trim(), w.description, serde_json::to_string(&w.steps)?, w.confirm_each, w.schedule.as_ref().map(serde_json::to_string).transpose()?, w.enabled, w.learned, now])
            .map_err(|e| AyoError::InvalidInput(if e.to_string().contains("UNIQUE") { format!("a workflow named '{}' already exists", w.name.trim()) } else { e.to_string() }))?;
        self.get_workflow(&id)?.ok_or_else(|| AyoError::Database("workflow vanished".into()))
    }
    pub fn update_workflow(&self, id: &str, w: NewWorkflow) -> Result<Workflow> {
        validate(&w)?;
        let n = self.conn().execute("UPDATE workflows SET name=?1, description=?2, steps=?3, confirm_each=?4, schedule=?5, enabled=?6, updated_at=?7 WHERE id=?8",
            params![w.name.trim(), w.description, serde_json::to_string(&w.steps)?, w.confirm_each, w.schedule.as_ref().map(serde_json::to_string).transpose()?, w.enabled, self.now(), id])
            .map_err(|e| AyoError::InvalidInput(format!("cannot update workflow (duplicate name?): {e}")))?;
        if n == 0 { return Err(AyoError::InvalidInput("workflow not found".into())); }
        self.get_workflow(id)?.ok_or_else(|| AyoError::Database("workflow vanished".into()))
    }
    pub fn duplicate_workflow(&self, id: &str) -> Result<Workflow> {
        let w = self.get_workflow(id)?.ok_or_else(|| AyoError::InvalidInput("workflow not found".into()))?;
        let mut n = 1;
        loop {
            let name = format!("{} (copy{})", w.name, if n > 1 { format!(" {n}") } else { String::new() });
            match self.save_workflow(NewWorkflow { name, description: w.description.clone(), steps: w.steps.clone(), confirm_each: w.confirm_each, schedule: None, enabled: false, learned: false }) {
                Ok(c) => return Ok(c),
                Err(AyoError::InvalidInput(m)) if m.contains("already exists") && n < 50 => n += 1,
                Err(e) => return Err(e),
            }
        }
    }
    pub fn get_workflow(&self, id: &str) -> Result<Option<Workflow>> { Ok(self.conn().query_row(&format!("SELECT {COLS} FROM workflows WHERE id=?1"), [id], row).optional()?) }
    pub fn list_workflows(&self) -> Result<Vec<Workflow>> {
        let c = self.conn();
        let mut st = c.prepare(&format!("SELECT {COLS} FROM workflows ORDER BY name"))?;
        let rows = st.query_map([], row)?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn delete_workflow(&self, id: &str) -> Result<bool> { Ok(self.conn().execute("DELETE FROM workflows WHERE id=?1", [id])? > 0) }
    pub fn start_run(&self, workflow_id: &str) -> Result<i64> {
        let c = self.conn();
        c.execute("INSERT INTO workflow_runs(workflow_id,started_at,status) VALUES(?1,?2,'running')", params![workflow_id, self.now()])?;
        Ok(c.last_insert_rowid())
    }
    pub fn finish_run(&self, run_id: i64, status: &str, log: &str) -> Result<()> {
        self.conn().execute("UPDATE workflow_runs SET finished_at=?1, status=?2, log=?3 WHERE id=?4", params![self.now(), status, log, run_id])?;
        Ok(())
    }
    pub fn list_runs(&self, workflow_id: &str, limit: usize) -> Result<Vec<RunRecord>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT id,workflow_id,started_at,finished_at,status,log FROM workflow_runs WHERE workflow_id=?1 ORDER BY id DESC LIMIT ?2")?;
        let rows = st.query_map(params![workflow_id, limit as i64], |r| Ok(RunRecord { id: r.get(0)?, workflow_id: r.get(1)?, started_at: r.get(2)?, finished_at: r.get(3)?, status: r.get(4)?, log: r.get(5)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn last_run_started(&self, workflow_id: &str) -> Result<Option<i64>> {
        Ok(self.conn().query_row("SELECT MAX(started_at) FROM workflow_runs WHERE workflow_id=?1", [workflow_id], |r| r.get::<_, Option<i64>>(0))?)
    }
    /// Enabled, scheduled workflows that are due now (call about once a minute).
    pub fn due_workflows(&self, now: i64, tz_offset_secs: i64) -> Result<Vec<Workflow>> {
        let mut out = vec![];
        for w in self.list_workflows()? {
            if let (true, Some(s)) = (w.enabled, &w.schedule) { if schedule_due(s, self.last_run_started(&w.id)?, now, tz_offset_secs) { out.push(w); } }
        }
        Ok(out)
    }
}

pub fn schedule_due(s: &Schedule, last_run: Option<i64>, now: i64, tz: i64) -> bool {
    let local = now + tz;
    let day_start = local.div_euclid(86_400) * 86_400;
    match s.kind {
        ScheduleKind::Interval => { let every = s.every_minutes.unwrap_or(0) as i64 * 60; every > 0 && last_run.map_or(true, |t| now - t >= every) }
        ScheduleKind::Daily | ScheduleKind::Weekly => {
            let Some(tm) = s.time_min else { return false };
            if s.kind == ScheduleKind::Weekly {
                let weekday = ((local.div_euclid(86_400) + 3).rem_euclid(7)) as u8; // 1970-01-01 was a Thursday (3, Monday = 0)
                if Some(weekday) != s.weekday { return false; }
            }
            let occurrence = day_start + tm as i64 * 60 - tz; // today's scheduled instant in UTC
            now >= occurrence && last_run.map_or(true, |t| t < occurrence)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus { Ok, Failed, Skipped, Declined }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus { Success, PartialSuccess, Failed, Declined, Cancelled }
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StepLog { pub index: usize, pub tool: String, pub summary: String, pub status: StepStatus, pub detail: String }
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RunReport { pub status: RunStatus, pub steps: Vec<StepLog>, pub recovery_note: Option<String> }

impl RunReport {
    pub fn to_log_text(&self) -> String {
        let mut s: Vec<String> = self.steps.iter().map(|l| format!("{}. [{:?}] {} {}", l.index + 1, l.status, l.summary, l.detail)).collect();
        if let Some(n) = &self.recovery_note { s.push(n.clone()); }
        s.join("\n")
    }
}

/// Run a workflow through the normal tool pipeline. Stops on the first failure unless the step says otherwise, and
/// reports which steps had already completed (nothing is rolled back automatically; deletes are recoverable from the Trash).
pub async fn run_workflow(w: &Workflow, tools: &ToolExecutor, gate: &dyn ConfirmationGate, cancel: &CancellationToken, on_step: &(dyn Fn(&StepLog) + Sync)) -> RunReport {
    let mut logs: Vec<StepLog> = Vec::new();
    let (mut any_failed, mut status) = (false, RunStatus::Success);
    for (i, step) in w.steps.iter().enumerate() {
        let log = |status, summary: String, detail: String, logs: &mut Vec<StepLog>| { let l = StepLog { index: i, tool: step.tool.clone(), summary, status, detail }; on_step(&l); logs.push(l); };
        if cancel.is_cancelled() { status = RunStatus::Cancelled; break; }
        let prepared = match tools.prepare(&step.tool, &step.args.to_string()) {
            Ok(p) => p,
            Err(e) => { log(StepStatus::Failed, step.description.clone(), e.to_string(), &mut logs); any_failed = true; if step.continue_on_error { continue; } status = RunStatus::Failed; break; }
        };
        if prepared.risk == Risk::Confirm || w.confirm_each {
            let req = ConfirmationRequest { id: uuid::Uuid::new_v4().to_string(), tool: step.tool.clone(), summary: format!("Workflow \"{}\", step {}: {}", w.name, i + 1, prepared.summary), paths: prepared.paths.clone() };
            if !gate.confirm(req, cancel).await {
                if cancel.is_cancelled() { status = RunStatus::Cancelled; break; }
                log(StepStatus::Declined, prepared.summary.clone(), "not approved".into(), &mut logs);
                status = RunStatus::Declined;
                break;
            }
        }
        match tools.execute(&prepared, cancel).await {
            Ok(out) => log(StepStatus::Ok, prepared.summary.clone(), out.chars().take(200).collect(), &mut logs),
            Err(AyoError::Cancelled) => { status = RunStatus::Cancelled; break; }
            Err(e) => { log(StepStatus::Failed, prepared.summary.clone(), e.to_string(), &mut logs); any_failed = true; if step.continue_on_error { continue; } status = RunStatus::Failed; break; }
        }
    }
    if status == RunStatus::Success && any_failed { status = RunStatus::PartialSuccess; }
    let done = logs.iter().filter(|l| l.status == StepStatus::Ok).count();
    let recovery_note = match status {
        RunStatus::Failed | RunStatus::Declined | RunStatus::Cancelled if done > 0 => Some(format!("Stopped after {done} completed step(s); they were not undone. Moved files can be moved back; deleted items are in the Trash.")),
        _ => None,
    };
    for i in logs.len()..w.steps.len() { if status != RunStatus::Success && status != RunStatus::PartialSuccess { let l = StepLog { index: i, tool: w.steps[i].tool.clone(), summary: w.steps[i].description.clone(), status: StepStatus::Skipped, detail: "not run".into() }; on_step(&l); logs.push(l); } }
    RunReport { status, steps: logs, recovery_note }
}

// ---------- pattern learning (opt-in, from authorised sessions) ----------

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ActionRecord { pub tool: String, pub args: String }

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern { pub steps: Vec<ActionRecord>, pub count: usize }

/// Drop actions that could carry secrets or private content so they are never learned.
pub fn sanitize_for_learning(actions: &[ActionRecord]) -> Vec<ActionRecord> {
    actions.iter().filter(|a| a.tool != "type_text" && !looks_sensitive(&a.args) && !a.args.to_lowercase().contains("password")).cloned().collect()
}

/// Repeated contiguous sequences (length 2..=6) occurring at least `min_repeats` times across the sessions.
/// Returns maximal patterns, most frequent / longest first.
pub fn mine_patterns(sessions: &[Vec<ActionRecord>], min_repeats: usize) -> Vec<Pattern> {
    let mut counts: HashMap<Vec<ActionRecord>, usize> = HashMap::new();
    for s in sessions {
        let s = sanitize_for_learning(s);
        for len in 2..=6usize { for w in s.windows(len) { *counts.entry(w.to_vec()).or_default() += 1; } }
    }
    let mut pats: Vec<Pattern> = counts.into_iter().filter(|(_, c)| *c >= min_repeats).map(|(steps, count)| Pattern { steps, count }).collect();
    // keep only maximal patterns: drop a pattern contained in a longer one with the same count
    let all = pats.clone();
    pats.retain(|p| !all.iter().any(|q| q.steps.len() > p.steps.len() && q.count >= p.count && q.steps.windows(p.steps.len()).any(|w| w == p.steps.as_slice())));
    pats.sort_by(|a, b| b.count.cmp(&a.count).then(b.steps.len().cmp(&a.steps.len())).then(format!("{:?}", a.steps).cmp(&format!("{:?}", b.steps))));
    pats
}

impl Pattern {
    /// A draft the user can name and edit; it is only stored (with `learned = true`) after explicit approval.
    pub fn to_draft(&self, name: &str) -> NewWorkflow {
        NewWorkflow {
            name: name.into(), description: format!("Learned from {} repeated uses", self.count), confirm_each: true, learned: true, enabled: false, schedule: None,
            steps: self.steps.iter().map(|a| WorkflowStep { tool: a.tool.clone(), args: serde_json::from_str(&a.args).unwrap_or(Value::Object(Default::default())), description: String::new(), continue_on_error: false }).collect(),
        }
    }
}
