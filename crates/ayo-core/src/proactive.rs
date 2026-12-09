//! Proactive assistance: opt-in, explainable, local-only triggers. Makes no AI request by itself;
//! a suggestion only becomes an AI request when the user clicks "Help me".
use crate::context::Activity;
use crate::database::Task;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ProactiveSettings {
    /// OFF by default.
    pub enabled: bool,
    /// Quiet hours as minutes after local midnight; may wrap past midnight (e.g. 22:00 -> 07:00).
    pub quiet_start_min: Option<u32>,
    pub quiet_end_min: Option<u32>,
    pub tz_offset_secs: i64,
    pub notify_tasks: bool,
    pub notify_problems: bool,
    pub error_threshold: usize,
    pub error_window_secs: i64,
    pub problem_cooldown_secs: i64,
}
impl Default for ProactiveSettings {
    fn default() -> Self {
        Self { enabled: false, quiet_start_min: None, quiet_end_min: None, tz_offset_secs: 0, notify_tasks: true, notify_problems: true, error_threshold: 3, error_window_secs: 600, problem_cooldown_secs: 900 }
    }
}

/// Situation flags supplied by the caller for each check.
#[derive(Debug, Clone, Copy, Default)]
pub struct Gate { pub incognito: bool, pub fullscreen: bool, pub gaming_mode: bool }

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suggestion {
    pub id: String,
    pub kind: &'static str,
    pub title: String,
    /// Why this appeared (explainable trigger).
    pub reason: String,
    pub activity: Option<Activity>,
    /// "help" | "explain" | "ignore" | "mute_activity"
    pub actions: Vec<&'static str>,
}

#[derive(Debug, Clone)]
pub struct ErrorSignal { pub activity: Activity, pub text: String }

pub struct ProactiveEngine {
    pub settings: ProactiveSettings,
    errors: HashMap<String, VecDeque<i64>>,
    last_problem: HashMap<String, i64>,
    muted: HashSet<Activity>,
    nudged: HashMap<String, i64>,
}

