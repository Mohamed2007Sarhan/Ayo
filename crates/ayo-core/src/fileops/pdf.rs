//! PDF operations through qpdf / Ghostscript / poppler / tesseract.
use super::*;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfQuality { /// Smallest, ~72 dpi images
    Screen, /// Balanced, ~150 dpi
    Ebook, /// ~300 dpi
    Printer }
impl PdfQuality { fn gs(self) -> &'static str { match self { Self::Screen => "/screen", Self::Ebook => "/ebook", Self::Printer => "/printer" } } }

fn s(p: &Path) -> String { p.display().to_string() }

fn check(res: (i32, Vec<u8>, String), what: &str, ok_codes: &[i32]) -> Result<Vec<u8>> {
    if ok_codes.contains(&res.0) { Ok(res.1) } else { Err(AyoError::Tool(format!("{what} failed (exit {}): {}", res.0, res.2.trim()))) }
}

impl Toolkit {
    pub fn pdf_page_count(&self, p: &Path) -> Result<u32> {
        let p = self.input(p)?;
        let ctx = Ctx::default();
        let out = check(run_tool(&require("pdfinfo")?, &[s(&p)], Duration::from_secs(30), &ctx)?, "pdfinfo", &[0])?;
        String::from_utf8_lossy(&out).lines().find_map(|l| l.strip_prefix("Pages:").and_then(|v| v.trim().parse().ok())).ok_or_else(|| AyoError::Tool("could not read the page count (is this a valid PDF?)".into()))
    }

    pub fn pdf_merge(&self, inputs: &[PathBuf], output: Option<&Path>, ctx: &Ctx) -> Result<OpReport> {
        let ins = self.inputs(inputs)?;
        if ins.len() < 2 { return Err(AyoError::InvalidInput("merging needs at least two PDFs".into())); }
        let dest = match output { Some(o) => self.fresh(o)?, None => { let d = self.out_dir(None, &ins[0])?; let (stem, _) = stem_ext(&ins[0]); self.unique_output(&d, &stem, "-merged", "pdf")? } };
        let mut args = vec!["--empty".to_string(), "--pages".into()];
        args.extend(ins.iter().map(|p| s(p)));
        args.extend(["--".into(), s(&dest)]);
        check(run_tool(&require("qpdf")?, &args, TIMEOUT, ctx)?, "qpdf merge", &[0, 3])?; // 3 = warnings only
        Ok(OpReport { bytes_in: ins.iter().map(|p| size_of(p)).sum(), bytes_out: size_of(&dest), outputs: vec![dest], notes: vec![] })
    }

    /// Split into one PDF per page (`every_n_pages` = 1) or per N pages. Output goes into a new folder next to the input.
    pub fn pdf_split(&self, input: &Path, every_n_pages: u32, ctx: &Ctx) -> Result<OpReport> {
        let p = self.input(input)?;
        if every_n_pages == 0 { return Err(AyoError::InvalidInput("pages per file must be at least 1".into())); }
        let dir = p.parent().ok_or_else(|| AyoError::InvalidInput("no parent folder".into()))?;
        let (stem, _) = stem_ext(&p);
        let folder = self.unique_output(dir, &stem, "-split", "")?;
        std::fs::create_dir(&folder)?;
        let pattern = folder.join(format!("{stem}-%d.pdf"));
        let args = vec![s(&p), format!("--split-pages={every_n_pages}"), s(&pattern)];
        check(run_tool(&require("qpdf")?, &args, TIMEOUT, ctx)?, "qpdf split", &[0, 3])?;
        let mut outputs: Vec<PathBuf> = std::fs::read_dir(&folder)?.flatten().map(|e| e.path()).collect();
        outputs.sort();
        Ok(OpReport { bytes_in: size_of(&p), bytes_out: outputs.iter().map(|o| size_of(o)).sum(), outputs, notes: vec![] })
    }

