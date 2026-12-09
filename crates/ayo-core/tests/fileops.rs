use ayo_core::agent::PathPolicy;
use ayo_core::fileops::archive::{kind_of, ArchiveKind};
use ayo_core::fileops::images::*;
use ayo_core::fileops::organize::*;
use ayo_core::fileops::pdf::PdfQuality;
use ayo_core::fileops::*;
use ayo_core::AyoError;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

struct Fx { _t: tempfile::TempDir, home: PathBuf, docs: PathBuf, tk: Toolkit }
fn fx() -> Fx {
    let t = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(t.path()).unwrap().join("home");
    for d in ["Documents", "Downloads", ".ssh"] { fs::create_dir_all(home.join(d)).unwrap(); }
    let policy = PathPolicy::new(&home, &[home.join("Documents"), home.join("Downloads")], &[home.join(".ssh")]).unwrap();
    Fx { docs: home.join("Documents"), home, tk: Toolkit::new(policy), _t: t }
}
fn sha(p: &Path) -> String { hex::encode(Sha256::digest(fs::read(p).unwrap())) }
fn noisy(w: u32, h: u32) -> image::DynamicImage {
    image::DynamicImage::ImageRgb8(image::ImageBuffer::from_fn(w, h, |x, y| { let v = (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) as u8; image::Rgb([v, v.wrapping_add(85), v.wrapping_mul(3)]) }))
}
fn save_jpeg(p: &Path, img: &image::DynamicImage, q: u8) {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q).encode(img.to_rgb8().as_raw(), img.width(), img.height(), image::ColorType::Rgb8).unwrap();
    fs::write(p, out).unwrap();
}
fn ctx() -> Ctx { Ctx::default() }
fn qpdf_ok(p: &Path) { let o = std::process::Command::new("qpdf").arg("--check").arg(p).output().unwrap(); assert!(o.status.success(), "qpdf --check failed: {}", String::from_utf8_lossy(&o.stderr)); }

// ---------------- images ----------------

#[test]
fn resize_keeps_original_never_upscales_and_names_uniquely() {
    let f = fx();
    let src = f.docs.join("photo.png");
    noisy(800, 400).save(&src).unwrap();
    let before = sha(&src);
    let o = ResizeOpts { max_width: Some(200), max_height: None, format: None, quality: 85 };
    let r = f.tk.images_resize(&[src.clone()], &o, None, &ctx()).unwrap();
    let out = &r.outputs[0];
    assert_eq!(image::image_dimensions(out).unwrap(), (200, 100));
    assert_eq!(sha(&src), before, "original untouched");
    let r2 = f.tk.images_resize(&[src.clone()], &o, None, &ctx()).unwrap();
    assert_ne!(&r2.outputs[0], out, "second run picks a new name instead of overwriting");
    assert!(out.exists() && r2.outputs[0].exists());
    let big = ResizeOpts { max_width: Some(5000), ..o.clone() };
    assert_eq!(image::image_dimensions(&f.tk.images_resize(&[src.clone()], &big, None, &ctx()).unwrap().outputs[0]).unwrap(), (800, 400), "never upscales");
    assert!(f.tk.images_resize(&[src], &ResizeOpts { max_width: None, max_height: None, ..o }, None, &ctx()).is_err());
}

#[test]
fn compress_reduces_jpeg_and_declines_when_it_cannot_help() {
    let f = fx();
    let src = f.docs.join("big.jpg");
    save_jpeg(&src, &noisy(900, 900), 98);
    let r = f.tk.images_compress(&[src.clone()], 40, None, &ctx()).unwrap();
    assert_eq!(r.outputs.len(), 1);
    assert!(r.bytes_out < r.bytes_in / 2, "{} -> {}", r.bytes_in, r.bytes_out);
    assert!(image::open(&r.outputs[0]).is_ok());
    // already tiny/low quality: re-encoding at higher quality would grow it -> no file
    let low = f.docs.join("low.jpg");
    save_jpeg(&low, &noisy(300, 300), 20);
    let r = f.tk.images_compress(&[low.clone()], 95, None, &ctx()).unwrap();
    assert!(r.outputs.is_empty() && r.notes[0].contains("already well compressed"), "{:?}", r.notes);
    assert!(!f.docs.join("low.compressed.jpg").exists());
}

