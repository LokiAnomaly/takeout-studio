use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, State};

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/nuweshhh/takeout-studio/releases/latest";
const MAX_UPDATE_DOWNLOAD_BYTES: u64 = 250 * 1024 * 1024; // 250 MB hard cap
const MAX_CHECKSUMS_BYTES: u64 = 256 * 1024; // 256 KB cap for SHA256SUMS.txt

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

#[derive(Clone)]
pub struct VerifiedUpdate {
    pub asset_name: String,
    pub download_url: String,
    pub checksums_url: Option<String>,
}

#[derive(Default)]
pub struct VerifiedUpdateState(pub Mutex<Option<VerifiedUpdate>>);

pub(crate) fn is_trusted_download_url(url: &reqwest::Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    matches!(
        url.host_str(),
        Some(
            "github.com"
                | "objects.githubusercontent.com"
                | "release-assets.githubusercontent.com"
        )
    )
}

fn build_download_client() -> Result<reqwest::Client, String> {
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many redirects while downloading update.");
        }
        if !is_trusted_download_url(attempt.url()) {
            return attempt.error("Blocked redirect to untrusted host.");
        }
        attempt.follow()
    });

    reqwest::Client::builder()
        .user_agent("Takeout-Studio-Updater")
        .redirect(policy)
        .build()
        .map_err(|e| format!("HTTP client error: {}", e))
}

fn select_platform_asset(assets: &[GithubAsset]) -> Option<&GithubAsset> {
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
            .copied()
            .find(|a| {
                let lower = a.name.to_ascii_lowercase();
                arch_hints.iter().any(|hint| lower.contains(hint))
            })
            .or_else(|| {
                dmgs.iter()
                    .copied()
                    .find(|a| a.name.to_ascii_lowercase().contains("universal"))
            })
            .or_else(|| dmgs.first().copied())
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
    }
}

fn select_checksums_asset(assets: &[GithubAsset]) -> Option<&GithubAsset> {
    assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
}

