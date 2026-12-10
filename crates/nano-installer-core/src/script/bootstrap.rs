//! Pre-UI lifecycle bootstrap hook: `scripts/bootstrap.rhai`.
//!
//! When a project ships `scripts/bootstrap.rhai`, the runtime executes it once
//! before opening any window or running a silent task. This gives projects a
//! single composable mechanism to:
//!
//! - inspect arbitrary command-line arguments (`get_cli_args()`),
//! - acquire a named single-instance mutex (`try_acquire_mutex(name)`),
//! - choose a run mode (`set_run_mode("wizard" | "headless" | "auto_progress")`),
//! - pre-populate the target directory, locale, initial page, or log file,
//! - pass arbitrary key/value state to `pages.rhai`, `install.rhai`, and
//!   `uninstall.rhai` via `set_state` / `get_state`, or
//! - terminate early with an explicit exit code (`exit_with(code)`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use rhai::{Dynamic, Engine, EvalAltResult, Position, Scope};

use super::context::{PageEnvironment, ScriptContext, log, log_tail, reset_log};
use super::{Mode, api_download, api_file, api_process, api_registry, api_system};
use crate::{BundleIndex, install_log, shell};

/// The optional script executed before UI or silent task startup.
pub(crate) const BOOTSTRAP_SCRIPT: &str = "scripts/bootstrap.rhai";

/// Operation ceiling for startup bootstrap evaluation.
const MAX_BOOTSTRAP_OPERATIONS: u64 = 5_000_000;

/// How the runtime should proceed once `scripts/bootstrap.rhai` finishes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum RunMode {
    /// Standard interactive wizard starting on page 0 (or `initial_page`).
    #[default]
    Wizard,
    /// Windowless execution (equivalent to `--silent`, using bootstrap settings).
    Headless,
    /// Interactive window that opens directly on the progress page and starts
    /// the install/uninstall worker immediately.
    AutoProgress,
}

/// Directives collected from `scripts/bootstrap.rhai`.
#[derive(Clone, Debug, Default)]
pub(crate) struct BootstrapOutcome {
    pub(crate) run_mode: Option<RunMode>,
    pub(crate) initial_page: Option<String>,
    pub(crate) install_dir: Option<PathBuf>,
    pub(crate) locale: Option<String>,
    pub(crate) auto_launch_on_finish: bool,
    pub(crate) auto_close_on_finish: bool,
    pub(crate) shared_state: HashMap<String, String>,
    pub(crate) ui_images: HashMap<String, PathBuf>,
    pub(crate) exit_code: Option<i32>,
}

/// Runs `scripts/bootstrap.rhai` from `bundle` when present.
pub(crate) fn run_bootstrap(
    bundle: &BundleIndex,
    mode: Mode,
    cli_args: &[String],
) -> Result<BootstrapOutcome> {
    let config = bundle.read_config()?;
    let source = super::context::read_script(bundle, BOOTSTRAP_SCRIPT)?;
    run_bootstrap_source(config, mode, cli_args, &source)
}

