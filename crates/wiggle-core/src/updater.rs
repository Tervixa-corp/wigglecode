//! GitHub public `latest.json` auto-updater for Wiggle.
//!
//! Checks the public GitHub release manifest on launch, streams updates over HTTPS
//! with strict host allowlisting, verifies optional SHA-256 & byte size, and safely
//! hands off verified installers for self-update and relaunch.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

const REPO_HOSTS: &[&str] = &["github.com", "raw.githubusercontent.com"];
const REPO_PATH_PREFIX: &str = "/Tervixa-corp/wigglecode/";
const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;
const MAX_ASSET_FILENAME_LEN: usize = 200;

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
            Some((c, p)) => {
                if p.is_empty() || !is_valid_prerelease(p) {
                    return None;
                }
                (c.trim(), Some(p.to_string()))
            }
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

fn is_valid_prerelease(pre: &str) -> bool {
    // SemVer 2.0.0 prerelease grammar: [0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*
    pre.split('.').all(|ident| {
        !ident.is_empty()
            && ident
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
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

/// Validate initial manifest and asset URLs: must be HTTPS on `github.com` or
/// `raw.githubusercontent.com` strictly under `/Tervixa-corp/wigglecode/`.
pub fn validate_repo_asset_url(raw: &str) -> Result<Url, String> {
    let parsed = validate_github_https_url(raw)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "update URL is missing a hostname".to_string())?
        .to_ascii_lowercase();
    if !REPO_HOSTS.contains(&host.as_str()) {
        return Err(format!(
            "initial update URL host '{host}' must be github.com or raw.githubusercontent.com"
        ));
    }
    let path = parsed.path();
    let lower_path = path.to_ascii_lowercase();
    if !path.starts_with(REPO_PATH_PREFIX)
        || path.contains("..")
        || path.contains('\\')
        || lower_path.contains("%2e")
        || lower_path.contains("%2f")
        || lower_path.contains("%5c")
    {
        return Err(format!(
            "update URL path must reside under '{REPO_PATH_PREFIX}'"
        ));
    }
    Ok(parsed)
}

fn validate_redirect_url(raw: &str) -> Result<Url, String> {
    let parsed = validate_github_https_url(raw)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "update URL is missing a hostname".to_string())?
        .to_ascii_lowercase();
    if REPO_HOSTS.contains(&host.as_str()) {
        return validate_repo_asset_url(raw);
    }
    Ok(parsed)
}

fn is_windows_reserved_name(filename: &str) -> bool {
    let stem = filename
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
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
    if cleaned.is_empty()
        || cleaned.starts_with('.')
        || cleaned.contains("..")
        || is_windows_reserved_name(&cleaned)
    {
        return Err("invalid update asset filename".to_string());
    }
    let lower = cleaned.to_ascii_lowercase();
    if !ALLOWED_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return Err(format!("unsupported update asset format: {cleaned}"));
    }
    let norm_ver = normalize_version(version);
    let ver_clean: String = norm_ver
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if !ver_clean.is_empty() && (ver_clean.starts_with('.') || ver_clean.contains("..")) {
        return Err("invalid version string for update asset filename".to_string());
    }
    let result = if !ver_clean.is_empty() && !cleaned.contains(&ver_clean) {
        format!("{ver_clean}-{cleaned}")
    } else {
        cleaned
    };
    if result.len() > MAX_ASSET_FILENAME_LEN || is_windows_reserved_name(&result) {
        return Err("update asset filename exceeds safety constraints".to_string());
    }
    Ok(result)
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
    validate_repo_asset_url(&asset.url)?;
    let asset_name = sanitize_asset_filename(&asset.url, &latest_version)?;
    let sha256 = normalize_sha256(asset.sha256.as_deref())
        .ok_or_else(|| "missing or invalid 64-hex SHA-256 checksum in latest.json".to_string())?;
    let size = match asset.size {
        Some(0) => return Err("invalid update asset size (0 bytes)".to_string()),
        Some(s) if s > MAX_UPDATE_BYTES => {
            return Err(format!(
                "update asset size ({s} bytes) exceeds 1 GB safety limit"
            ));
        }
        other => other,
    };
    let normalized_asset = PlatformAsset {
        url: asset.url.trim().to_string(),
        sha256: Some(sha256),
        size,
    };
    let tag = if manifest.tag.trim().is_empty() {
        format!("v{latest_version}")
    } else {
        manifest.tag.trim().to_string()
    };
    let release_url = if validate_repo_asset_url(&manifest.release_url).is_ok() {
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

/// Per-user private directory storing downloaded updates.
pub fn update_cache_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(base) = dirs::data_local_dir().or_else(dirs::cache_dir) {
            return base.join("TervixaWiggle").join("updates");
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(base) = dirs::data_local_dir().or_else(dirs::cache_dir) {
            return base.join("wiggle").join("updates");
        }
    }
    std::env::temp_dir().join("wiggle-updates")
}

fn ensure_private_cache_dir(dir: &Path) -> Result<(), String> {
    if let Ok(meta) = std::fs::symlink_metadata(dir) {
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err("update cache path must be a real directory".to_string());
        }
    } else {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create update cache dir: {e}"))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(dir, perms)
            .map_err(|e| format!("failed securing update cache dir permissions: {e}"))?;
    }
    Ok(())
}

