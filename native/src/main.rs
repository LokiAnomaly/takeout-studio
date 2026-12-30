// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Loki Δ∇∆ (LokiAnomaly)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(dead_code)]
// The engine is compiled straight from the Tauri crate, unchanged.
#[path = "../../src-tauri/src/archive.rs"] mod archive;
#[path = "../../src-tauri/src/dates.rs"] mod dates;
#[path = "../../src-tauri/src/checkpoint.rs"] mod checkpoint;
#[allow(unused_imports)] // Some re-exports are only used by the Tauri front end.
#[path = "../../src-tauri/src/processor/mod.rs"] mod processor;
#[path = "../../src-tauri/src/dedup.rs"] mod dedup;
#[path = "../../src-tauri/src/matcher.rs"] mod matcher;
#[path = "../../src-tauri/src/models.rs"] mod models;
#[path = "../../src-tauri/src/scanner.rs"] mod scanner;
#[path = "../../src-tauri/src/timezone.rs"] mod timezone;

slint::include_modules!();

mod update;

use processor::CancelToken;
use slint::Model;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
use processor::ProgressSink;
use std::{cell::RefCell, rc::Rc};
use std::sync::atomic::{AtomicU64, Ordering};

/// Content size of the last scan, which the destination needs room for.
static SOURCE_BYTES: AtomicU64 = AtomicU64::new(0);

struct UiSink(slint::Weak<App>);
impl ProgressSink for UiSink {
    fn emit(&self, p: models::ProcessProgress) {
        let _ = self.0.upgrade_in_event_loop(move |app| {
            app.set_progress((p.percent / 100.0) as f32);
            let mut speed = format!("{:.1} files/s, {:.1} MB/s", p.files_per_sec, p.mb_per_sec);
            speed.push_str(&match p.eta_seconds {
                Some(s) => format!(", {} remaining", duration(s)),
                None => ", estimating time remaining…".into(),
            });
            if p.total_bytes > 0 {
                speed = format!("{} of {}, {speed}", human(p.bytes_processed), human(p.total_bytes));
            }
            app.set_speed_text(speed.into());
            app.set_progress_text(format!("{}: {} of {}  {}", p.stage, p.current, p.total, p.current_file).into());
        });
    }
}

/// Unpacks the embedded ExifTool once and puts it on PATH, where the engine looks for it.
#[cfg(windows)]
fn setup_exiftool() -> std::io::Result<()> {
    static FILES: include_dir::Dir = include_dir::include_dir!("$CARGO_MANIFEST_DIR/../src-tauri/resources");
    let Some(base) = std::env::var_os("LOCALAPPDATA") else { return Ok(()) };
    let dir = std::path::PathBuf::from(base).join("TakeoutStudioNative").join(env!("CARGO_PKG_VERSION"));
    let marker = dir.join(".complete");
    if !marker.exists() {
        std::fs::create_dir_all(&dir)?;
        FILES.extract(&dir)?;
        std::fs::write(marker, "")?;
    }
    let mut paths = vec![dir];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    if let Ok(joined) = std::env::join_paths(paths) {
        // Safe: runs before any other thread starts.
        unsafe { std::env::set_var("PATH", joined) };
    }
    Ok(())
}

/// The choice at a dropdown's index, clamped to the ones that exist.
fn pick<T: Copy>(i: i32, choices: &[T]) -> T {
    choices[(i.max(0) as usize).min(choices.len() - 1)]
}