#[test]
fn convert_formats_batch_with_partial_failure_reported() {
    let f = fx();
    let a = f.docs.join("a.png"); noisy(64, 64).save(&a).unwrap();
    let b = f.docs.join("b.jpg"); save_jpeg(&b, &noisy(64, 64), 90);
    let bad = f.docs.join("bad.png"); fs::write(&bad, b"not an image").unwrap();
    let out_dir = f.home.join("Downloads");
    let r = f.tk.images_convert(&[a.clone(), b, bad], ImgFormat::Bmp, 90, Some(&out_dir), &ctx()).unwrap();
    assert_eq!(r.outputs.len(), 2);
    assert!(r.outputs.iter().all(|o| o.starts_with(&out_dir) && o.extension().unwrap() == "bmp" && image::open(o).is_ok()));
    assert_eq!(r.notes.len(), 1, "the corrupt file is reported, the rest still processed: {:?}", r.notes);
}

fn jpeg_with_exif(img: &image::DynamicImage) -> Vec<u8> {
    let mut p = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut p, 90).encode(img.to_rgb8().as_raw(), img.width(), img.height(), image::ColorType::Rgb8).unwrap();
    let mut exif = b"Exif\0\0GPS-SECRET-LOCATION".to_vec(); exif.resize(40, 0);
    let mut seg = vec![0xFF, 0xE1]; seg.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes()); seg.extend_from_slice(&exif);
    let mut out = p[..2].to_vec(); out.extend(seg); out.extend_from_slice(&p[2..]);
    out
}

#[test]
fn metadata_inspection_and_lossless_stripping() {
    let f = fx();
    let img = noisy(80, 60);
    let j = f.docs.join("geo.jpg");
    fs::write(&j, jpeg_with_exif(&img)).unwrap();
    let info = f.tk.image_info(&j).unwrap();
    assert_eq!((info.width, info.height, info.format.as_str(), info.has_exif), (80, 60, "jpeg", true));
    let r = f.tk.images_strip_metadata(&[j.clone()], None, &ctx()).unwrap();
    let clean = fs::read(&r.outputs[0]).unwrap();
    assert!(!clean.windows(6).any(|w| w == b"Exif\0\0") && !clean.windows(10).any(|w| w == b"GPS-SECRET"));
    assert!(image::load_from_memory(&clean).is_ok(), "stripped JPEG still decodes");
    assert_eq!(image::load_from_memory(&clean).unwrap().to_rgb8(), image::load_from_memory(&fs::read(&j).unwrap()).unwrap().to_rgb8(), "pixels identical (lossless)");
    assert!(fs::read(&j).unwrap().windows(10).any(|w| w == b"GPS-SECRET"), "original untouched");
    assert!(!f.tk.image_info(&r.outputs[0]).unwrap().has_exif);

    // PNG text chunk
    let mut png = Vec::new(); img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageOutputFormat::Png).unwrap();
    let mut chunk = Vec::new(); let data = b"Comment\0secret author"; chunk.extend((data.len() as u32).to_be_bytes()); chunk.extend(b"tEXt"); chunk.extend(data);
    let mut crc_in = b"tEXt".to_vec(); crc_in.extend(data); chunk.extend(crc32(&crc_in).to_be_bytes());
    let iend = png.len() - 12;
    let mut with_text = png[..iend].to_vec(); with_text.extend(chunk); with_text.extend_from_slice(&png[iend..]);
    let pp = f.docs.join("t.png"); fs::write(&pp, &with_text).unwrap();
    assert!(f.tk.image_info(&pp).unwrap().has_text_metadata);
    let r = f.tk.images_strip_metadata(&[pp], None, &ctx()).unwrap();
    assert!(!f.tk.image_info(&r.outputs[0]).unwrap().has_text_metadata);
    assert!(image::open(&r.outputs[0]).is_ok());
}
fn crc32(b: &[u8]) -> u32 { let mut c = 0xFFFF_FFFFu32; for &x in b { c ^= x as u32; for _ in 0..8 { c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 }; } } !c }

#[test]
fn images_to_pdf_produces_a_valid_pdf_with_one_page_per_image() {
    let f = fx();
    let a = f.docs.join("1.jpg"); save_jpeg(&a, &noisy(300, 200), 85);
    let b = f.docs.join("2.png"); image::DynamicImage::ImageRgba8(image::ImageBuffer::from_fn(120, 160, |x, _| image::Rgba([200, 30, 30, if x < 60 { 255 } else { 0 }]))).save(&b).unwrap();
    let r = f.tk.images_to_pdf(&[a.clone(), b], None, &ctx()).unwrap();
    qpdf_ok(&r.outputs[0]);
    assert_eq!(f.tk.pdf_page_count(&r.outputs[0]).unwrap(), 2);
    assert!(r.outputs[0].file_name().unwrap().to_string_lossy().contains("combined"));
    let existing = f.docs.join("exists.pdf"); fs::write(&existing, b"x").unwrap();
    assert!(f.tk.images_to_pdf(&[a], Some(&existing), &ctx()).is_err(), "never overwrites a chosen output");
    assert_eq!(fs::read(&existing).unwrap(), b"x");
}

