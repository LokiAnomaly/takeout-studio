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

#[tauri::command]
async fn scan_takeout(
    path: Option<String>,
    paths: Option<Vec<String>>,
) -> Result<ScanSummary, String> {
    let resolved: Vec<String> = match (paths, path) {
        (Some(list), _) if !list.is_empty() => list,
        (_, Some(single)) if !single.trim().is_empty() => vec![single],
        _ => return Err("No folder or archive provided.".into()),
    };

    tauri::async_runtime::spawn_blocking(move || scanner::scan_sources(&resolved))
        .await
        .map_err(|e| format!("Scanner task failed: {}", e))?
}

#[tauri::command]
async fn check_preflight(
    app: tauri::AppHandle,
    source_paths: Option<Vec<String>>,
    output_path: String,
    decisions: Option<ReviewDecisions>,
) -> Result<PreflightInfo, String> {
    if let Some(ref d) = decisions {
        d.validate()?;
    }
    let sources = source_paths.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        processor::check_preflight(Some(&app), &sources, &output_path, decisions.as_ref())
    })
    .await
    .map_err(|e| format!("Preflight check failed: {}", e))
}

#[tauri::command]
async fn start_export(
    app: tauri::AppHandle,
    cancel_state: tauri::State<'_, processor::ExportCancelState>,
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

    decisions.validate()?;

    let should_resume = resume.unwrap_or(false);
    let (cancel_token, session_guard) = cancel_state.begin_session()?;

    tauri::async_runtime::spawn_blocking(move || {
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
    .map_err(|e| format!("Export task failed: {}", e))?
}

#[tauri::command]
fn cancel_export(cancel_state: tauri::State<'_, processor::ExportCancelState>) {
    cancel_state.cancel_active();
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
fn open_folder(path: String) -> Result<(), String> {
    open_with_os(&path)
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
    tauri::Builder::default()
        .manage(updater::VerifiedUpdateState::default())
        .manage(processor::ExportCancelState::default())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            scan_takeout,
            check_preflight,
            start_export,
            cancel_export,
            open_folder,
            open_url,
            updater::check_for_update,
            updater::install_update
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
