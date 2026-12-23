//! Real Linux implementations: volume discovery and safe eject.
//!
//! * Mounted block-device filesystems come from `/proc/self/mounts` (the same
//!   source `df`/`lsblk` use). Pseudo filesystems (proc, sysfs, tmpfs, overlay,
//!   squashfs, …), snap/loop mounts and the separate `/boot` partitions are
//!   skipped.
//! * Identity: the filesystem **UUID** from `/dev/disk/by-uuid` when available
//!   (stable across reboots, reconnects and mount-point changes), otherwise the
//!   device path. One physical filesystem is shown once: when it is mounted at
//!   several places (e.g. btrfs `subvol=/root` on `/` and `subvol=/home` on
//!   `/home`) the shallowest mount point wins.
//! * Removable USB drives / SD cards: `/sys/class/block/<dev>/…/removable`.
//! * Safe eject: `udisksctl unmount` followed by a best-effort
//!   `udisksctl power-off` on the parent disk (the same thing the file manager
//!   does; no root needed).
//! * No external Crates beyond `libc` (for `statvfs`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use kiekbuddy_core::platform::{Ejector, MountedVolume, VolumeProvider};
use kiekbuddy_core::{CoreError, CoreResult};

pub struct LinuxVolumeProvider;

impl LinuxVolumeProvider {
    pub fn new() -> Self {
        LinuxVolumeProvider
    }
}

impl Default for LinuxVolumeProvider {
    fn default() -> Self {
        Self::new()
    }
}

/// One discovered (mounted) filesystem, with the data needed for ejecting it.
#[derive(Debug, Clone)]
struct DiscoveredVolume {
    mounted: MountedVolume,
    device: String,
    /// Parent disk name (`sda`, `mmcblk0`, `nvme0n1`, …) when known.
    disk: Option<String>,
}

