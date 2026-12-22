//! GitHub public `latest.json` auto-updater for Wiggle.
//!
//! Checks the public GitHub release manifest on launch, streams updates over HTTPS
//! with strict host allowlisting, verifies optional SHA-256 & byte size, and safely
//! hands off verified installers for self-update and relaunch.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Primary public GitHub release manifest URL (attached to every tagged release).
pub const DEFAULT_MANIFEST_URL: &str =
    "https://github.com/Tervixa-corp/wigglecode/releases/latest/download/latest.json";

/// Fallback public raw manifest URL on `main` (used if the release asset returns 404).
pub const FALLBACK_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/Tervixa-corp/wigglecode/main/latest.json";

/// Canonical public releases page URL for manual fallback links.
pub const DEFAULT_RELEASES_PAGE_URL: &str =
    "https://github.com/Tervixa-corp/wigglecode/releases/latest";

/// Hard upper bound for a single downloaded installer/archive (1 GiB).
pub const MAX_UPDATE_BYTES: u64 = 1024 * 1024 * 1024;

const ALLOWED_HTTPS_HOSTS: &[&str] = &[
    "github.com",
    "raw.githubusercontent.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

const ALLOWED_EXTENSIONS: &[&str] = &[".exe", ".zip", ".dmg", ".appimage", ".deb", ".tar.gz"];

/// One platform-specific downloadable artifact inside `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformAsset {
    #[serde(alias = "browser_download_url")]
    pub url: String,
    #[serde(default, alias = "checksum")]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

/// Parsed `latest.json` update manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    #[serde(default, alias = "tag_name")]
    pub version: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default, alias = "body")]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
    #[serde(default)]
    pub release_url: String,
    #[serde(default)]
    pub platforms: BTreeMap<String, PlatformAsset>,
}

/// Concrete update ready to download for the current OS and CPU architecture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub current_version: String,
    pub latest_version: String,
    pub tag: String,
    pub notes: String,
    pub pub_date: String,
    pub release_url: String,
    pub asset: PlatformAsset,
    pub asset_name: String,
}

/// Outcome of checking `latest.json` against the running version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate {
        current_version: String,
        latest_version: String,
    },
    UpdateAvailable(AvailableUpdate),
    /// Manifest URLs returned HTTP 404 (for example before a release publishes `latest.json`).
    ManifestUnavailable,
}

/// Streaming progress updates emitted while downloading and verifying an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateProgress {
    Started {
        total_bytes: u64,
    },
    Chunk {
        downloaded: u64,
        total_bytes: u64,
        percent: i32,
    },
    Verifying,
    Ready {
        file_path: PathBuf,
        sha256: String,
        total_bytes: u64,
    },
    Cancelled,
    Error(String),
}

/// Parsed semantic version tuple `(major, minor, patch, prerelease)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let without_build = without_v.split('+').next().unwrap_or(without_v);
        let (core, pre) = match without_build.split_once('-') {
            Some((c, p)) => (c.trim(), Some(p.trim().to_string()).filter(|s| !s.is_empty())),
            None => (without_build.trim(), None),
        };
        if core.is_empty() {
            return None;
        }
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = match parts.next() {
            Some(s) => s.parse::<u64>().ok()?,
            None => 0,
        };
        let patch = match parts.next() {
            Some(s) => s.parse::<u64>().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn is_newer_than(&self, other: &Self) -> bool {
        match (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => match (&self.pre, &other.pre) {
                (None, Some(_)) => true,
                (Some(_), None) | (None, None) => false,
                (Some(a), Some(b)) => compare_prerelease(a, b) == std::cmp::Ordering::Greater,
            },
        }
    }
}

fn compare_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.split('.');
    let mut bi = b.split('.');
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) => {
                if x == y {
                    continue;
                }
                match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(nx), Ok(ny)) => return nx.cmp(&ny),
                    (Ok(_), Err(_)) => return std::cmp::Ordering::Less,
                    (Err(_), Ok(_)) => return std::cmp::Ordering::Greater,
                    (Err(_), Err(_)) => return x.cmp(y),
                }
            }
        }
    }
}

/// Returns `true` when `latest` parses to a strictly higher SemVer than `current`.
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (SemVer::parse(latest), SemVer::parse(current)) {
        (Some(l), Some(c)) => l.is_newer_than(&c),
        _ => false,
    }
}

