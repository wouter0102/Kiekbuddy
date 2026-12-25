//! Verified copy engine with a persistent journal, resume and undo.
//!
//! For every job item:
//! 1. choose a collision-free final name in the destination folder (never overwrite)
//! 2. stream source → `.kiekbuddy-part-<job>-<seq>` while hashing the source (BLAKE3)
//! 3. flush + fsync the temp file, re-read and hash it, require equal hash
//! 4. rename temp → final (no-replace), commit item `done` + photo row + album link
//!
//! If the source (card) or destination drive disappears mid-job, the job pauses,
//! completed files stay, and `run_job` resumes safely later. Undo removes only
//! files created by that job whose content hash still matches the journal.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::dates::now_utc_iso;
use crate::db::Store;
use crate::exif;
use crate::hashing::{self, StreamingHasher};
use crate::model::{job_state, ItemState, Job, JobItem};
use crate::pathing;
use crate::{CoreError, CoreResult};

const COPY_BUF: usize = 1024 * 1024;
const MAX_COLLISION_TRIES: u32 = 10_000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RunOutcome {
    pub job: Job,
    /// `done`, `paused_card`, `paused_drive`, `paused_full`, `paused_error`.
    pub state: String,
    pub done: usize,
    pub skipped: usize,
    pub failed: usize,
    pub remaining: usize,
    /// Files that could not be copied, as paths on the source.
    #[serde(default)]
    pub failed_files: Vec<String>,
    /// Volume id whose absence paused the job (card or destination drive).
    pub missing_volume: Option<String>,
    pub error: Option<String>,
}

