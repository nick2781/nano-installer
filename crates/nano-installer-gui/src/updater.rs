//! Cross-platform in-app self-updater for `nano-installer-gui`.
//!
//! Fetches the latest GitHub Release, downloads the platform asset with live
//! progress, verifies its SHA-256 digest against the published checksum
//! manifest, stages the verified payload beside the running app, and performs
//! an atomic swap-and-relaunch with automatic rollback on failure.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

pub(crate) const RELEASES_URL: &str = "https://github.com/nick2781/nano-installer/releases";
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/nick2781/nano-installer/releases/latest";
const STAGE_PREFIX: &str = ".nano-installer-update-";
#[cfg(target_os = "macos")]
const MACOS_BUNDLE_NAME: &str = "Nano Installer.app";
#[cfg(target_os = "macos")]
const MACOS_EXEC_NAME: &str = "nano-installer-gui";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

/// A single downloadable file attached to a GitHub Release.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct ReleaseAsset {
    pub(crate) name: String,
    pub(crate) browser_download_url: String,
    #[serde(default)]
    pub(crate) size: u64,
}

#[derive(Debug, Deserialize)]
struct GitHubReleaseResponse {
    tag_name: String,
    html_url: Option<String>,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

/// Platform-matched update package within a GitHub Release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpdatePackage {
    pub(crate) asset: ReleaseAsset,
    pub(crate) checksum_asset: ReleaseAsset,
}

/// Reason why in-app self-update is unavailable on this installation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelfUpdateBlocker {
    NotInAppBundle,
    AssetMissing,
    UnsupportedPlatform,
    TargetNotWritable,
}

/// Parsed metadata for the latest GitHub Release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReleaseCheckResult {
    pub(crate) tag: String,
    pub(crate) version: String,
    pub(crate) html_url: String,
    pub(crate) notes_summary: String,
    pub(crate) is_newer: bool,
    pub(crate) package: Option<UpdatePackage>,
    pub(crate) blocker: Option<SelfUpdateBlocker>,
}

/// Verified, staged update ready to replace the running app and relaunch.
#[derive(Clone, Debug)]
pub(crate) struct StagedUpdate {
    pub(crate) version: String,
    pub(crate) stage_dir: PathBuf,
    pub(crate) target_path: PathBuf,
    pub(crate) helper_exe: PathBuf,
    pub(crate) verified_sha256: String,
}

/// Progress messages sent from the background download/verify worker to the UI.
#[derive(Clone, Debug)]
pub(crate) enum DownloadEvent {
    Downloading { downloaded: u64, total: Option<u64> },
    Verifying,
    Ready(StagedUpdate),
    Failed(String),
}

/// Platform target description used for matching release assets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostTarget {
    MacOsArm64,
    MacOsX64,
    WindowsX64,
    Other,
}

impl HostTarget {
    pub(crate) fn current() -> Self {
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Self::MacOsArm64
        } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
            Self::MacOsX64
        } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Self::WindowsX64
        } else {
            Self::Other
        }
    }

    pub(crate) fn expected_asset_names(self, version: &str) -> Vec<String> {
        let ver = normalize_version(version);
        match self {
            Self::MacOsArm64 => vec![format!("Nano-Installer-{ver}-macos-arm64.zip")],
            Self::MacOsX64 => vec![format!("Nano-Installer-{ver}-macos-x64.zip")],
            Self::WindowsX64 => vec![
                format!("Nano-Installer-{ver}-windows-x64.exe"),
                "nano-installer-gui-x64.exe".to_string(),
            ],
            Self::Other => Vec::new(),
        }
    }
}

pub(crate) fn normalize_version(raw: &str) -> &str {
    raw.trim().strip_prefix('v').unwrap_or(raw.trim())
}

/// Parses a dotted numeric CalVer version (`2026.12.11`, `v2026.12.11`, or a same-day
/// stable revision like `2026.12.11-r2`), rejecting pre-releases (`-alpha`, `-beta`, `-rc.1`).
fn parse_stable_version(raw: &str) -> Option<(Vec<u64>, u64)> {
    let trimmed = normalize_version(raw);
    if trimmed.is_empty() || trimmed.contains('+') {
        return None;
    }
    let (base, revision) = match trimmed.split_once('-') {
        None => (trimmed, 1u64),
        Some((base, suffix)) => {
            let rev = suffix.strip_prefix('r')?.parse::<u64>().ok()?;
            if rev == 0 {
                return None;
            }
            (base, rev)
        }
    };
    let parts: Option<Vec<u64>> = base
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect();
    let parts = parts.filter(|v| !v.is_empty())?;
    Some((parts, revision))
}

