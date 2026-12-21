//! Minimal video metadata support: the capture date from MP4/MOV/3GP files
//! (`moov/mvhd` creation time). No external tools or codecs are needed and no
//! file content is decoded. Videos without a readable creation time end up in
//! the "Onbekende datum" bucket — dates are never guessed from file mtimes.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::dates;

/// Seconds between the MP4 epoch (1904-01-01) and the Unix epoch (1970-01-01).
const MP4_EPOCH_OFFSET: i64 = 2_082_844_800;

/// Whether a file extension is handled by this module (ISO base media video).
pub fn is_mp4_family(ext: &str) -> bool {
    matches!(
        ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
        "mp4" | "m4v" | "mov" | "3gp" | "3g2"
    )
}

struct BoxHeader {
    kind: [u8; 4],
    /// Offset of the box payload (after the header).
    payload: u64,
    /// Offset just past the end of the box.
    end: u64,
}

fn read_box<R: Read + Seek>(r: &mut R, pos: u64, limit: u64) -> Option<BoxHeader> {
    if pos + 8 > limit {
        return None;
    }
    r.seek(SeekFrom::Start(pos)).ok()?;
    let mut head = [0u8; 8];
    r.read_exact(&mut head).ok()?;
    let size32 = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
    let kind = [head[4], head[5], head[6], head[7]];
    let (payload, size) = match size32 {
        0 => (pos + 8, limit - pos), // extends to the end of the enclosing box/file
        1 => {
            // 64-bit largesize follows the 8-byte header.
            let mut ext = [0u8; 8];
            r.read_exact(&mut ext).ok()?;
            (pos + 16, u64::from_be_bytes(ext))
        }
        n => (pos + 8, n),
    };
    if size < payload - pos {
        return None;
    }
    let end = pos.saturating_add(size).min(limit);
    Some(BoxHeader { kind, payload, end })
}

/// Read the creation time of the first `mvhd` box inside `moov` (streamed, no
/// payload buffering). Returns Unix seconds.
fn mp4_creation_unix<R: Read + Seek>(r: &mut R, file_len: u64) -> Option<i64> {
    let mut pos = 0u64;
    let mut moov: Option<(u64, u64)> = None;
    while pos + 8 <= file_len {
        let Some(h) = read_box(r, pos, file_len) else {
            break;
        };
        if h.end <= pos {
            break;
        }
        if &h.kind == b"moov" {
            moov = Some((h.payload, h.end));
            break;
        }
        pos = h.end;
    }
    let (mut child_pos, moov_end) = moov?;
    while child_pos + 8 <= moov_end {
        let Some(h) = read_box(r, child_pos, moov_end) else {
            break;
        };
        if h.end <= child_pos {
            break;
        }
        if &h.kind == b"mvhd" {
            r.seek(SeekFrom::Start(h.payload)).ok()?;
            let mut buf = [0u8; 12];
            // version(1) + flags(3) + creation_time(4 or 8) — read 12 bytes to cover both.
            let want = if h.end.saturating_sub(h.payload) >= 12 {
                12
            } else {
                return None;
            };
            let mut read = 0usize;
            while read < want {
                let n = r.read(&mut buf[read..want]).ok()?;
                if n == 0 {
                    return None;
                }
                read += n;
            }
            let version = buf[0];
            let creation: i64 = if version == 1 {
                u64::from_be_bytes([
                    buf[4], buf[5], buf[6], buf[7], buf[8], buf[9], buf[10], buf[11],
                ])
                .min(i64::MAX as u64) as i64
            } else {
                u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]) as i64
            };
            let unix = creation - MP4_EPOCH_OFFSET;
            return Some(unix);
        }
        child_pos = h.end;
    }
    None
}

/// Capture date (`YYYY-MM-DDTHH:MM:SS`, UTC as stored in the container) from an
/// MP4/MOV/3GP file, validated to 1970–2100. Returns `None` for other formats or
/// files without a usable creation time.
pub fn read_taken_date<P: AsRef<Path>>(path: P) -> Option<String> {
    let path = path.as_ref();
    if !is_mp4_family(&crate::exif::ext_lower(path)) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let unix = mp4_creation_unix(&mut file, len)?;
    if unix <= 0 {
        return None;
    }
    let dt = chrono::DateTime::from_timestamp(unix, 0)?.naive_utc();
    use chrono::Datelike;
    if !(dates::MIN_YEAR..=dates::MAX_YEAR).contains(&dt.year()) {
        return None;
    }
    Some(dt.format(dates::ISO_FORMAT).to_string())
}

/// Build a tiny ISO-BMFF file for tests: ftyp + moov(mvhd(creation_unix)).
#[cfg(test)]
pub(crate) fn synthetic_mp4(creation_unix: i64, version: u8) -> Vec<u8> {
    fn boxed(kind: &[u8; 3 + 1], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(8 + payload.len());
        v.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
        v.extend_from_slice(kind);
        v.extend_from_slice(payload);
        v
    }
    let creation = creation_unix + MP4_EPOCH_OFFSET;
    let mut mvhd = vec![0u8; 100];
    if version == 1 {
        mvhd[0] = 1;
        mvhd[4..12].copy_from_slice(&(creation as u64).to_be_bytes());
    } else {
        mvhd[0] = 0;
        mvhd[4..8].copy_from_slice(&(creation as u32).to_be_bytes());
    }
    let moov = boxed(b"moov", &boxed(b"mvhd", &mvhd));
    let ftyp = boxed(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    [ftyp, moov].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_mp4_creation_time_and_rejects_other_stuff() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("VID_0001.MP4");
        // 2026-07-14T10:20:30Z
        let unix = chrono::NaiveDate::from_ymd_opt(2026, 7, 14)
            .unwrap()
            .and_hms_opt(10, 20, 30)
            .unwrap()
            .and_utc()
            .timestamp();
        std::fs::write(&p, synthetic_mp4(unix, 0)).unwrap();
        assert_eq!(read_taken_date(&p).as_deref(), Some("2026-07-14T10:20:30"));

        // 64-bit (version 1) mvhd
        let p2 = dir.path().join("clip.mov");
        std::fs::write(&p2, synthetic_mp4(unix, 1)).unwrap();
        assert_eq!(read_taken_date(&p2).as_deref(), Some("2026-07-14T10:20:30"));

        // No creation time (zero) → None, never guessed.
        let p3 = dir.path().join("leeg.mp4");
        std::fs::write(&p3, synthetic_mp4(0, 0)).unwrap();
        assert_eq!(read_taken_date(&p3), None);

        // Out-of-range creation time → None.
        let p4 = dir.path().join("oud.mp4");
        std::fs::write(&p4, synthetic_mp4(-2_082_844_800 + 100, 0)).unwrap();
        assert_eq!(read_taken_date(&p4), None);

        // Other containers and garbage are not parsed here.
        let p5 = dir.path().join("film.avi");
        std::fs::write(&p5, synthetic_mp4(unix, 0)).unwrap();
        assert_eq!(read_taken_date(&p5), None);
        let p6 = dir.path().join("kapot.mp4");
        std::fs::write(&p6, b"geen video").unwrap();
        assert_eq!(read_taken_date(&p6), None);
    }

    #[test]
    fn mp4_family_detection() {
        assert!(is_mp4_family("MP4"));
        assert!(is_mp4_family("mov"));
        assert!(is_mp4_family("m4v"));
        assert!(is_mp4_family("3gp"));
        assert!(!is_mp4_family("avi"));
        assert!(!is_mp4_family("mkv"));
    }
}
