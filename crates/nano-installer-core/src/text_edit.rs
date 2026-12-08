//! In-place text input editing, selection/caret geometry, word navigation,
//! IME composition positioning, undo/redo history, and Win32 clipboard I/O.

use crate::render::{
    ImageLayer, LayerRect, NativeImage, create_ui_font, measure_text_width, visible_text,
};
use crate::{
    InteractionState, RuntimeState, TextInputRegion, UI, accessibility, rebuild_runtime_ui,
    show_runtime_error, update_runtime,
};
use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, InvalidateRect, ReleaseDC, SelectObject, UpdateWindow,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, ImmGetContext, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetKeyState, ReleaseCapture, VIRTUAL_KEY, VK_A, VK_BACK, VK_C, VK_CONTROL,
    VK_DELETE, VK_END, VK_HOME, VK_LEFT, VK_RIGHT, VK_SHIFT, VK_V, VK_X, VK_Y, VK_Z,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Timer that blinks the caret of the focused text field.
pub(crate) const CARET_TIMER: usize = 1;
/// Caret blink period in milliseconds, the usual Windows cadence.
pub(crate) const CARET_BLINK_MS: u32 = 530;

/// One remembered text field value, paired with the caret that goes with it.
#[derive(Clone)]
pub(crate) struct TextSnapshot {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) caret: usize,
}

/// How many edits a single text field remembers for undo.
pub(crate) const UNDO_DEPTH: usize = 64;

/// How far into `field` the character at `index` starts, in device pixels.
///
/// The caret, the selection bands, and a click all measure the same prefix, so
/// they all agree on where a character begins.
fn text_offset_for_index(field: &TextInputRegion, index: usize) -> i32 {
    let visible = visible_text(&field.text);
    let prefix: String = visible.chars().take(index).collect();
    // SAFETY: Acquires the screen DC and a temporary UI font, restores the
    // previous GDI object, and deletes/releases both handles before returning.
    unsafe {
        let dc = GetDC(None);
        if dc.is_invalid() {
            return 0;
        }
        let font = create_ui_font(field.font_size, field.bold);
        let width = if font.is_invalid() {
            0
        } else {
            let previous = SelectObject(dc, font.into());
            let utf16: Vec<u16> = prefix.encode_utf16().collect();
            let width = measure_text_width(dc, &utf16);
            let _ = SelectObject(dc, previous);
            let _ = DeleteObject(font.into());
            width
        };
        let _ = ReleaseDC(None, dc);
        width
    }
}

/// The highlight a selected range draws, as one band per covered line.
///
/// The band is a solid premultiplied layer, so it blends through the same path
/// as the rest of the page and never hides the glyphs drawn on top of it.
pub(crate) fn selection_layers(
    field: &TextInputRegion,
    start: usize,
    end: usize,
) -> Vec<ImageLayer> {
    let visible = visible_text(&field.text);
    let count = visible.chars().count();
    let start = start.min(count);
    let end = end.min(count);
    if start >= end {
        return Vec::new();
    }
    let left = field.left + text_offset_for_index(field, start);
    let right = field.left + text_offset_for_index(field, end);
    let band_left = left.max(field.left);
    let band_right = right.min(field.left + field.width).max(band_left);
    let width = band_right - band_left;
    // The band is inset vertically so the field keeps a little of its own
    // background above and below the highlight.
    let inset = (field.height as f32 * 0.15).round() as i32;
    let top = field.top + inset;
    let height = (field.height - inset * 2).max(1);
    if width <= 0 || height <= 0 {
        return Vec::new();
    }
    // A light wash reads as a selection on both dark and light backgrounds.
    let (alpha, red, green, blue) = (96u8, 120u8, 190u8, 255u8);
    let premultiply = |component: u8| ((component as u16 * alpha as u16) / 255) as u8;
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[0] = premultiply(blue);
        pixel[1] = premultiply(green);
        pixel[2] = premultiply(red);
        pixel[3] = alpha;
    }
    vec![ImageLayer {
        image: NativeImage {
            width: width as u32,
            height: height as u32,
            pixels,
        },
        left: band_left,
        top,
        width,
        height,
        source: None,
        alpha: 255,
        clip: field.clip,
    }]
}

