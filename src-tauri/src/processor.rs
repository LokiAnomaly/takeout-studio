#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::matcher::{self, MatchStatus};
use crate::models::{
    PreflightInfo, ProcessErrorItem, ProcessProgress, ProcessReport, ReviewDecisions,
};
use jwalk::WalkDir;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use sysinfo::Disks;
use tauri::{AppHandle, Emitter};

const MEDIA_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "bmp", "tif", "tiff", "dng", "raw",
    "mp4", "mov", "m4v", "mkv", "avi", "webm", "3gp", "mts", "wmv",
];

fn is_media(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| MEDIA_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn resolve_exiftool_cmd() -> PathBuf {
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(dir) = exe_path.parent() {
            let bundled = dir.join("resources").join("exiftool.exe");
            if bundled.exists() {
                return bundled;
            }
            let adjacent = dir.join("exiftool.exe");
            if adjacent.exists() {
                return adjacent;
            }
        }
    }
    PathBuf::from("exiftool")
}

fn exiftool_command() -> Command {
    let mut cmd = Command::new(resolve_exiftool_cmd());
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    cmd
}

pub fn check_preflight(output_path: &str) -> PreflightInfo {
    let target = Path::new(output_path);

    // Find the disk with the longest matching mount point prefix
    let mut best_match_len = 0;
    let mut available_bytes = 0;
    let target_str = target.to_string_lossy().to_ascii_lowercase();

    if let Ok(disks) = Disks::new_with_refreshed_list() {
        for disk in &disks {
            let mount = disk.mount_point().to_string_lossy().to_ascii_lowercase();
            if target_str.starts_with(&mount) && mount.len() >= best_match_len {
                best_match_len = mount.len();
                available_bytes = disk.available_space();
            }
        }
    }

    let exiftool_available = exiftool_command()
        .arg("-ver")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    PreflightInfo {
        available_bytes,
        exiftool_available,
    }
}

fn hash_file(path: &Path) -> Option<[u8; 32]> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 131_072];
    loop {
        let n = reader.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(*hasher.finalize().as_bytes())
}

pub fn run_export(
    app: &AppHandle,
    source_path: &str,
    output_path: &str,
    decisions: &ReviewDecisions,
) -> Result<ProcessReport, String> {
    let src_root = Path::new(source_path);
    let out_root = Path::new(output_path);

    if !src_root.exists() {
        return Err("Source folder no longer exists.".into());
    }
    fs::create_dir_all(out_root).map_err(|e| format!("Cannot create output folder: {}", e))?;

    // 1. Collect media & JSON sidecars
    let mut media_paths: Vec<PathBuf> = Vec::new();
    let mut json_paths: HashSet<PathBuf> = HashSet::new();

    for entry in WalkDir::new(src_root).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if is_media(&path) {
            media_paths.push(path);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false)
        {
            json_paths.insert(path);
        }
    }

    let dir_index = matcher::build_json_index(&json_paths);
    let total = media_paths.len() as u64;

    // 2. Spawn persistent exiftool -stay_open worker if available
    let mut exif_child = exiftool_command()
        .args(["-stay_open", "True", "-@", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok();

    let mut exif_stdin = exif_child.as_mut().and_then(|c| c.stdin.take());
    let mut exif_stdout = exif_child
        .as_mut()
        .and_then(|c| c.stdout.take())
        .map(BufReader::new);

    let mut seen_hashes: HashSet<[u8; 32]> = HashSet::new();
    let mut exported_count: u64 = 0;
    let mut metadata_written: u64 = 0;
    let mut skipped_count: u64 = 0;
    let mut errors: Vec<ProcessErrorItem> = Vec::new();

    for (idx, media) in media_paths.iter().enumerate() {
        let file_name = media
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        if idx % 10 == 0 || idx + 1 == media_paths.len() {
            let _ = app.emit(
                "process-progress",
                ProcessProgress {
                    current: (idx + 1) as u64,
                    total,
                    current_file: file_name.clone(),
                    stage: "Copying & writing metadata".into(),
                },
            );
        }

        // Duplicate check if user chose keep_first
        if decisions.duplicate_rule == "keep_first" {
            if let Some(h) = hash_file(media) {
                if !seen_hashes.insert(h) {
                    skipped_count += 1;
                    continue;
                }
            }
        }

        let match_status = matcher::match_sidecar(media, &json_paths, &dir_index);
        if match_status == MatchStatus::Missing && decisions.missing_date_rule == "skip" {
            skipped_count += 1;
            continue;
        }

        // Preserve relative folder structure inside output directory
        let rel = media.strip_prefix(src_root).unwrap_or(media);
        let dest = out_root.join(rel);
        if let Some(parent) = dest.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                errors.push(ProcessErrorItem {
                    file: file_name,
                    reason: format!("Could not create folder: {}", e),
                });
                continue;
            }
        }

        if let Err(e) = fs::copy(media, &dest) {
            errors.push(ProcessErrorItem {
                file: file_name,
                reason: format!("Copy failed: {}", e),
            });
            continue;
        }
        exported_count += 1;

        // Write metadata via persistent exiftool if we have a matched JSON sidecar
        if let MatchStatus::Matched(json_path) = match_status {
            if let (Some(stdin), Some(stdout)) = (exif_stdin.as_mut(), exif_stdout.as_mut()) {
                let args = [
                    "-d",
                    "%s",
                    "-tagsfromfile",
                    &json_path.to_string_lossy(),
                    "-DateTimeOriginal<PhotoTakenTimeTimestamp",
                    "-FileModifyDate<PhotoTakenTimeTimestamp",
                    "-GPSLatitude<GeoDataLatitude",
                    "-GPSLatitudeRef<GeoDataLatitude",
                    "-GPSLongitude<GeoDataLongitude",
                    "-GPSLongitudeRef<GeoDataLongitude",
                    "-ImageDescription<Description",
                    "-overwrite_original",
                    &dest.to_string_lossy(),
                    "-execute",
                ];

                let mut ok = true;
                for arg in args {
                    if writeln!(stdin, "{}", arg).is_err() {
                        ok = false;
                        break;
                    }
                }
                if ok && stdin.flush().is_ok() {
                    let mut line = String::new();
                    while stdout.read_line(&mut line).unwrap_or(0) > 0 {
                        if line.trim() == "{ready}" {
                            metadata_written += 1;
                            break;
                        }
                        line.clear();
                    }
                }
            }
        }
    }

    // Gracefully shut down exiftool -stay_open worker
    if let Some(mut stdin) = exif_stdin {
        let _ = writeln!(stdin, "-stay_open\nFalse");
        let _ = stdin.flush();
    }
    if let Some(mut child) = exif_child {
        let _ = child.wait();
    }

    Ok(ProcessReport {
        output_path: output_path.to_string(),
        exported_count,
        metadata_written,
        skipped_count,
        errors,
    })
}