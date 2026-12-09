//! Image operations: resize, compress, convert, metadata inspect/strip, images -> PDF.
use super::*;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::FilterType;
use image::{ColorType, DynamicImage, GenericImageView, ImageEncoder};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImgFormat { Png, Jpeg, Bmp, Gif }
impl ImgFormat {
    pub fn ext(self) -> &'static str { match self { ImgFormat::Png => "png", ImgFormat::Jpeg => "jpg", ImgFormat::Bmp => "bmp", ImgFormat::Gif => "gif" } }
    pub fn from_ext(e: &str) -> Option<Self> { match e.to_lowercase().as_str() { "png" => Some(Self::Png), "jpg" | "jpeg" => Some(Self::Jpeg), "bmp" => Some(Self::Bmp), "gif" => Some(Self::Gif), _ => None } }
}

#[derive(Debug, Clone)]
pub struct ResizeOpts { pub max_width: Option<u32>, pub max_height: Option<u32>, pub format: Option<ImgFormat>, pub quality: u8 }

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImageInfo { pub width: u32, pub height: u32, pub format: String, pub bytes: u64, pub has_exif: bool, pub has_text_metadata: bool }

fn encode(img: &DynamicImage, fmt: ImgFormat, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let e = |e: image::ImageError| AyoError::Tool(format!("image encode failed: {e}"));
    match fmt {
        ImgFormat::Jpeg => { let rgb = img.to_rgb8(); JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).encode(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8).map_err(e)?; }
        ImgFormat::Png => { let rgba = img.to_rgba8(); PngEncoder::new_with_quality(&mut out, CompressionType::Best, PngFilter::Adaptive).write_image(rgba.as_raw(), rgba.width(), rgba.height(), ColorType::Rgba8).map_err(e)?; }
        ImgFormat::Bmp => img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageOutputFormat::Bmp).map_err(e)?,
        ImgFormat::Gif => img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageOutputFormat::Gif).map_err(e)?,
    }
    Ok(out)
}

fn load(p: &Path) -> Result<(DynamicImage, ImgFormat)> {
    let bytes = std::fs::read(p)?;
    let fmt = match image::guess_format(&bytes) {
        Ok(image::ImageFormat::Png) => ImgFormat::Png, Ok(image::ImageFormat::Jpeg) => ImgFormat::Jpeg,
        Ok(image::ImageFormat::Bmp) => ImgFormat::Bmp, Ok(image::ImageFormat::Gif) => ImgFormat::Gif,
        _ => return Err(AyoError::InvalidInput(format!("{} is not a supported image (PNG, JPEG, GIF, BMP)", p.display()))),
    };
    Ok((image::load_from_memory(&bytes).map_err(|e| AyoError::InvalidInput(format!("{}: {e}", p.display())))?, fmt))
}

fn jpeg_has_exif(b: &[u8]) -> bool { b.windows(6).take(65_536).any(|w| w == b"Exif\0\0") }
fn png_chunks(b: &[u8]) -> Vec<(usize, usize, [u8; 4])> {
    let mut out = Vec::new();
    let mut i = 8;
    while i + 12 <= b.len() {
        let len = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        let ty = [b[i + 4], b[i + 5], b[i + 6], b[i + 7]];
        let end = i + 12 + len;
        if end > b.len() { break; }
        out.push((i, end, ty));
        i = end;
    }
    out
}

/// Remove APP1..APP15 and COM segments from a JPEG without re-encoding (lossless). Keeps APP0 (JFIF).
pub fn strip_jpeg_metadata(b: &[u8]) -> Result<Vec<u8>> {
    if b.len() < 4 || b[0] != 0xFF || b[1] != 0xD8 { return Err(AyoError::InvalidInput("not a JPEG".into())); }
    let mut out = vec![0xFF, 0xD8];
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF { return Err(AyoError::InvalidInput("corrupt JPEG structure".into())); }
        let marker = b[i + 1];
        if marker == 0xD9 { out.extend_from_slice(&b[i..i + 2]); return Ok(out); }
        if marker == 0xDA { out.extend_from_slice(&b[i..]); return Ok(out); } // start of scan: copy the rest verbatim
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if len < 2 || i + 2 + len > b.len() { return Err(AyoError::InvalidInput("corrupt JPEG segment".into())); }
        let drop = (0xE1..=0xEF).contains(&marker) || marker == 0xFE;
        if !drop { out.extend_from_slice(&b[i..i + 2 + len]); }
        i += 2 + len;
    }
    Err(AyoError::InvalidInput("JPEG ended unexpectedly".into()))
}

