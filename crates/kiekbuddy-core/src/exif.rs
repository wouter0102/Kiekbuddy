//! Reading photo metadata: the capture date and GPS coordinates (EXIF).
//!
//! Only two things are extracted — when the photo was taken and where (if the
//! camera stored a GPS fix). Both stay in the local Kiekbuddy database and are
//! never uploaded anywhere. GPS parsing follows the same rules as Immich and
//! ExifTool: degrees/minutes/seconds rationals plus N/S/E/W references,
//! range-validated, and `(0, 0)` ("null island") discarded as invalid.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use crate::dates;

/// Validated GPS coordinates from EXIF.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GpsLocation {
    pub lat: f64,
    pub lon: f64,
}

use serde::{Deserialize, Serialize};

impl GpsLocation {
    /// Validate range and discard `(0, 0)` / non-finite coordinates.
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        if !lat.is_finite() || !lon.is_finite() {
            return None;
        }
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return None;
        }
        if lat == 0.0 && lon == 0.0 {
            return None;
        }
        Some(GpsLocation { lat, lon })
    }

    /// Localized coordinate display: `48,8584° N, 2,2945° O` (Dutch) /
    /// `48.8584° N, 2.2945° E` (English), 4 decimals.
    pub fn format_nl(&self) -> String {
        let ns = if self.lat >= 0.0 { 'N' } else { 'Z' };
        let ew = if self.lon >= 0.0 { 'O' } else { 'W' };
        let lat = format!("{:.4}", self.lat.abs()).replace('.', ",");
        let lon = format!("{:.4}", self.lon.abs()).replace('.', ",");
        format!("{lat}° {ns}, {lon}° {ew}")
    }

    /// OpenStreetMap link (opened externally in the browser / Windows Maps option).
    pub fn osm_url(&self) -> String {
        format!(
            "https://www.openstreetmap.org/?mlat={:.6}&mlon={:.6}#map=15/{:.6}/{:.6}",
            self.lat, self.lon, self.lat, self.lon
        )
    }

    /// Windows Maps URI (opens the built-in Maps app on Windows 10/11).
    pub fn bing_maps_url(&self) -> String {
        format!("bingmaps:?cp={:.6}~{:.6}&lvl=15", self.lat, self.lon)
    }
}

/// Metadata extracted from one photo file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhotoMetadata {
    /// ISO `YYYY-MM-DDTHH:MM:SS` (camera local) or `None`.
    pub taken_local: Option<String>,
    /// GPS fix, if present and valid.
    pub gps: Option<GpsLocation>,
}

/// Photo/video file categories recognised by Kiekbuddy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCategory {
    /// jpg, jpeg, png, tif, tiff, bmp, gif, webp
    Standard,
    /// heic, heif, avif
    Heic,
    /// dng, cr2, cr3, nef, arw, orf, rw2, raf, pef, srw, ...
    Raw,
    /// mp4, mov, ... (videos are not ingested in v1, only counted)
    Video,
    Other,
}

pub const STANDARD_EXTS: &[&str] = &["jpg", "jpeg", "png", "tif", "tiff", "bmp", "gif", "webp"];
pub const HEIC_EXTS: &[&str] = &["heic", "heif", "avif"];
pub const RAW_EXTS: &[&str] = &[
    "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "raf", "pef", "srw", "3fr", "iiq", "x3f",
];
pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "m4v", "avi", "mkv", "wmv", "mts", "m2ts", "3gp",
];

/// Lowercase extension without the dot; empty when there is none.
pub fn ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Classify a photo by its extension.
pub fn category_for_ext(ext: &str) -> MediaCategory {
    let e = ext.trim_start_matches('.').to_ascii_lowercase();
    if STANDARD_EXTS.contains(&e.as_str()) {
        MediaCategory::Standard
    } else if HEIC_EXTS.contains(&e.as_str()) {
        MediaCategory::Heic
    } else if RAW_EXTS.contains(&e.as_str()) {
        MediaCategory::Raw
    } else if VIDEO_EXTS.contains(&e.as_str()) {
        MediaCategory::Video
    } else {
        MediaCategory::Other
    }
}