/// Evaluates `source` as a bootstrap script against `config`, `mode`, and `cli_args`.
pub(crate) fn run_bootstrap_source(
    config: serde_json::Value,
    mode: Mode,
    cli_args: &[String],
    source: &str,
) -> Result<BootstrapOutcome> {
    let shared_state = Arc::new(Mutex::new(HashMap::<String, String>::new()));
    let query_ctx = ScriptContext::for_page(PageEnvironment {
        mode,
        config,
        install_path: PathBuf::new(),
        checkboxes: HashMap::new(),
        texts: HashMap::new(),
        choices: HashMap::new(),
        components: Vec::new(),
        shared_state: shared_state.clone(),
        cli_args: cli_args.to_vec(),
    });
    let outcome = Arc::new(Mutex::new(BootstrapOutcome::default()));
    let run_kind = match mode {
        Mode::Install => install_log::RunKind::Install,
        Mode::Uninstall => install_log::RunKind::Uninstall,
    };

    let mut engine = Engine::new();
    engine.set_max_operations(MAX_BOOTSTRAP_OPERATIONS);
    api_registry::register_queries(&mut engine);
    api_file::register_queries(&mut engine);
    api_system::register_queries(&mut engine, query_ctx);
    api_process::register_queries(&mut engine);
    api_download::register_queries(&mut engine);

    let mode_text = match mode {
        Mode::Install => "install",
        Mode::Uninstall => "uninstall",
    };
    engine.register_fn("get_mode", move || -> String { mode_text.to_string() });

    let args_owned = cli_args.to_vec();
    engine.register_fn("get_cli_args", move || -> rhai::Array {
        args_owned
            .iter()
            .map(|arg| Dynamic::from(arg.clone()))
            .collect()
    });

    engine.register_fn("get_system_locale", install_log::user_locale);

    engine.register_fn("expand_env", |value: &str| -> String {
        shell::expand_environment(value).unwrap_or_else(|_| value.to_string())
    });

    engine.register_fn("log_info", |message: &str| log("info", message));
    engine.register_fn("log_warn", |message: &str| log("warn", message));
    engine.register_fn("log_error", |message: &str| log("error", message));

    engine.register_fn("try_acquire_mutex", |name: &str| -> bool {
        match shell::try_acquire_mutex(name) {
            Ok(acquired) => acquired,
            Err(error) => {
                log(
                    "error",
                    &format!("try_acquire_mutex `{name}` failed: {error:#}"),
                );
                false
            }
        }
    });

    let out = outcome.clone();
    engine.register_fn("set_run_mode", move |value: &str| -> bool {
        let parsed = match value.trim().to_ascii_lowercase().as_str() {
            "wizard" => RunMode::Wizard,
            "headless" | "silent" => RunMode::Headless,
            "auto_progress" | "auto-progress" => RunMode::AutoProgress,
            other => {
                log(
                    "error",
                    &format!(
                        "set_run_mode: unsupported mode `{other}`; use \"wizard\", \"headless\", or \"auto_progress\""
                    ),
                );
                return false;
            }
        };
        out.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .run_mode = Some(parsed);
        true
    });

    let out = outcome.clone();
    engine.register_fn("set_initial_page", move |page_id: &str| {
        let trimmed = page_id.trim();
        let mut guard = out.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.initial_page = (!trimmed.is_empty()).then(|| trimmed.to_string());
    });

    let out = outcome.clone();
    engine.register_fn("set_install_dir", move |raw: &str| {
        let expanded = shell::expand_environment(raw).unwrap_or_else(|_| raw.to_string());
        let trimmed = expanded.trim();
        let mut guard = out.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.install_dir = (!trimmed.is_empty()).then(|| PathBuf::from(trimmed));
    });

    let out = outcome.clone();
    engine.register_fn("set_locale", move |locale: &str| {
        let trimmed = locale.trim();
        let mut guard = out.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.locale = (!trimmed.is_empty()).then(|| trimmed.to_string());
    });

    engine.register_fn("set_log_file", move |raw: &str| -> bool {
        configure_log_file(run_kind, raw, true)
    });

    engine.register_fn(
        "set_log_file_append",
        move |raw: &str, append: bool| -> bool { configure_log_file(run_kind, raw, append) },
    );

    let out = outcome.clone();
    engine.register_fn("set_auto_launch", move |enabled: bool| {
        out.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .auto_launch_on_finish = enabled;
    });

    let out = outcome.clone();
    engine.register_fn("set_auto_close", move |enabled: bool| {
        out.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .auto_close_on_finish = enabled;
    });

    let out = outcome.clone();
    engine.register_fn("set_ui_image", move |key: &str, raw_path: &str| {
        let trimmed_key = key.trim();
        if trimmed_key.is_empty() {
            return;
        }
        let expanded = shell::expand_environment(raw_path).unwrap_or_else(|_| raw_path.to_string());
        let trimmed_path = expanded.trim();
        let mut guard = out.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if trimmed_path.is_empty() {
            guard.ui_images.remove(trimmed_key);
        } else {
            guard
                .ui_images
                .insert(trimmed_key.to_string(), PathBuf::from(trimmed_path));
        }
    });

    let state = shared_state.clone();
    engine.register_fn("set_state", move |key: &str, value: &str| {
        state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(key.to_string(), value.to_string());
    });

    let state = shared_state.clone();
    engine.register_fn("get_state", move |key: &str| -> String {
        state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(key)
            .cloned()
            .unwrap_or_default()
    });

    let out = outcome.clone();
    engine.register_fn(
        "exit_with",
        move |code: i64| -> Result<(), Box<EvalAltResult>> {
            let clamped = i32::try_from(code).unwrap_or(1);
            out.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .exit_code = Some(clamped);
            Err(Box::new(EvalAltResult::ErrorTerminated(
                Dynamic::from(code),
                Position::NONE,
            )))
        },
    );

    let mut scope = Scope::new();
    reset_log();
    let eval_result = engine.run_with_scope(&mut scope, source);
    let mut final_outcome = outcome
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    final_outcome.shared_state = shared_state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();

    if final_outcome.exit_code.is_some() {
        return Ok(final_outcome);
    }

    if let Err(error) = eval_result {
        let tail = log_tail();
        if tail.is_empty() {
            return Err(anyhow!("{BOOTSTRAP_SCRIPT} failed: {error}"));
        }
        return Err(anyhow!("{BOOTSTRAP_SCRIPT} failed: {error}\n{tail}"));
    }

    Ok(final_outcome)
}