impl VolumeProvider for LinuxVolumeProvider {
    fn list(&self) -> CoreResult<Vec<MountedVolume>> {
        let volumes = discover();
        if volumes.is_empty() {
            kiekbuddy_core::logging::warn("no mounted local drives found");
        } else {
            kiekbuddy_core::logging::info(format!(
                "drives found ({}): {}",
                volumes.len(),
                volumes
                    .iter()
                    .map(|v| format!(
                        "{}({}){}",
                        v.mounted.root.display(),
                        v.mounted.id,
                        if v.mounted.looks_like_card {
                            " [card]"
                        } else {
                            ""
                        }
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        Ok(volumes.into_iter().map(|v| v.mounted).collect())
    }
}

// ---------------------------------------------------------------------------
// /proc/self/mounts parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct MountEntry {
    device: String,
    mount: String,
    fstype: String,
    options: String,
}

/// Decode the octal escapes the kernel uses in `/proc/self/mounts` (`\040` for
/// space, `\011` tab, `\012` newline, `\134` backslash).
fn unescape_mount_field(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let oct = &bytes[i + 1..i + 4];
            if oct.iter().all(|b| (b'0'..=b'7').contains(b)) {
                let val = (oct[0] - b'0') * 64 + (oct[1] - b'0') * 8 + (oct[2] - b'0');
                out.push(val);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_mounts(text: &str) -> Vec<MountEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(device), Some(mount), Some(fstype), Some(options)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        out.push(MountEntry {
            device: unescape_mount_field(device),
            mount: unescape_mount_field(mount),
            fstype: fstype.to_string(),
            options: options.to_string(),
        });
    }
    out
}

fn is_pseudo_fs(fstype: &str) -> bool {
    matches!(
        fstype,
        "proc"
            | "sysfs"
            | "devtmpfs"
            | "devpts"
            | "tmpfs"
            | "cgroup"
            | "cgroup2"
            | "pstore"
            | "efivarfs"
            | "bpf"
            | "configfs"
            | "securityfs"
            | "selinuxfs"
            | "debugfs"
            | "tracefs"
            | "fusectl"
            | "hugetlbfs"
            | "mqueue"
            | "autofs"
            | "rpc_pipefs"
            | "nfsd"
            | "binfmt_misc"
            | "nsfs"
            | "overlay"
            | "squashfs"
            | "ramfs"
            | "fuse.portal"
            | "fuse.gvfsd-fuse"
            | "fuse.lxcfs"
            | "fuse.doc"
    )
}

/// System partitions and container/virtual mounts that are not photo drives.
fn is_ignored_mount_point(mount: &str) -> bool {
    let m = mount.trim_end_matches('/');
    let ignored = [
        "/proc",
        "/sys",
        "/dev",
        "/run/user",
        "/run/credentials",
        "/snap",
        "/boot",
        "/var/lib/docker",
        "/var/lib/containers",
        "/var/lib/snapd",
        "/var/lib/flatpak",
        "/var/lib/libvirt",
    ];
    ignored
        .iter()
        .any(|p| m == *p || m.starts_with(&format!("{p}/")))
}

fn block_base(device: &str) -> String {
    let canon = std::fs::canonicalize(device).unwrap_or_else(|_| PathBuf::from(device));
    canon
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Parent disk name and removable flag from sysfs.
fn sysfs_disk_and_removable(block: &str) -> (Option<String>, bool) {
    let link = PathBuf::from("/sys/class/block").join(block);
    let Ok(canon) = std::fs::canonicalize(&link) else {
        return (None, false);
    };
    for anc in canon.ancestors() {
        let removable_path = anc.join("removable");
        if let Ok(value) = std::fs::read_to_string(&removable_path) {
            let disk = anc.file_name().map(|s| s.to_string_lossy().to_string());
            return (disk, value.trim() == "1");
        }
    }
    (None, false)
}

/// Find the `/dev/disk/by-<kind>` entry (UUID or LABEL) pointing at `device`.
fn disk_attr(dir: &str, canon_device: &Path) -> Option<String> {
    let dir_path = Path::new(dir);
    let entries = std::fs::read_dir(dir_path).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(target) = std::fs::read_link(&path) else {
            continue;
        };
        let abs = if target.is_absolute() {
            target
        } else {
            dir_path.join(target)
        };
        if let Ok(canon) = std::fs::canonicalize(&abs) {
            if canon == canon_device {
                return entry.file_name().to_str().map(|s| s.to_string());
            }
        }
    }
    None
}

/// (total, available) bytes of the filesystem at `mount`.
fn statvfs_space(mount: &str) -> (u64, u64) {
    use std::ffi::CString;
    let Ok(c_path) = CString::new(mount.as_bytes()) else {
        return (0, 0);
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut st) } == 0 {
        let block = if st.f_frsize > 0 {
            st.f_frsize as u64
        } else {
            st.f_bsize as u64
        };
        (st.f_blocks as u64 * block, st.f_bavail as u64 * block)
    } else {
        (0, 0)
    }
}

/// Number of path components in a mount point (`/` = 0, `/home` = 1).
fn mount_depth(mount: &str) -> usize {
    mount
        .trim_matches('/')
        .split('/')
        .filter(|part| !part.is_empty())
        .count()
}

/// Build the list of real mounted volumes for `text` (split out for tests).
fn discover_from(text: &str) -> Vec<DiscoveredVolume> {
    let entries: Vec<MountEntry> = parse_mounts(text)
        .into_iter()
        .filter(|e| e.device.starts_with("/dev/"))
        .filter(|e| !is_pseudo_fs(&e.fstype))
        .filter(|e| !is_ignored_mount_point(&e.mount))
        .filter(|e| {
            let base = e.device.rsplit('/').next().unwrap_or("");
            !base.starts_with("loop")
        })
        .collect();

    // One physical device/filesystem can be mounted several times (e.g. btrfs
    // subvolumes on `/` and `/home`, or bind mounts). Keep one volume per
    // device and prefer the shallowest mount point, so Fedora's default btrfs
    // layout appears as a single drive rooted at `/`.
    let mut groups: Vec<MountEntry> = Vec::new();
    let mut group_idx: HashMap<String, usize> = HashMap::new();
    for e in entries {
        let canon = std::fs::canonicalize(&e.device).unwrap_or_else(|_| PathBuf::from(&e.device));
        let key = canon.to_string_lossy().to_string();
        if let Some(&idx) = group_idx.get(&key) {
            if mount_depth(&e.mount) < mount_depth(&groups[idx].mount) {
                groups[idx] = e;
            }
        } else {
            group_idx.insert(key, groups.len());
            groups.push(e);
        }
    }

    let mut seen_ids: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    for e in groups {
        let canon_device =
            std::fs::canonicalize(&e.device).unwrap_or_else(|_| PathBuf::from(&e.device));
        let base = block_base(&e.device);
        let (disk, removable) = sysfs_disk_and_removable(&base);
        let uuid = disk_attr("/dev/disk/by-uuid", &canon_device);
        let label = disk_attr("/dev/disk/by-label", &canon_device).unwrap_or_else(|| {
            Path::new(&e.mount)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| base.clone())
        });

        let mut id = match &uuid {
            Some(u) => format!("vol:uuid:{u}"),
            None => format!("vol:dev:{}", e.device),
        };
        // Two different devices with a cloned UUID still need distinct ids.
        let seen = seen_ids.entry(id.clone()).or_insert(0);
        *seen += 1;
        if *seen > 1 {
            id = format!("{id}:{}", seen);
        }

        let root_path = PathBuf::from(&e.mount);
        let looks_like_card = root_path.join("DCIM").is_dir();
        let (total, free) = statvfs_space(&e.mount);

        kiekbuddy_core::logging::info(format!(
            "drive found: id={id} root={} device={} label={label:?} fs={} removable={removable} capacity={}GB free={}GB card={looks_like_card}",
            e.mount,
            e.device,
            e.fstype,
            total / 1_073_741_824,
            free / 1_073_741_824
        ));

        out.push(DiscoveredVolume {
            mounted: MountedVolume {
                id,
                serial: uuid.or_else(|| Some(e.device.clone())),
                label,
                fs: Some(e.fstype),
                capacity_bytes: total,
                free_bytes: free,
                letter: None,
                is_removable: removable,
                root: root_path,
                looks_like_card,
                worker_name: None,
            },
            device: e.device,
            disk,
        });
    }
    out.sort_by(|a, b| {
        (a.mounted.is_removable, &a.mounted.root).cmp(&(b.mounted.is_removable, &b.mounted.root))
    });
    out
}

fn discover() -> Vec<DiscoveredVolume> {
    match std::fs::read_to_string("/proc/self/mounts") {
        Ok(text) => discover_from(&text),
        Err(e) => {
            kiekbuddy_core::logging::warn(format!("could not read /proc/self/mounts: {e}"));
            Vec::new()
        }
    }
}

// ---------------------------------------------------------------------------
// Safe eject (udisks2)
// ---------------------------------------------------------------------------

pub struct LinuxEjector;

fn run_udisks(args: &[&str]) -> CoreResult<()> {
    let output = Command::new("udisksctl").args(args).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CoreError::Other("udisksctl (udisks2) is not installed".to_string())
        } else {
            CoreError::Other(format!("could not run udisksctl: {e}"))
        }
    })?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if stderr.is_empty() { stdout } else { stderr };
        Err(CoreError::Other(format!(
            "udisksctl {} failed: {detail}",
            args.first().unwrap_or(&"")
        )))
    }
}

