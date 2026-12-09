//! File toolkit: real, local file transformations (images, PDF, archives, documents, organisation).
//!
//! Rules enforced for every operation:
//! * all input and output paths go through `PathPolicy` (allowed folders, protected locations, symlink safe);
//! * originals are never modified or deleted; outputs never overwrite (a unique `-1`, `-2`… name is chosen);
//! * long operations honour cancellation and report progress;
//! * external programs (qpdf, Ghostscript, poppler, LibreOffice, tesseract) are run without a shell, with a cleared
//!   environment and a timeout; missing ones produce an actionable "install …" error.
pub mod archive;
pub mod dispatch;
pub mod docs;
pub mod images;
pub mod organize;
pub mod pdf;

use crate::agent::PathPolicy;
use crate::{AyoError, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Cancellation + progress for long-running operations.
#[derive(Clone)]
pub struct Ctx {
    pub cancel: CancellationToken,
    pub progress: Option<Arc<dyn Fn(usize, usize) + Send + Sync>>,
}
impl Ctx {
    pub fn new(cancel: CancellationToken) -> Self { Self { cancel, progress: None } }
    pub fn with_progress(mut self, f: impl Fn(usize, usize) + Send + Sync + 'static) -> Self { self.progress = Some(Arc::new(f)); self }
    pub fn check(&self) -> Result<()> { if self.cancel.is_cancelled() { Err(AyoError::Cancelled) } else { Ok(()) } }
    pub fn report(&self, done: usize, total: usize) { if let Some(p) = &self.progress { p(done, total); } }
}
impl Default for Ctx { fn default() -> Self { Self::new(CancellationToken::new()) } }

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpReport {
    pub outputs: Vec<PathBuf>,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub notes: Vec<String>,
}

/// An external program the toolkit can use, and how to get it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolStatus { pub name: &'static str, pub path: Option<PathBuf>, pub apt_package: &'static str, pub used_for: &'static str }

pub fn detect_tools() -> Vec<ToolStatus> {
    const T: &[(&str, &str, &str)] = &[
        ("qpdf", "qpdf", "PDF merge, split, rotate"),
        ("gs", "ghostscript", "PDF compression"),
        ("pdftotext", "poppler-utils", "PDF text extraction"),
        ("pdfimages", "poppler-utils", "PDF image extraction"),
        ("pdfinfo", "poppler-utils", "PDF page counts"),
        ("pdftoppm", "poppler-utils", "PDF page rendering for OCR"),
        ("tesseract", "tesseract-ocr (+ tesseract-ocr-ara for Arabic)", "OCR"),
        ("soffice", "libreoffice-writer", "DOCX/ODT to PDF conversion"),
    ];
    T.iter().map(|(n, pkg, used)| ToolStatus { name: n, path: find_program(n), apt_package: pkg, used_for: used }).collect()
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    ["/usr/bin", "/bin", "/usr/local/bin", "/opt/libreoffice/program"].iter().map(|d| Path::new(d).join(name)).find(|p| p.is_file())
}

pub(crate) fn require(name: &'static str) -> Result<PathBuf> {
    find_program(name).ok_or_else(|| {
        let t = detect_tools().into_iter().find(|t| t.name == name);
        let pkg = t.map(|t| t.apt_package).unwrap_or("the matching package");
        AyoError::Tool(format!("'{name}' is not installed. Install it with: sudo apt install {pkg}"))
    })
}

/// Run an external program (no shell, cleared env, timeout, cancellable). Returns (exit code, stdout, stderr).
pub(crate) fn run_tool(exe: &Path, args: &[String], timeout: Duration, ctx: &Ctx) -> Result<(i32, Vec<u8>, String)> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let mut child = Command::new(exe).args(args).env_clear().env("PATH", "/usr/bin:/bin").env("LC_ALL", "C.UTF-8").env("HOME", home)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|e| AyoError::Tool(format!("cannot start {}: {e}", exe.display())))?;
    let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let t_out = std::thread::spawn(move || { let mut b = Vec::new(); let _ = so.read_to_end(&mut b); b });
    let t_err = std::thread::spawn(move || { let mut b = Vec::new(); let _ = se.read_to_end(&mut b); b });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? { break s; }
        if ctx.cancel.is_cancelled() { let _ = child.kill(); let _ = child.wait(); return Err(AyoError::Cancelled); }
        if start.elapsed() > timeout { let _ = child.kill(); let _ = child.wait(); return Err(AyoError::Timeout(timeout.as_secs())); }
        std::thread::sleep(Duration::from_millis(30));
    };
    let out = t_out.join().unwrap_or_default();
    let err = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).chars().take(2000).collect::<String>();
    Ok((status.code().unwrap_or(-1), out, err))
}

pub struct Toolkit { pub(crate) policy: PathPolicy }

impl Toolkit {
    pub fn new(policy: PathPolicy) -> Self { Self { policy } }
    pub fn policy(&self) -> &PathPolicy { &self.policy }

    /// Resolve an existing input path through the policy.
    pub fn input(&self, p: &Path) -> Result<PathBuf> { self.policy.resolve_existing(&p.display().to_string()) }

    pub fn inputs(&self, ps: &[PathBuf]) -> Result<Vec<PathBuf>> {
        if ps.is_empty() { return Err(AyoError::InvalidInput("no input files given".into())); }
        if ps.len() > 5000 { return Err(AyoError::InvalidInput("too many input files (limit 5000)".into())); }
        ps.iter().map(|p| self.input(p)).collect()
    }

    /// The directory outputs go to: the user's choice (must be an existing allowed folder) or the input's own folder.
    pub fn out_dir(&self, requested: Option<&Path>, input: &Path) -> Result<PathBuf> {
        match requested {
            Some(d) => { let r = self.input(d)?; if !r.is_dir() { return Err(AyoError::InvalidInput(format!("{} is not a folder", r.display()))); } Ok(r) }
            None => input.parent().map(Path::to_path_buf).ok_or_else(|| AyoError::InvalidInput("input has no parent folder".into())),
        }
    }

    /// A path in `dir` named `<stem><suffix>.<ext>` (or with `-1`, `-2`… if taken). Never returns an existing path.
    pub fn unique_output(&self, dir: &Path, stem: &str, suffix: &str, ext: &str) -> Result<PathBuf> {
        let ext = if ext.is_empty() { String::new() } else { format!(".{ext}") };
        for n in 0..10_000u32 {
            let name = if n == 0 { format!("{stem}{suffix}{ext}") } else { format!("{stem}{suffix}-{n}{ext}") };
            let cand = dir.join(&name);
            if cand.symlink_metadata().is_err() { return self.policy.resolve_new(&cand.display().to_string()); }
        }
        Err(AyoError::Tool("could not find a free output name".into()))
    }
}

pub(crate) fn stem_ext(p: &Path) -> (String, String) {
    (p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into()),
     p.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default())
}
pub(crate) fn size_of(p: &Path) -> u64 { std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) }
