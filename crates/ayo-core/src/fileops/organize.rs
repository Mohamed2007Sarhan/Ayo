//! Organisation: batch rename, organise-by-type, duplicate detection, size analysis, cleanup suggestions.
//! Rename/organise are two-step (preview, then apply). Nothing here deletes anything.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub enum RenameRule {
    Replace { from: String, to: String },
    Prefix(String),
    /// Added before the extension.
    Suffix(String),
    /// `pattern` must contain `{n}`; the extension is kept. e.g. "photo-{n}".
    Numbered { pattern: String, start: u32, width: usize },
    Lowercase,
    Slugify,
    /// Exact new names (e.g. suggested from file content by the assistant and approved by the user).
    Explicit(Vec<(PathBuf, String)>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RenameStatus { Ok, Unchanged, Conflict(String) }
#[derive(Debug, Clone, PartialEq)]
pub struct RenameItem { pub from: PathBuf, pub to: PathBuf, pub status: RenameStatus }

fn valid_name(n: &str) -> std::result::Result<(), String> {
    if n.is_empty() || n == "." || n == ".." { return Err("empty or reserved name".into()); }
    if n.contains('/') || n.contains('\0') { return Err("names cannot contain '/'".into()); }
    if n.len() > 255 { return Err("name is longer than 255 bytes".into()); }
    Ok(())
}
pub fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_alphanumeric() { out.push(c); dash = false; } else if !dash && !out.is_empty() { out.push('-'); dash = true; }
    }
    out.trim_end_matches('-').to_string()
}
fn split_ext(name: &str) -> (&str, &str) { match name.rfind('.') { Some(i) if i > 0 => (&name[..i], &name[i..]), _ => (name, "") } }

impl Toolkit {
    /// `dir/<file_name>` exactly as named (extension case preserved), or `name-1.ext`, `name-2.ext`… if taken.
    fn unique_keep_name(&self, dir: &Path, file_name: String) -> Result<PathBuf> {
        let (stem, ext) = split_ext(&file_name);
        for n in 0..10_000u32 {
            let name = if n == 0 { file_name.clone() } else { format!("{stem}-{n}{ext}") };
            let cand = dir.join(&name);
            if cand.symlink_metadata().is_err() { return self.policy.resolve_new(&cand.display().to_string()); }
        }
        Err(AyoError::Tool("could not find a free name".into()))
    }

    pub fn rename_preview(&self, inputs: &[PathBuf], rule: &RenameRule) -> Result<Vec<RenameItem>> {
        let explicit: HashMap<PathBuf, String> = if let RenameRule::Explicit(v) = rule { v.iter().map(|(p, n)| (p.clone(), n.clone())).collect() } else { HashMap::new() };
        let ins = if let RenameRule::Explicit(v) = rule { self.inputs(&v.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>())? } else { self.inputs(inputs)? };
        if let RenameRule::Numbered { pattern, .. } = rule { if !pattern.contains("{n}") { return Err(AyoError::InvalidInput("the numbering pattern must contain {n}".into())); } }
        let mut items: Vec<RenameItem> = Vec::new();
        for (i, p) in ins.iter().enumerate() {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (stem, ext) = split_ext(&name);
            let new = match rule {
                RenameRule::Replace { from, to } => { if from.is_empty() { return Err(AyoError::InvalidInput("text to replace is empty".into())); } name.replace(from.as_str(), to) }
                RenameRule::Prefix(x) => format!("{x}{name}"),
                RenameRule::Suffix(x) => format!("{stem}{x}{ext}"),
                RenameRule::Numbered { pattern, start, width } => format!("{}{ext}", pattern.replace("{n}", &format!("{:0w$}", *start as usize + i, w = *width))),
                RenameRule::Lowercase => name.to_lowercase(),
                RenameRule::Slugify => { let s = slugify(stem); if s.is_empty() { name.clone() } else { format!("{s}{}", ext.to_lowercase()) } }
                RenameRule::Explicit(_) => explicit.iter().find(|(k, _)| self.policy.resolve_existing(&k.display().to_string()).ok().as_ref() == Some(p)).map(|(_, v)| v.clone()).unwrap_or_else(|| name.clone()),
            };
            let to = p.with_file_name(&new);
            let status = if new == name { RenameStatus::Unchanged } else if let Err(e) = valid_name(&new) { RenameStatus::Conflict(e) } else { RenameStatus::Ok };
            items.push(RenameItem { from: p.clone(), to, status });
        }
        // Conflicts: duplicate targets inside the batch, or a target that already exists (and is not itself moving away).
        let moving: HashSet<PathBuf> = items.iter().filter(|i| i.status == RenameStatus::Ok).map(|i| i.from.clone()).collect();
        let mut seen: HashMap<PathBuf, usize> = HashMap::new();
        for it in &items { if it.status == RenameStatus::Ok { *seen.entry(it.to.clone()).or_default() += 1; } }
        for it in items.iter_mut().filter(|i| i.status == RenameStatus::Ok) {
            if seen[&it.to] > 1 { it.status = RenameStatus::Conflict("two files would get the same name".into()); }
            else if it.to.symlink_metadata().is_ok() && !moving.contains(&it.to) { it.status = RenameStatus::Conflict("a file with that name already exists (nothing is overwritten)".into()); }
            else if self.policy.resolve_new(&it.to.display().to_string()).is_err() { it.status = RenameStatus::Conflict("destination is not allowed".into()); }
        }
        Ok(items)
    }

