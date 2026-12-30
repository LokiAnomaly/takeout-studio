use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MissingDateRule {
    #[default]
    ParseFilename,
    UseFolderYear,
    KeepAsIs,
    Skip,
}

impl MissingDateRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ParseFilename => "parse_filename",
            Self::UseFolderYear => "use_folder_year",
            Self::KeepAsIs => "keep_as_is",
            Self::Skip => "skip",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateRule {
    #[default]
    KeepFirst,
    KeepAll,
}

impl DuplicateRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KeepFirst => "keep_first",
            Self::KeepAll => "keep_all",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AmbiguousRule {
    #[default]
    Skip,
    UseFirstMatch,
}

impl AmbiguousRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::UseFirstMatch => "use_first_match",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    #[default]
    Preserve,
    YearMonth,
    Flat,
}

impl OutputMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preserve => "preserve",
            Self::YearMonth => "year_month",
            Self::Flat => "flat",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AlbumMode {
    #[default]
    KeepSeparate,
    Hardlink,
    Merge,
    SkipAlbums,
}

impl AlbumMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KeepSeparate => "keep_separate",
            Self::Hardlink => "hardlink",
            Self::Merge => "merge",
            Self::SkipAlbums => "skip_albums",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SuspiciousDateRule {
    #[default]
    KeepAsIs,
    FallbackFilename,
    WriteAnyway,
}

impl SuspiciousDateRule {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KeepAsIs => "keep_as_is",
            Self::FallbackFilename => "fallback_filename",
            Self::WriteAnyway => "write_anyway",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TimezoneMode {
    #[default]
    GpsThenLocal,
    Local,
    Utc,
}

impl TimezoneMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GpsThenLocal => "gps_then_local",
            Self::Local => "local",
            Self::Utc => "utc",
        }
    }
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub stage: String,
    pub current: u64,
    pub total: u64,
    pub percent: f64,
    pub detail: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDecisions {
    pub missing_date_rule: MissingDateRule,
    pub duplicate_rule: DuplicateRule,
    pub ambiguous_rule: AmbiguousRule,
    #[serde(default = "default_true")]
    pub skip_trash: bool,
    #[serde(default = "default_true")]
    pub write_favorites: bool,
    #[serde(default = "default_true")]
    pub write_people_tags: bool,
    #[serde(default)]
    pub output_mode: OutputMode,
    #[serde(default)]
    pub album_mode: AlbumMode,
    #[serde(default = "default_true")]
    pub fix_wrong_extensions: bool,
    #[serde(default = "default_true")]
    pub skip_corrupted: bool,
    #[serde(default)]
    pub suspicious_date_rule: SuspiciousDateRule,
    #[serde(default)]
    pub timezone_mode: TimezoneMode,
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
    pub available_bytes: Option<u64>,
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
