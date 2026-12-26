use crate::dedup;
use crate::matcher::{self, MatchStatus};
use crate::models::ScanSummary;
use jwalk::WalkDir;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const PHOTO_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "bmp", "tif", "tiff", "dng", "raw",
];
const VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "m4v", "mkv", "avi", "webm", "3gp", "mts", "wmv",
];

fn is_ext(path: &Path, list: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| list.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn scan_directory(root: &str) -> Result<ScanSummary, String> {
    let root_path = Path::new(root);
    if !root_path.exists() || !root_path.is_dir() {
        return Err("Selected path does not exist or is not a folder.".into());
    }

    let mut total_bytes: u64 = 0;
    let mut photos_found: u64 = 0;
    let mut videos_found: u64 = 0;
    let mut json_sidecars: u64 = 0;
    let mut ignored_files: u64 = 0;

    let mut media_files: Vec<(PathBuf, u64)> = Vec::new();
    let mut json_paths: HashSet<PathBuf> = HashSet::new();
    let mut album_dirs: HashSet<PathBuf> = HashSet::new();

    for entry in WalkDir::new(root_path).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }

        let path = entry.path();
        let file_size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        total_bytes += file_size;

        if is_ext(&path, PHOTO_EXTS) {
            photos_found += 1;
            if let Some(parent) = path.parent() {
                let folder_name = parent
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                if !folder_name.starts_with("Photos from ") && parent != root_path {
                    album_dirs.insert(parent.to_path_buf());
                }
            }
            media_files.push((path, file_size));
        } else if is_ext(&path, VIDEO_EXTS) {
            videos_found += 1;
            media_files.push((path, file_size));
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false)
        {
            json_sidecars += 1;
            json_paths.insert(path);
        } else {
            ignored_files += 1;
        }
    }

let dir_index = matcher::build_json_index(&json_paths);

    let mut ready_to_process: u64 = 0;
    let mut missing_files: Vec<String> = Vec::new();
    let mut ambiguous_files: Vec<String> = Vec::new();

    for (media, _) in &media_files {
        match matcher::match_sidecar(media, &json_paths, &dir_index) {
            MatchStatus::Matched(_) => ready_to_process += 1,
            MatchStatus::Ambiguous => {
                ambiguous_files.push(media.to_string_lossy().into_owned())
            }
            MatchStatus::Missing => {
                missing_files.push(media.to_string_lossy().into_owned())
            }
        }
    }

    let duplicate_files = dedup::find_duplicates(&media_files);

    Ok(ScanSummary {
        source_path: root.to_string(),
        total_bytes,
        photos_found,
        videos_found,
        json_sidecars,
        albums_found: album_dirs.len() as u64,
        ignored_files,
        ready_to_process,
        missing_dates: missing_files.len() as u64,
        possible_duplicates: duplicate_files.len() as u64,
        ambiguous_matches: ambiguous_files.len() as u64,
        missing_files,
        duplicate_files,
        ambiguous_files,
    })
}