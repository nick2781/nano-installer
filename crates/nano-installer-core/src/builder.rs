//! Project inspection, setup packaging, resource injection, and MSI wrapping.
//!
//! This module is compiled only when the `builder` feature is enabled (CLI,
//! GUI, and workspace tests). Runtime stubs and the uninstaller disable the
//! `builder` feature so archive writers (`zip`), MSI creation, and PE resource
//! injection stay out of runtime dependency graphs.

use anyhow::{Context, Result, bail};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(windows)]
use crate::msi;
use crate::{
    BUNDLE_MAGIC, BUNDLE_VERSION, DEFAULT_DIALOG_LAYOUT, FOOTER_MAGIC, config,
    delta::{self, UpdateSummary},
    icon, manifest, net, plugin, shell, validate_output_filename, version,
};

static TEMP_EXE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct BuildRequest {
    pub project_dir: PathBuf,
    pub output: Option<PathBuf>,
    pub stub_directory: Option<PathBuf>,
    /// The payload archive of an earlier release, when this build is an update
    /// package rather than a full setup.
    ///
    /// An update package carries only the files whose bytes differ from that
    /// release and installs over exactly it, so it is a fraction of the full
    /// setup. The project's own payload stays the source of the new version.
    pub delta_from: Option<PathBuf>,
    /// Where to write the installer package that wraps the finished setup, when
    /// this build is asked for one.
    ///
    /// The package is written after the project's own command has had the setup
    /// -- signing is what that command is for -- so the image it carries is the
    /// one a machine will install.
    pub msi: Option<PathBuf>,
    /// Dotted `key.path=value` overrides applied to `installer_config.json` in
    /// memory before validation, PE resource injection, and bundling.
    pub config_overrides: Vec<(String, String)>,
    /// Optional path where the finalized self-contained uninstaller is also
    /// written as a standalone file (for signature verification or reuse across
    /// batch channel builds).
    pub export_uninstaller: Option<PathBuf>,
    /// Optional path to a prebuilt (typically already signed) self-contained
    /// uninstaller to embed via `NVPATCH1` instead of rebuilding and re-signing
    /// `uninst.exe` on every channel build.
    pub reuse_uninstaller: Option<PathBuf>,
    /// Optional external payload archive path (outside `project_dir`), bundled
    /// under `resources.payload_file` (or `payload/<filename>`) without mutating
    /// the project tree.
    pub payload: Option<PathBuf>,
    /// Optional external tools directory (outside `project_dir`), bundled under
    /// `tools/` with `resources.tools_dir = "tools"` without mutating the
    /// project tree.
    pub tools_dir: Option<PathBuf>,
}

impl BuildRequest {
    pub fn new(project_dir: impl Into<PathBuf>) -> Self {
        Self {
            project_dir: project_dir.into(),
            output: None,
            stub_directory: None,
            delta_from: None,
            msi: None,
            config_overrides: Vec::new(),
            export_uninstaller: None,
            reuse_uninstaller: None,
            payload: None,
            tools_dir: None,
        }
    }
}

/// Parses one `--set key.path=value` CLI argument into `(path, raw_value)`.
pub fn parse_config_override(raw: &str) -> Result<(String, String)> {
    let Some((path, value)) = raw.split_once('=') else {
        bail!("--set expects `key.path=value`, got `{raw}`");
    };
    let path = path.trim();
    if path.is_empty() || path.split('.').any(|segment| segment.trim().is_empty()) {
        bail!("--set path must be a non-empty dotted key path, got `{raw}`");
    }
    Ok((path.to_string(), value.to_string()))
}