fn decisions(app: &App) -> models::ReviewDecisions {
    use models::{AlbumMode, AmbiguousRule, DuplicateRule, MissingDateRule, OutputMode, SuspiciousDateRule, TimezoneMode};
    // A struct literal, so a wrong or missing field fails the build instead of crashing.
    models::ReviewDecisions {
        missing_date_rule: pick(app.get_missing_rule(), &[MissingDateRule::ParseFilename, MissingDateRule::UseFolderYear, MissingDateRule::Skip, MissingDateRule::KeepAsIs]),
        duplicate_rule: pick(app.get_duplicate_rule(), &[DuplicateRule::KeepFirst, DuplicateRule::KeepAll]),
        ambiguous_rule: pick(app.get_ambiguous_rule(), &[AmbiguousRule::Skip, AmbiguousRule::UseFirstMatch]),
        output_mode: pick(app.get_output_mode(), &[OutputMode::Preserve, OutputMode::YearMonth, OutputMode::Flat]),
        album_mode: pick(app.get_album_mode(), &[AlbumMode::KeepSeparate, AlbumMode::Hardlink, AlbumMode::Merge, AlbumMode::SkipAlbums]),
        skip_trash: app.get_skip_trash(),
        write_favorites: app.get_favorites(),
        write_people_tags: app.get_people(),
        fix_wrong_extensions: app.get_fix_extensions(),
        skip_corrupted: app.get_skip_corrupted(),
        suspicious_date_rule: pick(app.get_suspicious_rule(), &[SuspiciousDateRule::KeepAsIs, SuspiciousDateRule::FallbackFilename, SuspiciousDateRule::WriteAnyway]),
        timezone_mode: pick(app.get_timezone_mode(), &[TimezoneMode::GpsThenLocal, TimezoneMode::Local, TimezoneMode::Utc]),
    }
}