/// Remove ancillary text/time/EXIF chunks from a PNG without re-encoding.
pub fn strip_png_metadata(b: &[u8]) -> Result<Vec<u8>> {
    if b.len() < 8 || &b[..8] != b"\x89PNG\r\n\x1a\n" { return Err(AyoError::InvalidInput("not a PNG".into())); }
    let mut out = b[..8].to_vec();
    for (s, e, ty) in png_chunks(b) { if !matches!(&ty, b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf" | b"tIME") { out.extend_from_slice(&b[s..e]); } }
    Ok(out)
}

impl Toolkit {
    fn each_image(&self, inputs: &[PathBuf], out_dir: Option<&Path>, ctx: &Ctx, mut f: impl FnMut(&Path, &Path, &mut OpReport) -> Result<()>) -> Result<OpReport> {
        let ins = self.inputs(inputs)?;
        let mut rep = OpReport::default();
        for (i, p) in ins.iter().enumerate() {
            ctx.check()?;
            let dir = self.out_dir(out_dir, p)?;
            match f(p, &dir, &mut rep) { Ok(()) => {}, Err(AyoError::Cancelled) => return Err(AyoError::Cancelled), Err(e) => rep.notes.push(format!("{}: {e}", p.display())) }
            ctx.report(i + 1, ins.len());
        }
        Ok(rep)
    }

    pub fn image_info(&self, p: &Path) -> Result<ImageInfo> {
        let p = self.input(p)?;
        let bytes = std::fs::read(&p)?;
        let (img, fmt) = load(&p)?;
        let (w, h) = img.dimensions();
        let (has_exif, has_text) = match fmt {
            ImgFormat::Jpeg => (jpeg_has_exif(&bytes), false),
            ImgFormat::Png => { let c = png_chunks(&bytes); (c.iter().any(|x| &x.2 == b"eXIf"), c.iter().any(|x| matches!(&x.2, b"tEXt" | b"zTXt" | b"iTXt"))) }
            _ => (false, false),
        };
        Ok(ImageInfo { width: w, height: h, format: format!("{fmt:?}").to_lowercase(), bytes: bytes.len() as u64, has_exif, has_text_metadata: has_text })
    }

    pub fn images_resize(&self, inputs: &[PathBuf], o: &ResizeOpts, out_dir: Option<&Path>, ctx: &Ctx) -> Result<OpReport> {
        if o.max_width.is_none() && o.max_height.is_none() { return Err(AyoError::InvalidInput("give a maximum width and/or height".into())); }
        if o.max_width == Some(0) || o.max_height == Some(0) { return Err(AyoError::InvalidInput("dimensions must be positive".into())); }
        self.each_image(inputs, out_dir, ctx, |p, dir, rep| {
            let (img, src_fmt) = load(p)?;
            let (w, h) = img.dimensions();
            let (mw, mh) = (o.max_width.unwrap_or(u32::MAX).min(w), o.max_height.unwrap_or(u32::MAX).min(h)); // never upscale
            let out_img = if (mw, mh) == (w, h) { img } else { img.resize(mw, mh, FilterType::Lanczos3) };
            let fmt = o.format.unwrap_or(src_fmt);
            let data = encode(&out_img, fmt, o.quality)?;
            let (stem, _) = stem_ext(p);
            let dest = self.unique_output(dir, &stem, &format!("-{}x{}", out_img.width(), out_img.height()), fmt.ext())?;
            std::fs::write(&dest, &data)?;
            rep.bytes_in += size_of(p); rep.bytes_out += data.len() as u64; rep.outputs.push(dest);
            Ok(())
        })
    }

    /// Re-encode to reduce size. If the result is not smaller, no file is produced and a note explains why.
    pub fn images_compress(&self, inputs: &[PathBuf], quality: u8, out_dir: Option<&Path>, ctx: &Ctx) -> Result<OpReport> {
        self.each_image(inputs, out_dir, ctx, |p, dir, rep| {
            let (img, fmt) = load(p)?;
            let before = size_of(p);
            let fmt = if fmt == ImgFormat::Gif || fmt == ImgFormat::Bmp { ImgFormat::Png } else { fmt };
            let data = encode(&img, fmt, quality)?;
            if data.len() as u64 >= before { rep.notes.push(format!("{}: already well compressed (re-encoding would not make it smaller); no file written", p.display())); return Ok(()); }
            let (stem, _) = stem_ext(p);
            let dest = self.unique_output(dir, &stem, ".compressed", fmt.ext())?;
            std::fs::write(&dest, &data)?;
            rep.bytes_in += before; rep.bytes_out += data.len() as u64; rep.outputs.push(dest);
            Ok(())
        })
    }

    pub fn images_convert(&self, inputs: &[PathBuf], to: ImgFormat, quality: u8, out_dir: Option<&Path>, ctx: &Ctx) -> Result<OpReport> {
        self.each_image(inputs, out_dir, ctx, |p, dir, rep| {
            let (img, _) = load(p)?;
            let data = encode(&img, to, quality)?;
            let (stem, _) = stem_ext(p);
            let dest = self.unique_output(dir, &stem, "", to.ext())?; // same stem, new extension; unique if it exists
            std::fs::write(&dest, &data)?;
            rep.bytes_in += size_of(p); rep.bytes_out += data.len() as u64; rep.outputs.push(dest);
            Ok(())
        })
    }

    /// Lossless metadata removal (EXIF/GPS/comments in JPEG; text/EXIF/time chunks in PNG).
    pub fn images_strip_metadata(&self, inputs: &[PathBuf], out_dir: Option<&Path>, ctx: &Ctx) -> Result<OpReport> {
        self.each_image(inputs, out_dir, ctx, |p, dir, rep| {
            let bytes = std::fs::read(p)?;
            let (_, fmt) = load(p)?;
            let clean = match fmt { ImgFormat::Jpeg => strip_jpeg_metadata(&bytes)?, ImgFormat::Png => strip_png_metadata(&bytes)?, _ => { rep.notes.push(format!("{}: this format carries no metadata we strip", p.display())); return Ok(()); } };
            let (stem, ext) = stem_ext(p);
            let dest = self.unique_output(dir, &stem, ".nometa", &ext)?;
            std::fs::write(&dest, &clean)?;
            rep.bytes_in += bytes.len() as u64; rep.bytes_out += clean.len() as u64; rep.outputs.push(dest);
            Ok(())
        })
    }

    /// One PDF page per image, in the given order. JPEGs are embedded without recompression.
    pub fn images_to_pdf(&self, inputs: &[PathBuf], output: Option<&Path>, ctx: &Ctx) -> Result<OpReport> {
        let ins = self.inputs(inputs)?;
        let mut pages = Vec::new();
        let mut rep = OpReport::default();
        for (i, p) in ins.iter().enumerate() {
            ctx.check()?;
            let bytes = std::fs::read(p)?;
            let (img, fmt) = load(p)?;
            let (w, h) = img.dimensions();
            let gray = matches!(img.color(), ColorType::L8 | ColorType::L16);
            let jpeg = if fmt == ImgFormat::Jpeg && !matches!(img.color(), ColorType::Rgba8 | ColorType::Rgba16) { bytes.clone() } else { encode(&flatten_on_white(&img), ImgFormat::Jpeg, 90)? };
            let gray = gray && fmt == ImgFormat::Jpeg;
            pages.push((jpeg, w, h, gray));
            rep.bytes_in += bytes.len() as u64;
            ctx.report(i + 1, ins.len());
        }
        let pdf = build_pdf(&pages);
        let dest = match output {
            Some(o) => self.policy.resolve_new(&o.display().to_string()).and_then(|d| if d.exists() { Err(AyoError::InvalidInput(format!("{} already exists; choose another name", d.display()))) } else { Ok(d) })?,
            None => { let first = &ins[0]; let dir = self.out_dir(None, first)?; let (stem, _) = stem_ext(first); self.unique_output(&dir, &stem, if ins.len() > 1 { "-combined" } else { "" }, "pdf")? }
        };
        std::fs::write(&dest, &pdf)?;
        rep.bytes_out = pdf.len() as u64;
        rep.outputs.push(dest);
        rep.notes.push("EXIF rotation is not applied to pages".into());
        Ok(rep)
    }
}

fn flatten_on_white(img: &DynamicImage) -> DynamicImage {
    let rgba = img.to_rgba8();
    let mut rgb = image::RgbImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = p[3] as u32;
        let blend = |c: u8| (((c as u32) * a + 255 * (255 - a)) / 255) as u8;
        rgb.put_pixel(x, y, image::Rgb([blend(p[0]), blend(p[1]), blend(p[2])]));
    }
    DynamicImage::ImageRgb8(rgb)
}

/// Minimal valid PDF 1.4: one page per JPEG (DCTDecode), page size = pixel size at 72 dpi, capped to 1200 pt.
fn build_pdf(pages: &[(Vec<u8>, u32, u32, bool)]) -> Vec<u8> {
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    let n = pages.len();
    let page_obj = |i: usize| 3 + i * 3;
    let push = |out: &mut Vec<u8>, offs: &mut Vec<usize>, body: Vec<u8>| { offs.push(out.len()); out.extend_from_slice(&body); };
    push(&mut out, &mut offsets, b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec());
    let kids: String = (0..n).map(|i| format!("{} 0 R", page_obj(i))).collect::<Vec<_>>().join(" ");
    push(&mut out, &mut offsets, format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {n} >>\nendobj\n").into_bytes());
    for (i, (jpeg, w, h, gray)) in pages.iter().enumerate() {
        let scale = (1200.0f64 / (*w).max(*h) as f64).min(1.0);
        let (pw, ph) = ((*w as f64 * scale).max(1.0), (*h as f64 * scale).max(1.0));
        let po = page_obj(i);
        push(&mut out, &mut offsets, format!("{po} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>\nendobj\n", po + 2, po + 1).into_bytes());
        let content = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im0 Do Q");
        push(&mut out, &mut offsets, format!("{} 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n", po + 1, content.len()).into_bytes());
        let cs = if *gray { "/DeviceGray" } else { "/DeviceRGB" };
        let mut img = format!("{} 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace {cs} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", po + 2, jpeg.len()).into_bytes();
        img.extend_from_slice(jpeg);
        img.extend_from_slice(b"\nendstream\nendobj\n");
        push(&mut out, &mut offsets, img);
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for o in &offsets { out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes()); }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes());
    out
}