/// Applies dotted `key.path=value` overrides to an in-memory project config.
///
/// Existing scalar types (`bool`, `number`, `string`) are preserved so version
/// numbers like `2026.9` or channel IDs stay strings when the existing field is
/// a string, while `json:<literal>` lets callers supply explicit typed JSON
/// values for newly introduced keys.
pub(crate) fn apply_config_overrides(
    config: &mut serde_json::Value,
    overrides: &[(String, String)],
) -> Result<()> {
    for (path, raw_value) in overrides {
        let segments: Vec<&str> = path.split('.').map(str::trim).collect();
        if segments.is_empty() || segments.iter().any(|segment| segment.is_empty()) {
            bail!("invalid config override path: `{path}`");
        }
        let mut cursor = config
            .as_object_mut()
            .context("installer_config.json root must be a JSON object")?;
        for segment in &segments[..segments.len() - 1] {
            let entry = cursor
                .entry((*segment).to_string())
                .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
            if !entry.is_object() {
                bail!(
                    "cannot override `{path}`: intermediate key `{segment}` is not a JSON object"
                );
            }
            cursor = entry
                .as_object_mut()
                .expect("intermediate entry checked to be an object");
        }
        let leaf = segments[segments.len() - 1];
        let parsed = if let Some(json_literal) = raw_value.strip_prefix("json:") {
            serde_json::from_str::<serde_json::Value>(json_literal)
                .with_context(|| format!("invalid JSON value for override `{path}`"))?
        } else {
            match cursor.get(leaf) {
                Some(serde_json::Value::Bool(_)) => {
                    match raw_value.trim().to_ascii_lowercase().as_str() {
                        "true" => serde_json::Value::Bool(true),
                        "false" => serde_json::Value::Bool(false),
                        _ => bail!(
                            "override `{path}` expects a boolean (`true` or `false`), got `{raw_value}`"
                        ),
                    }
                }
                Some(serde_json::Value::Number(_)) => {
                    if let Ok(int) = raw_value.trim().parse::<i64>() {
                        serde_json::Value::Number(int.into())
                    } else if let Ok(uint) = raw_value.trim().parse::<u64>() {
                        serde_json::Value::Number(uint.into())
                    } else if let Ok(float) = raw_value.trim().parse::<f64>()
                        && let Some(number) = serde_json::Number::from_f64(float)
                    {
                        serde_json::Value::Number(number)
                    } else {
                        bail!("override `{path}` expects a number, got `{raw_value}`");
                    }
                }
                _ => serde_json::Value::String(raw_value.clone()),
            }
        };
        cursor.insert(leaf.to_string(), parsed);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PayloadFormat {
    SevenZip,
    Zip,
}

impl PayloadFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::SevenZip => "7z / LZMA",
            Self::Zip => "ZIP / Deflate",
        }
    }

    pub fn stub_name(self) -> &'static str {
        match self {
            Self::SevenZip => "lzma-stub-native.exe",
            Self::Zip => "zlib-stub-native.exe",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProjectSummary {
    pub project_dir: PathBuf,
    pub project_name: String,
    pub project_version: String,
    pub file_version: String,
    pub default_locale: String,
    pub output_path: PathBuf,
    pub installer_icon: Option<PathBuf>,
    pub uninstaller_name: String,
    pub uninstaller_icon: Option<PathBuf>,
    pub default_install_path: Option<String>,
    pub payload_path: PathBuf,
    /// What the setup carries, which for an update package is the archive this
    /// build wrote rather than the project's own payload.
    pub payload_size: u64,
    /// The format of the payload this setup carries: the project's own payload,
    /// or the update archive a `delta_from` build writes.
    pub payload_format: PayloadFormat,
    /// Whether the generated setup asks Windows for administrator rights.
    pub require_admin: bool,
    /// Whether the generated setup scales its interface with the display DPI.
    pub dpi_aware: bool,
    /// Resolved interactive UI renderer (`"gpui"` or `"win32"`).
    pub ui_renderer: String,
    /// Detected layout file format (`"json"`, `"xml"`, or `"mixed"`).
    pub layout_format: String,
    /// Configured `gpui-kit` theme mode (`"system"`, `"light"`, or `"dark"`).
    pub ui_theme: String,
    /// Optional `#RRGGBB` accent color configured under `ui.accent`.
    pub ui_accent: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildStage {
    Validating,
    SelectingStub,
    Packing,
    WritingResources,
    /// Wrapping the finished setup in the package an administrator deploys.
    Packaging,
    Complete,
}

#[derive(Clone, Debug)]
pub struct BuildEvent {
    pub stage: BuildStage,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct BuildResult {
    pub summary: ProjectSummary,
    pub stub_path: PathBuf,
    pub bundle_size: u64,
    pub output_size: u64,
    /// What building an update package came to, and `None` for a full setup.
    pub update: Option<UpdateSummary>,
    /// What wrapping the setup in an installer package came to, and `None` for
    /// a build that was not asked for one.
    pub msi: Option<MsiSummary>,
}

/// What an installer package around a finished setup came to.
#[derive(Clone, Debug)]
pub struct MsiSummary {
    pub output_path: PathBuf,
    pub output_size: u64,
    /// The code that names this version of the product to Windows Installer.
    pub product_code: String,
    /// The code that names the product across versions, which is what makes a
    /// newer package upgrade an older one.
    pub upgrade_code: String,
    /// The directory the package installs into unless a caller names another.
    pub install_directory: String,
    /// Whether the package installs for the machine or for one user.
    pub per_machine: bool,
}

pub fn inspect_project(project: impl AsRef<Path>) -> Result<ProjectSummary> {
    inspect_project_with_options(project, None, None)
}

pub fn inspect_project_with_options(
    project: impl AsRef<Path>,
    payload_override: Option<&Path>,
    tools_dir_override: Option<&Path>,
) -> Result<ProjectSummary> {
    let project = project.as_ref();
    let mut config = read_project_config(project)?;
    let (resolved_payload, resolved_tools) =
        normalize_external_inputs(&mut config, payload_override, tools_dir_override)?;
    inspect_project_with_config(
        project,
        &config,
        resolved_payload.as_deref(),
        resolved_tools.as_deref(),
    )
}

fn normalize_external_inputs(
    config: &mut serde_json::Value,
    payload_override: Option<&Path>,
    tools_dir_override: Option<&Path>,
) -> Result<(Option<PathBuf>, Option<PathBuf>)> {
    let mut external_payload = None;
    if let Some(path) = payload_override {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("app.7z");
        let virtual_name = format!("payload/{file_name}");
        set_nested_string(config, &["resources", "payload_file"], &virtual_name)?;
        external_payload = Some(path.to_path_buf());
    } else if let Some(configured) = configured_payload_file(config).map(str::to_string) {
        let candidate = Path::new(&configured);
        if candidate.is_absolute() {
            let file_name = candidate
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
                .unwrap_or("app.7z");
            let virtual_name = format!("payload/{file_name}");
            set_nested_string(config, &["resources", "payload_file"], &virtual_name)?;
            external_payload = Some(candidate.to_path_buf());
        }
    }

    let mut external_tools = None;
    if let Some(dir) = tools_dir_override {
        if !dir.is_dir() {
            bail!("missing tools directory: {}", dir.display());
        }
        set_nested_string(config, &["resources", "tools_dir"], "tools")?;
        external_tools = Some(dir.to_path_buf());
    } else if let Some(configured) = config["resources"]["tools_dir"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
    {
        let candidate = Path::new(&configured);
        if candidate.is_absolute() {
            if !candidate.is_dir() {
                bail!("missing tools directory: {}", candidate.display());
            }
            set_nested_string(config, &["resources", "tools_dir"], "tools")?;
            external_tools = Some(candidate.to_path_buf());
        }
    }

    Ok((external_payload, external_tools))
}

fn set_nested_string(config: &mut serde_json::Value, segments: &[&str], value: &str) -> Result<()> {
    let mut cursor = config
        .as_object_mut()
        .context("installer_config.json root must be a JSON object")?;
    for segment in &segments[..segments.len() - 1] {
        let entry = cursor
            .entry((*segment).to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        cursor = entry
            .as_object_mut()
            .with_context(|| format!("section `{segment}` must be a JSON object"))?;
    }
    cursor.insert(
        segments[segments.len() - 1].to_string(),
        serde_json::Value::String(value.to_string()),
    );
    Ok(())
}

fn configured_payload_file(config: &serde_json::Value) -> Option<&str> {
    config["resources"]["payload_file"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn project_embeds_uninstaller(
    config: &serde_json::Value,
    export_requested: bool,
    reuse_requested: bool,
) -> bool {
    if configured_payload_file(config).is_some() || export_requested || reuse_requested {
        return true;
    }
    config["wizard"]["uninstall_pages"]
        .as_array()
        .is_some_and(|pages| !pages.is_empty())
}

fn inspect_project_with_config(
    project: &Path,
    config: &serde_json::Value,
    payload_override: Option<&Path>,
    tools_dir_override: Option<&Path>,
) -> Result<ProjectSummary> {
    config::audit(config)?;
    let output_path = default_output_for_project(project, config)?;
    let (payload_path, declared_format, payload_size) = if let Some(external) = payload_override {
        let format = payload_format(external)?;
        let size = std::fs::metadata(external)?.len();
        (external.to_path_buf(), format, size)
    } else if let Some(payload_rel) = configured_payload_file(config) {
        let path = project.join(payload_rel);
        let format = payload_format(&path)?;
        let size = std::fs::metadata(&path)?.len();
        (path, format, size)
    } else {
        let has_script = project.join("scripts").join("install.rhai").is_file()
            || project.join("scripts").join("bootstrap.rhai").is_file();
        if !has_script {
            bail!(
                "resources.payload_file is required (or provide scripts/install.rhai or scripts/bootstrap.rhai for a payload-less bootstrapper)"
            );
        }
        let inferred = config["components"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|item| item["payload"].as_str())
            .map(|rel| payload_format(&project.join(rel)))
            .transpose()?
            .unwrap_or(PayloadFormat::Zip);
        (PathBuf::new(), inferred, 0)
    };
    // One stub unpacks every payload a setup carries, so a component in another
    // format is a build error rather than an install that fails on the machine the
    // product is being installed on.
    for item in config["components"]["items"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let (Some(id), Some(payload)) = (item["id"].as_str(), item["payload"].as_str()) else {
            continue;
        };
        let format = payload_format(&project.join(payload))?;
        if format != declared_format {
            bail!(
                "component {id} carries a {format:?} payload while resources.payload_file is {declared_format:?}; a setup unpacks every payload with one runtime"
            );
        }
    }
    // A dependency's program is part of the setup, so a project that names one
    // it does not ship is a build error rather than an install that fails on
    // the machine that needed it.
    for item in config["dependencies"]["items"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let (Some(id), Some(payload)) = (item["id"].as_str(), item["payload"].as_str()) else {
            continue;
        };
        let path = project.join(payload);
        if !path.is_file() {
            bail!("dependency {id} ships no program at {}", path.display());
        }
    }
    let project_name = config["project"]["name"]
        .as_str()
        .or_else(|| config["project"]["output_name"].as_str())
        .unwrap_or("nano-installer package")
        .to_string();
    let project_version = config["project"]["version"]
        .as_str()
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .to_string();
    let file_version = config["project"]["file_version"]
        .as_str()
        .unwrap_or(&project_version)
        .to_string();
    let default_locale = config["localization"]["default_locale"]
        .as_str()
        .unwrap_or("zh-CN")
        .to_string();
    let installer_icon = config["output"]["installer_icon"]
        .as_str()
        .map(|path| project.join(path));
    let uninstaller_name = config["output"]["uninstaller_name"]
        .as_str()
        .unwrap_or("uninst.exe")
        .to_string();
    let uninstaller_icon = uninstaller_icon_path(project, config);
    let default_install_path = config["install"]["default_path"]
        .as_str()
        .map(str::to_string);
    validate_project_paths(
        project,
        config,
        installer_icon.as_deref(),
        tools_dir_override,
    )?;
    validate_project_scripts(project)?;
    let manifest = manifest::ManifestSettings::from_config(config);
    let ui_settings = crate::ui_schema::UiSettings::from_config(config)?;
    let (layout_format, has_json_layout) = detect_project_layout_format(config);
    let ui_renderer = match ui_settings.renderer {
        crate::ui_schema::UiRenderer::Gpui => "gpui",
        crate::ui_schema::UiRenderer::Win32 => "win32",
        crate::ui_schema::UiRenderer::Auto => {
            if has_json_layout {
                "gpui"
            } else {
                "win32"
            }
        }
    }
    .to_string();
    let ui_theme = match ui_settings.theme {
        crate::ui_schema::UiThemeMode::System => "system",
        crate::ui_schema::UiThemeMode::Light => "light",
        crate::ui_schema::UiThemeMode::Dark => "dark",
    }
    .to_string();
    let ui_accent = ui_settings.accent.map(|rgb| format!("#{rgb:06X}"));
    let mut warnings = asset_scale_warnings(project, config)?;
    warnings.extend(locale_scale_warnings(project, config)?);
    warnings.sort();
    warnings.dedup();
    Ok(ProjectSummary {
        project_dir: project.to_path_buf(),
        project_name,
        project_version,
        file_version,
        default_locale,
        output_path,
        installer_icon,
        uninstaller_name,
        uninstaller_icon,
        default_install_path,
        payload_path,
        payload_size,
        payload_format: declared_format,
        require_admin: manifest.require_admin,
        dpi_aware: manifest.dpi_aware,
        ui_renderer,
        layout_format,
        ui_theme,
        ui_accent,
        warnings,
    })
}

/// Detects whether a project's declared wizard layouts are JSON, XML, or mixed.
fn detect_project_layout_format(config: &serde_json::Value) -> (String, bool) {
    let mut has_json = false;
    let mut has_xml = false;
    for key in ["pages", "uninstall_pages"] {
        for page in config["wizard"][key].as_array().into_iter().flatten() {
            let Some(file) = page["layout"].as_str() else {
                continue;
            };
            if Path::new(file)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                has_json = true;
            } else {
                has_xml = true;
            }
        }
    }
    let format = match (has_json, has_xml) {
        (true, false) => "json",
        (true, true) => "mixed",
        _ => "xml",
    };
    (format.to_string(), has_json)
}

/// A directory a build writes into and removes when it ends.
///
/// An update package is assembled outside the project -- the archive is this
/// build's own work rather than a file the author wrote -- so it lives in the
/// temporary directory and goes away with the build that made it.
struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
    fn create() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "nano-installer-build-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path)
            .with_context(|| format!("failed to create {}", path.display()))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn build_project(request: BuildRequest) -> Result<BuildResult> {
    build_project_with_progress(request, |_| {})
}

pub fn build_project_with_progress(
    request: BuildRequest,
    mut progress: impl FnMut(BuildEvent),
) -> Result<BuildResult> {
    progress(BuildEvent {
        stage: BuildStage::Validating,
        message: "Validating project".to_string(),
    });
    let project = request.project_dir;
    let mut config = read_project_config(&project)?;
    apply_config_overrides(&mut config, &request.config_overrides)?;
    let (external_payload, external_tools) = normalize_external_inputs(
        &mut config,
        request.payload.as_deref(),
        request.tools_dir.as_deref(),
    )?;
    let mut summary = inspect_project_with_config(
        &project,
        &config,
        external_payload.as_deref(),
        external_tools.as_deref(),
    )?;
    if let Some(output) = request.output {
        summary.output_path = output;
    }
    progress(BuildEvent {
        stage: BuildStage::Validating,
        message: format!(
            "Project: {} {}",
            summary.project_name, summary.project_version
        ),
    });
    let has_payload = !summary.payload_path.as_os_str().is_empty();
    let payload_desc = if has_payload {
        format!(
            "Payload: {} ({}; {})",
            summary.payload_path.display(),
            summary.payload_format.label(),
            format_build_size(summary.payload_size)
        )
    } else {
        "Payload: none (payload-less script bootstrapper)".to_string()
    };
    progress(BuildEvent {
        stage: BuildStage::Validating,
        message: payload_desc,
    });
    progress(BuildEvent {
        stage: BuildStage::Validating,
        message: format!("Output: {}", summary.output_path.display()),
    });
    let output = &summary.output_path;
    // An update package carries only what changed since the release it is built
    // from, so the archive the setup embeds is one this build writes rather than
    // the project's own payload.
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut update: Option<UpdateSummary> = None;
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut update_plan: Option<Vec<u8>> = None;
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut update_archive: Option<PathBuf> = None;
    // Keep the delta archive alive until packing is complete.
    let mut _update_scratch: Option<ScratchDirectory> = None;
    if let Some(from) = request.delta_from.as_deref() {
        if !has_payload {
            bail!(
                "{}: a payload-less bootstrapper cannot be built as a delta update package",
                from.display()
            );
        }
        if config["components"]["items"]
            .as_array()
            .map(|items| !items.is_empty())
            .unwrap_or(false)
        {
            bail!(
                "{}: an update package is built from a project whose content is one payload, and \
                 this project cuts its content into components; ship the full setup instead",
                from.display()
            );
        }
        #[cfg(not(windows))]
        {
            let _ = from;
            bail!(
                "--delta-from expands archives through the Windows runtime stubs and is only supported on Windows"
            );
        }
        #[cfg(windows)]
        {
            let scratch = ScratchDirectory::create()?;
            let archive = scratch.path().join("update.zip");
            let (plan, built) = delta::build_update(
                from,
                &summary.payload_path,
                config["project"]["version"].as_str().unwrap_or_default(),
                request.stub_directory.as_deref(),
                scratch.path(),
                &archive,
            )?;
            progress(BuildEvent {
                stage: BuildStage::Packing,
                message: format!(
                    "Update package from {}: {} file(s) kept on the machine, {} carried ({})",
                    from.display(),
                    built.kept,
                    built.changed,
                    format_build_size(built.archive_size)
                ),
            });
            update = Some(built);
            update_plan = Some(plan.to_json_bytes()?);
            update_archive = Some(archive);
            _update_scratch = Some(scratch);
            // What this setup carries is the update archive, and the runtime it
            // embeds is the one that unpacks that archive.
            summary.payload_format = PayloadFormat::Zip;
            summary.payload_size = built.archive_size;
        }
    }
    let version_info = installer_version_info(&config, output)?;
    progress(BuildEvent {
        stage: BuildStage::SelectingStub,
        message: format!("Selecting {}", summary.payload_format.stub_name()),
    });
    let stub = find_native_stub(
        summary.payload_format.stub_name(),
        request.stub_directory.as_deref(),
    )?;
    progress(BuildEvent {
        stage: BuildStage::SelectingStub,
        message: format!(
            "Installer stub: {} ({})",
            stub.display(),
            format_build_size(std::fs::metadata(&stub)?.len())
        ),
    });
    let raw_stub_size = std::fs::metadata(&stub)?.len();
    let uninstaller_name = config["output"]["uninstaller_name"]
        .as_str()
        .unwrap_or("uninst.exe");
    validate_output_filename(uninstaller_name, "output.uninstaller_name")?;
    // A package stores its text in this machine's code page, which is worth
    // knowing before the build spends anything on a setup nobody can package.
    if request.msi.is_some() {
        #[cfg(not(windows))]
        bail!("--msi packaging requires Windows Installer APIs and is only supported on Windows");
        #[cfg(windows)]
        {
            if !has_payload {
                bail!("a payload-less bootstrapper cannot be wrapped as an MSI package");
            }
            msi::ensure_text_is_storable(
                &summary.project_name,
                config["project"]["publisher"]
                    .as_str()
                    .unwrap_or("nano-installer"),
                uninstaller_name,
            )?;
        }
    }
    let embed_uninstaller = project_embeds_uninstaller(
        &config,
        request.export_uninstaller.is_some(),
        request.reuse_uninstaller.is_some(),
    );
    let uninstaller = if embed_uninstaller {
        progress(BuildEvent {
            stage: BuildStage::SelectingStub,
            message: format!(
                "Uninstaller stub: {} ({}; shared runtime)",
                stub.display(),
                format_build_size(raw_stub_size)
            ),
        });
        progress(BuildEvent {
            stage: BuildStage::SelectingStub,
            message: format!("Building self-contained uninstaller: {uninstaller_name}"),
        });
        progress(BuildEvent {
            stage: BuildStage::Packing,
            message: "Packing project resources".to_string(),
        });
        let bytes = if let Some(reused_path) = request.reuse_uninstaller.as_deref() {
            let bytes = load_reused_uninstaller(reused_path)?;
            progress(BuildEvent {
                stage: BuildStage::Packing,
                message: format!(
                    "Reusing prebuilt uninstaller: {} ({})",
                    reused_path.display(),
                    format_build_size(bytes.len() as u64)
                ),
            });
            bytes
        } else {
            build_uninstaller_executable(&project, &config, &stub, uninstaller_name, |message| {
                progress(BuildEvent {
                    stage: BuildStage::Packing,
                    message,
                });
            })?
        };
        if let Some(export_path) = request.export_uninstaller.as_deref() {
            if let Some(parent) = export_path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(export_path, &bytes).with_context(|| {
                format!("failed to export uninstaller to {}", export_path.display())
            })?;
            progress(BuildEvent {
                stage: BuildStage::Packing,
                message: format!(
                    "Exported standalone uninstaller to {} ({})",
                    export_path.display(),
                    format_build_size(bytes.len() as u64)
                ),
            });
        }
        Some(bytes)
    } else {
        progress(BuildEvent {
            stage: BuildStage::Packing,
            message: "Payload-less standalone bootstrapper: skipping uninstaller build".to_string(),
        });
        None
    };
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(&stub, output)
        .with_context(|| format!("failed to create {}", output.display()))?;
    progress(BuildEvent {
        stage: BuildStage::Packing,
        message: format!("Copied installer stub to {}", output.display()),
    });
    let setup_pe_bytes = (|| -> Result<Vec<u8>> {
        progress(BuildEvent {
            stage: BuildStage::WritingResources,
            message: "Writing icon and version resources".to_string(),
        });
        if let Some(configured_icon) = config["output"]["installer_icon"].as_str() {
            let icon_path = project.join(configured_icon);
            progress(BuildEvent {
                stage: BuildStage::WritingResources,
                message: format!("Applying installer icon: {}", icon_path.display()),
            });
            icon::replace_exe_icon(output, &icon_path)?;
        }
        progress(BuildEvent {
            stage: BuildStage::WritingResources,
            message: format!("Writing VERSIONINFO: {}", summary.file_version),
        });
        version::replace_exe_version_info(output, &version_info)?;
        let manifest = manifest::ManifestSettings::from_config(&config);
        progress(BuildEvent {
            stage: BuildStage::WritingResources,
            message: format!(
                "Writing application manifest (elevation: {}, DPI aware: {})",
                if manifest.require_admin {
                    "requested"
                } else {
                    "as the user"
                },
                if manifest.dpi_aware { "yes" } else { "no" }
            ),
        });
        manifest::replace_exe_manifest(output, &manifest)?;
        std::fs::read(output).with_context(|| format!("failed to read {}", output.display()))
    })();
    let setup_pe_bytes = match setup_pe_bytes {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = std::fs::remove_file(output);
            return Err(error);
        }
    };
    let mut extras: Vec<(String, Vec<u8>)> = Vec::new();
    if let Some(uninstaller) = uninstaller {
        let embedded_uninstaller_name = format!("runtime/{uninstaller_name}");
        let uninstaller_full_len = uninstaller.len() as u64;
        let embedded_uninstaller =
            match crate::bundle::encode_self_patch(&setup_pe_bytes, &uninstaller) {
                Ok(bytes) => bytes,
                Err(error) => {
                    let _ = std::fs::remove_file(output);
                    return Err(error);
                }
            };
        progress(BuildEvent {
            stage: BuildStage::Packing,
            message: format!(
                "Uninstaller target: {uninstaller_name}; embedding as {embedded_uninstaller_name} ({} -> {})",
                format_build_size(uninstaller_full_len),
                format_build_size(embedded_uninstaller.len() as u64)
            ),
        });
        extras.push((embedded_uninstaller_name, embedded_uninstaller));
    }
    progress(BuildEvent {
        stage: BuildStage::Packing,
        message: if has_payload {
            "Bundled runtime install handler (runs only after the user clicks Install): staged payload extraction, uninstaller deployment, manifest and registry registration"
                .to_string()
        } else {
            "Bundled payload-less script bootstrapper runtime".to_string()
        },
    });
    if let Some(plan) = update_plan {
        extras.push((delta::UPDATE_PLAN.to_string(), plan));
    }
    let effective_payload_override = update_archive.as_deref().or(external_payload.as_deref());
    let bundle = match pack_project_with_config(
        &project,
        &config,
        extras,
        effective_payload_override,
        external_tools.as_deref(),
        true,
        // The setup can open every page the project declares, so it carries them
        // all; only the icons it injects as resources stay out.
        BundleContents::default(),
        |message| {
            progress(BuildEvent {
                stage: BuildStage::Packing,
                message,
            });
        },
    ) {
        Ok(bundle) => bundle,
        Err(error) => {
            let _ = std::fs::remove_file(output);
            return Err(error);
        }
    };
    let mut file = OpenOptions::new().append(true).open(output)?;
    progress(BuildEvent {
        stage: BuildStage::WritingResources,
        message: format!(
            "Appending resource bundle ({})",
            format_build_size(bundle.len() as u64)
        ),
    });
    file.write_all(&bundle)?;
    file.write_all(&(bundle.len() as u64).to_le_bytes())?;
    file.write_all(FOOTER_MAGIC)?;
    progress(BuildEvent {
        stage: BuildStage::WritingResources,
        message: "Writing bundle size and footer marker".to_string(),
    });
    file.flush()?;
    drop(file);
    // The setup is complete and in place, which is when a project's own command
    // gets it -- NSIS's `!finalize`. Signing appends a certificate table behind
    // the footer, which is why a signed setup still installs: the runtime
    // searches the end of the file for the footer rather than reading it there.
    if let Some(command) = finalize_command(&config, "installer") {
        let outcome = run_finalize("finalize.installer", command, output, |message| {
            progress(BuildEvent {
                stage: BuildStage::WritingResources,
                message,
            })
        });
        if outcome.is_err() {
            // A setup the project's own command refused is not one to leave
            // lying about: a later step of the same pipeline would pick it up
            // and ship a file nobody signed.
            let _ = std::fs::remove_file(output);
        }
        outcome?;
    }
    let output_size = std::fs::metadata(output)?.len();
    // An installer package wraps the setup the project's own command has just
    // had, so what it carries is the file a machine will install.
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut msi = None;
    #[cfg(windows)]
    if let Some(msi_output) = request.msi {
        for key in ["silent_mode_support", "uninstall_mode_support"] {
            if config["advanced"][key].as_bool() != Some(true) {
                bail!(
                    "an installer package drives the setup with no window, which this project does \
                     not support: set advanced.{key} to true in installer_config.json"
                );
            }
        }
        progress(BuildEvent {
            stage: BuildStage::Packaging,
            message: format!("Wrapping the setup in {}", msi_output.display()),
        });
        let wrapped = msi::write_wrapper(&msi::Wrapper {
            setup: output,
            output: &msi_output,
            product_name: &summary.project_name,
            product_version: &summary.project_version,
            manufacturer: config["project"]["publisher"]
                .as_str()
                .unwrap_or("nano-installer"),
            locale: &summary.default_locale,
            uninstaller_name,
            require_admin: summary.require_admin,
        })?;
        // The package is a file this build finished, so a project's own command
        // gets it the same way the setup does: an estate signs the package it
        // deploys, and the package is what a machine really sees. Signing an MSI
        // rewrites it, so what the build reports about the package is read from
        // disk after the command rather than from the wrapper that was written.
        if let Some(command) = finalize_command(&config, "package") {
            let outcome = run_finalize("finalize.package", command, &wrapped.output, |message| {
                progress(BuildEvent {
                    stage: BuildStage::Packaging,
                    message,
                })
            });
            if outcome.is_err() {
                // A package the project's own command refused is not one to leave
                // lying about: the next step of a pipeline would deploy a package
                // nobody signed.
                let _ = std::fs::remove_file(&wrapped.output);
            }
            outcome?;
        }
        let package_size = std::fs::metadata(&wrapped.output)?.len();
        progress(BuildEvent {
            stage: BuildStage::Packaging,
            message: format!(
                "Installer package: {} ({}, {}, product code {})",
                wrapped.output.display(),
                format_build_size(package_size),
                if wrapped.per_machine {
                    "for the machine"
                } else {
                    "for one user"
                },
                wrapped.product_code
            ),
        });
        progress(BuildEvent {
            stage: BuildStage::Packaging,
            message: format!(
                "The package installs into {} unless a caller names another directory",
                wrapped.install_directory
            ),
        });
        msi = Some(MsiSummary {
            output_path: wrapped.output,
            output_size: package_size,
            product_code: wrapped.product_code,
            upgrade_code: wrapped.upgrade_code,
            install_directory: wrapped.install_directory,
            per_machine: wrapped.per_machine,
        });
    }
    progress(BuildEvent {
        stage: BuildStage::Complete,
        message: format!("Created {}", output.display()),
    });
    Ok(BuildResult {
        summary,
        stub_path: stub,
        bundle_size: bundle.len() as u64,
        output_size,
        update,
        msi,
    })
}

/// The command a project wants run on a finished file, if it named one.
pub(crate) fn finalize_command<'a>(config: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    config["finalize"][key]
        .as_str()
        .map(str::trim)
        .filter(|command| !command.is_empty())
}

/// Runs a project's finalize command on a file this build has finished.
///
/// The builder's version of NSIS's `!finalize` and `!uninstfinalize`: the
/// project names a command, the builder hands it the file it has just written
/// and waits for the answer. Signing is what that is usually for, and the
/// builder signs nothing itself -- the certificate, and the pipeline that owns
/// it, stay outside. `%1` in the command stands for the file's path, and a
/// command that exits non-zero stops the build: a setup whose signature failed
/// must not be the one that ships.
pub(crate) fn run_finalize(
    setting: &str,
    command: &str,
    file: &Path,
    mut progress: impl FnMut(String),
) -> Result<()> {
    let command = command.replace("%1", &file.display().to_string());
    progress(format!("Running {setting}: {command}"));
    // The command goes into a script of its own rather than straight onto
    // `cmd.exe`'s command line: a command line that names one quoted path and
    // one quoted argument is the shape cmd.exe re-parses wrongly once it holds
    // more than two quote characters, and both the program and the file it is
    // handed may well live under a name with a space in it.
    let scratch = ScratchDirectory::create()?;
    #[cfg(windows)]
    let output = {
        let script = scratch.path().join("finalize.cmd");
        std::fs::write(&script, format!("@echo off\r\n{command}\r\n"))
            .with_context(|| format!("cannot write {setting} to {}", script.display()))?;
        shell::run_captured(
            "cmd.exe",
            &[
                "/d".to_string(),
                "/c".to_string(),
                script.display().to_string(),
            ],
            &|| false,
        )
        .with_context(|| format!("{setting} could not be started: {command}"))?
    };
    #[cfg(not(windows))]
    let output = {
        let script = scratch.path().join("finalize.sh");
        std::fs::write(&script, format!("#!/bin/sh\n{command}\n"))
            .with_context(|| format!("cannot write {setting} to {}", script.display()))?;
        shell::run_captured("/bin/sh", &[script.display().to_string()], &|| false)
            .with_context(|| format!("{setting} could not be started: {command}"))?
    };
    // Whatever the command printed belongs in the build log: a signer that
    // refused the file says why there, and that reason is the whole answer.
    for line in output.stdout.lines().chain(output.stderr.lines()) {
        if !line.trim().is_empty() {
            progress(line.trim_end().to_string());
        }
    }
    if output.code != 0 {
        let code = if output.code < 0 {
            "no exit code".to_string()
        } else {
            format!("exit code {}", output.code)
        };
        bail!("{setting} failed with {code}: {command}");
    }
    Ok(())
}

fn build_uninstaller_executable(
    project: &Path,
    config: &serde_json::Value,
    stub: &Path,
    output_name: &str,
    mut progress: impl FnMut(String),
) -> Result<Vec<u8>> {
    // The uninstaller shows its own pages and the dialog, and no others, so it
    // carries the pictures those name rather than the whole assets directory.
    let contents = uninstaller_bundle_contents(project, config)?;
    let mode_marker = vec![(
        crate::bundle::RUNTIME_MODE_ENTRY.to_string(),
        crate::bundle::RUNTIME_MODE_UNINSTALL.to_vec(),
    )];
    let bundle = pack_project_with_config(
        project,
        config,
        mode_marker,
        None,
        None,
        false,
        contents,
        |message| {
            progress(format!("Uninstaller bundle: {message}"));
        },
    )?;
    let temporary = TemporaryExecutable::copy_from(stub)?;
    if let Some(icon_path) = uninstaller_icon_path(project, config) {
        progress(format!(
            "Applying uninstaller icon: {}",
            icon_path.display()
        ));
        icon::replace_exe_icon(&temporary.path, &icon_path)?;
    }
    let version_info = uninstaller_version_info(config, output_name);
    progress(format!(
        "Writing uninstaller VERSIONINFO: {}",
        version_info.file_version
    ));
    version::replace_exe_version_info(&temporary.path, &version_info)?;
    manifest::replace_exe_manifest(
        &temporary.path,
        &manifest::ManifestSettings::from_config(config),
    )?;
    progress(format!(
        "Appending uninstaller UI bundle ({})",
        format_build_size(bundle.len() as u64)
    ));
    let mut file = OpenOptions::new().append(true).open(&temporary.path)?;
    file.write_all(&bundle)?;
    file.write_all(&(bundle.len() as u64).to_le_bytes())?;
    file.write_all(FOOTER_MAGIC)?;
    file.flush()?;
    drop(file);
    // The uninstaller is finished here, and this is the last moment at which it
    // exists as a file of its own: whatever the project runs on it -- signing it
    // is the usual reason -- is baked into the bytes the setup embeds.
    if let Some(command) = finalize_command(config, "uninstaller") {
        run_finalize(
            "finalize.uninstaller",
            command,
            &temporary.path,
            &mut progress,
        )?;
    }
    let executable = std::fs::read(&temporary.path)?;
    progress(format!(
        "Built self-contained {output_name} ({})",
        format_build_size(executable.len() as u64)
    ));
    Ok(executable)
}

struct TemporaryExecutable {
    path: PathBuf,
}

impl TemporaryExecutable {
    fn copy_from(source: &Path) -> Result<Self> {
        for _ in 0..100 {
            let id = TEMP_EXE_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nano-installer-uninstaller-{}-{id}.exe",
                std::process::id()
            ));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    drop(file);
                    if let Err(error) = std::fs::copy(source, &path) {
                        let _ = std::fs::remove_file(&path);
                        return Err(error).with_context(|| {
                            format!("failed to prepare uninstaller stub: {}", source.display())
                        });
                    }
                    return Ok(Self { path });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error).context("failed to create temporary uninstaller"),
            }
        }
        bail!("failed to allocate a unique temporary uninstaller path")
    }
}

