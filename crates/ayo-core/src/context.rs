//! Context engine: recognises what the user is doing from *authorised* signals and decides which tools to offer.
//!
//! Privacy gates (all enforced here, before any signal is examined):
//! global opt-in (default OFF) -> paused -> excluded application -> per-feature permission (titles / accessibility).
//! Window titles alone never yield high confidence. Fullscreen windows are never interrupted.
//! In incognito mode nothing is recorded in the activity history.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity { PdfStudy, Writing, Programming, SecurityResearch, Browsing, General }

impl Activity {
    pub const ALL: [Activity; 6] = [Activity::PdfStudy, Activity::Writing, Activity::Programming, Activity::SecurityResearch, Activity::Browsing, Activity::General];
    /// Tools prepared for this activity (identifiers the UI maps to panels).
    pub fn tools(self) -> &'static [&'static str] {
        match self {
            Activity::PdfStudy => &["translation_panel", "explain_selection", "summarize_page", "study_notes", "flashcards"],
            Activity::Writing => &["translation_panel", "grammar", "rewrite", "summarize_document"],
            Activity::Programming => &["code_explain", "debug_helper", "terminal_helper", "project_context"],
            Activity::SecurityResearch => &["research_terminal", "source_analysis", "test_builder", "findings_notes"],
            Activity::Browsing => &["page_summary", "translation_panel", "research_notes"],
            Activity::General => &["quick_commands"],
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    /// Desktop application id / WM class, e.g. "org.gnome.Evince".
    pub app_id: String,
    pub title: String,
    #[serde(default)] pub fullscreen: bool,
}

/// Information the user approved to read through accessibility APIs (e.g. the focused document's type).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct A11yHint { pub document_type: Option<String>, pub role: Option<String> }

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Signals { pub window: WindowInfo, #[serde(default)] pub a11y: Option<A11yHint> }

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Classification { pub activity: Activity, pub confidence: f32, pub reasons: Vec<String>, pub manual: bool }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenMode { AutoOpen, Suggest, Never }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ContextSettings {
    /// Global opt-in. OFF by default.
    pub enabled: bool,
    pub paused: bool,
    pub excluded_apps: Vec<String>,
    pub use_window_titles: bool,
    pub use_accessibility: bool,
    pub rules: HashMap<Activity, OpenMode>,
    pub min_confidence: f32,
    pub suggestion_cooldown_secs: i64,
}
impl Default for ContextSettings {
    fn default() -> Self {
        let mut rules = HashMap::new();
        for a in Activity::ALL { rules.insert(a, if a == Activity::General { OpenMode::Never } else { OpenMode::Suggest }); }
        Self {
            enabled: false, paused: false,
            excluded_apps: ["keepassxc", "bitwarden", "1password", "seahorse", "gnome-keyring", "org.gnome.seahorse", "pinentry", "polkit"].iter().map(|s| s.to_string()).collect(),
            use_window_titles: true, use_accessibility: false, rules, min_confidence: 0.6, suggestion_cooldown_secs: 1800,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolAction { pub activity: Activity, pub tools: Vec<&'static str>, pub mode: OpenMode, pub reason: String }

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Observation {
    /// False when a privacy gate stopped us before any signal was examined.
    pub inspected: bool,
    pub gate: Option<&'static str>,
    pub classification: Option<Classification>,
    pub changed: bool,
    pub action: Option<ToolAction>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActivityChange { pub at: i64, pub activity: Activity, pub confidence: f32 }

const PDF_APPS: &[&str] = &["evince", "okular", "papers", "zathura", "atril", "mupdf", "xreader", "qpdfview", "foliate", "sioyek", "masterpdfeditor"];
const WRITER_APPS: &[&str] = &["libreoffice-writer", "libreoffice-startcenter", "writer", "abiword", "onlyoffice", "wps", "calligrawords", "ghostwriter", "typora", "obsidian", "marktext"];
const IDE_APPS: &[&str] = &["code", "vscodium", "code-oss", "jetbrains", "pycharm", "clion", "intellij", "rustrover", "goland", "webstorm", "androidstudio", "kate", "sublime", "zed", "gnome-builder", "builder", "geany", "emacs", "neovide", "gvim", "lapce", "helix"];
const TERMINALS: &[&str] = &["gnome-terminal", "org.gnome.terminal", "kitty", "alacritty", "konsole", "tilix", "wezterm", "foot", "xterm", "terminator", "ptyxis", "console", "xfce4-terminal"];
const BROWSERS: &[&str] = &["firefox", "chromium", "google-chrome", "chrome", "brave", "epiphany", "vivaldi", "opera", "librewolf", "org.gnome.epiphany", "zen"];
const SECURITY_APPS: &[&str] = &["ghidra", "wireshark", "burp", "zaproxy", "cutter", "ida", "x64dbg", "metasploit", "binaryninja", "hopper", "radare"];
const SECURITY_WORDS: &[&str] = &["nmap", "gdb", "pwndbg", "gef", "radare2", "r2 ", "msfconsole", "metasploit", "sqlmap", "burp", "wireshark", "ghidra", "fuzz", "exploit", "cve-", "poc", "payload", "shellcode", "ropgadget", "nikto", "hashcat", "john ", "gobuster", "ffuf", "afl"];
const PROGRAMMING_WORDS: &[&str] = &["cargo", "rustc", "gcc", "g++", "make", "cmake", "npm", "yarn", "pnpm", "python", "pytest", "git ", "go build", "go test", "javac", "gradle", "mvn", "pip ", "node ", "clang", "docker"];

fn has(list: &[&str], app: &str) -> bool { list.iter().any(|a| app.contains(a)) }
fn has_word(list: &[&str], title: &str) -> bool { list.iter().any(|w| title.contains(w)) }

/// Pure classification. `title` and `a11y` are only used if the caller passes them (privacy gating happens before).
pub fn classify(app_id: &str, title: Option<&str>, a11y: Option<&A11yHint>) -> Classification {
    let app = app_id.to_lowercase();
    let title = title.map(str::to_lowercase).unwrap_or_default();
    let c = |activity, confidence: f32, reasons: Vec<String>| Classification { activity, confidence: confidence.min(0.99), reasons, manual: false };

    if has(SECURITY_APPS, &app) { return c(Activity::SecurityResearch, 0.85, vec![format!("security tool: {app_id}")]); }
    if has(PDF_APPS, &app) {
        let mut conf = 0.75; let mut r = vec![format!("PDF reader: {app_id}")];
        if title.contains(".pdf") { conf += 0.15; r.push("window shows a .pdf file".into()); }
        return c(Activity::PdfStudy, conf, r);
    }
    if has(WRITER_APPS, &app) {
        let mut conf = 0.8; let mut r = vec![format!("document editor: {app_id}")];
        if [".docx", ".odt", ".doc", ".md"].iter().any(|e| title.contains(e)) { conf += 0.1; r.push("window shows a document file".into()); }
        return c(Activity::Writing, conf, r);
    }
    if has(IDE_APPS, &app) {
        let mut r = vec![format!("code editor: {app_id}")];
        let mut conf = 0.8;
        if has_word(SECURITY_WORDS, &title) { r.push("window title mentions security tooling".into()); return c(Activity::SecurityResearch, 0.65, r); }
        if [".rs", ".py", ".c", ".cpp", ".ts", ".js", ".go", ".java"].iter().any(|e| title.contains(e)) { conf += 0.1; r.push("window shows a source file".into()); }
        return c(Activity::Programming, conf, r);
    }
    if has(TERMINALS, &app) {
        let mut r = vec![format!("terminal: {app_id}")];
        if has_word(SECURITY_WORDS, &title) { r.push("terminal title mentions security tooling".into()); return c(Activity::SecurityResearch, 0.65, r); }
        let conf = if has_word(PROGRAMMING_WORDS, &title) { r.push("terminal title mentions build/dev tools".into()); 0.75 } else { 0.6 };
        return c(Activity::Programming, conf, r);
    }
    if has(BROWSERS, &app) {
        let mut r = vec![format!("web browser: {app_id}")];
        if title.contains(".pdf") { r.push("browser appears to show a PDF".into()); return c(Activity::PdfStudy, 0.6, r); }
        return c(Activity::Browsing, 0.7, r);
    }
    // Accessibility metadata the user approved can identify a document type for unknown apps.
    if let Some(h) = a11y {
        match h.document_type.as_deref() {
            Some("pdf") => return c(Activity::PdfStudy, 0.7, vec!["accessibility: focused document is a PDF".into()]),
            Some("text-document") => return c(Activity::Writing, 0.7, vec!["accessibility: focused document is a text document".into()]),
            _ => {}
        }
    }
    // Unknown application: title alone is weak evidence and is capped below any sensible threshold.
    if title.contains(".pdf") { return c(Activity::PdfStudy, 0.4, vec!["title mentions .pdf (title only; low confidence)".into()]); }
    c(Activity::General, 0.5, vec!["no recognised application".into()])
}

/// Parse the output of `xprop` for the active window (X11 sessions only). Pure functions so they are testable;
/// the shell runs `xprop` (no shell) and feeds the text in. Wayland offers no equivalent without AT-SPI or a shell extension.
pub mod probe {
    use super::WindowInfo;
    /// `_NET_ACTIVE_WINDOW(WINDOW): window id # 0x4a00007` -> "0x4a00007" (None when nothing is focused).
    pub fn parse_active_window_id(root_out: &str) -> Option<String> {
        let id = root_out.split('#').nth(1)?.trim().split_whitespace().next()?.to_string();
        if id == "0x0" || !id.starts_with("0x") || !id[2..].chars().all(|c| c.is_ascii_hexdigit()) { None } else { Some(id) }
    }
    fn quoted(line: &str) -> Vec<String> { line.split('"').enumerate().filter(|(i, _)| i % 2 == 1).map(|(_, s)| s.to_string()).collect() }
    /// Output of `xprop -id <id> WM_CLASS _NET_WM_NAME _NET_WM_STATE`.
    pub fn parse_window(out: &str) -> Option<WindowInfo> {
        let mut w = WindowInfo::default();
        for line in out.lines() {
            if line.starts_with("WM_CLASS") { w.app_id = quoted(line).into_iter().next().unwrap_or_default(); }
            else if line.starts_with("_NET_WM_NAME") { w.title = quoted(line).into_iter().next().unwrap_or_default(); }
            else if line.starts_with("_NET_WM_STATE") { w.fullscreen = line.contains("_NET_WM_STATE_FULLSCREEN"); }
        }
        if w.app_id.is_empty() { None } else { Some(w) }
    }
    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn parses_xprop_output() {
            assert_eq!(parse_active_window_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x4a00007
").as_deref(), Some("0x4a00007"));
            assert_eq!(parse_active_window_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0"), None);
            assert_eq!(parse_active_window_id("garbage"), None);
            let w = parse_window("WM_CLASS(STRING) = \"evince\", \"Evince\"\n_NET_WM_NAME(UTF8_STRING) = \"Lecture 3.pdf\"\n_NET_WM_STATE(ATOM) = _NET_WM_STATE_MAXIMIZED_VERT, _NET_WM_STATE_FULLSCREEN\n").unwrap();
            assert_eq!((w.app_id.as_str(), w.title.as_str(), w.fullscreen), ("evince", "Lecture 3.pdf", true));
            assert!(parse_window("_NET_WM_NAME(UTF8_STRING) = \"x\"").is_none(), "no class, no identity");
            let w = parse_window("WM_CLASS(STRING) = \"code\", \"Code\"\n_NET_WM_STATE(ATOM) =\n").unwrap();
            assert!(!w.fullscreen && w.title.is_empty());
        }
    }
}

pub struct ContextEngine {
    pub settings: ContextSettings,
    manual: Option<Activity>,
    current: Option<Activity>,
    last_suggested: HashMap<Activity, i64>,
    history: VecDeque<ActivityChange>,
}

impl ContextEngine {
    pub fn new(settings: ContextSettings) -> Self { Self { settings, manual: None, current: None, last_suggested: HashMap::new(), history: VecDeque::new() } }

    pub fn set_manual(&mut self, a: Option<Activity>) { self.manual = a; self.current = None; }
    pub fn manual(&self) -> Option<Activity> { self.manual }
    pub fn current(&self) -> Option<Activity> { self.current }
    pub fn history(&self) -> Vec<ActivityChange> { self.history.iter().cloned().collect() }
    pub fn clear_history(&mut self) { self.history.clear(); }
    pub fn pause(&mut self) { self.settings.paused = true; self.current = None; }
    pub fn resume(&mut self) { self.settings.paused = false; }

    pub fn is_excluded(&self, app_id: &str) -> bool {
        let a = app_id.to_lowercase();
        self.settings.excluded_apps.iter().any(|e| { let e = e.trim().to_lowercase(); !e.is_empty() && a.contains(&e) })
    }

    pub fn observe(&mut self, signals: &Signals, incognito: bool, now: i64) -> Observation {
        let none = |gate| Observation { inspected: false, gate: Some(gate), classification: None, changed: false, action: None };
        if !self.settings.enabled { return none("disabled"); }
        if self.settings.paused { return none("paused"); }
        if self.is_excluded(&signals.window.app_id) { self.current = None; return none("excluded_app"); }

        let cls = if let Some(m) = self.manual {
            Classification { activity: m, confidence: 1.0, reasons: vec!["set manually".into()], manual: true }
        } else {
            let title = if self.settings.use_window_titles { Some(signals.window.title.as_str()) } else { None };
            let a11y = if self.settings.use_accessibility { signals.a11y.as_ref() } else { None };
            classify(&signals.window.app_id, title, a11y)
        };
        let confident = cls.confidence >= self.settings.min_confidence;
        let effective = if confident { cls.activity } else { Activity::General };
        let changed = self.current != Some(effective);
        if changed {
            self.current = Some(effective);
            if !incognito { self.history.push_back(ActivityChange { at: now, activity: effective, confidence: cls.confidence }); while self.history.len() > 200 { self.history.pop_front(); } }
        }
        let mut action = None;
        if changed && confident && !signals.window.fullscreen {
            let mode = self.settings.rules.get(&effective).copied().unwrap_or(OpenMode::Suggest);
            let cooled = self.last_suggested.get(&effective).map_or(true, |t| now - t >= self.settings.suggestion_cooldown_secs);
            if mode != OpenMode::Never && effective != Activity::General && (cooled || self.manual.is_some()) {
                if !incognito { self.last_suggested.insert(effective, now); }
                action = Some(ToolAction { activity: effective, tools: effective.tools().to_vec(), mode, reason: cls.reasons.join("; ") });
            }
        }
        Observation { inspected: true, gate: None, classification: Some(cls), changed, action }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(app: &str, title: &str) -> Signals { Signals { window: WindowInfo { app_id: app.into(), title: title.into(), fullscreen: false }, a11y: None } }
    fn on() -> ContextEngine { ContextEngine::new(ContextSettings { enabled: true, ..Default::default() }) }

    #[test]
    fn pdf_reader_triggers_study_mode_with_high_confidence() {
        let mut e = on();
        let o = e.observe(&sig("org.gnome.Evince", "Cardiology Lecture 3.pdf"), false, 0);
        let c = o.classification.unwrap();
        assert_eq!(c.activity, Activity::PdfStudy);
        assert!(c.confidence >= 0.9);
        let a = o.action.unwrap();
        assert_eq!(a.mode, OpenMode::Suggest);
        assert!(a.tools.contains(&"translation_panel") && a.tools.contains(&"flashcards"));
        assert!(!a.reason.is_empty(), "explainable");
    }
    #[test]
    fn writer_ide_and_browser_modes() {
        let mut e = on();
        assert_eq!(e.observe(&sig("libreoffice-writer", "Report.odt - LibreOffice Writer"), false, 0).classification.unwrap().activity, Activity::Writing);
        assert_eq!(e.observe(&sig("code", "main.rs - ayo - Visual Studio Code"), false, 1).classification.unwrap().activity, Activity::Programming);
        assert_eq!(e.observe(&sig("firefox", "Rust docs"), false, 2).classification.unwrap().activity, Activity::Browsing);
        assert_eq!(e.observe(&sig("firefox", "paper.pdf - Mozilla Firefox"), false, 3).classification.unwrap().activity, Activity::PdfStudy);
    }
    #[test]
    fn context_changes_are_detected_live_and_only_changes_trigger_actions() {
        let mut e = on();
        let a = e.observe(&sig("evince", "x.pdf"), false, 0);
        assert!(a.changed && a.action.is_some());
        let same = e.observe(&sig("evince", "x.pdf"), false, 5);
        assert!(!same.changed && same.action.is_none(), "no repeated nagging while the activity is unchanged");
        let b = e.observe(&sig("libreoffice-writer", "d.docx"), false, 10);
        assert!(b.changed && b.action.unwrap().activity == Activity::Writing);
        assert_eq!(e.history().len(), 2);
    }
    #[test]
    fn suggestions_respect_cooldown_per_activity() {
        let mut e = on();
        e.observe(&sig("evince", "x.pdf"), false, 0);
        e.observe(&sig("code", "a.rs"), false, 10);
        let back = e.observe(&sig("evince", "x.pdf"), false, 100);
        assert!(back.changed && back.action.is_none(), "cooldown suppresses a repeat suggestion");
        e.observe(&sig("code", "a.rs"), false, 200);
        let later = e.observe(&sig("evince", "x.pdf"), false, 5000);
        assert!(later.action.is_some(), "allowed again after the cooldown");
    }
    #[test]
    fn titles_alone_never_give_high_confidence() {
        let c = classify("some-unknown-app", Some("exploit-poc.pdf"), None);
        assert!(c.confidence < 0.6, "{c:?}");
        let mut e = on();
        let o = e.observe(&sig("mystery", "report.pdf"), false, 0);
        assert_eq!(o.classification.as_ref().unwrap().activity, Activity::PdfStudy);
        assert!(o.action.is_none(), "below the confidence threshold: no tools are offered");
        assert_eq!(e.current(), Some(Activity::General));
    }
    #[test]
    fn security_research_needs_app_identity_plus_evidence() {
        let t = classify("org.gnome.Terminal", Some("gdb ./vuln"), None);
        assert_eq!(t.activity, Activity::SecurityResearch);
        assert!(t.confidence < 0.7, "terminal + title keywords is only moderate confidence");
        assert_eq!(classify("ghidra", None, None).activity, Activity::SecurityResearch);
        assert_eq!(classify("org.gnome.Terminal", Some("cargo test"), None).activity, Activity::Programming);
        assert_eq!(classify("org.gnome.Terminal", Some("bash"), None).activity, Activity::Programming);
        assert_eq!(classify("firefox", Some("nmap cheat sheet"), None).activity, Activity::Browsing, "a browser tab title about security is not security research");
    }
    #[test]
    fn accessibility_hint_used_only_when_permitted() {
        let hint = A11yHint { document_type: Some("pdf".into()), role: None };
        let s = Signals { window: WindowInfo { app_id: "odd-viewer".into(), title: "".into(), fullscreen: false }, a11y: Some(hint) };
        let mut e = on();
        assert_eq!(e.observe(&s, false, 0).classification.unwrap().activity, Activity::General, "accessibility is off by default");
        e.settings.use_accessibility = true;
        e.set_manual(None);
        let mut e2 = ContextEngine::new(ContextSettings { enabled: true, use_accessibility: true, ..Default::default() });
        assert_eq!(e2.observe(&s, false, 0).classification.unwrap().activity, Activity::PdfStudy);
    }
    #[test]
    fn title_permission_off_means_titles_are_not_used() {
        let mut e = ContextEngine::new(ContextSettings { enabled: true, use_window_titles: false, ..Default::default() });
        let c = e.observe(&sig("firefox", "paper.pdf"), false, 0).classification.unwrap();
        assert_eq!(c.activity, Activity::Browsing, "the .pdf title was ignored");
    }
    #[test]
    fn disabled_by_default_and_pause_stops_inspection_immediately() {
        let mut e = ContextEngine::new(ContextSettings::default());
        let o = e.observe(&sig("evince", "x.pdf"), false, 0);
        assert!(!o.inspected && o.gate == Some("disabled") && o.classification.is_none());
        e.settings.enabled = true;
        assert!(e.observe(&sig("evince", "x.pdf"), false, 1).inspected);
        e.pause();
        let o = e.observe(&sig("code", "a.rs"), false, 2);
        assert!(!o.inspected && o.gate == Some("paused") && o.action.is_none());
        assert_eq!(e.history().len(), 1, "nothing recorded while paused");
        e.resume();
        assert!(e.observe(&sig("code", "a.rs"), false, 3).inspected);
    }
    #[test]
    fn excluded_apps_are_never_inspected_or_recorded() {
        let mut e = on();
        e.settings.excluded_apps.push("my-secret-app".into());
        for app in ["org.keepassxc.KeePassXC", "My-Secret-App", "Bitwarden"] {
            let o = e.observe(&sig(app, "vault.pdf - passwords"), false, 0);
            assert!(!o.inspected && o.gate == Some("excluded_app"), "{app}");
            assert!(o.classification.is_none() && o.action.is_none());
        }
        assert!(e.history().is_empty());
        assert_eq!(e.current(), None);
    }
    #[test]
    fn incognito_records_nothing_and_does_not_start_cooldowns() {
        let mut e = on();
        let o = e.observe(&sig("evince", "x.pdf"), true, 0);
        assert!(o.inspected, "the live UI can still adapt");
        assert!(e.history().is_empty(), "but no persistent context is kept");
        e.observe(&sig("code", "a.rs"), true, 1);
        let again = e.observe(&sig("evince", "x.pdf"), false, 2);
        assert!(again.action.is_some(), "incognito suggestions left no trace");
    }
    #[test]
    fn fullscreen_apps_are_never_interrupted() {
        let mut e = on();
        let mut s = sig("evince", "slides.pdf");
        s.window.fullscreen = true;
        let o = e.observe(&s, false, 0);
        assert!(o.classification.is_some() && o.action.is_none());
    }
    #[test]
    fn rules_control_whether_tools_open_automatically_or_never() {
        let mut e = on();
        e.settings.rules.insert(Activity::PdfStudy, OpenMode::AutoOpen);
        e.settings.rules.insert(Activity::Writing, OpenMode::Never);
        assert_eq!(e.observe(&sig("evince", "x.pdf"), false, 0).action.unwrap().mode, OpenMode::AutoOpen);
        assert!(e.observe(&sig("libreoffice-writer", "d.odt"), false, 1).action.is_none());
    }
    #[test]
    fn manual_override_wins_and_can_be_cleared() {
        let mut e = on();
        e.set_manual(Some(Activity::SecurityResearch));
        let o = e.observe(&sig("evince", "x.pdf"), false, 0);
        let c = o.classification.unwrap();
        assert_eq!((c.activity, c.manual, c.confidence), (Activity::SecurityResearch, true, 1.0));
        assert!(o.action.unwrap().tools.contains(&"research_terminal"));
        e.set_manual(None);
        assert_eq!(e.observe(&sig("evince", "x.pdf"), false, 1).classification.unwrap().activity, Activity::PdfStudy);
    }
}