/// Returns `true` when `candidate` is strictly newer than `current` (both stable).
pub(crate) fn is_newer_version(current: &str, candidate: &str) -> bool {
    let (Some((cur, cur_rev)), Some((cand, cand_rev))) = (
        parse_stable_version(current),
        parse_stable_version(candidate),
    ) else {
        return false;
    };
    let len = cur.len().max(cand.len());
    for i in 0..len {
        let a = cur.get(i).copied().unwrap_or(0);
        let b = cand.get(i).copied().unwrap_or(0);
        if b != a {
            return b > a;
        }
    }
    cand_rev > cur_rev
}

/// Extracts the enclosing `*.app` bundle path when running from inside a macOS app bundle.
pub(crate) fn detect_macos_app_bundle(executable: &Path) -> Option<PathBuf> {
    let macos_dir = executable.parent()?;
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let bundle = contents_dir.parent()?;
    if bundle.extension().and_then(|e| e.to_str()) != Some("app") {
        return None;
    }
    Some(bundle.to_path_buf())
}

fn summarize_release_notes(body: Option<&str>) -> String {
    let Some(body) = body else {
        return String::new();
    };
    let lines: Vec<String> = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("---"))
        .take(5)
        .map(|line| {
            line.trim_start_matches("- ")
                .trim_start_matches("* ")
                .replace("**", "")
        })
        .collect();
    lines.join("\n")
}

fn match_update_package(
    assets: &[ReleaseAsset],
    version: &str,
    target: HostTarget,
) -> Option<UpdatePackage> {
    let expected_names = target.expected_asset_names(version);
    let asset = expected_names
        .iter()
        .find_map(|expected_name| {
            assets
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(expected_name))
        })?
        .clone();
    let per_asset_sha = format!("{}.sha256", asset.name);
    let checksum_asset = assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&per_asset_sha))
        .or_else(|| {
            assets
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        })?
        .clone();
    Some(UpdatePackage {
        asset,
        checksum_asset,
    })
}

fn check_directory_writable(dir: &Path) -> bool {
    tempfile::Builder::new()
        .prefix(".nano-write-probe-")
        .tempfile_in(dir)
        .is_ok()
}

/// Parses GitHub's `/releases/latest` JSON payload into a structured check result.
pub(crate) fn parse_github_release(
    json: &str,
    current_version: &str,
    target: HostTarget,
    running_exe: &Path,
) -> Result<ReleaseCheckResult, String> {
    let parsed: GitHubReleaseResponse =
        serde_json::from_str(json).map_err(|err| format!("Invalid GitHub release JSON: {err}"))?;
    let tag = parsed.tag_name.trim().to_string();
    let version = normalize_version(&tag).to_string();
    let html_url = parsed
        .html_url
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| RELEASES_URL.to_string());
    let notes_summary = summarize_release_notes(parsed.body.as_deref());
    let is_newer = is_newer_version(current_version, &version);
    let package = match_update_package(&parsed.assets, &version, target);

    let blocker = if !is_newer {
        None
    } else {
        match target {
            HostTarget::Other => Some(SelfUpdateBlocker::UnsupportedPlatform),
            HostTarget::MacOsArm64 | HostTarget::MacOsX64 => {
                if package.is_none() {
                    Some(SelfUpdateBlocker::AssetMissing)
                } else if let Some(bundle) = detect_macos_app_bundle(running_exe) {
                    let writable = bundle.parent().is_some_and(check_directory_writable);
                    if writable {
                        None
                    } else {
                        Some(SelfUpdateBlocker::TargetNotWritable)
                    }
                } else {
                    Some(SelfUpdateBlocker::NotInAppBundle)
                }
            }
            HostTarget::WindowsX64 => {
                if package.is_none() {
                    Some(SelfUpdateBlocker::AssetMissing)
                } else if running_exe.parent().is_some_and(check_directory_writable) {
                    None
                } else {
                    Some(SelfUpdateBlocker::TargetNotWritable)
                }
            }
        }
    };

    Ok(ReleaseCheckResult {
        tag,
        version,
        html_url,
        notes_summary,
        is_newer,
        package,
        blocker,
    })
}

/// Fetches the latest GitHub Release and evaluates self-update eligibility.
pub(crate) fn check_latest_release() -> Result<ReleaseCheckResult, String> {
    let body = fetch_text_url(LATEST_RELEASE_API)?;
    let exe = std::env::current_exe().unwrap_or_default();
    parse_github_release(
        &body,
        env!("CARGO_PKG_VERSION"),
        HostTarget::current(),
        &exe,
    )
}

