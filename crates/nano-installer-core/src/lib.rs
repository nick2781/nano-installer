#[cfg(all(windows, not(target_arch = "x86_64")))]
compile_error!("nano-installer-native-x64 must be built for x86_64 on Windows");

macro_rules! windows_only {
    ($($item:item)*) => {
        $(
            #[cfg(windows)]
            $item
        )*
    };
}
pub(crate) use windows_only;

#[cfg(feature = "builder")]
mod builder;
mod bundle;
#[cfg(feature = "builder")]
mod config;
mod delta;
#[cfg(windows)]
mod dependency;
#[cfg(all(windows, feature = "gpui-ui"))]
mod gpui_runtime;
#[cfg(feature = "gpui-ui")]
mod gpui_theme;
#[cfg(feature = "builder")]
mod icon;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod install_log;
#[cfg(feature = "builder")]
mod manifest;
#[cfg(all(windows, feature = "builder"))]
mod msi;
#[cfg(windows)]
mod net;
mod plugin;
#[cfg(windows)]
mod script;
#[cfg(windows)]
mod service;
#[cfg(windows)]
mod shell;
mod ui_schema;
#[cfg(feature = "builder")]
mod version;

#[cfg(not(windows))]
mod net {
    use anyhow::Result;
    use sha2::{Digest, Sha256 as RustSha256};

    pub(crate) struct Sha256(RustSha256);

    impl Sha256 {
        pub(crate) fn new() -> Result<Self> {
            Ok(Self(RustSha256::new()))
        }

        pub(crate) fn update(&mut self, bytes: &[u8]) -> Result<()> {
            self.0.update(bytes);
            Ok(())
        }

        pub(crate) fn finish(self) -> Result<[u8; 32]> {
            let digest = self.0.finalize();
            let mut out = [0u8; 32];
            out.copy_from_slice(&digest);
            Ok(out)
        }
    }

    pub(crate) fn sha256_bytes(bytes: &[u8]) -> Result<[u8; 32]> {
        let mut hasher = Sha256::new()?;
        hasher.update(bytes)?;
        hasher.finish()
    }

    pub(crate) fn hex_digest(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }
}

#[cfg(not(windows))]
mod shell {
    use anyhow::{Context, Result};
    use std::process::{Command, Stdio};

    pub(crate) struct CapturedOutput {
        pub(crate) code: i32,
        pub(crate) stdout: String,
        pub(crate) stderr: String,
    }

    pub(crate) fn run_captured(
        program: &str,
        args: &[String],
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<CapturedOutput> {
        let output = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("failed to start `{program}`"))?;
        Ok(CapturedOutput {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }
}

#[cfg(feature = "builder")]
pub use builder::{
    BuildEvent, BuildRequest, BuildResult, BuildStage, MsiSummary, PayloadFormat, ProjectSummary,
    build_project, build_project_with_progress, inspect_project, inspect_project_with_options,
    parse_config_override,
};
#[cfg(feature = "builder")]
pub use delta::UpdateSummary;

pub(crate) use bundle::BundleIndex;
#[cfg(all(windows, test))]
use bundle::parse_bundle;
#[cfg(any(feature = "builder", test))]
pub(crate) use bundle::{BUNDLE_MAGIC, BUNDLE_VERSION, FOOTER_MAGIC};

#[cfg(windows)]
use anyhow::{Context, Result, bail};
#[cfg(not(windows))]
use anyhow::{Result, bail};
#[cfg(windows)]
use std::collections::HashMap;
#[cfg(not(windows))]
use std::path::Path;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::sync::{Mutex, OnceLock};
#[cfg(windows)]
use windows::Win32::Foundation::HWND;
#[cfg(windows)]
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
#[cfg(windows)]
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
#[cfg(windows)]
use windows::Win32::UI::Shell::{
    FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SIGDN_FILESYSPATH, ShellExecuteW,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, PostMessageW, SW_SHOWNORMAL, WM_CLOSE,
};
#[cfg(windows)]
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

/// Sentinel error carrying an explicit process exit code requested by a
/// project script via `exit_with(code)`.
///
/// Using an error type rather than calling `std::process::exit` directly keeps
/// the library safe for in-process tests while letting stub `main()` exit with
/// the exact status code and without displaying an error dialog.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct ProcessExit(pub i32);

impl std::fmt::Display for ProcessExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "process exit requested with code {}", self.0)
    }
}

impl std::error::Error for ProcessExit {}

/// Extracts an explicit process exit code requested via `exit_with(code)`.
pub fn requested_exit_code(error: &anyhow::Error) -> Option<i32> {
    error.downcast_ref::<ProcessExit>().map(|exit| exit.0)
}

/// Reports whether the currently running executable carries an embedded
/// `nano-installer` resource bundle.
pub fn has_embedded_bundle() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| BundleIndex::read(&exe).ok().flatten())
        .is_some()
}

pub(crate) fn validate_output_filename(value: &str, key: &str) -> Result<()> {
    let path = Path::new(value);
    let mut components = path.components();
    if value.is_empty()
        || !matches!(components.next(), Some(std::path::Component::Normal(_)))
        || components.next().is_some()
    {
        bail!("{key} must be a file name without directory components")
    }
    Ok(())
}

