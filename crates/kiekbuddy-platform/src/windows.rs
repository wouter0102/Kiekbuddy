//! Real Windows implementations: volume discovery and safe eject.
//!
//! Uses direct `kernel32` FFI (stable Win32 ABI) so there is no heavy
//! dependency tree and no admin rights are required for normal operation.
//!
//! * Volume identity: `GetVolumeNameForVolumeMountPointW` → normalised volume
//!   GUID (`\\?\Volume{GUID}\`). Drive letters are display-only.
//! * Removable media check: `GetDriveTypeW` (removable = 2, fixed = 3).
//! * Safe eject: lock + dismount + `IOCTL_STORAGE_EJECT_MEDIA` on `\\.\X:`,
//!   the same sequence Explorer's "Veilig verwijderen" uses for card readers.

use std::ffi::c_void;
use std::path::PathBuf;

use kiekbuddy_core::platform::{Ejector, MountedVolume, VolumeProvider};
use kiekbuddy_core::{CoreError, CoreResult};

type Handle = *mut c_void;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const GENERIC_READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;
const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
const OPEN_EXISTING: u32 = 3;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;
const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;

#[repr(C)]
struct ShFileInfoW {
    h_icon: *mut c_void,
    i_icon: i32,
    dw_attributes: u32,
    sz_display_name: [u16; 260],
    sz_type_name: [u16; 80],
}

#[link(name = "shell32")]
extern "system" {
    fn SHGetFileInfoW(
        psz_path: *const u16,
        file_attributes: u32,
        psfi: *mut ShFileInfoW,
        cb_file_info: u32,
        flags: u32,
    ) -> usize;
}

const SHGFI_DISPLAYNAME: u32 = 0x0000_0200;

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumeNameForVolumeMountPointW(
        mount_point: *const u16,
        volume_name: *mut u16,
        buffer_len: u32,
    ) -> i32;
    fn GetVolumeInformationW(
        root: *const u16,
        volume_name: *mut u16,
        volume_name_size: u32,
        serial: *mut u32,
        max_component_len: *mut u32,
        fs_flags: *mut u32,
        fs_name: *mut u16,
        fs_name_size: u32,
    ) -> i32;
    fn GetDiskFreeSpaceExW(
        directory: *const u16,
        free_available: *mut u64,
        total_bytes: *mut u64,
        total_free: *mut u64,
    ) -> i32;
    fn GetVolumePathNamesForVolumeNameW(
        volume_name: *const u16,
        path_names: *mut u16,
        buffer_len: u32,
        return_len: *mut u32,
    ) -> i32;
    fn FindFirstVolumeW(volume_name: *mut u16, buffer_len: u32) -> Handle;
    fn FindNextVolumeW(find_volume: Handle, volume_name: *mut u16, buffer_len: u32) -> i32;
    fn FindVolumeClose(find_volume: Handle) -> i32;
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *mut c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: Handle,
    ) -> Handle;
    fn DeviceIoControl(
        device: Handle,
        io_control_code: u32,
        in_buffer: *mut c_void,
        in_buffer_size: u32,
        out_buffer: *mut c_void,
        out_buffer_size: u32,
        bytes_returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(object: Handle) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Clean up a volume label: Windows may report an empty or placeholder ("." /
/// "..") label for freshly formatted camera cards.
fn normalize_volume_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        String::new()
    } else {
        trimmed.to_string()
    }
}

/// Explorer-style display name for a volume (e.g. "EOS_DIGITAL (G:)" or
/// "SD Card (G:)"), with the trailing drive-letter suffix removed because the
/// UI shows the letter separately.
fn shell_display_name(root: &str) -> String {
    let wroot = wide(root);
    let mut info = ShFileInfoW {
        h_icon: std::ptr::null_mut(),
        i_icon: 0,
        dw_attributes: 0,
        sz_display_name: [0; 260],
        sz_type_name: [0; 80],
    };
    let ok = unsafe {
        SHGetFileInfoW(
            wroot.as_ptr(),
            0,
            &mut info,
            std::mem::size_of::<ShFileInfoW>() as u32,
            SHGFI_DISPLAYNAME,
        )
    };
    if ok == 0 {
        return String::new();
    }
    let raw = normalize_volume_label(&from_wide(&info.sz_display_name));
    if let Some(idx) = raw.rfind(" (") {
        let tail = &raw[idx + 2..];
        let bytes = tail.as_bytes();
        if bytes.len() == 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b')'
        {
            return raw[..idx].trim().to_string();
        }
    }
    raw
}

