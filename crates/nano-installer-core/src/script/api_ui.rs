//! Wizard bridge: progress, step text, cancellation, and checkbox state.

use rhai::Engine;

use super::context::{ScriptContext, log};

/// Registers the primitives that only read what the wizard holds.
///
/// A page hook runs with these and with the other reading primitives: it
/// decides where the wizard goes, so it neither reports progress nor stops a
/// task that is not running.
pub(super) fn register_queries(engine: &mut Engine, context: ScriptContext) {
    let c = context.clone();
    engine.register_fn("get_install_path", move || -> String {
        c.install_path_text()
    });

    let c = context.clone();
    engine.register_fn("get_checkbox_value", move |id: &str| -> bool {
        c.checkbox(id)
    });

    // What the page held when the wizard drew it. A page that declares neither
    // the field nor the choice reads as empty text, so a project's script can
    // ask without its layout having to carry every control.
    let c = context.clone();
    engine.register_fn("get_text_value", move |id: &str| -> String {
        c.text_value(id)
    });

    let c = context.clone();
    engine.register_fn("get_choice_value", move |id: &str| -> String {
        c.choice_value(id)
    });

    // What the run installs. A page chooses with a checkbox that carries the
    // component's id; a component the project marked required is always there.
    let c = context.clone();
    engine.register_fn("is_component_selected", move |id: &str| -> bool {
        c.component_selected(id)
    });

    let c = context.clone();
    engine.register_fn("selected_components", move || -> rhai::Array {
        c.components()
            .iter()
            .map(|id| rhai::Dynamic::from(id.clone()))
            .collect()
    });

    let c = context.clone();
    engine.register_fn("get_mode", move || -> String {
        match c.mode() {
            super::Mode::Install => "install".to_string(),
            super::Mode::Uninstall => "uninstall".to_string(),
        }
    });

    let c = context.clone();
    engine.register_fn("get_state", move |key: &str| -> String {
        c.get_shared_state(key)
    });

    let c = context.clone();
    engine.register_fn("get_cli_args", move || -> rhai::Array {
        c.cli_args()
            .iter()
            .map(|arg| rhai::Dynamic::from(arg.clone()))
            .collect()
    });

    engine.register_fn("get_system_locale", crate::install_log::user_locale);

    let c = context.clone();
    engine.register_fn("get_locale", move || -> String { c.active_locale() });

    let c = context.clone();
    engine.register_fn("t", move |key: &str| -> String { c.translate(key) });

    engine.register_fn("expand_env", |value: &str| -> String {
        crate::shell::expand_environment(value).unwrap_or_else(|_| value.to_string())
    });

    engine.register_fn("log_info", |message: &str| log("info", message));
    engine.register_fn("log_warn", |message: &str| log("warn", message));
    engine.register_fn("log_error", |message: &str| log("error", message));
}

pub(super) fn register(engine: &mut Engine, context: ScriptContext) {
    register_queries(engine, context.clone());

    let c = context.clone();
    engine.register_fn("set_state", move |key: &str, value: &str| {
        c.set_shared_state(key, value);
    });

    let c = context.clone();
    engine.register_fn(
        "exit_with",
        move |code: i64| -> Result<(), Box<rhai::EvalAltResult>> {
            let clamped = i32::try_from(code).unwrap_or(1);
            c.set_exit_code(clamped);
            Err(Box::new(rhai::EvalAltResult::ErrorTerminated(
                rhai::Dynamic::from(code),
                rhai::Position::NONE,
            )))
        },
    );

    let c = context.clone();
    engine.register_fn("set_progress", move |percent: f64| c.progress(percent));

    let c = context.clone();
    engine.register_fn("set_status", move |text: &str| c.status(text));

    let c = context.clone();
    engine.register_fn("set_status_key", move |key: &str| c.status_key(key));

    engine.register_fn("set_ui_image", |key: &str, raw_path: &str| {
        let expanded =
            crate::shell::expand_environment(raw_path).unwrap_or_else(|_| raw_path.to_string());
        crate::set_runtime_ui_image(key, std::path::PathBuf::from(expanded.trim()));
    });

    // True once the user asked the running task to stop. The runtime gives up
    // at the checkpoint after the step that is running, so a script that would
    // rather stop in its own time -- between two files it deploys, say -- asks
    // this and returns by itself.
    let c = context.clone();
    engine.register_fn("is_cancelled", move || c.cancellation().requested());
}
