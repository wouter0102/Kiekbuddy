// Kiekbuddy desktop shell: a thin Tauri 2 layer over `kiekbuddy-core`.
// All business rules live in the core; commands here only marshal data and
// base64-encode images for the webview.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use base64::Engine;
use kiekbuddy_core::copy::{RunOutcome, UndoReport};
use kiekbuddy_core::db::{Event, Store};
use kiekbuddy_core::error::WireError;
use kiekbuddy_core::indexer::ScanStats;
use kiekbuddy_core::model::*;
use kiekbuddy_core::planner::{DriveCapacity, PlanProposal, YearSize};
use kiekbuddy_core::service::{
    CardCount, CardScan, CleanupCheck, CleanupPhoto, CleanupReport, DeleteOverview, DeleteReport,
    DuplicateGroup, FolderDrive, FolderListing, ImagePlan, ImageSource, IngestPlan, JobProgress,
    JobView, LibraryOverview, UnfinishedJob, THUMB_SIZE,
};
use kiekbuddy_core::{AppService, CoreError, CoreResult};
use serde::Deserialize;
use tauri::{Emitter, Manager, State};

struct ServiceState {
    svc: AppService,
    db_path: std::path::PathBuf,
}

/// Background counting pauses while this is set (the save window is open).
static HOLD_SCAN: AtomicBool = AtomicBool::new(false);
/// Work on many files that is going on now (counting, comparing, saving).
static HEAVY_WORK: AtomicUsize = AtomicUsize::new(0);
/// The drive being counted.
static SCANNING: Mutex<Option<String>> = Mutex::new(None);
/// Thumbnails are being prepared / asked for again meanwhile / should stop.
static PREPARING: AtomicBool = AtomicBool::new(false);
static PREPARE_AGAIN: AtomicBool = AtomicBool::new(false);
static PREPARE_STOP: AtomicBool = AtomicBool::new(false);

struct Scanning;

impl Scanning {
    fn start(volume_id: &str) -> Self {
        *SCANNING.lock().unwrap_or_else(|e| e.into_inner()) = Some(volume_id.to_string());
        Scanning
    }
}