impl RunOutcome {
    pub fn is_finished(&self) -> bool {
        self.state == job_state::DONE
    }
    pub fn is_paused(&self) -> bool {
        self.state.starts_with("paused_")
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct UndoReport {
    pub job_id: String,
    pub removed: usize,
    pub skipped_changed: usize,
    pub skipped_missing: usize,
    pub dirs_pruned: usize,
}

fn count_states(items: &[JobItem]) -> (usize, usize, usize, usize) {
    let mut done = 0;
    let mut skipped = 0;
    let mut failed = 0;
    let mut remaining = 0;
    for it in items {
        match it.state {
            ItemState::Done => done += 1,
            ItemState::Skipped => skipped += 1,
            ItemState::Failed => failed += 1,
            ItemState::Pending | ItemState::Copying | ItemState::Verified => remaining += 1,
            ItemState::Undone => {}
        }
    }
    (done, skipped, failed, remaining)
}

fn refresh_job(store: &Store, job_id: &str) -> CoreResult<Job> {
    store
        .get_job(job_id)?
        .ok_or_else(|| CoreError::NotFound(format!("job {job_id}")))
}

fn pause_job(store: &Store, job_id: &str, state: &str, payload: &str) -> CoreResult<()> {
    store.set_job_state(job_id, state, false)?;
    store.add_event(Some(job_id), state, payload)?;
    Ok(())
}

fn cleanup_temp(temp: &Path) {
    let _ = fs::remove_file(pathing::long_path(temp));
}

/// Adopt a file that was already renamed to its final name before a crash:
/// only when the file exists and its content hash still matches the journal.
fn adopt_existing_final<F: Fn(&str) -> Option<PathBuf>>(
    store: &Store,
    job: &Job,
    item: &JobItem,
    volume_root: &F,
) -> CoreResult<bool> {
    let (Some(dest_vol), Some(dest_rel), Some(hash)) = (
        item.dest_volume_id.clone(),
        item.dest_path.clone(),
        item.hash.clone(),
    ) else {
        return Ok(false);
    };
    let Some(root) = volume_root(&dest_vol) else {
        return Ok(false);
    };
    let abs = pathing::join_rel(&root, &dest_rel);
    if !abs.is_file() {
        return Ok(false);
    }
    if hashing::full_hash_file(&abs).unwrap_or_default() != hash {
        return Ok(false);
    }
    let meta = fs::metadata(&abs)?;
    let md = exif::read_media_metadata(&abs);
    let date_source = if md.taken_local.is_some() {
        "exif"
    } else {
        "none"
    };
    let partial = hashing::partial_hash_file(&abs).ok();
    let filename = Path::new(&dest_rel)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = exif::ext_lower(&abs);
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0);
    let photo_id = store.upsert_indexed_photo(
        &dest_vol,
        &dest_rel,
        &filename,
        &ext,
        meta.len(),
        mtime,
        md.taken_local.as_deref(),
        date_source,
        partial.as_deref(),
        md.gps.map(|g| (g.lat, g.lon)),
        &crate::dates::now_utc_iso(),
    )?;
    store.set_photo_content_hash(photo_id, &hash)?;
    if let Some(album_id) = job.album_id {
        store.add_photo_to_album(album_id, photo_id)?;
    }
    Ok(true)
}

/// Recover journal items left half-done by a crashed run:
/// * `verified` items whose final file exists with the recorded hash are adopted
///   (photo row + album link committed) instead of being copied a second time;
/// * other `copying`/`verified` items have their temp file removed and become
///   `pending` again;
/// * `failed` items become `pending` again so "Opnieuw proberen" retries them.
fn recover_interrupted<F: Fn(&str) -> Option<PathBuf>>(
    store: &Store,
    job: &Job,
    items: &mut [JobItem],
    volume_root: &F,
) -> CoreResult<()> {
    for item in items.iter_mut() {
        match item.state {
            ItemState::Copying | ItemState::Verified => {
                if let Some(tmp) = item.temp_path.as_deref() {
                    cleanup_temp(Path::new(tmp));
                }
                if item.state == ItemState::Verified
                    && adopt_existing_final(store, job, item, volume_root)?
                {
                    item.state = ItemState::Done;
                    item.temp_path = None;
                    item.error_code = None;
                    if let Some(pid) = store
                        .get_photo_by_path(
                            item.dest_volume_id.as_deref().unwrap_or(""),
                            item.dest_path.as_deref().unwrap_or(""),
                        )?
                        .map(|p| p.id)
                    {
                        item.photo_id = Some(pid);
                    }
                    store.update_job_item(item)?;
                    continue;
                }
                item.state = ItemState::Pending;
                item.temp_path = None;
                item.hash = None;
                store.update_job_item(item)?;
            }
            ItemState::Failed => {
                item.state = ItemState::Pending;
                item.error_code = None;
                item.temp_path = None;
                store.update_job_item(item)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn run_paused(
    store: &Store,
    job_id: &str,
    state: &str,
    missing_volume: Option<String>,
    error: Option<String>,
) -> CoreResult<RunOutcome> {
    let payload = serde_json::json!({
        "missing_volume": missing_volume,
        "error": error,
    })
    .to_string();
    pause_job(store, job_id, state, &payload)?;
    let items = store.job_items(job_id)?;
    let (done, skipped, failed, remaining) = count_states(&items);
    Ok(RunOutcome {
        job: refresh_job(store, job_id)?,
        state: state.to_string(),
        done,
        skipped,
        failed,
        remaining,
        failed_files: failed_files(&items),
        missing_volume,
        error,
    })
}

fn failed_files(items: &[JobItem]) -> Vec<String> {
    items
        .iter()
        .filter(|i| i.state == ItemState::Failed)
        .map(|i| i.source_path.clone())
        .collect()
}

/// Run (or resume) an ingest job.
///
/// `volume_root(volume_id)` resolves a connected volume to its filesystem root;
/// it returns `None` when the volume is currently not available.
pub fn run_job<F>(
    store: &Store,
    job_id: &str,
    volume_root: &F,
    progress: &mut dyn FnMut(&JobItem, usize, usize),
) -> CoreResult<RunOutcome>
where
    F: Fn(&str) -> Option<PathBuf>,
{
    let job = refresh_job(store, job_id)?;
    if job.kind != "ingest" {
        return Err(CoreError::InvalidInput(format!(
            "job {job_id} is not an ingest job"
        )));
    }
    if job.state == job_state::ABANDONED {
        return Err(CoreError::InvalidInput(
            "this import was stopped for good".to_string(),
        ));
    }
    if job.state == job_state::UNDONE {
        return Err(CoreError::InvalidInput(
            "this job has already been undone".to_string(),
        ));
    }

    let mut items = store.job_items(job_id)?;
    let total = items.len();
    // The journal must survive a power cut.
    store.conn.pragma_update(None, "synchronous", "FULL")?;
    recover_interrupted(store, &job, &mut items, volume_root)?;
    // The drive folder seen first for each destination. A folder left behind by
    // an unplugged drive is a different one and must not receive photos.
    let mut pinned: HashMap<String, same_file::Handle> = HashMap::new();
    store.set_job_state(job_id, job_state::RUNNING, false)?;

    for idx in 0..items.len() {
        if items[idx].state != ItemState::Pending {
            continue;
        }
        if items[idx].decision.as_deref() == Some("skip") {
            items[idx].state = ItemState::Skipped;
            store.update_job_item(&items[idx])?;
            continue;
        }
        let item = items[idx].clone();

        // --- resolve roots -------------------------------------------------
        let source_volume = item.source_volume_id.clone().unwrap_or_default();
        let Some(src_root) = volume_root(&source_volume) else {
            return run_paused(
                store,
                job_id,
                job_state::PAUSED_CARD,
                Some(source_volume),
                Some("the card is not available".to_string()),
            );
        };
        let dest_volume = match item.dest_volume_id.clone() {
            Some(v) => v,
            None => {
                return run_paused(
                    store,
                    job_id,
                    job_state::PAUSED_ERROR,
                    None,
                    Some("no destination drive for this item".to_string()),
                )
            }
        };
        let Some(dst_root) = volume_root(&dest_volume) else {
            return run_paused(
                store,
                job_id,
                job_state::PAUSED_DRIVE,
                Some(dest_volume),
                None,
            );
        };
        let same_drive = match same_file::Handle::from_path(&dst_root) {
            Ok(now) => {
                *pinned
                    .entry(dest_volume.clone())
                    .or_insert_with(|| same_file::Handle::from_path(&dst_root).unwrap_or(now))
                    == same_file::Handle::from_path(&dst_root)?
            }
            Err(_) => false,
        };
        if !same_drive || !dst_root.is_dir() {
            return run_paused(
                store,
                job_id,
                job_state::PAUSED_DRIVE,
                Some(dest_volume),
                None,
            );
        }
        let Some(dest_rel_planned) = item.dest_path.clone() else {
            return run_paused(
                store,
                job_id,
                job_state::PAUSED_ERROR,
                None,
                Some("destination path is missing".to_string()),
            );
        };

        // --- destinations ---------------------------------------------------
        let dest_rel_dir = Path::new(&dest_rel_planned)
            .parent()
            .map(|p| pathing::normalize_rel(&p.to_string_lossy()))
            .unwrap_or_default();
        let planned_name = Path::new(&dest_rel_planned)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .ok_or_else(|| CoreError::InvalidInput("ongeldige bestandsnaam".to_string()))?;
        let dest_dir_abs = pathing::join_rel(&dst_root, &dest_rel_dir);
        if let Err(e) = fs::create_dir_all(pathing::long_path(&dest_dir_abs)) {
            return run_paused(
                store,
                job_id,
                job_state::PAUSED_ERROR,
                None,
                Some(format!("could not create folder: {e}")),
            );
        }
        let final_name = pathing::unique_name_in_dir(&dest_dir_abs, &planned_name);
        let mut final_rel = if dest_rel_dir.is_empty() {
            final_name.clone()
        } else {
            format!("{dest_rel_dir}/{final_name}")
        };
        let mut final_abs = pathing::join_rel(&dst_root, &final_rel);

        let source_abs = pathing::join_rel(&src_root, &item.source_path);
        let temp_abs = dest_dir_abs.join(format!(".kiekbuddy-part-{}-{}", job.id, item.seq));

        // --- journal: copying ----------------------------------------------
        let mut cur = item.clone();
        cur.dest_path = Some(final_rel.clone());
        cur.temp_path = Some(temp_abs.to_string_lossy().to_string());
        cur.state = ItemState::Copying;
        cur.error_code = None;
        store.update_job_item(&cur)?;
        items[idx] = cur.clone();

        // --- copy + hash source ---------------------------------------------
        // Errors are tagged: `true` means the source file could not be read.
        let copy_result: Result<String, (bool, std::io::Error)> = (|| {
            let mut src = File::open(pathing::long_path(&source_abs)).map_err(|e| (true, e))?;
            let mut dst = File::create(pathing::long_path(&temp_abs)).map_err(|e| (false, e))?;
            let mut hasher = StreamingHasher::new();
            let mut buf = vec![0u8; COPY_BUF];
            loop {
                let n = src.read(&mut buf).map_err(|e| (true, e))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                dst.write_all(&buf[..n]).map_err(|e| (false, e))?;
            }
            dst.flush().map_err(|e| (false, e))?;
            dst.sync_all().map_err(|e| (false, e))?;
            Ok(hasher.finalize_hex())
        })();
        let source_hash = match copy_result {
            Ok(h) => h,
            Err((reading, e)) => {
                cleanup_temp(&temp_abs);
                // A pulled card is gone altogether, or leaves an empty folder behind.
                let is_card_gone =
                    fs::read_dir(&src_root).map_or(true, |mut entries| entries.next().is_none());
                let mut back = item.clone();
                back.temp_path = None;
                // One unreadable file must not hold up all the others.
                if reading && !is_card_gone {
                    back.state = ItemState::Failed;
                    back.error_code = Some("read_failed".to_string());
                    store.update_job_item(&back)?;
                    items[idx] = back;
                    store.add_event(
                        Some(job_id),
                        "item_failed",
                        &serde_json::json!({"seq": item.seq, "reason": "read_failed"}).to_string(),
                    )?;
                    progress(&item, idx + 1, total);
                    continue;
                }
                back.state = ItemState::Pending;
                store.update_job_item(&back)?;
                items[idx] = back;
                // ENOSPC (Linux 28), ERROR_DISK_FULL (Windows 112), ERROR_HANDLE_DISK_FULL (39)
                let disk_full = matches!(e.raw_os_error(), Some(28) | Some(112) | Some(39));
                let state = if is_card_gone {
                    job_state::PAUSED_CARD
                } else if disk_full {
                    job_state::PAUSED_FULL
                } else {
                    job_state::PAUSED_ERROR
                };
                return run_paused(
                    store,
                    job_id,
                    state,
                    is_card_gone.then_some(source_volume),
                    Some(format!("copy failed: {e}")),
                );
            }
        };

        // --- verify the written temp file -------------------------------------
        let verify_hash = hashing::full_hash_from_disk(&temp_abs).unwrap_or_default();
        if verify_hash != source_hash {
            cleanup_temp(&temp_abs);
            let mut failed = item.clone();
            failed.state = ItemState::Failed;
            failed.error_code = Some("verify_failed".to_string());
            failed.temp_path = None;
            failed.dest_path = Some(final_rel.clone());
            store.update_job_item(&failed)?;
            items[idx] = failed;
            store.add_event(
                Some(job_id),
                "item_failed",
                &serde_json::json!({"seq": item.seq, "reason": "verify_failed"}).to_string(),
            )?;
            progress(&item, idx + 1, total);
            continue;
        }

        // --- journal: verified (final name + hash recorded before the rename) --
        let mut verified = cur.clone();
        verified.state = ItemState::Verified;
        verified.hash = Some(verify_hash.clone());
        verified.dest_path = Some(final_rel.clone());
        verified.temp_path = Some(temp_abs.to_string_lossy().to_string());
        store.update_job_item(&verified)?;
        items[idx] = verified;

        // --- no-replace rename temp → final ---------------------------------
        let mut renamed = false;
        let mut last_err: Option<std::io::Error> = None;
        for _ in 0..MAX_COLLISION_TRIES {
            let candidate = pathing::join_rel(&dst_root, &final_rel);
            if candidate.exists() {
                let base_name = Path::new(&final_rel)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or(planned_name.clone());
                let next = next_collision_name(&dest_dir_abs, &base_name);
                final_rel = if dest_rel_dir.is_empty() {
                    next.clone()
                } else {
                    format!("{dest_rel_dir}/{next}")
                };
                final_abs = pathing::join_rel(&dst_root, &final_rel);
                continue;
            }
            match fs::rename(
                pathing::long_path(&temp_abs),
                pathing::long_path(&candidate),
            ) {
                Ok(()) => {
                    final_abs = candidate;
                    renamed = true;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    if final_abs.exists() {
                        continue;
                    }
                    break;
                }
            }
        }
        if !renamed {
            cleanup_temp(&temp_abs);
            let mut failed = item.clone();
            failed.state = ItemState::Failed;
            failed.error_code = Some("rename_failed".to_string());
            failed.temp_path = None;
            store.update_job_item(&failed)?;
            items[idx] = failed;
            let _ = last_err;
            continue;
        }

        // Make the new name itself survive a power cut.
        #[cfg(unix)]
        if let Ok(dir) = File::open(&dest_dir_abs) {
            let _ = dir.sync_all();
        }

        // --- commit: photo row + album link + item done ----------------------
        let md = match fs::metadata(pathing::long_path(&final_abs)) {
            Ok(m) => m,
            Err(_) => {
                let mut failed = item.clone();
                failed.state = ItemState::Failed;
                failed.error_code = Some("final_missing".to_string());
                failed.temp_path = None;
                store.update_job_item(&failed)?;
                items[idx] = failed;
                continue;
            }
        };
        let meta = exif::read_media_metadata(&final_abs);
        let date_source = if meta.taken_local.is_some() {
            "exif"
        } else {
            "none"
        };
        let partial = hashing::partial_hash_file(&final_abs).ok();
        let final_name = Path::new(&final_rel)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(planned_name.clone());
        let ext = exif::ext_lower(&final_abs);
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
            .unwrap_or(0);
        let now = now_utc_iso();
        let photo_id = store.upsert_indexed_photo(
            &dest_volume,
            &final_rel,
            &final_name,
            &ext,
            md.len(),
            mtime,
            meta.taken_local.as_deref(),
            date_source,
            partial.as_deref(),
            meta.gps.map(|g| (g.lat, g.lon)),
            &now,
        )?;
        store.set_photo_content_hash(photo_id, &verify_hash)?;
        if let Some(album_id) = job.album_id {
            store.add_photo_to_album(album_id, photo_id)?;
        }

        let mut done_item = cur.clone();
        done_item.state = ItemState::Done;
        done_item.hash = Some(verify_hash);
        done_item.temp_path = None;
        done_item.photo_id = Some(photo_id);
        done_item.dest_path = Some(final_rel);
        done_item.error_code = None;
        store.update_job_item(&done_item)?;
        items[idx] = done_item;
        progress(&item, idx + 1, total);
    }

    // --- job finished? -----------------------------------------------------
    // A job is only "done" when nothing is left AND nothing failed. Failed items
    // pause the job with a retryable message; "Opnieuw proberen" retries them.
    let (done, skipped, failed, remaining) = count_states(&items);
    let (state, finished, error) = if remaining == 0 && failed == 0 {
        (job_state::DONE, true, None)
    } else if remaining == 0 {
        (
            job_state::PAUSED_ERROR,
            false,
            Some("Not all photos could be copied. Please try again.".to_string()),
        )
    } else {
        (
            job_state::PAUSED_ERROR,
            false,
            Some("Some photos have not been copied yet. Please try again.".to_string()),
        )
    };
    store.set_job_state(job_id, state, finished)?;
    if finished {
        store.add_event(
            Some(job_id),
            "ingest_done",
            &serde_json::json!({"job_id": job_id, "copied": done, "skipped": skipped, "failed": failed})
                .to_string(),
        )?;
    } else {
        store.add_event(
            Some(job_id),
            "job_paused",
            &serde_json::json!({"job_id": job_id, "failed": failed, "remaining": remaining})
                .to_string(),
        )?;
    }
    Ok(RunOutcome {
        job: refresh_job(store, job_id)?,
        state: state.to_string(),
        done,
        skipped,
        failed,
        remaining,
        failed_files: failed_files(&items),
        missing_volume: None,
        error,
    })
}

fn next_collision_name(dir: &Path, filename: &str) -> String {
    // Find the next free " (n)" suffix above whatever already exists.
    let mut n = 2u32;
    loop {
        let candidate = pathing::collision_name(filename, n);
        if !dir.join(&candidate).exists() {
            return candidate;
        }
        n += 1;
        if n > MAX_COLLISION_TRIES {
            return candidate;
        }
    }
}

/// Undo a finished (or partially finished) ingest job.
///
/// Only files created by this job whose content hash still matches the journal
/// are removed. Modified files, missing files and everything on the source card
/// are untouched and reported. Empty month/year folders are pruned.
pub fn undo_job<F>(store: &Store, job_id: &str, volume_root: &F) -> CoreResult<UndoReport>
where
    F: Fn(&str) -> Option<PathBuf>,
{
    let job = refresh_job(store, job_id)?;
    if job.kind != "ingest" {
        return Err(CoreError::InvalidInput(
            "only an ingest job can be undone".to_string(),
        ));
    }
    if job.state == job_state::UNDONE {
        return Err(CoreError::InvalidInput(
            "this job has already been undone".to_string(),
        ));
    }
    if job.state != job_state::DONE {
        return Err(CoreError::InvalidInput(
            "only a finished job can be undone".to_string(),
        ));
    }

    let mut items = store.job_items(job_id)?;
    // Undo needs every drive that holds files created by this job. If one is
    // offline, refuse up front (nothing changed) instead of marking the job as
    // undone while files remain on that drive.
    let mut needed: Vec<String> = items
        .iter()
        .filter(|i| i.state == ItemState::Done)
        .filter_map(|i| i.dest_volume_id.clone())
        .collect();
    needed.sort();
    needed.dedup();
    for vol in &needed {
        if volume_root(vol).is_none() {
            return Err(CoreError::DriveMissing(vol.clone()));
        }
    }

    let undo_job = store.create_job("undo", None, None)?;
    let mut report = UndoReport {
        job_id: job_id.to_string(),
        ..Default::default()
    };

    for item in items.iter_mut() {
        if item.state != ItemState::Done {
            continue;
        }
        let (Some(dest_vol), Some(dest_rel), Some(hash)) = (
            item.dest_volume_id.clone(),
            item.dest_path.clone(),
            item.hash.clone(),
        ) else {
            continue;
        };
        let Some(root) = volume_root(&dest_vol) else {
            report.skipped_missing += 1;
            continue;
        };
        let abs = pathing::join_rel(&root, &dest_rel);
        if !abs.is_file() {
            report.skipped_missing += 1;
            if let Some(pid) = item.photo_id {
                let _ = store.delete_photo(pid);
            }
            item.state = ItemState::Undone;
            store.update_job_item(item)?;
            continue;
        }
        let current_hash = hashing::full_hash_file(&abs).unwrap_or_default();
        if current_hash != hash {
            report.skipped_changed += 1;
            continue;
        }
        if fs::remove_file(pathing::long_path(&abs)).is_err() {
            report.skipped_changed += 1;
            continue;
        }
        report.removed += 1;
        if let Some(pid) = item.photo_id {
            let _ = store.delete_photo(pid);
        }
        // prune empty folders up to (never including) the `Foto's` root
        let photo_base = root.join(pathing::PHOTO_DIR);
        let mut dir = abs.parent().map(|p| p.to_path_buf());
        while let Some(d) = dir {
            if d == photo_base || !d.starts_with(&photo_base) {
                break;
            }
            match fs::read_dir(&d) {
                Ok(mut rd) => {
                    if rd.next().is_some() {
                        break;
                    }
                }
                Err(_) => break,
            }
            if fs::remove_dir(&d).is_err() {
                break;
            }
            report.dirs_pruned += 1;
            dir = d.parent().map(|p| p.to_path_buf());
        }
        item.state = ItemState::Undone;
        store.update_job_item(item)?;
    }

    store.set_job_state(&undo_job.id, job_state::DONE, true)?;
    store.set_job_undone(job_id, &undo_job.id)?;
    store.add_event(
        Some(job_id),
        "undo_done",
        &serde_json::json!({
            "job_id": job_id,
            "removed": report.removed,
            "skipped_changed": report.skipped_changed,
            "skipped_missing": report.skipped_missing,
        })
        .to_string(),
    )?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PhotoFilter;
    use crate::testutil;

    fn roots(pairs: &[(&str, &Path)]) -> HashMap<String, PathBuf> {
        pairs
            .iter()
            .map(|(k, p)| (k.to_string(), p.to_path_buf()))
            .collect()
    }

    fn resolver(map: &HashMap<String, PathBuf>) -> impl Fn(&str) -> Option<PathBuf> + '_ {
        move |id: &str| map.get(id).cloned()
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        card: PathBuf,
        drive_a: PathBuf,
        store: Store,
        job_id: String,
    }

    fn make_fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card");
        let drive_a = dir.path().join("drive_a");
        fs::create_dir_all(card.join("DCIM")).unwrap();
        fs::create_dir_all(&drive_a).unwrap();
        testutil::write_jpeg(&card.join("DCIM/IMG_0001.JPG"), [10, 20, 30]);
        testutil::write_jpeg(&card.join("DCIM/IMG_0002.JPG"), [40, 50, 60]);
        testutil::write_exif_jpeg_full(
            &card.join("DCIM/IMG_0003.JPG"),
            Some("2024:07:14 10:22:31"),
            Some((52.3676, 4.9041)),
        );
        let store = Store::open_in_memory().unwrap();
        let job = store.create_job("ingest", Some("card"), None).unwrap();
        let job_id = job.id.clone();
        store
            .add_job_item(
                &job_id,
                0,
                "card",
                "DCIM/IMG_0001.JPG",
                Some("driveA"),
                Some("Foto's/Onbekende datum/IMG_0001.JPG"),
                10,
                ItemState::Pending,
                None,
            )
            .unwrap();
        store
            .add_job_item(
                &job_id,
                1,
                "card",
                "DCIM/IMG_0002.JPG",
                Some("driveA"),
                Some("Foto's/Onbekende datum/IMG_0002.JPG"),
                10,
                ItemState::Pending,
                None,
            )
            .unwrap();
        store
            .add_job_item(
                &job_id,
                2,
                "card",
                "DCIM/IMG_0003.JPG",
                Some("driveA"),
                Some("Foto's/2024/2024-07/IMG_0003.JPG"),
                300,
                ItemState::Pending,
                None,
            )
            .unwrap();
        Fixture {
            _dir: dir,
            card,
            drive_a,
            store,
            job_id,
        }
    }

    #[test]
    fn verified_copy_commits_photos_and_album() {
        let f = make_fixture();
        let album = f.store.create_album("Vakantie 2024", "worker").unwrap();
        // attach album to job
        f.store
            .conn
            .execute(
                "UPDATE jobs SET album_id = ?2 WHERE id = ?1",
                rusqlite::params![f.job_id, album.id],
            )
            .unwrap();
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        let mut progress_calls = 0;
        let out = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {
            progress_calls += 1
        })
        .unwrap();
        assert!(out.is_finished(), "state {}", out.state);
        assert_eq!((out.done, out.failed, out.remaining), (3, 0, 0));
        assert_eq!(progress_calls, 3);

        // Files exist with the original names, no temp files left.
        assert!(f
            .drive_a
            .join("Foto's/Onbekende datum/IMG_0001.JPG")
            .is_file());
        assert!(f.drive_a.join("Foto's/2024/2024-07/IMG_0003.JPG").is_file());
        let leftovers: Vec<_> = walkdir::WalkDir::new(&f.drive_a)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".kiekbuddy-part")
            })
            .collect();
        assert!(leftovers.is_empty());
        // Source card is untouched.
        assert!(f.card.join("DCIM/IMG_0001.JPG").is_file());
        assert!(f.card.join("DCIM/IMG_0003.JPG").is_file());

