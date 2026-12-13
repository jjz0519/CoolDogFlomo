use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use std::sync::Mutex;
use ulid::{Generator, Ulid};

use crate::error::{CoreError, CoreResult};

/// Canonical fixed timezone used across clients, backend, and Google Drive for all
/// daily/monthly bucketing (heatmap, calendar stats, daily review, Drive mirrors, attachments, backups).
pub const BUCKET_TIMEZONE_NAME: &str = "Pacific/Auckland";
pub const BUCKET_TIMEZONE: Tz = chrono_tz::Pacific::Auckland;

/// Number of calendar days in `(year, month)` where `month` is 1..=12.
/// Returns `0` if `month` is out of range or `year` overflows.
pub fn days_in_month(year: i32, month: u32) -> u32 {
    if !(1..=12).contains(&month) {
        return 0;
    }
    let next = if month == 12 {
        year.checked_add(1)
            .and_then(|y| NaiveDate::from_ymd_opt(y, 1, 1))
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    let (Some(first), Some(next)) = (NaiveDate::from_ymd_opt(year, month, 1), next) else {
        return 0;
    };
    (next - first).num_days().max(0) as u32
}

/// Validate that an entity/attachment ID contains only safe path/URL segment characters
/// (`[0-9A-Za-z_-]`, length 1..=64). Rejects `/`, `\`, `.`, `?`, `#`, `%`, whitespace, etc.
pub fn is_safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn validate_safe_id(s: &str, field: &str) -> CoreResult<()> {
    if is_safe_id(s) {
        Ok(())
    } else {
        Err(CoreError::InvalidArgument(format!(
            "invalid {field}: must be 1..=64 ASCII alphanumeric/underscore/hyphen characters"
        )))
    }
}

/// Validate a strict 26-char Crockford Base32 ULID.
pub fn is_valid_ulid(s: &str) -> bool {
    s.len() == 26
        && s.bytes().all(|b| {
            matches!(
                b,
                b'0'..=b'9'
                    | b'A'..=b'H'
                    | b'J'..=b'K'
                    | b'M'..=b'N'
                    | b'P'..=b'T'
                    | b'V'..=b'Z'
                    | b'a'..=b'h'
                    | b'j'..=b'k'
                    | b'm'..=b'n'
                    | b'p'..=b't'
                    | b'v'..=b'z'
            )
        })
        && Ulid::from_string(s).is_ok()
}

/// Validate a setting key (no `/`, `\`, `..`, `?`, `#`, whitespace, or control chars; length 1..=128).
pub fn is_safe_setting_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
}

pub fn validate_safe_setting_key(s: &str) -> CoreResult<()> {
    if is_safe_setting_key(s) {
        Ok(())
    } else {
        Err(CoreError::InvalidArgument(format!(
            "invalid setting key '{s}'"
        )))
    }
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

/// Build a ULID whose time part is `timestamp_ms` and whose random part is derived from `seed`,
/// so the same inputs always yield the same ID (used to make server-side conflict copies idempotent).
pub fn deterministic_ulid(timestamp_ms: u64, seed: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(seed);
    let mut random = [0u8; 16];
    random.copy_from_slice(&digest[..16]);
    Ulid::from_parts(timestamp_ms, u128::from_be_bytes(random)).to_string()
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

/// Parse any RFC 3339 timestamp and normalize to canonical UTC millisecond ISO (`YYYY-MM-DDTHH:MM:SS.fffZ`).
pub fn normalize_utc_iso(s: &str) -> CoreResult<String> {
    Ok(format_utc_iso(parse_utc_iso(s)?))
}

/// Compare two RFC 3339 timestamp strings chronologically (handles differing fractional-second precisions
/// like `.123Z` vs `.123456Z` and timezone offsets). Falls back to lexicographical order if unparseable.
pub fn compare_utc_iso(a: &str, b: &str) -> std::cmp::Ordering {
    match (parse_utc_iso(a), parse_utc_iso(b)) {
        (Ok(da), Ok(db)) => da.cmp(&db),
        _ => a.cmp(b),
    }
}

/// Convert a UTC timestamp string into a local calendar date in `tz`.
pub fn utc_to_local_date(utc_iso: &str, tz: Tz) -> CoreResult<NaiveDate> {
    let dt = parse_utc_iso(utc_iso)?;
    Ok(dt.with_timezone(&tz).date_naive())
}

/// Convert a UTC timestamp string into a `(year, month)` pair in `tz`.
pub fn utc_to_local_year_month(utc_iso: &str, tz: Tz) -> CoreResult<(i32, u32)> {
    let d = utc_to_local_date(utc_iso, tz)?;
    Ok((
        chrono::Datelike::year(&d),
        chrono::Datelike::month(&d),
    ))
}

/// Convert a UTC timestamp string into a `YYYY-MM` bucket key in `tz`.
pub fn utc_to_local_year_month_str(utc_iso: &str, tz: Tz) -> CoreResult<String> {
    let (y, m) = utc_to_local_year_month(utc_iso, tz)?;
    Ok(format!("{y:04}-{m:02}"))
}

/// Format a UTC timestamp string as `YYYY-MM-DD HH:MM:SS` in `tz`.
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
        .ok_or_else(|| CoreError::InvalidArgument("non-existent or ambiguous local month start".into()))?
        .with_timezone(&Utc);
    let end_utc = tz
        .from_local_datetime(&next_month_first.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .ok_or_else(|| CoreError::InvalidArgument("non-existent or ambiguous local month end".into()))?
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
        .ok_or_else(|| CoreError::InvalidArgument("non-existent or ambiguous local start date".into()))?
        .with_timezone(&Utc);
    let end_utc = tz
        .from_local_datetime(&end_naive)
        .earliest()
        .ok_or_else(|| CoreError::InvalidArgument("non-existent or ambiguous local end date".into()))?
        .with_timezone(&Utc);

    Ok((format_utc_iso(start_utc), format_utc_iso(end_utc)))
}

/// Return today's date in `tz`.
pub fn today_in_tz(tz: Tz) -> NaiveDate {
    Utc::now().with_timezone(&tz).date_naive()
}

/// Return the UTC start of today (00:00:00 in `tz`, gracefully advancing past any DST midnight gap).
pub fn today_start_utc(tz: Tz) -> DateTime<Utc> {
    let today = today_in_tz(tz);
    for hour in 0..=2 {
        if let Some(naive) = today.and_hms_opt(hour, 0, 0) {
            if let Some(dt) = tz.from_local_datetime(&naive).earliest() {
                return dt.with_timezone(&Utc);
            }
        }
    }
    Utc::now()
}
