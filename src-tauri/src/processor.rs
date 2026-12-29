#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::archive::{self, ArchiveEntry, EntrySource, ZipCache};
use crate::checkpoint::{self, CheckpointWriter};
use crate::dates;
use crate::dedup;
use crate::matcher::{self, DetailedMatch};
use crate::models::{
    PreflightInfo, ProcessErrorItem, ProcessProgress, ProcessReport, ReviewDecisions,
};
use crate::timezone::{self, ResolvedTimestamp};
use chrono::Datelike;
use flate2::read::GzDecoder;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use sysinfo::{DiskKind, Disks};
use tar::Archive as TarArchive;
#[cfg(target_os = "macos")]
use tauri::Manager;
use tauri::{AppHandle, Emitter};

const QUICKTIME_VIDEO_EXTS: &[&str] = &["mp4", "mov", "m4v", "3gp"];
const EXIF_HEADER_READ_BYTES: usize = 65_536;
const PER_FILE_WORK_OVERHEAD: u64 = 1_500_000;
const PROGRESS_EMIT_INTERVAL_MS: u64 = 250;
const IO_BUF_CAPACITY: usize = 256 * 1024;

static EXPORT_CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn request_cancel() {
    EXPORT_CANCELLED.store(true, Ordering::SeqCst);
}

fn is_quicktime_video(path: &Path) -> bool {
    archive::is_ext(path, QUICKTIME_VIDEO_EXTS)
}

fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{}", stripped));
        }
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Canonicalizes `path` even when leaf folders do not exist yet by resolving the deepest
/// existing ancestor through symlinks, stripping Windows `\\?\` prefixes, and re-attaching
/// any not-yet-created trailing segments.
fn canonicalize_allowing_missing(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let lex = lexical_normalize(&abs);

    let mut missing_tail: Vec<OsString> = Vec::new();
    let mut cur = lex.as_path();

    loop {
        if cur.exists() {
            let mut base = fs::canonicalize(cur)
                .map(strip_windows_verbatim_prefix)
                .unwrap_or_else(|_| cur.to_path_buf());
            for seg in missing_tail.into_iter().rev() {
                base.push(seg);
            }
            return strip_windows_verbatim_prefix(base);
        }

        if let Some(name) = cur.file_name() {
            missing_tail.push(name.to_os_string());
        }

        match cur.parent() {
            Some(parent) if parent != cur => cur = parent,
            _ => return strip_windows_verbatim_prefix(lex),
        }
    }
}

fn normalize_for_overlap_cmp(path: &Path) -> PathBuf {
    let resolved = canonicalize_allowing_missing(path);
    #[cfg(windows)]
    {
        PathBuf::from(resolved.to_string_lossy().to_ascii_lowercase())
    }
    #[cfg(not(windows))]
    {
        resolved
    }
}

/// Blocks exporting into a source folder, inside a source folder, or into a parent directory
/// containing a source folder (which would pollute future scans/resumes).
pub fn validate_source_dest_overlap(
    source_paths: &[String],
    output_path: &str,
) -> Result<(), String> {
    if output_path.trim().is_empty() {
        return Ok(());
    }

    let out_raw = Path::new(output_path);
    if archive::has_unsafe_path_chars(out_raw) {
        return Err("Destination path contains unsupported control characters.".into());
    }

    let norm_dest = normalize_for_overlap_cmp(out_raw);

    for raw_src in source_paths {
        if raw_src.trim().is_empty() {
            continue;
        }
        let src_path = Path::new(raw_src);
        let norm_src = normalize_for_overlap_cmp(src_path);

        if src_path.is_file() {
            if norm_dest == norm_src {
                return Err(
                    "Destination cannot be the same path as a selected source archive.".into(),
                );
            }
            continue;
        }

        if norm_dest == norm_src {
            return Err(
                "Destination folder cannot be the same as a source folder. Choose a separate folder."
                    .into(),
            );
        }
        if norm_dest.starts_with(&norm_src) {
            return Err(
                "Destination folder cannot be inside a source folder. Choose a separate location outside your Takeout directory."
                    .into(),
            );
        }
        if norm_src.starts_with(&norm_dest) {
            return Err(
                "Destination folder cannot be a parent of a source folder. Choose a separate folder."
                    .into(),
            );
        }
    }

    Ok(())
}

/// Verifies that no argument sent to ExifTool's `-@ -` newline-delimited stdin stream
/// contains CR, LF, or NUL characters that could split or inject argument boundaries.
pub fn validate_exiftool_args(args: &[String]) -> bool {
    args.iter()
        .all(|arg| !arg.chars().any(|c| matches!(c, '\r' | '\n' | '\0')))
}

#[cfg(target_os = "macos")]
enum ExifToolInvocation {
    PerlScript(PathBuf),
    Binary(PathBuf),
}

#[cfg(target_os = "macos")]
fn resolve_macos_exiftool(app: Option<&AppHandle>) -> ExifToolInvocation {
    if let Some(handle) = app {
        if let Ok(res_dir) = handle.path().resource_dir() {
            for rel in ["resources/exiftool/exiftool", "exiftool/exiftool"] {
                let candidate = res_dir.join(rel);
                if candidate.is_file() {
                    return ExifToolInvocation::PerlScript(candidate);
                }
            }
        }
    }

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(dir) = exe_path.parent() {
            for candidate in [
                dir.join("../Resources/resources/exiftool/exiftool"),
                dir.join("../Resources/exiftool/exiftool"),
                dir.join("resources/exiftool/exiftool"),
            ] {
                if candidate.is_file() {
                    return ExifToolInvocation::PerlScript(candidate);
                }
            }
        }
    }

    let dev_bundled = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("exiftool")
        .join("exiftool");
    if dev_bundled.is_file() {
        return ExifToolInvocation::PerlScript(dev_bundled);
    }

    for candidate in [
        "/opt/homebrew/bin/exiftool",
        "/usr/local/bin/exiftool",
        "/opt/local/bin/exiftool",
        "/usr/bin/exiftool",
    ] {
        let p = PathBuf::from(candidate);
        if p.is_file() {
            return ExifToolInvocation::Binary(p);
        }
    }

    ExifToolInvocation::Binary(PathBuf::from("exiftool"))
}

