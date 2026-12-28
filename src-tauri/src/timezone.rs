use chrono::{DateTime, Local, NaiveDateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use std::sync::OnceLock;
use tzf_rs::DefaultFinder;

#[derive(Debug, Clone)]
pub struct ResolvedTimestamp {
    /// Local wall-clock date/time (EXIF DateTimeOriginal, CreateDate, ModifyDate).
    pub local_dt: NaiveDateTime,
    /// True UTC instant (QuickTime:CreateDate per spec, Windows NTFS FileTimes).
    pub utc_dt: NaiveDateTime,
    /// EXIF 2.31 / ISO-8601 offset string (e.g. "+05:30", "-04:00"), when known.
    pub offset: Option<String>,
}

fn finder() -> &'static DefaultFinder {
    static FINDER: OnceLock<DefaultFinder> = OnceLock::new();
    FINDER.get_or_init(DefaultFinder::new)
}

pub fn format_offset_secs(offset_secs: i32) -> String {
    let sign = if offset_secs >= 0 { '+' } else { '-' };
    let abs = offset_secs.abs();
    let hours = abs / 3600;
    let minutes = (abs % 3600) / 60;
    format!("{}{:02}:{:02}", sign, hours, minutes)
}

/// Resolves an IANA timezone from `(lat, lon)`.
/// Note: `tzf-rs` takes `(longitude, latitude)` in that order.
pub fn lookup_tz_from_gps(lat: f64, lon: f64) -> Option<Tz> {
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    if lat.abs() < 1e-6 && lon.abs() < 1e-6 {
        return None;
    }
    let name = finder().get_tz_name(lon, lat);
    if name.is_empty() {
        return None;
    }
    name.parse::<Tz>().ok()
}

/// Converts a UTC Unix timestamp (from Google Takeout JSON sidecars) into
/// local wall-clock time, UTC instant, and offset string based on `timezone_mode`:
/// - `"gps_then_local"` (default): GPS -> IANA historical DST, falling back to system local time.
/// - `"local"`: System local timezone at that historical instant.
/// - `"utc"`: Raw UTC (`+00:00`).
pub fn resolve_utc_timestamp(
    unix_secs: i64,
    gps: Option<(f64, f64)>,
    timezone_mode: &str,
) -> Option<ResolvedTimestamp> {
    let utc_dt: DateTime<Utc> = DateTime::from_timestamp(unix_secs, 0)?;
    let utc_naive = utc_dt.naive_utc();

    match timezone_mode {
        "utc" => Some(ResolvedTimestamp {
            local_dt: utc_naive,
            utc_dt: utc_naive,
            offset: Some("+00:00".to_string()),
        }),
        "local" => {
            let local_dt = Local.from_utc_datetime(&utc_naive);
            let offset_secs = local_dt.offset().fix().local_minus_utc();
            Some(ResolvedTimestamp {
                local_dt: local_dt.naive_local(),
                utc_dt: utc_naive,
                offset: Some(format_offset_secs(offset_secs)),
            })
        }
        _ => {
            if let Some((lat, lon)) = gps {
                if let Some(tz) = lookup_tz_from_gps(lat, lon) {
                    let local_dt = tz.from_utc_datetime(&utc_naive);
                    let offset_secs = local_dt.offset().fix().local_minus_utc();
                    return Some(ResolvedTimestamp {
                        local_dt: local_dt.naive_local(),
                        utc_dt: utc_naive,
                        offset: Some(format_offset_secs(offset_secs)),
                    });
                }
            }
            let local_dt = Local.from_utc_datetime(&utc_naive);
            let offset_secs = local_dt.offset().fix().local_minus_utc();
            Some(ResolvedTimestamp {
                local_dt: local_dt.naive_local(),
                utc_dt: utc_naive,
                offset: Some(format_offset_secs(offset_secs)),
            })
        }
    }
}

/// Wraps a timestamp parsed from a filename or folder name.
/// Camera/phone filenames are already local wall-clock time, so we never shift them
/// through GPS/UTC offset math; we only convert to UTC for NTFS file times.
pub fn resolve_local_filename_timestamp(local_dt: NaiveDateTime) -> ResolvedTimestamp {
    let utc_dt = Local
        .from_local_datetime(&local_dt)
        .earliest()
        .map(|dt| dt.with_timezone(&Utc).naive_utc())
        .unwrap_or(local_dt);
    ResolvedTimestamp {
        local_dt,
        utc_dt,
        offset: None,
    }
}