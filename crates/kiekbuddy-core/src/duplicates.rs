//! Exact duplicate detection.
//!
//! Rule: group by size → quick (partial) hash → full BLAKE3 hash. Only exact
//! full-hash equality counts as a duplicate. No visual similarity in v1.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::db::Store;
use crate::hashing;
use crate::model::Photo;
use crate::pathing;
use crate::CoreResult;

/// An existing library photo with identical content.
#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateMatch {
    pub photo: Photo,
}

/// Find an existing library photo whose content equals the incoming file.
///
/// * `volume_roots` maps known volume ids to their mounted roots (used to
///   lazily compute full hashes of candidates and cache them in the DB).
/// * `source_full_hash` may be supplied when the caller already hashed the file;
///   otherwise the full hash is computed here.
pub fn find_existing_duplicate(
    store: &Store,
    volume_roots: &HashMap<String, PathBuf>,
    incoming_volume_id: &str,
    incoming_rel_path: &str,
    incoming_full_path: &Path,
    size_bytes: u64,
    partial_hash: &str,
    source_full_hash: Option<&str>,
) -> CoreResult<Option<DuplicateMatch>> {
    let candidates = store.duplicate_candidates(
        size_bytes,
        partial_hash,
        Some(incoming_volume_id),
        Some(incoming_rel_path),
    )?;
    if candidates.is_empty() {
        return Ok(None);
    }
    let mut full = source_full_hash.map(str::to_string);
    for cand in candidates {
        if pathing::is_in_bin(&cand.rel_path) {
            continue;
        }
        // Read completely before and untouched since: size, beginning and end
        // are enough. (Freeing up space always compares everything.)
        if let Some(root) = volume_roots.get(&cand.volume_id) {
            if cand.content_hash.is_some()
                && is_untouched(
                    &pathing::join_rel(root, &cand.rel_path),
                    &cand,
                    partial_hash,
                )
            {
                return Ok(Some(DuplicateMatch { photo: cand }));
            }
        }
        let full = match &full {
            Some(h) => h.clone(),
            None => full
                .insert(hashing::full_hash_file(incoming_full_path)?)
                .clone(),
        };
        let cand_hash = match volume_roots.get(&cand.volume_id) {
            // Drive connected: the file must still be there with this content,
            // otherwise skipping the incoming file would lose it.
            Some(root) => {
                let path = pathing::join_rel(root, &cand.rel_path);
                let computed = hashing::full_hash_file(&path).ok();
                if let Some(h) = &computed {
                    let _ = store.set_photo_content_hash(cand.id, h);
                }
                computed
            }
            None => cand.content_hash.clone(),
        };
        if cand_hash.as_deref() == Some(full.as_str()) {
            return Ok(Some(DuplicateMatch { photo: cand }));
        }
    }
    Ok(None)
}

fn is_untouched(path: &Path, photo: &Photo, partial_hash: &str) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    meta.len() == photo.size_bytes
        && crate::indexer::mtime_ns(&meta) == photo.mtime_ns
        && hashing::partial_hash_file(path).is_ok_and(|h| h == partial_hash)
}

/// A file from one incoming batch, prepared for same-batch duplicate checks.
#[derive(Debug, Clone)]
pub struct BatchFile {
    pub rel_path: String,
    pub full_path: PathBuf,
    pub size_bytes: u64,
    pub partial_hash: String,
    pub full_hash: Option<String>,
}

