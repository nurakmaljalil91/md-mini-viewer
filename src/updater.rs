use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/nurakmaljalil91/md-mini-viewer/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/nurakmaljalil91/md-mini-viewer/releases";
const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("network request failed: {0}")]
    Network(#[from] reqwest::Error),
    #[error("unexpected HTTP status {0}")]
    HttpStatus(u16),
    #[error("invalid version string: {0}")]
    InvalidVersion(String),
    #[error("no installer available for {os}")]
    NoCompatibleAsset { os: &'static str },
    #[error("checksum mismatch (expected {expected}, got {actual})")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("invalid asset filename")]
    InvalidAssetName,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to launch installer: {0}")]
    LaunchFailed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub release_notes: String,
    pub asset_name: String,
    pub download_url: String,
    pub asset_size: u64,
    pub checksums_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading {
        version: String,
    },
    ReadyToInstall {
        version: String,
        installer_path: PathBuf,
    },
    Error(String),
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

fn build_client(timeout: Duration) -> Result<reqwest::Client, UpdateError> {
    let client = reqwest::Client::builder()
        .user_agent(format!("md-mini-viewer/{CURRENT_VERSION}"))
        .timeout(timeout)
        .build()?;
    Ok(client)
}

/// Checks GitHub Releases for a version newer than [`CURRENT_VERSION`].
///
/// Returns `Ok(None)` if already up to date or if no release has been published yet.
pub async fn check_for_update() -> Result<Option<UpdateInfo>, UpdateError> {
    let client = build_client(Duration::from_secs(15))?;
    let response = client
        .get(RELEASES_API_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?;

    if response.status().as_u16() == 404 {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(UpdateError::HttpStatus(response.status().as_u16()));
    }

    let release: GitHubRelease = response.json().await?;
    if release.draft || release.prerelease {
        return Ok(None);
    }

    let Some(latest_version) = is_newer_version(&release.tag_name, CURRENT_VERSION)? else {
        return Ok(None);
    };

    let target_os = std::env::consts::OS;
    let target_arch = std::env::consts::ARCH;
    let asset = select_asset_for_platform(&release.assets, target_os, target_arch)
        .ok_or(UpdateError::NoCompatibleAsset { os: target_os })?;

    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(CHECKSUMS_ASSET_NAME))
        .map(|a| a.browser_download_url.clone());

    Ok(Some(UpdateInfo {
        version: latest_version.to_string(),
        tag: release.tag_name,
        release_url: release.html_url,
        release_notes: release.body,
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        checksums_url,
    }))
}

/// Downloads the update installer to a temporary directory and verifies its SHA-256 checksum
/// when `SHA256SUMS.txt` is attached to the release.
pub async fn download_update(info: &UpdateInfo) -> Result<PathBuf, UpdateError> {
    let safe_name = sanitize_asset_name(&info.asset_name)?;
    let client = build_client(Duration::from_secs(180))?;

    let resp = client.get(&info.download_url).send().await?;
    if !resp.status().is_success() {
        return Err(UpdateError::HttpStatus(resp.status().as_u16()));
    }
    let bytes = resp.bytes().await?;

    if let Some(checksums_url) = &info.checksums_url {
        let sum_resp = client.get(checksums_url).send().await?;
        if sum_resp.status().is_success() {
            let sum_text = sum_resp.text().await?;
            if let Some(expected) = parse_sha256_for_asset(&sum_text, &info.asset_name) {
                let actual = compute_sha256_hex(&bytes);
                if !actual.eq_ignore_ascii_case(&expected) {
                    return Err(UpdateError::ChecksumMismatch { expected, actual });
                }
            }
        }
    }

    let update_dir = std::env::temp_dir().join("md-mini-viewer-update");
    tokio::fs::create_dir_all(&update_dir).await?;
    let dest = update_dir.join(safe_name);
    tokio::fs::write(&dest, &bytes).await?;

    #[cfg(unix)]
    if dest
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("appimage"))
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        tokio::fs::set_permissions(&dest, perms).await?;
    }

    Ok(dest)
}

/// Launches the downloaded platform installer so the user can complete installation.
pub fn launch_installer(installer_path: &Path) -> Result<(), UpdateError> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new(installer_path)
            .spawn()
            .map_err(|e| UpdateError::LaunchFailed(e.to_string()))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(installer_path)
            .spawn()
            .map_err(|e| UpdateError::LaunchFailed(e.to_string()))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let is_appimage = installer_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("appimage"));
        if is_appimage {
            std::process::Command::new(installer_path)
                .spawn()
                .map_err(|e| UpdateError::LaunchFailed(e.to_string()))?;
        } else {
            std::process::Command::new("xdg-open")
                .arg(installer_path)
                .spawn()
                .map_err(|e| UpdateError::LaunchFailed(e.to_string()))?;
        }
        Ok(())
    }
}