impl Drop for TemporaryExecutable {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A UTF-8 byte order mark, which a Windows editor writes without being asked.
const BYTE_ORDER_MARK: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// The same bytes without a leading byte order mark.
///
/// `serde_json` reads the bytes as UTF-8 and refuses the mark as a value, so a
/// project whose configuration or locale was saved by a Windows editor failed
/// with `expected value at line 1 column 1` -- and writing those two files by
/// hand is what the documentation asks a reader to do, in whatever editor they
/// have. The mark therefore comes off the way in, rather than being passed to a
/// parser, and never reaches the bundle the runtime reads.
pub(crate) fn without_byte_order_mark(data: &[u8]) -> &[u8] {
    match data.strip_prefix(&BYTE_ORDER_MARK[..]) {
        Some(rest) => rest,
        None => data,
    }
}

pub(crate) fn read_project_config(project: &Path) -> Result<serde_json::Value> {
    let path = project.join("installer_config.json");
    let data = std::fs::read(&path)
        .with_context(|| format!("missing project file: {}", path.display()))?;
    serde_json::from_slice(without_byte_order_mark(&data))
        .with_context(|| format!("invalid project config: {}", path.display()))
}

fn load_reused_uninstaller(path: &Path) -> Result<Vec<u8>> {
    if !path.is_file() {
        bail!("reused uninstaller does not exist: {}", path.display());
    }
    let bytes = std::fs::read(path)
        .with_context(|| format!("failed to read reused uninstaller: {}", path.display()))?;
    if !bytes.starts_with(b"MZ") {
        bail!(
            "reused uninstaller is not a Windows PE executable: {}",
            path.display()
        );
    }
    let index = crate::BundleIndex::read(path)?.with_context(|| {
        format!(
            "reused uninstaller has no embedded bundle: {}",
            path.display()
        )
    })?;
    let mode = index.read_file(crate::bundle::RUNTIME_MODE_ENTRY).ok();
    if mode.as_deref() != Some(crate::bundle::RUNTIME_MODE_UNINSTALL) {
        bail!(
            "reused uninstaller is not marked as an uninstaller runtime ({}): {}",
            crate::bundle::RUNTIME_MODE_ENTRY,
            path.display()
        );
    }
    Ok(bytes)
}

pub(crate) fn installer_version_info(
    config: &serde_json::Value,
    output: &Path,
) -> Result<version::VersionInfo> {
    let project = &config["project"];
    let product_name = project["name"]
        .as_str()
        .or_else(|| project["output_name"].as_str())
        .unwrap_or("nano-installer package")
        .to_string();
    let project_version = project["version"]
        .as_str()
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .to_string();
    let file_version = project["file_version"]
        .as_str()
        .unwrap_or(&project_version)
        .to_string();
    let internal_name = project["output_name"]
        .as_str()
        .unwrap_or(&product_name)
        .to_string();
    let original_filename = project["original_filename"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            output
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Setup.exe")
                .to_string()
        });
    let file_description = project["description"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| format!("{product_name} Installer"));
    let locale = config["localization"]["default_locale"]
        .as_str()
        .unwrap_or("en-US");
    let file_version_string = project["file_version_string"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    Ok(version::VersionInfo {
        product_name,
        product_version: file_version.clone(),
        file_description,
        file_version,
        file_version_string,
        company_name: project["publisher"].as_str().map(str::to_string),
        copyright: project["copyright"].as_str().map(str::to_string),
        comments: project["comments"].as_str().map(str::to_string),
        internal_name,
        original_filename,
        language_id: version::language_id(locale),
    })
}

pub(crate) fn uninstaller_version_info(
    config: &serde_json::Value,
    output_name: &str,
) -> version::VersionInfo {
    let project = &config["project"];
    let product_name = project["name"]
        .as_str()
        .or_else(|| project["output_name"].as_str())
        .unwrap_or("nano-installer package");
    let project_version = project["version"]
        .as_str()
        .unwrap_or(env!("CARGO_PKG_VERSION"));
    let file_version = project["file_version"].as_str().unwrap_or(project_version);
    let file_version_string = project["file_version_string"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let internal_name = project["output_name"].as_str().unwrap_or(product_name);
    let locale = config["localization"]["default_locale"]
        .as_str()
        .unwrap_or("en-US");
    version::VersionInfo {
        product_name: product_name.to_string(),
        product_version: file_version.to_string(),
        file_description: format!("{product_name} Uninstaller"),
        file_version: file_version.to_string(),
        file_version_string,
        company_name: project["publisher"].as_str().map(str::to_string),
        copyright: project["copyright"].as_str().map(str::to_string),
        comments: None,
        internal_name: format!("{internal_name}Uninstaller"),
        original_filename: output_name.to_string(),
        language_id: version::language_id(locale),
    }
}

fn uninstaller_icon_path(project: &Path, config: &serde_json::Value) -> Option<PathBuf> {
    config["output"]["uninstaller_icon"]
        .as_str()
        .or_else(|| config["resources"]["uninstaller_icon"].as_str())
        .map(|path| project.join(path))
}

pub(crate) fn default_output_for_project(
    project: &Path,
    config: &serde_json::Value,
) -> Result<PathBuf> {
    let name = config["output"]["installer_name"]
        .as_str()
        .context("output.installer_name is required")?;
    Ok(project.join("dist").join(name))
}

pub(crate) fn payload_format(path: &Path) -> Result<PayloadFormat> {
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("failed to open payload: {}", path.display()))?;
    let mut signature = [0u8; 6];
    file.read_exact(&mut signature)
        .with_context(|| format!("payload is too small: {}", path.display()))?;
    if signature.starts_with(b"PK") {
        Ok(PayloadFormat::Zip)
    } else if signature == [0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C] {
        Ok(PayloadFormat::SevenZip)
    } else {
        bail!("payload must be a ZIP or 7z archive")
    }
}

pub(crate) fn validate_project_paths(
    project: &Path,
    config: &serde_json::Value,
    installer_icon: Option<&Path>,
    tools_dir_override: Option<&Path>,
) -> Result<()> {
    if let Some(name) = config["output"]["uninstaller_name"].as_str() {
        validate_output_filename(name, "output.uninstaller_name")?;
    }
    if let Some(dir) = tools_dir_override {
        if !dir.is_dir() {
            bail!("missing tools directory: {}", dir.display());
        }
    } else if let Some(configured_tools) = config["resources"]["tools_dir"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let path = project.join(configured_tools);
        if !path.is_dir() {
            bail!("missing tools directory: {}", path.display());
        }
    }
    for (key, fallback) in [
        ("layouts_dir", "layouts"),
        ("assets_dir", "assets"),
        ("locales_dir", "locales"),
    ] {
        let path = project.join(config["resources"][key].as_str().unwrap_or(fallback));
        if !path.is_dir() {
            bail!("missing project directory: {}", path.display());
        }
    }
    let layout = config["wizard"]["pages"][0]["layout"]
        .as_str()
        .context("wizard.pages[0].layout is required")?;
    let layout_path = project.join(layout);
    if !layout_path.is_file() {
        bail!("missing first-page layout: {}", layout_path.display());
    }
    let locales_dir = config["resources"]["locales_dir"]
        .as_str()
        .unwrap_or("locales");
    let default_locale = config["localization"]["default_locale"]
        .as_str()
        .unwrap_or("zh-CN");
    let locale_path = project
        .join(locales_dir)
        .join(format!("{default_locale}.json"));
    if !locale_path.is_file() {
        bail!("missing default locale: {}", locale_path.display());
    }
    if let Some(icon) = installer_icon
        && !icon.is_file()
    {
        bail!("missing installer icon: {}", icon.display());
    }
    if let Some(icon) = uninstaller_icon_path(project, config)
        && !icon.is_file()
    {
        bail!("missing uninstaller icon: {}", icon.display());
    }
    let version = config["project"]["file_version"]
        .as_str()
        .or_else(|| config["project"]["version"].as_str())
        .unwrap_or(env!("CARGO_PKG_VERSION"));
    version::validate_version(version)?;
    Ok(())
}

/// Syntax-checks every `.rhai` file under `project/scripts/` so script syntax
/// errors fail `inspect` and `build` rather than surfacing only on target machines.
fn validate_project_scripts(project: &Path) -> Result<()> {
    let scripts_dir = project.join("scripts");
    if !scripts_dir.is_dir() {
        return Ok(());
    }
    let engine = rhai::Engine::new();
    validate_rhai_dir(&engine, project, &scripts_dir)
}

fn validate_rhai_dir(engine: &rhai::Engine, root: &Path, directory: &Path) -> Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            validate_rhai_dir(engine, root, &path)?;
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rhai"))
        {
            let data = std::fs::read(&path)
                .with_context(|| format!("failed to read script {}", path.display()))?;
            let source = std::str::from_utf8(without_byte_order_mark(&data))
                .with_context(|| format!("script {} is not valid UTF-8", path.display()))?;
            let display_rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            engine
                .compile(source)
                .map_err(|error| anyhow::anyhow!("syntax error in {display_rel}: {error}"))?;
        }
    }
    Ok(())
}