pub(crate) fn parse_expected_sha256(checksums_text: &str, asset_name: &str) -> Option<String> {
    let target_norm = asset_name.replace(' ', ".");
    for raw_line in checksums_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let hash = parts.next()?.trim();
        let rest = parts.next()?.trim();
        let name = rest.trim_start_matches('*').trim_start_matches("./");
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && (name == asset_name || name.replace(' ', ".") == target_norm)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn sanitize_asset_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() || cleaned.starts_with('.') {
        "TakeoutStudio-update".to_string()
    } else {
        cleaned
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

fn unique_download_paths(asset_name: &str) -> (PathBuf, PathBuf) {
    let dir = update_download_dir();
    let safe_name = sanitize_asset_filename(asset_name);
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();

    let part_path = dir.join(format!("takeout-studio-{}-{}-{}.part", pid, nonce, safe_name));

    #[cfg(target_os = "macos")]
    let final_path = {
        let preferred = dir.join(&safe_name);
        if !preferred.exists() {
            preferred
        } else {
            dir.join(format!("{}-{}-{}", pid, nonce, safe_name))
        }
    };

    #[cfg(not(target_os = "macos"))]
    let final_path = dir.join(format!("takeout-studio-{}-{}-{}", pid, nonce, safe_name));

    (part_path, final_path)
}

async fn fetch_expected_sha256(
    client: &reqwest::Client,
    checksums_url: &str,
    asset_name: &str,
) -> Result<String, String> {
    let parsed = reqwest::Url::parse(checksums_url)
        .map_err(|_| "Invalid checksums URL from release metadata.".to_string())?;
    if !is_trusted_download_url(&parsed) {
        return Err("Blocked untrusted checksums download host.".into());
    }

    let mut resp = client
        .get(parsed)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch SHA256SUMS.txt: {}", e))?
        .error_for_status()
        .map_err(|e| format!("SHA256SUMS.txt returned error: {}", e))?;

    if !is_trusted_download_url(resp.url()) {
        return Err("Blocked redirect to untrusted host for SHA256SUMS.txt.".into());
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_CHECKSUMS_BYTES)
    {
        return Err("SHA256SUMS.txt exceeds maximum allowed size.".into());
    }

    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Failed reading SHA256SUMS.txt: {}", e))?
    {
        if (buf.len() + chunk.len()) as u64 > MAX_CHECKSUMS_BYTES {
            return Err("SHA256SUMS.txt exceeds maximum allowed size.".into());
        }
        buf.extend_from_slice(&chunk);
    }

    let text = String::from_utf8(buf)
        .map_err(|_| "SHA256SUMS.txt is not valid UTF-8.".to_string())?;

    parse_expected_sha256(&text, asset_name).ok_or_else(|| {
        format!(
            "No SHA-256 checksum entry found for '{}' in SHA256SUMS.txt.",
            asset_name
        )
    })
}

#[tauri::command]
pub async fn check_for_update(
    state: State<'_, VerifiedUpdateState>,
) -> Result<UpdateInfo, String> {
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

    let has_update = latest_ver > current_ver;
    let selected_asset = select_platform_asset(&release.assets);
    let checksums_url = select_checksums_asset(&release.assets)
        .and_then(|a| {
            reqwest::Url::parse(&a.browser_download_url)
                .ok()
                .filter(is_trusted_download_url)
                .map(|_| a.browser_download_url.clone())
        });

    let verified = if has_update {
        selected_asset.and_then(|asset| {
            let parsed = reqwest::Url::parse(&asset.browser_download_url).ok()?;
            if !is_trusted_download_url(&parsed) {
                return None;
            }
            Some(VerifiedUpdate {
                asset_name: asset.name.clone(),
                download_url: asset.browser_download_url.clone(),
                checksums_url,
            })
        })
    } else {
        None
    };

    let download_url = verified.as_ref().map(|v| v.download_url.clone());

    if let Ok(mut guard) = state.0.lock() {
        *guard = verified;
    }

    Ok(UpdateInfo {
        has_update,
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
pub async fn install_update(
    app: AppHandle,
    state: State<'_, VerifiedUpdateState>,
) -> Result<(), String> {
    let verified = state
        .0
        .lock()
        .map_err(|_| "Updater state lock poisoned.".to_string())?
        .clone()
        .ok_or_else(|| "No verified update available. Please check for updates again.".to_string())?;

    let checksums_url = verified.checksums_url.as_deref().ok_or_else(|| {
        "Release is missing SHA256SUMS.txt verification file. Please download manually from GitHub Releases."
            .to_string()
    })?;

    let download_url = reqwest::Url::parse(&verified.download_url)
        .map_err(|_| "Invalid update download URL.".to_string())?;
    if !is_trusted_download_url(&download_url) {
        return Err("Blocked untrusted update download host.".into());
    }

    let client = build_download_client()?;

    // 1. Fetch and parse expected SHA-256 digest from the official release's SHA256SUMS.txt
    let expected_sha256 =
        fetch_expected_sha256(&client, checksums_url, &verified.asset_name).await?;

    // 2. Stream the installer with a 250 MB size cap while hashing incrementally
    let mut resp = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {}", e))?
        .error_for_status()
        .map_err(|e| format!("Download returned error: {}", e))?;

    if !is_trusted_download_url(resp.url()) {
        return Err("Blocked redirect to untrusted host during download.".into());
    }
    if resp
        .content_length()
        .is_some_and(|len| len > MAX_UPDATE_DOWNLOAD_BYTES)
    {
        return Err("Update installer exceeds the 250 MB safety limit.".into());
    }

    let (part_path, final_path) = unique_download_paths(&verified.asset_name);
    let mut file =
        File::create(&part_path).map_err(|e| format!("Cannot create temp file: {}", e))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;

    let stream_res: Result<(), String> = async {
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Failed reading installer stream: {}", e))?
        {
            downloaded = downloaded.saturating_add(chunk.len() as u64);
            if downloaded > MAX_UPDATE_DOWNLOAD_BYTES {
                return Err("Update installer exceeds the 250 MB safety limit.".into());
            }
            hasher.update(&chunk);
            file.write_all(&chunk)
                .map_err(|e| format!("Failed writing installer: {}", e))?;
        }
        file.flush()
            .map_err(|e| format!("Failed flushing installer: {}", e))?;
        Ok(())
    }
    .await;

    drop(file);

    if let Err(err) = stream_res {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }

    // 3. Verify SHA-256 digest before renaming or executing anything
    let actual_sha256: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();

    if actual_sha256 != expected_sha256 {
        let _ = fs::remove_file(&part_path);
        return Err("Installer SHA-256 checksum verification failed. File was discarded.".into());
    }

    if let Err(e) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        return Err(format!("Cannot finalize verified installer: {}", e));
    }

    let lower_name = verified.asset_name.to_ascii_lowercase();

    #[cfg(target_os = "windows")]
    {
        if lower_name.ends_with(".msi") {
            Command::new("msiexec")
                .args(["/i", &final_path.to_string_lossy()])
                .spawn()
                .map_err(|e| format!("Failed to launch MSI installer: {}", e))?;
        } else {
            Command::new(&final_path)
                .spawn()
                .map_err(|e| format!("Failed to launch installer: {}", e))?;
        }
        app.exit(0);
    }

    #[cfg(target_os = "macos")]
    {
        let _ = lower_name;
        Command::new("open")
            .arg(&final_path)
            .spawn()
            .map_err(|e| format!("Failed to mount DMG installer: {}", e))?;
        let _ = app;
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        if lower_name.ends_with(".appimage") {
            let _ = fs::set_permissions(&final_path, fs::Permissions::from_mode(0o755));
            let dir = final_path
                .parent()
                .unwrap_or_else(|| std::path::Path::new("/tmp"));
            Command::new("xdg-open")
                .arg(dir)
                .spawn()
                .map_err(|e| format!("Failed to reveal AppImage: {}", e))?;
        } else {
            Command::new("xdg-open")
                .arg(&final_path)
                .spawn()
                .map_err(|e| format!("Failed to open package: {}", e))?;
        }
        let _ = app;
    }

    Ok(())
}