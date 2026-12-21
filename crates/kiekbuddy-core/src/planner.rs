//! Year → drive planner.
//!
//! The worker approves a plan that assigns contiguous bands of whole years to
//! drive slots A–D. Photos then always land on the drive of their year; the app
//! never silently spills to another drive. Unknown-date photos go to a
//! worker-chosen drive slot.
//!
//! Budget rule per drive:
//! `usable = capacity − max(10 % capacity, 20 GiB) − non_photo_used`
//! (saturating at zero). A year that does not fit any remaining drive is
//! reported as overflow for the worker to resolve.

use serde::{Deserialize, Serialize};

use crate::model::PlanYear;

pub const HEADROOM_PERCENT: u64 = 10;
pub const MIN_HEADROOM_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// Size of one year's photos (from the inventory or the index).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct YearSize {
    /// `2026` or `unknown`.
    pub year_key: String,
    pub year: Option<i32>,
    pub bytes: u64,
}

/// What the planner may use on one drive slot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriveCapacity {
    /// Drive slot key: `A`..`D`.
    pub drive_key: String,
    pub display_name: String,
    pub capacity_bytes: u64,
    /// Currently free bytes (used only when non_photo_bytes is not known).
    pub free_bytes: u64,
    /// Bytes already used on the drive by things that are not managed photos.
    pub non_photo_bytes: u64,
}

/// Result of planning: a draft, never applied automatically.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanProposal {
    /// One row per year (including `unknown` if unknown bytes were supplied).
    pub entries: Vec<PlanYear>,
    /// Drive slot chosen for photos without a reliable date.
    pub unknown_drive_key: String,
    /// Years that could not be placed within any drive's usable budget.
    pub overflow_years: Vec<String>,
    /// Human-readable notes for the worker (localized by the UI where shown).
    pub warnings: Vec<String>,
    /// Human-readable label suggestion per drive slot, e.g. "A · 2012–2017".
    pub labels: Vec<(String, String)>,
}

/// Usable photo bytes on a drive slot, after headroom and non-photo usage.
pub fn usable_bytes(capacity_bytes: u64, non_photo_bytes: u64) -> u64 {
    let headroom = (capacity_bytes / 100 * HEADROOM_PERCENT).max(MIN_HEADROOM_BYTES);
    capacity_bytes
        .saturating_sub(headroom)
        .saturating_sub(non_photo_bytes)
}

/// Usable bytes for a `DriveCapacity` row.
pub fn usable_for(d: &DriveCapacity) -> u64 {
    // If non_photo_bytes was not filled in, derive it from capacity - free.
    let non_photo = if d.non_photo_bytes > 0 || d.free_bytes == 0 {
        d.non_photo_bytes
    } else {
        d.capacity_bytes.saturating_sub(d.free_bytes)
    };
    usable_bytes(d.capacity_bytes, non_photo)
}

