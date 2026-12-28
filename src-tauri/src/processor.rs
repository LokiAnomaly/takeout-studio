#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::archive::{self, ArchiveEntry, EntrySource, ZipCache};
use crate::dates;
use crate::dedup;
use crate::matcher::{self, DetailedMatch};
use crate::models::{
    PreflightInfo, ProcessErrorItem, ProcessProgress, ProcessReport, ReviewDecisions,
};
use chrono::{DateTime, Datelike, NaiveDateTime};
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, FileTimes, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use sysinfo::{DiskKind, Disks};
use tauri::{AppHandle, Emitter};

const PHOTO_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "heic", "heif", "webp", "gif", "bmp", "tif", "tiff", "dng", "raw",
];
const VIDEO_EXTS: &[&str] = &[
    "mp4", "mov", "m4v", "mkv", "avi", "webm", "3gp", "mts", "wmv",
];
const QUICKTIME_VIDEO_EXTS: &[&str] = &["mp4", "mov", "m4v", "3gp"];
const EXIF_HEADER_READ_BYTES: usize = 65_536; // 64 KB covers magic bytes + EXIF APP1
const PER_FILE_WORK_OVERHEAD: u64 = 1_500_000; // ~1.5 MB equivalent fixed per-file I/O + ExifTool cost
const PROGRESS_EMIT_INTERVAL_MS: u64 = 250;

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

fn detect_disk_kind_for_path(disks: &Disks, target: &Path) -> DiskKind {
    let mut best_match_len = 0;
    let mut kind = DiskKind::Unknown(-1);
    let target_str = target.to_string_lossy().to_ascii_lowercase();

    for disk in disks {
        let mount = disk.mount_point().to_string_lossy().to_ascii_lowercase();
        if target_str.starts_with(&mount) && mount.len() >= best_match_len {
            best_match_len = mount.len();
            kind = disk.kind();
        }
    }

    kind
}

fn is_hdd_involved(source_paths: &[String], output_path: &Path) -> bool {
    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return false;
    };

    if detect_disk_kind_for_path(&disks, output_path) == DiskKind::HDD {
        return true;
    }

    source_paths
        .iter()
        .any(|p| detect_disk_kind_for_path(&disks, Path::new(p)) == DiskKind::HDD)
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

/// Stamps OS file modification and (on Windows) creation timestamps natively in Rust
/// without spawning ExifTool.
fn apply_os_file_times(path: &Path, dt: NaiveDateTime) {
    let secs = dt.and_utc().timestamp();
    if secs <= 0 {
        return;
    }
    let st = UNIX_EPOCH + Duration::from_secs(secs as u64);
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let mut times = FileTimes::new().set_modified(st);
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTimesExt;
            times = times.set_created(st);
        }
        let _ = file.set_times(times);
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

impl ParsedMetadata {
    fn has_writable_fields(&self, decisions: &ReviewDecisions) -> bool {
        self.timestamp.is_some()
            || self.gps.is_some()
            || self.description.is_some()
            || (decisions.write_favorites && self.favorited)
            || (decisions.write_people_tags && !self.people.is_empty())
    }

    fn can_skip_exiftool(
        &self,
        dest: &Path,
        header: &[u8],
        decisions: &ReviewDecisions,
    ) -> bool {
        if !is_ext(dest, PHOTO_EXTS) {
            return false;
        }
        if self.description.is_some()
            || (decisions.write_favorites && self.favorited)
            || (decisions.write_people_tags && !self.people.is_empty())
        {
            return false;
        }
        dates::embedded_exif_matches(header, self.timestamp, self.gps)
    }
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
            _ => None,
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

    fn build_tag_args(
        target_for_type: &Path,
        meta: &ParsedMetadata,
        decisions: &ReviewDecisions,
    ) -> Vec<String> {
        let mut args: Vec<String> = Vec::new();
        let is_qt_video = is_quicktime_video(target_for_type);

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

        args
    }

    fn execute_args(&mut self, args: &[String]) -> bool {
        for arg in args {
            if writeln!(self.stdin, "{}", arg).is_err() {
                return false;
            }
        }
        if self.stdin.flush().is_err() {
            return false;
        }

        let mut line = String::new();
        let mut succeeded = false;
        while self.stdout.read_line(&mut line).unwrap_or(0) > 0 {
            let trimmed = line.trim();
            if trimmed.contains("1 image files updated")
                || trimmed.contains("1 image files created")
            {
                succeeded = true;
            }
            if trimmed == "{ready}" {
                return succeeded;
            }
            line.clear();
        }

        false
    }

