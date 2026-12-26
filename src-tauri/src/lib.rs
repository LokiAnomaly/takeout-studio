mod dedup;
mod matcher;
mod models;
mod processor;
mod scanner;

use models::{PreflightInfo, ProcessReport, ReviewDecisions, ScanSummary};

#[tauri::command]
async fn scan_takeout(path: String) -> Result<ScanSummary, String> {
    tauri::async_runtime::spawn_blocking(move || scanner::scan_directory(&path))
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
    source_path: String,
    output_path: String,
    decisions: ReviewDecisions,
) -> Result<ProcessReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        processor::run_export(&app, &source_path, &output_path, &decisions)
    })
    .await
    .map_err(|e| format!("Export task failed: {}", e))?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            scan_takeout,
            check_preflight,
            start_export
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}