/// Parses a `sha256sum`-compatible manifest and returns the lowercase 64-hex digest
/// matching `asset_name`.
pub(crate) fn parse_sha256_manifest(manifest: &str, asset_name: &str) -> Result<String, String> {
    let target_lower = asset_name.to_ascii_lowercase();
    for raw_line in manifest.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(digest) = parts.next() else {
            continue;
        };
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let remainder = line[digest.len()..].trim();
        let file_entry = remainder.trim_start_matches('*').trim();
        let entry_basename = file_entry.rsplit(['/', '\\']).next().unwrap_or(file_entry);
        if entry_basename.eq_ignore_ascii_case(&target_lower)
            || file_entry.eq_ignore_ascii_case(&target_lower)
        {
            return Ok(digest.to_ascii_lowercase());
        }
    }
    Err(format!(
        "Checksum manifest does not contain an entry for {asset_name}"
    ))
}

/// Computes the lowercase hex SHA-256 digest of a file on disk.
pub(crate) fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|err| format!("Failed to open {}: {err}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buf)
            .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}

/// Verifies a file against the expected SHA-256 digest in a checksum manifest.
pub(crate) fn verify_file_against_manifest(
    file_path: &Path,
    manifest: &str,
    asset_name: &str,
) -> Result<String, String> {
    let expected = parse_sha256_manifest(manifest, asset_name)?;
    let actual = compute_file_sha256(file_path)?;
    if actual != expected {
        return Err(format!(
            "SHA-256 mismatch for {asset_name}: expected {expected}, got {actual}"
        ));
    }
    Ok(actual)
}

fn is_allowed_https_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://github.com/nick2781/nano-installer/")
        || lower.starts_with("https://api.github.com/repos/nick2781/nano-installer/")
        || lower.starts_with("https://objects.githubusercontent.com/")
        || lower.starts_with("https://release-assets.githubusercontent.com/")
}

fn fetch_text_url(url: &str) -> Result<String, String> {
    if !is_allowed_https_url(url) {
        return Err(format!("Refusing unexpected update URL: {url}"));
    }
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let output = Command::new(curl)
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "15",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!(
                "User-Agent: nano-installer-gui/{}",
                env!("CARGO_PKG_VERSION")
            ),
            url,
        ])
        .output();

    match output {
        Ok(out) if out.status.success() => {
            if out.stdout.len() as u64 > MAX_MANIFEST_BYTES * 8 {
                return Err("GitHub API response exceeded safety limit".to_string());
            }
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                format!("HTTP request failed ({})", out.status)
            } else {
                stderr
            })
        }
        Err(err) => Err(format!("Could not invoke {curl}: {err}")),
    }
}

fn download_asset_with_progress(
    url: &str,
    dest: &Path,
    expected_size: Option<u64>,
    tx: &Sender<DownloadEvent>,
) -> Result<(), String> {
    if !is_allowed_https_url(url) {
        return Err(format!("Refusing unexpected download URL: {url}"));
    }
    if expected_size.is_some_and(|s| s > MAX_ARCHIVE_BYTES) {
        return Err("Release asset exceeds maximum allowed size (256 MiB)".to_string());
    }

    let part_path = dest.with_extension("part");
    let _ = fs::remove_file(&part_path);
    let _ = tx.send(DownloadEvent::Downloading {
        downloaded: 0,
        total: expected_size,
    });

    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut child = Command::new(curl)
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "300",
            "--max-filesize",
            &MAX_ARCHIVE_BYTES.to_string(),
            "-H",
            &format!(
                "User-Agent: nano-installer-gui/{}",
                env!("CARGO_PKG_VERSION")
            ),
            "-o",
        ])
        .arg(&part_path)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Failed to start {curl}: {err}"))?;

    loop {
        if let Ok(meta) = fs::metadata(&part_path) {
            let downloaded = meta.len();
            let _ = tx.send(DownloadEvent::Downloading {
                downloaded,
                total: expected_size,
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let mut stderr = String::new();
                    if let Some(mut pipe) = child.stderr.take() {
                        let _ = pipe.read_to_string(&mut stderr);
                    }
                    let _ = fs::remove_file(&part_path);
                    let msg = stderr.trim();
                    return Err(if msg.is_empty() {
                        format!("Download failed ({status})")
                    } else {
                        format!("Download failed: {msg}")
                    });
                }
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(80)),
            Err(err) => {
                let _ = child.kill();
                let _ = fs::remove_file(&part_path);
                return Err(format!("Download monitor failed: {err}"));
            }
        }
    }

    if let Ok(meta) = fs::metadata(&part_path) {
        let size = meta.len();
        if size == 0 || size > MAX_ARCHIVE_BYTES {
            let _ = fs::remove_file(&part_path);
            return Err("Downloaded file has an unexpected size".to_string());
        }
        let _ = tx.send(DownloadEvent::Downloading {
            downloaded: size,
            total: expected_size.or(Some(size)),
        });
    }
    fs::rename(&part_path, dest)
        .map_err(|err| format!("Failed to finalize downloaded file: {err}"))?;
    Ok(())
}