    fn write_metadata_to_output(
        &mut self,
        src: &Path,
        dest: &Path,
        meta: &ParsedMetadata,
        decisions: &ReviewDecisions,
    ) -> bool {
        let mut args = Self::build_tag_args(dest, meta, decisions);
        if args.is_empty() {
            return false;
        }

        args.push("-m".to_string());
        args.push("-o".to_string());
        args.push(dest.to_string_lossy().into_owned());
        args.push(src.to_string_lossy().into_owned());
        args.push("-execute".to_string());

        self.execute_args(&args) && dest.exists()
    }

    fn write_metadata_in_place(
        &mut self,
        dest: &Path,
        meta: &ParsedMetadata,
        decisions: &ReviewDecisions,
    ) -> bool {
        let mut args = Self::build_tag_args(dest, meta, decisions);
        if args.is_empty() {
            return false;
        }

        args.push("-m".to_string());
        args.push("-overwrite_original".to_string());
        args.push(dest.to_string_lossy().into_owned());
        args.push("-execute".to_string());

        self.execute_args(&args)
    }

    fn shutdown(mut self) {
        let _ = writeln!(self.stdin, "-stay_open\nFalse");
        let _ = self.stdin.flush();
        drop(self.stdin);
        let _ = self.child.wait();
    }
}

// --- Output path, directory cache & album helpers ---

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