/// The caret for `field`, placed after `caret_index` characters.
///
/// The blink is a timer elsewhere; this only computes where the bar stands, so
/// the caret lines up with the glyphs the user sees.
pub(crate) fn caret_layer(field: &TextInputRegion, caret_index: usize) -> ImageLayer {
    let offset = text_offset_for_index(field, caret_index);
    // One device pixel wide, so a caret never looks like a selection handle.
    let caret_width = 1;
    let caret_height = (field.height as f32 * 0.7).round().max(1.0) as i32;
    let left = (field.left + offset).min(field.left + field.width - caret_width);
    // COLORREF is 0x00BBGGRR and the layer format is BGRA, so the components
    // already read in the order the pixel buffer wants them.
    let (blue, green, red) = (
        (field.color.0 >> 16) as u8,
        (field.color.0 >> 8) as u8,
        field.color.0 as u8,
    );
    let pixel_count = caret_width as usize * caret_height as usize;
    let mut pixels = vec![0u8; pixel_count * 4];
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[0] = blue;
        pixel[1] = green;
        pixel[2] = red;
        pixel[3] = 255;
    }
    ImageLayer {
        image: NativeImage {
            width: caret_width as u32,
            height: caret_height as u32,
            pixels,
        },
        left: left.max(field.left),
        top: field.top + (field.height - caret_height) / 2,
        width: caret_width,
        height: caret_height,
        source: None,
        alpha: 255,
        clip: field.clip,
    }
}

/// Focuses a field and starts a selection gesture from the press position.
///
/// A Shift-click extends the existing selection instead of starting a new one,
/// which is how a range is grown without dragging. A second press on the same
/// character within the system double-click time selects the word under it and
/// starts no gesture, so the press that follows does not wipe the word again.
pub(crate) unsafe fn begin_text_selection_drag(
    window: HWND,
    id: String,
    index: usize,
    extend: bool,
) -> Result<()> {
    unsafe {
        focus_text_input(window, Some(id.clone()), index)?;
        update_runtime(|state| {
            let double_click = !extend && is_double_click(&state.interaction, &id, index);
            state.interaction.last_press = if double_click {
                None
            } else {
                Some((id.clone(), index, std::time::Instant::now()))
            };
            if double_click {
                select_word_at(state, index)?;
            } else {
                let extending = extend
                    && state.interaction.selection_anchor.is_some()
                    && state.interaction.focused_text_input.as_deref() == Some(id.as_str());
                if !extending {
                    state.interaction.selection_anchor = Some(index);
                }
                state.interaction.caret_index = index;
            }
            // The gesture flag stays set either way: the release that follows has to
            // give the capture taken on this press back.
            state.interaction.dragging_text_selection = true;
            state.interaction.typing_run = false;
            Ok(())
        })
    }
}

/// Whether this press repeats the previous one closely enough to be a double
/// click, which is measured with the same interval Windows uses elsewhere.
fn is_double_click(interaction: &InteractionState, id: &str, index: usize) -> bool {
    let Some((last_id, last_index, at)) = interaction.last_press.as_ref() else {
        return false;
    };
    if last_id != id || *last_index != index {
        return false;
    }
    let interval = unsafe { GetDoubleClickTime() }.max(1);
    at.elapsed() <= std::time::Duration::from_millis(u64::from(interval))
}

/// Selects the word around `index`, the way double-clicking a native edit
/// control does. A press beyond the last character selects nothing.
fn select_word_at(state: &mut RuntimeState, index: usize) -> Result<()> {
    let Some(id) = state.interaction.focused_text_input.clone() else {
        return Ok(());
    };
    let text = state
        .interaction
        .text_input_values
        .get(&id)
        .cloned()
        .unwrap_or_default();
    let (start, end) = word_range(&text, index);
    state.interaction.selection_anchor = Some(start);
    state.interaction.caret_index = end;
    state.interaction.caret_visible = true;
    Ok(())
}

/// The character range of the word that contains `index`.
///
/// Characters are grouped the way Windows groups them for word selection:
/// letters, digits, and underscore form a word, whitespace forms a run of its
/// own, and every other character stands alone, so double-clicking a path
/// separator selects just that separator.
pub(crate) fn word_range(text: &str, index: usize) -> (usize, usize) {
    let characters: Vec<char> = text.chars().collect();
    if characters.is_empty() || index >= characters.len() {
        return (characters.len(), characters.len());
    }
    let mut start = index;
    while start > 0 && same_selection_run(characters[start - 1], characters[index]) {
        start -= 1;
    }
    let mut end = index + 1;
    while end < characters.len() && same_selection_run(characters[index], characters[end]) {
        end += 1;
    }
    (start, end)
}

