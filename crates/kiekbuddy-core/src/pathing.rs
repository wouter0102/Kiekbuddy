//! Physical layout rules. The layout is immutable and date-based:
//!
//! `<drive root>/Foto's/<YYYY>/<YYYY-MM>/<original filename>`
//! `<drive root>/Foto's/Onbekende datum/<original filename>` (no reliable date)
//!
//! No subject names in physical folders, no renames. Album membership is
//! virtual (database only); it never changes where a file lives.

use std::path::{Path, PathBuf};

/// Top-level folder for all managed photos on a drive.
pub const PHOTO_DIR: &str = "Foto's";
/// Bucket for photos without a reliable capture date.
pub const UNKNOWN_DIR: &str = "Onbekende datum";

/// Normalise a relative path to `/` separators without leading or trailing slashes.
pub fn normalize_rel(rel: &str) -> String {
    let replaced = rel.replace('\\', "/");
    replaced
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether a folder name belongs to a recycle bin (Windows, Linux or macOS).
pub fn is_bin_dir(name: &str) -> bool {
    let name = name.to_lowercase();
    matches!(
        name.as_str(),
        "$recycle.bin" | "recycler" | ".trash" | ".trashes"
    ) || name.starts_with(".trash-")
}

/// Whether a file path lies inside a recycle bin. A thrown-away file must never
/// count as a photo or as a saved copy. The file name itself is not judged.
pub fn is_in_bin(path: &str) -> bool {
    let normalized = normalize_rel(path).to_lowercase();
    let parts: Vec<&str> = normalized.split('/').collect();
    let folders = &parts[..parts.len().saturating_sub(1)];
    folders.iter().any(|p| is_bin_dir(p))
        // The home folder's bin: ~/.local/share/Trash
        || folders.windows(3).any(|w| w == [".local", "share", "trash"])
}

/// Clean a folder typed by the user (`Foto's / Vakantie 2026`). `None` when it
/// is empty or tries to leave the drive.
pub fn clean_folder(input: &str) -> Option<String> {
    if !is_safe_rel(input.trim()) {
        return None;
    }
    let parts: Vec<String> = input
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != ".")
        .map(sanitize_component)
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Case-insensitive key for a relative path (Windows semantics on every OS).
pub fn rel_path_key(rel: &str) -> String {
    normalize_rel(rel).to_lowercase()
}

/// Join a `/`-separated relative path onto a root directory.
pub fn join_rel(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for part in normalize_rel(rel).split('/') {
        if !part.is_empty() {
            p.push(part);
        }
    }
    p
}

/// Whether a UI/DB-supplied relative path is safe to join onto a volume root:
/// no absolute paths, no drive prefixes (`C:`), no `..` components.
pub fn is_safe_rel(rel: &str) -> bool {
    let normalized = rel.replace('\\', "/");
    if normalized.starts_with('/') {
        return false;
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return false;
    }
    !normalized.split('/').any(|part| part == "..")
}

/// Join `rel` onto `root` only when it is a safe relative path (see [`is_safe_rel`]).
/// Returns `None` for traversal attempts so command handlers can refuse them.
pub fn safe_join_rel(root: &Path, rel: &str) -> Option<PathBuf> {
    if !is_safe_rel(rel) {
        return None;
    }
    Some(join_rel(root, rel))
}

fn is_windows_reserved(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or("");
    matches!(base, "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit())
}

/// Make one path component safe on Windows (and harmless on Linux).
/// Keeps Unicode (e.g. Dutch folder/file names), strips forbidden characters and
/// trailing dots/spaces, avoids reserved device names.
pub fn sanitize_component(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => out.push('_'),
            c if (c as u32) < 0x20 => out.push('_'),
            c => out.push(c),
        }
    }
    let trimmed = out.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() {
        return "Zonder naam".to_string();
    }
    let stem = trimmed.split('.').next().unwrap_or("");
    if is_windows_reserved(stem) || is_windows_reserved(&trimmed) {
        return format!("_{trimmed}");
    }
    trimmed
}

/// Sanitise a filename while preserving its extension when present.
pub fn sanitize_filename(name: &str) -> String {
    let path = Path::new(name);
    match (
        path.file_stem().and_then(|s| s.to_str()),
        path.extension().and_then(|s| s.to_str()),
    ) {
        (Some(stem), Some(ext)) => {
            let s = sanitize_component(stem);
            let e = sanitize_component(ext);
            format!("{s}.{e}")
        }
        _ => sanitize_component(name),
    }
}