/// Normalize a manifest version string (strips leading `v`/`V`).
pub fn normalize_version(raw: &str) -> String {
    let t = raw.trim();
    t.strip_prefix('v')
        .or_else(|| t.strip_prefix('V'))
        .unwrap_or(t)
        .to_string()
}

/// Normalize an optional SHA-256 string (strips optional `sha256:` prefix and validates 64 hex chars).
pub fn normalize_sha256(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    let hex = s
        .strip_prefix("sha256:")
        .or_else(|| s.strip_prefix("SHA256:"))
        .unwrap_or(s)
        .trim();
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex.to_ascii_lowercase())
    } else {
        None
    }
}

/// Validate that a URL is HTTPS on an explicitly allowlisted GitHub host with no credentials or custom port.
pub fn validate_github_https_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("invalid update URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("update URL must use HTTPS".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("update URL must not contain embedded credentials".to_string());
    }
    if parsed.port().is_some() {
        return Err("update URL must use the default HTTPS port".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "update URL is missing a hostname".to_string())?
        .to_ascii_lowercase();
    if !ALLOWED_HTTPS_HOSTS.contains(&host.as_str()) {
        return Err(format!("update URL host '{host}' is not allowlisted"));
    }
    Ok(parsed)
}

/// Extract and validate a safe single-segment filename from a download URL.
pub fn sanitize_asset_filename(raw_url: &str, version: &str) -> Result<String, String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|e| format!("invalid asset URL: {e}"))?;
    let candidate = parsed
        .path_segments()
        .and_then(|mut s| s.next_back())
        .unwrap_or("")
        .trim();
    let cleaned: String = candidate
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if cleaned.is_empty() || cleaned.starts_with('.') || cleaned.contains("..") {
        return Err("invalid update asset filename".to_string());
    }
    let lower = cleaned.to_ascii_lowercase();
    if !ALLOWED_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return Err(format!("unsupported update asset format: {cleaned}"));
    }
    let ver_clean: String = normalize_version(version)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if !ver_clean.is_empty() && !cleaned.contains(&ver_clean) {
        return Ok(format!("{ver_clean}-{cleaned}"));
    }
    Ok(cleaned)
}

/// Ordered candidate manifest keys for the running OS and architecture.
pub fn current_platform_keys() -> &'static [&'static str] {
    platform_keys_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Pure helper mapping `(os, arch)` to preferred `latest.json` platform keys.
pub fn platform_keys_for(os: &str, arch: &str) -> &'static [&'static str] {
    match (os, arch) {
        ("windows", "x86_64") => &[
            "windows-x86_64",
            "windows-x64",
            "win32-x64",
            "windows-x86_64-portable",
        ],
        ("windows", "aarch64") => &[
            "windows-aarch64",
            "windows-arm64",
            "windows-x86_64",
            "windows-x64",
        ],
        ("macos", "aarch64") => &[
            "darwin-aarch64",
            "macos-arm64",
            "darwin-aarch64-zip",
        ],
        ("macos", "x86_64") => &[
            "darwin-x86_64",
            "macos-x64",
            "darwin-x86_64-zip",
        ],
        ("linux", "x86_64") => &[
            "linux-x86_64",
            "linux-x64",
            "linux-x86_64-appimage",
            "linux-x86_64-deb",
            "linux-x86_64-targz",
        ],
        ("linux", "aarch64") => &[
            "linux-aarch64",
            "linux-arm64",
            "linux-aarch64-appimage",
        ],
        _ => &[],
    }
}

/// Pick the best platform asset for `(os, arch)` from a parsed manifest.
pub fn select_platform_asset<'a>(
    manifest: &'a UpdateManifest,
    os: &str,
    arch: &str,
) -> Option<&'a PlatformAsset> {
    for key in platform_keys_for(os, arch) {
        if let Some(asset) = manifest.platforms.get(*key) {
            return Some(asset);
        }
    }
    None
}