/// Whether two neighbouring characters are selected as one run.
///
/// Words join up with words and whitespace with whitespace; anything else is a
/// separator, and separators never merge, not even two different ones, so `C:\`
/// selects either the colon or the backslash but never both.
fn same_selection_run(left: char, right: char) -> bool {
    (left.is_whitespace() && right.is_whitespace())
        || (is_word_character(left) && is_word_character(right))
}

/// Whether a character is part of a word for selection purposes.
fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// Drags the selection end to the pointer while the button stays down.
///
/// Returns whether a drag was in progress, so the caller stops treating the
/// motion as hovering.
pub(crate) fn extend_text_selection_drag(x: i32) -> bool {
    if !UI
        .get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|state| state.interaction.dragging_text_selection)
    {
        return false;
    }
    let _ = update_runtime(|state| {
        let Some(id) = state.interaction.focused_text_input.clone() else {
            state.interaction.dragging_text_selection = false;
            return Ok(());
        };
        let field = state
            .ui
            .text_inputs
            .iter()
            .find(|field| field.id == id)
            .cloned();
        if let Some(field) = field {
            let visible = visible_text(&field.text);
            // Dragging past either edge keeps extending to that end, so the
            // selection does not stall when the pointer leaves the field.
            let clamped = x.clamp(field.left, field.left + field.width);
            let index = unsafe { caret_index_for_x(&field, &visible, clamped) };
            state.interaction.caret_index = index;
        }
        state.interaction.caret_visible = true;
        Ok(())
    });
    true
}

/// Ends a selection gesture, if one was running.
pub(crate) fn end_text_selection_drag(window: HWND) -> bool {
    let dragging = UI
        .get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|state| state.interaction.dragging_text_selection);
    if !dragging {
        return false;
    }
    let _ = update_runtime(|state| {
        // A press and release at the same spot is a plain click: the caret
        // stays, and nothing stays selected.
        if state.interaction.selection_anchor == Some(state.interaction.caret_index) {
            state.interaction.clear_selection();
        }
        state.interaction.dragging_text_selection = false;
        Ok(())
    });
    unsafe {
        let _ = ReleaseCapture();
        let _ = InvalidateRect(Some(window), None, false);
    }
    true
}

/// The editable field under a point, with the caret index that point implies.
///
/// Clicking between two glyphs puts the caret on the nearer side, so a click
/// lands where the user aimed rather than always at the end of the text.
pub(crate) fn text_input_at(x: i32, y: i32) -> Option<(String, usize)> {
    let state = UI.get()?.lock().ok()?;
    // A dialog covers the page, so the fields under it are not reachable while
    // it is open. A dialog layout declares no editable field of its own.
    if state.ui.dialog.is_some() {
        return None;
    }
    let field = state.ui.text_inputs.iter().rev().find(|field| {
        let rect = LayerRect {
            left: field.left,
            top: field.top,
            width: field.width,
            height: field.height,
        };
        field.clip.unwrap_or(rect).contains(x, y)
    })?;
    let visible: String = visible_text(&field.text);
    let index = unsafe { caret_index_for_x(field, &visible, x) };
    Some((field.id.clone(), index))
}

/// The caret index a click at `x` selects inside `field`.
unsafe fn caret_index_for_x(field: &TextInputRegion, visible: &str, x: i32) -> usize {
    unsafe {
        let dc = GetDC(None);
        if dc.is_invalid() {
            return visible.chars().count();
        }
        let font = create_ui_font(field.font_size, field.bold);
        if font.is_invalid() {
            let _ = ReleaseDC(None, dc);
            return visible.chars().count();
        }
        let previous = SelectObject(dc, font.into());
        let mut best = 0;
        let mut best_distance = i32::MAX;
        let mut prefix = String::new();
        for (index, character) in visible.chars().enumerate() {
            let utf16: Vec<u16> = prefix.encode_utf16().collect();
            let distance = (field.left + measure_text_width(dc, &utf16) - x).abs();
            if distance < best_distance {
                best_distance = distance;
                best = index;
            }
            prefix.push(character);
        }
        // The trailing position is only nearer than the last glyph when the click
        // is past the end of the text.
        let utf16: Vec<u16> = visible.encode_utf16().collect();
        if (field.left + measure_text_width(dc, &utf16) - x).abs() <= best_distance {
            best = visible.chars().count();
        }
        let _ = SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
        let _ = ReleaseDC(None, dc);
        best
    }
}

pub(crate) fn text_input_is_focused() -> bool {
    UI.get()
        .and_then(|state| state.lock().ok())
        .and_then(|state| state.interaction.focused_text_input.clone())
        .is_some()
}