windows_only! {
static UI: OnceLock<Mutex<RuntimeState>> = OnceLock::new();

/// Answer the script that is waiting on the dialog now on screen, if any.
///
/// A script asks on the worker thread and waits here; the click arrives on the
/// window's thread, so the answer travels back through this channel.
static DIALOG_REPLY: Mutex<Option<std::sync::mpsc::Sender<bool>>> = Mutex::new(None);
static CUSTOM_DIALOG_REPLY: Mutex<Option<std::sync::mpsc::Sender<String>>> = Mutex::new(None);

/// Localized product title and dialog labels kept alongside the GPUI window.
struct RuntimeUi {
    /// Localized question a `close_confirm` button asks before closing.
    #[allow(dead_code)]
    close_confirm_message: String,
    /// Localized label for a dialog's confirm button.
    dialog_accept_label: String,
    /// Localized label for a dialog's secondary button.
    #[allow(dead_code)]
    dialog_dismiss_label: String,
    /// Localized label for the answer that agrees, when a script asks.
    dialog_yes_label: String,
    /// Localized label for the answer that refuses, when a script asks.
    dialog_no_label: String,
    /// Title for runtime dialogs, taken from `project.name`.
    product_name: String,
}

impl RuntimeUi {
    #[allow(dead_code)]
    fn minimal(product_name: String) -> Self {
        Self {
            close_confirm_message: "Are you sure you want to cancel?".to_string(),
            dialog_accept_label: "OK".to_string(),
            dialog_dismiss_label: "Cancel".to_string(),
            dialog_yes_label: "Yes".to_string(),
            dialog_no_label: "No".to_string(),
            product_name,
        }
    }
}

struct RuntimeState {
    files: HashMap<String, Vec<u8>>,
    /// The project's page hook, when it ships one: the runtime asks it where
    /// the wizard goes every time the user leaves a page forward.
    page_hook: Option<String>,
    locale: String,
    interaction: InteractionState,
    mode: RuntimeMode,
    ui: RuntimeUi,
    /// Win32 handle of the live GPUI window, recorded once the window opens so
    /// plugin calls, system fallback boxes, and programmatic close work cleanly.
    window: isize,
    /// Executable an install deployed, launched from the finish page.
    installed_app: Option<PathBuf>,
    /// Shared cross-hook key/value state populated by `scripts/bootstrap.rhai`.
    shared_state: std::sync::Arc<Mutex<HashMap<String, String>>>,
    /// Raw CLI arguments passed to this executable.
    cli_args: Vec<String>,
    /// Whether the window should start the install/uninstall worker as soon as
    /// it opens (`set_run_mode("auto_progress")`).
    #[allow(dead_code)]
    auto_start: bool,
    /// Launch the deployed executable automatically when the task succeeds.
    auto_launch_on_finish: bool,
    /// Close the wizard window automatically when the task succeeds.
    auto_close_on_finish: bool,
    /// Set when a worker asks the GPUI window to exit cleanly.
    close_requested: bool,
    /// Explicit exit code requested by a worker script during a GUI run.
    requested_exit: Option<i32>,
    /// Runtime-bound image paths updated via `set_ui_image(key, path)` from
    /// `scripts/bootstrap.rhai` or task scripts.
    #[allow(dead_code)]
    dynamic_images: HashMap<String, PathBuf>,
    /// Monotonic counter incremented on every `set_ui_image` update so GPUI
    /// invalidates cached textures cleanly.
    #[allow(dead_code)]
    dynamic_images_version: u64,
}

#[derive(Clone, Copy)]
enum RuntimeMode {
    Installer,
    Uninstaller,
}

#[derive(Default, Clone)]
struct InteractionState {
    checkbox_states: HashMap<String, bool>,
    /// Value the user picked from a `Select` or a radio group, kept by the id
    /// of the control that owns the choice: a select's own id, or the group a
    /// radio button belongs to.
    choices: HashMap<String, String>,
    #[cfg_attr(not(feature = "gpui-ui"), allow(dead_code))]
    panel_visibility: HashMap<String, bool>,
    text_input_values: HashMap<String, String>,
    /// Wizard page currently rendered, as an index into the mode's page list.
    page_index: usize,
    /// The pages the user walked through to reach the one on screen, oldest
    /// first. A page hook may send the wizard past a page the project declares,
    /// so going back follows the way the user actually came rather than the
    /// declared order, which would show a page the hook decided against.
    page_history: Vec<usize>,
    /// Install or uninstall progress, 0-100, published by the worker thread.
    progress: Option<u8>,
    /// Locale key describing the running task, published by the worker thread.
    status_key: Option<String>,
    /// Literal status text a project script published. Takes precedence over
    /// `status_key`, because a script names its own steps.
    status_text: Option<String>,
    /// Question the runtime is showing over the page, if any.
    dialog: Option<DialogState>,
}

/// One button in a script-authored modal dialog (`show_dialog`).
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub(crate) struct DialogButton {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) variant: ui_schema::ButtonVariant,
}

#[derive(Clone)]
struct DialogState {
    /// What the question means, which decides what confirming it does.
    #[allow(dead_code)]
    kind: DialogKind,
    /// Optional heading shown above the message body.
    #[allow(dead_code)]
    title: String,
    /// Text for the dialog's message body.
    #[allow(dead_code)]
    message: String,
    /// Label for the dialog's confirm button.
    #[allow(dead_code)]
    accept_label: String,
    /// Label for the dialog's secondary button.
    #[allow(dead_code)]
    dismiss_label: String,
    /// Custom button list for `DialogKind::Custom`.
    #[allow(dead_code)]
    buttons: Vec<DialogButton>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    /// Closing the window was confirmed; confirming again closes it.
    #[allow(dead_code)]
    CloseConfirm,
    /// A notice; confirming dismisses it and leaves the wizard as it was.
    Notice,
    /// A question a project script asked. Both answers go back to the script
    /// waiting for one, and neither closes the wizard.
    Question,
    /// A multi-button dialog opened by `show_dialog(title, message, buttons)`.
    Custom,
}

impl InteractionState {
    /// Publishes task progress and status key, clearing any previous literal
    /// script status text so library steps take precedence cleanly.
    fn begin_step(&mut self, percent: u8, status_key: &str) {
        self.progress = Some(percent.min(100));
        self.status_key = Some(status_key.to_string());
        self.status_text = None;
    }
}

/// Product name from `project.name`, used as the title of dialogs the runtime
/// opens so a user never sees an internal binary name.
#[allow(dead_code)]
fn product_name(files: &HashMap<String, Vec<u8>>) -> String {
    files
        .get("installer_config.json")
        .and_then(|encoded| serde_json::from_slice::<serde_json::Value>(encoded).ok())
        .and_then(|config| config["project"]["name"].as_str().map(str::to_string))
        .unwrap_or_else(|| "nano-installer".to_string())
}

pub fn show_runtime_error(error: &anyhow::Error) {
    show_notice(&format!("Native runtime failed:\n{error:#}"));
}

/// Tells the user something inside the GPUI window once it exists, falling back
/// to a system message box for startup failures before a window is open.
pub(crate) fn show_notice(message: &str) {
    // Nothing is on screen to own a box, and a modal box would wait for a click
    // that an unattended run never sends.
    if silent_mode() {
        return;
    }
    if UI.get().is_some() && open_notice_dialog(message.to_string()).is_ok() {
        return;
    }
    let message = HSTRING::from(message.to_string());
    let title = UI
        .get()
        .and_then(|state| state.lock().ok())
        .map(|state| HSTRING::from(state.ui.product_name.clone()))
        .unwrap_or_else(|| HSTRING::from("nano-installer"));
    unsafe {
        let _ = MessageBoxW(
            runtime_window().ok(),
            &message,
            &title,
            MB_OK | MB_ICONERROR,
        );
    }
}

/// The window the runtime paints into, for anything that needs to reach it.
pub(crate) fn runtime_window() -> Result<HWND> {
    let state = UI
        .get()
        .context("native UI state is missing")?
        .lock()
        .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
    Ok(HWND(state.window as *mut _))
}

