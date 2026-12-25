//! Plain data types shared between the core, the shell and the UI.

use serde::{Deserialize, Serialize};

pub type PhotoId = i64;
pub type AlbumId = i64;

/// A storage volume (internal disk, external drive or SD card).
///
/// `id` is the stable identity: a normalised Windows volume GUID
/// (`\\?\Volume{...}\`) or a generated fake key such as `fake:card` in dev.
/// Drive letters are display-only and may change between connections.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Volume {
    pub id: String,
    pub serial: Option<String>,
    pub label: String,
    /// Worker-chosen display name, e.g. "Foto-HDD 2".
    pub worker_name: Option<String>,
    pub fs: Option<String>,
    pub capacity_bytes: u64,
    pub free_bytes: u64,
    pub connected: bool,
    pub last_letter: Option<String>,
    pub last_seen_at: Option<String>,
    pub is_removable: bool,
}

impl Volume {
    /// Display name: custom name, else label, else "Schijf <letter>".
    pub fn display_name(&self) -> String {
        if let Some(n) = self.worker_name.as_ref().filter(|s| !s.trim().is_empty()) {
            return n.clone();
        }
        if !self.label.trim().is_empty() {
            return self.label.clone();
        }
        match &self.last_letter {
            Some(l) => format!("Schijf {}", l.trim_end_matches(':')),
            None => "Schijf".to_string(),
        }
    }
}

/// A photo as stored in the library index.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Photo {
    pub id: PhotoId,
    pub volume_id: String,
    /// Path relative to the volume root, always `/` separated (e.g. `Foto's/2026/2026-07/IMG_1.jpg`).
    pub rel_path: String,
    pub filename: String,
    /// Lowercase extension without the dot.
    pub ext: String,
    pub size_bytes: u64,
    pub mtime_ns: i64,
    /// Camera-local capture time, ISO without timezone: `YYYY-MM-DDTHH:MM:SS`.
    pub taken_local: Option<String>,
    pub taken_year: Option<i32>,
    pub taken_month: Option<u32>,
    /// `exif`, `shell` or `none`.
    pub date_source: String,
    pub partial_hash: Option<String>,
    pub content_hash: Option<String>,
    /// GPS coordinates from EXIF, when present and valid. `(0, 0)` is discarded.
    pub gps_lat: Option<f64>,
    pub gps_lon: Option<f64>,
    /// `none`, `pending`, `ready` or `failed`.
    pub thumb_state: String,
    pub missing: bool,
    pub album_ids: Vec<AlbumId>,
    pub first_seen_at: String,
    pub last_seen_at: String,
}

impl Photo {
    /// True when the photo has no reliable capture date and lives in the unknown bucket.
    pub fn has_unknown_date(&self) -> bool {
        self.taken_year.is_none()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Album {
    pub id: AlbumId,
    pub name: String,
    /// `worker` or `client`.
    pub origin: String,
    pub created_at: String,
    /// Number of photos currently linked (0 for a fresh album).
    #[serde(default)]
    pub photo_count: i64,
}

/// A photo decorated for display in the gallery / viewer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryItem {
    pub photo: Photo,
    pub volume_name: String,
    pub volume_online: bool,
    pub album_names: Vec<String>,
    /// Cached preview exists (so the photo can be viewed while its drive is offline).
    pub preview_cached: bool,
}

/// A photo captured from a card during ingest planning (not yet in the library).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardPhoto {
    /// Path relative to the card root, `/` separated.
    pub rel_path: String,
    pub filename: String,
    pub ext: String,
    pub size_bytes: u64,
    pub taken_local: Option<String>,
    pub taken_year: Option<i32>,
    pub taken_month: Option<u32>,
    pub date_source: String,
    pub partial_hash: Option<String>,
    /// GPS coordinates from EXIF, when present and valid.
    pub gps_lat: Option<f64>,
    pub gps_lon: Option<f64>,
    pub is_video: bool,
}

/// A connected drive/card the shell knows about: DB metadata plus how to reach it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectedVolume {
    pub volume: Volume,
    /// Whether the current session can read files from it (present and mounted).
    pub online: bool,
    /// Whether this looks like a photo card (DCIM present) and should open the wizard.
    pub looks_like_card: bool,
}

// ---------------------------------------------------------------------------
// Drive plan
// ---------------------------------------------------------------------------

