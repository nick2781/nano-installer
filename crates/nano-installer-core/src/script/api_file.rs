//! File and payload primitives.
//!
//! Deployment reuses `install::extract_payload`, so a script deploys through
//! exactly the same stubbed extraction, conflict checks, and staging the
//! built-in flow uses. Every write is journaled first, so a script that fails
//! half way through still rolls back cleanly.

use rhai::Engine;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use super::context::{ScriptContext, checked_delete_target, log};
use crate::{install, shell};

/// Registers the primitives that only look at the machine.
///
/// A page hook runs with these and with the other reading primitives: it can
/// ask whether a file is there before sending the wizard to the page that
/// installs over it, and it cannot write anything, because no primitive that
/// writes is registered against it.
pub(super) fn register_queries(engine: &mut Engine) {
    engine.register_fn("file_exists", |path: &str| -> bool {
        Path::new(path).exists()
    });

    engine.register_fn("is_dir", |path: &str| -> bool { Path::new(path).is_dir() });

    engine.register_fn("get_file_size", |path: &str| -> i64 {
        std::fs::metadata(path)
            .map(|metadata| metadata.len() as i64)
            .unwrap_or(-1)
    });

    engine.register_fn("read_text_file", |path: &str| -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    });

    engine.register_fn("list_dir", |path: &str| -> rhai::Array {
        let mut entries = rhai::Array::new();
        let Ok(reader) = std::fs::read_dir(path) else {
            return entries;
        };
        for entry in reader.flatten() {
            entries.push(rhai::Dynamic::from(
                entry.file_name().to_string_lossy().to_string(),
            ));
        }
        entries
    });

    engine.register_fn("path_join", |base: &str, child: &str| -> String {
        Path::new(base).join(child).to_string_lossy().to_string()
    });

    engine.register_fn("path_parent", |path: &str| -> String {
        Path::new(path)
            .parent()
            .map(|parent| parent.to_string_lossy().to_string())
            .unwrap_or_default()
    });

    engine.register_fn("path_filename", |path: &str| -> String {
        Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    });

    engine.register_fn("get_temp_path", || -> String {
        std::env::temp_dir().to_string_lossy().to_string()
    });

    engine.register_fn("get_known_folder", |name: &str| -> String {
        match shell::known_folder_by_name(name) {
            Ok(path) => path.to_string_lossy().to_string(),
            Err(error) => {
                log(
                    "warn",
                    &format!("get_known_folder `{name}` failed: {error:#}"),
                );
                String::new()
            }
        }
    });

    engine.register_fn("is_file_locked", |path: &str| -> bool {
        is_file_locked(Path::new(path))
    });

    engine.register_fn(
        "read_ini",
        |path: &str, section: &str, key: &str| -> String {
            read_ini_value(Path::new(path), section, key).unwrap_or_default()
        },
    );
}

/// Returns true when an existing file is currently held open by another handle
/// (such as a running executable or locked database file).
pub(super) fn is_file_locked(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).share_mode(0);
    if !metadata.permissions().readonly() {
        options.write(true);
    }
    match options.open(path) {
        Ok(_) => false,
        Err(error) => matches!(error.raw_os_error(), Some(32 | 33)),
    }
}

/// Reads a single INI value (case-insensitive section and key), supporting both
/// UTF-8 (with or without BOM) and UTF-16LE/BE BOM files.
pub(super) fn read_ini_value(path: &Path, section: &str, key: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let text = decode_ini_text(&bytes);
    parse_ini_value(&text, section, key)
}

fn decode_ini_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(trimmed).into_owned()
}