/// Focuses `id` at `caret_index`, or clears the focus when `id` is `None`.
pub(crate) unsafe fn focus_text_input(
    window: HWND,
    id: Option<String>,
    caret_index: usize,
) -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        let focused = id.as_deref().filter(|_| {
            state
                .ui
                .text_inputs
                .iter()
                .any(|field| Some(field.id.as_str()) == id.as_deref())
        });
        if state.interaction.focused_text_input.as_deref() == focused
            && (focused.is_none() || state.interaction.caret_index == caret_index)
        {
            return Ok(());
        }
        if state.interaction.focused_text_input.as_deref() != focused {
            // A new field starts without a selection carried over from the old one.
            state.interaction.clear_selection();
            state.interaction.typing_run = false;
        }
        state.interaction.focused_text_input = focused.map(str::to_string);
        state.interaction.caret_index = caret_index;
        state.interaction.caret_visible = true;
        rebuild_runtime_ui(&mut state)?;
        drop(state);
        // The blink timer only runs while a field owns the focus.
        let _ = KillTimer(Some(window), CARET_TIMER);
        if focused.is_some() {
            let _ = SetTimer(Some(window), CARET_TIMER, CARET_BLINK_MS, None);
        }
        // An East Asian input method draws its own composition and candidate
        // windows; without this they appear wherever the last application left
        // them instead of at the caret the user is typing into.
        place_ime_windows(window);
        let _ = InvalidateRect(Some(window), None, false);
        let _ = UpdateWindow(window);
        Ok(())
    }
}

/// Flips the caret between drawn and hidden, the way an edit control blinks.
///
/// Only the flag changes, so the page is not laid out again on every blink.
/// The rectangle the caret occupies, which is where an input method anchors.
pub(crate) fn caret_rect(field: &TextInputRegion, caret_index: usize) -> LayerRect {
    let offset = text_offset_for_index(field, caret_index);
    let caret_height = (field.height as f32 * 0.7).round().max(1.0) as i32;
    LayerRect {
        left: (field.left + offset).min(field.left + field.width - 1),
        top: field.top + (field.height - caret_height) / 2,
        width: 1,
        height: caret_height,
    }
}

/// Where an input method puts the two windows it draws for a caret.
///
/// The composition text starts at the caret, which is where the user is typing,
/// and the candidate list sits one caret's height below it, which is where a
/// user looks for it. Both are read off the caret the page drew, so a field
/// that moved, or a line that scrolled sideways, takes them along.
pub(crate) fn composition_points(caret: LayerRect) -> (POINT, POINT) {
    (
        POINT {
            x: caret.left,
            y: caret.top,
        },
        POINT {
            x: caret.left,
            y: caret.top + caret.height,
        },
    )
}

/// Tells the active input method where the caret is.
///
/// An IME is not part of the window it types into: it keeps its own composition
/// and candidate windows and only asks the window for a position. Moving those
/// windows to the caret is what makes a Chinese, Japanese, or Korean candidate
/// list appear next to the text field the user is typing in.
///
/// Nothing here reports a failure. A machine with no input method, or a field
/// scrolled out of view, simply keeps the default IME placement, which is what
/// the installer did before.
/// # Safety
/// `window` must be a valid Win32 `HWND` owned by the current thread.
pub(crate) unsafe fn place_ime_windows(window: HWND) {
    // SAFETY: ImmGetContext/ImmReleaseContext are paired for the valid HWND.
    unsafe {
        let caret = UI
            .get()
            .and_then(|state| state.lock().ok())
            .and_then(|state| state.ui.caret_rect);
        let Some(caret) = caret else {
            return;
        };
        let context = ImmGetContext(window);
        if context.is_invalid() {
            return;
        }
        let (composition_at, candidate_at) = composition_points(caret);
        let composition = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: composition_at,
            rcArea: RECT::default(),
        };
        let _ = ImmSetCompositionWindow(context, &composition);
        let candidate = CANDIDATEFORM {
            dwIndex: 0,
            dwStyle: CFS_CANDIDATEPOS,
            ptCurrentPos: candidate_at,
            rcArea: RECT::default(),
        };
        let _ = ImmSetCandidateWindow(context, &candidate);
        let _ = ImmReleaseContext(window, context);
    }
}

pub(crate) unsafe fn toggle_caret_blink() -> Result<()> {
    unsafe {
        let runtime = UI.get().context("native UI state is missing")?;
        let mut state = runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("native UI state lock was poisoned"))?;
        if state.interaction.focused_text_input.is_none() {
            return Ok(());
        }
        state.interaction.caret_visible = !state.interaction.caret_visible;
        state.ui.caret_drawn = state.interaction.caret_visible;
        let window = state.window;
        drop(state);
        if window != 0 {
            let _ = InvalidateRect(Some(HWND(window as *mut _)), None, false);
        }
        Ok(())
    }
}