fn main() -> Result<(), slint::PlatformError> {
    // As in the original app: leave a log behind if the app crashes.
    std::panic::set_hook(Box::new(|info| {
        let trace = std::backtrace::Backtrace::force_capture();
        let log = std::env::temp_dir().join("takeout-studio-panic.log");
        let _ = std::fs::write(log, format!("PANIC: {info}\n\nBacktrace:\n{trace}\n"));
    }));
    // Windows threads default to a 1 MB stack, which large ZIP and EXIF jobs can overflow.
    let _ = rayon::ThreadPoolBuilder::new().stack_size(8 * 1024 * 1024).build_global();
    #[cfg(windows)]
    let exiftool_error = setup_exiftool().err();
    // OpenGL keeps the window's alpha channel, which Mica needs.
    slint::BackendSelector::new().renderer_name("skia-opengl".into()).select()?;
    let app = App::new()?;
    app.set_version(env!("CARGO_PKG_VERSION").into());
    app.on_open_project(|| {
        let _ = std::process::Command::new("explorer").arg("https://github.com/LokiAnomaly/takeout-studio").spawn();
    });
    #[cfg(windows)]
    if let Some(e) = exiftool_error {
        app.set_export_note(format!("Could not unpack ExifTool: {e}").into());
    }
    let weak = app.as_weak();
    app.on_check_for_updates(move || {
        if let Some(app) = weak.upgrade() {
            check_for_updates(&app);
        }
    });
    app.on_open_releases(|| {
        let _ = std::process::Command::new("explorer").arg(update::RELEASES).spawn();
    });
    let sources = Rc::new(RefCell::new(Vec::<String>::new()));
    let cancel = Rc::new(RefCell::new(CancelToken::new()));

    let (weak, src) = (app.as_weak(), sources.clone());
    app.on_pick_folder(move || {
        if let (Some(app), Some(dirs)) = (weak.upgrade(), rfd::FileDialog::new().pick_folders()) {
            add_sources(&app, &src, dirs);
        }
    });
    let (weak, src) = (app.as_weak(), sources.clone());
    app.on_pick_archives(move || {
        let dialog = rfd::FileDialog::new().add_filter("Takeout archives", &["zip", "tgz", "gz"]);
        if let (Some(app), Some(files)) = (weak.upgrade(), dialog.pick_files()) {
            add_sources(&app, &src, files);
        }
    });
    let (weak, src) = (app.as_weak(), sources.clone());
    app.on_remove_source(move |i| {
        let Some(app) = weak.upgrade() else { return };
        if (i as usize) < src.borrow().len() {
            src.borrow_mut().remove(i as usize);
            sources_changed(&app, &src.borrow());
        }
    });
    let (weak, src) = (app.as_weak(), sources.clone());
    app.on_clear_sources(move || {
        let Some(app) = weak.upgrade() else { return };
        src.borrow_mut().clear();
        sources_changed(&app, &[]);
    });
    // Windows reports one event per dropped item, so collect them before scanning once.
    let (weak, src) = (app.as_weak(), sources.clone());
    let dropped = Rc::new(RefCell::new(Vec::new()));
    let drop_timer = slint::Timer::default();
    app.window().on_winit_window_event(move |_, event| {
        if let WindowEvent::DroppedFile(path) = event {
            dropped.borrow_mut().push(path.clone());
            let (weak, src, dropped) = (weak.clone(), src.clone(), dropped.clone());
            drop_timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(100), move || {
                let paths = std::mem::take(&mut *dropped.borrow_mut());
                let Some(app) = weak.upgrade() else { return };
                if !app.get_busy() && !app.get_exporting() {
                    add_sources(&app, &src, paths);
                }
            });
        }
        EventResult::Propagate
    });
    let (weak, src) = (app.as_weak(), sources.clone());
    app.on_pick_output(move || {
        let Some(app) = weak.upgrade() else { return };
        let Some(dir) = rfd::FileDialog::new().pick_folder() else { return };
        app.set_output(dir.display().to_string().into());
        preflight(&app, &src.borrow());
    });
    let (weak, src) = (app.as_weak(), sources.clone());
    app.on_settings_changed(move || {
        let Some(app) = weak.upgrade() else { return };
        if !app.get_output().is_empty() {
            preflight(&app, &src.borrow());
        }
    });
    let last = Rc::new(RefCell::new(None::<Job>));
    let (weak, src, token, job) = (app.as_weak(), sources.clone(), cancel.clone(), last.clone());
    app.on_start_export(move || {
        let Some(app) = weak.upgrade() else { return };
        let new = Job { paths: src.borrow().clone(), out: app.get_output().to_string(), decisions: decisions(&app) };
        *job.borrow_mut() = Some(new.clone());
        let resume = app.get_can_resume() && app.get_resume();
        save_settings(&app);
        export(&app, &mut token.borrow_mut(), new, resume);
    });
    let (weak, token, job) = (app.as_weak(), cancel.clone(), last.clone());
    app.on_retry_failed(move || {
        let Some(app) = weak.upgrade() else { return };
        let Some(old) = job.borrow().clone() else { return };
        app.set_output(old.out.as_str().into());
        app.set_page(2);
        // Resuming skips what the checkpoint already holds, so only the rest is exported.
        export(&app, &mut token.borrow_mut(), old, true);
    });
    let weak = app.as_weak();
    app.on_save_report(move || {
        let Some(app) = weak.upgrade() else { return };
        let dialog = rfd::FileDialog::new().add_filter("JSON", &["json"]).set_file_name("takeout-studio-report.json");
        if let Some(file) = dialog.save_file() {
            let note = match std::fs::write(&file, app.get_report_json().as_str()) {
                Ok(()) => format!("Report saved to {}", file.display()),
                Err(e) => format!("Could not save the report: {e}"),
            };
            app.set_report_note(note.into());
        }
    });
    let token = cancel.clone();
    let weak = app.as_weak();
    app.on_cancel(move || {
        if let Some(app) = weak.upgrade() {
            app.set_cancelling(true);
        }
        token.borrow().cancel();
    });
    let weak = app.as_weak();
    app.on_theme_changed(move || {
        if let Some(app) = weak.upgrade() {
            apply_backdrop(&app);
            save_settings(&app);
        }
    });
    let (weak, src, job) = (app.as_weak(), sources.clone(), last.clone());
    app.on_new_archive(move || {
        let Some(app) = weak.upgrade() else { return };
        if app.get_busy() || app.get_exporting() {
            return;
        }
        src.borrow_mut().clear();
        *job.borrow_mut() = None;
        app.set_report_json("".into());
        app.set_report("No export yet.".into());
        app.set_report_note("".into());
        app.set_errors(slint::ModelRc::default());
        app.set_warnings(slint::ModelRc::default());
        app.set_can_retry(false);
        app.set_resume(true);
        app.set_page(0);
        sources_changed(&app, &[]);
    });
    let weak = app.as_weak();
    app.on_open_output(move || {
        if let Some(app) = weak.upgrade() {
            let _ = std::process::Command::new("explorer").arg(app.get_output().as_str()).spawn();
        }
    });
    let weak = app.as_weak();
    app.on_filter_files(move || {
        let Some(app) = weak.upgrade() else { return };
        let query = app.get_flag_query().to_lowercase();
        let flags = app.get_flags();
        let Some(list) = flags.row_data(app.get_flag_index().max(0) as usize) else {
            app.set_missing_selected(false);
            app.set_shown_files(slint::ModelRc::default());
            return;
        };
        // "Missing dates" can be narrowed by whether the file already has a camera date.
        let missing = list.name.starts_with("Missing dates");
        let dated: std::collections::HashSet<slint::SharedString> = flags
            .iter()
            .filter(|l| l.name.starts_with("Existing EXIF"))
            .flat_map(|l| l.files.iter().collect::<Vec<_>>())
            .collect();
        app.set_missing_selected(missing && !dated.is_empty());
        let filter = if missing { app.get_exif_filter() } else { 0 };
        let files: Vec<slint::SharedString> = list
            .files
            .iter()
            .filter(|f| filter == 0 || dated.contains(f) == (filter == 1))
            .filter(|f| f.to_lowercase().contains(&query))
            .collect();
        app.set_shown_files(slint::ModelRc::new(slint::VecModel::from(files)));
    });
    load_settings(&app);
    if app.get_check_updates() {
        check_for_updates(&app);
    }
    app.show()?;
    // The native window only exists once the event loop is running.
    #[cfg(windows)]
    let timer = slint::Timer::default();
    #[cfg(windows)]
    {
        let weak = app.as_weak();
        timer.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(50), move || {
            if let Some(app) = weak.upgrade() {
                apply_backdrop(&app);
            }
        });
    }
    let result = slint::run_event_loop();
    save_settings(&app);
    result
}

