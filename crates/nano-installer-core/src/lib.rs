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

#[cfg(windows)]
mod accessibility;
#[cfg(feature = "builder")]
mod builder;
mod bundle;
#[cfg(feature = "builder")]
mod config;
#[cfg(windows)]
mod contrast;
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
#[cfg(windows)]
mod layout;
#[cfg(feature = "builder")]
mod manifest;
#[cfg(all(windows, feature = "builder"))]
mod msi;
#[cfg(windows)]
mod net;
mod plugin;
#[cfg(windows)]
mod render;
#[cfg(windows)]
mod script;
#[cfg(windows)]
mod service;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod text_edit;
mod ui_schema;
#[cfg(feature = "builder")]
mod version;
#[cfg(windows)]
mod window;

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
pub(crate) use render::{ImageLayer, LayerRect, TextHit, TextLayer};
#[cfg(all(windows, test))]
use render::{
    TextAlignment, decode_image, measure_layout_text_width, parse_color, parse_image_style,
    parse_text_runs, push_border_layer, push_node_border, render_progress_bar, resolve_asset_path,
};

#[cfg(windows)]
use text_edit::{TextSnapshot, UNDO_DEPTH, byte_index};
#[cfg(all(windows, test))]
use text_edit::{
    caret_layer, composition_points, restore_snapshot, selection_layers, word_end_after,
    word_range, word_start_before,
};

#[cfg(all(windows, test))]
use layout::{
    FieldState, FlowItem, Insets, anchored_left, anchored_top, button_enabled, button_image,
    container_intrinsic_size, control_name, cross_alignment, cross_alignment_for_item,
    disk_free_bytes, field_state, flow_axis, flow_item_for_node, flow_widths, format_size_bytes,
    insets_for_node, main_alignment, mask_matches, pick_directory_target, push_action,
    push_hover_region, push_node_text, render_flow, render_flow_item, resolve_link_target,
    resolve_value_source, resolved_text_for_node, size_attribute, wrap_lines, wraps,
};
#[cfg(windows)]
pub(crate) use layout::{
    FlowAxis, LayoutContext, LayoutOutput, TextInputRegion, config_value_as_string, disk_root,
    int_attribute, load_layout, query_disk_free_bytes, runtime_layout_path_at, scale_value,
};
#[cfg(windows)]
pub(crate) use window::{
    ask_script_question, handle_window_action, open_notice_dialog, rebuild_runtime_ui, run_window,
    set_focused_control, show_script_dialog, show_script_message,
};
#[cfg(all(windows, test))]
use window::{centered_bounds, clamped_bounds, next_focus_index, next_reachable_focus_index};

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
#[cfg(all(windows, test))]
use windows::Win32::Foundation::{COLORREF, POINT};
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, RECT};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MessageBoxW, PostMessageW, SetProcessDPIAware, WM_CLOSE,
};
#[cfg(windows)]
use windows::core::HSTRING;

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
/// Layout a project gets for its questions when it declares none of its own.
const DEFAULT_DIALOG_LAYOUT: &str = "layouts/msgBox.xml";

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
const BASE_DPI: u32 = 96;
const DEFAULT_DPI_THRESHOLD: u32 = 144;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Posted by a worker thread when it changed runtime progress or page state.
const WM_APP_REFRESH: u32 = 0x8001;
/// Dimming colour laid over the page while a dialog waits for an answer.
const DIALOG_SCRIM: &str = "66000000";
static UI: OnceLock<Mutex<RuntimeState>> = OnceLock::new();

/// Answer the script that is waiting on the dialog now on screen, if any.
///
/// A script asks on the worker thread and waits here; the click arrives on the
/// window's thread, so the answer travels back through this channel.
static DIALOG_REPLY: Mutex<Option<std::sync::mpsc::Sender<bool>>> = Mutex::new(None);
static CUSTOM_DIALOG_REPLY: Mutex<Option<std::sync::mpsc::Sender<String>>> = Mutex::new(None);

