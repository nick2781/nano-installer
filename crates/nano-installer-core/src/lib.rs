#[cfg(not(target_arch = "x86_64"))]
compile_error!("nano-installer-native-x64 must be built for x86_64");

mod accessibility;
#[cfg(feature = "builder")]
mod builder;
mod bundle;
#[cfg(feature = "builder")]
mod config;
mod contrast;
mod delta;
mod dependency;
#[cfg(feature = "builder")]
mod icon;
mod install;
mod install_log;
#[cfg(feature = "builder")]
mod manifest;
#[cfg(feature = "builder")]
mod msi;
mod net;
mod plugin;
mod render;
mod script;
mod service;
mod shell;
mod text_edit;
#[cfg(feature = "builder")]
mod version;

#[cfg(feature = "builder")]
pub use builder::{
    BuildEvent, BuildRequest, BuildResult, BuildStage, MsiSummary, PayloadFormat, ProjectSummary,
    build_project, build_project_with_progress, inspect_project,
};
#[cfg(feature = "builder")]
pub use delta::UpdateSummary;

pub(crate) use bundle::BundleIndex;
#[cfg(test)]
use bundle::parse_bundle;
#[cfg(any(feature = "builder", test))]
pub(crate) use bundle::{BUNDLE_MAGIC, BUNDLE_VERSION, FOOTER_MAGIC};
pub(crate) use render::{
    ImageLayer, ImageStyle, LayerRect, TextAlignment, TextHit, TextLayer, TextRun,
    measure_layout_text_width, paint_ui_frame, parse_color, parse_image_style, parse_text_runs,
    push_border_layer, push_focus_ring, push_layer, push_node_border, push_solid_layer,
    push_styled_layer, render_progress_bar, text_layer_hits, visible_text, wrapped_line_count,
};
#[cfg(test)]
use render::{decode_image, resolve_asset_path};

use text_edit::{
    CARET_TIMER, TextSnapshot, UNDO_DEPTH, begin_text_selection_drag, byte_index, caret_layer,
    caret_rect, end_text_selection_drag, extend_text_selection_drag, focus_text_input,
    handle_text_input_char, handle_text_input_key, key_down, place_ime_windows, selection_layers,
    text_input_at, text_input_is_focused, toggle_caret_blink,
};
#[cfg(test)]
use text_edit::{
    composition_points, restore_snapshot, word_end_after, word_range, word_start_before,
};

use anyhow::{Context, Result, bail};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateRectRgn, CreateRoundRectRgn, EndPaint, GetDC, GetDeviceCaps,
    GetMonitorInfoW, InvalidateRect, LOGPIXELSX, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, PAINTSTRUCT, ReleaseDC, ScreenToClient, SetWindowRgn, UpdateWindow,
};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY,
    VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::Shell::{
    FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetCursorPos, GetMessageW, HTCAPTION, HTCLIENT, HWND_TOP, ICON_BIG, ICON_SMALL,
    IDC_ARROW, IDC_HAND, IDC_IBEAM, LoadCursorW, LoadIconW, MB_ICONERROR, MB_OK, MSG, MessageBoxW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SW_MINIMIZE, SW_SHOW, SW_SHOWNORMAL,
    SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetCursor, SetProcessDPIAware, SetWindowPos,
    ShowWindow, TranslateMessage, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_GETOBJECT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_SETCURSOR, WM_SETICON, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE,
    WM_THEMECHANGED, WM_TIMER, WNDCLASSEXW, WS_EX_APPWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const BASE_DPI: u32 = 96;
const DEFAULT_DPI_THRESHOLD: u32 = 144;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Posted by a worker thread when it changed runtime progress or page state.
const WM_APP_REFRESH: u32 = 0x8001;
/// Layout a project gets for its questions when it declares none of its own.
const DEFAULT_DIALOG_LAYOUT: &str = "layouts/msgBox.xml";
/// Dimming colour laid over the page while a dialog waits for an answer.
const DIALOG_SCRIM: &str = "66000000";
static UI: OnceLock<Mutex<RuntimeState>> = OnceLock::new();

/// Answer the script that is waiting on the dialog now on screen, if any.
///
/// A script asks on the worker thread and waits here; the click arrives on the
/// window's thread, so the answer travels back through this channel.
static DIALOG_REPLY: Mutex<Option<std::sync::mpsc::Sender<bool>>> = Mutex::new(None);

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
    /// The window the runtime paints into, so worker threads can report back.
    window: isize,
    /// Size the window was last placed at. A page change that brings a different
    /// layout re-centres the wizard, while a size the user already has is left
    /// alone so a moved window stays where it was put.
    window_size: (i32, i32),
    /// Executable an install deployed, launched from the finish page.
    installed_app: Option<PathBuf>,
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
#[derive(Clone)]
struct DialogState {
    /// What the question means, which decides what confirming it does.
    kind: DialogKind,
    /// Text for the layout's message label.
    message: String,
    /// Label for the layout's confirm button.
    accept_label: String,
    /// Label for the layout's secondary button.
    dismiss_label: String,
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

#[derive(Default)]
struct LayoutOutput {
    layers: Vec<ImageLayer>,
    texts: Vec<TextLayer>,
    /// Runs that respond to a click, resolved while text is laid out because
    /// only there is the exact glyph position known.
    text_hits: Vec<TextHit>,
    /// Editable text fields, so a click can put the caret in the one under it.
    text_inputs: Vec<TextInputRegion>,
    overlay_layers: Vec<ImageLayer>,
    overlay_texts: Vec<TextLayer>,
    actions: Vec<ActionRegion>,
    hover_regions: Vec<HoverRegion>,
    /// Controls the keyboard can reach, in the order they are laid out.
    focus_regions: Vec<FocusRegion>,
    /// What the page shows about a task that is running, in the order it is laid
    /// out. These are not controls: a client cannot reach them with the
    /// keyboard, and they are exactly what a user who cannot see the page has to
    /// be told, so they are described and they are announced when they change.
    live_regions: Vec<LiveRegion>,
    /// Containers this render found scrollable, with the view each one shows.
    scroll_views: Vec<ScrollView>,
    /// Menu a `Select` drew open while this layout was rendered.
    menu: Option<MenuUi>,
}

/// An editable text field placed on the page.
#[derive(Clone)]
struct TextInputRegion {
    id: String,
    text: String,
    color: COLORREF,
    font_size: i32,
    bold: bool,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    /// Part of the field a scrollable container leaves in view. The field keeps
    /// the rectangle it was laid out with, because its caret and its selection
    /// are measured against that; the visible part is what a click has to land
    /// inside, so a field scrolled out of sight is not editable where it is
    /// hidden.
    clip: Option<LayerRect>,
}

struct LayoutContext<'a> {
    dpi: DpiContext,
    files: &'a HashMap<String, Vec<u8>>,
    config: &'a serde_json::Value,
    locale: &'a str,
    translations: &'a HashMap<String, String>,
    interaction: &'a InteractionState,
    /// What each text field on the page accepts, read once for this render.
    fields: HashMap<String, FieldState>,
    /// `Select` whose menu this render draws open, if any.
    open_select: Option<&'a str>,
    /// What the machine asks for while the user has high contrast on, read
    /// before the page was laid out. `None` paints the page as it was written.
    contrast: Option<contrast::Palette>,
}

impl LayoutContext<'_> {
    /// The colour to paint `role` with.
    ///
    /// What the layout declares, unless the user has high contrast on, where the
    /// scheme names the colour instead. The declared colour is borrowed as it
    /// was written while no scheme is asked for, so a page that says nothing
    /// about the setting is rendered exactly as it always was.
    fn colour<'declared>(
        &self,
        role: contrast::Role,
        declared: &'declared str,
    ) -> Cow<'declared, str> {
        match &self.contrast {
            Some(palette) => Cow::Owned(palette.colour(role)),
            None => Cow::Borrowed(declared),
        }
    }
}

#[derive(Clone, Copy)]
struct FlowItem {
    fixed_width: Option<i32>,
    flex_grow: f32,
    flex_shrink: f32,
    min_width: i32,
    /// Main-axis size a flexible item starts from before `flex-grow` is shared
    /// out. Zero for items that do not declare `flex-basis`.
    flex_basis: i32,
}

impl FlowItem {
    /// The room an item asks for on its own, before free space is shared out.
    fn basis_size(&self) -> i32 {
        self.fixed_width.unwrap_or(self.flex_basis).max(0)
    }
}

/// Direction a flow container stacks its children in. `FlowItem` fields keep
/// their historical names; width there means the main axis of the container.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FlowAxis {
    Horizontal,
    Vertical,
}

impl FlowAxis {
    fn main(self, rect: LayerRect) -> i32 {
        match self {
            FlowAxis::Horizontal => rect.width,
            FlowAxis::Vertical => rect.height,
        }
    }

    fn cross(self, rect: LayerRect) -> i32 {
        match self {
            FlowAxis::Horizontal => rect.height,
            FlowAxis::Vertical => rect.width,
        }
    }

    /// Offsets `rect` by a distance along the container's main axis.
    fn shift(self, rect: LayerRect, distance: i32) -> LayerRect {
        match self {
            FlowAxis::Horizontal => LayerRect {
                left: rect.left + distance,
                ..rect
            },
            FlowAxis::Vertical => LayerRect {
                top: rect.top + distance,
                ..rect
            },
        }
    }

    /// Offsets `rect` by a distance along the container's cross axis.
    fn shift_cross(self, rect: LayerRect, distance: i32) -> LayerRect {
        match self {
            FlowAxis::Horizontal => LayerRect {
                top: rect.top + distance,
                ..rect
            },
            FlowAxis::Vertical => LayerRect {
                left: rect.left + distance,
                ..rect
            },
        }
    }

    /// Builds a child rect from its main and cross extents.
    fn place(self, rect: LayerRect, main: i32, cross: i32) -> LayerRect {
        match self {
            FlowAxis::Horizontal => LayerRect {
                width: main,
                height: cross,
                ..rect
            },
            FlowAxis::Vertical => LayerRect {
                width: cross,
                height: main,
                ..rect
            },
        }
    }

    /// The axis that measures a cross-axis extent. An HBox stretches height, so
    /// its cross sizes measure vertically, and the other way round for a VBox.
    fn cross_measure(self) -> FlowAxis {
        match self {
            FlowAxis::Horizontal => FlowAxis::Vertical,
            FlowAxis::Vertical => FlowAxis::Horizontal,
        }
    }
}

/// Padding and margin, in device pixels.
#[derive(Default, Clone, Copy)]
struct Insets {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Insets {
    fn horizontal(self) -> i32 {
        self.left + self.right
    }

    fn vertical(self) -> i32 {
        self.top + self.bottom
    }

    fn along(self, axis: FlowAxis) -> i32 {
        match axis {
            FlowAxis::Horizontal => self.horizontal(),
            FlowAxis::Vertical => self.vertical(),
        }
    }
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
    if let Ok(window) = runtime_window()
        && !window.0.is_null()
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
            runtime_window().unwrap_or_default(),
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

pub fn silent_mode() -> bool {
    SILENT.load(std::sync::atomic::Ordering::Acquire)
}

fn mark_silent(flag: bool) {
    SILENT.store(flag, std::sync::atomic::Ordering::Release);
}

pub fn run_installer_runtime() -> Result<()> {
    let arguments: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(position) = arguments
        .iter()
        .position(|arg| arg.as_os_str() == std::ffi::OsStr::new(SILENT_FLAG))
    {
        mark_silent(true);
        let mut rest = arguments;
        rest.remove(position);
        return install::run_silent_install(&rest);
    }
    run_runtime(RuntimeMode::Installer)
}

/// The argument that turns the uninstaller into the post-uninstall cleaner.
pub(crate) const CLEANUP_FLAG: &str = "--cleanup";

pub fn run_uninstaller_runtime() -> Result<()> {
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
    if let Some(position) = arguments
        .iter()
        .position(|arg| arg.as_os_str() == std::ffi::OsStr::new(SILENT_FLAG))
    {
        mark_silent(true);
        let mut rest = arguments;
        rest.remove(position);
        return install::run_silent_uninstall(&rest);
    }
    run_runtime(RuntimeMode::Uninstaller)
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
    let _ = std::fs::remove_dir(directory);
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

fn run_runtime(mode: RuntimeMode) -> Result<()> {
    let exe = std::env::current_exe().context("failed to resolve current executable")?;
    let bundle = BundleIndex::read(&exe)?.context("native resource bundle is missing")?;
    run_embedded(bundle, mode)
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

fn run_embedded(bundle: BundleIndex, mode: RuntimeMode) -> Result<()> {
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
    let locale = initial_locale(&files)?;
    let interaction = initial_interaction(&files, mode)?;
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
        window: 0,
        window_size: (0, 0),
        installed_app: None,
        announced_live,
    }))
    .map_err(|_| anyhow::anyhow!("native UI was already initialized"))?;
    run_window(width, height)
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
        let Some(xml) = files.get(layout_path) else {
            continue;
        };
        let document = roxmltree::Document::parse(std::str::from_utf8(xml)?)?;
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
        let dpi = GetDeviceCaps(dc, LOGPIXELSX);
        let _ = ReleaseDC(None, dc);
        u32::try_from(dpi)
            .ok()
            .filter(|value| *value > 0)
            .unwrap_or(BASE_DPI)
    }
}

/// Lays one page of the wizard out into the layers the window paints.
///
/// Everything the page is measured against is handed in rather than read here:
/// the display it is measured for, the language it is read in, and the colours
/// the machine asks for. A render is therefore the same wherever it runs, which
/// is what lets a case state a scheme of its own.
fn load_layout(
    files: &HashMap<String, Vec<u8>>,
    dpi: DpiContext,
    locale: &str,
    open_select: Option<&str>,
    interaction: &InteractionState,
    mode: RuntimeMode,
    contrast: Option<contrast::Palette>,
) -> Result<RuntimeUi> {
    let config: serde_json::Value = serde_json::from_slice(
        files
            .get("installer_config.json")
            .context("installer_config.json missing from native bundle")?,
    )?;
    let layout_path = runtime_layout_path_at(&config, mode, interaction.page_index)?;
    let xml = std::str::from_utf8(
        files
            .get(layout_path)
            .with_context(|| format!("layout missing from native bundle: {layout_path}"))?,
    )?;
    let document = roxmltree::Document::parse(xml)?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("layout has no Page element")?;
    let width = scale_value(int_attribute(page, "width").unwrap_or(720), dpi.scale);
    let height = scale_value(int_attribute(page, "height").unwrap_or(450), dpi.scale);
    let corner_radius = scale_value(int_attribute(page, "border-radius").unwrap_or(0), dpi.scale);
    let mut output = LayoutOutput::default();
    let locales_dir = config["resources"]["locales_dir"]
        .as_str()
        .unwrap_or("locales");
    let locale_path = format!("{locales_dir}/{locale}.json");
    let translations: HashMap<String, String> = serde_json::from_slice(
        files
            .get(&locale_path)
            .with_context(|| format!("locale missing from native bundle: {locale_path}"))?,
    )?;
    let context = LayoutContext {
        dpi,
        files,
        config: &config,
        locale,
        translations: &translations,
        interaction,
        fields: collect_field_states(page, interaction, &config),
        open_select,
        contrast,
    };
    let active_panel = interaction
        .panel_visibility
        .iter()
        .find(|(_, visible)| **visible)
        .and_then(|(id, _)| {
            document
                .descendants()
                .find(|node| node.is_element() && node.attribute("id") == Some(id.as_str()))
        })
        .map(|node| {
            let (left, top) = absolute_position(node, dpi);
            (
                node.range().start,
                LayerRect {
                    left,
                    top,
                    width: scale_value(int_attribute(node, "width").unwrap_or(0), dpi.scale),
                    height: scale_value(int_attribute(node, "height").unwrap_or(0), dpi.scale),
                },
            )
        });

    render_layout_content(
        page,
        width,
        height,
        corner_radius,
        active_panel,
        &context,
        &mut output,
    )?;
    // The ring says which control the keyboard is on. A dialog owns the keyboard
    // while it is open, so it covers the page without a ring behind it.
    if interaction.dialog.is_none() {
        push_focus_ring(&mut output, page, &context)?;
    }
    // The caret and the selection follow the focused field, so they are built
    // here where the font measurement helpers are available.
    let focused_field = interaction
        .focused_text_input
        .as_deref()
        .and_then(|focused| output.text_inputs.iter().find(|field| field.id == focused));
    let caret = focused_field.map(|field| caret_layer(field, interaction.caret_index));
    let caret_rect = focused_field.map(|field| caret_rect(field, interaction.caret_index));
    let selection = match (focused_field, interaction.selection_range()) {
        (Some(field), Some((start, end))) => selection_layers(field, start, end),
        _ => Vec::new(),
    };
    let dialog = render_dialog_overlay(
        files,
        &config,
        dpi,
        &translations,
        interaction,
        width,
        height,
        contrast,
        &mut output,
    )?;
    Ok(RuntimeUi {
        width,
        height,
        corner_radius,
        caption_height: scale_value(64, dpi.scale),
        layers: output.layers,
        texts: output.texts,
        overlay_layers: output.overlay_layers,
        overlay_texts: output.overlay_texts,
        actions: output.actions,
        text_hits: output.text_hits,
        hover_regions: output.hover_regions,
        focus_regions: output.focus_regions,
        live_regions: output.live_regions,
        scroll_views: output.scroll_views,
        text_inputs: output.text_inputs,
        caret,
        caret_rect,
        selection,
        caret_drawn: interaction.caret_visible,
        menu: output.menu,
        close_confirm_message: translations
            .get("close_confirm_message")
            .cloned()
            .unwrap_or_else(|| "Exit the installer?".to_string()),
        dialog_accept_label: translations
            .get("ok")
            .cloned()
            .unwrap_or_else(|| "OK".to_string()),
        dialog_dismiss_label: translations
            .get("cancel")
            .cloned()
            .unwrap_or_else(|| "Cancel".to_string()),
        dialog_yes_label: translations
            .get("yes")
            .cloned()
            .unwrap_or_else(|| "Yes".to_string()),
        dialog_no_label: translations
            .get("no")
            .cloned()
            .unwrap_or_else(|| "No".to_string()),
        dialog,
        product_name: product_name(files),
    })
}

