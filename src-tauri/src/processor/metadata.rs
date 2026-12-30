use crate::archive;
use crate::dates;
use crate::models::{ReviewDecisions, SuspiciousDateRule};
use crate::timezone::{self, ResolvedTimestamp};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TakeoutTimestamp {
    timestamp: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TakeoutGeoData {
    latitude: Option<f64>,
    longitude: Option<f64>,
}

#[derive(Deserialize, Default)]
struct TakeoutPerson {
    name: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TakeoutMetadata {
    description: Option<String>,
    photo_taken_time: Option<TakeoutTimestamp>,
    creation_time: Option<TakeoutTimestamp>,
    geo_data: Option<TakeoutGeoData>,
    geo_data_exif: Option<TakeoutGeoData>,
    favorited: Option<bool>,
    people: Option<Vec<TakeoutPerson>>,
}

pub(crate) struct ParsedMetadata {
    pub(crate) timestamp: Option<ResolvedTimestamp>,
    pub(crate) gps: Option<(f64, f64)>,
    pub(crate) description: Option<String>,
    pub(crate) favorited: bool,
    pub(crate) people: Vec<String>,
    /// True when metadata was synthesized solely from filename/folder fallback rules
    /// (no Google JSON sidecar). Existing valid camera EXIF dates must not be overwritten.
    pub(crate) fallback_only: bool,
}

impl ParsedMetadata {
    pub(crate) fn has_writable_fields(&self, decisions: &ReviewDecisions) -> bool {
        self.timestamp.is_some()
            || self.gps.is_some()
            || self.description.is_some()
            || (decisions.write_favorites && self.favorited)
            || (decisions.write_people_tags && !self.people.is_empty())
    }

    /// Returns true if this is a fallback-only date rule and the photo already has
    /// a valid embedded camera EXIF date that should be preserved intact.
    pub(crate) fn should_preserve_existing_exif(&self, path: &Path, header: &[u8]) -> bool {
        if !self.fallback_only || !archive::is_photo_path(path) {
            return false;
        }
        dates::has_embedded_exif_date_from_bytes(header)
    }

    pub(crate) fn can_skip_exiftool(
        &self,
        dest: &Path,
        header: &[u8],
        decisions: &ReviewDecisions,
    ) -> bool {
        if !archive::is_photo_path(dest) {
            return false;
        }
        if self.description.is_some()
            || (decisions.write_favorites && self.favorited)
            || (decisions.write_people_tags && !self.people.is_empty())
        {
            return false;
        }
        let target_local = self.timestamp.as_ref().map(|t| t.local_dt);
        let target_offset = self.timestamp.as_ref().and_then(|t| t.offset.as_deref());
        dates::embedded_exif_matches(header, target_local, target_offset, self.gps)
    }
}

fn sanitize_single_line(s: &str) -> String {
    s.replace("\r\n", " ")
        .replace(['\r', '\n', '\0'], " ")
        .trim()
        .to_string()
}

fn valid_gps(geo: &Option<TakeoutGeoData>) -> Option<(f64, f64)> {
    let g = geo.as_ref()?;
    let lat = g.latitude?;
    let lon = g.longitude?;
    if lat.abs() < 1e-6 && lon.abs() < 1e-6 {
        return None;
    }
    Some((lat, lon))
}

fn extract_raw_unix(ts: &Option<TakeoutTimestamp>) -> Option<i64> {
    let raw = ts.as_ref()?.timestamp.as_deref()?;
    raw.trim().parse::<i64>().ok()
}

fn resolve_sidecar_timestamp(
    meta: &TakeoutMetadata,
    gps: Option<(f64, f64)>,
    logical_path: &Path,
    decisions: &ReviewDecisions,
) -> Option<ResolvedTimestamp> {
    let secs = extract_raw_unix(&meta.photo_taken_time)
        .or_else(|| extract_raw_unix(&meta.creation_time))?;

    if dates::check_suspicious_unix_timestamp(secs).is_some() {
        return match decisions.suspicious_date_rule {
            SuspiciousDateRule::WriteAnyway => {
                timezone::resolve_utc_timestamp(secs, gps, decisions.timezone_mode.as_str())
            }
            SuspiciousDateRule::FallbackFilename => dates::parse_date_from_filename(logical_path)
                .or_else(|| dates::parse_year_from_folder(logical_path))
                .map(timezone::resolve_local_filename_timestamp),
            SuspiciousDateRule::KeepAsIs => None,
        };
    }

    timezone::resolve_utc_timestamp(secs, gps, decisions.timezone_mode.as_str())
}

pub(crate) fn parse_sidecar_raw(
    raw: &str,
    media_logical_path: &Path,
    decisions: &ReviewDecisions,
) -> Option<ParsedMetadata> {
    let clean = raw.trim_start_matches('\u{feff}');
    let meta: TakeoutMetadata = serde_json::from_str(clean).ok()?;
    let gps = valid_gps(&meta.geo_data).or_else(|| valid_gps(&meta.geo_data_exif));
    let timestamp = resolve_sidecar_timestamp(&meta, gps, media_logical_path, decisions);

    let description = meta
        .description
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty());

    let favorited = meta.favorited.unwrap_or(false);

    let people: Vec<String> = meta
        .people
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.name)
        .map(|n| sanitize_single_line(&n))
        .filter(|n| !n.is_empty())
        .collect();

    Some(ParsedMetadata {
        timestamp,
        gps,
        description,
        favorited,
        people,
        fallback_only: false,
    })
}