pub(crate) fn asset_scale_warnings(
    project: &Path,
    config: &serde_json::Value,
) -> Result<Vec<String>> {
    let assets_dir = project.join(
        config["resources"]["assets_dir"]
            .as_str()
            .unwrap_or("assets"),
    );
    let mut pngs = Vec::new();
    collect_png_paths(&assets_dir, &assets_dir, &mut pngs)?;
    let set: HashSet<_> = pngs.iter().cloned().collect();
    let mut warnings = Vec::new();
    for path in pngs {
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some(stem) = file_name.strip_suffix(".png") else {
            continue;
        };
        let pair_name = if let Some(base) = stem.strip_suffix("@2x") {
            format!("{base}.png")
        } else {
            format!("{stem}@2x.png")
        };
        let pair = path.parent().unwrap_or(Path::new("")).join(pair_name);
        if !set.contains(&pair) {
            warnings.push(format!("missing DPI pair for assets/{}", path.display()));
        }
    }
    warnings.sort();
    Ok(warnings)
}

fn collect_png_paths(root: &Path, directory: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            collect_png_paths(root, &entry.path(), paths)?;
        } else if entry
            .path()
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
        {
            paths.push(entry.path().strip_prefix(root)?.to_path_buf());
        }
    }
    Ok(())
}