/// Mica has its own light and dark variants, so it follows the chosen theme.
fn apply_backdrop(app: &App) {
    #[cfg(windows)]
    {
        let dark = match app.get_theme() {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        };
        app.set_mica(window_vibrancy::apply_mica(&app.window().window_handle(), dark).is_ok());
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// Runs in the background, so that a slow or missing network never holds up the window.
fn check_for_updates(app: &App) {
    app.set_update_status("Checking for updates…".into());
    app.set_checking_updates(true);
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let result = update::newer_release();
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_checking_updates(false);
            app.set_update_available(matches!(result, Ok(Some(_))));
            app.set_update_status(match result {
                Ok(Some(tag)) => format!("Version {tag} is available."),
                Ok(None) => "You have the latest version.".into(),
                Err(e) => format!("Could not check for updates: {e}"),
            }.into());
        });
    });
}

/// What one export was started with, kept so that a retry uses the same.
#[derive(Clone)]
struct Job {
    paths: Vec<String>,
    out: String,
    decisions: models::ReviewDecisions,
}

fn export(app: &App, token: &mut CancelToken, job: Job, resume: bool) {
    *token = CancelToken::new();
    let (cancel, weak) = (token.clone(), app.as_weak());
    app.set_speed_text("".into());
    app.set_export_note("".into());
    app.set_progress_text("Preparing export…".into());
    app.set_cancelling(false);
        app.set_exporting(true);
        app.set_progress(0.0);
        std::thread::spawn(move || {
            let sink = UiSink(weak.clone());
            let Job { paths, out, decisions: d } = job;
            let result = processor::run_export_with_sink(None, &sink, &cancel, &paths, &out, &d, resume);
            let _ = weak.upgrade_in_event_loop(move |app| {
                app.set_exporting(false);
                app.set_cancelling(false);
                app.set_can_retry(false);
                match result {
                    Ok(r) => {
                        app.set_report_json(serde_json::to_string_pretty(&r).unwrap_or_default().into());
                        app.set_report_note("".into());
                        // Retrying needs a checkpoint that matches the settings of this run.
                        if !r.cancelled && !r.errors.is_empty() {
                            let info = processor::check_preflight(None, &paths, &out, Some(&d));
                            app.set_can_retry(info.exiftool_available && info.overlap_error.is_none()
                                && info.checkpoint.is_some_and(|c| c.config_matches));
                        }
                        let written = human(folder_size(std::path::Path::new(app.get_output().as_str())));
                        let headline = if r.cancelled {
                            "Export paused. The checkpoint is saved, so you can resume from Export."
                        } else if r.errors.is_empty() {
                            "Export complete"
                        } else {
                            "Export finished with errors"
                        };
                        let mut report = format!(
                            "{headline}\nOutput folder size: {written}\nExported: {}\nMetadata written: {}\nSkipped (duplicates, trash, corrupted or your skip rules): {}\nResumed: {}\nErrors: {}",
                            r.exported_count, r.metadata_written, r.skipped_count, r.resumed_count, r.errors.len()
                        );
                        if r.hardlinks_created > 0 {
                            report.push_str(&format!("\nAlbum links (no extra space): {}", r.hardlinks_created));
                        }
                        if r.album_copies_fallback > 0 {
                            report.push_str(&format!("\nAlbum copies (drive does not support hardlinks): {}", r.album_copies_fallback));
                        }
                        app.set_report(report.into());
                        let warnings: Vec<slint::SharedString> = r.warnings.iter().map(Into::into).collect();
                        app.set_warnings(slint::ModelRc::new(slint::VecModel::from(warnings)));
                        app.set_error_text(r.errors.iter().map(|e| format!("{}\t{}", e.file, e.reason)).collect::<Vec<_>>().join("\n").into());
                        let errors: Vec<slint::SharedString> =
                            r.errors.iter().map(|e| format!("{}: {}", e.file, e.reason).into()).collect();
                        app.set_errors(slint::ModelRc::new(slint::VecModel::from(errors)));
                        app.set_page(3);
                        // The export changed the free space and the checkpoint.
                        preflight(&app, &paths);
                    }
                    Err(e) => app.set_export_note(format!("Export failed: {e}").into()),
                }
            });
        });
}