/// A physical drive slot the worker can bind to a volume.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Drive {
    /// `A`..`D`.
    pub key: String,
    /// Worker display name, e.g. "Foto-HDD 2".
    pub display_name: String,
    pub volume_id: Option<String>,
    /// Text stuck on the physical drive, e.g. "B · 2018–2021".
    pub physical_label: Option<String>,
    pub active: bool,
}

/// One row of `plan_years`: a single year assigned to a drive slot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanYear {
    /// `2026` or `unknown`.
    pub year_key: String,
    pub year: Option<i32>,
    pub drive_key: String,
    pub est_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Plan {
    pub id: i64,
    pub created_at: String,
    pub approved_at: Option<String>,
    /// `draft` or `approved`.
    pub status: String,
    pub active: bool,
}

/// The active (approved) plan with its year rows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivePlan {
    pub plan: Plan,
    pub years: Vec<PlanYear>,
}

impl ActivePlan {
    /// Drive slot for a year. `None` = year not covered by the plan.
    pub fn drive_for_year(&self, year: i32) -> Option<&str> {
        self.years
            .iter()
            .find(|y| y.year == Some(year))
            .map(|y| y.drive_key.as_str())
    }
    pub fn drive_for_unknown(&self) -> Option<&str> {
        self.years
            .iter()
            .find(|y| y.year_key == "unknown")
            .map(|y| y.drive_key.as_str())
    }
    /// Drive slot for a photo without a reliable date.
    pub fn drive_for_date(&self, year: Option<i32>) -> Option<&str> {
        match year {
            Some(y) => self.drive_for_year(y),
            None => self.drive_for_unknown(),
        }
    }
}

// ---------------------------------------------------------------------------
// Ingest
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Pending,
    Copying,
    Verified,
    Done,
    Skipped,
    Failed,
    Undone,
}

impl ItemState {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemState::Pending => "pending",
            ItemState::Copying => "copying",
            ItemState::Verified => "verified",
            ItemState::Done => "done",
            ItemState::Skipped => "skipped",
            ItemState::Failed => "failed",
            ItemState::Undone => "undone",
        }
    }
    pub fn from_str(s: &str) -> Self {
        match s {
            "copying" => ItemState::Copying,
            "verified" => ItemState::Verified,
            "done" => ItemState::Done,
            "skipped" => ItemState::Skipped,
            "failed" => ItemState::Failed,
            "undone" => ItemState::Undone,
            _ => ItemState::Pending,
        }
    }
}

