//! One typed entry point for every file operation, so the UI/agent need a single command.
use super::archive::ArchiveKind;
use super::images::{ImgFormat, ResizeOpts};
use super::organize::{RenameItem, RenameRule, RenameStatus};
use super::pdf::PdfQuality;
use super::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum FileOp {
    ImageInfo { path: PathBuf },
    ImagesResize { paths: Vec<PathBuf>, max_width: Option<u32>, max_height: Option<u32>, format: Option<String>, #[serde(default = "q")] quality: u8, out_dir: Option<PathBuf> },
    ImagesCompress { paths: Vec<PathBuf>, #[serde(default = "q")] quality: u8, out_dir: Option<PathBuf> },
    ImagesConvert { paths: Vec<PathBuf>, format: String, #[serde(default = "q")] quality: u8, out_dir: Option<PathBuf> },
    ImagesStripMetadata { paths: Vec<PathBuf>, out_dir: Option<PathBuf> },
    ImagesToPdf { paths: Vec<PathBuf>, output: Option<PathBuf> },
    PdfInfo { path: PathBuf },
    PdfMerge { paths: Vec<PathBuf>, output: Option<PathBuf> },
    PdfSplit { path: PathBuf, #[serde(default = "one")] every_n_pages: u32 },
    PdfRotate { path: PathBuf, degrees: i32, pages: Option<String> },
    PdfCompress { path: PathBuf, #[serde(default)] quality: Option<String> },
    PdfExtractText { path: PathBuf },
    PdfExtractImages { path: PathBuf },
    OcrImage { path: PathBuf, #[serde(default = "eng")] langs: String },
    OcrPdf { path: PathBuf, #[serde(default = "eng")] langs: String, #[serde(default = "five")] max_pages: u32 },
    ArchiveCreate { paths: Vec<PathBuf>, kind: String, output: Option<PathBuf> },
    ArchiveList { path: PathBuf },
    ArchiveExtract { path: PathBuf, out_dir: Option<PathBuf> },
    DocumentText { path: PathBuf },
    DocumentExport { path: PathBuf, #[serde(default)] markdown: bool },
    DocumentToPdf { path: PathBuf },
    RenamePreview { paths: Vec<PathBuf>, rule: RuleSpec },
    RenameApply { paths: Vec<PathBuf>, rule: RuleSpec },
    OrganizePreview { dir: PathBuf },
    OrganizeApply { dir: PathBuf },
    FindDuplicates { paths: Vec<PathBuf> },
    AnalyzeDir { dir: PathBuf, #[serde(default = "ten")] top_n: usize },
    CleanupSuggestions { dir: PathBuf },
}
fn q() -> u8 { 80 }
fn one() -> u32 { 1 }
fn eng() -> String { "eng".into() }
fn five() -> u32 { 5 }
fn ten() -> usize { 10 }

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleSpec {
    Replace { from: String, to: String }, Prefix { text: String }, Suffix { text: String },
    Numbered { pattern: String, #[serde(default = "one")] start: u32, #[serde(default = "three")] width: usize },
    Lowercase, Slugify, Explicit { names: Vec<(PathBuf, String)> },
}
fn three() -> usize { 3 }
impl From<RuleSpec> for RenameRule {
    fn from(r: RuleSpec) -> Self {
        match r {
            RuleSpec::Replace { from, to } => RenameRule::Replace { from, to }, RuleSpec::Prefix { text } => RenameRule::Prefix(text), RuleSpec::Suffix { text } => RenameRule::Suffix(text),
            RuleSpec::Numbered { pattern, start, width } => RenameRule::Numbered { pattern, start, width }, RuleSpec::Lowercase => RenameRule::Lowercase, RuleSpec::Slugify => RenameRule::Slugify,
            RuleSpec::Explicit { names } => RenameRule::Explicit(names),
        }
    }
}

fn fmt(s: &str) -> Result<ImgFormat> { ImgFormat::from_ext(s).ok_or_else(|| AyoError::InvalidInput(format!("unknown image format '{s}' (png, jpg, bmp, gif)"))) }
fn report(r: OpReport) -> Value { json!({ "outputs": r.outputs, "bytes_in": r.bytes_in, "bytes_out": r.bytes_out, "notes": r.notes }) }
fn paths<T: Serialize>(v: &T) -> Value { serde_json::to_value(v).unwrap_or(Value::Null) }

impl Toolkit {
    /// Execute a typed operation (blocking; call from `spawn_blocking`). Returns JSON for the UI.
    pub fn run(&self, op: FileOp, ctx: &Ctx) -> Result<Value> {
        Ok(match op {
            FileOp::ImageInfo { path } => paths(&self.image_info(&path)?),
            FileOp::ImagesResize { paths: p, max_width, max_height, format, quality, out_dir } => {
                let format = format.as_deref().map(fmt).transpose()?;
                report(self.images_resize(&p, &ResizeOpts { max_width, max_height, format, quality }, out_dir.as_deref(), ctx)?)
            }
            FileOp::ImagesCompress { paths: p, quality, out_dir } => report(self.images_compress(&p, quality, out_dir.as_deref(), ctx)?),
            FileOp::ImagesConvert { paths: p, format, quality, out_dir } => report(self.images_convert(&p, fmt(&format)?, quality, out_dir.as_deref(), ctx)?),
            FileOp::ImagesStripMetadata { paths: p, out_dir } => report(self.images_strip_metadata(&p, out_dir.as_deref(), ctx)?),
            FileOp::ImagesToPdf { paths: p, output } => report(self.images_to_pdf(&p, output.as_deref(), ctx)?),
            FileOp::PdfInfo { path } => json!({ "pages": self.pdf_page_count(&path)? }),
            FileOp::PdfMerge { paths: p, output } => report(self.pdf_merge(&p, output.as_deref(), ctx)?),
            FileOp::PdfSplit { path, every_n_pages } => report(self.pdf_split(&path, every_n_pages, ctx)?),
            FileOp::PdfRotate { path, degrees, pages } => report(self.pdf_rotate(&path, degrees, pages.as_deref(), ctx)?),
            FileOp::PdfCompress { path, quality } => {
                let q = match quality.as_deref().unwrap_or("ebook") { "screen" => PdfQuality::Screen, "ebook" => PdfQuality::Ebook, "printer" => PdfQuality::Printer, o => return Err(AyoError::InvalidInput(format!("unknown PDF quality '{o}' (screen, ebook, printer)"))) };
                report(self.pdf_compress(&path, q, ctx)?)
            }
            FileOp::PdfExtractText { path } => json!({ "text": self.pdf_extract_text(&path, ctx)? }),
            FileOp::PdfExtractImages { path } => report(self.pdf_extract_images(&path, ctx)?),
            FileOp::OcrImage { path, langs } => json!({ "text": self.ocr_image(&path, &langs, ctx)? }),
            FileOp::OcrPdf { path, langs, max_pages } => json!({ "text": self.ocr_pdf(&path, &langs, max_pages, ctx)? }),
            FileOp::ArchiveCreate { paths: p, kind, output } => {
                let k = match kind.as_str() { "zip" => ArchiveKind::Zip, "tar.gz" | "tgz" => ArchiveKind::TarGz, "tar" => ArchiveKind::Tar, o => return Err(AyoError::InvalidInput(format!("unknown archive kind '{o}' (zip, tar.gz, tar)"))) };
                report(self.archive_create(&p, k, output.as_deref(), ctx)?)
            }
            FileOp::ArchiveList { path } => json!({ "entries": self.archive_list(&path)?.into_iter().map(|e| json!({"path": e.path, "size": e.size, "is_dir": e.is_dir})).collect::<Vec<_>>() }),
            FileOp::ArchiveExtract { path, out_dir } => report(self.archive_extract(&path, out_dir.as_deref(), ctx)?),
            FileOp::DocumentText { path } => json!({ "text": self.document_to_text(&path)? }),
            FileOp::DocumentExport { path, markdown } => report(self.document_export(&path, markdown)?),
            FileOp::DocumentToPdf { path } => report(self.document_to_pdf(&path, ctx)?),
            FileOp::RenamePreview { paths: p, rule } => rename_json(&self.rename_preview(&p, &rule.into())?),
            FileOp::RenameApply { paths: p, rule } => { let plan = self.rename_preview(&p, &rule.into())?; report(self.rename_apply(&plan, ctx)?) }
            FileOp::OrganizePreview { dir } => json!({ "moves": self.organize_preview(&dir)?.into_iter().map(|(a, b)| json!({"from": a, "to": b})).collect::<Vec<_>>() }),
            FileOp::OrganizeApply { dir } => { let plan = self.organize_preview(&dir)?; report(self.organize_apply(&plan, ctx)?) }
            FileOp::FindDuplicates { paths: p } => json!({ "groups": self.find_duplicates(&p, ctx)?.into_iter().map(|g| json!({"size": g.size, "wasted": g.wasted(), "paths": g.paths})).collect::<Vec<_>>() }),
            FileOp::AnalyzeDir { dir, top_n } => { let a = self.analyze_dir(&dir, top_n.clamp(1, 100), ctx)?; json!({ "total_bytes": a.total_bytes, "file_count": a.file_count, "largest": a.largest, "by_extension": a.by_extension }) }
            FileOp::CleanupSuggestions { dir } => json!({ "suggestions": self.cleanup_suggestions(&dir, std::time::SystemTime::now(), ctx)?.into_iter().map(|s| json!({"kind": s.kind, "message": s.message, "paths": s.paths})).collect::<Vec<_>>() }),
        })
    }
}

fn rename_json(items: &[RenameItem]) -> Value {
    json!({ "items": items.iter().map(|i| json!({"from": i.from, "to": i.to, "status": match &i.status { RenameStatus::Ok => "ok", RenameStatus::Unchanged => "unchanged", RenameStatus::Conflict(_) => "conflict" }, "reason": if let RenameStatus::Conflict(r) = &i.status { r.as_str() } else { "" }})).collect::<Vec<_>>() })
}