fn add_sources(app: &App, sources: &RefCell<Vec<String>>, paths: Vec<std::path::PathBuf>) {
    let mut changed = false;
    for path in paths {
        let name = path.to_string_lossy().to_lowercase();
        let usable = path.is_dir() || [".zip", ".tgz", ".tar.gz"].iter().any(|e| name.ends_with(e));
        let text = path.display().to_string();
        if usable && !sources.borrow().contains(&text) {
            sources.borrow_mut().push(text);
            changed = true;
        }
    }
    if changed {
        app.set_page(0);
        sources_changed(app, &sources.borrow());
    }
}

fn sources_changed(app: &App, sources: &[String]) {
    let list: Vec<slint::SharedString> = sources.iter().map(Into::into).collect();
    app.set_sources(slint::ModelRc::new(slint::VecModel::from(list)));
    if sources.is_empty() {
        app.set_has_result(false);
        app.set_can_resume(false);
        app.set_approved(false);
        app.set_status("Add or drop Takeout folders and archives.".into());
    } else {
        scan(app.as_weak(), sources.to_vec());
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Settings {
    choices: [i32; 7],
    toggles: [bool; 5],
    output: String,
    // Settings saved by 0.1.0 do not have this yet.
    #[serde(default = "enabled")]
    check_updates: bool,
    #[serde(default)]
    theme: i32,
}

fn enabled() -> bool {
    true
}

fn settings_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("TakeoutStudioNative").join("settings.json"))
}

fn save_settings(app: &App) {
    let settings = Settings {
        choices: [
            app.get_missing_rule(), app.get_duplicate_rule(), app.get_ambiguous_rule(), app.get_output_mode(),
            app.get_album_mode(), app.get_timezone_mode(), app.get_suspicious_rule(),
        ],
        toggles: [app.get_skip_trash(), app.get_favorites(), app.get_people(), app.get_fix_extensions(), app.get_skip_corrupted()],
        output: app.get_output().into(),
        check_updates: app.get_check_updates(),
        theme: app.get_theme(),
    };
    let Some(file) = settings_file() else { return };
    let Ok(json) = serde_json::to_string_pretty(&settings) else { return };
    if let Some(dir) = file.parent() {
        // Losing preferences is harmless, so a failed write is ignored.
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&file, json));
    }
}

