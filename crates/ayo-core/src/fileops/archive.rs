//! Archives: ZIP and TAR(.gz) create / list / safe extract.
use super::*;
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use std::fs::File;
use std::io::{Read, Write};

const MAX_ENTRIES: usize = 100_000;
const MAX_TOTAL: u64 = 4 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind { Zip, TarGz, Tar }

pub fn kind_of(p: &Path) -> Option<ArchiveKind> {
    let n = p.file_name()?.to_string_lossy().to_lowercase();
    if n.ends_with(".zip") { Some(ArchiveKind::Zip) } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") { Some(ArchiveKind::TarGz) } else if n.ends_with(".tar") { Some(ArchiveKind::Tar) } else { None }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArchiveEntry { pub path: String, pub size: u64, pub is_dir: bool }

fn archive_stem(p: &Path) -> String {
    let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "archive".into());
    for suf in [".tar.gz", ".tgz", ".tar", ".zip"] { if n.to_lowercase().ends_with(suf) { return n[..n.len() - suf.len()].to_string(); } }
    n
}

/// Every regular file/dir under the inputs as (absolute path, name inside the archive). Symlinks and protected paths are skipped.
fn gather(policy: &PathPolicy, inputs: &[PathBuf], ctx: &Ctx, notes: &mut Vec<String>) -> Result<Vec<(PathBuf, String, bool)>> {
    let mut out = Vec::new();
    for root in inputs {
        let base = root.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut stack = vec![root.clone()];
        while let Some(p) = stack.pop() {
            ctx.check()?;
            let md = std::fs::symlink_metadata(&p)?;
            if md.file_type().is_symlink() || policy.is_denied(&p) { notes.push(format!("skipped {} (symlink or protected)", p.display())); continue; }
            let name = p.strip_prefix(&base).unwrap_or(&p).to_string_lossy().into_owned();
            if md.is_dir() {
                out.push((p.clone(), format!("{name}/"), true));
                let mut kids: Vec<PathBuf> = std::fs::read_dir(&p)?.flatten().map(|e| e.path()).collect();
                kids.sort();
                stack.extend(kids.into_iter().rev());
            } else if md.is_file() { out.push((p, name, false)); }
            if out.len() > MAX_ENTRIES { return Err(AyoError::Tool(format!("too many files (limit {MAX_ENTRIES})"))); }
        }
    }
    Ok(out)
}

/// Safe relative path for an entry: no absolute paths, no `..`, no NUL.
fn safe_rel(name: &str) -> Option<PathBuf> {
    if name.contains('\0') { return None; }
    let p = Path::new(name);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c { std::path::Component::Normal(x) => out.push(x), std::path::Component::CurDir => {}, _ => return None }
    }
    if out.as_os_str().is_empty() { None } else { Some(out) }
}

impl Toolkit {
    pub fn archive_create(&self, inputs: &[PathBuf], kind: ArchiveKind, output: Option<&Path>, ctx: &Ctx) -> Result<OpReport> {
        let ins = self.inputs(inputs)?;
        let mut rep = OpReport::default();
        let ext = match kind { ArchiveKind::Zip => "zip", ArchiveKind::TarGz => "tar.gz", ArchiveKind::Tar => "tar" };
        let dest = match output {
            Some(o) => self.fresh(o)?,
            None => { let first = &ins[0]; let dir = self.out_dir(None, first)?; let stem = if ins.len() == 1 { stem_ext(first).0 } else { "archive".into() }; self.unique_output(&dir, &stem, "", ext)? }
        };
        let files = gather(&self.policy, &ins, ctx, &mut rep.notes)?;
        let total = files.len();
        let result = (|| -> Result<()> {
            let f = File::create(&dest)?;
            match kind {
                ArchiveKind::Zip => {
                    let mut z = zip::ZipWriter::new(f);
                    let opts = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
                    for (i, (p, name, is_dir)) in files.iter().enumerate() {
                        ctx.check()?;
                        if *is_dir { z.add_directory(name.clone(), opts).map_err(|e| AyoError::Tool(e.to_string()))?; }
                        else { z.start_file(name.clone(), opts).map_err(|e| AyoError::Tool(e.to_string()))?; std::io::copy(&mut File::open(p)?, &mut z)?; rep.bytes_in += size_of(p); }
                        ctx.report(i + 1, total);
                    }
                    z.finish().map_err(|e| AyoError::Tool(e.to_string()))?;
                }
                ArchiveKind::TarGz | ArchiveKind::Tar => {
                    let w: Box<dyn Write> = if kind == ArchiveKind::TarGz { Box::new(GzEncoder::new(f, Compression::default())) } else { Box::new(f) };
                    let mut b = tar::Builder::new(w);
                    b.follow_symlinks(false);
                    for (i, (p, name, is_dir)) in files.iter().enumerate() {
                        ctx.check()?;
                        if *is_dir { b.append_dir(name.trim_end_matches('/'), p)?; } else { b.append_path_with_name(p, name)?; rep.bytes_in += size_of(p); }
                        ctx.report(i + 1, total);
                    }
                    b.into_inner()?.flush()?;
                }
            }
            Ok(())
        })();
        if let Err(e) = result { let _ = std::fs::remove_file(&dest); return Err(e); } // never leave a partial archive
        rep.bytes_out = size_of(&dest);
        rep.outputs.push(dest);
        Ok(rep)
    }

