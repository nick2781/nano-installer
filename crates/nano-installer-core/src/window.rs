//! Win32 runtime window hosting, message loop (`WndProc`), DPI/contrast refresh,
//! monitor centering/clamping, focus/menu/scroll navigation, modal dialogs, and
//! user-triggered actions.

use crate::layout::{SCROLL_STEP, WHEEL_DELTA, load_layout, scale_value};
use crate::render::paint_ui_frame;
use crate::text_edit::{
    CARET_TIMER, begin_text_selection_drag, end_text_selection_drag, extend_text_selection_drag,
    focus_text_input, handle_text_input_char, handle_text_input_key, key_down, place_ime_windows,
    text_input_at, text_input_is_focused, toggle_caret_blink,
};
use crate::{
    CUSTOM_DIALOG_REPLY, DEFAULT_DIALOG_LAYOUT, DIALOG_REPLY, DialogButton, DialogKind,
    DialogState, DpiContext, FocusRegion, RuntimeState, UI, WM_APP_REFRESH, WM_MOUSELEAVE,
    WindowAction, accessibility, contrast, install, navigate_back, navigate_forward,
    runtime_window, shell, show_runtime_error, test_dpi_change,
};
use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateRectRgn, CreateRoundRectRgn, EndPaint, GetMonitorInfoW,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
    ScreenToClient, SetWindowRgn, UpdateWindow,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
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
    IDC_ARROW, IDC_HAND, IDC_IBEAM, LoadCursorW, LoadIconW, MSG, PostQuitMessage, RegisterClassExW,
    SW_MINIMIZE, SW_SHOW, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetCursor,
    SetWindowPos, ShowWindow, TranslateMessage, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_GETOBJECT, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_PAINT, WM_SETCURSOR, WM_SETICON, WM_SETTINGCHANGE,
    WM_SYSCOLORCHANGE, WM_THEMECHANGED, WM_TIMER, WNDCLASSEXW, WS_EX_APPWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

