//! Platform layer for Kiekbuddy.
//!
//! * [`fake`] — directory-backed volumes with a registry, fake ejector and a
//!   manual clock. Used by tests, the headless CLI and the browser dev mode.
//! * [`thumb`] — JPEG thumbnailer based on the `image` crate.
//! * [`windows`] — real Windows implementations (volume discovery + safe eject),
//!   only compiled on Windows.
//! * [`linux`] — real Linux implementations (volume discovery from
//!   `/proc/self/mounts` + sysfs, safe eject via `udisksctl`), only compiled on
//!   Linux.

pub mod fake;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod thumb;
pub mod trash;
#[cfg(windows)]
pub mod windows;

pub use fake::{FakeEjector, FakePlatform, FakeVolumeProvider, FakeVolumeSpec, ManualClock};
pub use thumb::ImageThumbnailer;

/// Build the default platform handles for the current OS.
///
/// On Windows this returns real volume discovery + ejector; on Linux real
/// mount/UUID discovery + `udisksctl` eject (or fake volumes when
/// `KIEKBUDDY_FAKE_VOLUMES` is set, for development); on other systems it
/// falls back to the fake volumes from `KIEKBUDDY_FAKE_VOLUMES` (a registry
/// JSON) or an empty set, so the app still starts for development.
pub fn default_platform() -> kiekbuddy_core::platform::PlatformHandles {
    #[cfg(windows)]
    {
        use kiekbuddy_core::platform::PlatformHandles;
        use std::sync::Arc;
        PlatformHandles {
            volumes: Arc::new(windows::WindowsVolumeProvider::new()),
            ejector: Arc::new(windows::WindowsEjector),
            thumbnails: Arc::new(ImageThumbnailer),
            clock: Arc::new(kiekbuddy_core::platform::SystemClock::new()),
            trash: Arc::new(trash::SystemTrash),
        }
    }
    #[cfg(target_os = "linux")]
    {
        use kiekbuddy_core::platform::PlatformHandles;
        use std::sync::Arc;
        if let Ok(path) = std::env::var("KIEKBUDDY_FAKE_VOLUMES") {
            if !path.trim().is_empty() {
                return FakePlatform::from_registry_file(std::path::Path::new(&path))
                    .map(|p| p.handles())
                    .unwrap_or_else(|_| FakePlatform::new(Vec::new()).handles());
            }
        }
        PlatformHandles {
            volumes: Arc::new(linux::LinuxVolumeProvider::new()),
            ejector: Arc::new(linux::LinuxEjector),
            thumbnails: Arc::new(ImageThumbnailer),
            clock: Arc::new(kiekbuddy_core::platform::SystemClock::new()),
            trash: Arc::new(trash::SystemTrash),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        match std::env::var("KIEKBUDDY_FAKE_VOLUMES") {
            Ok(path) if !path.trim().is_empty() => {
                FakePlatform::from_registry_file(std::path::Path::new(&path))
                    .map(|p| p.handles())
                    .unwrap_or_else(|_| FakePlatform::new(Vec::new()).handles())
            }
            _ => FakePlatform::new(Vec::new()).handles(),
        }
    }
}
