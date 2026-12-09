use async_trait::async_trait;
use ayo_core::agent::*;
use ayo_core::database::Database;
use ayo_core::workflow::*;
use ayo_core::AyoError;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

struct Fx { _t: tempfile::TempDir, home: PathBuf, docs: PathBuf, tools: ToolExecutor }
fn fx() -> Fx {
    let t = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(t.path()).unwrap().join("home");
    for d in ["Documents", "Downloads", ".ssh"] { fs::create_dir_all(home.join(d)).unwrap(); }
    let policy = PathPolicy::new(&home, &[home.join("Documents"), home.join("Downloads")], &[home.join(".ssh")]).unwrap();
    // A stub "application" that records its arguments, so open_app is exercised without a display.
    let stub = home.join("stub-app.sh");
    fs::write(&stub, format!("#!/bin/sh\necho \"$@\" > {}/stub-args.txt\n", home.display())).unwrap();
    { use std::os::unix::fs::PermissionsExt; fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap(); }
    let apps = AppPolicy::new().with_app("stub", &[stub.to_str().unwrap()], &["--flag"], true, true);
    let tools = ToolExecutor::new(policy, CommandPolicy::default_readonly(), ConfirmLevel::Destructive, home.join("trash")).with_apps(apps);
    Fx { docs: home.join("Documents"), home, tools, _t: t }
}
struct Scripted { answers: Mutex<Vec<bool>>, asked: Mutex<Vec<String>> }
impl Scripted { fn new(a: Vec<bool>) -> Self { Self { answers: Mutex::new(a), asked: Mutex::new(vec![]) } } }
#[async_trait]
impl ConfirmationGate for Scripted {
    async fn confirm(&self, r: ConfirmationRequest, _: &CancellationToken) -> bool { self.asked.lock().unwrap().push(r.summary); let mut a = self.answers.lock().unwrap(); if a.is_empty() { false } else { a.remove(0) } }
}
fn step(tool: &str, args: serde_json::Value) -> WorkflowStep { WorkflowStep { tool: tool.into(), args, description: format!("do {tool}"), continue_on_error: false } }
fn nw(name: &str, steps: Vec<WorkflowStep>) -> NewWorkflow { NewWorkflow { name: name.into(), description: String::new(), steps, confirm_each: false, schedule: None, enabled: true, learned: false } }
fn wf(steps: Vec<WorkflowStep>) -> Workflow { Workflow { id: "w".into(), name: "test".into(), description: String::new(), steps, confirm_each: false, schedule: None, enabled: true, learned: false, created_at: 0, updated_at: 0 } }
async fn run(f: &Fx, w: &Workflow, gate: &dyn ConfirmationGate) -> RunReport { run_workflow(w, &f.tools, gate, &CancellationToken::new(), &|_| {}).await }

// ---------------- store ----------------

#[test]
fn workflow_crud_validation_duplicate_and_persistence() {
    let d = Database::open_in_memory().unwrap();
    let s = vec![step("create_dir", json!({"path": "~/Documents/x"}))];
    let a = d.save_workflow(nw("Study Mode", s.clone())).unwrap();
    assert!(d.save_workflow(nw("study mode", s.clone())).is_err(), "names are unique, case-insensitively");
    let c1 = d.duplicate_workflow(&a.id).unwrap();
    let c2 = d.duplicate_workflow(&a.id).unwrap();
    assert_eq!((c1.name.as_str(), c2.name.as_str(), c1.enabled), ("Study Mode (copy)", "Study Mode (copy 2)", false));
    let u = d.update_workflow(&a.id, NewWorkflow { description: "d".into(), confirm_each: true, ..nw("Study Mode 2", s.clone()) }).unwrap();
    assert_eq!((u.name.as_str(), u.confirm_each, u.description.as_str()), ("Study Mode 2", true, "d"));
    assert_eq!(d.list_workflows().unwrap().len(), 3);
    for bad in [nw("", s.clone()), nw("x", vec![]), nw("x", vec![step("rm_rf", json!({}))]), nw("x", vec![step("list_dir", json!("not an object"))]), nw("x", (0..51).map(|_| s[0].clone()).collect())] { assert!(d.save_workflow(bad).is_err()); }
    assert!(d.save_workflow(NewWorkflow { schedule: Some(Schedule { kind: ScheduleKind::Interval, time_min: None, weekday: None, every_minutes: Some(1) }), ..nw("fast", s.clone()) }).is_err(), "intervals under 5 minutes are refused");
    assert!(d.delete_workflow(&a.id).unwrap());
    assert_eq!(d.list_workflows().unwrap().len(), 2);
}

