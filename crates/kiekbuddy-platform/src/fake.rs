//! Fake platform for tests, Linux development and the browser dev fixtures:
//! volumes are plain directories described by a small registry JSON.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use kiekbuddy_core::platform::{
    Clock, Ejector, MountedVolume, PlatformHandles, Thumbnailer, VolumeProvider,
};
use kiekbuddy_core::CoreResult;
use serde::{Deserialize, Serialize};

use crate::thumb::ImageThumbnailer;

fn default_capacity() -> u64 {
    500 * 1024 * 1024 * 1024
}

/// Description of one fake volume. Serialised to/from the registry file used by
/// the dev mode (`KIEKBUDDY_FAKE_VOLUMES`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FakeVolumeSpec {
    pub id: String,
    pub root: PathBuf,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub fs: Option<String>,
    #[serde(default = "default_capacity")]
    pub capacity_bytes: u64,
    /// 0 = compute free bytes as capacity minus the bytes used under `root`.
    #[serde(default)]
    pub free_bytes: u64,
    #[serde(default)]
    pub letter: Option<String>,
    #[serde(default)]
    pub is_removable: bool,
    /// `None` = auto-detect from a `DCIM` directory present in `root`.
    #[serde(default)]
    pub looks_like_card: Option<bool>,
    #[serde(default)]
    pub worker_name: Option<String>,
}

impl FakeVolumeSpec {
    pub fn new(id: &str, root: impl Into<PathBuf>, label: &str) -> Self {
        FakeVolumeSpec {
            id: id.to_string(),
            root: root.into(),
            label: label.to_string(),
            serial: None,
            fs: Some("FAT32".to_string()),
            capacity_bytes: default_capacity(),
            free_bytes: 0,
            letter: None,
            is_removable: true,
            looks_like_card: None,
            worker_name: None,
        }
    }
}

fn dir_used_bytes(root: &Path) -> u64 {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok().map(|m| m.len()))
        .sum()
}

pub struct FakeVolumeProvider {
    specs: Arc<RwLock<Vec<FakeVolumeSpec>>>,
}

impl FakeVolumeProvider {
    pub fn new(specs: Vec<FakeVolumeSpec>) -> Self {
        FakeVolumeProvider {
            specs: Arc::new(RwLock::new(specs)),
        }
    }

    pub fn from_registry_file(path: &Path) -> CoreResult<Self> {
        let text = std::fs::read_to_string(path)?;
        let specs: Vec<FakeVolumeSpec> = serde_json::from_str(&text)?;
        Ok(Self::new(specs))
    }

    pub fn shared(&self) -> Arc<RwLock<Vec<FakeVolumeSpec>>> {
        self.specs.clone()
    }
}

impl VolumeProvider for FakeVolumeProvider {
    fn list(&self) -> CoreResult<Vec<MountedVolume>> {
        let specs = self
            .specs
            .read()
            .expect("fake volume registry poisoned")
            .clone();
        let mut out = Vec::new();
        for s in specs {
            if !s.root.is_dir() {
                continue; // fake "unplugged"
            }
            let used = dir_used_bytes(&s.root);
            let free = if s.free_bytes == 0 {
                s.capacity_bytes.saturating_sub(used)
            } else {
                s.free_bytes
            };
            let looks_like_card = s
                .looks_like_card
                .unwrap_or_else(|| s.root.join("DCIM").is_dir());
            out.push(MountedVolume {
                id: s.id,
                serial: s.serial,
                label: s.label,
                fs: s.fs,
                capacity_bytes: s.capacity_bytes,
                free_bytes: free,
                letter: s.letter,
                is_removable: s.is_removable,
                root: s.root,
                looks_like_card,
                worker_name: s.worker_name,
            });
        }
        Ok(out)
    }
}

/// Fake ejector: records ejected ids and removes them from the provider's
/// registry, so the next `list()` no longer returns them (unplugged).
pub struct FakeEjector {
    specs: Arc<RwLock<Vec<FakeVolumeSpec>>>,
    pub ejected: Arc<Mutex<Vec<String>>>,
}

impl Ejector for FakeEjector {
    fn eject(&self, volume_id: &str) -> CoreResult<()> {
        let mut specs = self.specs.write().expect("fake volume registry poisoned");
        let before = specs.len();
        specs.retain(|s| s.id != volume_id);
        if specs.len() == before {
            return Err(kiekbuddy_core::CoreError::DriveMissing(
                volume_id.to_string(),
            ));
        }
        self.ejected
            .lock()
            .expect("ejected log poisoned")
            .push(volume_id.to_string());
        Ok(())
    }
}

