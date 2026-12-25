//! Content hashing for duplicate detection and copy verification.
//!
//! Two levels:
//! - **Partial (quick) hash**: BLAKE3 over the first 64 KiB, the last 64 KiB and
//!   the file size (little-endian). Cheap and good enough to find candidates.
//! - **Full hash**: BLAKE3 over the whole file. Only computed for candidates
//!   (same size + same partial hash) and for verifying copies.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::CoreResult;

/// Number of bytes hashed at the head and tail of a file for the quick hash.
pub const QUICK_CHUNK: u64 = 64 * 1024;
const READ_BUF: usize = 1024 * 1024;

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// BLAKE3 of a byte slice, lower-case hex.
pub fn full_hash_bytes(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

/// BLAKE3 over the whole file, lower-case hex.
pub fn full_hash_file<P: AsRef<Path>>(path: P) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; READ_BUF];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Hash a freshly written and synced file as it is stored on the drive, not as
/// it still sits in the operating system's memory cache. Falls back to a normal
/// read where the drive or system does not support that.
pub fn full_hash_from_disk(path: &Path) -> io::Result<String> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let f = File::open(path)?;
        // SAFETY: a plain advisory call on a file descriptor we own.
        unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    }
    #[cfg(windows)]
    {
        if let Ok(hash) = full_hash_unbuffered(path) {
            return Ok(hash);
        }
    }
    full_hash_file(path)
}

#[cfg(windows)]
fn full_hash_unbuffered(path: &Path) -> io::Result<String> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
    // Unbuffered reads need a sector-aligned buffer and length.
    const ALIGN: usize = 4096;
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING)
        .open(path)?;
    let size = f.metadata()?.len();
    let mut raw = vec![0u8; READ_BUF + ALIGN];
    let start = raw.as_ptr().align_offset(ALIGN);
    let buf = &mut raw[start..start + READ_BUF];
    let mut hasher = blake3::Hasher::new();
    let mut done = 0u64;
    while done < size {
        let n = f.read(buf)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        hasher.update(&buf[..n]);
        done += n as u64;
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Streaming hasher helper used by the copy engine while writing a file.
pub struct StreamingHasher {
    hasher: blake3::Hasher,
}

impl StreamingHasher {
    pub fn new() -> Self {
        StreamingHasher {
            hasher: blake3::Hasher::new(),
        }
    }
    pub fn update(&mut self, data: &[u8]) {
        self.hasher.update(data);
    }
    pub fn finalize_hex(&self) -> String {
        self.hasher.finalize().to_hex().to_string()
    }
}

impl Default for StreamingHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// Quick hash of a file: BLAKE3 over first 64 KiB + last 64 KiB (when the file
/// is larger than 64 KiB) + the size as 8 little-endian bytes.
pub fn partial_hash_file<P: AsRef<Path>>(path: P) -> io::Result<String> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    partial_hash_reader(&mut f, size)
}

/// Quick hash over an open reader positioned at the start.
pub fn partial_hash_reader<R: Read + Seek>(r: &mut R, size: u64) -> io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    let head_len = size.min(QUICK_CHUNK) as usize;
    let mut buf = vec![0u8; head_len.max(1)];
    if head_len > 0 {
        r.seek(SeekFrom::Start(0))?;
        r.read_exact(&mut buf[..head_len])?;
        hasher.update(&buf[..head_len]);
    }
    if size > QUICK_CHUNK {
        let tail = size - QUICK_CHUNK;
        let tail_len = tail.min(QUICK_CHUNK) as usize;
        r.seek(SeekFrom::Start(size - tail_len as u64))?;
        let mut tbuf = vec![0u8; tail_len];
        r.read_exact(&mut tbuf)?;
        hasher.update(&tbuf);
    }
    hasher.update(&size.to_le_bytes());
    Ok(hasher.finalize().to_hex().to_string())
}

/// Quick hash of an in-memory buffer (for tests and small fixtures).
pub fn partial_hash_bytes(data: &[u8]) -> String {
    let mut cur = io::Cursor::new(data);
    partial_hash_reader(&mut cur, data.len() as u64).expect("cursor io is infallible")
}

/// Convert arbitrary bytes to a hex string (exposed for tests).
pub fn to_hex(bytes: &[u8]) -> String {
    hex(bytes)
}

/// Convenience wrapper returning a core error.
pub fn partial_hash_file_checked<P: AsRef<Path>>(path: P) -> CoreResult<String> {
    Ok(partial_hash_file(path)?)
}

/// Convenience wrapper returning a core error.
pub fn full_hash_file_checked<P: AsRef<Path>>(path: P) -> CoreResult<String> {
    Ok(full_hash_file(path)?)
}
