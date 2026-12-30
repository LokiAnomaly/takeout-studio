use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_output_mode() -> String {
    "preserve".to_string()
}

fn default_album_mode() -> String {
    "keep_separate".to_string()
}

fn default_suspicious_date_rule() -> String {
    "keep_as_is".to_string()
}

fn default_timezone_mode() -> String {
    "gps_then_local".to_string()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanWarning {
    pub source: String,
    pub entry: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub source_path: String,
    pub source_paths: Vec<String>,
    pub is_zip_archive: bool,
    pub source_mode: String,
    pub total_bytes: u64,
    pub photos_found: u64,
    pub videos_found: u64,
    pub json_sidecars: u64,
    pub albums_found: u64,
    pub ignored_files: u64,
    pub ready_to_process: u64,
    pub missing_dates: u64,
    pub possible_duplicates: u64,
    pub ambiguous_matches: u64,
    pub trash_files_found: u64,
    pub existing_exif_count: u64,
    pub corrupted_files_found: u64,
    pub suspicious_dates_found: u64,
    pub wrong_extensions_found: u64,
    pub missing_files: Vec<String>,
    pub duplicate_files: Vec<String>,
    pub ambiguous_files: Vec<String>,
    pub trash_files: Vec<String>,
    pub existing_exif_files: Vec<String>,
    pub corrupted_files: Vec<String>,
    pub suspicious_date_files: Vec<String>,
    pub wrong_extension_files: Vec<String>,
    pub scan_warnings: Vec<ScanWarning>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDecisions {
    pub missing_date_rule: String,
    pub duplicate_rule: String,
    pub ambiguous_rule: String,
    #[serde(default = "default_true")]
    pub skip_trash: bool,
    #[serde(default = "default_true")]
    pub write_favorites: bool,
    #[serde(default = "default_true")]
    pub write_people_tags: bool,
    #[serde(default = "default_output_mode")]
    pub output_mode: String,
    #[serde(default = "default_album_mode")]
    pub album_mode: String,
    #[serde(default = "default_true")]
    pub fix_wrong_extensions: bool,
    #[serde(default = "default_true")]
    pub skip_corrupted: bool,
    #[serde(default = "default_suspicious_date_rule")]
    pub suspicious_date_rule: String,
    #[serde(default = "default_timezone_mode")]
    pub timezone_mode: String,
}

impl ReviewDecisions {
    /// Validates all constrained choice fields at the backend command boundary
    /// so invalid strings cannot silently fall through into export logic or config hashes.
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.missing_date_rule.as_str(),
            "parse_filename" | "use_folder_year" | "keep_as_is" | "skip"
        ) {
            return Err(format!(
                "Invalid missingDateRule: '{}'",
                self.missing_date_rule
            ));
        }
        if !matches!(self.duplicate_rule.as_str(), "keep_first" | "keep_all") {
            return Err(format!("Invalid duplicateRule: '{}'", self.duplicate_rule));
        }
        if !matches!(self.ambiguous_rule.as_str(), "skip" | "use_first_match") {
            return Err(format!("Invalid ambiguousRule: '{}'", self.ambiguous_rule));
        }
        if !matches!(
            self.output_mode.as_str(),
            "preserve" | "year_month" | "flat"
        ) {
            return Err(format!("Invalid outputMode: '{}'", self.output_mode));
        }
        if !matches!(
            self.album_mode.as_str(),
            "keep_separate" | "hardlink" | "merge" | "skip_albums"
        ) {
            return Err(format!("Invalid albumMode: '{}'", self.album_mode));
        }
        if !matches!(
            self.suspicious_date_rule.as_str(),
            "keep_as_is" | "fallback_filename" | "write_anyway"
        ) {
            return Err(format!(
                "Invalid suspiciousDateRule: '{}'",
                self.suspicious_date_rule
            ));
        }
        if !matches!(
            self.timezone_mode.as_str(),
            "gps_then_local" | "local" | "utc"
        ) {
            return Err(format!("Invalid timezoneMode: '{}'", self.timezone_mode));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointInfo {
    pub completed_count: u64,
    pub partial_count: u64,
    pub config_matches: bool,
    pub created_unix: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightInfo {
    pub available_bytes: u64,
    pub exiftool_available: bool,
    pub checkpoint: Option<CheckpointInfo>,
    pub overlap_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessProgress {
    pub current: u64,
    pub total: u64,
    pub bytes_processed: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub current_file: String,
    pub stage: String,
    pub files_per_sec: f64,
    pub mb_per_sec: f64,
    pub eta_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessErrorItem {
    pub file: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessReport {
    pub output_path: String,
    pub exported_count: u64,
    pub metadata_written: u64,
    pub skipped_count: u64,
    pub hardlinks_created: u64,
    pub album_copies_fallback: u64,
    pub resumed_count: u64,
    pub cancelled: bool,
    pub errors: Vec<ProcessErrorItem>,
    pub warnings: Vec<String>,
}