/// Whether the extension is a photo format Kiekbuddy indexes.
pub fn is_photo_path(path: &Path) -> bool {
    !matches!(
        category_for_ext(&ext_lower(path)),
        MediaCategory::Other | MediaCategory::Video
    )
}

/// Whether the file is a video format Kiekbuddy indexes (shown in the library and
/// played in the viewer; MP4/MOV/3GP dates are read from their metadata).
pub fn is_video_path(path: &Path) -> bool {
    category_for_ext(&ext_lower(path)) == MediaCategory::Video
}

/// Photos and videos: everything that belongs in the library.
pub fn is_media_path(path: &Path) -> bool {
    is_photo_path(path) || is_video_path(path)
}

/// Capture metadata for any library file: EXIF for photos, container metadata
/// (MP4/MOV creation time) for videos. Videos carry no GPS here.
pub fn read_media_metadata<P: AsRef<Path>>(path: P) -> PhotoMetadata {
    let path = path.as_ref();
    if is_video_path(path) {
        return PhotoMetadata {
            taken_local: crate::video::read_taken_date(path),
            gps: None,
        };
    }
    read_metadata(path)
}

/// Raw and TIFF files keep their dates at the front, but the EXIF reader loads
/// them whole (25-50 MB each). Try the front first.
const RAW_HEAD: u64 = 1024 * 1024;

fn read_exif_head(path: &Path) -> Option<exif::Exif> {
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(RAW_HEAD)
        .read_to_end(&mut head)
        .ok()?;
    let found = exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut std::io::Cursor::new(head))
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok()?;
    // `DateTime` alone may be an edit date, so then look at the whole file.
    found
        .get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
        .is_some()
        .then_some(found)
}

fn read_exif(path: &Path) -> Option<exif::Exif> {
    let ext = ext_lower(path);
    if RAW_EXTS.contains(&ext.as_str()) || ext.starts_with("tif") {
        if let Some(found) = read_exif_head(path) {
            return Some(found);
        }
    }
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    exif::Reader::new().read_from_container(&mut reader).ok()
}

fn ascii_ref(exif: &exif::Exif, tag: exif::Tag) -> Option<char> {
    let field = exif.get_field(tag, exif::In::PRIMARY)?;
    let s = match &field.value {
        exif::Value::Ascii(v) => v.first().cloned().unwrap_or_default(),
        _ => return None,
    };
    let text = String::from_utf8_lossy(&s)
        .trim_matches('\0')
        .trim()
        .to_ascii_uppercase();
    text.chars().next()
}

/// Convert a GPS coordinate field (degrees, minutes, seconds rationals — or a
/// plain float) into decimal degrees, without applying the hemisphere sign.
fn gps_coord_degrees(exif: &exif::Exif, tag: exif::Tag) -> Option<f64> {
    let field = exif.get_field(tag, exif::In::PRIMARY)?;
    match &field.value {
        exif::Value::Rational(v) if !v.is_empty() => {
            let d = v.first()?.to_f64();
            let m = v.get(1).map(|r| r.to_f64()).unwrap_or(0.0);
            let s = v.get(2).map(|r| r.to_f64()).unwrap_or(0.0);
            let deg = d + m / 60.0 + s / 3600.0;
            if deg.is_finite() {
                Some(deg)
            } else {
                None
            }
        }
        exif::Value::SRational(v) if !v.is_empty() => {
            let d = v.first()?.to_f64();
            let m = v.get(1).map(|r| r.to_f64()).unwrap_or(0.0);
            let s = v.get(2).map(|r| r.to_f64()).unwrap_or(0.0);
            let deg = d + m / 60.0 + s / 3600.0;
            if deg.is_finite() {
                Some(deg)
            } else {
                None
            }
        }
        exif::Value::Float(v) if !v.is_empty() => Some(v[0] as f64),
        exif::Value::Double(v) if !v.is_empty() => Some(v[0]),
        _ => None,
    }
}

