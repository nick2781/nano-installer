//! System primitives: environment, drives, dialogs, elevation, and the
//! manifest-driven uninstall a script can call mid-step.

use rhai::{Array, Dynamic, Engine, Map};
use std::path::PathBuf;

use super::context::{ScriptContext, json_to_dynamic, log};
use crate::install;

/// Registers the primitives that only ask the machine a question.
///
/// A page hook runs with these and with the other reading primitives: it may
/// look at the environment, the drives, and the project's own configuration
/// before choosing a page, and it can neither set a variable nor ask the user
/// anything -- those belong to a task, and one is not running.
pub(super) fn register_queries(engine: &mut Engine, context: ScriptContext) {
    engine.register_fn("get_env", |name: &str| -> String {
        std::env::var(name).unwrap_or_default()
    });

    engine.register_fn("get_drives", || -> rhai::Array {
        let mut drives = rhai::Array::new();
        let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
        for index in 0..26u32 {
            if mask & (1 << index) == 0 {
                continue;
            }
            let root = format!("{}:\\", (b'A' + index as u8) as char);
            let wide = crate::install::wide(&root);
            let kind = unsafe {
                windows::Win32::Storage::FileSystem::GetDriveTypeW(windows::core::PCWSTR(
                    wide.as_ptr(),
                ))
            };
            // Fixed disks only: removable media and network shares are not
            // where a product keeps its game data.
            if kind == windows::Win32::System::WindowsProgramming::DRIVE_FIXED {
                drives.push(Dynamic::from(root));
            }
        }
        drives
    });

    engine.register_fn("get_drive_space", |drive: &str| -> rhai::Array {
        let wide = crate::install::wide(drive);
        let mut free = 0u64;
        let mut total = 0u64;
        let status = unsafe {
            windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                windows::core::PCWSTR(wide.as_ptr()),
                Some(&mut free),
                Some(&mut total),
                None,
            )
        };
        match status {
            Ok(()) => vec![Dynamic::from(free as i64), Dynamic::from(total as i64)],
            Err(error) => {
                log("warn", &format!("cannot query {drive}: {error}"));
                Vec::new()
            }
        }
    });

    let c = context.clone();
    engine.register_fn("get_config_value", move |path: &str| -> Dynamic {
        c.config_value(path)
            .map(json_to_dynamic)
            .unwrap_or(Dynamic::UNIT)
    });

    engine.register_fn("get_current_exe", || -> String {
        std::env::current_exe()
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default()
    });

    engine.register_fn("get_exe_dir", || -> String {
        std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(PathBuf::from))
            .map(|path| path.to_string_lossy().to_string())
            .unwrap_or_default()
    });

    let c = context.clone();
    engine.register_fn("is_elevated", move || -> bool {
        let _ = &c;
        crate::shell::is_elevated()
    });

    engine.register_fn("regex_captures", |pattern: &str, text: &str| -> Array {
        match regex_captures(pattern, text) {
            Ok(groups) => groups.into_iter().map(Dynamic::from).collect(),
            Err(error) => {
                log(
                    "warn",
                    &format!("regex_captures `{pattern}` failed: {error}"),
                );
                Array::new()
            }
        }
    });

    engine.register_fn("url_encode", |text: &str| -> String { url_encode(text) });

    engine.register_fn("generate_uuid", || -> String {
        generate_uuid_v4().unwrap_or_default()
    });

    engine.register_fn("get_os_version", || -> Map { os_version_map() });

    engine.register_fn("parse_json", |raw: &str| -> Dynamic {
        match serde_json::from_str::<serde_json::Value>(raw) {
            Ok(value) => json_to_dynamic(&value),
            Err(error) => {
                log("warn", &format!("parse_json failed: {error}"));
                Dynamic::UNIT
            }
        }
    });

    engine.register_fn("get_screen_resolution", || -> Map {
        let width = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
            )
        };
        let height = unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
            )
        };
        let mut map = Map::new();
        map.insert("width".into(), Dynamic::from(i64::from(width)));
        map.insert("height".into(), Dynamic::from(i64::from(height)));
        map
    });
}

