use crate::dates;
use crate::dedup;
use crate::matcher::{self, DetailedMatch};
use crate::models::ScanSummary;
use jwalk::WalkDir;
use rayon::prelude::*;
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

enum ScanItemResult {
    Ready,
    Ambiguous(String),
    MissingWithExif(String),
    MissingNoExif(String),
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
    let mut trash_files: Vec<String> = Vec::new();
    let mut json_paths: HashSet<PathBuf> = HashSet::new();
    let mut album_dirs: HashSet<PathBuf> = HashSet::new();

    for entry in WalkDir::new(root_path).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }

        let path = entry.path();
        let file_size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        total_bytes += file_size;

        let is_photo = is_ext(&path, PHOTO_EXTS);
        let is_video = !is_photo && is_ext(&path, VIDEO_EXTS);

        if is_photo || is_video {
            if matcher::is_in_trash_folder(&path) {
                trash_files.push(path.to_string_lossy().into_owned());
                continue;
            }

            if is_photo {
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
            } else {
                videos_found += 1;
            }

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

    // Parallel matching + pure-Rust EXIF header check for missing-JSON items
    let results: Vec<ScanItemResult> = media_files
        .par_iter()
        .map(|(media, _)| match matcher::match_sidecar_detailed(media, &json_paths, &dir_index) {
            DetailedMatch::Matched(_) => ScanItemResult::Ready,
            DetailedMatch::Ambiguous(_) => {
                ScanItemResult::Ambiguous(media.to_string_lossy().into_owned())
            }
            DetailedMatch::Missing => {
                let path_str = media.to_string_lossy().into_owned();
                if is_ext(media, PHOTO_EXTS) && dates::has_embedded_exif_date(media) {
                    ScanItemResult::MissingWithExif(path_str)
                } else {
                    ScanItemResult::MissingNoExif(path_str)
                }
            }
        })
        .collect();

    let mut ready_to_process: u64 = 0;
    let mut missing_files: Vec<String> = Vec::new();
    let mut existing_exif_files: Vec<String> = Vec::new();
    let mut ambiguous_files: Vec<String> = Vec::new();

    for res in results {
        match res {
            ScanItemResult::Ready => ready_to_process += 1,
            ScanItemResult::Ambiguous(p) => ambiguous_files.push(p),
            ScanItemResult::MissingWithExif(p) => {
                existing_exif_files.push(p.clone());
                missing_files.push(p);
            }
            ScanItemResult::MissingNoExif(p) => missing_files.push(p),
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
        trash_files_found: trash_files.len() as u64,
        existing_exif_count: existing_exif_files.len() as u64,
        missing_files,
        duplicate_files,
        ambiguous_files,
        trash_files,
        existing_exif_files,
    })
}