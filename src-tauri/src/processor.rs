#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::archive::{self, ArchiveEntry, ZipCache};
use crate::dates;
use crate::matcher::{self, DetailedMatch};
use crate::models::{
    PreflightInfo, ProcessErrorItem, ProcessProgress, ProcessReport, ReviewDecisions,
};
use chrono::{DateTime, Datelike, NaiveDateTime};
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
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

fn extract_raw_unix(ts: &Option<TakeoutTimestamp>) -> Option<i64> {
    let raw = ts.as_ref()?.timestamp.as_deref()?;
    raw.trim().parse::<i64>().ok()
}

fn resolve_sidecar_timestamp(
    meta: &TakeoutMetadata,
    logical_path: &Path,
    suspicious_rule: &str,
) -> Option<NaiveDateTime> {
    let secs = extract_raw_unix(&meta.photo_taken_time)
        .or_else(|| extract_raw_unix(&meta.creation_time))?;

    if dates::check_suspicious_unix_timestamp(secs).is_some() {
        return match suspicious_rule {
            "write_anyway" => DateTime::from_timestamp(secs, 0).map(|dt| dt.naive_utc()),
            "fallback_filename" => dates::parse_date_from_filename(logical_path)
                .or_else(|| dates::parse_year_from_folder(logical_path)),
            _ => None, // "keep_as_is": avoid stamping epoch/future dates
        };
    }

    DateTime::from_timestamp(secs, 0).map(|dt| dt.naive_utc())
}

fn parse_sidecar_entry(
    json_entry: &ArchiveEntry,
    media_logical_path: &Path,
    decisions: &ReviewDecisions,
    cache: &mut ZipCache,
) -> Option<ParsedMetadata> {
    let raw = json_entry.read_to_string(cache).ok()?;
    let meta: TakeoutMetadata = serde_json::from_str(&raw).ok()?;

    let timestamp =
        resolve_sidecar_timestamp(&meta, media_logical_path, &decisions.suspicious_date_rule);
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

fn album_folder_name(logical_path: &Path) -> Option<String> {
    let parent = logical_path.parent()?;
    if parent.as_os_str().is_empty() {
        return None;
    }
    let name = parent.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("photos from ")
        || lower == "google photos"
        || lower == "takeout"
        || matcher::is_in_trash_folder(logical_path)
    {
        return None;
    }
    Some(name.to_string())
}

fn apply_extension_override(file_name: &str, new_ext: Option<&str>) -> String {
    match new_ext {
        Some(ext) => {
            let p = Path::new(file_name);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(file_name);
            format!("{}.{}", stem, ext)
        }
        None => file_name.to_string(),
    }
}

fn reserve_unique_dest(desired: PathBuf, reserved: &Mutex<HashSet<PathBuf>>) -> PathBuf {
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
    logical_path: &Path,
    out_root: &Path,
    timestamp: Option<NaiveDateTime>,
    decisions: &ReviewDecisions,
    ext_override: Option<&str>,
) -> PathBuf {
    let raw_name = logical_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    let file_name = apply_extension_override(raw_name, ext_override);
    let album_name = album_folder_name(logical_path);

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
            let mut dest = out_root.join(logical_path);
            if ext_override.is_some() {
                dest.set_file_name(file_name);
            }
            dest
        }
    }
}

struct ExportJob {
    entry: ArchiveEntry,
    file_name: String,
    metadata: Option<ParsedMetadata>,
}