struct RuntimeUi {
    width: i32,
    height: i32,
    corner_radius: i32,
    caption_height: i32,
    layers: Vec<ImageLayer>,
    texts: Vec<TextLayer>,
    overlay_layers: Vec<ImageLayer>,
    overlay_texts: Vec<TextLayer>,
    actions: Vec<ActionRegion>,
    text_hits: Vec<TextHit>,
    hover_regions: Vec<HoverRegion>,
    /// Controls the keyboard can reach, in the order the page lays them out.
    focus_regions: Vec<FocusRegion>,
    /// What the page shows about a task that is running, in the order it is laid
    /// out: the words and the bar a client hears about while nothing can be
    /// clicked.
    live_regions: Vec<LiveRegion>,
    /// Containers the page lets the user scroll, with what the window needs to
    /// move them.
    scroll_views: Vec<ScrollView>,
    /// Editable text fields, so a click can focus one and place its caret.
    text_inputs: Vec<TextInputRegion>,
    /// Caret for the focused text field, positioned with the layout.
    caret: Option<ImageLayer>,
    /// Where that caret is, in client coordinates. The input method needs the
    /// position only, not the pixels, and the layer above owns a buffer.
    caret_rect: Option<LayerRect>,
    /// Highlight bands for the focused field's selection, drawn under the text.
    selection: Vec<ImageLayer>,
    /// Whether the caret is in the visible half of its blink cycle.
    caret_drawn: bool,
    /// Menu a `Select` has open, if any: the rows it draws, and the row the
    /// keyboard and the current choice point at.
    menu: Option<MenuUi>,
    /// Localized question a `close_confirm` button asks before closing.
    close_confirm_message: String,
    /// Localized label for a dialog's confirm button.
    dialog_accept_label: String,
    /// Localized label for a dialog's secondary button.
    dialog_dismiss_label: String,
    /// Localized label for the answer that agrees, when a script asks.
    dialog_yes_label: String,
    /// Localized label for the answer that refuses, when a script asks.
    dialog_no_label: String,
    /// Controls of the dialog that is currently open. They are kept apart from
    /// the page's own so a modal dialog is the only thing a click can reach.
    dialog: Option<DialogUi>,
    /// Title for runtime dialogs, taken from `project.name`.
    product_name: String,
}

impl RuntimeUi {
    #[cfg(feature = "gpui-ui")]
    fn minimal(product_name: String, width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            corner_radius: 0,
            caption_height: 0,
            layers: Vec::new(),
            texts: Vec::new(),
            overlay_layers: Vec::new(),
            overlay_texts: Vec::new(),
            actions: Vec::new(),
            text_hits: Vec::new(),
            hover_regions: Vec::new(),
            focus_regions: Vec::new(),
            live_regions: Vec::new(),
            scroll_views: Vec::new(),
            text_inputs: Vec::new(),
            caret: None,
            caret_rect: None,
            selection: Vec::new(),
            caret_drawn: false,
            menu: None,
            close_confirm_message: "Are you sure you want to cancel?".to_string(),
            dialog_accept_label: "OK".to_string(),
            dialog_dismiss_label: "Cancel".to_string(),
            dialog_yes_label: "Yes".to_string(),
            dialog_no_label: "No".to_string(),
            dialog: None,
            product_name,
        }
    }
}

/// The option list a `Select` draws while its menu is open.
///
/// Rows are values rather than nodes: keyboard navigation walks this list,
/// and confirming a row needs the value it stands for without parsing the
/// layout again.
/// One scrollable container the page drew.
///
/// The layout keeps this rather than the window working it out again: only the
/// layout knows how far a container's children reach past its own edge, and the
/// offset the user left behind has to be clamped against exactly that.
struct ScrollView {
    /// Id the container declares, which is the name its position is kept under.
    id: String,
    /// Axis the container stacks its children along, and therefore scrolls.
    axis: FlowAxis,
    /// The container's own rectangle, which is where a wheel reaches it.
    area: LayerRect,
    /// Rectangle the children are laid out in, inside its padding, which is what
    /// they are cut to.
    viewport: LayerRect,
    /// Extent the children reach along that axis.
    content: i32,
    /// How far the container is scrolled, after clamping.
    offset: i32,
}

impl ScrollView {
    /// How far this container can be scrolled before its end comes into view.
    fn max_offset(&self) -> i32 {
        (self.content - self.axis.main(self.viewport)).max(0)
    }
}