/// Shows a notice overlay inside the GPUI wizard window.
pub(crate) fn open_notice_dialog(message: String) -> Result<()> {
    let runtime = UI.get().context("native UI state is missing")?;
    answer_pending_dialog(false);
    let mut state = runtime
        .lock()
        .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
    let accept = state.ui.dialog_accept_label.clone();
    state.interaction.dialog = Some(DialogState {
        kind: DialogKind::Notice,
        title: String::new(),
        message,
        accept_label: accept,
        dismiss_label: String::new(),
        buttons: Vec::new(),
    });
    Ok(())
}

/// Shows a message inside the GPUI window and blocks until acknowledged.
///
/// Returns `false` when no GPUI window is open so callers can fall back to a
/// system message box.
pub(crate) fn show_script_message(title: &str, message: &str) -> bool {
    script_dialog(DialogKind::Notice, title, message).is_some()
}

/// Asks a yes/no question inside the GPUI window and blocks until answered.
///
/// Returns `None` when no GPUI window is open so callers can fall back cleanly.
pub(crate) fn ask_script_question(title: &str, message: &str) -> Option<bool> {
    script_dialog(DialogKind::Question, title, message)
}

fn script_dialog(kind: DialogKind, title: &str, message: &str) -> Option<bool> {
    let runtime = UI.get()?;
    let labels = {
        let state = runtime.lock().ok()?;
        match kind {
            DialogKind::Question => (
                state.ui.dialog_yes_label.clone(),
                state.ui.dialog_no_label.clone(),
            ),
            _ => (state.ui.dialog_accept_label.clone(), String::new()),
        }
    };
    let body = match title.trim() {
        "" => message.to_string(),
        title => format!("{title}\n\n{message}"),
    };
    answer_pending_dialog(false);
    let (sender, receiver) = std::sync::mpsc::channel();
    *DIALOG_REPLY.lock().ok()? = Some(sender);
    if let Ok(mut state) = runtime.lock() {
        state.interaction.dialog = Some(DialogState {
            kind,
            title: String::new(),
            message: body,
            accept_label: labels.0,
            dismiss_label: labels.1,
            buttons: Vec::new(),
        });
    } else {
        answer_pending_dialog(false);
        return None;
    }
    receiver.recv().ok()
}

/// Shows a composable multi-button modal dialog inside the GPUI wizard and
/// blocks the worker thread until the user chooses one of `buttons`.
///
/// Returns `None` when no GPUI window is open so callers can fall back cleanly.
pub(crate) fn show_script_dialog(
    title: &str,
    message: &str,
    buttons: Vec<DialogButton>,
) -> Option<String> {
    let runtime = UI.get()?;
    if buttons.is_empty() {
        return None;
    }
    answer_pending_dialog(false);
    let (sender, receiver) = std::sync::mpsc::channel();
    *CUSTOM_DIALOG_REPLY.lock().ok()? = Some(sender);
    if let Ok(mut state) = runtime.lock() {
        state.interaction.dialog = Some(DialogState {
            kind: DialogKind::Custom,
            title: title.to_string(),
            message: message.to_string(),
            accept_label: String::new(),
            dismiss_label: String::new(),
            buttons,
        });
    } else {
        answer_pending_custom_dialog(String::new());
        return None;
    }
    receiver.recv().ok()
}

/// Hands `button_id` to a script waiting on `show_dialog`.
pub(crate) fn answer_pending_custom_dialog(button_id: String) {
    if let Ok(mut slot) = CUSTOM_DIALOG_REPLY.lock()
        && let Some(sender) = slot.take()
    {
        let _ = sender.send(button_id);
    }
}

/// Hands `answer` to the script waiting on the open dialog, if any.
pub(crate) fn answer_pending_dialog(answer: bool) {
    if let Ok(mut slot) = DIALOG_REPLY.lock()
        && let Some(sender) = slot.take()
    {
        let _ = sender.send(answer);
    }
    answer_pending_custom_dialog(String::new());
}