fn configure_log_file(run_kind: install_log::RunKind, raw: &str, append: bool) -> bool {
    let expanded = shell::expand_environment(raw).unwrap_or_else(|_| raw.to_string());
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return false;
    }
    let path = PathBuf::from(trimmed);
    match install_log::begin_with_mode(run_kind, Some(path), append) {
        Ok(_) => true,
        Err(error) => {
            log("warn", &format!("set_log_file `{raw}` failed: {error:#}"));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bootstrap_parses_cli_sets_mode_state_and_directives() -> Result<()> {
        let script = r#"
            let args = get_cli_args();
            let mode = "";
            let silent = false;
            for i in 0..args.len() {
                if args[i] == "/S" { silent = true; }
                if args[i] == "--mode" && i + 1 < args.len() {
                    mode = args[i + 1];
                }
            }
            set_state("cli_mode", mode);
            set_state("channel", get_config_value("tap.channel"));
            if mode == "update" {
                set_run_mode("auto_progress");
                set_auto_launch(true);
                set_auto_close(true);
                set_locale("zh-CN");
            } else if silent && mode == "install" {
                set_run_mode("headless");
            }
        "#;
        let config = json!({ "tap": { "channel": "sem-123" } });
        let outcome = run_bootstrap_source(
            config,
            Mode::Install,
            &["/S".to_string(), "--mode".to_string(), "update".to_string()],
            script,
        )?;
        assert_eq!(outcome.run_mode, Some(RunMode::AutoProgress));
        assert!(outcome.auto_launch_on_finish);
        assert!(outcome.auto_close_on_finish);
        assert_eq!(outcome.locale.as_deref(), Some("zh-CN"));
        assert_eq!(
            outcome.shared_state.get("cli_mode").map(String::as_str),
            Some("update")
        );
        assert_eq!(
            outcome.shared_state.get("channel").map(String::as_str),
            Some("sem-123")
        );
        assert_eq!(outcome.exit_code, None);
        Ok(())
    }

    #[test]
    fn bootstrap_exit_with_halts_immediately_with_exact_code() -> Result<()> {
        let script = r#"
            set_state("reached_before", "yes");
            exit_with(10);
            set_state("reached_after", "yes");
        "#;
        let outcome = run_bootstrap_source(json!({}), Mode::Install, &[], script)?;
        assert_eq!(outcome.exit_code, Some(10));
        assert_eq!(
            outcome
                .shared_state
                .get("reached_before")
                .map(String::as_str),
            Some("yes")
        );
        assert!(!outcome.shared_state.contains_key("reached_after"));
        Ok(())
    }

    #[test]
    fn bootstrap_named_mutex_detects_second_acquisition() -> Result<()> {
        let mutex_name = format!(
            "Local\\nano-installer-bootstrap-test-{}",
            std::process::id()
        );
        let script = format!(
            r#"
            let first = try_acquire_mutex("{mutex_name}");
            let second = try_acquire_mutex("{mutex_name}");
            set_state("first", if first {{ "ok" }} else {{ "busy" }});
            set_state("second", if second {{ "ok" }} else {{ "busy" }});
            "#
        );
        let outcome = run_bootstrap_source(json!({}), Mode::Install, &[], &script)?;
        shell::release_held_mutexes();
        assert_eq!(
            outcome.shared_state.get("first").map(String::as_str),
            Some("ok")
        );
        assert_eq!(
            outcome.shared_state.get("second").map(String::as_str),
            Some("busy")
        );
        Ok(())
    }

    #[test]
    fn bootstrap_set_ui_image_records_and_clears_dynamic_bindings() -> Result<()> {
        let script = r#"
            set_ui_image("hero_bg", "%TEMP%\\hero-banner.png");
            set_ui_image("temp_icon", "C:\\tmp\\icon.png");
            set_ui_image("temp_icon", "");
        "#;
        let outcome = run_bootstrap_source(json!({}), Mode::Install, &[], script)?;
        let hero = outcome
            .ui_images
            .get("hero_bg")
            .expect("hero_bg should be recorded");
        assert!(hero.to_string_lossy().ends_with("hero-banner.png"));
        assert!(!hero.to_string_lossy().contains("%TEMP%"));
        assert!(!outcome.ui_images.contains_key("temp_icon"));
        Ok(())
    }
}
