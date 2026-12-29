//! Read-only, in-place indexing of one volume (PC drive, external drive or card).
//!
//! Indexing never moves, renames or deletes anything. For every photo file it
//! stores the relative path, size, mtime, capture date (EXIF, never guessed),
//! GPS coordinates (if present) and quick hash. Photos that disappeared from a
//! *connected* volume during a complete rescan are flagged `missing`; photos
//! on disconnected volumes are left untouched.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use std::time::{Duration, Instant};

use walkdir::{DirEntry, WalkDir};

use crate::dates::now_utc_iso;
use crate::db::Store;
use crate::exif;
use crate::hashing;
use crate::pathing;
use crate::{CoreError, CoreResult};

const SKIP_ANY: &[&str] = &["system volume information"];
const SKIP_ON_SYSTEM_VOLUME: &[&str] = &[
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

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ScanStats {
    pub photos_seen: usize,
    /// Not in the index before, or gone and now back.
    #[serde(default)]
    pub photos_new: usize,
    /// Files whose size + mtime were unchanged: nothing is read or written.
    #[serde(default)]
    pub photos_unchanged: usize,
    pub photos_inserted_or_updated: usize,
    pub missing_marked: usize,
    pub unknown_date: usize,
    pub with_gps: usize,
    pub by_year: BTreeMap<i32, usize>,
    pub errors: Vec<String>,
    pub skipped_locked_dirs: usize,
}

/// Folders programs keep for themselves: hidden ones (`.cache`), `node_modules`
/// and a Windows user's `AppData`. Their pictures are not anybody's photos.
pub(crate) fn is_app_folder(path: &std::path::Path) -> bool {
    let Some(name) = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
    else {
        return false;
    };
    let in_user_folder = || {
        path.parent()
            .and_then(|user| user.parent())
            .and_then(|users| users.file_name())
            .is_some_and(|n| n.eq_ignore_ascii_case("users"))
    };
    name.starts_with('.') || name == "node_modules" || (name == "appdata" && in_user_folder())
}

fn is_skipped_dir(entry: &DirEntry, is_system: bool) -> bool {
    if entry.depth() == 0 || !entry.file_type().is_dir() {
        return false;
    }
    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
    // ~/.local/share/Trash
    if name == "trash"
        && entry
            .path()
            .parent()
            .is_some_and(|p| p.ends_with(".local/share"))
    {
        return true;
    }
    if SKIP_ANY.contains(&name.as_str()) || pathing::is_bin_dir(&name) {
        return true;
    }
    if is_app_folder(entry.path()) {
        return true;
    }
    if is_system && entry.depth() == 1 && SKIP_ON_SYSTEM_VOLUME.contains(&name.as_str()) {
        return true;
    }
    false
}

pub(crate) fn mtime_ns(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

/// Scan `root` for photos and upsert them into the index under `volume_id`.
///
/// `progress(photos_seen, current_path)` is called for every file, never while
/// the database is locked, so the caller may pause the scan in it.
pub fn scan_volume(
    store: &mut Store,
    volume_id: &str,
    root: &Path,
    progress: &mut dyn FnMut(usize, &Path),
) -> CoreResult<ScanStats> {
    scan_volume_in_roots(store, volume_id, root, &[], progress)
}

/// Scan one volume, optionally limited to `rel_roots` (folder paths relative to
/// the volume root, e.g. `["Afbeeldingen", "Foto's"]`). An empty slice scans the
/// whole volume. Photos outside the scanned folders are never marked missing.
pub fn scan_volume_in_roots(
    store: &mut Store,
    volume_id: &str,
    root: &Path,
    rel_roots: &[String],
    progress: &mut dyn FnMut(usize, &Path),
) -> CoreResult<ScanStats> {
    if !root.is_dir() {
        return Err(CoreError::NotFound(format!(
            "volume root is not reachable: {}",
            root.display()
        )));
    }
    let scan_started = now_utc_iso();
    let is_system = root
        .join("Windows")
        .join("System32")
        .join("kernel32.dll")
        .exists();

    // Which folders to walk: whole volume, or only the worker-selected ones.
    let starts: Vec<PathBuf> = if rel_roots.is_empty() {
        vec![root.to_path_buf()]
    } else {
        rel_roots
            .iter()
            .filter_map(|r| pathing::safe_join_rel(root, r))
            .filter(|p| p.is_dir())
            .collect()
    };
    // Chosen folders that were all removed: their photos are gone too. An empty
    // drive is more likely not mounted properly.
    if starts.is_empty() && std::fs::read_dir(root)?.next().is_none() {
        return Err(CoreError::NotFound(
            "none of the selected folders exist (yet) on this drive".to_string(),
        ));
    }

    let mut stats = ScanStats::default();
    // Unchanged files (same size + mtime) are neither read nor written, so
    // looking again is cheap enough to do often.
    let existing = store.photos_by_volume(volume_id)?;
    // Files are read without holding SQLite's single write lock; results are
    // written in short bursts, so noticing a card or saving photos never waits.
    // Whether other work needs the drive is up to the caller: it can wait in `progress`.
    let mut seen: std::collections::HashSet<i64> = Default::default();
    let mut pending: Vec<Found> = Vec::new();
    let mut last_write = Instant::now();
    let result: CoreResult<()> = (|| {
        for start in &starts {
            let skip_top_system = is_system && start == root;
            let walker = WalkDir::new(start)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| !is_skipped_dir(e, skip_top_system));
            for entry in walker {
                let entry = match entry {
                    Ok(e) => e,
                    Err(err) => {
                        if stats.errors.len() < 25 {
                            stats.errors.push(err.to_string());
                        }
                        stats.skipped_locked_dirs += 1;
                        continue;
                    }
                };
                if pending.len() >= 100 || last_write.elapsed() >= Duration::from_millis(500) {
                    write_found(store, volume_id, &scan_started, &mut pending)?;
                    last_write = Instant::now();
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                progress(stats.photos_seen, path);
                let ext = exif::ext_lower(path);
                if !exif::is_media_path(path) {
                    continue;
                }
                let rel = match path.strip_prefix(root) {
                    Ok(r) => pathing::normalize_rel(&r.to_string_lossy()),
                    Err(_) => continue,
                };
                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(err) => {
                        if stats.errors.len() < 25 {
                            stats.errors.push(format!("{}: {err}", path.display()));
                        }
                        continue;
                    }
                };
                let size_bytes = meta.len();
                let mtime = mtime_ns(&meta);
                let rel_key = pathing::rel_path_key(&rel);
                let known = existing.get(&rel_key);
                if let Some(old) = known {
                    if old.size_bytes == size_bytes && old.mtime_ns == mtime {
                        seen.insert(old.id);
                        if old.missing {
                            pending.push(Found::Back(old.id));
                            stats.photos_new += 1;
                        }
                        stats.photos_seen += 1;
                        stats.photos_unchanged += 1;
                        if old.taken_local.is_none() {
                            stats.unknown_date += 1;
                        }
                        if old.gps_lat.is_some() && old.gps_lon.is_some() {
                            stats.with_gps += 1;
                        }
                        if let Some(y) =
                            crate::dates::year_month_parts(old.taken_local.as_deref()).0
                        {
                            *stats.by_year.entry(y).or_insert(0) += 1;
                        }
                        continue;
                    }
                }
                let filename = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let md = exif::read_media_metadata(path);
                let date_source = if md.taken_local.is_some() {
                    "exif"
                } else {
                    "none"
                };
                let partial = hashing::partial_hash_file(path).ok();
                let gps = md.gps.map(|g| (g.lat, g.lon));
                pending.push(Found::Read {
                    rel,
                    filename,
                    ext,
                    size_bytes,
                    mtime,
                    taken_local: md.taken_local.clone(),
                    date_source,
                    partial,
                    gps,
                });
                match known {
                    Some(old) => {
                        seen.insert(old.id);
                        stats.photos_new += old.missing as usize;
                    }
                    None => stats.photos_new += 1,
                }
                stats.photos_seen += 1;
                if md.taken_local.is_none() {
                    stats.unknown_date += 1;
                }
                if gps.is_some() {
                    stats.with_gps += 1;
                }
                if let Some(y) = crate::dates::year_month_parts(md.taken_local.as_deref()).0 {
                    *stats.by_year.entry(y).or_insert(0) += 1;
                }
            }
        }
        write_found(store, volume_id, &scan_started, &mut pending)
    })();

    match result {
        Ok(()) => {
            stats.photos_inserted_or_updated = stats.photos_seen;
            if stats.errors.is_empty() && stats.skipped_locked_dirs == 0 {
                stats.missing_marked = mark_missing(store, root, rel_roots, &existing, &seen)?;
            } else {
                // An incomplete scan (permission errors, unreadable folders) must
                // never mark photos as missing: they are probably still there.
                stats.missing_marked = 0;
                crate::logging::warn(format!(
                    "index of {volume_id} was incomplete ({} errors); photos are not marked as missing",
                    stats.errors.len() + stats.skipped_locked_dirs
                ));
            }
            progress(stats.photos_seen, root);
            Ok(stats)
        }
        Err(e) => Err(e),
    }
}

/// Mark photos that were in the scanned folders and are not there any more.
/// Photos saved while the scan was running are not in `existing`, so they are
/// left alone, and every file is looked for once more before it counts as gone.
fn mark_missing(
    store: &Store,
    root: &Path,
    rel_roots: &[String],
    existing: &std::collections::HashMap<String, crate::db::ExistingPhoto>,
    seen: &std::collections::HashSet<i64>,
) -> CoreResult<usize> {
    let roots: Vec<String> = rel_roots
        .iter()
        .map(|r| pathing::rel_path_key(r))
        .filter(|r| !r.is_empty())
        .map(|r| format!("{r}/"))
        .collect();
    let gone: Vec<i64> = existing
        .iter()
        .filter(|(key, p)| {
            !p.missing
                && !seen.contains(&p.id)
                && (roots.is_empty() || roots.iter().any(|r| key.starts_with(r)))
                && !matches!(pathing::join_rel(root, &p.rel_path).try_exists(), Ok(true))
        })
        .map(|(_, p)| p.id)
        .collect();
    // The drive was pulled out while looking: nothing is known about its photos.
    if !gone.is_empty() && !std::fs::read_dir(root).is_ok_and(|mut d| d.next().is_some()) {
        return Err(CoreError::NotFound(
            "the drive was removed during the check".to_string(),
        ));
    }
    store.mark_missing(&gone)
}

/// A file met during a scan, waiting to be written to the index.
enum Found {
    /// Was gone, and is there again.
    Back(i64),
    Read {
        rel: String,
        filename: String,
        ext: String,
        size_bytes: u64,
        mtime: i64,
        taken_local: Option<String>,
        date_source: &'static str,
        partial: Option<String>,
        gps: Option<(f64, f64)>,
    },
}

fn write_found(
    store: &Store,
    volume_id: &str,
    scan_started: &str,
    found: &mut Vec<Found>,
) -> CoreResult<()> {
    if found.is_empty() {
        return Ok(());
    }
    // Rolls back by itself when a write fails.
    let tx = rusqlite::Transaction::new_unchecked(
        &store.conn,
        rusqlite::TransactionBehavior::Immediate,
    )?;
    for item in found.drain(..) {
        match item {
            Found::Back(id) => store.touch_photo_seen(id, scan_started)?,
            Found::Read {
                rel,
                filename,
                ext,
                size_bytes,
                mtime,
                taken_local,
                date_source,
                partial,
                gps,
            } => {
                store.upsert_indexed_photo(
                    volume_id,
                    &rel,
                    &filename,
                    &ext,
                    size_bytes,
                    mtime,
                    taken_local.as_deref(),
                    date_source,
                    partial.as_deref(),
                    gps,
                    scan_started,
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PhotoFilter;
    use crate::testutil;

    fn fixture_volume(root: &Path) {
        testutil::write_exif_jpeg_full(
            &root.join("DCIM/100CANON/IMG_0001.JPG"),
            Some("2024:07:14 10:22:31"),
            Some((48.8584, 2.2945)),
        );
        testutil::write_exif_jpeg_full(
            &root.join("DCIM/100CANON/IMG_0002.JPG"),
            Some("2024:07:14 10:23:00"),
            None,
        );
        testutil::write_exif_jpeg_full(
            &root.join("DCIM/100CANON/IMG_0003.JPG"),
            Some("2025:01:02 09:00:00"),
            None,
        );
        testutil::write_png(&root.join("losse plaatjes/geen datum.png"), [200, 10, 10]);
        std::fs::write(root.join("losse plaatjes/notities.txt"), b"geen foto").unwrap();
        std::fs::write(root.join("film.mp4"), b"video").unwrap();
        testutil::write_jpeg(&root.join("$RECYCLE.BIN/oud.jpg"), [1, 2, 3]);
        testutil::write_jpeg(&root.join("System Volume Information/oud.jpg"), [1, 2, 3]);
    }

    #[test]
    fn scan_commits_in_batches_and_finds_every_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("drive");
        let folder = root.join("foto's");
        std::fs::create_dir_all(&folder).unwrap();
        for i in 0..130 {
            testutil::write_jpeg(
                &folder.join(format!("IMG_{i:04}.jpg")),
                [(i % 255) as u8, 40, 60],
            );
        }
        let mut store = Store::open_in_memory().unwrap();
        let stats = scan_volume(&mut store, "fake:drive", &root, &mut |_, _| {}).unwrap();
        assert_eq!(stats.photos_seen, 130);
        assert_eq!(store.count_photos().unwrap(), 130);
        // Warm rescan uses the same batched path for unchanged rows.
        let warm = scan_volume(&mut store, "fake:drive", &root, &mut |_, _| {}).unwrap();
        assert_eq!(warm.photos_seen, 130);
        assert_eq!(warm.photos_unchanged, 130);
    }

    #[test]
    fn scans_photos_with_dates_gps_and_skips_noise() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("card");
        fixture_volume(&root);
        let mut store = Store::open_in_memory().unwrap();

        let mut calls = 0;
        let stats = scan_volume(&mut store, "fake:card", &root, &mut |_, _| calls += 1).unwrap();
        // 3 EXIF JPEGs + 1 PNG + 1 video (film.mp4; garbage → unknown date, still indexed)
        assert_eq!(stats.photos_seen, 5, "errors: {:?}", stats.errors);
        assert_eq!(stats.unknown_date, 2);
        assert_eq!(stats.with_gps, 1);
        assert_eq!(stats.by_year.get(&2024), Some(&2));
        assert_eq!(stats.by_year.get(&2025), Some(&1));
        assert!(calls >= 1);
        assert!(stats.errors.is_empty());
        assert_eq!(store.count_photos().unwrap(), 5);

        let all = store.list_photos(&PhotoFilter::default()).unwrap();
        let paris = all.iter().find(|p| p.filename == "IMG_0001.JPG").unwrap();
        assert_eq!(paris.rel_path, "DCIM/100CANON/IMG_0001.JPG");
        assert_eq!(paris.taken_local.as_deref(), Some("2024-07-14T10:22:31"));
        assert_eq!(paris.date_source, "exif");
        assert_eq!(paris.taken_year, Some(2024));
        assert_eq!(paris.taken_month, Some(7));
        let glat = paris.gps_lat.unwrap();
        let glon = paris.gps_lon.unwrap();
        assert!((glat - 48.8584).abs() < 1e-3);
        assert!((glon - 2.2945).abs() < 1e-3);
        assert!(paris.partial_hash.is_some());

        let unknown = all.iter().find(|p| p.filename == "geen datum.png").unwrap();
        assert!(unknown.taken_year.is_none());
        assert_eq!(unknown.date_source, "none");
        assert!(unknown.gps_lat.is_none());
        assert_eq!(unknown.rel_path, "losse plaatjes/geen datum.png");

        assert!(all.iter().all(|p| !p.filename.starts_with("oud")));
        assert!(all.iter().all(|p| p.filename != "notities.txt"));
        let video = all.iter().find(|p| p.filename == "film.mp4").unwrap();
        assert!(
            video.taken_year.is_none(),
            "videos without readable metadata go to Onbekende datum"
        );
    }

    #[test]
    fn rescan_marks_deleted_photos_missing_but_keeps_rows() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("card");
        fixture_volume(&root);
        let mut store = Store::open_in_memory().unwrap();
        scan_volume(&mut store, "fake:card", &root, &mut |_, _| {}).unwrap();

        std::fs::remove_file(root.join("DCIM/100CANON/IMG_0002.JPG")).unwrap();
        // ensure the new scan timestamp is later than the first one
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let stats = scan_volume(&mut store, "fake:card", &root, &mut |_, _| {}).unwrap();
        assert_eq!(stats.photos_seen, 4);
        assert_eq!(
            stats.photos_unchanged, 4,
            "unchanged files skip EXIF + hashing"
        );
        assert_eq!(stats.missing_marked, 1);
        assert_eq!(store.count_photos().unwrap(), 4);
        let all = store
            .list_photos(&PhotoFilter {
                limit: Some(100),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(all.len(), 4, "a missing photo is not listed");
        let gone = store
            .get_photo_by_path("fake:card", "DCIM/100CANON/IMG_0002.JPG")
            .unwrap()
            .expect("its row is kept");
        assert!(gone.missing);

        // Re-adding the file clears the missing flag and reuses the row.
        testutil::write_exif_jpeg_full(
            &root.join("DCIM/100CANON/IMG_0002.JPG"),
            Some("2024:07:14 10:23:00"),
            None,
        );
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let stats = scan_volume(&mut store, "fake:card", &root, &mut |_, _| {}).unwrap();
        assert_eq!(stats.missing_marked, 0);
        let again = store.list_photos(&PhotoFilter::default()).unwrap();
        assert_eq!(again.len(), 5);
        assert!(again.iter().all(|p| !p.missing));
    }

    #[test]
    fn scans_only_selected_folders_and_marks_missing_only_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("drive");
        fixture_volume(&root);
        let mut store = Store::open_in_memory().unwrap();
        // Only "DCIM" is selected; "losse plaatjes" is ignored.
        let stats = scan_volume_in_roots(
            &mut store,
            "fake:A",
            &root,
            &["DCIM".to_string()],
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(stats.photos_seen, 3);
        assert!(stats.errors.is_empty());
        let all = store.list_photos(&PhotoFilter::default()).unwrap();
        assert!(all.iter().all(|p| p.rel_path.starts_with("DCIM/")));
        // Delete one photo inside DCIM and one file outside the selected root; rescan.
        std::fs::remove_file(root.join("DCIM/100CANON/IMG_0002.JPG")).unwrap();
        std::fs::remove_file(root.join("losse plaatjes/geen datum.png")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let stats2 = scan_volume_in_roots(
            &mut store,
            "fake:A",
            &root,
            &["DCIM".to_string()],
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(stats2.missing_marked, 1);
        // Now a full scan (no roots): the deleted photo outside DCIM is detected too.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let stats3 = scan_volume(&mut store, "fake:A", &root, &mut |_, _| {}).unwrap();
        assert_eq!(
            stats3.missing_marked, 0,
            "outside-root photo was never indexed, so nothing else to mark"
        );
        let unknown_folder = scan_volume_in_roots(
            &mut store,
            "fake:A",
            &root,
            &["bestaat niet".to_string()],
            &mut |_, _| {},
        );
        assert_eq!(unknown_folder.unwrap().photos_seen, 0);
    }

    #[test]
    fn nonexistent_root_is_an_error() {
        let mut store = Store::open_in_memory().unwrap();
        let err = scan_volume(
            &mut store,
            "x",
            Path::new("/no/such/dir/kiekbuddy"),
            &mut |_, _| {},
        );
        assert!(err.is_err());
    }

    /// A drive being counted must never keep a card or a copy waiting.
    #[test]
    fn others_can_write_while_a_drive_is_being_scanned() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("drive");
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..150 {
            testutil::write_jpeg(&root.join(format!("IMG_{i:04}.jpg")), [i as u8, 40, 60]);
        }
        let db = dir.path().join("k.db");
        let mut store = Store::open(&db).unwrap();
        let other = Store::open(&db).unwrap();
        other
            .conn
            .busy_timeout(std::time::Duration::from_millis(50))
            .unwrap();
        let mut writes = 0;
        scan_volume(&mut store, "fake:drive", &root, &mut |seen, _| {
            if seen < 150 {
                other.add_event(None, "test", "{}").expect("not locked");
                writes += 1;
            }
        })
        .unwrap();
        assert!(writes > 0);
    }
}