    /// Apply the OK items of a previewed plan; conflicts are skipped and reported.
    pub fn rename_apply(&self, plan: &[RenameItem], ctx: &Ctx) -> Result<OpReport> {
        let mut rep = OpReport::default();
        for (i, it) in plan.iter().enumerate() {
            ctx.check()?;
            match &it.status {
                RenameStatus::Ok => {
                    // Re-validate at the moment of use.
                    let from = self.policy.resolve_existing(&it.from.display().to_string())?;
                    let to = self.policy.resolve_new(&it.to.display().to_string())?;
                    if to.symlink_metadata().is_ok() { rep.notes.push(format!("{}: target appeared meanwhile; skipped", it.from.display())); continue; }
                    std::fs::rename(&from, &to)?;
                    rep.outputs.push(to);
                }
                RenameStatus::Conflict(why) => rep.notes.push(format!("{}: skipped ({why})", it.from.display())),
                RenameStatus::Unchanged => {}
            }
            ctx.report(i + 1, plan.len());
        }
        Ok(rep)
    }

    // ---------- organise by type ----------
    pub fn organize_preview(&self, dir: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
        let d = self.input(dir)?;
        if !d.is_dir() { return Err(AyoError::InvalidInput(format!("{} is not a folder", d.display()))); }
        let mut plan = Vec::new();
        let mut names: Vec<_> = std::fs::read_dir(&d)?.flatten().collect();
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let name = e.file_name().to_string_lossy().into_owned();
            let ft = e.file_type()?;
            if name.starts_with('.') || !ft.is_file() { continue; } // top level, visible, regular files only
            let cat = category(&name);
            plan.push((e.path(), d.join(cat).join(&name)));
        }
        Ok(plan)
    }

    pub fn organize_apply(&self, plan: &[(PathBuf, PathBuf)], ctx: &Ctx) -> Result<OpReport> {
        let mut rep = OpReport::default();
        for (i, (from, to)) in plan.iter().enumerate() {
            ctx.check()?;
            let from = self.policy.resolve_existing(&from.display().to_string())?;
            let folder = to.parent().ok_or_else(|| AyoError::InvalidInput("bad destination".into()))?;
            if !folder.exists() { let f = self.policy.resolve_new(&folder.display().to_string())?; std::fs::create_dir(&f)?; }
            let dest = self.unique_keep_name(&self.policy.resolve_existing(&folder.display().to_string())?, to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())?;
            std::fs::rename(&from, &dest)?;
            rep.outputs.push(dest);
            ctx.report(i + 1, plan.len());
        }
        Ok(rep)
    }

    // ---------- duplicates ----------
    pub fn find_duplicates(&self, roots: &[PathBuf], ctx: &Ctx) -> Result<Vec<DupGroup>> {
        let roots = self.inputs(roots)?;
        let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        let mut visited = 0usize;
        let mut stack = roots;
        while let Some(p) = stack.pop() {
            ctx.check()?;
            let Ok(md) = std::fs::symlink_metadata(&p) else { continue };
            if md.file_type().is_symlink() || self.policy.is_denied(&p) { continue; }
            if md.is_dir() { if let Ok(rd) = std::fs::read_dir(&p) { stack.extend(rd.flatten().map(|e| e.path())); } }
            else if md.is_file() && md.len() > 0 { visited += 1; if visited > 200_000 { return Err(AyoError::Tool("too many files to scan (limit 200,000)".into())); } by_size.entry(md.len()).or_default().push(p); }
        }
        let mut groups = Vec::new();
        for (size, paths) in by_size.into_iter().filter(|(_, v)| v.len() > 1) {
            let mut quick: HashMap<[u8; 32], Vec<PathBuf>> = HashMap::new();
            for p in paths { ctx.check()?; if let Ok(h) = hash_file(&p, Some(65_536)) { quick.entry(h).or_default().push(p); } }
            for (_, cand) in quick.into_iter().filter(|(_, v)| v.len() > 1) {
                let mut full: HashMap<[u8; 32], Vec<PathBuf>> = HashMap::new();
                for p in cand { ctx.check()?; if let Ok(h) = hash_file(&p, None) { full.entry(h).or_default().push(p); } }
                for (h, mut v) in full.into_iter().filter(|(_, v)| v.len() > 1) { v.sort(); groups.push(DupGroup { size, hash: hex::encode(h), paths: v }); }
            }
        }
        groups.sort_by(|a, b| b.wasted().cmp(&a.wasted()).then(a.paths.cmp(&b.paths)));
        Ok(groups)
    }

    // ---------- analysis ----------
    pub fn analyze_dir(&self, dir: &Path, top_n: usize, ctx: &Ctx) -> Result<DirAnalysis> {
        let d = self.input(dir)?;
        let mut a = DirAnalysis::default();
        let mut by_ext: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        let mut files: Vec<(u64, PathBuf)> = Vec::new();
        let mut stack = vec![d];
        while let Some(p) = stack.pop() {
            ctx.check()?;
            let Ok(rd) = std::fs::read_dir(&p) else { continue };
            for e in rd.flatten() {
                let path = e.path();
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_symlink() || self.policy.is_denied(&path) { continue; }
                if ft.is_dir() { stack.push(path); }
                else if ft.is_file() {
                    let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                    a.total_bytes += len; a.file_count += 1;
                    let ext = stem_ext(&path).1; let ent = by_ext.entry(if ext.is_empty() { "(none)".into() } else { ext }).or_default(); ent.0 += 1; ent.1 += len;
                    files.push((len, path));
                }
            }
        }
        files.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
        a.largest = files.into_iter().take(top_n).map(|(s, p)| (p, s)).collect();
        let mut ext: Vec<_> = by_ext.into_iter().map(|(e, (c, b))| (e, c, b)).collect();
        ext.sort_by(|x, y| y.2.cmp(&x.2).then(x.0.cmp(&y.0)));
        a.by_extension = ext;
        Ok(a)
    }

    /// Suggestions only. The user decides what to do (deleting goes through the agent's confirmed, recoverable Trash tool).
    pub fn cleanup_suggestions(&self, dir: &Path, now: SystemTime, ctx: &Ctx) -> Result<Vec<Suggestion>> {
        let d = self.input(dir)?;
        let mut out = Vec::new();
        let dups = self.find_duplicates(&[d.clone()], ctx)?;
        let wasted: u64 = dups.iter().map(|g| g.wasted()).sum();
        if wasted > 0 { out.push(Suggestion { kind: "duplicates", message: format!("{} sets of duplicate files waste {} bytes", dups.len(), wasted), paths: dups.iter().flat_map(|g| g.paths.iter().skip(1).cloned()).take(50).collect() }); }
        let a = self.analyze_dir(&d, 50, ctx)?;
        let old_big: Vec<PathBuf> = a.largest.iter().filter(|(p, s)| *s >= 100 << 20 && std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|m| now.duration_since(m).ok()).map_or(false, |age| age.as_secs() > 180 * 86_400)).map(|(p, _)| p.clone()).collect();
        if !old_big.is_empty() { out.push(Suggestion { kind: "large_old_files", message: format!("{} large files (100 MB+) not modified in 6 months", old_big.len()), paths: old_big }); }
        Ok(out)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DupGroup { pub size: u64, pub hash: String, pub paths: Vec<PathBuf> }
