use crate::archive;
use crate::timezone::ResolvedTimestamp;
use std::ffi::OsString;
use std::fs::{self, FileTimes, OpenOptions};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use sysinfo::{DiskKind, Disks};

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

#[cfg(not(windows))]
fn resolve_existing_canonical(target: &Path) -> PathBuf {
    for ancestor in target.ancestors() {
        if ancestor.exists() {
            return fs::canonicalize(ancestor).unwrap_or_else(|_| ancestor.to_path_buf());
        }
    }
    target.to_path_buf()
}

pub(crate) fn find_best_mount_disk<'a>(
    disks: &'a Disks,
    target: &Path,
) -> Option<&'a sysinfo::Disk> {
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

/// Returns available free bytes for `target`, supporting local drives, mapped network
/// drives (`X:\`), and UNC shares (`\\SERVER\share\`) on Windows via `GetDiskFreeSpaceExW`.
/// Returns `None` if free space cannot be determined (never misreports `0` bytes).
pub(crate) fn available_space_for_path(target: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                lp_directory_name: *const u16,
                lp_free_bytes_available_to_caller: *mut u64,
                lp_total_number_of_bytes: *mut u64,
                lp_total_number_of_free_bytes: *mut u64,
            ) -> i32;
        }

        // Walk up to the deepest existing ancestor so not-yet-created folders still resolve.
        let query_path = target.ancestors().find(|p| p.exists()).unwrap_or(target);

        let mut wide: Vec<u16> = query_path.as_os_str().encode_wide().collect();
        wide.push(0);

        let mut free_bytes: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_bytes,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            return Some(free_bytes);
        }

        // Fallback to sysinfo for local mounts if Win32 returned an error
        let disks = Disks::new_with_refreshed_list().ok()?;
        find_best_mount_disk(&disks, target).map(|d| d.available_space())
    }

    #[cfg(not(windows))]
    {
        let disks = Disks::new_with_refreshed_list().ok()?;
        find_best_mount_disk(&disks, target).map(|d| d.available_space())
    }
}

fn detect_disk_kind_for_path(disks: &Disks, target: &Path) -> DiskKind {
    find_best_mount_disk(disks, target)
        .map(|d| d.kind())
        .unwrap_or(DiskKind::Unknown(-1))
}

pub(crate) fn is_hdd_involved(source_paths: &[String], output_path: &Path) -> bool {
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
