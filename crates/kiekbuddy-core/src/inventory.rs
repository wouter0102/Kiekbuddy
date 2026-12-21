//! Parser for the JSON report produced by `scripts/inventory/Kiekbuddy-Inventaris.ps1`
//! (`schemaVersion: 1`). Used to seed the drive planner and the first-run
//! summary from real data collected on the client's PC.

use serde::{Deserialize, Serialize};

use crate::planner::{DriveCapacity, YearSize};
use crate::{CoreError, CoreResult};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InventoryReport {
    #[serde(default, rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(default)]
    pub generated_at: Option<String>,
    #[serde(default)]
    pub totals: InventoryTotals,
    #[serde(default)]
    pub drives: Vec<InventoryDrive>,
    #[serde(default)]
    pub formats: Vec<InventoryFormat>,
    #[serde(default)]
    pub years: Vec<InventoryYear>,
    #[serde(default)]
    pub duplicates: InventoryDuplicates,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InventoryTotals {
    #[serde(default)]
    pub photos: u64,
    #[serde(default)]
    pub gb: f64,
    #[serde(default, rename = "scanErrors")]
    pub scan_errors: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InventoryDrive {
    #[serde(default)]
    pub letter: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, rename = "driveType")]
    pub drive_type: String,
    #[serde(default, rename = "fileSystem")]
    pub file_system: Option<String>,
    #[serde(default, rename = "volumeGuid")]
    pub volume_guid: Option<String>,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default, rename = "sizeGB")]
    pub size_gb: f64,
    #[serde(default, rename = "freeGB")]
    pub free_gb: f64,
    #[serde(default)]
    pub photos: u64,
    #[serde(default, rename = "photoGB")]
    pub photo_gb: f64,
    #[serde(default, rename = "unknownDate")]
    pub unknown_date: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InventoryFormat {
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub photos: u64,
    #[serde(default)]
    pub gb: f64,
}

/// `year` is a string in the JSON ("2024" or "unknown").
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InventoryYear {
    #[serde(default)]
    pub year: String,
    #[serde(default)]
    pub photos: u64,
    #[serde(default)]
    pub gb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct InventoryDuplicates {
    #[serde(default)]
    pub computed: bool,
    #[serde(default)]
    pub groups: u64,
    #[serde(default, rename = "reclaimableGB")]
    pub reclaimable_gb: f64,
    #[serde(default, rename = "singleCopyGB")]
    pub single_copy_gb: f64,
}

/// Parse an inventory JSON report.
pub fn parse(json: &str) -> CoreResult<InventoryReport> {
    let report: InventoryReport = serde_json::from_str(json)?;
    if report.schema_version != 0 && report.schema_version != 1 {
        return Err(CoreError::InvalidInput(format!(
            "unsupported inventory schemaVersion {}",
            report.schema_version
        )));
    }
    Ok(report)
}

/// Per-year photo sizes from the inventory (`unknown` gets `year = None`).
pub fn year_sizes(report: &InventoryReport) -> Vec<YearSize> {
    report
        .years
        .iter()
        .map(|y| {
            let (year, key) = match y.year.trim() {
                "unknown" | "" => (None, "unknown".to_string()),
                other => match other.parse::<i32>() {
                    Ok(n) => (Some(n), n.to_string()),
                    Err(_) => (None, other.to_string()),
                },
            };
            YearSize {
                year_key: key,
                year,
                bytes: (y.gb * GIB).round().max(0.0) as u64,
            }
        })
        .collect()
}

/// Convert an inventory drive into a planner `DriveCapacity` for the given slot.
///
/// `non_photo_bytes` = used bytes on the drive that are not managed photos:
/// `capacity − free − photo_bytes` (clamped at zero).
pub fn drive_capacity(slot_key: &str, display_name: &str, d: &InventoryDrive) -> DriveCapacity {
    let capacity = (d.size_gb * GIB).round().max(0.0) as u64;
    let free = (d.free_gb * GIB).round().max(0.0) as u64;
    let photos = (d.photo_gb * GIB).round().max(0.0) as u64;
    let used = capacity.saturating_sub(free);
    let non_photo = used.saturating_sub(photos);
    DriveCapacity {
        drive_key: slot_key.to_string(),
        display_name: display_name.to_string(),
        capacity_bytes: capacity,
        free_bytes: free,
        non_photo_bytes: non_photo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "schemaVersion": 1,
      "generatedAt": "2026-12-21T16:00:00",
      "totals": { "photos": 10, "gb": 4.5, "foldersSeen": 3, "scanSeconds": 1.2, "scanErrors": 0 },
      "drives": [
        { "letter": "D:", "label": "Foto-HDD 1", "driveType": "Removable", "fileSystem": "NTFS",
          "volumeGuid": "\\\\?\\Volume{abc}\\", "serial": "1A2B3C4D",
          "sizeGB": 3726.0, "freeGB": 810.5, "photos": 10, "photoGB": 4.0, "unknownDate": 2 }
      ],
      "formats": [ { "category": "standard", "photos": 9, "gb": 4.0 } ],
      "years": [
        { "year": "2024", "photos": 6, "gb": 3.0 },
        { "year": "2025", "photos": 2, "gb": 0.5 },
        { "year": "unknown", "photos": 2, "gb": 0.1 }
      ],
      "duplicates": { "computed": true, "groups": 1, "reclaimableGB": 0.2, "singleCopyGB": 3.9 }
    }"#;

    #[test]
    fn parses_inventory_and_builds_year_sizes() {
        let r = parse(SAMPLE).unwrap();
        assert_eq!(r.totals.photos, 10);
        assert_eq!(r.drives.len(), 1);
        let ys = year_sizes(&r);
        assert_eq!(ys.len(), 3);
        assert_eq!(ys[0].year, Some(2024));
        assert_eq!(ys[2].year, None);
        assert_eq!(ys[2].year_key, "unknown");
        assert!((ys[0].bytes as f64 / (1024.0 * 1024.0 * 1024.0) - 3.0).abs() < 0.01);
    }

    #[test]
    fn drive_capacity_subtracts_non_photo_usage() {
        let r = parse(SAMPLE).unwrap();
        let cap = drive_capacity("A", "Schijf A", &r.drives[0]);
        let gib = 1024.0 * 1024.0 * 1024.0;
        assert!((cap.capacity_bytes as f64 / gib - 3726.0).abs() < 0.01);
        // non-photo = (3726 - 810.5) - 4.0 = 2911.5 GB
        assert!((cap.non_photo_bytes as f64 / gib - 2911.5).abs() < 0.1);
    }

    #[test]
    fn rejects_future_schema() {
        assert!(parse(r#"{"schemaVersion": 9}"#).is_err());
        assert!(parse("not json").is_err());
    }
}