impl Ejector for LinuxEjector {
    fn eject(&self, volume_id: &str) -> CoreResult<()> {
        let volumes = discover();
        let Some(vol) = volumes.iter().find(|v| v.mounted.id == volume_id) else {
            return Err(CoreError::NotFound(format!("drive {volume_id}")));
        };
        let device = &vol.device;
        kiekbuddy_core::logging::info(format!(
            "safely ejecting {volume_id}: udisksctl unmount {device}"
        ));
        // The user data is safe once the filesystem is unmounted.
        run_udisks(&["unmount", "--block-device", device, "--no-user-interaction"])?;
        // Powering off the reader/USB device is best effort (not every device
        // supports it, and internal disks cannot be powered off).
        if let Some(disk) = &vol.disk {
            let whole_disk = format!("/dev/{disk}");
            if let Err(e) = run_udisks(&[
                "power-off",
                "--block-device",
                &whole_disk,
                "--no-user-interaction",
            ]) {
                kiekbuddy_core::logging::warn(format!(
                    "power-off of {whole_disk} failed (the volume is unmounted, so it is safe to remove): {e}"
                ));
            }
        }
        kiekbuddy_core::logging::info(format!("volume safely ejected: {volume_id}"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
/dev/nvme0n1p3 / btrfs rw,relatime,subvolid=257,subvol=/root 0 0
devtmpfs /dev devtmpfs rw,nosuid 0 0
tmpfs /run tmpfs rw,nosuid 0 0
proc /proc proc rw 0 0
/dev/nvme0n1p3 /home btrfs rw,relatime,subvolid=256,subvol=/home 0 0
/dev/nvme0n1p2 /boot ext4 rw 0 0
/dev/nvme0n1p1 /boot/efi vfat rw 0 0
/dev/loop0 /snap/core/1 squashfs ro 0 0
/dev/sdb1 /run/media/sam/My\040Card vfat rw,nosuid 0 0
//server/share /mnt/share cifs rw 0 0
"#;

    #[test]
    fn parses_and_unescapes_mount_fields() {
        let entries = parse_mounts(SAMPLE);
        let card = entries
            .iter()
            .find(|e| e.mount == "/run/media/sam/My Card")
            .expect("escaped space");
        assert_eq!(card.device, "/dev/sdb1");
        assert_eq!(card.fstype, "vfat");
        assert_eq!(unescape_mount_field(r"a\134b\011c"), "a\\b\tc");
        assert_eq!(mount_depth("/"), 0);
        assert_eq!(mount_depth("/home"), 1);
        assert_eq!(mount_depth("/run/media/sam/My Card"), 4);
    }

    #[test]
    fn filters_pseudo_boot_snap_and_network_mounts() {
        // Only real block-device filesystems survive (device must exist under /dev).
        let kept: Vec<String> = parse_mounts(SAMPLE)
            .into_iter()
            .filter(|e| e.device.starts_with("/dev/"))
            .filter(|e| !is_pseudo_fs(&e.fstype))
            .filter(|e| !is_ignored_mount_point(&e.mount))
            .filter(|e| {
                !e.device
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .starts_with("loop")
            })
            .map(|e| e.mount)
            .collect();
        assert_eq!(
            kept,
            vec![
                "/".to_string(),
                "/home".to_string(),
                "/run/media/sam/My Card".to_string()
            ]
        );
        assert!(is_ignored_mount_point("/boot/efi"));
        assert!(is_ignored_mount_point("/snap/foo"));
        assert!(!is_ignored_mount_point("/run/media/sam/card"));
        assert!(is_pseudo_fs("tmpfs"));
        assert!(is_pseudo_fs("overlay"));
        assert!(!is_pseudo_fs("vfat"));
        assert!(!is_pseudo_fs("fuseblk"));
    }

    #[test]
    fn one_physical_filesystem_is_listed_once() {
        // Fedora's default btrfs layout: same partition mounted at / (subvol
        // root) and /home (subvol home). Must be one drive rooted at /.
        let text = r#"
/dev/fakebtrfs / btrfs rw,relatime,subvolid=257,subvol=/root 0 0
/dev/fakebtrfs /home btrfs rw,relatime,subvolid=256,subvol=/home 0 0
/dev/sdz1 /run/media/sam/My\040Card vfat rw 0 0
"#;
        let vols = discover_from(text);
        assert_eq!(
            vols.len(),
            2,
            "{:?}",
            vols.iter().map(|v| &v.mounted.root).collect::<Vec<_>>()
        );
        assert!(vols.iter().any(|v| v.mounted.root == Path::new("/")));
        assert!(!vols.iter().any(|v| v.mounted.root == Path::new("/home")));
        assert!(vols
            .iter()
            .any(|v| v.mounted.root == Path::new("/run/media/sam/My Card")));
    }

    #[test]
    fn lists_mounted_volumes_without_panicking() {
        // Runs against the real machine: must never fail, and every volume
        // must have a stable-looking id and a usable root path.
        let vols = LinuxVolumeProvider::new().list().unwrap();
        let mut ids = std::collections::HashSet::new();
        for v in &vols {
            assert!(!v.id.is_empty());
            assert!(ids.insert(v.id.clone()), "duplicate id {}", v.id);
            assert!(v.root.is_absolute());
            assert!(!v.label.is_empty());
            assert!(v.letter.is_none());
        }
    }
}
