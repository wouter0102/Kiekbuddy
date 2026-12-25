//! The computer's own Trash / Recycle Bin.
//!
//! Moving must never turn into deleting for good: on Windows the `trash` crate
//! uses `RecycleItem`, which only recycles, and on Linux it moves the file or
//! returns an error.

use std::path::{Path, PathBuf};

use kiekbuddy_core::platform::Trash;
use kiekbuddy_core::{CoreError, CoreResult};

pub struct SystemTrash;

#[cfg(any(windows, target_os = "linux"))]
impl Trash for SystemTrash {
    fn has_bin(&self, root: &Path) -> bool {
        has_bin(root)
    }

    fn move_to_bin(&self, path: &Path) -> CoreResult<()> {
        trash::delete(path).map_err(|e| CoreError::Other(e.to_string()))
    }

    fn restore(&self, paths: &[PathBuf]) -> CoreResult<Vec<PathBuf>> {
        use std::collections::HashMap;
        let wanted: HashMap<String, &PathBuf> = paths.iter().map(|p| (path_key(p), p)).collect();
        // The same path may have been thrown away before: take the newest one.
        let mut newest: HashMap<String, trash::TrashItem> = HashMap::new();
        for item in trash::os_limited::list().map_err(|e| CoreError::Other(e.to_string()))? {
            let key = path_key(&item.original_path());
            if wanted.contains_key(&key)
                && newest
                    .get(&key)
                    .is_none_or(|old| old.time_deleted < item.time_deleted)
            {
                newest.insert(key, item);
            }
        }
        let mut restored = Vec::new();
        for (key, item) in newest {
            let path = wanted[&key];
            // Never overwrite a file that appeared at the old place meanwhile.
            if !path.exists() && trash::os_limited::restore_all([item]).is_ok() {
                restored.push(path.clone());
            }
        }
        Ok(restored)
    }
}

#[cfg(windows)]
fn path_key(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_lowercase()
}

#[cfg(target_os = "linux")]
fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

/// Windows only keeps a Recycle Bin on fixed drives: not on memory cards,
/// most USB sticks or network drives.
#[cfg(windows)]
fn has_bin(root: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const DRIVE_FIXED: u32 = 3;
    let wide: Vec<u16> = root.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is nul-terminated and outlives the call.
    unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_FIXED }
}

/// Linux keeps a bin on any drive that can be written to.
#[cfg(target_os = "linux")]
fn has_bin(root: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let writable = |p: &Path| {
        std::ffi::CString::new(p.as_os_str().as_bytes())
            // SAFETY: a nul-terminated path that lives for the whole call.
            .is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0)
    };
    // SAFETY: getuid cannot fail.
    let uid = unsafe { libc::getuid() };
    let own = root.join(format!(".Trash-{uid}"));
    let home = std::env::var_os("HOME").map(PathBuf::from);
    writable(root) || writable(&own) || home.is_some_and(|h| h.starts_with(root) && writable(&h))
}

#[cfg(not(any(windows, target_os = "linux")))]
impl Trash for SystemTrash {
    fn has_bin(&self, _root: &Path) -> bool {
        false
    }
    fn move_to_bin(&self, _path: &Path) -> CoreResult<()> {
        Err(CoreError::Other("no Trash on this system".into()))
    }
    fn restore(&self, _paths: &[PathBuf]) -> CoreResult<Vec<PathBuf>> {
        Ok(Vec::new())
    }
}
