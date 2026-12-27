use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::process::Command;
use tauri::AppHandle;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/nuweshhh/takeout-studio/releases/latest";

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    body: Option<String>,
    html_url: String,
    assets: Vec<GithubAsset>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub has_update: bool,
    pub current_version: String,
    pub latest_version: String,
    pub changelog: String,
    pub download_url: Option<String>,
    pub release_url: String,
}

#[tauri::command]
pub async fn check_for_update() -> Result<UpdateInfo, String> {
    let current_str = env!("CARGO_PKG_VERSION").to_string();

    let client = reqwest::Client::builder()
        .user_agent("Takeout-Studio-Updater")
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {}", e))?;

    let release: GithubRelease = client
        .get(GITHUB_LATEST_RELEASE_URL)
        .send()
        .await
        .map_err(|e| format!("Network error while checking for updates: {}", e))?
        .error_for_status()
        .map_err(|e| format!("GitHub API error: {}", e))?
        .json()
        .await
        .map_err(|e| format!("Failed to parse release metadata: {}", e))?;

    let latest_str = release.tag_name.trim_start_matches('v').to_string();

    let current_ver = semver::Version::parse(&current_str)
        .map_err(|e| format!("Invalid current version: {}", e))?;
    let latest_ver = semver::Version::parse(&latest_str)
        .map_err(|e| format!("Invalid release version '{}': {}", latest_str, e))?;

    // Prefer the NSIS -setup.exe installer, fall back to .msi
    let download_url = release
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".msi"))
        })
        .map(|a| a.browser_download_url.clone());

    Ok(UpdateInfo {
        has_update: latest_ver > current_ver,
        current_version: current_str,
        latest_version: latest_str,
        changelog: release
            .body
            .unwrap_or_else(|| "No changelog provided for this release.".into()),
        download_url,
        release_url: release.html_url,
    })
}

#[tauri::command]
pub async fn install_update(app: AppHandle, download_url: String) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .user_agent("Takeout-Studio-Updater")
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))?;

    let bytes = client
        .get(&download_url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {}", e))?
        .error_for_status()
        .map_err(|e| format!("Download returned error: {}", e))?
        .bytes()
        .await
        .map_err(|e| format!("Failed to read installer bytes: {}", e))?;

    let filename = download_url
        .rsplit('/')
        .next()
        .unwrap_or("TakeoutStudio-update-setup.exe");
    let temp_path = std::env::temp_dir().join(filename);

    let mut file =
        File::create(&temp_path).map_err(|e| format!("Cannot save installer: {}", e))?;
    file.write_all(&bytes)
        .map_err(|e| format!("Failed writing installer: {}", e))?;
    drop(file);

    // Launch the downloaded installer
    #[cfg(windows)]
    {
        if filename.to_ascii_lowercase().ends_with(".msi") {
            Command::new("msiexec")
                .args(["/i", &temp_path.to_string_lossy()])
                .spawn()
                .map_err(|e| format!("Failed to launch MSI installer: {}", e))?;
        } else {
            Command::new(&temp_path)
                .spawn()
                .map_err(|e| format!("Failed to launch installer: {}", e))?;
        }
    }

    // Close Takeout Studio so the installer can replace files cleanly
    app.exit(0);
    Ok(())
}