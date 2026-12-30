#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::archive;
use crate::models::ReviewDecisions;
use crate::processor::cancel::CancelToken;
use crate::processor::metadata::ParsedMetadata;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tauri::AppHandle;
#[cfg(target_os = "macos")]
use tauri::Manager;

const QUICKTIME_VIDEO_EXTS: &[&str] = &["mp4", "mov", "m4v", "3gp"];
const MAX_STDERR_LINES: usize = 8;
const EXIFTOOL_CMD_TIMEOUT: Duration = Duration::from_secs(60);
const EXIFTOOL_POLL_SLICE: Duration = Duration::from_millis(200);

fn is_quicktime_video(path: &Path) -> bool {
    archive::is_ext(path, QUICKTIME_VIDEO_EXTS)
}

/// Verifies that no argument sent to ExifTool's `-@ -` newline-delimited stdin stream
/// contains CR, LF, or NUL characters that could split or inject argument boundaries.
pub fn validate_exiftool_args(args: &[String]) -> bool {
    args.iter()
        .all(|arg| !arg.chars().any(|c| matches!(c, '\r' | '\n' | '\0')))
}

pub(crate) fn resolve_resource_dir(app: Option<&AppHandle>) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        app.and_then(|h| h.path().resource_dir().ok())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        None
    }
}

#[cfg(target_os = "macos")]
enum ExifToolInvocation {
    PerlScript(PathBuf),
    Binary(PathBuf),
}