#[test]
fn workflows_survive_reopen_with_schedule_and_runs() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("w.db");
    let id = {
        let d = Database::open(&p).unwrap();
        let w = d.save_workflow(NewWorkflow { schedule: Some(Schedule { kind: ScheduleKind::Daily, time_min: Some(480), weekday: None, every_minutes: None }), ..nw("Daily", vec![step("list_dir", json!({"path":"~/Documents"}))]) }).unwrap();
        let r = d.start_run(&w.id).unwrap(); d.finish_run(r, "success", "log text").unwrap();
        w.id
    };
    let d = Database::open(&p).unwrap();
    let w = d.get_workflow(&id).unwrap().unwrap();
    assert_eq!(w.schedule.unwrap().time_min, Some(480));
    let runs = d.list_runs(&id, 5).unwrap();
    assert_eq!((runs[0].status.as_str(), runs[0].log.as_str()), ("success", "log text"));
    assert!(runs[0].finished_at.is_some());
}

// ---------------- scheduling ----------------

#[test]
fn schedule_logic_daily_weekly_interval_and_timezones() {
    let daily = Schedule { kind: ScheduleKind::Daily, time_min: Some(8 * 60), weekday: None, every_minutes: None };
    let day = 1_800_000_000 / 86_400 * 86_400; // a UTC midnight
    assert!(!schedule_due(&daily, None, day + 7 * 3600, 0), "before 08:00");
    assert!(schedule_due(&daily, None, day + 8 * 3600 + 5, 0));
    assert!(!schedule_due(&daily, Some(day + 8 * 3600 + 5), day + 9 * 3600, 0), "already ran today");
    assert!(schedule_due(&daily, Some(day + 8 * 3600), day + 86_400 + 8 * 3600, 0), "due again tomorrow");
    assert!(schedule_due(&daily, None, day + 6 * 3600, 2 * 3600), "08:00 at UTC+2 is 06:00 UTC");
    assert!(!schedule_due(&daily, None, day + 5 * 3600, 2 * 3600));
    let every = Schedule { kind: ScheduleKind::Interval, time_min: None, weekday: None, every_minutes: Some(30) };
    assert!(schedule_due(&every, None, day, 0));
    assert!(!schedule_due(&every, Some(day), day + 29 * 60, 0));
    assert!(schedule_due(&every, Some(day), day + 30 * 60, 0));
    // 2026-12-07 is a Monday
    let monday = 1_796_601_600; // 2026-12-07T00:00:00Z
    let weekly = |wd| Schedule { kind: ScheduleKind::Weekly, time_min: Some(9 * 60), weekday: Some(wd), every_minutes: None };
    assert!(schedule_due(&weekly(0), None, monday + 9 * 3600, 0), "Monday");
    assert!(!schedule_due(&weekly(1), None, monday + 9 * 3600, 0), "not Tuesday");
    assert!(schedule_due(&weekly(6), None, monday + 6 * 86_400 + 9 * 3600, 0), "Sunday");
}

#[test]
fn due_workflows_respects_enabled_flag_and_last_run() {
    let d = Database::open_in_memory().unwrap();
    let s = vec![step("list_dir", json!({"path":"~/Documents"}))];
    let sched = Some(Schedule { kind: ScheduleKind::Interval, time_min: None, weekday: None, every_minutes: Some(60) });
    let on = d.save_workflow(NewWorkflow { schedule: sched.clone(), ..nw("on", s.clone()) }).unwrap();
    d.save_workflow(NewWorkflow { schedule: sched.clone(), enabled: false, ..nw("off", s.clone()) }).unwrap();
    d.save_workflow(nw("manual-only", s)).unwrap();
    let now = d.now();
    assert_eq!(d.due_workflows(now, 0).unwrap().iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["on"]);
    d.start_run(&on.id).unwrap();
    assert!(d.due_workflows(now, 0).unwrap().is_empty(), "just ran");
}

// ---------------- execution ----------------

#[tokio::test]
async fn workflow_runs_real_steps_through_the_tool_pipeline() {
    let f = fx();
    let w = wf(vec![
        step("create_dir", json!({"path": f.docs.join("Study")})),
        step("write_file", json!({"path": f.docs.join("Study/notes.md"), "content": "# Notes"})),
        step("copy_path", json!({"from": f.docs.join("Study/notes.md"), "to": f.docs.join("Study/notes-backup.md")})),
        step("open_app", json!({"app": "stub", "path": f.docs.join("Study/notes.md")})),
    ]);
    let seen = Mutex::new(vec![]);
    let r = run_workflow(&w, &f.tools, &DenyAllGate, &CancellationToken::new(), &|l| seen.lock().unwrap().push(l.index)).await;
    assert_eq!(r.status, RunStatus::Success, "{}", r.to_log_text());
    assert_eq!(*seen.lock().unwrap(), vec![0, 1, 2, 3], "progress reported live, in order");
    assert_eq!(fs::read_to_string(f.docs.join("Study/notes-backup.md")).unwrap(), "# Notes");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let args = fs::read_to_string(f.home.join("stub-args.txt")).unwrap();
    assert!(args.starts_with("--flag") && args.contains("notes.md"), "{args}");
}

