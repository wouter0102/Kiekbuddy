//! Small helpers for tests and the browser/dev fixture generator.
//! Not used at runtime on the client's PC.

use std::io::Cursor;
use std::path::Path;

/// Build a minimal JPEG with an EXIF `DateTimeOriginal` (and `DateTime`)
/// segment. Good enough for EXIF readers; not a decodable image.
pub fn exif_jpeg_bytes(date: Option<&str>) -> Vec<u8> {
    exif_jpeg_bytes_full(date, None)
}

/// Minimal JPEG with an EXIF block containing an optional capture date and
/// optional GPS coordinates (decimal degrees, written as DMS rationals).
pub fn exif_jpeg_bytes_full(date: Option<&str>, gps: Option<(f64, f64)>) -> Vec<u8> {
    let mut out: Vec<u8> = vec![0xFF, 0xD8]; // SOI
    if date.is_some() || gps.is_some() {
        out.extend_from_slice(&jpeg_app1_exif(date, gps));
    }
    out.extend_from_slice(&[0xFF, 0xD9]); // EOI
    out
}

fn dms_rationals(value: f64) -> [(u32, u32); 3] {
    let v = value.abs();
    let d = v.trunc() as u32;
    let m_full = (v - d as f64) * 60.0;
    let m = m_full.trunc() as u32;
    let s = ((m_full - m as f64) * 60.0 * 10000.0).round() as u32;
    [(d, 1), (m, 1), (s, 10000)]
}

/// Build the full APP1/EXIF segment.
fn jpeg_app1_exif(date: Option<&str>, gps: Option<(f64, f64)>) -> Vec<u8> {
    // We build the TIFF blob in passes: header, IFDs with offsets computed first.
    // IFD0 entries: ExifIFDPointer (always), GPSInfoIFDPointer (if gps).
    // ExifIFD: DateTimeOriginal + DateTime (if date).
    // GPS IFD: LatRef, Lat, LonRef, Lon.
    let has_gps = gps.is_some();
    let n0: u16 = 1 + if has_gps { 1 } else { 0 };
    let ifd0_off: u32 = 8;
    let ifd0_size = 2 + 12 * n0 as u32 + 4;
    let exif_ifd_off = ifd0_off + ifd0_size;
    let exif_entries: u16 = if date.is_some() { 1 } else { 0 };
    let exif_size = 2 + 12 * exif_entries as u32 + 4;
    let gps_ifd_off = exif_ifd_off + exif_size;
    let gps_size = if has_gps { 2 + 12 * 4 + 4 } else { 0 };
    let mut cursor = gps_ifd_off + gps_size;

    // Strings and rationals after the IFDs.
    let date_bytes: Vec<u8> = match date {
        Some(d) => {
            let dt = d.trim();
            let mut s = format!("{:<19}", &dt[..dt.len().min(19)]).into_bytes();
            s.truncate(19);
            s.push(0);
            s
        }
        None => Vec::new(),
    };
    let date_off = cursor;
    if date.is_some() {
        cursor += date_bytes.len() as u32;
    }
    // Rational blocks (lat 3 rationals, lon 3 rationals).
    let (lat_rats, lon_rats, lat_ref, lon_ref) = match gps {
        Some((lat, lon)) => (
            dms_rationals(lat),
            dms_rationals(lon),
            if lat < 0.0 { *b"S\0\0\0" } else { *b"N\0\0\0" },
            if lon < 0.0 { *b"W\0\0\0" } else { *b"E\0\0\0" },
        ),
        None => ([(0, 1); 3], [(0, 1); 3], *b"N\0\0\0", *b"E\0\0\0"),
    };
    let lat_off = cursor;
    if has_gps {
        cursor += 24;
    }
    let lon_off = cursor;

    let mut t: Vec<u8> = Vec::new();
    // TIFF header (little endian).
    t.extend_from_slice(b"II");
    t.extend_from_slice(&42u16.to_le_bytes());
    t.extend_from_slice(&ifd0_off.to_le_bytes());

    // ---- IFD0 ----
    let mut ifd0_entries: Vec<[u8; 12]> = Vec::new();
    ifd0_entries.push(entry_long(0x8769, exif_ifd_off));
    if has_gps {
        ifd0_entries.push(entry_long(0x8825, gps_ifd_off));
    }
    push_ifd(&mut t, &ifd0_entries);

    // ---- Exif IFD ----
    let mut exif_entries: Vec<[u8; 12]> = Vec::new();
    if date.is_some() {
        exif_entries.push(entry_ascii_offset(0x9003, 20, date_off));
    }
    push_ifd(&mut t, &exif_entries);
    debug_assert_eq!(t.len() as u32, gps_ifd_off);

    // ---- GPS IFD ----
    if has_gps {
        let entries = vec![
            entry_ascii_inline(0x0001, lat_ref),       // GPSLatitudeRef
            entry_rational_offset(0x0002, 3, lat_off), // GPSLatitude
            entry_ascii_inline(0x0003, lon_ref),       // GPSLongitudeRef
            entry_rational_offset(0x0004, 3, lon_off), // GPSLongitude
        ];
        push_ifd(&mut t, &entries);
    }
    debug_assert_eq!(t.len() as u32, date_off);
    if date.is_some() {
        t.extend_from_slice(&date_bytes);
    }
    debug_assert_eq!(t.len() as u32, lat_off);
    if has_gps {
        for (n, d) in lat_rats {
            t.extend_from_slice(&n.to_le_bytes());
            t.extend_from_slice(&d.to_le_bytes());
        }
    }
    debug_assert_eq!(t.len() as u32, lon_off);
    if has_gps {
        for (n, d) in lon_rats {
            t.extend_from_slice(&n.to_le_bytes());
            t.extend_from_slice(&d.to_le_bytes());
        }
    }

    let mut app1: Vec<u8> = Vec::new();
    app1.extend_from_slice(b"Exif\0\0");
    app1.extend_from_slice(&t);
    let len = (app1.len() + 2) as u16;
    let mut seg = Vec::new();
    seg.extend_from_slice(&[0xFF, 0xE1]);
    seg.extend_from_slice(&len.to_be_bytes());
    seg.extend_from_slice(&app1);
    seg
}