fn ensure_parent_dir(dest: &Path, created_dirs: &Mutex<HashSet<PathBuf>>) -> io::Result<()> {
    let Some(parent) = dest.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    {
        let guard = created_dirs.lock().unwrap();
        if guard.contains(parent) {
            return Ok(());
        }
    }
    fs::create_dir_all(parent)?;
    created_dirs.lock().unwrap().insert(parent.to_path_buf());
    Ok(())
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
            bytes_processed: 0,
            total_bytes: 0,
            percent: 0.0,
            current_file: "Indexing archive sources...".into(),
            stage: "Preparing export".into(),
            files_per_sec: 0.0,
            mb_per_sec: 0.0,
            eta_seconds: None,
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

    // 2. Shared 3-stage parallel BLAKE3 deduplication (size → 64 KB prefix → full hash)
    let duplicate_skip_indices: HashSet<usize> = if decisions.duplicate_rule == "keep_first" {
        let _ = app.emit(
            "process-progress",
            ProcessProgress {
                current: 0,
                total: media_entries.len().max(1) as u64,
                bytes_processed: 0,
                total_bytes: 0,
                percent: 0.0,
                current_file: "Checking byte-exact duplicates (size + 64 KB prefix + BLAKE3)..."
                    .into(),
                stage: "Deduplicating".into(),
                files_per_sec: 0.0,
                mb_per_sec: 0.0,
                eta_seconds: None,
            },
        );
        dedup::find_duplicate_indices(&media_entries)
    } else {
        HashSet::new()
    };

    // 3. Parallel job preparation & JSON sidecar parsing
    let _ = app.emit(
        "process-progress",
        ProcessProgress {
            current: 0,
            total: media_entries.len().max(1) as u64,
            bytes_processed: 0,
            total_bytes: 0,
            percent: 0.0,
            current_file: "Parsing JSON sidecars...".into(),
            stage: "Preparing export".into(),
            files_per_sec: 0.0,
            mb_per_sec: 0.0,
            eta_seconds: None,
        },
    );

    let mut jobs: Vec<ExportJob> = media_entries
        .into_par_iter()
        .enumerate()
        .map_init(ZipCache::new, |prep_cache, (idx, entry)| {
            if EXPORT_CANCELLED.load(Ordering::Relaxed) {
                return None;
            }

            if entry.size == 0 && decisions.skip_corrupted {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            if decisions.skip_trash && matcher::is_in_trash_folder(&entry.logical_path) {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            if decisions.album_mode == "skip_albums"
                && album_folder_name(&entry.logical_path).is_some()
            {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            if duplicate_skip_indices.contains(&idx) {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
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
                DetailedMatch::Matched(json_logical) => {
                    json_lookup.get(&json_logical).and_then(|je| {
                        parse_sidecar_entry(je, &entry.logical_path, decisions, prep_cache)
                    })
                }
                DetailedMatch::Ambiguous(candidates) => {
                    if decisions.ambiguous_rule == "use_first_match" {
                        candidates
                            .first()
                            .and_then(|jl| json_lookup.get(jl))
                            .and_then(|je| {
                                parse_sidecar_entry(je, &entry.logical_path, decisions, prep_cache)
                            })
                    } else {
                        None
                    }
                }
                DetailedMatch::Missing => match decisions.missing_date_rule.as_str() {
                    "skip" => {
                        skipped_count.fetch_add(1, Ordering::Relaxed);
                        return None;
                    }
                    "parse_filename" => {
                        dates::parse_date_from_filename(&entry.logical_path).map(|dt| {
                            ParsedMetadata {
                                timestamp: Some(dt),
                                gps: None,
                                description: None,
                                favorited: false,
                                people: Vec::new(),
                            }
                        })
                    }
                    "use_folder_year" => {
                        dates::parse_year_from_folder(&entry.logical_path).map(|dt| {
                            ParsedMetadata {
                                timestamp: Some(dt),
                                gps: None,
                                description: None,
                                favorited: false,
                                people: Vec::new(),
                            }
                        })
                    }
                    _ => None,
                },
            };

            Some(ExportJob {
                entry,
                file_name,
                metadata,
            })
        })
        .flatten()
        .collect();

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

    let total_bytes: u64 = jobs.iter().map(|j| j.entry.size).sum();
    let total_work: u64 = jobs
        .iter()
        .map(|j| j.entry.size.saturating_add(PER_FILE_WORK_OVERHEAD))
        .sum();

    // 4. Disk-aware concurrency & scheduling
    let on_hdd = is_hdd_involved(source_paths, out_root);
    if on_hdd {
        jobs.sort_unstable_by(|a, b| match (&a.entry.source, &b.entry.source) {
            (
                EntrySource::Zip {
                    zip_path: za,
                    entry_index: ia,
                    ..
                },
                EntrySource::Zip {
                    zip_path: zb,
                    entry_index: ib,
                    ..
                },
            ) => za.cmp(zb).then_with(|| ia.cmp(ib)),
            _ => a.entry.logical_path.cmp(&b.entry.logical_path),
        });
    } else {
        jobs.sort_unstable_by(|a, b| b.entry.size.cmp(&a.entry.size));
    }

    let worker_count = if on_hdd {
        2.min(jobs.len()).max(1)
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4)
            .min(jobs.len())
            .max(1)
    };

    let _ = app.emit(
        "process-progress",
        ProcessProgress {
            current: 0,
            total,
            bytes_processed: 0,
            total_bytes,
            percent: 0.0,
            current_file: jobs[0].file_name.clone(),
            stage: "Extracting & writing metadata".into(),
            files_per_sec: 0.0,
            mb_per_sec: 0.0,
            eta_seconds: None,
        },
    );

    let jobs_arc = Arc::new(jobs);
    let next_idx = Arc::new(AtomicUsize::new(0));
    let completed = Arc::new(AtomicU64::new(0));
    let bytes_processed = Arc::new(AtomicU64::new(0));
    let work_completed = Arc::new(AtomicU64::new(0));
    let last_emit_ms = Arc::new(AtomicU64::new(0));
    let exported_count = Arc::new(AtomicU64::new(0));
    let metadata_written = Arc::new(AtomicU64::new(0));
    let errors = Arc::new(Mutex::new(Vec::<ProcessErrorItem>::new()));
    let reserved_dests = Arc::new(Mutex::new(HashSet::<PathBuf>::new()));
    let created_dirs = Arc::new(Mutex::new(HashSet::<PathBuf>::new()));
    let started_at = Instant::now();

    let out_root_buf = out_root.to_path_buf();
    let decisions_clone = decisions.clone();

    std::thread::scope(|s| {
        for _ in 0..worker_count {
            let jobs_ref = Arc::clone(&jobs_arc);
            let next_idx_ref = Arc::clone(&next_idx);
            let completed_ref = Arc::clone(&completed);
            let bytes_processed_ref = Arc::clone(&bytes_processed);
            let work_completed_ref = Arc::clone(&work_completed);
            let last_emit_ms_ref = Arc::clone(&last_emit_ms);
            let exported_ref = Arc::clone(&exported_count);
            let meta_ref = Arc::clone(&metadata_written);
            let skipped_ref = Arc::clone(&skipped_count);
            let errors_ref = Arc::clone(&errors);
            let reserved_ref = Arc::clone(&reserved_dests);
            let created_dirs_ref = Arc::clone(&created_dirs);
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
                    let ts = job.metadata.as_ref().and_then(|m| m.timestamp);
                    let job_size = job.entry.size;
                    let job_work = job_size.saturating_add(PER_FILE_WORK_OVERHEAD);

                    match &job.entry.source {
                        EntrySource::Disk(src_path) => {
                            match job.entry.read_prefix(EXIF_HEADER_READ_BYTES, &mut zip_cache) {
                                Ok(header) if !header.is_empty() => {
                                    let ext_override = if dec_ref.fix_wrong_extensions {
                                        archive::detect_wrong_extension(
                                            &job.entry.logical_path,
                                            &header,
                                        )
                                    } else {
                                        None
                                    };

                                    let desired = compute_desired_dest(
                                        &job.entry.logical_path,
                                        out_ref,
                                        ts,
                                        dec_ref,
                                        ext_override,
                                    );
                                    let dest = reserve_unique_dest(desired, &reserved_ref);

                                    if let Err(e) = ensure_parent_dir(&dest, &created_dirs_ref) {
                                        errors_ref.lock().unwrap().push(ProcessErrorItem {
                                            file: job.file_name.clone(),
                                            reason: format!("Could not create folder: {}", e),
                                        });
                                    } else {
                                        let needs_exif = job
                                            .metadata
                                            .as_ref()
                                            .map(|m| m.has_writable_fields(dec_ref))
                                            .unwrap_or(false);
                                        let smart_skip = job
                                            .metadata
                                            .as_ref()
                                            .map(|m| m.can_skip_exiftool(&dest, &header, dec_ref))
                                            .unwrap_or(false);

                                        let mut copied_via_exiftool = false;
                                        if needs_exif && !smart_skip && ext_override.is_none() {
                                            if let (Some(meta), Some(worker)) =
                                                (&job.metadata, exif_worker.as_mut())
                                            {
                                                if worker.write_metadata_to_output(
                                                    src_path, &dest, meta, dec_ref,
                                                ) {
                                                    copied_via_exiftool = true;
                                                    exported_ref.fetch_add(1, Ordering::Relaxed);
                                                    meta_ref.fetch_add(1, Ordering::Relaxed);
                                                }
                                            }
                                        }

                                        if !copied_via_exiftool {
                                            if let Err(e) = fs::copy(src_path, &dest) {
                                                errors_ref.lock().unwrap().push(ProcessErrorItem {
                                                    file: job.file_name.clone(),
                                                    reason: format!("Export failed: {}", e),
                                                });
                                            } else {
                                                exported_ref.fetch_add(1, Ordering::Relaxed);

                                                if smart_skip {
                                                    if let Some(dt) = ts {
                                                        apply_os_file_times(&dest, dt);
                                                    }
                                                    meta_ref.fetch_add(1, Ordering::Relaxed);
                                                } else if needs_exif && ext_override.is_some() {
                                                    let wrote = match (
                                                        &job.metadata,
                                                        exif_worker.as_mut(),
                                                    ) {
                                                        (Some(meta), Some(worker)) => worker
                                                            .write_metadata_in_place(
                                                                &dest, meta, dec_ref,
                                                            ),
                                                        _ => false,
                                                    };
                                                    if wrote {
                                                        meta_ref.fetch_add(1, Ordering::Relaxed);
                                                    } else if let Some(dt) = ts {
                                                        apply_os_file_times(&dest, dt);
                                                    }
                                                } else if let Some(dt) = ts {
                                                    apply_os_file_times(&dest, dt);
                                                }
                                            }
                                        }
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
                                }
                            }
                        }
                        EntrySource::Zip { .. } => {
                            let stream_res = job.entry.stream_zip_with_header(
                                EXIF_HEADER_READ_BYTES,
                                &mut zip_cache,
                                |header| {
                                    let ext_override = if dec_ref.fix_wrong_extensions {
                                        archive::detect_wrong_extension(
                                            &job.entry.logical_path,
                                            header,
                                        )
                                    } else {
                                        None
                                    };
                                    let desired = compute_desired_dest(
                                        &job.entry.logical_path,
                                        out_ref,
                                        ts,
                                        dec_ref,
                                        ext_override,
                                    );
                                    let dest = reserve_unique_dest(desired, &reserved_ref);
                                    ensure_parent_dir(&dest, &created_dirs_ref)?;
                                    Ok(dest)
                                },
                            );

                            match stream_res {
                                Ok((dest, header)) => {
                                    exported_ref.fetch_add(1, Ordering::Relaxed);

                                    let needs_exif = job
                                        .metadata
                                        .as_ref()
                                        .map(|m| m.has_writable_fields(dec_ref))
                                        .unwrap_or(false);
                                    let smart_skip = job
                                        .metadata
                                        .as_ref()
                                        .map(|m| m.can_skip_exiftool(&dest, &header, dec_ref))
                                        .unwrap_or(false);

                                    if smart_skip {
                                        if let Some(dt) = ts {
                                            apply_os_file_times(&dest, dt);
                                        }
                                        meta_ref.fetch_add(1, Ordering::Relaxed);
                                    } else if needs_exif {
                                        let wrote = match (&job.metadata, exif_worker.as_mut()) {
                                            (Some(meta), Some(worker)) => worker
                                                .write_metadata_in_place(&dest, meta, dec_ref),
                                            _ => false,
                                        };
                                        if wrote {
                                            meta_ref.fetch_add(1, Ordering::Relaxed);
                                        } else if let Some(dt) = ts {
                                            apply_os_file_times(&dest, dt);
                                        }
                                    }
                                }
                                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                                    if dec_ref.skip_corrupted {
                                        skipped_ref.fetch_add(1, Ordering::Relaxed);
                                    } else {
                                        errors_ref.lock().unwrap().push(ProcessErrorItem {
                                            file: job.file_name.clone(),
                                            reason: "Unreadable or corrupted ZIP entry".into(),
                                        });
                                    }
                                }
                                Err(e) => {
                                    errors_ref.lock().unwrap().push(ProcessErrorItem {
                                        file: job.file_name.clone(),
                                        reason: format!("Export failed: {}", e),
                                    });
                                }
                            }
                        }
                    }

                    // Unified work-weighted progress & 250 ms throttled telemetry
                    let done = completed_ref.fetch_add(1, Ordering::Relaxed) + 1;
                    let bytes_done =
                        bytes_processed_ref.fetch_add(job_size, Ordering::Relaxed) + job_size;
                    let work_done =
                        work_completed_ref.fetch_add(job_work, Ordering::Relaxed) + job_work;

                    let elapsed_ms = started_at.elapsed().as_millis() as u64;
                    let should_emit = if done == total {
                        true
                    } else {
                        let prev = last_emit_ms_ref.load(Ordering::Relaxed);
                        elapsed_ms.saturating_sub(prev) >= PROGRESS_EMIT_INTERVAL_MS
                            && last_emit_ms_ref
                                .compare_exchange(
                                    prev,
                                    elapsed_ms,
                                    Ordering::Relaxed,
                                    Ordering::Relaxed,
                                )
                                .is_ok()
                    };

                    if should_emit {
                        let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
                        let fps = done as f64 / elapsed;
                        let mbps = (bytes_done as f64 / 1_048_576.0) / elapsed;
                        let percent = if total_work > 0 {
                            ((work_done as f64 / total_work as f64) * 100.0).min(100.0)
                        } else {
                            100.0
                        };

                        let eta_seconds = if done == total {
                            Some(0)
                        } else if (elapsed >= 2.0 && done >= worker_count as u64) || elapsed >= 6.0
                        {
                            let work_rate = work_done as f64 / elapsed;
                            let remaining_work = total_work.saturating_sub(work_done) as f64;
                            if work_rate > 1.0 {
                                Some((remaining_work / work_rate).ceil() as u64)
                            } else {
                                None
                            }
                        } else {
                            None
                        };

                        let _ = app.emit(
                            "process-progress",
                            ProcessProgress {
                                current: done,
                                total,
                                bytes_processed: bytes_done,
                                total_bytes,
                                percent: (percent * 10.0).round() / 10.0,
                                current_file: job.file_name.clone(),
                                stage: "Extracting & writing metadata".into(),
                                files_per_sec: (fps * 10.0).round() / 10.0,
                                mb_per_sec: (mbps * 10.0).round() / 10.0,
                                eta_seconds,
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