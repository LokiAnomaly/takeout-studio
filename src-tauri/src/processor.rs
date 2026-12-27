#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::dates;
use crate::matcher::{self, DetailedMatch};
use crate::models::{
    PreflightInfo, ProcessErrorItem, ProcessProgress, ProcessReport, ReviewDecisions,
};
use chrono::{DateTime, Datelike, NaiveDateTime};
use jwalk::WalkDir;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use sysinfo::Disks;
use tauri::{AppHandle, Emitter};

const PHOTO_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "bmp", "tif", "tiff", "dng", "raw",
];
const VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "m4v", "mkv", "avi", "webm", "3gp", "mts", "wmv",
];
const QUICKTIME_VIDEO_EXTS: &[&str] = &["mp4", "mov", "m4v", "3gp"];

static EXPORT_CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn request_cancel() {
    EXPORT_CANCELLED.store(true, Ordering::SeqCst);
}

fn is_ext(path: &Path, list: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| list.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn is_media(path: &Path) -> bool {
    is_ext(path, PHOTO_EXTS) || is_ext(path, VIDEO_EXTS)
}

fn is_quicktime_video(path: &Path) -> bool {
    is_ext(path, QUICKTIME_VIDEO_EXTS)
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

// --- Google Takeout JSON sidecar schema ---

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

struct ParsedMetadata {
    timestamp: Option<NaiveDateTime>,
    gps: Option<(f64, f64)>,
    description: Option<String>,
    favorited: bool,
    people: Vec<String>,
}

fn sanitize_single_line(s: &str) -> String {
    s.replace("\r\n", " ")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string()
}

fn valid_gps(geo: &Option<TakeoutGeoData>) -> Option<(f64, f64)> {
    let g = geo.as_ref()?;
    let lat = g.latitude?;
    let lon = g.longitude?;
    // Prevent "Null Island" (0.0, 0.0) writes when Google Photos has no location
    if lat.abs() < 1e-6 && lon.abs() < 1e-6 {
        return None;
    }
    Some((lat, lon))
}

fn parse_unix_timestamp(ts: &Option<TakeoutTimestamp>) -> Option<NaiveDateTime> {
    let raw = ts.as_ref()?.timestamp.as_deref()?;
    let secs: i64 = raw.trim().parse().ok()?;
    if secs <= 0 {
        return None;
    }
    DateTime::from_timestamp(secs, 0).map(|dt| dt.naive_utc())
}

fn parse_sidecar_json(json_path: &Path) -> Option<ParsedMetadata> {
    let raw = fs::read_to_string(json_path).ok()?;
    let meta: TakeoutMetadata = serde_json::from_str(&raw).ok()?;

    let timestamp =
        parse_unix_timestamp(&meta.photo_taken_time).or_else(|| parse_unix_timestamp(&meta.creation_time));
    let gps = valid_gps(&meta.geo_data).or_else(|| valid_gps(&meta.geo_data_exif));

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
    })
}

// --- Persistent ExifTool worker ---

