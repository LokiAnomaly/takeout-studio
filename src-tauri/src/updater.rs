use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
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

fn select_platform_asset(assets: &[GithubAsset]) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".msi"))
            })
            .map(|a| a.browser_download_url.clone())
    }

    #[cfg(target_os = "macos")]
    {
        let dmgs: Vec<&GithubAsset> = assets
            .iter()
            .filter(|a| a.name.to_ascii_lowercase().ends_with(".dmg"))
            .collect();

        if dmgs.is_empty() {
            return None;
        }

        let arch_hints: &[&str] = if cfg!(target_arch = "aarch64") {
            &[
                "aarch64",
                "arm64",
                "apple-silicon",
                "apple_silicon",
                "apple.silicon",
            ]
        } else {
            &["x64", "x86_64", "intel"]
        };

        dmgs.iter()
            .find(|a| {
                let lower = a.name.to_ascii_lowercase();
                arch_hints.iter().any(|hint| lower.contains(hint))
            })
            .or_else(|| {
                dmgs.iter()
                    .find(|a| a.name.to_ascii_lowercase().contains("universal"))
            })
            .or_else(|| dmgs.first())
            .map(|a| a.browser_download_url.clone())
    }

    #[cfg(target_os = "linux")]
    {
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(".appimage"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".deb"))
            })
            .map(|a| a.browser_download_url.clone())
    }
}

#[cfg(target_os = "macos")]
fn update_download_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        let downloads = PathBuf::from(home).join("Downloads");
        if downloads.is_dir() {
            return downloads;
        }
    }
    std::env::temp_dir()
}

#[cfg(not(target_os = "macos"))]
fn update_download_dir() -> PathBuf {
    std::env::temp_dir()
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

    let download_url = select_platform_asset(&release.assets);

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
    if !download_url.starts_with("https://") {
        return Err("Only HTTPS download URLs are allowed.".into());
    }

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
        .filter(|n| !n.is_empty())
        .unwrap_or("TakeoutStudio-update");
    let target_path = update_download_dir().join(filename);

    let mut file =
        File::create(&target_path).map_err(|e| format!("Cannot save installer: {}", e))?;
    file.write_all(&bytes)
        .map_err(|e| format!("Failed writing installer: {}", e))?;
    drop(file);

    #[cfg(target_os = "windows")]
    {
        if filename.to_ascii_lowercase().ends_with(".msi") {
            Command::new("msiexec")
                .args(["/i", &target_path.to_string_lossy()])
                .spawn()
                .map_err(|e| format!("Failed to launch MSI installer: {}", e))?;
        } else {
            Command::new(&target_path)
                .spawn()
                .map_err(|e| format!("Failed to launch installer: {}", e))?;
        }
        app.exit(0);
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&target_path)
            .spawn()
            .map_err(|e| format!("Failed to mount DMG installer: {}", e))?;
        let _ = app;
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        if filename.to_ascii_lowercase().ends_with(".appimage") {
            let _ = std::fs::set_permissions(&target_path, std::fs::Permissions::from_mode(0o755));
            let dir = target_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new("/tmp"));
            Command::new("xdg-open")
                .arg(dir)
                .spawn()
                .map_err(|e| format!("Failed to reveal AppImage: {}", e))?;
        } else {
            Command::new("xdg-open")
                .arg(&target_path)
                .spawn()
                .map_err(|e| format!("Failed to open package: {}", e))?;
        }
        let _ = app;
    }

    Ok(())
}