//! `AppService`: the single facade the desktop shell (Tauri commands) and dev
//! fixtures talk to. It owns the database, the set of connected volume roots
//! and orchestrates the indexer, planner, duplicate detector, copy engine and
//! thumbnail cache.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::auth;
use crate::copy::{self, RunOutcome, UndoReport};
use crate::dates::{now_utc_iso, year_month_parts};
use crate::db::Store;
use crate::duplicates::{self, BatchFile};
use crate::exif;
use crate::hashing;
use crate::indexer::{self, ScanStats};
use crate::inventory::{self, InventoryReport};
use crate::model::*;
use crate::pathing;
use crate::planner::{self, DriveCapacity, PlanProposal, YearSize};
use crate::platform::{MountedVolume, PlatformHandles, Thumbnailer, VolumeProvider};
use crate::{CoreError, CoreResult};

pub const THUMB_SIZE: u32 = 320;
pub const PREVIEW_SIZE: u32 = 1600;
/// A bigger drive with a `DCIM` folder is a drive with a copy of a card on it.
const CARD_MAX_BYTES: u64 = 1_100_000_000_000;
const MAX_PIN_FAILURES: u32 = 5;
const PIN_LOCK_MS: u64 = 60_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardScan {
    pub volume_id: String,
    pub volume_name: String,
    pub photos: Vec<CardPhoto>,
    pub videos_skipped: usize,
    /// Files or folders that could not be read, so they are not in `photos`.
    pub unreadable: Vec<String>,
    pub first_year: Option<i32>,
    pub last_year: Option<i32>,
    pub total_bytes: u64,
}

/// What is on a card at first sight, before the dates are read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardCount {
    pub photos: usize,
    pub total_bytes: u64,
    /// A few files to show as pictures.
    pub samples: Vec<String>,
}

struct MediaFile {
    path: PathBuf,
    rel: String,
    size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanIssue {
    pub rel_path: String,
    pub filename: String,
    /// `year_not_in_plan`, `drive_missing`, `no_plan`, `drive_full`, `invalid_year`.
    pub code: String,
    /// English fallback message (clients localize from `code` + `detail`).
    pub message: String,
    /// Extra value the message refers to: a drive name or a year.
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestPlan {
    pub volume_id: String,
    pub album: Option<Album>,
    pub selected_count: usize,
    /// Short summary of where the photos will land, e.g. "Drive A · Photo HDD 1".
    pub target_summary: String,
    /// Duplicates already in the library (one plain question per conflict).
    pub conflicts: Vec<ConflictItem>,
    /// Identical files within the selected batch (skipped automatically).
    pub batch_duplicates: Vec<String>,
    /// Items that cannot be placed (drive missing, year outside plan, ...).
    pub issues: Vec<PlanIssue>,
    /// The folders the new photos go into, exactly as they will be made.
    pub folders: Vec<PlanFolder>,
    pub can_start: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanFolder {
    /// Relative to the drive, `/` separated.
    pub path: String,
    pub photos: usize,
    /// Already on the drive; otherwise it will be made.
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedItem {
    pub rel_path: String,
    pub dest_volume_id: String,
    pub dest_rel_path: String,
}

/// A top-level folder on a drive that contains photos (legacy folder chips).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderInfo {
    pub rel_path: String,
    pub photo_count: u64,
}

/// A drive with indexed photos, shown at the top of the library folder browser.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderDrive {
    pub volume_id: String,
    pub name: String,
    pub photo_count: i64,
    pub online: bool,
}

/// One subfolder in the library folder browser (counts include subfolders).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryFolder {
    pub name: String,
    /// `/`-separated path relative to the drive root.
    pub rel_path: String,
    /// Indexed photos in this folder and all its subfolders.
    pub photo_count: i64,
    pub has_children: bool,
}

/// One level of the library folder browser for a drive (built from the index,
/// so it also works while a drive is offline).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderListing {
    pub volume_id: String,
    /// Current folder path (`""` = drive root).
    pub rel_path: String,
    /// Parent folder path; `None` at the drive root.
    pub parent: Option<String>,
    /// Immediate subfolders that contain indexed photos.
    pub folders: Vec<LibraryFolder>,
    /// Photos stored directly in this folder (not in subfolders).
    pub direct_photo_count: i64,
    /// All indexed photos under this folder, including subfolders.
    pub total_photo_count: i64,
}