pub(crate) fn run_window(client_width: i32, client_height: i32) -> Result<()> {
    // Taskbar, Alt+Tab, and any crash dialog show this title, so it is the
    // product name rather than an internal identifier.
    let title = UI
        .get()
        .and_then(|state| state.lock().ok())
        .map(|state| HSTRING::from(state.ui.product_name.clone()))
        .unwrap_or_else(|| HSTRING::from("nano-installer"));
    // The accessibility object this window hands a screen reader is marshaled
    // by COM, which the thread it is asked on has to have joined for the life
    // of the window and its message loop.
    let _com = shell::ComGuard::try_init_apartment().ok();
    // SAFETY: Registers the runtime window class, creates the top-level window
    // on this thread, and drives its Win32 message loop until WM_QUIT.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let instance = HINSTANCE(module.0);
        let class_name = w!("NanoInstallerNativeRuntime");
        // The builder injects the project icon as RT_GROUP_ICON resource ID 1.
        // Raw stubs remain resource-free when executed on their own.
        let project_icon = LoadIconW(Some(instance), win32_resource_id(1)).unwrap_or_default();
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
            return Err(windows::core::Error::from_thread().into());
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
            Some(instance),
            None,
        )?;
        center_window(window);
        let _ = SendMessageW(
            window,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(project_icon.0 as isize)),
        );
        let _ = SendMessageW(
            window,
            WM_SETICON,
            Some(WPARAM(ICON_SMALL as usize)),
            Some(LPARAM(project_icon.0 as isize)),
        );
        // Worker threads post progress updates back to this window.
        if let Some(state) = UI.get()
            && let Ok(mut state) = state.lock()
        {
            state.window = window.0 as isize;
        }
        let _ = ShowWindow(window, SW_SHOW);
        let _ = UpdateWindow(window);
        crate::trigger_auto_start_if_requested();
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
                Some(WPARAM(packed)),
                Some(LPARAM(suggestion as isize)),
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
            Some(HWND_TOP),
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
            let _ = SetWindowRgn(window, Some(region), true);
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
        let _ = InvalidateRect(Some(window), None, false);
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
        let _ = InvalidateRect(Some(window), None, false);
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
pub(crate) fn centered_bounds(
    work: (i32, i32, i32, i32),
    width: i32,
    height: i32,
) -> (i32, i32, i32, i32) {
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
pub(crate) fn clamped_bounds(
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
                            Some(WPARAM(HTCAPTION as usize)),
                            Some(LPARAM(((point.y << 16) | (point.x & 0xFFFF)) as isize)),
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
                        let _ = SetCursor(Some(handle));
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
                let _ = InvalidateRect(Some(window), None, false);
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

pub(crate) unsafe fn handle_window_action(window: HWND, action: WindowAction) {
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
        let _ = InvalidateRect(Some(window), None, false);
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
        let _ = InvalidateRect(Some(window), None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Moves the keyboard onto a control, and repaints so the ring follows.
pub(crate) unsafe fn set_focused_control(window: HWND, id: Option<String>) -> Result<()> {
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
        let _ = InvalidateRect(Some(window), None, false);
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
pub(crate) fn next_focus_index(len: usize, current: Option<usize>, backward: bool) -> usize {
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
pub(crate) fn next_reachable_focus_index(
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
        let _ = InvalidateRect(Some(window), None, false);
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
        let _ = InvalidateRect(Some(window), None, false);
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
        state.locale = locale.clone();
        state
            .interaction
            .choices
            .insert("language".to_string(), locale.clone());
        crate::set_active_locale(&locale);
        state.open_select = None;
        state.interaction.highlighted_option = None;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        let _ = InvalidateRect(Some(window), None, false);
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
        let _ = InvalidateRect(Some(window), None, false);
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
        let _ = InvalidateRect(Some(window), None, false);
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
        let _ = InvalidateRect(Some(window), None, false);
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
        let _ = InvalidateRect(Some(window), None, false);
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
        let _ = InvalidateRect(Some(window), None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

pub(crate) fn rebuild_runtime_ui(state: &mut RuntimeState) -> Result<()> {
    if state.gpui_mode {
        return Ok(());
    }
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
                title: String::new(),
                message: question,
                accept_label: accept,
                dismiss_label: dismiss,
                buttons: Vec::new(),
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
    let gpui = UI
        .get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|state| state.gpui_mode);
    if gpui {
        let (_, accept, _) = dialog_labels()?;
        answer_pending_dialog(false);
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        state.interaction.dialog = Some(DialogState {
            kind: DialogKind::Notice,
            title: String::new(),
            message,
            accept_label: accept,
            dismiss_label: String::new(),
            buttons: Vec::new(),
        });
        return Ok(());
    }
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
                title: String::new(),
                message,
                accept_label: accept,
                dismiss_label: String::new(),
                buttons: Vec::new(),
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
    let gpui = UI
        .get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|state| state.gpui_mode);
    let labels = script_dialog_labels(kind)?;
    // The layout carries one message label, so a title becomes its first line
    // rather than a control the project never declared.
    let message = match title.trim() {
        "" => message.to_string(),
        title => format!("{title}\n\n{message}"),
    };
    if gpui {
        answer_pending_dialog(false);
        let (sender, receiver) = std::sync::mpsc::channel();
        *DIALOG_REPLY.lock().ok()? = Some(sender);
        if let Some(runtime) = UI.get()
            && let Ok(mut state) = runtime.lock()
        {
            state.interaction.dialog = Some(DialogState {
                kind,
                title: String::new(),
                message,
                accept_label: labels.0,
                dismiss_label: labels.1,
                buttons: Vec::new(),
            });
        } else {
            answer_pending_dialog(false);
            return None;
        }
        return receiver.recv().ok();
    }
    let window = runtime_window().ok().filter(|window| !window.0.is_null())?;
    // A project that ships no layout for a dialog draws no card, and waiting for
    // one that never appears would hang the task, so the caller keeps the system
    // box it had before this dialog existed.
    if !dialog_layout_present() {
        return None;
    }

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
                title: String::new(),
                message,
                accept_label: labels.0,
                dismiss_label: labels.1,
                buttons: Vec::new(),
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

/// Shows a composable multi-button modal dialog inside the GPUI wizard and
/// blocks the worker thread until the user chooses one of `buttons`.
///
/// Returns `None` when no GPUI window is open so callers can fall back cleanly.
pub(crate) fn show_script_dialog(
    title: &str,
    message: &str,
    buttons: Vec<DialogButton>,
) -> Option<String> {
    let gpui = UI
        .get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|state| state.gpui_mode);
    if !gpui || buttons.is_empty() {
        return None;
    }
    answer_pending_dialog(false);
    let (sender, receiver) = std::sync::mpsc::channel();
    *CUSTOM_DIALOG_REPLY.lock().ok()? = Some(sender);
    if let Some(runtime) = UI.get()
        && let Ok(mut state) = runtime.lock()
    {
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
#[allow(dead_code)]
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
        let _ = InvalidateRect(Some(window), None, false);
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

/// Opens a resolved URL in the user's default browser.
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

fn client_point(lparam: LPARAM) -> (i32, i32) {
    let x = lparam.0 as i16 as i32;
    let y = (lparam.0 >> 16) as i16 as i32;
    (x, y)
}