fn load_settings(app: &App) {
    let Some(text) = settings_file().and_then(|f| std::fs::read_to_string(f).ok()) else { return };
    let Ok(s) = serde_json::from_str::<Settings>(&text) else { return };
    // Clamped, so that a hand-edited file cannot select a choice that does not exist.
    let [missing, duplicate, ambiguous, mode, album, timezone, suspicious] = s.choices;
    app.set_missing_rule(missing.clamp(0, 3));
    app.set_duplicate_rule(duplicate.clamp(0, 1));
    app.set_ambiguous_rule(ambiguous.clamp(0, 1));
    app.set_output_mode(mode.clamp(0, 2));
    app.set_album_mode(album.clamp(0, 3));
    app.set_timezone_mode(timezone.clamp(0, 2));
    app.set_suspicious_rule(suspicious.clamp(0, 2));
    let [trash, favorites, people, extensions, corrupted] = s.toggles;
    app.set_skip_trash(trash);
    app.set_favorites(favorites);
    app.set_people(people);
    app.set_fix_extensions(extensions);
    app.set_skip_corrupted(corrupted);
    app.set_output(s.output.into());
    app.set_check_updates(s.check_updates);
    app.set_theme(s.theme.clamp(0, 2));
}

/// Checks the destination against the current sources and settings.
fn preflight(app: &App, sources: &[String]) {
    let out = app.get_output().to_string();
    let info = processor::check_preflight(None, sources, &out, Some(&decisions(app)));
    let needed = SOURCE_BYTES.load(Ordering::Relaxed);
    let mut note = match info.available_bytes {
        Some(free) => format!("{} free.", human(free)),
        None => format!("Could not check the free space. Make sure at least {} is available.", human(needed)),
    };
    if !info.exiftool_available {
        note.push_str(" ExifTool was not found.");
    }
    if let Some(e) = &info.overlap_error {
        note = e.clone();
    }
    // The engine refuses to resume an export that was started with other settings.
    let matches = info.checkpoint.as_ref().is_some_and(|c| c.config_matches);
    if info.checkpoint.is_some() && !matches {
        note.push_str(" An earlier export here used different settings, so it cannot be resumed.");
    }
    // A resumed export has already written part of the data, so the full size is not required.
    let resuming = matches && app.get_resume();
    let enough = resuming || info.available_bytes.is_none_or(|free| free >= needed);
    if !enough && info.overlap_error.is_none() {
        note.push_str(&format!(" Not enough space: {} is needed.", human(needed)));
    }
    if info.overlap_error.is_none() && archive_in_destination(sources, &out) {
        note.push_str(" This folder also holds your Takeout archives. A separate, empty folder is easier to manage.");
    }
    app.set_resume_note(info.checkpoint.as_ref().filter(|_| matches)
        .map(|c| format!("{} files are already exported and will be skipped. Turn off to start fresh.", c.completed_count))
        .unwrap_or_default().into());
    app.set_can_resume(matches);
    app.set_output_ok(info.overlap_error.is_none() && info.exiftool_available && enough);
    app.set_export_note(note.into());
}

/// Whether a selected archive sits in the destination folder or below it.
fn archive_in_destination(sources: &[String], out: &str) -> bool {
    // Windows paths ignore case.
    let lower = |p: &str| std::path::PathBuf::from(p.to_lowercase());
    !out.is_empty() && sources.iter().any(|s| std::path::Path::new(s).is_file() && lower(s).starts_with(lower(out)))
}

/// Binary units, as Windows Explorer shows them.
fn human(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let (mut n, mut i) = (bytes as f64, 0);
    while n >= 1024.0 && i < units.len() - 1 {
        n /= 1024.0;
        i += 1;
    }
    format!("{n:.1} {}", units[i])
}