pub(super) fn parse_ini_value(text: &str, section: &str, key: &str) -> Option<String> {
    let target_section = section.trim();
    let target_key = key.trim();
    let mut current_section = String::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[')
            && let Some(end) = rest.find(']')
        {
            current_section = rest[..end].trim().to_string();
            continue;
        }
        if !current_section.eq_ignore_ascii_case(target_section) {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if !k.trim().eq_ignore_ascii_case(target_key) {
            continue;
        }
        let value = v.trim();
        let unquoted = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
            .unwrap_or(value);
        return Some(unquoted.to_string());
    }
    None
}

pub(super) fn register(engine: &mut Engine, context: ScriptContext) {
    register_queries(engine);

    let c = context.clone();
    engine.register_fn("extract_payload", move || -> bool {
        extract(&c, 0.0, 100.0)
    });
    let c = context.clone();
    engine.register_fn(
        "extract_payload_with_progress",
        move |start: f64, end: f64| -> bool { extract(&c, start, end) },
    );

    let c = context.clone();
    engine.register_fn("copy_uninstaller", move || -> bool {
        let name = c.config()["output"]["uninstaller_name"]
            .as_str()
            .unwrap_or("uninst.exe")
            .to_string();
        let target = c.install_path().join(&name);
        let contents = match c.bundle().read_file(&format!("runtime/{name}")) {
            Ok(contents) => contents,
            Err(error) => {
                log("error", &format!("cannot read the uninstaller: {error:#}"));
                return false;
            }
        };
        match write(&c, &target, &contents) {
            Ok(()) => true,
            Err(error) => {
                log("error", &format!("copy_uninstaller failed: {error:#}"));
                false
            }
        }
    });

    let c = context.clone();
    engine.register_fn("write_file", move |path: &str, contents: &str| -> bool {
        match write(&c, Path::new(path), contents.as_bytes()) {
            Ok(()) => true,
            Err(error) => {
                log("error", &format!("write_file {path} failed: {error:#}"));
                false
            }
        }
    });

    let c = context.clone();
    engine.register_fn("create_dir", move |path: &str| -> bool {
        let target = PathBuf::from(path);
        if let Err(error) = c.record_write(&target) {
            log("error", &format!("cannot journal {path}: {error:#}"));
            return false;
        }
        match std::fs::create_dir_all(&target) {
            Ok(()) => true,
            Err(error) => {
                log("error", &format!("create_dir {path} failed: {error}"));
                false
            }
        }
    });

    engine.register_fn("delete_dir", |path: &str| -> bool {
        let target = match checked_delete_target(path) {
            Ok(target) => target,
            Err(error) => {
                log("error", &format!("delete_dir refused: {error:#}"));
                return false;
            }
        };
        // A script cleaning up its own leftovers must never fail the
        // uninstall, so a missing directory is already the wanted outcome.
        match std::fs::remove_dir_all(&target) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Err(error) => {
                log("warn", &format!("delete_dir {path} failed: {error}"));
                false
            }
        }
    });

    let c = context.clone();
    engine.register_fn("delete_file", move |path: &str| -> bool {
        let target = PathBuf::from(path);
        if let Err(error) = c.record_write(&target) {
            log("error", &format!("cannot journal {path}: {error:#}"));
            return false;
        }
        match std::fs::remove_file(&target) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Err(error) => {
                log("warn", &format!("delete_file {path} failed: {error}"));
                false
            }
        }
    });

    let c = context.clone();
    engine.register_fn("copy_file", move |source: &str, target: &str| -> bool {
        let target_path = PathBuf::from(target);
        if let Err(error) = c.record_write(&target_path) {
            log("error", &format!("cannot journal {target}: {error:#}"));
            return false;
        }
        match std::fs::copy(source, &target_path) {
            Ok(_) => true,
            Err(error) => {
                log(
                    "error",
                    &format!("copy_file {source} -> {target} failed: {error}"),
                );
                false
            }
        }
    });

    let c = context.clone();
    engine.register_fn("get_tools_dir", move || -> String { tools(&c) });

    engine.register_fn("sleep_ms", |milliseconds: i64| {
        std::thread::sleep(std::time::Duration::from_millis(milliseconds.max(0) as u64));
    });
}

/// Unpacks the tools a project bundled and returns the directory holding them.
///
/// A project that bundles none, or asks for tools it left out, gets an empty
/// string and a warning in the log instead of a failure: the script decides what
/// to do without the program it hoped for.
fn tools(context: &ScriptContext) -> String {
    if let Some(directory) = context.tools_directory() {
        return directory.to_string_lossy().to_string();
    }
    let Some(stored) = context.config()["resources"]["tools_dir"].as_str() else {
        log(
            "warn",
            "get_tools_dir: the project bundles no resources.tools_dir",
        );
        return String::new();
    };
    let entries = match context.bundle().read_directory(stored) {
        Ok(entries) => entries,
        Err(error) => {
            log("error", &format!("get_tools_dir failed: {error:#}"));
            return String::new();
        }
    };
    if entries.is_empty() {
        log(
            "warn",
            &format!("get_tools_dir: the bundle carries nothing under {stored}"),
        );
        return String::new();
    }
    let directory = context.stage().join("tools");
    let prefix = format!("{}/", stored.trim_end_matches(['/', '\\']));
    for (name, contents) in &entries {
        let target = directory.join(name.strip_prefix(&prefix).unwrap_or(name));
        let Some(parent) = target.parent() else {
            continue;
        };
        if let Err(error) =
            std::fs::create_dir_all(parent).and_then(|()| std::fs::write(&target, contents))
        {
            log(
                "error",
                &format!("get_tools_dir cannot write {}: {error}", target.display()),
            );
            return String::new();
        }
    }
    context.set_tools_directory(directory.clone());
    directory.to_string_lossy().to_string()
}

/// Expands the payload into the installation directory.
fn extract(context: &ScriptContext, start: f64, end: f64) -> bool {
    let extracted = context.stage().join("files");
    let _ = std::fs::remove_dir_all(&extracted);
    let result = install::extract_payload(install::PayloadRequest {
        setup: context.setup(),
        bundle: context.bundle(),
        config: context.config(),
        destination: &context.install_path(),
        scratch: context.stage(),
        target: &extracted,
        components: context.components(),
        task: context.cancellation(),
    });
    let files = match result {
        Ok(files) => files,
        Err(error) => {
            log("error", &format!("payload extraction failed: {error:#}"));
            return false;
        }
    };
    if files.update {
        log(
            "info",
            &format!(
                "update package: {} file(s) verified in place, {} deployed",
                files.kept.len(),
                files.deployed.len()
            ),
        );
    }
    context.record_kept(&files.kept);
    if let Err(error) = deploy(context, &extracted, &files.deployed) {
        log("error", &format!("payload deployment failed: {error:#}"));
        return false;
    }
    context.progress(end.max(start));
    true
}

/// Copies the expanded payload into the destination, journaling each target.
fn deploy(context: &ScriptContext, extracted: &Path, files: &[PathBuf]) -> anyhow::Result<()> {
    let destination = context.install_path();
    for relative in files {
        let target = destination.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        context.record_write(&target)?;
        std::fs::copy(extracted.join(relative), &target)?;
    }
    Ok(())
}

/// Writes `contents` to `target`, recording the target first.
///
/// Shared with the plugin host: a plugin's own file write goes down this same
/// path, so what it writes is journaled for a rollback exactly like a script's.
pub(super) fn write(context: &ScriptContext, target: &Path, contents: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    context.record_write(target)?;
    std::fs::write(target, contents)?;
    Ok(())
}