/// GPS fix from an already parsed EXIF block.
fn gps_from_exif(exif: &exif::Exif) -> Option<GpsLocation> {
    let mut lat = gps_coord_degrees(exif, exif::Tag::GPSLatitude)?;
    let mut lon = gps_coord_degrees(exif, exif::Tag::GPSLongitude)?;
    if matches!(ascii_ref(exif, exif::Tag::GPSLatitudeRef), Some('S')) {
        lat = -lat;
    }
    if matches!(ascii_ref(exif, exif::Tag::GPSLongitudeRef), Some('W')) {
        lon = -lon;
    }
    GpsLocation::new(lat, lon)
}

fn metadata_from_exif(exif: &exif::Exif) -> PhotoMetadata {
    let wanted = [
        exif::Tag::DateTimeOriginal,
        exif::Tag::DateTimeDigitized,
        exif::Tag::DateTime,
    ];
    let mut taken_local = None;
    for tag in wanted {
        if let Some(field) = exif.get_field(tag, exif::In::PRIMARY) {
            let raw = field.display_value().with_unit(exif).to_string();
            let cleaned = raw.trim_matches('"').to_string();
            if let Some(iso) = dates::parse_exif_datetime(&cleaned) {
                taken_local = Some(iso);
                break;
            }
        }
    }
    PhotoMetadata {
        taken_local,
        gps: gps_from_exif(exif),
    }
}

/// How the camera was held (EXIF 1-8; 1 = upright).
fn orientation(exif: &exif::Exif) -> u8 {
    exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .filter(|v| (1..=8).contains(v))
        .unwrap_or(1) as u8
}

pub fn orientation_from_bytes(bytes: &[u8]) -> u8 {
    exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut std::io::Cursor::new(bytes))
        .or_else(|e| e.distill_partial_result(|_| {}))
        .map(|e| orientation(&e))
        .unwrap_or(1)
}

/// The small picture (usually 160x120) most cameras store next to the date.
pub struct EmbeddedThumb {
    pub jpeg: Vec<u8>,
    pub orientation: u8,
    /// Size of the photo itself, before turning it upright.
    pub photo_size: Option<(u32, u32)>,
}

/// Only reads the front of the file, so it is many times faster than the photo.
pub fn embedded_thumb(path: &Path) -> Option<EmbeddedThumb> {
    let exif = read_exif(path)?;
    let uint = |tag, ifd| {
        exif.get_field(tag, ifd)
            .and_then(|f| f.value.get_uint(0))
            .filter(|v| *v > 0)
    };
    let at = uint(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL)? as usize;
    let len = uint(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL)? as usize;
    let jpeg = exif.buf().get(at..at.checked_add(len)?)?.to_vec();
    Some(EmbeddedThumb {
        jpeg,
        orientation: orientation(&exif),
        photo_size: uint(exif::Tag::PixelXDimension, exif::In::PRIMARY)
            .zip(uint(exif::Tag::PixelYDimension, exif::In::PRIMARY)),
    })
}

/// Read both capture date and GPS location from a photo in one EXIF pass.
/// Never falls back to filesystem timestamps or guesses.
pub fn read_metadata<P: AsRef<Path>>(path: P) -> PhotoMetadata {
    match read_exif(path.as_ref()) {
        Some(exif) => metadata_from_exif(&exif),
        None => PhotoMetadata::default(),
    }
}

/// Read the capture date from a photo file.
///
/// Tries `DateTimeOriginal`, then `DateTimeDigitized`, then `DateTime`.
/// Returns ISO `YYYY-MM-DDTHH:MM:SS`, or `None` when the file has no readable,
/// valid capture date.
pub fn read_taken_date<P: AsRef<Path>>(path: P) -> Option<String> {
    read_metadata(path).taken_local
}