/// Paints one layout into `output`.
///
/// The page fill sits under its background image, so a layout can paint a base
/// colour and still lay artwork over it. Both a wizard page and a dialog use
/// this, which is what keeps a dialog looking like the page it covers.
// The parameter list mirrors the layout being rendered rather than a struct
// that would be rebuilt at every call site.
#[allow(clippy::too_many_arguments)]
fn render_layout_content(
    page: roxmltree::Node<'_, '_>,
    width: i32,
    height: i32,
    corner_radius: i32,
    active_panel: Option<(usize, LayerRect)>,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let files = context.files;
    let dpi = context.dpi;
    if let Some(background) = page.attribute("background") {
        let background = context.colour(contrast::Role::Surface, background);
        push_solid_layer(
            &mut output.layers,
            LayerRect {
                left: 0,
                top: 0,
                width,
                height,
            },
            &background,
            corner_radius,
        )?;
    }
    if let Some(path) = page.attribute("background-image") {
        // The artwork keeps the colours it was drawn with: a picture is not a
        // colour the scheme has a name for, so what a page lays over its fill
        // stays as the project painted it.
        push_layer(
            files,
            &mut output.layers,
            path,
            LayerRect {
                left: 0,
                top: 0,
                width,
                height,
            },
            dpi.use_2x,
            255,
        )?;
    }
    push_node_border(
        page,
        LayerRect {
            left: 0,
            top: 0,
            width,
            height,
        },
        context,
        &mut output.layers,
    )?;
    for node in page.descendants().filter(|node| node.is_element()) {
        if is_hidden(node, context.interaction) || is_inside_render_container(node) {
            continue;
        }
        let (left, top) = absolute_position(node, dpi);
        let layer_width = size_attribute(node, "width", width, context).unwrap_or(0);
        let layer_height = size_attribute(node, "height", height, context).unwrap_or(0);
        let own_left = scale_value(int_attribute(node, "left").unwrap_or(0), dpi.scale);
        let own_top = scale_value(int_attribute(node, "top").unwrap_or(0), dpi.scale);
        let rect = LayerRect {
            left: anchored_left(node, left - own_left, layer_width, width, context),
            top: anchored_top(node, top - own_top, layer_height, height, context),
            width: layer_width,
            height: layer_height,
        };
        if active_panel.is_some_and(|(panel_order, panel_rect)| {
            node.range().start < panel_order && rects_intersect(rect, panel_rect)
        }) {
            continue;
        }
        // Buttons, selects, and any element that declares an `action` respond to
        // clicks, so a project can make an icon or a label clickable that way.
        if (node.has_tag_name("Button")
            || node.has_tag_name("Select")
            || node.attribute("action").is_some())
            && layer_width > 0
            && layer_height > 0
        {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
        }
        if node.has_tag_name("ProgressBar") && layer_width > 0 && layer_height > 0 {
            render_progress_bar(node, rect, context, output)?;
            continue;
        }
        // Containers own their subtree. `is_inside_render_container` already
        // skipped their children, so drawing here cannot double-place them.
        if let Some(axis) = flow_axis(node).filter(|_| layer_width > 0 && layer_height > 0) {
            render_flow(node, rect, axis, context, output)?;
            continue;
        }
        let has_layer = layer_width > 0 && layer_height > 0;
        // A checkbox draws its state image, its click region, and text placed
        // beside that image, so it is not part of the plain text pass.
        if has_layer && !node.has_tag_name("Checkbox") && !node.has_tag_name("RadioButton") {
            push_node_text(node, rect, context, output);
            push_text_input(node, rect, context, output);
        }
        if node.has_tag_name("Select") && has_layer {
            render_select(node, rect, context, output)?;
        }
        match node.tag_name().name() {
            "Image" | "Icon" if has_layer => {
                if let Some(source) = node.attribute("src") {
                    push_styled_layer(
                        files,
                        &mut output.layers,
                        ImageStyle::plain(source),
                        rect,
                        dpi,
                    )?;
                }
            }
            "Button" if has_layer => {
                if let Some(style) =
                    button_image(node, context.interaction, &context.fields).map(parse_image_style)
                {
                    push_styled_layer(files, &mut output.layers, style, rect, dpi)?;
                }
                if node.attribute("normal-image").is_none() {
                    push_node_border(node, rect, context, &mut output.layers)?;
                }
            }
            "Checkbox" | "RadioButton" if has_layer => {
                render_toggle(node, rect, context, output)?;
            }
            "Box" | "Divider" if has_layer => {
                render_box_contents(node, rect, context, output)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Draws the open dialog over the page and reports the controls it added.
///
/// The dialog is a project layout like any page, which is what lets a product
/// skin its own questions instead of showing a system message box. It is centred
/// in the page, and its controls are kept apart from the page's own so a click
/// while it is open cannot reach a button it is covering.
///
/// Returns `None` when no dialog is open, or when the project declares no dialog
/// layout, in which case the page is drawn on its own.
#[allow(clippy::too_many_arguments)]
fn render_dialog_overlay(
    files: &HashMap<String, Vec<u8>>,
    config: &serde_json::Value,
    dpi: DpiContext,
    translations: &HashMap<String, String>,
    interaction: &InteractionState,
    page_width: i32,
    page_height: i32,
    contrast: Option<contrast::Palette>,
    output: &mut LayoutOutput,
) -> Result<Option<DialogUi>> {
    if interaction.dialog.is_none() {
        return Ok(None);
    }
    let path = config["ui"]["dialog_layout"]
        .as_str()
        .unwrap_or(DEFAULT_DIALOG_LAYOUT);
    let Some(bytes) = files.get(path) else {
        // A project that declares no dialog layout keeps working: a close
        // question then closes without asking, as it did before the wizard
        // asked at all.
        return Ok(None);
    };
    let xml = std::str::from_utf8(bytes)?;
    let document = roxmltree::Document::parse(xml)
        .with_context(|| format!("invalid dialog layout: {path}"))?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .with_context(|| format!("dialog layout has no Page element: {path}"))?;
    let dialog_width = scale_value(int_attribute(page, "width").unwrap_or(400), dpi.scale);
    let declared_height = scale_value(int_attribute(page, "height").unwrap_or(230), dpi.scale);
    let corner_radius = scale_value(
        int_attribute(page, "border-radius").unwrap_or(16),
        dpi.scale,
    );

    let context = LayoutContext {
        dpi,
        files,
        config,
        locale: "",
        translations,
        interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast,
    };
    // The declared height is a minimum: the question comes from the product's
    // own translations, so a longer sentence needs a taller card rather than a
    // row of buttons pushed out through the bottom of one.
    let dialog_height = dialog_intrinsic_height(page, declared_height, &context);
    // The dialog is laid out at the origin and then moved to the middle of the
    // page, so its own layout can use the ordinary coordinate system.
    let mut dialog_output = LayoutOutput::default();
    render_layout_content(
        page,
        dialog_width,
        dialog_height,
        corner_radius,
        None,
        &context,
        &mut dialog_output,
    )?;
    translate_layout(
        &mut dialog_output,
        ((page_width - dialog_width) / 2).max(0),
        ((page_height - dialog_height) / 2).max(0),
    );

    // A scrim separates the question from the page behind it, so the page does
    // not look live while the wizard waits for an answer.
    push_solid_layer(
        &mut output.overlay_layers,
        LayerRect {
            left: 0,
            top: 0,
            width: page_width,
            height: page_height,
        },
        DIALOG_SCRIM,
        0,
    )?;
    output.overlay_layers.append(&mut dialog_output.layers);
    output.overlay_texts.append(&mut dialog_output.texts);
    output
        .overlay_layers
        .append(&mut dialog_output.overlay_layers);
    output
        .overlay_texts
        .append(&mut dialog_output.overlay_texts);

    Ok(Some(DialogUi {
        actions: dialog_output.actions,
        text_hits: dialog_output.text_hits,
        hover_regions: dialog_output.hover_regions,
    }))
}

/// Moves every region of a layout by `(left, top)`.
///
/// A dialog is authored on its own and then placed in the middle of the page, so
/// its art and its hit regions have to move together or the two disagree.
fn translate_layout(output: &mut LayoutOutput, left: i32, top: i32) {
    for layer in output
        .layers
        .iter_mut()
        .chain(output.overlay_layers.iter_mut())
    {
        layer.left += left;
        layer.top += top;
    }
    for text in output
        .texts
        .iter_mut()
        .chain(output.overlay_texts.iter_mut())
    {
        text.left += left;
        text.top += top;
    }
    for region in output.actions.iter_mut() {
        region.left += left;
        region.right += left;
        region.top += top;
        region.bottom += top;
    }
    for hit in output.text_hits.iter_mut() {
        hit.left += left;
        hit.right += left;
        hit.top += top;
        hit.bottom += top;
    }
    for region in output.hover_regions.iter_mut() {
        region.left += left;
        region.right += left;
        region.top += top;
        region.bottom += top;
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

/// The layout of the page at `index`, falling back to the first page so an
/// out-of-range index can never blank the window.
fn runtime_layout_path_at(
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

fn is_hidden(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    if !node_is_visible(node, interaction) {
        return true;
    }
    let mut ancestor = node.parent();
    while let Some(current) = ancestor {
        if !node_is_visible(current, interaction) {
            return true;
        }
        ancestor = current.parent();
    }
    false
}

fn absolute_position(node: roxmltree::Node<'_, '_>, dpi: DpiContext) -> (i32, i32) {
    let mut left = int_attribute(node, "left").unwrap_or(0);
    let mut top = int_attribute(node, "top").unwrap_or(0);
    let mut ancestor = node.parent();
    while let Some(current) = ancestor {
        if current.has_tag_name("Page") {
            break;
        }
        if current.attribute("position") == Some("absolute") {
            left += int_attribute(current, "left").unwrap_or(0);
            top += int_attribute(current, "top").unwrap_or(0);
        }
        ancestor = current.parent();
    }
    (scale_value(left, dpi.scale), scale_value(top, dpi.scale))
}

fn rects_intersect(left: LayerRect, right: LayerRect) -> bool {
    left.left < right.left + right.width
        && left.left + left.width > right.left
        && left.top < right.top + right.height
        && left.top + left.height > right.top
}

fn node_is_visible(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    if let Some((panel, visible)) = node.attribute("action").and_then(parse_panel_action) {
        let expanded = interaction
            .panel_visibility
            .get(panel)
            .copied()
            .unwrap_or(false);
        return if visible { !expanded } else { expanded };
    }
    if let Some(visible) = node
        .attribute("id")
        .and_then(|id| interaction.panel_visibility.get(id))
    {
        return *visible;
    }
    // A dialog layout serves both a notice and a question, so a control says
    // which kind of dialog it belongs to instead of hard-coding `visible`.
    if let Some(role) = node.attribute("visible-with") {
        return interaction
            .dialog
            .as_ref()
            .is_some_and(|dialog| match role {
                "dismiss" => dialog.offers_dismiss(),
                _ => true,
            });
    }
    node.attribute("visible") != Some("false")
}

/// Positions a node along the horizontal axis.
///
/// `left` measures from the near edge, `right` from the far one, and `inset`
/// is the shorthand that sets all four edges. Either edge can also be given on
/// its own, as `inset-left` or `inset-right`, which measures the same way as
/// the edge attribute it names. A near edge wins when both are declared,
/// because a declared width already fixes the extent.
fn anchored_left(
    node: roxmltree::Node<'_, '_>,
    base: i32,
    size: i32,
    parent_width: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    if let Some(left) = int_attribute(node, "left") {
        return base + scale_value(left, context.dpi.scale);
    }
    let inset = insets_for_node(node, "inset", context);
    if let Some(left) = int_attribute(node, "inset-left") {
        return base + scale_value(left, context.dpi.scale);
    }
    if let Some(right) = int_attribute(node, "right") {
        return base + parent_width - scale_value(right, context.dpi.scale) - size;
    }
    if let Some(right) = int_attribute(node, "inset-right") {
        return base + parent_width - scale_value(right, context.dpi.scale) - size;
    }
    if node.attribute("inset").is_some() {
        return base + inset.left;
    }
    base
}

/// Vertical counterpart of [`anchored_left`].
fn anchored_top(
    node: roxmltree::Node<'_, '_>,
    base: i32,
    size: i32,
    parent_height: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    if let Some(top) = int_attribute(node, "top") {
        return base + scale_value(top, context.dpi.scale);
    }
    let inset = insets_for_node(node, "inset", context);
    if let Some(top) = int_attribute(node, "inset-top") {
        return base + scale_value(top, context.dpi.scale);
    }
    if let Some(bottom) = int_attribute(node, "bottom") {
        return base + parent_height - scale_value(bottom, context.dpi.scale) - size;
    }
    if let Some(bottom) = int_attribute(node, "inset-bottom") {
        return base + parent_height - scale_value(bottom, context.dpi.scale) - size;
    }
    if node.attribute("inset").is_some() {
        return base + inset.top;
    }
    base
}

/// Resolves `[label](target)` markup to a URL the shell can open.
///
/// A target that is already a URL or an absolute path is used as is. A bare
/// name such as `agreement` is looked up in the project's `links` table, which
/// keeps the localizable text free of raw URLs. The historical `agreement` and
/// `policy` names map onto the reference project's keys.
fn resolve_link_target(target: &str, context: &LayoutContext<'_>) -> Option<String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") || trimmed.starts_with("mailto:") {
        return Some(trimmed.to_string());
    }
    config_link(trimmed, context.config).or_else(|| {
        let fallback = match trimmed {
            "agreement" => "terms_of_service",
            "policy" => "privacy_policy",
            _ => return None,
        };
        config_link(fallback, context.config)
    })
}

fn config_link(key: &str, config: &serde_json::Value) -> Option<String> {
    config["links"]
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

/// The TextInput a `pick_directory` control edits.
///
/// A control may name its target, otherwise the layout's first writable
/// TextInput is used, because a page normally has exactly one path field.
fn pick_directory_target(
    node: roxmltree::Node<'_, '_>,
    interaction: &InteractionState,
) -> Option<String> {
    if let Some(id) = node.attribute("target") {
        return Some(id.to_string());
    }
    let document = node.document();
    document
        .descendants()
        .filter(|candidate| candidate.has_tag_name("TextInput"))
        .find(|candidate| candidate.attribute("readonly") != Some("true"))
        .or_else(|| {
            document
                .descendants()
                .find(|candidate| candidate.has_tag_name("TextInput"))
        })
        .and_then(|candidate| candidate.attribute("id").map(str::to_string))
        .or_else(|| interaction.text_input_values.keys().next().cloned())
}

fn parse_panel_action(action: &str) -> Option<(&str, bool)> {
    let value = action.strip_prefix("toggle_panel:")?;
    let (id, mode) = value.rsplit_once(':')?;
    match mode {
        "show" => Some((id, true)),
        "hide" => Some((id, false)),
        _ => None,
    }
}

/// Whether a container positions its own children. The page-level pass walks a
/// flat node list, so anything below such a container must be skipped there.
fn renders_own_children(node: roxmltree::Node<'_, '_>) -> bool {
    node.has_tag_name("HBox")
        || node.has_tag_name("VBox")
        || node.has_tag_name("Content")
        || node.has_tag_name("Box")
}

fn is_inside_render_container(node: roxmltree::Node<'_, '_>) -> bool {
    let mut ancestor = node.parent();
    while let Some(current) = ancestor {
        if renders_own_children(current) {
            return true;
        }
        ancestor = current.parent();
    }
    false
}

fn push_action(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    actions: &mut Vec<ActionRegion>,
    focus_regions: &mut Vec<FocusRegion>,
    context: &LayoutContext<'_>,
) {
    let interaction = context.interaction;
    // A button the page is holding back is still drawn on the page, so it is
    // recorded with the controls around it and marked as one that cannot be used
    // yet: a user who cannot see the page has to be able to hear that the button
    // is there and that it is waiting for something. What it would do is not
    // recorded, because a page that takes a click the button will not answer is
    // a page that lies about itself, and the keyboard has no business landing on
    // it either.
    let enabled =
        !node.has_tag_name("Button") || button_enabled(node, interaction, &context.fields);
    let action = if node.has_tag_name("Checkbox") {
        node.attribute("id").map(|id| WindowAction::ToggleCheckbox {
            id: id.to_string(),
            checked: checkbox_checked(node, interaction),
        })
    } else if node.has_tag_name("RadioButton") {
        // A radio answers for its group: `group` names the choice, and
        // `value` is the row this button stands for.
        node.attribute("group")
            .zip(node.attribute("value"))
            .map(|(group, value)| WindowAction::ChooseOption {
                id: group.to_string(),
                value: value.to_string(),
            })
    } else if let Some((id, visible)) = node.attribute("action").and_then(parse_panel_action) {
        Some(WindowAction::SetPanelVisibility {
            id: id.to_string(),
            visible,
        })
    } else {
        match node.attribute("action") {
            Some("minimize") => Some(WindowAction::Minimize),
            Some("close") => Some(WindowAction::Close),
            Some("close_confirm") => Some(WindowAction::CloseConfirm),
            Some("cancel") => Some(WindowAction::Cancel),
            Some("pick_directory") => pick_directory_target(node, interaction)
                .map(|id| WindowAction::PickDirectory { id }),
            // `open_url:` takes either a `links` key or a URL written out in
            // full, so a layout can link somewhere the config does not name.
            Some(action) if action.starts_with("open_url:") => {
                let target = action.trim_start_matches("open_url:");
                resolve_link_target(target, context).map(WindowAction::OpenLink)
            }
            Some("switch_language") => Some(WindowAction::ToggleSelectMenu {
                id: select_id(node),
            }),
            // A project that declares more than one page walks them with
            // these, so a licence page or an options page needs no script.
            Some("next") => Some(WindowAction::NextPage),
            Some("back") => Some(WindowAction::PreviousPage),
            // Dialog buttons belong to a dialog layout, so they only ever appear
            // while that dialog is open.
            Some("dialog_ok") => Some(WindowAction::DialogOk),
            Some("dialog_cancel") => Some(WindowAction::DialogCancel),
            Some("install") => Some(WindowAction::Install),
            Some("uninstall") => Some(WindowAction::Uninstall),
            Some("launch_app") => Some(WindowAction::LaunchApp),
            // The finish page closes the wizard; `finish` is that same action
            // under the name the example layouts use.
            Some("finish") => Some(WindowAction::Close),
            // A select that declares no action is still a select: the options
            // it lists are a choice the page offers.
            None if node.has_tag_name("Select") => Some(WindowAction::ToggleSelectMenu {
                id: select_id(node),
            }),
            _ => None,
        }
    };
    if let Some(action) = action {
        let left = rect.left;
        let top = rect.top;
        let right = rect.left + rect.width;
        let bottom = rect.top + rect.height;
        // What carries an action is what the keyboard can land on, and it is
        // recorded here because this is where the layout knows both the control
        // and where it put it -- in the order the page itself is walked.
        if let Some(id) = node.attribute("id") {
            focus_regions.push(FocusRegion {
                id: id.to_string(),
                kind: control_kind(node, &action),
                name: control_name(node, context),
                action: Some(action.clone()),
                enabled,
                left,
                top,
                right,
                bottom,
            });
        }
        // Only a control the page is offering takes a click or a hover: one it
        // is holding back is on the page to be described, not to be used.
        if enabled {
            actions.push(ActionRegion {
                action,
                left,
                top,
                right,
                bottom,
            });
        }
    }
}

/// What a control on a page is, as the layout's own tags describe it.
fn control_kind(node: roxmltree::Node<'_, '_>, action: &WindowAction) -> ControlKind {
    if node.has_tag_name("Checkbox") {
        ControlKind::Checkbox
    } else if node.has_tag_name("RadioButton") {
        ControlKind::Radio
    } else if matches!(action, WindowAction::ToggleSelectMenu { .. }) {
        // `switch_language` opens a select's menu, so it names a select too.
        ControlKind::Select
    } else if matches!(action, WindowAction::OpenLink(_)) {
        ControlKind::Link
    } else {
        ControlKind::Button
    }
}

/// The words a control draws, which is what a screen reader calls it.
///
/// A control whose label is artwork, or drawn somewhere else on the page, has no
/// words of its own to be read: `accessible-name` is what it is called then. It
/// wins over the words whenever it is there, because a button that declares both
/// has said which of them a client should hear.
fn control_name(node: roxmltree::Node<'_, '_>, context: &LayoutContext<'_>) -> String {
    if let Some(declared) = node.attribute("accessible-name") {
        return resolve_text(declared, context.translations);
    }
    if node.has_tag_name("TextInput") {
        // A field's words are its value, and the bridge reads that as the
        // value: its name is a label beside it, which is found where it sits.
        return String::new();
    }
    if let Some((text, _)) = text_for_node(node, context.translations) {
        // A layout writes a link as `[words](target)`, and the page draws the
        // words: a client is told those, not the markup around them.
        return visible_text(&text);
    }
    if node.has_tag_name("Select") {
        // A select draws the option it shows rather than words of its own.
        return select_text(node, context).unwrap_or_default();
    }
    String::new()
}

/// Whether a text field holds a value the project accepts, and what to say
/// when it does not.
#[derive(Clone)]
struct FieldState {
    /// True while the value breaks none of the rules the field declares.
    valid: bool,
    /// The locale key of the rule the value breaks first, as the layout wrote
    /// it (`@key`), so the label showing the hint can look it up.
    message: Option<String>,
}

/// Reads the rules every text field on the page declares, against the value it
/// holds right now.
///
/// The rules live in the layout and the value in the interaction, so this runs
/// once per render: a keystroke rebuilds the page, and a button that waits for
/// the field sees the value it was waiting for.
fn collect_field_states(
    page: roxmltree::Node<'_, '_>,
    interaction: &InteractionState,
    config: &serde_json::Value,
) -> HashMap<String, FieldState> {
    page.descendants()
        .filter(|node| node.has_tag_name("TextInput"))
        .filter_map(|node| {
            let id = node.attribute("id")?;
            let value = text_input_value(node, interaction, config).unwrap_or_default();
            Some((id.to_string(), field_state(node, &value)))
        })
        .collect()
}

/// Checks one field's value against the rules its attributes declare.
///
/// A field that declares nothing is always valid. So is an optional field that
/// is empty: `min-length` and `pattern` speak about a value the user chose to
/// give, and `required` is how a project asks for one at all.
fn field_state(node: roxmltree::Node<'_, '_>, value: &str) -> FieldState {
    let required = node
        .attribute("required")
        .is_some_and(|flag| flag != "false");
    let characters = value.chars().count();
    let broken = if value.is_empty() {
        required.then_some("required-message")
    } else if node
        .attribute("min-length")
        .and_then(|minimum| minimum.parse().ok())
        .is_some_and(|minimum| characters < minimum)
    {
        Some("min-length-message")
    } else if node
        .attribute("max-length")
        .and_then(|maximum| maximum.parse().ok())
        .is_some_and(|maximum| characters > maximum)
    {
        Some("max-length-message")
    } else if node
        .attribute("pattern")
        .is_some_and(|mask| !mask_matches(mask, value))
    {
        Some("pattern-message")
    } else {
        None
    };
    FieldState {
        valid: broken.is_none(),
        message: broken
            .and_then(|attribute| node.attribute(attribute))
            .map(str::to_string),
    }
}

/// Whether a value fits a mask, character by character.
///
/// The mask is not a regular expression: `*` stands for any run of characters,
/// including none, `?` for exactly one, and every other character for itself.
/// The whole value has to match, so `?.exe` accepts a two-character name with
/// that extension and nothing else.
fn mask_matches(mask: &str, value: &str) -> bool {
    let mask: Vec<char> = mask.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let (mut m, mut v) = (0usize, 0usize);
    // Where the last `*` stood and how much of the value it had swallowed, so
    // a mismatch hands it one more character instead of starting over.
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

fn button_enabled(
    node: roxmltree::Node<'_, '_>,
    interaction: &InteractionState,
    fields: &HashMap<String, FieldState>,
) -> bool {
    if node.attribute("enabled") == Some("false") {
        return false;
    }
    if let Some(condition) = node.attribute("enabled-when") {
        return evaluate_ui_condition(condition, interaction, fields);
    }
    true
}

fn evaluate_ui_condition(
    condition: &str,
    interaction: &InteractionState,
    fields: &HashMap<String, FieldState>,
) -> bool {
    // A control may wait for more than one thing: the conditions are listed one
    // after another, separated by commas, and every one of them has to hold. A
    // stray comma leaves an empty condition behind, which holds the control
    // back rather than passing for a rule that was met.
    condition
        .split(',')
        .all(|part| condition_holds(part.trim(), interaction, fields))
}

/// Whether one `id:state` condition holds.
fn condition_holds(
    condition: &str,
    interaction: &InteractionState,
    fields: &HashMap<String, FieldState>,
) -> bool {
    let Some((id, expected)) = condition.rsplit_once(':') else {
        return false;
    };
    // A field the page does not declare is one nothing keeps valid, so it is
    // invalid rather than valid: a condition naming the wrong control holds the
    // button back instead of letting a click through, as it does for the other
    // states above.
    let field_valid = fields.get(id).is_some_and(|field| field.valid);
    // A select and a radio group are named by the value that has to hold,
    // which is read before the fixed states below: those name what a checkbox
    // or a panel answers, and a choice that matches none of them falls through
    // to them as it always has.
    if interaction
        .choices
        .get(id)
        .is_some_and(|chosen| chosen == expected)
    {
        return true;
    }
    match expected {
        "checked" => interaction
            .checkbox_states
            .get(id)
            .copied()
            .unwrap_or(false),
        "unchecked" => !interaction
            .checkbox_states
            .get(id)
            .copied()
            .unwrap_or(false),
        "visible" => interaction
            .panel_visibility
            .get(id)
            .copied()
            .unwrap_or(false),
        "hidden" => !interaction
            .panel_visibility
            .get(id)
            .copied()
            .unwrap_or(false),
        "valid" => field_valid,
        "invalid" => !field_valid,
        _ => false,
    }
}

fn button_image<'a>(
    node: roxmltree::Node<'a, 'a>,
    interaction: &InteractionState,
    fields: &HashMap<String, FieldState>,
) -> Option<&'a str> {
    let enabled = button_enabled(node, interaction, fields);
    let id = node.attribute("id");
    let attribute = if !enabled {
        "disabled-image"
    } else if id.is_some_and(|id| interaction.pressed_control.as_deref() == Some(id)) {
        "pressed-image"
    } else if id.is_some_and(|id| interaction.hovered_control.as_deref() == Some(id)) {
        "hover-image"
    } else {
        "normal-image"
    };
    node.attribute(attribute)
        .or_else(|| node.attribute("normal-image"))
}

fn push_hover_region(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    regions: &mut Vec<HoverRegion>,
) {
    if !node.has_tag_name("Button") || !button_enabled(node, context.interaction, &context.fields) {
        return;
    }
    let Some(id) = node.attribute("id") else {
        return;
    };
    if node.attribute("hover-image").is_none() && node.attribute("pressed-image").is_none() {
        return;
    }
    regions.push(HoverRegion {
        id: id.to_string(),
        left: rect.left,
        top: rect.top,
        right: rect.left + rect.width,
        bottom: rect.top + rect.height,
    });
}

fn checkbox_checked(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    node.attribute("id")
        .and_then(|id| interaction.checkbox_states.get(id))
        .copied()
        .unwrap_or_else(|| node.attribute("checked") == Some("true"))
}

/// Whether a radio button is the one its group holds.
///
/// A radio answers for its group rather than for itself: the layout may mark
/// one `checked="true"` as the default, and the first click replaces that for
/// the whole group.
fn radio_checked(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    let (Some(group), Some(value)) = (node.attribute("group"), node.attribute("value")) else {
        return false;
    };
    match interaction.choices.get(group) {
        Some(chosen) => chosen == value,
        None => node.attribute("checked") == Some("true"),
    }
}

/// Whether a toggle control is on: a checkbox answers for itself, a radio
/// button for the value its group holds.
fn toggle_checked(node: roxmltree::Node<'_, '_>, interaction: &InteractionState) -> bool {
    if node.has_tag_name("RadioButton") {
        radio_checked(node, interaction)
    } else {
        checkbox_checked(node, interaction)
    }
}

/// Name of the control whose menu is open.
///
/// A `switch_language` select may be written without an id, and its menu still
/// has to be told apart from a project's own, so the language control has a
/// name of its own.
const LANGUAGE_SELECT: &str = "@language";

fn select_id(node: roxmltree::Node<'_, '_>) -> String {
    node.attribute("id").unwrap_or(LANGUAGE_SELECT).to_string()
}

/// Whether a select's rows are the languages the project ships.
fn select_language_menu(node: roxmltree::Node<'_, '_>) -> bool {
    node.attribute("action") == Some("switch_language")
}

/// Draws a select: its own background, outline and arrow, and the menu of
/// options it offers while that menu is open.
///
/// The language control and a project's own select share this code and differ
/// in two places: what a row is worth -- a locale to switch to, or a value to
/// record -- and which row counts as the one in use.
fn render_select(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let id = select_id(node);
    let language = select_language_menu(node);
    let menu_open = context.open_select == Some(id.as_str());
    // Background first, then the outline, so the ring sits on top of the fill
    // and grows inwards from the control edge.
    let radius = scale_value(
        int_attribute(node, "border-radius").unwrap_or(0),
        context.dpi.scale,
    );
    if let Some(background) = node.attribute("background") {
        let background = context.colour(contrast::Role::Control, background);
        push_solid_layer(&mut output.layers, rect, &background, radius)?;
    }
    push_node_border(node, rect, context, &mut output.layers)?;
    let arrow_source = if menu_open {
        node.attribute("dropdown-open-image")
            .or_else(|| node.attribute("dropdown-image"))
    } else {
        node.attribute("dropdown-image")
    };
    if let Some(source) = arrow_source {
        let width = scaled_float_attribute(node, "dropdown-image-width", 8.0, context.dpi);
        let height = scaled_float_attribute(node, "dropdown-image-height", 5.0, context.dpi);
        let right_padding = scale_value(10, context.dpi.scale);
        push_styled_layer(
            context.files,
            &mut output.layers,
            ImageStyle::plain(source),
            LayerRect {
                left: rect.left + rect.width - width - right_padding,
                top: rect.top + (rect.height - height) / 2,
                width,
                height,
            },
            context.dpi,
        )?;
    }
    if !menu_open {
        return Ok(());
    }

    let options: Vec<_> = node
        .children()
        .filter(|child| child.has_tag_name("Option") && !is_hidden(*child, context.interaction))
        .collect();
    let values: Vec<String> = options
        .iter()
        .map(|option| option.attribute("value").unwrap_or_default().to_string())
        .collect();
    // The row the menu marks as in use: the locale the runtime is reading for
    // the language control, and the value the user picked for a project's own.
    let chosen = if language {
        Some(context.locale.to_string())
    } else {
        context.interaction.choices.get(&id).cloned()
    };
    let popup_width = scale_value(
        int_attribute(node, "popup-width")
            .unwrap_or_else(|| (rect.width as f32 / context.dpi.scale).round() as i32),
        context.dpi.scale,
    );
    let row_height = scale_value(
        int_attribute(node, "popup-row-height").unwrap_or(26),
        context.dpi.scale,
    );
    let padding = scale_value(
        int_attribute(node, "popup-padding").unwrap_or(0),
        context.dpi.scale,
    );
    let popup = LayerRect {
        left: rect.left + rect.width - popup_width,
        top: rect.top + rect.height + scale_value(4, context.dpi.scale),
        width: popup_width,
        height: row_height * i32::try_from(options.len()).unwrap_or(0) + padding * 2,
    };
    push_solid_layer(
        &mut output.overlay_layers,
        popup,
        &context.colour(
            contrast::Role::Surface,
            node.attribute("popup-background").unwrap_or("#FF303F4B"),
        ),
        scale_value(4, context.dpi.scale),
    )?;
    for (index, option) in options.into_iter().enumerate() {
        let row = LayerRect {
            left: popup.left + padding,
            top: popup.top + padding + row_height * index as i32,
            width: popup.width - padding * 2,
            height: row_height,
        };
        let value = option.attribute("value").unwrap_or_default();
        let highlighted = context.interaction.highlighted_option == Some(index);
        // A keyboard highlight wins over the current choice, so arrow keys stay
        // visible while they walk past the selected entry.
        //
        // A scheme names one colour for both, so the two are told apart by what
        // they are: the row the keyboard is on is where the user is, and takes
        // the highlight, while the row in use is a state of the control and
        // takes the colour of a control face.
        let (background, role) = if highlighted {
            (
                node.attribute("popup-highlight-background")
                    .or_else(|| node.attribute("popup-selected-background"))
                    .unwrap_or("#FF495A68"),
                contrast::Role::Highlight,
            )
        } else if chosen.as_deref() == Some(value) {
            (
                node.attribute("popup-selected-background")
                    .unwrap_or("#FF42515E"),
                contrast::Role::Control,
            )
        } else {
            ("", contrast::Role::Control)
        };
        if !background.is_empty() {
            let background = context.colour(role, background);
            push_solid_layer(
                &mut output.overlay_layers,
                row,
                &background,
                scale_value(3, context.dpi.scale),
            )?;
        }
        // Text on the row the keyboard is on stands on the highlight, so it
        // takes the colour the scheme keeps for that, or it would be drawn in
        // the background's own colour and disappear into the band.
        let text_role = if highlighted {
            contrast::Role::HighlightText
        } else {
            contrast::Role::Text
        };
        output.overlay_texts.push(TextLayer {
            runs: vec![TextRun {
                text: option
                    .attribute("text")
                    .map(|text| resolve_text(text, context.translations))
                    .unwrap_or_else(|| value.to_string()),
                color: parse_color(
                    &context.colour(text_role, node.attribute("color").unwrap_or("#FFFFFFFF")),
                ),
                link: None,
            }],
            left: row.left + scale_value(10, context.dpi.scale),
            top: row.top,
            width: row.width - scale_value(20, context.dpi.scale),
            height: row.height,
            font_size: scale_value(
                int_attribute(node, "font-size").unwrap_or(12),
                context.dpi.scale,
            )
            .max(1),
            bold: false,
            alignment: TextAlignment::Left,
            wrap: false,
            clip: None,
        });
        let action = if language {
            WindowAction::SelectLanguage(value.to_string())
        } else {
            WindowAction::ChooseOption {
                id: id.clone(),
                value: value.to_string(),
            }
        };
        output.actions.push(ActionRegion {
            action,
            left: row.left,
            top: row.top,
            right: row.left + row.width,
            bottom: row.top + row.height,
        });
    }
    // A menu is drawn over the page rather than inside the control, and Windows
    // draws a line around a list of its own. A layout names no line for a popup,
    // so under a scheme the line is drawn here: without it the menu would sit
    // unseen on a page the scheme paints in the same colour.
    if let Some(palette) = &context.contrast {
        push_border_layer(
            &mut output.overlay_layers,
            popup,
            &palette.colour(contrast::Role::Line),
            scale_value(1, context.dpi.scale),
            scale_value(4, context.dpi.scale),
        )?;
    }
    // What the window needs to walk these rows with the keyboard, kept beside
    // the pixels the menu just drew.
    let chosen_row = chosen
        .as_deref()
        .and_then(|chosen| values.iter().position(|value| value == chosen));
    output.menu = Some(MenuUi {
        select: id,
        language,
        values,
        chosen: chosen_row,
    });
    Ok(())
}

/// Which colour the words of a node belong to.
///
/// A label stands on the page itself, while the words of a button or a select
/// stand on the control's own face, and a scheme is free to name a colour for
/// each: the high contrast themes that ship with Windows draw a button's label
/// in a colour of its own.
fn text_role(node: roxmltree::Node<'_, '_>) -> contrast::Role {
    if node.has_tag_name("Button") || node.has_tag_name("Select") {
        contrast::Role::ControlText
    } else {
        contrast::Role::Text
    }
}

fn push_node_text(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) {
    let Some((text, alignment)) = resolved_text_for_node(node, context) else {
        return;
    };
    let color = parse_color(&context.colour(
        text_role(node),
        node.attribute("color").unwrap_or("#FFFFFFFF"),
    ));
    // A link is the one run of text that has to stand out from the words around
    // it, so it takes the highlight colour the scheme keeps for the one thing
    // the user is meant to pick out.
    let link_color = node
        .attribute("linkcolor")
        .map(|declared| parse_color(&context.colour(contrast::Role::Highlight, declared)));
    output.texts.push(TextLayer {
        runs: parse_text_runs(&text, color, link_color),
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
        font_size: scale_value(
            int_attribute(node, "font-size").unwrap_or(12),
            context.dpi.scale,
        )
        .max(1),
        bold: node.attribute("font-weight") == Some("bold"),
        alignment,
        wrap: node.has_tag_name("Checkbox")
            || node.has_tag_name("RadioButton")
            || node.attribute("wrap") == Some("true"),
        clip: None,
    });
    // Link markup only becomes clickable when the layout asks for a link colour,
    // which is how a project opts a label into clickable text.
    let layer = output.texts.last_mut().expect("text layer was just pushed");
    for run in &mut layer.runs {
        if let Some(target) = run.link.take() {
            run.link = resolve_link_target(&target, context);
        }
    }
    let layer = output.texts.last().expect("text layer was just pushed");
    output.text_hits.extend(unsafe { text_layer_hits(layer) });
    // Words the page binds to something other than itself are what a user who
    // cannot see it has to be told, and they are not controls: nothing about
    // them answers the keyboard. `status` is the line a running task
    // publishes; a hint is the rule a field's value breaks, which the page draws
    // only while it is broken -- `resolved_text_for_node` returns nothing
    // otherwise -- so it appears and disappears with the message.
    let live = match node.attribute("value-source") {
        Some("status") => Some((LiveRegionKind::Status, None)),
        Some(source) => source
            .strip_prefix("field-error:")
            .map(|field| (LiveRegionKind::Hint, Some(field.to_string()))),
        None => None,
    };
    if let Some((kind, field)) = live {
        output.live_regions.push(LiveRegion {
            kind,
            field,
            text,
            left: rect.left,
            top: rect.top,
            right: rect.left + rect.width,
            bottom: rect.top + rect.height,
        });
    }
}

/// Records a writable text field, so a click can put the caret in it.
///
/// A field is recorded even while it holds nothing. An empty field is exactly
/// the one a user has to click into to fill in, and the rules a page declares
/// about the value are what a button waits for; a field that could not be
/// reached until it already had text would never get any.
fn push_text_input(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) {
    if !node.has_tag_name("TextInput") || is_readonly_text_input(node) {
        return;
    }
    let id = node.attribute("id").unwrap_or_default().to_string();
    // A field the user can type into holds a place in the Tab order like any
    // other control. It carries no action, because what a key does there is
    // type: the caret is what answers it.
    if !id.is_empty() {
        output.focus_regions.push(FocusRegion {
            id: id.clone(),
            kind: ControlKind::TextInput,
            // A field's words are a label beside it, which the bridge finds by
            // looking where the field sits; what a field *holds* is its value,
            // not its name, and a screen reader has to hear the two apart.
            name: String::new(),
            action: None,
            // A field the page draws is a field the user can type into, which is
            // what `push_text_input` is called for at all.
            enabled: true,
            left: rect.left,
            top: rect.top,
            right: rect.left + rect.width,
            bottom: rect.top + rect.height,
        });
    }
    output.text_inputs.push(TextInputRegion {
        id,
        text: text_input_value(node, context.interaction, context.config).unwrap_or_default(),
        // What a user types is read on the page like any other words, and the
        // caret is drawn in the same colour so it is never lost in the text.
        color: parse_color(&context.colour(
            contrast::Role::Text,
            node.attribute("color").unwrap_or("#FFFFFFFF"),
        )),
        font_size: scale_value(
            int_attribute(node, "font-size").unwrap_or(12),
            context.dpi.scale,
        )
        .max(1),
        bold: node.attribute("font-weight") == Some("bold"),
        left: rect.left,
        top: rect.top,
        width: rect.width,
        height: rect.height,
        clip: None,
    });
}

/// A `readonly` field shows a value the user cannot type into.
fn is_readonly_text_input(node: roxmltree::Node<'_, '_>) -> bool {
    node.attribute("readonly")
        .is_some_and(|value| value != "false")
}

/// The text a `Select` shows while its menu is closed.
///
/// The language control shows the locale in use; a project's own select shows
/// the value the user picked, or the first option it declares while nobody has
/// picked one. An option the layout gives no `text` reads as its value, which
/// is how a language list written without one still shows.
fn select_text(node: roxmltree::Node<'_, '_>, context: &LayoutContext<'_>) -> Option<String> {
    let id = select_id(node);
    let wanted = if select_language_menu(node) {
        Some(context.locale.to_string())
    } else {
        context.interaction.choices.get(&id).cloned()
    };
    let options: Vec<_> = node
        .children()
        .filter(|child| child.has_tag_name("Option") && !is_hidden(*child, context.interaction))
        .collect();
    let option = wanted
        .as_deref()
        .and_then(|value| {
            options
                .iter()
                .find(|option| option.attribute("value") == Some(value))
                .copied()
        })
        .or_else(|| options.first().copied())?;
    Some(match option.attribute("text") {
        Some(text) => resolve_text(text, context.translations),
        None => option.attribute("value").unwrap_or_default().to_string(),
    })
}

fn resolved_text_for_node(
    node: roxmltree::Node<'_, '_>,
    context: &LayoutContext<'_>,
) -> Option<(String, TextAlignment)> {
    if node.has_tag_name("TextInput") {
        return text_input_value(node, context.interaction, context.config)
            .map(|value| (value, TextAlignment::Left));
    }
    if node.has_tag_name("Select") {
        return select_text(node, context).map(|text| (text, declared_text_alignment(node)));
    }
    // A hint names the field it explains and draws the words of the rule the
    // value breaks first -- nothing at all while the value is acceptable.
    if let Some(id) = node
        .attribute("value-source")
        .and_then(|source| source.strip_prefix("field-error:"))
    {
        let key = context
            .fields
            .get(id)
            .and_then(|field| field.message.clone())?;
        let message = key
            .strip_prefix('@')
            .and_then(|key| context.translations.get(key))
            .cloned()
            .unwrap_or(key);
        return Some((message, declared_text_alignment(node)));
    }
    let (mut text, alignment) = text_for_node(node, context.translations)?;
    if let Some(source) = node.attribute("value-source") {
        // `dialog:...` comes from the dialog that is open. A dialog layout is
        // authored once and used for every question, so its text comes from the
        // dialog rather than from the layout or the locale table.
        if let Some(role) = source.strip_prefix("dialog:") {
            let resolved = context
                .interaction
                .dialog
                .as_ref()
                .and_then(|dialog| match role {
                    "message" => Some(dialog.message.clone()),
                    "accept" => Some(dialog.accept_label.clone()),
                    "dismiss" => Some(dialog.dismiss_label.clone()),
                    _ => None,
                });
            if let Some(resolved) = resolved {
                return Some((resolved, alignment));
            }
            return None;
        }
        // `status` replaces the authored placeholder with what the running task
        // published. A project script names its own steps, so its literal text
        // wins; otherwise the published locale key is looked up.
        if source == "status" {
            let published = context
                .interaction
                .status_text
                .clone()
                .or_else(|| {
                    context
                        .interaction
                        .status_key
                        .as_deref()
                        .and_then(|key| context.translations.get(key))
                        .cloned()
                })
                .unwrap_or(text);
            return Some((published, alignment));
        }
        let value = resolve_value_source(source, node.attribute("value-format"), context)
            .unwrap_or_else(|| "--".to_string());
        text.push_str(&value);
    }
    Some((text, alignment))
}

fn text_input_value(
    node: roxmltree::Node<'_, '_>,
    interaction: &InteractionState,
    config: &serde_json::Value,
) -> Option<String> {
    node.attribute("id")
        .and_then(|id| interaction.text_input_values.get(id))
        .cloned()
        .or_else(|| node.attribute("value").map(str::to_string))
        .or_else(|| {
            node.attribute("value-source")
                .and_then(|source| source.strip_prefix("config:"))
                .and_then(|path| config_value_as_string(config, path))
        })
}

fn resolve_value_source(
    source: &str,
    format: Option<&str>,
    context: &LayoutContext<'_>,
) -> Option<String> {
    let value = if let Some(path) = source.strip_prefix("config:") {
        config_value(context.config, path).cloned()
    } else if let Some(control_id) = source.strip_prefix("disk-free:") {
        let path = context.interaction.text_input_values.get(control_id)?;
        disk_free_bytes(Path::new(path)).map(serde_json::Value::from)
    } else {
        None
    }?;
    match format {
        Some("size-mb") => value
            .as_u64()
            .and_then(|megabytes| megabytes.checked_mul(1024 * 1024))
            .map(format_size_bytes),
        Some("size") => value.as_u64().map(format_size_bytes),
        _ => json_value_as_string(&value),
    }
}

fn config_value<'a>(config: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    path.split('.')
        .try_fold(config, |value, key| value.get(key))
}

fn config_value_as_string(config: &serde_json::Value, path: &str) -> Option<String> {
    config_value(config, path).and_then(json_value_as_string)
}

fn json_value_as_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(value) => Some(value.clone()),
        serde_json::Value::Number(value) => Some(value.to_string()),
        serde_json::Value::Bool(value) => Some(value.to_string()),
        _ => None,
    }
}

fn disk_free_bytes(path: &Path) -> Option<u64> {
    let root = disk_root(path)?;
    query_disk_free_bytes(&root).ok()
}

fn disk_root(path: &Path) -> Option<PathBuf> {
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

fn query_disk_free_bytes(root: &Path) -> windows::core::Result<u64> {
    let directory = HSTRING::from(root.to_string_lossy().as_ref());
    let mut available = 0u64;
    unsafe {
        GetDiskFreeSpaceExW(&directory, Some(&mut available), None, None)?;
    }
    Ok(available)
}

fn format_size_bytes(bytes: u64) -> String {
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

/// The flow direction a container declares. Containers without `layout` are
/// horizontal, matching the first implementation slice.
fn flow_axis(node: roxmltree::Node<'_, '_>) -> Option<FlowAxis> {
    match node.tag_name().name() {
        "HBox" => Some(FlowAxis::Horizontal),
        "VBox" => Some(FlowAxis::Vertical),
        "Content" => match node.attribute("layout") {
            Some("vertical") => Some(FlowAxis::Vertical),
            _ => Some(FlowAxis::Horizontal),
        },
        _ => None,
    }
}

/// Lays out a flow container: padding inset, then children in order along the
/// main axis with flex sizing, gaps, `justify-content` and `align-items`.
/// Width of the scrollbar a scrollable container draws, at 96 DPI.
const SCROLLBAR_WIDTH: i32 = 8;
/// Shortest a scrollbar thumb may get, at 96 DPI, so it stays usable in a list
/// that holds far more than it shows.
const SCROLLBAR_MIN_THUMB: i32 = 24;
/// Colours of a scrollbar's track and of the thumb inside it, which a container
/// may override with `scrollbar-background` and `scrollbar-thumb-background`.
const SCROLLBAR_TRACK_COLOR: &str = "#40FFFFFF";
const SCROLLBAR_THUMB_COLOR: &str = "#A8FFFFFF";
/// How far one wheel notch moves a scrollable container, at 96 DPI.
const SCROLL_STEP: i32 = 48;
/// Wheel delta Windows counts as one notch.
const WHEEL_DELTA: i32 = 120;

/// The id a container scrolls under, when the layout asks it to.
///
/// A container that asks to scroll without an id has no name to keep a position
/// under, so it stays a plain container rather than quietly sharing one
/// position with every other nameless list on the page.
fn scrollable_id(node: roxmltree::Node<'_, '_>) -> Option<String> {
    if !matches!(node.attribute("scrollable"), Some("true" | "yes" | "1")) {
        return None;
    }
    node.attribute("id").map(str::to_string)
}

/// How long each list of drawn output was, so a container can cut what its own
/// children added without touching what was there before them.
#[derive(Clone, Copy)]
struct OutputMarks {
    layers: usize,
    texts: usize,
    overlay_layers: usize,
    overlay_texts: usize,
    actions: usize,
    text_hits: usize,
    text_inputs: usize,
    hover_regions: usize,
}

impl LayoutOutput {
    fn marks(&self) -> OutputMarks {
        OutputMarks {
            layers: self.layers.len(),
            texts: self.texts.len(),
            overlay_layers: self.overlay_layers.len(),
            overlay_texts: self.overlay_texts.len(),
            actions: self.actions.len(),
            text_hits: self.text_hits.len(),
            text_inputs: self.text_inputs.len(),
            hover_regions: self.hover_regions.len(),
        }
    }

    /// Cuts everything drawn since `marks` to `viewport`.
    ///
    /// A container that scrolls shows one window onto its children, so a row it
    /// has moved past its own edge is neither drawn nor clicked: this cut is
    /// what keeps a button scrolled out of sight from answering a click aimed
    /// at the page behind it.
    fn clip_since(&mut self, marks: OutputMarks, viewport: LayerRect) {
        clip_layers(&mut self.layers, marks.layers, viewport);
        clip_layers(&mut self.overlay_layers, marks.overlay_layers, viewport);
        clip_texts(&mut self.texts, marks.texts, viewport);
        clip_texts(&mut self.overlay_texts, marks.overlay_texts, viewport);
        clip_actions(&mut self.actions, marks.actions, viewport);
        clip_hover_regions(&mut self.hover_regions, marks.hover_regions, viewport);
        clip_text_hits(&mut self.text_hits, marks.text_hits, viewport);
        clip_text_inputs(&mut self.text_inputs, marks.text_inputs, viewport);
    }
}

fn clip_layers(layers: &mut Vec<ImageLayer>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(layers.len() - from);
    for mut layer in layers.drain(from..) {
        let rect = LayerRect {
            left: layer.left,
            top: layer.top,
            width: layer.width,
            height: layer.height,
        };
        let Some(cut) = layer.clip.unwrap_or(rect).intersect(viewport) else {
            continue;
        };
        layer.clip = Some(cut);
        kept.push(layer);
    }
    layers.extend(kept);
}

fn clip_texts(texts: &mut Vec<TextLayer>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(texts.len() - from);
    for mut text in texts.drain(from..) {
        let rect = LayerRect {
            left: text.left,
            top: text.top,
            width: text.width,
            height: text.height,
        };
        let Some(cut) = text.clip.unwrap_or(rect).intersect(viewport) else {
            continue;
        };
        text.clip = Some(cut);
        kept.push(text);
    }
    texts.extend(kept);
}

fn clip_actions(actions: &mut Vec<ActionRegion>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(actions.len() - from);
    for region in actions.drain(from..) {
        let rect = LayerRect {
            left: region.left,
            top: region.top,
            width: region.right - region.left,
            height: region.bottom - region.top,
        };
        let Some(cut) = rect.intersect(viewport) else {
            continue;
        };
        kept.push(ActionRegion {
            action: region.action,
            left: cut.left,
            top: cut.top,
            right: cut.right(),
            bottom: cut.bottom(),
        });
    }
    actions.extend(kept);
}

fn clip_hover_regions(regions: &mut Vec<HoverRegion>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(regions.len() - from);
    for region in regions.drain(from..) {
        let rect = LayerRect {
            left: region.left,
            top: region.top,
            width: region.right - region.left,
            height: region.bottom - region.top,
        };
        let Some(cut) = rect.intersect(viewport) else {
            continue;
        };
        kept.push(HoverRegion {
            id: region.id,
            left: cut.left,
            top: cut.top,
            right: cut.right(),
            bottom: cut.bottom(),
        });
    }
    regions.extend(kept);
}

fn clip_text_hits(hits: &mut Vec<TextHit>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(hits.len() - from);
    for hit in hits.drain(from..) {
        let rect = LayerRect {
            left: hit.left,
            top: hit.top,
            width: hit.right - hit.left,
            height: hit.bottom - hit.top,
        };
        let Some(cut) = rect.intersect(viewport) else {
            continue;
        };
        kept.push(TextHit {
            action: hit.action,
            left: cut.left,
            top: cut.top,
            right: cut.right(),
            bottom: cut.bottom(),
        });
    }
    hits.extend(kept);
}

fn clip_text_inputs(fields: &mut Vec<TextInputRegion>, from: usize, viewport: LayerRect) {
    let mut kept = Vec::with_capacity(fields.len() - from);
    for mut field in fields.drain(from..) {
        let rect = LayerRect {
            left: field.left,
            top: field.top,
            width: field.width,
            height: field.height,
        };
        let Some(cut) = field.clip.unwrap_or(rect).intersect(viewport) else {
            continue;
        };
        field.clip = Some(cut);
        kept.push(field);
    }
    fields.extend(kept);
}

/// The strip a scrollable container draws its scrollbar in, at the trailing
/// edge of the view the container shows.
fn scrollbar_track(axis: FlowAxis, viewport: LayerRect, scale: f32) -> LayerRect {
    let width = scale_value(SCROLLBAR_WIDTH, scale);
    match axis {
        FlowAxis::Vertical => LayerRect {
            left: viewport.right() - width,
            top: viewport.top,
            width,
            height: viewport.height,
        },
        FlowAxis::Horizontal => LayerRect {
            left: viewport.left,
            top: viewport.bottom() - width,
            width: viewport.width,
            height: width,
        },
    }
}

/// Where the thumb stands inside its track for a given offset.
///
/// The thumb is as long as the share of the list the view shows, and it travels
/// the rest of the track as the offset covers the rest of the list, so the bar
/// says where the window is rather than how much there is.
fn scrollbar_thumb(
    axis: FlowAxis,
    track: LayerRect,
    viewport_main: i32,
    content: i32,
    offset: i32,
    scale: f32,
) -> LayerRect {
    let track_main = axis.main(track);
    let shortest = scale_value(SCROLLBAR_MIN_THUMB, scale).min(track_main);
    let share = if content > 0 {
        (viewport_main as f32 / content as f32) * track_main as f32
    } else {
        track_main as f32
    };
    let thumb_main = (share.round() as i32).clamp(shortest, track_main);
    let travel = track_main - thumb_main;
    let overflow = (content - viewport_main).max(0);
    let travelled = if overflow > 0 {
        (travel as f32 * offset as f32 / overflow as f32).round() as i32
    } else {
        0
    }
    .clamp(0, travel);
    match axis {
        FlowAxis::Vertical => LayerRect {
            left: track.left,
            top: track.top + travelled,
            width: track.width,
            height: thumb_main,
        },
        FlowAxis::Horizontal => LayerRect {
            left: track.left + travelled,
            top: track.top,
            width: thumb_main,
            height: track.height,
        },
    }
}

/// The two parts of a track a click pages the view through: the part before the
/// thumb moves back, the part after it moves on. Either is absent when the thumb
/// reaches that end.
fn scrollbar_pages(
    axis: FlowAxis,
    track: LayerRect,
    thumb: LayerRect,
) -> (Option<LayerRect>, Option<LayerRect>) {
    let part = |start: i32, end: i32| {
        (end > start).then(|| match axis {
            FlowAxis::Vertical => LayerRect {
                top: start,
                height: end - start,
                ..track
            },
            FlowAxis::Horizontal => LayerRect {
                left: start,
                width: end - start,
                ..track
            },
        })
    };
    match axis {
        FlowAxis::Vertical => (
            part(track.top, thumb.top),
            part(thumb.bottom(), track.bottom()),
        ),
        FlowAxis::Horizontal => (
            part(track.left, thumb.left),
            part(thumb.right(), track.right()),
        ),
    }
}

fn render_flow(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    axis: FlowAxis,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let padding = insets_for_node(node, "padding", context);
    let content = LayerRect {
        left: rect.left + padding.left,
        top: rect.top + padding.top,
        width: (rect.width - padding.horizontal()).max(0),
        height: (rect.height - padding.vertical()).max(0),
    };
    let children: Vec<_> = node
        .children()
        .filter(|child| child.is_element() && !is_hidden(*child, context.interaction))
        .collect();
    if children.is_empty() {
        return Ok(());
    }
    let gap = scale_value(
        int_attribute(node, "item-spacing")
            .or_else(|| int_attribute(node, "gap"))
            .unwrap_or(0),
        context.dpi.scale,
    );
    // The room the container itself has. A container that scrolls lays its
    // children out beside that room rather than inside it, so the two are told
    // apart from here on.
    let room = axis.main(content);
    let items: Vec<_> = children
        .iter()
        .map(|child| flow_item_for_node(*child, axis, room, context))
        .collect();
    let cross_sizes: Vec<i32> = children
        .iter()
        .map(|child| cross_size_for_node(*child, axis, axis.cross(content), context))
        .collect();
    // A container that does not wrap keeps every item on one line, which is what
    // free space is shared across.
    let lines = if wraps(node) {
        wrap_lines(&items, room, gap)
    } else {
        vec![(0..items.len()).collect()]
    };
    let single_line = lines.len() == 1 && !wraps(node);
    // A container that scrolls shows one window onto its children: it lays them
    // out at the size each one claims on its own and lets the run grow past the
    // room it has, which is what there is to scroll through. A wrapping
    // container keeps deciding its own line breaks, so it stays a plain one.
    let scrolling = scrollable_id(node).filter(|_| single_line);
    let available_main = match scrolling {
        Some(_) => {
            items.iter().map(|item| item.basis_size()).sum::<i32>()
                + gap * i32::try_from(items.len().saturating_sub(1)).unwrap_or(0)
        }
        None => room,
    };
    // What each line holds is worked out before anything is drawn, because a
    // container that scrolls has to know how much it holds before it can say how
    // far it is scrolled.
    let planned: Vec<(Vec<usize>, Vec<i32>)> = lines
        .into_iter()
        .map(|line| {
            let line_items: Vec<FlowItem> = line.iter().map(|index| items[*index]).collect();
            let sizes = flow_widths(&line_items, available_main, gap);
            (line, sizes)
        })
        .collect();
    let held = planned
        .iter()
        .map(|(line, sizes)| {
            sizes.iter().sum::<i32>()
                + gap * i32::try_from(line.len().saturating_sub(1)).unwrap_or(0)
        })
        .sum::<i32>();
    // How far down its run the container is scrolled, never past the end of it.
    let scroll = scrolling.map(|id| {
        let offset = context
            .interaction
            .scroll_offsets
            .get(&id)
            .copied()
            .unwrap_or(0)
            .clamp(0, (held - room).max(0));
        (id, offset)
    });
    let marks = output.marks();
    let mut cross_cursor = 0;
    for (line, sizes) in planned {
        let used: i32 = sizes.iter().sum::<i32>()
            + gap * i32::try_from(line.len().saturating_sub(1)).unwrap_or(0);
        // `justify-content` places the whole run inside the leftover space; HBox
        // and Content spell the same idea `horizontal-align`.
        let offset = match main_alignment(node, axis) {
            Some("center") => (available_main - used) / 2,
            Some("end" | "right") => available_main - used,
            _ => 0,
        }
        .max(0);
        // A line of a wrapping container is only as tall as its tallest item, so
        // the next line starts right below it. A container that does not wrap
        // aligns inside its own cross extent, as it always has.
        let line_cross = if single_line {
            axis.cross(content)
        } else {
            line.iter()
                .map(|index| cross_sizes[*index])
                .max()
                .unwrap_or(0)
        };
        let mut cursor = offset;
        for (position, index) in line.iter().enumerate() {
            let child = children[*index];
            let margin = insets_for_node(child, "margin", context);
            let outer_main = sizes[position];
            let main = (outer_main - margin.along(axis)).max(0);
            let cross = cross_sizes[*index];
            // `align-self` overrides the container's `align-items` for one item.
            let cross_offset = match cross_alignment_for_item(child, node, axis) {
                Some("center") => (line_cross - cross) / 2,
                Some("end" | "bottom" | "right") => line_cross - cross,
                _ => 0,
            };
            let placed = axis.place(content, main, cross);
            let placed = axis.shift(placed, cursor + margin_main_start(margin, axis));
            let placed = axis.shift_cross(
                placed,
                cross_cursor + cross_offset.max(0) + margin_cross_start(margin, axis),
            );
            if main > 0 && cross > 0 {
                let placed = match &scroll {
                    Some((_, offset)) => axis.shift(placed, -offset),
                    None => placed,
                };
                render_flow_item(child, placed, context, output)?;
            }
            cursor += outer_main + gap;
        }
        cross_cursor += line_cross + gap;
    }
    if let Some((id, offset)) = scroll {
        // Everything the children drew is cut to the view the container shows,
        // so a row the user scrolled past is neither drawn nor clicked.
        output.clip_since(marks, content);
        // A container may name the colours of its own bar; Windows keeps a
        // colour for a scrollbar's track as well, which is what a scheme names
        // in place of either.
        let track_colour = node
            .attribute("scrollbar-background")
            .unwrap_or(SCROLLBAR_TRACK_COLOR);
        let thumb_colour = node
            .attribute("scrollbar-thumb-background")
            .unwrap_or(SCROLLBAR_THUMB_COLOR);
        let track = (held > room).then(|| scrollbar_track(axis, content, context.dpi.scale));
        let thumb =
            track.map(|track| scrollbar_thumb(axis, track, room, held, offset, context.dpi.scale));
        if let (Some(track), Some(thumb)) = (track, thumb) {
            push_solid_layer(
                &mut output.overlay_layers,
                track,
                &context.colour(contrast::Role::Scrollbar, track_colour),
                scale_value(3, context.dpi.scale),
            )?;
            push_solid_layer(
                &mut output.overlay_layers,
                thumb,
                &context.colour(contrast::Role::Control, thumb_colour),
                scale_value(3, context.dpi.scale),
            )?;
            // A click on the track outside the thumb moves the view by one of
            // its own pages, which is what makes the bar usable without dragging
            // the thumb.
            let (before, after) = scrollbar_pages(axis, track, thumb);
            for (forward, page) in [(false, before), (true, after)] {
                let Some(page) = page else { continue };
                output.actions.push(ActionRegion {
                    action: WindowAction::ScrollPage {
                        id: id.clone(),
                        forward,
                    },
                    left: page.left,
                    top: page.top,
                    right: page.right(),
                    bottom: page.bottom(),
                });
            }
        }
        output.scroll_views.push(ScrollView {
            id,
            axis,
            area: rect,
            viewport: content,
            content: held,
            offset,
        });
    }
    Ok(())
}

/// Whether a container asks its items to move onto another line when they run
/// out of room.
fn wraps(node: roxmltree::Node<'_, '_>) -> bool {
    matches!(
        node.attribute("flex-wrap"),
        Some("true" | "wrap" | "wrap-reverse")
    )
}

/// Splits items into the lines a wrapping container draws them on.
///
/// Items are added while they still fit and the item that no longer does starts
/// the next line, which is the behaviour a row of cards or tags needs. The size
/// used here is the one an item claims before free space is shared out, because
/// that is the room it needs to stay on the current line.
fn wrap_lines(items: &[FlowItem], available_main: i32, gap: i32) -> Vec<Vec<usize>> {
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut used = 0;
    for (index, item) in items.iter().enumerate() {
        let natural = item.basis_size();
        let with_gap = if current.is_empty() {
            natural
        } else {
            used + gap + natural
        };
        if !current.is_empty() && with_gap > available_main {
            lines.push(std::mem::take(&mut current));
            used = natural;
        } else {
            used = with_gap;
        }
        current.push(index);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Main-axis alignment for a container, accepting the spelling each tag uses.
fn main_alignment<'a>(node: roxmltree::Node<'a, '_>, axis: FlowAxis) -> Option<&'a str> {
    match axis {
        FlowAxis::Horizontal => node
            .attribute("justify-content")
            .or_else(|| node.attribute("horizontal-align")),
        FlowAxis::Vertical => node.attribute("justify-content"),
    }
}

/// Cross-axis alignment for one item: its own `align-self` when set, otherwise
/// the container's `align-items`.
fn cross_alignment_for_item<'a>(
    child: roxmltree::Node<'a, '_>,
    container: roxmltree::Node<'a, '_>,
    axis: FlowAxis,
) -> Option<&'a str> {
    child
        .attribute("align-self")
        .or_else(|| cross_alignment(container, axis))
}

/// Cross-axis alignment for a container, accepting the spelling each tag uses.
fn cross_alignment<'a>(node: roxmltree::Node<'a, '_>, axis: FlowAxis) -> Option<&'a str> {
    match axis {
        FlowAxis::Horizontal => node
            .attribute("align-items")
            .or_else(|| node.attribute("vertical-align")),
        FlowAxis::Vertical => node
            .attribute("align-items")
            .or_else(|| node.attribute("horizontal-align")),
    }
}

fn margin_main_start(margin: Insets, axis: FlowAxis) -> i32 {
    match axis {
        FlowAxis::Horizontal => margin.left,
        FlowAxis::Vertical => margin.top,
    }
}

fn margin_cross_start(margin: Insets, axis: FlowAxis) -> i32 {
    match axis {
        FlowAxis::Horizontal => margin.top,
        FlowAxis::Vertical => margin.left,
    }
}

/// The main-axis size an item claims, including its margins. Items without an
/// explicit or intrinsic size rely on `flex-grow`, as `Spacer` does.
fn flow_item_for_node(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    available_main: i32,
    context: &LayoutContext<'_>,
) -> FlowItem {
    let margin = insets_for_node(node, "margin", context);
    let padding = insets_for_node(node, "padding", context);
    let inset = padding.along(axis) + margin.along(axis);
    let explicit = size_attribute(node, main_axis_attribute(axis), available_main, context);
    let intrinsic = intrinsic_size(node, axis, context);
    let flex_grow = float_attribute(node, "flex-grow").unwrap_or(0.0);
    // `flex-basis` is the size an item starts from before free space is shared
    // out, so an item that declares it keeps growing instead of freezing at the
    // basis the way a plain width would.
    let basis = size_attribute(node, "flex-basis", available_main, context);
    let (fixed_width, flex_basis) = match basis {
        Some(basis) => (
            (flex_grow <= 0.0).then(|| basis + inset),
            (basis + inset).max(0),
        ),
        None => (explicit.or(intrinsic).map(|value| value + inset), 0),
    };
    let min_attribute = match axis {
        FlowAxis::Horizontal => "min-width",
        FlowAxis::Vertical => "min-height",
    };
    FlowItem {
        fixed_width,
        flex_grow,
        flex_shrink: float_attribute(node, "flex-shrink").unwrap_or(1.0),
        min_width: size_attribute(node, min_attribute, available_main, context).unwrap_or(0),
        flex_basis,
    }
}

fn main_axis_attribute(axis: FlowAxis) -> &'static str {
    match axis {
        FlowAxis::Horizontal => "width",
        FlowAxis::Vertical => "height",
    }
}

fn cross_axis_attribute(axis: FlowAxis) -> &'static str {
    match axis {
        FlowAxis::Horizontal => "height",
        FlowAxis::Vertical => "width",
    }
}

/// The content size a text control claims when measuring `axis`. Text measures
/// by width horizontally and by its line box vertically.
fn intrinsic_size(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    context: &LayoutContext<'_>,
) -> Option<i32> {
    // A nested container reports the extent its own children need, so an outer
    // flow can size it without the layout declaring a fixed size.
    if renders_own_children(node) {
        return Some(container_intrinsic_size(node, axis, context));
    }
    if !has_intrinsic_text(node) {
        return None;
    }
    match axis {
        FlowAxis::Vertical => Some(text_intrinsic_height(node, context)),
        FlowAxis::Horizontal => resolved_text_for_node(node, context).map(|(text, _)| {
            let font_size = scale_value(
                int_attribute(node, "font-size").unwrap_or(12),
                context.dpi.scale,
            );
            let text_width = measure_layout_text_width(
                &text,
                font_size,
                node.attribute("font-weight") == Some("bold"),
            );
            let image_and_gap = if node.has_tag_name("Checkbox") || node.has_tag_name("RadioButton")
            {
                node.attribute("checked-image")
                    .or_else(|| node.attribute("unchecked-image"))
                    .map(parse_image_style)
                    .and_then(|style| style.destination)
                    .map(|rect| scale_value(rect.left + rect.width + 8, context.dpi.scale))
                    .unwrap_or_else(|| scale_value(20, context.dpi.scale))
            } else {
                0
            };
            let width = text_width + image_and_gap;
            int_attribute(node, "max-width")
                .map(|maximum| width.min(scale_value(maximum, context.dpi.scale)))
                .unwrap_or(width)
        }),
    }
}

/// The height a text control needs: its line box, or the wrapped line count
/// when the layout asks it to wrap inside a declared width.
fn text_intrinsic_height(node: roxmltree::Node<'_, '_>, context: &LayoutContext<'_>) -> i32 {
    let line_height = line_height_for_node(node, context);
    if node.attribute("wrap") != Some("true") {
        return line_height;
    }
    let Some(width) = size_attribute(node, "width", 0, context).filter(|width| *width > 0) else {
        return line_height;
    };
    let Some((text, _)) = resolved_text_for_node(node, context) else {
        return line_height;
    };
    let font_size = scale_value(
        int_attribute(node, "font-size").unwrap_or(12),
        context.dpi.scale,
    );
    let bold = node.attribute("font-weight") == Some("bold");
    let lines = wrapped_line_count(&visible_text(&text), font_size, bold, width);
    line_height * lines
}

/// The extent a container needs for `axis`, measured from its children.
///
/// Along its own flow direction the children add up with their gaps; across it
/// the largest child wins. Padding is added on both sides, which is what lets a
/// nested panel size itself from the controls it holds.
fn container_intrinsic_size(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    context: &LayoutContext<'_>,
) -> i32 {
    let padding = insets_for_node(node, "padding", context);
    (container_intrinsic_content(node, axis, context) + padding.along(axis)).max(0)
}

/// The extent a container's children need along `axis`, without its own padding.
///
/// Keeping the two apart is what lets a container be measured as a child of
/// another container without counting its padding twice.
fn container_intrinsic_content(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    context: &LayoutContext<'_>,
) -> i32 {
    let children: Vec<_> = node
        .children()
        .filter(|child| child.is_element() && !is_hidden(*child, context.interaction))
        .collect();
    if children.is_empty() {
        return 0;
    }
    // The extent the container declares for itself on the axis being measured,
    // which is the base a percentage child resolves against.
    let declared_along_axis =
        size_attribute(node, main_axis_attribute(axis), 0, context).unwrap_or(0);
    if flow_axis(node) == Some(axis) {
        let gap = scale_value(
            int_attribute(node, "item-spacing")
                .or_else(|| int_attribute(node, "gap"))
                .unwrap_or(0),
            context.dpi.scale,
        );
        let items: Vec<FlowItem> = children
            .iter()
            .map(|child| flow_item_for_node(*child, axis, declared_along_axis, context))
            .collect();
        if wraps(node) && declared_along_axis > 0 {
            // A wrapping container is only as wide as its widest line, which is
            // what an outer flow needs to place it.
            wrap_lines(&items, declared_along_axis, gap)
                .iter()
                .map(|line| {
                    let widths: i32 = line.iter().map(|index| items[*index].basis_size()).sum();
                    widths + gap * i32::try_from(line.len().saturating_sub(1)).unwrap_or(0)
                })
                .max()
                .unwrap_or(0)
        } else {
            let widths: i32 = items.iter().map(|item| item.basis_size()).sum();
            widths + gap * i32::try_from(children.len().saturating_sub(1)).unwrap_or(0)
        }
    } else {
        // The container flows across the axis being measured, so its extent on
        // that axis is the largest extent its children ask for along it. Asking
        // for a child's size across the container's flow instead would measure
        // the wrong edge, which is what used to collapse a dialog row.
        children
            .iter()
            .map(|child| outer_extent_along(*child, axis, declared_along_axis, context))
            .max()
            .unwrap_or(0)
    }
}

/// The extent a child claims along `axis`, padding and margin included.
///
/// A child that declares an extent keeps it, a child that does not falls back to
/// the extent its own content needs — a label's line box, a nested container's
/// children — and a child with neither contributes nothing. Nothing here
/// stretches to its container, because the container's extent is exactly what
/// this is measuring.
fn outer_extent_along(
    child: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    base: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    let content = size_attribute(child, main_axis_attribute(axis), base, context).or_else(|| {
        if renders_own_children(child) {
            // A container reports its children, not its own padding, which is
            // added below so it is counted exactly once.
            Some(container_intrinsic_content(child, axis, context))
        } else {
            intrinsic_size(child, axis, context)
        }
    });
    let Some(content) = content else {
        return 0;
    };
    let insets = insets_for_node(child, "padding", context).along(axis)
        + insets_for_node(child, "margin", context).along(axis);
    (content + insets).max(0)
}

/// The height a dialog needs for the content it is about to show.
///
/// A dialog declares a height, but the text it holds is chosen at runtime from
/// the product's translations: a longer question wraps onto another line, and
/// the answers underneath would then be pushed past the card's bottom edge.
/// The declared height is therefore a minimum, and a layout whose content asks
/// for more gets it, so no translation can push a button out of the frame.
///
/// Children that are placed absolutely, or hidden for this question, take no
/// room and are not measured.
fn dialog_intrinsic_height(
    page: roxmltree::Node<'_, '_>,
    declared: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    page.children()
        .filter(|child| {
            child.is_element()
                && !is_hidden(*child, context.interaction)
                && child.attribute("position") != Some("absolute")
        })
        .map(|child| match child.attribute("height") {
            // A child that fills the page would only repeat the page's own
            // extent when asked for its height, so its content is measured
            // instead. That is exactly the case a long question overflows.
            Some(raw) if raw.trim().ends_with('%') => {
                if renders_own_children(child) {
                    container_intrinsic_size(child, FlowAxis::Vertical, context)
                } else {
                    intrinsic_size(child, FlowAxis::Vertical, context).unwrap_or(0)
                }
            }
            _ => outer_extent_along(child, FlowAxis::Vertical, declared, context),
        })
        .max()
        .unwrap_or(0)
        .max(declared)
}

fn has_intrinsic_text(node: roxmltree::Node<'_, '_>) -> bool {
    node.tag_name().name() == "Checkbox"
        || node.tag_name().name() == "RadioButton"
        || node.tag_name().name() == "Label"
        || node.tag_name().name() == "Button"
}

fn line_height_for_node(node: roxmltree::Node<'_, '_>, context: &LayoutContext<'_>) -> i32 {
    let font_size = scale_value(
        int_attribute(node, "font-size").unwrap_or(12),
        context.dpi.scale,
    );
    (font_size as f32 * 1.4).round() as i32
}

/// The cross-axis size of an item: explicit if declared, otherwise its content
/// size, otherwise the container's own extent (the default stretch).
fn cross_size_for_node(
    node: roxmltree::Node<'_, '_>,
    axis: FlowAxis,
    available_cross: i32,
    context: &LayoutContext<'_>,
) -> i32 {
    if let Some(explicit) =
        size_attribute(node, cross_axis_attribute(axis), available_cross, context)
    {
        return explicit;
    }
    if let Some(intrinsic) = intrinsic_size(node, axis.cross_measure(), context) {
        return intrinsic.min(available_cross.max(0));
    }
    available_cross
}

/// Reads an extent that may be a pixel count or a percentage of the parent.
fn size_attribute(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    base: i32,
    context: &LayoutContext<'_>,
) -> Option<i32> {
    let raw = node.attribute(name)?.trim();
    if let Some(percent) = raw.strip_suffix('%') {
        let percent: f32 = percent.trim().parse().ok()?;
        return Some((base as f32 * percent / 100.0).round() as i32);
    }
    let value: i32 = raw.parse().ok()?;
    Some(scale_value(value, context.dpi.scale))
}

/// Parses the one-to-four-value `padding`/`margin` shorthand, in device pixels.
fn insets_for_node(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    context: &LayoutContext<'_>,
) -> Insets {
    let mut insets = Insets::default();
    if let Some(raw) = node.attribute(name) {
        let values: Vec<i32> = raw
            .split_whitespace()
            .filter_map(|value| value.parse::<i32>().ok())
            .map(|value| scale_value(value, context.dpi.scale))
            .collect();
        match values.as_slice() {
            [all] => {
                insets = Insets {
                    left: *all,
                    top: *all,
                    right: *all,
                    bottom: *all,
                }
            }
            [vertical, horizontal] => {
                insets = Insets {
                    left: *horizontal,
                    top: *vertical,
                    right: *horizontal,
                    bottom: *vertical,
                }
            }
            [top, horizontal, bottom] => {
                insets = Insets {
                    left: *horizontal,
                    top: *top,
                    right: *horizontal,
                    bottom: *bottom,
                }
            }
            [top, right, bottom, left] => {
                insets = Insets {
                    left: *left,
                    top: *top,
                    right: *right,
                    bottom: *bottom,
                }
            }
            _ => {}
        }
    }
    // `margin-top` and friends override the shorthand, standing alone the way
    // the example layouts write them.
    if let Some(value) = edge_attribute(node, name, "top", context) {
        insets.top = value;
    }
    if let Some(value) = edge_attribute(node, name, "right", context) {
        insets.right = value;
    }
    if let Some(value) = edge_attribute(node, name, "bottom", context) {
        insets.bottom = value;
    }
    if let Some(value) = edge_attribute(node, name, "left", context) {
        insets.left = value;
    }
    insets
}

fn edge_attribute(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    side: &str,
    context: &LayoutContext<'_>,
) -> Option<i32> {
    let attribute = format!("{name}-{side}");
    int_attribute(node, &attribute).map(|value| scale_value(value, context.dpi.scale))
}

/// Shrinks `rect` by `insets` on each edge.
fn inset_rect(rect: LayerRect, insets: Insets) -> LayerRect {
    LayerRect {
        left: rect.left + insets.left,
        top: rect.top + insets.top,
        width: rect.width - insets.horizontal(),
        height: rect.height - insets.vertical(),
    }
}

/// Draws a checkbox or a radio button: its state image, its click region, and
/// the text the layout places beside that image.
///
/// The flow and the absolute path both need this. A checkbox that was given
/// coordinates used to reach neither the image nor the click region, so it drew
/// as a caption that could not be toggled, which is what the shipped uninstall
/// page's keep-data box had become. A radio button shares the path and differs
/// only in which image its state picks.
fn render_toggle(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    let checked = toggle_checked(node, context.interaction);
    let image = if checked {
        node.attribute("checked-image")
    } else {
        node.attribute("unchecked-image")
    };
    let mut text_left = rect.left;
    if let Some(value) = image {
        let mut style = parse_image_style(value);
        if let Some(destination) = style.destination {
            text_left += scale_value(destination.left + destination.width + 8, context.dpi.scale);
            let logical_control_height = rect.height as f32 / context.dpi.scale;
            style.destination = Some(LayerRect {
                top: ((logical_control_height - destination.height as f32) / 2.0)
                    .round()
                    .max(0.0) as i32,
                ..destination
            });
        }
        push_styled_layer(context.files, &mut output.layers, style, rect, context.dpi)?;
    }
    push_action(
        node,
        rect,
        &mut output.actions,
        &mut output.focus_regions,
        context,
    );
    push_node_text(
        node,
        LayerRect {
            left: text_left,
            top: rect.top,
            width: (rect.left + rect.width - text_left).max(0),
            height: rect.height,
        },
        context,
        output,
    );
    Ok(())
}

fn render_flow_item(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    // A leaf control's own padding insets what it draws, but not its place in
    // the flow, which the parent already accounted for. Containers and `Box`
    // apply their own padding where they lay out their children.
    let rect = if flow_axis(node).is_none() && !node.has_tag_name("Box") {
        let inset = inset_rect(rect, insets_for_node(node, "padding", context));
        if inset.width <= 0 || inset.height <= 0 {
            return Ok(());
        }
        inset
    } else {
        rect
    };
    match node.tag_name().name() {
        "Checkbox" | "RadioButton" => render_toggle(node, rect, context, output)?,
        "Button" => {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
            if let Some(value) = button_image(node, context.interaction, &context.fields) {
                push_styled_layer(
                    context.files,
                    &mut output.layers,
                    parse_image_style(value),
                    rect,
                    context.dpi,
                )?;
            }
            push_node_text(node, rect, context, output);
            if let Some(content) = node.children().find(|child| {
                child.has_tag_name("Content") && !is_hidden(*child, context.interaction)
            }) {
                render_flow(content, rect, FlowAxis::Horizontal, context, output)?;
            }
        }
        "Label" => {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
            push_node_text(node, rect, context, output);
        }
        "Select" => {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
            push_node_text(node, rect, context, output);
            render_select(node, rect, context, output)?;
        }
        "TextInput" => {
            push_node_text(node, rect, context, output);
            push_text_input(node, rect, context, output);
        }
        "ProgressBar" => render_progress_bar(node, rect, context, output)?,
        "Image" | "Icon" => {
            push_action(
                node,
                rect,
                &mut output.actions,
                &mut output.focus_regions,
                context,
            );
            push_hover_region(node, rect, context, &mut output.hover_regions);
            if let Some(source) = node.attribute("src") {
                push_styled_layer(
                    context.files,
                    &mut output.layers,
                    ImageStyle::plain(source),
                    rect,
                    context.dpi,
                )?;
            }
        }
        "Box" | "Divider" => render_box_contents(node, rect, context, output)?,
        _ => {
            if let Some(axis) = flow_axis(node) {
                render_flow(node, rect, axis, context, output)?;
            }
        }
    }
    Ok(())
}

fn render_box_contents(
    node: roxmltree::Node<'_, '_>,
    rect: LayerRect,
    context: &LayoutContext<'_>,
    output: &mut LayoutOutput,
) -> Result<()> {
    if let Some(background) = node.attribute("background") {
        // A box is a surface a page lays a control or a card onto, so it is
        // painted with the colour a scheme keeps for a control face.
        let background = context.colour(contrast::Role::Control, background);
        push_solid_layer(
            &mut output.layers,
            rect,
            &background,
            scale_value(
                int_attribute(node, "border-radius").unwrap_or(0),
                context.dpi.scale,
            ),
        )?;
    }
    push_node_border(node, rect, context, &mut output.layers)?;
    let padding = insets_for_node(node, "padding", context);
    let content = LayerRect {
        left: rect.left + padding.left,
        top: rect.top + padding.top,
        width: (rect.width - padding.horizontal()).max(0),
        height: (rect.height - padding.vertical()).max(0),
    };
    for child in node
        .children()
        .filter(|child| child.is_element() && !is_hidden(*child, context.interaction))
    {
        let width = size_attribute(child, "width", content.width, context).unwrap_or(0);
        let height = size_attribute(child, "height", content.height, context).unwrap_or(0);
        // Children without `position="absolute"` are centered, which is how the
        // example's single-child wrappers declare their content boxes.
        let (left, top) = if child.attribute("position") == Some("absolute") {
            (
                anchored_left(child, content.left, width, content.width, context),
                anchored_top(child, content.top, height, content.height, context),
            )
        } else {
            (
                content.left + (content.width - width) / 2,
                content.top + (content.height - height) / 2,
            )
        };
        if width <= 0 || height <= 0 {
            continue;
        }
        render_flow_item(
            child,
            LayerRect {
                left,
                top,
                width,
                height,
            },
            context,
            output,
        )?;
    }
    Ok(())
}

fn flow_widths(items: &[FlowItem], available_width: i32, gap: i32) -> Vec<i32> {
    let gap_width = gap * i32::try_from(items.len().saturating_sub(1)).unwrap_or(0);
    let fixed_width = items
        .iter()
        .filter_map(|item| item.fixed_width)
        .sum::<i32>();
    let available_for_items = (available_width - gap_width).max(0);
    if fixed_width > available_for_items {
        let overflow = fixed_width - available_for_items;
        let total_capacity = items
            .iter()
            .map(|item| {
                item.fixed_width
                    .map(|width| {
                        ((width - item.min_width).max(0) as f32 * item.flex_shrink.max(0.0)).round()
                            as i32
                    })
                    .unwrap_or(0)
            })
            .sum::<i32>();
        let last_shrinkable = items.iter().rposition(|item| {
            item.fixed_width.is_some_and(|width| width > item.min_width) && item.flex_shrink > 0.0
        });
        let mut reduced = 0;
        return items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let Some(width) = item.fixed_width else {
                    // A flexible item that overflows still keeps the basis it
                    // asked for; it simply gets no share of the free space.
                    return item.flex_basis;
                };
                let capacity = ((width - item.min_width).max(0) as f32 * item.flex_shrink.max(0.0))
                    .round() as i32;
                if capacity == 0 || total_capacity == 0 {
                    return width;
                }
                let reduction = if Some(index) == last_shrinkable {
                    (overflow - reduced).min(capacity)
                } else {
                    ((overflow as f32 * capacity as f32 / total_capacity as f32).round() as i32)
                        .min(capacity)
                        .min(overflow - reduced)
                };
                reduced += reduction;
                width - reduction
            })
            .collect();
    }
    // Basis sizes are reserved before free space is shared, which is what lets
    // `flex-basis` and `flex-grow` work together.
    let basis_total = items
        .iter()
        .filter(|item| item.fixed_width.is_none())
        .map(|item| item.flex_basis)
        .sum::<i32>();
    let remaining = available_for_items - fixed_width - basis_total;
    let total_flex = items
        .iter()
        .filter(|item| item.fixed_width.is_none())
        .map(|item| item.flex_grow.max(0.0))
        .sum::<f32>();
    let last_flexible = items
        .iter()
        .rposition(|item| item.fixed_width.is_none() && item.flex_grow > 0.0);
    let mut distributed = 0;
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            if let Some(width) = item.fixed_width {
                return width;
            }
            if total_flex <= 0.0 || item.flex_grow <= 0.0 {
                return item.flex_basis;
            }
            let share = if Some(index) == last_flexible {
                (remaining - distributed).max(0)
            } else {
                ((remaining as f32 * item.flex_grow / total_flex).round() as i32)
                    .min((remaining - distributed).max(0))
            };
            distributed += share;
            item.flex_basis + share
        })
        .collect()
}