/// Compares the locale files with the pages and reports what has fallen behind.
///
/// A missing key is silent at run time: the runtime falls back to the default
/// locale, so a half-translated installer still runs. The build is the only
/// place where the gap is cheap to notice, so the missing keys are listed here.
pub(crate) fn locale_scale_warnings(
    project: &Path,
    config: &serde_json::Value,
) -> Result<Vec<String>> {
    let locales_dir = project.join(
        config["resources"]["locales_dir"]
            .as_str()
            .unwrap_or("locales"),
    );
    let default_locale = config["localization"]["default_locale"]
        .as_str()
        .unwrap_or("zh-CN");
    let required = required_locale_keys(project, config)?;
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&locales_dir)? {
        let path = entry?.path();
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
            files.push(path);
        }
    }
    files.sort();
    let mut keys_by_locale: Vec<(String, HashSet<String>)> = Vec::new();
    for path in &files {
        let Some(locale) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let keys: HashSet<String> = serde_json::from_slice::<HashMap<String, String>>(
            without_byte_order_mark(&std::fs::read(path)?),
        )
        .with_context(|| format!("invalid locale file: {}", path.display()))?
        .into_keys()
        .collect();
        keys_by_locale.push((locale.to_string(), keys));
    }
    let default_keys = keys_by_locale
        .iter()
        .find(|(locale, _)| locale == default_locale)
        .map(|(_, keys)| keys.clone())
        .unwrap_or_default();
    let mut warnings = Vec::new();
    for (locale, keys) in &keys_by_locale {
        // Only keys the default locale answers are reported, so a page may ask
        // for a key the product intentionally leaves untranslated.
        let mut missing: Vec<&String> = required
            .iter()
            .filter(|key| default_keys.contains(*key) && !keys.contains(*key))
            .collect();
        missing.sort();
        if !missing.is_empty() {
            let listed = missing
                .iter()
                .map(|key| format!("`{key}`"))
                .collect::<Vec<_>>()
                .join(", ");
            warnings.push(format!(
                "locales/{locale}.json is missing {} page text(s): {listed}",
                missing.len()
            ));
        }
    }
    let mut configured: Vec<String> = config["localization"]["supported_locales"]
        .as_array()
        .map(|locales| {
            locales
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    configured.sort();
    configured.dedup();
    for locale in configured {
        if !keys_by_locale.iter().any(|(name, _)| *name == locale) {
            warnings.push(format!(
                "localization.supported_locales lists {locale}, but locales/{locale}.json is missing"
            ));
        }
    }
    Ok(warnings)
}

/// Every locale key the project's pages ask for.
///
/// Only attributes are read, and only ones that start with `@`, so an asset
/// reference such as `logo@2x.png` is never mistaken for a key.
fn required_locale_keys(project: &Path, config: &serde_json::Value) -> Result<HashSet<String>> {
    let layouts_dir = project.join(
        config["resources"]["layouts_dir"]
            .as_str()
            .unwrap_or("layouts"),
    );
    let mut layouts = Vec::new();
    collect_layout_paths(&layouts_dir, &mut layouts)?;
    layouts.sort();
    let mut keys = HashSet::new();
    for path in layouts {
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
            let bytes = std::fs::read(&path)
                .with_context(|| format!("cannot read layout: {}", path.display()))?;
            let spec = crate::ui_schema::parse_page_spec(&bytes)
                .with_context(|| format!("invalid layout: {}", path.display()))?;
            crate::ui_schema::collect_locale_keys_from_spec(&spec, &mut keys);
            continue;
        }
        let xml = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read layout: {}", path.display()))?;
        let document = roxmltree::Document::parse(&xml)
            .with_context(|| format!("invalid layout: {}", path.display()))?;
        for node in document.descendants().filter(|node| node.is_element()) {
            for attribute in node.attributes() {
                if let Some(key) = attribute.value().trim().strip_prefix('@') {
                    keys.insert(key.to_string());
                }
            }
        }
    }
    Ok(keys)
}