/// For each file in `files`, returns `Some(index_of_earlier_identical_file)` when
/// the same content already appears earlier in the batch (size → partial → full).
/// Unreadable files never match.
pub fn mark_batch_duplicates(files: &mut [BatchFile]) -> Vec<Option<usize>> {
    let mut duplicates: Vec<Option<usize>> = vec![None; files.len()];
    // Only files that share (size, partial hash) with another file in the batch
    // are fully hashed; unique files cost nothing extra.
    let mut counts: HashMap<(u64, String), usize> = HashMap::new();
    for f in files.iter() {
        if !f.partial_hash.is_empty() {
            *counts
                .entry((f.size_bytes, f.partial_hash.clone()))
                .or_insert(0) += 1;
        }
    }
    // (size, partial, full) → first index
    let mut seen: HashMap<(u64, String, String), usize> = HashMap::new();
    for (i, f) in files.iter_mut().enumerate() {
        let key = (f.size_bytes, f.partial_hash.clone());
        match counts.get(&key) {
            Some(c) if *c > 1 => {}
            _ => continue,
        }
        let full = match f.full_hash.clone() {
            Some(h) => Some(h),
            None => hashing::full_hash_file(&f.full_path).ok(),
        };
        let Some(full) = full else { continue };
        f.full_hash = Some(full.clone());
        let k = (f.size_bytes, f.partial_hash.clone(), full);
        if let Some(prev) = seen.get(&k) {
            duplicates[i] = Some(*prev);
        } else {
            seen.insert(k, i);
        }
    }
    duplicates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil;

    #[test]
    fn detects_exact_duplicate_and_ignores_same_size_different_content() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let t = "2026-12-21T10:00:00Z";

        // Two files with identical content at different paths (one in the library).
        let a = dir.path().join("lib/a.jpg");
        let b = dir.path().join("card/b.jpg");
        let c = dir.path().join("card/c.jpg");
        testutil::write_jpeg(&a, [10, 20, 30]);
        std::fs::create_dir_all(b.parent().unwrap()).unwrap();
        std::fs::copy(&a, &b).unwrap();
        testutil::write_jpeg(&c, [200, 100, 50]); // different content
        let sa = std::fs::metadata(&a).unwrap().len();
        let ha = hashing::partial_hash_file(&a).unwrap();

        store
            .upsert_indexed_photo(
                "lib",
                "Foto's/2024/a.jpg",
                "a.jpg",
                "jpg",
                sa,
                1,
                Some("2024-01-01T00:00:00"),
                "exif",
                Some(&ha),
                None,
                t,
            )
            .unwrap();

        // Library root that contains the indexed photo at its relative path.
        let lib_root = dir.path().join("libroot");
        std::fs::create_dir_all(lib_root.join("Foto's/2024")).unwrap();
        std::fs::copy(&a, lib_root.join("Foto's/2024/a.jpg")).unwrap();
        let mut roots2 = HashMap::new();
        roots2.insert("lib".to_string(), lib_root.clone());

        // Identical incoming file.
        let sb = std::fs::metadata(&b).unwrap().len();
        let hb = hashing::partial_hash_file(&b).unwrap();
        let m = find_existing_duplicate(&store, &roots2, "card", "DCIM/b.jpg", &b, sb, &hb, None)
            .unwrap();
        assert!(m.is_some());
        assert_eq!(m.unwrap().photo.volume_id, "lib");

        // Different content (same size?) → no match by full hash even if partial differs.
        let sc = std::fs::metadata(&c).unwrap().len();
        let hc = hashing::partial_hash_file(&c).unwrap();
        let m2 = find_existing_duplicate(&store, &roots2, "card", "DCIM/c.jpg", &c, sc, &hc, None)
            .unwrap();
        assert!(m2.is_none());

        // A file is never a duplicate of itself (same volume + relative path is excluded).
        let m3 = find_existing_duplicate(
            &store,
            &roots2,
            "lib",
            "Foto's/2024/a.jpg",
            &b,
            sb,
            &hb,
            None,
        )
        .unwrap();
        assert!(m3.is_none());
    }

    #[test]
    fn same_size_partial_collision_requires_full_hash_match() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        // Construct two files with the same size and identical first/last 64KiB but different middle.
        let mut x = vec![7u8; 200 * 1024];
        let mut y = x.clone();
        y[100 * 1024] = 9;
        let p1 = dir.path().join("x.bin");
        let p2 = dir.path().join("y.bin");
        std::fs::write(&p1, &x).unwrap();
        std::fs::write(&p2, &y).unwrap();
        let size = x.len() as u64;
        let ph1 = hashing::partial_hash_file(&p1).unwrap();
        let ph2 = hashing::partial_hash_file(&p2).unwrap();
        assert_eq!(ph1, ph2, "partial hash must collide for this fixture");
        let t = "2026-12-21T10:00:00Z";
        store
            .upsert_indexed_photo(
                "v",
                "Foto's/Onbekende datum/x.jpg",
                "x.jpg",
                "jpg",
                size,
                1,
                None,
                "none",
                Some(&ph1),
                None,
                t,
            )
            .unwrap();
        // library root contains the same x file at that rel path
        let root = dir.path().join("root");
        std::fs::create_dir_all(root.join("Foto's/Onbekende datum")).unwrap();
        std::fs::write(root.join("Foto's/Onbekende datum/x.jpg"), &x).unwrap();
        let roots = HashMap::from([("v".to_string(), root)]);
        let none = find_existing_duplicate(&store, &roots, "card", "y.bin", &p2, size, &ph2, None)
            .unwrap();
        assert!(
            none.is_none(),
            "same partial hash but different content must not match"
        );
        let some =
            find_existing_duplicate(&store, &roots, "card", "x-copy.bin", &p1, size, &ph1, None)
                .unwrap();
        assert!(some.is_some());
        // x is unchanged; satisfies borrow checker for x/y
        x.clear();
    }

    #[test]
    fn batch_duplicates_marked() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.jpg");
        let b = dir.path().join("b.jpg");
        let c = dir.path().join("c.jpg");
        testutil::write_jpeg(&a, [1, 2, 3]);
        std::fs::copy(&a, &b).unwrap();
        testutil::write_jpeg(&c, [9, 9, 9]);
        let mk = |p: &Path| {
            let size = std::fs::metadata(p).unwrap().len();
            BatchFile {
                rel_path: p.file_name().unwrap().to_string_lossy().to_string(),
                full_path: p.to_path_buf(),
                size_bytes: size,
                partial_hash: hashing::partial_hash_file(p).unwrap(),
                full_hash: None,
            }
        };
        let mut files = vec![mk(&a), mk(&b), mk(&c)];
        let dups = mark_batch_duplicates(&mut files);
        assert_eq!(dups[0], None);
        assert_eq!(dups[1], Some(0));
        assert_eq!(dups[2], None);
    }

    #[test]
    fn a_copy_read_before_is_not_read_completely_again_unless_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let saved = dir.path().join("lib/a.jpg");
        let card = dir.path().join("card/a.jpg");
        testutil::write_jpeg(&saved, [10, 20, 30]);
        testutil::write_jpeg(&card, [10, 20, 30]);
        let meta = std::fs::metadata(&saved).unwrap();
        let partial = hashing::partial_hash_file(&saved).unwrap();
        let id = store
            .upsert_indexed_photo(
                "lib",
                "a.jpg",
                "a.jpg",
                "jpg",
                meta.len(),
                crate::indexer::mtime_ns(&meta),
                None,
                "none",
                Some(&partial),
                None,
                "2026-12-21T10:00:00Z",
            )
            .unwrap();
        // A value a full comparison would reject: shows that none took place.
        store.set_photo_content_hash(id, "read before").unwrap();
        let roots = HashMap::from([("lib".to_string(), dir.path().join("lib"))]);
        let find = || {
            find_existing_duplicate(
                &store,
                &roots,
                "card",
                "a.jpg",
                &card,
                meta.len(),
                &partial,
                None,
            )
            .unwrap()
        };
        assert!(find().is_some());

        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&saved, vec![0u8; meta.len() as usize]).unwrap();
        assert!(find().is_none(), "the saved copy was damaged");
    }
}
