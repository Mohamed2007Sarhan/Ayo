//! Image preparation: downscale and recompress before upload.
use crate::{AyoError, Result};
use base64::Engine;
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, ColorType, DynamicImage, GenericImageView};

#[derive(Debug, Clone)]
pub struct ImageOptions {
    /// Longest edge, in pixels, after downscaling.
    pub max_dim: u32,
    pub jpeg_quality: u8,
    /// Upper bound for the encoded image (before base64).
    pub max_bytes: usize,
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self { max_dim: 1568, jpeg_quality: 85, max_bytes: 3 * 1024 * 1024 }
    }
}

pub struct PreparedImage {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    pub encoded_bytes: usize,
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode(rgb.as_raw(), rgb.width(), rgb.height(), ColorType::Rgb8)
        .map_err(|e| AyoError::InvalidInput(format!("image encode failed: {e}")))?;
    Ok(out)
}

/// Decode (PNG/JPEG), downscale to `max_dim`, and re-encode as JPEG, tightening
/// quality and size until the result fits `max_bytes`.
pub fn prepare_image(bytes: &[u8], opts: &ImageOptions) -> Result<PreparedImage> {
    let mut img = image::load_from_memory(bytes).map_err(|e| AyoError::InvalidInput(format!("unsupported or corrupt image: {e}")))?;
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Err(AyoError::InvalidInput("image has zero size".into()));
    }
    if w.max(h) > opts.max_dim {
        img = img.resize(opts.max_dim, opts.max_dim, FilterType::Triangle);
    }
    let mut quality = opts.jpeg_quality;
    loop {
        let enc = encode_jpeg(&img, quality)?;
        if enc.len() <= opts.max_bytes {
            let (w, h) = img.dimensions();
            let b64 = base64::engine::general_purpose::STANDARD.encode(&enc);
            return Ok(PreparedImage { data_url: format!("data:image/jpeg;base64,{b64}"), width: w, height: h, encoded_bytes: enc.len() });
        }
        if quality > 50 {
            quality -= 15;
        } else if img.width().max(img.height()) > 256 {
            let (nw, nh) = (img.width() * 3 / 4, img.height() * 3 / 4);
            img = img.resize(nw.max(1), nh.max(1), FilterType::Triangle);
        } else {
            return Err(AyoError::InvalidInput("image cannot be compressed below the size limit".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, ImageOutputFormat, Rgb};
    use std::io::Cursor;

    fn noisy_png(w: u32, h: u32) -> Vec<u8> {
        let img = ImageBuffer::from_fn(w, h, |x, y| {
            let v = (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) as u8;
            Rgb([v, v.wrapping_add(85), v.wrapping_mul(3)])
        });
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(img).write_to(&mut out, ImageOutputFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn downscales_large_images() {
        let p = prepare_image(&noisy_png(3000, 1500), &ImageOptions::default()).unwrap();
        assert_eq!(p.width, 1568);
        assert!(p.height <= 784 + 1);
        assert!(p.data_url.starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn small_images_keep_their_size() {
        let p = prepare_image(&noisy_png(200, 100), &ImageOptions::default()).unwrap();
        assert_eq!((p.width, p.height), (200, 100));
    }

    #[test]
    fn enforces_byte_budget() {
        let opts = ImageOptions { max_bytes: 40_000, ..Default::default() };
        let p = prepare_image(&noisy_png(1600, 1200), &opts).unwrap();
        assert!(p.encoded_bytes <= 40_000, "{}", p.encoded_bytes);
    }

    #[test]
    fn rejects_garbage() {
        assert!(prepare_image(b"not an image", &ImageOptions::default()).is_err());
    }
}