/// Collapse an error message to a stable fingerprint (numbers, hex, paths and quotes removed).
pub fn normalize_error(text: &str) -> String {
    static R: OnceLock<[Regex; 4]> = OnceLock::new();
    let r = R.get_or_init(|| [Regex::new(r"0x[0-9a-fA-F]+").unwrap(), Regex::new(r"(/[\w.\-]+)+").unwrap(), Regex::new(r"\d+").unwrap(), Regex::new(r#"["'`][^"'`]*["'`]"#).unwrap()]);
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut s = first.to_lowercase();
    for re in r.iter() { s = re.replace_all(&s, "#").into_owned(); }
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

impl ProactiveEngine {
    pub fn new(settings: ProactiveSettings) -> Self { Self { settings, errors: HashMap::new(), last_problem: HashMap::new(), muted: HashSet::new(), nudged: HashMap::new() } }

    pub fn in_quiet_hours(&self, now: i64) -> bool {
        let (Some(s), Some(e)) = (self.settings.quiet_start_min, self.settings.quiet_end_min) else { return false };
        let m = ((now + self.settings.tz_offset_secs).rem_euclid(86_400) / 60) as u32;
        if s == e { false } else if s < e { m >= s && m < e } else { m >= s || m < e }
    }

    /// Why nothing may be shown right now (None = allowed).
    pub fn blocked(&self, g: Gate, now: i64) -> Option<&'static str> {
        if !self.settings.enabled { Some("disabled") }
        else if g.incognito { Some("incognito") }
        else if g.gaming_mode { Some("gaming_mode") }
        else if g.fullscreen { Some("fullscreen") }
        else if self.in_quiet_hours(now) { Some("quiet_hours") }
        else { None }
    }

    pub fn mute_activity(&mut self, a: Activity) { self.muted.insert(a); }
    pub fn unmute_activity(&mut self, a: Activity) { self.muted.remove(&a); }
    pub fn is_muted(&self, a: Activity) -> bool { self.muted.contains(&a) }
    /// Forget everything observed so far (used when the user pauses monitoring or clears history).
    pub fn clear(&mut self) { self.errors.clear(); self.last_problem.clear(); self.nudged.clear(); }

    /// Record an observed error. Returns a "Do you need help?" suggestion only when the same problem keeps recurring.
    pub fn report_error(&mut self, e: &ErrorSignal, g: Gate, now: i64) -> Option<Suggestion> {
        if self.blocked(g, now).is_some() || !self.settings.notify_problems || self.is_muted(e.activity) { return None; }
        let fp = normalize_error(&e.text);
        if fp.is_empty() { return None; }
        let window = self.settings.error_window_secs;
        let q = self.errors.entry(fp.clone()).or_default();
        q.push_back(now);
        while q.front().map_or(false, |t| now - t > window) { q.pop_front(); }
        let n = q.len();
        if n < self.settings.error_threshold { return None; }
        if self.last_problem.get(&fp).map_or(false, |t| now - t < self.settings.problem_cooldown_secs) { return None; }
        self.last_problem.insert(fp.clone(), now);
        q.clear();
        Some(Suggestion {
            id: format!("problem:{fp}"), kind: "problem", title: "Do you need help with this?".into(),
            reason: format!("The same error appeared {n} times in the last {} minutes: \"{}\"", window / 60, fp),
            activity: Some(e.activity), actions: vec!["help", "explain", "ignore", "mute_activity"],
        })
    }

    /// Local nudges for overdue / soon-due tasks, at most once per task per day. No network, no AI.
    pub fn tick_tasks(&mut self, tasks: &[Task], g: Gate, now: i64) -> Vec<Suggestion> {
        if self.blocked(g, now).is_some() || !self.settings.notify_tasks { return vec![]; }
        let day = (now + self.settings.tz_offset_secs).div_euclid(86_400);
        let mut out = Vec::new();
        for t in tasks.iter().filter(|t| t.done_at.is_none()) {
            let Some(due) = t.due_at else { continue };
            if due > now + 3600 { continue; }
            if self.nudged.get(&t.id) == Some(&day) { continue; }
            self.nudged.insert(t.id.clone(), day);
            let overdue = due < now;
            out.push(Suggestion {
                id: format!("task:{}", t.id), kind: if overdue { "task_overdue" } else { "task_due" },
                title: if overdue { format!("Overdue: {}", t.title) } else { format!("Due soon: {}", t.title) },
                reason: format!("This task has a due date of {} and is not marked done.", crate::timeutil::civil_from_days(due.div_euclid(86_400)).0),
                activity: None, actions: vec!["help", "ignore"],
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eng() -> ProactiveEngine { ProactiveEngine::new(ProactiveSettings { enabled: true, ..Default::default() }) }
    fn err(t: &str) -> ErrorSignal { ErrorSignal { activity: Activity::Programming, text: t.into() } }
    const G: Gate = Gate { incognito: false, fullscreen: false, gaming_mode: false };
    fn task(id: &str, due: Option<i64>, done: Option<i64>) -> Task { Task { id: id.into(), title: format!("task {id}"), notes: String::new(), priority: 1, due_at: due, done_at: done, project: None, created_at: 0, updated_at: 0 } }

    #[test]
    fn fingerprints_ignore_numbers_paths_and_quotes() {
        let a = normalize_error("error[E0308]: mismatched types at /home/u/proj/src/main.rs:42:7 'foo'");
        let b = normalize_error("error[E0999]: mismatched types at /tmp/other/lib.rs:7:1 'bar'");
        assert_eq!(a, b);
        assert_ne!(a, normalize_error("error: linker `cc` not found"));
        assert_eq!(normalize_error("\n\n  \n"), "");
    }
    #[test]
    fn repeated_errors_trigger_one_non_intrusive_offer_with_a_reason() {
        let mut e = eng();
        assert!(e.report_error(&err("error: cannot find value `x` in scope (line 10)"), G, 0).is_none());
        assert!(e.report_error(&err("error: cannot find value `y` in scope (line 12)"), G, 60).is_none());
        let s = e.report_error(&err("error: cannot find value `z` in scope (line 14)"), G, 120).unwrap();
        assert_eq!((s.kind, s.title.as_str()), ("problem", "Do you need help with this?"));
        assert_eq!(s.actions, ["help", "explain", "ignore", "mute_activity"]);
        assert!(s.reason.contains("3 times"), "{}", s.reason);
    }
    #[test]
    fn cooldown_prevents_repeat_offers_then_allows_again() {
        let mut e = eng();
        for i in 0..3 { e.report_error(&err("build failed"), G, i * 10); }
        for i in 0..5 { assert!(e.report_error(&err("build failed"), G, 100 + i * 10).is_none(), "cooldown"); }
        let mut got = None;
        for i in 0..3 { got = e.report_error(&err("build failed"), G, 2000 + i * 10); }
        assert!(got.is_some());
    }
    #[test]
    fn errors_outside_the_window_do_not_count() {
        let mut e = eng();
        e.report_error(&err("boom"), G, 0);
        e.report_error(&err("boom"), G, 1000);
        assert!(e.report_error(&err("boom"), G, 2000).is_none(), "spread over > 10 minutes is not 'repeated'");
    }
    #[test]
    fn different_errors_are_tracked_separately() {
        let mut e = eng();
        for (i, m) in ["alpha failure", "beta failure", "gamma failure"].iter().enumerate() { assert!(e.report_error(&err(m), G, i as i64).is_none()); }
    }
    #[test]
    fn muting_an_activity_stops_suggestions_for_it_only() {
        let mut e = eng();
        e.mute_activity(Activity::Programming);
        for i in 0..5 { assert!(e.report_error(&err("same error"), G, i).is_none()); }
        let other = ErrorSignal { activity: Activity::Writing, text: "same error".into() };
        for i in 10..13 { let s = e.report_error(&other, G, i); if i == 12 { assert!(s.is_some()); } }
        e.unmute_activity(Activity::Programming);
        assert!(!e.is_muted(Activity::Programming));
    }
    #[test]
    fn disabled_incognito_gaming_fullscreen_and_quiet_hours_all_block() {
        let mut e = ProactiveEngine::new(ProactiveSettings::default());
        for i in 0..5 { assert!(e.report_error(&err("x"), G, i).is_none()); }
        assert_eq!(e.blocked(G, 0), Some("disabled"));
        let mut e = eng();
        assert_eq!(e.blocked(Gate { incognito: true, ..G }, 0), Some("incognito"));
        assert_eq!(e.blocked(Gate { gaming_mode: true, ..G }, 0), Some("gaming_mode"));
        assert_eq!(e.blocked(Gate { fullscreen: true, ..G }, 0), Some("fullscreen"));
        assert_eq!(e.blocked(G, 0), None);
        e.settings.quiet_start_min = Some(22 * 60);
        e.settings.quiet_end_min = Some(7 * 60);
        assert_eq!(e.blocked(G, 23 * 3600), Some("quiet_hours"));
        assert_eq!(e.blocked(G, 3 * 3600), Some("quiet_hours"), "wraps past midnight");
        assert_eq!(e.blocked(G, 12 * 3600), None);
        assert!(e.tick_tasks(&[task("a", Some(0), None)], G, 23 * 3600).is_empty());
        e.settings.tz_offset_secs = 2 * 3600; // 21:00 UTC is 23:00 local -> quiet; 19:00 UTC is 21:00 local -> not
        assert!(e.in_quiet_hours(21 * 3600) && !e.in_quiet_hours(19 * 3600));
    }
    #[test]
    fn task_nudges_are_local_once_per_day_and_skip_done_or_undated() {
        let mut e = eng();
        let now = 1_800_000_000;
        let tasks = vec![task("overdue", Some(now - 86_400), None), task("soon", Some(now + 1800), None), task("later", Some(now + 7200), None), task("done", Some(now - 10), Some(now - 5)), task("undated", None, None)];
        let s = e.tick_tasks(&tasks, G, now);
        let kinds: Vec<_> = s.iter().map(|x| (x.id.as_str(), x.kind)).collect();
        assert_eq!(kinds, [("task:overdue", "task_overdue"), ("task:soon", "task_due")]);
        assert!(e.tick_tasks(&tasks, G, now + 60).is_empty(), "not repeated the same day");
        assert_eq!(e.tick_tasks(&tasks, G, now + 86_400).len(), 3, "next day: overdue, soon and later are all overdue now (done/undated still excluded)");
        e.settings.notify_tasks = false;
        assert!(e.tick_tasks(&tasks, G, now + 3 * 86_400).is_empty());
    }
    #[test]
    fn clear_forgets_observed_errors() {
        let mut e = eng();
        e.report_error(&err("e"), G, 0); e.report_error(&err("e"), G, 1);
        e.clear();
        assert!(e.report_error(&err("e"), G, 2).is_none());
    }
}