struct MenuUi {
    /// Id of the control that opened the menu.
    select: String,
    /// Whether the rows are locales, which is what confirming one does.
    language: bool,
    /// Value of every row, in the order the layout declares them.
    values: Vec<String>,
    /// Row the current choice marks, when the menu has one.
    chosen: Option<usize>,
}

struct RuntimeState {
    files: HashMap<String, Vec<u8>>,
    /// The project's page hook, when it ships one: the runtime asks it where
    /// the wizard goes every time the user leaves a page forward.
    page_hook: Option<String>,
    /// Scale the current page was measured at. Replaced when the window moves
    /// to a display with a different scaling factor.
    dpi: DpiContext,
    /// The scaling a project asked for, kept so a new context can be derived.
    dpi_settings: DpiSettings,
    /// The colours the current frame was painted with, which is how a change to
    /// the machine's contrast setting is told from a setting that stayed put.
    contrast: Option<contrast::Palette>,
    locale: String,
    /// `Select` whose menu is open, if any. A page shows one menu at a time,
    /// and the id names the control that drew it.
    open_select: Option<String>,
    interaction: InteractionState,
    mode: RuntimeMode,
    ui: RuntimeUi,
    /// Whether the interactive window is hosted by `gpui-kit` instead of Win32 GDI.
    gpui_mode: bool,
    /// The window the runtime paints into, so worker threads can report back.
    window: isize,
    /// Size the window was last placed at. A page change that brings a different
    /// layout re-centres the wizard, while a size the user already has is left
    /// alone so a moved window stays where it was put.
    window_size: (i32, i32),
    /// Executable an install deployed, launched from the finish page.
    installed_app: Option<PathBuf>,
    /// Shared cross-hook key/value state populated by `scripts/bootstrap.rhai`.
    shared_state: std::sync::Arc<Mutex<HashMap<String, String>>>,
    /// Raw CLI arguments passed to this executable.
    cli_args: Vec<String>,
    /// Whether the window should start the install/uninstall worker as soon as
    /// it opens (`set_run_mode("auto_progress")`).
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
    /// What the last frame told a client about the task that is running.
    ///
    /// A page that reports progress reports it over and over, and what a client
    /// needs is the change: this is what the frame before it said, so an
    /// announcement is made once per new status or percentage. `None` is a frame
    /// no client has been told about yet, which is the first one: what it shows
    /// is what a reader finds when it opens the window, so it is recorded rather
    /// than read out.
    announced_live: Option<AnnouncedLive>,
}

/// What a client was last told about a task that is running.
#[derive(Clone, PartialEq, Eq)]
struct AnnouncedLive {
    progress: Option<String>,
    status: Option<String>,
    /// The rule a field's value breaks, while the page is showing one. A hint
    /// that goes away is not announced: the field is acceptable now, and there is
    /// nothing left to read.
    hint: Option<String>,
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
    /// How far each scrollable container is scrolled, under the id it declares.
    scroll_offsets: HashMap<String, i32>,
    panel_visibility: HashMap<String, bool>,
    hovered_control: Option<String>,
    pressed_control: Option<String>,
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
    /// Option the open language menu highlights for keyboard selection.
    highlighted_option: Option<usize>,
    /// Text field that takes typed characters, if any.
    focused_text_input: Option<String>,
    /// What a client was last told the focused field holds.
    ///
    /// Typing is a change per keystroke and a reader needs each of them, while a
    /// key that only moves the caret changes nothing and must not read the whole
    /// field out again. The id is part of what is remembered because moving to
    /// another field makes the value new even when the text happens to match.
    announced_text: Option<(String, String)>,
    /// Control the keyboard is on, if any. It is the control Tab walked to, or
    /// the one the last click landed on, and it is what a keystroke acts on: the
    /// ring around it is the only thing that says where the next key goes. A
    /// text field is a control like any other, so focusing one also puts the
    /// caret in it.
    focused_control: Option<String>,
    /// Caret position inside the focused field, counted in characters.
    caret_index: usize,
    /// The other end of a selection, when the user has one. The caret is always
    /// the moving end, so dragging or holding Shift grows the range from here.
    selection_anchor: Option<usize>,
    /// Earlier values of the focused field, newest last, so Ctrl+Z can walk back
    /// over the edits of this run.
    undo_stack: Vec<TextSnapshot>,
    /// Values undone with Ctrl+Z, newest last, so Ctrl+Y can replay them.
    redo_stack: Vec<TextSnapshot>,
    /// Whether the caret is in the visible half of its blink cycle.
    caret_visible: bool,
    /// Set between a press inside a text field and the matching release, so a
    /// drag extends the selection instead of doing nothing.
    dragging_text_selection: bool,
    /// Whether the last edit was typing, so a run of keystrokes undoes in one
    /// step instead of one character at a time.
    typing_run: bool,
    /// The field and character index of the last press, so a second press on the
    /// same character within the double-click time selects the word under it.
    last_press: Option<(String, usize, std::time::Instant)>,
    /// Question the runtime is showing over the page, if any.
    dialog: Option<DialogState>,
}

