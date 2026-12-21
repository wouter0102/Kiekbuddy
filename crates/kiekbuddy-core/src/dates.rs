//! Capture-date parsing and formatting. Dates are camera-local wall-clock
//! times stored as `YYYY-MM-DDTHH:MM:SS`. A date is only accepted when it is a
//! real calendar date between 1970 and 2100 — otherwise it is discarded and the
//! photo ends up in the "Onbekende datum" bucket. File mtimes are never used as
//! a capture date.

use chrono::{Datelike, NaiveDate, NaiveDateTime};

pub const MIN_YEAR: i32 = 1970;
pub const MAX_YEAR: i32 = 2100;
pub const ISO_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";

/// Parse the EXIF style `"YYYY:MM:DD HH:MM:SS"` (or with dashes) into ISO.
/// Returns `None` for invalid calendars, out-of-range years or garbage.
pub fn parse_exif_datetime(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .trim_end_matches('\0');
    if trimmed.len() < 19 {
        return None;
    }
    let s: String = trimmed
        .chars()
        .take(19)
        .map(|c| {
            if c == ':'
                && trimmed
                    .chars()
                    .take(19)
                    .collect::<String>()
                    .matches(':')
                    .count()
                    > 0
            {
                c
            } else {
                c
            }
        })
        .collect();
    // Support both "2024:07:14 10:22:31" and "2024-07-14 10:22:31" / ISO "T".
    let mut parts = s.split(|c| c == ' ' || c == 'T');
    let date_part = parts.next()?;
    let time_part = parts.next()?;
    let date_norm = date_part.replace([':', '-'], "-");
    let time_norm = time_part;
    let full = format!("{date_norm} {time_norm}");
    let dt = NaiveDateTime::parse_from_str(&full, "%Y-%m-%d %H:%M:%S").ok()?;
    datetime_to_iso(dt)
}

fn datetime_to_iso(dt: NaiveDateTime) -> Option<String> {
    let year = dt.year();
    if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
        return None;
    }
    Some(dt.format(ISO_FORMAT).to_string())
}

/// Accept only a valid `YYYY-MM-DDTHH:MM:SS` within range.
pub fn parse_iso(iso: &str) -> Option<NaiveDateTime> {
    let trimmed = iso.trim();
    let dt = NaiveDateTime::parse_from_str(trimmed, ISO_FORMAT).ok()?;
    if !(MIN_YEAR..=MAX_YEAR).contains(&dt.year()) {
        return None;
    }
    Some(dt)
}

/// Build an ISO timestamp from a calendar date at midnight (used for shell dates).
pub fn iso_from_ymd_hms(year: i32, month: u32, day: u32, h: u32, m: u32, s: u32) -> Option<String> {
    if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
        return None;
    }
    let d = NaiveDate::from_ymd_opt(year, month, day)?;
    let dt = d.and_hms_opt(h, m, s)?;
    datetime_to_iso(dt)
}

/// `(year, month)` of an ISO timestamp.
pub fn year_month(iso: &str) -> Option<(i32, u32)> {
    let dt = parse_iso(iso)?;
    Some((dt.year(), dt.month()))
}

/// `(year, month)` tuple for sorting/grouping.
pub fn year_month_parts(iso: Option<&str>) -> (Option<i32>, Option<u32>) {
    match iso.and_then(year_month) {
        Some((y, m)) => (Some(y), Some(m)),
        None => (None, None),
    }
}

const NL_MONTHS: [&str; 12] = [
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

/// Display date in the given language: "14 juli 2026" (Dutch) / "14 July 2026" (English).
pub fn format_nl_date(iso: &str) -> String {
    match parse_iso(iso) {
        Some(dt) => format!(
            "{} {} {}",
            dt.day(),
            NL_MONTHS[(dt.month() - 1) as usize],
            dt.year()
        ),
        None => iso.to_string(),
    }
}

/// Month label for filters in the given language: "juli 2026" / "July 2026".
pub fn format_nl_month(year: i32, month: u32) -> String {
    let name = NL_MONTHS
        .get(month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("");
    format!("{name} {year}")
}

/// Current UTC time as ISO-8601 with `Z` suffix (for DB bookkeeping).
pub fn now_utc_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exif_colon_format() {
        assert_eq!(
            parse_exif_datetime("2024:07:14 10:22:31").as_deref(),
            Some("2024-07-14T10:22:31")
        );
        assert_eq!(
            parse_exif_datetime("2024:07:14 10:22:31\0").as_deref(),
            Some("2024-07-14T10:22:31")
        );
    }

    #[test]
    fn accepts_dash_and_iso_t() {
        assert_eq!(
            parse_exif_datetime("2025-01-02 03:04:05").as_deref(),
            Some("2025-01-02T03:04:05")
        );
        assert_eq!(
            parse_exif_datetime("2025-01-02T03:04:05").as_deref(),
            Some("2025-01-02T03:04:05")
        );
    }

    #[test]
    fn rejects_invalid_and_out_of_range_dates() {
        assert_eq!(parse_exif_datetime("0000:00:00 00:00:00"), None);
        assert_eq!(parse_exif_datetime("2024:02:30 10:00:00"), None);
        assert_eq!(parse_exif_datetime("1969:12:31 23:59:59"), None);
        assert_eq!(parse_exif_datetime("2101:01:01 00:00:00"), None);
        assert_eq!(parse_exif_datetime("    :  :     :  :  "), None);
        assert_eq!(parse_exif_datetime(""), None);
    }

    #[test]
    fn year_month_and_localized_format() {
        assert_eq!(year_month("2024-07-14T10:22:31"), Some((2024, 7)));
        assert_eq!(
            year_month_parts(Some("2024-07-14T10:22:31")),
            (Some(2024), Some(7))
        );
        assert_eq!(year_month_parts(None), (None, None));
        assert_eq!(format_nl_date("2026-07-04T09:00:00"), "4 juli 2026");
        assert_eq!(format_nl_month(2026, 7), "juli 2026");
    }
}
