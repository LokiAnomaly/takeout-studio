mod archive;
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
async fn check_preflight(output_path: String) -> Result<PreflightInfo, String> {
    tauri::async_runtime::spawn_blocking(move || processor::check_preflight(&output_path))
        .await
        .map_err(|e| format!("Preflight check failed: {}", e))
}

#[tauri::command]
async fn start_export(
    app: tauri::AppHandle,
    source_path: Option<String>,
    source_paths: Option<Vec<String>>,
    output_path: String,
    decisions: ReviewDecisions,
) -> Result<ProcessReport, String> {
    let resolved: Vec<String> = match (source_paths, source_path) {
        (Some(list), _) if !list.is_empty() => list,
        (_, Some(single)) if !single.trim().is_empty() => vec![single],
        _ => return Err("No source folder or archive provided.".into()),
    };

    tauri::async_runtime::spawn_blocking(move || {
        processor::run_export_sources(&app, &resolved, &output_path, &decisions)
    })
    .await
    .map_err(|e| format!("Export task failed: {}", e))?
}

#[tauri::command]
fn cancel_export() {
    processor::request_cancel();
}

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    std::process::Command::new("explorer")
        .arg(&path)
        .spawn()
        .map_err(|e| format!("Failed to open folder: {}", e))?;
    Ok(())
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Only HTTPS URLs are allowed.".into());
    }
    std::process::Command::new("explorer")
        .arg(&url)
        .spawn()
        .map_err(|e| format!("Failed to open URL: {}", e))?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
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