fn push_ifd(out: &mut Vec<u8>, entries: &[[u8; 12]]) {
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for e in entries {
        out.extend_from_slice(e);
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // next IFD
}

fn entry_long(tag: u16, value: u32) -> [u8; 12] {
    let mut e = [0u8; 12];
    e[0..2].copy_from_slice(&tag.to_le_bytes());
    e[2..4].copy_from_slice(&4u16.to_le_bytes()); // LONG
    e[4..8].copy_from_slice(&1u32.to_le_bytes()); // count
    e[8..12].copy_from_slice(&value.to_le_bytes());
    e
}

fn entry_ascii_offset(tag: u16, count: u32, offset: u32) -> [u8; 12] {
    let mut e = [0u8; 12];
    e[0..2].copy_from_slice(&tag.to_le_bytes());
    e[2..4].copy_from_slice(&2u16.to_le_bytes()); // ASCII
    e[4..8].copy_from_slice(&count.to_le_bytes());
    e[8..12].copy_from_slice(&offset.to_le_bytes());
    e
}

fn entry_ascii_inline(tag: u16, value: [u8; 4]) -> [u8; 12] {
    let mut e = [0u8; 12];
    e[0..2].copy_from_slice(&tag.to_le_bytes());
    e[2..4].copy_from_slice(&2u16.to_le_bytes()); // ASCII
    e[4..8].copy_from_slice(&4u32.to_le_bytes()); // count incl. NUL padding
    e[8..12].copy_from_slice(&value);
    e
}

fn entry_rational_offset(tag: u16, count: u32, offset: u32) -> [u8; 12] {
    let mut e = [0u8; 12];
    e[0..2].copy_from_slice(&tag.to_le_bytes());
    e[2..4].copy_from_slice(&5u16.to_le_bytes()); // RATIONAL
    e[4..8].copy_from_slice(&count.to_le_bytes());
    e[8..12].copy_from_slice(&offset.to_le_bytes());
    e
}

/// A real, decodable JPEG of a solid colour (no EXIF), 32x32.
pub fn solid_jpeg(rgb: [u8; 3], w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let mut cur = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut cur, image::ImageFormat::Jpeg)
        .expect("encode jpeg");
    cur.into_inner()
}