/// Read GPS coordinates from a photo file (validated, `(0, 0)` discarded).
pub fn read_gps<P: AsRef<Path>>(path: P) -> Option<GpsLocation> {
    read_metadata(path).gps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories() {
        assert!(is_photo_path(Path::new("a.JPG")));
        assert!(is_photo_path(Path::new("a.heic")));
        assert!(is_photo_path(Path::new("a.cr3")));
        assert!(!is_photo_path(Path::new("a.mp4")));
        assert!(!is_photo_path(Path::new("a.txt")));
        assert_eq!(category_for_ext("HEIF"), MediaCategory::Heic);
        assert_eq!(category_for_ext("cr2"), MediaCategory::Raw);
        assert_eq!(category_for_ext("mp4"), MediaCategory::Video);
        assert_eq!(category_for_ext("exe"), MediaCategory::Other);
    }

    #[test]
    fn gps_validation_discards_null_island_and_garbage() {
        assert!(GpsLocation::new(0.0, 0.0).is_none());
        assert!(GpsLocation::new(91.0, 10.0).is_none());
        assert!(GpsLocation::new(10.0, -181.0).is_none());
        assert!(GpsLocation::new(f64::NAN, 10.0).is_none());
        let g = GpsLocation::new(48.8584, 2.2945).unwrap();
        assert_eq!(g.format_nl(), "48,8584° N, 2,2945° O");
        let s = GpsLocation::new(-33.8568, -70.6483).unwrap();
        assert_eq!(s.format_nl(), "33,8568° Z, 70,6483° W");
        assert!(g.osm_url().contains("mlat=48.858400"));
        assert!(g
            .bing_maps_url()
            .starts_with("bingmaps:?cp=48.858400~2.294500"));
    }

    #[test]
    fn reads_exif_fixture_date_and_gps() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("paris.jpg");
        crate::testutil::write_exif_jpeg_full(
            &p,
            Some("2024:07:14 10:22:31"),
            Some((48.8584, 2.2945)),
        );
        let m = read_metadata(&p);
        assert_eq!(m.taken_local.as_deref(), Some("2024-07-14T10:22:31"));
        let g = m.gps.unwrap();
        assert!((g.lat - 48.8584).abs() < 1e-4, "lat {}", g.lat);
        assert!((g.lon - 2.2945).abs() < 1e-4, "lon {}", g.lon);
    }

    #[test]
    fn reads_southern_western_hemisphere() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("santiago.jpg");
        crate::testutil::write_exif_jpeg_full(
            &p,
            Some("2025:01:02 03:04:05"),
            Some((-33.8568, -70.6483)),
        );
        let g = read_gps(&p).unwrap();
        assert!((g.lat + 33.8568).abs() < 1e-4, "lat {}", g.lat);
        assert!((g.lon + 70.6483).abs() < 1e-4, "lon {}", g.lon);
    }

    #[test]
    fn missing_gps_or_invalid_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("plain.jpg");
        crate::testutil::write_exif_jpeg_full(&p, Some("2024:07:14 10:22:31"), None);
        let m = read_metadata(&p);
        assert_eq!(m.taken_local.as_deref(), Some("2024-07-14T10:22:31"));
        assert!(m.gps.is_none());

        let z = dir.path().join("zero.jpg");
        crate::testutil::write_exif_jpeg_full(&z, None, Some((0.0, 0.0)));
        assert!(read_metadata(&z).gps.is_none());
        assert!(read_metadata(&z).taken_local.is_none());

        let none = dir.path().join("garbage.jpg");
        std::fs::write(&none, b"not a jpeg").unwrap();
        assert!(read_gps(&none).is_none());
        assert!(read_taken_date(&none).is_none());
    }

    #[test]
    fn a_raw_date_is_found_without_loading_the_whole_file() {
        let jpeg = crate::testutil::exif_jpeg_bytes(Some("2024:07:14 10:22:31"));
        let at = jpeg.windows(6).position(|w| w == b"Exif\0\0").unwrap() + 6;
        let mut raw = jpeg[at..].to_vec();
        raw.resize(5 * 1024 * 1024, 0);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.nef");
        std::fs::write(&path, raw).unwrap();
        assert!(read_exif_head(&path).is_some());
        assert_eq!(
            read_metadata(&path).taken_local.as_deref(),
            Some("2024-07-14T10:22:31")
        );
    }
}