/// Opens a resolved URL in the user's default browser.
#[allow(dead_code)]
pub(crate) fn open_link(target: &str) -> Result<()> {
    let operation = w!("open");
    let file = HSTRING::from(target);
    let result = unsafe {
        ShellExecuteW(
            None,
            operation,
            &file,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports values above 32 on success; anything at or below is
    // an error code rather than a handle.
    if result.0 as usize <= 32 {
        bail!("failed to open {target}");
    }
    Ok(())
}

/// Shows the shell folder picker and returns the chosen directory.
#[allow(dead_code)]
pub(crate) fn pick_directory() -> Result<Option<String>> {
    let _guard = shell::ComGuard::try_init_apartment()?;
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
            .context("failed to create the folder picker")?;
        let options = dialog.GetOptions().unwrap_or_default();
        dialog
            .SetOptions(options | FOS_PICKFOLDERS)
            .context("failed to configure the folder picker")?;
        // A cancelled dialog is a normal outcome, not an error.
        if dialog.Show(None).is_err() {
            return Ok(None);
        }
        let item: IShellItem = dialog
            .GetResult()
            .context("the folder picker returned no folder")?;
        let raw: PWSTR = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .context("the chosen folder has no filesystem path")?;
        let path = raw
            .to_string()
            .context("the chosen folder path is not Unicode");
        CoTaskMemFree(Some(raw.as_ptr().cast()));
        Ok(Some(path?))
    }
}

/// Starts the application an install deployed, from its own directory.
pub(crate) fn launch_installed_app() -> Result<()> {
    let app = {
        let state = UI
            .get()
            .context("native UI state is missing")?
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        state
            .installed_app
            .clone()
            .context("no installed application is recorded")?
    };
    let directory = app
        .parent()
        .context("installed application has no parent")?;
    std::process::Command::new(&app)
        .current_dir(directory)
        // A product is started to run on its own, not to read this run's
        // console: an elevated setup has no standard input to pass on, and
        // handing the invalid handle over would refuse the launch instead.
        .stdin(std::process::Stdio::null())
        .spawn()
        .with_context(|| format!("failed to launch {}", app.display()))?;
    Ok(())
}

/// Resolves a dotted key path inside `installer_config.json` as a string.
pub(crate) fn config_value_as_string(config: &serde_json::Value, path: &str) -> Option<String> {
    let value = path.split('.').try_fold(config, |value, key| value.get(key))?;
    match value {
        serde_json::Value::String(value) => Some(value.clone()),
        serde_json::Value::Number(value) => Some(value.to_string()),
        serde_json::Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

/// Available free bytes on the volume hosting `path`.
#[allow(dead_code)]
pub(crate) fn disk_free_bytes(path: &Path) -> Option<u64> {
    let root = disk_root(path)?;
    query_disk_free_bytes(&root).ok()
}

/// Extracts the volume root (drive letter or UNC share root) for `path`.
pub(crate) fn disk_root(path: &Path) -> Option<PathBuf> {
    use std::path::Component;

    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    let mut root = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => root.push(component.as_os_str()),
            _ => break,
        }
    }
    if root.as_os_str().is_empty() {
        return None;
    }
    Some(root)
}

/// Queries free bytes available to the caller on volume `root`.
pub(crate) fn query_disk_free_bytes(root: &Path) -> windows::core::Result<u64> {
    let directory = HSTRING::from(root.to_string_lossy().as_ref());
    let mut available = 0u64;
    unsafe {
        GetDiskFreeSpaceExW(&directory, Some(&mut available), None, None)?;
    }
    Ok(available)
}

/// Formats a byte count into a human-readable unit string (`B`, `KB`, `MB`, `GB`, `TB`).
#[allow(dead_code)]
pub(crate) fn format_size_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    const TIB: u64 = 1024 * GIB;
    if bytes >= TIB {
        format!("{:.1} TB", bytes as f64 / TIB as f64)
    } else if bytes >= GIB {
        format!("{:.1} GB", bytes as f64 / GIB as f64)
    } else if bytes >= MIB {
        format!("{} MB", bytes / MIB)
    } else if bytes >= KIB {
        format!("{} KB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Whether `value` matches a wildcard mask where `*` matches any run of
/// characters and `?` matches any single character.
#[allow(dead_code)]
pub(crate) fn mask_matches(mask: &str, value: &str) -> bool {
    let mask: Vec<char> = mask.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let (mut m, mut v) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while v < value.len() {
        if m < mask.len() && (mask[m] == '?' || mask[m] == value[v]) {
            m += 1;
            v += 1;
        } else if m < mask.len() && mask[m] == '*' {
            star = Some((m, v));
            m += 1;
        } else if let Some((star_mask, star_value)) = star {
            m = star_mask + 1;
            v = star_value + 1;
            star = Some((star_mask, star_value + 1));
        } else {
            return false;
        }
    }
    mask[m..].iter().all(|character| *character == '*')
}

/// Returns the declared layout path for `mode` at `index`, falling back to the
/// first page when `index` is out of range.
pub(crate) fn runtime_layout_path_at(
    config: &serde_json::Value,
    mode: RuntimeMode,
    index: usize,
) -> Result<&str> {
    let (pages, field) = match mode {
        RuntimeMode::Installer => (&config["wizard"]["pages"], "wizard.pages[0].layout"),
        RuntimeMode::Uninstaller => (
            &config["wizard"]["uninstall_pages"],
            "wizard.uninstall_pages[0].layout",
        ),
    };
    pages[index]["layout"]
        .as_str()
        .or_else(|| pages[0]["layout"].as_str())
        .with_context(|| format!("{field} is missing"))
}

/// The argument that runs a task with no window at all.
///
/// A project opts in through `advanced.silent_mode_support` and
/// `advanced.uninstall_mode_support`; a project that did not is refused rather
/// than installed unattended. This is also the entry point an end-to-end test
/// drives, because it is the only one that needs no desktop session.
pub const SILENT_FLAG: &str = "--silent";

/// Whether this process is running a task with no window.
///
/// A silent run must not open anything: a modal box would wait for a click that
/// never comes, which hangs an unattended install and any test driving one.
/// Everything that would draw therefore asks here first.
static SILENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ACTIVE_LOCALE: Mutex<Option<String>> = Mutex::new(None);

pub fn silent_mode() -> bool {
    SILENT.load(std::sync::atomic::Ordering::Acquire)
}

fn mark_silent(flag: bool) {
    SILENT.store(flag, std::sync::atomic::Ordering::Release);
}

pub(crate) fn set_active_locale(locale: &str) {
    let trimmed = locale.trim();
    if let Ok(mut slot) = ACTIVE_LOCALE.lock() {
        *slot = (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
}

pub(crate) fn current_runtime_locale() -> Option<String> {
    if let Some(ui_locale) = UI
        .get()
        .and_then(|state| state.lock().ok())
        .map(|state| state.locale.clone())
        .filter(|locale| !locale.trim().is_empty())
    {
        return Some(ui_locale);
    }
    ACTIVE_LOCALE
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .filter(|locale| !locale.trim().is_empty())
}

pub(crate) fn read_runtime_bundle_file(path: &str) -> Option<Vec<u8>> {
    UI.get()
        .and_then(|state| state.lock().ok())
        .and_then(|state| state.files.get(path).cloned())
}

fn is_silent_arg(arg: &std::ffi::OsStr) -> bool {
    arg == std::ffi::OsStr::new(SILENT_FLAG)
        || arg
            .to_str()
            .is_some_and(|text| text.eq_ignore_ascii_case("/S"))
}

fn current_bundle_requests_uninstall() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Ok(Some(bundle)) = BundleIndex::read(&exe) else {
        return false;
    };
    bundle
        .read_file(bundle::RUNTIME_MODE_ENTRY)
        .is_ok_and(|value| value == bundle::RUNTIME_MODE_UNINSTALL)
}

struct HttpFlushGuard;

impl Drop for HttpFlushGuard {
    fn drop(&mut self) {
        net::flush_background_http(std::time::Duration::from_millis(600));
    }
}

pub fn run_installer_runtime() -> Result<()> {
    if current_bundle_requests_uninstall() {
        return run_uninstaller_runtime();
    }
    let _flush_http = HttpFlushGuard;
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let cli_args: Vec<String> = arguments
        .iter()
        .map(|arg| arg.to_string_lossy().to_string())
        .collect();
    let exe = std::env::current_exe().context("failed to resolve current executable")?;
    let has_silent_flag = arguments.iter().any(|arg| is_silent_arg(arg.as_os_str()));
    if has_silent_flag {
        mark_silent(true);
    }
    let bundle = BundleIndex::read(&exe)?.context("native resource bundle is missing")?;
    let bootstrap = if bundle.contains(script::bootstrap::BOOTSTRAP_SCRIPT) {
        let outcome = script::bootstrap::run_bootstrap(&bundle, script::Mode::Install, &cli_args)?;
        if let Some(locale) = outcome.locale.as_deref() {
            set_active_locale(locale);
        }
        if let Some(code) = outcome.exit_code {
            return finish_bootstrap_exit(code);
        }
        Some(outcome)
    } else {
        None
    };
    if let Some(outcome) = bootstrap.as_ref()
        && outcome.run_mode == Some(script::bootstrap::RunMode::Headless)
    {
        mark_silent(true);
        return install::run_headless_install(outcome, cli_args);
    }
    if bootstrap
        .as_ref()
        .and_then(|outcome| outcome.run_mode)
        .is_some()
    {
        // A bootstrap script that explicitly chose `wizard` or `auto_progress`
        // overrides a bare `--silent` flag (for instance `--mode update`
        // converting `/S` / `--silent` into an interactive progress window).
        mark_silent(false);
    }
    if bootstrap
        .as_ref()
        .and_then(|outcome| outcome.run_mode)
        .is_none()
        && let Some(position) = arguments
            .iter()
            .position(|arg| arg.as_os_str() == std::ffi::OsStr::new(SILENT_FLAG))
    {
        mark_silent(true);
        let mut rest = arguments;
        rest.remove(position);
        return install::run_silent_install(&rest, bootstrap.as_ref(), cli_args);
    }
    run_embedded(bundle, RuntimeMode::Installer, bootstrap, cli_args)
}

/// The argument that turns the uninstaller into the post-uninstall cleaner.
pub const CLEANUP_FLAG: &str = "--cleanup";

pub fn run_uninstaller_runtime() -> Result<()> {
    let _flush_http = HttpFlushGuard;
    // Move the uninstaller's working directory out of the installation folder
    // immediately so neither this process nor its cleanup helper ever holds a
    // directory handle that prevents Windows from removing the emptied folder.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    // A finished uninstall leaves a copy of this executable in the temporary
    // directory to remove what the running process cannot remove about itself,
    // so the argument is handled before any window is created.
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if arguments.first().map(std::ffi::OsString::as_os_str)
        == Some(std::ffi::OsStr::new(CLEANUP_FLAG))
    {
        run_cleanup_helper(&arguments);
        return Ok(());
    }
    let cli_args: Vec<String> = arguments
        .iter()
        .map(|arg| arg.to_string_lossy().to_string())
        .collect();
    let exe = std::env::current_exe().context("failed to resolve current executable")?;
    let has_silent_flag = arguments.iter().any(|arg| is_silent_arg(arg.as_os_str()));
    if has_silent_flag {
        mark_silent(true);
    }
    let bundle = BundleIndex::read(&exe)?.context("native resource bundle is missing")?;
    let bootstrap = if bundle.contains(script::bootstrap::BOOTSTRAP_SCRIPT) {
        let outcome =
            script::bootstrap::run_bootstrap(&bundle, script::Mode::Uninstall, &cli_args)?;
        if let Some(locale) = outcome.locale.as_deref() {
            set_active_locale(locale);
        }
        if let Some(code) = outcome.exit_code {
            return finish_bootstrap_exit(code);
        }
        Some(outcome)
    } else {
        None
    };
    if let Some(outcome) = bootstrap.as_ref()
        && outcome.run_mode == Some(script::bootstrap::RunMode::Headless)
    {
        mark_silent(true);
        return install::run_headless_uninstall(outcome, cli_args);
    }
    if bootstrap
        .as_ref()
        .and_then(|outcome| outcome.run_mode)
        .is_some()
    {
        mark_silent(false);
    }
    if bootstrap
        .as_ref()
        .and_then(|outcome| outcome.run_mode)
        .is_none()
        && let Some(position) = arguments
            .iter()
            .position(|arg| arg.as_os_str() == std::ffi::OsStr::new(SILENT_FLAG))
    {
        mark_silent(true);
        let mut rest = arguments;
        rest.remove(position);
        return install::run_silent_uninstall(&rest, bootstrap.as_ref(), cli_args);
    }
    run_embedded(bundle, RuntimeMode::Uninstaller, bootstrap, cli_args)
}

fn finish_bootstrap_exit(code: i32) -> Result<()> {
    if install_log::is_open() {
        install_log::note("info", &format!("bootstrap requested exit code {code}"));
        let _ = install_log::end(install_log::Outcome::Finished);
    }
    if code == 0 {
        Ok(())
    } else {
        Err(ProcessExit(code).into())
    }
}

/// Removes what a completed uninstall could not remove about itself.
///
/// The uninstaller holds an exclusive lock on its own image, and the user may
/// still be looking at the finish page, so this runs as a separate copy. It
/// waits for that image to become deletable, deletes it, and then removes the
/// installation directory if nothing else is left in it, so files the user
/// added keep the directory alive.
///
/// Nothing here reports an error: by the time it runs the uninstall the user
/// asked for is already done, and a second dialog would only worry them.
fn run_cleanup_helper(arguments: &[std::ffi::OsString]) {
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let Some(directory) = arguments.get(1).map(PathBuf::from) else {
        return;
    };
    let Some(uninstaller) = arguments.get(2).map(PathBuf::from) else {
        return;
    };
    cleanup_after_uninstall(&directory, &uninstaller);
    self_delete_current_image();
}

/// Deletes a finished installation's uninstaller, then its directory.
///
/// The directory only goes when nothing else is left in it, so a file the user
/// put there keeps it, which is the same promise the manifest cleanup makes.
fn cleanup_after_uninstall(directory: &Path, uninstaller: &Path) {
    wait_until_deletable(uninstaller);
    let _ = std::fs::remove_file(uninstaller);
    for _ in 0..20 {
        match std::fs::remove_dir(directory) {
            Ok(()) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            // Stop immediately when the directory still holds user files.
            Err(error) if error.raw_os_error() == Some(145) => break,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(150)),
        }
    }
}

/// Deletes this helper copy once the process has ended.
///
/// Windows refuses to delete the image a running process was started from, and
/// it ignores a delete-on-close request for that image too, so the file is
/// handed to a short-lived command script instead. The script waits for this
/// process to end, deletes the copy, and then deletes itself, which leaves the
/// temporary directory as clean as the installation directory.
///
/// A script that cannot be written or started only costs a stale copy in the
/// temporary directory, so nothing here reports an error.
fn self_delete_current_image() {
    use std::os::windows::process::CommandExt;
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let script =
        std::env::temp_dir().join(format!("nano-installer-cleanup-{}.cmd", std::process::id()));
    let escaped = exe.display().to_string().replace('%', "%%");
    // Bound retries so a file locked by antivirus or permissions cannot leave
    // a hidden cmd.exe spinning forever until reboot.
    let body = format!(
        "@echo off\r\n\
         set /a tries=0\r\n\
         :wait\r\n\
         del /f /q \"{image}\" >nul 2>&1\r\n\
         if not exist \"{image}\" goto done\r\n\
         set /a tries+=1\r\n\
         if %tries% geq 60 goto done\r\n\
         ping -n 2 127.0.0.1 >nul 2>&1\r\n\
         goto wait\r\n\
         :done\r\n\
         del /f /q \"%~f0\" >nul 2>&1\r\n",
        image = escaped
    );
    if std::fs::write(&script, body).is_err() {
        return;
    }
    let _ = std::process::Command::new("cmd.exe")
        .current_dir(std::env::temp_dir())
        .raw_arg(format!("/c \"{}\"", script.display()))
        .creation_flags(CREATE_NO_WINDOW.0)
        // The cleanup script reads nothing from the console, and a setup that
        // was started from an elevated console has no valid standard input to
        // hand it: passing that handle on makes the spawn fail outright.
        .stdin(std::process::Stdio::null())
        .spawn();
}

/// Waits for a locked file to become deletable, up to ten minutes.
///
/// The uninstaller window stays open until the user closes it; the wait ends as
/// soon as the file can go, so a quick user pays nothing for the ceiling.
fn wait_until_deletable(path: &Path) {
    const ATTEMPTS: u32 = 2_400;
    const INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
    for _ in 0..ATTEMPTS {
        match std::fs::remove_file(path) {
            Ok(()) => return,
            // A file that is already gone needs no further waiting.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => std::thread::sleep(INTERVAL),
        }
    }
}

fn run_embedded(
    bundle: BundleIndex,
    mode: RuntimeMode,
    bootstrap: Option<script::bootstrap::BootstrapOutcome>,
    cli_args: Vec<String>,
) -> Result<()> {
    #[cfg(not(feature = "gpui-ui"))]
    {
        let _ = (bundle, mode, bootstrap, cli_args);
        bail!("interactive UI requires building nano-installer-core with the `gpui-ui` feature")
    }
    #[cfg(feature = "gpui-ui")]
    {
        // Only the configuration, layout, asset, and locale entries are read; the
        // payload stays on disk and is streamed when the install action runs.
        let files = bundle.read_ui_files()?;
        // The page hook is carried for as long as the wizard lives, because a click
        // asks it for an answer rather than the task that runs later.
        let page_hook = bundle
            .contains(script::page::PAGE_SCRIPT)
            .then(|| bundle.read_file(script::page::PAGE_SCRIPT))
            .transpose()?
            .and_then(|source| String::from_utf8(source).ok());
        let mut locale = initial_locale(&files)?;
        let mut interaction = initial_interaction(&files, mode)?;
        let config: serde_json::Value = serde_json::from_slice(
            files
                .get("installer_config.json")
                .context("installer_config.json missing from native bundle")?,
        )?;
        let mut auto_start = false;
        let mut auto_launch_on_finish = false;
        let mut auto_close_on_finish = false;
        let mut dynamic_images = HashMap::new();
        let shared_state = std::sync::Arc::new(Mutex::new(
            bootstrap
                .as_ref()
                .map(|outcome| outcome.shared_state.clone())
                .unwrap_or_default(),
        ));
        if let Some(outcome) = bootstrap {
            dynamic_images = outcome.ui_images;
            if let Some(requested_locale) = outcome.locale
                && std::env::var("NANO_INSTALLER_TEST_LOCALE")
                    .map(|value| value.is_empty())
                    .unwrap_or(true)
            {
                locale = requested_locale;
            }
            if let Some(dir) = outcome.install_dir {
                interaction
                    .text_input_values
                    .insert("editDir".to_string(), dir.to_string_lossy().to_string());
            }
            auto_launch_on_finish = outcome.auto_launch_on_finish;
            auto_close_on_finish = outcome.auto_close_on_finish;
            if outcome.run_mode == Some(script::bootstrap::RunMode::AutoProgress) {
                auto_start = true;
                if let Some(progress_index) =
                    runtime_page_index_for_role(&config, mode, "progress")
                {
                    interaction.page_index = progress_index;
                }
            }
            if let Some(page_name) = outcome.initial_page {
                let pages = match mode {
                    RuntimeMode::Installer => config["wizard"]["pages"].as_array(),
                    RuntimeMode::Uninstaller => config["wizard"]["uninstall_pages"].as_array(),
                };
                if let Some(pages) = pages
                    && let Some(index) = page_index_of_id(pages, &page_name)
                {
                    interaction.page_index = index;
                }
            }
        }
        if !locale.trim().is_empty() {
            interaction
                .choices
                .insert("language".to_string(), locale.clone());
            set_active_locale(&locale);
        }
        let first_layout = runtime_layout_path_at(&config, mode, interaction.page_index)?;
        let settings = ui_schema::UiSettings::from_config(&config)?;
        let raw_page = files
            .get(first_layout)
            .with_context(|| format!("missing page layout: {first_layout}"))?;
        let first_spec = ui_schema::parse_page_spec(raw_page)?;
        let width = first_spec.resolved_width();
        let height = first_spec.resolved_height();
        let ui = RuntimeUi::minimal(product_name(&files));
        UI.set(Mutex::new(RuntimeState {
            files,
            page_hook,
            locale,
            interaction,
            mode,
            ui,
            window: 0,
            installed_app: None,
            shared_state,
            cli_args,
            auto_start,
            auto_launch_on_finish,
            auto_close_on_finish,
            close_requested: false,
            requested_exit: None,
            dynamic_images,
            dynamic_images_version: 0,
        }))
        .map_err(|_| anyhow::anyhow!("native UI was already initialized"))?;
        gpui_runtime::run_gpui_window(settings, width, height)?;
        check_requested_exit()
    }
}

/// Updates a named runtime UI image binding (read by GPUI `background_bind` and
/// `Image.bind`) and bumps the cache invalidation version.
pub(crate) fn set_runtime_ui_image(key: &str, path: PathBuf) {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some(runtime) = UI.get()
        && let Ok(mut state) = runtime.lock()
    {
        if path.as_os_str().is_empty() {
            state.dynamic_images.remove(trimmed);
        } else {
            state.dynamic_images.insert(trimmed.to_string(), path);
        }
        state.dynamic_images_version = state.dynamic_images_version.wrapping_add(1);
    }
}

#[allow(dead_code)]
fn check_requested_exit() -> Result<()> {
    let code = UI
        .get()
        .and_then(|runtime| runtime.lock().ok())
        .and_then(|state| state.requested_exit);
    match code {
        Some(code) if code != 0 => Err(ProcessExit(code).into()),
        _ => Ok(()),
    }
}

pub(crate) fn record_requested_exit_code(code: i32) {
    if let Some(runtime) = UI.get()
        && let Ok(mut state) = runtime.lock()
    {
        state.requested_exit = Some(code);
    }
}

/// Consumes the `auto_start` flag once the interactive window is ready and
/// starts the appropriate worker immediately.
#[allow(dead_code)]
pub(crate) fn trigger_auto_start_if_requested() {
    let mode = UI
        .get()
        .and_then(|runtime| runtime.lock().ok())
        .and_then(|mut state| {
            if state.auto_start {
                state.auto_start = false;
                Some(state.mode)
            } else {
                None
            }
        });
    match mode {
        Some(RuntimeMode::Installer) => install::start_install(),
        Some(RuntimeMode::Uninstaller) => install::start_uninstall(),
        None => {}
    }
}

/// Asks the GPUI wizard window to close cleanly.
pub(crate) fn request_close_window() {
    let window = UI
        .get()
        .and_then(|runtime| runtime.lock().ok())
        .map(|mut state| {
            state.close_requested = true;
            state.window
        })
        .unwrap_or(0);
    if window != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(window as *mut _)),
                WM_CLOSE,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
    }
}

#[allow(dead_code)]
fn initial_locale(files: &HashMap<String, Vec<u8>>) -> Result<String> {
    if let Ok(locale) = std::env::var("NANO_INSTALLER_TEST_LOCALE")
        && !locale.is_empty()
    {
        return Ok(locale);
    }
    let config: serde_json::Value = serde_json::from_slice(
        files
            .get("installer_config.json")
            .context("installer_config.json missing from native bundle")?,
    )?;
    Ok(config["localization"]["default_locale"]
        .as_str()
        .unwrap_or("zh-CN")
        .to_string())
}

/// The values the wizard holds before the user has touched anything.
///
/// Every page a project declares is read, not just the one the wizard opens
/// on: what a control holds until the user changes it is the default its own
/// layout gives it, and both a script and the page hook may ask about a page
/// the user has not reached yet.
#[allow(dead_code)]
fn initial_interaction(
    files: &HashMap<String, Vec<u8>>,
    mode: RuntimeMode,
) -> Result<InteractionState> {
    let config: serde_json::Value = serde_json::from_slice(
        files
            .get("installer_config.json")
            .context("installer_config.json missing from native bundle")?,
    )?;
    let mut interaction = InteractionState::default();
    for index in 0..runtime_page_count(&config, mode) {
        let layout_path = runtime_layout_path_at(&config, mode, index)?;
        let Some(raw) = files.get(layout_path) else {
            continue;
        };
        let spec = ui_schema::parse_page_spec(raw)?;
        ui_schema::seed_interaction_from_spec(&spec, &config, &mut interaction);
    }
    Ok(interaction)
}

#[allow(dead_code)]
fn runtime_page_count(config: &serde_json::Value, mode: RuntimeMode) -> usize {
    let pages = match mode {
        RuntimeMode::Installer => &config["wizard"]["pages"],
        RuntimeMode::Uninstaller => &config["wizard"]["uninstall_pages"],
    };
    pages.as_array().map(Vec::len).unwrap_or(0)
}

/// The page a role names, or the position that role takes by default.
///
/// A task reports on the progress page and ends on the finish page. A
/// project that orders its pages differently marks those two with
/// `"role": "progress"` and `"role": "finish"`; without a role the
/// second page reports and the last one finishes, which is what a project
/// that declares the three usual pages gets.
fn runtime_page_index_for_role(
    config: &serde_json::Value,
    mode: RuntimeMode,
    role: &str,
) -> Option<usize> {
    let pages = match mode {
        RuntimeMode::Installer => &config["wizard"]["pages"],
        RuntimeMode::Uninstaller => &config["wizard"]["uninstall_pages"],
    };
    let entries = pages.as_array()?;
    if let Some(index) = entries
        .iter()
        .position(|entry| entry["role"].as_str() == Some(role))
    {
        return Some(index);
    }
    // One page has nowhere to report to and nothing to finish.
    if entries.len() < 2 {
        return None;
    }
    match role {
        "progress" => Some(1),
        "finish" => Some(entries.len() - 1),
        _ => None,
    }
}

/// The page a role names in the running wizard.
pub(crate) fn page_index_for_role(role: &str) -> Option<usize> {
    let runtime = UI.get()?;
    let state = runtime.lock().ok()?;
    let config = runtime_config(&state).ok()?;
    runtime_page_index_for_role(&config, state.mode, role)
}

/// The configuration the running wizard was built from.
fn runtime_config(state: &RuntimeState) -> Result<serde_json::Value> {
    Ok(serde_json::from_slice::<serde_json::Value>(
        state
            .files
            .get("installer_config.json")
            .map(Vec::as_slice)
            .unwrap_or_default(),
    )?)
}

/// The pages the running wizard declares, in the order the project lists them.
#[allow(dead_code)]
fn runtime_pages(state: &RuntimeState) -> Result<Vec<serde_json::Value>> {
    let config = runtime_config(state)?;
    let pages = match state.mode {
        RuntimeMode::Installer => &config["wizard"]["pages"],
        RuntimeMode::Uninstaller => &config["wizard"]["uninstall_pages"],
    };
    Ok(pages.as_array().cloned().unwrap_or_default())
}

/// The id of the page at `index`, empty for a page the project did not name.
#[allow(dead_code)]
fn page_id(pages: &[serde_json::Value], index: usize) -> &str {
    pages
        .get(index)
        .and_then(|page| page["id"].as_str())
        .unwrap_or_default()
}

/// The page a project declares under `id`.
#[allow(dead_code)]
fn page_index_of_id(pages: &[serde_json::Value], id: &str) -> Option<usize> {
    pages
        .iter()
        .position(|page| page["id"].as_str() == Some(id))
}

/// What stopped the wizard from walking the way the project asked.
#[allow(dead_code)]
enum MoveTrouble {
    /// The project's page hook could not name a page, so the wizard keeps the
    /// order the project declares.
    Hook(anyhow::Error),
    /// There is nowhere to go: the declared order ends here and the hook said
    /// nothing about this move.
    End(anyhow::Error),
}

/// Where the wizard goes when the user leaves page `from` by pressing next.
///
/// The project's hook decides when it names a page for this move; otherwise the
/// declared order does, which is what a project without a hook always gets. A
/// hook that names a page the project does not declare, or the page the wizard
/// is already on, is a mistake the caller reports -- and the declared order
/// still moves the wizard on, because an installer a user cannot walk is worse
/// than a page order an author got wrong.
#[allow(dead_code)]
fn forward_page(
    pages: &[serde_json::Value],
    from: usize,
    chosen: Result<Option<String>>,
) -> (Option<usize>, Option<MoveTrouble>) {
    let declared = (from + 1 < pages.len()).then_some(from + 1);
    let beyond = || anyhow::anyhow!("this wizard has no page 1 step(s) from the one on screen");
    let chosen = match chosen {
        Ok(chosen) => chosen,
        // Nowhere to go either way: the hook's failure is the more useful
        // thing to say, because the declared order has nothing to offer.
        Err(error) => return (declared, Some(MoveTrouble::Hook(error))),
    };
    let Some(id) = chosen else {
        return match declared {
            Some(index) => (Some(index), None),
            None => (None, Some(MoveTrouble::End(beyond()))),
        };
    };
    match page_index_of_id(pages, &id) {
        Some(index) if index != from => (Some(index), None),
        Some(_) => (
            declared,
            Some(MoveTrouble::Hook(anyhow::anyhow!(
                "the page hook named the page the wizard is on, {id}"
            ))),
        ),
        None => (
            declared,
            Some(MoveTrouble::Hook(anyhow::anyhow!(
                "the page hook named a page this wizard does not declare: {id}"
            ))),
        ),
    }
}

/// Asks the project's page hook where the wizard goes when it leaves `from`.
///
/// Nothing but the values the hook may read is gathered here: the script itself
/// runs once the wizard's state is no longer locked, because a hook that is
/// evaluated while the state is held would deadlock the moment one of its
/// primitives asked the wizard something.
#[allow(dead_code)]
fn page_hook_request(
    state: &RuntimeState,
    from: usize,
) -> Result<Option<script::page::PageRequest>> {
    let Some(hook) = state.page_hook.clone() else {
        return Ok(None);
    };
    let config = runtime_config(state)?;
    let pages = runtime_pages(state)?;
    let checked = |id: &str, fallback: bool| {
        state
            .interaction
            .checkbox_states
            .get(id)
            .copied()
            .unwrap_or(fallback)
    };
    let mode = match state.mode {
        RuntimeMode::Installer => script::Mode::Install,
        RuntimeMode::Uninstaller => script::Mode::Uninstall,
    };
    Ok(Some(script::page::PageRequest {
        environment: script::PageEnvironment {
            mode,
            components: install::selected_components(&config, checked),
            config,
            install_path: PathBuf::from(
                state
                    .interaction
                    .text_input_values
                    .get("editDir")
                    .cloned()
                    .unwrap_or_default(),
            ),
            checkboxes: state.interaction.checkbox_states.clone(),
            texts: state.interaction.text_input_values.clone(),
            choices: state.interaction.choices.clone(),
            shared_state: state.shared_state.clone(),
            cli_args: state.cli_args.clone(),
        },
        from: page_id(&pages, from).to_string(),
        hook,
    }))
}

/// Moves the wizard one page forward, along the order the project declares or
/// the page its hook names.
#[allow(dead_code)]
fn navigate_forward() -> Result<()> {
    let (pages, from, request) = {
        let runtime = UI.get().context("native UI state is missing")?;
        let state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        (
            runtime_pages(&state)?,
            state.interaction.page_index,
            page_hook_request(&state, state.interaction.page_index)?,
        )
    };
    let chosen = match request {
        Some(request) => script::page::next_page(request),
        None => Ok(None),
    };
    let (target, trouble) = forward_page(&pages, from, chosen);
    match trouble {
        Some(MoveTrouble::Hook(error)) => show_notice(&format!(
            "The page hook could not say where the wizard goes, so the order the project \
             declares is used instead:\n{error:#}"
        )),
        Some(MoveTrouble::End(error)) => show_runtime_error(&error),
        None => {}
    }
    match target {
        Some(index) => walk_to_page(index),
        None => Ok(()),
    }
}

/// Returns the wizard to the page the user came from.
///
/// The way back is the way the user actually walked: a page a hook sent the
/// wizard past is never shown by going back, and a page a task took the wizard
/// to has no way back into it at all, because the task owns the window in
/// between and starts the wizard afresh when it is done.
#[allow(dead_code)]
fn navigate_back() -> Result<()> {
    update_runtime(|state| {
        let from = state.interaction.page_index;
        let target = match state.interaction.page_history.pop() {
            Some(previous) => previous,
            None if from > 0 => from - 1,
            None => bail!("this wizard has no page before the one on screen"),
        };
        state.interaction.page_index = target;
        Ok(())
    })
}

/// Switches the wizard to `index`.
///
/// A direct move -- the page a task reports on, or the first page a failed task
/// returns to -- forgets where the wizard has been. The task owns the window in
/// between, so what follows is a new walk through the pages rather than a
/// continuation of the one that led into it.
pub(crate) fn show_page(index: usize) -> Result<()> {
    update_runtime(|state| {
        state.interaction.page_history.clear();
        state.interaction.page_index = index;
        Ok(())
    })
}

/// Walks the wizard to `index`, remembering the page it leaves behind.
#[allow(dead_code)]
fn walk_to_page(index: usize) -> Result<()> {
    update_runtime(|state| {
        let from = state.interaction.page_index;
        if from != index {
            state.interaction.page_history.push(from);
        }
        state.interaction.page_index = index;
        Ok(())
    })
}

/// Publishes task progress so the progress pages can draw it.
pub(crate) fn report_progress(percent: u8, status_key: &str) -> Result<()> {
    update_runtime(|state| {
        state.interaction.begin_step(percent, status_key);
        Ok(())
    })
}

/// Publishes task progress without changing the published status text.
pub(crate) fn publish_progress(percent: u8) -> Result<()> {
    update_runtime(|state| {
        state.interaction.progress = Some(percent.min(100));
        Ok(())
    })
}

/// Publishes literal status text written by a project script.
///
/// The text is already localized by the script itself, so it is shown as
/// written instead of being looked up in the locale table.
pub(crate) fn publish_status_text(text: &str) -> Result<()> {
    update_runtime(|state| {
        state.interaction.status_text = Some(text.to_string());
        Ok(())
    })
}

/// Publishes a locale key a project script chose for the running step.
pub(crate) fn publish_status_key(key: &str) -> Result<()> {
    update_runtime(|state| {
        state.interaction.status_key = Some(key.to_string());
        state.interaction.status_text = None;
        Ok(())
    })
}

/// Records the deployed application so the finish page can launch it.
pub(crate) fn record_installed_app(app: PathBuf) -> Result<()> {
    update_runtime(|state| {
        state.installed_app = Some(app.clone());
        Ok(())
    })
}

/// Applies `change` to the runtime state.
///
/// The GPUI window polls runtime state on its UI timer, so worker threads
/// simply mutate the shared state here. When running without a window (silent
/// or headless mode), reporting progress is a no-op.
fn update_runtime(change: impl FnOnce(&mut RuntimeState) -> Result<()>) -> Result<()> {
    let Some(runtime) = UI.get() else {
        return Ok(());
    };
    let mut state = runtime
        .lock()
        .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
    change(&mut state)
}
}

#[cfg(all(test, windows, feature = "builder"))]
mod tests;