/// One subfolder in the folder browser used by Locations (file-browser style).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderNode {
    pub name: String,
    /// `/`-separated path relative to the volume root.
    pub rel_path: String,
    pub has_children: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobView {
    pub job: Job,
    pub items: Vec<JobItem>,
    pub album_name: Option<String>,
    pub source_volume_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryOverview {
    pub total_photos: i64,
    pub album_count: usize,
    pub volumes: Vec<ConnectedVolume>,
    pub active_plan: Option<ActivePlan>,
    pub drives: Vec<Drive>,
    pub years: Vec<(i32, i64)>,
    /// `(year, month, count)` for months that contain photos (date picker).
    pub months: Vec<(i32, u32, i64)>,
    /// `(year, month, day, count)` for the day picker.
    pub days: Vec<(i32, u32, u32, i64)>,
    pub unknown_date_count: i64,
    /// Questions from users that the administrator has not handled yet.
    pub open_questions: i64,
}

fn kept_both_key(volume_id: &str, hash: &str) -> String {
    format!("kept_both:{volume_id}:{hash}")
}

fn unreadable_name(root: &Path, path: Option<&Path>) -> String {
    path.map(|p| {
        p.strip_prefix(root)
            .unwrap_or(p)
            .to_string_lossy()
            .to_string()
    })
    .unwrap_or_default()
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct UnfinishedJob {
    pub job: Job,
    pub copied: usize,
    pub left: usize,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeleteOverview {
    /// Deleted files can go to the computer's Trash / Recycle Bin.
    pub has_bin: bool,
    /// Files that also exist on another connected drive.
    pub saved: Vec<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DeleteReport {
    pub removed: Vec<String>,
    /// Files that are still there, with the reason.
    pub kept: Vec<CleanupCheck>,
}

/// A photo on a card/drive shown in the Free up space flow.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CleanupPhoto {
    #[serde(default)]
    pub photo_id: Option<i64>,
    pub rel_path: String,
    pub filename: String,
    #[serde(default)]
    pub taken_local: Option<String>,
    pub size_bytes: u64,
    pub ext: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CleanupCheck {
    pub rel_path: String,
    pub filename: String,
    pub ok: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CleanupReport {
    pub removed: Vec<String>,
    pub kept: Vec<CleanupCheck>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DuplicateCopy {
    pub rel_path: String,
    pub filename: String,
    #[serde(default)]
    pub taken_local: Option<String>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DuplicateGroup {
    pub hash: String,
    pub copies: Vec<DuplicateCopy>,
}

/// Counts for lightweight ingest progress polling.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JobProgress {
    pub total: usize,
    pub done: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// The last card search. `generation` rises whenever files change, so a search
/// that was still running then is not remembered.
#[derive(Default)]
struct CardScanSlot {
    generation: u64,
    last: Option<(String, std::time::Instant, CardScan)>,
}
type CardScanCache = std::sync::Arc<std::sync::Mutex<CardScanSlot>>;

pub struct AppService {
    pub store: Store,
    pub platform: PlatformHandles,
    /// Connected volume roots by stable volume id.
    pub roots: HashMap<String, PathBuf>,
    /// Volumes that currently look like a camera card (DCIM present).
    pub card_like: HashSet<String>,
    pub cache_dir: PathBuf,
    pin_failures: u32,
    pin_locked_until_ms: Option<u64>,
    /// Short-lived cache of the last card scan so plan/confirm/start do not
    /// re-read a card with hundreds of photos every time.
    card_scan_cache: CardScanCache,
    /// Cache accounting so the LRU prune only runs when the cap is exceeded.
    cache_bytes: std::sync::Arc<std::sync::atomic::AtomicU64>,
    cache_bytes_known: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cache_pruning: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Progress of the running check, shared with the workers.
    pub task: std::sync::Arc<crate::task::TaskProgress>,
    /// Counts ejected drives, see [`AppService::volume_lister`].
    ejects: u64,
    /// Last volume summary written to the log (polling is quiet when unchanged).
    last_volume_summary: Option<String>,
}

/// A cached image that must be generated from its original. Resolved under the
/// service lock, then decoded/encoded without it.
#[derive(Clone)]
pub struct ImageGeneration {
    /// Library photo id (for `thumb_state` bookkeeping), or `None` for card photos.
    pub photo_id: Option<i64>,
    pub src: PathBuf,
    pub target: PathBuf,
    pub size: u32,
    /// Cached lower/higher tier that can be used when generation fails.
    pub fallback: Option<PathBuf>,
    pub thumbnails: Arc<dyn Thumbnailer>,
}

impl std::fmt::Debug for ImageGeneration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageGeneration")
            .field("photo_id", &self.photo_id)
            .field("src", &self.src)
            .field("target", &self.target)
            .field("size", &self.size)
            .field("fallback", &self.fallback)
            .finish()
    }
}

/// Result of planning how to serve an image request.
#[derive(Debug, Clone)]
pub enum ImagePlan {
    /// Read the file as-is (cache hit or the full original).
    Read { path: PathBuf, mime: &'static str },
    /// Generate a cached JPEG from the original.
    Generate(ImageGeneration),
}

/// Thumbnails made since photos are turned upright. The older ones (`thumbs`)
/// may lie on their side; they are only used while their drive is away.
const THUMBS: &str = "upright";
const OLD_THUMBS: &str = "thumbs";

fn cached_image(cache_dir: &Path, kind: &str, key: &str, size: u32) -> PathBuf {
    cache_dir
        .join(kind)
        .join(&key[..2])
        .join(format!("{key}_{size}.jpg"))
}

/// All it takes to serve an image once its row has been looked up. Slow drives
/// are only touched after the service lock has been released.
pub struct ImageSource {
    photo: Option<Photo>,
    root: PathBuf,
    online: bool,
    rel_path: String,
    volume_id: String,
    cache_dir: PathBuf,
    thumbnails: Arc<dyn Thumbnailer>,
}

/// A first picture for a tile, before the real thumbnail is ready.
#[derive(Debug, Clone)]
pub struct QuickThumb {
    pub jpeg: Vec<u8>,
    /// This already is the real thumbnail.
    pub ready: bool,
}

fn temp_sibling(target: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = target
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(format!(".{}.{n}.part", std::process::id()));
    target.with_file_name(name)
}

/// Write a generated image into the cache atomically. A unique temp name
/// keeps concurrent requests for the same photo from clobbering each other.
fn write_cache_file(target: &Path, bytes: &[u8]) -> CoreResult<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = temp_sibling(target);
    if let Err(e) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Run an image generation task outside the service lock: decode + resize +
/// encode + cache write. On failure the fallback cache file is used when
/// present. Returns `(result, new thumb_state, cache_bytes_written)`.
pub fn run_image_generation(gen: &ImageGeneration) -> (CoreResult<Vec<u8>>, &'static str, u64) {
    match gen.thumbnails.thumbnail_jpeg(&gen.src, gen.size) {
        Ok(bytes) => {
            let wrote = match write_cache_file(&gen.target, &bytes) {
                Ok(()) => bytes.len() as u64,
                Err(e) => {
                    crate::logging::warn(format!(
                        "could not write image cache {}: {e}",
                        gen.target.display()
                    ));
                    0
                }
            };
            (Ok(bytes), "ready", wrote)
        }
        Err(e) => {
            if let Some(fb) = gen.fallback.as_ref().filter(|p| p.is_file()) {
                match fs::read(fb) {
                    Ok(bytes) => (Ok(bytes), "failed", 0),
                    Err(_) => (Err(e), "failed", 0),
                }
            } else {
                (Err(e), "failed", 0)
            }
        }
    }
}

impl ImageSource {
    /// Videos are handed to the window in one piece; above this it can crash.
    const MAX_INLINE_VIDEO: u64 = 200 * 1024 * 1024;

    fn original_mime(ext: &str) -> &'static str {
        match ext {
            "png" => "image/png",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "tif" | "tiff" => "image/tiff",
            "heic" | "heif" => "image/heic",
            "avif" => "image/avif",
            "mp4" | "m4v" => "video/mp4",
            "mov" => "video/quicktime",
            "webm" => "video/webm",
            "avi" => "video/x-msvideo",
            "mkv" => "video/x-matroska",
            "wmv" => "video/x-ms-wmv",
            "mts" | "m2ts" => "video/mp2t",
            "3gp" | "3g2" => "video/3gpp",
            "mpg" | "mpeg" => "video/mpeg",
            "flv" => "video/x-flv",
            _ => "image/jpeg",
        }
    }

    fn key(&self, photo: &Photo) -> String {
        AppService::thumb_key(
            &photo.volume_id,
            &photo.rel_path,
            photo.size_bytes,
            photo.mtime_ns,
        )
    }

    /// A photo at a given tier (`thumb`, `preview` or `original`). The
    /// decoding is left to [`run_image_generation`].
    pub fn plan(&self, tier: &str) -> CoreResult<ImagePlan> {
        let Some(photo) = &self.photo else {
            return self.plan_card(THUMB_SIZE);
        };
        let jpeg = |path: PathBuf| ImagePlan::Read {
            path,
            mime: "image/jpeg",
        };
        let missing = || CoreError::DriveMissing(self.volume_id.clone());
        let original = || {
            self.online
                .then(|| pathing::join_rel(&self.root, &self.rel_path))
                .filter(|p| p.is_file())
        };
        if tier == "original" {
            let path = original().ok_or_else(missing)?;
            if exif::is_video_path(&path)
                && fs::metadata(&path).is_ok_and(|m| m.len() > Self::MAX_INLINE_VIDEO)
            {
                return Err(CoreError::InvalidInput("video too large".to_string()));
            }
            return Ok(ImagePlan::Read {
                path,
                mime: Self::original_mime(&photo.ext),
            });
        }
        let key = self.key(photo);
        let (size, other) = if tier == "preview" {
            (PREVIEW_SIZE, THUMB_SIZE)
        } else {
            (THUMB_SIZE, PREVIEW_SIZE)
        };
        let target = cached_image(&self.cache_dir, THUMBS, &key, size);
        if target.is_file() {
            return Ok(jpeg(target));
        }
        let fallback = Some(cached_image(&self.cache_dir, THUMBS, &key, other));
        let fallback = fallback.filter(|p| p.is_file());
        let Some(src) = original() else {
            // The drive is away: show what we have.
            return fallback
                .or_else(|| {
                    [size, other]
                        .map(|s| cached_image(&self.cache_dir, OLD_THUMBS, &key, s))
                        .into_iter()
                        .find(|p| p.is_file())
                })
                .map(jpeg)
                .ok_or_else(missing);
        };
        Ok(ImagePlan::Generate(ImageGeneration {
            photo_id: Some(photo.id),
            src,
            target,
            size,
            fallback,
            thumbnails: self.thumbnails.clone(),
        }))
    }

    /// A photo on a card, at `size` pixels.
    fn plan_card(&self, size: u32) -> CoreResult<ImagePlan> {
        let rel = &self.rel_path;
        let abs = pathing::safe_join_rel(&self.root, rel)
            .filter(|p| exif::is_media_path(p) && !exif::is_video_path(p))
            .ok_or_else(|| CoreError::InvalidInput("invalid path on the card".to_string()))?;
        let meta = fs::metadata(&abs)?;
        if !meta.is_file() {
            return Err(CoreError::NotFound(format!("card file {rel}")));
        }
        let size = size.clamp(32, 1600);
        let key = AppService::thumb_key(&self.volume_id, rel, meta.len(), indexer::mtime_ns(&meta));
        let target = cached_image(&self.cache_dir, "card_upright", &key, size);
        if target.is_file() {
            return Ok(ImagePlan::Read {
                path: target,
                mime: "image/jpeg",
            });
        }
        Ok(ImagePlan::Generate(ImageGeneration {
            photo_id: None,
            src: abs,
            target,
            size,
            fallback: None,
            thumbnails: self.thumbnails.clone(),
        }))
    }

    /// The real thumbnail when it is there, else the small picture the camera
    /// put in the file. `None` when only the real one will do.
    pub fn quick(&self) -> CoreResult<Option<QuickThumb>> {
        Ok(match self.plan("thumb")? {
            ImagePlan::Read { path, .. } => Some(QuickThumb {
                jpeg: fs::read(path)?,
                ready: true,
            }),
            ImagePlan::Generate(gen) => self
                .thumbnails
                .quick_jpeg(&gen.src)
                .map(|jpeg| QuickThumb { jpeg, ready: false }),
        })
    }
}

impl AppService {
    pub fn new(store: Store, platform: PlatformHandles, cache_dir: PathBuf) -> Self {
        AppService {
            store,
            platform,
            roots: HashMap::new(),
            card_like: HashSet::new(),
            cache_dir,
            pin_failures: 0,
            pin_locked_until_ms: None,
            card_scan_cache: CardScanCache::default(),
            cache_bytes: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            cache_bytes_known: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            cache_pruning: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            task: Default::default(),
            ejects: 0,
            last_volume_summary: None,
        }
    }

    /// A second service with its own database connection, for work that reads
    /// or changes many files. It runs without holding this one, so browsing and
    /// drive polling carry on meanwhile.
    pub fn worker(&self, store: Store) -> AppService {
        let mut worker = AppService::new(store, self.platform.clone(), self.cache_dir.clone());
        worker.roots = self.roots.clone();
        worker.task = self.task.clone();
        worker.card_like = self.card_like.clone();
        worker.card_scan_cache = self.card_scan_cache.clone();
        worker.cache_bytes = self.cache_bytes.clone();
        worker.cache_bytes_known = self.cache_bytes_known.clone();
        worker.cache_pruning = self.cache_pruning.clone();
        worker
    }

    /// Where `folder` is on the connected drives: volume and relative path.
    pub fn locate_folder(&self, folder: &Path) -> Option<(String, String)> {
        if !folder.is_dir() {
            return None;
        }
        let (id, root) = self
            .roots
            .iter()
            .filter(|(_, root)| folder.starts_with(root))
            .max_by_key(|(_, root)| root.components().count())?;
        let rel = pathing::normalize_rel(&folder.strip_prefix(root).ok()?.to_string_lossy());
        (!rel.is_empty()).then(|| (id.clone(), rel))
    }

    /// Thumbnail/preview cache cap (3 GB): disposable and rebuildable.
    const CACHE_CAP_BYTES: u64 = 3 * 1024 * 1024 * 1024;

    fn cache_size_on_disk(cache_dir: &Path) -> u64 {
        let mut total: u64 = 0;
        for sub in ["thumbs", "card_thumbs"] {
            let dir = cache_dir.join(sub);
            let Ok(walk) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in walk.flatten() {
                let Ok(inner) = std::fs::read_dir(entry.path()) else {
                    continue;
                };
                for f in inner.flatten() {
                    if let Ok(meta) = f.metadata() {
                        if meta.is_file() {
                            total += meta.len();
                        }
                    }
                }
            }
        }
        total
    }

    /// Update the in-memory cache size and, only when the 3 GB cap is actually
    /// exceeded, evict least-recently-used files on a background thread (never
    /// under the service lock and never walking the cache on every write).
    fn note_cache_write(&self, bytes: u64) {
        use std::sync::atomic::Ordering;
        if bytes == 0 {
            return;
        }
        if !self.cache_bytes_known.swap(true, Ordering::AcqRel) {
            // Seed once from what is already on disk.
            let existing = Self::cache_size_on_disk(&self.cache_dir);
            self.cache_bytes.store(existing, Ordering::Release);
        }
        let total = self.cache_bytes.fetch_add(bytes, Ordering::Relaxed) + bytes;
        if total > Self::CACHE_CAP_BYTES && !self.cache_pruning.swap(true, Ordering::AcqRel) {
            let dir = self.cache_dir.clone();
            let bytes_arc = self.cache_bytes.clone();
            let flag = self.cache_pruning.clone();
            std::thread::spawn(move || Self::prune_cache_dir(&dir, &bytes_arc, &flag));
        }
    }

    /// Evict cached images until the total is back to ~85 % of the cap.
    /// Disposable card thumbnails go first; within each group the oldest
    /// modification time is evicted first (photos used recently stay cached).
    fn prune_cache_dir(
        cache_dir: &Path,
        bytes: &std::sync::atomic::AtomicU64,
        flag: &std::sync::atomic::AtomicBool,
    ) {
        use std::sync::atomic::Ordering;
        let mut files: Vec<(u8, std::time::SystemTime, std::path::PathBuf, u64)> = Vec::new();
        let mut total: u64 = 0;
        for (sub, priority) in [
            ("card_thumbs", 0u8),
            ("card_upright", 0u8),
            (OLD_THUMBS, 0u8),
            (THUMBS, 1u8),
        ] {
            let dir = cache_dir.join(sub);
            let Ok(walk) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in walk.flatten() {
                let Ok(inner) = std::fs::read_dir(entry.path()) else {
                    continue;
                };
                for f in inner.flatten() {
                    let Ok(meta) = f.metadata() else { continue };
                    if !meta.is_file() {
                        continue;
                    }
                    total += meta.len();
                    let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                    files.push((priority, modified, f.path(), meta.len()));
                }
            }
        }
        if total > Self::CACHE_CAP_BYTES {
            files.sort_by_key(|(priority, modified, _, _)| (*priority, *modified));
            let target = Self::CACHE_CAP_BYTES / 100 * 85;
            let mut removed = 0usize;
            for (_, _, path, len) in files {
                if total <= target {
                    break;
                }
                if fs::remove_file(&path).is_ok() {
                    total = total.saturating_sub(len);
                    removed += 1;
                }
            }
            crate::logging::info(format!(
                "thumbnail cache pruned: {removed} files removed, now {} MB",
                total / 1_048_576
            ));
        }
        bytes.store(total, Ordering::Release);
        flag.store(false, Ordering::Release);
    }

    fn invalidate_card_cache(&self) {
        if let Ok(mut slot) = self.card_scan_cache.lock() {
            slot.generation += 1;
            slot.last = None;
        }
    }

    // ------------------------------------------------------------------
    // Volumes
    // ------------------------------------------------------------------

    /// Discover mounted volumes through the platform, merge them with the DB
    /// (keeping worker names), mark disconnected volumes, update the roots map.
    pub fn refresh_volumes(&mut self) -> CoreResult<Vec<ConnectedVolume>> {
        let mounted = self.platform.volumes.list()?;
        self.apply_volumes(mounted, self.ejects)
    }

    /// Asking a sleeping or busy drive about itself can take seconds, so the
    /// shell lists the drives without holding the service, then applies them.
    pub fn volume_lister(&self) -> (Arc<dyn VolumeProvider>, u64) {
        (self.platform.volumes.clone(), self.ejects)
    }

    /// `ejects` as returned by [`Self::volume_lister`]: a list from before a drive was
    /// ejected would bring it back.
    pub fn apply_volumes(
        &mut self,
        mounted: Vec<MountedVolume>,
        ejects: u64,
    ) -> CoreResult<Vec<ConnectedVolume>> {
        if ejects != self.ejects {
            return self.connected_volumes();
        }
        let now = now_utc_iso();
        self.roots.clear();
        self.card_like.clear();
        let mut online_ids: HashSet<String> = HashSet::new();

        // Existing worker names.
        let existing: HashMap<String, Volume> = self
            .store
            .list_volumes()?
            .into_iter()
            .map(|v| (v.id.clone(), v))
            .collect();

        let mut changed = false;
        // External USB hard drives can report themselves as "removable" and
        // may contain a DCIM backup folder. Once a drive is configured as a
        // library/destination drive it must behave as a normal photo drive,
        // not as a camera card.
        let configured = self.store.get_settings().ok();
        let dest_id = configured
            .as_ref()
            .and_then(|s| s.destination_volume_id.clone());
        let indexed_ids: HashSet<String> = configured
            .as_ref()
            .map(|s| s.index_volumes.iter().cloned().collect())
            .unwrap_or_default();
        for m in &mounted {
            // In-memory state first: a card/drive is visible to the wizard even
            // if persisting its row has to wait for the write lock.
            self.roots.insert(m.id.clone(), m.root.clone());
            let is_configured_drive =
                dest_id.as_deref() == Some(m.id.as_str()) || indexed_ids.contains(&m.id);
            if m.looks_like_card && m.capacity_bytes <= CARD_MAX_BYTES && !is_configured_drive {
                self.card_like.insert(m.id.clone());
            }
            online_ids.insert(m.id.clone());
            let mut vol = m.to_volume(&now);
            if vol.worker_name.is_none() {
                vol.worker_name = existing.get(&m.id).and_then(|v| v.worker_name.clone());
            }
            if let Some(old) = existing.get(&m.id) {
                // Polling every 2 s should not rewrite the database when nothing
                // changed. Free space is only persisted once it moved noticeably
                // (at least 1 % of capacity / 64 MB), keeping the UI's GB value
                // fresh without turning idle polls into writes.
                let threshold = (old.capacity_bytes / 100).max(64 * 1024 * 1024);
                if old.capacity_bytes == vol.capacity_bytes
                    && old.free_bytes.abs_diff(vol.free_bytes) < threshold
                {
                    vol.free_bytes = old.free_bytes;
                }
                let unchanged = old.serial == vol.serial
                    && old.label == vol.label
                    && old.worker_name == vol.worker_name
                    && old.fs == vol.fs
                    && old.capacity_bytes == vol.capacity_bytes
                    && old.free_bytes == vol.free_bytes
                    && old.connected == vol.connected
                    && old.last_letter == vol.last_letter
                    && old.is_removable == vol.is_removable;
                if !unchanged {
                    vol.last_seen_at = Some(now.clone());
                    self.store.upsert_volume(&vol)?;
                    changed = true;
                }
            } else {
                self.store.upsert_volume(&vol)?;
                changed = true;
            }
        }
        // Simple setup: one volume can be marked as the usual "ingest" drive
        // (assigned by stable volume id, not by letter). It is then treated as
        // a card source even when it has no DCIM folder; any other connected
        // drive can still be picked as the source per import.
        if let Ok(settings) = self.store.get_settings() {
            if let Some(ingest_id) = settings.ingest_volume_id.as_deref() {
                if mounted.iter().any(|m| m.id == ingest_id) {
                    self.card_like.insert(ingest_id.to_string());
                }
            }
        }

        // Volumes that were connected before but are not mounted now.
        for (id, mut v) in existing {
            if !online_ids.contains(&id) && v.connected {
                self.invalidate_card_cache();
                v.connected = false;
                self.store.upsert_volume(&v)?;
                changed = true;
            }
        }
        let result = self.connected_volumes()?;
        let summary = format!(
            "{} found ({} online), cards: {}, drives: {}",
            result.len(),
            result.iter().filter(|v| v.online).count(),
            result
                .iter()
                .filter(|v| v.looks_like_card && v.online)
                .map(|v| v.volume.display_name())
                .collect::<Vec<_>>()
                .join(", "),
            result
                .iter()
                .filter(|v| v.online)
                .map(|v| format!(
                    "{} {}{}{}",
                    v.volume.display_name(),
                    v.volume.last_letter.as_deref().unwrap_or("-"),
                    if v.volume.is_removable {
                        " removable"
                    } else {
                        " fixed"
                    },
                    if v.looks_like_card { " card" } else { "" }
                ))
                .collect::<Vec<_>>()
                .join(", ")
        );
        if changed || self.last_volume_summary.as_deref() != Some(summary.as_str()) {
            crate::logging::info(format!("volumes refreshed: {summary}"));
            self.last_volume_summary = Some(summary);
        }
        Ok(result)
    }

    /// DB volumes merged with current online state.
    pub fn connected_volumes(&self) -> CoreResult<Vec<ConnectedVolume>> {
        let mut out = Vec::new();
        for v in self.store.list_volumes()? {
            let online = self.roots.contains_key(&v.id);
            let looks_like_card = self.card_like.contains(&v.id);
            let mut v = v;
            v.connected = online;
            out.push(ConnectedVolume {
                volume: v,
                online,
                looks_like_card,
            });
        }
        Ok(out)
    }

    pub fn volume_roots(&self) -> HashMap<String, PathBuf> {
        self.roots.clone()
    }

    /// Safely eject a card/volume via the platform, then mark it disconnected.
    pub fn eject_volume(&mut self, volume_id: &str) -> CoreResult<()> {
        self.platform.ejector.eject(volume_id)?;
        self.ejects += 1;
        self.invalidate_card_cache();
        self.roots.remove(volume_id);
        self.card_like.remove(volume_id);
        if let Some(mut v) = self.store.get_volume(volume_id)? {
            v.connected = false;
            self.store.upsert_volume(&v)?;
        }
        crate::logging::info(format!("volume safely ejected: {volume_id}"));
        self.store.add_event(
            None,
            "ejected",
            &serde_json::json!({"volume_id": volume_id}).to_string(),
        )?;
        Ok(())
    }

    /// Scan one connected volume in place (read-only index).
    pub fn scan_volume(&mut self, volume_id: &str) -> CoreResult<ScanStats> {
        self.scan_volume_with_progress(volume_id, &mut |_, _| {})
    }

    /// Inputs for indexing a connected volume (drive root + selected folders).
    /// Logs the start so a detached scan (separate SQLite connection, no
    /// service lock held) behaves exactly like an in-process scan.
    pub fn scan_inputs(&self, volume_id: &str) -> CoreResult<(PathBuf, Vec<String>)> {
        let root = self
            .roots
            .get(volume_id)
            .cloned()
            .ok_or_else(|| CoreError::DriveMissing(volume_id.to_string()))?;
        let settings = self.store.get_settings()?;
        let roots = settings
            .index_roots_by_volume
            .get(volume_id)
            .cloned()
            .unwrap_or_default();
        crate::logging::info(format!(
            "index started for volume {volume_id} ({}), folders: {}",
            root.display(),
            if roots.is_empty() {
                "whole drive".to_string()
            } else {
                roots.join(", ")
            }
        ));
        Ok((root, roots))
    }

    /// Index a volume using a Store connection owned by the caller (used by
    /// the desktop shell on its own SQLite connection so scans of a large
    /// external drive never block browsing, previews or polling).
    pub fn scan_volume_detached(
        store: &mut Store,
        volume_id: &str,
        root: &Path,
        rel_roots: &[String],
        progress: &mut dyn FnMut(usize, &Path),
    ) -> CoreResult<ScanStats> {
        let stats = indexer::scan_volume_in_roots(store, volume_id, root, rel_roots, progress)?;
        crate::logging::info(format!(
            "index finished for volume {volume_id}: {} photos, {} missing, {} without date, errors: {}",
            stats.photos_seen,
            stats.missing_marked,
            stats.unknown_date,
            stats.errors.len()
        ));
        for e in stats.errors.iter().take(5) {
            crate::logging::warn(format!("index error ({volume_id}): {e}"));
        }
        store.add_event(
            None,
            "index_done",
            &serde_json::json!({"volume_id": volume_id, "photos": stats.photos_seen, "missing": stats.missing_marked})
                .to_string(),
        )?;
        Ok(stats)
    }

    /// Like [`scan_volume`], reporting progress (`photos_seen`, current path)
    /// while walking the drive (used for live status in the Settings UI).
    pub fn scan_volume_with_progress(
        &mut self,
        volume_id: &str,
        progress: &mut dyn FnMut(usize, &Path),
    ) -> CoreResult<ScanStats> {
        let (root, roots) = self.scan_inputs(volume_id)?;
        Self::scan_volume_detached(&mut self.store, volume_id, &root, &roots, progress)
    }

    /// List the top-level folders on a drive that contain photos (with counts),
    /// so the worker can tick "these folders hold his images" without typing paths.
    pub fn photo_folders(&self, volume_id: &str) -> CoreResult<Vec<FolderInfo>> {
        let root = self
            .roots
            .get(volume_id)
            .cloned()
            .ok_or_else(|| CoreError::DriveMissing(volume_id.to_string()))?;
        let is_system = root
            .join("Windows")
            .join("System32")
            .join("kernel32.dll")
            .exists();
        let skip_any = ["system volume information"];
        let skip_top_system = [
            "windows",
            "program files",
            "program files (x86)",
            "programdata",
            "recovery",
            "perflogs",
            "msocache",
            "config.msi",
            "documents and settings",
            "$winreagent",
            "$windows.~bt",
            "$windows.~ws",
            "onedrivetemp",
        ];
        let mut out: Vec<FolderInfo> = Vec::new();
        let Ok(rd) = fs::read_dir(&root) else {
            return Ok(out);
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if !ft.is_dir() || ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            if skip_any.contains(&lower.as_str())
                || pathing::is_bin_dir(&lower)
                || indexer::is_app_folder(&entry.path())
                || (is_system && skip_top_system.contains(&lower.as_str()))
            {
                continue;
            }
            let mut count: u64 = 0;
            for e in WalkDir::new(entry.path())
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    if e.depth() == 0 || !e.file_type().is_dir() {
                        return true;
                    }
                    let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                    !skip_any.contains(&n.as_str())
                        && !pathing::is_bin_dir(&n)
                        && !indexer::is_app_folder(e.path())
                })
                .flatten()
            {
                if e.file_type().is_file() && exif::is_media_path(e.path()) {
                    count += 1;
                }
            }
            if count > 0 {
                out.push(FolderInfo {
                    rel_path: name,
                    photo_count: count,
                });
            }
        }
        out.sort_by(|a, b| {
            b.photo_count
                .cmp(&a.photo_count)
                .then(a.rel_path.cmp(&b.rel_path))
        });
        Ok(out)
    }

    // ------------------------------------------------------------------
    // Library
    // ------------------------------------------------------------------

    /// Drives that contain indexed photos, for the library folder browser.
    pub fn folder_drives(&self) -> CoreResult<Vec<FolderDrive>> {
        let counts: HashMap<String, i64> = self
            .store
            .photo_counts_by_volume()?
            .into_iter()
            .map(|(id, count, _)| (id, count))
            .collect();
        let mut out = Vec::new();
        for v in self.store.list_volumes()? {
            let count = counts.get(&v.id).copied().unwrap_or(0);
            if count == 0 {
                continue;
            }
            out.push(FolderDrive {
                volume_id: v.id.clone(),
                name: v.display_name(),
                photo_count: count,
                online: self.roots.contains_key(&v.id),
            });
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(out)
    }

    /// One level of the indexed folder hierarchy for a drive: immediate
    /// subfolders with recursive counts, plus a count of photos stored
    /// directly in the current folder.
    pub fn folder_listing(
        &self,
        volume_id: &str,
        rel_path: Option<&str>,
    ) -> CoreResult<FolderListing> {
        let rel = pathing::normalize_rel(rel_path.unwrap_or(""));
        let cur_comps = if rel.is_empty() {
            0
        } else {
            rel.split('/').count()
        };
        let prefix = if rel.is_empty() {
            String::new()
        } else {
            format!("{}/", pathing::rel_path_key(&rel))
        };
        let mut folders: HashMap<String, (String, i64, bool)> = HashMap::new();
        let mut direct = 0i64;
        let mut total = 0i64;
        for raw in self.store.photo_rel_paths(volume_id)? {
            let path = pathing::normalize_rel(&raw);
            let key = pathing::rel_path_key(&path);
            if !key.starts_with(&prefix) {
                continue;
            }
            let comps: Vec<&str> = path.split('/').collect();
            let folder_count = comps.len().saturating_sub(1);
            if folder_count < cur_comps {
                continue;
            }
            total += 1;
            if folder_count == cur_comps {
                direct += 1;
                continue;
            }
            let Some(child_name) = comps.get(cur_comps) else {
                continue;
            };
            let child_rel = if rel.is_empty() {
                (*child_name).to_string()
            } else {
                format!("{rel}/{child_name}")
            };
            let entry = folders
                .entry(child_rel.to_lowercase())
                .or_insert_with(|| (child_rel, 0, false));
            entry.1 += 1;
            if folder_count > cur_comps + 1 {
                entry.2 = true;
            }
        }
        let mut folder_list: Vec<LibraryFolder> = folders
            .into_values()
            .map(|(rel_path, count, has_children)| LibraryFolder {
                name: rel_path.rsplit('/').next().unwrap_or(&rel_path).to_string(),
                rel_path,
                photo_count: count,
                has_children,
            })
            .collect();
        folder_list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        let parent = if rel.is_empty() {
            None
        } else if let Some(idx) = rel.rfind('/') {
            Some(rel[..idx].to_string())
        } else {
            Some(String::new())
        };
        Ok(FolderListing {
            volume_id: volume_id.to_string(),
            rel_path: rel,
            parent,
            folders: folder_list,
            direct_photo_count: direct,
            total_photo_count: total,
        })
    }

    pub fn library(&self, filter: &PhotoFilter) -> CoreResult<Vec<LibraryItem>> {
        let photos = self.store.list_photos(filter)?;
        self.items_from_photos(photos)
    }

    /// List the immediate subfolders of `rel_path` on a drive (empty/`None` =
    /// drive root) for the folder browser in Settings → Locations. Skips
    /// hidden system folders (recycle bin, Windows/Program Files on a system
    /// drive, symlinks). Paths are `/`-separated and relative to the volume.
    pub fn browse_folders(
        &self,
        volume_id: &str,
        rel_path: Option<&str>,
    ) -> CoreResult<Vec<FolderNode>> {
        let root = self
            .roots
            .get(volume_id)
            .cloned()
            .ok_or_else(|| CoreError::DriveMissing(volume_id.to_string()))?;
        let rel = rel_path.map(pathing::normalize_rel).unwrap_or_default();
        let base = if rel.is_empty() {
            root.clone()
        } else {
            pathing::safe_join_rel(&root, &rel)
                .ok_or_else(|| CoreError::InvalidInput("invalid folder path".to_string()))?
        };
        if !base.is_dir() {
            return Err(CoreError::NotFound(format!("folder {rel}")));
        }
        let is_system = root
            .join("Windows")
            .join("System32")
            .join("kernel32.dll")
            .exists();
        let skip_any = ["system volume information"];
        let skip_top_system = [
            "windows",
            "program files",
            "program files (x86)",
            "programdata",
            "recovery",
            "perflogs",
            "msocache",
            "config.msi",
            "documents and settings",
            "$winreagent",
            "$windows.~bt",
            "$windows.~ws",
            "onedrivetemp",
        ];
        let at_root = base == root;
        let mut out: Vec<FolderNode> = Vec::new();
        let Ok(rd) = fs::read_dir(&base) else {
            return Ok(out);
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if !ft.is_dir() || ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_ascii_lowercase();
            if skip_any.contains(&lower.as_str())
                || pathing::is_bin_dir(&lower)
                || (at_root && is_system && skip_top_system.contains(&lower.as_str()))
            {
                continue;
            }
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let has_children = fs::read_dir(entry.path())
                .map(|sub| {
                    sub.flatten().any(|e| {
                        let Ok(t) = e.file_type() else { return false };
                        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                        t.is_dir()
                            && !t.is_symlink()
                            && !skip_any.contains(&n.as_str())
                            && !pathing::is_bin_dir(&n)
                    })
                })
                .unwrap_or(false);
            out.push(FolderNode {
                name,
                rel_path: child_rel,
                has_children,
            });
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(out)
    }

    /// Library items for an ordered list of photo ids (viewer context across
    /// the whole filtered library, not just the page loaded in the grid).
    pub fn library_by_ids(&self, ids: &[i64]) -> CoreResult<Vec<LibraryItem>> {
        let mut photos = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(p) = self.store.get_photo(*id)? {
                photos.push(p);
            }
        }
        self.items_from_photos(photos)
    }

    fn items_from_photos(&self, photos: Vec<Photo>) -> CoreResult<Vec<LibraryItem>> {
        let volumes: HashMap<String, Volume> = self
            .store
            .list_volumes()?
            .into_iter()
            .map(|v| (v.id.clone(), v))
            .collect();
        let albums: HashMap<i64, String> = self
            .store
            .list_albums()?
            .into_iter()
            .map(|a| (a.id, a.name))
            .collect();
        let mut out = Vec::with_capacity(photos.len());
        for p in photos {
            let vol = volumes.get(&p.volume_id);
            let volume_name = vol
                .map(|v| v.display_name())
                .unwrap_or_else(|| "Unknown drive".to_string());
            let online = self.roots.contains_key(&p.volume_id);
            let album_names = p
                .album_ids
                .iter()
                .filter_map(|id| albums.get(id).cloned())
                .collect();
            let preview_cached = self.preview_path(&p).is_file()
                || (!online && {
                    let key = Self::thumb_key(&p.volume_id, &p.rel_path, p.size_bytes, p.mtime_ns);
                    cached_image(&self.cache_dir, OLD_THUMBS, &key, PREVIEW_SIZE).is_file()
                });
            out.push(LibraryItem {
                photo: p,
                volume_name,
                volume_online: online,
                album_names,
                preview_cached,
            });
        }
        Ok(out)
    }

    pub fn photo(&self, photo_id: i64) -> CoreResult<Option<Photo>> {
        self.store.get_photo(photo_id)
    }

    /// Absolute path of a library photo's original file, when the drive is
    /// online. Used to hand an unsupported format to another app.
    pub fn photo_file_path(&self, photo_id: i64) -> CoreResult<PathBuf> {
        let photo = self
            .store
            .get_photo(photo_id)?
            .ok_or_else(|| CoreError::NotFound(format!("foto {photo_id}")))?;
        self.roots
            .get(&photo.volume_id)
            .map(|root| pathing::join_rel(root, &photo.rel_path))
            .filter(|p| p.is_file())
            .ok_or_else(|| CoreError::DriveMissing(photo.volume_id.clone()))
    }

    /// Ordered photo ids for a viewer context (same ordering as the library).
    pub fn viewer_context(&self, filter: &PhotoFilter, limit: i64) -> CoreResult<Vec<i64>> {
        let mut f = filter.clone();
        f.limit = Some(limit);
        let items = self.library(&f)?;
        Ok(items.into_iter().map(|i| i.photo.id).collect())
    }

    /// Up to `limit` photo ids of the filtered library with `around` in the
    /// middle, so the viewer opens the chosen photo however far down it is.
    pub fn viewer_window(
        &self,
        filter: &PhotoFilter,
        around: i64,
        limit: usize,
    ) -> CoreResult<Vec<i64>> {
        let mut all = filter.clone();
        all.limit = Some(1_000_000);
        all.offset = None;
        let ids: Vec<i64> = self.store.list_photos(&all)?.iter().map(|p| p.id).collect();
        let at = ids.iter().position(|id| *id == around).unwrap_or(0);
        let end = (at.saturating_sub(limit / 2) + limit).min(ids.len());
        Ok(ids[end.saturating_sub(limit)..end].to_vec())
    }

    pub fn overview(&self) -> CoreResult<LibraryOverview> {
        let volumes = self.connected_volumes()?;
        let albums = self.store.list_albums()?;
        let active_plan = self.store.active_plan()?;
        let drives = self.store.list_drives()?;
        let years = self.store.photo_years()?;
        let months = self.store.photo_months()?;
        let days = self.store.photo_days()?;
        let unknown_date_count = self.store.count_unknown_date_photos()?;
        let open_questions = self.store.open_question_count()?;
        Ok(LibraryOverview {
            total_photos: self.store.count_photos()?,
            album_count: albums.len(),
            volumes,
            active_plan,
            drives,
            years,
            months,
            days,
            unknown_date_count,
            open_questions,
        })
    }

    // ------------------------------------------------------------------
    // Thumbnail / preview cache
    // ------------------------------------------------------------------

    pub fn thumb_key(volume_id: &str, rel_path: &str, size_bytes: u64, mtime_ns: i64) -> String {
        let material = format!(
            "{}|{}|{}|{}",
            volume_id,
            pathing::rel_path_key(rel_path),
            size_bytes,
            mtime_ns
        );
        let h = blake3::hash(material.as_bytes()).to_hex().to_string();
        h[..40].to_string()
    }

    fn cache_file(&self, key: &str, size: u32) -> PathBuf {
        cached_image(&self.cache_dir, THUMBS, key, size)
    }

    pub fn thumb_path(&self, photo: &Photo) -> PathBuf {
        let key = Self::thumb_key(
            &photo.volume_id,
            &photo.rel_path,
            photo.size_bytes,
            photo.mtime_ns,
        );
        self.cache_file(&key, THUMB_SIZE)
    }

    pub fn preview_path(&self, photo: &Photo) -> PathBuf {
        let key = Self::thumb_key(
            &photo.volume_id,
            &photo.rel_path,
            photo.size_bytes,
            photo.mtime_ns,
        );
        self.cache_file(&key, PREVIEW_SIZE)
    }

    /// Look up a photo for [`ImageSource::plan`]; reads the database only.
    pub fn photo_source(&self, photo_id: i64) -> CoreResult<ImageSource> {
        let photo = self
            .store
            .get_photo(photo_id)?
            .ok_or_else(|| CoreError::NotFound(format!("foto {photo_id}")))?;
        let root = self.roots.get(&photo.volume_id).cloned();
        Ok(ImageSource {
            online: root.is_some(),
            root: root.unwrap_or_default(),
            rel_path: photo.rel_path.clone(),
            volume_id: photo.volume_id.clone(),
            photo: Some(photo),
            cache_dir: self.cache_dir.clone(),
            thumbnails: self.platform.thumbnails.clone(),
        })
    }

    /// The same for a photo that is still on a card.
    pub fn card_source(&self, volume_id: &str, rel_path: &str) -> CoreResult<ImageSource> {
        let root = self
            .roots
            .get(volume_id)
            .cloned()
            .ok_or_else(|| CoreError::DriveMissing(volume_id.to_string()))?;
        Ok(ImageSource {
            photo: None,
            root,
            online: true,
            rel_path: pathing::normalize_rel(rel_path),
            volume_id: volume_id.to_string(),
            cache_dir: self.cache_dir.clone(),
            thumbnails: self.platform.thumbnails.clone(),
        })
    }

    pub fn plan_image(&self, photo_id: i64, tier: &str) -> CoreResult<ImagePlan> {
        self.photo_source(photo_id)?.plan(tier)
    }

    /// Record the result of a generated photo image (called after the work
    /// outside the service lock finishes). Best effort.
    pub fn record_image_result(&self, photo_id: i64, state: &str, cache_bytes_written: u64) {
        let _ = self.store.set_photo_thumb_state(photo_id, state);
        self.note_cache_write(cache_bytes_written);
    }

    /// Make the thumbnails that are not there yet, newest photos first, so
    /// scrolling does not have to wait for them. `go_on` is asked before every
    /// photo: it may wait for other work, and stops the rest with `false`.
    pub fn prepare_thumbs(&self, go_on: &mut dyn FnMut() -> bool) -> CoreResult<usize> {
        let settings = self.store.get_settings()?;
        let mut drives = settings.index_volumes;
        drives.extend(settings.destination_volume_id);
        drives.retain(|id| self.roots.contains_key(id));
        let mut made = 0;
        for p in self.store.photos_for_thumbs(&drives)? {
            let path = Path::new(&p.rel_path);
            if !matches!(
                exif::category_for_ext(&exif::ext_lower(path)),
                exif::MediaCategory::Standard | exif::MediaCategory::Raw
            ) {
                continue;
            }
            let key = Self::thumb_key(&p.volume_id, &p.rel_path, p.size_bytes, p.mtime_ns);
            let target = self.cache_file(&key, THUMB_SIZE);
            if target.is_file() {
                continue;
            }
            // Leave room for what the user looks at.
            if !go_on()
                || self.cache_bytes.load(Ordering::Relaxed) > Self::CACHE_CAP_BYTES / 100 * 80
            {
                break;
            }
            let src = pathing::join_rel(&self.roots[&p.volume_id], &p.rel_path);
            if !src.is_file() {
                continue;
            }
            let (_, state, wrote) = run_image_generation(&ImageGeneration {
                photo_id: Some(p.id),
                src: src.clone(),
                target,
                size: THUMB_SIZE,
                fallback: None,
                thumbnails: self.platform.thumbnails.clone(),
            });
            if state == "ready" {
                made += 1;
                self.note_cache_write(wrote);
            } else if src.is_file() {
                // Not readable as a photo: don't try again every time.
                let _ = self.store.set_photo_thumb_state(p.id, state);
            }
        }
        if made > 0 {
            crate::logging::info(format!("{made} thumbnails prepared"));
        }
        Ok(made)
    }

    /// Bytes + MIME type for a photo at a given tier:
    /// * `thumb`    — 320 px cached JPEG
    /// * `preview`  — 1600 px cached JPEG (works offline once cached)
    /// * `original` — the full original file (requires the drive to be online)
    ///
    /// For `thumb`/`preview` an existing lower-tier cache is used as a fallback
    /// before giving up with `DriveMissing`.
    pub fn image_bytes(&self, photo_id: i64, tier: &str) -> CoreResult<(Vec<u8>, String)> {
        match self.plan_image(photo_id, tier)? {
            ImagePlan::Read { path, mime } => Ok((fs::read(path)?, mime.to_string())),
            ImagePlan::Generate(gen) => {
                let (result, state, wrote) = run_image_generation(&gen);
                if let Some(id) = gen.photo_id {
                    self.record_image_result(id, state, wrote);
                }
                Ok((result?, "image/jpeg".to_string()))
            }
        }
    }

    pub fn plan_card_thumb(
        &self,
        volume_id: &str,
        rel_path: &str,
        size: u32,
    ) -> CoreResult<ImagePlan> {
        self.card_source(volume_id, rel_path)?.plan_card(size)
    }

    /// Downscaled JPEG preview of a card photo for the wizard's pick grid.
    /// Generated on demand from the original (320 px on the long side) and
    /// cached by card identity + path + size + mtime, so a card with hundreds
    /// of photos never ships full-size originals to the UI.
    pub fn card_thumbnail_bytes(
        &self,
        volume_id: &str,
        rel_path: &str,
        size: u32,
    ) -> CoreResult<Vec<u8>> {
        match self.plan_card_thumb(volume_id, rel_path, size)? {
            ImagePlan::Read { path, .. } => Ok(fs::read(path)?),
            ImagePlan::Generate(gen) => {
                let (result, _state, wrote_bytes) = run_image_generation(&gen);
                self.note_cache_write(wrote_bytes);
                result
            }
        }
    }

    /// Original bytes of a card photo (used when a full-size card review is needed).
    pub fn card_photo_bytes(&self, volume_id: &str, rel_path: &str) -> CoreResult<Vec<u8>> {
        let root = self
            .roots
            .get(volume_id)
            .ok_or_else(|| CoreError::DriveMissing(volume_id.to_string()))?;
        let abs = pathing::safe_join_rel(root, rel_path)
            .filter(|p| exif::is_media_path(p))
            .ok_or_else(|| CoreError::InvalidInput("invalid path on the card".to_string()))?;
        Ok(fs::read(abs)?)
    }

    // ------------------------------------------------------------------
    // Card scanning and ingest
    // ------------------------------------------------------------------

    /// Read-only scan of a card: photo files with dates, sizes and quick hashes.
    /// The result is cached for 60 seconds per volume.
    pub fn scan_card(&self, volume_id: &str) -> CoreResult<CardScan> {
        self.scan_card_within(volume_id, 60)
    }

    /// How long the list the user is choosing from stays valid. A removed card
    /// or a finished copy clears it earlier.
    const CHOOSING_SECS: u64 = 60 * 60;

    /// How many photos there are, without opening any of them: quick enough to
    /// show at once while [`scan_card`] reads the dates.
    pub fn count_card(&self, volume_id: &str) -> CoreResult<CardCount> {
        let ticket = self.task.start();
        let root = self.cleanup_root(volume_id)?;
        let mut unreadable = Vec::new();
        let files = self.list_media(&root, ticket, &mut unreadable)?;
        Ok(CardCount {
            photos: files.len(),
            total_bytes: files.iter().map(|f| f.size).sum(),
            samples: files.iter().take(6).map(|f| f.rel.clone()).collect(),
        })
    }

    /// The media files on a card or drive, sorted. Bins and system folders are
    /// left out; what cannot be read is reported, never silently skipped.
    fn list_media(
        &self,
        root: &Path,
        ticket: u64,
        unreadable: &mut Vec<String>,
    ) -> CoreResult<Vec<MediaFile>> {
        let mut files = Vec::new();
        for entry in WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 || !e.file_type().is_dir() {
                    return true;
                }
                let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                name != "system volume information" && !pathing::is_bin_dir(&name)
            })
        {
            if self.task.stopped(ticket) {
                return Err(stopped());
            }
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    unreadable.push(unreadable_name(root, e.path()));
                    continue;
                }
            };
            if !entry.file_type().is_file() || !exif::is_media_path(entry.path()) {
                continue;
            }
            let Ok(rel) = entry.path().strip_prefix(root) else {
                continue;
            };
            let rel = pathing::normalize_rel(&rel.to_string_lossy());
            match entry.metadata() {
                Ok(meta) => files.push(MediaFile {
                    path: entry.path().to_path_buf(),
                    rel,
                    size: meta.len(),
                }),
                Err(_) => unreadable.push(rel),
            }
        }
        files.sort_by(|a, b| a.rel.cmp(&b.rel));
        Ok(files)
    }

    fn scan_card_within(&self, volume_id: &str, max_age_secs: u64) -> CoreResult<CardScan> {
        if let Some(scan) = self.cached_card_scan(volume_id, max_age_secs) {
            return Ok(scan);
        }
        let root = self.cleanup_root(volume_id)?;
        let generation = self
            .card_scan_cache
            .lock()
            .map_or(0, |slot| slot.generation);
        let scan = self.read_card(&root, volume_id, self.volume_name(volume_id)?)?;
        if let Ok(mut slot) = self.card_scan_cache.lock() {
            // Files may have changed while the card was being read.
            if slot.generation == generation {
                slot.last = Some((
                    volume_id.to_string(),
                    std::time::Instant::now(),
                    scan.clone(),
                ));
            }
        }
        Ok(scan)
    }

    fn cached_card_scan(&self, volume_id: &str, max_age_secs: u64) -> Option<CardScan> {
        let slot = self.card_scan_cache.lock().ok()?;
        let (cached, at, scan) = slot.last.as_ref()?;
        (cached == volume_id && at.elapsed().as_secs() < max_age_secs).then(|| scan.clone())
    }

    fn volume_name(&self, volume_id: &str) -> CoreResult<String> {
        Ok(self
            .store
            .get_volume(volume_id)?
            .map(|v| v.display_name())
            .unwrap_or_else(|| volume_id.to_string()))
    }

    fn read_card(&self, root: &Path, volume_id: &str, volume_name: String) -> CoreResult<CardScan> {
        let ticket = self.task.start();
        let videos_skipped = 0usize;
        let mut unreadable: Vec<String> = Vec::new();
        let files = self.list_media(root, ticket, &mut unreadable)?;
        self.task.expect(files.len());
        let total_bytes: u64 = files.iter().map(|f| f.size).sum();
        let mut photos: Vec<CardPhoto> = Vec::with_capacity(files.len());
        for file in files {
            if self.task.stopped(ticket) {
                return Err(stopped());
            }
            self.task.step();
            let path = file.path.as_path();
            let md = exif::read_media_metadata(path);
            let (y, m) = year_month_parts(md.taken_local.as_deref());
            photos.push(CardPhoto {
                filename: path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                rel_path: file.rel,
                ext: exif::ext_lower(path),
                size_bytes: file.size,
                date_source: if md.taken_local.is_some() {
                    "exif".to_string()
                } else {
                    "none".to_string()
                },
                taken_local: md.taken_local,
                taken_year: y,
                taken_month: m,
                // Only needed for files that may be a copy; see `quick_hash`.
                partial_hash: None,
                gps_lat: md.gps.map(|g| g.lat),
                gps_lon: md.gps.map(|g| g.lon),
                is_video: exif::is_video_path(path),
            });
        }
        let years: Vec<i32> = photos.iter().filter_map(|p| p.taken_year).collect();
        crate::logging::info(format!(
            "card scanned: {volume_id} ({volume_name}): {} photos, {} videos skipped, {} bytes",
            photos.len(),
            videos_skipped,
            total_bytes
        ));
        Ok(CardScan {
            volume_id: volume_id.to_string(),
            volume_name,
            first_year: years.iter().min().copied(),
            last_year: years.iter().max().copied(),
            total_bytes,
            videos_skipped,
            unreadable,
            photos,
        })
    }

    fn select_card_photos<'a>(
        scan: &'a CardScan,
        selected: Option<&[String]>,
    ) -> Vec<&'a CardPhoto> {
        match selected {
            None => scan.photos.iter().collect(),
            Some(rels) => {
                let set: HashSet<String> = rels.iter().map(|r| pathing::rel_path_key(r)).collect();
                scan.photos
                    .iter()
                    .filter(|p| set.contains(&pathing::rel_path_key(&p.rel_path)))
                    .collect()
            }
        }
    }

    /// Resolve the destination drive (slot + volume) for a capture year using
    /// the active approved plan and the current drive bindings.
    /// Resolve where new photos of `year` should be stored.
    /// Simple setup: one destination drive chosen in Instellingen → Locaties.
    /// Advanced (legacy): the active year→drive plan.
    fn resolve_target(
        &self,
        destination_override: Option<&str>,
        year: Option<i32>,
    ) -> CoreResult<(String, Volume)> {
        let settings = self.store.get_settings()?;
        let destination = destination_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                settings
                    .destination_volume_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
        if let Some(vol_id) = destination.as_deref() {
            let volume = self
                .store
                .get_volume(vol_id)?
                .ok_or_else(|| CoreError::DriveMissing("the selected drive".to_string()))?;
            if !self.roots.contains_key(vol_id) {
                return Err(CoreError::DriveMissing(volume.display_name()));
            }
            let label = volume.display_name();
            return Ok((label, volume));
        }

        let plan = self.store.active_plan()?.ok_or(CoreError::NoActivePlan)?;
        let drive_key = match year {
            Some(y) => plan
                .drive_for_year(y)
                .ok_or(CoreError::YearNotInPlan(y))?
                .to_string(),
            None => plan
                .drive_for_unknown()
                .ok_or(CoreError::NoActivePlan)?
                .to_string(),
        };
        let drive = self
            .store
            .get_drive(&drive_key)?
            .ok_or_else(|| CoreError::NotFound(format!("drive {drive_key}")))?;
        let volume_id = drive.volume_id.clone().ok_or_else(|| {
            CoreError::DriveMissing(format!("{} has not been linked yet", drive.display_name))
        })?;
        let volume = self
            .store
            .get_volume(&volume_id)?
            .ok_or_else(|| CoreError::DriveMissing(drive.display_name.clone()))?;
        if !self.roots.contains_key(&volume_id) {
            return Err(CoreError::DriveMissing(volume.display_name()));
        }
        let vol_name = volume.display_name();
        let label = if drive.display_name == vol_name {
            drive.display_name.clone()
        } else {
            format!("{} · {}", drive.display_name, vol_name)
        };
        Ok((label, volume))
    }

    fn build_plan(
        &self,
        volume_id: &str,
        selected: Option<&[String]>,
        album_id: Option<i64>,
        destination_volume_id: Option<&str>,
        destination_folder: Option<&str>,
    ) -> CoreResult<(IngestPlan, Vec<PlannedItem>, Vec<&'static str>)> {
        let root = self
            .roots
            .get(volume_id)
            .cloned()
            .ok_or_else(|| CoreError::DriveMissing(volume_id.to_string()))?;
        let scan = self.scan_card_within(volume_id, Self::CHOOSING_SECS)?;
        let chosen = Self::select_card_photos(&scan, selected);
        let ticket = self.task.start();
        self.task.expect(chosen.len());
        // Only a file with the size of another one can be the same photo.
        let mut sizes: HashMap<u64, usize> = HashMap::new();
        for p in &chosen {
            *sizes.entry(p.size_bytes).or_insert(0) += 1;
        }
        let known_sizes = self.store.photo_sizes()?;
        let quick_hash = |p: &CardPhoto| {
            (sizes[&p.size_bytes] > 1 || known_sizes.contains(&p.size_bytes))
                .then(|| hashing::partial_hash_file(pathing::join_rel(&root, &p.rel_path)).ok())
                .flatten()
        };
        let album = match album_id {
            Some(id) => self.store.get_album(id)?,
            None => None,
        };

        // Same-batch duplicates (size → partial → full).
        let mut batch: Vec<BatchFile> = chosen
            .iter()
            .map(|p| BatchFile {
                rel_path: p.rel_path.clone(),
                full_path: pathing::join_rel(&root, &p.rel_path),
                size_bytes: p.size_bytes,
                partial_hash: quick_hash(p).unwrap_or_default(),
                full_hash: None,
            })
            .collect();
        let batch_dups = duplicates::mark_batch_duplicates(&mut batch);
        let mut batch_duplicate_rels: Vec<String> = Vec::new();
        for (i, dup) in batch_dups.iter().enumerate() {
            if dup.is_some() {
                batch_duplicate_rels.push(chosen[i].rel_path.clone());
            }
        }

        let explicit_folder = match destination_folder {
            Some(folder) => {
                // An existing folder keeps its name, whatever is in it.
                let existing = pathing::normalize_rel(folder);
                let is_there = !existing.is_empty()
                    && destination_volume_id
                        .and_then(|id| self.roots.get(id))
                        .and_then(|root| pathing::safe_join_rel(root, &existing))
                        .is_some_and(|dir| dir.is_dir());
                Some(if is_there {
                    existing
                } else {
                    pathing::clean_folder(folder).ok_or_else(|| {
                        CoreError::InvalidInput("choose a folder on the drive".to_string())
                    })?
                })
            }
            None => None,
        };

        let mut conflicts: Vec<ConflictItem> = Vec::new();
        let mut issues: Vec<PlanIssue> = Vec::new();
        let mut planned: Vec<PlannedItem> = Vec::new();
        let mut target_names: Vec<String> = Vec::new();
        let mut first_target_error: Option<CoreError> = None;
        // Bytes that will be written per destination volume (excluding same-batch
        // duplicates and items that cannot be placed). Conflicts are included
        // conservatively; skipped conflicts only make the real copy smaller.
        let mut bytes_needed: HashMap<String, u64> = HashMap::new();

        for (i, p) in chosen.iter().enumerate() {
            if self.task.stopped(ticket) {
                return Err(stopped());
            }
            self.task.step();
            if batch_dups[i].is_some() {
                continue; // same content earlier in this batch → skipped automatically
            }
            // Duplicate against the library.
            let src_abs = pathing::join_rel(&root, &p.rel_path);
            let partial = batch[i].partial_hash.as_str();
            if !partial.is_empty() {
                let full_hash = batch[i].full_hash.as_deref();
                if let Ok(Some(m)) = duplicates::find_existing_duplicate(
                    &self.store,
                    &self.roots,
                    volume_id,
                    &p.rel_path,
                    &src_abs,
                    p.size_bytes,
                    partial,
                    full_hash,
                ) {
                    conflicts.push(ConflictItem {
                        rel_path: p.rel_path.clone(),
                        filename: p.filename.clone(),
                        size_bytes: p.size_bytes,
                        existing_photo_id: m.photo.id,
                        existing_rel_path: m.photo.rel_path.clone(),
                        existing_album: m.photo.album_ids.first().and_then(|id| {
                            self.store.get_album(*id).ok().flatten().map(|a| a.name)
                        }),
                    });
                }
            }
            // Destination through the approved plan.
            match self.resolve_target(destination_volume_id, p.taken_year) {
                Ok((label, vol)) => {
                    let settings = self.store.get_settings().unwrap_or_default();
                    let day = p
                        .taken_local
                        .as_deref()
                        .and_then(|d| d.get(8..10))
                        .and_then(|d| d.parse::<u32>().ok());
                    let dir = explicit_folder.clone().unwrap_or_else(|| {
                        pathing::dest_rel_dir_structured(
                            p.taken_year,
                            p.taken_month,
                            day,
                            &settings.folder_structure,
                            &settings.folder_template,
                            &settings.language,
                        )
                    });
                    let dest_rel = format!("{}/{}", dir, pathing::sanitize_filename(&p.filename));
                    if !target_names.contains(&label) {
                        target_names.push(label);
                    }
                    *bytes_needed.entry(vol.id.clone()).or_insert(0) += p.size_bytes;
                    planned.push(PlannedItem {
                        rel_path: p.rel_path.clone(),
                        dest_volume_id: vol.id.clone(),
                        dest_rel_path: dest_rel,
                    });
                }
                Err(e) => {
                    let (code, message, detail) = match &e {
                        CoreError::NoActivePlan => (
                            "no_plan",
                            "No destination drive has been chosen yet. Choose one in the import wizard.".to_string(),
                            None,
                        ),
                        CoreError::YearNotInPlan(y) => (
                            "year_not_in_plan",
                            format!("Photos from {y} do not fit in the drive plan yet. Ask the administrator to adjust the plan."),
                            Some(y.to_string()),
                        ),
                        CoreError::DriveMissing(name) => (
                            "drive_missing",
                            format!("Connect {name} to save these photos."),
                            Some(name.clone()),
                        ),
                        other => ("error", other.to_string(), None),
                    };
                    if first_target_error.is_none() {
                        first_target_error = Some(e);
                    }
                    issues.push(PlanIssue {
                        rel_path: p.rel_path.clone(),
                        filename: p.filename.clone(),
                        code: code.to_string(),
                        message,
                        detail,
                    });
                }
            }
        }

        // Free-space preflight: refuse honestly before anything is copied when
        // a destination drive cannot hold this batch (never spill to another drive).
        let mut full_issues: Vec<PlanIssue> = Vec::new();
        for (vol_id, need) in &bytes_needed {
            if let Ok(Some(vol)) = self.store.get_volume(vol_id) {
                if vol.free_bytes > 0 && *need > vol.free_bytes {
                    let name = vol.display_name();
                    crate::logging::warn(format!(
                        "not enough free space on {vol_id} ({name}): need {need} bytes, {} bytes free",
                        vol.free_bytes
                    ));
                    full_issues.push(PlanIssue {
                        rel_path: String::new(),
                        filename: String::new(),
                        code: "drive_full".to_string(),
                        message: format!("There is not enough space on {name}. Ask the administrator to free up space."),
                        detail: Some(name.clone()),
                    });
                }
            }
        }
        issues.extend(full_issues);

        let target_summary = if target_names.is_empty() {
            "—".to_string()
        } else {
            target_names.join(" en ")
        };
        // Photos the user already has are normally skipped, so they make no folder.
        let known: HashSet<&str> = conflicts.iter().map(|c| c.rel_path.as_str()).collect();
        let mut per_folder: std::collections::BTreeMap<(&str, &str), usize> = Default::default();
        for item in &planned {
            if !known.contains(item.rel_path.as_str()) {
                if let Some((dir, _)) = item.dest_rel_path.rsplit_once('/') {
                    *per_folder.entry((&item.dest_volume_id, dir)).or_insert(0) += 1;
                }
            }
        }
        let folders = per_folder
            .into_iter()
            .map(|((volume, dir), photos)| PlanFolder {
                path: dir.to_string(),
                photos,
                exists: self
                    .roots
                    .get(volume)
                    .is_some_and(|root| pathing::join_rel(root, dir).is_dir()),
            })
            .collect();
        let plan = IngestPlan {
            folders,
            volume_id: volume_id.to_string(),
            album,
            selected_count: chosen.len(),
            target_summary,
            conflicts,
            batch_duplicates: batch_duplicate_rels,
            issues: issues.clone(),
            can_start: issues.is_empty() && !chosen.is_empty(),
        };
        Ok((plan, planned, Vec::new()))
    }

    /// Compute the ingest plan for the selected card photos (no changes on disk).
    pub fn plan_ingest(
        &self,
        volume_id: &str,
        selected: Option<&[String]>,
        album_id: Option<i64>,
    ) -> CoreResult<IngestPlan> {
        self.plan_ingest_to(volume_id, selected, album_id, None)
    }

    /// Like [`plan_ingest`], with an optional per-import destination drive
    /// chosen in the wizard (overrides the optional default from Settings).
    pub fn plan_ingest_to(
        &self,
        volume_id: &str,
        selected: Option<&[String]>,
        album_id: Option<i64>,
        destination_volume_id: Option<&str>,
    ) -> CoreResult<IngestPlan> {
        Ok(self
            .build_plan(volume_id, selected, album_id, destination_volume_id, None)?
            .0)
    }

    /// Like [`plan_ingest_to`], but save directly inside an explicit folder on
    /// the destination drive instead of the automatic folder structure.
    pub fn plan_ingest_to_folder(
        &self,
        volume_id: &str,
        selected: Option<&[String]>,
        album_id: Option<i64>,
        destination_volume_id: Option<&str>,
        destination_folder: Option<&str>,
    ) -> CoreResult<IngestPlan> {
        Ok(self
            .build_plan(
                volume_id,
                selected,
                album_id,
                destination_volume_id,
                destination_folder,
            )?
            .0)
    }

    /// Create the ingest job (journal) and return it ready to run. Duplicates
    /// listed in `keep_duplicates` (rel paths) are copied; other conflicts are
    /// skipped. Same-batch duplicates are always skipped.
    pub fn start_ingest(
        &mut self,
        volume_id: &str,
        selected: Option<&[String]>,
        album_id: Option<i64>,
        keep_duplicates: &[String],
    ) -> CoreResult<Job> {
        self.start_ingest_to(volume_id, selected, album_id, None, keep_duplicates)
    }

    /// Like [`start_ingest`], with an optional per-import destination drive.
    pub fn start_ingest_to(
        &mut self,
        volume_id: &str,
        selected: Option<&[String]>,
        album_id: Option<i64>,
        destination_volume_id: Option<&str>,
        keep_duplicates: &[String],
    ) -> CoreResult<Job> {
        self.start_ingest_to_folder(
            volume_id,
            selected,
            album_id,
            destination_volume_id,
            None,
            keep_duplicates,
        )
    }

    /// Like [`start_ingest_to`], with an explicit destination folder on the drive.
    pub fn start_ingest_to_folder(
        &mut self,
        volume_id: &str,
        selected: Option<&[String]>,
        album_id: Option<i64>,
        destination_volume_id: Option<&str>,
        destination_folder: Option<&str>,
        keep_duplicates: &[String],
    ) -> CoreResult<Job> {
        let (plan, planned, _) = self.build_plan(
            volume_id,
            selected,
            album_id,
            destination_volume_id,
            destination_folder,
        )?;
        if plan.selected_count == 0 {
            return Err(CoreError::InvalidInput(
                "er zijn geen foto's gekozen".to_string(),
            ));
        }
        if !plan.issues.is_empty() {
            // Report the first blocking issue as a typed error.
            return Err(self
                .resolve_target_for_plan(&plan)
                .err()
                .unwrap_or(CoreError::NoActivePlan));
        }
        let keep: HashSet<String> = keep_duplicates
            .iter()
            .map(|r| pathing::rel_path_key(r))
            .collect();
        let conflict_set: HashSet<String> = plan
            .conflicts
            .iter()
            .map(|c| pathing::rel_path_key(&c.rel_path))
            .collect();
        let batch_dup_set: HashSet<String> = plan
            .batch_duplicates
            .iter()
            .map(|r| pathing::rel_path_key(r))
            .collect();
        let scan = self.scan_card_within(volume_id, Self::CHOOSING_SECS)?;
        let chosen = Self::select_card_photos(&scan, selected);
        let planned_by_key: HashMap<String, &PlannedItem> = planned
            .iter()
            .map(|p| (pathing::rel_path_key(&p.rel_path), p))
            .collect();

        let tx = rusqlite::Transaction::new_unchecked(
            &self.store.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let job = self.store.create_job("ingest", Some(volume_id), album_id)?;
        let mut seq = 0i64;
        for p in chosen {
            let key = pathing::rel_path_key(&p.rel_path);
            if batch_dup_set.contains(&key) {
                self.store.add_job_item(
                    &job.id,
                    seq,
                    volume_id,
                    &p.rel_path,
                    None,
                    None,
                    p.size_bytes,
                    ItemState::Skipped,
                    Some("batch_duplicate"),
                )?;
                seq += 1;
                continue;
            }
            let Some(pl) = planned_by_key.get(&key) else {
                continue; // unplaceable item; plan_ingest refused to start anyway
            };
            let is_conflict = conflict_set.contains(&key);
            let (state, decision) = if is_conflict && !keep.contains(&key) {
                (ItemState::Skipped, Some("duplicate"))
            } else if is_conflict {
                (ItemState::Pending, Some("keep"))
            } else {
                (ItemState::Pending, None)
            };
            self.store.add_job_item(
                &job.id,
                seq,
                volume_id,
                &p.rel_path,
                Some(&pl.dest_volume_id),
                Some(&pl.dest_rel_path),
                p.size_bytes,
                state,
                decision,
            )?;
            seq += 1;
        }
        tx.commit()?;
        let full = self
            .store
            .get_job(&job.id)?
            .ok_or_else(|| CoreError::NotFound(job.id.clone()))?;
        crate::logging::info(format!(
            "ingest job {} created: volume {volume_id}, album {:?}, {} items, {} duplicate choices kept",
            job.id,
            album_id,
            seq,
            keep.len()
        ));
        Ok(full)
    }

    fn resolve_target_for_plan(&self, plan: &IngestPlan) -> CoreResult<()> {
        // Re-derive the blocking error for the first issue.
        for issue in &plan.issues {
            match issue.code.as_str() {
                "no_plan" => return Err(CoreError::NoActivePlan),
                "year_not_in_plan" => {
                    if let Ok(y) = issue.filename.parse::<i32>() {
                        return Err(CoreError::YearNotInPlan(y));
                    }
                    return Err(CoreError::YearNotInPlan(0));
                }
                "drive_missing" => return Err(CoreError::DriveMissing(issue.message.clone())),
                _ => return Err(CoreError::Other(issue.message.clone())),
            }
        }
        Ok(())
    }

    /// Run/resume an ingest job using a caller-owned Store connection and a
    /// snapshot of volume roots. The desktop shell uses this on a separate WAL
    /// connection so a long copy (hundreds/thousands of photos) never holds
    /// the service lock: browsing, progress polling and previews stay live.
    pub fn run_job_detached(
        store: &Store,
        job_id: &str,
        roots: &HashMap<String, PathBuf>,
    ) -> CoreResult<RunOutcome> {
        copy::run_job(
            store,
            job_id,
            &|id| roots.get(id).cloned(),
            &mut |_, _, _| {},
        )
    }

    /// Log the outcome of a job that ran detached (caller holds the lock again).
    pub fn note_job_outcome(&mut self, job_id: &str, out: &RunOutcome) {
        self.invalidate_card_cache();
        crate::logging::info(format!(
            "job {job_id}: state={} done={} skipped={} failed={} remaining={} missing_volume={:?} error={:?}",
            out.state, out.done, out.skipped, out.failed, out.remaining, out.missing_volume, out.error
        ));
        if let Some(err) = &out.error {
            crate::logging::warn(format!("job {job_id}: {err}"));
        }
        if out.done > 0 {
            if let Err(e) = self.keep_track_of_saved(job_id) {
                crate::logging::warn(format!("job {job_id}: folder not added: {e}"));
            }
        }
    }

    /// Photos were saved somewhere: from now on that folder is one of the
    /// places Kiekbuddy looks for changes, and its drive the usual one.
    fn keep_track_of_saved(&self, job_id: &str) -> CoreResult<()> {
        let mut settings = self.store.get_settings()?;
        let before = settings.clone();
        for item in self.store.job_items(job_id)? {
            let (Some(volume), Some(rel)) = (item.dest_volume_id, item.dest_path) else {
                continue;
            };
            if item.state != ItemState::Done {
                continue;
            }
            let Some((dir, _)) = rel.rsplit_once('/') else {
                continue;
            };
            // Folders by date share one folder; a folder the user picked is
            // tracked by itself, not everything around it.
            let dir = match dir.split_once('/') {
                Some((top, _)) if top == pathing::PHOTO_DIR => top,
                _ => dir,
            };
            settings.destination_volume_id.get_or_insert(volume.clone());
            let known = settings.index_volumes.contains(&volume);
            let roots = settings
                .index_roots_by_volume
                .entry(volume.clone())
                .or_default();
            if known && roots.is_empty() {
                continue; // the whole drive
            }
            let key = pathing::rel_path_key(dir);
            let covered = roots.iter().any(|r| {
                let r = pathing::rel_path_key(r);
                key == r || key.starts_with(&format!("{r}/"))
            });
            if !covered {
                roots.push(dir.to_string());
            }
            if !known {
                settings.index_volumes.push(volume);
            }
        }
        if settings != before {
            self.store.save_settings(&settings)?;
        }
        Ok(())
    }

    /// Run or resume an ingest job (in-process; tests and core callers).
    pub fn run_job(&mut self, job_id: &str) -> CoreResult<RunOutcome> {
        let out = Self::run_job_detached(&self.store, job_id, &self.roots)?;
        self.note_job_outcome(job_id, &out);
        Ok(out)
    }

    /// Undo an ingest job on a caller-owned connection (desktop shell).
    pub fn undo_job_detached(
        store: &Store,
        job_id: &str,
        roots: &HashMap<String, PathBuf>,
    ) -> CoreResult<UndoReport> {
        copy::undo_job(store, job_id, &|id| roots.get(id).cloned())
    }

    pub fn log_undo_outcome(job_id: &str, report: &UndoReport) {
        crate::logging::info(format!(
            "job {job_id} undone: removed={} skipped_changed={} skipped_missing={} folders_pruned={}",
            report.removed, report.skipped_changed, report.skipped_missing, report.dirs_pruned
        ));
    }

    /// Undo an ingest job (hash-checked removal of created files).
    pub fn undo_job(&self, job_id: &str) -> CoreResult<UndoReport> {
        let report = Self::undo_job_detached(&self.store, job_id, &self.roots)?;
        Self::log_undo_outcome(job_id, &report);
        Ok(report)
    }

    /// Lightweight counts for progress polling during a long ingest, instead
    /// of loading all job items every 600 ms.
    pub fn job_progress(&self, job_id: &str) -> CoreResult<JobProgress> {
        if self.store.get_job(job_id)?.is_none() {
            return Err(CoreError::NotFound(format!("job {job_id}")));
        }
        let (total, done, skipped, failed) = self.store.conn.query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN state = 'done' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN state = 'skipped' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN state = 'failed' THEN 1 ELSE 0 END), 0)
             FROM job_items WHERE job_id = ?1",
            [job_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )?;
        Ok(JobProgress {
            total: total.max(0) as usize,
            done: done.max(0) as usize,
            skipped: skipped.max(0) as usize,
            failed: failed.max(0) as usize,
        })
    }

    pub fn job_items(&self, job_id: &str) -> CoreResult<Vec<JobItem>> {
        self.store.job_items(job_id)
    }

    pub fn job_view(&self, job_id: &str) -> CoreResult<JobView> {
        let job = self
            .store
            .get_job(job_id)?
            .ok_or_else(|| CoreError::NotFound(format!("job {job_id}")))?;
        let items = self.store.job_items(job_id)?;
        let album_name = match job.album_id {
            Some(id) => self.store.get_album(id)?.map(|a| a.name),
            None => None,
        };
        let source_volume_name = match &job.source_volume_id {
            Some(id) => self.store.get_volume(id)?.map(|v| v.display_name()),
            None => None,
        };
        Ok(JobView {
            job,
            items,
            album_name,
            source_volume_name,
        })
    }

    /// The newest import that stopped before all photos were copied (paused,
    /// failed, or cut off by a crash), so the user can finish it.
    pub fn unfinished_job(&self) -> CoreResult<Option<UnfinishedJob>> {
        let job = self.store.list_jobs(100)?.into_iter().find(|j| {
            j.kind == "ingest" && (j.state == job_state::RUNNING || j.state.starts_with("paused_"))
        });
        let Some(job) = job else { return Ok(None) };
        let progress = self.job_progress(&job.id)?;
        Ok(Some(UnfinishedJob {
            copied: progress.done,
            left: progress.total - progress.done - progress.skipped,
            job,
        }))
    }

    /// The user does not want to finish this import. Copied photos stay.
    pub fn abandon_job(&self, job_id: &str) -> CoreResult<()> {
        let job = self
            .store
            .get_job(job_id)?
            .ok_or_else(|| CoreError::NotFound(format!("job {job_id}")))?;
        if job.state != job_state::RUNNING && !job.state.starts_with("paused_") {
            return Err(CoreError::InvalidInput(
                "this import is already finished".to_string(),
            ));
        }
        for item in self.store.job_items(job_id)? {
            if let Some(temp) = item.temp_path {
                let _ = fs::remove_file(pathing::long_path(Path::new(&temp)));
            }
        }
        self.store
            .set_job_state(job_id, job_state::ABANDONED, true)?;
        Ok(())
    }

    pub fn recent_jobs(&self, limit: i64) -> CoreResult<Vec<Job>> {
        self.store.list_jobs(limit)
    }

    // ------------------------------------------------------------------
    // Free up space (verified removal from a card/drive)
    // ------------------------------------------------------------------

    fn cleanup_root(&self, volume_id: &str) -> CoreResult<PathBuf> {
        self.roots
            .get(volume_id)
            .cloned()
            .ok_or_else(|| CoreError::DriveMissing(volume_id.to_string()))
    }

    /// List removable media on a connected card/drive (read-only).
    pub fn cleanup_scan(&self, volume_id: &str) -> CoreResult<Vec<CleanupPhoto>> {
        // Use the existing library index when this drive is indexed, so we do
        // not walk and re-read a huge drive again. Only unindexed cards fall
        // back to a read-only card scan.
        let indexed = self.store.list_photos(&PhotoFilter {
            volume_id: Some(volume_id.to_string()),
            limit: Some(500_000),
            ..Default::default()
        })?;
        if self.store.is_indexed(volume_id)? {
            return Ok(indexed
                .into_iter()
                .filter(|p| !pathing::is_in_bin(&p.rel_path))
                .map(|p| CleanupPhoto {
                    photo_id: Some(p.id),
                    rel_path: p.rel_path,
                    filename: p.filename,
                    taken_local: p.taken_local,
                    size_bytes: p.size_bytes,
                    ext: p.ext,
                })
                .collect());
        }
        let scan = self.scan_card(volume_id)?;
        Ok(scan
            .photos
            .into_iter()
            .map(|p| CleanupPhoto {
                photo_id: None,
                rel_path: p.rel_path,
                filename: p.filename,
                taken_local: p.taken_local,
                size_bytes: p.size_bytes,
                ext: p.ext,
            })
            .collect())
    }

    /// A photo may only be removed when another drive holds a file with exactly
    /// the same content. The index only suggests candidates: each one is read
    /// again now, and the file being removed never counts as its own copy.
    fn cleanup_check_one(
        &self,
        volume_id: &str,
        root: &Path,
        rel_path: &str,
        filename: &str,
    ) -> CleanupCheck {
        let check = |ok: bool, reason: &str| CleanupCheck {
            rel_path: rel_path.to_string(),
            filename: filename.to_string(),
            ok,
            reason: reason.to_string(),
        };
        let Some(abs) = pathing::safe_join_rel(root, rel_path) else {
            return check(false, "invalid_path");
        };
        if !abs.is_file() {
            return check(false, "missing_on_source");
        }
        let Ok(hash) = hashing::full_hash_file(&abs) else {
            return check(false, "unreadable");
        };
        let Ok(copies) = self.store.photos_by_content_hash(&hash) else {
            return check(false, "lookup_failed");
        };
        let saved = copies.iter().any(|(vol, rel)| {
            if vol == volume_id {
                return false;
            }
            let Some(copy) = self
                .roots
                .get(vol)
                .and_then(|r| pathing::safe_join_rel(r, rel))
            else {
                return false;
            };
            // A link may lead into a bin, so look at where the file really is.
            let thrown_away = pathing::is_in_bin(rel)
                || std::fs::canonicalize(&copy)
                    .map(|p| pathing::is_in_bin(&p.to_string_lossy()))
                    .unwrap_or(true);
            // The same drive can be visible twice (nested mounts, links).
            !thrown_away
                && matches!(same_file::is_same_file(&abs, &copy), Ok(false))
                && hashing::full_hash_file(&copy).is_ok_and(|h| h == hash)
        });
        if saved {
            check(true, "verified_saved_copy")
        } else {
            check(false, "no_saved_copy")
        }
    }

    /// Check that every selected photo still has a verified saved copy in Kiekbuddy.
    /// Nothing is changed on the source drive.
    pub fn cleanup_verify(
        &self,
        volume_id: &str,
        rel_paths: &[String],
    ) -> CoreResult<Vec<CleanupCheck>> {
        let ticket = self.task.start();
        self.task.expect(rel_paths.len());
        let root = self.cleanup_root(volume_id)?;
        let mut out = Vec::new();
        for rel in rel_paths {
            if self.task.stopped(ticket) {
                return Err(stopped());
            }
            let name = rel.rsplit('/').next().unwrap_or(rel.as_str());
            out.push(self.cleanup_check_one(volume_id, &root, rel, name));
            self.task.step();
        }
        Ok(out)
    }

    /// Remove selected photos from a card/drive, but only those whose saved copy
    /// is verified. Only individual files are removed: folders (DCIM etc.) stay.
    pub fn cleanup_remove(
        &mut self,
        volume_id: &str,
        rel_paths: &[String],
    ) -> CoreResult<CleanupReport> {
        let ticket = self.task.start();
        self.task.expect(rel_paths.len());
        let root = self.cleanup_root(volume_id)?;
        let mut report = CleanupReport::default();
        for rel in rel_paths {
            let name = rel.rsplit('/').next().unwrap_or(rel.as_str());
            if self.task.stopped(ticket) {
                report.kept.push(CleanupCheck {
                    rel_path: rel.clone(),
                    filename: name.to_string(),
                    ok: false,
                    reason: "stopped".into(),
                });
                continue;
            }
            self.task.step();
            let check = self.cleanup_check_one(volume_id, &root, rel, name);
            if !check.ok {
                report.kept.push(check);
                continue;
            }
            let Some(abs) = pathing::safe_join_rel(&root, rel) else {
                report.kept.push(check);
                continue;
            };
            match std::fs::remove_file(&abs) {
                Ok(()) => {
                    self.forget_removed(volume_id, rel);
                    report.removed.push(rel.clone());
                }
                Err(_) => report.kept.push(CleanupCheck {
                    ok: false,
                    reason: "remove_failed".into(),
                    ..check
                }),
            }
        }
        self.invalidate_card_cache();
        crate::logging::info(format!(
            "cleanup on {volume_id}: removed {} files, kept {} files",
            report.removed.len(),
            report.kept.len()
        ));
        Ok(report)
    }

    // ------------------------------------------------------------------
    // Deleting photos the user does not want
    // ------------------------------------------------------------------

    /// What the user has to know before deleting from this drive: whether there
    /// is a bin, and which files are also somewhere else.
    pub fn delete_overview(&self, volume_id: &str) -> CoreResult<DeleteOverview> {
        let root = self.cleanup_root(volume_id)?;
        let everything = self.store.list_photos(&PhotoFilter {
            limit: Some(1_000_000),
            ..Default::default()
        })?;
        let mut elsewhere: HashMap<(u64, String), Vec<(String, String)>> = HashMap::new();
        for p in everything {
            if p.volume_id != volume_id && !pathing::is_in_bin(&p.rel_path) {
                if let Some(partial) = p.partial_hash {
                    elsewhere
                        .entry((p.size_bytes, partial))
                        .or_default()
                        .push((p.volume_id, p.rel_path));
                }
            }
        }
        let indexed = self.store.list_photos(&PhotoFilter {
            volume_id: Some(volume_id.to_string()),
            limit: Some(1_000_000),
            ..Default::default()
        })?;
        let here: Vec<(String, u64, Option<String>)> = if !self.store.is_indexed(volume_id)? {
            self.scan_card(volume_id)?
                .photos
                .into_iter()
                .map(|p| (p.rel_path, p.size_bytes, p.partial_hash))
                .collect()
        } else {
            indexed
                .into_iter()
                .map(|p| (p.rel_path, p.size_bytes, p.partial_hash))
                .collect()
        };
        let sizes_elsewhere: HashSet<u64> = elsewhere.keys().map(|(size, _)| *size).collect();
        let saved = here
            .into_iter()
            .filter(|(rel, size, partial)| {
                let mine = pathing::join_rel(&root, rel);
                let partial = match partial {
                    Some(known) => known.clone(),
                    None if sizes_elsewhere.contains(size) => {
                        match hashing::partial_hash_file(&mine) {
                            Ok(hash) => hash,
                            Err(_) => return false,
                        }
                    }
                    None => return false,
                };
                elsewhere
                    .get(&(*size, partial.clone()))
                    .is_some_and(|copies| {
                        copies.iter().any(|(vol, copy)| {
                            self.roots
                                .get(vol)
                                .and_then(|r| pathing::safe_join_rel(r, copy))
                                .is_some_and(|copy| {
                                    // The index may be old: the copy must still
                                    // have the same size.
                                    fs::metadata(&copy).is_ok_and(|m| m.len() == *size)
                                        && matches!(
                                            same_file::is_same_file(&mine, &copy),
                                            Ok(false)
                                        )
                                })
                        })
                    })
            })
            .map(|(rel, _, _)| rel)
            .collect();
        Ok(DeleteOverview {
            has_bin: self.platform.trash.has_bin(&root),
            saved,
        })
    }

    /// A photo or video file that really is on this drive (no links, nothing in
    /// a bin, no way out through a linked folder).
    fn deletable(root: &Path, rel_path: &str) -> Result<PathBuf, &'static str> {
        let abs = pathing::safe_join_rel(root, rel_path).ok_or("invalid_path")?;
        if pathing::is_in_bin(rel_path) || !exif::is_media_path(&abs) {
            return Err("invalid_path");
        }
        let meta = fs::symlink_metadata(&abs).map_err(|_| "missing_on_source")?;
        if !meta.is_file() {
            return Err("invalid_path");
        }
        let real_root = fs::canonicalize(root).map_err(|_| "missing_on_source")?;
        let real = fs::canonicalize(&abs).map_err(|_| "missing_on_source")?;
        if !real.starts_with(real_root) {
            return Err("invalid_path");
        }
        Ok(real)
    }

    /// Delete photos the user does not want. `permanent` must be what the user
    /// was told: `false` moves to the bin and never deletes for good, `true` is
    /// only accepted on a drive without a bin.
    pub fn delete_files(
        &mut self,
        volume_id: &str,
        rel_paths: &[String],
        permanent: bool,
    ) -> CoreResult<DeleteReport> {
        let root = self.cleanup_root(volume_id)?;
        if permanent == self.platform.trash.has_bin(&root) {
            return Err(CoreError::InvalidInput(
                "the Trash on this drive changed, please look again".to_string(),
            ));
        }
        let mut report = DeleteReport::default();
        for rel in rel_paths {
            let result = Self::deletable(&root, rel).and_then(|path| {
                if permanent {
                    fs::remove_file(&path).map_err(|_| "remove_failed")
                } else {
                    self.platform.trash.move_to_bin(&path).map_err(|e| {
                        crate::logging::warn(format!("not moved to the bin: {rel}: {e}"));
                        "bin_failed"
                    })
                }
            });
            match result {
                Ok(()) => {
                    self.forget_removed(volume_id, rel);
                    report.removed.push(rel.clone());
                }
                Err(reason) => {
                    crate::logging::warn(format!("not deleted: {rel}: {reason}"));
                    // Already gone (not by us): stop showing it.
                    if reason == "missing_on_source" && root.is_dir() {
                        self.forget_removed(volume_id, rel);
                    }
                    report.kept.push(CleanupCheck {
                        rel_path: rel.clone(),
                        filename: rel.rsplit('/').next().unwrap_or(rel).to_string(),
                        ok: false,
                        reason: reason.to_string(),
                    })
                }
            }
        }
        self.invalidate_card_cache();
        crate::logging::info(format!(
            "delete on {volume_id} ({}): removed {} files, kept {} files",
            if permanent { "for good" } else { "to bin" },
            report.removed.len(),
            report.kept.len()
        ));
        Ok(report)
    }

    /// Undo: take files back out of the bin.
    pub fn restore_deleted(
        &mut self,
        volume_id: &str,
        rel_paths: &[String],
    ) -> CoreResult<Vec<String>> {
        let root = self.cleanup_root(volume_id)?;
        let real_root = fs::canonicalize(&root).map_err(|e| CoreError::Other(e.to_string()))?;
        let paths: HashMap<PathBuf, &String> = rel_paths
            .iter()
            .filter(|rel| pathing::is_safe_rel(rel))
            .map(|rel| (pathing::join_rel(&real_root, rel), rel))
            .collect();
        let wanted: Vec<PathBuf> = paths.keys().cloned().collect();
        let mut restored = Vec::new();
        for path in self.platform.trash.restore(&wanted)? {
            if let Some(rel) = paths.get(&path) {
                self.store.mark_photo_present(volume_id, rel)?;
                restored.push((*rel).clone());
            }
        }
        self.invalidate_card_cache();
        crate::logging::info(format!("put back {} files on {volume_id}", restored.len()));
        Ok(restored)
    }

    /// Find files on a card/drive that are byte-identical to each other.
    pub fn duplicates_scan(&self, volume_id: &str) -> CoreResult<Vec<DuplicateGroup>> {
        let root = self.cleanup_root(volume_id)?;
        let indexed = self.store.list_photos(&PhotoFilter {
            volume_id: Some(volume_id.to_string()),
            limit: Some(500_000),
            ..Default::default()
        })?;
        let candidates: Vec<(String, String, Option<String>, u64, Option<String>)> =
            if self.store.is_indexed(volume_id)? {
                indexed
                    .into_iter()
                    .filter(|p| !pathing::is_in_bin(&p.rel_path))
                    .map(|p| {
                        (
                            p.rel_path,
                            p.filename,
                            p.taken_local,
                            p.size_bytes,
                            p.partial_hash,
                        )
                    })
                    .collect()
            } else {
                self.scan_card(volume_id)?
                    .photos
                    .into_iter()
                    .map(|p| {
                        (
                            p.rel_path,
                            p.filename,
                            p.taken_local,
                            p.size_bytes,
                            p.partial_hash,
                        )
                    })
                    .collect()
            };
        // Group by size + partial hash first (already in the index), then
        // confirm candidates with a full content hash.
        let mut by_key: HashMap<(u64, Option<String>), Vec<(String, String, Option<String>, u64)>> =
            HashMap::new();
        let mut same_size: HashMap<u64, usize> = HashMap::new();
        for c in &candidates {
            *same_size.entry(c.3).or_insert(0) += 1;
        }
        for (rel, name, taken, size, partial) in candidates {
            if same_size[&size] < 2 {
                continue;
            }
            let partial =
                partial.or_else(|| hashing::partial_hash_file(pathing::join_rel(&root, &rel)).ok());
            by_key
                .entry((size, partial))
                .or_default()
                .push((rel, name, taken, size));
        }
        // Reading the card counted its own files.
        let ticket = self.task.start();
        self.task
            .expect(by_key.values().map(Vec::len).filter(|n| *n > 1).sum());
        let mut groups: Vec<DuplicateGroup> = Vec::new();
        for (_, photos) in by_key {
            if photos.len() < 2 {
                continue;
            }
            let mut by_hash: HashMap<String, Vec<DuplicateCopy>> = HashMap::new();
            for (rel, name, taken, size) in photos {
                if self.task.stopped(ticket) {
                    return Err(stopped());
                }
                self.task.step();
                let Some(abs) = pathing::safe_join_rel(&root, &rel) else {
                    continue;
                };
                let Ok(hash) = hashing::full_hash_file(&abs) else {
                    continue;
                };
                by_hash.entry(hash).or_default().push(DuplicateCopy {
                    rel_path: rel,
                    filename: name,
                    taken_local: taken,
                    size_bytes: size,
                });
            }
            for (hash, copies) in by_hash {
                if copies.len() >= 2 && !self.kept_both(volume_id, &hash, &copies)? {
                    groups.push(DuplicateGroup { hash, copies });
                }
            }
        }
        groups.sort_by(|a, b| a.copies[0].filename.cmp(&b.copies[0].filename));
        Ok(groups)
    }

    /// Keep both copies by renaming one of them (safe collision-free name in the same folder).
    pub fn duplicates_rename(
        &self,
        volume_id: &str,
        rel_path: &str,
        new_name: &str,
        group: &[String],
    ) -> CoreResult<String> {
        let root = self.cleanup_root(volume_id)?;
        let abs = pathing::safe_join_rel(&root, rel_path)
            .filter(|p| p.is_file())
            .ok_or_else(|| CoreError::NotFound(format!("copy {rel_path}")))?;
        let clean = pathing::sanitize_filename(new_name.trim());
        if clean.trim().is_empty() {
            return Err(CoreError::InvalidInput("new name is empty".to_string()));
        }
        let parent = abs
            .parent()
            .ok_or_else(|| CoreError::InvalidInput("no folder".into()))?;
        let unique = pathing::unique_name_in_dir(parent, &clean);
        let target = parent.join(&unique);
        std::fs::rename(&abs, &target).map_err(|e| CoreError::Other(e.to_string()))?;
        self.invalidate_card_cache();
        let dir = rel_path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        let new_rel = if dir.is_empty() {
            unique.clone()
        } else {
            format!("{dir}/{unique}")
        };
        let hash = hashing::full_hash_file(&target).map_err(|e| CoreError::Other(e.to_string()))?;
        let kept: Vec<String> = group
            .iter()
            .map(|r| pathing::rel_path_key(if r == rel_path { &new_rel } else { r }))
            .collect();
        self.store.set_setting(
            &kept_both_key(volume_id, &hash),
            &serde_json::to_string(&kept).map_err(|e| CoreError::Other(e.to_string()))?,
        )?;
        self.store
            .rename_photo_path(volume_id, rel_path, &new_rel, &unique)?;
        crate::logging::info(format!(
            "duplicate kept both: renamed {rel_path} to {new_rel}"
        ));
        Ok(new_rel)
    }

    /// Whether the user chose to keep every one of these identical copies.
    /// A new copy that was not there at the time brings the group back.
    fn kept_both(&self, volume_id: &str, hash: &str, copies: &[DuplicateCopy]) -> CoreResult<bool> {
        let Some(json) = self.store.get_setting(&kept_both_key(volume_id, hash))? else {
            return Ok(false);
        };
        let kept: HashSet<String> = serde_json::from_str(&json).unwrap_or_default();
        Ok(copies
            .iter()
            .all(|c| kept.contains(&pathing::rel_path_key(&c.rel_path))))
    }

    /// The file is already gone, so an index error must not fail the removal.
    fn forget_removed(&self, volume_id: &str, rel_path: &str) {
        if let Err(e) = self.store.mark_photo_missing(volume_id, rel_path) {
            crate::logging::warn(format!("index not updated for {rel_path}: {e}"));
        }
    }

    /// Whether deleted files from this drive can go to a Trash / Recycle Bin.
    pub fn has_bin(&self, volume_id: &str) -> CoreResult<bool> {
        Ok(self.platform.trash.has_bin(&self.cleanup_root(volume_id)?))
    }

    /// Remove selected duplicate copies, requiring that the kept copy exists and
    /// has the same content hash. Only individual files are removed. They go to
    /// the bin; `permanent` is only accepted on a drive without one.
    pub fn duplicates_remove(
        &mut self,
        volume_id: &str,
        keep_rel: &str,
        remove_rels: &[String],
        permanent: bool,
    ) -> CoreResult<CleanupReport> {
        let root = self.cleanup_root(volume_id)?;
        if permanent == self.platform.trash.has_bin(&root) {
            return Err(CoreError::InvalidInput(
                "the Trash on this drive changed, please look again".to_string(),
            ));
        }
        let keep_abs = pathing::safe_join_rel(&root, keep_rel)
            .filter(|p| p.is_file())
            .ok_or_else(|| CoreError::NotFound(format!("kept copy {keep_rel}")))?;
        let keep_hash =
            hashing::full_hash_file(&keep_abs).map_err(|e| CoreError::Other(e.to_string()))?;
        let mut report = CleanupReport::default();
        for rel in remove_rels {
            if rel == keep_rel {
                continue;
            }
            let Some(abs) = pathing::safe_join_rel(&root, rel).filter(|p| p.is_file()) else {
                report.kept.push(CleanupCheck {
                    rel_path: rel.clone(),
                    filename: rel.clone(),
                    ok: false,
                    reason: "missing_on_source".into(),
                });
                continue;
            };
            // Never remove the kept file through another name or a link.
            if !matches!(same_file::is_same_file(&keep_abs, &abs), Ok(false)) {
                report.kept.push(CleanupCheck {
                    rel_path: rel.clone(),
                    filename: rel.clone(),
                    ok: false,
                    reason: "same_file".into(),
                });
                continue;
            }
            let hash = hashing::full_hash_file(&abs).unwrap_or_default();
            if hash != keep_hash {
                report.kept.push(CleanupCheck {
                    rel_path: rel.clone(),
                    filename: rel.clone(),
                    ok: false,
                    reason: "not_identical".into(),
                });
                continue;
            }
            let removed = if permanent {
                std::fs::remove_file(&abs).map_err(|_| "remove_failed")
            } else {
                // The resolved path, as Undo looks for it.
                fs::canonicalize(&abs)
                    .map_err(|_| "remove_failed")
                    .and_then(|path| {
                        self.platform.trash.move_to_bin(&path).map_err(|e| {
                            crate::logging::warn(format!("not moved to the bin: {rel}: {e}"));
                            "bin_failed"
                        })
                    })
            };
            match removed {
                Ok(()) => {
                    self.forget_removed(volume_id, rel);
                    report.removed.push(rel.clone());
                }
                Err(reason) => report.kept.push(CleanupCheck {
                    rel_path: rel.clone(),
                    filename: rel.clone(),
                    ok: false,
                    reason: reason.into(),
                }),
            }
        }
        self.invalidate_card_cache();
        crate::logging::info(format!(
            "duplicates cleanup on {volume_id}: removed {} files, kept {} files",
            report.removed.len(),
            report.kept.len()
        ));
        Ok(report)
    }

    // ------------------------------------------------------------------
    // Albums
    // ------------------------------------------------------------------

    pub fn create_album(&self, name: &str, origin: &str) -> CoreResult<Album> {
        self.store.create_album(name, origin)
    }

    pub fn list_albums(&self) -> CoreResult<Vec<Album>> {
        self.store.list_albums()
    }

    /// Case/spacing/punctuation-insensitive match against existing albums:
    /// "vakantie  2026!" matches "Vakantie 2026". Used by the UI to ask
    /// "Bedoel je: Vakantie 2026?" before creating a near-duplicate.
    pub fn find_similar_album(&self, name: &str) -> CoreResult<Option<Album>> {
        fn norm(s: &str) -> String {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(|c| c.to_lowercase())
                .collect()
        }
        let key = norm(name);
        if key.is_empty() {
            return Ok(None);
        }
        for a in self.store.list_albums()? {
            if norm(&a.name) == key {
                return Ok(Some(a));
            }
        }
        Ok(None)
    }

    // ------------------------------------------------------------------
    // Drives and plan
    // ------------------------------------------------------------------

    pub fn ensure_default_drives(&self) -> CoreResult<()> {
        self.store.ensure_default_drives()
    }

    pub fn drives(&self) -> CoreResult<Vec<Drive>> {
        self.store.list_drives()
    }

    pub fn update_drive(&self, key: &str, display_name: &str, active: bool) -> CoreResult<()> {
        let mut d = self
            .store
            .get_drive(key)?
            .ok_or_else(|| CoreError::NotFound(format!("drive {key}")))?;
        d.display_name = display_name.trim().to_string();
        d.active = active;
        self.store.upsert_drive(&d)
    }

    pub fn bind_drive(
        &self,
        key: &str,
        volume_id: Option<&str>,
        physical_label: Option<&str>,
    ) -> CoreResult<()> {
        self.store.bind_drive(key, volume_id, physical_label)
    }

    /// Propose a plan from the PowerShell inventory JSON. `slots` maps drive
    /// slots to inventory drive letters, e.g. `[("A","D"),("B","E")]`.
    pub fn propose_plan_from_inventory(
        &self,
        inventory_json: &str,
        slots: &[(String, String)],
    ) -> CoreResult<PlanProposal> {
        let report: InventoryReport = inventory::parse(inventory_json)?;
        let years = inventory::year_sizes(&report);
        let drives_inv = &report.drives;
        // Unassigned inventory drives (not listed in slots) become extra slots in letter order.
        let mut capacities: Vec<DriveCapacity> = Vec::new();
        let mut used_letters: HashSet<String> = HashSet::new();
        for (slot, letter) in slots {
            let l = letter.trim().trim_end_matches(':').to_ascii_uppercase();
            used_letters.insert(l.clone());
            if let Some(d) = drives_inv
                .iter()
                .find(|d| d.letter.trim_end_matches(':').to_ascii_uppercase() == l)
            {
                let name = self
                    .store
                    .get_drive(slot)?
                    .map(|d| d.display_name)
                    .unwrap_or_else(|| format!("Schijf {slot}"));
                capacities.push(inventory::drive_capacity(slot, &name, d));
            }
        }
        // If no slots were given (or none matched), auto-assign A, B, C, ... in inventory order.
        if capacities.is_empty() {
            let keys = ["A", "B", "C", "D"];
            for (i, d) in drives_inv.iter().enumerate() {
                if let Some(k) = keys.get(i) {
                    capacities.push(inventory::drive_capacity(k, &format!("Schijf {k}"), d));
                }
            }
        }
        Ok(planner::propose(&years, &capacities))
    }

    pub fn propose_plan(&self, years: &[YearSize], drives: &[DriveCapacity]) -> PlanProposal {
        planner::propose(years, drives)
    }

    /// Save a proposal as a draft plan (inactive until approved by the worker).
    pub fn save_plan_proposal(&self, proposal: &PlanProposal) -> CoreResult<Plan> {
        self.store.save_draft_plan(&proposal.entries)
    }

    /// Approve a plan: bind drive slots to volumes, set physical labels, activate.
    pub fn approve_plan(
        &self,
        plan_id: i64,
        bindings: &[(String, Option<String>, Option<String>)],
    ) -> CoreResult<()> {
        for (key, volume_id, label) in bindings {
            self.store
                .bind_drive(key, volume_id.as_deref(), label.as_deref())?;
        }
        self.store.approve_plan(plan_id)?;
        crate::logging::info(format!(
            "drive plan {plan_id} approved ({} bindings)",
            bindings.len()
        ));
        Ok(())
    }

    pub fn active_plan(&self) -> CoreResult<Option<ActivePlan>> {
        self.store.active_plan()
    }

    // ------------------------------------------------------------------
    // Settings / PIN
    // ------------------------------------------------------------------

    pub fn settings(&self) -> CoreResult<Settings> {
        self.store.get_settings()
    }

    pub fn save_settings(&self, s: &Settings) -> CoreResult<Settings> {
        self.store.save_settings(s)?;
        self.store.add_event(None, "settings_saved", "{}")?;
        self.store.get_settings()
    }

    pub fn pin_is_set(&self) -> CoreResult<bool> {
        Ok(self.store.get_setting("pin_hash")?.is_some())
    }

    /// Set or change the worker PIN. When a PIN already exists, `current`
    /// must match it (with the usual lockout rules).
    pub fn set_pin(&mut self, current: Option<&str>, new_pin: &str) -> CoreResult<()> {
        auth::validate_pin(new_pin)?;
        if self.pin_is_set()? {
            let cur = current.ok_or(CoreError::WrongPin)?;
            self.verify_pin(cur)?;
        }
        let hash = auth::hash_pin(new_pin)?;
        self.store.set_setting("pin_hash", &hash)?;
        self.store.add_event(None, "pin_changed", "{}")?;
        Ok(())
    }

    /// Verify the worker PIN with a simple lockout: 5 wrong attempts lock it
    /// for 60 seconds.
    pub fn verify_pin(&mut self, pin: &str) -> CoreResult<()> {
        let now = self.platform.clock.now_ms();
        if let Some(until) = self.pin_locked_until_ms {
            if now < until {
                return Err(CoreError::PinLocked((until - now).div_ceil(1000)));
            }
            self.pin_locked_until_ms = None;
            self.pin_failures = 0;
        }
        let Some(hash) = self.store.get_setting("pin_hash")? else {
            return Err(CoreError::PinNotSet);
        };
        if auth::verify_pin(pin, &hash) {
            self.pin_failures = 0;
            return Ok(());
        }
        self.pin_failures += 1;
        crate::logging::warn(format!("wrong PIN (attempt {})", self.pin_failures));
        if self.pin_failures >= MAX_PIN_FAILURES {
            self.pin_locked_until_ms = Some(now + PIN_LOCK_MS);
            self.pin_failures = 0;
            return Err(CoreError::PinLocked(PIN_LOCK_MS / 1000));
        }
        Err(CoreError::WrongPin)
    }

    /// Clear a forgotten PIN (worker recovery: only via local settings file / reset command).
    pub fn clear_pin(&self) -> CoreResult<()> {
        self.store
            .conn
            .execute("DELETE FROM settings WHERE key = 'pin_hash'", [])?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // History ("Vandaag gedaan")
    // ------------------------------------------------------------------

    pub fn events(&self, limit: i64) -> CoreResult<Vec<crate::db::Event>> {
        self.store.list_events(limit)
    }

    /// Record a non-job event (e.g. album created, photo opened? no — privacy).
    pub fn add_note_event(&self, event_type: &str, payload: &str) -> CoreResult<()> {
        self.store.add_event(None, event_type, payload)
    }

    // ------------------------------------------------------------------
    // Questions for the administrator ("I have a question")
    // ------------------------------------------------------------------

    /// A user writes down a question. It gets no immediate answer; the
    /// worker sees it later in the PIN-protected settings.
    pub fn ask_question(
        &self,
        text: &str,
        context: Option<&str>,
    ) -> CoreResult<crate::db::Question> {
        let q = self.store.add_question(text, context)?;
        crate::logging::info(format!(
            "question #{} saved (context {:?})",
            q.id, q.context
        ));
        self.store.add_event(
            None,
            "question_asked",
            &serde_json::json!({"id": q.id, "context": q.context}).to_string(),
        )?;
        Ok(q)
    }

    /// Questions for the worker: open ones first (newest first).
    pub fn questions(&self, include_resolved: bool) -> CoreResult<Vec<crate::db::Question>> {
        self.store.list_questions(include_resolved)
    }

    /// Mark a question as handled, optionally with a short note.
    pub fn resolve_question(&self, id: i64, answer: Option<&str>) -> CoreResult<()> {
        self.store.resolve_question(id, answer)?;
        crate::logging::info(format!("question #{id} resolved"));
        self.store.add_event(
            None,
            "question_resolved",
            &serde_json::json!({"id": id}).to_string(),
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Filesystem helpers for callers (tests / dev tools)
    // ------------------------------------------------------------------

    /// Read the first path component of a photo's location on disk (for tests).
    pub fn photo_abs_path(&self, photo: &Photo) -> Option<PathBuf> {
        self.roots
            .get(&photo.volume_id)
            .map(|root| pathing::join_rel(root, &photo.rel_path))
    }

    /// Path helper: build the absolute path for a stored photo.
    pub fn abs_path(root: &Path, rel: &str) -> PathBuf {
        pathing::join_rel(root, rel)
    }
}
fn stopped() -> CoreError {
    CoreError::InvalidInput("stopped".to_string())
}