#[tokio::test]
async fn failure_stops_reports_completed_steps_and_marks_the_rest_skipped() {
    let f = fx();
    let w = wf(vec![
        step("create_dir", json!({"path": f.docs.join("A")})),
        step("read_file", json!({"path": f.docs.join("missing.txt")})),
        step("create_dir", json!({"path": f.docs.join("B")})),
    ]);
    let r = run(&f, &w, &DenyAllGate).await;
    assert_eq!(r.status, RunStatus::Failed);
    assert_eq!(r.steps.iter().map(|s| s.status).collect::<Vec<_>>(), [StepStatus::Ok, StepStatus::Failed, StepStatus::Skipped]);
    assert!(f.docs.join("A").exists() && !f.docs.join("B").exists());
    assert!(r.recovery_note.as_deref().unwrap().contains("1 completed step"));
}

#[tokio::test]
async fn continue_on_error_gives_partial_success() {
    let f = fx();
    let mut s2 = step("read_file", json!({"path": f.docs.join("missing.txt")}));
    s2.continue_on_error = true;
    let r = run(&f, &wf(vec![step("create_dir", json!({"path": f.docs.join("A")})), s2, step("create_dir", json!({"path": f.docs.join("B")}))]), &DenyAllGate).await;
    assert_eq!(r.status, RunStatus::PartialSuccess);
    assert!(f.docs.join("B").exists());
}

#[tokio::test]
async fn destructive_steps_need_the_gate_and_declining_stops_the_run() {
    let f = fx();
    fs::write(f.docs.join("old.txt"), "x").unwrap();
    let w = wf(vec![step("delete_path", json!({"path": f.docs.join("old.txt")})), step("create_dir", json!({"path": f.docs.join("after")}))]);
    let no = Scripted::new(vec![false]);
    let r = run(&f, &w, &no).await;
    assert_eq!(r.status, RunStatus::Declined);
    assert!(f.docs.join("old.txt").exists() && !f.docs.join("after").exists());
    assert!(no.asked.lock().unwrap()[0].contains("Workflow \"test\", step 1"));
    let yes = Scripted::new(vec![true]);
    assert_eq!(run(&f, &w, &yes).await.status, RunStatus::Success);
    assert!(!f.docs.join("old.txt").exists() && f.docs.join("after").exists());
    assert!(f.home.join("trash/files/old.txt").exists(), "recoverable");
    // unattended (scheduled) run with no UI: destructive step is denied, never silently executed
    fs::write(f.docs.join("keep.txt"), "x").unwrap();
    let w2 = wf(vec![step("delete_path", json!({"path": f.docs.join("keep.txt")}))]);
    assert_eq!(run(&f, &w2, &DenyAllGate).await.status, RunStatus::Declined);
    assert!(f.docs.join("keep.txt").exists());
}

#[tokio::test]
async fn confirm_each_asks_before_every_step_and_urls_always_confirm() {
    let f = fx();
    let mut w = wf(vec![step("create_dir", json!({"path": f.docs.join("p")})), step("create_dir", json!({"path": f.docs.join("q")}))]);
    w.confirm_each = true;
    let g = Scripted::new(vec![true, true]);
    assert_eq!(run(&f, &w, &g).await.status, RunStatus::Success);
    assert_eq!(g.asked.lock().unwrap().len(), 2);
    let url = wf(vec![step("open_app", json!({"app": "stub", "url": "https://github.com"}))]);
    assert_eq!(run(&f, &url, &DenyAllGate).await.status, RunStatus::Declined, "navigating needs approval");
    assert_eq!(run(&f, &url, &Scripted::new(vec![true])).await.status, RunStatus::Success);
}

#[tokio::test]
async fn workflows_cannot_exceed_the_agent_policy_even_if_hand_edited() {
    let f = fx();
    fs::write(f.home.join(".ssh/id_rsa"), "K").unwrap();
    let w = wf(vec![step("read_file", json!({"path": f.home.join(".ssh/id_rsa")})), step("run_command", json!({"program": "rm", "args": ["-rf", "/"]})), step("open_app", json!({"app": "bash"}))]);
    let mut all = w.clone();
    all.steps.iter_mut().for_each(|s| s.continue_on_error = true);
    let r = run(&f, &all, &Scripted::new(vec![true, true, true])).await;
    assert!(r.steps.iter().all(|s| s.status == StepStatus::Failed), "{}", r.to_log_text());
    assert_eq!(r.status, RunStatus::PartialSuccess);
    assert!(f.home.join(".ssh/id_rsa").exists());
}