pub(super) fn regex_captures(pattern: &str, text: &str) -> Result<Vec<String>, regex::Error> {
    let compiled = regex::Regex::new(pattern)?;
    let Some(caps) = compiled.captures(text) else {
        return Ok(Vec::new());
    };
    Ok((0..caps.len())
        .map(|idx| caps.get(idx).map(|m| m.as_str()).unwrap_or("").to_string())
        .collect())
}

pub(super) fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(super) fn generate_uuid_v4() -> anyhow::Result<String> {
    let mut bytes = [0u8; 16];
    crate::net::random_bytes(&mut bytes)?;
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    ))
}

fn os_version_map() -> Map {
    let mut map = Map::new();
    let key = install::parse_registry_key(r"HKLM64\SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let (major, minor, build, ubr, product_name) = match key {
        Ok(key) => {
            let major = key
                .read_text("CurrentMajorVersionNumber")
                .ok()
                .flatten()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(10);
            let minor = key
                .read_text("CurrentMinorVersionNumber")
                .ok()
                .flatten()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0);
            let build = key
                .read_text("CurrentBuildNumber")
                .ok()
                .flatten()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0);
            let ubr = key
                .read_text("UBR")
                .ok()
                .flatten()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0);
            let product_name = key
                .read_string("ProductName")
                .ok()
                .flatten()
                .unwrap_or_default();
            (major, minor, build, ubr, product_name)
        }
        Err(_) => (10, 0, 0, 0, String::new()),
    };
    map.insert("major".into(), Dynamic::from(major));
    map.insert("minor".into(), Dynamic::from(minor));
    map.insert("build".into(), Dynamic::from(build));
    map.insert("ubr".into(), Dynamic::from(ubr));
    map.insert(
        "version".into(),
        Dynamic::from(format!("{major}.{minor}.{build}")),
    );
    map.insert("product_name".into(), Dynamic::from(product_name));
    map
}

