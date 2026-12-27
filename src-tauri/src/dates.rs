use chrono::{NaiveDate, NaiveDateTime};
use exif::{In, Reader, Tag};
use regex::Regex;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::OnceLock;

/// Checks if an image file already contains a valid embedded EXIF capture date.
/// Reads only the EXIF header in pure Rust (no ExifTool process required).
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
            let trimmed = val.trim().trim_matches('"');
            if trimmed.len() >= 10
                && !trimmed.starts_with("0000")
                && !trimmed.starts_with("1970:01:01")
            {
                return true;
            }
        }
    }

    false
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
        // IMG_20230715_143022, PXL_20230715_143022123, VID_20230715_143022, Screenshot_20230715-143022
        full_compact: Regex::new(
            r"(?:^|[^0-9])(199\d|20[0-3]\d)(0[1-9]|1[0-2])(0[1-9]|[12]\d|3[01])[_-]([01]\d|2[0-3])([0-5]\d)([0-5]\d)(?:[^0-9]|$)",
        )
        .unwrap(),
        // 2023-07-15_14-30-22, Screenshot_2023-07-15-14-30-22, 2023-07-15 14.30.22
        full_separated: Regex::new(
            r"(?:^|[^0-9])(199\d|20[0-3]\d)[-_](0[1-9]|1[0-2])[-_](0[1-9]|[12]\d|3[01])[_ \-T]([01]\d|2[0-3])[:.\-]([0-5]\d)[:.\-]([0-5]\d)(?:[^0-9]|$)",
        )
        .unwrap(),
        // WhatsApp: IMG-20230715-WA0012.jpg, VID-20230715-WA0003.mp4
        whatsapp: Regex::new(
            r"(?i)(?:IMG|VID|PTT|AUD)[-_](199\d|20[0-3]\d)(0[1-9]|1[0-2])(0[1-9]|[12]\d|3[01])[-_]WA\d+",
        )
        .unwrap(),
        // Generic date-only: 2023-07-15 or 20230715
        date_only: Regex::new(
            r"(?:^|[^0-9])(199\d|20[0-3]\d)[-_]?(0[1-9]|1[0-2])[-_]?(0[1-9]|[12]\d|3[01])(?:[^0-9]|$)",
        )
        .unwrap(),
        // Folder year: "Photos from 2023" or standalone "2023"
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