/// A question the runtime draws itself instead of handing to Windows.
///
/// The system message box the runtime used before could not take a product's
/// skin, was not owned by the installer window, and so could end up behind
/// another application while the wizard kept waiting for an answer. A dialog is
/// now built from a project layout and drawn inside the installer window, which
/// is what makes it look like part of the product and share its z-order.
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
    kind: DialogKind,
    /// Optional heading shown above the message body.
    #[allow(dead_code)]
    title: String,
    /// Text for the layout's message label.
    message: String,
    /// Label for the layout's confirm button.
    accept_label: String,
    /// Label for the layout's secondary button.
    dismiss_label: String,
    /// Custom button list for `DialogKind::Custom`.
    #[allow(dead_code)]
    buttons: Vec<DialogButton>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    /// Closing the window was confirmed; confirming again closes it.
    CloseConfirm,
    /// A notice; confirming dismisses it and leaves the wizard as it was.
    Notice,
    /// A question a project script asked. Both answers go back to the script
    /// waiting for one, and neither closes the wizard.
    Question,
    /// A multi-button dialog opened by `show_dialog(title, message, buttons)`.
    Custom,
}

impl DialogState {
    /// Whether this dialog offers a second answer besides confirming.
    ///
    /// A question a script asked does, because its two answers are the whole
    /// point of it. A notice does not, and that is how one layout serves all
    /// three.
    fn offers_dismiss(&self) -> bool {
        matches!(self.kind, DialogKind::CloseConfirm | DialogKind::Question)
    }
}

/// The controls a dialog adds on top of the page.
///
/// Its regions are held separately from the page's own, because a click while a
/// dialog is open must not reach the buttons the dialog is covering.
#[derive(Default)]
struct DialogUi {
    actions: Vec<ActionRegion>,
    text_hits: Vec<TextHit>,
    hover_regions: Vec<HoverRegion>,
}

impl InteractionState {
    /// The progress the UI should draw for a control declared with `progress`.
    /// A bar without a bound worker keeps its authored value.
    fn progress_for(&self, authored: u8) -> u8 {
        self.progress.unwrap_or(authored)
    }

