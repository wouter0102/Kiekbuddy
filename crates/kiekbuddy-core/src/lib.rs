//! Kiekbuddy core: all domain logic, UI-agnostic and OS-agnostic.
//!
//! The crate is organised around a small set of modules:
//! - [`model`] — plain data types shared with the UI
//! - [`db`] — SQLite store (library index, albums, drive plan, job journal, settings)
//! - [`hashing`] / [`exif`] / [`dates`] — photo file inspection
//! - [`pathing`] — immutable date-based physical layout rules
//! - [`planner`] — year → drive plan proposal and approval
//! - [`indexer`] — read-only in-place indexing of a volume
//! - [`duplicates`] — exact duplicate detection (size → partial hash → full hash)
//! - [`copy`] — verified copy engine with journal, resume, collisions and undo
//! - [`wizard`] — ingest wizard state machine
//! - [`viewer`] — photo viewer state machine
//! - [`auth`] — worker PIN (Argon2id)
//! - [`inventory`] — parse the PowerShell inventory report
//! - [`service`] — `AppService`, the single facade used by the desktop shell
//! - [`platform`] — traits the shell injects (volumes, eject, thumbs)

pub mod auth;
pub mod copy;
pub mod dates;
pub mod db;
pub mod duplicates;
pub mod error;
pub mod exif;
pub mod hashing;
pub mod indexer;
pub mod inventory;
pub mod logging;
pub mod migrate;
pub mod model;
pub mod pathing;
pub mod planner;
pub mod platform;
pub mod service;
pub mod task;
pub mod testutil;
pub mod video;
pub mod viewer;
pub mod wizard;

pub use error::{CoreError, CoreResult};
pub use service::AppService;

/// Default file name of the SQLite database inside the app data directory.
pub const DB_FILE_NAME: &str = "kiekbuddy.db";
/// Maximum number of photos returned by an unpaginated library query.
pub const DEFAULT_LIBRARY_LIMIT: i64 = 500;