    /// Rotate by 90/180/270 (clockwise). `pages` uses qpdf syntax such as "1-3,5" or "1-z"; None = all pages.
    pub fn pdf_rotate(&self, input: &Path, degrees: i32, pages: Option<&str>, ctx: &Ctx) -> Result<OpReport> {
        if !matches!(degrees.rem_euclid(360), 90 | 180 | 270) { return Err(AyoError::InvalidInput("rotation must be 90, 180 or 270 degrees".into())); }
        let range = pages.unwrap_or("1-z");
        if !range.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | ',' | 'z' | 'r')) { return Err(AyoError::InvalidInput("invalid page range".into())); }
        let p = self.input(input)?;
        let dir = self.out_dir(None, &p)?;
        let (stem, _) = stem_ext(&p);
        let dest = self.unique_output(&dir, &stem, "-rotated", "pdf")?;
        let args = vec![format!("--rotate=+{}:{range}", degrees.rem_euclid(360)), s(&p), s(&dest)];
        check(run_tool(&require("qpdf")?, &args, TIMEOUT, ctx)?, "qpdf rotate", &[0, 3])?;
        Ok(OpReport { bytes_in: size_of(&p), bytes_out: size_of(&dest), outputs: vec![dest], notes: vec![] })
    }

    /// Compress with Ghostscript (falls back to qpdf stream recompression if gs is absent).
    /// If the result is not smaller than the original, nothing is written.
    pub fn pdf_compress(&self, input: &Path, quality: PdfQuality, ctx: &Ctx) -> Result<OpReport> {
        let p = self.input(input)?;
        let dir = self.out_dir(None, &p)?;
        let (stem, _) = stem_ext(&p);
        let dest = self.unique_output(&dir, &stem, ".compressed", "pdf")?;
        let mut notes = vec![];
        if let Some(gs) = find_program("gs") {
            let args = vec!["-sDEVICE=pdfwrite".into(), "-dCompatibilityLevel=1.5".into(), format!("-dPDFSETTINGS={}", quality.gs()), "-dNOPAUSE".into(), "-dQUIET".into(), "-dBATCH".into(), "-dSAFER".into(), format!("-sOutputFile={}", s(&dest)), s(&p)];
            check(run_tool(&gs, &args, TIMEOUT, ctx)?, "Ghostscript", &[0])?;
        } else {
            notes.push("Ghostscript is not installed (sudo apt install ghostscript); used lossless qpdf recompression, which saves less".into());
            let args = vec!["--recompress-flate".into(), "--compression-level=9".into(), "--object-streams=generate".into(), s(&p), s(&dest)];
            check(run_tool(&require("qpdf")?, &args, TIMEOUT, ctx)?, "qpdf", &[0, 3])?;
        }
        let (before, after) = (size_of(&p), size_of(&dest));
        if after >= before {
            let _ = std::fs::remove_file(&dest);
            notes.push(format!("already optimized: the compressed copy ({after} bytes) was not smaller than the original ({before} bytes), so no file was kept"));
            return Ok(OpReport { bytes_in: before, bytes_out: before, outputs: vec![], notes });
        }
        Ok(OpReport { bytes_in: before, bytes_out: after, outputs: vec![dest], notes })
    }

    pub fn pdf_extract_text(&self, input: &Path, ctx: &Ctx) -> Result<String> {
        let p = self.input(input)?;
        let out = check(run_tool(&require("pdftotext")?, &["-layout".into(), s(&p), "-".into()], TIMEOUT, ctx)?, "pdftotext", &[0])?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// Extract embedded images into a new folder next to the PDF.
    pub fn pdf_extract_images(&self, input: &Path, ctx: &Ctx) -> Result<OpReport> {
        let p = self.input(input)?;
        let dir = p.parent().ok_or_else(|| AyoError::InvalidInput("no parent folder".into()))?;
        let (stem, _) = stem_ext(&p);
        let folder = self.unique_output(dir, &stem, "-images", "")?;
        std::fs::create_dir(&folder)?;
        check(run_tool(&require("pdfimages")?, &["-png".into(), s(&p), s(&folder.join("img"))], TIMEOUT, ctx)?, "pdfimages", &[0])?;
        let mut outputs: Vec<PathBuf> = std::fs::read_dir(&folder)?.flatten().map(|e| e.path()).collect();
        outputs.sort();
        let mut notes = vec![];
        if outputs.is_empty() { let _ = std::fs::remove_dir(&folder); notes.push("this PDF contains no embedded images".into()); }
        Ok(OpReport { bytes_in: size_of(&p), bytes_out: outputs.iter().map(|o| size_of(o)).sum(), outputs, notes })
    }

    /// OCR an image with tesseract. `langs` like "eng" or "ara+eng". Missing language data gives an install hint.
    pub fn ocr_image(&self, input: &Path, langs: &str, ctx: &Ctx) -> Result<String> {
        if langs.is_empty() || !langs.chars().all(|c| c.is_ascii_lowercase() || c == '+' || c == '_') { return Err(AyoError::InvalidInput("invalid OCR language list".into())); }
        let p = self.input(input)?;
        let res = run_tool(&require("tesseract")?, &[s(&p), "stdout".into(), "-l".into(), langs.into()], TIMEOUT, ctx)?;
        if res.0 != 0 {
            if res.2.contains("Failed loading language") || res.2.contains("Error opening data file") {
                return Err(AyoError::Tool(format!("OCR language data for '{langs}' is missing. Install it with: sudo apt install tesseract-ocr-{}", langs.split('+').next().unwrap_or("eng"))));
            }
            return Err(AyoError::Tool(format!("tesseract failed: {}", res.2.trim())));
        }
        Ok(String::from_utf8_lossy(&res.1).trim().to_string())
    }

    /// OCR a scanned PDF page range by rendering pages with pdftoppm. Returns text per page.
    pub fn ocr_pdf(&self, input: &Path, langs: &str, max_pages: u32, ctx: &Ctx) -> Result<String> {
        let p = self.input(input)?;
        let tmp = std::env::temp_dir().join(format!("ayo-ocr-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp)?;
        let res = (|| -> Result<String> {
            check(run_tool(&require("pdftoppm")?, &["-r".into(), "200".into(), "-png".into(), "-l".into(), max_pages.max(1).to_string(), s(&p), s(&tmp.join("pg"))], TIMEOUT, ctx)?, "pdftoppm", &[0])?;
            let mut pages: Vec<PathBuf> = std::fs::read_dir(&tmp)?.flatten().map(|e| e.path()).collect();
            pages.sort();
            let mut out = String::new();
            for (i, pg) in pages.iter().enumerate() {
                ctx.check()?;
                let exe = require("tesseract")?;
                let r = run_tool(&exe, &[s(pg), "stdout".into(), "-l".into(), langs.into()], TIMEOUT, ctx)?;
                if r.0 != 0 { return Err(AyoError::Tool(format!("tesseract failed: {}", r.2.trim()))); }
                out.push_str(&format!("--- page {} ---\n{}\n", i + 1, String::from_utf8_lossy(&r.1).trim()));
                ctx.report(i + 1, pages.len());
            }
            Ok(out)
        })();
        let _ = std::fs::remove_dir_all(&tmp);
        res
    }

    /// A user-chosen output path: must resolve inside allowed folders and must not exist.
    pub(crate) fn fresh(&self, o: &Path) -> Result<PathBuf> {
        let d = self.policy.resolve_new(&o.display().to_string())?;
        if d.exists() { return Err(AyoError::InvalidInput(format!("{} already exists; choose another name (existing files are never overwritten)", d.display()))); }
        Ok(d)
    }
}
