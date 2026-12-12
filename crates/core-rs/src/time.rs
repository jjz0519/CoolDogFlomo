use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use std::sync::Mutex;
use ulid::{Generator, Ulid};

use crate::error::{CoreError, CoreResult};

/// Canonical fixed timezone used across clients, backend, and Google Drive for all
/// daily/monthly bucketing (heatmap, calendar stats, daily review, Drive mirrors, attachments, backups).
pub const BUCKET_TIMEZONE_NAME: &str = "Pacific/Auckland";
pub const BUCKET_TIMEZONE: Tz = chrono_tz::Pacific::Auckland;

/// Detect the OS system IANA timezone (e.g., "Pacific/Auckland", "Asia/Shanghai") for UI display,
/// falling back to `BUCKET_TIMEZONE_NAME` if unavailable or unrecognized.
pub fn detect_system_timezone() -> String {
    if let Ok(name) = iana_time_zone::get_timezone() {
        if name.parse::<Tz>().is_ok() {
            return name;
        }
    }
    BUCKET_TIMEZONE_NAME.to_string()
}

/// Number of calendar days in `(year, month)` where `month` is 1..=12.
pub fn days_in_month(year: i32, month: u32) -> u32 {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .expect("valid next month date");
    let first = NaiveDate::from_ymd_opt(year, month, 1).expect("valid first of month");
    (next - first).num_days() as u32
}

static ULID_GEN: Mutex<Option<Generator>> = Mutex::new(None);

/// Generate a monotonically increasing ULID string (uppercase 26-char Crockford Base32).
pub fn next_ulid() -> String {
    let mut guard = ULID_GEN.lock().unwrap_or_else(|e| e.into_inner());
    let gen = guard.get_or_insert_with(Generator::new);
    match gen.generate() {
        Ok(id) => id.to_string(),
        Err(_) => Ulid::new().to_string(),
    }
}

/// Current UTC timestamp formatted in RFC 3339 with millisecond precision (lexicographically sortable).
pub fn now_utc_iso() -> String {
    format_utc_iso(Utc::now())
}

pub fn format_utc_iso(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub fn parse_utc_iso(s: &str) -> CoreResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| CoreError::InvalidArgument(format!("invalid timestamp '{s}': {e}")))
}

pub fn parse_timezone(tz_name: &str) -> CoreResult<Tz> {
    tz_name
        .parse::<Tz>()
        .map_err(|_| CoreError::InvalidTimezone(tz_name.to_string()))
}

/// Convert a UTC timestamp string into a YYYY-MM-DD date string in the user's timezone.
pub fn utc_to_local_date(utc_iso: &str, tz: Tz) -> CoreResult<NaiveDate> {
    let dt = parse_utc_iso(utc_iso)?;
    Ok(dt.with_timezone(&tz).date_naive())
}

/// Convert a UTC timestamp string into a YYYY-MM string in the user's timezone.
pub fn utc_to_local_year_month(utc_iso: &str, tz: Tz) -> CoreResult<(i32, u32)> {
    let d = utc_to_local_date(utc_iso, tz)?;
    Ok((
        chrono::Datelike::year(&d),
        chrono::Datelike::month(&d),
    ))
}

/// Convert a UTC timestamp string into a `YYYY-MM` bucket key in the user's timezone.
pub fn utc_to_local_year_month_str(utc_iso: &str, tz: Tz) -> CoreResult<String> {
    let (y, m) = utc_to_local_year_month(utc_iso, tz)?;
    Ok(format!("{y:04}-{m:02}"))
}

/// Format a UTC timestamp string as `YYYY-MM-DD HH:MM:SS` in the user's timezone.
pub fn format_local_datetime(utc_iso: &str, tz: Tz) -> CoreResult<String> {
    let dt = parse_utc_iso(utc_iso)?;
    Ok(dt.with_timezone(&tz).format("%Y-%m-%d %H:%M:%S").to_string())
}

/// Compute the UTC `[start, end)` bounds covering a local calendar month `YYYY-MM` in `tz`.
pub fn local_month_utc_bounds(year_month: &str, tz: Tz) -> CoreResult<(String, String)> {
    let parts: Vec<&str> = year_month.split('-').collect();
    if parts.len() != 2 {
        return Err(CoreError::InvalidArgument(format!(
            "invalid year-month '{year_month}', expected YYYY-MM"
        )));
    }
    let year: i32 = parts[0]
        .parse()
        .map_err(|_| CoreError::InvalidArgument(format!("invalid year in '{year_month}'")))?;
    let month: u32 = parts[1]
        .parse()
        .map_err(|_| CoreError::InvalidArgument(format!("invalid month in '{year_month}'")))?;
    if !(1..=12).contains(&month) {
        return Err(CoreError::InvalidArgument(format!(
            "invalid month {month} in '{year_month}'"
        )));
    }
    let first = NaiveDate::from_ymd_opt(year, month, 1)
        .ok_or_else(|| CoreError::InvalidArgument(format!("invalid month '{year_month}'")))?;
    let next_month_first = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .ok_or_else(|| CoreError::InvalidArgument("month overflow".into()))?;

    let start_utc = tz
        .from_local_datetime(&first.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .ok_or_else(|| CoreError::InvalidArgument("ambiguous local month start".into()))?
        .with_timezone(&Utc);
    let end_utc = tz
        .from_local_datetime(&next_month_first.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .ok_or_else(|| CoreError::InvalidArgument("ambiguous local month end".into()))?
        .with_timezone(&Utc);

    Ok((format_utc_iso(start_utc), format_utc_iso(end_utc)))
}

/// Compute the UTC [start, end) range covering a local calendar day `YYYY-MM-DD` in `tz`.
pub fn local_day_utc_bounds(date_str: &str, tz: Tz) -> CoreResult<(String, String)> {
    let date = NaiveDate::parse_from_str(date_str, "%Y-%m-%d")
        .map_err(|e| CoreError::InvalidArgument(format!("invalid date '{date_str}': {e}")))?;
    let next_date = date
        .succ_opt()
        .ok_or_else(|| CoreError::InvalidArgument("date overflow".into()))?;
    let start_naive = date.and_hms_opt(0, 0, 0).unwrap();
    let end_naive = next_date.and_hms_opt(0, 0, 0).unwrap();

    let start_utc = tz
        .from_local_datetime(&start_naive)
        .earliest()
        .ok_or_else(|| CoreError::InvalidArgument("ambiguous local start date".into()))?
        .with_timezone(&Utc);
    let end_utc = tz
        .from_local_datetime(&end_naive)
        .earliest()
        .ok_or_else(|| CoreError::InvalidArgument("ambiguous local end date".into()))?
        .with_timezone(&Utc);

    Ok((format_utc_iso(start_utc), format_utc_iso(end_utc)))
}

/// Return today's date in user timezone.
pub fn today_in_tz(tz: Tz) -> NaiveDate {
    Utc::now().with_timezone(&tz).date_naive()
}

/// Return the UTC start of today (00:00:00 in user timezone).
pub fn today_start_utc(tz: Tz) -> DateTime<Utc> {
    let today = today_in_tz(tz);
    let naive = today.and_hms_opt(0, 0, 0).unwrap();
    tz.from_local_datetime(&naive)
        .earliest()
        .expect("valid local midnight")
        .with_timezone(&Utc)
}