/// Controllable clock for tests and slideshow timing tests.
#[derive(Clone, Default)]
pub struct ManualClock {
    now_ms: Arc<AtomicU64>,
}

impl ManualClock {
    pub fn new(start_ms: u64) -> Self {
        ManualClock {
            now_ms: Arc::new(AtomicU64::new(start_ms)),
        }
    }
    pub fn advance(&self, delta_ms: u64) {
        self.now_ms.fetch_add(delta_ms, Ordering::SeqCst);
    }
    pub fn set(&self, ms: u64) {
        self.now_ms.store(ms, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

/// Bundled fake platform: provider + ejector share one registry.
/// A bin that keeps thrown-away files in memory-mapped side files, for tests.
#[derive(Default)]
pub struct FakeTrash {
    /// Set to pretend the drive has no bin (a memory card on Windows).
    pub no_bin: std::sync::atomic::AtomicBool,
    items: std::sync::Mutex<Vec<(PathBuf, Vec<u8>)>>,
}

impl kiekbuddy_core::platform::Trash for FakeTrash {
    fn has_bin(&self, _root: &Path) -> bool {
        !self.no_bin.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn move_to_bin(&self, path: &Path) -> CoreResult<()> {
        if !self.has_bin(path) {
            return Err(kiekbuddy_core::CoreError::Other("no bin".into()));
        }
        let bytes = std::fs::read(path)?;
        std::fs::remove_file(path)?;
        if let Ok(mut items) = self.items.lock() {
            items.push((path.to_path_buf(), bytes));
        }
        Ok(())
    }

    fn restore(&self, paths: &[PathBuf]) -> CoreResult<Vec<PathBuf>> {
        let mut restored = Vec::new();
        if let Ok(mut items) = self.items.lock() {
            for path in paths {
                if let Some(at) = items.iter().rposition(|(p, _)| p == path) {
                    if !path.exists() {
                        std::fs::write(path, &items[at].1)?;
                        items.remove(at);
                        restored.push(path.clone());
                    }
                }
            }
        }
        Ok(restored)
    }
}

#[derive(Clone)]
pub struct FakePlatform {
    pub trash: Arc<FakeTrash>,
    pub provider: Arc<FakeVolumeProvider>,
    pub ejector: Arc<FakeEjector>,
    pub thumbnails: Arc<ImageThumbnailer>,
    pub clock: Arc<ManualClock>,
}

impl FakePlatform {
    pub fn new(specs: Vec<FakeVolumeSpec>) -> Self {
        let provider = Arc::new(FakeVolumeProvider::new(specs));
        let ejector = Arc::new(FakeEjector {
            specs: provider.shared(),
            ejected: Arc::new(Mutex::new(Vec::new())),
        });
        FakePlatform {
            provider,
            ejector,
            thumbnails: Arc::new(ImageThumbnailer),
            trash: Arc::default(),
            clock: Arc::new(ManualClock::new(0)),
        }
    }

    pub fn from_registry_file(path: &Path) -> CoreResult<Self> {
        let provider = FakeVolumeProvider::from_registry_file(path)?;
        let ejector = Arc::new(FakeEjector {
            specs: provider.shared(),
            ejected: Arc::new(Mutex::new(Vec::new())),
        });
        Ok(FakePlatform {
            trash: Arc::default(),
            provider: Arc::new(provider),
            ejector,
            thumbnails: Arc::new(ImageThumbnailer),
            clock: Arc::new(ManualClock::new(0)),
        })
    }

    /// Re-add (plug in) a volume at runtime.
    pub fn plug(&self, spec: FakeVolumeSpec) {
        let mut specs = self.provider.specs.write().unwrap();
        specs.retain(|s| s.id != spec.id);
        specs.push(spec);
    }

    /// Remove (unplug) a volume without going through the ejector.
    pub fn unplug(&self, volume_id: &str) {
        let mut specs = self.provider.specs.write().unwrap();
        specs.retain(|s| s.id != volume_id);
    }

    pub fn handles(&self) -> PlatformHandles {
        PlatformHandles {
            volumes: self.provider.clone(),
            ejector: self.ejector.clone(),
            thumbnails: self.thumbnails.clone(),
            clock: self.clock.clone(),
            trash: self.trash.clone(),
        }
    }
}

/// Keep the trait import used even when only the module is compiled in tests.
#[allow(dead_code)]
fn _assert_thumbnailer_trait<T: Thumbnailer>() {}