    /// The selected range inside the focused field, as `(start, end)` in
    /// characters, or `None` when nothing is selected. The caret is the moving
    /// end, so the range is ordered before it is handed out.
    fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        if anchor == self.caret_index {
            return None;
        }
        Some(if anchor < self.caret_index {
            (anchor, self.caret_index)
        } else {
            (self.caret_index, anchor)
        })
    }

    /// Drops the selection without moving the caret, which is what an edit or a
    /// plain arrow key does once it has consumed the range.
    fn clear_selection(&mut self) {
        self.selection_anchor = None;
    }

    /// Removes the selected text and parks the caret where it started.
    ///
    /// Returns whether there was a selection, so a caller can tell an edit that
    /// replaced a range from one that should fall back to a single character.
    fn remove_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection_range() else {
            return false;
        };
        if let Some(id) = self.focused_text_input.clone()
            && let Some(text) = self.text_input_values.get_mut(&id)
        {
            let (start_byte, end_byte) = (byte_index(text, start), byte_index(text, end));
            text.replace_range(start_byte..end_byte, "");
        }
        self.caret_index = start;
        self.clear_selection();
        true
    }

    /// Remembers the current value so `undo` can come back to it.
    ///
    /// `typing` marks a keystroke that inserts a character: consecutive ones
    /// share the snapshot taken before the run started, so Ctrl+Z undoes a word
    /// typed in one go rather than one letter. The redo stack belongs to the
    /// edit that is about to happen, so any fresh edit clears it.
    fn remember_for_undo(&mut self, typing: bool) {
        let Some(id) = self.focused_text_input.clone() else {
            return;
        };
        let coalesce = typing && self.typing_run;
        self.typing_run = typing;
        if coalesce {
            return;
        }
        let text = self.text_input_values.get(&id).cloned().unwrap_or_default();
        if self
            .undo_stack
            .last()
            .is_some_and(|snapshot| snapshot.id == id && snapshot.text == text)
        {
            return;
        }
        self.undo_stack.push(TextSnapshot {
            id,
            text,
            caret: self.caret_index,
        });
        if self.undo_stack.len() > UNDO_DEPTH {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }
    ///
    /// Any literal text a project script published belongs to that script's own
    /// step, so it is dropped here rather than shown for a library step.
    fn begin_step(&mut self, percent: u8, status_key: &str) {
        self.progress = Some(percent.min(100));
        self.status_key = Some(status_key.to_string());
        self.status_text = None;
    }
}

/// Product name from `project.name`, used as the title of dialogs the runtime
/// opens so a user never sees an internal binary name.
fn product_name(files: &HashMap<String, Vec<u8>>) -> String {
    files
        .get("installer_config.json")
        .and_then(|encoded| serde_json::from_slice::<serde_json::Value>(encoded).ok())
        .and_then(|config| config["project"]["name"].as_str().map(str::to_string))
        .unwrap_or_else(|| "nano-installer".to_string())
}

