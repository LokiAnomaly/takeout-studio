mod dedup;
mod matcher;
mod models;
mod scanner;

use models::ScanSummary;

#[tauri::command]
async fn scan_takeout(path: String) -> Result<ScanSummary, String> {
    tauri::async_runtime::spawn_blocking(move || scanner::scan_directory(&path))
        .await
        .map_err(|e| format!("Scanner task failed: {}", e))?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![scan_takeout])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}