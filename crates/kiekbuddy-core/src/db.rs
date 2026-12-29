//! SQLite store: library index, albums, volumes, drive plan, job journal,
//! settings and events. One connection guarded by the caller (`AppService`).

use std::collections::HashMap;
use std::path::Path;

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::dates::now_utc_iso;
use crate::model::*;
use crate::{CoreError, CoreResult};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS settings(
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS volumes(
  id TEXT PRIMARY KEY,
  serial TEXT,
  label TEXT NOT NULL DEFAULT '',
  worker_name TEXT,
  fs TEXT,
  capacity_bytes INTEGER NOT NULL DEFAULT 0,
  free_bytes INTEGER NOT NULL DEFAULT 0,
  connected INTEGER NOT NULL DEFAULT 0,
  last_letter TEXT,
  last_seen_at TEXT,
  is_removable INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS drives(
  key TEXT PRIMARY KEY CHECK(key IN ('A','B','C','D','E','F')),
  display_name TEXT NOT NULL,
  volume_id TEXT,
  physical_label TEXT,
  active INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS plans(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  created_at TEXT NOT NULL,
  approved_at TEXT,
  status TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS plan_years(
  plan_id INTEGER NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
  year_key TEXT NOT NULL,
  year INTEGER,
  drive_key TEXT NOT NULL,
  est_bytes INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(plan_id, year_key)
);
CREATE TABLE IF NOT EXISTS photos(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  volume_id TEXT NOT NULL,
  rel_path TEXT NOT NULL,
  rel_path_key TEXT NOT NULL,
  filename TEXT NOT NULL,
  ext TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  mtime_ns INTEGER NOT NULL,
  taken_local TEXT,
  taken_year INTEGER,
  taken_month INTEGER,
  date_source TEXT NOT NULL DEFAULT 'none',
  partial_hash TEXT,
  content_hash TEXT,
  gps_lat REAL,
  gps_lon REAL,
  thumb_state TEXT NOT NULL DEFAULT 'none',
  missing INTEGER NOT NULL DEFAULT 0,
  first_seen_at TEXT NOT NULL,
  last_seen_at TEXT NOT NULL,
  UNIQUE(volume_id, rel_path_key)
);
CREATE INDEX IF NOT EXISTS idx_photos_taken ON photos(taken_year, taken_month);
CREATE INDEX IF NOT EXISTS idx_photos_volume ON photos(volume_id, missing);
CREATE INDEX IF NOT EXISTS idx_photos_size ON photos(size_bytes);
CREATE INDEX IF NOT EXISTS idx_photos_partial ON photos(partial_hash);
CREATE INDEX IF NOT EXISTS idx_photos_content ON photos(content_hash);
CREATE TABLE IF NOT EXISTS albums(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  origin TEXT NOT NULL DEFAULT 'worker',
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS album_photos(
  album_id INTEGER NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
  photo_id INTEGER NOT NULL REFERENCES photos(id) ON DELETE CASCADE,
  added_at TEXT NOT NULL,
  PRIMARY KEY(album_id, photo_id)
);
CREATE INDEX IF NOT EXISTS idx_album_photos_photo ON album_photos(photo_id);
CREATE TABLE IF NOT EXISTS jobs(
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  state TEXT NOT NULL,
  source_volume_id TEXT,
  album_id INTEGER,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  finished_at TEXT,
  undone_by_job_id TEXT
);
CREATE TABLE IF NOT EXISTS job_items(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  op TEXT NOT NULL DEFAULT 'copy',
  source_volume_id TEXT,
  source_path TEXT NOT NULL,
  dest_volume_id TEXT,
  dest_path TEXT,
  size_bytes INTEGER NOT NULL DEFAULT 0,
  hash TEXT,
  temp_path TEXT,
  state TEXT NOT NULL,
  decision TEXT,
  error_code TEXT,
  photo_id INTEGER,
  UNIQUE(job_id, seq)
);
CREATE INDEX IF NOT EXISTS idx_job_items_job ON job_items(job_id, state);
CREATE TABLE IF NOT EXISTS events(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id TEXT,
  event_type TEXT NOT NULL,
  payload_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS questions(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  text TEXT NOT NULL,
  context TEXT,
  created_at TEXT NOT NULL,
  resolved_at TEXT,
  answer TEXT
);
"#;

/// Minimal photo row used by the indexer to skip unchanged files quickly.
#[derive(Debug, Clone)]
pub struct ExistingPhoto {
    pub id: i64,
    pub size_bytes: u64,
    pub mtime_ns: i64,
    pub taken_local: Option<String>,
    pub gps_lat: Option<f64>,
    pub gps_lon: Option<f64>,
}

/// A question a user wrote down for the administrator. It is not
/// there when it is asked; it is stored locally and shown in the PIN-protected
/// settings, so it can be answered the next time they talk.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Question {
    pub id: i64,
    pub text: String,
    /// Where it was asked from (e.g. `hulp`, `fotoviewer`, `kaart`).
    pub context: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
    pub answer: Option<String>,
}

/// Row from the `events` table (used for "Vandaag gedaan").
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub id: i64,
    pub job_id: Option<String>,
    pub event_type: String,
    pub payload_json: String,
    pub created_at: String,
}

pub struct Store {
    pub conn: Connection,
}

fn photo_cols() -> &'static str {
    "p.id, p.volume_id, p.rel_path, p.filename, p.ext, p.size_bytes, p.mtime_ns, p.taken_local, \
     p.taken_year, p.taken_month, p.date_source, p.partial_hash, p.content_hash, p.gps_lat, p.gps_lon, p.thumb_state, \
     p.missing, p.first_seen_at, p.last_seen_at, \
     COALESCE((SELECT group_concat(ap.album_id) FROM album_photos ap WHERE ap.photo_id = p.id), '')"
}

fn parse_album_ids(csv: &str) -> Vec<i64> {
    csv.split(',')
        .filter_map(|s| s.trim().parse::<i64>().ok())
        .collect()
}

fn photo_from_row(row: &Row<'_>) -> rusqlite::Result<Photo> {
    let albums: String = row.get(19)?;
    Ok(Photo {
        id: row.get(0)?,
        volume_id: row.get(1)?,
        rel_path: row.get(2)?,
        filename: row.get(3)?,
        ext: row.get(4)?,
        size_bytes: row.get::<_, i64>(5)? as u64,
        mtime_ns: row.get(6)?,
        taken_local: row.get(7)?,
        taken_year: row.get(8)?,
        taken_month: row.get(9)?,
        date_source: row.get(10)?,
        partial_hash: row.get(11)?,
        content_hash: row.get(12)?,
        gps_lat: row.get(13)?,
        gps_lon: row.get(14)?,
        thumb_state: row.get(15)?,
        missing: row.get::<_, i64>(16)? != 0,
        first_seen_at: row.get(17)?,
        last_seen_at: row.get(18)?,
        album_ids: parse_album_ids(&albums),
    })
}

fn volume_from_row(row: &Row<'_>) -> rusqlite::Result<Volume> {
    Ok(Volume {
        id: row.get(0)?,
        serial: row.get(1)?,
        label: row.get(2)?,
        worker_name: row.get(3)?,
        fs: row.get(4)?,
        capacity_bytes: row.get::<_, i64>(5)? as u64,
        free_bytes: row.get::<_, i64>(6)? as u64,
        connected: row.get::<_, i64>(7)? != 0,
        last_letter: row.get(8)?,
        last_seen_at: row.get(9)?,
        is_removable: row.get::<_, i64>(10)? != 0,
    })
}

fn drive_from_row(row: &Row<'_>) -> rusqlite::Result<Drive> {
    Ok(Drive {
        key: row.get(0)?,
        display_name: row.get(1)?,
        volume_id: row.get(2)?,
        physical_label: row.get(3)?,
        active: row.get::<_, i64>(4)? != 0,
    })
}

fn job_from_row(row: &Row<'_>) -> rusqlite::Result<Job> {
    Ok(Job {
        id: row.get(0)?,
        kind: row.get(1)?,
        state: row.get(2)?,
        source_volume_id: row.get(3)?,
        album_id: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        finished_at: row.get(7)?,
        undone_by_job_id: row.get(8)?,
    })
}

fn job_item_from_row(row: &Row<'_>) -> rusqlite::Result<JobItem> {
    let state: String = row.get(11)?;
    Ok(JobItem {
        id: row.get(0)?,
        job_id: row.get(1)?,
        seq: row.get(2)?,
        op: row.get(3)?,
        source_volume_id: row.get(4)?,
        source_path: row.get(5)?,
        dest_volume_id: row.get(6)?,
        dest_path: row.get(7)?,
        size_bytes: row.get::<_, i64>(8)? as u64,
        hash: row.get(9)?,
        temp_path: row.get(10)?,
        state: ItemState::from_str(&state),
        decision: row.get(12)?,
        error_code: row.get(13)?,
        photo_id: row.get(14)?,
    })
}

impl Store {
    /// Open (or create) the database at `path`.
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let store = Store { conn };
        store.init()?;
        Ok(store)
    }

    /// Open an ephemeral database (tests, browser dev fixtures).
    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Store { conn };
        store.init()?;
        Ok(store)
    }

    fn init(&self) -> CoreResult<()> {
        // Wait briefly when another connection is writing (e.g. a background
        // index scan on a separate connection) instead of failing immediately.
        let _ = self.conn.busy_timeout(std::time::Duration::from_secs(20));
        // WAL for file databases; in-memory silently keeps its own journal mode.
        let _ = self.conn.pragma_update(None, "journal_mode", "WAL");
        // NORMAL is safe with WAL and much faster for bulk indexing (thousands
        // of upserts inside one transaction).
        let _ = self.conn.pragma_update(None, "synchronous", "NORMAL");
        self.conn.pragma_update(None, "foreign_keys", "ON")?;
        self.conn.execute_batch(SCHEMA)?;
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .optional()?
            .unwrap_or(0);
        if version < 1 {
            self.conn.execute_batch("PRAGMA user_version = 1;")?;
        }
        if version < 2 {
            // v2: GPS coordinates in the photo index (ignored if the column already exists).
            let _ = self
                .conn
                .execute_batch("ALTER TABLE photos ADD COLUMN gps_lat REAL;");
            let _ = self
                .conn
                .execute_batch("ALTER TABLE photos ADD COLUMN gps_lon REAL;");
            self.conn.execute_batch("PRAGMA user_version = 2;")?;
        }
        if version < 3 {
            // v3: six drive slots (A–F) instead of four. Rebuild the drives table
            // while keeping existing bindings/names/labels.
            let _ = self.conn.execute_batch(
                "PRAGMA foreign_keys = OFF;
                 BEGIN IMMEDIATE;
                 ALTER TABLE drives RENAME TO drives_old;
                 CREATE TABLE drives(
                   key TEXT PRIMARY KEY CHECK(key IN ('A','B','C','D','E','F')),
                   display_name TEXT NOT NULL,
                   volume_id TEXT,
                   physical_label TEXT,
                   active INTEGER NOT NULL DEFAULT 1
                 );
                 INSERT OR IGNORE INTO drives(key, display_name, volume_id, physical_label, active)
                   SELECT key, display_name, volume_id, physical_label, active FROM drives_old;
                 DROP TABLE drives_old;
                 COMMIT;
                 PRAGMA foreign_keys = ON;
                 PRAGMA user_version = 3;",
            );
        }
        if version < 4 {
            // v4: <=0.1.8 exposed multiple mounts of one Linux filesystem
            // (btrfs `...:root` / `...:home`) as separate volumes. Drop empty
            // legacy alias rows; a volume with indexed photos is kept untouched.
            let _ = self.conn.execute_batch(
                "DELETE FROM volumes
                 WHERE id GLOB 'vol:uuid:*:*'
                   AND NOT EXISTS (SELECT 1 FROM photos WHERE photos.volume_id = volumes.id)
                   AND NOT EXISTS (SELECT 1 FROM drives WHERE drives.volume_id = volumes.id);
                 PRAGMA user_version = 4;",
            );
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Settings / metadata
    // ------------------------------------------------------------------

    pub fn get_setting(&self, key: &str) -> CoreResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get::<_, String>(0),
            )
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> CoreResult<()> {
        self.conn.execute(
            "INSERT INTO settings(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Only `"en"` and `"nl"` are supported; anything else falls back to English.
    fn normalize_language(lang: &str) -> String {
        match lang.trim().to_ascii_lowercase().as_str() {
            "nl" | "nl-nl" | "nl-be" => "nl".to_string(),
            _ => "en".to_string(),
        }
    }

    pub fn get_settings(&self) -> CoreResult<Settings> {
        match self.get_setting("app_settings")? {
            Some(json) => match serde_json::from_str::<Settings>(&json) {
                Ok(mut s) => {
                    s.slideshow_seconds = s.slideshow_seconds.clamp(3, 10);
                    s.language = Self::normalize_language(&s.language);
                    // Keep the built-in inbox default localized (English default).
                    if s.inbox_name.trim().is_empty()
                        || s.inbox_name == "Nieuwe foto's"
                        || s.inbox_name == "New photos"
                    {
                        s.inbox_name = if s.language == "nl" {
                            "Nieuwe foto's".to_string()
                        } else {
                            "New photos".to_string()
                        };
                    }
                    Ok(s)
                }
                Err(_) => Ok(Settings::default()),
            },
            None => Ok(Settings::default()),
        }
    }

    pub fn save_settings(&self, s: &Settings) -> CoreResult<()> {
        let mut clamped = s.clone();
        clamped.slideshow_seconds = clamped.slideshow_seconds.clamp(3, 10);
        clamped.language = Self::normalize_language(&clamped.language);
        self.set_setting("app_settings", &serde_json::to_string(&clamped)?)
    }

    // ------------------------------------------------------------------
    // Volumes
    // ------------------------------------------------------------------

    pub fn upsert_volume(&self, v: &Volume) -> CoreResult<()> {
        self.conn.execute(
            "INSERT INTO volumes(id, serial, label, worker_name, fs, capacity_bytes, free_bytes,
                                 connected, last_letter, last_seen_at, is_removable)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                serial = excluded.serial,
                label = excluded.label,
                worker_name = COALESCE(excluded.worker_name, volumes.worker_name),
                fs = excluded.fs,
                capacity_bytes = excluded.capacity_bytes,
                free_bytes = excluded.free_bytes,
                connected = excluded.connected,
                last_letter = COALESCE(excluded.last_letter, volumes.last_letter),
                last_seen_at = COALESCE(excluded.last_seen_at, volumes.last_seen_at),
                is_removable = excluded.is_removable",
            params![
                v.id,
                v.serial,
                v.label,
                v.worker_name,
                v.fs,
                v.capacity_bytes as i64,
                v.free_bytes as i64,
                v.connected as i64,
                v.last_letter,
                v.last_seen_at,
                v.is_removable as i64
            ],
        )?;
        Ok(())
    }

    pub fn get_volume(&self, id: &str) -> CoreResult<Option<Volume>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, serial, label, worker_name, fs, capacity_bytes, free_bytes, connected,
                        last_letter, last_seen_at, is_removable FROM volumes WHERE id = ?1",
                params![id],
                volume_from_row,
            )
            .optional()?)
    }

    pub fn list_volumes(&self) -> CoreResult<Vec<Volume>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, serial, label, worker_name, fs, capacity_bytes, free_bytes, connected,
                    last_letter, last_seen_at, is_removable FROM volumes
             ORDER BY connected DESC, is_removable DESC, last_seen_at DESC, label COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], volume_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_all_volumes_disconnected(&self) -> CoreResult<()> {
        self.conn.execute("UPDATE volumes SET connected = 0", [])?;
        Ok(())
    }

    pub fn delete_volume(&self, id: &str) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM volumes WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn set_volume_worker_name(&self, id: &str, name: Option<&str>) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE volumes SET worker_name = ?2 WHERE id = ?1",
            params![id, name],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Photos
    // ------------------------------------------------------------------

    /// Insert or refresh a photo found by an index scan. Returns the photo id.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_indexed_photo(
        &self,
        volume_id: &str,
        rel_path: &str,
        filename: &str,
        ext: &str,
        size_bytes: u64,
        mtime_ns: i64,
        taken_local: Option<&str>,
        date_source: &str,
        partial_hash: Option<&str>,
        gps: Option<(f64, f64)>,
        seen_at: &str,
    ) -> CoreResult<i64> {
        let rel_key = crate::pathing::rel_path_key(rel_path);
        let (year, month) = crate::dates::year_month_parts(taken_local);
        let (gps_lat, gps_lon) = match gps {
            Some((lat, lon)) => (Some(lat), Some(lon)),
            None => (None, None),
        };
        // Prepared statement cache + RETURNING id (one round trip instead of two).
        let mut stmt = self.conn.prepare_cached(
            "INSERT INTO photos(volume_id, rel_path, rel_path_key, filename, ext, size_bytes, mtime_ns,
                                 taken_local, taken_year, taken_month, date_source, partial_hash,
                                 gps_lat, gps_lon, missing, first_seen_at, last_seen_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 0, ?15, ?15)
             ON CONFLICT(volume_id, rel_path_key) DO UPDATE SET
                rel_path = excluded.rel_path,
                filename = excluded.filename,
                ext = excluded.ext,
                size_bytes = excluded.size_bytes,
                mtime_ns = excluded.mtime_ns,
                taken_local = excluded.taken_local,
                taken_year = excluded.taken_year,
                taken_month = excluded.taken_month,
                date_source = excluded.date_source,
                partial_hash = excluded.partial_hash,
                gps_lat = excluded.gps_lat,
                gps_lon = excluded.gps_lon,
                content_hash = CASE WHEN size_bytes = excluded.size_bytes
                    AND mtime_ns = excluded.mtime_ns THEN content_hash END,
                missing = 0,
                last_seen_at = excluded.last_seen_at
             RETURNING id",
        )?;
        let id: i64 = stmt.query_row(
            params![
                volume_id,
                rel_path,
                rel_key,
                filename,
                ext,
                size_bytes as i64,
                mtime_ns,
                taken_local,
                year,
                month,
                date_source,
                partial_hash,
                gps_lat,
                gps_lon,
                seen_at
            ],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    /// Cheap "seen again" update for an unchanged file during a rescan.
    pub fn touch_photo_seen(&self, photo_id: i64, seen_at: &str) -> CoreResult<()> {
        let mut stmt = self
            .conn
            .prepare_cached("UPDATE photos SET last_seen_at = ?2, missing = 0 WHERE id = ?1")?;
        stmt.execute(params![photo_id, seen_at])?;
        Ok(())
    }

    /// Minimal per-photo data needed to skip unchanged files on a rescan.
    pub fn photos_by_volume(&self, volume_id: &str) -> CoreResult<HashMap<String, ExistingPhoto>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, rel_path_key, size_bytes, mtime_ns, taken_local, gps_lat, gps_lon
             FROM photos WHERE volume_id = ?1",
        )?;
        let rows = stmt.query_map(params![volume_id], |r| {
            Ok((
                r.get::<_, String>(1)?,
                ExistingPhoto {
                    id: r.get(0)?,
                    size_bytes: r.get::<_, i64>(2)? as u64,
                    mtime_ns: r.get(3)?,
                    taken_local: r.get(4)?,
                    gps_lat: r.get(5)?,
                    gps_lon: r.get(6)?,
                },
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (key, photo) = row?;
            out.insert(key, photo);
        }
        Ok(out)
    }

    /// Mark photos of `volume_id` not touched during the scan that started at
    /// `scan_started_at` as missing. Only call this for a volume that was
    /// fully and successfully scanned (never for a disconnected drive).
    pub fn mark_missing_before(&self, volume_id: &str, scan_started_at: &str) -> CoreResult<usize> {
        let n = self.conn.execute(
            "UPDATE photos SET missing = 1 WHERE volume_id = ?1 AND last_seen_at < ?2 AND missing = 0",
            params![volume_id, scan_started_at],
        )?;
        Ok(n)
    }

    /// Like [`mark_missing_before`], but limited to photos below `roots`
    /// (relative folder paths on the volume). An empty `roots` means the whole volume.
    pub fn mark_missing_before_in_roots(
        &self,
        volume_id: &str,
        scan_started_at: &str,
        roots: &[String],
    ) -> CoreResult<usize> {
        let keys: Vec<String> = roots
            .iter()
            .map(|r| crate::pathing::rel_path_key(r))
            .filter(|r| !r.is_empty())
            .collect();
        if keys.is_empty() {
            return self.mark_missing_before(volume_id, scan_started_at);
        }
        let mut sql = String::from(
            "UPDATE photos SET missing = 1 WHERE volume_id = ?1 AND last_seen_at < ?2 AND missing = 0 AND (",
        );
        let mut args: Vec<Value> = vec![
            Value::Text(volume_id.to_string()),
            Value::Text(scan_started_at.to_string()),
        ];
        for (i, key) in keys.iter().enumerate() {
            if i > 0 {
                sql.push_str(" OR ");
            }
            sql.push_str("rel_path_key LIKE ? ESCAPE '\\'");
            let escaped = key
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            args.push(Value::Text(format!("{escaped}/%")));
        }
        sql.push(')');
        let n = self.conn.execute(&sql, params_from_iter(args.iter()))?;
        Ok(n)
    }

    pub fn get_photo(&self, id: i64) -> CoreResult<Option<Photo>> {
        let sql = format!("SELECT {} FROM photos p WHERE p.id = ?1", photo_cols());
        Ok(self
            .conn
            .query_row(&sql, params![id], photo_from_row)
            .optional()?)
    }

    pub fn get_photo_by_path(&self, volume_id: &str, rel_path: &str) -> CoreResult<Option<Photo>> {
        let key = crate::pathing::rel_path_key(rel_path);
        let sql = format!(
            "SELECT {} FROM photos p WHERE p.volume_id = ?1 AND p.rel_path_key = ?2",
            photo_cols()
        );
        Ok(self
            .conn
            .query_row(&sql, params![volume_id, key], photo_from_row)
            .optional()?)
    }

    pub fn set_photo_content_hash(&self, photo_id: i64, hash: &str) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE photos SET content_hash = ?2 WHERE id = ?1",
            params![photo_id, hash],
        )?;
        Ok(())
    }

    pub fn set_photo_thumb_state(&self, photo_id: i64, state: &str) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE photos SET thumb_state = ?2 WHERE id = ?1",
            params![photo_id, state],
        )?;
        Ok(())
    }

    /// Remove a photo row and its album links (used by undo of a copy).
    /// The file was removed by Kiekbuddy: hide it from the library.
    pub fn mark_photo_missing(&self, volume_id: &str, rel_path: &str) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE photos SET missing = 1 WHERE volume_id = ?1 AND rel_path_key = ?2",
            params![volume_id, crate::pathing::rel_path_key(rel_path)],
        )?;
        Ok(())
    }

    /// The file is back (undo of a delete): show it again, albums included.
    pub fn mark_photo_present(&self, volume_id: &str, rel_path: &str) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE photos SET missing = 0 WHERE volume_id = ?1 AND rel_path_key = ?2",
            params![volume_id, crate::pathing::rel_path_key(rel_path)],
        )?;
        Ok(())
    }

    /// The file was renamed by Kiekbuddy: keep its index entry and albums.
    pub fn rename_photo_path(
        &self,
        volume_id: &str,
        old_rel: &str,
        new_rel: &str,
        filename: &str,
    ) -> CoreResult<()> {
        let new_key = crate::pathing::rel_path_key(new_rel);
        // A leftover entry of a file that no longer exists may hold the new name.
        if let Some(stale) = self.get_photo_by_path(volume_id, new_rel)? {
            self.delete_photo(stale.id)?;
        }
        self.conn.execute(
            "UPDATE photos SET rel_path = ?3, rel_path_key = ?4, filename = ?5
             WHERE volume_id = ?1 AND rel_path_key = ?2",
            params![
                volume_id,
                crate::pathing::rel_path_key(old_rel),
                new_rel,
                new_key,
                filename
            ],
        )?;
        Ok(())
    }

    pub fn delete_photo(&self, photo_id: i64) -> CoreResult<()> {
        self.conn.execute(
            "DELETE FROM album_photos WHERE photo_id = ?1",
            params![photo_id],
        )?;
        self.conn
            .execute("DELETE FROM photos WHERE id = ?1", params![photo_id])?;
        Ok(())
    }

    /// Duplicate candidates for incoming content: same size and partial hash,
    /// not missing, excluding an optional `(volume_id, rel_path)` (the file itself).
    pub fn duplicate_candidates(
        &self,
        size_bytes: u64,
        partial_hash: &str,
        exclude_volume_id: Option<&str>,
        exclude_rel_path: Option<&str>,
    ) -> CoreResult<Vec<Photo>> {
        let sql = format!(
            "SELECT {} FROM photos p WHERE p.size_bytes = ?1 AND p.partial_hash = ?2 AND p.missing = 0
             ORDER BY p.id ASC",
            photo_cols()
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![size_bytes as i64, partial_hash], photo_from_row)?;
        let mut out = Vec::new();
        let exclude_key = exclude_rel_path.map(crate::pathing::rel_path_key);
        for p in rows {
            let p = p?;
            if let (Some(ev), Some(ek)) = (exclude_volume_id, exclude_key.as_ref()) {
                if p.volume_id == ev && crate::pathing::rel_path_key(&p.rel_path) == *ek {
                    continue;
                }
            }
            out.push(p);
        }
        Ok(out)
    }

    /// Library query with filters. Order: newest capture date first, unknown dates last.
    pub fn list_photos(&self, filter: &PhotoFilter) -> CoreResult<Vec<Photo>> {
        let mut sql = format!("SELECT {} FROM photos p WHERE p.missing = 0", photo_cols());
        let mut args: Vec<Value> = Vec::new();
        if let Some(album_id) = filter.album_id {
            sql.push_str(" AND EXISTS (SELECT 1 FROM album_photos apf WHERE apf.photo_id = p.id AND apf.album_id = ?)");
            args.push(Value::Integer(album_id));
        }
        if let Some(vol) = &filter.volume_id {
            sql.push_str(" AND p.volume_id = ?");
            args.push(Value::Text(vol.clone()));
        }
        if filter.unknown_date {
            sql.push_str(" AND p.taken_year IS NULL");
        } else {
            if let Some(y) = filter.year {
                sql.push_str(" AND p.taken_year = ?");
                args.push(Value::Integer(y as i64));
            }
            if let Some(m) = filter.month {
                sql.push_str(" AND p.taken_month = ?");
                args.push(Value::Integer(m as i64));
            }
            if let (Some(y), Some(m), Some(d)) = (filter.year, filter.month, filter.day) {
                sql.push_str(" AND substr(p.taken_local, 1, 10) = ?");
                args.push(Value::Text(format!("{y:04}-{m:02}-{d:02}")));
            }
        }
        if let Some(folder) = filter.folder.as_ref() {
            let norm = crate::pathing::normalize_rel(folder).to_lowercase();
            if norm.is_empty() {
                if filter.folder_direct {
                    // Photos directly on the drive root (no folder in rel_path).
                    sql.push_str(" AND p.rel_path_key NOT LIKE '%/%'");
                }
            } else {
                let escaped = norm
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                let prefix = format!("{escaped}/");
                if filter.folder_direct {
                    sql.push_str(
                        " AND p.rel_path_key LIKE ? ESCAPE '\\' AND p.rel_path_key NOT LIKE ? ESCAPE '\\'",
                    );
                    args.push(Value::Text(format!("{prefix}%")));
                    args.push(Value::Text(format!("{prefix}%/%")));
                } else {
                    sql.push_str(" AND p.rel_path_key LIKE ? ESCAPE '\\'");
                    args.push(Value::Text(format!("{prefix}%")));
                }
            }
        }
        if let Some(q) = filter
            .search
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" AND (p.filename LIKE ? ESCAPE '\\' OR p.rel_path LIKE ? ESCAPE '\\')");
            let escaped = q
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pat = format!("%{escaped}%");
            args.push(Value::Text(pat.clone()));
            args.push(Value::Text(pat));
        }
        // Undated photos stay together per folder: the folder is often the only
        // clue to what they are. (`rtrim(..)` is the path without the file name.)
        sql.push_str(
            " ORDER BY (p.taken_local IS NULL), p.taken_local DESC,
              CASE WHEN p.taken_local IS NULL THEN p.volume_id END,
              CASE WHEN p.taken_local IS NULL
                   THEN lower(rtrim(p.rel_path, replace(p.rel_path, '/', ''))) END,
              p.id DESC",
        );
        let limit = filter.limit.unwrap_or(crate::DEFAULT_LIBRARY_LIMIT).max(1);
        let offset = filter.offset.unwrap_or(0).max(0);
        sql.push_str(" LIMIT ? OFFSET ?");
        args.push(Value::Integer(limit));
        args.push(Value::Integer(offset));
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args.iter()), photo_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// The sizes of all known photos: a file with another size is surely new.
    pub fn photo_sizes(&self) -> CoreResult<std::collections::HashSet<u64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT size_bytes FROM photos WHERE missing = 0")?;
        let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
        Ok(rows
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|n| n.max(0) as u64)
            .collect())
    }

    /// Whether this drive's photos were ever read, also when none are left.
    pub fn is_indexed(&self, volume_id: &str) -> CoreResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM photos WHERE volume_id = ?1)",
            [volume_id],
            |r| r.get(0),
        )?)
    }

    pub fn count_photos(&self) -> CoreResult<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM photos WHERE missing = 0", [], |r| {
                r.get(0)
            })?)
    }

    /// Number of indexed photos without a reliable capture date.
    pub fn count_unknown_date_photos(&self) -> CoreResult<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM photos WHERE missing = 0 AND taken_year IS NULL",
            [],
            |r| r.get(0),
        )?)
    }

    /// Distinct years (with month counts) that have photos — for the year filter.
    pub fn photo_years(&self) -> CoreResult<Vec<(i32, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT taken_year, COUNT(*) FROM photos WHERE missing = 0 AND taken_year IS NOT NULL
             GROUP BY taken_year ORDER BY taken_year DESC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Relative paths of all indexed (non-missing) photos on a drive. Used by
    /// the folder browser to build its folder list and counts from the index
    /// (so offline drives remain browsable too).
    pub fn photo_rel_paths(&self, volume_id: &str) -> CoreResult<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT rel_path FROM photos WHERE missing = 0 AND volume_id = ?1 ORDER BY rel_path",
        )?;
        let rows = stmt.query_map(params![volume_id], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Distinct (year, month) pairs with photo counts — for the date picker.
    pub fn photo_months(&self) -> CoreResult<Vec<(i32, u32, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT taken_year, taken_month, COUNT(*) FROM photos
             WHERE missing = 0 AND taken_year IS NOT NULL AND taken_month IS NOT NULL
             GROUP BY taken_year, taken_month ORDER BY taken_year DESC, taken_month DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, u32>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Distinct (year, month, day) triples with photo counts for the day
    /// picker below the month grid.
    pub fn photo_days(&self) -> CoreResult<Vec<(i32, u32, u32, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT taken_year, taken_month, CAST(substr(taken_local, 9, 2) AS INTEGER) AS d, COUNT(*)
             FROM photos
             WHERE missing = 0 AND taken_year IS NOT NULL AND taken_month IS NOT NULL
               AND taken_local IS NOT NULL AND length(taken_local) >= 10
             GROUP BY taken_year, taken_month, d
             ORDER BY taken_year DESC, taken_month DESC, d DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i32>(0)?,
                r.get::<_, u32>(1)?,
                r.get::<_, u32>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// All indexed (non-missing) photos somewhere with this full content hash.
    /// Returns (volume_id, rel_path) so the service can check that the file still exists.
    pub fn photos_by_content_hash(&self, hash: &str) -> CoreResult<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT volume_id, rel_path FROM photos WHERE missing = 0 AND content_hash = ?1",
        )?;
        let rows = stmt.query_map([hash], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Photo counts per volume id (non-missing).
    pub fn photo_counts_by_volume(&self) -> CoreResult<Vec<(String, i64, u64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT volume_id, COUNT(*), COALESCE(SUM(size_bytes), 0) FROM photos WHERE missing = 0
             GROUP BY volume_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)? as u64,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ------------------------------------------------------------------
    // Albums
    // ------------------------------------------------------------------

    /// Create an album or return the existing one (case-insensitive name match).
    pub fn create_album(&self, name: &str, origin: &str) -> CoreResult<Album> {
        let clean = name.trim();
        if clean.is_empty() {
            return Err(CoreError::InvalidInput("album name is empty".to_string()));
        }
        if let Some(existing) = self.find_album_by_name(clean)? {
            return Ok(existing);
        }
        let now = now_utc_iso();
        self.conn.execute(
            "INSERT INTO albums(name, origin, created_at) VALUES(?1, ?2, ?3)",
            params![clean, origin, now],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(Album {
            id,
            name: clean.to_string(),
            origin: origin.to_string(),
            created_at: now,
            photo_count: 0,
        })
    }

    pub fn find_album_by_name(&self, name: &str) -> CoreResult<Option<Album>> {
        Ok(self
            .conn
            .query_row(
                "SELECT a.id, a.name, a.origin, a.created_at,
                        (SELECT COUNT(*) FROM album_photos ap JOIN photos p ON p.id = ap.photo_id
                          WHERE ap.album_id = a.id AND p.missing = 0)
                 FROM albums a WHERE a.name = ?1 COLLATE NOCASE",
                params![name.trim()],
                album_from_row,
            )
            .optional()?)
    }

    pub fn get_album(&self, id: i64) -> CoreResult<Option<Album>> {
        Ok(self
            .conn
            .query_row(
                "SELECT a.id, a.name, a.origin, a.created_at,
                        (SELECT COUNT(*) FROM album_photos ap JOIN photos p ON p.id = ap.photo_id
                          WHERE ap.album_id = a.id AND p.missing = 0)
                 FROM albums a WHERE a.id = ?1",
                params![id],
                album_from_row,
            )
            .optional()?)
    }

    pub fn list_albums(&self) -> CoreResult<Vec<Album>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.name, a.origin, a.created_at,
                    (SELECT COUNT(*) FROM album_photos ap JOIN photos p ON p.id = ap.photo_id
                      WHERE ap.album_id = a.id AND p.missing = 0)
             FROM albums a ORDER BY a.name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], album_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn add_photo_to_album(&self, album_id: i64, photo_id: i64) -> CoreResult<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO album_photos(album_id, photo_id, added_at) VALUES(?1, ?2, ?3)",
            params![album_id, photo_id, now_utc_iso()],
        )?;
        Ok(())
    }

    pub fn remove_photo_from_album(&self, album_id: i64, photo_id: i64) -> CoreResult<()> {
        self.conn.execute(
            "DELETE FROM album_photos WHERE album_id = ?1 AND photo_id = ?2",
            params![album_id, photo_id],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Drives and plan
    // ------------------------------------------------------------------

    pub fn upsert_drive(&self, d: &Drive) -> CoreResult<()> {
        self.conn.execute(
            "INSERT INTO drives(key, display_name, volume_id, physical_label, active)
             VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(key) DO UPDATE SET
                display_name = excluded.display_name,
                volume_id = excluded.volume_id,
                physical_label = excluded.physical_label,
                active = excluded.active",
            params![
                d.key,
                d.display_name,
                d.volume_id,
                d.physical_label,
                d.active as i64
            ],
        )?;
        Ok(())
    }

    pub fn list_drives(&self) -> CoreResult<Vec<Drive>> {
        let mut stmt = self.conn.prepare(
            "SELECT key, display_name, volume_id, physical_label, active FROM drives ORDER BY key",
        )?;
        let rows = stmt.query_map([], drive_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_drive(&self, key: &str) -> CoreResult<Option<Drive>> {
        Ok(self
            .conn
            .query_row(
                "SELECT key, display_name, volume_id, physical_label, active FROM drives WHERE key = ?1",
                params![key],
                drive_from_row,
            )
            .optional()?)
    }

    /// Ensure drive slots A–D exist (inactive extras).
    pub fn ensure_default_drives(&self) -> CoreResult<()> {
        let existing = self.list_drives()?;
        for (i, key) in ["A", "B", "C", "D", "E", "F"].iter().enumerate() {
            if !existing.iter().any(|d| d.key == *key) {
                let active = i < 3; // A–C proposed by default; D–F are optional extra slots
                self.upsert_drive(&Drive {
                    key: key.to_string(),
                    display_name: format!("Schijf {key}"),
                    volume_id: None,
                    physical_label: None,
                    active,
                })?;
            }
        }
        Ok(())
    }

    /// Bind a drive slot to a volume and optional physical label.
    pub fn bind_drive(
        &self,
        key: &str,
        volume_id: Option<&str>,
        physical_label: Option<&str>,
    ) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE drives SET volume_id = ?2, physical_label = ?3 WHERE key = ?1",
            params![key, volume_id, physical_label],
        )?;
        Ok(())
    }

    /// Save a draft plan (inactive). Returns the new plan.
    pub fn save_draft_plan(&self, entries: &[PlanYear]) -> CoreResult<Plan> {
        let now = now_utc_iso();
        self.conn.execute(
            "INSERT INTO plans(created_at, approved_at, status, active) VALUES(?1, NULL, 'draft', 0)",
            params![now],
        )?;
        let id = self.conn.last_insert_rowid();
        for e in entries {
            self.conn.execute(
                "INSERT INTO plan_years(plan_id, year_key, year, drive_key, est_bytes)
                 VALUES(?1, ?2, ?3, ?4, ?5)",
                params![id, e.year_key, e.year, e.drive_key, e.est_bytes as i64],
            )?;
        }
        Ok(Plan {
            id,
            created_at: now,
            approved_at: None,
            status: "draft".to_string(),
            active: false,
        })
    }

    /// Approve a plan and make it the single active plan.
    pub fn approve_plan(&self, plan_id: i64) -> CoreResult<()> {
        let now = now_utc_iso();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("UPDATE plans SET active = 0", [])?;
        tx.execute(
            "UPDATE plans SET status = 'approved', active = 1, approved_at = COALESCE(approved_at, ?2) WHERE id = ?1",
            params![plan_id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_plan(&self, plan_id: i64) -> CoreResult<Option<ActivePlan>> {
        let plan = self
            .conn
            .query_row(
                "SELECT id, created_at, approved_at, status, active FROM plans WHERE id = ?1",
                params![plan_id],
                plan_from_row,
            )
            .optional()?;
        let Some(plan) = plan else { return Ok(None) };
        let mut stmt = self.conn.prepare(
            "SELECT year_key, year, drive_key, est_bytes FROM plan_years WHERE plan_id = ?1
             ORDER BY (year IS NULL), year ASC",
        )?;
        let years = stmt
            .query_map(params![plan_id], |r| {
                Ok(PlanYear {
                    year_key: r.get(0)?,
                    year: r.get(1)?,
                    drive_key: r.get(2)?,
                    est_bytes: r.get::<_, i64>(3)? as u64,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(ActivePlan { plan, years }))
    }

    pub fn active_plan(&self) -> CoreResult<Option<ActivePlan>> {
        let id: Option<i64> = self
            .conn
            .query_row("SELECT id FROM plans WHERE active = 1 LIMIT 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        match id {
            Some(id) => self.get_plan(id),
            None => Ok(None),
        }
    }

    // ------------------------------------------------------------------
    // Jobs / journal
    // ------------------------------------------------------------------

    pub fn create_job(
        &self,
        kind: &str,
        source_volume_id: Option<&str>,
        album_id: Option<i64>,
    ) -> CoreResult<Job> {
        let now = now_utc_iso();
        let id = uuid::Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO jobs(id, kind, state, source_volume_id, album_id, created_at, updated_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                id,
                kind,
                job_state::RUNNING,
                source_volume_id,
                album_id,
                now
            ],
        )?;
        Ok(Job {
            id,
            kind: kind.to_string(),
            state: job_state::RUNNING.to_string(),
            source_volume_id: source_volume_id.map(|s| s.to_string()),
            album_id,
            created_at: now.clone(),
            updated_at: now,
            finished_at: None,
            undone_by_job_id: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_job_item(
        &self,
        job_id: &str,
        seq: i64,
        source_volume_id: &str,
        source_path: &str,
        dest_volume_id: Option<&str>,
        dest_path: Option<&str>,
        size_bytes: u64,
        state: ItemState,
        decision: Option<&str>,
    ) -> CoreResult<i64> {
        self.conn.execute(
            "INSERT INTO job_items(job_id, seq, op, source_volume_id, source_path, dest_volume_id,
                                   dest_path, size_bytes, state, decision)
             VALUES(?1, ?2, 'copy', ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                job_id,
                seq,
                source_volume_id,
                source_path,
                dest_volume_id,
                dest_path,
                size_bytes as i64,
                state.as_str(),
                decision
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn job_items(&self, job_id: &str) -> CoreResult<Vec<JobItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, job_id, seq, op, source_volume_id, source_path, dest_volume_id, dest_path,
                    size_bytes, hash, temp_path, state, decision, error_code, photo_id
             FROM job_items WHERE job_id = ?1 ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map(params![job_id], job_item_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn update_job_item(&self, item: &JobItem) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE job_items SET dest_volume_id = ?2, dest_path = ?3, size_bytes = ?4, hash = ?5,
                    temp_path = ?6, state = ?7, decision = ?8, error_code = ?9, photo_id = ?10,
                    op = ?11
             WHERE id = ?1",
            params![
                item.id,
                item.dest_volume_id,
                item.dest_path,
                item.size_bytes as i64,
                item.hash,
                item.temp_path,
                item.state.as_str(),
                item.decision,
                item.error_code,
                item.photo_id,
                item.op
            ],
        )?;
        Ok(())
    }

    pub fn set_job_state(&self, job_id: &str, state: &str, finished: bool) -> CoreResult<()> {
        let now = now_utc_iso();
        if finished {
            self.conn.execute(
                "UPDATE jobs SET state = ?2, updated_at = ?3, finished_at = COALESCE(finished_at, ?3) WHERE id = ?1",
                params![job_id, state, now],
            )?;
        } else {
            self.conn.execute(
                "UPDATE jobs SET state = ?2, updated_at = ?3, finished_at = NULL WHERE id = ?1",
                params![job_id, state, now],
            )?;
        }
        Ok(())
    }

    pub fn get_job(&self, job_id: &str) -> CoreResult<Option<Job>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, kind, state, source_volume_id, album_id, created_at, updated_at, finished_at, undone_by_job_id
                 FROM jobs WHERE id = ?1",
                params![job_id],
                job_from_row,
            )
            .optional()?)
    }

    pub fn list_jobs(&self, limit: i64) -> CoreResult<Vec<Job>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, state, source_volume_id, album_id, created_at, updated_at, finished_at, undone_by_job_id
             FROM jobs ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1)], job_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_job_undone(&self, job_id: &str, undo_job_id: &str) -> CoreResult<()> {
        let now = now_utc_iso();
        self.conn.execute(
            "UPDATE jobs SET state = 'undone', undone_by_job_id = ?2, updated_at = ?3, finished_at = COALESCE(finished_at, ?3) WHERE id = ?1",
            params![job_id, undo_job_id, now],
        )?;
        Ok(())
    }

    pub fn add_event(
        &self,
        job_id: Option<&str>,
        event_type: &str,
        payload_json: &str,
    ) -> CoreResult<()> {
        self.conn.execute(
            "INSERT INTO events(job_id, event_type, payload_json, created_at) VALUES(?1, ?2, ?3, ?4)",
            params![job_id, event_type, payload_json, now_utc_iso()],
        )?;
        Ok(())
    }

    pub fn list_events(&self, limit: i64) -> CoreResult<Vec<Event>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, job_id, event_type, payload_json, created_at FROM events ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.max(1)], |r| {
            Ok(Event {
                id: r.get(0)?,
                job_id: r.get(1)?,
                event_type: r.get(2)?,
                payload_json: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
    // ------------------------------------------------------------------
    // Questions for the administrator
    // ------------------------------------------------------------------

    /// Store a new question from a user. Empty text is refused.
    pub fn add_question(&self, text: &str, context: Option<&str>) -> CoreResult<Question> {
        let clean = text.trim();
        if clean.is_empty() {
            return Err(CoreError::InvalidInput("question is empty".to_string()));
        }
        let now = now_utc_iso();
        self.conn.execute(
            "INSERT INTO questions(text, context, created_at) VALUES(?1, ?2, ?3)",
            params![clean, context, now],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(Question {
            id,
            text: clean.to_string(),
            context: context.map(|c| c.to_string()),
            created_at: now,
            resolved_at: None,
            answer: None,
        })
    }

    /// List questions: open ones first (newest first), optionally including
    /// the ones the worker has already handled.
    pub fn list_questions(&self, include_resolved: bool) -> CoreResult<Vec<Question>> {
        let sql = if include_resolved {
            "SELECT id, text, context, created_at, resolved_at, answer FROM questions
             ORDER BY (resolved_at IS NOT NULL), id DESC"
        } else {
            "SELECT id, text, context, created_at, resolved_at, answer FROM questions
             WHERE resolved_at IS NULL ORDER BY id DESC"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            Ok(Question {
                id: r.get(0)?,
                text: r.get(1)?,
                context: r.get(2)?,
                created_at: r.get(3)?,
                resolved_at: r.get(4)?,
                answer: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Mark a question as handled, optionally with a short note.
    pub fn resolve_question(&self, id: i64, answer: Option<&str>) -> CoreResult<()> {
        let n = self.conn.execute(
            "UPDATE questions SET resolved_at = ?2, answer = COALESCE(?3, answer) WHERE id = ?1",
            params![id, now_utc_iso(), answer],
        )?;
        if n == 0 {
            return Err(CoreError::NotFound(format!("question {id}")));
        }
        Ok(())
    }

    /// Number of questions still waiting for the worker.
    pub fn open_question_count(&self) -> CoreResult<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM questions WHERE resolved_at IS NULL",
            [],
            |r| r.get(0),
        )?)
    }
}

fn album_from_row(row: &Row<'_>) -> rusqlite::Result<Album> {
    Ok(Album {
        id: row.get(0)?,
        name: row.get(1)?,
        origin: row.get(2)?,
        created_at: row.get(3)?,
        photo_count: row.get(4)?,
    })
}

fn plan_from_row(row: &Row<'_>) -> rusqlite::Result<Plan> {
    Ok(Plan {
        id: row.get(0)?,
        created_at: row.get(1)?,
        approved_at: row.get(2)?,
        status: row.get(3)?,
        active: row.get::<_, i64>(4)? != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn settings_roundtrip_with_defaults() {
        let s = memory();
        let d = s.get_settings().unwrap();
        assert_eq!(d.slideshow_seconds, 5);
        assert_eq!(d.worker_name, "");
        assert_eq!(d.language, "en");
        let mut s2 = d.clone();
        s2.worker_name = "Sam".into();
        s2.worker_email = "beheerder@example.nl".into();
        s2.slideshow_seconds = 99; // clamped to 10
        s2.language = "NL-be".into();
        s.save_settings(&s2).unwrap();
        let back = s.get_settings().unwrap();
        assert_eq!(back.worker_name, "Sam");
        assert_eq!(back.slideshow_seconds, 10);
        assert_eq!(back.language, "nl");
        // English is the default and the fallback for unsupported languages.
        s2.language = "fr".into();
        s.save_settings(&s2).unwrap();
        assert_eq!(s.get_settings().unwrap().language, "en");
    }

    #[test]
    fn volume_upsert_keeps_worker_name() {
        let s = memory();
        let v = Volume {
            id: "fake:A".into(),
            serial: None,
            label: "Foto-HDD".into(),
            worker_name: Some("Schijf A · 2012–2017".into()),
            fs: Some("NTFS".into()),
            capacity_bytes: 1000,
            free_bytes: 500,
            connected: true,
            last_letter: Some("D".into()),
            last_seen_at: Some("2026-12-21T10:00:00Z".into()),
            is_removable: true,
        };
        s.upsert_volume(&v).unwrap();
        let mut v2 = v.clone();
        v2.worker_name = None;
        v2.connected = false;
        v2.free_bytes = 400;
        s.upsert_volume(&v2).unwrap();
        let got = s.get_volume("fake:A").unwrap().unwrap();
        assert_eq!(got.worker_name.as_deref(), Some("Schijf A · 2012–2017"));
        assert!(!got.connected);
        assert_eq!(got.free_bytes, 400);
        assert_eq!(got.display_name(), "Schijf A · 2012–2017");
    }

    #[test]
    fn photo_upsert_list_filter_and_missing() {
        let s = memory();
        let t1 = "2026-12-21T10:00:00Z";
        let id1 = s
            .upsert_indexed_photo(
                "v1",
                "Foto's/2024/2024-07/a.jpg",
                "a.jpg",
                "jpg",
                100,
                1,
                Some("2024-07-14T10:00:00"),
                "exif",
                Some("p1"),
                None,
                t1,
            )
            .unwrap();
        let id2 = s
            .upsert_indexed_photo(
                "v1",
                "Foto's/Onbekende datum/b.jpg",
                "b.jpg",
                "jpg",
                200,
                2,
                None,
                "none",
                Some("p2"),
                None,
                "2026-12-21T10:00:01Z",
            )
            .unwrap();
        // re-upsert same path keeps id
        let id1b = s
            .upsert_indexed_photo(
                "v1",
                "Foto's/2024/2024-07/a.jpg",
                "a.jpg",
                "jpg",
                100,
                1,
                Some("2024-07-14T10:00:00"),
                "exif",
                Some("p1"),
                None,
                "2026-12-21T10:00:02Z",
            )
            .unwrap();
        assert_eq!(id1, id1b);

        let all = s.list_photos(&PhotoFilter::default()).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, id1); // dated first, newest first
        assert_eq!(all[1].id, id2);

        let unknown = s
            .list_photos(&PhotoFilter {
                unknown_date: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0].filename, "b.jpg");

        let y2024 = s
            .list_photos(&PhotoFilter {
                year: Some(2024),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(y2024.len(), 1);

        let search = s
            .list_photos(&PhotoFilter {
                search: Some("B.JPG".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(search.len(), 1);

        let album = s.create_album("Vakantie 2025", "worker").unwrap();
        s.add_photo_to_album(album.id, id1).unwrap();
        let in_album = s
            .list_photos(&PhotoFilter {
                album_id: Some(album.id),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(in_album.len(), 1);
        assert_eq!(in_album[0].album_ids, vec![album.id]);
        let al = s.list_albums().unwrap();
        assert_eq!(al[0].photo_count, 1);

        // mark missing: only photos with last_seen before scan start
        let n = s.mark_missing_before("v1", "2026-12-21T10:00:02Z").unwrap();
        assert_eq!(n, 1);
        // Missing photos are kept as rows but never listed or counted.
        assert_eq!(s.count_photos().unwrap(), 1);
        assert_eq!(s.list_photos(&PhotoFilter::default()).unwrap().len(), 1);
    }

    #[test]
    fn album_names_case_insensitive() {
        let s = memory();
        let a = s.create_album("Vakantie 2026", "worker").unwrap();
        let b = s.create_album("vakantie 2026", "client").unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(s.list_albums().unwrap().len(), 1);
        assert!(s.create_album("   ", "worker").is_err());
    }

    #[test]
    fn six_drive_slots_are_available() {
        let s = memory();
        s.ensure_default_drives().unwrap();
        let drives = s.list_drives().unwrap();
        assert_eq!(
            drives.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(),
            vec!["A", "B", "C", "D", "E", "F"]
        );
        // Binding a volume to the new slot E works and survives list_drives.
        s.bind_drive("E", Some("fake:E"), Some("E · 2026")).unwrap();
        let e = s.get_drive("E").unwrap().unwrap();
        assert_eq!(e.volume_id.as_deref(), Some("fake:E"));
        assert_eq!(e.physical_label.as_deref(), Some("E · 2026"));
        // Invalid slot keys are still refused by the CHECK constraint.
        let bad = Drive {
            key: "G".into(),
            display_name: "x".into(),
            volume_id: None,
            physical_label: None,
            active: true,
        };
        assert!(s.upsert_drive(&bad).is_err());
    }

    #[test]
    fn plan_draft_approve_and_active() {
        let s = memory();
        let entries = vec![
            PlanYear {
                year_key: "2024".into(),
                year: Some(2024),
                drive_key: "A".into(),
                est_bytes: 10,
            },
            PlanYear {
                year_key: "unknown".into(),
                year: None,
                drive_key: "D".into(),
                est_bytes: 2,
            },
        ];
        let p1 = s.save_draft_plan(&entries).unwrap();
        assert_eq!(p1.status, "draft");
        assert!(s.active_plan().unwrap().is_none());
        s.approve_plan(p1.id).unwrap();
        let active = s.active_plan().unwrap().unwrap();
        assert_eq!(active.plan.id, p1.id);
        assert_eq!(active.drive_for_year(2024), Some("A"));
        assert_eq!(active.drive_for_year(2025), None);
        assert_eq!(active.drive_for_date(None), Some("D"));

        let p2 = s.save_draft_plan(&entries).unwrap();
        s.approve_plan(p2.id).unwrap();
        let active = s.active_plan().unwrap().unwrap();
        assert_eq!(active.plan.id, p2.id);
    }

    #[test]
    fn questions_roundtrip_and_resolve() {
        let s = memory();
        assert_eq!(s.open_question_count().unwrap(), 0);
        assert!(s.add_question("   ", Some("hulp")).is_err());
        let q1 = s
            .add_question("  Hoe maak ik een nieuwe map?  ", Some("kaart"))
            .unwrap();
        assert_eq!(q1.text, "Hoe maak ik een nieuwe map?");
        assert_eq!(q1.context.as_deref(), Some("kaart"));
        assert!(q1.resolved_at.is_none());
        let q2 = s
            .add_question("Waar staat mijn foto van Parijs?", Some("hulp"))
            .unwrap();
        assert_eq!(s.open_question_count().unwrap(), 2);
        let open = s.list_questions(false).unwrap();
        assert_eq!(open.len(), 2);
        assert_eq!(open[0].id, q2.id, "newest first");
        s.resolve_question(q1.id, Some("Onder Nieuwe map."))
            .unwrap();
        assert_eq!(s.open_question_count().unwrap(), 1);
        let open = s.list_questions(false).unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, q2.id);
        let all = s.list_questions(true).unwrap();
        assert_eq!(all.len(), 2);
        let resolved = all.iter().find(|q| q.id == q1.id).unwrap();
        assert!(resolved.resolved_at.is_some());
        assert_eq!(resolved.answer.as_deref(), Some("Onder Nieuwe map."));
        assert!(s.resolve_question(9999, None).is_err());
    }

    #[test]
    fn job_journal_roundtrip() {
        let s = memory();
        let job = s.create_job("ingest", Some("fake:card"), None).unwrap();
        let item_id = s
            .add_job_item(
                &job.id,
                0,
                "fake:card",
                "DCIM/a.jpg",
                Some("fake:A"),
                Some("Foto's/2024/2024-07/a.jpg"),
                5,
                ItemState::Pending,
                None,
            )
            .unwrap();
        let mut items = s.job_items(&job.id).unwrap();
        assert_eq!(items.len(), 1);
        items[0].state = ItemState::Done;
        items[0].hash = Some("abc".into());
        items[0].photo_id = Some(42);
        s.update_job_item(&items[0]).unwrap();
        let again = s.job_items(&job.id).unwrap();
        assert_eq!(again[0].id, item_id);
        assert_eq!(again[0].state, ItemState::Done);
        assert_eq!(again[0].hash.as_deref(), Some("abc"));
        s.set_job_state(&job.id, job_state::DONE, true).unwrap();
        let j = s.get_job(&job.id).unwrap().unwrap();
        assert_eq!(j.state, "done");
        assert!(j.finished_at.is_some());
        s.add_event(Some(&job.id), "ingest_done", "{}").unwrap();
        assert_eq!(s.list_events(10).unwrap().len(), 1);
    }
}