struct ActionRegion {
    action: WindowAction,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

struct HoverRegion {
    id: String,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// A control the page draws, in the order the page lays it out.
///
/// The order is the page's own: the regions are recorded while the layout walks
/// the tree, so Tab follows what the reader sees on a page of any shape. What
/// the page did not draw is not here at all -- a control behind a closed panel
/// is not on the page, so there is nothing to read out and nowhere to land. What
/// the page draws while it cannot be used is here and says so with `enabled`:
/// the button is on the page for a user to see, waiting for a condition, so a
/// user who cannot see it has to be able to hear that it is there and why it
/// answers nothing.
struct FocusRegion {
    id: String,
    /// What the control is, so the accessibility bridge can tell a screen
    /// reader whether the user has landed on a button, a box or a field.
    kind: ControlKind,
    /// The words the control shows, already translated. A screen reader reads
    /// this as the name of the control; a field whose words live in a sibling
    /// label leaves it empty and the bridge looks beside the field instead.
    name: String,
    /// What activating this control does. A text field has none: a keystroke
    /// there is typing, which the caret already covers.
    action: Option<WindowAction>,
    /// Whether the page is offering the control now. A button's condition is
    /// what says so; everything else that reaches this list is on offer.
    ///
    /// A control the page draws while it cannot be used keeps its place here so
    /// that a screen reader can describe it as unavailable, and that is all this
    /// bit carries: Tab steps over such a control, a press or a hover on it is
    /// not recorded at all, and nothing can put the keyboard on it. It is the
    /// opposite of a control the page keeps out of reach by not drawing it,
    /// which is not in this list in the first place.
    enabled: bool,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// What a control on a page is, in the terms a screen reader speaks.
///
/// The runtime draws every control itself, so there is no window class for a
/// client to fall back on: this is the only place the shape of a control is
/// written down, and `accessibility` turns it into an MSAA role.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ControlKind {
    Button,
    Link,
    Checkbox,
    Radio,
    Select,
    TextInput,
}

/// Something a page shows that no key can reach, and that changes while a task
/// runs.
///
/// A status line and a progress bar are not controls: the keyboard never lands
/// on them and nothing happens when they are clicked. They are also the only
/// part of the wizard a user cannot see has any use for while an install runs,
/// so they are described to a client and announced when they change.
struct LiveRegion {
    kind: LiveRegionKind,
    /// The field a hint explains, for the kind that has one: a hint belongs to
    /// the field whose value broke a rule, and a client is told about it as that
    /// field's own description.
    field: Option<String>,
    /// The words it shows, or the percentage for a bar, already resolved.
    text: String,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiveRegionKind {
    /// How far the task has come, as the percentage it draws.
    Progress,
    /// What the task is doing, in the words the page shows.
    Status,
    /// The rule a field's value breaks, in the words the page shows for it.
    Hint,
}

#[derive(Clone)]
enum WindowAction {
    Close,
    CloseConfirm,
    /// Stops the task that is running, or leaves the wizard when none is.
    Cancel,
    Minimize,
    /// Opens or closes the menu of a `Select`.
    ToggleSelectMenu {
        id: String,
    },
    SelectLanguage(String),
    /// Records the value the user picked from a `Select` or a radio group.
    ChooseOption {
        id: String,
        value: String,
    },
    /// Moves a scrollable container by one of its own pages, from a click on the
    /// track of its scrollbar.
    ScrollPage {
        id: String,
        forward: bool,
    },
    /// Moves to the next page the project declares.
    NextPage,
    /// Moves back to the previous page the project declares.
    PreviousPage,
    Install,
    Uninstall,
    LaunchApp,
    OpenLink(String),
    PickDirectory {
        id: String,
    },
    ToggleCheckbox {
        id: String,
        checked: bool,
    },
    SetPanelVisibility {
        id: String,
        visible: bool,
    },
    /// Confirms the open dialog; a close question then closes the window.
    DialogOk,
    /// Dismisses the open dialog and returns to the page under it.
    DialogCancel,
}

#[derive(Clone, Copy)]
struct DpiContext {
    scale: f32,
    use_2x: bool,
}

impl DpiContext {
    /// The layout scale and image variant a given display DPI resolves to.
    ///
    /// A project that turns awareness off keeps the 96 DPI baseline, so the
    /// shell does the scaling instead.
    fn for_dpi(dpi: u32, settings: DpiSettings) -> Self {
        let dpi = if settings.aware { dpi } else { BASE_DPI };
        Self {
            scale: dpi as f32 / BASE_DPI as f32,
            use_2x: settings.aware && dpi >= settings.threshold,
        }
    }
}

/// What a project asked for when it comes to display scaling.
///
/// Kept beside the resolved [`DpiContext`] so the runtime can work out a new
/// context when Windows moves the window to a differently scaled display.
#[derive(Clone, Copy)]
struct DpiSettings {
    aware: bool,
    threshold: u32,
}

pub fn show_runtime_error(error: &anyhow::Error) {
    show_notice(&format!("Native runtime failed:\n{error:#}"));
}

/// Tells the user something, in the product's own skin once a window exists.
///
/// A failure before the window exists — a broken bundle, a display that cannot
/// be opened — still has to reach the user, so that case keeps a system box, now
/// owned by the window when there is one. Owning it is what stops the box from
/// sinking behind the installer that opened it.
pub(crate) fn show_notice(message: &str) {
    // Nothing is on screen to own a box, and a modal box would wait for a click
    // that an unattended run never sends.
    if silent_mode() {
        return;
    }
    let gpui = UI
        .get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|state| state.gpui_mode);
    if (gpui || runtime_window().is_ok_and(|window| !window.0.is_null()))
        && open_notice_dialog(message.to_string()).is_ok()
    {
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
    let (dpi_settings, dpi) = configure_dpi(&files)?;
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
            if let Some(progress_index) = runtime_page_index_for_role(&config, mode, "progress") {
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
    #[cfg(feature = "gpui-ui")]
    if ui_schema::should_use_gpui_renderer(&config, first_layout) {
        let settings = ui_schema::UiSettings::from_config(&config)?;
        let raw_page = files
            .get(first_layout)
            .with_context(|| format!("missing page layout: {first_layout}"))?;
        let first_spec = if ui_schema::is_json_layout(first_layout) {
            ui_schema::parse_page_spec(raw_page)?
        } else {
            ui_schema::xml_to_page_spec(std::str::from_utf8(raw_page)?)?
        };
        let width = first_spec.resolved_width();
        let height = first_spec.resolved_height();
        let ui = RuntimeUi::minimal(product_name(&files), width as i32, height as i32);
        UI.set(Mutex::new(RuntimeState {
            files,
            page_hook,
            dpi,
            dpi_settings,
            contrast: None,
            locale,
            open_select: None,
            interaction,
            mode,
            ui,
            gpui_mode: true,
            window: 0,
            window_size: (width as i32, height as i32),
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
            announced_live: None,
        }))
        .map_err(|_| anyhow::anyhow!("native UI was already initialized"))?;
        gpui_runtime::run_gpui_window(settings, width, height)?;
        return check_requested_exit();
    }
    let _ = first_layout;
    // The machine is asked once here, and again whenever it says the setting
    // changed: a page is a picture, so it only follows a new scheme when it is
    // laid out again.
    let palette = contrast::palette();
    let ui = load_layout(&files, dpi, &locale, None, &interaction, mode, palette)?;
    let (width, height) = (ui.width, ui.height);
    // What the wizard opens on is the frame no client has to be told about: it is
    // what a reader finds when it asks, so it is recorded here rather than when
    // the first refresh happens -- a user can type before that frame is drawn.
    let announced_live = Some(accessibility::announced_live_of(&ui));
    UI.set(Mutex::new(RuntimeState {
        files,
        page_hook,
        dpi,
        dpi_settings,
        contrast: palette,
        locale,
        open_select: None,
        interaction,
        mode,
        ui,
        gpui_mode: false,
        window: 0,
        window_size: (0, 0),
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
        announced_live,
    }))
    .map_err(|_| anyhow::anyhow!("native UI was already initialized"))?;
    run_window(width, height)?;
    check_requested_exit()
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

/// Asks whichever window hosts the wizard (GPUI or Win32) to close cleanly.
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
        if ui_schema::is_json_layout(layout_path) {
            let spec = ui_schema::parse_page_spec(raw)?;
            ui_schema::seed_interaction_from_spec(&spec, &config, &mut interaction);
            continue;
        }
        let document = roxmltree::Document::parse(std::str::from_utf8(raw)?)?;
        for checkbox in document
            .descendants()
            .filter(|node| node.has_tag_name("Checkbox"))
        {
            if let Some(id) = checkbox.attribute("id") {
                interaction.checkbox_states.insert(
                    id.to_string(),
                    checkbox.attribute("checked") == Some("true"),
                );
            }
        }
        for input in document
            .descendants()
            .filter(|node| node.has_tag_name("TextInput"))
        {
            let Some(id) = input.attribute("id") else {
                continue;
            };
            let value = input.attribute("value").map(str::to_string).or_else(|| {
                input
                    .attribute("value-source")
                    .and_then(|source| source.strip_prefix("config:"))
                    .and_then(|path| config_value_as_string(&config, path))
            });
            if let Some(value) = value {
                interaction.text_input_values.insert(id.to_string(), value);
            }
        }
    }
    Ok(interaction)
}

/// Reads the scaling a project asked for and measures the current display.
///
/// The application manifest normally settled awareness before `main` ran. The
/// call below only covers a raw stub executed without a manifest: Windows then
/// starts the process unaware, and this is the only chance to ask for scaling
/// before the first window exists. It is a no-op when the manifest already
/// declared it, and it never fights the manifest because awareness can only be
/// set once per process.
fn configure_dpi(files: &HashMap<String, Vec<u8>>) -> Result<(DpiSettings, DpiContext)> {
    let config: serde_json::Value = serde_json::from_slice(
        files
            .get("installer_config.json")
            .context("installer_config.json missing from native bundle")?,
    )?;
    let aware = config["ui"]["dpi_aware"].as_bool().unwrap_or(true);
    if aware {
        unsafe {
            let _ = SetProcessDPIAware();
        }
    }
    let threshold = config["ui"]["dpi_threshold"]
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_DPI_THRESHOLD);
    let settings = DpiSettings { aware, threshold };
    // The first window is created on the primary display, so the primary
    // display is what its first page has to be measured against. Windows sends
    // WM_DPICHANGED if the window then lands anywhere else.
    Ok((settings, DpiContext::for_dpi(system_dpi(), settings)))
}

/// A verification hook for display scaling.
///
/// Windows drives per-monitor scaling when the user moves the window onto a
/// display with a different factor, which a machine with a single display
/// cannot produce. Setting `NANO_INSTALLER_TEST_DPI_CHANGE` makes the window
/// deliver the same message to itself once it is on screen, so the real handler
/// can be exercised end to end. It does nothing unless the variable is set, and
/// it runs in-process, which is what lets the message carry a rectangle: a
/// pointer in a message from another process would not be readable.
fn test_dpi_change() -> Option<(u32, *const RECT)> {
    let dpi = std::env::var("NANO_INSTALLER_TEST_DPI_CHANGE")
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()?;
    if dpi == 0 {
        return None;
    }
    // Without a suggestion the window is re-centred, which is what Windows
    // offers for a window it moved itself.
    Some((dpi, test_dpi_change_rect().unwrap_or(std::ptr::null())))
}

/// The suggested window position for the scaling hook, if one was given.
///
/// The value is stored once and never moved, so the pointer handed to the
/// message stays valid for as long as the window can receive it.
fn test_dpi_change_rect() -> Option<*const RECT> {
    static SUGGESTION: OnceLock<Option<RECT>> = OnceLock::new();
    SUGGESTION
        .get_or_init(|| {
            let raw = std::env::var("NANO_INSTALLER_TEST_DPI_RECT").ok()?;
            let mut parts = raw.split(',').map(|part| part.trim().parse::<i32>().ok());
            let left = parts.next().flatten()?;
            let top = parts.next().flatten()?;
            Some(RECT {
                left,
                top,
                ..Default::default()
            })
        })
        .as_ref()
        .map(|rect| rect as *const RECT)
}

fn system_dpi() -> u32 {
    if let Ok(value) = std::env::var("NANO_INSTALLER_TEST_DPI")
        && let Ok(dpi) = value.parse::<u32>()
        && dpi > 0
    {
        return dpi;
    }
    unsafe {
        let dc = GetDC(None);
        if dc.is_invalid() {
            return BASE_DPI;
        }
        let dpi = GetDeviceCaps(Some(dc), LOGPIXELSX);
        let _ = ReleaseDC(None, dc);
        u32::try_from(dpi)
            .ok()
            .filter(|value| *value > 0)
            .unwrap_or(BASE_DPI)
    }
}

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
fn runtime_pages(state: &RuntimeState) -> Result<Vec<serde_json::Value>> {
    let config = runtime_config(state)?;
    let pages = match state.mode {
        RuntimeMode::Installer => &config["wizard"]["pages"],
        RuntimeMode::Uninstaller => &config["wizard"]["uninstall_pages"],
    };
    Ok(pages.as_array().cloned().unwrap_or_default())
}

/// The id of the page at `index`, empty for a page the project did not name.
fn page_id(pages: &[serde_json::Value], index: usize) -> &str {
    pages
        .get(index)
        .and_then(|page| page["id"].as_str())
        .unwrap_or_default()
}

/// The page a project declares under `id`.
fn page_index_of_id(pages: &[serde_json::Value], id: &str) -> Option<usize> {
    pages
        .iter()
        .position(|page| page["id"].as_str() == Some(id))
}

/// What stopped the wizard from walking the way the project asked.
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

/// Switches the wizard to `index` and repaints.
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

/// Applies `change` to the runtime state, rebuilds the layout, and repaints.
///
/// Worker threads call this; painting itself stays on the UI thread because the
/// repaint is requested through a posted message.
///
/// A task that runs without a window has no runtime state, and the wizard is
/// only ever an observer of one: progress, step text, and the page index exist
/// so a window can draw them. Reporting them is therefore a no-op rather than a
/// failure when nothing is on screen, which is what lets the same deployment
/// code serve a silent run and a wizard alike.
fn update_runtime(change: impl FnOnce(&mut RuntimeState) -> Result<()>) -> Result<()> {
    let Some(runtime) = UI.get() else {
        return Ok(());
    };
    let window = {
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        change(&mut state)?;
        rebuild_runtime_ui(&mut state)?;
        state.window
    };
    if window != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(window as *mut _)),
                WM_APP_REFRESH,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
    }
    Ok(())
}
}

#[cfg(all(test, windows, feature = "builder"))]
mod tests;
