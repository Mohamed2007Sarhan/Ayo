//! Mouse/keyboard automation, only inside an explicit, user-authorised session.
//!
//! * A session lists which applications may receive input; focus on any other (or an excluded) app is refused.
//! * Every action is checked (coordinates, text length, secrets, key names) and can require confirmation;
//!   dangerous key combos always do. Secrets are never typed.
//! * An emergency stop cancels the running action immediately and blocks all further input until reset.
//! * Nothing here records the keyboard or mouse. Learning from sessions uses only the actions AYO itself performed.
//!
//! The real backend (`YdotoolBackend`) needs `ydotoold` and uinput access on the user's machine; GNOME Wayland offers no
//! other unprivileged way to inject input except the RemoteDesktop portal (planned).
use crate::agent::{ConfirmationGate, ConfirmationRequest};
use crate::context::WindowInfo;
use crate::database::looks_sensitive;
use crate::{AyoError, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton { Left, Right, Middle }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputAction {
    MoveMouse { x: i32, y: i32 },
    Click { button: MouseButton, #[serde(default)] double: bool },
    Scroll { dx: i32, dy: i32 },
    TypeText { text: String },
    Key { combo: String },
}

impl InputAction {
    pub fn describe(&self) -> String {
        match self {
            InputAction::MoveMouse { x, y } => format!("Move the pointer to ({x}, {y})"),
            InputAction::Click { button, double } => format!("{} {:?} click", if *double { "Double" } else { "Single" }, button).to_lowercase(),
            InputAction::Scroll { dx, dy } => format!("Scroll by ({dx}, {dy})"),
            InputAction::TypeText { text } => format!("Type {} characters: \"{}\"", text.chars().count(), text.chars().take(40).collect::<String>()),
            InputAction::Key { combo } => format!("Press {combo}"),
        }
    }
}

const KEYS: &[(&str, u16)] = &[
    ("ctrl", 29), ("shift", 42), ("alt", 56), ("super", 125), ("enter", 28), ("tab", 15), ("esc", 1), ("space", 57), ("backspace", 14), ("delete", 111),
    ("up", 103), ("down", 108), ("left", 105), ("right", 106), ("home", 102), ("end", 107), ("pageup", 104), ("pagedown", 109),
    ("f1", 59), ("f2", 60), ("f3", 61), ("f4", 62), ("f5", 63), ("f6", 64), ("f7", 65), ("f8", 66), ("f9", 67), ("f10", 68), ("f11", 87), ("f12", 88),
    ("a", 30), ("b", 48), ("c", 46), ("d", 32), ("e", 18), ("f", 33), ("g", 34), ("h", 35), ("i", 23), ("j", 36), ("k", 37), ("l", 38), ("m", 50),
    ("n", 49), ("o", 24), ("p", 25), ("q", 16), ("r", 19), ("s", 31), ("t", 20), ("u", 22), ("v", 47), ("w", 17), ("x", 45), ("y", 21), ("z", 44),
    ("1", 2), ("2", 3), ("3", 4), ("4", 5), ("5", 6), ("6", 7), ("7", 8), ("8", 9), ("9", 10), ("0", 11),
];
const MODIFIERS: &[&str] = &["ctrl", "shift", "alt", "super"];

/// "Ctrl+Shift+T" -> ["ctrl","shift","t"] (lower-case, validated).
pub fn parse_combo(combo: &str) -> Result<Vec<String>> {
    let parts: Vec<String> = combo.split('+').map(|p| p.trim().to_lowercase()).collect();
    if parts.is_empty() || parts.len() > 4 || parts.iter().any(|p| !KEYS.iter().any(|(n, _)| n == p)) { return Err(AyoError::InvalidInput(format!("unknown key combination '{}'", combo.chars().take(40).collect::<String>()))); }
    let nonmod = parts.iter().filter(|p| !MODIFIERS.contains(&p.as_str())).count();
    if nonmod != 1 { return Err(AyoError::InvalidInput("a key combination needs exactly one non-modifier key".into())); }
    Ok(parts)
}

/// Combos whose effect is hard to undo or that leave the session: always need explicit approval.
pub fn is_dangerous(parts: &[String]) -> bool {
    let has = |k: &str| parts.iter().any(|p| p == k);
    has("delete") || (has("alt") && has("f4")) || (has("ctrl") && (has("q") || has("w"))) || (has("super") && has("l")) || (has("ctrl") && has("alt") && (has("backspace") || has("delete")))
}

#[async_trait]
pub trait InputBackend: Send + Sync {
    fn name(&self) -> &str;
    async fn perform(&self, a: &InputAction) -> Result<()>;
}

#[derive(Debug, Clone)]
pub struct AutomationPolicy {
    /// Applications that may receive input (case-insensitive substring of the focused window's app id).
    pub allowed_apps: Vec<String>,
    pub excluded_apps: Vec<String>,
    pub max_actions: usize,
    /// Ask before every action (recommended); dangerous key combos are always confirmed regardless.
    pub confirm_each: bool,
    pub min_interval: Duration,
}
impl Default for AutomationPolicy {
    fn default() -> Self { Self { allowed_apps: vec![], excluded_apps: ["keepassxc", "bitwarden", "1password", "seahorse", "polkit", "pinentry"].iter().map(|s| s.to_string()).collect(), max_actions: 200, confirm_each: true, min_interval: Duration::from_millis(50) } }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionLog { pub action: String, pub app: String, pub outcome: String }

pub struct AutomationSession {
    pub id: String,
    policy: AutomationPolicy,
    backend: Arc<dyn InputBackend>,
    stop: CancellationToken,
    count: AtomicUsize,
    last: Mutex<Option<Instant>>,
    log: Mutex<Vec<ActionLog>>,
}

fn matches_any(list: &[String], app: &str) -> bool { let a = app.to_lowercase(); list.iter().any(|e| { let e = e.trim().to_lowercase(); !e.is_empty() && a.contains(&e) }) }

impl AutomationSession {
    pub fn stopped(&self) -> bool { self.stop.is_cancelled() }
    pub fn actions_performed(&self) -> usize { self.count.load(Ordering::SeqCst) }
    pub fn log(&self) -> Vec<ActionLog> { self.log.lock().unwrap().clone() }
    pub fn emergency_stop(&self) { self.stop.cancel(); }

    fn record(&self, a: &InputAction, app: &str, outcome: &str) { self.log.lock().unwrap().push(ActionLog { action: a.describe(), app: app.into(), outcome: outcome.into() }); }

    fn validate(&self, a: &InputAction) -> Result<bool> {
        let bad = |m: &str| Err(AyoError::InvalidInput(m.to_string()));
        let mut dangerous = false;
        match a {
            InputAction::MoveMouse { x, y } => { if !(0..=16_384).contains(x) || !(0..=16_384).contains(y) { return bad("pointer coordinates are out of range"); } }
            InputAction::Click { .. } => {}
            InputAction::Scroll { dx, dy } => { if dx.abs() > 50 || dy.abs() > 50 { return bad("scroll amount is too large (max 50)"); } }
            InputAction::TypeText { text } => {
                if text.is_empty() || text.chars().count() > 500 { return bad("typed text must be 1-500 characters"); }
                if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') { return bad("text contains control characters"); }
                if looks_sensitive(text) { return Err(AyoError::PermissionDenied("AYO never types passwords, keys or other secrets".into())); }
            }
            InputAction::Key { combo } => { dangerous = is_dangerous(&parse_combo(combo)?); }
        }
        Ok(dangerous)
    }

    /// Perform one action, if and only if every check passes. `focus` is the window that currently has keyboard focus.
    pub async fn perform(&self, action: &InputAction, focus: &WindowInfo, gate: &dyn ConfirmationGate) -> Result<()> {
        if self.stop.is_cancelled() { return Err(AyoError::Cancelled); }
        let app = focus.app_id.as_str();
        let deny = |why: String| -> Result<()> { self.record(action, app, &format!("refused: {why}")); Err(AyoError::PermissionDenied(why)) };
        if self.count.load(Ordering::SeqCst) >= self.policy.max_actions { return deny(format!("this session reached its limit of {} actions", self.policy.max_actions)); }
        if matches_any(&self.policy.excluded_apps, app) { return deny(format!("{app} is excluded from automation")); }
        if !matches_any(&self.policy.allowed_apps, app) { return deny(format!("{app} is not one of the applications this session may control")); }
        let dangerous = match self.validate(action) { Ok(d) => d, Err(e) => { self.record(action, app, &format!("refused: {e}")); return Err(e); } };
        if self.policy.confirm_each || dangerous {
            let req = ConfirmationRequest { id: uuid::Uuid::new_v4().to_string(), tool: "input".into(), summary: format!("{} in {app}{}", action.describe(), if dangerous { " (potentially destructive)" } else { "" }), paths: vec![] };
            if !gate.confirm(req, &self.stop).await {
                if self.stop.is_cancelled() { return Err(AyoError::Cancelled); }
                self.record(action, app, "declined");
                return Err(AyoError::NotApproved(action.describe()));
            }
        }
        // Rate limit.
        let wait = { let last = self.last.lock().unwrap(); last.map(|t| self.policy.min_interval.saturating_sub(t.elapsed())) };
        if let Some(w) = wait.filter(|w| !w.is_zero()) { tokio::select! { biased; _ = self.stop.cancelled() => return Err(AyoError::Cancelled), _ = tokio::time::sleep(w) => {} } }
        // Check once more right before acting: the stop may have been pressed while waiting.
        let res = tokio::select! { biased; _ = self.stop.cancelled() => Err(AyoError::Cancelled), r = self.backend.perform(action) => r };
        *self.last.lock().unwrap() = Some(Instant::now());
        match &res {
            Ok(()) => { self.count.fetch_add(1, Ordering::SeqCst); self.record(action, app, "done"); }
            Err(e) => self.record(action, app, &format!("failed: {e}")),
        }
        res
    }
}

/// Owns the sessions and the global emergency stop (bound to a shortcut by the desktop shell).
#[derive(Default)]
pub struct AutomationManager { sessions: Mutex<HashMap<String, Arc<AutomationSession>>>, halted: Mutex<bool> }

impl AutomationManager {
    pub fn new() -> Self { Self::default() }
    pub fn start_session(&self, policy: AutomationPolicy, backend: Arc<dyn InputBackend>) -> Result<Arc<AutomationSession>> {
        if *self.halted.lock().unwrap() { return Err(AyoError::PermissionDenied("automation was emergency-stopped; re-enable it in Settings first".into())); }
        if policy.allowed_apps.iter().all(|a| a.trim().is_empty()) { return Err(AyoError::InvalidInput("choose at least one application the session may control".into())); }
        let s = Arc::new(AutomationSession { id: uuid::Uuid::new_v4().to_string(), policy, backend, stop: CancellationToken::new(), count: AtomicUsize::new(0), last: Mutex::new(None), log: Mutex::new(vec![]) });
        self.sessions.lock().unwrap().insert(s.id.clone(), s.clone());
        Ok(s)
    }
    pub fn get(&self, id: &str) -> Option<Arc<AutomationSession>> { self.sessions.lock().unwrap().get(id).cloned() }
    pub fn end_session(&self, id: &str) { if let Some(s) = self.sessions.lock().unwrap().remove(id) { s.emergency_stop(); } }
    /// Stops every session immediately and refuses new ones until `reset`.
    pub fn emergency_stop_all(&self) -> usize {
        *self.halted.lock().unwrap() = true;
        let all: Vec<_> = self.sessions.lock().unwrap().drain().map(|(_, s)| s).collect();
        for s in &all { s.emergency_stop(); }
        all.len()
    }
    pub fn reset(&self) { *self.halted.lock().unwrap() = false; }
    pub fn is_halted(&self) -> bool { *self.halted.lock().unwrap() }
}

/// Real backend: drives `ydotool` (needs the `ydotoold` daemon and /dev/uinput access). Unverified without hardware.
pub struct YdotoolBackend { pub path: PathBuf, pub socket: Option<PathBuf> }

impl YdotoolBackend {
    pub fn detect() -> Option<Self> { crate::fileops::find_program("ydotool").map(|path| Self { path, socket: None }) }

    pub fn args_for(a: &InputAction) -> Result<Vec<Vec<String>>> {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        Ok(match a {
            InputAction::MoveMouse { x, y } => vec![s(&["mousemove", "--absolute", "-x", &x.to_string(), "-y", &y.to_string()])],
            InputAction::Click { button, double } => { let code = match button { MouseButton::Left => "0xC0", MouseButton::Right => "0xC1", MouseButton::Middle => "0xC2" }; let one = s(&["click", code]); if *double { vec![one.clone(), one] } else { vec![one] } }
            InputAction::Scroll { dx, dy } => vec![s(&["mousemove", "--wheel", "-x", &dx.to_string(), "-y", &dy.to_string()])],
            InputAction::TypeText { text } => vec![vec!["type".into(), "--key-delay".into(), "12".into(), "--".into(), text.clone()]],
            InputAction::Key { combo } => {
                let parts = parse_combo(combo)?;
                let code = |k: &str| KEYS.iter().find(|(n, _)| *n == k).map(|(_, c)| *c).unwrap_or(0);
                let mut args = vec!["key".to_string()];
                args.extend(parts.iter().map(|p| format!("{}:1", code(p))));
                args.extend(parts.iter().rev().map(|p| format!("{}:0", code(p))));
                vec![args]
            }
        })
    }
}

#[async_trait]
impl InputBackend for YdotoolBackend {
    fn name(&self) -> &str { "ydotool" }
    async fn perform(&self, a: &InputAction) -> Result<()> {
        for args in Self::args_for(a)? {
            let mut cmd = tokio::process::Command::new(&self.path);
            cmd.args(&args).env_clear().stdin(std::process::Stdio::null()).kill_on_drop(true);
            if let Some(sock) = &self.socket { cmd.env("YDOTOOL_SOCKET", sock); } else if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR") { cmd.env("XDG_RUNTIME_DIR", rt); }
            let out = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await.map_err(|_| AyoError::Timeout(10))?.map_err(|e| AyoError::Tool(format!("cannot run ydotool: {e}")))?;
            if !out.status.success() { return Err(AyoError::Tool(format!("ydotool failed: {}. Is ydotoold running and is /dev/uinput accessible?", String::from_utf8_lossy(&out.stderr).trim()))); }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        Ok(())
    }
}
