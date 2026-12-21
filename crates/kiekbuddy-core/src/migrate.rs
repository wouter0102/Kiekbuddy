//! One-time migration from the previous app name (Fotomap) to Kiekbuddy.
//!
//! Existing installs keep their library, settings, questions, thumbnails and
//! log: the legacy data directory is moved next to the new one and the
//! database/log files inside are renamed. Runs before the database is opened.

use std::path::Path;

use crate::DB_FILE_NAME;

/// Legacy directory name used by Fotomap inside the app data / cache folder.
const LEGACY_DIR: &str = "Fotomap";

/// Move `<parent>/Fotomap` to `new_dir` and rename the legacy database and
/// log files inside it. Does nothing when the new directory already exists
/// or there is nothing to migrate. Never overwrites existing files.
pub fn migrate_legacy_data_dir(new_dir: &Path) {
    let Some(parent) = new_dir.parent() else {
        return;
    };
    let legacy = parent.join(LEGACY_DIR);
    if !legacy.is_dir() || new_dir.exists() {
        return;
    }
    if std::fs::rename(&legacy, new_dir).is_err() {
        return;
    }
    let files = [
        ("fotomap.db", DB_FILE_NAME),
        ("fotomap.db-wal", "kiekbuddy.db-wal"),
        ("fotomap.db-shm", "kiekbuddy.db-shm"),
    ];
    for (from, to) in files {
        let src = new_dir.join(from);
        let dst = new_dir.join(to);
        if src.exists() && !dst.exists() {
            let _ = std::fs::rename(src, dst);
        }
    }
    let logs = new_dir.join("logs");
    for (from, to) in [
        ("fotomap.log", "kiekbuddy.log"),
        ("fotomap.1.log", "kiekbuddy.1.log"),
    ] {
        let src = logs.join(from);
        let dst = logs.join(to);
        if src.exists() && !dst.exists() {
            let _ = std::fs::rename(src, dst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_data_directory_and_file_names() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("Fotomap");
        std::fs::create_dir_all(legacy.join("logs")).unwrap();
        std::fs::create_dir_all(legacy.join("thumbs")).unwrap();
        std::fs::write(legacy.join("fotomap.db"), b"db").unwrap();
        std::fs::write(legacy.join("fotomap.db-wal"), b"wal").unwrap();
        std::fs::write(legacy.join("logs/fotomap.log"), b"log").unwrap();
        std::fs::write(legacy.join("thumbs/keep.txt"), b"x").unwrap();

        let target = root.path().join("Kiekbuddy");
        migrate_legacy_data_dir(&target);

        assert!(!legacy.exists());
        assert_eq!(std::fs::read(target.join(DB_FILE_NAME)).unwrap(), b"db");
        assert_eq!(
            std::fs::read(target.join("kiekbuddy.db-wal")).unwrap(),
            b"wal"
        );
        assert_eq!(
            std::fs::read(target.join("logs/kiekbuddy.log")).unwrap(),
            b"log"
        );
        assert!(!target.join("fotomap.db").exists());
        assert!(target.join("thumbs/keep.txt").exists());

        // Running again (new directory exists) never overwrites or fails.
        migrate_legacy_data_dir(&target);
        assert_eq!(std::fs::read(target.join(DB_FILE_NAME)).unwrap(), b"db");
    }

    #[test]
    fn migration_is_a_no_op_when_nothing_is_there() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("Kiekbuddy");
        migrate_legacy_data_dir(&target);
        assert!(!target.exists());
    }

    #[test]
    fn migration_never_overwrites_an_existing_new_directory() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("Fotomap");
        let target = root.path().join("Kiekbuddy");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(legacy.join("fotomap.db"), b"old").unwrap();
        std::fs::write(target.join(DB_FILE_NAME), b"new").unwrap();

        migrate_legacy_data_dir(&target);

        assert!(legacy.exists(), "left untouched for manual inspection");
        assert_eq!(std::fs::read(target.join(DB_FILE_NAME)).unwrap(), b"new");
    }
}