/// Applies a typed character to the focused field.
pub(crate) unsafe fn handle_text_input_char(window: HWND, character: u32) {
    unsafe {
        // Control characters arrive as their own `WM_CHAR` values; editing keys are
        // handled in `WM_KEYDOWN`, so they are dropped here.
        if character < 0x20 || character == 0x7F {
            return;
        }
        let Some(character) = char::from_u32(character) else {
            return;
        };
        let result = edit_focused_text(true, |text, caret| {
            let index = byte_index(text, caret);
            text.insert(index, character);
            caret + 1
        });
        if let Err(error) = result {
            show_runtime_error(&error);
        } else {
            // A character is a change to what the field holds, and following those
            // is how a reader reads what is being typed.
            announce_typed_text(window);
            let _ = InvalidateRect(Some(window), None, false);
            let _ = UpdateWindow(window);
        }
    }
}

/// Tells a client what the focused field holds, once per change.
///
/// Called after a key that could have edited the field. Whether it did is what
/// the comparison answers: backspace at the start of the text and every arrow key
/// leave the value where it was, and announcing those would make a reader repeat
/// the whole field while the user is only moving around inside it.
///
/// The announcement is made after the state is unlocked, because describing the
/// field reads that same state: what a client is told and what the page holds
/// come from one place, and saying so from inside the lock would be asking for it
/// twice.
unsafe fn announce_typed_text(window: HWND) {
    unsafe {
        let mut announced = None;
        let result = update_runtime(|state| {
            let Some(id) = state.interaction.focused_text_input.clone() else {
                // Nothing holds the keyboard, so the next field is a change whatever
                // it holds.
                state.interaction.announced_text = None;
                return Ok(());
            };
            let value = state
                .interaction
                .text_input_values
                .get(&id)
                .cloned()
                .unwrap_or_default();
            if state.interaction.announced_text.as_ref() != Some(&(id.clone(), value.clone())) {
                state.interaction.announced_text = Some((id.clone(), value));
                announced = Some(id);
            }
            Ok(())
        });
        match result {
            Err(error) => show_runtime_error(&error),
            Ok(()) => {
                if let Some(id) = announced {
                    accessibility::announce_control(
                        window,
                        accessibility::ControlEvent::Value,
                        &id,
                    );
                }
            }
        }
    }
}

/// Applies an editing key to the focused field.
///
/// Shift extends the selection, Ctrl drives the clipboard and undo instead of
/// moving the caret, and Escape hands the keyboard back to the window.
pub(crate) unsafe fn handle_text_input_key(window: HWND, key: u32) {
    unsafe {
        let control = key_down(VK_CONTROL);
        let shift = key_down(VK_SHIFT);
        let result = match key {
            value if value == VK_BACK.0 as u32 => delete_before_caret(control),
            value if value == VK_DELETE.0 as u32 => delete_after_caret(control),
            value if value == VK_LEFT.0 as u32 => move_caret(-1, shift, control),
            value if value == VK_RIGHT.0 as u32 => move_caret(1, shift, control),
            value if value == VK_HOME.0 as u32 => move_caret_to(0, shift),
            value if value == VK_END.0 as u32 => move_caret_to(usize::MAX, shift),
            value if control && value == VK_A.0 as u32 => select_all_focused_text(),
            value if control && value == VK_C.0 as u32 => copy_focused_selection(false),
            value if control && value == VK_X.0 as u32 => copy_focused_selection(true),
            value if control && value == VK_V.0 as u32 => paste_into_focused_text(),
            value if control && value == VK_Z.0 as u32 => undo_focused_text(),
            value if control && value == VK_Y.0 as u32 => redo_focused_text(),
            // Escape gives the keyboard back to the window, so the next one closes
            // the wizard the way it does everywhere else.
            0x1B => focus_text_input(window, None, 0),
            _ => Ok(()),
        };
        if let Err(error) = result {
            show_runtime_error(&error);
        } else {
            // Backspace, delete, paste, cut, undo and redo can all change what the
            // field holds; the keys that only move the caret change nothing, and the
            // announcement is made once per change rather than once per key.
            announce_typed_text(window);
            let _ = InvalidateRect(Some(window), None, false);
            let _ = UpdateWindow(window);
        }
    }
}