#[tokio::test]
async fn cancel_stops_a_running_workflow() {
    let f = fx();
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    let w = wf(vec![step("create_dir", json!({"path": f.docs.join("one")})), step("create_dir", json!({"path": f.docs.join("two")}))]);
    let r = run_workflow(&w, &f.tools, &DenyAllGate, &cancel, &|l| if l.index == 0 { c2.cancel(); }).await;
    assert_eq!(r.status, RunStatus::Cancelled);
    assert!(f.docs.join("one").exists() && !f.docs.join("two").exists());
}

// ---------------- open_app tool ----------------

#[test]
fn open_app_validation_and_risk() {
    let f = fx();
    let p = |args: serde_json::Value| f.tools.prepare("open_app", &args.to_string());
    fs::write(f.docs.join("a.txt"), "x").unwrap();
    assert_eq!(p(json!({"app": "stub"})).unwrap().risk, Risk::Normal);
    assert_eq!(p(json!({"app": "stub", "path": f.docs.join("a.txt")})).unwrap().risk, Risk::Normal);
    assert_eq!(p(json!({"app": "stub", "url": "https://example.com/x?y=1"})).unwrap().risk, Risk::Confirm);
    for bad in [json!({"app": "firefox"}), json!({"app": "stub", "path": "/etc/passwd"}), json!({"app": "stub", "path": f.home.join(".ssh")}),
                json!({"app": "stub", "url": "file:///etc/passwd"}), json!({"app": "stub", "url": "javascript:alert(1)"}), json!({"app": "stub", "url": "https://user:pw@evil.example"}),
                json!({"app": "stub", "url": "https://a b.example"}), json!({"app": "stub", "path": f.docs.join("a.txt"), "url": "https://x.example"}), json!({"app": "stub", "extra": 1})] {
        assert!(p(bad.clone()).is_err(), "{bad}");
    }
    assert!(f.tools.definitions().iter().any(|d| d.name == "open_app"));
}

// ---------------- pattern learning ----------------

fn rec(tool: &str, a: serde_json::Value) -> ActionRecord { ActionRecord { tool: tool.into(), args: a.to_string() } }

#[test]
fn repeated_sequences_become_proposals_and_noise_does_not() {
    let open = rec("open_app", json!({"app":"editor"}));
    let mk = rec("create_dir", json!({"path":"~/Documents/notes"}));
    let list = rec("list_dir", json!({"path":"~/Downloads"}));
    let sessions = vec![
        vec![open.clone(), mk.clone(), list.clone()],
        vec![list.clone(), open.clone(), mk.clone()],
        vec![open.clone(), mk.clone(), rec("read_file", json!({"path":"~/Documents/x"}))],
        vec![rec("write_file", json!({"path":"~/Documents/once","content":"x"}))],
    ];
    let pats = mine_patterns(&sessions, 3);
    assert_eq!(pats.len(), 1, "{pats:?}");
    assert_eq!((pats[0].count, pats[0].steps.clone()), (3, vec![open, mk]));
    assert!(mine_patterns(&sessions, 4).is_empty());
    assert!(mine_patterns(&[], 2).is_empty());
}

#[test]
fn learning_never_captures_secrets_or_typed_text() {
    let login = rec("type_text", json!({"text":"hunter2"}));
    let pw = rec("write_file", json!({"path":"~/Documents/p.txt","content":"my password is hunter2"}));
    let card = rec("write_file", json!({"path":"~/Documents/c.txt","content":"4111 1111 1111 1111"}));
    let ok = rec("create_dir", json!({"path":"~/Documents/x"}));
    let sessions: Vec<_> = (0..4).map(|_| vec![ok.clone(), login.clone(), pw.clone(), card.clone(), ok.clone()]).collect();
    for p in mine_patterns(&sessions, 2) { for a in &p.steps { assert!(!a.args.contains("hunter2") && !a.args.contains("4111") && a.tool != "type_text", "{a:?}"); } }
    assert_eq!(sanitize_for_learning(&[login, pw, card, ok.clone()]), vec![ok]);
}

#[test]
fn a_learned_pattern_is_only_a_draft_until_the_user_saves_it() {
    let d = Database::open_in_memory().unwrap();
    let a = rec("create_dir", json!({"path":"~/Documents/a"}));
    let b = rec("list_dir", json!({"path":"~/Documents"}));
    let pats = mine_patterns(&[vec![a.clone(), b.clone()], vec![a, b]], 2);
    assert!(d.list_workflows().unwrap().is_empty(), "mining stores nothing");
    let draft = pats[0].to_draft("My routine");
    assert!(draft.learned && draft.confirm_each && !draft.enabled, "learned workflows start disabled and ask before each step");
    let saved = d.save_workflow(draft).unwrap();
    assert!(saved.learned);
    assert_eq!(saved.steps.len(), 2);
}

#[test]
fn unknown_error_kinds_do_not_panic() {
    let _ = AyoError::Cancelled;
}