/// Text a node draws from the layout itself.
///
/// A select is not read here: it shows one of its options, and which one
/// depends on what the user has picked, so `select_text` answers for it.
fn text_for_node(
    node: roxmltree::Node<'_, '_>,
    translations: &HashMap<String, String>,
) -> Option<(String, TextAlignment)> {
    let raw = match node.tag_name().name() {
        "Button" | "Checkbox" | "RadioButton" | "Label" => {
            node.attribute("text").or_else(|| node.attribute("value"))?
        }
        _ => return None,
    };
    Some((
        resolve_text(raw, translations),
        declared_text_alignment(node),
    ))
}

/// Text a layout writes, with an `@key` looked up in the locale table.
///
/// A key no language file holds stays as it was written, which is what makes a
/// missing translation visible instead of blank.
fn resolve_text(raw: &str, translations: &HashMap<String, String>) -> String {
    raw.strip_prefix('@')
        .and_then(|key| translations.get(key))
        .cloned()
        .unwrap_or_else(|| raw.to_string())
}

/// The alignment a text element asks for: `textalign` (or `text-align`), with a
/// button centring its own text unless it says otherwise.
fn declared_text_alignment(node: roxmltree::Node<'_, '_>) -> TextAlignment {
    match node
        .attribute("textalign")
        .or_else(|| node.attribute("text-align"))
    {
        Some("center") => TextAlignment::Center,
        Some("right") => TextAlignment::Right,
        _ if node.has_tag_name("Button") => TextAlignment::Center,
        _ => TextAlignment::Left,
    }
}

