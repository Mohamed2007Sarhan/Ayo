//! Append-only JSONL audit log of every agent action. Entries are redacted and the file is 0600.
use crate::security::redact_secrets;
use crate::Result;
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize)]
pub struct AuditEntry {
    pub ts: i64,
    pub tool: String,
    pub summary: String,
    /// "normal" | "confirm"
    pub risk: String,
    /// "auto" | "approved" | "denied" | "refused"
    pub decision: String,
    /// "ok" | "error" | "not_run"
    pub outcome: String,
    pub detail: String,
}

pub struct AuditLog { path: PathBuf, lock: Mutex<()> }

impl AuditLog {
    pub fn new(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; }
        Ok(Self { path: path.to_path_buf(), lock: Mutex::new(()) })
    }

    pub fn record(&self, mut e: AuditEntry) -> Result<()> {
        e.summary = redact_secrets(&e.summary);
        e.detail = redact_secrets(&e.detail).chars().take(500).collect();
        let _g = self.lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        { use std::os::unix::fs::OpenOptionsExt; opts.mode(0o600); }
        let mut f = opts.open(&self.path)?;
        writeln!(f, "{}", serde_json::to_string(&e)?)?;
        Ok(())
    }

    pub fn path(&self) -> &Path { &self.path }
}
