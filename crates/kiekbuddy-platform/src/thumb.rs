//! Cross-platform JPEG thumbnailer using the `image` crate.
//!
//! Supports JPEG, PNG, WebP, GIF, BMP and TIFF. HEIC/HEIF/AVIF and camera RAW
//! cannot be decoded here: on Windows a native Shell thumbnailer can replace
//! this one; until then those photos show a calm placeholder in the gallery
//! (the original still opens externally and can be ingested unchanged).

use std::io::Cursor;
use std::path::Path;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};
use kiekbuddy_core::platform::Thumbnailer;
use kiekbuddy_core::{CoreError, CoreResult};

#[derive(Debug, Clone, Default)]
pub struct ImageThumbnailer;

impl Thumbnailer for ImageThumbnailer {
    fn thumbnail_jpeg(&self, src: &Path, max_px: u32) -> CoreResult<Vec<u8>> {
        let max_px = max_px.clamp(32, 4096);
        let img = image::ImageReader::open(src)
            .map_err(|e| CoreError::Other(format!("openen mislukt: {e}")))?
            .with_guessed_format()
            .map_err(|e| CoreError::Other(format!("formaat onbekend: {e}")))?
            .decode()
            .map_err(|e| CoreError::Other(format!("decoderen mislukt: {e}")))?;
        Ok(encode_thumbnail(&img, max_px)?)
    }
}

/// Resize `img` to fit within `max_px` (longest side) and encode as JPEG.
pub fn encode_thumbnail(img: &DynamicImage, max_px: u32) -> CoreResult<Vec<u8>> {
    let (w, h) = (img.width(), img.height());
    let (tw, th) = fit_dimensions(w, h, max_px);
    let resized = if tw == w && th == h {
        img.clone()
    } else {
        img.resize(tw, th, FilterType::Triangle)
    };
    let rgb = DynamicImage::ImageRgb8(resized.to_rgb8());
    let mut out = Vec::new();
    let mut cursor = Cursor::new(&mut out);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, 82);
    enc.encode_image(&rgb).map_err(|e| {
        CoreError::Image(image::ImageError::IoError(std::io::Error::other(
            e.to_string(),
        )))
    })?;
    drop(cursor);
    Ok(out)
}

/// Fit `(w, h)` into a square of `max_px`, preserving aspect ratio; never upscale.
pub fn fit_dimensions(w: u32, h: u32, max_px: u32) -> (u32, u32) {
    if w <= max_px && h <= max_px {
        return (w.max(1), h.max(1));
    }
    let scale = max_px as f64 / w.max(h) as f64;
    (
        ((w as f64 * scale).round() as u32).max(1),
        ((h as f64 * scale).round() as u32).max(1),
    )
}

/// Decode image bytes and encode a thumbnail (used for the dev fixture generator).
pub fn thumbnail_from_bytes(bytes: &[u8], max_px: u32) -> CoreResult<Vec<u8>> {
    let img = image::load_from_memory(bytes)?;
    encode_thumbnail(&img, max_px)
}

/// Write a JPEG fixture to disk (dev helper, re-exported for tools).
pub fn encode_jpeg_fixture(img: &DynamicImage) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cursor = Cursor::new(&mut out);
    img.write_to(&mut cursor, ImageFormat::Jpeg)
        .expect("jpeg encode");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_preserve_aspect_and_never_upscale() {
        assert_eq!(fit_dimensions(4000, 3000, 320), (320, 240));
        assert_eq!(fit_dimensions(3000, 4000, 320), (240, 320));
        assert_eq!(fit_dimensions(100, 80, 320), (100, 80));
        assert_eq!(fit_dimensions(10, 10, 32), (10, 10));
    }

    #[test]
    fn thumbnails_real_images() {
        let bytes = kiekbuddy_core::testutil::solid_jpeg([120, 40, 200], 640, 480);
        let t = thumbnail_from_bytes(&bytes, 320).unwrap();
        let img = image::load_from_memory(&t).unwrap();
        assert_eq!((img.width(), img.height()), (320, 240));

        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("foto.png");
        std::fs::write(&p, kiekbuddy_core::testutil::solid_png([1, 2, 3], 60, 30)).unwrap();
        let out = ImageThumbnailer.thumbnail_jpeg(&p, 320).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (60, 30));

        // Not an image → error, never a panic.
        let bad = dir.path().join("kapot.jpg");
        std::fs::write(&bad, b"geen afbeelding").unwrap();
        assert!(ImageThumbnailer.thumbnail_jpeg(&bad, 320).is_err());
    }
}