fn collect_layout_paths(directory: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_layout_paths(&path, paths)?;
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("xml") || extension.eq_ignore_ascii_case("json")
            })
        {
            paths.push(path);
        }
    }
    Ok(())
}

pub(crate) fn find_native_stub(name: &str, override_directory: Option<&Path>) -> Result<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(directory) = override_directory {
        candidates.push(directory.join(name));
        candidates.push(directory.join("stubs").join(name));
    }
    if let Some(directory) = std::env::var_os("NANO_INSTALLER_NATIVE_STUB_DIR") {
        let directory = PathBuf::from(directory);
        candidates.push(directory.join(name));
        candidates.push(directory.join("stubs").join(name));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(directory) = exe.parent()
    {
        candidates.push(directory.join(name));
        candidates.push(directory.join("stubs").join(name));
    }
    candidates.push(PathBuf::from("target/release/stubs").join(name));
    candidates.push(PathBuf::from("../../target/release/stubs").join(name));
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .with_context(|| format!("native runtime stub not found: {name}"))
}

/// What a bundle carries, decided by the runtime that reads it.
///
/// The two runtimes show different pages, and neither one reads an icon out of
/// the bundle: the build injects those into the executable as PE resources, where
/// `LoadIconW` finds them. Those two facts are what stop a setup from carrying
/// the same megabytes twice.
#[derive(Default)]
pub(crate) struct BundleContents {
    /// Layout files the uninstaller can show. `None` keeps every page, which is
    /// what a setup wants: it can open any of them.
    layouts: Option<HashSet<String>>,
    /// Asset files the uninstaller can show. `None` keeps every asset.
    assets: Option<HashSet<String>>,
}

impl BundleContents {
    fn keeps(&self, allowed: &Option<HashSet<String>>, name: &str) -> bool {
        match allowed {
            Some(set) => set.contains(name),
            None => true,
        }
    }
}