fn exiftool_command(app: Option<&AppHandle>) -> Command {
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        let path = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .and_then(|dir| {
                let bundled = dir.join("resources").join("exiftool.exe");
                if bundled.exists() {
                    return Some(bundled);
                }
                let adjacent = dir.join("exiftool.exe");
                if adjacent.exists() {
                    return Some(adjacent);
                }
                None
            })
            .unwrap_or_else(|| PathBuf::from("exiftool"));

        let mut cmd = Command::new(path);
        cmd.creation_flags(0x08000000);
        cmd
    }

    #[cfg(target_os = "macos")]
    {
        match resolve_macos_exiftool(app) {
            ExifToolInvocation::PerlScript(script) => {
                if Path::new("/usr/bin/perl").is_file() {
                    let mut cmd = Command::new("/usr/bin/perl");
                    cmd.arg(script);
                    cmd
                } else {
                    Command::new(script)
                }
            }
            ExifToolInvocation::Binary(bin) => Command::new(bin),
        }
    }

    #[cfg(target_os = "linux")]
    {
        let _ = app;
        let path = ["/usr/bin/exiftool", "/usr/local/bin/exiftool"]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("exiftool"));
        Command::new(path)
    }
}

#[cfg(not(windows))]
fn resolve_existing_canonical(target: &Path) -> PathBuf {
    for ancestor in target.ancestors() {
        if ancestor.exists() {
            return fs::canonicalize(ancestor).unwrap_or_else(|_| ancestor.to_path_buf());
        }
    }
    target.to_path_buf()
}

fn find_best_mount_disk<'a>(disks: &'a Disks, target: &Path) -> Option<&'a sysinfo::Disk> {
    #[cfg(windows)]
    {
        let target_str = target.to_string_lossy().to_ascii_lowercase();
        let mut best_match_len = 0;
        let mut best_disk = None;
        for disk in disks {
            let mount = disk.mount_point().to_string_lossy().to_ascii_lowercase();
            if target_str.starts_with(&mount) && mount.len() >= best_match_len {
                best_match_len = mount.len();
                best_disk = Some(disk);
            }
        }
        best_disk
    }

    #[cfg(not(windows))]
    {
        let resolved = resolve_existing_canonical(target);
        let mut best_disk = None;
        let mut best_components = 0usize;
        for disk in disks {
            let mount = disk.mount_point();
            if resolved.starts_with(mount) {
                let count = mount.components().count();
                if best_disk.is_none() || count >= best_components {
                    best_components = count;
                    best_disk = Some(disk);
                }
            }
        }
        best_disk
    }
}

fn detect_disk_kind_for_path(disks: &Disks, target: &Path) -> DiskKind {
    find_best_mount_disk(disks, target)
        .map(|d| d.kind())
        .unwrap_or(DiskKind::Unknown(-1))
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

pub fn check_preflight(
    app: Option<&AppHandle>,
    source_paths: &[String],
    output_path: &str,
    decisions: Option<&ReviewDecisions>,
) -> PreflightInfo {
    let target = Path::new(output_path);
    let available_bytes = Disks::new_with_refreshed_list()
        .ok()
        .and_then(|disks| find_best_mount_disk(&disks, target).map(|d| d.available_space()))
        .unwrap_or(0);

    let exiftool_available = exiftool_command(app)
        .arg("-ver")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let overlap_error = validate_source_dest_overlap(source_paths, output_path).err();
    let checkpoint = if overlap_error.is_none() {
        checkpoint::inspect_checkpoint(target, decisions)
    } else {
        None
    };

    PreflightInfo {
        available_bytes,
        exiftool_available,
        checkpoint,
        overlap_error,
    }
}

/// Stamps OS modification and (on Windows/macOS) creation (`birthtime`) timestamps
/// natively from the true UTC instant.
pub(crate) fn apply_os_file_times(path: &Path, ts: &ResolvedTimestamp) {
    let secs = ts.utc_dt.and_utc().timestamp();
    if secs <= 0 {
        return;
    }
    let st = UNIX_EPOCH + Duration::from_secs(secs as u64);
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        #[cfg_attr(target_os = "linux", allow(unused_mut))]
        let mut times = FileTimes::new().set_modified(st);
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTimesExt;
            times = times.set_created(st);
        }
        #[cfg(target_os = "macos")]
        {
            use std::os::darwin::fs::FileTimesExt;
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
    timestamp: Option<ResolvedTimestamp>,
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
        if !archive::is_photo_path(dest) {
            return false;
        }
        if self.description.is_some()
            || (decisions.write_favorites && self.favorited)
            || (decisions.write_people_tags && !self.people.is_empty())
        {
            return false;
        }
        let target_local = self.timestamp.as_ref().map(|t| t.local_dt);
        let target_offset = self.timestamp.as_ref().and_then(|t| t.offset.as_deref());
        dates::embedded_exif_matches(header, target_local, target_offset, self.gps)
    }
}

fn sanitize_single_line(s: &str) -> String {
    s.replace("\r\n", " ")
        .replace(['\r', '\n', '\0'], " ")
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
    gps: Option<(f64, f64)>,
    logical_path: &Path,
    decisions: &ReviewDecisions,
) -> Option<ResolvedTimestamp> {
    let secs = extract_raw_unix(&meta.photo_taken_time)
        .or_else(|| extract_raw_unix(&meta.creation_time))?;

    if dates::check_suspicious_unix_timestamp(secs).is_some() {
        return match decisions.suspicious_date_rule.as_str() {
            "write_anyway" => {
                timezone::resolve_utc_timestamp(secs, gps, &decisions.timezone_mode)
            }
            "fallback_filename" => dates::parse_date_from_filename(logical_path)
                .or_else(|| dates::parse_year_from_folder(logical_path))
                .map(timezone::resolve_local_filename_timestamp),
            _ => None,
        };
    }

    timezone::resolve_utc_timestamp(secs, gps, &decisions.timezone_mode)
}

