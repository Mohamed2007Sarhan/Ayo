//! Documents: DOCX/ODT/TXT/MD text extraction, Markdown conversion, DOCX creation, DOCX/ODT -> PDF.
use super::*;
use regex::Regex;
use std::io::{Read, Write};
use std::sync::OnceLock;

fn unescape(s: &str) -> String { s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&") }
fn escape(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

fn zip_entry(p: &Path, name: &str) -> Result<String> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(p)?).map_err(|e| AyoError::InvalidInput(format!("not a valid document container: {e}")))?;
    let mut f = z.by_name(name).map_err(|_| AyoError::InvalidInput(format!("'{name}' is missing; not a valid document")))?;
    if f.size() > 100 << 20 { return Err(AyoError::InvalidInput("document content is too large".into())); }
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(s)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block { pub heading: Option<u8>, pub text: String }

fn docx_blocks(xml: &str) -> Vec<Block> {
    static P: OnceLock<(Regex, Regex, Regex)> = OnceLock::new();
    let (t, style, brk) = P.get_or_init(|| (Regex::new(r"<w:t(?:\s[^>]*)?>([^<]*)</w:t>|<w:tab/>|<w:br/>").unwrap(), Regex::new(r#"<w:pStyle w:val="(?:Heading|heading)(\d)""#).unwrap(), Regex::new(r"").unwrap()));
    let _ = brk;
    xml.split("</w:p>").filter(|p| p.contains("<w:p>") || p.contains("<w:p ") || p.contains("<w:t")).map(|p| {
        let mut text = String::new();
        for c in t.captures_iter(p) {
            match c.get(1) { Some(m) => text.push_str(&unescape(m.as_str())), None => text.push(if c[0].contains("tab") { '\t' } else { '\n' }) }
        }
        Block { heading: style.captures(p).and_then(|c| c[1].parse().ok()), text }
    }).collect()
}

fn odt_blocks(xml: &str) -> Vec<Block> {
    static P: OnceLock<(Regex, Regex, Regex)> = OnceLock::new();
    let (para, tag, lvl) = P.get_or_init(|| (Regex::new(r"(?s)<text:(p|h)\b([^>]*)>(.*?)</text:(?:p|h)>").unwrap(), Regex::new(r"<[^>]+>").unwrap(), Regex::new(r#"text:outline-level="(\d)""#).unwrap()));
    para.captures_iter(xml).map(|c| {
        let inner = c[3].replace("<text:tab/>", "\t").replace("<text:line-break/>", "\n").replace("<text:s/>", " ");
        Block { heading: if &c[1] == "h" { lvl.captures(&c[2]).and_then(|l| l[1].parse().ok()).or(Some(1)) } else { None }, text: unescape(&tag.replace_all(&inner, "")) }
    }).collect()
}

impl Toolkit {
    pub fn document_blocks(&self, p: &Path) -> Result<Vec<Block>> {
        let p = self.input(p)?;
        match stem_ext(&p).1.as_str() {
            "docx" => Ok(docx_blocks(&zip_entry(&p, "word/document.xml")?)),
            "odt" => Ok(odt_blocks(&zip_entry(&p, "content.xml")?)),
            "txt" | "md" | "markdown" => {
                if size_of(&p) > 20 << 20 { return Err(AyoError::InvalidInput("text file is too large (limit 20 MB)".into())); }
                Ok(String::from_utf8_lossy(&std::fs::read(&p)?).lines().map(|l| Block { heading: None, text: l.to_string() }).collect())
            }
            other => Err(AyoError::InvalidInput(format!(".{other} is not a supported document type (docx, odt, txt, md)"))),
        }
    }

    pub fn document_to_text(&self, p: &Path) -> Result<String> {
        Ok(self.document_blocks(p)?.into_iter().map(|b| b.text).collect::<Vec<_>>().join("\n"))
    }

    pub fn document_to_markdown(&self, p: &Path) -> Result<String> {
        Ok(self.document_blocks(p)?.into_iter().map(|b| match b.heading { Some(n) if !b.text.trim().is_empty() => format!("{} {}", "#".repeat(n.clamp(1, 6) as usize), b.text.trim()), _ => b.text }).collect::<Vec<_>>().join("\n"))
    }

    /// Write extracted text/markdown next to the source as a new file.
    pub fn document_export(&self, p: &Path, markdown: bool) -> Result<OpReport> {
        let src = self.input(p)?;
        let body = if markdown { self.document_to_markdown(&src)? } else { self.document_to_text(&src)? };
        let dir = self.out_dir(None, &src)?;
        let (stem, _) = stem_ext(&src);
        let dest = self.unique_output(&dir, &stem, "", if markdown { "md" } else { "txt" })?;
        std::fs::write(&dest, body.as_bytes())?;
        Ok(OpReport { bytes_in: size_of(&src), bytes_out: size_of(&dest), outputs: vec![dest], notes: vec![] })
    }

    /// Create a .docx from Markdown-ish text (`#`..`###` headings become bold, larger paragraphs). Arabic/RTL text is marked bidi.
    pub fn docx_from_markdown(&self, md: &str, output: &Path) -> Result<OpReport> {
        let dest = self.fresh(output)?;
        let rtl = |s: &str| s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
        let mut body = String::new();
        for line in md.lines() {
            let (level, text) = { let t = line.trim_start(); let n = t.chars().take_while(|c| *c == '#').count(); if (1..=6).contains(&n) && t[n..].starts_with(' ') { (n, t[n + 1..].trim()) } else { (0, line) } };
            let ppr = format!("<w:pPr>{}{}</w:pPr>", if level > 0 { format!("<w:pStyle w:val=\"Heading{level}\"/>") } else { String::new() }, if rtl(text) { "<w:bidi/>" } else { "" });
            let rpr = if level > 0 { format!("<w:rPr><w:b/><w:sz w:val=\"{}\"/></w:rPr>", 40 - level * 4) } else { String::new() };
            let rtl_r = if rtl(text) { "<w:rPr><w:rtl/></w:rPr>" } else { "" };
            let rpr = if rpr.is_empty() { rtl_r.to_string() } else { rpr };
            body.push_str(&format!("<w:p>{ppr}<w:r>{rpr}<w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>", escape(text)));
        }
        let doc = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>");
        let f = std::fs::File::create(&dest)?;
        let mut z = zip::ZipWriter::new(f);
        let o = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut add = |name: &str, data: &str| -> Result<()> { z.start_file(name, o).map_err(|e| AyoError::Tool(e.to_string()))?; z.write_all(data.as_bytes())?; Ok(()) };
        add("[Content_Types].xml", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>")?;
        add("_rels/.rels", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>")?;
        add("word/document.xml", &doc)?;
        z.finish().map_err(|e| AyoError::Tool(e.to_string()))?;
        Ok(OpReport { bytes_out: size_of(&dest), outputs: vec![dest], ..Default::default() })
    }

    /// DOCX/ODT/TXT/etc. -> PDF with LibreOffice (headless, throwaway profile so it never touches the user's settings).
    pub fn document_to_pdf(&self, p: &Path, ctx: &Ctx) -> Result<OpReport> {
        let src = self.input(p)?;
        let soffice = require("soffice")?;
        let tmp = std::env::temp_dir().join(format!("ayo-lo-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp)?;
        let res = (|| -> Result<OpReport> {
            let args = vec![format!("-env:UserInstallation=file://{}/profile", tmp.display()), "--headless".into(), "--norestore".into(), "--convert-to".into(), "pdf".into(), "--outdir".into(), tmp.display().to_string(), src.display().to_string()];
            let (code, _, err) = run_tool(&soffice, &args, std::time::Duration::from_secs(180), ctx)?;
            let (stem, _) = stem_ext(&src);
            let produced = tmp.join(format!("{stem}.pdf"));
            if code != 0 || !produced.is_file() { return Err(AyoError::Tool(format!("LibreOffice could not convert this file (exit {code}): {}", err.trim()))); }
            let dir = self.out_dir(None, &src)?;
            let dest = self.unique_output(&dir, &stem, "", "pdf")?;
            std::fs::copy(&produced, &dest)?;
            Ok(OpReport { bytes_in: size_of(&src), bytes_out: size_of(&dest), outputs: vec![dest], notes: vec![] })
        })();
        let _ = std::fs::remove_dir_all(&tmp);
        res
    }
}