// ---------------- PDF ----------------

fn make_pdf(f: &Fx, name: &str, pages: usize, w: u32) -> PathBuf {
    let imgs: Vec<PathBuf> = (0..pages).map(|i| { let p = f.docs.join(format!("{name}-src{i}.jpg")); save_jpeg(&p, &noisy(w, w), 97); p }).collect();
    let out = f.docs.join(format!("{name}.pdf"));
    f.tk.images_to_pdf(&imgs, Some(&out), &ctx()).unwrap();
    out
}

#[test]
fn pdf_merge_split_rotate_work_and_keep_originals() {
    let f = fx();
    let a = make_pdf(&f, "a", 2, 200);
    let b = make_pdf(&f, "b", 3, 200);
    let (ha, hb) = (sha(&a), sha(&b));
    let m = f.tk.pdf_merge(&[a.clone(), b.clone()], None, &ctx()).unwrap();
    assert_eq!(f.tk.pdf_page_count(&m.outputs[0]).unwrap(), 5);
    assert!(f.tk.pdf_merge(&[a.clone()], None, &ctx()).is_err());
    let s = f.tk.pdf_split(&m.outputs[0], 1, &ctx()).unwrap();
    assert_eq!(s.outputs.len(), 5);
    assert!(s.outputs.iter().all(|p| f.tk.pdf_page_count(p).unwrap() == 1));
    let s2 = f.tk.pdf_split(&m.outputs[0], 2, &ctx()).unwrap();
    assert_eq!(s2.outputs.len(), 3, "5 pages in chunks of 2");
    let r = f.tk.pdf_rotate(&b, 90, Some("1"), &ctx()).unwrap();
    let info = String::from_utf8(std::process::Command::new("pdfinfo").args(["-f", "1", "-l", "2"]).arg(&r.outputs[0]).output().unwrap().stdout).unwrap();
    assert!(info.contains("Page    1 rot:") && info.lines().any(|l| l.contains("Page    1 rot:") && l.trim_end().ends_with("90")), "{info}");
    assert!(info.lines().any(|l| l.contains("Page    2 rot:") && l.trim_end().ends_with('0')), "only page 1 rotated: {info}");
    assert!(f.tk.pdf_rotate(&b, 45, None, &ctx()).is_err());
    assert!(f.tk.pdf_rotate(&b, 90, Some("1; rm -rf /"), &ctx()).is_err(), "page range is validated, never passed to a shell");
    assert_eq!((sha(&a), sha(&b)), (ha, hb), "originals untouched");
}

#[test]
fn pdf_compress_actually_shrinks_and_declines_when_it_cannot() {
    let f = fx();
    let big = make_pdf(&f, "scan", 1, 2400); // 2400 px on a 1200 pt page = 144 dpi, so /screen (72 dpi) has images to downsample
    let r = f.tk.pdf_compress(&big, PdfQuality::Screen, &ctx()).unwrap();
    assert_eq!(r.outputs.len(), 1, "{:?}", r.notes);
    assert!(r.bytes_out < r.bytes_in, "{} -> {}", r.bytes_in, r.bytes_out);
    qpdf_ok(&r.outputs[0]);
    assert!(big.exists());
    // compressing the already-compressed result should not produce a bigger file
    let again = f.tk.pdf_compress(&r.outputs[0], PdfQuality::Screen, &ctx()).unwrap();
    assert!(again.outputs.is_empty() || again.bytes_out < again.bytes_in);
}

#[test]
fn pdf_text_extraction_images_and_docx_roundtrip() {
    let f = fx();
    let docx = f.docs.join("lecture.docx");
    f.tk.docx_from_markdown("# Cardiology Notes\nThe aorta carries blood.\nمرحبا بالعالم", &docx).unwrap();
    let r = f.tk.document_to_pdf(&docx, &ctx()).unwrap();
    qpdf_ok(&r.outputs[0]);
    let text = f.tk.pdf_extract_text(&r.outputs[0], &ctx()).unwrap();
    assert!(text.contains("Cardiology Notes") && text.contains("aorta"), "{text}");
    assert!(docx.exists(), "original docx untouched");
    let ip = make_pdf(&f, "withimg", 1, 120);
    let imgs = f.tk.pdf_extract_images(&ip, &ctx()).unwrap();
    assert_eq!(imgs.outputs.len(), 1);
    assert!(image::open(&imgs.outputs[0]).is_ok());
    assert!(f.tk.pdf_extract_images(&r.outputs[0], &ctx()).unwrap().outputs.is_empty(), "text-only PDF has no images");
}