/// The icons the build injects into the executables as PE resources.
///
/// A project names them under `output`, and the file it names also sits in the
/// assets directory, where the packer would otherwise pick it up a second time.
pub(crate) fn injected_icon_names(config: &serde_json::Value) -> HashSet<String> {
    ["installer_icon", "uninstaller_icon"]
        .iter()
        .filter_map(|key| config["output"][key].as_str())
        .map(|path| path.replace('\\', "/"))
        .collect()
}

/// The pages the uninstaller can show, and the assets those pages name.
///
/// The page list is the runtime's own field, so a project that reorders or renames
/// its uninstall pages keeps working. A layout names an asset by file name, so an
/// asset is reachable when its name appears in one of those layouts, and a
/// high-DPI pair is reachable when the name it pairs with does. A project whose
/// uninstall pages name no assets gets a bundle with no assets, not a guess.
pub(crate) fn uninstaller_bundle_contents(
    project: &Path,
    config: &serde_json::Value,
) -> Result<BundleContents> {
    let Some(pages) = config["wizard"]["uninstall_pages"].as_array() else {
        // Without a page list the runtime has nothing to show either. A smaller
        // setup is not worth an uninstall that cannot draw its own window.
        return Ok(BundleContents::default());
    };
    let dialog = config["ui"]["dialog_layout"]
        .as_str()
        .unwrap_or(DEFAULT_DIALOG_LAYOUT);
    let mut layouts = HashSet::new();
    let mut page_text = String::new();
    for layout in pages
        .iter()
        .filter_map(|page| page["layout"].as_str())
        .chain(std::iter::once(dialog))
    {
        let name = layout.replace('\\', "/");
        if let Ok(text) = std::fs::read_to_string(project.join(&name)) {
            page_text.push_str(&text);
        }
        layouts.insert(name);
    }
    let assets_dir = config["resources"]["assets_dir"]
        .as_str()
        .unwrap_or("assets");
    let mut assets = HashSet::new();
    let mut names = Vec::new();
    list_files(project, &project.join(assets_dir), &mut names)?;
    for name in names {
        let Some(file_name) = name.rsplit('/').next() else {
            continue;
        };
        let paired = file_name
            .strip_suffix("@2x.png")
            .map(|base| format!("{base}.png"));
        if page_text.contains(file_name) || paired.is_some_and(|base| page_text.contains(&base)) {
            assets.insert(name);
        }
    }
    Ok(BundleContents {
        layouts: Some(layouts),
        assets: Some(assets),
    })
}