fn build_client(current_version: &str, timeout: Duration) -> Result<Client, String> {
    let policy = Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects while contacting update server");
        }
        match validate_redirect_url(attempt.url().as_str()) {
            Ok(_) => attempt.follow(),
            Err(err) => attempt.error(err),
        }
    });
    Client::builder()
        .https_only(true)
        .user_agent(format!("wigglecode/{}", normalize_version(current_version)))
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout)
        .redirect(policy)
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

fn candidate_manifest_urls() -> Vec<String> {
    #[cfg(any(debug_assertions, test))]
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
        if let Err(err) = validate_repo_asset_url(&url) {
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
        if resp
            .content_length()
            .is_some_and(|len| len > MAX_MANIFEST_BYTES as u64)
        {
            return Err("latest.json exceeded maximum size limit".to_string());
        }
        let mut buf: Vec<u8> = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res.map_err(|e| format!("failed reading latest.json: {e}"))?;
            if buf.len().saturating_add(chunk.len()) > MAX_MANIFEST_BYTES {
                return Err("latest.json exceeded maximum size limit".to_string());
            }
            buf.extend_from_slice(&chunk);
        }
        let body = String::from_utf8(buf)
            .map_err(|e| format!("latest.json is not valid UTF-8: {e}"))?;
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
    validate_repo_asset_url(&update.asset.url)?;
    let expected_sha = normalize_sha256(update.asset.sha256.as_deref()).ok_or_else(|| {
        "refusing to download update without a valid 64-hex SHA-256 checksum".to_string()
    })?;
    if let Some(expected_size) = update.asset.size {
        if expected_size == 0 || expected_size > MAX_UPDATE_BYTES {
            return Err("invalid update asset size in manifest".to_string());
        }
    }
    let safe_name = sanitize_asset_filename(&update.asset.url, &update.latest_version)?;
    let dir = update_cache_dir();
    ensure_private_cache_dir(&dir)?;
    let final_path = dir.join(&safe_name);
    let part_path = dir.join(format!("{safe_name}.part"));
    if let Ok(meta) = std::fs::symlink_metadata(&part_path) {
        if meta.file_type().is_dir() {
            return Err("temporary update path is a directory".to_string());
        }
        let _ = std::fs::remove_file(&part_path);
    }

    // Determine total size up front (prefer manifest size; fall back to a HEAD request).
    let mut total_bytes = update.asset.size.unwrap_or(0);
    if total_bytes == 0 {
        let client = build_client(&update.current_version, Duration::from_secs(30))?;
        let resp = client
            .head(&update.asset.url)
            .send()
            .await
            .map_err(|e| format!("download failed: {e}"))?;
        if !resp.status().is_success() && resp.status() != StatusCode::METHOD_NOT_ALLOWED {
            return Err(format!("download failed with HTTP {}", resp.status().as_u16()));
        }
        total_bytes = resp.content_length().unwrap_or(0);
    }
    if total_bytes == 0 {
        return Err("update asset size is unknown".to_string());
    }
    if total_bytes > MAX_UPDATE_BYTES {
        return Err("update asset exceeds 1 GB safety limit".to_string());
    }

    // Verify the server accepts byte ranges (required for multi-thread download).
    let range_supported = {
        let client = build_client(&update.current_version, Duration::from_secs(30))?;
        let resp = client
            .get(&update.asset.url)
            .header("Range", "bytes=0-0")
            .send()
            .await
            .map_err(|e| format!("download failed: {e}"))?;
        resp.status() == StatusCode::PARTIAL_CONTENT
    };

    on_progress(UpdateProgress::Started { total_bytes });

    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts
        .open(&part_path)
        .map_err(|e| format!("failed to create temporary update file: {e}"))?;

    // Preallocate the destination file so parallel workers can write at offsets.
    file.set_len(total_bytes)
        .map_err(|e| format!("failed preallocating update file: {e}"))?;
    drop(file);

    let downloaded_counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let last_pct = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(-1));

    let combined: Vec<u8> = if range_supported {
        const THREADS: usize = 14;
        let chunk_size = total_bytes.div_ceil(THREADS as u64);
        let mut ranges: Vec<(u64, u64)> = Vec::new();
        let mut start = 0u64;
        while start < total_bytes {
            let end = (start + chunk_size).min(total_bytes).saturating_sub(1);
            ranges.push((start, end));
            start = end + 1;
        }

        let mut handles = Vec::new();
        for (range_start, range_end) in ranges {
            let url = update.asset.url.clone();
            let cancel = cancel.clone();
            let counter = downloaded_counter.clone();
            let pct_state = last_pct.clone();
            let on_progress = std::sync::Arc::clone(&on_progress);
            let current_version = update.current_version.clone();
            handles.push(tokio::spawn(async move {
                if cancel.load(Ordering::Acquire) {
                    return Err("download cancelled".to_string());
                }
                let client = build_client(&current_version, Duration::from_secs(900))?;
                let resp = client
                    .get(&url)
                    .header("Range", format!("bytes={range_start}-{range_end}"))
                    .send()
                    .await
                    .map_err(|e| format!("download failed: {e}"))?;
                if resp.status() != StatusCode::PARTIAL_CONTENT {
                    return Err("server did not honour range request".to_string());
                }
                let mut buf = vec![0u8; (range_end - range_start + 1) as usize];
                let mut pos = 0usize;
                let mut stream = resp.bytes_stream();
                while let Some(chunk_res) = stream.next().await {
                    if cancel.load(Ordering::Acquire) {
                        return Err("download cancelled".to_string());
                    }
                    let chunk = chunk_res.map_err(|e| format!("download stream interrupted: {e}"))?;
                    let len = chunk.len();
                    if pos + len > buf.len() {
                        return Err("downloaded range exceeded expected size".to_string());
                    }
                    buf[pos..pos + len].copy_from_slice(&chunk);
                    pos += len;
                    let new_total = counter.fetch_add(len as u64, Ordering::Relaxed) + len as u64;
                    let pct = ((new_total.saturating_mul(100)) / total_bytes).min(100) as i32;
                    let prev = pct_state.load(Ordering::Relaxed);
                    if pct != prev
                        && pct_state.compare_exchange(prev, pct, Ordering::Relaxed, Ordering::Relaxed).is_ok()
                    {
                        on_progress(UpdateProgress::Chunk {
                            downloaded: new_total,
                            total_bytes,
                            percent: pct,
                        });
                    }
                }
                if pos != buf.len() {
                    return Err(format!(
                        "incomplete range download (got {pos} of {} bytes)",
                        buf.len()
                    ));
                }
                Ok((range_start, buf))
            }));
        }

        let mut results: Vec<(u64, Vec<u8>)> = Vec::with_capacity(handles.len());
        for handle in handles {
            match handle.await {
                Ok(Ok(r)) => results.push(r),
                Ok(Err(e)) => {
                    cancel.store(true, Ordering::Release);
                    let _ = std::fs::remove_file(&part_path);
                    return Err(e);
                }
                Err(e) => {
                    cancel.store(true, Ordering::Release);
                    let _ = std::fs::remove_file(&part_path);
                    return Err(format!("download worker panicked: {e}"));
                }
            }
        }

        let mut full = vec![0u8; total_bytes as usize];
        for (offset, data) in results {
            let start = offset as usize;
            full[start..start + data.len()].copy_from_slice(&data);
        }
        full
    } else {
        // Fallback: single-stream download when the server does not support ranges.
        let client = build_client(&update.current_version, Duration::from_secs(900))?;
        let resp = client
            .get(&update.asset.url)
            .send()
            .await
            .map_err(|e| format!("download failed: {e}"))?;
        if !resp.status().is_success() {
            let _ = std::fs::remove_file(&part_path);
            return Err(format!("download failed with HTTP {}", resp.status().as_u16()));
        }
        let mut downloaded: u64 = 0;
        let mut hasher_single = Sha256::new();
        let mut buf_all: Vec<u8> = Vec::with_capacity(total_bytes as usize);
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            if cancel.load(Ordering::Acquire) {
                let _ = std::fs::remove_file(&part_path);
                on_progress(UpdateProgress::Cancelled);
                return Err("download cancelled".to_string());
            }
            let chunk = chunk_res.map_err(|e| format!("download stream interrupted: {e}"))?;
            downloaded = downloaded.saturating_add(chunk.len() as u64);
            if downloaded > MAX_UPDATE_BYTES {
                let _ = std::fs::remove_file(&part_path);
                return Err("update asset exceeded 1 GB safety limit".to_string());
            }
            buf_all.extend_from_slice(&chunk);
            hasher_single.update(&chunk);
            let pct = ((downloaded.saturating_mul(100)) / total_bytes).min(100) as i32;
            let prev = last_pct.load(Ordering::Relaxed);
            if pct != prev {
                last_pct.store(pct, Ordering::Relaxed);
                on_progress(UpdateProgress::Chunk {
                    downloaded,
                    total_bytes,
                    percent: pct,
                });
            }
        }
        if downloaded != total_bytes {
            let _ = std::fs::remove_file(&part_path);
            return Err(format!("downloaded size mismatch (got {downloaded} bytes, expected {total_bytes})"));
        }
        // Hash already computed; store in a temp? We'll recompute below from combined for uniformity.
        let _ = hasher_single;
        buf_all
    };

    // Write combined bytes to part file.
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .open(&part_path)
            .map_err(|e| format!("failed to open temporary update file: {e}"))?;
        f.write_all(&combined)
            .map_err(|e| format!("failed writing update file: {e}"))?;
        f.flush().map_err(|e| format!("failed flushing update file: {e}"))?;
        f.sync_all().map_err(|e| format!("failed syncing update file: {e}"))?;
    }

    on_progress(UpdateProgress::Verifying);

    let downloaded = combined.len() as u64;
    if downloaded == 0 {
        let _ = std::fs::remove_file(&part_path);
        return Err("downloaded update file is empty".to_string());
    }
    if let Some(expected_size) = update.asset.size {
        if downloaded != expected_size {
            let _ = std::fs::remove_file(&part_path);
            return Err(format!(
                "downloaded size mismatch (got {downloaded} bytes, expected {expected_size})"
            ));
        }
    }

    let mut hasher = Sha256::new();
    hasher.update(&combined);
    let digest_hex = format!("{:x}", hasher.finalize());
    if !constant_time_eq(digest_hex.as_bytes(), expected_sha.as_bytes()) {
        let _ = std::fs::remove_file(&part_path);
        return Err("SHA-256 checksum mismatch — download discarded for safety".to_string());
    }

    if std::fs::symlink_metadata(&final_path).is_ok() {
        if let Err(e) = std::fs::remove_file(&final_path) {
            let _ = std::fs::remove_file(&part_path);
            return Err(format!("failed replacing previous update file: {e}"));
        }
    }
    if let Err(e) = std::fs::rename(&part_path, &final_path) {
        let _ = std::fs::remove_file(&part_path);
        return Err(format!("failed finalizing update file: {e}"));
    }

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

