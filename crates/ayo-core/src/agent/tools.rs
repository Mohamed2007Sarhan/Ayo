//! Structured agent tools.
//!
//! Two-phase design: `prepare` parses + validates a model-supplied call and resolves every path
//! (no side effects), producing a `Prepared` action with a risk level and a human-readable summary
//! built from the *resolved* paths. After any required confirmation, `execute` re-validates and runs it.
//! There is no generic "run this shell string" tool.
use super::path_policy::PathPolicy;
use crate::ai::types::ToolDefinition;
use crate::{AyoError, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

pub const DEFAULT_READ_BYTES: usize = 256 * 1024;
pub const MAX_READ_BYTES: usize = 1024 * 1024;
pub const MAX_WRITE_BYTES: usize = 2 * 1024 * 1024;
const MAX_LIST: usize = 500;
const MAX_SEARCH_RESULTS: usize = 500;
const MAX_SEARCH_VISITED: usize = 100_000;
const MAX_SEARCH_DEPTH: usize = 8;
const MAX_COPY_FILES: usize = 10_000;
const MAX_COPY_BYTES: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk { Normal, Confirm }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmLevel {
    /// Confirm only destructive actions (delete, overwrite). Default.
    Destructive,
    /// Confirm every action that changes the filesystem.
    AllWrites,
}

#[derive(Debug, Clone)]
pub enum Action {
    ListDir { path: PathBuf, show_hidden: bool },
    ReadFile { path: PathBuf, max_bytes: usize },
    SearchFiles { root: PathBuf, pattern: String, max_results: usize },
    CreateDir { path: PathBuf },
    WriteFile { path: PathBuf, content: String, overwrite: bool },
    MovePath { from: PathBuf, to: PathBuf },
    CopyPath { from: PathBuf, to: PathBuf },
    DeletePath { path: PathBuf },
    RunCommand { program: String, args: Vec<String> },
    OpenApp { app: String, path: Option<PathBuf>, url: Option<String> },
}

#[derive(Debug, Clone)]
pub struct Prepared {
    pub tool: String,
    pub action: Action,
    pub risk: Risk,
    pub summary: String,
    pub paths: Vec<String>,
}

// ---------- application launcher allowlist ----------

#[derive(Debug, Clone)]
pub struct AppSpec {
    /// Logical name the model uses, e.g. "terminal".
    pub name: String,
    /// Candidate executables in preference order (absolute path, or a name looked up in /usr/bin:/bin:/usr/local/bin:/snap/bin).
    pub candidates: Vec<String>,
    /// Arguments placed before the file/URL (e.g. `--writer`).
    pub fixed_args: Vec<String>,
    pub takes_path: bool,
    pub takes_url: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AppPolicy { apps: Vec<AppSpec> }

impl AppPolicy {
    pub fn new() -> Self { Self::default() }
    pub fn with_app(mut self, name: &str, candidates: &[&str], fixed_args: &[&str], takes_path: bool, takes_url: bool) -> Self {
        self.apps.push(AppSpec { name: name.into(), candidates: candidates.iter().map(|s| s.to_string()).collect(), fixed_args: fixed_args.iter().map(|s| s.to_string()).collect(), takes_path, takes_url });
        self
    }
    /// Common GNOME/Ubuntu applications. Only those actually installed can be launched.
    pub fn default_desktop() -> Self {
        Self::new()
            .with_app("terminal", &["ptyxis", "gnome-terminal", "kgx", "kitty", "konsole", "xterm"], &[], false, false)
            .with_app("files", &["nautilus", "dolphin", "thunar"], &[], true, false)
            .with_app("browser", &["firefox", "google-chrome", "chromium", "brave-browser"], &[], false, true)
            .with_app("editor", &["code", "gedit", "gnome-text-editor", "kate"], &[], true, false)
            .with_app("writer", &["libreoffice"], &["--writer"], true, false)
            .with_app("pdf_viewer", &["evince", "papers", "okular"], &[], true, false)
            .with_app("calculator", &["gnome-calculator", "kcalc"], &[], false, false)
    }
    pub fn names(&self) -> Vec<&str> { self.apps.iter().map(|a| a.name.as_str()).collect() }
    fn get(&self, name: &str) -> Option<&AppSpec> { self.apps.iter().find(|a| a.name == name) }
    pub fn is_empty(&self) -> bool { self.apps.is_empty() }
}

fn locate_app(candidates: &[String]) -> Option<PathBuf> {
    for c in candidates {
        let p = Path::new(c);
        if p.is_absolute() { if p.is_file() { return Some(p.to_path_buf()); } continue; }
        for dir in ["/usr/bin", "/bin", "/usr/local/bin", "/snap/bin"] { let f = Path::new(dir).join(c); if f.is_file() { return Some(f); } }
    }
    None
}

fn valid_url(u: &str) -> Result<()> {
    let ok = (u.starts_with("https://") || u.starts_with("http://")) && u.len() <= 2048 && !u.chars().any(|c| c.is_whitespace() || c.is_control());
    let host = u.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("");
    if !ok || host.is_empty() || host.contains('@') { return Err(AyoError::InvalidInput("only plain http(s) URLs without credentials are allowed".into())); }
    Ok(())
}

// ---------- command allowlist ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Positional { None, Numbers, Paths }

#[derive(Debug, Clone)]
pub struct CommandSpec {
    pub program: String,
    /// Single-letter flags that take no value (may be combined: `-la`).
    pub short_flags: String,
    /// Single-letter flags that take a numeric value as the next argument (`-n 5`).
    pub numeric_flags: String,
    /// Long flags (without leading dashes) that take no value.
    pub long_flags: Vec<String>,
    /// Allow `-5` style numeric flags (`head -5`).
    pub bare_number_flag: bool,
    pub positional: Positional,
}

impl CommandSpec {
    pub fn new(program: &str, short: &str, numeric: &str, positional: Positional) -> Self {
        Self { program: program.into(), short_flags: short.into(), numeric_flags: numeric.into(), long_flags: vec![], bare_number_flag: false, positional }
    }
}

#[derive(Debug, Clone)]
pub struct CommandPolicy {
    specs: Vec<CommandSpec>,
    pub timeout: Duration,
    pub max_output: usize,
}

impl CommandPolicy {
    /// Read-only inspection utilities. No shell, no privilege escalation, no network tools.
    pub fn default_readonly() -> Self {
        use Positional::*;
        Self {
            specs: vec![
                CommandSpec::new("ls", "lahtSrd1F", "", Paths),
                CommandSpec::new("pwd", "", "", None),
                CommandSpec::new("date", "", "", None),
                CommandSpec::new("uname", "amrsn", "", None),
                CommandSpec::new("whoami", "", "", None),
                CommandSpec::new("hostname", "", "", None),
                CommandSpec::new("df", "hT", "", None),
                CommandSpec::new("du", "hsc", "d", Paths),
                CommandSpec::new("wc", "lwcm", "", Paths),
                CommandSpec { bare_number_flag: true, ..CommandSpec::new("head", "", "nc", Paths) },
                CommandSpec { bare_number_flag: true, ..CommandSpec::new("tail", "", "nc", Paths) },
                CommandSpec::new("file", "bi", "", Paths),
                CommandSpec::new("stat", "", "", Paths),
            ],
            timeout: Duration::from_secs(10),
            max_output: 64 * 1024,
        }
    }

    pub fn empty() -> Self { Self { specs: vec![], timeout: Duration::from_secs(10), max_output: 64 * 1024 } }
    pub fn with_spec(mut self, s: CommandSpec) -> Self { self.specs.push(s); self }
    pub fn with_timeout(mut self, t: Duration) -> Self { self.timeout = t; self }
    pub fn allowed_programs(&self) -> Vec<&str> { self.specs.iter().map(|s| s.program.as_str()).collect() }
    fn get(&self, program: &str) -> Option<&CommandSpec> { self.specs.iter().find(|s| s.program == program) }
}

fn locate_program(name: &str) -> Result<PathBuf> {
    for dir in ["/usr/bin", "/bin", "/usr/local/bin"] {
        let p = Path::new(dir).join(name);
        if p.is_file() { return Ok(p); }
    }
    Err(AyoError::Tool(format!("'{name}' is not installed")))
}

// ---------- argument structs ----------

#[derive(Deserialize)] #[serde(deny_unknown_fields)]
struct ListDirArgs { path: String, #[serde(default)] show_hidden: bool }
#[derive(Deserialize)] #[serde(deny_unknown_fields)]
struct ReadFileArgs { path: String, #[serde(default)] max_bytes: Option<usize> }
#[derive(Deserialize)] #[serde(deny_unknown_fields)]
struct SearchArgs { root: String, pattern: String, #[serde(default)] max_results: Option<usize> }
#[derive(Deserialize)] #[serde(deny_unknown_fields)]
struct PathArg { path: String }
#[derive(Deserialize)] #[serde(deny_unknown_fields)]
struct WriteArgs { path: String, content: String, #[serde(default)] overwrite: bool }
#[derive(Deserialize)] #[serde(deny_unknown_fields)]
struct FromTo { from: String, to: String }
#[derive(Deserialize)] #[serde(deny_unknown_fields)]
struct OpenAppArgs { app: String, #[serde(default)] path: Option<String>, #[serde(default)] url: Option<String> }
#[derive(Deserialize)] #[serde(deny_unknown_fields)]
struct RunArgs { program: String, #[serde(default)] args: Vec<String> }

fn parse<T: DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|e| AyoError::InvalidInput(format!("invalid arguments: {e}")))
}

fn s(p: &Path) -> String { p.display().to_string() }

pub struct ToolExecutor {
    policy: PathPolicy,
    commands: CommandPolicy,
    level: ConfirmLevel,
    trash_dir: PathBuf,
    apps: AppPolicy,
}

impl ToolExecutor {
    pub fn new(policy: PathPolicy, commands: CommandPolicy, level: ConfirmLevel, trash_dir: PathBuf) -> Self {
        Self { policy, commands, level, trash_dir, apps: AppPolicy::new() }
    }

    /// Enable the `open_app` tool for these applications (none by default).
    pub fn with_apps(mut self, apps: AppPolicy) -> Self { self.apps = apps; self }

    pub fn policy(&self) -> &PathPolicy { &self.policy }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        let t = |name: &str, desc: &str, props: Value, req: &[&str]| ToolDefinition {
            name: name.into(),
            description: desc.into(),
            parameters: json!({"type":"object","properties":props,"required":req,"additionalProperties":false}),
        };
        let path = json!({"type":"string","description":"Absolute path, or starting with ~/"});
        let mut defs = vec![
            t("list_dir", "List the entries of a directory.", json!({"path":path,"show_hidden":{"type":"boolean"}}), &["path"]),
            t("read_file", "Read a UTF-8 text file (size-limited). Binary files are refused.", json!({"path":path,"max_bytes":{"type":"integer","minimum":1}}), &["path"]),
            t("search_files", "Find files under a folder whose NAME matches a pattern (substring, or glob with *). Does not follow symlinks.", json!({"root":path,"pattern":{"type":"string"},"max_results":{"type":"integer","minimum":1}}), &["root","pattern"]),
            t("create_dir", "Create a new directory (parent must exist).", json!({"path":path}), &["path"]),
            t("write_file", "Create a text file. Overwriting an existing file needs overwrite=true and user confirmation.", json!({"path":path,"content":{"type":"string"},"overwrite":{"type":"boolean"}}), &["path","content"]),
            t("move_path", "Move or rename a file/folder. Fails if the destination exists.", json!({"from":path,"to":path}), &["from","to"]),
            t("copy_path", "Copy a file/folder. Fails if the destination exists. Symlinks are skipped.", json!({"from":path,"to":path}), &["from","to"]),
            t("delete_path", "Move a file/folder to the Trash (recoverable). Always requires user confirmation.", json!({"path":path}), &["path"]),
            t("run_command", &format!("Run a read-only system utility (no shell). Allowed programs: {}.", self.commands.allowed_programs().join(", ")),
              json!({"program":{"type":"string"},"args":{"type":"array","items":{"type":"string"}}}), &["program"]),
        ];
        if !self.apps.is_empty() {
            defs.push(t("open_app", &format!("Open an application, optionally with a file or (for the browser) a URL. Opening a URL always requires user confirmation. Apps: {}.", self.apps.names().join(", ")),
                json!({"app":{"type":"string"},"path":{"type":"string","description":"Absolute path or ~/..."},"url":{"type":"string"}}), &["app"]));
        }
        defs
    }

    fn write_risk(&self) -> Risk { if self.level == ConfirmLevel::AllWrites { Risk::Confirm } else { Risk::Normal } }

    fn not_a_root(&self, p: &Path, what: &str) -> Result<()> {
        if self.policy.is_root(p) { Err(AyoError::PermissionDenied(format!("refusing to {what} a top-level allowed folder ({})", p.display()))) } else { Ok(()) }
    }

    /// Validate and resolve a tool call without performing it.
    pub fn prepare(&self, name: &str, args_json: &str) -> Result<Prepared> {
        let raw = if args_json.trim().is_empty() { "{}" } else { args_json };
        let v: Value = serde_json::from_str(raw).map_err(|e| AyoError::InvalidInput(format!("arguments are not valid JSON: {e}")))?;
        let mk = |action: Action, risk: Risk, summary: String, paths: Vec<String>| Prepared { tool: name.into(), action, risk, summary, paths };
        match name {
            "list_dir" => {
                let a: ListDirArgs = parse(v)?;
                let p = self.policy.resolve_existing(&a.path)?;
                if !p.is_dir() { return Err(AyoError::InvalidInput(format!("{} is not a directory", p.display()))); }
                Ok(mk(Action::ListDir { path: p.clone(), show_hidden: a.show_hidden }, Risk::Normal, format!("List {}", p.display()), vec![s(&p)]))
            }
            "read_file" => {
                let a: ReadFileArgs = parse(v)?;
                let p = self.policy.resolve_existing(&a.path)?;
                if !p.is_file() { return Err(AyoError::InvalidInput(format!("{} is not a regular file", p.display()))); }
                let max = a.max_bytes.unwrap_or(DEFAULT_READ_BYTES).clamp(1, MAX_READ_BYTES);
                Ok(mk(Action::ReadFile { path: p.clone(), max_bytes: max }, Risk::Normal, format!("Read {}", p.display()), vec![s(&p)]))
            }
            "search_files" => {
                let a: SearchArgs = parse(v)?;
                let root = self.policy.resolve_existing(&a.root)?;
                if !root.is_dir() { return Err(AyoError::InvalidInput(format!("{} is not a directory", root.display()))); }
                let pat = a.pattern.trim().to_string();
                if pat.is_empty() || pat.len() > 200 { return Err(AyoError::InvalidInput("pattern must be 1-200 characters".into())); }
                let max = a.max_results.unwrap_or(100).clamp(1, MAX_SEARCH_RESULTS);
                Ok(mk(Action::SearchFiles { root: root.clone(), pattern: pat.clone(), max_results: max }, Risk::Normal, format!("Search {} for '{}'", root.display(), pat), vec![s(&root)]))
            }
            "create_dir" => {
                let a: PathArg = parse(v)?;
                let p = self.policy.resolve_new(&a.path)?;
                Ok(mk(Action::CreateDir { path: p.clone() }, self.write_risk(), format!("Create folder {}", p.display()), vec![s(&p)]))
            }
            "write_file" => {
                let a: WriteArgs = parse(v)?;
                if a.content.len() > MAX_WRITE_BYTES { return Err(AyoError::InvalidInput(format!("content exceeds {} bytes", MAX_WRITE_BYTES))); }
                let p = self.policy.resolve_new(&a.path)?;
                let exists = p.exists();
                if exists && p.is_dir() { return Err(AyoError::InvalidInput(format!("{} is a directory", p.display()))); }
                if exists && !a.overwrite { return Err(AyoError::InvalidInput(format!("{} already exists; set overwrite=true to replace it (requires confirmation)", p.display()))); }
                let (risk, verb) = if exists { (Risk::Confirm, "OVERWRITE") } else { (self.write_risk(), "Create") };
                Ok(mk(Action::WriteFile { path: p.clone(), content: a.content.clone(), overwrite: exists }, risk, format!("{verb} file {} ({} bytes)", p.display(), a.content.len()), vec![s(&p)]))
            }
            "move_path" | "copy_path" => {
                let a: FromTo = parse(v)?;
                let from = self.policy.resolve_existing(&a.from)?;
                let to = self.policy.resolve_new(&a.to)?;
                if name == "move_path" { self.not_a_root(&from, "move")?; }
                if to.exists() { return Err(AyoError::InvalidInput(format!("destination {} already exists", to.display()))); }
                if to.starts_with(&from) { return Err(AyoError::InvalidInput("destination is inside the source".into())); }
                let (action, verb) = if name == "move_path" { (Action::MovePath { from: from.clone(), to: to.clone() }, "Move") } else { (Action::CopyPath { from: from.clone(), to: to.clone() }, "Copy") };
                Ok(mk(action, self.write_risk(), format!("{verb} {} → {}", from.display(), to.display()), vec![s(&from), s(&to)]))
            }
            "delete_path" => {
                let a: PathArg = parse(v)?;
                let p = self.policy.resolve_existing(&a.path)?;
                self.not_a_root(&p, "delete")?;
                let what = if p.is_dir() { "folder and everything inside it" } else { "file" };
                Ok(mk(Action::DeletePath { path: p.clone() }, Risk::Confirm, format!("Move {what} to Trash: {}", p.display()), vec![s(&p)]))
            }
            "run_command" => {
                let a: RunArgs = parse(v)?;
                let spec = self.commands.get(&a.program).ok_or_else(|| AyoError::PermissionDenied(format!(
                    "'{}' is not an allowed command. Allowed: {}", a.program.chars().take(40).collect::<String>(), self.commands.allowed_programs().join(", "))))?;
                let args = self.validate_args(spec, &a.args)?;
                Ok(mk(Action::RunCommand { program: a.program.clone(), args: args.clone() }, Risk::Normal, format!("Run: {} {}", a.program, args.join(" ")), vec![]))
            }
            "open_app" => {
                let a: OpenAppArgs = parse(v)?;
                let spec = self.apps.get(&a.app).ok_or_else(|| AyoError::PermissionDenied(format!("'{}' is not an allowed application. Allowed: {}", a.app.chars().take(40).collect::<String>(), self.apps.names().join(", "))))?;
                if a.path.is_some() && a.url.is_some() { return Err(AyoError::InvalidInput("give either a path or a url, not both".into())); }
                let path = match &a.path { Some(p) => { if !spec.takes_path { return Err(AyoError::InvalidInput(format!("{} cannot open files", spec.name))); } Some(self.policy.resolve_existing(p)?) } None => None };
                if let Some(u) = &a.url { if !spec.takes_url { return Err(AyoError::InvalidInput(format!("{} cannot open URLs", spec.name))); } valid_url(u)?; }
                if locate_app(&spec.candidates).is_none() { return Err(AyoError::Tool(format!("no installed program found for '{}' (looked for: {})", spec.name, spec.candidates.join(", ")))); }
                let (risk, summary) = match (&path, &a.url) {
                    (_, Some(u)) => (Risk::Confirm, format!("Open {} at URL {u}", spec.name)),
                    (Some(p), _) => (Risk::Normal, format!("Open {} with {}", spec.name, p.display())),
                    _ => (Risk::Normal, format!("Open {}", spec.name)),
                };
                let paths = path.iter().map(|p| s(p)).collect();
                Ok(mk(Action::OpenApp { app: a.app.clone(), path, url: a.url.clone() }, risk, summary, paths))
            }
            other => Err(AyoError::InvalidInput(format!("unknown tool '{}'", other.chars().take(40).collect::<String>()))),
        }
    }

    fn validate_args(&self, spec: &CommandSpec, args: &[String]) -> Result<Vec<String>> {
        let bad = |m: String| Err(AyoError::PermissionDenied(m));
        if args.len() > 32 { return bad("too many arguments".into()); }
        let mut out = Vec::new();
        let mut expect_number = false;
        for a in args {
            if a.contains('\0') || a.contains('\n') || a.len() > 4096 { return bad("argument contains forbidden characters or is too long".into()); }
            if expect_number {
                if a.is_empty() || a.len() > 9 || !a.chars().all(|c| c.is_ascii_digit()) { return bad(format!("expected a number, got '{a}'")); }
                out.push(a.clone());
                expect_number = false;
                continue;
            }
            if a == "--" || a == "-" { return bad("'-' and '--' are not allowed".into()); }
            if let Some(long) = a.strip_prefix("--") {
                if spec.long_flags.iter().any(|f| f == long) { out.push(a.clone()); continue; }
                return bad(format!("flag '{a}' is not allowed for {}", spec.program));
            }
            if let Some(short) = a.strip_prefix('-') {
                if spec.bare_number_flag && !short.is_empty() && short.len() <= 9 && short.chars().all(|c| c.is_ascii_digit()) { out.push(a.clone()); continue; }
                let chars: Vec<char> = short.chars().collect();
                for (i, c) in chars.iter().enumerate() {
                    if spec.short_flags.contains(*c) { continue; }
                    if spec.numeric_flags.contains(*c) {
                        if i + 1 != chars.len() { return bad(format!("flag -{c} takes a value and must come last in '{a}'")); }
                        expect_number = true;
                        continue;
                    }
                    return bad(format!("flag '-{c}' is not allowed for {}", spec.program));
                }
                out.push(a.clone());
                continue;
            }
            match spec.positional {
                Positional::None => return bad(format!("{} does not take positional arguments", spec.program)),
                Positional::Numbers => {
                    if a.is_empty() || !a.chars().all(|c| c.is_ascii_digit()) { return bad(format!("expected a number, got '{a}'")); }
                    out.push(a.clone());
                }
                Positional::Paths => out.push(s(&self.policy.resolve_existing(a)?)), // canonical path is what runs
            }
        }
        if expect_number { return bad("a flag is missing its numeric value".into()); }
        Ok(out)
    }

    /// Re-validate immediately before use (narrows the TOCTOU window; paths must resolve identically).
    fn revalidate(&self, a: &Action) -> Result<()> {
        let same_existing = |p: &Path| -> Result<()> {
            let r = self.policy.resolve_existing(&s(p))?;
            if r == p { Ok(()) } else { Err(AyoError::PermissionDenied(format!("{} changed since it was approved", p.display()))) }
        };
        let same_new = |p: &Path| -> Result<()> {
            let r = self.policy.resolve_new(&s(p))?;
            if r == p { Ok(()) } else { Err(AyoError::PermissionDenied(format!("{} changed since it was approved", p.display()))) }
        };
        match a {
            Action::ListDir { path, .. } | Action::ReadFile { path, .. } | Action::DeletePath { path } => same_existing(path),
            Action::SearchFiles { root, .. } => same_existing(root),
            Action::CreateDir { path } | Action::WriteFile { path, .. } => if path.exists() { same_existing(path) } else { same_new(path) },
            Action::MovePath { from, to } | Action::CopyPath { from, to } => { same_existing(from)?; same_new(to) }
            Action::RunCommand { .. } | Action::OpenApp { path: None, .. } => Ok(()),
            Action::OpenApp { path: Some(p), .. } => same_existing(p),
        }
    }

    /// Execute a prepared action. The caller is responsible for having obtained confirmation if `risk == Confirm`.
    pub async fn execute(&self, p: &Prepared, cancel: &CancellationToken) -> Result<String> {
        if cancel.is_cancelled() { return Err(AyoError::Cancelled); }
        self.revalidate(&p.action)?;
        match &p.action {
            Action::RunCommand { program, args } => self.run_command(program, args, cancel).await,
            Action::OpenApp { app, path, url } => self.open_app(app, path.as_deref(), url.as_deref()),
            other => {
                let a = other.clone();
                let policy = self.policy.clone();
                let trash = self.trash_dir.clone();
                tokio::task::spawn_blocking(move || run_fs(&policy, &trash, a)).await.map_err(|e| AyoError::Tool(format!("task failed: {e}")))?
            }
        }
    }

    /// Launch a GUI application detached from AYO. The desktop session variables are passed through (GUI apps need them);
    /// everything else is dropped, no shell is involved, and output is discarded.
    fn open_app(&self, app: &str, path: Option<&Path>, url: Option<&str>) -> Result<String> {
        let spec = self.apps.get(app).ok_or_else(|| AyoError::PermissionDenied("application not allowed".into()))?;
        let exe = locate_app(&spec.candidates).ok_or_else(|| AyoError::Tool(format!("'{app}' is not installed")))?;
        let mut cmd = std::process::Command::new(&exe);
        cmd.args(&spec.fixed_args);
        if let Some(p) = path { cmd.arg(p); }
        if let Some(u) = url { cmd.arg(u); }
        cmd.env_clear().env("PATH", "/usr/bin:/bin:/usr/local/bin:/snap/bin");
        for k in ["HOME", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "XAUTHORITY", "LANG"] {
            if let Ok(v) = std::env::var(k) { cmd.env(k, v); }
        }
        cmd.current_dir(self.policy.home()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let child = cmd.spawn().map_err(|e| AyoError::Tool(format!("could not start {}: {e}", exe.display())))?;
        let pid = child.id();
        // Reap in the background so the launched app never becomes a zombie of ours.
        std::thread::spawn(move || { let mut c = child; let _ = c.wait(); });
        Ok(format!("Started {app} (pid {pid})"))
    }

    async fn run_command(&self, program: &str, args: &[String], cancel: &CancellationToken) -> Result<String> {
        let exe = locate_program(program)?;
        let cwd = self.policy.roots().first().cloned().unwrap_or_else(|| self.policy.home().to_path_buf());
        let mut cmd = tokio::process::Command::new(exe);
        cmd.args(args).current_dir(cwd).env_clear().env("PATH", "/usr/bin:/bin").env("LC_ALL", "C.UTF-8")
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| AyoError::Tool(format!("failed to start {program}: {e}")))?;
        let mut out = child.stdout.take().ok_or_else(|| AyoError::Tool("no stdout".into()))?;
        let mut err = child.stderr.take().ok_or_else(|| AyoError::Tool("no stderr".into()))?;
        let cap = self.commands.max_output;
        let read = async {
            // Drain both pipes to EOF (so the child never blocks on a full pipe) but keep only `cap` bytes.
            let (a, b) = tokio::join!(read_capped(&mut out, cap), read_capped(&mut err, cap));
            Ok::<_, std::io::Error>((a?, b?))
        };
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(AyoError::Cancelled),
            _ = tokio::time::sleep(self.commands.timeout) => Err(AyoError::Timeout(self.commands.timeout.as_secs())),
            r = read => r.map_err(|e| AyoError::Io(e.to_string())),
        };
        let ((ob, out_trunc), (eb, _)) = match result {
            Ok(v) => v,
            Err(e) => { let _ = child.start_kill(); let _ = child.wait().await; return Err(e); }
        };
        drop((out, err)); // close pipes so a chatty child gets SIGPIPE instead of blocking
        let status = match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
            Ok(r) => r.map_err(|e| AyoError::Io(e.to_string()))?,
            Err(_) => { let _ = child.start_kill(); let _ = child.wait().await; return Err(AyoError::Timeout(5)); }
        };
        let mut text = format!("exit code: {}\n", status.code().map(|c| c.to_string()).unwrap_or_else(|| "signal".into()));
        text.push_str("--- stdout ---\n");
        text.push_str(&String::from_utf8_lossy(&ob));
        if out_trunc { text.push_str("\n[output truncated]"); }
        if !eb.is_empty() { text.push_str("\n--- stderr ---\n"); text.push_str(&String::from_utf8_lossy(&eb)); }
        Ok(text)
    }
}

/// Read to EOF, retaining at most `cap` bytes. Returns (bytes, truncated).
async fn read_capped<R: tokio::io::AsyncRead + Unpin>(r: &mut R, cap: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let (mut buf, mut chunk, mut truncated) = (Vec::new(), [0u8; 8192], false);
    loop {
        let n = r.read(&mut chunk).await?;
        if n == 0 { return Ok((buf, truncated)); }
        let room = cap.saturating_sub(buf.len());
        if n > room { truncated = true; }
        buf.extend_from_slice(&chunk[..n.min(room)]);
    }
}

// ---------- synchronous filesystem implementations ----------

fn run_fs(policy: &PathPolicy, trash_dir: &Path, a: Action) -> Result<String> {
    match a {
        Action::ListDir { path, show_hidden } => list_dir(&path, show_hidden),
        Action::ReadFile { path, max_bytes } => read_file(&path, max_bytes),
        Action::SearchFiles { root, pattern, max_results } => search(policy, &root, &pattern, max_results),
        Action::CreateDir { path } => {
            if path.is_dir() { return Ok(format!("{} already exists", path.display())); }
            std::fs::create_dir(&path)?;
            Ok(format!("Created folder {}", path.display()))
        }
        Action::WriteFile { path, content, overwrite } => write_file(&path, &content, overwrite),
        Action::MovePath { from, to } => match std::fs::rename(&from, &to) {
            Ok(()) => Ok(format!("Moved {} → {}", from.display(), to.display())),
            Err(e) if e.raw_os_error() == Some(18) => Err(AyoError::Tool("cannot move across filesystems; copy it instead and then delete the original".into())),
            Err(e) => Err(e.into()),
        },
        Action::CopyPath { from, to } => {
            let mut counter = (0usize, 0u64, 0usize);
            copy_tree(policy, &from, &to, &mut counter)?;
            Ok(format!("Copied {} file(s), {} bytes to {}{}", counter.0, counter.1, to.display(), if counter.2 > 0 { format!(" ({} symlink/protected item(s) skipped)", counter.2) } else { String::new() }))
        }
        Action::DeletePath { path } => trash(&path, trash_dir),
        Action::RunCommand { .. } | Action::OpenApp { .. } => Err(AyoError::Tool("internal: action routed to fs executor".into())),
    }
}

fn list_dir(path: &Path, show_hidden: bool) -> Result<String> {
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut total = 0usize;
    for e in std::fs::read_dir(path)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') { continue; }
        total += 1;
        let ft = e.file_type()?;
        let kind = if ft.is_symlink() { "symlink" } else if ft.is_dir() { "dir" } else { "file" };
        let size = if ft.is_file() { e.metadata().map(|m| format!(" {} bytes", m.len())).unwrap_or_default() } else { String::new() };
        entries.push((name.clone(), format!("{kind}\t{name}{size}")));
    }
    entries.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    let mut out = format!("{} entries in {}\n", total, path.display());
    for (_, line) in entries.iter().take(MAX_LIST) { out.push_str(line); out.push('\n'); }
    if total > MAX_LIST { out.push_str(&format!("[showing first {MAX_LIST} of {total}]\n")); }
    Ok(out)
}

fn read_file(path: &Path, max: usize) -> Result<String> {
    let f = std::fs::File::open(path)?;
    if !f.metadata()?.is_file() { return Err(AyoError::InvalidInput("not a regular file".into())); }
    let mut buf = Vec::new();
    f.take(max as u64 + 1).read_to_end(&mut buf)?;
    let truncated = buf.len() > max;
    buf.truncate(max);
    if buf.contains(&0) { return Err(AyoError::InvalidInput("file looks binary; only text files can be read".into())); }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if truncated { text.push_str(&format!("\n[truncated at {max} bytes]")); }
    Ok(text)
}

fn write_file(path: &Path, content: &str, overwrite: bool) -> Result<String> {
    use std::io::Write;
    if !overwrite {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?; // atomic "must not exist"
        f.write_all(content.as_bytes())?;
        return Ok(format!("Created {} ({} bytes)", path.display(), content.len()));
    }
    // Overwrite atomically: write a temp file next to it, then rename over the target.
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.ayo-tmp-{}", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() { let _ = std::fs::remove_file(&tmp); }
    res?;
    Ok(format!("Overwrote {} ({} bytes)", path.display(), content.len()))
}

fn glob_match(p: &[char], t: &[char]) -> bool {
    match p.split_first() {
        None => t.is_empty(),
        Some(('*', rest)) => (0..=t.len()).any(|i| glob_match(rest, &t[i..])),
        Some((c, rest)) => t.first().map_or(false, |tc| tc == c) && glob_match(rest, &t[1..]),
    }
}

fn name_matches(pattern: &str, name: &str) -> bool {
    let (p, n) = (pattern.to_lowercase(), name.to_lowercase());
    if p.contains('*') {
        glob_match(&p.chars().collect::<Vec<_>>(), &n.chars().collect::<Vec<_>>())
    } else {
        n.contains(&p)
    }
}

fn search(policy: &PathPolicy, root: &Path, pattern: &str, max: usize) -> Result<String> {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let (mut found, mut visited, mut truncated) = (Vec::<String>::new(), 0usize, false);
    'outer: while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            visited += 1;
            if visited > MAX_SEARCH_VISITED { truncated = true; break 'outer; }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() { continue; }
            let path = e.path();
            if policy.is_denied(&path) { continue; }
            if name_matches(pattern, &e.file_name().to_string_lossy()) {
                if found.len() >= max { truncated = true; break 'outer; }
                found.push(path.display().to_string());
            }
            if ft.is_dir() && depth < MAX_SEARCH_DEPTH { stack.push((path, depth + 1)); }
        }
    }
    found.sort();
    let mut out = format!("{} match(es) for '{}' under {}\n", found.len(), pattern, root.display());
    for f in &found { out.push_str(f); out.push('\n'); }
    if truncated { out.push_str("[results truncated]\n"); }
    Ok(out)
}

fn copy_tree(policy: &PathPolicy, src: &Path, dst: &Path, c: &mut (usize, u64, usize)) -> Result<()> {
    let md = std::fs::symlink_metadata(src)?;
    if md.file_type().is_symlink() || policy.is_denied(src) { c.2 += 1; return Ok(()); }
    if md.is_dir() {
        std::fs::create_dir(dst)?;
        for e in std::fs::read_dir(src)? {
            let e = e?;
            copy_tree(policy, &e.path(), &dst.join(e.file_name()), c)?;
        }
    } else if md.is_file() {
        c.0 += 1;
        c.1 += md.len();
        if c.0 > MAX_COPY_FILES || c.1 > MAX_COPY_BYTES { return Err(AyoError::Tool("copy is too large (limit 10,000 files / 1 GiB)".into())); }
        std::fs::copy(src, dst)?;
    }
    Ok(())
}

// ---------- FreeDesktop Trash ----------

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

fn iso_utc(secs: i64) -> String {
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let r = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", r / 3600, r % 3600 / 60, r % 60)
}

fn pct_encode_path(p: &str) -> String {
    let mut o = String::new();
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') { o.push(b as char); } else { o.push_str(&format!("%{b:02X}")); }
    }
    o
}

fn trash(path: &Path, trash_dir: &Path) -> Result<String> {
    use std::os::unix::fs::DirBuilderExt;
    let (files, info) = (trash_dir.join("files"), trash_dir.join("info"));
    for d in [&files, &info] { std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d)?; }
    let base = path.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| AyoError::InvalidInput("no file name".into()))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    for n in 0..1000 {
        let name = if n == 0 { base.clone() } else { format!("{base} ({n})") };
        let info_path = info.join(format!("{name}.trashinfo"));
        let dest = files.join(&name);
        if dest.symlink_metadata().is_ok() { continue; }
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&info_path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        };
        use std::io::Write;
        write!(f, "[Trash Info]\nPath={}\nDeletionDate={}\n", pct_encode_path(&path.display().to_string()), iso_utc(now))?;
        return match std::fs::rename(path, &dest) {
            Ok(()) => Ok(format!("Moved {} to Trash (recoverable from {})", path.display(), dest.display())),
            Err(e) => {
                let _ = std::fs::remove_file(&info_path);
                if e.raw_os_error() == Some(18) { Err(AyoError::Tool("cannot move to Trash across filesystems; nothing was deleted".into())) } else { Err(e.into()) }
            }
        };
    }
    Err(AyoError::Tool("could not find a free name in the Trash".into()))
}

#[cfg(test)]
mod unit {
    use super::*;
    #[test]
    fn glob() {
        assert!(name_matches("*.pdf", "Report.PDF"));
        assert!(name_matches("rep*t.pdf", "report.pdf"));
        assert!(!name_matches("*.pdf", "report.pdf.txt"));
        assert!(name_matches("port", "Report.txt"));
        assert!(!name_matches("a*b", "xab"));
    }
    #[test]
    fn dates() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00");
        assert_eq!(iso_utc(1_700_000_000), "2023-11-14T22:13:20");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00");
    }
    #[test]
    fn pct() { assert_eq!(pct_encode_path("/a b/é.txt"), "/a%20b/%C3%A9.txt"); }
}