/// Every file under a directory, named the way the bundle names it.
fn list_files(root: &Path, directory: &Path, names: &mut Vec<String>) -> Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            list_files(root, &entry.path(), names)?;
        } else {
            names.push(
                entry
                    .path()
                    .strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pack_project(project: &Path, extra: Option<(&str, Vec<u8>)>) -> Result<Vec<u8>> {
    let extras = extra
        .into_iter()
        .map(|(name, data)| (name.to_string(), data))
        .collect();
    pack_project_with_progress(
        project,
        extras,
        None,
        true,
        BundleContents::default(),
        |_| {},
    )
}

#[cfg(test)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pack_project_with_progress(
    project: &Path,
    extras: Vec<(String, Vec<u8>)>,
    payload_override: Option<&Path>,
    include_payload: bool,
    contents: BundleContents,
    progress: impl FnMut(String),
) -> Result<Vec<u8>> {
    let config = read_project_config(project)?;
    pack_project_with_config(
        project,
        &config,
        extras,
        payload_override,
        None,
        include_payload,
        contents,
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn pack_project_with_config(
    project: &Path,
    config: &serde_json::Value,
    extras: Vec<(String, Vec<u8>)>,
    payload_override: Option<&Path>,
    tools_dir_override: Option<&Path>,
    include_payload: bool,
    contents: BundleContents,
    mut progress: impl FnMut(String),
) -> Result<Vec<u8>> {
    let mut files = Vec::new();
    let config_data = serde_json::to_vec_pretty(config)
        .context("failed to serialize installer_config.json for bundle")?;
    // The build injects these into the executables as PE resources, so the copy in
    // the bundle is weight no runtime ever opens.
    let injected = injected_icon_names(config);
    progress(format!(
        "Adding installer_config.json ({})",
        format_build_size(config_data.len() as u64)
    ));
    files.push(("installer_config.json".to_string(), config_data));

    for (key, default) in [
        ("layouts_dir", "layouts"),
        ("assets_dir", "assets"),
        ("locales_dir", "locales"),
    ] {
        let directory = config["resources"][key].as_str().unwrap_or(default);
        let file_count_before = files.len();
        let size_before = collected_size(&files);
        collect_directory(project, &project.join(directory), &mut files)?;
        // A bundle carries the pages and pictures the runtime reading it can
        // reach, and nothing else.
        let filtered = match key {
            "layouts_dir" => Some(&contents.layouts),
            "assets_dir" => Some(&contents.assets),
            _ => None,
        };
        if let Some(allowed) = filtered {
            let prefix = format!("{directory}/");
            files.retain(|(name, _)| {
                let in_this_directory = name == directory || name.starts_with(&prefix);
                !in_this_directory || (contents.keeps(allowed, name) && !injected.contains(name))
            });
        }
        let file_count = files.len() - file_count_before;
        let size = collected_size(&files) - size_before;
        progress(format!(
            "Collected {directory}/: {file_count} files ({})",
            format_build_size(size)
        ));
        if key == "assets_dir" {
            progress(
                "Skin assets are stored directly in the bundle; no intermediate skins.zip is created"
                    .to_string(),
            );
        }
    }
    // Tools are opt-in: a project that names a directory (or passes `--tools-dir`)
    // ships it in the installer bundle without bloating the uninstaller.
    if include_payload {
        if let Some(external_tools) = tools_dir_override {
            let prefix = config["resources"]["tools_dir"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("tools");
            let file_count_before = files.len();
            let size_before = collected_size(&files);
            collect_directory_under(external_tools, external_tools, prefix, &mut files)?;
            progress(format!(
                "Collected {prefix}/ (from {}): {} files ({})",
                external_tools.display(),
                files.len() - file_count_before,
                format_build_size(collected_size(&files) - size_before)
            ));
        } else if let Some(directory) = config["resources"]["tools_dir"].as_str() {
            let file_count_before = files.len();
            let size_before = collected_size(&files);
            collect_directory(project, &project.join(directory), &mut files)?;
            progress(format!(
                "Collected {directory}/: {} files ({})",
                files.len() - file_count_before,
                format_build_size(collected_size(&files) - size_before)
            ));
        }
    }
    // Plugins are opt-in the same way, and every DLL among them is checked here
    // rather than at install time: a 32-bit image can never be loaded by this
    // 64-bit runtime, and an author should hear that from the build rather than
    // from a machine that tried to install. Anything else in the directory rides
    // along, because a plugin ships with whatever it needs beside it.
    if let Some(directory) = config["resources"]["plugins_dir"].as_str() {
        let file_count_before = files.len();
        let size_before = collected_size(&files);
        collect_directory(project, &project.join(directory), &mut files)?;
        let collected = &files[file_count_before..];
        let mut plugins = 0usize;
        for (name, data) in collected {
            if !name.to_ascii_lowercase().ends_with(".dll") {
                continue;
            }
            plugin::check_x64_dll(name, data)?;
            plugins += 1;
        }
        progress(format!(
            "Collected {directory}/: {plugins} plugin(s), {} file(s) ({})",
            files.len() - file_count_before,
            format_build_size(collected_size(&files) - size_before)
        ));
    }
    let scripts = project.join("scripts");
    if scripts.is_dir() {
        let file_count_before = files.len();
        let size_before = collected_size(&files);
        collect_directory(project, &scripts, &mut files)?;
        progress(format!(
            "Collected scripts/: {} files ({})",
            files.len() - file_count_before,
            format_build_size(collected_size(&files) - size_before)
        ));
    }
    if include_payload {
        if let Some(payload) = configured_payload_file(config) {
            match payload_override {
                // An update package carries the archive this build wrote, under the
                // name the project gives its payload, so the runtime finds it the
                // same way in either kind of setup.
                Some(path) => {
                    if !path.is_file() {
                        bail!("missing update archive: {}", path.display());
                    }
                    files.push((payload.to_string(), std::fs::read(path)?));
                }
                None => collect_file(project, &project.join(payload), &mut files)?,
            }
            let payload_size = files.last().map(|(_, data)| data.len()).unwrap_or_default();
            progress(format!(
                "Added payload {payload} ({}, already compressed)",
                format_build_size(payload_size as u64)
            ));
        }
        // Every component's payload travels with the setup as well: which of them
        // an install unfolds is decided on the page.
        for item in config["components"]["items"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let (Some(id), Some(component)) = (item["id"].as_str(), item["payload"].as_str())
            else {
                continue;
            };
            collect_file(project, &project.join(component), &mut files)?;
            let size = files.last().map(|(_, data)| data.len()).unwrap_or_default();
            progress(format!(
                "Added payload {component} of component {id} ({}, already compressed)",
                format_build_size(size as u64)
            ));
        }
        // A dependency's program travels with the setup too: the machine that
        // runs it is the one that turned out not to have what the product needs.
        for item in config["dependencies"]["items"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let (Some(id), Some(dependency)) = (item["id"].as_str(), item["payload"].as_str())
            else {
                continue;
            };
            collect_file(project, &project.join(dependency), &mut files)?;
            let size = files.last().map(|(_, data)| data.len()).unwrap_or_default();
            progress(format!(
                "Added dependency {id} ({})",
                format_build_size(size as u64)
            ));
        }
    }
    for (name, data) in extras {
        progress(format!(
            "Embedded {name} ({})",
            format_build_size(data.len() as u64)
        ));
        files.push((name, data));
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));

    progress(format!(
        "Hashing and indexing {} entries ({} content, each with its SHA-256)",
        files.len(),
        format_build_size(collected_size(&files))
    ));

    let mut bundle = Vec::new();
    bundle.extend_from_slice(BUNDLE_MAGIC);
    bundle.extend_from_slice(&BUNDLE_VERSION.to_le_bytes());
    bundle.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (name, data) in files {
        let name = name.as_bytes();
        let name_len: u16 = name.len().try_into().context("bundle path is too long")?;
        bundle.extend_from_slice(&name_len.to_le_bytes());
        bundle.extend_from_slice(name);
        bundle.extend_from_slice(&(data.len() as u64).to_le_bytes());
        // The digest sits in front of the bytes it describes, so the runtime
        // knows what a payload should hash to without reading it once more.
        bundle.extend_from_slice(&net::sha256_bytes(&data)?);
        bundle.extend_from_slice(&data);
    }
    Ok(bundle)
}

fn collected_size(files: &[(String, Vec<u8>)]) -> u64 {
    files.iter().map(|(_, data)| data.len() as u64).sum()
}

pub(crate) fn format_build_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * KIB;
    const GIB: f64 = 1024.0 * MIB;
    let bytes = bytes as f64;
    if bytes >= GIB {
        format!("{:.2} GiB", bytes / GIB)
    } else if bytes >= MIB {
        format!("{:.2} MiB", bytes / MIB)
    } else if bytes >= KIB {
        format!("{:.1} KiB", bytes / KIB)
    } else {
        format!("{bytes:.0} B")
    }
}

fn collect_directory(
    root: &Path,
    directory: &Path,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<()> {
    for entry in std::fs::read_dir(directory)
        .with_context(|| format!("missing project directory: {}", directory.display()))?
    {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            collect_directory(root, &entry.path(), files)?;
        } else {
            collect_file(root, &entry.path(), files)?;
        }
    }
    Ok(())
}

fn collect_directory_under(
    root: &Path,
    directory: &Path,
    virtual_prefix: &str,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<()> {
    let prefix = virtual_prefix.trim_matches(['/', '\\']);
    for entry in std::fs::read_dir(directory)
        .with_context(|| format!("missing directory: {}", directory.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_directory_under(root, &path, prefix, files)?;
        } else {
            let rel = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            let name = if prefix.is_empty() {
                rel
            } else {
                format!("{prefix}/{rel}")
            };
            let data = std::fs::read(&path)?;
            let data = if name.to_ascii_lowercase().ends_with(".json") {
                without_byte_order_mark(&data).to_vec()
            } else {
                data
            };
            files.push((name, data));
        }
    }
    Ok(())
}

fn collect_file(root: &Path, path: &Path, files: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
    if !path.is_file() {
        bail!("missing project file: {}", path.display());
    }
    let name = path
        .strip_prefix(root)?
        .to_string_lossy()
        .replace('\\', "/");
    let data = std::fs::read(path)?;
    // A locale file is JSON the runtime parses out of the bundle, so the mark
    // comes off here as well rather than being carried into a setup.
    let data = if name.to_ascii_lowercase().ends_with(".json") {
        without_byte_order_mark(&data).to_vec()
    } else {
        data
    };
    files.push((name, data));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BundleIndex;
    use serde_json::json;

    fn write_minimal_project(root: &Path, payload_file: Option<&str>) -> Result<()> {
        std::fs::create_dir_all(root.join("layouts"))?;
        std::fs::create_dir_all(root.join("assets"))?;
        std::fs::create_dir_all(root.join("locales"))?;
        std::fs::create_dir_all(root.join("scripts"))?;
        let mut resources = json!({
            "layouts_dir": "layouts",
            "assets_dir": "assets",
            "locales_dir": "locales"
        });
        if let Some(payload) = payload_file {
            resources["payload_file"] = json!(payload);
        }
        std::fs::write(
            root.join("installer_config.json"),
            serde_json::to_vec_pretty(&json!({
                "project": {
                    "name": "ExternalInputsTest",
                    "version": "1.2.3",
                    "file_version": "1.2.3.4",
                    "file_version_string": "987654321",
                    "publisher": "Test"
                },
                "localization": {
                    "default_locale": "en-US",
                    "supported_locales": ["en-US"]
                },
                "resources": resources,
                "output": {
                    "installer_name": "TestSetup.exe"
                },
                "wizard": {
                    "pages": [
                        { "id": "welcome", "layout": "layouts/welcome.json" }
                    ]
                }
            }))?,
        )?;
        std::fs::write(
            root.join("layouts/welcome.json"),
            r#"{"width":640,"height":420,"body":[]}"#,
        )?;
        std::fs::write(root.join("locales/en-US.json"), r#"{"title":"Test"}"#)?;
        Ok(())
    }

    #[test]
    fn inspect_and_pack_support_external_payload_and_tools_dir_without_mutating_project()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let project = dir.path().join("project");
        write_minimal_project(&project, None)?;

        let external_dir = dir.path().join("external");
        std::fs::create_dir_all(external_dir.join("tools/sub"))?;
        let payload_path = external_dir.join("release.7z");
        std::fs::write(
            &payload_path,
            [0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C, 0x00, 0x04],
        )?;
        let tools_dir = external_dir.join("tools");
        std::fs::write(tools_dir.join("helper.exe"), b"tool-bin")?;
        std::fs::write(tools_dir.join("sub/data.txt"), b"nested")?;

        let summary =
            inspect_project_with_options(&project, Some(&payload_path), Some(&tools_dir))?;
        assert_eq!(summary.payload_path, payload_path);
        assert_eq!(summary.payload_format, PayloadFormat::SevenZip);
        assert!(!project.join("payload").exists());
        assert!(!project.join("tools").exists());

        let mut config = read_project_config(&project)?;
        let (ext_payload, ext_tools) =
            normalize_external_inputs(&mut config, Some(&payload_path), Some(&tools_dir))?;
        let installer_bundle = pack_project_with_config(
            &project,
            &config,
            Vec::new(),
            ext_payload.as_deref(),
            ext_tools.as_deref(),
            true,
            BundleContents::default(),
            |_| {},
        )?;
        let installer_host = dir.path().join("installer.bin");
        let mut raw = b"MZstub".to_vec();
        raw.extend_from_slice(&installer_bundle);
        raw.extend_from_slice(&(installer_bundle.len() as u64).to_le_bytes());
        raw.extend_from_slice(FOOTER_MAGIC);
        std::fs::write(&installer_host, &raw)?;
        let index = BundleIndex::read(&installer_host)?
            .ok_or_else(|| anyhow::anyhow!("expected installer bundle"))?;
        assert!(index.read_file("payload/release.7z").is_ok());
        assert_eq!(index.read_file("tools/helper.exe")?, b"tool-bin");
        assert_eq!(index.read_file("tools/sub/data.txt")?, b"nested");
        let bundled_cfg = index.read_config()?;
        assert_eq!(
            bundled_cfg["resources"]["payload_file"].as_str(),
            Some("payload/release.7z")
        );
        assert_eq!(
            bundled_cfg["resources"]["tools_dir"].as_str(),
            Some("tools")
        );

        // Uninstaller bundle must omit payload and tools_dir.
        let uninst_bundle = pack_project_with_config(
            &project,
            &config,
            Vec::new(),
            ext_payload.as_deref(),
            ext_tools.as_deref(),
            false,
            BundleContents::default(),
            |_| {},
        )?;
        let uninst_host = dir.path().join("uninst.bin");
        let mut uninst_raw = b"MZstub".to_vec();
        uninst_raw.extend_from_slice(&uninst_bundle);
        uninst_raw.extend_from_slice(&(uninst_bundle.len() as u64).to_le_bytes());
        uninst_raw.extend_from_slice(FOOTER_MAGIC);
        std::fs::write(&uninst_host, &uninst_raw)?;
        let uninst_index = BundleIndex::read(&uninst_host)?
            .ok_or_else(|| anyhow::anyhow!("expected uninstaller bundle"))?;
        assert!(uninst_index.read_file("payload/release.7z").is_err());
        assert!(uninst_index.read_file("tools/helper.exe").is_err());
        Ok(())
    }

    #[test]
    fn inspect_rejects_rhai_syntax_errors_and_accepts_payloadless_projects() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let project = dir.path().join("payloadless");
        write_minimal_project(&project, None)?;
        std::fs::write(project.join("scripts/bootstrap.rhai"), "let x = 1 + 2;\n")?;

        let summary = inspect_project(&project)?;
        assert!(summary.payload_path.as_os_str().is_empty());

        std::fs::write(
            project.join("scripts/install.rhai"),
            "let broken = (1 + ;\n",
        )?;
        let err = inspect_project(&project).expect_err("invalid Rhai syntax must fail inspect");
        assert!(
            err.to_string()
                .contains("syntax error in scripts/install.rhai"),
            "unexpected error: {err:#}"
        );
        Ok(())
    }
}