/// Propose a plan.
///
/// * Drives are considered in slot order (A, B, C, D) and only `active` ones
///   should be passed in by the caller.
/// * Years are sorted ascending and packed greedily into contiguous bands.
/// * A whole year always stays on one drive. If a year does not fit on the
///   current drive, the planner tries the next drive with remaining budget; if
///   it fits nowhere it is listed in `overflow_years` and packing continues on
///   the same drive for smaller following years.
/// * `unknown`-date bytes are placed on the drive with the most remaining
///   usable bytes after all years are packed (ties → last drive, so the
///   "current" drive D is preferred).
pub fn propose(years: &[YearSize], drives: &[DriveCapacity]) -> PlanProposal {
    let mut warnings: Vec<String> = Vec::new();
    let mut overflow_years: Vec<String> = Vec::new();

    if drives.is_empty() {
        return PlanProposal {
            entries: vec![],
            unknown_drive_key: String::new(),
            overflow_years: years.iter().map(|y| y.year_key.clone()).collect(),
            warnings: vec!["No drives available to make a plan.".to_string()],
            labels: vec![],
        };
    }

    let mut caps = drives.to_vec();
    caps.sort_by(|a, b| a.drive_key.cmp(&b.drive_key));
    let mut remaining: Vec<u64> = caps.iter().map(usable_for).collect();

    // Separate known years (sorted ascending) from the unknown bucket.
    let mut known: Vec<&YearSize> = years.iter().filter(|y| y.year.is_some()).collect();
    known.sort_by_key(|y| y.year.unwrap_or(i32::MAX));
    let unknown_bytes: u64 = years
        .iter()
        .filter(|y| y.year.is_none())
        .map(|y| y.bytes)
        .sum();
    let has_unknown = years.iter().any(|y| y.year.is_none());

    let mut entries: Vec<PlanYear> = Vec::new();
    let mut drive_idx = 0usize;

    for ys in known {
        let need = ys.bytes;
        // Try current drive first, then later drives.
        let mut placed = false;
        let mut idx = drive_idx;
        while idx < caps.len() {
            if need <= remaining[idx] {
                placed = true;
                break;
            }
            idx += 1;
        }
        if placed {
            drive_idx = idx;
            remaining[drive_idx] -= need;
            entries.push(PlanYear {
                year_key: ys.year_key.clone(),
                year: ys.year,
                drive_key: caps[drive_idx].drive_key.clone(),
                est_bytes: need,
            });
        } else {
            overflow_years.push(ys.year_key.clone());
        }
    }

    // Unknown bucket goes to the drive with the most remaining usable bytes;
    // ties prefer the last drive (D), the "current" drive.
    // `max_by_key` returns the last maximum on ties → forward order prefers D on ties.
    let unknown_idx = remaining
        .iter()
        .enumerate()
        .max_by_key(|(_, rem)| **rem)
        .map(|(i, _)| i)
        .unwrap_or(caps.len() - 1);
    let unknown_drive_key = caps[unknown_idx].drive_key.clone();
    if has_unknown {
        let need = unknown_bytes;
        if need <= remaining[unknown_idx] {
            remaining[unknown_idx] -= need;
        } else {
            overflow_years.push("unknown".to_string());
            warnings.push("Photos without a date no longer fit on the selected drive.".to_string());
        }
        entries.push(PlanYear {
            year_key: "unknown".to_string(),
            year: None,
            drive_key: unknown_drive_key.clone(),
            est_bytes: need,
        });
    }

    // Sort output: known years ascending, unknown last.
    entries.sort_by_key(|e| (e.year.is_none(), e.year.unwrap_or(i32::MAX)));

    // Labels per drive slot based on assigned year ranges.
    let mut labels: Vec<(String, String)> = Vec::new();
    for cap in &caps {
        let mut ys: Vec<i32> = entries
            .iter()
            .filter(|e| e.drive_key == cap.drive_key)
            .filter_map(|e| e.year)
            .collect();
        ys.sort_unstable();
        let text = if ys.is_empty() {
            format!("{} · no years", cap.drive_key)
        } else if ys.len() == 1 {
            format!("{} · {}", cap.drive_key, ys[0])
        } else {
            let contiguous = ys.windows(2).all(|w| w[1] == w[0] + 1);
            if contiguous {
                format!("{} · {}–{}", cap.drive_key, ys[0], ys[ys.len() - 1])
            } else {
                // Non-contiguous (rare, caused by overflow): list the years.
                let list: Vec<String> = ys.iter().map(|y| y.to_string()).collect();
                format!("{} · {}", cap.drive_key, list.join(", "))
            }
        };
        labels.push((cap.drive_key.clone(), text));
    }

    if !overflow_years.is_empty() {
        warnings.push(format!(
            "These years do not fit in the plan: {}. Free up space or adjust the plan.",
            overflow_years.join(", ")
        ));
    }
    PlanProposal {
        entries,
        unknown_drive_key,
        overflow_years,
        warnings,
        labels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GIB: u64 = 1024 * 1024 * 1024;

    fn ys(year: i32, gib: u64) -> YearSize {
        YearSize {
            year_key: year.to_string(),
            year: Some(year),
            bytes: gib * GIB,
        }
    }
    fn dc(key: &str, capacity_gib: u64, non_photo_gib: u64) -> DriveCapacity {
        DriveCapacity {
            drive_key: key.to_string(),
            display_name: format!("Schijf {key}"),
            capacity_bytes: capacity_gib * GIB,
            free_bytes: (capacity_gib.saturating_sub(non_photo_gib)) * GIB,
            non_photo_bytes: non_photo_gib * GIB,
        }
    }

    #[test]
    fn headroom_rules() {
        // 4 TB drive: 10% = 400 GB > 20 GiB → usable = 4000 - 400 = 3600 GiB (with GiB units here)
        assert_eq!(usable_bytes(4000 * GIB, 0), 3600 * GIB);
        // 100 GiB drive: 10% = 10 GiB, min headroom 20 GiB wins → 80 GiB
        assert_eq!(usable_bytes(100 * GIB, 0), 80 * GIB);
        // small drive: saturates at 0
        assert_eq!(usable_bytes(10 * GIB, 0), 0);
        // non-photo usage is subtracted
        assert_eq!(usable_bytes(1000 * GIB, 100 * GIB), 800 * GIB);
    }

    #[test]
    fn packs_contiguous_whole_years() {
        // A: 500 GiB → usable 450; B: 500 GiB → usable 450; C: 500 GiB → usable 450
        let drives = vec![dc("A", 500, 0), dc("B", 500, 0), dc("C", 500, 0)];
        let years = vec![
            ys(2014, 100),
            ys(2015, 150),
            ys(2016, 180),
            ys(2017, 200),
            ys(2018, 300),
            ys(2019, 140),
            ys(2020, 10),
        ];
        let p = propose(&years, &drives);
        assert!(p.overflow_years.is_empty(), "{:?}", p.overflow_years);
        // 2014+2015+2016 = 430 ≤ 450 → A
        // 2017 = 200 ≤ 450 → B; 2018 doesn't fit B (100 left) → C
        // 2019 fits C (450-300=150); 2020 fits C too
        let drive = |y: i32| {
            p.entries
                .iter()
                .find(|e| e.year == Some(y))
                .unwrap()
                .drive_key
                .clone()
        };
        assert_eq!(drive(2014), "A");
        assert_eq!(drive(2015), "A");
        assert_eq!(drive(2016), "A");
        assert_eq!(drive(2017), "B");
        assert_eq!(drive(2018), "C");
        assert_eq!(drive(2019), "C");
        assert_eq!(drive(2020), "C");
        assert!(p
            .labels
            .iter()
            .any(|(k, v)| k == "A" && v == "A · 2014–2016"));
        assert!(p.labels.iter().any(|(k, v)| k == "B" && v == "B · 2017"));
        assert!(p
            .labels
            .iter()
            .any(|(k, v)| k == "C" && v == "C · 2018–2020"));
    }

    #[test]
    fn reports_overflow_and_keeps_packing() {
        let drives = vec![dc("A", 100, 0)]; // usable 80
        let years = vec![ys(2020, 30), ys(2021, 90), ys(2022, 20)];
        let p = propose(&years, &drives);
        assert_eq!(p.overflow_years, vec!["2021".to_string()]);
        let d = |y: i32| {
            p.entries
                .iter()
                .find(|e| e.year == Some(y))
                .unwrap()
                .drive_key
                .clone()
        };
        assert_eq!(d(2020), "A");
        assert_eq!(d(2022), "A");
        assert!(p.entries.iter().all(|e| e.year != Some(2021)));
        assert!(p.warnings.iter().any(|w| w.contains("2021")));
    }

    #[test]
    fn unknown_bucket_goes_to_drive_with_most_room_preferring_later_drive() {
        let drives = vec![dc("A", 500, 0), dc("B", 500, 0)];
        // 2020 100 GiB → A (remaining 350); 2021 150 GiB → A (remaining 200);
        // unknown 50 GiB: B has 450 remaining → B.
        let years = vec![
            ys(2020, 100),
            ys(2021, 150),
            YearSize {
                year_key: "unknown".into(),
                year: None,
                bytes: 50 * GIB,
            },
        ];
        let p = propose(&years, &drives);
        assert_eq!(p.unknown_drive_key, "B");
        assert_eq!(
            p.entries
                .iter()
                .find(|e| e.year_key == "unknown")
                .unwrap()
                .drive_key,
            "B"
        );
        // Tie: both empty → last drive preferred.
        let p2 = propose(
            &[YearSize {
                year_key: "unknown".into(),
                year: None,
                bytes: GIB,
            }],
            &vec![dc("A", 500, 0), dc("B", 500, 0)],
        );
        assert_eq!(p2.unknown_drive_key, "B");
    }

    #[test]
    fn empty_drives() -> () {
        let p = propose(&[ys(2024, 1)], &[]);
        assert_eq!(p.overflow_years, vec!["2024".to_string()]);
        assert!(p.labels.is_empty());
    }
}
