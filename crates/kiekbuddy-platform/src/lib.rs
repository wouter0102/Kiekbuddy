//! Platform layer for Kiekbuddy.
//!
//! * [`fake`] — directory-backed volumes with a registry, fake ejector and a
//!   manual clock. Used by tests, the headless CLI and the browser dev mode.
//! * [`thumb`] — JPEG thumbnailer based on the `image` crate.
//! * [`windows`] — real Windows implementations (volume discovery + safe eject),
//!   only compiled on Windows.

pub mod fake;
pub mod thumb;
#[cfg(windows)]
pub mod windows;

pub use fake::{FakeEjector, FakePlatform, FakeVolumeProvider, FakeVolumeSpec, ManualClock};
pub use thumb::ImageThumbnailer;

/// Build the default platform handles for the current OS.
///
/// On Windows this returns real volume discovery + ejector; on other systems it
/// falls back to the fake volumes from `KIEKBUDDY_FAKE_VOLUMES` (a registry JSON)
/// or an empty set, so the app still starts for development.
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
        }
    }
    #[cfg(not(windows))]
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