/// Downloads, verifies SHA-256, and stages an update in a sibling directory next to the app.
pub(crate) fn download_and_stage_update(release: &ReleaseCheckResult, tx: Sender<DownloadEvent>) {
    match download_and_stage_inner(release, &tx) {
        Ok(staged) => {
            let _ = tx.send(DownloadEvent::Ready(staged));
        }
        Err(err) => {
            let _ = tx.send(DownloadEvent::Failed(err));
        }
    }
}

fn download_and_stage_inner(
    release: &ReleaseCheckResult,
    tx: &Sender<DownloadEvent>,
) -> Result<StagedUpdate, String> {
    if !release.is_newer {
        return Err("Selected release is not newer than the installed version".to_string());
    }
    let package = release
        .package
        .as_ref()
        .ok_or_else(|| "No matching update package found for this platform".to_string())?;
    let current_exe = std::env::current_exe()
        .map_err(|err| format!("Could not resolve current executable: {err}"))?;

    let (target_path, stage_parent) = resolve_install_target(&current_exe)?;
    let stage_temp = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .tempdir_in(&stage_parent)
        .map_err(|err| format!("Could not create update staging directory: {err}"))?;

    let manifest_text = fetch_text_url(&package.checksum_asset.browser_download_url)?;
    if manifest_text.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("Checksum manifest exceeds size limit".to_string());
    }
    // Fail fast before downloading if the checksum manifest lacks the expected file.
    parse_sha256_manifest(&manifest_text, &package.asset.name)?;

    let downloaded_path = stage_temp.path().join(&package.asset.name);
    let expected_size = (package.asset.size > 0).then_some(package.asset.size);
    download_asset_with_progress(
        &package.asset.browser_download_url,
        &downloaded_path,
        expected_size,
        tx,
    )?;

    let _ = tx.send(DownloadEvent::Verifying);
    let verified_sha256 =
        verify_file_against_manifest(&downloaded_path, &manifest_text, &package.asset.name)?;

    let helper_exe = prepare_staged_payload(
        stage_temp.path(),
        &downloaded_path,
        &current_exe,
        &release.version,
    )?;

    let stage_dir = stage_temp.keep();
    Ok(StagedUpdate {
        version: release.version.clone(),
        stage_dir,
        target_path,
        helper_exe,
        verified_sha256,
    })
}

#[cfg(target_os = "macos")]
fn resolve_install_target(current_exe: &Path) -> Result<(PathBuf, PathBuf), String> {
    let bundle = detect_macos_app_bundle(current_exe)
        .ok_or_else(|| "Run Nano Installer.app to install updates in-app".to_string())?;
    let bundle =
        fs::canonicalize(&bundle).map_err(|err| format!("Could not resolve bundle path: {err}"))?;
    let parent = bundle
        .parent()
        .ok_or_else(|| "Could not resolve parent folder of Nano Installer.app".to_string())?
        .to_path_buf();
    Ok((bundle, parent))
}