fn volume_guid_for_root(root: &str) -> Option<String> {
    let w = wide(root);
    let mut buf = [0u16; 128];
    let ok = unsafe {
        GetVolumeNameForVolumeMountPointW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
    };
    if ok == 0 {
        return None;
    }
    Some(from_wide(&buf))
}

/// Default provider. Discovery happens in two passes so no kind of drive is missed:
///
/// 1. `FindFirstVolumeW`/`FindNextVolumeW` walks every mounted filesystem volume
///    (fixed disks, USB HDD/SSD, SD cards, memory cards, VHDs, Storage Spaces).
///    Its mount points come from `GetVolumePathNamesForVolumeNameW`, which also
///    finds volumes mounted in a folder (no drive letter). Empty card-reader
///    slots (no medium) and system/recovery partitions without a mount point are
///    skipped. CD-ROM drives are skipped as well.
/// 2. `GetLogicalDrives` catches drive letters without a volume GUID: mapped
///    network drives (`DRIVE_REMOTE`), SUBST and some virtual drives. They get a
///    serial- or path-based fallback identity and are logged like all others.
pub struct WindowsVolumeProvider;

impl WindowsVolumeProvider {
    pub fn new() -> Self {
        WindowsVolumeProvider
    }
}

impl Default for WindowsVolumeProvider {
    fn default() -> Self {
        Self::new()
    }
}

/// All mount points of a volume GUID path (`D:\`, `C:\mnt\fotos\`, ...).
fn all_mount_points(volume_guid: &str) -> Vec<String> {
    let w = wide(volume_guid);
    let mut buf = vec![0u16; 1024];
    let mut needed: u32 = 0;
    let mut ok = unsafe {
        GetVolumePathNamesForVolumeNameW(
            w.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut needed,
        )
    };
    if ok == 0 && needed as usize > buf.len() {
        buf = vec![0u16; needed as usize + 1];
        ok = unsafe {
            GetVolumePathNamesForVolumeNameW(
                w.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut needed,
            )
        };
    }
    if ok == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < buf.len() {
        let Some(rel_end) = buf[start..].iter().position(|c| *c == 0) else {
            break;
        };
        if rel_end == 0 {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[start..start + rel_end]));
        start += rel_end + 1;
    }
    out
}