/// A carousel of ingest state values (job.state column).
pub mod job_state {
    pub const RUNNING: &str = "running";
    pub const DONE: &str = "done";
    pub const PAUSED_CARD: &str = "paused_card";
    pub const PAUSED_DRIVE: &str = "paused_drive";
    pub const PAUSED_FULL: &str = "paused_full";
    pub const PAUSED_ERROR: &str = "paused_error";
    pub const FAILED: &str = "failed";
    pub const UNDONE: &str = "undone";
    pub const ABANDONED: &str = "abandoned";
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    /// `ingest` or `undo`.
    pub kind: String,
    pub state: String,
    pub source_volume_id: Option<String>,
    pub album_id: Option<AlbumId>,
    pub created_at: String,
    pub updated_at: String,
    pub finished_at: Option<String>,
    pub undone_by_job_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobItem {
    pub id: i64,
    pub job_id: String,
    pub seq: i64,
    /// `copy`.
    pub op: String,
    pub source_volume_id: Option<String>,
    /// Relative to the source volume root (`/` separated).
    pub source_path: String,
    pub dest_volume_id: Option<String>,
    /// Relative to the destination volume root (`/` separated).
    pub dest_path: Option<String>,
    pub size_bytes: u64,
    pub hash: Option<String>,
    pub temp_path: Option<String>,
    pub state: ItemState,
    /// `keep`, `skip` (duplicate decision) or `None`.
    pub decision: Option<String>,
    pub error_code: Option<String>,
    pub photo_id: Option<PhotoId>,
}

/// A decision about one duplicate conflict during ingest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConflictItem {
    pub rel_path: String,
    pub filename: String,
    pub size_bytes: u64,
    /// Where the same content already lives (album/folder hint).
    pub existing_photo_id: PhotoId,
    pub existing_rel_path: String,
    pub existing_album: Option<String>,
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

/// Worker-configurable settings (stored as JSON in the `settings` table).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    /// Worker contact name shown in Hulp (empty = the UI shows a localized
    /// "the administrator" label).
    #[serde(default)]
    pub worker_name: String,
    /// UI language: `"en"` (default) or `"nl"`.
    #[serde(default = "default_language")]
    pub language: String,
    /// Worker e-mail address shown in Hulp (contact by e-mail; no phone number).
    #[serde(default)]
    pub worker_email: String,
    /// Slideshow interval in seconds (3–10).
    #[serde(default = "default_slide_interval")]
    pub slideshow_seconds: u32,
    /// Whether the slideshow loops within its context.
    #[serde(default = "default_true")]
    pub slideshow_loop: bool,
    /// Show the thumbnail filmstrip in the viewer.
    #[serde(default)]
    pub viewer_filmstrip: bool,
    /// Start Kiekbuddy at sign-in.
    #[serde(default)]
    pub autostart: bool,
    /// Simple setup: volumes the worker ticked to index for the library.
    #[serde(default)]
    pub index_volumes: Vec<String>,
    /// Simple setup: per volume, the top-level folders to index (empty/absent = whole drive).
    #[serde(default)]
    pub index_roots_by_volume: std::collections::HashMap<String, Vec<String>>,
    /// Simple setup: the drive that receives new photos from cards ("nieuwe foto's hier bewaren").
    #[serde(default)]
    pub destination_volume_id: Option<String>,
    /// Simple setup: the volume the worker normally uses to hand over new photos
    /// (e.g. the card reader or a portable drive). Stored by stable volume id,
    /// never by drive letter (letters change when other drives are added).
    /// `None` = automatic: any removable volume that contains a DCIM folder.
    #[serde(default)]
    pub ingest_volume_id: Option<String>,
    /// Legacy / advanced: root folders (not used by the simple setup).
    #[serde(default)]
    pub index_roots: Vec<String>,
    /// Extra text on the "Nieuwe foto's" inbox / album-less destination.
    #[serde(default = "default_inbox_name")]
    pub inbox_name: String,
    /// Automatic folder structure for new photos saved to a drive:
    /// "year-monthname-day" (default), "year-monthname", "custom" or legacy "year-month".
    #[serde(default = "default_folder_structure")]
    pub folder_structure: String,
    /// Custom folder template using `/` and tags YYYY, YY, MMMM, MM, DD.
    #[serde(default = "default_folder_template")]
    pub folder_template: String,
}

fn default_folder_structure() -> String {
    "year-monthname-day".to_string()
}
fn default_folder_template() -> String {
    "Foto's/YYYY/MMMM/DD MMMM YYYY".to_string()
}

fn default_language() -> String {
    "en".to_string()
}
fn default_slide_interval() -> u32 {
    5
}
fn default_true() -> bool {
    true
}
fn default_inbox_name() -> String {
    "New photos".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            worker_name: String::new(),
            language: default_language(),
            worker_email: String::new(),
            slideshow_seconds: 5,
            slideshow_loop: true,
            viewer_filmstrip: false,
            autostart: false,
            index_volumes: Vec::new(),
            index_roots_by_volume: std::collections::HashMap::new(),
            destination_volume_id: None,
            ingest_volume_id: None,
            index_roots: Vec::new(),
            inbox_name: default_inbox_name(),
            folder_structure: default_folder_structure(),
            folder_template: default_folder_template(),
        }
    }
}

/// Filter used by the library / gallery.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PhotoFilter {
    pub album_id: Option<AlbumId>,
    pub volume_id: Option<String>,
    pub year: Option<i32>,
    pub month: Option<u32>,
    /// Specific day of month (with `year` and `month`), 1-31.
    #[serde(default)]
    pub day: Option<u32>,
    /// Only photos without a reliable date.
    #[serde(default)]
    pub unknown_date: bool,
    /// Free-text match on filename.
    pub search: Option<String>,
    /// Only photos inside this physical folder on the drive (`""` = drive root).
    /// Combined with `volume_id` to keep the same folder path on different
    /// drives separate.
    #[serde(default)]
    pub folder: Option<String>,
    /// With `folder`: only photos stored directly in that folder (not in its
    /// subfolders). Used by the folder browser.
    #[serde(default)]
    pub folder_direct: bool,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}