pub fn run_export_sources(
    app: &AppHandle,
    source_paths: &[String],
    output_path: &str,
    decisions: &ReviewDecisions,
) -> Result<ProcessReport, String> {
    EXPORT_CANCELLED.store(false, Ordering::SeqCst);

    let out_root = Path::new(output_path);
    fs::create_dir_all(out_root).map_err(|e| format!("Cannot create output folder: {}", e))?;

    let _ = app.emit(
        "process-progress",
        ProcessProgress {
            current: 0,
            total: 1,
            current_file: "Indexing archive sources...".into(),
            stage: "Preparing export".into(),
            files_per_sec: 0.0,
            eta_seconds: 0,
        },
    );

    // 1. Collect all entries from folder(s) and/or multiple `.zip` archives
    let (all_entries, _) = archive::collect_sources(source_paths)?;

    let mut media_entries: Vec<ArchiveEntry> = Vec::new();
    let mut json_logical_set: HashSet<PathBuf> = HashSet::new();
    let mut json_lookup: HashMap<PathBuf, ArchiveEntry> = HashMap::new();

    for entry in all_entries {
        if is_media(&entry.logical_path) {
            media_entries.push(entry);
        } else if entry
            .logical_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("json"))
            .unwrap_or(false)
        {
            json_logical_set.insert(entry.logical_path.clone());
            json_lookup.insert(entry.logical_path.clone(), entry);
        }
    }

    let dir_index = matcher::build_json_index(&json_logical_set);
    let skipped_count = Arc::new(AtomicU64::new(0));

    // 2. Size-filtered parallel BLAKE3 deduplication (folder & cross-ZIP)
    let mut duplicate_skip_indices: HashSet<usize> = HashSet::new();
    if decisions.duplicate_rule == "keep_first" {
        let mut size_counts: HashMap<u64, usize> = HashMap::new();
        for entry in &media_entries {
            if entry.size > 0 {
                *size_counts.entry(entry.size).or_insert(0) += 1;
            }
        }

        let candidates: Vec<(usize, &ArchiveEntry)> = media_entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.size > 0 && size_counts.get(&e.size).copied().unwrap_or(0) > 1)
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

            let hashed: Vec<(usize, Option<[u8; 32]>)> = candidates
                .par_iter()
                .map_init(ZipCache::new, |cache, (idx, entry)| {
                    (*idx, entry.hash_full(cache))
                })
                .collect();

            let mut seen_hashes: HashSet<[u8; 32]> = HashSet::new();
            for (idx, maybe_hash) in hashed {
                if let Some(h) = maybe_hash {
                    if !seen_hashes.insert(h) {
                        duplicate_skip_indices.insert(idx);
                    }
                }
            }
        }
    }

    // 3. Build filtered export jobs with cross-ZIP metadata & fallback resolution
    let mut jobs: Vec<ExportJob> = Vec::with_capacity(media_entries.len());
    let mut prep_zip_cache = ZipCache::new();

    for (idx, entry) in media_entries.into_iter().enumerate() {
        if EXPORT_CANCELLED.load(Ordering::Relaxed) {
            return Ok(ProcessReport {
                output_path: output_path.to_string(),
                exported_count: 0,
                metadata_written: 0,
                skipped_count: skipped_count.load(Ordering::Relaxed),
                cancelled: true,
                errors: Vec::new(),
            });
        }

        // Corrupted 0-byte filtering
        if entry.size == 0 && decisions.skip_corrupted {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        // Trash / Bin filtering
        if decisions.skip_trash && matcher::is_in_trash_folder(&entry.logical_path) {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        // Album skip mode
        if decisions.album_mode == "skip_albums"
            && album_folder_name(&entry.logical_path).is_some()
        {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        // Exact duplicate filtering
        if duplicate_skip_indices.contains(&idx) {
            skipped_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        let file_name = entry
            .logical_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        let detailed =
            matcher::match_sidecar_detailed(&entry.logical_path, &json_logical_set, &dir_index);
        let metadata: Option<ParsedMetadata> = match detailed {
            DetailedMatch::Matched(json_logical) => json_lookup.get(&json_logical).and_then(|je| {
                parse_sidecar_entry(je, &entry.logical_path, decisions, &mut prep_zip_cache)
            }),
            DetailedMatch::Ambiguous(candidates) => {
                if decisions.ambiguous_rule == "use_first_match" {
                    candidates
                        .first()
                        .and_then(|jl| json_lookup.get(jl))
                        .and_then(|je| {
                            parse_sidecar_entry(
                                je,
                                &entry.logical_path,
                                decisions,
                                &mut prep_zip_cache,
                            )
                        })
                } else {
                    None
                }
            }
            DetailedMatch::Missing => match decisions.missing_date_rule.as_str() {
                "skip" => {
                    skipped_count.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                "parse_filename" => {
                    dates::parse_date_from_filename(&entry.logical_path).map(|dt| ParsedMetadata {
                        timestamp: Some(dt),
                        gps: None,
                        description: None,
                        favorited: false,
                        people: Vec::new(),
                    })
                }
                "use_folder_year" => {
                    dates::parse_year_from_folder(&entry.logical_path).map(|dt| ParsedMetadata {
                        timestamp: Some(dt),
                        gps: None,
                        description: None,
                        favorited: false,
                        people: Vec::new(),
                    })
                }
                _ => None,
            },
        };

        jobs.push(ExportJob {
            entry,
            file_name,
            metadata,
        });
    }

    drop(prep_zip_cache);

    let total = jobs.len() as u64;
    if total == 0 {
        return Ok(ProcessReport {
            output_path: output_path.to_string(),
            exported_count: 0,
            metadata_written: 0,
            skipped_count: skipped_count.load(Ordering::Relaxed),
            cancelled: false,
            errors: Vec::new(),
        });
    }

    // 4. Parallel streaming copy + extension auto-fix + ExifTool worker pool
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

    let out_root_buf = out_root.to_path_buf();
    let decisions_clone = decisions.clone();

    std::thread::scope(|s| {
        for _ in 0..worker_count {
            let jobs_ref = Arc::clone(&jobs_arc);
            let next_idx_ref = Arc::clone(&next_idx);
            let completed_ref = Arc::clone(&completed);
            let exported_ref = Arc::clone(&exported_count);
            let meta_ref = Arc::clone(&metadata_written);
            let skipped_ref = Arc::clone(&skipped_count);
            let errors_ref = Arc::clone(&errors);
            let reserved_ref = Arc::clone(&reserved_dests);
            let out_ref = &out_root_buf;
            let dec_ref = &decisions_clone;

            s.spawn(move || {
                let mut exif_worker = ExifWorker::spawn();
                let mut zip_cache = ZipCache::new();

                loop {
                    if EXPORT_CANCELLED.load(Ordering::Relaxed) {
                        break;
                    }

                    let idx = next_idx_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= jobs_ref.len() {
                        break;
                    }

                    let job = &jobs_ref[idx];

                    // Read header bytes for magic-byte extension check & readability check
                    let ext_override = match job.entry.read_prefix(64, &mut zip_cache) {
                        Ok(header) if !header.is_empty() => {
                            if dec_ref.fix_wrong_extensions {
                                archive::detect_wrong_extension(&job.entry.logical_path, &header)
                            } else {
                                None
                            }
                        }
                        _ => {
                            if dec_ref.skip_corrupted {
                                skipped_ref.fetch_add(1, Ordering::Relaxed);
                            } else {
                                errors_ref.lock().unwrap().push(ProcessErrorItem {
                                    file: job.file_name.clone(),
                                    reason: "Unreadable or corrupted file".into(),
                                });
                            }
                            completed_ref.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                    };

                    let ts = job.metadata.as_ref().and_then(|m| m.timestamp);
                    let desired = compute_desired_dest(
                        &job.entry.logical_path,
                        out_ref,
                        ts,
                        dec_ref,
                        ext_override,
                    );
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

                    if let Err(e) = job.entry.copy_to(&dest, &mut zip_cache) {
                        errors_ref.lock().unwrap().push(ProcessErrorItem {
                            file: job.file_name.clone(),
                            reason: format!("Export failed: {}", e),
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
                                stage: "Extracting & writing metadata".into(),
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
        skipped_count: skipped_count.load(Ordering::Relaxed),
        cancelled: was_cancelled,
        errors: final_errors,
    })
}