impl Drop for Scanning {
    fn drop(&mut self) {
        *SCANNING.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

struct HeavyWork;

impl HeavyWork {
    fn start() -> Self {
        HEAVY_WORK.fetch_add(1, Ordering::SeqCst);
        HeavyWork
    }
}

impl Drop for HeavyWork {
    fn drop(&mut self) {
        HEAVY_WORK.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Somebody is waiting for a picture right now.
fn pictures_wanted() -> bool {
    [thumb_decode_limiter(), preview_decode_limiter()]
        .iter()
        .any(|l| *l.active.lock().unwrap_or_else(|e| e.into_inner()) > 0)
}

fn pause(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

/// Simple bounded-concurrency gate for image decoding. A fast scroll can make
/// the webview ask for dozens of thumbnails at once; without a cap they spawn
/// unbounded blocking tasks and compete with the UI and each other. Previews
/// (the viewer) have their own smaller pool so opening a photo does not queue
/// behind a screen full of thumbnails.
struct DecodeLimiter {
    active: Mutex<usize>,
    cv: Condvar,
    limit: usize,
}

impl DecodeLimiter {
    fn new(limit: usize) -> Self {
        Self {
            active: Mutex::new(0),
            cv: Condvar::new(),
            limit: limit.max(1),
        }
    }
}

struct DecodePermit(&'static DecodeLimiter);

impl Drop for DecodePermit {
    fn drop(&mut self) {
        let mut active = self.0.active.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        self.0.cv.notify_one();
    }
}

fn acquire_decode(limiter: &'static DecodeLimiter) -> DecodePermit {
    let mut active = limiter.active.lock().unwrap_or_else(|e| e.into_inner());
    while *active >= limiter.limit {
        active = limiter.cv.wait(active).unwrap_or_else(|e| e.into_inner());
    }
    *active += 1;
    DecodePermit(limiter)
}

fn thumb_decode_limiter() -> &'static DecodeLimiter {
    static LIMITER: OnceLock<DecodeLimiter> = OnceLock::new();
    LIMITER.get_or_init(|| {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        DecodeLimiter::new(cores.saturating_sub(1).clamp(2, 4))
    })
}

fn preview_decode_limiter() -> &'static DecodeLimiter {
    static LIMITER: OnceLock<DecodeLimiter> = OnceLock::new();
    LIMITER.get_or_init(|| DecodeLimiter::new(2))
}

type Shared = Arc<Mutex<ServiceState>>;

/// Run a closure against the service on the blocking thread pool so slow work
/// (copying, hashing, indexing, thumbnail generation) never freezes the window.
async fn run_blocking<T, F>(state: &State<'_, Shared>, f: F) -> Result<T, WireError>
where
    T: Send + 'static,
    F: FnOnce(&mut AppService) -> CoreResult<T> + Send + 'static,
{
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = shared
            .lock()
            .map_err(|_| WireError::from(CoreError::Other("internal lock poisoned".into())))?;
        f(&mut guard.svc).map_err(WireError::from)
    })
    .await
    .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

/// Like [`run_blocking`], for work on many files (searching, hashing,
/// deleting): it gets its own service, so the shared lock is only held briefly.
async fn run_on_worker<T, F>(state: &State<'_, Shared>, f: F) -> Result<T, WireError>
where
    T: Send + 'static,
    F: FnOnce(&mut AppService) -> CoreResult<T> + Send + 'static,
{
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut worker = {
            let guard = shared
                .lock()
                .map_err(|_| WireError::from(CoreError::Other("internal lock poisoned".into())))?;
            let store = Store::open(&guard.db_path).map_err(WireError::from)?;
            guard.svc.worker(store)
        };
        let _busy = HeavyWork::start();
        f(&mut worker).map_err(WireError::from)
    })
    .await
    .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

fn data_url(bytes: Vec<u8>, mime: &str) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:{mime};base64,{b64}")
}

// ---------------------------------------------------------------------------
// Volumes, overview, library
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
async fn app_overview(state: State<'_, Shared>) -> Result<LibraryOverview, WireError> {
    run_blocking(&state, |s| s.overview()).await
}

#[tauri::command(rename_all = "snake_case")]
async fn refresh_volumes(state: State<'_, Shared>) -> Result<Vec<ConnectedVolume>, WireError> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || look_at_drives(&shared))
        .await
        .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

/// Which drives are connected. A drive that is asleep or busy can take seconds
/// to answer, so nothing else waits for it.
fn look_at_drives(shared: &Shared) -> Result<Vec<ConnectedVolume>, WireError> {
    let locked = || {
        shared
            .lock()
            .map_err(|_| WireError::from(CoreError::Other("internal lock poisoned".into())))
    };
    let (lister, ejects) = locked()?.svc.volume_lister();
    let mounted = lister.list().map_err(WireError::from)?;
    let found = locked()?.svc.apply_volumes(mounted, ejects);
    found.map_err(WireError::from)
}

#[tauri::command(rename_all = "snake_case")]
async fn library(
    state: State<'_, Shared>,
    filter: PhotoFilter,
) -> Result<Vec<LibraryItem>, WireError> {
    run_blocking(&state, move |s| s.library(&filter)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn viewer_context(
    state: State<'_, Shared>,
    filter: PhotoFilter,
    limit: Option<i64>,
    around: Option<i64>,
) -> Result<Vec<i64>, WireError> {
    run_blocking(&state, move |s| {
        let limit = limit.unwrap_or(2000);
        match around {
            Some(id) => s.viewer_window(&filter, id, limit.max(1) as usize),
            None => s.viewer_context(&filter, limit),
        }
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn library_by_ids(
    state: State<'_, Shared>,
    ids: Vec<i64>,
) -> Result<Vec<LibraryItem>, WireError> {
    run_blocking(&state, move |s| s.library_by_ids(&ids)).await
}

/// Drives that contain indexed photos (folder browser root).
#[tauri::command(rename_all = "snake_case")]
async fn folder_drives(state: State<'_, Shared>) -> Result<Vec<FolderDrive>, WireError> {
    run_blocking(&state, |s| s.folder_drives()).await
}

/// One level of the indexed folder tree for a drive (folder browser).
#[tauri::command(rename_all = "snake_case")]
async fn folder_listing(
    state: State<'_, Shared>,
    volume_id: String,
    rel_path: Option<String>,
) -> Result<FolderListing, WireError> {
    run_blocking(&state, move |s| {
        s.folder_listing(&volume_id, rel_path.as_deref())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn albums(state: State<'_, Shared>) -> Result<Vec<Album>, WireError> {
    run_blocking(&state, |s| s.list_albums()).await
}

#[tauri::command(rename_all = "snake_case")]
async fn create_album(
    state: State<'_, Shared>,
    name: String,
    origin: Option<String>,
) -> Result<Album, WireError> {
    run_blocking(&state, move |s| {
        s.create_album(&name, origin.as_deref().unwrap_or("client"))
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn find_similar_album(
    state: State<'_, Shared>,
    name: String,
) -> Result<Option<Album>, WireError> {
    run_blocking(&state, move |s| s.find_similar_album(&name)).await
}

/// Count/index one drive. Emits `scan-progress` events (`{ volume_id, photos_seen }`)
/// while walking so the Settings screen can show live progress.
///
/// The scan runs on its own SQLite connection (WAL) and does **not** hold the
/// shared service lock, so browsing, thumbnails, previews and drive polling
/// stay responsive while a large card/HDD is being indexed.
#[tauri::command(rename_all = "snake_case")]
async fn scan_volume(
    app: tauri::AppHandle,
    state: State<'_, Shared>,
    volume_id: String,
) -> Result<ScanStats, WireError> {
    let shared = state.inner().clone();
    let (db_path, root, roots) = {
        let guard = shared
            .lock()
            .map_err(|_| WireError::from(CoreError::Other("internal lock poisoned".into())))?;
        let (root, roots) = guard.svc.scan_inputs(&volume_id).map_err(WireError::from)?;
        (guard.db_path.clone(), root, roots)
    };
    let event_volume = volume_id.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<ScanStats, WireError> {
        let _busy = HeavyWork::start();
        let _scanning = Scanning::start(&volume_id);
        let mut store = Store::open(&db_path).map_err(WireError::from)?;
        let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
        AppService::scan_volume_detached(
            &mut store,
            &volume_id,
            &root,
            &roots,
            &mut |seen, _path| {
                // Saving photos comes first: both use the same drive.
                while HOLD_SCAN.load(Ordering::Relaxed) {
                    pause(200);
                }
                // So do pictures somebody is looking at, but not for ever.
                for _ in 0..25 {
                    if !pictures_wanted() {
                        break;
                    }
                    pause(20);
                }
                // At most ~4 UI updates per second; the count is still logged
                // and the final result is returned by the command.
                if last_emit.elapsed() < std::time::Duration::from_millis(250) {
                    return;
                }
                last_emit = std::time::Instant::now();
                let _ = app.emit(
                    "scan-progress",
                    serde_json::json!({ "volume_id": event_volume, "photos_seen": seen }),
                );
            },
        )
        .map_err(WireError::from)
    })
    .await
    .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

/// Top-level folders on a drive that contain photos (legacy).
#[tauri::command(rename_all = "snake_case")]
async fn photo_folders(
    state: State<'_, Shared>,
    volume_id: String,
) -> Result<Vec<kiekbuddy_core::service::FolderInfo>, WireError> {
    run_blocking(&state, move |s| s.photo_folders(&volume_id)).await
}

/// Immediate subfolders of `rel_path` on a drive (folder browser in Locations).
#[tauri::command(rename_all = "snake_case")]
async fn browse_folders(
    state: State<'_, Shared>,
    volume_id: String,
    rel_path: Option<String>,
) -> Result<Vec<kiekbuddy_core::service::FolderNode>, WireError> {
    run_blocking(&state, move |s| {
        s.browse_folders(&volume_id, rel_path.as_deref())
    })
    .await
}

struct ImageResult {
    data_url: String,
    /// `(photo_id, thumb_state, cache_bytes_written)` when a cached image was generated.
    state: Option<(i64, &'static str, u64)>,
}

/// Read/decode/encode an image plan on the blocking pool. The service lock is
/// not held here, so several thumbnails/previews can be generated in parallel.
async fn resolve_image_plan(plan: ImagePlan) -> Result<ImageResult, WireError> {
    tauri::async_runtime::spawn_blocking(move || -> Result<ImageResult, WireError> {
        match plan {
            ImagePlan::Read { path, mime } => {
                let bytes = std::fs::read(&path).map_err(CoreError::Io)?;
                Ok(ImageResult {
                    data_url: data_url(bytes, mime),
                    state: None,
                })
            }
            ImagePlan::Generate(gen) => {
                let limiter = if gen.size > THUMB_SIZE {
                    preview_decode_limiter()
                } else {
                    thumb_decode_limiter()
                };
                let _permit = acquire_decode(limiter);
                let (result, state, wrote) = kiekbuddy_core::service::run_image_generation(&gen);
                let bytes = result?;
                Ok(ImageResult {
                    data_url: data_url(bytes, "image/jpeg"),
                    state: gen.photo_id.map(|id| (id, state, wrote)),
                })
            }
        }
    })
    .await
    .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

/// Look an image up under the service lock, then do the rest without it: a busy
/// drive must not hold up everything else.
async fn with_source<T, F, G>(state: &State<'_, Shared>, find: F, then: G) -> Result<T, WireError>
where
    T: Send + 'static,
    F: FnOnce(&AppService) -> CoreResult<ImageSource> + Send + 'static,
    G: FnOnce(ImageSource) -> CoreResult<T> + Send + 'static,
{
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<T, WireError> {
        let source = {
            let guard = shared
                .lock()
                .map_err(|_| WireError::from(CoreError::Other("internal lock poisoned".into())))?;
            find(&guard.svc).map_err(WireError::from)?
        };
        then(source).map_err(WireError::from)
    })
    .await
    .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

#[derive(serde::Serialize)]
struct QuickImage {
    data_url: String,
    /// This already is the real thumbnail.
    ready: bool,
}

/// A first picture for a tile: a library photo (`photo_id`) or one on a card.
/// `None` when there is nothing quicker than the thumbnail itself.
#[tauri::command(rename_all = "snake_case")]
async fn quick_thumb(
    state: State<'_, Shared>,
    photo_id: Option<i64>,
    volume_id: Option<String>,
    rel_path: Option<String>,
) -> Result<Option<QuickImage>, WireError> {
    let found = with_source(
        &state,
        move |s| match photo_id {
            Some(id) => s.photo_source(id),
            None => s.card_source(
                &volume_id.unwrap_or_default(),
                &rel_path.unwrap_or_default(),
            ),
        },
        |source| source.quick(),
    )
    .await?;
    Ok(found.map(|q| QuickImage {
        data_url: data_url(q.jpeg, "image/jpeg"),
        ready: q.ready,
    }))
}

/// Make missing thumbnails while nothing else is going on. Returns at once
/// when that is already happening; it then looks once more at the end.
#[tauri::command(rename_all = "snake_case")]
async fn prepare_thumbs(state: State<'_, Shared>) -> Result<(), WireError> {
    PREPARE_AGAIN.store(true, Ordering::SeqCst);
    if PREPARING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    PREPARE_STOP.store(false, Ordering::SeqCst);
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        struct Done;
        impl Drop for Done {
            fn drop(&mut self) {
                PREPARING.store(false, Ordering::SeqCst);
            }
        }
        let _done = Done;
        while PREPARE_AGAIN.swap(false, Ordering::SeqCst) {
            let worker = {
                let guard = shared.lock().map_err(|_| {
                    WireError::from(CoreError::Other("internal lock poisoned".into()))
                })?;
                let store = Store::open(&guard.db_path).map_err(WireError::from)?;
                guard.svc.worker(store)
            };
            worker
                .prepare_thumbs(&mut || {
                    pause(10);
                    while !PREPARE_STOP.load(Ordering::SeqCst)
                        && (HOLD_SCAN.load(Ordering::Relaxed)
                            || HEAVY_WORK.load(Ordering::SeqCst) > 0
                            || pictures_wanted())
                    {
                        pause(200);
                    }
                    !PREPARE_STOP.load(Ordering::SeqCst)
                })
                .map_err(WireError::from)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

#[tauri::command(rename_all = "snake_case")]
async fn photo_image(
    state: State<'_, Shared>,
    photo_id: i64,
    tier: String,
) -> Result<String, WireError> {
    let plan = with_source(
        &state,
        move |s| s.photo_source(photo_id),
        move |source| source.plan(&tier),
    )
    .await?;
    let resolved = resolve_image_plan(plan).await?;
    if let Some((id, thumb_state, wrote)) = resolved.state {
        let shared = state.inner().clone();
        // Cache bookkeeping is best effort and must not delay the image.
        let _ = tauri::async_runtime::spawn_blocking(move || {
            if let Ok(guard) = shared.lock() {
                guard.svc.record_image_result(id, thumb_state, wrote);
            }
        });
    }
    Ok(resolved.data_url)
}

/// 320 px JPEG thumbnail (data URL) of a photo on an inserted card.
#[tauri::command(rename_all = "snake_case")]
async fn card_thumb(
    state: State<'_, Shared>,
    volume_id: String,
    rel_path: String,
) -> Result<String, WireError> {
    let plan = with_source(
        &state,
        move |s| s.card_source(&volume_id, &rel_path),
        |source| source.plan("thumb"),
    )
    .await?;
    Ok(resolve_image_plan(plan).await?.data_url)
}

#[tauri::command(rename_all = "snake_case")]
async fn card_photo(
    state: State<'_, Shared>,
    volume_id: String,
    rel_path: String,
) -> Result<String, WireError> {
    let mime = match std::path::Path::new(&rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("heic") | Some("heif") => "image/heic",
        _ => "image/jpeg",
    };
    let bytes = run_blocking(&state, move |s| s.card_photo_bytes(&volume_id, &rel_path)).await?;
    Ok(data_url(bytes, mime))
}

// ---------------------------------------------------------------------------
// Ingest
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
async fn cleanup_scan(
    state: State<'_, Shared>,
    volume_id: String,
) -> Result<Vec<CleanupPhoto>, WireError> {
    run_on_worker(&state, move |s| s.cleanup_scan(&volume_id)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn cleanup_verify(
    state: State<'_, Shared>,
    volume_id: String,
    rel_paths: Vec<String>,
) -> Result<Vec<CleanupCheck>, WireError> {
    run_on_worker(&state, move |s| s.cleanup_verify(&volume_id, &rel_paths)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn cleanup_remove(
    state: State<'_, Shared>,
    volume_id: String,
    rel_paths: Vec<String>,
) -> Result<CleanupReport, WireError> {
    run_on_worker(&state, move |s| s.cleanup_remove(&volume_id, &rel_paths)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn task_progress(state: State<'_, Shared>) -> Result<(usize, usize), WireError> {
    run_blocking(&state, |s| Ok(s.task.counts())).await
}

#[tauri::command(rename_all = "snake_case")]
async fn task_stop(state: State<'_, Shared>) -> Result<(), WireError> {
    run_blocking(&state, |s| {
        s.task.stop();
        Ok(())
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn has_bin(state: State<'_, Shared>, volume_id: String) -> Result<bool, WireError> {
    run_blocking(&state, move |s| s.has_bin(&volume_id)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn delete_overview(
    state: State<'_, Shared>,
    volume_id: String,
) -> Result<DeleteOverview, WireError> {
    run_on_worker(&state, move |s| s.delete_overview(&volume_id)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn delete_files(
    state: State<'_, Shared>,
    volume_id: String,
    rel_paths: Vec<String>,
    permanent: bool,
) -> Result<DeleteReport, WireError> {
    run_on_worker(&state, move |s| {
        s.delete_files(&volume_id, &rel_paths, permanent)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn restore_deleted(
    state: State<'_, Shared>,
    volume_id: String,
    rel_paths: Vec<String>,
) -> Result<Vec<String>, WireError> {
    run_on_worker(&state, move |s| s.restore_deleted(&volume_id, &rel_paths)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn duplicates_scan(
    state: State<'_, Shared>,
    volume_id: String,
) -> Result<Vec<DuplicateGroup>, WireError> {
    run_on_worker(&state, move |s| s.duplicates_scan(&volume_id)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn duplicates_rename(
    state: State<'_, Shared>,
    volume_id: String,
    rel_path: String,
    new_name: String,
    group: Vec<String>,
) -> Result<String, WireError> {
    run_on_worker(&state, move |s| {
        s.duplicates_rename(&volume_id, &rel_path, &new_name, &group)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn duplicates_remove(
    state: State<'_, Shared>,
    volume_id: String,
    keep_rel: String,
    remove_rels: Vec<String>,
    permanent: bool,
) -> Result<CleanupReport, WireError> {
    run_on_worker(&state, move |s| {
        s.duplicates_remove(&volume_id, &keep_rel, &remove_rels, permanent)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn card_scan(state: State<'_, Shared>, volume_id: String) -> Result<CardScan, WireError> {
    run_on_worker(&state, move |s| s.scan_card(&volume_id)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn card_count(state: State<'_, Shared>, volume_id: String) -> Result<CardCount, WireError> {
    run_on_worker(&state, move |s| s.count_card(&volume_id)).await
}

#[tauri::command(rename_all = "snake_case")]
fn hold_scan(on: bool) {
    HOLD_SCAN.store(on, Ordering::Relaxed);
}

#[tauri::command(rename_all = "snake_case")]
async fn plan_ingest(
    state: State<'_, Shared>,
    volume_id: String,
    selected: Option<Vec<String>>,
    album_id: Option<i64>,
    destination_volume_id: Option<String>,
    destination_folder: Option<String>,
) -> Result<IngestPlan, WireError> {
    run_on_worker(&state, move |s| {
        s.plan_ingest_to_folder(
            &volume_id,
            selected.as_deref(),
            album_id,
            destination_volume_id.as_deref(),
            destination_folder.as_deref(),
        )
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn start_ingest(
    state: State<'_, Shared>,
    volume_id: String,
    selected: Option<Vec<String>>,
    album_id: Option<i64>,
    destination_volume_id: Option<String>,
    keep_duplicates: Vec<String>,
    destination_folder: Option<String>,
) -> Result<Job, WireError> {
    run_on_worker(&state, move |s| {
        s.start_ingest_to_folder(
            &volume_id,
            selected.as_deref(),
            album_id,
            destination_volume_id.as_deref(),
            destination_folder.as_deref(),
            &keep_duplicates,
        )
    })
    .await
}

/// Run/resume an ingest job on its own SQLite connection so writing hundreds
/// or thousands of photos to disk never holds the service lock. Progress
/// polling (`job_progress`) and browsing remain responsive during the copy.
#[tauri::command(rename_all = "snake_case")]
async fn run_job(state: State<'_, Shared>, job_id: String) -> Result<RunOutcome, WireError> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<RunOutcome, WireError> {
        // Copy only to drives that are connected right now.
        look_at_drives(&shared)?;
        let (db_path, roots) = {
            let guard = shared
                .lock()
                .map_err(|_| WireError::from(CoreError::Other("internal lock poisoned".into())))?;
            (guard.db_path.clone(), guard.svc.volume_roots())
        };
        let _busy = HeavyWork::start();
        let store = Store::open(&db_path).map_err(WireError::from)?;
        let out = AppService::run_job_detached(&store, &job_id, &roots).map_err(WireError::from)?;
        if let Ok(mut guard) = shared.lock() {
            guard.svc.note_job_outcome(&job_id, &out);
        }
        Ok(out)
    })
    .await
    .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

#[tauri::command(rename_all = "snake_case")]
async fn unfinished_job(state: State<'_, Shared>) -> Result<Option<UnfinishedJob>, WireError> {
    run_blocking(&state, move |s| s.unfinished_job()).await
}

#[tauri::command(rename_all = "snake_case")]
async fn abandon_job(state: State<'_, Shared>, job_id: String) -> Result<(), WireError> {
    run_blocking(&state, move |s| s.abandon_job(&job_id)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn job_view(state: State<'_, Shared>, job_id: String) -> Result<JobView, WireError> {
    run_blocking(&state, move |s| s.job_view(&job_id)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn job_progress(state: State<'_, Shared>, job_id: String) -> Result<JobProgress, WireError> {
    run_blocking(&state, move |s| s.job_progress(&job_id)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn undo_job(state: State<'_, Shared>, job_id: String) -> Result<UndoReport, WireError> {
    let shared = state.inner().clone();
    let (db_path, roots) = {
        let guard = shared
            .lock()
            .map_err(|_| WireError::from(CoreError::Other("internal lock poisoned".into())))?;
        (guard.db_path.clone(), guard.svc.volume_roots())
    };
    tauri::async_runtime::spawn_blocking(move || -> Result<UndoReport, WireError> {
        let store = Store::open(&db_path).map_err(WireError::from)?;
        let report =
            AppService::undo_job_detached(&store, &job_id, &roots).map_err(WireError::from)?;
        AppService::log_undo_outcome(&job_id, &report);
        Ok(report)
    })
    .await
    .map_err(|e| WireError::from(CoreError::Other(format!("background task failed: {e}"))))?
}

#[tauri::command(rename_all = "snake_case")]
async fn recent_jobs(state: State<'_, Shared>, limit: Option<i64>) -> Result<Vec<Job>, WireError> {
    run_blocking(&state, move |s| s.recent_jobs(limit.unwrap_or(20))).await
}

#[tauri::command(rename_all = "snake_case")]
async fn eject_volume(state: State<'_, Shared>, volume_id: String) -> Result<(), WireError> {
    // Windows refuses to eject a drive that is being read.
    let ejecting = volume_id.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        PREPARE_STOP.store(true, Ordering::SeqCst);
        for _ in 0..50 {
            let scanning = SCANNING.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if !PREPARING.load(Ordering::SeqCst) && scanning.as_deref() != Some(&ejecting) {
                break;
            }
            pause(100);
        }
    })
    .await;
    run_blocking(&state, move |s| s.eject_volume(&volume_id)).await
}

// ---------------------------------------------------------------------------
// Settings / PIN / history
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
async fn settings(state: State<'_, Shared>) -> Result<Settings, WireError> {
    run_blocking(&state, |s| s.settings()).await
}

#[tauri::command(rename_all = "snake_case")]
async fn save_settings(
    state: State<'_, Shared>,
    settings: Settings,
) -> Result<Settings, WireError> {
    run_blocking(&state, move |s| s.save_settings(&settings)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn pin_is_set(state: State<'_, Shared>) -> Result<bool, WireError> {
    run_blocking(&state, |s| s.pin_is_set()).await
}

#[tauri::command(rename_all = "snake_case")]
async fn verify_pin(state: State<'_, Shared>, pin: String) -> Result<(), WireError> {
    run_blocking(&state, move |s| s.verify_pin(&pin)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn set_pin(
    state: State<'_, Shared>,
    current: Option<String>,
    new_pin: String,
) -> Result<(), WireError> {
    run_blocking(&state, move |s| s.set_pin(current.as_deref(), &new_pin)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn events(state: State<'_, Shared>, limit: Option<i64>) -> Result<Vec<Event>, WireError> {
    run_blocking(&state, move |s| s.events(limit.unwrap_or(50))).await
}

#[tauri::command(rename_all = "snake_case")]
async fn add_note_event(
    state: State<'_, Shared>,
    event_type: String,
    payload: String,
) -> Result<(), WireError> {
    run_blocking(&state, move |s| s.add_note_event(&event_type, &payload)).await
}

// ---------------------------------------------------------------------------
// Questions for the administrator
// ---------------------------------------------------------------------------

#[tauri::command(rename_all = "snake_case")]
async fn ask_question(
    state: State<'_, Shared>,
    text: String,
    context: Option<String>,
) -> Result<kiekbuddy_core::db::Question, WireError> {
    run_blocking(&state, move |s| s.ask_question(&text, context.as_deref())).await
}

#[tauri::command(rename_all = "snake_case")]
async fn questions(
    state: State<'_, Shared>,
    include_resolved: Option<bool>,
) -> Result<Vec<kiekbuddy_core::db::Question>, WireError> {
    run_blocking(&state, move |s| {
        s.questions(include_resolved.unwrap_or(false))
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn resolve_question(
    state: State<'_, Shared>,
    id: i64,
    answer: Option<String>,
) -> Result<(), WireError> {
    run_blocking(&state, move |s| s.resolve_question(id, answer.as_deref())).await
}

// ---------------------------------------------------------------------------
// Drives and plan
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct InventorySlot {
    drive_key: String,
    letter: String,
}

#[tauri::command(rename_all = "snake_case")]
async fn propose_plan_from_inventory(
    state: State<'_, Shared>,
    inventory_json: String,
    slots: Vec<InventorySlot>,
) -> Result<PlanProposal, WireError> {
    let pairs: Vec<(String, String)> = slots.into_iter().map(|s| (s.drive_key, s.letter)).collect();
    run_blocking(&state, move |s| {
        s.propose_plan_from_inventory(&inventory_json, &pairs)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn propose_plan(
    state: State<'_, Shared>,
    years: Vec<YearSize>,
    drives: Vec<DriveCapacity>,
) -> Result<PlanProposal, WireError> {
    run_blocking(&state, move |s| Ok(s.propose_plan(&years, &drives))).await
}

#[tauri::command(rename_all = "snake_case")]
async fn save_plan_proposal(
    state: State<'_, Shared>,
    proposal: PlanProposal,
) -> Result<Plan, WireError> {
    run_blocking(&state, move |s| s.save_plan_proposal(&proposal)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn approve_plan(
    state: State<'_, Shared>,
    plan_id: i64,
    bindings: Vec<(String, Option<String>, Option<String>)>,
) -> Result<(), WireError> {
    run_blocking(&state, move |s| s.approve_plan(plan_id, &bindings)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn update_drive(
    state: State<'_, Shared>,
    key: String,
    display_name: String,
    active: bool,
) -> Result<(), WireError> {
    run_blocking(&state, move |s| s.update_drive(&key, &display_name, active)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn bind_drive(
    state: State<'_, Shared>,
    key: String,
    volume_id: Option<String>,
    physical_label: Option<String>,
) -> Result<(), WireError> {
    run_blocking(&state, move |s| {
        s.bind_drive(&key, volume_id.as_deref(), physical_label.as_deref())
    })
    .await
}

// ---------------------------------------------------------------------------
// Autostart (per-user Run key on Windows; no-op elsewhere)
// ---------------------------------------------------------------------------

/// Enable/disable starting Kiekbuddy at sign-in for the current user.
/// Uses `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (no admin needed).
#[tauri::command(rename_all = "snake_case")]
fn set_autostart(enabled: bool) -> Result<(), WireError> {
    kiekbuddy_core::logging::info(format!("setting autostart: {enabled}"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let status = if enabled {
            let exe = std::env::current_exe().map_err(|e| {
                WireError::from(CoreError::Other(format!("executable path not found: {e}")))
            })?;
            let value = format!("\"{}\"", exe.display());
            std::process::Command::new("reg")
                .args([
                    "add",
                    key,
                    "/v",
                    "Kiekbuddy",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &value,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
        } else {
            std::process::Command::new("reg")
                .args(["delete", key, "/v", "Kiekbuddy", "/f"])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
        };
        // The previous app name may have left its own Run value behind.
        let _ = std::process::Command::new("reg")
            .args(["delete", key, "/v", "Fotomap", "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        match status {
            Ok(s) if s.success() || !enabled => {}
            Ok(s) => {
                kiekbuddy_core::logging::warn(format!("autostart: reg exited with {s}"));
                return Err(WireError::from(CoreError::Other(
                    "Could not change the autostart setting.".to_string(),
                )));
            }
            Err(e) => {
                kiekbuddy_core::logging::warn(format!("autostart: could not start reg: {e}"));
                return Err(WireError::from(CoreError::Other(format!(
                    "Could not change the autostart setting: {e}"
                ))));
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        // XDG autostart entry (~/.config/autostart/nl.kiekbuddy.desktop), the
        // standard way on Fedora/GNOME/KDE.
        let config_dir = dirs::config_dir().ok_or_else(|| {
            WireError::from(CoreError::Other("config directory not found".into()))
        })?;
        let autostart_dir = config_dir.join("autostart");
        let desktop = autostart_dir.join("nl.kiekbuddy.desktop");
        if enabled {
            let exe = std::env::current_exe().map_err(|e| {
                WireError::from(CoreError::Other(format!("executable path not found: {e}")))
            })?;
            std::fs::create_dir_all(&autostart_dir)
                .map_err(|e| WireError::from(CoreError::Io(e)))?;
            let exec = exe
                .display()
                .to_string()
                .replace('\\', "\\\\")
                .replace('"', "\\\"");
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName=Kiekbuddy\nComment=Photos, safely kept\nExec=\"{exec}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
            );
            std::fs::write(&desktop, entry).map_err(|e| WireError::from(CoreError::Io(e)))?;
        } else if desktop.exists() {
            let _ = std::fs::remove_file(&desktop);
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = enabled;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Diagnostics: local log file (worker troubleshooting)
// ---------------------------------------------------------------------------

/// Last lines of the local log file (`%LOCALAPPDATA%\Kiekbuddy\logs\kiekbuddy.log`).
#[tauri::command(rename_all = "snake_case")]
fn log_tail(lines: Option<u32>) -> String {
    kiekbuddy_core::logging::tail(lines.unwrap_or(200) as usize, 60_000)
}

/// Full path of the local log file, for the worker.
#[tauri::command(rename_all = "snake_case")]
fn log_path() -> Option<String> {
    kiekbuddy_core::logging::log_path().map(|p| p.to_string_lossy().to_string())
}

/// Open a library photo or video in the system's default app. Used as a
/// fallback for formats the webview cannot display (e.g. HEVC/ProRes .mov,
/// RAW without preview, HEIC). Only files already in the index are allowed.
#[tauri::command(rename_all = "snake_case")]
async fn open_photo_external(state: State<'_, Shared>, photo_id: i64) -> Result<(), WireError> {
    let path = run_blocking(&state, move |s| s.photo_file_path(photo_id)).await?;
    open_path_with_default_app(&path)
}

/// Show a photo's folder in the file manager; on Windows with the photo selected.
#[tauri::command(rename_all = "snake_case")]
async fn show_in_folder(state: State<'_, Shared>, photo_id: i64) -> Result<(), WireError> {
    let path = run_blocking(&state, move |s| s.photo_file_path(photo_id)).await?;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Explorer wants the quotes after the comma; names cannot contain quotes.
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
            .map(|_| ())
            .map_err(|e| WireError::from(CoreError::Io(e)))
    }
    #[cfg(not(target_os = "windows"))]
    {
        open_path_with_default_app(path.parent().unwrap_or(&path))
    }
}

/// The user's Pictures folder, as a place that can be added to the library.
#[tauri::command(rename_all = "snake_case")]
async fn pictures_folder(
    app: tauri::AppHandle,
    state: State<'_, Shared>,
) -> Result<Option<(String, String)>, WireError> {
    let Ok(folder) = app.path().picture_dir() else {
        return Ok(None);
    };
    run_blocking(&state, move |s| Ok(s.locate_folder(&folder))).await
}

/// Open a file with its default app. No command shell is involved, so
/// characters such as `&` in a file name are just part of the name.
#[cfg(target_os = "windows")]
fn shell_open(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    const SW_SHOWNORMAL: i32 = 1;
    // SAFETY: `wide` is nul-terminated and outlives the call; the rest is null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values up to 32 are error codes.
    if result > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

fn open_path_with_default_app(path: &std::path::Path) -> Result<(), WireError> {
    #[cfg(target_os = "windows")]
    let spawned = shell_open(path);
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open").arg(path).spawn();
    spawned
        .map(|_| ())
        .map_err(|e| WireError::from(CoreError::Other(format!("could not open file: {e}"))))
}

// ---------------------------------------------------------------------------
// External links (map viewer)
// ---------------------------------------------------------------------------

/// Open a map link in the system browser / Windows Maps. Only the two link
/// shapes Kiekbuddy itself builds are allowed; nothing else is opened.
#[tauri::command(rename_all = "snake_case")]
fn open_external(url: String) -> Result<(), WireError> {
    let allowed = url.starts_with("https://www.openstreetmap.org/?mlat=")
        || url.starts_with("bingmaps:?cp=")
        || url.starts_with("mailto:");
    if !allowed {
        return Err(WireError::from(CoreError::InvalidInput(
            "deze link mag niet worden geopend".to_string(),
        )));
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url.as_str()])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// In-app updates (Tauri updater plugin; endpoint + public key live in
// tauri.conf.json and point at the GitHub release's latest.json)
// ---------------------------------------------------------------------------

#[derive(serde::Serialize)]
struct UpdateInfo {
    version: String,
    current_version: String,
    notes: Option<String>,
    date: Option<String>,
    /// Whether this build can install the update itself: always on Windows;
    /// on Linux only the AppImage build can (RPM/deb packages are updated by
    /// downloading the new package).
    installable: bool,
}

/// True when the running build can replace itself: Windows (NSIS per-user) and
/// Linux AppImages; an RPM/deb install must be updated from a new package.
fn can_self_update() -> bool {
    if cfg!(windows) {
        true
    } else if cfg!(target_os = "linux") {
        // AppImage updates replace the user-owned file directly. RPM/DEB
        // package builds use Tauri's updater integration with pkexec/`rpm -U`
        // or `dpkg -i` (graphical administrator prompt).
        std::env::var_os("APPIMAGE").is_some()
            || matches!(
                tauri::utils::platform::bundle_type(),
                Some(tauri::utils::config::BundleType::Deb | tauri::utils::config::BundleType::Rpm)
            )
    } else {
        false
    }
}

fn updater_error(context: &str, e: impl std::fmt::Display) -> WireError {
    WireError::from(CoreError::Other(format!("{context}: {e}")))
}

/// Version of the running app (from Cargo/tauri config).
#[tauri::command(rename_all = "snake_case")]
fn app_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Ask the configured update endpoint whether a newer version exists.
#[tauri::command(rename_all = "snake_case")]
async fn check_update(app: tauri::AppHandle) -> Result<Option<UpdateInfo>, WireError> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app
        .updater()
        .map_err(|e| updater_error("updater unavailable", e))?;
    let update = match updater.check().await {
        Ok(found) => {
            if let Some(u) = &found {
                kiekbuddy_core::logging::info(format!(
                    "update check: version {} available (running {})",
                    u.version, u.current_version
                ));
            } else {
                kiekbuddy_core::logging::info("update check: up to date");
            }
            found
        }
        Err(e) => {
            kiekbuddy_core::logging::warn(format!("update check failed: {e}"));
            return Err(updater_error("update check failed", e));
        }
    };
    Ok(update.map(|u| UpdateInfo {
        version: u.version.clone(),
        current_version: u.current_version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
        installable: can_self_update(),
    }))
}

/// Download, verify the signature and install the newest version. On Windows
/// the app exits automatically when the installer starts; on other platforms
/// it restarts after installing. Emits `update-progress` events while
/// downloading (`{ downloaded, total }`, bytes).
#[tauri::command(rename_all = "snake_case")]
async fn install_update(app: tauri::AppHandle) -> Result<(), WireError> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app
        .updater()
        .map_err(|e| updater_error("updater unavailable", e))?;
    if !can_self_update() {
        return Err(WireError::from(CoreError::Other(
            "this Linux package cannot update itself; download the new RPM/deb from the releases page"
                .to_string(),
        )));
    }
    let Some(update) = updater
        .check()
        .await
        .map_err(|e| updater_error("update check failed", e))?
    else {
        return Ok(());
    };
    kiekbuddy_core::logging::info(format!("installing update {}", update.version));
    let progress_app = app.clone();
    let mut downloaded: u64 = 0;
    let mut last_emit: u64 = 0;
    update
        .download_and_install(
            move |chunk_len, content_len| {
                downloaded += chunk_len as u64;
                let total = content_len.filter(|t| *t > 0);
                let finished = total == Some(downloaded);
                if finished || downloaded - last_emit >= 256 * 1024 {
                    last_emit = downloaded;
                    let _ = progress_app.emit(
                        "update-progress",
                        serde_json::json!({ "downloaded": downloaded, "total": total }),
                    );
                }
            },
            || {
                kiekbuddy_core::logging::info("update downloaded and verified; starting installer");
            },
        )
        .await
        .map_err(|e| updater_error("update install failed", e))?;
    kiekbuddy_core::logging::info("update installed");
    #[cfg(not(windows))]
    app.restart();
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .setup(|app| {
            let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
            let data_dir = base.join("Kiekbuddy");
            let cache_dir = dirs::cache_dir()
                .unwrap_or_else(|| base.clone())
                .join("Kiekbuddy");
            kiekbuddy_core::migrate::migrate_legacy_data_dir(&data_dir);
            kiekbuddy_core::migrate::migrate_legacy_data_dir(&cache_dir);
            std::fs::create_dir_all(&data_dir)?;
            let log_dir = data_dir.join("logs");
            kiekbuddy_core::logging::init(&log_dir)?;
            kiekbuddy_core::logging::info(format!(
                "--- Kiekbuddy {} gestart ({} {}) ---",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ));
            kiekbuddy_core::logging::info(format!("data directory: {}", data_dir.display()));
            let panic_log_dir = log_dir.clone();
            std::panic::set_hook(Box::new(move |info| {
                let _ = std::fs::create_dir_all(&panic_log_dir);
                kiekbuddy_core::logging::error(format!("PANIC: {info}"));
                eprintln!("Kiekbuddy panic: {info}");
            }));
            let db_path = data_dir.join(kiekbuddy_core::DB_FILE_NAME);
            let store = Store::open(&db_path)?;
            let mut svc = AppService::new(store, kiekbuddy_platform::default_platform(), cache_dir);
            let _ = svc.ensure_default_drives();
            let _ = svc.refresh_volumes();
            app.manage(Arc::new(Mutex::new(ServiceState { svc, db_path })));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_overview,
            refresh_volumes,
            library,
            library_by_ids,
            viewer_context,
            folder_drives,
            folder_listing,
            albums,
            create_album,
            find_similar_album,
            scan_volume,
            photo_folders,
            browse_folders,
            photo_image,
            card_photo,
            card_thumb,
            quick_thumb,
            prepare_thumbs,
            card_scan,
            card_count,
            hold_scan,
            cleanup_scan,
            cleanup_verify,
            cleanup_remove,
            duplicates_scan,
            duplicates_remove,
            duplicates_rename,
            plan_ingest,
            start_ingest,
            run_job,
            unfinished_job,
            abandon_job,
            task_progress,
            task_stop,
            has_bin,
            delete_overview,
            delete_files,
            restore_deleted,
            job_view,
            job_progress,
            undo_job,
            recent_jobs,
            eject_volume,
            settings,
            save_settings,
            pin_is_set,
            verify_pin,
            set_pin,
            events,
            add_note_event,
            ask_question,
            questions,
            resolve_question,
            propose_plan_from_inventory,
            propose_plan,
            save_plan_proposal,
            approve_plan,
            update_drive,
            bind_drive,
            set_autostart,
            log_tail,
            log_path,
            open_external,
            open_photo_external,
            show_in_folder,
            pictures_folder,
            app_version,
            check_update,
            install_update,
        ])
        .run(tauri::generate_context!())
        .expect("Fout bij het starten van Kiekbuddy");
}
