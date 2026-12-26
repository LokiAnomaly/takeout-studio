use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub source_path: String,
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
    pub missing_files: Vec<String>,
    pub duplicate_files: Vec<String>,
    pub ambiguous_files: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDecisions {
    pub missing_date_rule: String,
    pub duplicate_rule: String,
    pub ambiguous_rule: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightInfo {
    pub available_bytes: u64,
    pub exiftool_available: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessProgress {
    pub current: u64,
    pub total: u64,
    pub current_file: String,
    pub stage: String,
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
    pub errors: Vec<ProcessErrorItem>,
}