/// A real, decodable PNG of a solid colour.
pub fn solid_png(rgb: [u8; 3], w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let mut cur = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut cur, image::ImageFormat::Png)
        .expect("encode png");
    cur.into_inner()
}

/// Write an EXIF-dated JPEG fixture to disk.
pub fn write_exif_jpeg(path: &Path, date: Option<&str>) {
    write_exif_jpeg_full(path, date, None);
}

/// Write an EXIF JPEG fixture with date and optional GPS to disk.
pub fn write_exif_jpeg_full(path: &Path, date: Option<&str>, gps: Option<(f64, f64)>) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, exif_jpeg_bytes_full(date, gps)).unwrap();
}

/// Write a real JPEG (no EXIF) to disk.
pub fn write_jpeg(path: &Path, rgb: [u8; 3]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, solid_jpeg(rgb, 32, 32)).unwrap();
}

/// Write a real PNG to disk.
pub fn write_png(path: &Path, rgb: [u8; 3]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, solid_png(rgb, 32, 32)).unwrap();
}

/// A real, decodable JPEG with an EXIF block (date and/or GPS) injected right
/// after the SOI marker. Works with both EXIF readers and image decoders.
pub fn real_exif_jpeg_bytes(
    rgb: [u8; 3],
    w: u32,
    h: u32,
    date: Option<&str>,
    gps: Option<(f64, f64)>,
) -> Vec<u8> {
    let plain = solid_jpeg(rgb, w, h);
    if date.is_none() && gps.is_none() {
        return plain;
    }
    let seg = jpeg_app1_exif(date, gps);
    let mut out = Vec::with_capacity(plain.len() + seg.len());
    out.extend_from_slice(&plain[..2]); // SOI
    out.extend_from_slice(&seg);
    out.extend_from_slice(&plain[2..]);
    out
}

/// Write a real decodable JPEG with EXIF date/GPS to disk.
pub fn write_real_exif_jpeg(
    path: &Path,
    rgb: [u8; 3],
    w: u32,
    h: u32,
    date: Option<&str>,
    gps: Option<(f64, f64)>,
) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, real_exif_jpeg_bytes(rgb, w, h, date, gps)).unwrap();
}

/// What a camera held sideways writes: the picture as the sensor saw it, an
/// EXIF orientation, and a 4:3 thumbnail with black bars above and below.
pub fn camera_jpeg(photo: &image::RgbImage, orientation: u16) -> Vec<u8> {
    let encode = |img: &image::RgbImage| {
        let mut cur = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img.clone())
            .write_to(&mut cur, image::ImageFormat::Jpeg)
            .expect("encode jpeg");
        cur.into_inner()
    };
    let (w, h) = photo.dimensions();
    let inner = 160 * h / w;
    let mut small = image::RgbImage::new(160, 120);
    let fitted = image::imageops::thumbnail(photo, 160, inner);
    image::imageops::replace(&mut small, &fitted, 0, ((120 - inner) / 2) as i64);
    let small = encode(&small);

    let mut t: Vec<u8> = b"II*\0\x08\0\0\0".to_vec();
    let main = [
        entry_long(0x0112, orientation as u32),
        entry_long(0x8769, 8 + 2 + 24 + 4),
    ];
    push_ifd(&mut t, &main);
    let exif_end = t.len() as u32 + 2 + 24 + 4;
    let next = t.len() - 4;
    t[next..].copy_from_slice(&exif_end.to_le_bytes());
    push_ifd(&mut t, &[entry_long(0xA002, w), entry_long(0xA003, h)]);
    let thumb_at = exif_end + 2 + 24 + 4;
    push_ifd(
        &mut t,
        &[
            entry_long(0x0201, thumb_at),
            entry_long(0x0202, small.len() as u32),
        ],
    );
    t.extend_from_slice(&small);

    let plain = encode(photo);
    let mut out = plain[..2].to_vec();
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((t.len() + 8) as u16).to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&t);
    out.extend_from_slice(&plain[2..]);
    out
}
