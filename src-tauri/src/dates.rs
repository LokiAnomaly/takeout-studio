use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Utc};
use exif::{In, Rational, Reader, Tag, Value};
use regex::Regex;
use serde::Deserialize;
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct EmbeddedExifSummary {
    pub datetime: Option<NaiveDateTime>,
    pub gps: Option<(f64, f64)>,
}

fn parse_exif_datetime_str(raw: &str) -> Option<NaiveDateTime> {
    let trimmed = raw.trim().trim_matches('"');
    let slice = trimmed.get(..19)?;
    if slice.starts_with("0000")
        || slice.starts_with("1970:01:01")
        || slice.starts_with("1970-01-01")
    {
        return None;
    }
    NaiveDateTime::parse_from_str(slice, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(slice, "%Y:%m:%d %H:%M:%S"))
        .ok()
}

fn dms_to_decimal(rationals: &[Rational]) -> Option<f64> {
    if rationals.len() < 3 || rationals[0].denom == 0 {
        return None;
    }
    let deg = rationals[0].num as f64 / rationals[0].denom as f64;
    let min = if rationals[1].denom != 0 {
        rationals[1].num as f64 / rationals[1].denom as f64
    } else {
        0.0
    };
    let sec = if rationals[2].denom != 0 {
        rationals[2].num as f64 / rationals[2].denom as f64
    } else {
        0.0
    };
    Some(deg + min / 60.0 + sec / 3600.0)
}

/// Reads embedded EXIF capture timestamp and GPS coordinates from an in-memory image header.
/// Pure Rust (no ExifTool process required).
pub fn read_embedded_exif_from_bytes(bytes: &[u8]) -> Option<EmbeddedExifSummary> {
    if bytes.is_empty() {
        return None;
    }
    let mut cursor = Cursor::new(bytes);
    let exif_data = Reader::new().read_from_container(&mut cursor).ok()?;

    let mut datetime = None;
    for tag in &[Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime] {
        if let Some(field) = exif_data.get_field(*tag, In::PRIMARY) {
            let val = field.display_value().to_string();
            if let Some(dt) = parse_exif_datetime_str(&val) {
                datetime = Some(dt);
                break;
            }
        }
    }

    let gps = (|| -> Option<(f64, f64)> {
        let lat_field = exif_data.get_field(Tag::GPSLatitude, In::PRIMARY)?;
        let lon_field = exif_data.get_field(Tag::GPSLongitude, In::PRIMARY)?;

        let mut lat = match &lat_field.value {
            Value::Rational(v) => dms_to_decimal(v)?,
            _ => return None,
        };
        let mut lon = match &lon_field.value {
            Value::Rational(v) => dms_to_decimal(v)?,
            _ => return None,
        };

        if let Some(ref_field) = exif_data.get_field(Tag::GPSLatitudeRef, In::PRIMARY) {
            let s = ref_field.display_value().to_string();
            if s.trim().trim_matches('"').eq_ignore_ascii_case("S") {
                lat = -lat.abs();
            }
        }
        if let Some(ref_field) = exif_data.get_field(Tag::GPSLongitudeRef, In::PRIMARY) {
            let s = ref_field.display_value().to_string();
            if s.trim().trim_matches('"').eq_ignore_ascii_case("W") {
                lon = -lon.abs();
            }
        }

        if lat.abs() < 1e-6 && lon.abs() < 1e-6 {
            return None;
        }
        Some((lat, lon))
    })();

    Some(EmbeddedExifSummary { datetime, gps })
}

/// Returns true if the image header's embedded EXIF already matches every requested
/// timestamp and GPS coordinate (allowing us to skip ExifTool and only update OS file times).
pub fn embedded_exif_matches(
    header: &[u8],
    target_ts: Option<NaiveDateTime>,
    target_gps: Option<(f64, f64)>,
) -> bool {
    if target_ts.is_none() && target_gps.is_none() {
        return false;
    }

    let Some(emb) = read_embedded_exif_from_bytes(header) else {
        return false;
    };

    if let Some(ts) = target_ts {
        match emb.datetime {
            Some(emb_dt) if (emb_dt - ts).num_seconds().abs() <= 1 => {}
            _ => return false,
        }
    }

    if let Some((lat, lon)) = target_gps {
        match emb.gps {
            Some((elat, elon))
                if (elat - lat).abs() < 0.0002 && (elon - lon).abs() < 0.0002 => {}
            _ => return false,
        }
    }

    true
}

/// Checks if an in-memory image header already contains a valid embedded EXIF capture date.
/// Works identically for both disk files and ZIP entries without spawning ExifTool.
pub fn has_embedded_exif_date_from_bytes(bytes: &[u8]) -> bool {
    read_embedded_exif_from_bytes(bytes)
        .and_then(|s| s.datetime)
        .is_some()
}