        // Index rows: 3 new photos with content hash, date, GPS; linked to album.
        let photos = f.store.list_photos(&PhotoFilter::default()).unwrap();
        assert_eq!(photos.len(), 3);
        let third = photos
            .iter()
            .find(|p| p.filename == "IMG_0003.JPG")
            .unwrap();
        assert_eq!(third.volume_id, "driveA");
        assert_eq!(third.taken_local.as_deref(), Some("2024-07-14T10:22:31"));
        assert!(third.content_hash.is_some());
        assert_eq!(third.album_ids, vec![album.id]);
        assert!((third.gps_lat.unwrap() - 52.3676).abs() < 1e-3);
        let count = f.store.get_album(album.id).unwrap().unwrap().photo_count;
        assert_eq!(count, 3);

        // Journal items done with hashes.
        let items = f.store.job_items(&f.job_id).unwrap();
        assert!(items
            .iter()
            .all(|i| i.state == ItemState::Done && i.hash.is_some() && i.photo_id.is_some()));
        assert_eq!(f.store.get_job(&f.job_id).unwrap().unwrap().state, "done");
    }

    #[test]
    fn never_overwrites_and_appends_collision_suffix() {
        let f = make_fixture();
        // Pre-existing different file with the same name in the destination.
        let existing = f.drive_a.join("Foto's/Onbekende datum/IMG_0001.JPG");
        fs::create_dir_all(existing.parent().unwrap()).unwrap();
        fs::write(&existing, b"bestaande inhoud").unwrap();
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        let out = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        assert!(out.is_finished());
        assert_eq!(fs::read(&existing).unwrap(), b"bestaande inhoud");
        assert!(f
            .drive_a
            .join("Foto's/Onbekende datum/IMG_0001 (2).JPG")
            .is_file());
        let items = f.store.job_items(&f.job_id).unwrap();
        assert_eq!(
            items[0].dest_path.as_deref(),
            Some("Foto's/Onbekende datum/IMG_0001 (2).JPG")
        );
    }

    #[test]
    fn pauses_when_card_disappears_and_resumes() {
        let f = make_fixture();
        let hidden = f._dir.path().join("hidden");
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        // The card is pulled right after the first photo.
        let mut pulled = false;
        let out = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {
            if !pulled {
                pulled = true;
                fs::rename(&f.card, &hidden).unwrap();
            }
        })
        .unwrap();
        assert!(out.is_paused());
        assert_eq!(out.state, job_state::PAUSED_CARD);
        assert_eq!(out.done, 1);
        assert_eq!(out.remaining, 2);
        assert_eq!(out.missing_volume.as_deref(), Some("card"));
        assert!(f
            .drive_a
            .join("Foto's/Onbekende datum/IMG_0001.JPG")
            .is_file());
        assert!(!f
            .drive_a
            .join("Foto's/Onbekende datum/IMG_0002.JPG")
            .exists());
        assert!(f
            .drive_a
            .join("Foto's/Onbekende datum/IMG_0001.JPG")
            .is_file());

        // Nothing new was indexed for the failed item; item 1 is pending again.
        let items = f.store.job_items(&f.job_id).unwrap();
        assert_eq!(items[0].state, ItemState::Done);
        assert_eq!(items[1].state, ItemState::Pending);
        assert!(items[1].temp_path.is_none());

        // Card comes back → resume completes the remaining items only.
        fs::rename(&hidden, &f.card).unwrap();
        let out2 = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        assert!(out2.is_finished());
        assert_eq!((out2.done, out2.failed, out2.remaining), (3, 0, 0));
        assert_eq!(f.store.count_photos().unwrap(), 3);
        // The source card still has all files.
        assert_eq!(fs::read_dir(f.card.join("DCIM")).unwrap().count(), 3);
    }

    #[test]
    fn pauses_when_target_drive_is_missing() {
        let f = make_fixture();
        let map = roots(&[("card", &f.card)]); // driveA not connected
        let out = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        assert_eq!(out.state, job_state::PAUSED_DRIVE);
        assert_eq!(out.missing_volume.as_deref(), Some("driveA"));
        assert_eq!(out.done, 0);
        assert!(f
            .store
            .list_photos(&PhotoFilter::default())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn skipped_duplicate_item_is_not_copied() {
        let f = make_fixture();
        let mut items = f.store.job_items(&f.job_id).unwrap();
        items[1].decision = Some("skip".to_string());
        f.store.update_job_item(&items[1]).unwrap();
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        let out = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        assert!(out.is_finished());
        assert_eq!(out.done, 2);
        assert_eq!(out.skipped, 1);
        assert!(!f
            .drive_a
            .join("Foto's/Onbekende datum/IMG_0002.JPG")
            .exists());
        assert_eq!(f.store.count_photos().unwrap(), 2);
    }

    #[test]
    fn recovers_stale_temp_from_interrupted_run() {
        let f = make_fixture();
        let mut items = f.store.job_items(&f.job_id).unwrap();
        let dest_dir = f.drive_a.join("Foto's/Onbekende datum");
        fs::create_dir_all(&dest_dir).unwrap();
        let stale = dest_dir.join(".kiekbuddy-part-stale");
        fs::write(&stale, b"half bestand").unwrap();
        items[0].state = ItemState::Copying;
        items[0].temp_path = Some(stale.to_string_lossy().to_string());
        f.store.update_job_item(&items[0]).unwrap();

        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        let out = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        assert!(out.is_finished());
        assert!(!stale.exists(), "stale temp must be cleaned up");
        assert!(dest_dir.join("IMG_0001.JPG").is_file());
        assert_eq!(f.store.count_photos().unwrap(), 3);
    }

    #[test]
    fn undo_removes_only_hash_matching_files_and_prunes_empty_folders() {
        let f = make_fixture();
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        assert_eq!(f.store.count_photos().unwrap(), 3);
        // Modify one destination file after the copy → undo must refuse to delete it.
        let changed = f.drive_a.join("Foto's/Onbekende datum/IMG_0002.JPG");
        fs::write(&changed, b"door de gebruiker aangepast").unwrap();
        // Delete another one manually → undo reports it as missing.
        fs::remove_file(f.drive_a.join("Foto's/Onbekende datum/IMG_0001.JPG")).unwrap();

        let report = undo_job(&f.store, &f.job_id, &resolver(&map)).unwrap();
        assert_eq!(report.removed, 1, "only IMG_0003 should be removed");
        assert_eq!(report.skipped_changed, 1);
        assert_eq!(report.skipped_missing, 1);
        assert!(
            report.dirs_pruned >= 2,
            "month + year folders pruned: {}",
            report.dirs_pruned
        );
        assert!(!f.drive_a.join("Foto's/2024/2024-07/IMG_0003.JPG").exists());
        assert!(!f.drive_a.join("Foto's/2024").exists());
        assert!(f.drive_a.join("Foto's").is_dir());
        assert!(changed.is_file(), "modified file must be kept");
        assert_eq!(
            f.store.count_photos().unwrap(),
            1,
            "only the kept photo remains indexed"
        );
        assert_eq!(f.store.get_job(&f.job_id).unwrap().unwrap().state, "undone");
        // Card untouched.
        assert_eq!(fs::read_dir(f.card.join("DCIM")).unwrap().count(), 3);
        // Second undo is refused.
        assert!(undo_job(&f.store, &f.job_id, &resolver(&map)).is_err());
        // Event trail contains both completion and undo.
        let events = f.store.list_events(10).unwrap();
        assert!(events.iter().any(|e| e.event_type == "ingest_done"));
        assert!(events.iter().any(|e| e.event_type == "undo_done"));
    }

    #[test]
    fn undo_works_even_when_card_is_gone() {
        let f = make_fixture();
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        let map_without_card = roots(&[("driveA", &f.drive_a)]);
        let report = undo_job(&f.store, &f.job_id, &resolver(&map_without_card)).unwrap();
        assert_eq!(report.removed, 3);
        assert_eq!(f.store.count_photos().unwrap(), 0);
    }

    #[test]
    fn recovery_adopts_renamed_verified_file_instead_of_copying_twice() {
        let f = make_fixture();
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        // Simulate a crash right after the rename of item 0: the final file is in
        // place and the journal knows it as `verified` with the content hash.
        let final_abs = f.drive_a.join("Foto's/Onbekende datum/IMG_0001.JPG");
        fs::create_dir_all(final_abs.parent().unwrap()).unwrap();
        fs::copy(f.card.join("DCIM/IMG_0001.JPG"), &final_abs).unwrap();
        let hash = hashing::full_hash_file(&final_abs).unwrap();
        let mut items = f.store.job_items(&f.job_id).unwrap();
        items[0].state = ItemState::Verified;
        items[0].hash = Some(hash.clone());
        items[0].dest_path = Some("Foto's/Onbekende datum/IMG_0001.JPG".to_string());
        items[0].temp_path = None;
        f.store.update_job_item(&items[0]).unwrap();

        let out = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        assert!(out.is_finished(), "state {} err {:?}", out.state, out.error);
        assert_eq!((out.done, out.failed, out.remaining), (3, 0, 0));
        // The adopted file was not copied a second time.
        assert!(final_abs.is_file());
        assert!(!f
            .drive_a
            .join("Foto's/Onbekende datum/IMG_0001 (2).JPG")
            .exists());
        let items = f.store.job_items(&f.job_id).unwrap();
        assert_eq!(items[0].state, ItemState::Done);
        assert!(
            items[0].photo_id.is_some(),
            "photo row committed for the adopted file"
        );
        let photos = f.store.list_photos(&PhotoFilter::default()).unwrap();
        assert_eq!(photos.len(), 3);
        let adopted = photos
            .iter()
            .find(|p| p.filename == "IMG_0001.JPG")
            .unwrap();
        assert_eq!(adopted.content_hash.as_deref(), Some(hash.as_str()));
    }

    #[test]
    fn failed_item_pauses_job_and_retry_makes_it_pending_again() {
        let f = make_fixture();
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        // Simulate a previous run in which item 1 failed verification.
        let mut items = f.store.job_items(&f.job_id).unwrap();
        items[1].state = ItemState::Failed;
        items[1].error_code = Some("verify_failed".to_string());
        f.store.update_job_item(&items[1]).unwrap();
        f.store
            .set_job_state(&f.job_id, job_state::PAUSED_ERROR, false)
            .unwrap();
        let out = run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        assert!(out.is_finished(), "state {} err {:?}", out.state, out.error);
        assert_eq!((out.done, out.failed, out.remaining), (3, 0, 0));
        assert!(f
            .drive_a
            .join("Foto's/Onbekende datum/IMG_0002.JPG")
            .is_file());
    }

    #[test]
    fn undo_refuses_while_destination_drive_is_offline() {
        let f = make_fixture();
        let map = roots(&[("card", &f.card), ("driveA", &f.drive_a)]);
        run_job(&f.store, &f.job_id, &resolver(&map), &mut |_, _, _| {}).unwrap();
        // Drive A unplugged: undo must refuse up front and change nothing.
        let no_drive = roots(&[("card", &f.card)]);
        let err = undo_job(&f.store, &f.job_id, &resolver(&no_drive)).unwrap_err();
        assert!(matches!(err, CoreError::DriveMissing(_)), "got {err:?}");
        assert_eq!(f.store.get_job(&f.job_id).unwrap().unwrap().state, "done");
        assert_eq!(f.store.count_photos().unwrap(), 3);
        assert!(f.drive_a.join("Foto's/2024/2024-07/IMG_0003.JPG").is_file());
        // Plug it back in → undo completes.
        let report = undo_job(&f.store, &f.job_id, &resolver(&map)).unwrap();
        assert_eq!(report.removed, 3);
        assert_eq!(f.store.count_photos().unwrap(), 0);
    }
}