/// Whether `key` is held down right now, which is how a modifier arrives.
pub(crate) fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) as u16 & 0x8000 != 0 }
}

/// Runs `edit` against the focused field's text and caret, then republishes it.
///
/// A selection is removed first and the caret moves to its start, so whatever
/// the caller inserts replaces the selected text the way any edit control
/// behaves. `typing` marks a keystroke that inserts a character, which lets a
/// run of them undo together.
fn edit_focused_text(typing: bool, edit: impl FnOnce(&mut String, usize) -> usize) -> Result<()> {
    update_runtime(|state| {
        let Some(id) = state.interaction.focused_text_input.clone() else {
            return Ok(());
        };
        state.interaction.remember_for_undo(typing);
        state.interaction.remove_selection();
        let caret = state.interaction.caret_index;
        let text = state.interaction.text_input_values.entry(id).or_default();
        let caret = edit(text, caret);
        state.interaction.caret_index = caret;
        // Typing restarts the blink so the caret is visible while keys arrive.
        state.interaction.caret_visible = true;
        Ok(())
    })
}

/// Removes the selection, or the text before the caret when none is set.
///
/// A selection is removed on its own: backspacing into it must not also eat the
/// character that was sitting in front of the range. With `whole_word` the key
/// takes the word before the caret, which is what Ctrl+Backspace does.
fn delete_before_caret(whole_word: bool) -> Result<()> {
    update_runtime(|state| {
        state.interaction.remember_for_undo(false);
        if state.interaction.remove_selection() {
            state.interaction.caret_visible = true;
            return Ok(());
        }
        let Some(id) = state.interaction.focused_text_input.clone() else {
            return Ok(());
        };
        let caret = state.interaction.caret_index;
        if caret == 0 {
            return Ok(());
        }
        let text = state.interaction.text_input_values.entry(id).or_default();
        let index = byte_index(text, caret);
        let start_at = if whole_word {
            word_start_before(text, caret)
        } else {
            caret - 1
        };
        let start = byte_index(text, start_at);
        text.replace_range(start..index, "");
        state.interaction.caret_index = start_at;
        state.interaction.caret_visible = true;
        Ok(())
    })
}

/// Where Ctrl+Backspace starts removing: the whitespace in front of the caret
/// first, and then the run before it.
///
/// A separator stands alone the same way it does for `word_range`, so the key
/// removes one path separator rather than the punctuation around it.
pub(crate) fn word_start_before(text: &str, caret: usize) -> usize {
    let characters: Vec<char> = text.chars().collect();
    let mut index = caret.min(characters.len());
    while index > 0 && characters[index - 1].is_whitespace() {
        index -= 1;
    }
    if index == 0 {
        return 0;
    }
    if !is_word_character(characters[index - 1]) {
        return index - 1;
    }
    while index > 0 && is_word_character(characters[index - 1]) {
        index -= 1;
    }
    index
}

/// Where Ctrl+Delete stops removing, mirroring `word_start_before`.
pub(crate) fn word_end_after(text: &str, caret: usize) -> usize {
    let characters: Vec<char> = text.chars().collect();
    let count = characters.len();
    let mut index = caret.min(count);
    while index < count && characters[index].is_whitespace() {
        index += 1;
    }
    if index == count {
        return count;
    }
    if !is_word_character(characters[index]) {
        return index + 1;
    }
    while index < count && is_word_character(characters[index]) {
        index += 1;
    }
    index
}

/// Removes the selection, or the text after the caret when none is set.
///
/// With `whole_word` the key takes the word after the caret and the whitespace
/// in front of it, which is what Ctrl+Delete does.
fn delete_after_caret(whole_word: bool) -> Result<()> {
    update_runtime(|state| {
        state.interaction.remember_for_undo(false);
        if state.interaction.remove_selection() {
            state.interaction.caret_visible = true;
            return Ok(());
        }
        let Some(id) = state.interaction.focused_text_input.clone() else {
            return Ok(());
        };
        let caret = state.interaction.caret_index;
        let text = state.interaction.text_input_values.entry(id).or_default();
        let count = text.chars().count();
        if caret >= count {
            return Ok(());
        }
        let end_at = if whole_word {
            word_end_after(text, caret)
        } else {
            caret + 1
        };
        let (start, end) = (byte_index(text, caret), byte_index(text, end_at));
        text.replace_range(start..end, "");
        state.interaction.caret_visible = true;
        Ok(())
    })
}