struct ExifWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl ExifWorker {
    fn spawn() -> Option<Self> {
        let mut child = exiftool_command()
            .args([
                "-stay_open",
                "True",
                "-charset",
                "filename=utf8",
                "-charset",
                "exif=utf8",
                "-@",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;

        let stdin = child.stdin.take()?;
        let stdout = BufReader::new(child.stdout.take()?);
        Some(Self {
            child,
            stdin,
            stdout,
        })
    }

    fn write_metadata(
        &mut self,
        dest: &Path,
        meta: &ParsedMetadata,
        decisions: &ReviewDecisions,
    ) -> bool {
        let mut args: Vec<String> = Vec::new();
        let is_qt_video = is_quicktime_video(dest);

        if let Some(dt) = meta.timestamp {
            let formatted = dt.format("%Y:%m:%d %H:%M:%S").to_string();
            if is_qt_video {
                args.push(format!("-QuickTime:CreateDate={}", formatted));
                args.push(format!("-QuickTime:ModifyDate={}", formatted));
                args.push(format!("-TrackCreateDate={}", formatted));
                args.push(format!("-MediaCreateDate={}", formatted));
            } else {
                args.push(format!("-DateTimeOriginal={}", formatted));
                args.push(format!("-CreateDate={}", formatted));
                args.push(format!("-ModifyDate={}", formatted));
            }
            // Fix both Windows File Explorer "Date Created" and "Date Modified"
            args.push(format!("-FileCreateDate={}", formatted));
            args.push(format!("-FileModifyDate={}", formatted));
        }

        if let Some((lat, lon)) = meta.gps {
            if is_qt_video {
                args.push(format!("-Keys:GPSCoordinates={:.7} {:.7}", lat, lon));
            } else {
                let lat_ref = if lat >= 0.0 { "N" } else { "S" };
                let lon_ref = if lon >= 0.0 { "E" } else { "W" };
                args.push(format!("-GPSLatitude={:.7}", lat.abs()));
                args.push(format!("-GPSLatitudeRef={}", lat_ref));
                args.push(format!("-GPSLongitude={:.7}", lon.abs()));
                args.push(format!("-GPSLongitudeRef={}", lon_ref));
            }
        }

        if let Some(desc) = &meta.description {
            args.push(format!("-ImageDescription={}", desc));
            args.push(format!("-XMP:Description={}", desc));
        }

        if decisions.write_favorites && meta.favorited {
            args.push("-XMP:Rating=5".to_string());
        }

        if decisions.write_people_tags && !meta.people.is_empty() {
            for person in &meta.people {
                args.push(format!("-XMP:Subject+={}", person));
            }
        }

        if args.is_empty() {
            return false;
        }

        args.push("-m".to_string());
        args.push("-overwrite_original".to_string());
        args.push(dest.to_string_lossy().into_owned());
        args.push("-execute".to_string());

        for arg in &args {
            if writeln!(self.stdin, "{}", arg).is_err() {
                return false;
            }
        }
        if self.stdin.flush().is_err() {
            return false;
        }

        let mut line = String::new();
        while self.stdout.read_line(&mut line).unwrap_or(0) > 0 {
            if line.trim() == "{ready}" {
                return true;
            }
            line.clear();
        }

        false
    }

    fn shutdown(mut self) {
        let _ = writeln!(self.stdin, "-stay_open\nFalse");
        let _ = self.stdin.flush();
        drop(self.stdin);
        let _ = self.child.wait();
    }
}

// --- Output path & album helpers ---

fn album_folder_name(media: &Path, src_root: &Path) -> Option<String> {
    let parent = media.parent()?;
    if parent == src_root {
        return None;
    }
    let name = parent.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("photos from ") || matcher::is_in_trash_folder(media) {
        return None;
    }
    Some(name.to_string())
}

fn reserve_unique_dest(
    desired: PathBuf,
    reserved: &Mutex<HashSet<PathBuf>>,
) -> PathBuf {
    let mut guard = reserved.lock().unwrap();
    if !guard.contains(&desired) && !desired.exists() {
        guard.insert(desired.clone());
        return desired;
    }

    let parent = desired.parent().unwrap_or_else(|| Path::new(""));
    let stem = desired
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = desired.extension().and_then(|e| e.to_str());

    let mut counter: u32 = 1;
    loop {
        let candidate_name = match ext {
            Some(e) => format!("{}_{}.{}", stem, counter, e),
            None => format!("{}_{}", stem, counter),
        };
        let candidate = parent.join(candidate_name);
        if !guard.contains(&candidate) && !candidate.exists() {
            guard.insert(candidate.clone());
            return candidate;
        }
        counter += 1;
    }
}

fn compute_desired_dest(
    media: &Path,
    src_root: &Path,
    out_root: &Path,
    timestamp: Option<NaiveDateTime>,
    decisions: &ReviewDecisions,
) -> PathBuf {
    let file_name = media
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");

    let album_name = album_folder_name(media, src_root);

    match decisions.output_mode.as_str() {
        "year_month" => {
            if decisions.album_mode == "keep_separate" {
                if let Some(album) = album_name {
                    return out_root.join("Albums").join(album).join(file_name);
                }
            }
            if let Some(dt) = timestamp {
                out_root
                    .join(format!("{:04}", dt.year()))
                    .join(format!("{:02}", dt.month()))
                    .join(file_name)
            } else {
                out_root.join("Unknown Date").join(file_name)
            }
        }
        "flat" => {
            if decisions.album_mode == "keep_separate" {
                if let Some(album) = album_name {
                    return out_root.join("Albums").join(album).join(file_name);
                }
            }
            out_root.join(file_name)
        }
        _ => {
            // "preserve" (default): keep relative Takeout folder structure
            let rel = media.strip_prefix(src_root).unwrap_or(media);
            out_root.join(rel)
        }
    }
}

struct ExportJob {
    media: PathBuf,
    file_name: String,
    metadata: Option<ParsedMetadata>,
}

pub fn run_export(
    app: &AppHandle,
    source_path: &str,
    output_path: &str,
    decisions: &ReviewDecisions,
) -> Result<ProcessReport, String> {
    EXPORT_CANCELLED.store(false, Ordering::SeqCst);

    let src_root = Path::new(source_path);
    let out_root = Path::new(output_path);

    if !src_root.exists() {
        return Err("Source folder no longer exists.".into());
    }
    fs::create_dir_all(out_root).map_err(|e| format!("Cannot create output folder: {}", e))?;

    let _ = app.emit(
        "process-progress",
        ProcessProgress {
            current: 0,
            total: 1,
            current_file: "Indexing archive...".into(),
            stage: "Preparing export".into(),
            files_per_sec: 0.0,
            eta_seconds: 0,
        },
    );

    // 1. Collect media (with sizes) and JSON sidecars
    let mut media_entries: Vec<(PathBuf, u64)> = Vec::new();
    let mut json_paths: HashSet<PathBuf> = HashSet::new();

    for entry in WalkDir::new(src_root).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if is_media(&path) {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            media_entries.push((path, size));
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
    let mut skipped_count: u64 = 0;

    // 2. Size-filtered parallel BLAKE3 deduplication (only hash files sharing a byte size)
    let mut duplicate_skip_set: HashSet<PathBuf> = HashSet::new();
    if decisions.duplicate_rule == "keep_first" {
        let mut size_counts: HashMap<u64, usize> = HashMap::new();
        for (_, size) in &media_entries {
            *size_counts.entry(*size).or_insert(0) += 1;
        }

        let candidates: Vec<&PathBuf> = media_entries
            .iter()
            .filter(|(_, size)| size_counts.get(size).copied().unwrap_or(0) > 1)
            .map(|(p, _)| p)
            .collect();

        if !candidates.is_empty() {
            let _ = app.emit(
                "process-progress",
                ProcessProgress {
                    current: 0,
                    total: candidates.len() as u64,
                    current_file: format!("Hashing {} potential duplicates...", candidates.len()),
                    stage: "Deduplicating".into(),
                    files_per_sec: 0.0,
                    eta_seconds: 0,
                },
            );

            let hashed: Vec<(&PathBuf, Option<[u8; 32]>)> = candidates
                .par_iter()
                .map(|p| (*p, hash_file(p)))
                .collect();

            let mut seen_hashes: HashSet<[u8; 32]> = HashSet::new();
            for (path, maybe_hash) in hashed {
                if let Some(h) = maybe_hash {
                    if !seen_hashes.insert(h) {
                        duplicate_skip_set.insert(path.clone());
                    }
                }
            }
        }
    }

    // 3. Build filtered export jobs with resolved metadata & fallback dates
    let mut jobs: Vec<ExportJob> = Vec::with_capacity(media_entries.len());

    for (media, _) in media_entries {
        if EXPORT_CANCELLED.load(Ordering::Relaxed) {
            return Ok(ProcessReport {
                output_path: output_path.to_string(),
                exported_count: 0,
                metadata_written: 0,
                skipped_count,
                cancelled: true,
                errors: Vec::new(),
            });
        }

        // Trash / Bin filtering
        if decisions.skip_trash && matcher::is_in_trash_folder(&media) {
            skipped_count += 1;
            continue;
        }

        // Album skip mode
        if decisions.album_mode == "skip_albums" && album_folder_name(&media, src_root).is_some() {
            skipped_count += 1;
            continue;
        }

        // Exact duplicate filtering
        if duplicate_skip_set.contains(&media) {
            skipped_count += 1;
            continue;
        }

        let file_name = media
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        let detailed = matcher::match_sidecar_detailed(&media, &json_paths, &dir_index);
        let metadata: Option<ParsedMetadata> = match detailed {
            DetailedMatch::Matched(json_path) => parse_sidecar_json(&json_path),
            DetailedMatch::Ambiguous(candidates) => {
                if decisions.ambiguous_rule == "use_first_match" {
                    candidates
                        .first()
                        .and_then(|jp| parse_sidecar_json(jp))
                } else {
                    None
                }
            }
            DetailedMatch::Missing => {
                match decisions.missing_date_rule.as_str() {
                    "skip" => {
                        skipped_count += 1;
                        continue;
                    }
                    "parse_filename" => {
                        let parsed_dt = dates::parse_date_from_filename(&media);
                        parsed_dt.map(|dt| ParsedMetadata {
                            timestamp: Some(dt),
                            gps: None,
                            description: None,
                            favorited: false,
                            people: Vec::new(),
                        })
                    }
                    "use_folder_year" => {
                        let folder_dt = dates::parse_year_from_folder(&media);
                        folder_dt.map(|dt| ParsedMetadata {
                            timestamp: Some(dt),
                            gps: None,
                            description: None,
                            favorited: false,
                            people: Vec::new(),
                        })
                    }
                    _ => None,
                }
            }
        };

        jobs.push(ExportJob {
            media,
            file_name,
            metadata,
        });
    }

    let total = jobs.len() as u64;
    if total == 0 {
        return Ok(ProcessReport {
            output_path: output_path.to_string(),
            exported_count: 0,
            metadata_written: 0,
            skipped_count,
            cancelled: false,
            errors: Vec::new(),
        });
    }

    // 4. Parallel copy + ExifTool worker pool (up to 4 persistent workers)
    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 4))
        .unwrap_or(2)
        .min(jobs.len());

    let jobs_arc = Arc::new(jobs);
    let next_idx = Arc::new(AtomicUsize::new(0));
    let completed = Arc::new(AtomicU64::new(0));
    let exported_count = Arc::new(AtomicU64::new(0));
    let metadata_written = Arc::new(AtomicU64::new(0));
    let errors = Arc::new(Mutex::new(Vec::<ProcessErrorItem>::new()));
    let reserved_dests = Arc::new(Mutex::new(HashSet::<PathBuf>::new()));
    let started_at = Instant::now();

    let src_root_buf = src_root.to_path_buf();
    let out_root_buf = out_root.to_path_buf();
    let decisions_clone = decisions.clone();

    std::thread::scope(|s| {
        for _ in 0..worker_count {
            let jobs_ref = Arc::clone(&jobs_arc);
            let next_idx_ref = Arc::clone(&next_idx);
            let completed_ref = Arc::clone(&completed);
            let exported_ref = Arc::clone(&exported_count);
            let meta_ref = Arc::clone(&metadata_written);
            let errors_ref = Arc::clone(&errors);
            let reserved_ref = Arc::clone(&reserved_dests);
            let src_ref = &src_root_buf;
            let out_ref = &out_root_buf;
            let dec_ref = &decisions_clone;

            s.spawn(move || {
                let mut exif_worker = ExifWorker::spawn();

                loop {
                    if EXPORT_CANCELLED.load(Ordering::Relaxed) {
                        break;
                    }

                    let idx = next_idx_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= jobs_ref.len() {
                        break;
                    }

                    let job = &jobs_ref[idx];
                    let ts = job.metadata.as_ref().and_then(|m| m.timestamp);
                    let desired = compute_desired_dest(&job.media, src_ref, out_ref, ts, dec_ref);
                    let dest = reserve_unique_dest(desired, &reserved_ref);

                    if let Some(parent) = dest.parent() {
                        if let Err(e) = fs::create_dir_all(parent) {
                            errors_ref.lock().unwrap().push(ProcessErrorItem {
                                file: job.file_name.clone(),
                                reason: format!("Could not create folder: {}", e),
                            });
                            completed_ref.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    }

                    if let Err(e) = fs::copy(&job.media, &dest) {
                        errors_ref.lock().unwrap().push(ProcessErrorItem {
                            file: job.file_name.clone(),
                            reason: format!("Copy failed: {}", e),
                        });
                        completed_ref.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }

                    exported_ref.fetch_add(1, Ordering::Relaxed);

                    if let (Some(meta), Some(worker)) = (&job.metadata, exif_worker.as_mut()) {
                        if worker.write_metadata(&dest, meta, dec_ref) {
                            meta_ref.fetch_add(1, Ordering::Relaxed);
                        }
                    }

                    let done = completed_ref.fetch_add(1, Ordering::Relaxed) + 1;
                    if done % 5 == 0 || done == total {
                        let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
                        let fps = done as f64 / elapsed;
                        let remaining = total.saturating_sub(done) as f64;
                        let eta = if fps > 0.01 {
                            (remaining / fps).ceil() as u64
                        } else {
                            0
                        };

                        let _ = app.emit(
                            "process-progress",
                            ProcessProgress {
                                current: done,
                                total,
                                current_file: job.file_name.clone(),
                                stage: "Copying & writing metadata".into(),
                                files_per_sec: (fps * 10.0).round() / 10.0,
                                eta_seconds: eta,
                            },
                        );
                    }
                }

                if let Some(worker) = exif_worker {
                    worker.shutdown();
                }
            });
        }
    });

    let was_cancelled = EXPORT_CANCELLED.load(Ordering::Relaxed);
    let final_errors = match Arc::try_unwrap(errors) {
        Ok(m) => m.into_inner().unwrap_or_default(),
        Err(arc) => arc.lock().unwrap().clone(),
    };

    Ok(ProcessReport {
        output_path: output_path.to_string(),
        exported_count: exported_count.load(Ordering::Relaxed),
        metadata_written: metadata_written.load(Ordering::Relaxed),
        skipped_count,
        cancelled: was_cancelled,
        errors: final_errors,
    })
}