/// Parse a `latest.json` payload and evaluate whether an update is available for `(os, arch)`.
pub fn evaluate_manifest(
    raw_json: &str,
    current_version: &str,
    os: &str,
    arch: &str,
) -> Result<UpdateCheckResult, String> {
    let manifest: UpdateManifest =
        serde_json::from_str(raw_json).map_err(|e| format!("invalid latest.json: {e}"))?;
    let raw_latest = if !manifest.version.trim().is_empty() {
        manifest.version.as_str()
    } else {
        manifest.tag.as_str()
    };
    let latest_version = normalize_version(raw_latest);
    if SemVer::parse(&latest_version).is_none() {
        return Err(format!("invalid version in latest.json: '{raw_latest}'"));
    }
    if !is_newer_version(&latest_version, current_version) {
        return Ok(UpdateCheckResult::UpToDate {
            current_version: normalize_version(current_version),
            latest_version,
        });
    }
    let asset = select_platform_asset(&manifest, os, arch)
        .ok_or_else(|| format!("no release asset published for {os}-{arch}"))?
        .clone();
    validate_github_https_url(&asset.url)?;
    let asset_name = sanitize_asset_filename(&asset.url, &latest_version)?;
    let normalized_asset = PlatformAsset {
        url: asset.url.trim().to_string(),
        sha256: normalize_sha256(asset.sha256.as_deref()),
        size: asset.size.filter(|s| *s > 0 && *s <= MAX_UPDATE_BYTES),
    };
    let tag = if manifest.tag.trim().is_empty() {
        format!("v{latest_version}")
    } else {
        manifest.tag.trim().to_string()
    };
    let release_url = if validate_github_https_url(&manifest.release_url).is_ok() {
        manifest.release_url.trim().to_string()
    } else {
        DEFAULT_RELEASES_PAGE_URL.to_string()
    };
    let notes = truncate_notes(&manifest.notes, 4000);
    Ok(UpdateCheckResult::UpdateAvailable(AvailableUpdate {
        current_version: normalize_version(current_version),
        latest_version,
        tag,
        notes,
        pub_date: manifest.pub_date.trim().to_string(),
        release_url,
        asset: normalized_asset,
        asset_name,
    }))
}

fn truncate_notes(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push_str("\n…");
    out
}

/// Format byte sizes for UI progress strings (e.g. `42.1 MB / 121.0 MB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Dedicated temporary directory storing downloaded updates.
pub fn update_cache_dir() -> PathBuf {
    std::env::temp_dir().join("wiggle-updates")
}

fn build_client(current_version: &str, timeout: Duration) -> Result<Client, String> {
    let policy = Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects while contacting update server");
        }
        match validate_github_https_url(attempt.url().as_str()) {
            Ok(_) => attempt.follow(),
            Err(err) => attempt.error(err),
        }
    });
    Client::builder()
        .user_agent(format!("wigglecode/{}", normalize_version(current_version)))
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout)
        .redirect(policy)
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

fn candidate_manifest_urls() -> Vec<String> {
    if let Ok(custom) = std::env::var("WIGGLE_UPDATE_MANIFEST_URL") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return vec![trimmed.to_string()];
        }
    }
    vec![
        DEFAULT_MANIFEST_URL.to_string(),
        FALLBACK_MANIFEST_URL.to_string(),
    ]
}

fn run_blocking<F, T>(fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>> + Send + 'static,
    T: Send + 'static,
{
    let exec = move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("failed to create updater runtime: {e}"))?;
        rt.block_on(fut)
    };
    if tokio::runtime::Handle::try_current().is_ok() {
        std::thread::spawn(exec)
            .join()
            .map_err(|_| "updater worker thread panicked".to_string())?
    } else {
        exec()
    }
}

/// Check the public GitHub `latest.json` manifest synchronously (safe on background threads).
pub fn check_for_update_blocking(current_version: &str) -> Result<UpdateCheckResult, String> {
    let ver = current_version.to_string();
    run_blocking(check_for_update_async(ver))
}

async fn check_for_update_async(current_version: String) -> Result<UpdateCheckResult, String> {
    let client = build_client(&current_version, Duration::from_secs(15))?;
    let urls = candidate_manifest_urls();
    let mut last_err: Option<String> = None;
    let mut saw_not_found = false;

    for url in urls {
        if let Err(err) = validate_github_https_url(&url) {
            last_err = Some(err);
            continue;
        }
        let resp = match client
            .get(&url)
            .header("Accept", "application/json")
            .header("Cache-Control", "no-cache")
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = Some(format!("could not reach update server: {e}"));
                continue;
            }
        };
        if resp.status() == StatusCode::NOT_FOUND {
            saw_not_found = true;
            continue;
        }
        if !resp.status().is_success() {
            last_err = Some(format!("update check returned HTTP {}", resp.status().as_u16()));
            continue;
        }
        let body = resp
            .text()
            .await
            .map_err(|e| format!("failed reading latest.json: {e}"))?;
        if body.len() > 2 * 1024 * 1024 {
            return Err("latest.json exceeded maximum size limit".to_string());
        }
        return evaluate_manifest(
            &body,
            &current_version,
            std::env::consts::OS,
            std::env::consts::ARCH,
        );
    }

    if saw_not_found && last_err.is_none() {
        Ok(UpdateCheckResult::ManifestUnavailable)
    } else if let Some(err) = last_err {
        Err(err)
    } else {
        Ok(UpdateCheckResult::ManifestUnavailable)
    }
}