fn duration(s: u64) -> String {
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

fn folder_size(dir: &std::path::Path) -> u64 {
    jwalk::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

fn scan(weak: slint::Weak<App>, paths: Vec<String>) {
    let Some(app) = weak.upgrade() else { return };
    app.set_busy(true);
    app.set_status("Scanning…".into());
    app.set_has_result(false);
    app.set_approved(false);
    app.set_scan_progress(-1.0);
    std::thread::spawn(move || {
        let progress = weak.clone();
        let result = scanner::scan_sources_with_progress(&paths, move |p| {
            let _ = progress.upgrade_in_event_loop(move |app| {
                app.set_scan_progress(if p.total > 0 { (p.percent / 100.0) as f32 } else { -1.0 });
                app.set_status(format!("{}: {}", p.stage, p.detail).into());
            });
        });
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_busy(false);
            match result {
                Ok(s) => {
                    app.set_status(s.source_path.as_str().into());
                    let mut rows: Vec<Stat> = [
                        ("Photos", s.photos_found),
                        ("Videos", s.videos_found),
                        ("JSON sidecars", s.json_sidecars),
                        ("Albums", s.albums_found),
                        ("Matched with Google details", s.ready_to_process),
                        ("Without Google details", s.missing_dates),
                        ("Have a camera date already", s.existing_exif_count),
                        ("Ignored files", s.ignored_files),
                        ("Possible duplicates", s.possible_duplicates),
                    ]
                    .into_iter()
                    .map(|(label, n)| Stat { label: label.into(), value: n.to_string().into() })
                    .collect();
                    let mut size = |label: &str, value: String| rows.push(Stat { label: label.into(), value: value.into() });
                    size("Source type", match s.source_mode.as_str() {
                        "folder" => "Folder",
                        "multi_folder" => "Multiple folders",
                        "zip" => "ZIP archive",
                        "multi_zip" => "Multiple ZIPs",
                        "tgz" => "TGZ archive",
                        "multi_tgz" => "Multiple TGZs",
                        _ => "Mixed sources",
                    }.into());
                    SOURCE_BYTES.store(s.total_bytes, Ordering::Relaxed);
                    let packed: u64 = paths.iter().filter_map(|p| std::fs::metadata(p).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
                    if packed > 0 {
                        size("Archive size on disk", human(packed));
                    }
                    size("Source size (unpacked)", human(s.total_bytes));
                    size("Estimated output", format!("up to {}", human(s.total_bytes)));
                    app.set_needed(format!("Up to about {}", human(s.total_bytes)).into());
                    app.set_stats(slint::ModelRc::new(slint::VecModel::from(rows)));
                    let warnings = s.scan_warnings.iter().map(|w| match &w.entry {
                        Some(entry) => format!("{} ({entry}): {}", w.source, w.reason),
                        None => format!("{}: {}", w.source, w.reason),
                    }).collect();
                    let (names, lists): (Vec<slint::SharedString>, Vec<FlagList>) = [
                        ("Scan warnings", warnings),
                        ("Missing dates", s.missing_files),
                        ("Possible duplicates", s.duplicate_files),
                        ("Ambiguous matches", s.ambiguous_files),
                        ("Suspicious dates", s.suspicious_date_files),
                        ("Wrong extensions", s.wrong_extension_files),
                        ("Corrupted files", s.corrupted_files),
                        ("Trash items", s.trash_files),
                        ("Existing EXIF", s.existing_exif_files),
                    ]
                    .into_iter()
                    .filter(|(_, files): &(&str, Vec<String>)| !files.is_empty())
                    .map(|(name, files)| {
                        let title: slint::SharedString = format!("{name} ({})", files.len()).into();
                        let files: Vec<slint::SharedString> = files.into_iter().map(Into::into).collect();
                        let files = slint::ModelRc::new(slint::VecModel::from(files));
                        (title.clone(), FlagList { name: title, files })
                    })
                    .unzip();
                    app.set_flag_index(0);
                    app.set_flags(slint::ModelRc::new(slint::VecModel::from(lists)));
                    app.set_flag_names(slint::ModelRc::new(slint::VecModel::from(names)));
                    app.set_flag_query("".into());
                    app.set_exif_filter(0);
                    app.invoke_filter_files();
                    app.set_has_result(true);
                    app.invoke_settings_changed();
                }
                Err(e) => app.set_status(format!("Scan failed: {e}").into()),
            }
        });
    });
}