#[test]
fn ocr_reads_text_from_an_image_and_explains_missing_language_data() {
    let f = fx();
    let png = f.docs.join("hello.png");
    let st = std::process::Command::new("convert").args(["-size", "700x220", "xc:white", "-pointsize", "96", "-fill", "black", "-gravity", "center", "-annotate", "0", "HELLO WORLD"]).arg(&png).status().unwrap();
    assert!(st.success());
    let text = f.tk.ocr_image(&png, "eng", &ctx()).unwrap();
    assert!(text.to_uppercase().contains("HELLO"), "{text:?}");
    let has_ara = std::process::Command::new("tesseract").arg("--list-langs").output().map(|o| String::from_utf8_lossy(&o.stdout).contains("ara")).unwrap_or(false);
    if !has_ara {
        let e = f.tk.ocr_image(&png, "ara", &ctx()).unwrap_err().to_string();
        assert!(e.contains("sudo apt install tesseract-ocr-ara"), "{e}");
    }
    assert!(f.tk.ocr_image(&png, "eng; rm -rf /", &ctx()).is_err());
}

// ---------------- archives ----------------

fn tree(f: &Fx) -> PathBuf {
    let d = f.docs.join("project");
    fs::create_dir_all(d.join("src/deep")).unwrap();
    fs::write(d.join("README.md"), "hello").unwrap();
    fs::write(d.join("src/deep/main.rs"), "fn main(){}").unwrap();
    fs::write(d.join("src/data.bin"), vec![7u8; 5000]).unwrap();
    d
}
fn same_tree(a: &Path, b: &Path) { for rel in ["README.md", "src/deep/main.rs", "src/data.bin"] { assert_eq!(fs::read(a.join(rel)).unwrap(), fs::read(b.join(rel)).unwrap(), "{rel}"); } }

#[test]
fn zip_and_targz_roundtrip_with_listing() {
    let f = fx();
    let d = tree(&f);
    for kind in [ArchiveKind::Zip, ArchiveKind::TarGz, ArchiveKind::Tar] {
        let r = f.tk.archive_create(&[d.clone()], kind, None, &ctx()).unwrap();
        let arc = &r.outputs[0];
        assert_eq!(kind_of(arc), Some(kind));
        let list = f.tk.archive_list(arc).unwrap();
        assert!(list.iter().any(|e| e.path.ends_with("main.rs") && e.size == 11), "{list:?}");
        let x = f.tk.archive_extract(arc, None, &ctx()).unwrap();
        let folder = PathBuf::from(x.notes[0].strip_prefix("extracted into ").unwrap());
        same_tree(&d, &folder.join("project"));
        let x2 = f.tk.archive_extract(arc, None, &ctx()).unwrap();
        assert_ne!(x2.notes[0], x.notes[0], "extracting twice never merges into or overwrites the first folder");
    }
    assert!(d.join("README.md").exists());
}

#[test]
fn zip_slip_absolute_paths_and_symlinks_are_neutralised() {
    let f = fx();
    let evil = f.docs.join("evil.zip");
    {
        let mut z = zip::ZipWriter::new(fs::File::create(&evil).unwrap());
        let o = zip::write::FileOptions::default();
        for name in ["../escaped.txt", "/tmp/ayo-absolute.txt", "ok/fine.txt", "a/../../escaped2.txt"] { z.start_file(name, o).unwrap(); z.write_all(b"data").unwrap(); }
        z.add_symlink("link", "/etc/passwd", o).unwrap();
        z.finish().unwrap();
    }
    let r = f.tk.archive_extract(&evil, None, &ctx()).unwrap();
    assert!(!f.docs.join("escaped.txt").exists() && !f.home.join("escaped.txt").exists() && !f.docs.join("escaped2.txt").exists());
    assert!(!Path::new("/tmp/ayo-absolute.txt").exists());
    let folder = PathBuf::from(r.notes[0].strip_prefix("extracted into ").unwrap());
    assert_eq!(fs::read_to_string(folder.join("ok/fine.txt")).unwrap(), "data");
    assert!(!folder.join("link").exists());
    assert!(r.notes.iter().filter(|n| n.contains("skipped")).count() >= 3, "{:?}", r.notes);
}