/// Stream, verify (size + SHA-256), and atomically save the update asset synchronously.
pub fn download_update_blocking(
    update: &AvailableUpdate,
    cancel: Arc<AtomicBool>,
    on_progress: impl Fn(UpdateProgress) + Send + Sync + 'static,
) -> Result<PathBuf, String> {
    let upd = update.clone();
    run_blocking(download_update_async(upd, cancel, Arc::new(on_progress)))
}

async fn download_update_async(
    update: AvailableUpdate,
    cancel: Arc<AtomicBool>,
    on_progress: Arc<dyn Fn(UpdateProgress) + Send + Sync>,
) -> Result<PathBuf, String> {
    validate_github_https_url(&update.asset.url)?;
    let safe_name = sanitize_asset_filename(&update.asset.url, &update.latest_version)?;
    let dir = update_cache_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create update cache dir: {e}"))?;
    let final_path = dir.join(&safe_name);
    let part_path = dir.join(format!("{safe_name}.part"));
    let _ = std::fs::remove_file(&part_path);

    let client = build_client(&update.current_version, Duration::from_secs(900))?;
    let resp = client
        .get(&update.asset.url)
        .send()
        .await
        .map_err(|e| format!("download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "download failed with HTTP {}",
            resp.status().as_u16()
        ));
    }

    let total_bytes = resp
        .content_length()
        .or(update.asset.size)
        .unwrap_or(0);
    if total_bytes > MAX_UPDATE_BYTES {
        return Err("update asset exceeds 1 GB safety limit".to_string());
    }
    on_progress(UpdateProgress::Started { total_bytes });

    let mut file = std::fs::File::create(&part_path)
        .map_err(|e| format!("failed to create temporary update file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut last_pct: i32 = -1;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            let _ = std::fs::remove_file(&part_path);
            on_progress(UpdateProgress::Cancelled);
            return Err("download cancelled".to_string());
        }
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                drop(file);
                let _ = std::fs::remove_file(&part_path);
                return Err(format!("download stream interrupted: {e}"));
            }
        };
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_UPDATE_BYTES {
            drop(file);
            let _ = std::fs::remove_file(&part_path);
            return Err("update asset exceeded 1 GB safety limit".to_string());
        }
        use std::io::Write;
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = std::fs::remove_file(&part_path);
            return Err(format!("failed writing update file: {e}"));
        }
        hasher.update(&chunk);

        let pct = if total_bytes > 0 {
            ((downloaded.saturating_mul(100)) / total_bytes).min(100) as i32
        } else {
            0
        };
        if pct != last_pct || last_emit.elapsed() >= Duration::from_millis(90) {
            last_pct = pct;
            last_emit = Instant::now();
            on_progress(UpdateProgress::Chunk {
                downloaded,
                total_bytes,
                percent: pct,
            });
        }
    }

    use std::io::Write;
    file.flush()
        .map_err(|e| format!("failed flushing update file: {e}"))?;
    drop(file);

    on_progress(UpdateProgress::Verifying);

    if let Some(expected_size) = update.asset.size {
        if downloaded != expected_size {
            let _ = std::fs::remove_file(&part_path);
            return Err(format!(
                "downloaded size mismatch (got {downloaded} bytes, expected {expected_size})"
            ));
        }
    }

    let digest_hex = format!("{:x}", hasher.finalize());
    if let Some(expected_sha) = normalize_sha256(update.asset.sha256.as_deref()) {
        if !constant_time_eq(digest_hex.as_bytes(), expected_sha.as_bytes()) {
            let _ = std::fs::remove_file(&part_path);
            return Err("SHA-256 checksum mismatch — download discarded for safety".to_string());
        }
    }

    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&part_path, &final_path)
        .map_err(|e| format!("failed finalizing update file: {e}"))?;

    on_progress(UpdateProgress::Ready {
        file_path: final_path.clone(),
        sha256: digest_hex,
        total_bytes: downloaded,
    });
    Ok(final_path)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Ensure the file we are about to execute resides directly inside `update_cache_dir()`.