/// Checks if an image file on disk already contains a valid embedded EXIF capture date.
#[allow(dead_code)]
pub fn has_embedded_exif_date(path: &Path) -> bool {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut reader = BufReader::new(file);
    let exif_data = match Reader::new().read_from_container(&mut reader) {
        Ok(e) => e,
        Err(_) => return false,
    };

    for tag in &[Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime] {
        if let Some(field) = exif_data.get_field(*tag, In::PRIMARY) {
            let val = field.display_value().to_string();
            if parse_exif_datetime_str(&val).is_some() {
                return true;
            }
        }
    }

    false
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuickSidecarTs {
    timestamp: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuickSidecar {
    photo_taken_time: Option<QuickSidecarTs>,
    creation_time: Option<QuickSidecarTs>,
}

/// Quickly extracts the primary Unix timestamp from a Google Takeout JSON sidecar string.
pub fn extract_sidecar_timestamp(json_str: &str) -> Option<i64> {
    let parsed: QuickSidecar = serde_json::from_str(json_str).ok()?;
    let raw = parsed
        .photo_taken_time
        .and_then(|t| t.timestamp)
        .or_else(|| parsed.creation_time.and_then(|t| t.timestamp))?;
    raw.trim().parse::<i64>().ok()
}

/// Flags Unix epoch (1970), pre-1975 camera reset dates, or future timestamps (> current year + 1).
pub fn check_suspicious_unix_timestamp(secs: i64) -> Option<String> {
    if secs <= 86_400 {
        return Some("Unix epoch (1970) or zero timestamp".into());
    }
    let dt = DateTime::from_timestamp(secs, 0)?;
    let year = dt.year();
    let max_valid_year = Utc::now().year() + 1;

    if year < 1975 {
        return Some(format!("Suspiciously old date (year {})", year));
    }
    if year > max_valid_year {
        return Some(format!("Future timestamp (year {})", year));
    }
    None
}

struct FilenamePatterns {
    full_compact: Regex,
    full_separated: Regex,
    whatsapp: Regex,
    date_only: Regex,
    folder_year: Regex,
}

fn patterns() -> &'static FilenamePatterns {
    static PATTERNS: OnceLock<FilenamePatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| FilenamePatterns {
        full_compact: Regex::new(
            r"(?:^|[^0-9])(199\d|20[0-3]\d)(0[1-9]|1[0-2])(0[1-9]|[12]\d|3[01])[_-]([01]\d|2[0-3])([0-5]\d)([0-5]\d)(?:[^0-9]|$)",
        )
        .unwrap(),
        full_separated: Regex::new(
            r"(?:^|[^0-9])(199\d|20[0-3]\d)[-_](0[1-9]|1[0-2])[-_](0[1-9]|[12]\d|3[01])[_ \-T]([01]\d|2[0-3])[:.\-]([0-5]\d)[:.\-]([0-5]\d)(?:[^0-9]|$)",
        )
        .unwrap(),
        whatsapp: Regex::new(
            r"(?i)(?:IMG|VID|PTT|AUD)[-_](199\d|20[0-3]\d)(0[1-9]|1[0-2])(0[1-9]|[12]\d|3[01])[-_]WA\d+",
        )
        .unwrap(),
        date_only: Regex::new(
            r"(?:^|[^0-9])(199\d|20[0-3]\d)[-_]?(0[1-9]|1[0-2])[-_]?(0[1-9]|[12]\d|3[01])(?:[^0-9]|$)",
        )
        .unwrap(),
        folder_year: Regex::new(r"(?i)(?:^photos from\s+|^)(199\d|20[0-3]\d)$").unwrap(),
    })
}

fn build_dt(y: i32, m: u32, d: u32, hh: u32, mm: u32, ss: u32) -> Option<NaiveDateTime> {
    NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(hh, mm, ss)
}

/// Attempts to parse a capture timestamp from common camera, phone, screenshot, and WhatsApp filenames.
pub fn parse_date_from_filename(path: &Path) -> Option<NaiveDateTime> {
    let stem = path.file_stem()?.to_str()?;
    let p = patterns();

    if let Some(caps) = p.full_compact.captures(stem) {
        return build_dt(
            caps[1].parse().ok()?,
            caps[2].parse().ok()?,
            caps[3].parse().ok()?,
            caps[4].parse().ok()?,
            caps[5].parse().ok()?,
            caps[6].parse().ok()?,
        );
    }

    if let Some(caps) = p.full_separated.captures(stem) {
        return build_dt(
            caps[1].parse().ok()?,
            caps[2].parse().ok()?,
            caps[3].parse().ok()?,
            caps[4].parse().ok()?,
            caps[5].parse().ok()?,
            caps[6].parse().ok()?,
        );
    }

    if let Some(caps) = p.whatsapp.captures(stem) {
        return build_dt(
            caps[1].parse().ok()?,
            caps[2].parse().ok()?,
            caps[3].parse().ok()?,
            12,
            0,
            0,
        );
    }

    if let Some(caps) = p.date_only.captures(stem) {
        return build_dt(
            caps[1].parse().ok()?,
            caps[2].parse().ok()?,
            caps[3].parse().ok()?,
            12,
            0,
            0,
        );
    }

    None
}

/// Attempts to infer a fallback year from an ancestor folder (e.g., `Photos from 2022`).
/// Defaults to Jan 1 12:00:00 of that year.
pub fn parse_year_from_folder(path: &Path) -> Option<NaiveDateTime> {
    let p = patterns();
    for ancestor in path.ancestors().skip(1) {
        if let Some(name) = ancestor.file_name().and_then(|n| n.to_str()) {
            if let Some(caps) = p.folder_year.captures(name.trim()) {
                let year: i32 = caps[1].parse().ok()?;
                return build_dt(year, 1, 1, 12, 0, 0);
            }
        }
    }
    None
}