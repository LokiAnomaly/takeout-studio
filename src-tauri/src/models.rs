use serde::Serialize;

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
}