#[cfg(windows)]
fn resolve_install_target(current_exe: &Path) -> Result<(PathBuf, PathBuf), String> {
    let exe = fs::canonicalize(current_exe)
        .map_err(|err| format!("Could not resolve executable path: {err}"))?;
    let parent = exe
        .parent()
        .ok_or_else(|| "Could not resolve executable directory".to_string())?
        .to_path_buf();
    Ok((exe, parent))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn resolve_install_target(_current_exe: &Path) -> Result<(PathBuf, PathBuf), String> {
    Err("In-app self-update is supported on macOS and Windows".to_string())
}

#[cfg(target_os = "macos")]
fn prepare_staged_payload(
    stage_dir: &Path,
    archive_path: &Path,
    current_exe: &Path,
    expected_version: &str,
) -> Result<PathBuf, String> {
    let extract_dir = stage_dir.join("extracted");
    fs::create_dir_all(&extract_dir)
        .map_err(|err| format!("Could not create extraction directory: {err}"))?;

    let status = Command::new("/usr/bin/ditto")
        .args(["-xk"])
        .arg(archive_path)
        .arg(&extract_dir)
        .status()
        .map_err(|err| format!("Could not run ditto: {err}"))?;
    if !status.success() {
        return Err(format!("Failed to extract update archive ({status})"));
    }

    let extracted_bundle = extract_dir.join(MACOS_BUNDLE_NAME);
    if !extracted_bundle.is_dir() {
        return Err(format!(
            "Update archive does not contain {MACOS_BUNDLE_NAME}"
        ));
    }
    verify_macos_bundle(&extracted_bundle, expected_version)?;

    let candidate_bundle = stage_dir.join(MACOS_BUNDLE_NAME);
    fs::rename(&extracted_bundle, &candidate_bundle)
        .map_err(|err| format!("Could not move staged app bundle: {err}"))?;
    let _ = fs::remove_dir_all(&extract_dir);
    let _ = fs::remove_file(archive_path);

    let helper_exe = stage_dir.join("updater-helper");
    fs::copy(current_exe, &helper_exe)
        .map_err(|err| format!("Could not stage updater helper binary: {err}"))?;
    Ok(helper_exe)
}

#[cfg(target_os = "macos")]
fn verify_macos_bundle(bundle: &Path, expected_version: &str) -> Result<(), String> {
    let exec = bundle.join("Contents/MacOS").join(MACOS_EXEC_NAME);
    if !exec.is_file() {
        return Err("Extracted app bundle is missing the main executable".to_string());
    }

    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let lipo = Command::new("/usr/bin/lipo")
        .arg(&exec)
        .args(["-verify_arch", arch])
        .status()
        .map_err(|err| format!("Could not verify bundle architecture: {err}"))?;
    if !lipo.success() {
        return Err(format!(
            "Update binary does not match host architecture ({arch})"
        ));
    }

    let plist = bundle.join("Contents/Info.plist");
    let plutil = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-"])
        .arg(&plist)
        .stderr(Stdio::null())
        .output()
        .map_err(|err| format!("Could not read bundle Info.plist: {err}"))?;
    let bundle_version = String::from_utf8_lossy(&plutil.stdout).trim().to_string();
    if !plutil.status.success()
        || normalize_version(&bundle_version) != normalize_version(expected_version)
    {
        return Err(format!(
            "Bundle version ({bundle_version}) does not match release ({expected_version})"
        ));
    }

    let codesign = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(bundle)
        .stderr(Stdio::null())
        .status()
        .map_err(|err| format!("Could not verify code signature: {err}"))?;
    if !codesign.success() {
        return Err("Extracted app bundle failed codesign verification".to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn prepare_staged_payload(
    stage_dir: &Path,
    downloaded_exe: &Path,
    current_exe: &Path,
    _expected_version: &str,
) -> Result<PathBuf, String> {
    let mut header = [0u8; 2];
    let mut file = File::open(downloaded_exe)
        .map_err(|err| format!("Could not read downloaded executable: {err}"))?;
    file.read_exact(&mut header)
        .map_err(|err| format!("Downloaded executable is truncated: {err}"))?;
    if &header != b"MZ" {
        return Err("Downloaded file is not a valid Windows PE executable".to_string());
    }
    drop(file);

    let candidate_exe = stage_dir.join("candidate.exe");
    fs::rename(downloaded_exe, &candidate_exe)
        .map_err(|err| format!("Could not stage candidate executable: {err}"))?;

    let helper_exe = stage_dir.join("updater-helper.exe");
    fs::copy(current_exe, &helper_exe)
        .map_err(|err| format!("Could not stage updater helper: {err}"))?;
    Ok(helper_exe)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn prepare_staged_payload(
    _stage_dir: &Path,
    _archive_path: &Path,
    _current_exe: &Path,
    _expected_version: &str,
) -> Result<PathBuf, String> {
    Err("In-app self-update is supported on macOS and Windows".to_string())
}

/// Spawns the detached updater helper process so the parent GUI can exit cleanly.
pub(crate) fn arm_staged_update(staged: &StagedUpdate) -> Result<(), String> {
    Command::new(&staged.helper_exe)
        .arg("--apply-update")
        .arg("--stage")
        .arg(&staged.stage_dir)
        .arg("--target")
        .arg(&staged.target_path)
        .arg("--parent-pid")
        .arg(std::process::id().to_string())
        .arg("--version")
        .arg(&staged.version)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Could not launch update helper: {err}"))?;
    Ok(())
}

/// Checks if this process was invoked as the detached `--apply-update` helper.
/// Returns `Some(exit_code)` when handled so `main()` exits without opening a GUI.
pub(crate) fn maybe_handle_apply_update_cli() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--apply-update") {
        return None;
    }

    let mut stage = None;
    let mut target = None;
    let mut parent_pid = None;
    let mut version = None;

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--stage" => stage = iter.next().map(PathBuf::from),
            "--target" => target = iter.next().map(PathBuf::from),
            "--parent-pid" => parent_pid = iter.next().and_then(|v| v.parse::<u32>().ok()),
            "--version" => version = iter.next(),
            _ => {}
        }
    }

    let result = match (stage, target, parent_pid, version) {
        (Some(stage), Some(target), Some(pid), Some(ver)) => {
            finish_staged_update(&stage, &target, pid, &ver)
        }
        _ => Err("Missing required arguments for --apply-update".to_string()),
    };

    Some(match result {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("nano-installer-gui update helper error: {err}");
            1
        }
    })
}