pub(super) fn register(engine: &mut Engine, context: ScriptContext) {
    register_queries(engine, context.clone());

    let c = context.clone();
    engine.register_fn("set_env", move |name: &str, value: &str| -> bool {
        set_user_environment(&c, name, value)
    });

    let c = context.clone();
    engine.register_fn("remove_env", move |name: &str| -> bool {
        clear_user_environment(&c, name)
    });

    engine.register_fn("shell_notify", crate::shell::notify_shell);

    let c = context.clone();
    engine.register_fn("show_message", move |title: &str, message: &str| {
        let title = c.resolve_ui_text(title);
        let message = c.resolve_ui_text(message);
        // The product's own dialog carries its skin and stays with the wizard,
        // which is what a person is looking at; a run with nothing to draw in
        // keeps the system box it used before.
        if crate::show_script_message(&title, &message) {
            return;
        }
        message_box(
            &title,
            &message,
            windows::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION,
        );
    });

    let c = context.clone();
    engine.register_fn("show_error", move |title: &str, message: &str| {
        let title = c.resolve_ui_text(title);
        let message = c.resolve_ui_text(message);
        if crate::show_script_message(&title, &message) {
            return;
        }
        message_box(
            &title,
            &message,
            windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
        );
    });

    let c = context.clone();
    engine.register_fn("ask_yes_no", move |title: &str, message: &str| -> bool {
        let title = c.resolve_ui_text(title);
        let message = c.resolve_ui_text(message);
        // A silent run cannot wait for an answer, and the safe answer to "may I
        // do this" is no, so the question is recorded and declined.
        if crate::silent_mode() {
            log(
                "warn",
                &format!("{title}: {message} (no answer during a windowless run; treated as No)"),
            );
            return false;
        }
        if let Some(answer) = crate::ask_script_question(&title, &message) {
            return answer;
        }
        // A project that ships no dialog layout keeps the system question,
        // because the alternative is a question nothing can draw.
        let result = unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                crate::runtime_window().ok(),
                &windows::core::HSTRING::from(message),
                &windows::core::HSTRING::from(title),
                windows::Win32::UI::WindowsAndMessaging::MB_YESNO
                    | windows::Win32::UI::WindowsAndMessaging::MB_ICONQUESTION,
            )
        };
        result == windows::Win32::UI::WindowsAndMessaging::IDYES
    });

    let c = context.clone();
    engine.register_fn(
        "show_dialog",
        move |title: &str, message: &str, buttons: Array| -> String {
            let title = c.resolve_ui_text(title);
            let message = c.resolve_ui_text(message);
            let mut parsed = parse_dialog_buttons(buttons);
            for button in &mut parsed {
                button.label = c.resolve_ui_text(&button.label);
            }
            if parsed.is_empty() {
                return String::new();
            }
            if crate::silent_mode() {
                log(
                    "warn",
                    &format!("{title}: {message} (no answer during a windowless run; returning empty button id)"),
                );
                return String::new();
            }
            if let Some(chosen) = crate::show_script_dialog(&title, &message, parsed.clone()) {
                return chosen;
            }
            // Fallback when running without GPUI dialog chrome: map 1-3 buttons
            // to standard Windows MessageBoxW styles.
            let style = match parsed.len() {
                1 => windows::Win32::UI::WindowsAndMessaging::MB_OK,
                2 => windows::Win32::UI::WindowsAndMessaging::MB_YESNO,
                _ => windows::Win32::UI::WindowsAndMessaging::MB_YESNOCANCEL,
            };
            let result = unsafe {
                windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    crate::runtime_window().ok(),
                    &windows::core::HSTRING::from(message),
                    &windows::core::HSTRING::from(title),
                    style | windows::Win32::UI::WindowsAndMessaging::MB_ICONQUESTION,
                )
            };
            match result {
                windows::Win32::UI::WindowsAndMessaging::IDOK
                | windows::Win32::UI::WindowsAndMessaging::IDYES => parsed[0].id.clone(),
                windows::Win32::UI::WindowsAndMessaging::IDNO => parsed
                    .get(1)
                    .map(|b| b.id.clone())
                    .unwrap_or_default(),
                windows::Win32::UI::WindowsAndMessaging::IDCANCEL => parsed
                    .get(2)
                    .or_else(|| parsed.last())
                    .map(|b| b.id.clone())
                    .unwrap_or_default(),
                _ => String::new(),
            }
        },
    );

    let c = context.clone();
    engine.register_fn(
        "run_tracked_uninstall",
        move |start: f64, end: f64| -> bool { tracked_uninstall(&c, start, end) },
    );
}

/// The key Windows keeps a user's environment variables in.
const USER_ENVIRONMENT_KEY: &str = r"HKCU\Environment";

/// Writes one of the user's own environment variables.
///
/// Later processes read it from there, which is why the write goes to the
/// registry rather than to this process: a variable a setup exports into its own
/// environment dies with the setup. The key belongs to Windows and every other
/// product on the machine, so the manifest records the value alone.
fn set_user_environment(context: &ScriptContext, name: &str, value: &str) -> bool {
    let name = name.trim();
    if name.is_empty() {
        log("error", "set_env needs the name of a variable");
        return false;
    }
    let Some(key) = super::api_registry::split(USER_ENVIRONMENT_KEY) else {
        return false;
    };
    if let Err(error) = key.write_string(name, value) {
        log("error", &format!("set_env {name} failed: {error:#}"));
        return false;
    }
    context.record_registry_write(USER_ENVIRONMENT_KEY, name);
    // A process started from Explorer inherits the environment block Explorer
    // cached when it started, so Explorer is told the block changed.
    crate::shell::notify_shell();
    true
}