/// Ensure the file we are about to execute is a real non-symlink file directly inside `update_cache_dir()`.
fn verify_path_in_cache_dir(path: &Path) -> Result<PathBuf, String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|_| "downloaded update file is missing".to_string())?;
    if meta.file_type().is_symlink() {
        return Err("refusing to launch symlinked update file".to_string());
    }
    if !meta.file_type().is_file() {
        return Err("downloaded update path is not a regular file".to_string());
    }
    let size = meta.len();
    if size == 0 || size > MAX_UPDATE_BYTES {
        return Err("downloaded update file size is outside allowed bounds".to_string());
    }
    let cache_dir = update_cache_dir();
    let cache_meta = std::fs::symlink_metadata(&cache_dir)
        .map_err(|e| format!("failed inspecting update cache dir: {e}"))?;
    if cache_meta.file_type().is_symlink() || !cache_meta.file_type().is_dir() {
        return Err("refusing to launch from symlinked or invalid update cache dir".to_string());
    }
    let cache = std::fs::canonicalize(&cache_dir)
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

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("failed opening update file: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("failed reading update file for verification: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual_hex = format!("{:x}", hasher.finalize());
    if !constant_time_eq(actual_hex.as_bytes(), expected_hex.as_bytes()) {
        return Err("SHA-256 verification failed before launch — aborting".to_string());
    }
    Ok(())
}

