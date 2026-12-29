//! Platform seams. The shell injects implementations; Linux tests and the
//! browser mock use fakes. Windows implementations live in `kiekbuddy-platform`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::model::Volume;
use crate::CoreResult;

/// A volume as currently mounted/visible on this machine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountedVolume {
    /// Stable id (normalised volume GUID, or a fake key in dev mode).
    pub id: String,
    pub serial: Option<String>,
    pub label: String,
    pub fs: Option<String>,
    pub capacity_bytes: u64,
    pub free_bytes: u64,
    /// Drive letter without colon, e.g. "D" (display only).
    pub letter: Option<String>,
    pub is_removable: bool,
    /// Filesystem root (e.g. `D:\` on Windows, a temp directory in tests).
    pub root: PathBuf,
    /// True when the volume contains a `DCIM` directory (looks like a camera card).
    pub looks_like_card: bool,
    /// Worker-chosen name if the shell already knows it.
    pub worker_name: Option<String>,
}

impl MountedVolume {
    /// Convert to the persistent `Volume` record (connected = true, seen now).
    pub fn to_volume(&self, seen_at: &str) -> Volume {
        Volume {
            id: self.id.clone(),
            serial: self.serial.clone(),
            label: self.label.clone(),
            worker_name: self.worker_name.clone(),
            fs: self.fs.clone(),
            capacity_bytes: self.capacity_bytes,
            free_bytes: self.free_bytes,
            connected: true,
            last_letter: self.letter.clone(),
            last_seen_at: Some(seen_at.to_string()),
            is_removable: self.is_removable,
        }
    }
}

/// Lists mounted volumes (drives + cards).
pub trait VolumeProvider: Send + Sync {
    fn list(&self) -> CoreResult<Vec<MountedVolume>>;
}

/// Safely removes/ejects a volume.
pub trait Ejector: Send + Sync {
    fn eject(&self, volume_id: &str) -> CoreResult<()>;
}

/// The computer's Trash / Recycle Bin.
pub trait Trash: Send + Sync {
    /// Whether files on the drive mounted at `root` can go to a bin.
    fn has_bin(&self, root: &Path) -> bool;
    /// Move a file to the bin. Must never delete it for good instead.
    fn move_to_bin(&self, path: &Path) -> CoreResult<()>;
    /// Put files back where they were; returns the ones that came back.
    fn restore(&self, paths: &[PathBuf]) -> CoreResult<Vec<PathBuf>>;
}

/// Produces a JPEG thumbnail of at most `max_px` on the longest side.
pub trait Thumbnailer: Send + Sync {
    fn thumbnail_jpeg(&self, src: &Path, max_px: u32) -> CoreResult<Vec<u8>>;
    /// A rough, small picture that is available almost at once, if there is one.
    fn quick_jpeg(&self, _src: &Path) -> Option<Vec<u8>> {
        None
    }
}

/// Clock abstraction (slideshow timing, tests).
pub trait Clock: Send + Sync {
    /// Milliseconds since an arbitrary fixed point (monotonic).
    fn now_ms(&self) -> u64;
}

/// Real clock based on `std::time::Instant` relative to creation.
pub struct SystemClock {
    start: std::time::Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        SystemClock {
            start: std::time::Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

/// Shared handles the `AppService` needs from the platform layer.
#[derive(Clone)]
pub struct PlatformHandles {
    pub volumes: Arc<dyn VolumeProvider>,
    pub ejector: Arc<dyn Ejector>,
    pub thumbnails: Arc<dyn Thumbnailer>,
    pub clock: Arc<dyn Clock>,
    pub trash: Arc<dyn Trash>,
}