fn sanitize_asset_name(name: &str) -> Result<String, UpdateError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(UpdateError::InvalidAssetName);
    }
    Ok(trimmed.to_string())
}

fn is_newer_version(latest_tag: &str, current: &str) -> Result<Option<Version>, UpdateError> {
    let latest_str = latest_tag.trim().trim_start_matches(['v', 'V']);
    let current_str = current.trim().trim_start_matches(['v', 'V']);
    let latest = Version::parse(latest_str)
        .map_err(|_| UpdateError::InvalidVersion(latest_tag.to_string()))?;
    let current = Version::parse(current_str)
        .map_err(|_| UpdateError::InvalidVersion(current.to_string()))?;

    if latest > current {
        Ok(Some(latest))
    } else {
        Ok(None)
    }
}

fn select_asset_for_platform<'a>(
    assets: &'a [ReleaseAsset],
    target_os: &str,
    target_arch: &str,
) -> Option<&'a ReleaseAsset> {
    let arch_hints: &[&str] = match target_arch {
        "aarch64" => &["aarch64", "arm64"],
        "x86_64" => &["x86_64", "x64", "amd64"],
        _ => &[],
    };

    let matches_arch = |name: &str| {
        let lower = name.to_ascii_lowercase();
        arch_hints.iter().any(|h| lower.contains(h))
    };

    match target_os {
        "windows" => assets
            .iter()
            .find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.ends_with(".exe") && matches_arch(&n)
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".msi"))
            }),
        "macos" => assets
            .iter()
            .find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.ends_with(".dmg") && matches_arch(&n)
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".dmg"))
            }),
        "linux" => assets
            .iter()
            .find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.ends_with(".appimage") && matches_arch(&n)
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".appimage"))
            })
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_ascii_lowercase().ends_with(".deb"))
            }),
        _ => None,
    }
}

fn parse_sha256_for_asset(sums_content: &str, asset_name: &str) -> Option<String> {
    for line in sums_content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let hash = parts.next()?.trim();
        let raw_file = parts.next()?.trim().trim_start_matches('*');
        let file_name = raw_file.rsplit(['/', '\\']).next().unwrap_or(raw_file);

        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && file_name.eq_ignore_ascii_case(asset_name)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn compute_sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> ReleaseAsset {
        ReleaseAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.com/{name}"),
            size: 1024,
        }
    }

    #[test]
    fn compares_semver_tags_correctly() {
        assert_eq!(
            is_newer_version("v0.2.0", "0.1.0").unwrap(),
            Some(Version::new(0, 2, 0))
        );
        assert_eq!(is_newer_version("v0.1.0", "0.1.0").unwrap(), None);
        assert_eq!(is_newer_version("0.0.9", "0.1.0").unwrap(), None);
        assert!(is_newer_version("not-a-version", "0.1.0").is_err());
    }

    #[test]
    fn selects_expected_platform_assets() {
        let assets = vec![
            asset("md-mini-viewer_0.2.0_x64-setup.exe"),
            asset("md-mini-viewer_0.2.0_aarch64.dmg"),
            asset("md-mini-viewer_0.2.0_amd64.AppImage"),
            asset("md-mini-viewer_0.2.0_amd64.deb"),
            asset("SHA256SUMS.txt"),
        ];

        assert_eq!(
            select_asset_for_platform(&assets, "windows", "x86_64")
                .unwrap()
                .name,
            "md-mini-viewer_0.2.0_x64-setup.exe"
        );
        assert_eq!(
            select_asset_for_platform(&assets, "macos", "aarch64")
                .unwrap()
                .name,
            "md-mini-viewer_0.2.0_aarch64.dmg"
        );
        assert_eq!(
            select_asset_for_platform(&assets, "linux", "x86_64")
                .unwrap()
                .name,
            "md-mini-viewer_0.2.0_amd64.AppImage"
        );
    }

    #[test]
    fn parses_sha256sums_and_computes_digest() {
        let digest = compute_sha256_hex(b"hello world");
        assert_eq!(
            digest,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );

        let sums = format!(
            "# comment\n{digest}  dist/md-mini-viewer_0.2.0_x64-setup.exe\n\
             aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa *other.dmg\n"
        );
        assert_eq!(
            parse_sha256_for_asset(&sums, "md-mini-viewer_0.2.0_x64-setup.exe"),
            Some(digest)
        );
        assert_eq!(parse_sha256_for_asset(&sums, "missing.exe"), None);
    }

    #[test]
    fn rejects_unsafe_asset_names() {
        assert!(sanitize_asset_name("../evil.exe").is_err());
        assert!(sanitize_asset_name("dir/evil.exe").is_err());
        assert!(sanitize_asset_name("dir\\evil.exe").is_err());
        assert!(sanitize_asset_name("").is_err());
        assert_eq!(
            sanitize_asset_name("md-mini-viewer_0.2.0_x64-setup.exe").unwrap(),
            "md-mini-viewer_0.2.0_x64-setup.exe"
        );
    }
}