    pub fn archive_list(&self, p: &Path) -> Result<Vec<ArchiveEntry>> {
        let p = self.input(p)?;
        let kind = kind_of(&p).ok_or_else(|| AyoError::InvalidInput("unsupported archive type (use .zip, .tar, .tar.gz, .tgz)".into()))?;
        let mut out = Vec::new();
        match kind {
            ArchiveKind::Zip => {
                let mut z = zip::ZipArchive::new(File::open(&p)?).map_err(|e| AyoError::InvalidInput(format!("not a valid zip: {e}")))?;
                for i in 0..z.len().min(MAX_ENTRIES) { let e = z.by_index(i).map_err(|e| AyoError::Tool(e.to_string()))?; out.push(ArchiveEntry { path: e.name().to_string(), size: e.size(), is_dir: e.is_dir() }); }
            }
            _ => {
                let f = File::open(&p)?;
                let r: Box<dyn Read> = if kind == ArchiveKind::TarGz { Box::new(GzDecoder::new(f)) } else { Box::new(f) };
                for e in tar::Archive::new(r).entries().map_err(|e| AyoError::InvalidInput(format!("not a valid tar: {e}")))?.take(MAX_ENTRIES) {
                    let e = e.map_err(|e| AyoError::InvalidInput(e.to_string()))?;
                    out.push(ArchiveEntry { path: e.path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(), size: e.size(), is_dir: e.header().entry_type().is_dir() });
                }
            }
        }
        Ok(out)
    }

    /// Extract into a NEW folder next to the archive. Rejects path traversal (zip-slip), skips symlinks/devices,
    /// strips setuid bits, enforces entry-count and total-size limits, and removes the folder on failure.
    pub fn archive_extract(&self, p: &Path, dest_parent: Option<&Path>, ctx: &Ctx) -> Result<OpReport> {
        let p = self.input(p)?;
        let kind = kind_of(&p).ok_or_else(|| AyoError::InvalidInput("unsupported archive type (use .zip, .tar, .tar.gz, .tgz)".into()))?;
        let parent = self.out_dir(dest_parent, &p)?;
        let folder = self.unique_output(&parent, &archive_stem(&p), "", "")?;
        std::fs::create_dir(&folder)?;
        let mut rep = OpReport { bytes_in: size_of(&p), ..Default::default() };
        let res = (|| -> Result<()> {
            let mut total = 0u64;
            let mut count = 0usize;
            let mut write_file = |rel: &Path, r: &mut dyn Read, mode: Option<u32>, rep: &mut OpReport| -> Result<()> {
                let target = folder.join(rel);
                if let Some(d) = target.parent() { std::fs::create_dir_all(d)?; }
                let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(&target)?; // never overwrite
                let n = std::io::copy(&mut r.take(MAX_TOTAL.saturating_sub(total) + 1), &mut out)?;
                total += n;
                if total > MAX_TOTAL { return Err(AyoError::Tool("archive expands beyond the 4 GiB safety limit (possible zip bomb)".into())); }
                { use std::os::unix::fs::PermissionsExt; let m = mode.unwrap_or(0o644) & 0o755 | 0o600; std::fs::set_permissions(&target, std::fs::Permissions::from_mode(m))?; }
                rep.bytes_out += n;
                Ok(())
            };
            match kind {
                ArchiveKind::Zip => {
                    let mut z = zip::ZipArchive::new(File::open(&p)?).map_err(|e| AyoError::InvalidInput(format!("not a valid zip: {e}")))?;
                    let n_entries = z.len();
                    if n_entries > MAX_ENTRIES { return Err(AyoError::Tool("archive has too many entries".into())); }
                    for i in 0..n_entries {
                        ctx.check()?;
                        let mut e = z.by_index(i).map_err(|e| AyoError::Tool(e.to_string()))?;
                        let Some(rel) = e.enclosed_name().map(|p| p.to_path_buf()).and_then(|p| safe_rel(&p.to_string_lossy())) else { rep.notes.push(format!("skipped unsafe entry '{}'", e.name())); continue };
                        if e.unix_mode().map_or(false, |m| m & 0o170000 == 0o120000) { rep.notes.push(format!("skipped symlink '{}'", e.name())); continue; }
                        if e.is_dir() { std::fs::create_dir_all(folder.join(&rel))?; continue; }
                        count += 1;
                        let mode = e.unix_mode();
                        write_file(&rel, &mut e, mode, &mut rep)?;
                        rep.outputs.push(folder.join(&rel));
                        ctx.report(i + 1, n_entries);
                    }
                }
                _ => {
                    let f = File::open(&p)?;
                    let r: Box<dyn Read> = if kind == ArchiveKind::TarGz { Box::new(GzDecoder::new(f)) } else { Box::new(f) };
                    for e in tar::Archive::new(r).entries().map_err(|e| AyoError::InvalidInput(format!("not a valid tar: {e}")))? {
                        ctx.check()?;
                        let mut e = e.map_err(|e| AyoError::InvalidInput(e.to_string()))?;
                        let raw = e.path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                        let Some(rel) = safe_rel(&raw) else { rep.notes.push(format!("skipped unsafe entry '{raw}'")); continue };
                        let ty = e.header().entry_type();
                        if ty.is_dir() { std::fs::create_dir_all(folder.join(&rel))?; continue; }
                        if !ty.is_file() { rep.notes.push(format!("skipped non-regular entry '{raw}'")); continue; }
                        count += 1;
                        if count > MAX_ENTRIES { return Err(AyoError::Tool("archive has too many entries".into())); }
                        let mode = e.header().mode().ok();
                        write_file(&rel, &mut e, mode, &mut rep)?;
                        rep.outputs.push(folder.join(&rel));
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = res { let _ = std::fs::remove_dir_all(&folder); return Err(e); }
        rep.notes.insert(0, format!("extracted into {}", folder.display()));
        Ok(rep)
    }
}