fn parse_sidecar_raw(
    raw: &str,
    media_logical_path: &Path,
    decisions: &ReviewDecisions,
) -> Option<ParsedMetadata> {
    let clean = raw.trim_start_matches('\u{feff}');
    let meta: TakeoutMetadata = serde_json::from_str(clean).ok()?;
    let gps = valid_gps(&meta.geo_data).or_else(|| valid_gps(&meta.geo_data_exif));
    let timestamp = resolve_sidecar_timestamp(&meta, gps, media_logical_path, decisions);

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
    fn spawn(app: Option<&AppHandle>) -> Option<Self> {
        let mut child = exiftool_command(app)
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

        if let Some(ts) = &meta.timestamp {
            let local_fmt = ts.local_dt.format("%Y:%m:%d %H:%M:%S").to_string();
            let utc_fmt = ts.utc_dt.format("%Y:%m:%d %H:%M:%S").to_string();

            if is_qt_video {
                args.push(format!("-QuickTime:CreateDate={}", utc_fmt));
                args.push(format!("-QuickTime:ModifyDate={}", utc_fmt));
                args.push(format!("-TrackCreateDate={}", utc_fmt));
                args.push(format!("-MediaCreateDate={}", utc_fmt));
                if let Some(off) = &ts.offset {
                    args.push(format!("-Keys:CreationDate={}{}", local_fmt, off));
                }
            } else {
                args.push(format!("-DateTimeOriginal={}", local_fmt));
                args.push(format!("-CreateDate={}", local_fmt));
                args.push(format!("-ModifyDate={}", local_fmt));
                if let Some(off) = &ts.offset {
                    args.push(format!("-OffsetTimeOriginal={}", off));
                    args.push(format!("-OffsetTimeDigitized={}", off));
                    args.push(format!("-OffsetTime={}", off));
                }
            }

            if let Some(off) = &ts.offset {
                args.push(format!("-FileCreateDate={}{}", local_fmt, off));
                args.push(format!("-FileModifyDate={}{}", local_fmt, off));
            } else {
                args.push(format!("-FileCreateDate={}", local_fmt));
                args.push(format!("-FileModifyDate={}", local_fmt));
            }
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
        if !validate_exiftool_args(args) {
            return false;
        }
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
        if archive::has_unsafe_path_chars(src) || archive::has_unsafe_path_chars(dest) {
            return false;
        }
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
        if archive::has_unsafe_path_chars(dest) {
            return false;
        }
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

// --- Output path, directory cache & album hardlinks ---

pub fn album_folder_name(logical_path: &Path) -> Option<String> {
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
    ts: Option<&ResolvedTimestamp>,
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
            if let Some(t) = ts {
                out_root
                    .join(format!("{:04}", t.local_dt.year()))
                    .join(format!("{:02}", t.local_dt.month()))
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

#[derive(Clone)]
struct AlbumLink {
    album_name: String,
    logical_path: PathBuf,
}

pub fn create_album_hardlink(primary_dest: &Path, album_dest: &Path) -> io::Result<()> {
    if fs::hard_link(primary_dest, album_dest).is_err() {
        fs::copy(primary_dest, album_dest)?;
    }
    Ok(())
}

fn materialize_album_links(
    primary_dest: &Path,
    links: &[AlbumLink],
    out_root: &Path,
    decisions: &ReviewDecisions,
    reserved: &Mutex<HashSet<PathBuf>>,
    created_dirs: &Mutex<HashSet<PathBuf>>,
    hardlinks_created: &AtomicU64,
) -> u64 {
    if links.is_empty() {
        return 0;
    }
    let final_file_name = primary_dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");

    let mut created = 0u64;
    for link in links {
        let desired = if decisions.output_mode == "preserve" {
            let mut d = out_root.join(&link.logical_path);
            d.set_file_name(final_file_name);
            d
        } else {
            out_root
                .join("Albums")
                .join(&link.album_name)
                .join(final_file_name)
        };

        let album_dest = reserve_unique_dest(desired, reserved);
        if ensure_parent_dir(&album_dest, created_dirs).is_ok()
            && create_album_hardlink(primary_dest, &album_dest).is_ok()
        {
            hardlinks_created.fetch_add(1, Ordering::Relaxed);
            created += 1;
        }
    }
    created
}

// --- Bounded deadlock-free Condvar queue for `.tgz` -> ExifWorker handoff ---

struct TgzPostTask {
    job_idx: usize,
    dest: PathBuf,
    header: Vec<u8>,
}

struct TgzQueueState {
    items: VecDeque<TgzPostTask>,
    active_readers: usize,
}

struct TgzQueue {
    state: Mutex<TgzQueueState>,
    cvar: Condvar,
    cap: usize,
}

impl TgzQueue {
    fn new(active_readers: usize, cap: usize) -> Self {
        Self {
            state: Mutex::new(TgzQueueState {
                items: VecDeque::new(),
                active_readers,
            }),
            cvar: Condvar::new(),
            cap: cap.max(2),
        }
    }

    fn push(&self, task: TgzPostTask) -> bool {
        let mut guard = self.state.lock().unwrap();
        while guard.items.len() >= self.cap && !EXPORT_CANCELLED.load(Ordering::Relaxed) {
            guard = self
                .cvar
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap()
                .0;
        }
        if EXPORT_CANCELLED.load(Ordering::Relaxed) {
            return false;
        }
        guard.items.push_back(task);
        self.cvar.notify_one();
        true
    }

    fn try_pop(&self) -> Option<TgzPostTask> {
        let mut guard = self.state.lock().unwrap();
        let item = guard.items.pop_front();
        if item.is_some() {
            self.cvar.notify_all();
        }
        item
    }

    fn wait_pop_or_done(&self) -> Option<TgzPostTask> {
        let mut guard = self.state.lock().unwrap();
        loop {
            if EXPORT_CANCELLED.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(item) = guard.items.pop_front() {
                self.cvar.notify_all();
                return Some(item);
            }
            if guard.active_readers == 0 {
                return None;
            }
            guard = self
                .cvar
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap()
                .0;
        }
    }

    fn finish_reader(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.active_readers = guard.active_readers.saturating_sub(1);
        self.cvar.notify_all();
    }
}

struct ReaderGuard<'a>(&'a TgzQueue);

impl Drop for ReaderGuard<'_> {
    fn drop(&mut self) {
        self.0.finish_reader();
    }
}

struct ExportJob {
    entry: ArchiveEntry,
    file_name: String,
    checkpoint_key: String,
    metadata: Option<ParsedMetadata>,
    album_links: Vec<AlbumLink>,
}

struct ProgressCtx<'a> {
    app: &'a AppHandle,
    total: u64,
    total_bytes: u64,
    total_work: u64,
    worker_count: usize,
    started_at: Instant,
    completed: &'a AtomicU64,
    bytes_processed: &'a AtomicU64,
    work_completed: &'a AtomicU64,
    last_emit_ms: &'a AtomicU64,
}

impl ProgressCtx<'_> {
    fn record(&self, job_size: u64, current_file: &str) {
        let job_work = job_size.saturating_add(PER_FILE_WORK_OVERHEAD);
        let done = self.completed.fetch_add(1, Ordering::Relaxed) + 1;
        let bytes_done = self.bytes_processed.fetch_add(job_size, Ordering::Relaxed) + job_size;
        let work_done = self.work_completed.fetch_add(job_work, Ordering::Relaxed) + job_work;

        let elapsed_ms = self.started_at.elapsed().as_millis() as u64;
        let should_emit = if done == self.total {
            true
        } else {
            let prev = self.last_emit_ms.load(Ordering::Relaxed);
            elapsed_ms.saturating_sub(prev) >= PROGRESS_EMIT_INTERVAL_MS
                && self
                    .last_emit_ms
                    .compare_exchange(prev, elapsed_ms, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
        };

        if should_emit {
            let elapsed = self.started_at.elapsed().as_secs_f64().max(0.05);
            let fps = done as f64 / elapsed;
            let mbps = (bytes_done as f64 / 1_048_576.0) / elapsed;
            let percent = if self.total_work > 0 {
                ((work_done as f64 / self.total_work as f64) * 100.0).min(100.0)
            } else {
                100.0
            };

            let eta_seconds = if done == self.total {
                Some(0)
            } else if (elapsed >= 2.0 && done >= self.worker_count as u64) || elapsed >= 6.0 {
                let work_rate = work_done as f64 / elapsed;
                let remaining_work = self.total_work.saturating_sub(work_done) as f64;
                if work_rate > 1.0 {
                    Some((remaining_work / work_rate).ceil() as u64)
                } else {
                    None
                }
            } else {
                None
            };

            let _ = self.app.emit(
                "process-progress",
                ProcessProgress {
                    current: done,
                    total: self.total,
                    bytes_processed: bytes_done,
                    total_bytes: self.total_bytes,
                    percent: (percent * 10.0).round() / 10.0,
                    current_file: current_file.to_string(),
                    stage: "Extracting & writing metadata".into(),
                    files_per_sec: (fps * 10.0).round() / 10.0,
                    mb_per_sec: (mbps * 10.0).round() / 10.0,
                    eta_seconds,
                },
            );
        }
    }
}

pub fn run_export_sources(
    app: &AppHandle,
    source_paths: &[String],
    output_path: &str,
    decisions: &ReviewDecisions,
    resume: bool,
) -> Result<ProcessReport, String> {
    validate_source_dest_overlap(source_paths, output_path)?;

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
            current_file: if resume {
                "Loading crash-resume checkpoint..."
            } else {
                "Indexing folders & archives..."
            }
            .into(),
            stage: "Preparing export".into(),
            files_per_sec: 0.0,
            mb_per_sec: 0.0,
            eta_seconds: None,
        },
    );

    // Load verified checkpoint entries when resuming; otherwise clear stale checkpoint
    let config_hash = checkpoint::compute_config_hash(decisions);
    let seed_entries = if resume {
        checkpoint::load_valid_checkpoint(out_root)
            .map(|c| c.entries)
            .unwrap_or_default()
    } else {
        checkpoint::remove_checkpoint(out_root);
        Vec::new()
    };

    let resumed_keys: HashSet<String> = seed_entries.iter().map(|e| e.key.clone()).collect();
    let initial_reserved: HashSet<PathBuf> = seed_entries
        .iter()
        .map(|e| out_root.join(&e.dest_rel))
        .collect();

    let use_hardlinks = decisions.album_mode == "hardlink";
    let need_dedup_groups = decisions.duplicate_rule == "keep_first" || use_hardlinks;

    // 1. Collect entries (and single-pass hash/JSON preload for `.tgz` archives)
    let collected = archive::collect_sources(source_paths, false, need_dedup_groups)?;
    let preloaded_jsons = collected.preloaded_jsons;

    let mut media_entries: Vec<ArchiveEntry> = Vec::new();
    let mut json_logical_set: HashSet<PathBuf> = HashSet::new();
    let mut json_lookup: HashMap<PathBuf, ArchiveEntry> = HashMap::new();

    for entry in collected.entries {
        if archive::is_media_path(&entry.logical_path) {
            media_entries.push(entry);
        } else if archive::is_json_path(&entry.logical_path) {
            json_logical_set.insert(entry.logical_path.clone());
            json_lookup.insert(entry.logical_path.clone(), entry);
        }
    }

    let dir_index = matcher::build_json_index(&json_logical_set);
    let skipped_count = Arc::new(AtomicU64::new(0));
    let resumed_count = Arc::new(AtomicU64::new(0));

    // 2. Deduplication + canonical timeline selection for hardlink albums
    let mut skip_indices: HashSet<usize> = HashSet::new();
    let mut links_by_primary: HashMap<usize, Vec<AlbumLink>> = HashMap::new();

    if need_dedup_groups {
        let _ = app.emit(
            "process-progress",
            ProcessProgress {
                current: 0,
                total: media_entries.len().max(1) as u64,
                bytes_processed: 0,
                total_bytes: 0,
                percent: 0.0,
                current_file: "Checking byte-exact duplicates (BLAKE3)...".into(),
                stage: "Deduplicating".into(),
                files_per_sec: 0.0,
                mb_per_sec: 0.0,
                eta_seconds: None,
            },
        );

        let groups = dedup::find_duplicate_groups(&media_entries);
        for group in groups {
            let eligible: Vec<usize> = group
                .into_iter()
                .filter(|&i| {
                    let e = &media_entries[i];
                    !(e.size == 0 && decisions.skip_corrupted)
                        && !(decisions.skip_trash && matcher::is_in_trash_folder(&e.logical_path))
                })
                .collect();

            if eligible.is_empty() {
                continue;
            }

            let primary_idx = if use_hardlinks {
                eligible
                    .iter()
                    .copied()
                    .find(|&i| album_folder_name(&media_entries[i].logical_path).is_none())
                    .unwrap_or(eligible[0])
            } else {
                eligible[0]
            };

            let mut seen_albums: HashSet<String> = HashSet::new();
            if use_hardlinks {
                if let Some(a) = album_folder_name(&media_entries[primary_idx].logical_path) {
                    seen_albums.insert(a);
                }
            }

            for idx in eligible {
                if idx == primary_idx {
                    continue;
                }
                if use_hardlinks {
                    if let Some(album_name) = album_folder_name(&media_entries[idx].logical_path) {
                        if seen_albums.insert(album_name.clone()) {
                            links_by_primary.entry(primary_idx).or_default().push(
                                AlbumLink {
                                    album_name,
                                    logical_path: media_entries[idx].logical_path.clone(),
                                },
                            );
                        }
                        skip_indices.insert(idx);
                        continue;
                    }
                }
                if decisions.duplicate_rule == "keep_first" {
                    skip_indices.insert(idx);
                }
            }
        }
    }

    // 3. Parallel job preparation & JSON sidecar parsing (skipping resumed entries)
    let _ = app.emit(
        "process-progress",
        ProcessProgress {
            current: 0,
            total: media_entries.len().max(1) as u64,
            bytes_processed: 0,
            total_bytes: 0,
            percent: 0.0,
            current_file: "Parsing JSON sidecars & resolving GPS timezones...".into(),
            stage: "Preparing export".into(),
            files_per_sec: 0.0,
            mb_per_sec: 0.0,
            eta_seconds: None,
        },
    );

    let jobs: Vec<ExportJob> = media_entries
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

            if skip_indices.contains(&idx) {
                skipped_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            let ckpt_key = checkpoint::entry_key(&entry.logical_path, entry.size);
            if resumed_keys.contains(&ckpt_key) {
                resumed_count.fetch_add(1, Ordering::Relaxed);
                return None;
            }

            let file_name = entry
                .logical_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown")
                .to_string();

            let mut album_links = links_by_primary.get(&idx).cloned().unwrap_or_default();

            if use_hardlinks && decisions.output_mode != "preserve" {
                if let Some(self_album) = album_folder_name(&entry.logical_path) {
                    if !album_links.iter().any(|l| l.album_name == self_album) {
                        album_links.push(AlbumLink {
                            album_name: self_album,
                            logical_path: entry.logical_path.clone(),
                        });
                    }
                }
            }

            let read_json = |jl: &PathBuf, cache: &mut ZipCache| -> Option<String> {
                preloaded_jsons
                    .get(jl)
                    .cloned()
                    .or_else(|| json_lookup.get(jl).and_then(|je| je.read_to_string(cache).ok()))
            };

            let detailed =
                matcher::match_sidecar_detailed(&entry.logical_path, &json_logical_set, &dir_index);
            let metadata: Option<ParsedMetadata> = match detailed {
                DetailedMatch::Matched(json_logical) => read_json(&json_logical, prep_cache)
                    .and_then(|raw| parse_sidecar_raw(&raw, &entry.logical_path, decisions)),
                DetailedMatch::Ambiguous(candidates) => {
                    if decisions.ambiguous_rule == "use_first_match" {
                        candidates
                            .first()
                            .and_then(|jl| read_json(jl, prep_cache))
                            .and_then(|raw| {
                                parse_sidecar_raw(&raw, &entry.logical_path, decisions)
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
                                timestamp: Some(timezone::resolve_local_filename_timestamp(dt)),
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
                                timestamp: Some(timezone::resolve_local_filename_timestamp(dt)),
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
                checkpoint_key: ckpt_key,
                metadata,
                album_links,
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
            hardlinks_created: 0,
            resumed_count: resumed_count.load(Ordering::Relaxed),
            cancelled: true,
            errors: Vec::new(),
        });
    }

    let total = jobs.len() as u64;
    if total == 0 {
        checkpoint::remove_checkpoint(out_root);
        return Ok(ProcessReport {
            output_path: output_path.to_string(),
            exported_count: 0,
            metadata_written: 0,
            skipped_count: skipped_count.load(Ordering::Relaxed),
            hardlinks_created: 0,
            resumed_count: resumed_count.load(Ordering::Relaxed),
            cancelled: false,
            errors: Vec::new(),
        });
    }

    let checkpoint_writer: Option<Arc<CheckpointWriter>> =
        CheckpointWriter::open_with_seed(out_root, &config_hash, &seed_entries)
            .ok()
            .map(Arc::new);

    let total_bytes: u64 = jobs.iter().map(|j| j.entry.size).sum();
    let total_work: u64 = jobs
        .iter()
        .map(|j| j.entry.size.saturating_add(PER_FILE_WORK_OVERHEAD))
        .sum();

    let mut disk_zip_indices: Vec<usize> = Vec::new();
    let mut tgz_plans: HashMap<PathBuf, HashMap<usize, usize>> = HashMap::new();

    for (job_idx, job) in jobs.iter().enumerate() {
        match &job.entry.source {
            EntrySource::Tgz {
                tgz_path,
                entry_index,
                ..
            } => {
                tgz_plans
                    .entry(tgz_path.clone())
                    .or_default()
                    .insert(*entry_index, job_idx);
            }
            _ => disk_zip_indices.push(job_idx),
        }
    }

    let on_hdd = is_hdd_involved(source_paths, out_root);
    if on_hdd {
        disk_zip_indices.sort_unstable_by(|&a, &b| {
            match (&jobs[a].entry.source, &jobs[b].entry.source) {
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
                _ => jobs[a].entry.logical_path.cmp(&jobs[b].entry.logical_path),
            }
        });
    } else {
        disk_zip_indices.sort_unstable_by(|&a, &b| jobs[b].entry.size.cmp(&jobs[a].entry.size));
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
    let dz_arc = Arc::new(disk_zip_indices);
    let next_dz_idx = Arc::new(AtomicUsize::new(0));
    let completed = Arc::new(AtomicU64::new(0));
    let bytes_processed = Arc::new(AtomicU64::new(0));
    let work_completed = Arc::new(AtomicU64::new(0));
    let last_emit_ms = Arc::new(AtomicU64::new(0));
    let exported_count = Arc::new(AtomicU64::new(0));
    let metadata_written = Arc::new(AtomicU64::new(0));
    let hardlinks_created = Arc::new(AtomicU64::new(0));
    let errors = Arc::new(Mutex::new(Vec::<ProcessErrorItem>::new()));
    let reserved_dests = Arc::new(Mutex::new(initial_reserved));
    let created_dirs = Arc::new(Mutex::new(HashSet::<PathBuf>::new()));
    let tgz_queue = Arc::new(TgzQueue::new(tgz_plans.len(), worker_count * 2));
    let started_at = Instant::now();

    let out_root_buf = out_root.to_path_buf();
    let decisions_clone = decisions.clone();

    std::thread::scope(|s| {
        // Sequential single-pass reader threads for `.tgz`/`.tar.gz` archives
        for (tgz_path, plan) in tgz_plans {
            let jobs_ref = Arc::clone(&jobs_arc);
            let queue_ref = Arc::clone(&tgz_queue);
            let exported_ref = Arc::clone(&exported_count);
            let meta_ref = Arc::clone(&metadata_written);
            let skipped_ref = Arc::clone(&skipped_count);
            let hardlinks_ref = Arc::clone(&hardlinks_created);
            let errors_ref = Arc::clone(&errors);
            let reserved_ref = Arc::clone(&reserved_dests);
            let created_dirs_ref = Arc::clone(&created_dirs);
            let completed_ref = Arc::clone(&completed);
            let bytes_ref = Arc::clone(&bytes_processed);
            let work_ref = Arc::clone(&work_completed);
            let last_emit_ref = Arc::clone(&last_emit_ms);
            let ckpt_ref = checkpoint_writer.clone();
            let out_ref = &out_root_buf;
            let dec_ref = &decisions_clone;

            s.spawn(move || {
                let _guard = ReaderGuard(&queue_ref);
                let progress = ProgressCtx {
                    app,
                    total,
                    total_bytes,
                    total_work,
                    worker_count,
                    started_at,
                    completed: &completed_ref,
                    bytes_processed: &bytes_ref,
                    work_completed: &work_ref,
                    last_emit_ms: &last_emit_ref,
                };

                let file = match File::open(&tgz_path) {
                    Ok(f) => f,
                    Err(e) => {
                        errors_ref.lock().unwrap().push(ProcessErrorItem {
                            file: tgz_path.to_string_lossy().into_owned(),
                            reason: format!("Cannot open TGZ: {}", e),
                        });
                        return;
                    }
                };
                let reader = BufReader::with_capacity(IO_BUF_CAPACITY, file);
                let gz = GzDecoder::new(reader);
                let mut archive = TarArchive::new(gz);
                let Ok(entries) = archive.entries() else {
                    return;
                };

                let mut remaining = plan.len();
                for (entry_index, entry_res) in entries.enumerate() {
                    if EXPORT_CANCELLED.load(Ordering::Relaxed) || remaining == 0 {
                        break;
                    }
                    let Ok(mut tar_entry) = entry_res else {
                        continue;
                    };
                    let Some(&job_idx) = plan.get(&entry_index) else {
                        continue;
                    };
                    remaining -= 1;

                    let job = &jobs_ref[job_idx];
                    let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());
                    let entry_size = tar_entry.size();

                    let stream_res = archive::stream_tar_entry_with_header(
                        &mut tar_entry,
                        entry_size,
                        EXIF_HEADER_READ_BYTES,
                        |header| {
                            let ext_override = if dec_ref.fix_wrong_extensions {
                                archive::detect_wrong_extension(&job.entry.logical_path, header)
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

                            if needs_exif && !smart_skip {
                                if !queue_ref.push(TgzPostTask {
                                    job_idx,
                                    dest,
                                    header,
                                }) {
                                    break;
                                }
                            } else {
                                if smart_skip {
                                    if let Some(t) = ts {
                                        apply_os_file_times(&dest, t);
                                    }
                                    meta_ref.fetch_add(1, Ordering::Relaxed);
                                }
                                let links_added = materialize_album_links(
                                    &dest,
                                    &job.album_links,
                                    out_ref,
                                    dec_ref,
                                    &reserved_ref,
                                    &created_dirs_ref,
                                    &hardlinks_ref,
                                );
                                if let Some(cw) = ckpt_ref.as_deref() {
                                    cw.record(
                                        &job.checkpoint_key,
                                        out_ref,
                                        &dest,
                                        smart_skip,
                                        links_added,
                                    );
                                }
                                progress.record(job.entry.size, &job.file_name);
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                            if dec_ref.skip_corrupted {
                                skipped_ref.fetch_add(1, Ordering::Relaxed);
                            } else {
                                errors_ref.lock().unwrap().push(ProcessErrorItem {
                                    file: job.file_name.clone(),
                                    reason: "Unreadable or corrupted TGZ entry".into(),
                                });
                            }
                            progress.record(job.entry.size, &job.file_name);
                        }
                        Err(e) => {
                            errors_ref.lock().unwrap().push(ProcessErrorItem {
                                file: job.file_name.clone(),
                                reason: format!("Export failed: {}", e),
                            });
                            progress.record(job.entry.size, &job.file_name);
                        }
                    }
                }
            });
        }

        // ExifWorker pool for Disk/ZIP jobs + extracted TGZ metadata writes
        for _ in 0..worker_count {
            let jobs_ref = Arc::clone(&jobs_arc);
            let dz_ref = Arc::clone(&dz_arc);
            let next_dz_ref = Arc::clone(&next_dz_idx);
            let queue_ref = Arc::clone(&tgz_queue);
            let completed_ref = Arc::clone(&completed);
            let bytes_ref = Arc::clone(&bytes_processed);
            let work_ref = Arc::clone(&work_completed);
            let last_emit_ref = Arc::clone(&last_emit_ms);
            let exported_ref = Arc::clone(&exported_count);
            let meta_ref = Arc::clone(&metadata_written);
            let skipped_ref = Arc::clone(&skipped_count);
            let hardlinks_ref = Arc::clone(&hardlinks_created);
            let errors_ref = Arc::clone(&errors);
            let reserved_ref = Arc::clone(&reserved_dests);
            let created_dirs_ref = Arc::clone(&created_dirs);
            let ckpt_ref = checkpoint_writer.clone();
            let out_ref = &out_root_buf;
            let dec_ref = &decisions_clone;

            s.spawn(move || {
                let mut exif_worker = ExifWorker::spawn(Some(app));
                let mut zip_cache = ZipCache::new();
                let progress = ProgressCtx {
                    app,
                    total,
                    total_bytes,
                    total_work,
                    worker_count,
                    started_at,
                    completed: &completed_ref,
                    bytes_processed: &bytes_ref,
                    work_completed: &work_ref,
                    last_emit_ms: &last_emit_ref,
                };

                loop {
                    if EXPORT_CANCELLED.load(Ordering::Relaxed) {
                        break;
                    }

                    if let Some(task) = queue_ref.try_pop() {
                        let job = &jobs_ref[task.job_idx];
                        let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());
                        let wrote = match (&job.metadata, exif_worker.as_mut()) {
                            (Some(meta), Some(worker)) => {
                                worker.write_metadata_in_place(&task.dest, meta, dec_ref)
                            }
                            _ => false,
                        };
                        if wrote {
                            #[cfg(target_os = "macos")]
                            if let Some(t) = ts {
                                apply_os_file_times(&task.dest, t);
                            }
                            meta_ref.fetch_add(1, Ordering::Relaxed);
                        } else if let Some(t) = ts {
                            apply_os_file_times(&task.dest, t);
                        }
                        let _ = task.header;
                        let links_added = materialize_album_links(
                            &task.dest,
                            &job.album_links,
                            out_ref,
                            dec_ref,
                            &reserved_ref,
                            &created_dirs_ref,
                            &hardlinks_ref,
                        );
                        if let Some(cw) = ckpt_ref.as_deref() {
                            cw.record(
                                &job.checkpoint_key,
                                out_ref,
                                &task.dest,
                                wrote,
                                links_added,
                            );
                        }
                        progress.record(job.entry.size, &job.file_name);
                        continue;
                    }

                    let dz_pos = next_dz_ref.fetch_add(1, Ordering::Relaxed);
                    if dz_pos < dz_ref.len() {
                        let job = &jobs_ref[dz_ref[dz_pos]];
                        let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());

                        match &job.entry.source {
                            EntrySource::Disk(src_path) => {
                                match job.entry.read_prefix(EXIF_HEADER_READ_BYTES, &mut zip_cache)
                                {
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

                                        if let Err(e) = ensure_parent_dir(&dest, &created_dirs_ref)
                                        {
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
                                                .map(|m| {
                                                    m.can_skip_exiftool(&dest, &header, dec_ref)
                                                })
                                                .unwrap_or(false);

                                            let mut copied_via_exiftool = false;
                                            if needs_exif && !smart_skip && ext_override.is_none() {
                                                if let (Some(meta), Some(worker)) =
                                                    (&job.metadata, exif_worker.as_mut())
                                                {
                                                    if worker.write_metadata_to_output(
                                                        src_path, &dest, meta, dec_ref,
                                                    ) {
                                                        #[cfg(target_os = "macos")]
                                                        if let Some(t) = ts {
                                                            apply_os_file_times(&dest, t);
                                                        }
                                                        copied_via_exiftool = true;
                                                        exported_ref
                                                            .fetch_add(1, Ordering::Relaxed);
                                                        meta_ref.fetch_add(1, Ordering::Relaxed);
                                                    }
                                                }
                                            }

                                            if copied_via_exiftool {
                                                let links_added = materialize_album_links(
                                                    &dest,
                                                    &job.album_links,
                                                    out_ref,
                                                    dec_ref,
                                                    &reserved_ref,
                                                    &created_dirs_ref,
                                                    &hardlinks_ref,
                                                );
                                                if let Some(cw) = ckpt_ref.as_deref() {
                                                    cw.record(
                                                        &job.checkpoint_key,
                                                        out_ref,
                                                        &dest,
                                                        true,
                                                        links_added,
                                                    );
                                                }
                                            } else if let Err(e) = fs::copy(src_path, &dest) {
                                                errors_ref.lock().unwrap().push(ProcessErrorItem {
                                                    file: job.file_name.clone(),
                                                    reason: format!("Export failed: {}", e),
                                                });
                                            } else {
                                                exported_ref.fetch_add(1, Ordering::Relaxed);
                                                let mut wrote_meta = false;

                                                if smart_skip {
                                                    if let Some(t) = ts {
                                                        apply_os_file_times(&dest, t);
                                                    }
                                                    meta_ref.fetch_add(1, Ordering::Relaxed);
                                                    wrote_meta = true;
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
                                                        #[cfg(target_os = "macos")]
                                                        if let Some(t) = ts {
                                                            apply_os_file_times(&dest, t);
                                                        }
                                                        meta_ref.fetch_add(1, Ordering::Relaxed);
                                                        wrote_meta = true;
                                                    } else if let Some(t) = ts {
                                                        apply_os_file_times(&dest, t);
                                                    }
                                                } else if let Some(t) = ts {
                                                    apply_os_file_times(&dest, t);
                                                }

                                                let links_added = materialize_album_links(
                                                    &dest,
                                                    &job.album_links,
                                                    out_ref,
                                                    dec_ref,
                                                    &reserved_ref,
                                                    &created_dirs_ref,
                                                    &hardlinks_ref,
                                                );
                                                if let Some(cw) = ckpt_ref.as_deref() {
                                                    cw.record(
                                                        &job.checkpoint_key,
                                                        out_ref,
                                                        &dest,
                                                        wrote_meta,
                                                        links_added,
                                                    );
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
                                        let mut wrote_meta = false;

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
                                            if let Some(t) = ts {
                                                apply_os_file_times(&dest, t);
                                            }
                                            meta_ref.fetch_add(1, Ordering::Relaxed);
                                            wrote_meta = true;
                                        } else if needs_exif {
                                            let wrote = match (&job.metadata, exif_worker.as_mut())
                                            {
                                                (Some(meta), Some(worker)) => worker
                                                    .write_metadata_in_place(&dest, meta, dec_ref),
                                                _ => false,
                                            };
                                            if wrote {
                                                #[cfg(target_os = "macos")]
                                                if let Some(t) = ts {
                                                    apply_os_file_times(&dest, t);
                                                }
                                                meta_ref.fetch_add(1, Ordering::Relaxed);
                                                wrote_meta = true;
                                            } else if let Some(t) = ts {
                                                apply_os_file_times(&dest, t);
                                            }
                                        }

                                        let links_added = materialize_album_links(
                                            &dest,
                                            &job.album_links,
                                            out_ref,
                                            dec_ref,
                                            &reserved_ref,
                                            &created_dirs_ref,
                                            &hardlinks_ref,
                                        );
                                        if let Some(cw) = ckpt_ref.as_deref() {
                                            cw.record(
                                                &job.checkpoint_key,
                                                out_ref,
                                                &dest,
                                                wrote_meta,
                                                links_added,
                                            );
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
                            EntrySource::Tgz { .. } => {}
                        }

                        progress.record(job.entry.size, &job.file_name);
                        continue;
                    }

                    if let Some(task) = queue_ref.wait_pop_or_done() {
                        let job = &jobs_ref[task.job_idx];
                        let ts = job.metadata.as_ref().and_then(|m| m.timestamp.as_ref());
                        let wrote = match (&job.metadata, exif_worker.as_mut()) {
                            (Some(meta), Some(worker)) => {
                                worker.write_metadata_in_place(&task.dest, meta, dec_ref)
                            }
                            _ => false,
                        };
                        if wrote {
                            #[cfg(target_os = "macos")]
                            if let Some(t) = ts {
                                apply_os_file_times(&task.dest, t);
                            }
                            meta_ref.fetch_add(1, Ordering::Relaxed);
                        } else if let Some(t) = ts {
                            apply_os_file_times(&task.dest, t);
                        }
                        let _ = task.header;
                        let links_added = materialize_album_links(
                            &task.dest,
                            &job.album_links,
                            out_ref,
                            dec_ref,
                            &reserved_ref,
                            &created_dirs_ref,
                            &hardlinks_ref,
                        );
                        if let Some(cw) = ckpt_ref.as_deref() {
                            cw.record(
                                &job.checkpoint_key,
                                out_ref,
                                &task.dest,
                                wrote,
                                links_added,
                            );
                        }
                        progress.record(job.entry.size, &job.file_name);
                    } else {
                        break;
                    }
                }

                if let Some(worker) = exif_worker {
                    worker.shutdown();
                }
            });
        }
    });

    // Flush & sync checkpoint durability before releasing handle (required on Windows before deletion)
    if let Some(cw) = checkpoint_writer.as_deref() {
        cw.flush_and_sync();
    }
    drop(checkpoint_writer);

    let was_cancelled = EXPORT_CANCELLED.load(Ordering::Relaxed);
    let final_errors = match Arc::try_unwrap(errors) {
        Ok(m) => m.into_inner().unwrap_or_default(),
        Err(arc) => arc.lock().unwrap().clone(),
    };

    if !was_cancelled && final_errors.is_empty() {
        checkpoint::remove_checkpoint(out_root);
    }

    Ok(ProcessReport {
        output_path: output_path.to_string(),
        exported_count: exported_count.load(Ordering::Relaxed),
        metadata_written: metadata_written.load(Ordering::Relaxed),
        skipped_count: skipped_count.load(Ordering::Relaxed),
        hardlinks_created: hardlinks_created.load(Ordering::Relaxed),
        resumed_count: resumed_count.load(Ordering::Relaxed),
        cancelled: was_cancelled,
        errors: final_errors,
    })
}