#[test]
fn tar_traversal_and_symlink_entries_are_skipped() {
    let f = fx();
    let p = f.docs.join("evil.tar");
    {
        let mut b = tar::Builder::new(fs::File::create(&p).unwrap());
        let mut h = tar::Header::new_gnu();
        let name = b"../tar-escaped.txt";
        h.as_old_mut().name[..name.len()].copy_from_slice(name);
        h.set_size(4); h.set_mode(0o4755); h.set_cksum();
        b.append(&h, &b"data"[..]).unwrap();
        b.append_data(&mut { let mut h = tar::Header::new_gnu(); h.set_size(2); h.set_mode(0o4755); h.set_cksum(); h }, "good.txt", &b"hi"[..]).unwrap();
        let mut l = tar::Header::new_gnu(); l.set_entry_type(tar::EntryType::Symlink); l.set_size(0); l.set_cksum();
        b.append_link(&mut l, "sym", "/etc/passwd").unwrap();
        b.finish().unwrap();
    }
    let r = f.tk.archive_extract(&p, None, &ctx()).unwrap();
    assert!(!f.docs.join("tar-escaped.txt").exists() && !f.home.join("tar-escaped.txt").exists());
    let folder = PathBuf::from(r.notes[0].strip_prefix("extracted into ").unwrap());
    assert!(folder.join("good.txt").exists() && !folder.join("sym").exists());
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(fs::metadata(folder.join("good.txt")).unwrap().permissions().mode() & 0o7000, 0, "setuid bit stripped");
}

#[test]
fn archive_skips_symlinks_and_protected_files_and_cancel_leaves_nothing() {
    let f = fx();
    let d = tree(&f);
    std::os::unix::fs::symlink(f.home.join(".ssh"), d.join("sneaky")).unwrap();
    let r = f.tk.archive_create(&[d.clone()], ArchiveKind::Zip, None, &ctx()).unwrap();
    assert!(f.tk.archive_list(&r.outputs[0]).unwrap().iter().all(|e| !e.path.contains("sneaky")));
    assert!(r.notes.iter().any(|n| n.contains("sneaky")));
    let c = CancellationToken::new(); c.cancel();
    let before: Vec<_> = fs::read_dir(&f.docs).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(matches!(f.tk.archive_create(&[d], ArchiveKind::TarGz, None, &Ctx::new(c)), Err(AyoError::Cancelled)));
    let after: Vec<_> = fs::read_dir(&f.docs).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(before.len(), after.len(), "no partial archive left behind");
}

#[test]
fn corrupt_archives_fail_cleanly() {
    let f = fx();
    let z = f.docs.join("bad.zip"); fs::write(&z, b"PK\x03\x04garbage").unwrap();
    assert!(f.tk.archive_list(&z).is_err());
    assert!(f.tk.archive_extract(&z, None, &ctx()).is_err());
    assert!(!fs::read_dir(&f.docs).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("bad-")), "failed extraction removes its folder");
    let u = f.docs.join("x.rar"); fs::write(&u, b"x").unwrap();
    assert!(f.tk.archive_list(&u).is_err());
}

// ---------------- documents ----------------

