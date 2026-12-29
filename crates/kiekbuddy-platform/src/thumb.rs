//! Cross-platform JPEG thumbnailer.
//!
//! Standard formats use the `image` crate. JPEGs go through `zune-jpeg` with
//! reduced-IDCT decoding so a 320 px thumbnail of a 24 MP photo does not decode
//! all 24 million pixels first. Camera RAW files (CR2, CR3, NEF, ARW, DNG, ...)
//! are decoded from the JPEG preview most cameras embed in the file. HEIC/HEIF
//! and RAW files without a readable embedded preview still fail calmly; the UI
//! shows a format placeholder and explains why in the info panel.

use std::io::Cursor;
use std::path::Path;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, RgbImage};
use kiekbuddy_core::exif::{category_for_ext, MediaCategory};
use kiekbuddy_core::platform::Thumbnailer;
use kiekbuddy_core::{CoreError, CoreResult};
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::{JpegDecoder, JpegScale};

#[derive(Debug, Clone, Default)]
pub struct ImageThumbnailer;

impl Thumbnailer for ImageThumbnailer {
    fn thumbnail_jpeg(&self, src: &Path, max_px: u32) -> CoreResult<Vec<u8>> {
        let max_px = max_px.clamp(32, 4096);
        match category_for_ext(&kiekbuddy_core::exif::ext_lower(src)) {
            // Camera RAW: use the largest embedded JPEG preview (full-size or
            // medium preview), which is present in almost every RAW file.
            MediaCategory::Raw => thumbnail_from_raw(src, max_px),
            // HEIC/HEIF/AVIF cannot be decoded by the `image` crate; report a
            // clear error instead of a generic decoder failure.
            MediaCategory::Heic => Err(CoreError::Other(format!(
                "no preview decoder for {}",
                kiekbuddy_core::exif::ext_lower(src).to_ascii_uppercase()
            ))),
            MediaCategory::Video => Err(CoreError::Other("videos have no thumbnail".into())),
            MediaCategory::Standard | MediaCategory::Other => {
                if matches!(
                    kiekbuddy_core::exif::ext_lower(src).as_str(),
                    "jpg" | "jpeg"
                ) {
                    if let Ok(bytes) = std::fs::read(src) {
                        if let Ok(decoded) = decode_jpeg_scaled(&bytes, max_px) {
                            let turn = kiekbuddy_core::exif::orientation_from_bytes(&bytes);
                            return encode_rgb_thumbnail(decoded, max_px, turn);
                        }
                    }
                }
                thumbnail_from_image_crate(src, max_px)
            }
        }
    }

    fn quick_jpeg(&self, src: &Path) -> Option<Vec<u8>> {
        let small = kiekbuddy_core::exif::embedded_thumb(src)?;
        let mut img = image::load_from_memory_with_format(&small.jpeg, ImageFormat::Jpeg).ok()?;
        // Cameras add black bars to fit a 3:2 photo in a 4:3 picture.
        if let Some((pw, ph)) = small.photo_size {
            let (w, h) = (img.width(), img.height());
            let fit_h = (w as u64 * ph as u64 / pw as u64) as u32;
            let fit_w = (h as u64 * pw as u64 / ph as u64) as u32;
            if fit_h > 0 && fit_h + 2 < h {
                img = img.crop_imm(0, (h - fit_h).div_ceil(2), w, fit_h);
            } else if fit_w > 0 && fit_w + 2 < w {
                img = img.crop_imm((w - fit_w).div_ceil(2), 0, fit_w, h);
            }
        }
        encode_rgb_final(&upright(img.to_rgb8(), small.orientation)).ok()
    }
}

fn thumbnail_from_image_crate(src: &Path, max_px: u32) -> CoreResult<Vec<u8>> {
    let img = image::ImageReader::open(src)
        .map_err(|e| CoreError::Other(format!("openen mislukt: {e}")))?
        .with_guessed_format()
        .map_err(|e| CoreError::Other(format!("formaat onbekend: {e}")))?
        .decode()
        .map_err(|e| CoreError::Other(format!("decoderen mislukt: {e}")))?;
    let small = resize_to_fit(&img, max_px);
    let turn = std::fs::File::open(src)
        .ok()
        .and_then(|f| {
            use std::io::Read;
            let mut head = Vec::new();
            f.take(1024 * 1024).read_to_end(&mut head).ok()?;
            Some(kiekbuddy_core::exif::orientation_from_bytes(&head))
        })
        .unwrap_or(1);
    encode_rgb_final(&upright(small, turn))
}