fn int_attribute(node: roxmltree::Node<'_, '_>, name: &str) -> Option<i32> {
    node.attribute(name)?.parse().ok()
}

fn float_attribute(node: roxmltree::Node<'_, '_>, name: &str) -> Option<f32> {
    node.attribute(name)?.parse().ok()
}

fn scaled_float_attribute(
    node: roxmltree::Node<'_, '_>,
    name: &str,
    default: f32,
    dpi: DpiContext,
) -> i32 {
    (float_attribute(node, name).unwrap_or(default) * dpi.scale).round() as i32
}

fn scale_value(value: i32, scale: f32) -> i32 {
    (value as f32 * scale).round() as i32
}

fn run_window(client_width: i32, client_height: i32) -> Result<()> {
    // Taskbar, Alt+Tab, and any crash dialog show this title, so it is the
    // product name rather than an internal identifier.
    let title = UI
        .get()
        .and_then(|state| state.lock().ok())
        .map(|state| HSTRING::from(state.ui.product_name.clone()))
        .unwrap_or_else(|| HSTRING::from("nano-installer"));
    unsafe {
        // The accessibility object this window hands a screen reader is
        // marshaled by COM, which the thread it is asked on has to have joined.
        // The apartment lives as long as the window and its message loop, which
        // is this whole function, so the reference is never given back.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let module = GetModuleHandleW(None)?;
        let instance = HINSTANCE(module.0);
        let class_name = w!("NanoInstallerNativeRuntime");
        // The builder injects the project icon as RT_GROUP_ICON resource ID 1.
        // Raw stubs remain resource-free when executed on their own.
        let project_icon = LoadIconW(instance, win32_resource_id(1)).unwrap_or_default();
        let window_class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: project_icon,
            hIconSm: project_icon,
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassExW(&window_class) == 0 {
            return Err(windows::core::Error::from_win32().into());
        }
        let style = WS_POPUP;
        // The window is placed once it exists, so it can be centred on the
        // monitor the user is actually looking at and clamped to that monitor's
        // work area. Primary-screen metrics ignore a second display and, on a
        // display scaled past 100%, a layout can measure wider than the desktop,
        // in which case the old arithmetic resolved to the top-left corner.
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name,
            &title,
            style,
            0,
            0,
            client_width,
            client_height,
            None,
            None,
            instance,
            None,
        )?;
        center_window(window);
        let _ = SendMessageW(
            window,
            WM_SETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(project_icon.0 as isize),
        );
        let _ = SendMessageW(
            window,
            WM_SETICON,
            WPARAM(ICON_SMALL as usize),
            LPARAM(project_icon.0 as isize),
        );
        // Worker threads post progress updates back to this window.
        if let Some(state) = UI.get()
            && let Ok(mut state) = state.lock()
        {
            state.window = window.0 as isize;
        }
        let _ = ShowWindow(window, SW_SHOW);
        let _ = UpdateWindow(window);
        if let Some((dpi, suggestion)) = test_dpi_change() {
            // Both axes carry the same factor, which is what Windows reports
            // for every display it drives.
            let packed = ((dpi as usize) << 16) | dpi as usize;
            // Windows delivers this message synchronously, and the rectangle
            // it carries means it has to: a pointer cannot cross a posted
            // message, which Windows rejects outright.
            SendMessageW(
                window,
                WM_DPICHANGED,
                WPARAM(packed),
                LPARAM(suggestion as isize),
            );
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

/// Puts the window in the middle of its monitor, sized to the current page.
///
/// The work area is used rather than the full screen, so the wizard never hides
/// under the taskbar, and the size is clamped to it so a layout that is larger
/// than the desktop stays fully reachable.
///
/// Nothing here reports a failure. A window that cannot be moved keeps the
/// position Windows gave it, which is what the installer did before.
unsafe fn center_window(window: HWND) {
    unsafe {
        let (width, height) = {
            let Some(runtime) = UI.get() else {
                return;
            };
            let Ok(mut state) = runtime.lock() else {
                return;
            };
            let size = (state.ui.width, state.ui.height);
            if size == state.window_size && size.0 > 0 {
                // The page still has the size the window already has, so a window the
                // user moved stays where they put it.
                return;
            }
            state.window_size = size;
            size
        };
        let Some(work) = monitor_work_area(window) else {
            return;
        };
        let (left, top, width, height) = centered_bounds(work, width, height);
        place_window(window, left, top, width, height);
    }
}

/// Moves and resizes the window without touching z-order or focus.
///
/// The rounded region has to be rebuilt with the window: a region outlives the
/// size it was cut for, so a page that grows would keep its old corners.
unsafe fn place_window(window: HWND, left: i32, top: i32, width: i32, height: i32) {
    unsafe {
        let _ = SetWindowPos(
            window,
            HWND_TOP,
            left,
            top,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let radius = UI
            .get()
            .and_then(|state| state.lock().ok())
            .map(|state| state.ui.corner_radius)
            .unwrap_or(0);
        apply_window_shape(window, width, height, radius);
    }
}

/// Cuts the window into its rounded rectangle, or clears the region when the
/// layout asks for square corners.
unsafe fn apply_window_shape(window: HWND, width: i32, height: i32, radius: i32) {
    unsafe {
        let region = if radius > 0 {
            CreateRoundRectRgn(0, 0, width + 1, height + 1, radius * 2, radius * 2)
        } else {
            CreateRectRgn(0, 0, width + 1, height + 1)
        };
        if !region.is_invalid() {
            // The window owns the region from here, so it must not be deleted.
            let _ = SetWindowRgn(window, region, true);
        }
    }
}

/// Re-measures the current page for a display with a different scaling factor.
///
/// Windows sends the new DPI and a rectangle it suggests for the window. The
/// suggestion is honoured as a position so a window the user dragged between
/// displays does not jump, but the size comes from the re-measured layout: the
/// layout engine knows how much room the page needs at the new scale.
unsafe fn handle_dpi_changed(window: HWND, dpi: u32, suggested: *const RECT) {
    unsafe {
        let Some(runtime) = UI.get() else {
            return;
        };
        let Ok(mut state) = runtime.lock() else {
            return;
        };
        let context = DpiContext::for_dpi(dpi, state.dpi_settings);
        if context.scale == state.dpi.scale {
            // Windows reports the DPI again for events that do not change the
            // scale, and re-measuring the page for those would be wasted work.
            return;
        }
        state.dpi = context;
        if rebuild_runtime_ui(&mut state).is_err() {
            return;
        }
        let (width, height) = (state.ui.width, state.ui.height);
        state.window_size = (width, height);
        drop(state);

        let (left, top) = if suggested.is_null() {
            (i32::MIN, i32::MIN)
        } else {
            let suggestion = &*suggested;
            (suggestion.left, suggestion.top)
        };
        let Some(work) = monitor_work_area(window) else {
            return;
        };
        let (left, top, width, height) = if left == i32::MIN {
            centered_bounds(work, width, height)
        } else {
            clamped_bounds(work, left, top, width, height)
        };
        place_window(window, left, top, width, height);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
    }
}

/// Lays the page out again when the machine asks for different colours.
///
/// Windows tells every window when the user turns high contrast on or off, or
/// picks another scheme, and a page this runtime paints follows that only when
/// it is laid out again. The rebuild is skipped while the machine asks for what
/// the current frame was already painted with, which is what makes it cheap to
/// answer the messages that are not about colours at all.
unsafe fn refresh_contrast(window: HWND) {
    unsafe {
        let Some(runtime) = UI.get() else {
            return;
        };
        let Ok(mut state) = runtime.lock() else {
            return;
        };
        let palette = contrast::palette();
        if palette == state.contrast {
            return;
        }
        state.contrast = palette;
        if rebuild_runtime_ui(&mut state).is_err() {
            return;
        }
        drop(state);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
    }
}

/// The `(left, top, right, bottom)` of the work area of the monitor a window is
/// on. A window that does not exist yet falls back to the primary monitor.
unsafe fn monitor_work_area(window: HWND) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        if monitor.is_invalid() {
            return None;
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        Some((
            info.rcWork.left,
            info.rcWork.top,
            info.rcWork.right,
            info.rcWork.bottom,
        ))
    }
}

/// Centres a `width` by `height` window inside a work area, clamped to it.
///
/// Split out from the Win32 call so the arithmetic that decides whether a window
/// lands in the middle or in a corner is testable on its own.
fn centered_bounds(work: (i32, i32, i32, i32), width: i32, height: i32) -> (i32, i32, i32, i32) {
    let (left, top, right, bottom) = work;
    let work_width = (right - left).max(1);
    let work_height = (bottom - top).max(1);
    let width = width.clamp(1, work_width);
    let height = height.clamp(1, work_height);
    clamped_bounds(
        work,
        left + (work_width - width) / 2,
        top + (work_height - height) / 2,
        width,
        height,
    )
}

/// Keeps a window of `width` by `height` inside a work area.
///
/// A window the user has placed keeps that place as far as the work area allows;
/// one that would hang off an edge is pulled back in, and a window larger than
/// the work area is shrunk to it so every edge stays reachable.
fn clamped_bounds(
    work: (i32, i32, i32, i32),
    left: i32,
    top: i32,
    width: i32,
    height: i32,
) -> (i32, i32, i32, i32) {
    let (work_left, work_top, work_right, work_bottom) = work;
    let work_width = (work_right - work_left).max(1);
    let work_height = (work_bottom - work_top).max(1);
    let width = width.clamp(1, work_width);
    let height = height.clamp(1, work_height);
    (
        left.clamp(work_left, work_right - width),
        top.clamp(work_top, work_bottom - height),
        width,
        height,
    )
}

fn win32_resource_id(id: u16) -> PCWSTR {
    PCWSTR::from_raw(id as usize as *const u16)
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_ERASEBKGND => LRESULT(1),
            // A screen reader asks what the wizard is showing, and the answer is a
            // reference Windows marshals into the client's own process.
            WM_GETOBJECT => match accessibility::answer_get_object(window, wparam, lparam) {
                Some(reference) => reference,
                None => DefWindowProcW(window, message, wparam, lparam),
            },
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(window, &mut paint);
                if let Some(state) = UI.get().and_then(|state| state.lock().ok()) {
                    let mut client = RECT::default();
                    let _ = GetClientRect(window, &mut client);
                    paint_ui_frame(dc, &client, &state.ui);
                }
                let _ = EndPaint(window, &paint);
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = client_point(lparam);
                let _ = set_pressed_control(window, None);
                if end_text_selection_drag(window) {
                    // A drag inside a field only ends the selection gesture.
                } else if text_input_at(x, y).is_some() {
                    // The press already moved the caret into this field.
                } else if let Some(action) = window_action_at(x, y) {
                    handle_window_action(window, action);
                } else {
                    let _ = set_open_select(window, None);
                    // A click outside every field takes the keyboard focus away,
                    // which is what hides the caret again.
                    let _ = focus_text_input(window, None, 0);
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = client_point(lparam);
                if let Some((id, index)) = text_input_at(x, y) {
                    let extend = key_down(VK_SHIFT);
                    // A click on a field puts the ring on it as well as the caret in
                    // it, so the keyboard carries on from where the click left off.
                    let _ = set_focused_control(window, Some(id.clone()));
                    let _ = begin_text_selection_drag(window, id, index, extend);
                    let _ = SetCapture(window);
                    return LRESULT(0);
                }
                if let Some(id) = hover_control_at(x, y) {
                    let _ = set_pressed_control(window, Some(id.clone()));
                    if text_input_is_focused() {
                        // Clicking away from a field takes the caret out of it.
                        let _ = focus_text_input(window, None, 0);
                    }
                    let _ = set_focused_control(window, Some(id));
                    return LRESULT(0);
                }
                let over_action = window_action_at(x, y).is_some();
                let over_caption = UI
                    .get()
                    .and_then(|state| state.lock().ok())
                    .is_some_and(|state| y < state.ui.caption_height && state.ui.dialog.is_none());
                if over_caption && !over_action {
                    // `WM_LBUTTONDOWN` carries client coordinates, but this message
                    // defers to the same fields as a real caption press, where they
                    // are screen coordinates. Passing the client point through
                    // unconverted made the window jump to a position derived from
                    // where the pointer sat inside it.
                    let mut point = POINT { x, y };
                    if ClientToScreen(window, &mut point).as_bool() {
                        let _ = ReleaseCapture();
                        let _ = SendMessageW(
                            window,
                            WM_NCLBUTTONDOWN,
                            WPARAM(HTCAPTION as usize),
                            LPARAM(((point.y << 16) | (point.x & 0xFFFF)) as isize),
                        );
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                // A wheel message carries screen coordinates even though the mouse
                // messages beside it carry client ones, so the container the pointer
                // is over is the one its point lands in once it is converted.
                let (x, y) = client_point(lparam);
                let mut point = POINT { x, y };
                if ScreenToClient(window, &mut point).as_bool() {
                    let delta = (wparam.0 >> 16) as u16 as i16;
                    if let Err(error) = scroll_container_at(window, point.x, point.y, delta) {
                        show_runtime_error(&error);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let (x, y) = client_point(lparam);
                if extend_text_selection_drag(x) {
                    // Dragging a selection owns the pointer until it is released.
                    return LRESULT(0);
                }
                let _ = set_hovered_control(window, hover_control_at(x, y));
                let mut tracking = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tracking);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                let _ = set_hovered_control(window, None);
                let _ = set_pressed_control(window, None);
                LRESULT(0)
            }
            // Layouts mark interactive controls with `cursor="hand"`; showing the
            // hand only over things that actually respond to a click matches that.
            WM_SETCURSOR if lparam.0 as u16 as u32 == HTCLIENT => {
                let mut point = POINT::default();
                if GetCursorPos(&mut point).is_ok() && ScreenToClient(window, &mut point).as_bool()
                {
                    let editable = text_input_at(point.x, point.y).is_some();
                    let clickable = window_action_at(point.x, point.y).is_some()
                        || hover_control_at(point.x, point.y).is_some();
                    let cursor = if editable {
                        IDC_IBEAM
                    } else if clickable {
                        IDC_HAND
                    } else {
                        IDC_ARROW
                    };
                    if let Ok(handle) = LoadCursorW(None, cursor) {
                        let _ = SetCursor(handle);
                    }
                }
                LRESULT(1)
            }
            // The language menu takes the keyboard while it is open: arrows move the
            // highlight, Enter confirms, and Escape closes only the menu.
            WM_CHAR if text_input_is_focused() => {
                handle_text_input_char(window, wparam.0 as u32);
                LRESULT(0)
            }
            // Tab walks the controls the page lays out, and Shift+Tab walks them the
            // other way. It comes before the field that owns the keyboard, because a
            // field has to be leavable by the same key that entered it. A menu or a
            // dialog owns the keyboard while it is open, so neither walks the page
            // under it: the ring stays where it was.
            WM_KEYDOWN
                if wparam.0 as u32 == VK_TAB.0 as u32 && !menu_is_open() && !dialog_is_open() =>
            {
                if let Err(error) = move_page_focus(window, key_down(VK_SHIFT)) {
                    show_runtime_error(&error);
                }
                LRESULT(0)
            }
            WM_KEYDOWN if text_input_is_focused() => {
                handle_text_input_key(window, wparam.0 as u32);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == CARET_TIMER => {
                let _ = toggle_caret_blink();
                LRESULT(0)
            }
            WM_KEYDOWN if menu_is_open() => {
                handle_menu_key(window, wparam.0 as u32);
                LRESULT(0)
            }
            // A dialog answers to the keyboard the way a message box does, and it
            // takes these keys before the page can treat Escape as "close the
            // window".
            WM_KEYDOWN if dialog_is_open() => {
                match VIRTUAL_KEY(wparam.0 as u16) {
                    VK_RETURN => handle_window_action(window, WindowAction::DialogOk),
                    VK_ESCAPE => handle_window_action(window, WindowAction::DialogCancel),
                    _ => {}
                }
                LRESULT(0)
            }
            // The keys a button answers to do what the control the ring is on does.
            // They come after the menu and the dialog, which answer them themselves,
            // and after the focused field, where a space is a character.
            WM_KEYDOWN
                if (wparam.0 as u32 == VK_RETURN.0 as u32
                    || wparam.0 as u32 == VK_SPACE.0 as u32)
                    && !install::busy() =>
            {
                if let Err(error) = activate_focused_control(window) {
                    show_runtime_error(&error);
                }
                LRESULT(0)
            }
            WM_KEYDOWN if wparam.0 as u32 == VK_ESCAPE.0 as u32 && !install::busy() => {
                let _ = DestroyWindow(window);
                LRESULT(0)
            }
            // Windows moved the window to a display that scales differently. The
            // page is measured in layout units and painted at the scale the display
            // asks for, so it has to be laid out again rather than stretched.
            WM_DPICHANGED => {
                // The X-axis DPI is in the low word of wParam; the high word holds
                // the Y axis, which is the same value on every display Windows
                // reports, and the scale is derived from one number.
                let dpi = u32::from(wparam.0 as u16);
                handle_dpi_changed(window, dpi, lparam.0 as *const RECT);
                LRESULT(0)
            }
            // The user turned high contrast on or off, or picked another scheme.
            // Windows says so to every window, and a page is a picture, so it only
            // follows the new colours when it is laid out again. The other two
            // messages say the same thing in a different way, and the rebuild they
            // ask for is skipped unless the colours really changed.
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                refresh_contrast(window);
                LRESULT(0)
            }
            WM_APP_REFRESH => {
                // The state is already rebuilt by whoever posted this message. A
                // page change can bring a differently sized layout, and the window
                // follows it so the wizard is never left off-centre.
                center_window(window);
                // A task that is running reports what it is doing between frames,
                // and this is where a client is told: the announcement belongs on
                // the thread that owns the window, next to the repaint it goes with.
                accessibility::announce_live(window);
                let _ = InvalidateRect(window, None, false);
                // A worker may have moved the caret, and an input method is only
                // repositioned from the thread that owns the window.
                place_ime_windows(window);
                LRESULT(0)
            }
            WM_CLOSE if install::busy() => LRESULT(0),
            WM_DESTROY => {
                // The window is gone before the answer was given, so a script
                // waiting on a question stops waiting instead of hanging the worker
                // thread that runs it.
                answer_pending_dialog(false);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

fn window_action_at(x: i32, y: i32) -> Option<WindowAction> {
    let state = UI.get()?.lock().ok()?;
    // A dialog is modal: while one is open only its own controls respond, so a
    // click can never reach a page button it happens to be covering.
    let regions = match state.ui.dialog.as_ref() {
        Some(dialog) => (&dialog.text_hits, &dialog.actions),
        None => (&state.ui.text_hits, &state.ui.actions),
    };
    let (text_hits, actions) = regions;
    // Text hits are checked first: a link sits inside a label that may itself
    // overlap a panel, and the innermost target is the one the user aimed at.
    if let Some(hit) = text_hits
        .iter()
        .rev()
        .find(|hit| x >= hit.left && x < hit.right && y >= hit.top && y < hit.bottom)
    {
        return Some(hit.action.clone());
    }
    actions
        .iter()
        .rev()
        .find(|region| x >= region.left && x < region.right && y >= region.top && y < region.bottom)
        .map(|region| region.action.clone())
}

fn hover_control_at(x: i32, y: i32) -> Option<String> {
    let state = UI.get()?.lock().ok()?;
    // A dialog is modal, so nothing behind it highlights while it is open.
    let regions = match state.ui.dialog.as_ref() {
        Some(dialog) => &dialog.hover_regions,
        None => &state.ui.hover_regions,
    };
    regions
        .iter()
        .rev()
        .find(|region| x >= region.left && x < region.right && y >= region.top && y < region.bottom)
        .map(|region| region.id.clone())
}

/// What the dialog on screen means, or `None` when none is open.
fn open_dialog_kind() -> Option<DialogKind> {
    UI.get()
        .and_then(|state| state.lock().ok())
        .and_then(|state| state.interaction.dialog.as_ref().map(|dialog| dialog.kind))
}

unsafe fn handle_window_action(window: HWND, action: WindowAction) {
    unsafe {
        match action {
            WindowAction::Close => {
                if !install::busy() {
                    let _ = DestroyWindow(window);
                }
            }
            WindowAction::CloseConfirm => {
                // The question is drawn inside the window rather than handed to
                // Windows, so it carries the product's skin and cannot end up behind
                // another application.
                if let Err(error) = open_close_confirm_dialog(window) {
                    show_runtime_error(&error);
                }
            }
            WindowAction::Cancel => {
                // A cancel button means what it says while a task runs. With
                // nothing running there is nothing to stop, so it leaves the
                // wizard, which is what the same button means on any other page.
                if install::busy() {
                    install::request_cancel();
                } else {
                    let _ = DestroyWindow(window);
                }
            }
            WindowAction::DialogOk => {
                let kind = open_dialog_kind();
                if let Err(error) = set_dialog(window, None) {
                    show_runtime_error(&error);
                } else if kind == Some(DialogKind::CloseConfirm) {
                    if install::busy() {
                        // Confirming the question while a task runs is how a project
                        // lets its user stop it: the task gives up at its next
                        // checkpoint and undoes what it wrote.
                        install::request_cancel();
                    } else {
                        let _ = DestroyWindow(window);
                    }
                } else if kind.is_some() {
                    // Confirming a notice, or answering a script's question with
                    // yes: the wizard itself stays as it was either way.
                    answer_pending_dialog(true);
                }
                accessibility::announce_page(window);
            }
            WindowAction::DialogCancel => {
                let kind = open_dialog_kind();
                if let Err(error) = set_dialog(window, None) {
                    show_runtime_error(&error);
                } else if kind.is_some() {
                    // Escape and the dialog's own second button both mean no.
                    answer_pending_dialog(false);
                }
                accessibility::announce_page(window);
            }
            WindowAction::Minimize => {
                let _ = ShowWindow(window, SW_MINIMIZE);
            }
            WindowAction::ToggleSelectMenu { id } => {
                // Clicking the control whose menu is open closes it again.
                let open = UI
                    .get()
                    .and_then(|state| state.lock().ok())
                    .is_some_and(|state| state.open_select.as_deref() != Some(id.as_str()));
                if let Err(error) = set_open_select(window, open.then_some(id)) {
                    show_runtime_error(&error);
                }
            }
            WindowAction::SelectLanguage(locale) => {
                if let Err(error) = select_language(window, locale) {
                    show_runtime_error(&error);
                }
            }
            WindowAction::ChooseOption { id, value } => {
                if let Err(error) = set_choice(window, id, value) {
                    show_runtime_error(&error);
                }
            }
            WindowAction::ScrollPage { id, forward } => {
                if let Err(error) = scroll_container_page(window, &id, forward) {
                    show_runtime_error(&error);
                }
            }
            WindowAction::NextPage => {
                if let Err(error) = navigate_forward() {
                    show_runtime_error(&error);
                }
                // Whatever page arrived is a different set of controls, which a
                // client has to be told about before it asks about them.
                accessibility::announce_page(window);
            }
            WindowAction::PreviousPage => {
                if let Err(error) = navigate_back() {
                    show_runtime_error(&error);
                }
                accessibility::announce_page(window);
            }
            WindowAction::Install => install::start_install(),
            WindowAction::Uninstall => install::start_uninstall(),
            WindowAction::LaunchApp => {
                if let Err(error) = launch_installed_app() {
                    show_runtime_error(&error);
                }
            }
            WindowAction::OpenLink(target) => {
                if let Err(error) = open_link(&target) {
                    show_runtime_error(&error);
                }
            }
            WindowAction::PickDirectory { id } => match pick_directory() {
                Ok(Some(directory)) => {
                    if let Err(error) = set_text_input_value(window, id, directory) {
                        show_runtime_error(&error);
                    }
                }
                Ok(None) => {}
                Err(error) => show_runtime_error(&error),
            },
            WindowAction::ToggleCheckbox { id, checked } => {
                if let Err(error) = set_checkbox_state(window, id, !checked) {
                    show_runtime_error(&error);
                }
            }
            WindowAction::SetPanelVisibility { id, visible } => {
                if let Err(error) = set_panel_visibility(window, id, visible) {
                    show_runtime_error(&error);
                }
            }
        }
    }
}

unsafe fn set_hovered_control(window: HWND, id: Option<String>) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        if state.interaction.hovered_control == id {
            return Ok(());
        }
        state.interaction.hovered_control = id;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

unsafe fn set_pressed_control(window: HWND, id: Option<String>) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        if state.interaction.pressed_control == id {
            return Ok(());
        }
        state.interaction.pressed_control = id;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Moves the keyboard onto a control, and repaints so the ring follows.
unsafe fn set_focused_control(window: HWND, id: Option<String>) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        if state.interaction.focused_control == id {
            return Ok(());
        }
        state.interaction.focused_control = id;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        // A screen reader hears where the keyboard landed without asking, which is
        // what a user who cannot see the ring needs.
        accessibility::announce_focus(window);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Moves the keyboard to the next control the page lays out.
///
/// Tab walks the order the page itself lays them out in and Shift+Tab walks it
/// backwards; either end wraps, so the keyboard never falls off the ring and a
/// key that does nothing is one the user pressed on an empty page. A text field
/// takes the caret while the ring is on it, which is what lets a user reach a
/// field and type without a mouse, and gives the caret back when the ring
/// leaves.
///
/// Only the controls the page is offering are walked: one it draws while it
/// cannot be used is described to a screen reader but is not somewhere the
/// keyboard can land, so the walk steps over it.
unsafe fn move_page_focus(window: HWND, backward: bool) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let (id, editable, caret_index) = {
            let state = runtime
                .lock()
                .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
            let regions = &state.ui.focus_regions;
            let focused = state.interaction.focused_control.as_deref();
            // A page whose focus went away -- it was walked to another page, or the
            // control it was on is hidden now -- starts the walk over, and so does a
            // page that offers the keyboard nothing at all: a control that is
            // waiting answers no key, which is what a page with nothing on it does.
            let Some(index) = next_reachable_focus_index(regions, focused, backward) else {
                return Ok(());
            };
            let region = &regions[index];
            // A region with no action is a text field: what a key does there is type.
            let editable = region.action.is_none();
            // Tabbing into a field puts the caret after what it already holds, which
            // is where the next character would go.
            let caret_index = if editable {
                state
                    .ui
                    .text_inputs
                    .iter()
                    .find(|field| field.id == region.id)
                    .map_or(0, |field| field.text.chars().count())
            } else {
                0
            };
            (region.id.clone(), editable, caret_index)
        };
        focus_text_input(window, editable.then(|| id.clone()), caret_index)?;
        set_focused_control(window, Some(id))
    }
}

/// Runs what the control the keyboard is on does.
///
/// A text field carries no action, so Enter and Space over one are left to the
/// field: there, they are characters like any other.
unsafe fn activate_focused_control(window: HWND) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let action = {
            let state = runtime
                .lock()
                .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
            let focused = state.interaction.focused_control.as_deref();
            state
                .ui
                .focus_regions
                .iter()
                // A control the page is holding back answers no key, even when the
                // focus was left on it: a condition that switched the page over while
                // the ring was there must not leave a button behind that installs.
                .find(|region| region.enabled && Some(region.id.as_str()) == focused)
                .and_then(|region| region.action.clone())
        };
        if let Some(action) = action {
            handle_window_action(window, action);
        }
        Ok(())
    }
}

/// The place the keyboard moves to in the order a page lays its controls out.
///
/// `current` is where the ring is now, which is `None` while the keyboard has
/// not landed on anything yet: a walk that starts there begins at the end it is
/// walking from. Either end wraps, so the keyboard never falls off the page and
/// a key that does nothing is one the user pressed on a page with nothing on it
/// (`len` is never zero, which is what the caller checks first).
fn next_focus_index(len: usize, current: Option<usize>, backward: bool) -> usize {
    match (current, backward) {
        (Some(index), true) => (index + len - 1) % len,
        (Some(index), false) => (index + 1) % len,
        (None, true) => len - 1,
        (None, false) => 0,
    }
}

/// The place the keyboard moves to among the controls the page is offering.
///
/// What the page records is every control it draws, including the ones it is
/// holding back, because a screen reader has to be able to describe those too.
/// The keyboard is not offered them, so the walk drops them before counting: it
/// steps from one enabled region to the next, and a control that was reachable
/// when the ring landed on it and is not any more leaves the walk with nothing
/// to count from, which reads the same as focus that went away for any other
/// reason -- the walk starts over at the end it is walking from.
///
/// `None` says the page offers the keyboard nothing at all, which is a walk of
/// its own rather than the empty ring `next_focus_index` cannot answer: a page
/// whose only button is waiting has nowhere to land, exactly as a page with no
/// control on it has.
fn next_reachable_focus_index(
    regions: &[FocusRegion],
    current: Option<&str>,
    backward: bool,
) -> Option<usize> {
    let reachable: Vec<usize> = regions
        .iter()
        .enumerate()
        .filter(|(_, region)| region.enabled)
        .map(|(index, _)| index)
        .collect();
    if reachable.is_empty() {
        return None;
    }
    let current = current.and_then(|focused| {
        reachable
            .iter()
            .position(|index| regions[*index].id == focused)
    });
    reachable
        .get(next_focus_index(reachable.len(), current, backward))
        .copied()
}

/// Whether any select has its menu open.
fn menu_is_open() -> bool {
    UI.get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|state| state.open_select.is_some())
}

/// Moves the highlight, confirms a row, or dismisses the open menu.
unsafe fn handle_menu_key(window: HWND, key: u32) {
    unsafe {
        // Virtual-key codes, spelled here so the message handler stays free of
        // another namespace-wide import.
        const VK_RETURN: u32 = 0x0D;
        const VK_ESCAPE: u32 = 0x1B;
        const VK_UP: u32 = 0x26;
        const VK_DOWN: u32 = 0x28;

        match key {
            VK_ESCAPE => {
                let _ = set_open_select(window, None);
            }
            VK_UP | VK_DOWN => {
                let _ = move_menu_highlight(window, key == VK_DOWN);
            }
            VK_RETURN => {
                let Some((select, language, value)) = highlighted_row() else {
                    return;
                };
                let result = if language {
                    select_language(window, value)
                } else {
                    set_choice(window, select, value)
                };
                if let Err(error) = result {
                    show_runtime_error(&error);
                }
            }
            _ => {}
        }
    }
}

/// The row the keyboard rests on: the control it belongs to, whether that
/// control lists locales, and the value the row stands for.
fn highlighted_row() -> Option<(String, bool, String)> {
    let state = UI.get()?.lock().ok()?;
    let menu = state.ui.menu.as_ref()?;
    let index = state.interaction.highlighted_option?;
    Some((
        menu.select.clone(),
        menu.language,
        menu.values.get(index)?.clone(),
    ))
}

/// Walks the highlight one row of the open menu, wrapping at both ends.
///
/// The first arrow key starts where the current choice sits, so a menu opens
/// on the value in use and the keyboard moves away from it.
unsafe fn move_menu_highlight(window: HWND, forward: bool) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        let (count, selected) = match state.ui.menu.as_ref() {
            Some(menu) => (menu.values.len(), menu.chosen),
            None => (0, None),
        };
        if count == 0 {
            return Ok(());
        }
        let current = state
            .interaction
            .highlighted_option
            .or(selected)
            .unwrap_or(0);
        let next = if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        state.interaction.highlighted_option = Some(next);
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Opens the menu of one select, or closes whatever menu is open.
///
/// The keyboard highlight starts empty, which leaves the row the current
/// choice marks standing until an arrow key moves: a menu opens on the value
/// in use rather than on its first row.
unsafe fn set_open_select(window: HWND, select: Option<String>) -> Result<()> {
    unsafe {
        let Some(runtime) = UI.get() else {
            return Ok(());
        };
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        if state.open_select == select {
            return Ok(());
        }
        state.open_select = select;
        state.interaction.highlighted_option = None;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

unsafe fn select_language(window: HWND, locale: String) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        state.locale = locale;
        state.open_select = None;
        state.interaction.highlighted_option = None;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Records the value the user picked.
///
/// A select's row and a radio button both come here: the id names the choice
/// -- a select of its own, or the group a radio belongs to -- and the value is
/// what that row stands for. Picking a row is also what closes the menu it came
/// from; a radio button has none open, and closing a closed menu changes
/// nothing.
unsafe fn set_choice(window: HWND, id: String, value: String) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        state.interaction.choices.insert(id.clone(), value);
        state.open_select = None;
        state.interaction.highlighted_option = None;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        // Every control that answers to the id -- a select, or a radio's whole
        // group -- is what changed, so each of them is announced.
        accessibility::announce_control(window, accessibility::ControlEvent::State, &id);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Scrolls a container to the offset a wheel or a click on its scrollbar asked
/// for.
///
/// The offset is stored rather than the movement, so a page that is redrawn for
/// a new display scale, a language change or a dialog keeps showing the part of
/// the list the user left it at.
unsafe fn set_scroll_offset(window: HWND, id: String, offset: i32) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        if state.interaction.scroll_offsets.get(&id).copied() == Some(offset) {
            return Ok(());
        }
        state.interaction.scroll_offsets.insert(id, offset);
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Where the container under a wheel message should end up, and which one it is.
///
/// The pointer decides: a page may hold several scrollable containers, and the
/// one the wheel is over is the one the user aimed at.
unsafe fn scroll_container_at(window: HWND, x: i32, y: i32, delta: i16) -> Result<()> {
    unsafe {
        let target = {
            let runtime = UI.get().context("native UI state is missing")?;
            let state = runtime
                .lock()
                .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
            // A dialog owns the window while it is open, so the page behind it does
            // not move under the pointer.
            if state.interaction.dialog.is_some() {
                return Ok(());
            }
            let Some(view) = state
                .ui
                .scroll_views
                .iter()
                .find(|view| view.area.contains(x, y))
            else {
                return Ok(());
            };
            let step = scale_value(SCROLL_STEP, state.dpi.scale);
            let offset = (view.offset - wheel_notches(delta) * step).clamp(0, view.max_offset());
            (view.id.clone(), offset)
        };
        set_scroll_offset(window, target.0, target.1)
    }
}

/// Moves a container by one of its own pages, from a click on its scrollbar.
///
/// A page is the view's own extent, so the row that was at the edge stays in
/// sight at the other one instead of being stepped over.
unsafe fn scroll_container_page(window: HWND, id: &str, forward: bool) -> Result<()> {
    unsafe {
        let target = {
            let runtime = UI.get().context("native UI state is missing")?;
            let state = runtime
                .lock()
                .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
            let Some(view) = state.ui.scroll_views.iter().find(|view| view.id == id) else {
                return Ok(());
            };
            let page = view.axis.main(view.viewport);
            let moved = if forward {
                view.offset + page
            } else {
                view.offset - page
            };
            (view.id.clone(), moved.clamp(0, view.max_offset()))
        };
        set_scroll_offset(window, target.0, target.1)
    }
}

/// How many steps one wheel message asks for.
///
/// A wheel that reports part of a notch still moves the list one step: a
/// high-resolution wheel sends small deltas, and a list that ignored them would
/// not move at all under such a mouse.
fn wheel_notches(delta: i16) -> i32 {
    let notches = i32::from(delta) / WHEEL_DELTA;
    if notches == 0 {
        i32::from(delta).signum()
    } else {
        notches
    }
}

unsafe fn set_checkbox_state(window: HWND, id: String, checked: bool) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        state
            .interaction
            .checkbox_states
            .insert(id.clone(), checked);
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        // A box a client cannot see is one it hears about instead.
        accessibility::announce_control(window, accessibility::ControlEvent::State, &id);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

unsafe fn set_text_input_value(window: HWND, id: String, value: String) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        state
            .interaction
            .text_input_values
            .insert(id.clone(), value);
        let value = state
            .interaction
            .text_input_values
            .get(&id)
            .cloned()
            .unwrap_or_default();
        state.interaction.announced_text = Some((id.clone(), value));
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        // A field filled in by something other than typing -- the folder picker,
        // say -- has to say so, because no keystroke carries the change.
        accessibility::announce_control(window, accessibility::ControlEvent::Value, &id);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

unsafe fn set_panel_visibility(window: HWND, id: String, visible: bool) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        state.interaction.panel_visibility.insert(id, visible);
        state.open_select = None;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

fn rebuild_runtime_ui(state: &mut RuntimeState) -> Result<()> {
    state.ui = load_layout(
        &state.files,
        state.dpi,
        &state.locale,
        state.open_select.as_deref(),
        &state.interaction,
        state.mode,
        state.contrast,
    )?;
    Ok(())
}

/// Asks the localized close question, drawn inside the installer window.
///
/// Returns as soon as the dialog opens. What confirming it does is decided when
/// the answer arrives, which is what keeps the window's message loop free to
/// keep painting while the question is up.
unsafe fn open_close_confirm_dialog(window: HWND) -> Result<()> {
    unsafe {
        let (question, accept, dismiss) = dialog_labels()?;
        // The close question replaces whatever was on screen, and a script's
        // question cannot be answered once it is gone.
        answer_pending_dialog(false);
        set_dialog(
            window,
            Some(DialogState {
                kind: DialogKind::CloseConfirm,
                message: question,
                accept_label: accept,
                dismiss_label: dismiss,
            }),
        )
    }
}

/// The localized question and button labels a dialog uses.
fn dialog_labels() -> Result<(String, String, String)> {
    let state = UI
        .get()
        .context("native UI state is missing")?
        .lock()
        .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
    Ok((
        state.ui.close_confirm_message.clone(),
        state.ui.dialog_accept_label.clone(),
        state.ui.dialog_dismiss_label.clone(),
    ))
}

/// Shows a notice that waits to be acknowledged.
///
/// The runtime uses this instead of a system message box so that a message the
/// installer has to deliver carries the product's skin and stays with the
/// installer window.
pub(crate) fn open_notice_dialog(message: String) -> Result<()> {
    let window = runtime_window()?;
    if window.0.is_null() {
        bail!("the installer window is not open yet");
    }
    let (_, accept, _) = dialog_labels()?;
    // A notice from the runtime replaces what is on screen, and a script's
    // question cannot be answered once it is gone.
    answer_pending_dialog(false);
    unsafe {
        set_dialog(
            window,
            Some(DialogState {
                kind: DialogKind::Notice,
                message,
                accept_label: accept,
                dismiss_label: String::new(),
            }),
        )
    }
}

/// Shows a message the way the product shows its own questions and waits until
/// it is acknowledged.
///
/// Returns whether the message reached the screen: `false` means there is
/// nothing to draw a dialog in, which leaves the caller the system box it used
/// before.
pub(crate) fn show_script_message(title: &str, message: &str) -> bool {
    script_dialog(DialogKind::Notice, title, message).is_some()
}

/// Asks the question `ask_yes_no` puts to the user, in the product's own skin.
///
/// Returns `None` when there is no dialog to ask in -- no window, or a project
/// that ships no dialog layout -- which leaves the caller its system box. The
/// answer is `false` for everything the click does not confirm, including the
/// dialog being replaced by another one or the window going away.
pub(crate) fn ask_script_question(title: &str, message: &str) -> Option<bool> {
    script_dialog(DialogKind::Question, title, message)
}

/// Draws a script's message or question in the installer window and blocks the
/// worker thread until it is answered.
///
/// The script runs on the worker thread, so waiting here blocks the task and not
/// the window: the card keeps painting and its buttons keep taking clicks while
/// the task it belongs to stands still.
fn script_dialog(kind: DialogKind, title: &str, message: &str) -> Option<bool> {
    let window = runtime_window().ok().filter(|window| !window.0.is_null())?;
    // A project that ships no layout for a dialog draws no card, and waiting for
    // one that never appears would hang the task, so the caller keeps the system
    // box it had before this dialog existed.
    if !dialog_layout_present() {
        return None;
    }
    let labels = script_dialog_labels(kind)?;
    // The layout carries one message label, so a title becomes its first line
    // rather than a control the project never declared.
    let message = match title.trim() {
        "" => message.to_string(),
        title => format!("{title}\n\n{message}"),
    };

    // A question that is on screen when this one opens can no longer be
    // answered, so whoever asked it stops waiting rather than waiting forever.
    answer_pending_dialog(false);
    let (sender, receiver) = std::sync::mpsc::channel();
    *DIALOG_REPLY.lock().ok()? = Some(sender);
    let opened = unsafe {
        set_dialog(
            window,
            Some(DialogState {
                kind,
                message,
                accept_label: labels.0,
                dismiss_label: labels.1,
            }),
        )
    };
    if let Err(error) = opened {
        // The caller falls back to the system box, which is what the user sees
        // of a dialog the runtime could not draw.
        eprintln!("cannot draw the dialog a script asked for: {error:#}");
        answer_pending_dialog(false);
        return None;
    }
    // A click that lands while the card is opening answers it before this line
    // is reached, and the answer is waiting in the channel all the same.
    receiver.recv().ok()
}

/// Whether the project ships the layout a script's dialog is drawn from.
///
/// A project names the layout it wants or leaves the default to the runtime, so
/// this reads the same setting the overlay renderer does: when the file is not
/// in the bundle there is no card, and only then does a script keep the system
/// box this dialog replaced.
fn dialog_layout_present() -> bool {
    let Some(state) = UI.get().and_then(|state| state.lock().ok()) else {
        return false;
    };
    let path = state
        .files
        .get("installer_config.json")
        .and_then(|encoded| serde_json::from_slice::<serde_json::Value>(encoded).ok())
        .and_then(|config| config["ui"]["dialog_layout"].as_str().map(str::to_string))
        .unwrap_or_else(|| DEFAULT_DIALOG_LAYOUT.to_string());
    state.files.contains_key(&path)
}

/// The labels a script's dialog asks for.
///
/// A question offers both answers; a message offers only the one that takes it
/// off the screen.
fn script_dialog_labels(kind: DialogKind) -> Option<(String, String)> {
    let state = UI.get()?.lock().ok()?;
    Some(match kind {
        DialogKind::Question => (
            state.ui.dialog_yes_label.clone(),
            state.ui.dialog_no_label.clone(),
        ),
        _ => (state.ui.dialog_accept_label.clone(), String::new()),
    })
}

/// Hands `answer` to the script waiting on the open dialog, if any.
fn answer_pending_dialog(answer: bool) {
    let Ok(mut slot) = DIALOG_REPLY.lock() else {
        return;
    };
    if let Some(sender) = slot.take() {
        let _ = sender.send(answer);
    }
}

/// Replaces the open dialog, if any, and brings the window up to date.
unsafe fn set_dialog(window: HWND, dialog: Option<DialogState>) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        {
            let mut state = runtime
                .lock()
                .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
            if state.interaction.dialog.is_none() && dialog.is_none() {
                return Ok(());
            }
            state.interaction.dialog = dialog;
            // The dialog takes any text focus the page had, so the caret goes away
            // while a question is up.
            state.interaction.focused_text_input = None;
            rebuild_runtime_ui(&mut state)?;
        }
        // The page is replaced by the question and comes back afterwards, so what a
        // client was told about is gone either way.
        accessibility::announce_page(window);
        let _ = InvalidateRect(window, None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Whether a dialog is waiting for an answer.
fn dialog_is_open() -> bool {
    UI.get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|state| state.interaction.dialog.is_some())
}

/// Opens a resolved URL in the user's default browser./// Opens a resolved URL in the user's default browser.
fn open_link(target: &str) -> Result<()> {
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
fn pick_directory() -> Result<Option<String>> {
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
fn launch_installed_app() -> Result<()> {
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
            let _ = PostMessageW(HWND(window as *mut _), WM_APP_REFRESH, None, None);
        }
    }
    Ok(())
}

fn client_point(lparam: LPARAM) -> (i32, i32) {
    let x = lparam.0 as i16 as i32;
    let y = (lparam.0 >> 16) as i16 as i32;
    (x, y)
}

#[cfg(all(test, feature = "builder"))]
mod tests;