#[cfg(target_os = "macos")]
fn resolve_macos_exiftool(resource_dir: Option<&Path>) -> ExifToolInvocation {
    if let Some(res_dir) = resource_dir {
        for rel in ["resources/exiftool/exiftool", "exiftool/exiftool"] {
            let candidate = res_dir.join(rel);
            if candidate.is_file() {
                return ExifToolInvocation::PerlScript(candidate);
            }
        }
    }

    if let Ok(exe_path) = std::env::current_exe()
        && let Some(dir) = exe_path.parent()
    {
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

    #[cfg(debug_assertions)]
    {
        let dev_bundled = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("exiftool")
            .join("exiftool");
        if dev_bundled.is_file() {
            return ExifToolInvocation::PerlScript(dev_bundled);
        }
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

pub(crate) fn exiftool_command(resource_dir: Option<&Path>) -> Command {
    #[cfg(target_os = "windows")]
    {
        let _ = resource_dir;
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
            .or_else(|| {
                #[cfg(debug_assertions)]
                {
                    let dev_bundled = Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("resources")
                        .join("exiftool.exe");
                    if dev_bundled.is_file() {
                        return Some(dev_bundled);
                    }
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
        match resolve_macos_exiftool(resource_dir) {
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
        let _ = resource_dir;
        let path = ["/usr/bin/exiftool", "/usr/local/bin/exiftool"]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("exiftool"));
        Command::new(path)
    }
}

pub(crate) fn is_exiftool_available(resource_dir: Option<&Path>) -> bool {
    exiftool_command(resource_dir)
        .arg("-ver")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MetadataWriteOutcome {
    Written,
    AlreadyCorrect,
    Failed(String),
}

enum ExecOutcome {
    Updated,
    Unchanged,
    Error(String),
    TimedOut,
    Cancelled,
    ProcessDied,
}

pub(crate) struct ExifWorker {
    resource_dir: Option<PathBuf>,
    child: Child,
    stdin: ChildStdin,
    stdout_rx: Receiver<String>,
    stdout_thread: Option<JoinHandle<()>>,
    stderr_lines: Arc<Mutex<Vec<String>>>,
    stderr_thread: Option<JoinHandle<()>>,
}

impl ExifWorker {
    pub(crate) fn spawn(resource_dir: Option<PathBuf>) -> Option<Self> {
        let mut child = exiftool_command(resource_dir.as_deref())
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
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;

        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let stderr = child.stderr.take()?;

        let (tx, stdout_rx) = mpsc::channel::<String>();
        let stdout_thread = thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                if tx.send(line.clone()).is_err() {
                    break;
                }
                line.clear();
            }
        });

        let stderr_lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let stderr_buf = Arc::clone(&stderr_lines);
        let stderr_thread = thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let trimmed = line.trim().to_string();
                if !trimmed.is_empty()
                    && let Ok(mut guard) = stderr_buf.lock()
                {
                    if guard.len() >= MAX_STDERR_LINES {
                        guard.remove(0);
                    }
                    guard.push(trimmed);
                }
                line.clear();
            }
        });

        Some(Self {
            resource_dir,
            child,
            stdin,
            stdout_rx,
            stdout_thread: Some(stdout_thread),
            stderr_lines,
            stderr_thread: Some(stderr_thread),
        })
    }

    fn take_stderr_summary(&self) -> String {
        if let Ok(mut guard) = self.stderr_lines.lock()
            && !guard.is_empty()
        {
            let joined = guard.join(" | ");
            guard.clear();
            return joined;
        }
        thread::sleep(Duration::from_millis(5));
        if let Ok(mut guard) = self.stderr_lines.lock() {
            let joined = guard.join(" | ");
            guard.clear();
            return joined;
        }
        String::new()
    }

    fn clear_stderr(&self) {
        if let Ok(mut guard) = self.stderr_lines.lock() {
            guard.clear();
        }
    }

    fn kill_and_join(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.stdout_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }

    fn respawn(&mut self) -> bool {
        self.kill_and_join();
        if let Some(fresh) = Self::spawn(self.resource_dir.clone()) {
            *self = fresh;
            true
        } else {
            false
        }
    }

    /// Reads lines until `{ready}` with a hard deadline and periodic cancellation checks.
    fn read_until_ready(&mut self, cancel: &CancelToken) -> Result<Vec<String>, ExecOutcome> {
        let deadline = Instant::now() + EXIFTOOL_CMD_TIMEOUT;
        let mut lines = Vec::new();

        loop {
            if cancel.is_cancelled() {
                self.kill_and_join();
                return Err(ExecOutcome::Cancelled);
            }
            let now = Instant::now();
            if now >= deadline {
                self.kill_and_join();
                return Err(ExecOutcome::TimedOut);
            }
            let wait = (deadline - now).min(EXIFTOOL_POLL_SLICE);
            match self.stdout_rx.recv_timeout(wait) {
                Ok(line) => {
                    let trimmed = line.trim().to_string();
                    if trimmed == "{ready}" {
                        return Ok(lines);
                    }
                    lines.push(trimmed);
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(ExecOutcome::ProcessDied),
            }
        }
    }

    /// Queries whether `path` already carries a valid embedded capture date
    /// (used for fallback-only rules so videos and >64 KB photo EXIF are never clobbered).
    pub(crate) fn has_embedded_date(&mut self, path: &Path, cancel: &CancelToken) -> bool {
        if archive::has_unsafe_path_chars(path) {
            return false;
        }
        let args = vec![
            "-s3".to_string(),
            "-DateTimeOriginal".to_string(),
            "-CreateDate".to_string(),
            "-QuickTime:CreateDate".to_string(),
            path.to_string_lossy().into_owned(),
            "-execute".to_string(),
        ];
        if !validate_exiftool_args(&args) {
            return false;
        }

        for attempt in 0..2 {
            self.clear_stderr();
            let mut write_ok = true;
            for arg in &args {
                if writeln!(self.stdin, "{}", arg).is_err() {
                    write_ok = false;
                    break;
                }
            }
            if !write_ok || self.stdin.flush().is_err() {
                if attempt == 0 && self.respawn() {
                    continue;
                }
                return false;
            }

            match self.read_until_ready(cancel) {
                Ok(lines) => {
                    return lines.iter().any(|l| {
                        let s = l.trim();
                        !s.is_empty()
                            && !s.starts_with("0000")
                            && !s.starts_with("1970:01:01")
                            && !s.starts_with("1970-01-01")
                            && (s.starts_with("19") || s.starts_with("20"))
                    });
                }
                Err(ExecOutcome::ProcessDied | ExecOutcome::TimedOut) => {
                    if attempt == 0 && self.respawn() {
                        continue;
                    }
                    return false;
                }
                Err(_) => return false,
            }
        }
        false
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

    fn execute_once(&mut self, args: &[String], cancel: &CancelToken) -> ExecOutcome {
        self.clear_stderr();
        for arg in args {
            if writeln!(self.stdin, "{}", arg).is_err() {
                return ExecOutcome::ProcessDied;
            }
        }
        if self.stdin.flush().is_err() {
            return ExecOutcome::ProcessDied;
        }

        let lines = match self.read_until_ready(cancel) {
            Ok(l) => l,
            Err(outcome) => return outcome,
        };

        let mut updated = false;
        let mut unchanged = false;
        let mut had_error = false;

        for trimmed in lines {
            if trimmed.contains("1 image files updated")
                || trimmed.contains("1 image files created")
            {
                updated = true;
            } else if trimmed.contains("1 image files unchanged") {
                unchanged = true;
            } else if trimmed.contains("weren't updated due to errors")
                || trimmed.contains("weren't created due to errors")
                || trimmed.contains("0 image files updated")
                || trimmed.contains("0 image files created")
            {
                had_error = true;
            }
        }

        if updated {
            return ExecOutcome::Updated;
        }
        if unchanged && !had_error {
            return ExecOutcome::Unchanged;
        }
        let stderr_msg = self.take_stderr_summary();
        let reason = if !stderr_msg.is_empty() {
            format!("ExifTool failed: {}", stderr_msg)
        } else {
            "ExifTool could not write metadata to this file".to_string()
        };
        ExecOutcome::Error(reason)
    }

    fn execute_args(&mut self, args: &[String], cancel: &CancelToken) -> MetadataWriteOutcome {
        if !validate_exiftool_args(args) {
            return MetadataWriteOutcome::Failed(
                "Unsafe control characters in ExifTool arguments".into(),
            );
        }
        match self.execute_once(args, cancel) {
            ExecOutcome::Updated => MetadataWriteOutcome::Written,
            ExecOutcome::Unchanged => MetadataWriteOutcome::AlreadyCorrect,
            ExecOutcome::Error(msg) => MetadataWriteOutcome::Failed(msg),
            ExecOutcome::Cancelled => MetadataWriteOutcome::Failed("Export cancelled".into()),
            ExecOutcome::TimedOut => {
                let _ = self.respawn();
                MetadataWriteOutcome::Failed("ExifTool timed out after 60s on this file".into())
            }
            ExecOutcome::ProcessDied => {
                if self.respawn() {
                    match self.execute_once(args, cancel) {
                        ExecOutcome::Updated => MetadataWriteOutcome::Written,
                        ExecOutcome::Unchanged => MetadataWriteOutcome::AlreadyCorrect,
                        ExecOutcome::Error(msg) => MetadataWriteOutcome::Failed(msg),
                        ExecOutcome::Cancelled => {
                            MetadataWriteOutcome::Failed("Export cancelled".into())
                        }
                        ExecOutcome::TimedOut => {
                            MetadataWriteOutcome::Failed("ExifTool timed out after respawn".into())
                        }
                        ExecOutcome::ProcessDied => MetadataWriteOutcome::Failed(
                            "ExifTool worker crashed repeatedly".into(),
                        ),
                    }
                } else {
                    MetadataWriteOutcome::Failed(
                        "ExifTool worker exited and could not be respawned".into(),
                    )
                }
            }
        }
    }

    /// Writes metadata directly from `src` to a same-directory `.ts-part-*` staging file
    /// via `exiftool -o`, then atomically renames to `dest` (removing the staging file on error).
    pub(crate) fn write_metadata_to_output(
        &mut self,
        src: &Path,
        dest: &Path,
        meta: &ParsedMetadata,
        decisions: &ReviewDecisions,
        cancel: &CancelToken,
    ) -> MetadataWriteOutcome {
        if archive::has_unsafe_path_chars(src) || archive::has_unsafe_path_chars(dest) {
            return MetadataWriteOutcome::Failed("Unsafe characters in file path".into());
        }
        let mut args = Self::build_tag_args(dest, meta, decisions);
        if args.is_empty() {
            return MetadataWriteOutcome::AlreadyCorrect;
        }

        let part = archive::temp_part_path(dest);
        let _ = fs::remove_file(&part);

        args.push("-m".to_string());
        args.push("-o".to_string());
        args.push(part.to_string_lossy().into_owned());
        args.push(src.to_string_lossy().into_owned());
        args.push("-execute".to_string());

        let outcome = self.execute_args(&args, cancel);
        match outcome {
            MetadataWriteOutcome::Written | MetadataWriteOutcome::AlreadyCorrect => {
                if part.exists() {
                    if let Err(err) = fs::rename(&part, dest) {
                        let _ = fs::remove_file(&part);
                        return MetadataWriteOutcome::Failed(format!(
                            "Could not finalize ExifTool output: {}",
                            err
                        ));
                    }
                    outcome
                } else {
                    MetadataWriteOutcome::Failed(
                        "ExifTool reported success but did not create destination file".into(),
                    )
                }
            }
            MetadataWriteOutcome::Failed(msg) => {
                let _ = fs::remove_file(&part);
                MetadataWriteOutcome::Failed(msg)
            }
        }
    }

    pub(crate) fn write_metadata_in_place(
        &mut self,
        dest: &Path,
        meta: &ParsedMetadata,
        decisions: &ReviewDecisions,
        cancel: &CancelToken,
    ) -> MetadataWriteOutcome {
        if archive::has_unsafe_path_chars(dest) {
            return MetadataWriteOutcome::Failed("Unsafe characters in file path".into());
        }
        let mut args = Self::build_tag_args(dest, meta, decisions);
        if args.is_empty() {
            return MetadataWriteOutcome::AlreadyCorrect;
        }

        // Remove any stale `_exiftool_tmp` file left behind by a previously killed ExifTool run
        let mut tmp_os = dest.as_os_str().to_os_string();
        tmp_os.push("_exiftool_tmp");
        let _ = fs::remove_file(PathBuf::from(tmp_os));

        args.push("-m".to_string());
        args.push("-overwrite_original".to_string());
        args.push(dest.to_string_lossy().into_owned());
        args.push("-execute".to_string());

        self.execute_args(&args, cancel)
    }

    pub(crate) fn shutdown(mut self) {
        let _ = writeln!(self.stdin, "-stay_open\nFalse");
        let _ = self.stdin.flush();
        drop(self.stdin);
        let _ = self.child.wait();
        if let Some(handle) = self.stdout_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }
}