/// Turn a picture the way the camera was held (EXIF orientation 1-8). The
/// JPEGs made here carry no EXIF, so the window cannot do this itself.
fn upright(rgb: RgbImage, orientation: u8) -> RgbImage {
    match image::metadata::Orientation::from_exif(orientation) {
        None | Some(image::metadata::Orientation::NoTransforms) => rgb,
        Some(turn) => {
            let mut img = DynamicImage::ImageRgb8(rgb);
            img.apply_orientation(turn);
            img.into_rgb8()
        }
    }
}

/// Resize `img` to fit within `max_px` (longest side) and encode as JPEG.
pub fn encode_thumbnail(img: &DynamicImage, max_px: u32) -> CoreResult<Vec<u8>> {
    encode_rgb_final(&resize_to_fit(img, max_px))
}

fn resize_to_fit(img: &DynamicImage, max_px: u32) -> RgbImage {
    let (w, h) = (img.width(), img.height());
    let (tw, th) = fit_dimensions(w, h, max_px);
    if tw == w && th == h {
        img.to_rgb8()
    } else {
        img.resize(tw, th, FilterType::Triangle).to_rgb8()
    }
}

/// A decoded JPEG plus the original (coded) dimensions. Reduced-IDCT output
/// may be slightly smaller than the requested tier; the final resize uses the
/// original dimensions so a 320 px tier is exactly 320 px on the long side.
struct DecodedJpeg {
    image: RgbImage,
    orig_width: u32,
    orig_height: u32,
}

fn encode_rgb_thumbnail(decoded: DecodedJpeg, max_px: u32, orientation: u8) -> CoreResult<Vec<u8>> {
    let (w, h) = decoded.image.dimensions();
    let (tw, th) = fit_dimensions(decoded.orig_width, decoded.orig_height, max_px);
    let resized = if tw == w && th == h {
        decoded.image
    } else {
        image::imageops::resize(&decoded.image, tw, th, FilterType::Triangle)
    };
    encode_rgb_final(&upright(resized, orientation))
}

