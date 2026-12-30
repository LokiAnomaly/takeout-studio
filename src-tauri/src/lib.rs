mod archive;
mod checkpoint;
mod dates;
mod dedup;
mod matcher;
mod models;
mod processor;
mod scanner;
mod timezone;
mod updater;

#[cfg(test)]
mod tests;

use models::{PreflightInfo, ProcessReport, ReviewDecisions, ScanSummary};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_REPORT_JSON_BYTES: usize = 50 * 1024 * 1024; // 50 MB safety cap

#[derive(Default)]
struct LastExportDirState(Mutex<Option<PathBuf>>);

#[tauri::command]
async fn scan_takeout(
    app: tauri::AppHandle,
    path: Option<String>,
    paths: Option<Vec<String>>,
) -> Result<ScanSummary, String> {
    let resolved: Vec<String> = match (paths, path) {
        (Some(list), _) if !list.is_empty() => list,
        (_, Some(single)) if !single.trim().is_empty() => vec![single],
        _ => return Err("Please select at least one Takeout folder or archive.".into()),
    };
    tauri::async_runtime::spawn_blocking(move || scanner::scan_sources_with_app(&app, &resolved))
        .await
        .map_err(|e| format!("Scan task failed: {}", e))?
}

#[tauri::command]
async fn check_preflight(
    app: tauri::AppHandle,
    source_paths: Option<Vec<String>>,
    output_path: String,
    decisions: Option<ReviewDecisions>,
) -> Result<PreflightInfo, String> {
    let sources = source_paths.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        processor::check_preflight(Some(&app), &sources, &output_path, decisions.as_ref())
    })
    .await
    .map_err(|e| format!("Preflight check failed: {}", e))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn start_export(
    app: tauri::AppHandle,
    cancel_state: tauri::State<'_, processor::ExportCancelState>,
    last_export_dir: tauri::State<'_, LastExportDirState>,
    source_path: Option<String>,
    source_paths: Option<Vec<String>>,
    output_path: String,
    decisions: ReviewDecisions,
    resume: Option<bool>,
) -> Result<ProcessReport, String> {
    let resolved: Vec<String> = match (source_paths, source_path) {
        (Some(list), _) if !list.is_empty() => list,
        (_, Some(single)) if !single.trim().is_empty() => vec![single],
        _ => return Err("No source folder or archive provided.".into()),
    };

    let should_resume = resume.unwrap_or(false);
    let (cancel_token, session_guard) = cancel_state.begin_session()?;
    let out_for_state = output_path.clone();

    let result = tauri::async_runtime::spawn_blocking(move || {
        let _guard = session_guard;
        processor::run_export_sources(
            &app,
            &cancel_token,
            &resolved,
            &output_path,
            &decisions,
            should_resume,
        )
    })
    .await
    .map_err(|e| format!("Export task failed: {}", e))??;

    if let Ok(mut guard) = last_export_dir.0.lock() {
        *guard = Some(PathBuf::from(out_for_state));
    }

    Ok(result)
}

#[tauri::command]
fn cancel_export(cancel_state: tauri::State<'_, processor::ExportCancelState>) {
    cancel_state.cancel_active();
}

#[tauri::command]
fn save_json_report(path: String, content: String) -> Result<(), String> {
    if content.len() > MAX_REPORT_JSON_BYTES {
        return Err("Report exceeds maximum allowed size.".into());
    }
    let target = Path::new(&path);
    let is_json = target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        .unwrap_or(false);
    if !is_json {
        return Err("Report file must use a .json extension.".into());
    }
    fs::write(target, content).map_err(|e| format!("Failed to save JSON report: {}", e))
}

fn open_with_os(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(target);
        c
    };

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(target);
        c
    };

    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };

    cmd.spawn()
        .map_err(|e| format!("Failed to open '{}': {}", target, e))?;
    Ok(())
}

#[tauri::command]
fn open_folder(
    path: String,
    last_export_dir: tauri::State<'_, LastExportDirState>,
) -> Result<(), String> {
    let target = Path::new(&path);
    if !target.is_dir() {
        return Err("Target path is not an existing directory.".into());
    }

    let allowed = last_export_dir
        .0
        .lock()
        .map_err(|_| "Export folder state lock poisoned.".to_string())?
        .clone()
        .ok_or_else(|| "No export folder has been created in this session.".to_string())?;

    let canon_target =
        fs::canonicalize(target).map_err(|e| format!("Cannot resolve folder path: {}", e))?;
    let canon_allowed = fs::canonicalize(&allowed)
        .map_err(|e| format!("Cannot resolve export folder path: {}", e))?;

    if canon_target != canon_allowed {
        return Err("Only the active export destination folder can be opened.".into());
    }

    open_with_os(&canon_target.to_string_lossy())
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Only HTTPS URLs are allowed.".into());
    }
    open_with_os(&url)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let log_path = std::env::temp_dir().join("takeout-studio-panic.log");
        let _ = std::fs::write(&log_path, format!("PANIC: {info}\n\nBacktrace:\n{bt}\n"));
    }));

    // Windows defaults to a 1 MB thread stack; give Rayon workers an 8 MB stack
    // so 100k+ item parallel iterators and ZIP/EXIF parsers never overflow.
    let _ = rayon::ThreadPoolBuilder::new()
        .stack_size(8 * 1024 * 1024)
        .build_global();
    tauri::Builder::default()
        .manage(updater::VerifiedUpdateState::default())
        .manage(processor::ExportCancelState::default())
        .manage(LastExportDirState::default())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            scan_takeout,
            check_preflight,
            start_export,
            cancel_export,
            save_json_report,
            open_folder,
            open_url,
            updater::check_for_update,
            updater::install_update
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