/// Selects the whole focused field, the way Ctrl+A does everywhere else.
fn select_all_focused_text() -> Result<()> {
    update_runtime(|state| {
        let Some(id) = state.interaction.focused_text_input.clone() else {
            return Ok(());
        };
        let count = state
            .interaction
            .text_input_values
            .get(&id)
            .map(|text| text.chars().count())
            .unwrap_or(0);
        state.interaction.selection_anchor = Some(0);
        state.interaction.caret_index = count;
        state.interaction.caret_visible = true;
        state.interaction.typing_run = false;
        Ok(())
    })
}

/// Moves the caret, extending the selection when asked.
///
/// A plain arrow key that meets an existing selection collapses it to the end
/// the key points at instead of moving past it, which is what a native edit
/// control does. With `whole_word` the caret jumps over a word instead of one
/// character, which is what Ctrl+Left and Ctrl+Right do.
fn move_caret(delta: i32, extend: bool, whole_word: bool) -> Result<()> {
    update_runtime(|state| {
        let Some(id) = state.interaction.focused_text_input.clone() else {
            return Ok(());
        };
        let text = state
            .interaction
            .text_input_values
            .get(&id)
            .cloned()
            .unwrap_or_default();
        let count = text.chars().count();
        if !extend && let Some((start, end)) = state.interaction.selection_range() {
            state.interaction.clear_selection();
            state.interaction.caret_index = if delta < 0 { start } else { end };
            state.interaction.caret_visible = true;
            state.interaction.typing_run = false;
            return Ok(());
        }
        let caret = state.interaction.caret_index;
        let moved = if whole_word {
            if delta < 0 {
                word_start_before(&text, caret)
            } else {
                word_end_after(&text, caret)
            }
        } else {
            (caret as i32 + delta).clamp(0, count as i32) as usize
        };
        extend_selection_to(state, moved, extend);
        Ok(())
    })
}

/// Moves the caret to `index`, extending the selection when asked.
fn move_caret_to(index: usize, extend: bool) -> Result<()> {
    update_runtime(|state| {
        let Some(id) = state.interaction.focused_text_input.clone() else {
            return Ok(());
        };
        let count = state
            .interaction
            .text_input_values
            .get(&id)
            .map(|text| text.chars().count())
            .unwrap_or(0);
        if !extend && let Some((start, end)) = state.interaction.selection_range() {
            state.interaction.clear_selection();
            state.interaction.caret_index = if index == 0 { start } else { end };
            state.interaction.caret_visible = true;
            state.interaction.typing_run = false;
            return Ok(());
        }
        extend_selection_to(state, index.min(count), extend);
        Ok(())
    })
}

/// Moves the caret, remembering where the selection started when extending.
fn extend_selection_to(state: &mut RuntimeState, caret: usize, extend: bool) {
    if extend {
        state
            .interaction
            .selection_anchor
            .get_or_insert(state.interaction.caret_index);
    } else {
        state.interaction.clear_selection();
    }
    state.interaction.caret_index = caret;
    state.interaction.caret_visible = true;
    state.interaction.typing_run = false;
}

/// Byte offset of character `index`, so multi-byte text edits in the right place.
pub(crate) fn byte_index(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map(|(offset, _)| offset)
        .unwrap_or(text.len())
}

/// The selected text of the focused field, if there is a selection.
fn focused_selection() -> Option<String> {
    let state = UI.get()?.lock().ok()?;
    let id = state.interaction.focused_text_input.as_deref()?;
    let (start, end) = state.interaction.selection_range()?;
    let text = state.interaction.text_input_values.get(id)?;
    Some(
        text.chars()
            .skip(start)
            .take(end - start)
            .collect::<String>(),
    )
}

/// Puts the selected text on the clipboard, and removes it for a cut.
fn copy_focused_selection(cut: bool) -> Result<()> {
    let Some(selected) = focused_selection() else {
        return Ok(());
    };
    if selected.is_empty() {
        return Ok(());
    }
    // The clipboard is written first: a cut that cannot reach the clipboard
    // must not lose the text it was supposed to copy.
    unsafe { write_clipboard_text(&selected)? };
    if cut {
        edit_focused_text(false, |_, caret| caret)?;
    }
    Ok(())
}

/// Appends the clipboard text to the focused field, if the clipboard holds text.
fn paste_into_focused_text() -> Result<()> {
    let Some(pasted) = (unsafe { read_clipboard_text() }) else {
        return Ok(());
    };
    if pasted.is_empty() {
        return Ok(());
    }
    edit_focused_text(false, |text, caret| {
        let index = byte_index(text, caret);
        text.insert_str(index, &pasted);
        caret + pasted.chars().count()
    })
}