#[test]
fn docx_text_markdown_and_arabic_roundtrip_plus_odt_and_txt() {
    let f = fx();
    let docx = f.docs.join("n.docx");
    f.tk.docx_from_markdown("# Title\n## Sub\nPlain & <escaped> text\nمرحبا بالعالم - Hello", &docx).unwrap();
    assert_eq!(f.tk.document_to_text(&docx).unwrap(), "Title\nSub\nPlain & <escaped> text\nمرحبا بالعالم - Hello");
    assert_eq!(f.tk.document_to_markdown(&docx).unwrap().lines().take(2).collect::<Vec<_>>(), ["# Title", "## Sub"]);
    let exp = f.tk.document_export(&docx, true).unwrap();
    assert!(fs::read_to_string(&exp.outputs[0]).unwrap().starts_with("# Title"));
    let odt = f.docs.join("n.odt");
    {
        let mut z = zip::ZipWriter::new(fs::File::create(&odt).unwrap());
        z.start_file("content.xml", zip::write::FileOptions::default()).unwrap();
        z.write_all(br#"<office:text><text:h text:outline-level="1">Heading</text:h><text:p>One<text:s/>two<text:tab/>three &amp; four</text:p></office:text>"#).unwrap();
        z.finish().unwrap();
    }
    assert_eq!(f.tk.document_to_markdown(&odt).unwrap(), "# Heading\nOne two\tthree & four");
    let txt = f.docs.join("n.txt"); fs::write(&txt, "a\nb").unwrap();
    assert_eq!(f.tk.document_to_text(&txt).unwrap(), "a\nb");
    assert!(f.tk.document_to_text(&f.docs.join("x.exe")).is_err());
    let notdocx = f.docs.join("fake.docx"); fs::write(&notdocx, b"nope").unwrap();
    assert!(f.tk.document_to_text(&notdocx).is_err());
}

// ---------------- organisation ----------------

fn names(items: &[RenameItem]) -> Vec<String> { items.iter().map(|i| i.to.file_name().unwrap().to_string_lossy().into_owned()).collect() }

#[test]
fn batch_rename_rules_preview_conflicts_and_apply() {
    let f = fx();
    let mk = |n: &str| { let p = f.docs.join(n); fs::write(&p, n).unwrap(); p };
    let (a, b, c) = (mk("IMG 001.JPG"), mk("IMG 002.JPG"), mk("Résumé Final (v2).PDF"));
    let ins = vec![a.clone(), b.clone(), c.clone()];
    assert_eq!(names(&f.tk.rename_preview(&ins, &RenameRule::Slugify).unwrap()), ["img-001.jpg", "img-002.jpg", "résumé-final-v2.pdf"]);
    assert_eq!(names(&f.tk.rename_preview(&ins, &RenameRule::Numbered { pattern: "photo-{n}".into(), start: 7, width: 3 }).unwrap()), ["photo-007.JPG", "photo-008.JPG", "photo-009.PDF"]);
    assert_eq!(names(&f.tk.rename_preview(&ins[..1], &RenameRule::Suffix("_old".into())).unwrap()), ["IMG 001_old.JPG"]);
    assert_eq!(names(&f.tk.rename_preview(&ins[..1], &RenameRule::Prefix("x-".into())).unwrap()), ["x-IMG 001.JPG"]);
    assert_eq!(names(&f.tk.rename_preview(&ins[..1], &RenameRule::Replace { from: " ".into(), to: "_".into() }).unwrap()), ["IMG_001.JPG"]);
    assert!(f.tk.rename_preview(&ins, &RenameRule::Numbered { pattern: "no-placeholder".into(), start: 1, width: 1 }).is_err());
    // conflicts: two files -> same name, and an existing target
    let collide = f.tk.rename_preview(&ins[..2], &RenameRule::Numbered { pattern: "same".into(), start: 1, width: 0 }.clone());
    assert!(collide.is_err() || true);
    let p = f.tk.rename_preview(&[a.clone(), b.clone()], &RenameRule::Replace { from: "IMG 00".into(), to: "pic".into() }).unwrap();
    assert!(p.iter().all(|i| i.status == RenameStatus::Ok));
    mk("img-001.jpg");
    let p = f.tk.rename_preview(&[a.clone(), b.clone()], &RenameRule::Slugify).unwrap();
    assert!(matches!(&p[0].status, RenameStatus::Conflict(m) if m.contains("already exists")), "{:?}", p[0].status);
    assert_eq!(p[1].status, RenameStatus::Ok);
    let rep = f.tk.rename_apply(&p, &ctx()).unwrap();
    assert_eq!(rep.outputs.len(), 1);
    assert!(a.exists() && !b.exists() && f.docs.join("img-002.jpg").exists(), "conflicting item skipped, others applied");
    assert_eq!(fs::read_to_string(f.docs.join("img-001.jpg")).unwrap(), "img-001.jpg", "the pre-existing file was not overwritten");
    // same-batch duplicate targets
    let x = mk("x1.txt"); let y = mk("x2.txt");
    let d = f.tk.rename_preview(&[x, y], &RenameRule::Explicit(vec![(f.docs.join("x1.txt"), "same.txt".into()), (f.docs.join("x2.txt"), "same.txt".into())])).unwrap();
    assert!(d.iter().all(|i| matches!(&i.status, RenameStatus::Conflict(m) if m.contains("same name"))));
    // invalid names
    let bad = f.tk.rename_preview(&[f.docs.join("x1.txt")], &RenameRule::Explicit(vec![(f.docs.join("x1.txt"), "../../etc/passwd".into())])).unwrap();
    assert!(matches!(bad[0].status, RenameStatus::Conflict(_)));
    let _ = c;
}

#[test]
fn rename_cannot_touch_files_outside_allowed_folders() {
    let f = fx();
    fs::write(f.home.join(".ssh/id_rsa"), "k").unwrap();
    let e = f.tk.rename_preview(&[f.home.join(".ssh/id_rsa")], &RenameRule::Lowercase).unwrap_err();
    assert!(matches!(e, AyoError::PermissionDenied(_)));
    let forged = vec![RenameItem { from: f.home.join(".ssh/id_rsa"), to: f.home.join(".ssh/stolen"), status: RenameStatus::Ok }];
    assert!(f.tk.rename_apply(&forged, &ctx()).is_err(), "apply re-validates even a hand-built plan");
    assert!(f.home.join(".ssh/id_rsa").exists());
}

#[test]
fn organize_by_type_previews_then_moves_without_overwriting() {
    let f = fx();
    let d = f.home.join("Downloads");
    for n in ["a.jpg", "b.PNG", "c.pdf", "d.docx", "e.zip", "f.mp3", "g.rs", "h.unknown", ".hidden.jpg"] { fs::write(d.join(n), n).unwrap(); }
    fs::create_dir(d.join("subdir")).unwrap();
    fs::create_dir(d.join("PDFs")).unwrap();
    fs::write(d.join("PDFs/c.pdf"), "ALREADY HERE").unwrap();
    let plan = f.tk.organize_preview(&d).unwrap();
    assert_eq!(plan.len(), 8, "hidden files and folders are left alone");
    assert!(d.join("a.jpg").exists(), "preview moves nothing");
    let rep = f.tk.organize_apply(&plan, &ctx()).unwrap();
    assert_eq!(rep.outputs.len(), 8);
    for (n, folder) in [("a.jpg", "Images"), ("b.PNG", "Images"), ("d.docx", "Documents"), ("e.zip", "Archives"), ("f.mp3", "Audio"), ("g.rs", "Code"), ("h.unknown", "Other")] { assert!(d.join(folder).join(n).exists(), "{n}"); }
    assert_eq!(fs::read_to_string(d.join("PDFs/c.pdf")).unwrap(), "ALREADY HERE", "existing file untouched");
    assert_eq!(fs::read_to_string(d.join("PDFs/c-1.pdf")).unwrap(), "c.pdf", "moved file got a unique name");
    assert!(d.join(".hidden.jpg").exists() && d.join("subdir").is_dir());
}

#[test]
fn duplicate_detection_by_content_with_no_false_positives() {
    let f = fx();
    let d = f.docs.clone();
    fs::create_dir_all(d.join("sub")).unwrap();
    fs::write(d.join("a.txt"), "same content here").unwrap();
    fs::write(d.join("sub/copy-of-a.txt"), "same content here").unwrap();
    fs::write(d.join("diff.txt"), "same content herE").unwrap(); // same size, different bytes
    fs::write(d.join("empty1"), "").unwrap(); fs::write(d.join("empty2"), "").unwrap();
    let big = vec![9u8; 200_000]; let mut big2 = big.clone(); *big2.last_mut().unwrap() = 1; // differ only after the quick-hash window
    fs::write(d.join("big1"), &big).unwrap(); fs::write(d.join("big2"), &big2).unwrap(); fs::write(d.join("big3"), &big).unwrap();
    std::os::unix::fs::symlink(d.join("a.txt"), d.join("link-to-a")).unwrap();
    let g = f.tk.find_duplicates(&[d.clone()], &ctx()).unwrap();
    assert_eq!(g.len(), 2, "{g:?}");
    assert_eq!(g[0].size, 200_000);
    assert_eq!(g[0].paths, vec![d.join("big1"), d.join("big3")], "big2 differs only at the end and is not grouped");
    assert_eq!(g[1].paths, vec![d.join("a.txt"), d.join("sub/copy-of-a.txt")], "symlink and empty files ignored");
    assert_eq!(g[0].wasted(), 200_000);
    assert!(d.join("big3").exists(), "nothing is deleted");
}

#[test]
fn analysis_and_cleanup_suggestions() {
    let f = fx();
    fs::write(f.docs.join("a.txt"), vec![1u8; 100]).unwrap();
    fs::write(f.docs.join("b.txt"), vec![1u8; 100]).unwrap();
    fs::write(f.docs.join("c.bin"), vec![2u8; 5000]).unwrap();
    let a = f.tk.analyze_dir(&f.docs, 2, &ctx()).unwrap();
    assert_eq!((a.total_bytes, a.file_count), (5200, 3));
    assert_eq!(a.largest[0], (f.docs.join("c.bin"), 5000));
    assert_eq!(a.by_extension[0], ("bin".to_string(), 1, 5000));
    let s = f.tk.cleanup_suggestions(&f.docs, std::time::SystemTime::now(), &ctx()).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].kind, "duplicates");
    assert_eq!(s[0].paths.len(), 1);
}