fn is_drive_letter_mount(mount: &str) -> bool {
    let b = mount.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Inspect one candidate volume. Returns `None` for empty card readers / volumes
/// without usable media (they are logged by the caller).
fn probe_volume(
    id_hint: Option<String>,
    root: &str,
    letter: Option<char>,
    is_removable: bool,
    is_remote: bool,
) -> Option<MountedVolume> {
    let wroot = wide(root);

    // Label, filesystem, serial.
    let mut label_buf = [0u16; 261];
    let mut fs_buf = [0u16; 261];
    let mut serial: u32 = 0;
    let mut max_comp: u32 = 0;
    let mut flags: u32 = 0;
    let info_ok = unsafe {
        GetVolumeInformationW(
            wroot.as_ptr(),
            label_buf.as_mut_ptr(),
            label_buf.len() as u32,
            &mut serial,
            &mut max_comp,
            &mut flags,
            fs_buf.as_mut_ptr(),
            fs_buf.len() as u32,
        )
    };
    let (mut label, fs) = if info_ok != 0 {
        (
            normalize_volume_label(&from_wide(&label_buf)),
            Some(from_wide(&fs_buf)).filter(|s| !s.is_empty()),
        )
    } else {
        (String::new(), None)
    };
    if label.is_empty() {
        // Empty or placeholder label: use the name Windows Explorer shows
        // (device/card name), e.g. "SD Card" or "EOS_DIGITAL".
        label = shell_display_name(root);
    }

    // Capacity / free space.
    let mut free_available: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let space_ok = unsafe {
        GetDiskFreeSpaceExW(
            wroot.as_ptr(),
            &mut free_available,
            &mut total,
            &mut total_free,
        )
    };

    // Stable identity: volume GUID; fall back to serial or path when there is none.
    let guid = if id_hint.is_some() {
        None
    } else {
        volume_guid_for_root(root)
    };
    let has_guid = id_hint.is_some() || guid.is_some();
    // No media at all (empty card reader slot, unformatted card): nothing to show.
    if !has_guid && info_ok == 0 && space_ok == 0 {
        return None;
    }
    let id = match (id_hint, guid) {
        (Some(h), _) => h,
        (None, Some(g)) => g,
        (None, None) if serial != 0 => format!("vol:serial:{serial:08X}"),
        (None, None) => format!("vol:path:{}", root.to_uppercase()),
    };

    let root_path = PathBuf::from(root);
    // Camera-card hint: a DCIM folder at the root. The Windows "removable"
    // flag is NOT used here: many external USB hard drives report themselves
    // as removable while being used as a permanent photo drive. The service
    // additionally ignores this hint for drives configured as library or
    // destination drives.
    let looks_like_card = !is_remote && root_path.join("DCIM").is_dir();
    Some(MountedVolume {
        id,
        serial: Some(format!("{serial:08X}")),
        label,
        fs,
        capacity_bytes: total,
        free_bytes: free_available,
        letter: letter.map(|c| c.to_string()),
        is_removable,
        root: root_path,
        looks_like_card,
        worker_name: None,
    })
}

impl VolumeProvider for WindowsVolumeProvider {
    fn list(&self) -> CoreResult<Vec<MountedVolume>> {
        let mut out: Vec<MountedVolume> = Vec::new();
        let mut covered_letters: Vec<char> = Vec::new();

        // ---- Pass 1: every mounted volume via its volume GUID ------------------
        let mut buf = vec![0u16; 1024];
        let find = unsafe { FindFirstVolumeW(buf.as_mut_ptr(), buf.len() as u32) };
        if find != INVALID_HANDLE_VALUE && !find.is_null() {
            loop {
                let guid = from_wide(&buf);
                let mounts = all_mount_points(&guid);
                if mounts.is_empty() {
                    kiekbuddy_core::logging::info(format!(
                        "volume {guid}: no mount point (offline, no drive letter or system partition) — skipped"
                    ));
                } else {
                    // Prefer a drive-letter mount point; otherwise use a folder mount point.
                    let letter_mount = mounts.iter().find(|m| is_drive_letter_mount(m)).cloned();
                    let (root, letter, dtype) = match letter_mount {
                        Some(m) => {
                            let l = m.chars().next().unwrap_or('?').to_ascii_uppercase();
                            let wroot = wide(&m);
                            let dt = unsafe { GetDriveTypeW(wroot.as_ptr()) };
                            (m, Some(l), dt)
                        }
                        None => (mounts[0].clone(), None, DRIVE_FIXED),
                    };
                    if dtype == DRIVE_FIXED || dtype == DRIVE_REMOVABLE {
                        if let Some(l) = letter {
                            covered_letters.push(l);
                        }
                        match probe_volume(Some(guid.clone()), &root, letter, dtype == DRIVE_REMOVABLE, false) {
                            Some(v) => out.push(v),
                            None => kiekbuddy_core::logging::info(format!(
                                "volume {guid} ({root}): no medium found (empty card reader?) — skipped"
                            )),
                        }
                    } else {
                        kiekbuddy_core::logging::info(format!(
                            "volume {guid} ({root}): type {dtype} is not used as a photo drive — skipped"
                        ));
                    }
                }
                let more = unsafe { FindNextVolumeW(find, buf.as_mut_ptr(), buf.len() as u32) };
                if more == 0 {
                    break;
                }
            }
            unsafe {
                FindVolumeClose(find);
            }
        }

        // ---- Pass 2: drive letters without a volume GUID (network, SUBST, virtual) --
        let mask = unsafe { GetLogicalDrives() };
        for bit in 0..26u32 {
            if mask & (1 << bit) == 0 {
                continue;
            }
            let letter = (b'A' + bit as u8) as char;
            if covered_letters.contains(&letter) {
                continue;
            }
            let root = format!("{letter}:\\");
            let wroot = wide(&root);
            let dtype = unsafe { GetDriveTypeW(wroot.as_ptr()) };
            let is_remote = dtype == DRIVE_REMOTE;
            let is_removable = dtype == DRIVE_REMOVABLE;
            if dtype != DRIVE_FIXED && dtype != DRIVE_REMOVABLE && dtype != DRIVE_REMOTE {
                kiekbuddy_core::logging::info(format!(
                    "drive {letter}: skipped (type {dtype}; CD-ROM, RAM disk or no medium)"
                ));
                continue;
            }
            match probe_volume(None, &root, Some(letter), is_removable, is_remote) {
                Some(v) => out.push(v),
                None => kiekbuddy_core::logging::info(format!(
                    "drive {letter}: no medium found (empty card reader?) — skipped"
                )),
            }
        }

        Ok(out)
    }
}

/// Ejects a volume by its stable id (volume GUID): finds the current mount
/// point, opens `\\.\X:`, then locks, dismounts and requests media eject.
pub struct WindowsEjector;

fn first_mount_point(volume_guid: &str) -> Option<String> {
    let mounts = all_mount_points(volume_guid);
    // Prefer a drive-letter mount for ejecting (\\.\X:).
    mounts
        .iter()
        .find(|m| is_drive_letter_mount(m))
        .cloned()
        .or_else(|| mounts.into_iter().next())
}

fn device_path_for_mount_point(mount_point: &str) -> String {
    // "D:\" → "\\.\D:"
    let trimmed = mount_point.trim_end_matches('\\');
    format!(r"\\.\{trimmed}")
}

fn eject_volume(volume_guid: &str) -> CoreResult<()> {
    let mount = first_mount_point(volume_guid)
        .ok_or_else(|| CoreError::DriveMissing("de schijf is niet aangesloten".to_string()))?;
    // Only removable media is ejected. Fixed disks must never be dismounted:
    // locking works on them while the eject IOCTL would fail afterwards.
    let wroot = wide(&mount);
    let dtype = unsafe { GetDriveTypeW(wroot.as_ptr()) };
    if dtype != DRIVE_REMOVABLE {
        return Err(CoreError::Other(
            "Deze schijf kan niet veilig worden verwijderd. Gebruik eventueel 'Veilig verwijderen' in Windows.".to_string(),
        ));
    }
    let device = device_path_for_mount_point(&mount);
    let wdevice = wide(&device);
    let handle = unsafe {
        CreateFileW(
            wdevice.as_ptr(),
            GENERIC_READ_WRITE,
            FILE_SHARE_READ_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(CoreError::Other(
            "kon de kaart niet openen om veilig te verwijderen. Sluit andere programma's die de kaart gebruiken en probeer opnieuw.".to_string(),
        ));
    }
    let mut bytes_returned: u32 = 0;
    let mut result = Ok(());
    let ok_lock = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_LOCK_VOLUME,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok_lock == 0 {
        result = Err(CoreError::Other(
            "De kaart wordt nog gebruikt door een ander programma. Sluit dat programma en probeer opnieuw.".to_string(),
        ));
    } else {
        let ok_dismount = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_DISMOUNT_VOLUME,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes_returned,
                std::ptr::null_mut(),
            )
        };
        let ok_eject = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_EJECT_MEDIA,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes_returned,
                std::ptr::null_mut(),
            )
        };
        if ok_dismount == 0 || ok_eject == 0 {
            result = Err(CoreError::Other(
                "We konden de kaart niet veilig uitwerpen. Sluit andere programma's en probeer opnieuw.".to_string(),
            ));
        }
    }
    unsafe {
        CloseHandle(handle);
    }
    result
}

impl Ejector for WindowsEjector {
    fn eject(&self, volume_id: &str) -> CoreResult<()> {
        eject_volume(volume_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_placeholder_volume_labels() {
        assert_eq!(normalize_volume_label(""), "");
        assert_eq!(normalize_volume_label("  "), "");
        assert_eq!(normalize_volume_label("."), "");
        assert_eq!(normalize_volume_label(".."), "");
        assert_eq!(normalize_volume_label(" EOS_DIGITAL "), "EOS_DIGITAL");
    }
}