/// Atomically swaps `target` with `candidate` using `backup`, rolling back if `activate` fails.
pub(crate) fn swap_with_rollback<F>(
    target: &Path,
    candidate: &Path,
    backup: &Path,
    activate: F,
) -> Result<(), String>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    fs::rename(target, backup)
        .map_err(|err| format!("Could not move current installation to backup: {err}"))?;

    if let Err(err) = fs::rename(candidate, target) {
        let _ = fs::rename(backup, target);
        return Err(format!("Could not move staged update into place: {err}"));
    }

    if let Err(err) = activate(target) {
        let _ = fs::rename(target, candidate);
        let _ = fs::rename(backup, target);
        return Err(err);
    }
    Ok(())
}

fn finish_staged_update(
    stage: &Path,
    target: &Path,
    parent_pid: u32,
    expected_version: &str,
) -> Result<(), String> {
    if parent_pid <= 1 {
        return Err("Invalid parent PID".to_string());
    }
    let stage = fs::canonicalize(stage)
        .map_err(|err| format!("Invalid update staging directory: {err}"))?;
    let target =
        fs::canonicalize(target).map_err(|err| format!("Invalid update target path: {err}"))?;
    let stage_name = stage
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !stage_name.starts_with(STAGE_PREFIX) || stage.parent() != target.parent() {
        return Err("Update staging directory must be a sibling of the target".to_string());
    }

    wait_for_parent_exit(parent_pid, Duration::from_secs(30))?;

    #[cfg(target_os = "macos")]
    {
        let candidate = stage.join(MACOS_BUNDLE_NAME);
        let backup = stage.join("Previous.app");
        verify_macos_bundle(&candidate, expected_version)?;
        swap_with_rollback(&target, &candidate, &backup, |app| {
            let status = Command::new("/usr/bin/open")
                .args(["-n", "-a"])
                .arg(app)
                .status()
                .map_err(|err| format!("Could not relaunch Nano Installer.app: {err}"))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("Failed to relaunch Nano Installer.app ({status})"))
            }
        })?;
        let _ = fs::remove_dir_all(&stage);
        Ok(())
    }

    #[cfg(windows)]
    {
        let _ = expected_version;
        let candidate = stage.join("candidate.exe");
        let backup = stage.join("previous.exe");
        // Brief retry window while Windows releases the parent executable's image mapping.
        let mut last_err = None;
        for _ in 0..30 {
            match swap_with_rollback(&target, &candidate, &backup, |exe| {
                Command::new(exe)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map(|_| ())
                    .map_err(|err| format!("Could not relaunch updated executable: {err}"))
            }) {
                Ok(()) => {
                    last_err = None;
                    break;
                }
                Err(err) => {
                    last_err = Some(err);
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
        }
        if let Some(err) = last_err {
            return Err(err);
        }
        // Best-effort deferred cleanup of the staging directory (which holds our helper exe).
        let _ = Command::new("cmd.exe")
            .args([
                "/C",
                "ping",
                "127.0.0.1",
                "-n",
                "3",
                ">",
                "nul",
                "&",
                "rmdir",
                "/S",
                "/Q",
            ])
            .arg(&stage)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = expected_version;
        Err("In-app self-update is supported on macOS and Windows".to_string())
    }
}

#[cfg(unix)]
fn wait_for_parent_exit(parent_pid: u32, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    let pid = parent_pid as libc::pid_t;
    loop {
        let alive = unsafe { libc::kill(pid, 0) == 0 };
        if !alive {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("Timed out waiting for Nano Installer to exit".to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(windows)]
fn wait_for_parent_exit(parent_pid: u32, timeout: Duration) -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    let handle = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, parent_pid) } {
        Ok(handle) => handle,
        Err(_) => return Ok(()), // Parent already exited.
    };
    let wait_ms = timeout.as_millis().min(u32::MAX as u128) as u32;
    let waited = unsafe { WaitForSingleObject(handle, wait_ms) };
    let _ = unsafe { CloseHandle(handle) };
    if waited == WAIT_OBJECT_0 {
        Ok(())
    } else if waited == WAIT_TIMEOUT {
        Err("Timed out waiting for Nano Installer to exit".to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_calendar_versions_and_rejects_prereleases() {
        assert!(is_newer_version("2026.12.11", "2026.12.11-r2"));
        assert!(is_newer_version("2026.12.11-r2", "2026.12.11-r3"));
        assert!(is_newer_version("2026.12.11-r2", "2026.12.12"));
        assert!(is_newer_version("2026.12.11", "2026.12.12"));
        assert!(is_newer_version("2026.12.11", "v2027.1.0"));
        assert!(!is_newer_version("2026.12.11", "v2026.12.11"));
        assert!(!is_newer_version("2026.12.11-r2", "v2026.12.11-r2"));
        assert!(!is_newer_version("2026.12.11-r2", "2026.12.11"));
        assert!(!is_newer_version("2026.12.11", "2026.12.10"));
        assert!(!is_newer_version("2026.12.11", "2026.12.12-rc.1"));
        assert!(!is_newer_version("2026.12.11", "2026.12.12-r0"));
        assert!(!is_newer_version("2026.12.11", "not-a-version"));
    }

    #[test]
    fn sha256_manifest_parses_standard_and_binary_formats() {
        let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let manifest = format!(
            "# comment\n{digest}  dist/Nano-Installer-2026.12.12-macos-arm64.zip\n\
             fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210 *nano-installer-gui-x64.exe\n"
        );
        assert_eq!(
            parse_sha256_manifest(&manifest, "Nano-Installer-2026.12.12-macos-arm64.zip").unwrap(),
            digest
        );
        assert_eq!(
            parse_sha256_manifest(&manifest, "nano-installer-gui-x64.exe").unwrap(),
            "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210"
        );
        assert!(parse_sha256_manifest(&manifest, "missing.zip").is_err());
    }

    #[test]
    fn sha256_verification_accepts_valid_file_and_rejects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("payload.bin");
        fs::write(&file, b"nano-installer-test-payload").unwrap();
        let digest = compute_file_sha256(&file).unwrap();
        let manifest = format!("{digest}  payload.bin\n");

        assert_eq!(
            verify_file_against_manifest(&file, &manifest, "payload.bin").unwrap(),
            digest
        );

        fs::write(&file, b"tampered-payload").unwrap();
        assert!(verify_file_against_manifest(&file, &manifest, "payload.bin").is_err());
    }

    #[test]
    fn detects_macos_app_bundle_only_when_inside_contents_macos() {
        assert_eq!(
            detect_macos_app_bundle(Path::new(
                "/Applications/Nano Installer.app/Contents/MacOS/nano-installer-gui"
            )),
            Some(PathBuf::from("/Applications/Nano Installer.app"))
        );
        assert_eq!(
            detect_macos_app_bundle(Path::new(
                "/Users/nick/work/nano-installer/target/debug/nano-installer-gui"
            )),
            None
        );
    }

    #[test]
    fn parses_github_release_and_matches_platform_assets() {
        let json = r###"{
            "tag_name": "v2026.12.12",
            "html_url": "https://github.com/nick2781/nano-installer/releases/tag/v2026.12.12",
            "body": "## Highlights\n- Added macOS self-update\n- Improved themes",
            "assets": [
                {
                    "name": "Nano-Installer-2026.12.12-macos-arm64.zip",
                    "browser_download_url": "https://github.com/nick2781/nano-installer/releases/download/v2026.12.12/Nano-Installer-2026.12.12-macos-arm64.zip",
                    "size": 12345678
                },
                {
                    "name": "Nano-Installer-2026.12.12-macos-arm64.zip.sha256",
                    "browser_download_url": "https://github.com/nick2781/nano-installer/releases/download/v2026.12.12/Nano-Installer-2026.12.12-macos-arm64.zip.sha256",
                    "size": 100
                },
                {
                    "name": "Nano-Installer-2026.12.12-windows-x64.exe",
                    "browser_download_url": "https://github.com/nick2781/nano-installer/releases/download/v2026.12.12/Nano-Installer-2026.12.12-windows-x64.exe",
                    "size": 9876543
                },
                {
                    "name": "Nano-Installer-2026.12.12-windows-x64.exe.sha256",
                    "browser_download_url": "https://github.com/nick2781/nano-installer/releases/download/v2026.12.12/Nano-Installer-2026.12.12-windows-x64.exe.sha256",
                    "size": 100
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/nick2781/nano-installer/releases/download/v2026.12.12/SHA256SUMS.txt",
                    "size": 512
                }
            ]
        }"###;

        let dir = tempfile::tempdir().unwrap();
        let fake_bundle_exe = dir
            .path()
            .join("Nano Installer.app/Contents/MacOS/nano-installer-gui");
        fs::create_dir_all(fake_bundle_exe.parent().unwrap()).unwrap();
        fs::write(&fake_bundle_exe, b"bin").unwrap();

        let mac =
            parse_github_release(json, "2026.12.11", HostTarget::MacOsArm64, &fake_bundle_exe)
                .unwrap();
        assert!(mac.is_newer);
        assert!(mac.blocker.is_none(), "{:?}", mac.blocker);
        let mac_pkg = mac.package.unwrap();
        assert_eq!(
            mac_pkg.asset.name,
            "Nano-Installer-2026.12.12-macos-arm64.zip"
        );
        assert_eq!(
            mac_pkg.checksum_asset.name,
            "Nano-Installer-2026.12.12-macos-arm64.zip.sha256"
        );

        let bare_mac = parse_github_release(
            json,
            "2026.12.11",
            HostTarget::MacOsArm64,
            &dir.path().join("nano-installer-gui"),
        )
        .unwrap();
        assert_eq!(bare_mac.blocker, Some(SelfUpdateBlocker::NotInAppBundle));

        let win_exe = dir.path().join("Nano-Installer-2026.12.11-windows-x64.exe");
        fs::write(&win_exe, b"MZ").unwrap();
        let win =
            parse_github_release(json, "2026.12.11", HostTarget::WindowsX64, &win_exe).unwrap();
        assert!(win.is_newer);
        assert!(win.blocker.is_none(), "{:?}", win.blocker);
        let win_pkg = win.package.unwrap();
        assert_eq!(
            win_pkg.asset.name,
            "Nano-Installer-2026.12.12-windows-x64.exe"
        );
        assert_eq!(
            win_pkg.checksum_asset.name,
            "Nano-Installer-2026.12.12-windows-x64.exe.sha256"
        );

        // Legacy Windows asset names remain supported as fallback.
        let legacy_json = r###"{
            "tag_name": "v2026.12.12",
            "html_url": "https://github.com/nick2781/nano-installer/releases/tag/v2026.12.12",
            "assets": [
                {
                    "name": "nano-installer-gui-x64.exe",
                    "browser_download_url": "https://github.com/nick2781/nano-installer/releases/download/v2026.12.12/nano-installer-gui-x64.exe",
                    "size": 9876543
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://github.com/nick2781/nano-installer/releases/download/v2026.12.12/SHA256SUMS.txt",
                    "size": 512
                }
            ]
        }"###;
        let legacy_win =
            parse_github_release(legacy_json, "2026.12.11", HostTarget::WindowsX64, &win_exe)
                .unwrap();
        let legacy_pkg = legacy_win.package.unwrap();
        assert_eq!(legacy_pkg.asset.name, "nano-installer-gui-x64.exe");
        assert_eq!(legacy_pkg.checksum_asset.name, "SHA256SUMS.txt");
    }

    #[test]
    fn swap_with_rollback_replaces_target_and_restores_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("app.bin");
        let candidate = dir.path().join("candidate.bin");
        let backup = dir.path().join("backup.bin");
        fs::write(&target, b"old-v1").unwrap();
        fs::write(&candidate, b"new-v2").unwrap();

        // Failure during activation must roll back cleanly.
        let err = swap_with_rollback(&target, &candidate, &backup, |_| {
            Err("simulated launch failure".to_string())
        })
        .unwrap_err();
        assert!(err.contains("simulated launch failure"));
        assert_eq!(fs::read(&target).unwrap(), b"old-v1");
        assert_eq!(fs::read(&candidate).unwrap(), b"new-v2");
        assert!(!backup.exists());

        // Success moves candidate into target and leaves old version in backup.
        swap_with_rollback(&target, &candidate, &backup, |path| {
            assert_eq!(fs::read(path).unwrap(), b"new-v2");
            Ok(())
        })
        .unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new-v2");
        assert_eq!(fs::read(&backup).unwrap(), b"old-v1");
        assert!(!candidate.exists());
    }
}