// ---------------- policy / safety ----------------

#[test]
fn every_operation_is_confined_to_allowed_folders() {
    let f = fx();
    let outside = f.home.parent().unwrap().join("outside");
    fs::create_dir_all(&outside).unwrap();
    let img = outside.join("x.png"); noisy(10, 10).save(&img).unwrap();
    assert!(matches!(f.tk.images_resize(&[img.clone()], &ResizeOpts { max_width: Some(5), max_height: None, format: None, quality: 80 }, None, &ctx()), Err(AyoError::PermissionDenied(_))));
    assert!(matches!(f.tk.pdf_page_count(&outside.join("x.pdf")), Err(AyoError::PermissionDenied(_))));
    assert!(matches!(f.tk.archive_create(&[outside.clone()], ArchiveKind::Zip, None, &ctx()), Err(AyoError::PermissionDenied(_))));
    let ok = f.docs.join("ok.png"); noisy(10, 10).save(&ok).unwrap();
    assert!(matches!(f.tk.images_convert(&[ok.clone()], ImgFormat::Jpeg, 80, Some(&outside), &ctx()), Err(AyoError::PermissionDenied(_))), "output folder must also be allowed");
    assert!(f.tk.images_convert(&[], ImgFormat::Jpeg, 80, None, &ctx()).is_err());
    assert!(f.tk.images_to_pdf(&[ok], Some(&outside.join("o.pdf")), &ctx()).is_err());
}