impl DupGroup { pub fn wasted(&self) -> u64 { self.size * (self.paths.len() as u64 - 1) } }
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirAnalysis { pub total_bytes: u64, pub file_count: u64, pub largest: Vec<(PathBuf, u64)>, /// (extension, files, bytes), largest first
    pub by_extension: Vec<(String, u64, u64)> }
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion { pub kind: &'static str, pub message: String, pub paths: Vec<PathBuf> }

fn hash_file(p: &Path, limit: Option<u64>) -> std::io::Result<[u8; 32]> {
    let f = std::fs::File::open(p)?;
    let mut r: Box<dyn Read> = match limit { Some(n) => Box::new(f.take(n)), None => Box::new(f) };
    let (mut h, mut buf) = (Sha256::new(), [0u8; 65_536]);
    loop { let n = r.read(&mut buf)?; if n == 0 { break; } h.update(&buf[..n]); }
    Ok(h.finalize().into())
}

pub fn category(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "heic" | "tiff" | "tif" => "Images",
        "pdf" => "PDFs",
        "doc" | "docx" | "odt" | "txt" | "md" | "rtf" | "ppt" | "pptx" | "odp" | "xls" | "xlsx" | "ods" | "csv" => "Documents",
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" | "rar" => "Archives",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "opus" => "Audio",
        "mp4" | "mkv" | "avi" | "mov" | "webm" => "Video",
        "rs" | "py" | "js" | "ts" | "tsx" | "c" | "cpp" | "h" | "java" | "go" | "sh" | "json" | "toml" | "yaml" | "yml" | "html" | "css" => "Code",
        _ => "Other",
    }
}