fn encode_rgb_final(rgb: &RgbImage) -> CoreResult<Vec<u8>> {
    let mut out = Vec::new();
    let mut cursor = Cursor::new(&mut out);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut cursor, 82);
    enc.encode_image(rgb).map_err(|e| {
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
    if let Ok(decoded) = decode_jpeg_scaled(bytes, max_px) {
        let turn = kiekbuddy_core::exif::orientation_from_bytes(bytes);
        return encode_rgb_thumbnail(decoded, max_px, turn);
    }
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

// ---------------------------------------------------------------------------
// Fast JPEG decoding with reduced IDCT (zune-jpeg)
// ---------------------------------------------------------------------------

/// Pick the smallest reduced-IDCT ratio whose decoded long side still covers
/// `max_px`, so the final resize never has to upscale. Returns `None` when the
/// image fits as-is or no reduced ratio covers the target (decode full size).
fn choose_scale(width: u32, height: u32, max_px: u32) -> Option<JpegScale> {
    let long = width.max(height);
    if long <= max_px {
        return None;
    }
    // Order from smallest output to largest (all ratios n/8).
    let scales = [
        JpegScale::Eighth,
        JpegScale::Quarter,
        JpegScale::ThreeEighths,
        JpegScale::Half,
        JpegScale::FiveEighths,
        JpegScale::ThreeQuarters,
        JpegScale::SevenEighths,
    ];
    // Allow the reduced frame to be up to 10 % smaller than the target: the
    // next IDCT step is a big jump (e.g. 1/4 → 1/2) and the visual difference
    // on screen is negligible, while decoding is several times faster.
    let needed = (max_px * 9) / 10;
    for scale in scales {
        let num = scale.numerator() as u32;
        let den = scale.denominator() as u32;
        let scaled_long = (long * num + den - 1) / den;
        if scaled_long >= needed {
            return Some(scale);
        }
    }
    None
}

/// Decode a JPEG to RGB, using reduced-IDCT scaling when the target is much
/// smaller than the original. Falls back to a full decode for images that fit
/// or have unusual geometry.
fn decode_jpeg_scaled(data: &[u8], max_px: u32) -> CoreResult<DecodedJpeg> {
    let mut dec = JpegDecoder::new(ZCursor::new(data));
    dec.decode_headers()
        .map_err(|e| CoreError::Other(format!("jpeg header: {e}")))?;
    let info = dec
        .info()
        .ok_or_else(|| CoreError::Other("jpeg header missing".into()))?;
    let width = info.width as u32;
    let height = info.height as u32;
    if width == 0 || height == 0 {
        return Err(CoreError::Other("jpeg has no dimensions".into()));
    }
    if let Some(scale) = choose_scale(width, height, max_px) {
        let (sw, sh) = dec
            .scaled_dimensions(scale)
            .ok_or_else(|| CoreError::Other("jpeg scaling unsupported".into()))?;
        let len = dec
            .scaled_output_buffer_size(scale)
            .ok_or_else(|| CoreError::Other("jpeg output size overflow".into()))?;
        let mut out = vec![0u8; len];
        dec.decode_scaled_into(scale, &mut out)
            .map_err(|e| CoreError::Other(format!("jpeg decode: {e}")))?;
        let image = RgbImage::from_raw(sw as u32, sh as u32, out)
            .ok_or_else(|| CoreError::Other("jpeg pixel buffer mismatch".into()))?;
        return Ok(DecodedJpeg {
            image,
            orig_width: width,
            orig_height: height,
        });
    }
    let mut full = JpegDecoder::new(ZCursor::new(data));
    let pixels = full
        .decode()
        .map_err(|e| CoreError::Other(format!("jpeg decode: {e}")))?;
    let image = RgbImage::from_raw(width, height, pixels)
        .ok_or_else(|| CoreError::Other("jpeg pixel buffer mismatch".into()))?;
    Ok(DecodedJpeg {
        image,
        orig_width: width,
        orig_height: height,
    })
}

// ---------------------------------------------------------------------------
// Camera RAW: embedded JPEG preview extraction
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct JpegCandidate {
    start: usize,
    end: usize,
    width: u32,
    height: u32,
}

/// Raw files are 25-50 MB, and usually have a preview near the front.
const RAW_HEAD: u64 = 4 * 1024 * 1024;

fn thumbnail_from_raw(src: &Path, max_px: u32) -> CoreResult<Vec<u8>> {
    use std::io::Read;
    let mut file = std::fs::File::open(src)?;
    let mut bytes = Vec::new();
    file.by_ref().take(RAW_HEAD).read_to_end(&mut bytes)?;
    let turn = kiekbuddy_core::exif::orientation_from_bytes(&bytes);
    let big_enough = |c: &JpegCandidate| c.width.max(c.height) >= max_px;
    let mut candidates = find_jpeg_previews(&bytes);
    let mut last_err = None;
    let mut decode = |bytes: &[u8], c: &JpegCandidate| {
        let slice = &bytes[c.start..c.end];
        match decode_jpeg_scaled(slice, max_px) {
            Ok(decoded) => {
                // The preview has its own orientation only when the file has none.
                let turn = if turn == 1 {
                    kiekbuddy_core::exif::orientation_from_bytes(slice)
                } else {
                    turn
                };
                Some(encode_rgb_thumbnail(decoded, max_px, turn))
            }
            Err(e) => {
                last_err = Some(e);
                None
            }
        }
    };
    // The smallest one that is large enough is the quickest to decode.
    candidates.sort_by_key(|c| c.width.saturating_mul(c.height));
    for c in candidates.iter().filter(|c| big_enough(c)) {
        if let Some(done) = decode(&bytes, c) {
            return done;
        }
    }
    // Otherwise look in the whole file and take the largest that works.
    file.read_to_end(&mut bytes)?;
    let mut candidates = find_jpeg_previews(&bytes);
    if candidates.is_empty() {
        return Err(CoreError::Other(format!(
            "no embedded preview in {} file",
            kiekbuddy_core::exif::ext_lower(src).to_ascii_uppercase()
        )));
    }
    candidates.sort_by_key(|c| std::cmp::Reverse(c.width.saturating_mul(c.height)));
    for c in &candidates {
        if let Some(done) = decode(&bytes, c) {
            return done;
        }
    }
    Err(last_err.unwrap_or_else(|| CoreError::Other("no decodable embedded preview".into())))
}

/// Find JPEG preview streams inside a RAW container (TIFF/ISO-BMFF/camera
/// formats all embed one or more baseline/progressive JPEG images). Scans for
/// SOI markers, parses the JPEG header for dimensions, and locates the EOI.
fn find_jpeg_previews(data: &[u8]) -> Vec<JpegCandidate> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 3 < data.len() {
        if data[i] == 0xFF && data[i + 1] == 0xD8 && data[i + 2] == 0xFF {
            if let Some(c) = parse_jpeg_candidate(data, i) {
                out.push(c);
                i = c.end;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn parse_jpeg_candidate(data: &[u8], start: usize) -> Option<JpegCandidate> {
    let mut pos = start + 2;
    let mut width = 0u32;
    let mut height = 0u32;
    while pos + 2 <= data.len() {
        if data[pos] != 0xFF {
            return None;
        }
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        if pos >= data.len() {
            return None;
        }
        let marker = data[pos];
        pos += 1;
        match marker {
            // Standalone markers without a length field.
            0x01 | 0xD0..=0xD7 => continue,
            0xD9 => return None,
            _ => {}
        }
        if pos + 2 > data.len() {
            return None;
        }
        let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if len < 2 || pos.checked_add(len)? > data.len() {
            return None;
        }
        if is_sof_marker(marker) {
            if len < 7 {
                return None;
            }
            height = u16::from_be_bytes([data[pos + 3], data[pos + 4]]) as u32;
            width = u16::from_be_bytes([data[pos + 5], data[pos + 6]]) as u32;
            if width == 0 || height == 0 {
                return None;
            }
        }
        if marker == 0xDA {
            // Start of scan: entropy-coded data follows until the next marker.
            if width == 0 || height == 0 {
                return None;
            }
            let seg_end = pos + len;
            let end = find_jpeg_eoi(data, seg_end)?;
            return Some(JpegCandidate {
                start,
                end,
                width,
                height,
            });
        }
        pos += len;
    }
    None
}

fn is_sof_marker(marker: u8) -> bool {
    matches!(
        marker,
        0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
    )
}

fn find_jpeg_eoi(data: &[u8], mut i: usize) -> Option<usize> {
    while i + 1 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        let next = data[i + 1];
        if next == 0xD9 {
            return Some(i + 2);
        }
        if next == 0x00 {
            // Byte stuffing: 0xFF 0x00 is a literal 0xFF in the entropy stream.
            i += 2;
            continue;
        }
        if next == 0xFF {
            i += 1;
            continue;
        }
        if matches!(next, 0x01 | 0xD0..=0xD8) {
            i += 2;
            continue;
        }
        // Another marker with a length field (e.g. a progressive JPEG's next
        // SOS/DHT segment): skip over the segment.
        if i + 4 <= data.len() {
            let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
            if len >= 2 && i + 2 + len <= data.len() {
                i += 2 + len;
                continue;
            }
        }
        i += 2;
    }
    None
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
    fn picks_smallest_reduced_scale_that_covers_target() {
        // 6000 px long side: for a 320 px thumbnail one eighth (750 px) is
        // enough, while a 1600 px preview needs 3/8 (2250 px).
        assert_eq!(choose_scale(6000, 4000, 320), Some(JpegScale::Eighth));
        assert_eq!(choose_scale(6000, 4000, 1600), Some(JpegScale::Quarter));
        // Already small enough: decode full size (no upscaling).
        assert_eq!(choose_scale(800, 600, 1600), None);
    }

    #[test]
    fn thumbnails_real_images() {
        let bytes = kiekbuddy_core::testutil::solid_jpeg([120, 40, 200], 640, 480);
        let t = thumbnail_from_bytes(&bytes, 320).unwrap();
        let img = image::load_from_memory(&t).unwrap();
        assert_eq!((img.width(), img.height()), (320, 240));

        // Large JPEG uses the fast scaled JPEG path.
        let big = kiekbuddy_core::testutil::solid_jpeg([10, 200, 30], 2600, 2000);
        let t2 = thumbnail_from_bytes(&big, 320).unwrap();
        let img2 = image::load_from_memory(&t2).unwrap();
        assert_eq!((img2.width(), img2.height()), (320, 246));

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

    #[test]
    fn photos_taken_upright_are_shown_upright() {
        // Red sky on the left as the sensor saw it: held upright, it is on top.
        let photo = image::RgbImage::from_fn(1200, 800, |x, _| {
            image::Rgb(if x < 600 {
                [220, 20, 20]
            } else {
                [20, 20, 220]
            })
        });
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("staand.jpg");
        std::fs::write(&p, kiekbuddy_core::testutil::camera_jpeg(&photo, 6)).unwrap();
        let quick = ImageThumbnailer.quick_jpeg(&p).expect("camera thumbnail");
        for (what, bytes) in [
            ("thumb", ImageThumbnailer.thumbnail_jpeg(&p, 320).unwrap()),
            ("quick", quick),
        ] {
            let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
            let (w, h) = img.dimensions();
            assert!(h > w, "{what}: {w}x{h}");
            assert!(
                (w as f32 / h as f32 - 2.0 / 3.0).abs() < 0.03,
                "{what}: no black bars, {w}x{h}"
            );
            for x in [2, w / 2, w - 3] {
                let (top, bottom) = (img.get_pixel(x, h / 5).0, img.get_pixel(x, h * 4 / 5).0);
                assert!(top[0] > 150 && top[2] < 90, "{what}: top {top:?}");
                assert!(
                    bottom[2] > 150 && bottom[0] < 90,
                    "{what}: bottom {bottom:?}"
                );
            }
        }
        let plain = dir.path().join("plain.jpg");
        std::fs::write(
            &plain,
            kiekbuddy_core::testutil::solid_jpeg([1, 2, 3], 64, 48),
        )
        .unwrap();
        assert!(ImageThumbnailer.quick_jpeg(&plain).is_none());
    }

    #[test]
    fn raw_files_use_their_largest_embedded_jpeg_preview() {
        let small = kiekbuddy_core::testutil::solid_jpeg([200, 20, 20], 160, 120);
        let large = kiekbuddy_core::testutil::solid_jpeg([20, 200, 20], 900, 600);
        let mut fake_raw = Vec::new();
        fake_raw.extend_from_slice(b"II*\0pretend-this-is-a-camera-raw-header");
        fake_raw.extend_from_slice(&small);
        fake_raw.extend_from_slice(&[0xAB; 512]);
        fake_raw.extend_from_slice(&large);
        fake_raw.extend_from_slice(&[0xCD; 256]);

        let candidates = find_jpeg_previews(&fake_raw);
        assert_eq!(candidates.len(), 2);
        assert_eq!((candidates[0].width, candidates[0].height), (160, 120));
        assert_eq!((candidates[1].width, candidates[1].height), (900, 600));

        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("IMG_0001.CR2");
        std::fs::write(&p, &fake_raw).unwrap();
        let out = ImageThumbnailer.thumbnail_jpeg(&p, 320).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (320, 213));
        let px = decoded.to_rgb8().get_pixel(160, 106).0;
        // Green preview was picked, not the small red one.
        assert!(px[1] > px[0] && px[1] > px[2], "pixel {px:?}");

        // A RAW file with no embedded JPEG fails calmly.
        let empty = dir.path().join("leeg.nef");
        std::fs::write(&empty, b"not really a raw file").unwrap();
        assert!(ImageThumbnailer.thumbnail_jpeg(&empty, 320).is_err());
    }
}