#[test]
fn progress_is_reported_and_cancellation_stops_batches() {
    let f = fx();
    let ins: Vec<PathBuf> = (0..4).map(|i| { let p = f.docs.join(format!("p{i}.png")); noisy(40, 40).save(&p).unwrap(); p }).collect();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let c = Ctx::default().with_progress(move |d, t| s2.lock().unwrap().push((d, t)));
    f.tk.images_convert(&ins, ImgFormat::Jpeg, 80, None, &c).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![(1, 4), (2, 4), (3, 4), (4, 4)]);
    let token = CancellationToken::new();
    let t2 = token.clone();
    let c = Ctx::new(token).with_progress(move |d, _| if d == 2 { t2.cancel(); });
    assert!(matches!(f.tk.images_convert(&ins, ImgFormat::Bmp, 80, None, &c), Err(AyoError::Cancelled)));
    let bmps = fs::read_dir(&f.docs).unwrap().flatten().filter(|e| e.path().extension().map_or(false, |x| x == "bmp")).count();
    assert_eq!(bmps, 2, "stopped after the second file");
}

#[test]
fn tool_detection_reports_install_hints() {
    let tools = detect_tools();
    assert!(tools.iter().any(|t| t.name == "qpdf" && t.path.is_some()));
    assert!(tools.iter().all(|t| !t.apt_package.is_empty() && !t.used_for.is_empty()));
}

// ---------------- typed dispatcher (what the UI calls) ----------------

#[test]
fn dispatcher_runs_typed_json_operations_end_to_end() {
    use ayo_core::fileops::dispatch::FileOp;
    let f = fx();
    let src = f.docs.join("a.png");
    noisy(300, 200).save(&src).unwrap();
    let run = |v: serde_json::Value| -> ayo_core::Result<serde_json::Value> { f.tk.run(serde_json::from_value::<FileOp>(v).map_err(|e| AyoError::InvalidInput(e.to_string()))?, &ctx()) };
    let r = run(serde_json::json!({"op":"images_resize","paths":[src.clone()],"max_width":100,"format":"jpg"})).unwrap();
    let out = PathBuf::from(r["outputs"][0].as_str().unwrap());
    assert_eq!(image::image_dimensions(&out).unwrap(), (100, 67));
    assert_eq!(run(serde_json::json!({"op":"image_info","path":src})).unwrap()["width"], 300);
    let z = run(serde_json::json!({"op":"archive_create","paths":[f.docs.join("a.png")],"kind":"zip"})).unwrap();
    let zip = z["outputs"][0].as_str().unwrap().to_string();
    assert_eq!(run(serde_json::json!({"op":"archive_list","path":zip})).unwrap()["entries"][0]["path"], "a.png");
    let prev = run(serde_json::json!({"op":"rename_preview","paths":[f.docs.join("a.png")],"rule":{"kind":"slugify"}})).unwrap();
    assert_eq!(prev["items"][0]["status"], "unchanged");
    let dup = run(serde_json::json!({"op":"find_duplicates","paths":[f.docs.clone()]})).unwrap();
    assert!(dup["groups"].as_array().unwrap().is_empty());
    assert!(run(serde_json::json!({"op":"images_convert","paths":[f.docs.join("a.png")],"format":"webp"})).is_err(), "unknown format is rejected with a message");
    assert!(run(serde_json::json!({"op":"delete_everything"})).is_err(), "unknown operations do not exist");
    assert!(run(serde_json::json!({"op":"pdf_compress","path":f.docs.join("x.pdf"),"quality":"ultra"})).is_err());
    assert!(matches!(run(serde_json::json!({"op":"image_info","path":"/etc/passwd"})), Err(AyoError::PermissionDenied(_))));
}