fn verify_path_in_cache_dir(path: &Path) -> Result<PathBuf, String> {
    if !path.is_file() {
        return Err("downloaded update file is missing".to_string());
    }
    let cache = std::fs::canonicalize(update_cache_dir())
        .map_err(|e| format!("failed resolving update cache dir: {e}"))?;
    let target = std::fs::canonicalize(path)
        .map_err(|e| format!("failed resolving update file path: {e}"))?;
    let rel = target
        .strip_prefix(&cache)
        .map_err(|_| "refusing to launch file outside update cache directory".to_string())?;
    let mut comps = rel.components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(target),
        _ => Err("invalid update file location".to_string()),
    }
}

/// Launch the downloaded installer and detach so the running app can exit cleanly.
///
/// Returns `Ok(true)` when the caller should exit the running app so the installer
/// can replace files cleanly (Windows silent NSIS self-update + auto-relaunch),
/// or `Ok(false)` when the OS opened an archive/installer package externally.
pub fn launch_installer_and_detach(path: &Path) -> Result<bool, String> {
    let verified = verify_path_in_cache_dir(path)?;
    let lower = verified
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;

        if lower.ends_with(".exe") {
            let current_exe = std::env::current_exe()
                .map_err(|e| format!("failed locating running executable: {e}"))?;
            let target_relaunch = std::env::var_os("LOCALAPPDATA")
                .map(|la| PathBuf::from(la).join("Programs").join("Wiggle").join("Wiggle.exe"))
                .filter(|p| p.exists())
                .unwrap_or(current_exe);

            let script = concat!(
                "Start-Sleep -Milliseconds 900; ",
                "$p = Start-Process -FilePath $env:WIGGLE_INSTALLER_PATH -ArgumentList '/S' -Wait -PassThru; ",
                "if ($env:WIGGLE_APP_EXE -and (Test-Path -LiteralPath $env:WIGGLE_APP_EXE)) { ",
                "Start-Process -FilePath $env:WIGGLE_APP_EXE ",
                "}"
            );
            std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
                .env("WIGGLE_INSTALLER_PATH", &verified)
                .env("WIGGLE_APP_EXE", &target_relaunch)
                .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
                .spawn()
                .map_err(|e| format!("failed launching silent installer: {e}"))?;
            return Ok(true);
        }

        if lower.ends_with(".zip") {
            let mut arg = std::ffi::OsString::from("/select,");
            arg.push(&verified);
            std::process::Command::new("explorer.exe")
                .arg(arg)
                .spawn()
                .map_err(|e| format!("failed opening update folder: {e}"))?;
            return Ok(false);
        }
        Err(format!("unsupported Windows update file: {lower}"))
    }

    #[cfg(target_os = "macos")]
    {
        if lower.ends_with(".dmg") || lower.ends_with(".zip") {
            std::process::Command::new("open")
                .arg(&verified)
                .spawn()
                .map_err(|e| format!("failed opening update package: {e}"))?;
            return Ok(false);
        }
        Err(format!("unsupported macOS update file: {lower}"))
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        if lower.ends_with(".appimage") {
            let mut perms = std::fs::metadata(&verified)
                .map_err(|e| format!("stat failed: {e}"))?
                .permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&verified, perms);
            std::process::Command::new(&verified)
                .spawn()
                .map_err(|e| format!("failed launching AppImage: {e}"))?;
            return Ok(true);
        }
        if lower.ends_with(".deb") || lower.ends_with(".tar.gz") {
            std::process::Command::new("xdg-open")
                .arg(&verified)
                .spawn()
                .map_err(|e| format!("failed opening update package: {e}"))?;
            return Ok(false);
        }
        Err(format!("unsupported Linux update file: {lower}"))
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = lower;
        Err("automatic install is not supported on this platform".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_compares_numeric_and_prerelease_correctly() {
        assert!(is_newer_version("1.2.1", "1.2.0"));
        assert!(is_newer_version("v1.10.0", "1.9.9"));
        assert!(is_newer_version("2.0.0", "1.99.99"));
        assert!(is_newer_version("1.2.0", "1.2.0-beta.1"));
        assert!(is_newer_version("1.2.0-beta.10", "1.2.0-beta.2"));
        assert!(!is_newer_version("1.2.0", "1.2.0"));
        assert!(!is_newer_version("v1.1.9", "1.2.0"));
        assert!(!is_newer_version("1.2.0-rc.1", "1.2.0"));
        assert!(!is_newer_version("not-a-version", "1.2.0"));
    }

    #[test]
    fn validates_github_https_urls_strictly() {
        assert!(validate_github_https_url(DEFAULT_MANIFEST_URL).is_ok());
        assert!(validate_github_https_url(FALLBACK_MANIFEST_URL).is_ok());
        assert!(validate_github_https_url("https://objects.githubusercontent.com/abc/Wiggle.exe").is_ok());
        assert!(validate_github_https_url("http://github.com/Tervixa-corp/wigglecode/releases/latest/download/latest.json").is_err());
        assert!(validate_github_https_url("https://evil.example.com/Wiggle-2.0.0-Setup.exe").is_err());
        assert!(validate_github_https_url("https://user:pass@github.com/a/b.exe").is_err());
        assert!(validate_github_https_url("https://github.com:8443/a/b.exe").is_err());
    }

    #[test]
    fn sanitizes_asset_filenames_and_rejects_bad_extensions() {
        assert_eq!(
            sanitize_asset_filename(
                "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-1.3.0-Setup.exe",
                "1.3.0"
            ).unwrap(),
            "Wiggle-1.3.0-Setup.exe"
        );
        assert_eq!(
            sanitize_asset_filename(
                "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-Linux-x64.tar.gz",
                "1.3.0"
            ).unwrap(),
            "1.3.0-Wiggle-Linux-x64.tar.gz"
        );
        assert!(sanitize_asset_filename("https://github.com/x/y/evil.ps1", "1.3.0").is_err());
        assert!(sanitize_asset_filename("https://github.com/x/y/..hidden.exe", "1.3.0").is_err());
    }

    #[test]
    fn evaluates_latest_json_for_each_platform() {
        let manifest = r#"{
            "version": "1.3.0",
            "tag": "v1.3.0",
            "notes": "Auto-updater shipped.",
            "pub_date": "2026-12-22T03:00:00Z",
            "release_url": "https://github.com/Tervixa-corp/wigglecode/releases/tag/v1.3.0",
            "platforms": {
                "windows-x86_64": {
                    "url": "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-1.3.0-Setup.exe",
                    "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "size": 12345
                },
                "darwin-aarch64": {
                    "url": "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-1.3.0-macOS-arm64.dmg"
                },
                "linux-x86_64": {
                    "url": "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-1.3.0-Linux-x64.AppImage"
                }
            }
        }"#;

        match evaluate_manifest(manifest, "1.2.0", "windows", "x86_64").unwrap() {
            UpdateCheckResult::UpdateAvailable(u) => {
                assert_eq!(u.latest_version, "1.3.0");
                assert_eq!(u.tag, "v1.3.0");
                assert_eq!(u.asset_name, "Wiggle-1.3.0-Setup.exe");
                assert_eq!(u.asset.size, Some(12345));
                assert!(u.asset.sha256.is_some());
            }
            other => panic!("expected update available, got {other:?}"),
        }

        match evaluate_manifest(manifest, "1.3.0", "windows", "x86_64").unwrap() {
            UpdateCheckResult::UpToDate { latest_version, .. } => {
                assert_eq!(latest_version, "1.3.0");
            }
            other => panic!("expected up to date, got {other:?}"),
        }

        assert!(matches!(
            evaluate_manifest(manifest, "1.2.0", "macos", "aarch64").unwrap(),
            UpdateCheckResult::UpdateAvailable(_)
        ));
        assert!(matches!(
            evaluate_manifest(manifest, "1.2.0", "linux", "x86_64").unwrap(),
            UpdateCheckResult::UpdateAvailable(_)
        ));
    }

    #[test]
    fn formats_bytes_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn normalizes_sha256_and_rejects_bad_hex() {
        let valid = "sha256:0123456789ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            normalize_sha256(Some(valid)).as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(normalize_sha256(Some("too-short")).is_none());
        assert!(normalize_sha256(None).is_none());
    }
}