/// Launch a downloaded installer after verifying it resides directly inside `update_cache_dir()`,
/// is a regular non-symlink file within size bounds, and (when provided) matches `expected_sha256`.
pub fn launch_installer_verified(
    path: &Path,
    expected_sha256: Option<&str>,
) -> Result<bool, String> {
    let verified = verify_path_in_cache_dir(path)?;
    if let Some(raw_sha) = expected_sha256 {
        let expected = normalize_sha256(Some(raw_sha))
            .ok_or_else(|| "invalid expected SHA-256 checksum provided for launch".to_string())?;
        verify_file_sha256(&verified, &expected)?;
    }
    let lower = verified
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let system_root = std::env::var_os("SystemRoot")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

        if lower.ends_with(".exe") {
            let current_exe = std::env::current_exe()
                .map_err(|e| format!("failed locating running executable: {e}"))?;
            let target_relaunch = std::env::var_os("LOCALAPPDATA")
                .map(|la| PathBuf::from(la).join("Programs").join("Wiggle").join("Wiggle.exe"))
                .filter(|p| p.exists())
                .unwrap_or(current_exe);

            let ps_exe = system_root
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe");
            let script = concat!(
                "Start-Sleep -Milliseconds 900; ",
                "$p = Start-Process -FilePath $env:WIGGLE_INSTALLER_PATH -ArgumentList '/S' -Wait -PassThru; ",
                "if ($p -and $p.ExitCode -eq 0 -and $env:WIGGLE_APP_EXE -and (Test-Path -LiteralPath $env:WIGGLE_APP_EXE)) { ",
                "Start-Process -FilePath $env:WIGGLE_APP_EXE ",
                "}"
            );
            std::process::Command::new(ps_exe)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    script,
                ])
                .env("WIGGLE_INSTALLER_PATH", &verified)
                .env("WIGGLE_APP_EXE", &target_relaunch)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("failed launching silent installer: {e}"))?;
            return Ok(true);
        }

        if lower.ends_with(".zip") {
            let verified_str = verified.to_string_lossy();
            if verified_str.contains('"') {
                return Err("update path contains invalid quote character".to_string());
            }
            let explorer_exe = system_root.join("explorer.exe");
            std::process::Command::new(explorer_exe)
                .raw_arg(format!("/select,\"{verified_str}\""))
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
            perms.set_mode(0o700);
            std::fs::set_permissions(&verified, perms)
                .map_err(|e| format!("failed setting AppImage permissions: {e}"))?;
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

/// Launch the downloaded installer and detach so the running app can exit cleanly.
///
/// Kept for API compatibility; prefer `launch_installer_verified` with the verified SHA-256 digest.
pub fn launch_installer_and_detach(path: &Path) -> Result<bool, String> {
    launch_installer_verified(path, None)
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

        assert!(validate_repo_asset_url(DEFAULT_MANIFEST_URL).is_ok());
        assert!(validate_repo_asset_url(FALLBACK_MANIFEST_URL).is_ok());
        assert!(validate_repo_asset_url("https://github.com/other/repo/releases/download/v1.0.0/x.exe").is_err());
        assert!(validate_repo_asset_url("https://objects.githubusercontent.com/abc/Wiggle.exe").is_err());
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
        assert!(sanitize_asset_filename("https://github.com/x/y/CON.exe", "1.3.0").is_err());
        assert!(sanitize_asset_filename("https://github.com/x/y/nul.zip", "1.3.0").is_err());
        assert!(sanitize_asset_filename("https://github.com/x/y/Wiggle.exe", "..1.3.0").is_err());
        let long_name = format!("https://github.com/x/y/{}.exe", "a".repeat(210));
        assert!(sanitize_asset_filename(&long_name, "1.3.0").is_err());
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
                    "url": "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-1.3.0-macOS-arm64.dmg",
                    "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                },
                "linux-x86_64": {
                    "url": "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-1.3.0-Linux-x64.AppImage",
                    "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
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

        let missing_sha = r#"{
            "version": "1.3.0",
            "platforms": {
                "windows-x86_64": {
                    "url": "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-1.3.0-Setup.exe"
                }
            }
        }"#;
        assert!(evaluate_manifest(missing_sha, "1.2.0", "windows", "x86_64").is_err());

        let zero_size = r#"{
            "version": "1.3.0",
            "platforms": {
                "windows-x86_64": {
                    "url": "https://github.com/Tervixa-corp/wigglecode/releases/download/v1.3.0/Wiggle-1.3.0-Setup.exe",
                    "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "size": 0
                }
            }
        }"#;
        assert!(evaluate_manifest(zero_size, "1.2.0", "windows", "x86_64").is_err());
    }

    #[test]
    fn semver_rejects_invalid_prerelease() {
        assert!(SemVer::parse("1.2.0-").is_none());
        assert!(SemVer::parse("1.2.0-beta..1").is_none());
        assert!(SemVer::parse("1.2.0-beta_1").is_none());
        assert!(SemVer::parse("1.2.0-alpha.1-rc").is_some());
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