/// Month folder name: `2026-07`.
pub fn month_folder(year: i32, month: u32) -> String {
    format!("{year:04}-{month:02}")
}

/// Destination directory relative to the drive root.
/// Unknown date (either year or month missing) → `Foto's/Onbekende datum`.
pub fn dest_rel_dir(year: Option<i32>, month: Option<u32>) -> String {
    match (year, month) {
        (Some(y), Some(m)) if (1..=12).contains(&m) && (1970..=2100).contains(&y) => {
            format!("{PHOTO_DIR}/{y:04}/{y:04}-{m:02}")
        }
        _ => format!("{PHOTO_DIR}/{UNKNOWN_DIR}"),
    }
}

/// Month name for folder structures/templates (English or Dutch).
pub fn month_name(month: u32, language: &str) -> String {
    const EN: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const NL: [&str; 12] = [
        "januari",
        "februari",
        "maart",
        "april",
        "mei",
        "juni",
        "juli",
        "augustus",
        "september",
        "oktober",
        "november",
        "december",
    ];
    if !(1..=12).contains(&month) {
        return month.to_string();
    }
    let names = if language == "nl" { &NL } else { &EN };
    names[(month - 1) as usize].to_string()
}

/// Render a custom folder template (tokens YYYY, YY, MMMM, MM, DD; `/` separators).
pub fn render_folder_template(
    template: &str,
    year: i32,
    month: u32,
    day: u32,
    language: &str,
) -> String {
    let month_name = month_name(month, language);
    let replaced = template
        .replace('\\', "/")
        .replace("YYYY", &format!("{year:04}"))
        .replace("YY", &format!("{:02}", year % 100))
        .replace("MMMM", &month_name)
        .replace("MM", &format!("{month:02}"))
        .replace("DD", &format!("{day:02}"));
    let parts: Vec<String> = replaced
        .split('/')
        .filter(|p| !p.trim().is_empty() && *p != "." && *p != "..")
        .map(|p| sanitize_component(p.trim()))
        .collect();
    parts.join("/")
}

/// Destination directory using the configured folder structure (with safe fallback).
pub fn dest_rel_dir_structured(
    year: Option<i32>,
    month: Option<u32>,
    day: Option<u32>,
    structure: &str,
    template: &str,
    language: &str,
) -> String {
    match (year, month) {
        (Some(y), Some(m)) if (1..=12).contains(&m) && (1970..=2100).contains(&y) => {
            let d = day.filter(|d| (1..=31).contains(d)).unwrap_or(1);
            match structure {
                "year-month" => format!("{PHOTO_DIR}/{y:04}/{y:04}-{m:02}"),
                "year-monthname" => format!("{PHOTO_DIR}/{y:04}/{}", month_name(m, language)),
                "custom" => {
                    let rendered = render_folder_template(template, y, m, d, language);
                    if rendered.is_empty() {
                        format!("{PHOTO_DIR}/{y:04}/{y:04}-{m:02}")
                    } else {
                        sanitize_rel_components(&rendered)
                    }
                }
                _ => format!(
                    "{PHOTO_DIR}/{y:04}/{}/{d:02} {} {y:04}",
                    month_name(m, language),
                    month_name(m, language)
                ),
            }
        }
        _ => format!("{PHOTO_DIR}/{UNKNOWN_DIR}"),
    }
}

fn sanitize_rel_components(rel: &str) -> String {
    rel.split('/')
        .filter(|p| !p.trim().is_empty())
        .map(|p| sanitize_component(p.trim()))
        .collect::<Vec<_>>()
        .join("/")
}

/// Destination relative path for a photo with the given capture date and original filename.
pub fn dest_rel_path(year: Option<i32>, month: Option<u32>, filename: &str) -> String {
    format!(
        "{}/{}",
        dest_rel_dir(year, month),
        sanitize_filename(filename)
    )
}

/// Name for the `n`-th collision of `filename` (n = 1 → unchanged).
/// `foto.jpg` → `foto (2).jpg`, `foto (3).jpg`, ...
pub fn collision_name(filename: &str, n: u32) -> String {
    if n <= 1 {
        return filename.to_string();
    }
    let path = Path::new(filename);
    match (
        path.file_stem().and_then(|s| s.to_str()),
        path.extension().and_then(|s| s.to_str()),
    ) {
        (Some(stem), Some(ext)) => format!("{stem} ({n}).{ext}"),
        _ => format!("{filename} ({n})"),
    }
}