/// Steps back through the edits of this run, newest first.
fn undo_focused_text() -> Result<()> {
    update_runtime(|state| {
        let Some(id) = state.interaction.focused_text_input.clone() else {
            return Ok(());
        };
        let Some(previous) = state.interaction.undo_stack.pop() else {
            return Ok(());
        };
        let current = state
            .interaction
            .text_input_values
            .get(&id)
            .cloned()
            .unwrap_or_default();
        state.interaction.redo_stack.push(TextSnapshot {
            id: id.clone(),
            text: current,
            caret: state.interaction.caret_index,
        });
        restore_snapshot(&mut state.interaction, &previous);
        Ok(())
    })
}

/// Replays an edit that Ctrl+Z took back.
fn redo_focused_text() -> Result<()> {
    update_runtime(|state| {
        let Some(id) = state.interaction.focused_text_input.clone() else {
            return Ok(());
        };
        let Some(next) = state.interaction.redo_stack.pop() else {
            return Ok(());
        };
        let current = state
            .interaction
            .text_input_values
            .get(&id)
            .cloned()
            .unwrap_or_default();
        state.interaction.undo_stack.push(TextSnapshot {
            id: id.clone(),
            text: current,
            caret: state.interaction.caret_index,
        });
        restore_snapshot(&mut state.interaction, &next);
        Ok(())
    })
}

/// Puts a remembered value and caret back into the focused field.
pub(crate) fn restore_snapshot(interaction: &mut InteractionState, snapshot: &TextSnapshot) {
    interaction
        .text_input_values
        .insert(snapshot.id.clone(), snapshot.text.clone());
    let count = snapshot.text.chars().count();
    // The remembered caret is clamped, not trusted: the field may have been
    // shortened by an edit that happened after the snapshot was taken.
    interaction.caret_index = snapshot.caret.min(count);
    interaction.clear_selection();
    interaction.caret_visible = true;
    interaction.typing_run = false;
}

unsafe fn read_clipboard_text() -> Option<String> {
    unsafe {
        let window = UI
            .get()
            .and_then(|state| state.lock().ok())
            .map(|state| state.window)
            .unwrap_or(0);
        OpenClipboard(Some(HWND(window as *mut _))).ok()?;
        let text = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            if handle.is_invalid() {
                return None;
            }
            // The clipboard owns this memory until it is closed, so the handle is
            // locked and read but never freed here.
            let pointer = GlobalLock(HGLOBAL(handle.0)) as *const u16;
            if pointer.is_null() {
                return None;
            }
            let max_units = GlobalSize(HGLOBAL(handle.0)) / std::mem::size_of::<u16>();
            let mut length = 0usize;
            // SAFETY: GlobalLock returned a valid non-null pointer to at least
            // max_units u16 elements owned by the clipboard until GlobalUnlock.
            while length < max_units && *pointer.add(length) != 0 {
                length += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(pointer, length));
            let _ = GlobalUnlock(HGLOBAL(handle.0));
            Some(text)
        })();
        let _ = CloseClipboard();
        text
    }
}

/// Replaces the clipboard with `text`.
///
/// The buffer is handed to the clipboard, which owns it from then on; the
/// handle is only freed here when the handover fails.
unsafe fn write_clipboard_text(text: &str) -> Result<()> {
    unsafe {
        if text.is_empty() {
            return Ok(());
        }
        let window = UI
            .get()
            .and_then(|state| state.lock().ok())
            .map(|state| state.window)
            .unwrap_or(0);
        let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        OpenClipboard(Some(HWND(window as *mut _))).context("failed to open the clipboard")?;
        let result = (|| -> Result<()> {
            EmptyClipboard()?;
            let handle = GlobalAlloc(GMEM_MOVEABLE, utf16.len() * std::mem::size_of::<u16>())?;
            let pointer = GlobalLock(handle);
            if pointer.is_null() {
                let _ = GlobalFree(Some(handle));
                bail!("failed to lock the clipboard buffer");
            }
            // SAFETY: GlobalAlloc succeeded for utf16.len() * size_of::<u16>() bytes
            // and pointer is non-null from GlobalLock until GlobalUnlock.
            std::ptr::copy_nonoverlapping(utf16.as_ptr(), pointer.cast::<u16>(), utf16.len());
            let _ = GlobalUnlock(handle);
            if SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(handle.0))).is_err() {
                let _ = GlobalFree(Some(handle));
                bail!("failed to place text on the clipboard");
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}