/// Removes one of the user's own environment variables.
///
/// The value is forgotten as well, so an uninstall does not replay a removal of
/// something the script already took away.
fn clear_user_environment(context: &ScriptContext, name: &str) -> bool {
    let name = name.trim();
    let Some(key) = super::api_registry::split(USER_ENVIRONMENT_KEY) else {
        return false;
    };
    if let Err(error) = key.delete_value(name) {
        log("error", &format!("remove_env {name} failed: {error:#}"));
        return false;
    }
    let mut state = context.state();
    state.registry_values.retain(|(recorded, recorded_name)| {
        !(recorded == USER_ENVIRONMENT_KEY && recorded_name == name)
    });
    crate::shell::notify_shell();
    true
}

/// Replays the manifest the way an uninstall does, between two progress marks.
///
/// The script calls this instead of the library's own removal, so it stays in
/// charge of ordering; the driver skips its fallback once this has run.
fn tracked_uninstall(context: &ScriptContext, start: f64, end: f64) -> bool {
    if context.mode() != super::Mode::Uninstall {
        log(
            "error",
            "run_tracked_uninstall is only available while uninstalling",
        );
        return false;
    }
    let manifest = context.manifest().clone();
    let destination = context.install_path();
    let config = context.config().clone();
    let span = (end - start).max(0.0);
    context.progress(start);
    install::remove_recorded_artifacts(&manifest);
    context.progress(start + span * 0.34);
    if !context.keep_data()
        && let Err(error) = install::remove_user_data(&config)
    {
        log("error", &format!("cannot remove user data: {error:#}"));
        return false;
    }
    context.progress(start + span * 0.67);
    if let Err(error) = install::remove_installed_files(&destination, &manifest) {
        log(
            "error",
            &format!("cannot remove installed files: {error:#}"),
        );
        return false;
    }
    context.state().tracked_uninstall = true;
    context.progress(end);
    true
}

/// Shows a box on behalf of a project script.
///
/// This is the fallback for a run with nothing to draw the product's own dialog
/// in: a silent run, a script that runs before the window exists, or a project
/// that ships no dialog layout. The box is owned by the installer window, so a
/// message a script raises cannot sink behind the wizard that raised it.
fn message_box(
    title: &str,
    message: &str,
    icon: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE,
) {
    // A windowless run has no one to click OK, so the message goes to the log
    // the run already keeps instead of to a box nothing can dismiss.
    if crate::silent_mode() {
        log("info", &format!("{title}: {message}"));
        return;
    }
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            crate::runtime_window().ok(),
            &windows::core::HSTRING::from(message),
            &windows::core::HSTRING::from(title),
            windows::Win32::UI::WindowsAndMessaging::MB_OK | icon,
        );
    }
}

fn parse_dialog_buttons(items: Array) -> Vec<crate::DialogButton> {
    let mut out = Vec::new();
    for item in items {
        if let Some(map) = item.clone().try_cast::<Map>() {
            let id = map
                .get("id")
                .and_then(|v| v.clone().into_string().ok())
                .unwrap_or_default();
            let label = map
                .get("label")
                .and_then(|v| v.clone().into_string().ok())
                .unwrap_or_else(|| id.clone());
            if id.trim().is_empty() && label.trim().is_empty() {
                continue;
            }
            let variant = match map
                .get("variant")
                .and_then(|v| v.clone().into_string().ok())
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "primary" => crate::ui_schema::ButtonVariant::Primary,
                "outline" => crate::ui_schema::ButtonVariant::Outline,
                "ghost" => crate::ui_schema::ButtonVariant::Ghost,
                "danger" => crate::ui_schema::ButtonVariant::Danger,
                _ => crate::ui_schema::ButtonVariant::Secondary,
            };
            out.push(crate::DialogButton {
                id: if id.is_empty() { label.clone() } else { id },
                label,
                variant,
            });
        } else if let Ok(text) = item.into_string() {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                out.push(crate::DialogButton {
                    id: trimmed.to_string(),
                    label: trimmed.to_string(),
                    variant: crate::ui_schema::ButtonVariant::Secondary,
                });
            }
        }
    }
    out
}