/// Find a collision-free name in `dir` for `filename`, starting at original
/// and appending ` (2)`, ` (3)`, ... Comparison is case-insensitive on every OS
/// (Windows semantics). Returns the chosen file name.
pub fn unique_name_in_dir(dir: &Path, filename: &str) -> String {
    let lower_existing: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .map(|s| s.to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let mut n = 1u32;
    loop {
        let candidate = collision_name(filename, n);
        let lc = candidate.to_lowercase();
        if !lower_existing.contains(&lc) {
            return candidate;
        }
        n += 1;
        if n > 100_000 {
            return candidate;
        }
    }
}

/// Prepare a path for filesystem calls that may exceed MAX_PATH on Windows by
/// adding the `\\?\` prefix. No-op on non-Windows or relative paths.
pub fn long_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if s.starts_with(r"\\?\") || !path.is_absolute() {
            return path.to_path_buf();
        }
        let replaced = s.replace('/', "\\");
        if let Some(unc) = replaced.strip_prefix(r"\\") {
            return PathBuf::from(format!(r"\\?\UNC\{unc}"));
        }
        return PathBuf::from(format!(r"\\?\{replaced}"));
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_paths() {
        assert_eq!(normalize_rel(r"\Foto's\2026\a.jpg"), "Foto's/2026/a.jpg");
        assert_eq!(normalize_rel("a//b/./c"), "a/b/c");
        assert_eq!(rel_path_key("Foto's/2026/IMG.JPG"), "foto's/2026/img.jpg");
    }

    #[test]
    fn dest_paths_follow_date_only() {
        assert_eq!(dest_rel_dir(Some(2026), Some(7)), "Foto's/2026/2026-07");
        assert_eq!(dest_rel_dir(None, None), "Foto's/Onbekende datum");
        assert_eq!(dest_rel_dir(Some(2026), None), "Foto's/Onbekende datum");
        assert_eq!(dest_rel_dir(Some(2026), Some(13)), "Foto's/Onbekende datum");
        assert_eq!(
            dest_rel_path(Some(2024), Some(12), "IMG_0001.JPG"),
            "Foto's/2024/2024-12/IMG_0001.JPG"
        );
    }

    #[test]
    fn collision_names() {
        assert_eq!(collision_name("foto.jpg", 1), "foto.jpg");
        assert_eq!(collision_name("foto.jpg", 2), "foto (2).jpg");
        assert_eq!(collision_name("foto (2).jpg", 3), "foto (2) (3).jpg");
        assert_eq!(collision_name("geen_ext", 2), "geen_ext (2)");
        assert_eq!(collision_name("a.b.c.png", 2), "a.b.c (2).png");
    }

    #[test]
    fn sanitises_components() {
        assert_eq!(
            sanitize_component("Vakantie: Frankrijk?"),
            "Vakantie_ Frankrijk_"
        );
        assert_eq!(sanitize_component("  naam.  "), "naam");
        assert_eq!(sanitize_component("CON"), "_CON");
        assert_eq!(sanitize_component("com1.txt"), "_com1.txt");
        assert_eq!(sanitize_component(""), "Zonder naam");
        assert_eq!(sanitize_filename("foto:1.jpg"), "foto_1.jpg");
        assert_eq!(sanitize_filename("gewone naam.JPG"), "gewone naam.JPG");
    }

    #[test]
    fn rejects_path_traversal() {
        assert!(is_safe_rel("DCIM/100CANON/IMG_0001.JPG"));
        assert!(is_safe_rel("Foto's/2026/2026-07/a.jpg"));
        assert!(!is_safe_rel("../secret.txt"));
        assert!(!is_safe_rel("DCIM/../../secret.txt"));
        assert!(!is_safe_rel("DCIM\\..\\..\\secret.txt"));
        assert!(!is_safe_rel("/etc/passwd"));
        assert!(!is_safe_rel("C:/Windows/win.ini"));
        assert!(!is_safe_rel("c:secret.txt"));
        let root = Path::new("/tmp/card");
        assert!(safe_join_rel(root, "DCIM/a.jpg").is_some());
        assert!(safe_join_rel(root, "../card2/a.jpg").is_none());
    }

    #[test]
    fn unique_names_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("foto.jpg"), b"1").unwrap();
        std::fs::write(dir.path().join("FOTO (2).JPG"), b"2").unwrap();
        assert_eq!(unique_name_in_dir(dir.path(), "Foto.jpg"), "Foto (3).jpg");
        assert_eq!(unique_name_in_dir(dir.path(), "anders.jpg"), "anders.jpg");
    }
}
