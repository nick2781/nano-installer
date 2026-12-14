#![cfg(windows)]
//! End-to-end tests that build a real setup and run it.
//!
//! These drive the actual builder and the actual runtime binaries, because the
//! unit tests cannot see the seams between them: a change that packages the
//! wrong layout, drops the payload, or forgets to inject the manifest passes
//! every unit test and still produces a setup that cannot install.
//!
//! Every fixture is generated here, so the suite carries no product payload and
//! no third-party assets. Nothing installs to a shared location either: each
//! case picks a fresh directory below the temporary directory, and each builds
//! a project whose uninstall registration names only that case, so two tests
//! running at once cannot see each other's work.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::Context;
use nano_installer_core::{
    BuildRequest, BuildResult, PayloadFormat, build_project, build_project_with_progress,
};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::BOOL;

/// The key Windows starts a program from at sign-in.
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// The product exe the second release of an update case ships.
///
/// The two releases differ in their product exe, which is what an update
/// package has to carry and what an install over the wrong release has to
/// leave alone.
const SECOND_RELEASE_EXE: &[u8] = b"MZ end-to-end probe executable, second release\r\n";

/// Resolves a shell folder the way the runtime resolves it.
///
/// A shortcut the install wrote is looked for through the same call, so the
/// case fails when the install put it somewhere Windows does not show rather
/// than when it guessed a directory name.
fn known_folder(folder: &windows::core::GUID) -> anyhow::Result<PathBuf> {
    let raw: windows::core::PWSTR = unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) }?;
    let text = unsafe { raw.to_string() }?;
    unsafe { CoTaskMemFree(Some(raw.as_ptr().cast())) };
    Ok(PathBuf::from(text))
}

fn desktop_directory() -> anyhow::Result<PathBuf> {
    known_folder(&FOLDERID_Desktop)
}

fn programs_directory() -> anyhow::Result<PathBuf> {
    known_folder(&FOLDERID_Programs)
}

/// A name unique to one case in one process, so parallel cases and repeated
/// runs do not share a registry key or an installation directory.
fn unique_case_id() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// The workspace root, resolved from this crate's manifest directory.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crate directory has a workspace root")
        .to_path_buf()
}

/// A directory holding the three runtime executables the builder embeds.
///
/// The real stubs are preferred, because only they can extract a payload. A
/// case that stops at the build product does not need that, so it falls back to
/// any executable, which is enough for the builder to embed and for the bundle
/// to be read back.
fn stub_directory(require_real_stubs: bool) -> Option<PathBuf> {
    let names = [
        "lzma-stub-native.exe",
        "zlib-stub-native.exe",
        "uninst-stub-native.exe",
    ];
    if let Some(custom) =
        std::env::var_os("NANO_INSTALLER_E2E_STUBS_DIR").filter(|value| !value.is_empty())
    {
        let dir = PathBuf::from(custom);
        if names.iter().all(|name| dir.join(name).is_file()) {
            return Some(dir);
        }
        return None;
    }
    let debug = workspace_root().join("target/debug");
    if names.iter().all(|name| debug.join(name).is_file()) {
        return Some(debug);
    }
    if require_real_stubs {
        return None;
    }
    let deps = workspace_root().join("target/debug/deps");
    let fallback = std::fs::read_dir(&deps)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("nano_installer_core-") && name.ends_with(".exe")
                })
        })?;
    let directory = workspace_root().join("target/e2e-stubs");
    std::fs::create_dir_all(&directory).ok()?;
    for name in names {
        std::fs::copy(&fallback, directory.join(name)).ok()?;
    }
    Some(directory)
}

/// Reports that a case cannot run because the runtime executables are absent.
///
/// A local run skips, because building the stubs is a separate step. A job that
/// builds them on purpose sets `NANO_INSTALLER_E2E_REQUIRE_STUBS`, where a skip
/// would quietly turn the whole suite into a no-op.
fn skip_missing_stubs() -> anyhow::Result<()> {
    let required =
        std::env::var_os("NANO_INSTALLER_E2E_REQUIRE_STUBS").is_some_and(|value| value != "0");
    anyhow::ensure!(
        !required,
        "the runtime stubs are missing; build them first with `cargo build -p nano-installer-stub-lzma \
         -p nano-installer-stub-zlib -p nano-installer-uninstaller`"
    );
    eprintln!("skipping: real runtime stubs are not built");
    Ok(())
}

/// One case's project: a fresh directory, a unique registry key, and a
/// generated payload.
struct Fixture {
    /// Held only so the case's directory is removed when the case ends.
    _temp: tempfile::TempDir,
    id: String,
    project: PathBuf,
    setup: PathBuf,
    destination: PathBuf,
    stubs: PathBuf,
    /// A key belonging to this case alone, for a project script to write into or
    /// for a case to watch one value of rather than the whole uninstall entry.
    test_key: String,
    /// Values a case wrote into a key the machine shares, so the drop guard can
    /// take them back even when an assertion failed before uninstall ran.
    extra_registry_values: Vec<(String, String)>,
}

impl Fixture {
    /// Prepares a project that needs no product assets.
    ///
    /// `payload` decides the archive format, which is what routes a setup to
    /// the matching runtime: a ZIP payload embeds the Deflate runtime, a 7z
    /// payload the LZMA one.
    fn new(payload: PayloadFormat, silent: bool, include_exe: bool) -> Option<Self> {
        Self::with_stubs(stub_directory(true)?, payload, silent, include_exe)
    }

    /// Prepares a project that builds against a caller-supplied stub set.
    ///
    /// A case that stops at the build product does not need runtimes that can
    /// extract anything, so it may hand in a stand-in.
    fn with_stubs(
        stubs: PathBuf,
        payload: PayloadFormat,
        silent: bool,
        include_exe: bool,
    ) -> Option<Self> {
        // Before anything of this run is registered: what an earlier run left
        // behind when it was killed is cleared here, and only here, because this
        // is the moment at which no case of this process owns an entry.
        reap_stale_probe_installations();
        let temp = tempfile::tempdir().expect("a temporary directory");
        let id = unique_case_id();
        let project = temp.path().join("project");
        let setup = temp.path().join("E2eProbe_Setup.exe");
        let destination = temp.path().join("installed");
        let fixture = Self {
            test_key: format!("HKCU\\Software\\nano-installer-e2e-{id}"),
            _temp: temp,
            id,
            project,
            setup,
            destination,
            stubs,
            extra_registry_values: Vec::new(),
        };
        fixture
            .write_project(payload, silent, include_exe)
            .expect("project files");
        Some(fixture)
    }

    fn write_project(
        &self,
        payload: PayloadFormat,
        silent: bool,
        include_exe: bool,
    ) -> anyhow::Result<()> {
        for directory in ["layouts", "assets", "locales", "payload", "scripts"] {
            std::fs::create_dir_all(self.project.join(directory))?;
        }
        let name = "E2eProbe";
        let config = serde_json::json!({
            "project": {
                "name": name,
                "version": "1.0.0",
                "file_version": "1.0.0.0",
                "publisher": "nano-installer e2e",
                "output_name": name
            },
            "output": {
                "installer_name": "E2eProbe_Setup.exe",
                "uninstaller_name": "uninst.exe"
            },
            "install": {
                "exe_name": "E2eProbe.exe",
                "require_admin": false,
                "kill_process_on_install": false,
                "detect_running_process": false,
                "kill_process_on_uninstall": false
            },
            "registry": {
                "uninstall_key": format!(
                    "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\nano-installer-e2e-{}",
                    self.id
                )
            },
            "shortcuts": {"desktop_shortcut": false, "start_menu": false},
            "autostart": {"enabled": false, "default": false},
            "localization": {
                "default_locale": "en-US",
                "supported_locales": ["en-US"]
            },
            "resources": {
                "layouts_dir": "layouts",
                "assets_dir": "assets",
                "locales_dir": "locales",
                "payload_file": "payload/app.archive"
            },
            "ui": {
                "renderer": "gpui"
            },
            "wizard": {
                "pages": [{"id": "config", "layout": "layouts/welcome.json", "title": "Options"}]
            },
            "uninstall": {"data_paths": []},
            // A key of the case's own, so a project script has somewhere to
            // write that is not a key a real product uses.
            "test": {"registry_key": self.test_key},
            "advanced": {
                "silent_mode_support": silent,
                "uninstall_mode_support": silent
            }
        });
        std::fs::write(
            self.project.join("installer_config.json"),
            serde_json::to_vec_pretty(&config)?,
        )?;
        std::fs::write(
            self.project.join("layouts/welcome.json"),
            r#"{"width":720,"height":450,"body":[{"type":"heading","text":"End to end"}]}"#,
        )?;
        std::fs::write(self.project.join("locales/en-US.json"), b"{}")?;
        self.archive_payload(payload, include_exe)?;
        Ok(())
    }

    /// Declares four optional/required components alongside JSON wizard pages.
    fn components_project(&self) -> anyhow::Result<()> {
        std::fs::write(
            self.project.join("layouts/welcome.json"),
            r#"{
  "width": 720,
  "height": 450,
  "body": [
    { "type": "checkbox", "id": "docs", "label": "Documentation", "checked": false },
    { "type": "checkbox", "id": "samples", "label": "Samples", "checked": true },
    { "type": "button", "id": "install", "action": "install", "label": "Install", "variant": "primary" }
  ]
}"#,
        )?;
        std::fs::write(
            self.project.join("layouts/installing.json"),
            r#"{ "width": 500, "height": 300, "body": [{ "type": "progress", "bind": "progress" }] }"#,
        )?;
        self.edit_config(|config| {
            config["install"]["default_path"] =
                serde_json::json!(self.destination.to_string_lossy());
            config["components"] = serde_json::json!({ "items": [
                {"id": "core", "payload": "payload/core.archive", "required": true},
                {"id": "docs", "payload": "payload/docs.archive"},
                {"id": "tools", "payload": "payload/tools.archive", "default": true},
                {"id": "samples", "payload": "payload/samples.archive"}
            ] });
            config["wizard"]["pages"] = serde_json::json!([
                {"id": "config", "title": "Options", "layout": "layouts/welcome.json"},
                {"id": "tasks", "title": "Installing", "layout": "layouts/installing.json", "role": "progress"}
            ]);
        })
    }

    fn set_configured_path(&self, value: &str) -> anyhow::Result<PathBuf> {
        let path = self.project.join("installer_config.json");
        let mut config: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        config["install"]["default_path"] = serde_json::Value::from(value);
        std::fs::write(&path, serde_json::to_vec_pretty(&config)?)?;
        let variable = value
            .trim_start_matches('%')
            .split('%')
            .next()
            .expect("the value names a variable");
        let root = std::env::var(variable)?;
        let tail = value
            .rsplit('\\')
            .next()
            .expect("the value names a directory");
        Ok(PathBuf::from(root).join(tail))
    }

    /// Rewrites the project configuration, which is how a case states the one
    /// setting it is about without a second fixture.
    fn edit_config(&self, edit: impl FnOnce(&mut serde_json::Value)) -> anyhow::Result<()> {
        let path = self.project.join("installer_config.json");
        let mut config: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        edit(&mut config);
        std::fs::write(&path, serde_json::to_vec_pretty(&config)?)?;
        Ok(())
    }

    /// Ships a project script, under the directory the builder packages.
    fn write_script(&self, name: &str, source: &str) -> anyhow::Result<()> {
        let scripts = self.project.join("scripts");
        std::fs::create_dir_all(&scripts)?;
        std::fs::write(scripts.join(name), source)?;
        Ok(())
    }

    /// Ships a plugin with the project and makes the script the install runs.
    ///
    /// The DLL keeps the name it was built with, because that name is what a
    /// script calls it by: a plugin in `plugins/sample.dll` answers to
    /// `sample::function`.
    fn plugin_project(&self, script: &str, dll: &Path) -> anyhow::Result<()> {
        let name = dll
            .file_name()
            .context("the sample plugin has a file name")?;
        let plugins = self.project.join("plugins");
        std::fs::create_dir_all(&plugins)?;
        std::fs::copy(dll, plugins.join(name))?;
        self.edit_config(|config| {
            config["resources"]["plugins_dir"] = serde_json::json!("plugins");
        })?;
        self.write_script("install.rhai", script)
    }

    /// Remembers a value this case wrote into a key the machine shares.
    fn remember_registry_value(&mut self, key: &str, name: &str) {
        self.extra_registry_values
            .push((key.to_string(), name.to_string()));
    }

    fn build(&self) -> anyhow::Result<()> {
        let mut request = BuildRequest::new(&self.project);
        request.output = Some(self.setup.clone());
        request.stub_directory = Some(self.stubs.clone());
        build_project(request)?;
        Ok(())
    }

    /// Builds this project's full setup to a path of the case's choosing.
    fn build_to(&self, output: &Path) -> anyhow::Result<BuildResult> {
        let mut request = BuildRequest::new(&self.project);
        request.output = Some(output.to_path_buf());
        request.stub_directory = Some(self.stubs.clone());
        build_project(request)
    }

    /// Builds a setup that carries only what changed since a release's payload.
    fn build_update(&self, from: &Path, output: &Path) -> anyhow::Result<BuildResult> {
        let mut request = BuildRequest::new(&self.project);
        request.output = Some(output.to_path_buf());
        request.stub_directory = Some(self.stubs.clone());
        request.delta_from = Some(from.to_path_buf());
        build_project(request)
    }

    /// Builds this project's setup together with the installer package around it.
    ///
    /// The package is what an estate deploys through Windows Installer, and it
    /// carries the setup this build finishes.
    fn build_package(&self, package: &Path) -> anyhow::Result<BuildResult> {
        let mut request = BuildRequest::new(&self.project);
        request.output = Some(self.setup.clone());
        request.stub_directory = Some(self.stubs.clone());
        request.msi = Some(package.to_path_buf());
        build_project(request)
    }

    /// Names this case's product something no other case uses.
    ///
    /// A package identifies its product by codes this build derives from the
    /// name, so two cases sharing a name would install the same product and
    /// fight over it when the suite runs them at once.
    fn uniquely_named(&self) -> anyhow::Result<String> {
        let name = format!("E2eProbeMsi{}", self.id.replace('-', ""));
        self.edit_config(|config| config["project"]["name"] = serde_json::json!(name))?;
        Ok(name)
    }

    /// Keeps the payload archive the project ships now.
    ///
    /// An update package is built against the release it replaces, so the case
    /// has to hold on to the archive before the next version overwrites it.
    fn keep_payload(&self, name: &str) -> anyhow::Result<PathBuf> {
        let kept = self.case_path(name);
        std::fs::copy(self.project.join("payload/app.archive"), &kept)?;
        Ok(kept)
    }

    /// Writes the payload archive with the bundled `7za.exe`.
    ///
    /// The same tool writes both formats, which keeps the two cases comparable
    /// and needs no archive crate in the test build: the runtime under test is
    /// the only thing that has to understand the result.
    fn archive_payload(&self, format: PayloadFormat, include_exe: bool) -> anyhow::Result<()> {
        self.archive_with(format, include_exe, &[])
    }

    fn archive_with(
        &self,
        format: PayloadFormat,
        include_exe: bool,
        extra: &[(&str, &[u8])],
    ) -> anyhow::Result<()> {
        let seven_zip = workspace_root().join("tools/7za.exe");
        anyhow::ensure!(seven_zip.is_file(), "tools/7za.exe is missing");
        let staged = self.project.join("payload-stage");
        if staged.is_dir() {
            std::fs::remove_dir_all(&staged)?;
        }
        std::fs::create_dir_all(staged.join("data"))?;
        // A known sequence, so a byte-level mix-up shows up and not merely a
        // missing file.
        std::fs::write(
            staged.join("data/expected.bin"),
            (0u8..=255).collect::<Vec<u8>>(),
        )?;
        if include_exe {
            std::fs::write(
                staged.join("E2eProbe.exe"),
                b"MZ end-to-end probe executable\r\n",
            )?;
        }
        for (relative, contents) in extra {
            let path = staged.join(relative);
            std::fs::create_dir_all(path.parent().expect("entry has a parent"))?;
            std::fs::write(&path, contents)?;
        }
        let archive = self.project.join("payload/app.archive");
        std::fs::remove_file(&archive).ok();
        let flag = match format {
            PayloadFormat::Zip => "-tzip",
            PayloadFormat::SevenZip => "-t7z",
        };
        let output = Command::new(&seven_zip)
            .current_dir(&staged)
            .arg("a")
            .arg(flag)
            .arg(&archive)
            .arg(".")
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "7za failed for {flag}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::remove_dir_all(&staged)?;
        Ok(())
    }

    /// Builds one component's archive under the project's payload directory.
    ///
    /// `entries` are relative paths inside the archive, the way a real product
    /// splits documentation or samples off from the product itself.
    fn archive_component(
        &self,
        name: &str,
        format: PayloadFormat,
        entries: &[(&str, &[u8])],
    ) -> anyhow::Result<()> {
        let seven_zip = workspace_root().join("tools/7za.exe");
        anyhow::ensure!(seven_zip.is_file(), "tools/7za.exe is missing");
        let staged = self.project.join("component-stage");
        if staged.is_dir() {
            std::fs::remove_dir_all(&staged)?;
        }
        std::fs::create_dir_all(&staged)?;
        for (relative, contents) in entries {
            let path = staged.join(relative);
            std::fs::create_dir_all(path.parent().expect("entry has a parent"))?;
            std::fs::write(&path, contents)?;
        }
        let archive = self.project.join("payload").join(name);
        std::fs::remove_file(&archive).ok();
        let flag = match format {
            PayloadFormat::Zip => "-tzip",
            PayloadFormat::SevenZip => "-t7z",
        };
        let output = Command::new(&seven_zip)
            .current_dir(&staged)
            .arg("a")
            .arg(flag)
            .arg(&archive)
            .arg(".")
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "7za failed for {name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::remove_dir_all(&staged)?;
        Ok(())
    }

    /// A path inside the case's own directory, which goes away with it.
    fn case_path(&self, name: &str) -> PathBuf {
        self._temp.path().join(name)
    }

    /// Ships the repository's archiver as the program a dependency runs.
    ///
    /// A dependency is installed by running a real program, and this is the one
    /// the fixtures already use to write payloads: told to archive a file it
    /// leaves an archive behind, which is what a case watches for.
    fn bundle_dependency_program(&self) -> anyhow::Result<()> {
        let seven_zip = workspace_root().join("tools/7za.exe");
        anyhow::ensure!(seven_zip.is_file(), "tools/7za.exe is missing");
        let target = self.project.join("payload/dependency.exe");
        std::fs::create_dir_all(target.parent().expect("the payload directory"))?;
        std::fs::copy(&seven_zip, &target)?;
        Ok(())
    }

    /// Declares the one dependency a case is about, and where a silent run
    /// installs to.
    fn dependency_project(&self, dependency: serde_json::Value) -> anyhow::Result<()> {
        self.edit_config(|config| {
            config["install"]["default_path"] =
                serde_json::json!(self.destination.to_string_lossy());
            config["dependencies"] = serde_json::json!({ "items": [dependency] });
        })
    }

    fn registry_key(&self) -> String {
        format!(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\nano-installer-e2e-{}",
            self.id
        )
    }

    /// Runs the built setup with no window.
    fn install(&self) -> anyhow::Result<Output> {
        run_silent(&self.setup, Some(&self.destination))
    }

    /// Runs the built setup with no window, expecting it to refuse.
    fn install_expecting_failure(&self) -> anyhow::Result<Output> {
        run_expecting_failure(&self.setup, Some(&self.destination))
    }

    /// Runs the deployed uninstaller with no window.
    fn uninstall(&self) -> anyhow::Result<Output> {
        run_silent(&self.destination.join("uninst.exe"), None)
    }

    fn read_uninstall_entry(&self) -> anyhow::Result<Option<serde_json::Value>> {
        read_uninstall_entry(&self.registry_key())
    }
}

impl Drop for Fixture {
    /// Clears the installation when a case ends, so a failing assertion cannot
    /// leave a product registered on the machine running the tests.
    fn drop(&mut self) {
        let uninstaller = self.destination.join("uninst.exe");
        if uninstaller.is_file() {
            let _ = Command::new(&uninstaller).arg("--silent").output();
            wait_for_removal(&self.destination);
        }
        delete_registry_key(&self.registry_key());
        delete_registry_key(&self.test_key);
        for (key, name) in &self.extra_registry_values {
            delete_registry_value(key, name);
        }
        std::fs::remove_dir_all(&self.destination).ok();
    }
}

/// Runs an executable with `--silent`, optionally naming the install directory.
fn silent_command(exe: &Path, destination: Option<&Path>) -> Command {
    let mut command = Command::new(exe);
    command.arg("--silent");
    if let Some(destination) = destination {
        command.arg("--dir").arg(destination);
    }
    command
}

/// The same, with the file the run leaves its log in.
///
/// A windowless run has no notice to read, so this is where an administrator
/// deploying a machine finds out what happened.
fn silent_command_logged(exe: &Path, destination: Option<&Path>, log: &Path) -> Command {
    let mut command = silent_command(exe, destination);
    command.arg("--log").arg(log);
    command
}

/// Runs an executable with `--silent` and a named log file, expecting it to
/// succeed.
fn run_silent_logged(exe: &Path, destination: Option<&Path>, log: &Path) -> anyhow::Result<Output> {
    let output = silent_command_logged(exe, destination, log).output()?;
    anyhow::ensure!(
        output.status.success(),
        "{} exited with {:?}\nstdout: {}\nstderr: {}",
        exe.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

fn run_silent(exe: &Path, destination: Option<&Path>) -> anyhow::Result<Output> {
    let output = silent_command(exe, destination).output()?;
    anyhow::ensure!(
        output.status.success(),
        "{} exited with {:?}\nstdout: {}\nstderr: {}",
        exe.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

fn run_expecting_failure(exe: &Path, destination: Option<&Path>) -> anyhow::Result<Output> {
    let output = silent_command(exe, destination).output()?;
    anyhow::ensure!(
        !output.status.success(),
        "{} unexpectedly succeeded",
        exe.display()
    );
    Ok(output)
}

/// Runs the installer Windows itself ships, which is what an estate deploys a
/// package with and what takes one away again.
///
/// `/qn` is the unattended mode such an estate uses and `/norestart` keeps a
/// package from rebooting the machine running the suite. A windowless run says
/// nothing on its streams, so the log is what a failing case is read from and
/// what the error carries.
///
/// Windows runs one installation at a time on a machine, so the cases that drive
/// it take turns and a run another installation is already holding is tried
/// again: 1618 is the Installer saying so, and it is not a failure of the package.
fn run_msiexec(msi: &Path, action: &str, extra: &[String], log: &Path) -> anyhow::Result<Output> {
    const ERROR_INSTALL_ALREADY_RUNNING: i32 = 1618;
    let _installer = the_installer();
    for _ in 0..30 {
        let mut command = Command::new("msiexec.exe");
        command
            .arg(action)
            .arg(msi)
            .arg("/qn")
            .arg("/norestart")
            .arg("/l*v")
            .arg(log);
        for argument in extra {
            command.arg(argument);
        }
        let output = command.output()?;
        if output.status.code() == Some(ERROR_INSTALL_ALREADY_RUNNING) {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        anyhow::ensure!(
            output.status.success(),
            "msiexec {action} exited with {:?}\n{}",
            output.status.code(),
            log_tail(log)
        );
        return Ok(output);
    }
    anyhow::bail!("msiexec {action} never got the machine to itself")
}

/// Runs the installer Windows itself ships and expects it to refuse, which is
/// how a package that is no longer installed answers.
fn run_msiexec_expecting_failure(msi: &Path, action: &str, log: &Path) -> anyhow::Result<Output> {
    let _installer = the_installer();
    let output = Command::new("msiexec.exe")
        .arg(action)
        .arg(msi)
        .arg("/qn")
        .arg("/norestart")
        .arg("/l*v")
        .arg(log)
        .output()?;
    anyhow::ensure!(
        !output.status.success(),
        "msiexec {action} unexpectedly succeeded on {}",
        msi.display()
    );
    Ok(output)
}

/// The Installer the machine runs, which only runs one installation at a time.
///
/// Two package cases driving it at once would have the second one refused with
/// "another installation is already in progress" rather than with anything about
/// the package under test, so they take this in turn however the suite happens
/// to schedule them.
static INSTALLER: Mutex<()> = Mutex::new(());

fn the_installer() -> MutexGuard<'static, ()> {
    INSTALLER.lock().unwrap_or_else(|error| error.into_inner())
}

/// The end of an Installer log, which is where a failed action is written down.
fn log_tail(log: &Path) -> String {
    // The Installer writes its log in the machine's own code page, so a product
    // name outside it would fail a strict read.
    let text = String::from_utf8_lossy(&std::fs::read(log).unwrap_or_default()).to_string();
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| {
            line.contains("Return value")
                || line.contains("error code is")
                || line.contains("Error ")
                || line.contains("Product:")
                || line.contains("NanoInstaller")
        })
        .collect();
    lines
        .iter()
        .rev()
        .take(20)
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parses `reg query` output into its values.
///
/// Each value line reads `    Name    REG_SZ    the value`, and the value may
/// itself contain spaces, so only the first two columns are split off.
fn read_uninstall_entry(key: &str) -> anyhow::Result<Option<serde_json::Value>> {
    let output = Command::new("reg").arg("query").arg(key).output()?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut values = serde_json::Map::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((name, rest)) = line.split_once("    ") else {
            continue;
        };
        let Some((kind, value)) = rest.split_once("    ") else {
            continue;
        };
        if !kind.trim().starts_with("REG_") {
            continue;
        }
        values.insert(
            name.trim().to_string(),
            serde_json::Value::from(value.trim()),
        );
    }
    Ok(Some(serde_json::Value::Object(values)))
}

fn delete_registry_key(key: &str) {
    let _ = Command::new("reg")
        .arg("delete")
        .arg(key)
        .arg("/f")
        .output();
}

/// Removes one value, leaving the key it lives in alone.
fn delete_registry_value(key: &str, name: &str) {
    let _ = Command::new("reg")
        .arg("delete")
        .arg(key)
        .arg("/v")
        .arg(name)
        .arg("/f")
        .output();
}

/// Writes one string value, creating the key when it is not there.
fn write_registry_string(key: &str, name: &str, value: &str) {
    let _ = Command::new("reg")
        .arg("add")
        .arg(key)
        .arg("/v")
        .arg(name)
        .arg("/t")
        .arg("REG_SZ")
        .arg("/d")
        .arg(value)
        .arg("/f")
        .output();
}

/// The names under `HKCU` this repository's probes own, and nothing else does.
const PROBE_KEY_PREFIX: &str = "nano-installer";

/// The key Programs and Features reads a registration out of.
const UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall";

/// Clears what a killed run left registered on the machine running the tests.
///
/// [`Fixture`]'s drop guard clears a case's own installation when the case ends,
/// which is what stops a failing assertion from leaving a product registered. A
/// process that is killed outright -- by the suite's watchdog, by Ctrl-C, by the
/// machine going to sleep -- never reaches it, and what survives is worse than a
/// stray key: Programs and Features lists a product whose uninstaller lived in a
/// temporary directory that is already gone, so nothing on the machine can take
/// it away again.
///
/// This runs once, before the first case of the process builds anything, which
/// is the one moment at which no case owns an entry. An entry whose recorded
/// location is still on disk is left alone, so a case running in another process
/// is never disturbed.
fn reap_stale_probe_installations() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(reap_stale_probe_installations_once);
}

fn reap_stale_probe_installations_once() {
    for name in registry_child_keys(UNINSTALL_KEY) {
        if !name.starts_with(PROBE_KEY_PREFIX) {
            continue;
        }
        let entry = format!(r"{UNINSTALL_KEY}\{name}");
        if installation_is_gone(&entry) {
            delete_registry_key(&entry);
            // A case's own scratch key carries the same id as its entry.
            delete_registry_key(&format!(r"HKCU\Software\{name}"));
        }
    }
    // A package writes the directory it installed into under the publisher's own
    // key, so that key is where a package's leftovers can be told apart.
    for parent in registry_child_keys(r"HKCU\Software") {
        if !parent.starts_with(PROBE_KEY_PREFIX) {
            continue;
        }
        let base = format!(r"HKCU\Software\{parent}");
        let children = registry_child_keys(&base);
        for name in &children {
            let key = format!(r"{base}\{name}");
            if installation_is_gone(&key) {
                delete_registry_key(&key);
            }
        }
        // A parent whose every case has just been reaped says nothing about the
        // machine and goes with them. One that was empty to begin with is left
        // alone: it may be a case's scratch key, which has no location to read.
        if !children.is_empty() && registry_child_keys(&base).is_empty() {
            delete_registry_key(&base);
        }
    }
}

/// Whether a key records an installation that is no longer on disk.
///
/// A key that does not say where it installed is not called stale: nothing here
/// can prove that it is.
fn installation_is_gone(key: &str) -> bool {
    let Ok(Some(entry)) = read_uninstall_entry(key) else {
        return false;
    };
    let Some(location) = entry
        .get("InstallLocation")
        .and_then(serde_json::Value::as_str)
    else {
        return false;
    };
    !Path::new(location.trim_end_matches('\\'))
        .join("uninst.exe")
        .is_file()
}

/// The immediate subkeys of a key, by leaf name, or nothing when it is absent.
fn registry_child_keys(parent: &str) -> Vec<String> {
    let Ok(output) = Command::new("reg").arg("query").arg(parent).output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().rsplit('\\').next().map(str::to_string))
        .filter(|name| !name.is_empty())
        .collect()
}

/// A registration whose installation is gone is reaped; one that is still there
/// is left to its own case.
#[test]
fn a_stale_probe_registration_is_reaped_and_a_live_one_is_left_alone() -> anyhow::Result<()> {
    let id = unique_case_id();
    let stale = format!(r"{UNINSTALL_KEY}\nano-installer-e2e-reap-stale-{id}");
    let stale_scratch = format!(r"HKCU\Software\nano-installer-e2e-reap-stale-{id}");
    let live = format!(r"{UNINSTALL_KEY}\nano-installer-e2e-reap-live-{id}");
    let live_directory = tempfile::tempdir()?;
    std::fs::write(live_directory.path().join("uninst.exe"), b"")?;

    write_registry_string(
        &stale,
        "InstallLocation",
        r"C:\nano-installer-reaped-by-this-case",
    );
    write_registry_string(&stale_scratch, "Probe", "1");
    write_registry_string(
        &live,
        "InstallLocation",
        &live_directory.path().display().to_string(),
    );

    reap_stale_probe_installations_once();

    assert!(
        !registry_key_exists(&stale),
        "an entry whose uninstaller is gone is still registered"
    );
    assert!(
        !registry_key_exists(&stale_scratch),
        "the stale case's own key is still on the machine"
    );
    assert!(
        registry_key_exists(&live),
        "an installation that is still on disk was reaped"
    );

    delete_registry_key(&live);
    Ok(())
}

/// One value of a registry key with the type the machine stored it as, or
/// `None` when the key or the value is absent.
///
/// The type is what a case asks about when it wants the machine's own reading
/// rather than what a primitive handed back. The value may itself hold spaces,
/// so each line is split into its columns rather than on whitespace.
fn read_registry_value(key: &str, name: &str) -> anyhow::Result<Option<(String, String)>> {
    let output = Command::new("reg")
        .arg("query")
        .arg(key)
        .arg("/v")
        .arg(name)
        .output()?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let line = line.trim();
        let Some((found, rest)) = line.split_once("    ") else {
            continue;
        };
        let Some((kind, value)) = rest.split_once("    ") else {
            continue;
        };
        if kind.trim().starts_with("REG_") && found.trim().eq_ignore_ascii_case(name) {
            return Ok(Some((kind.trim().to_string(), value.trim().to_string())));
        }
    }
    Ok(None)
}

/// The text of one value, whatever type the machine stored it as.
fn read_registry_string(key: &str, name: &str) -> anyhow::Result<Option<String>> {
    Ok(read_registry_value(key, name)?.map(|(_, value)| value))
}

/// Whether a key exists, which is how a case tells "the value is gone" apart
/// from "the whole key is gone".
fn registry_key_exists(key: &str) -> bool {
    Command::new("reg")
        .arg("query")
        .arg(key)
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Whether the machine finds a key when it is told which view to read.
///
/// `reg` takes the copy as a flag, so what it reports is the reading a name like
/// `HKLM32\...` is supposed to reach, arrived at without going through the
/// primitives a case is checking.
fn registry_key_exists_in_view(key: &str, view: u32) -> bool {
    Command::new("reg")
        .arg("query")
        .arg(key)
        .arg(format!("/reg:{view}"))
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Waits for the post-uninstall cleaner to remove the installation directory.
fn wait_for_removal(directory: &Path) {
    for _ in 0..120 {
        if !directory.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// Waits for the cleaner to remove the deployed files, which happens while the
/// uninstaller is still exiting. The directory itself may survive on purpose.
fn wait_for_uninstaller_removal(directory: &Path) {
    for _ in 0..120 {
        if !directory.join("uninst.exe").exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

// ---------------------------------------------------------------------------
// Build product
// ---------------------------------------------------------------------------

/// The build product is stub + bundle + resources, and the bundle has to
/// describe itself at the very end of the file for the runtime to find it.
#[test]
fn a_built_setup_carries_a_readable_bundle_and_real_resources() -> anyhow::Result<()> {
    let Some(stubs) = stub_directory(false) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let Some(fixture) = Fixture::with_stubs(stubs.clone(), PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;

    let bytes = std::fs::read(&fixture.setup)?;
    // The footer, read exactly the way the runtime reads it.
    let footer = &bytes[bytes.len() - 16..];
    assert_eq!(
        &footer[8..],
        b"NATVEND1",
        "the bundle footer marker is wrong"
    );
    let size = u64::from_le_bytes(footer[..8].try_into()?) as usize;
    assert!(
        size > 0 && size < bytes.len(),
        "implausible bundle size {size}"
    );

    // Still a PE, so the file can be launched at all.
    assert_eq!(&bytes[..2], b"MZ", "the setup is no longer an executable");

    // The payload was appended: the image is larger than the stub alone, yet
    // deduplicating the embedded uninstaller via NVPATCH1 avoids embedding a
    // second multi-megabyte copy of the runtime binary.
    let stub_size = std::fs::metadata(stubs.join("zlib-stub-native.exe"))?.len();
    assert!(
        (bytes.len() as u64) > stub_size,
        "the setup ({}) is not larger than its stub ({stub_size})",
        bytes.len()
    );
    if stub_size > 2 * 1024 * 1024 {
        assert!(
            (bytes.len() as u64) < stub_size + 2 * 1024 * 1024,
            "the setup ({}) still embeds a duplicate runtime copy alongside stub ({stub_size})",
            bytes.len()
        );
    }

    // The resources the builder promised to inject are present as resources.
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains(
            "V\u{0}S\u{0}_\u{0}V\u{0}E\u{0}R\u{0}S\u{0}I\u{0}O\u{0}N\u{0}_\u{0}I\u{0}N\u{0}F\u{0}O"
        ),
        "the version resource is missing"
    );
    assert!(
        text.contains("asInvoker"),
        "the application manifest is missing"
    );
    Ok(())
}

/// The payload format decides which runtime is embedded. A setup that keeps
/// claiming the wrong one installs nothing, because that stub cannot read the
/// archive.
#[test]
fn the_payload_format_selects_the_runtime_that_gets_embedded() -> anyhow::Result<()> {
    assert_eq!(PayloadFormat::Zip.stub_name(), "zlib-stub-native.exe");
    assert_eq!(PayloadFormat::SevenZip.stub_name(), "lzma-stub-native.exe");

    for (format, expected_backend) in [
        (PayloadFormat::Zip, "zlib-stub-native.exe"),
        (PayloadFormat::SevenZip, "lzma-stub-native.exe"),
    ] {
        let Some(fixture) = Fixture::new(format, true, true) else {
            skip_missing_stubs()?;
            return Ok(());
        };
        // The format is decided from the archive signature, not its extension.
        let summary = nano_installer_core::inspect_project(&fixture.project)?;
        assert_eq!(
            summary.payload_format, format,
            "the archive signature routed to the wrong backend"
        );
        let mut request = BuildRequest::new(&fixture.project);
        request.output = Some(fixture.setup.clone());
        request.stub_directory = Some(fixture.stubs.clone());
        let mut reported = Vec::new();
        let result = build_project_with_progress(request, |event| reported.push(event.message))?;

        // The runtime that got embedded is the one the format names, both as
        // the path the build returned and as the step it reported.
        assert_eq!(
            result.stub_path.file_name().and_then(|name| name.to_str()),
            Some(expected_backend),
            "the build packed the wrong runtime for {}",
            format.label()
        );
        assert!(
            reported
                .iter()
                .any(|message| message.contains(expected_backend)),
            "the build never reported {expected_backend}: {reported:?}"
        );
        assert!(fixture.setup.is_file());
    }
    Ok(())
}

/// A setup an integrator has signed is still a setup.
///
/// Signing is the release pipeline's step, not the builder's, and Authenticode
/// appends its certificate table behind everything the build wrote, footer
/// included. A runtime that only looked at the last bytes of its own file found
/// no bundle at all and refused to install, so this is what a signed setup has
/// to survive.
#[test]
fn a_setup_with_a_signature_appended_still_installs() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;
    append_certificate_table(&fixture.setup)?;

    let output = fixture.install()?;
    assert!(
        output.status.success(),
        "a setup with a signature appended refused to install: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "a setup with a signature appended deployed nothing"
    );
    assert!(
        fixture.read_uninstall_entry()?.is_some(),
        "a setup with a signature appended registered nothing"
    );
    Ok(())
}

/// A project authored with declarative JSON layouts and `gpui-kit` theme
/// settings builds a real setup, installs its payload and uninstaller, and
/// removes everything cleanly on uninstall.
#[test]
fn a_declarative_json_gpui_project_installs_and_uninstalls() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let layouts_dir = fixture.project.join("layouts");
    std::fs::write(
        layouts_dir.join("welcome.json"),
        r#"{
            "title": "@title",
            "width": 680,
            "height": 440,
            "body": [
                { "type": "heading", "text": "@title" },
                { "type": "input", "id": "editDir", "bind": "install_path", "placeholder": "C:\\Program Files\\E2eProbe" },
                { "type": "button", "id": "start", "label": "@install", "variant": "primary", "action": "install" }
            ]
        }"#,
    )?;
    std::fs::write(
        layouts_dir.join("installing.json"),
        r#"{
            "title": "@title",
            "width": 680,
            "height": 440,
            "body": [
                { "type": "heading", "text": "@installing" },
                { "type": "progress", "id": "progress_bar", "bind": "progress" }
            ]
        }"#,
    )?;
    std::fs::write(
        layouts_dir.join("finish.json"),
        r#"{
            "title": "@title",
            "width": 680,
            "height": 440,
            "body": [
                { "type": "heading", "text": "@done" },
                { "type": "button", "id": "close", "label": "@close", "variant": "primary", "action": "close" }
            ]
        }"#,
    )?;
    std::fs::write(
        layouts_dir.join("uninstall.json"),
        r#"{
            "title": "@title",
            "width": 680,
            "height": 440,
            "body": [
                { "type": "heading", "text": "@uninstall" },
                { "type": "button", "id": "remove", "label": "@uninstall", "variant": "danger", "action": "uninstall" }
            ]
        }"#,
    )?;
    std::fs::write(
        fixture.project.join("locales/en-US.json"),
        r#"{
            "title": "Modern GPUI Probe",
            "install": "Install",
            "installing": "Installing...",
            "done": "Complete",
            "close": "Finish",
            "uninstall": "Uninstall"
        }"#,
    )?;
    fixture.edit_config(|config| {
        config["ui"] = serde_json::json!({
            "renderer": "gpui",
            "theme": "dark",
            "accent": "#0ea5e9",
            "dpi_aware": true
        });
        config["wizard"] = serde_json::json!({
            "pages": [
                { "id": "welcome", "layout": "layouts/welcome.json" },
                { "id": "installing", "layout": "layouts/installing.json" },
                { "id": "finish", "layout": "layouts/finish.json" }
            ],
            "uninstall_pages": [
                { "id": "uninstall", "layout": "layouts/uninstall.json" }
            ]
        });
    })?;

    let summary = nano_installer_core::inspect_project(&fixture.project)?;
    assert_eq!(summary.ui_renderer, "gpui");
    assert_eq!(summary.layout_format, "json");
    assert_eq!(summary.ui_theme, "dark");
    assert_eq!(summary.ui_accent.as_deref(), Some("#0EA5E9"));
    fixture.build()?;

    let install_output = fixture.install()?;
    assert!(
        install_output.status.success(),
        "declarative JSON setup failed to install: {}",
        String::from_utf8_lossy(&install_output.stderr)
    );
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "declarative JSON setup deployed no payload"
    );
    assert!(
        fixture.read_uninstall_entry()?.is_some(),
        "declarative JSON setup wrote no uninstall registration"
    );

    let uninstall_output = fixture.uninstall()?;
    assert!(
        uninstall_output.status.success(),
        "declarative JSON uninstaller failed: {}",
        String::from_utf8_lossy(&uninstall_output.stderr)
    );
    wait_for_removal(&fixture.destination);
    assert!(
        !fixture.destination.exists(),
        "declarative JSON installation directory survived uninstall"
    );
    assert!(
        fixture.read_uninstall_entry()?.is_none(),
        "declarative JSON uninstall entry survived uninstall"
    );
    Ok(())
}

/// Appends a certificate table the way Authenticode does: a length, a revision
/// and a type in front of the signature blob, all of it behind the bundle.
///
/// The bytes stand in for a real signature, which this suite has no certificate
/// to produce; what matters to the runtime is only that the footer is no longer
/// the last thing in the file.
fn append_certificate_table(setup: &Path) -> anyhow::Result<()> {
    let signature = [0x5Au8; 1024];
    let mut table = Vec::with_capacity(signature.len() + 8);
    table.extend_from_slice(&u32::try_from(signature.len() + 8)?.to_le_bytes());
    table.extend_from_slice(&0x0200u16.to_le_bytes());
    table.extend_from_slice(&0x0002u16.to_le_bytes());
    table.extend_from_slice(&signature);

    let mut bytes = std::fs::read(setup)?;
    bytes.extend_from_slice(&table);
    std::fs::write(setup, bytes)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// What the project runs on the finished files
// ---------------------------------------------------------------------------

/// A project signs its own build, and the builder hands it the files: the
/// uninstaller while it is still a file of its own, the setup once it is
/// complete on disk. These are NSIS's `!finalize` and `!uninstfinalize`; what
/// the command does with the file is the project's business, so here it records
/// which file it was given and stamps a mark into it.
#[test]
fn a_finalize_command_runs_on_the_finished_setup_and_uninstaller() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let log = fixture.case_path("finalize.log");
    // A program of the project's own, standing in for a signer: it appends the
    // file it was handed to a log and leaves a mark in that file.
    let write_command = |name: &str, label: &str| {
        std::fs::write(
            fixture.case_path(name),
            format!(
                "@echo off\r\n>>\"{log}\" echo {label} %~1\r\n>>\"%~1\" echo {label}-finalize-mark\r\n",
                log = log.display()
            ),
        )
    };
    write_command("uninstaller-finalize.cmd", "uninstaller")?;
    write_command("installer-finalize.cmd", "installer")?;
    fixture.edit_config(|config| {
        // Both are quoted, as a real command naming a program under a path with
        // a space in it would be.
        config["finalize"] = serde_json::json!({
            "uninstaller": format!(
                "\"{}\" \"%1\"",
                fixture.case_path("uninstaller-finalize.cmd").display()
            ),
            "installer": format!(
                "\"{}\" \"%1\"",
                fixture.case_path("installer-finalize.cmd").display()
            ),
        });
    })?;

    fixture.build()?;

    // The uninstaller was stamped before it was embedded, so the mark is inside
    // the entry the setup carries rather than on some file beside it.
    let bytes = std::fs::read(&fixture.setup)?;
    let (offset, size) = bundle_entry(&fixture.setup, "runtime/uninst.exe")?;
    assert!(
        bytes[offset..offset + size].ends_with(b"uninstaller-finalize-mark\r\n"),
        "the embedded uninstaller does not carry what the project's command wrote into it"
    );
    // The setup was stamped after it was finished, footer and all: the mark sits
    // behind the bundle, which is exactly what a signature does to the file.
    assert!(
        bytes.ends_with(b"installer-finalize-mark\r\n"),
        "the finished setup does not carry what the project's command wrote into it"
    );

    let log_text = std::fs::read_to_string(&log)?;
    let lines: Vec<&str> = log_text.lines().collect();
    assert_eq!(
        lines.len(),
        2,
        "each command should have run once: {log_text}"
    );
    assert!(lines[0].starts_with("uninstaller "), "{log_text}");
    assert!(lines[1].starts_with("installer "), "{log_text}");
    // The uninstaller is handed a file of its own, and the setup is handed the
    // file this case asked for.
    assert!(
        !lines[0].contains("E2eProbe_Setup.exe"),
        "the uninstaller command was handed the setup instead: {log_text}"
    );
    assert!(
        lines[1].ends_with(&fixture.setup.display().to_string()),
        "the installer command was handed something else: {log_text}"
    );

    // And a setup that grew behind its footer still installs.
    fixture.install()?;
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "a stamped setup deployed nothing"
    );
    assert!(
        fixture.read_uninstall_entry()?.is_some(),
        "a stamped setup registered nothing"
    );
    Ok(())
}

/// A command that refuses the file stops the build, and the setup it refused is
/// not left where the next step of a pipeline would pick it up and ship a file
/// nobody signed.
#[test]
fn a_finalize_command_that_fails_stops_the_build() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.edit_config(|config| {
        config["finalize"] = serde_json::json!({
            "installer": "echo the signer refused this file& exit /b 7"
        });
    })?;

    let mut messages = Vec::new();
    let mut request = BuildRequest::new(&fixture.project);
    request.output = Some(fixture.setup.clone());
    request.stub_directory = Some(fixture.stubs.clone());
    let error = build_project_with_progress(request, |event| messages.push(event.message))
        .expect_err("a command that refused the file stops the build");
    let error = format!("{error:#}");
    assert!(error.contains("finalize.installer"), "{error}");
    assert!(error.contains("exit code 7"), "{error}");
    // What the command printed is in the build log: that is where the reason a
    // signer gave for refusing the file has to be readable.
    assert!(
        messages
            .iter()
            .any(|message| message.contains("the signer refused this file")),
        "the command's own output never reached the log: {messages:?}"
    );
    assert!(
        !fixture.setup.exists(),
        "a setup the project's own command refused stayed at {}",
        fixture.setup.display()
    );
    Ok(())
}

/// A project signs the package it deploys, and not only the setup inside it.
///
/// The package is a file this build finished too: an estate deploys the `.msi`,
/// so that is the file whose signature a machine checks. The command here stands
/// in for a signer -- it records which file it was handed and rewrites it, which
/// is what signing does -- and the case holds the build to handing over the
/// package and to reporting the package that is really on disk afterwards.
#[test]
fn a_finalize_command_runs_on_the_package_a_build_writes() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let log = fixture.case_path("package-finalize.log");
    let signer = fixture.case_path("package-finalize.cmd");
    std::fs::write(
        &signer,
        format!(
            "@echo off\r\n>>\"{log}\" echo package %~1\r\n>>\"%~1\" echo package-finalize-mark\r\n",
            log = log.display()
        ),
    )?;
    fixture.edit_config(|config| {
        config["finalize"] = serde_json::json!({
            "package": format!("\"{}\" \"%1\"", signer.display()),
        });
    })?;

    let package = fixture.case_path("E2eProbe-Package.msi");
    let built = fixture
        .build_package(&package)?
        .msi
        .expect("a package was written");

    let text = std::fs::read_to_string(&log)?;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "the command should have run once: {text}");
    assert!(lines[0].starts_with("package "), "{text}");
    assert!(
        lines[0].ends_with(&package.display().to_string()),
        "the command was handed something other than the package: {text}"
    );
    // What the command wrote into the file is the file that ships, so the size
    // the build reports has to be read after it rather than from the wrapper this
    // build wrote first.
    let on_disk = std::fs::metadata(&package)?.len();
    assert!(on_disk > 0);
    assert_eq!(
        built.output_size, on_disk,
        "the build reports a package size that is not the file the command left"
    );
    Ok(())
}

/// A command that refuses the package stops the build, and the package it refused
/// is not left where the next step of a pipeline would pick it up and deploy a
/// package nobody signed.
#[test]
fn a_finalize_command_that_refuses_the_package_stops_the_build() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.edit_config(|config| {
        config["finalize"] = serde_json::json!({
            "package": "echo the signer refused this package& exit /b 9"
        });
    })?;

    let package = fixture.case_path("E2eProbe-Package.msi");
    let error = fixture
        .build_package(&package)
        .expect_err("a command that refused the package stops the build");
    let error = format!("{error:#}");
    assert!(error.contains("finalize.package"), "{error}");
    assert!(error.contains("exit code 9"), "{error}");
    assert!(
        !package.exists(),
        "a package the project's own command refused stayed at {}",
        package.display()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Install
// ---------------------------------------------------------------------------

/// The whole point of a setup: the payload lands on disk, a manifest records
/// what was written, an uninstall entry is registered, and the payload's own
/// bytes survive the trip.
#[test]
fn a_built_setup_installs_its_payload_and_registers_an_uninstall_entry() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;
    fixture.install()?;

    let destination = &fixture.destination;
    assert!(
        destination.join("E2eProbe.exe").is_file(),
        "the product exe is missing"
    );
    assert!(
        destination.join("uninst.exe").is_file(),
        "no uninstaller was embedded"
    );
    assert!(
        destination.join("nano-installer-manifest.json").is_file(),
        "no manifest was written"
    );

    // The nested payload file has to come back byte for byte: a truncating or
    // reordering extractor still produces a file of the right name.
    let nested = destination.join("data/expected.bin");
    assert!(
        nested.is_file(),
        "the nested payload directory was not recreated"
    );
    assert_eq!(
        std::fs::read(&nested)?,
        (0u8..=255).collect::<Vec<u8>>(),
        "the extracted payload does not match what was archived"
    );

    // The manifest is what the uninstaller replays, so it has to list the files
    // that were actually deployed.
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(
        destination.join("nano-installer-manifest.json"),
    )?)?;
    assert_eq!(manifest["version"], 1);
    let listed = manifest["files"].to_string();
    assert!(
        listed.contains("E2eProbe.exe"),
        "the manifest does not list the product exe"
    );
    assert!(
        listed.contains("expected.bin"),
        "the manifest does not list the nested file"
    );

    // The registration points Windows back at the deployed uninstaller.
    let entry = fixture.read_uninstall_entry()?.expect("an uninstall entry");
    let uninstall_string = entry["UninstallString"].as_str().unwrap_or_default();
    assert!(
        uninstall_string.contains("uninst.exe"),
        "the uninstall entry does not name the uninstaller: {uninstall_string}"
    );
    assert_eq!(entry["DisplayName"], "E2eProbe");
    Ok(())
}

/// A package carries the setup and drives it with no window, so an estate that
/// deploys through Windows Installer gets the product the setup installs, and
/// taking the package away again takes the product with it.
///
/// The package decides where the product goes, so the case names a directory on
/// the command line the way an administrator would: the removal has to find the
/// product there rather than where the package would have put it by itself.
#[test]
fn a_package_installs_the_product_the_setup_carries_and_removes_it_again() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let name = fixture.uniquely_named()?;
    let package = fixture.case_path("E2eProbe.msi");
    fixture.build_package(&package)?;
    assert!(package.is_file(), "no package was written");

    let install_log = fixture.case_path("package-install.log");
    run_msiexec(
        &package,
        "/i",
        &[format!("INSTALLDIR={}", fixture.destination.display())],
        &install_log,
    )?;

    let destination = &fixture.destination;
    assert!(
        destination.join("E2eProbe.exe").is_file(),
        "the package did not install the product"
    );
    assert!(
        destination.join("uninst.exe").is_file(),
        "the package did not deploy the uninstaller"
    );
    assert!(
        destination.join("nano-installer-manifest.json").is_file(),
        "the package did not install the product the setup knows about"
    );
    let entry = fixture
        .read_uninstall_entry()?
        .expect("the product registered itself");
    assert_eq!(entry["DisplayName"], serde_json::json!(name));
    // The registration points at the directory the package really used, so a
    // trailing separator is the only difference a comparison may forgive.
    let location = entry["InstallLocation"].as_str().unwrap_or_default();
    assert_eq!(
        Path::new(location.trim_end_matches('\\')),
        destination,
        "the product does not say where the package put it"
    );
    // What the package recorded is what its removal reads, so the directory it
    // installed into has to be there whether or not the caller named one.
    let tracking = read_registry_string(
        &format!(r"HKCU\Software\nano-installer e2e\{name}"),
        "InstallLocation",
    )?;
    assert!(
        tracking
            .as_deref()
            .is_some_and(|value| value.starts_with(&destination.display().to_string())),
        "the package did not record where it installed the product: {tracking:?}"
    );

    let uninstall_log = fixture.case_path("package-uninstall.log");
    run_msiexec(&package, "/x", &[], &uninstall_log)?;
    // The removal is what the product's own uninstaller does, and that happens
    // while `msiexec` is still exiting: it copies itself out, waits for itself,
    // and only then takes the directory. Asking whether the directory is gone
    // the moment `msiexec` returns is asking a question that has not been
    // answered yet -- which is how this case failed once, under the load of the
    // whole suite, and passed alone in 13.6 s.
    wait_for_removal(destination);
    assert!(
        !destination.exists(),
        "the product is still on disk after the package was removed"
    );
    assert!(
        fixture.read_uninstall_entry()?.is_none(),
        "the product is still registered after the package was removed"
    );
    Ok(())
}

/// A package re-released on the same day replaces what the earlier one put
/// there.
///
/// Windows Installer compares three version fields, so `1.0.0-r2` ships the same
/// package version as `1.0.0`. What has to happen is that installing it leaves
/// the release it carries on the machine: the Installer refuses a package whose
/// product code and version are ones it already has (1638), so the re-release is
/// a product of its own and the search in its own tables is what takes the
/// release it replaces away. Nothing here may end with two products, a refusal,
/// or the first release still installed.
#[test]
fn a_package_released_again_on_the_same_day_replaces_what_it_installed() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let name = fixture.uniquely_named()?;
    let first = fixture.case_path("E2eProbe-rebuild-1.msi");
    let built = fixture.build_package(&first)?;
    let built = built.msi.expect("a package");
    let product_code = built.product_code.clone();
    let upgrade_code = built.upgrade_code.clone();
    run_msiexec(
        &first,
        "/i",
        &[format!("INSTALLDIR={}", fixture.destination.display())],
        &fixture.case_path("rebuild-first.log"),
    )?;
    let entry = fixture
        .read_uninstall_entry()?
        .expect("the product registered itself");
    assert_eq!(
        entry["DisplayVersion"],
        serde_json::json!("1.0.0"),
        "the first release did not register itself"
    );

    // The second release of the same day carries one more file and its version
    // suffix, which is the only part of the version Windows Installer cannot
    // compare.
    fixture.archive_with(
        PayloadFormat::Zip,
        true,
        &[("data/second.txt", b"second release\r\n")],
    )?;
    fixture.edit_config(|config| {
        config["project"]["version"] = serde_json::json!("1.0.0-r2");
    })?;
    let second = fixture.case_path("E2eProbe-rebuild-2.msi");
    let rebuilt = fixture.build_package(&second)?;
    let rebuilt = rebuilt.msi.expect("a package");
    assert_ne!(
        rebuilt.product_code, product_code,
        "a release with a version of its own cannot share a product code with the one it re-releases"
    );
    assert_eq!(
        rebuilt.upgrade_code, upgrade_code,
        "a re-release has to stay findable by the code that names the product"
    );
    run_msiexec(
        &second,
        "/i",
        &[format!("INSTALLDIR={}", fixture.destination.display())],
        &fixture.case_path("rebuild-second.log"),
    )?;

    assert!(
        fixture.destination.join("data/second.txt").is_file(),
        "the re-release did not install its own payload"
    );
    let entry = fixture
        .read_uninstall_entry()?
        .expect("the product registered itself again");
    assert_eq!(entry["DisplayName"], serde_json::json!(name));
    assert_eq!(
        entry["DisplayVersion"],
        serde_json::json!("1.0.0-r2"),
        "the release on the machine is not the one that was installed last"
    );
    // The release it replaces is gone rather than sitting beside it: a package
    // whose product is still installed answers a removal, and one whose product
    // was taken away has nothing to remove.
    run_msiexec_expecting_failure(
        &first,
        "/x",
        &fixture.case_path("rebuild-first-uninstall.log"),
    )?;

    // One product, so one removal: what the re-release left behind is what the
    // machine gives up.
    run_msiexec(
        &second,
        "/x",
        &[],
        &fixture.case_path("rebuild-uninstall.log"),
    )?;
    // For the same reason as the removal above: what the package removed is
    // taken away by the product's own uninstaller, which is still running when
    // `msiexec` returns.
    wait_for_removal(&fixture.destination);
    assert!(
        !fixture.destination.exists(),
        "the product is still on disk after the package was removed"
    );
    assert!(
        fixture.read_uninstall_entry()?.is_none(),
        "the product is still registered after the package was removed"
    );
    Ok(())
}

/// A newer package replaces the older product instead of sitting beside it.
///
/// The two versions carry the same upgrade code, which is what lets the newer
/// one find the older one, and the older product is taken away before the newer
/// setup runs: the setup installs over whatever it finds, so a removal that ran
/// afterwards would take the new product away with the old one.
#[test]
fn a_newer_package_upgrades_the_product_the_older_one_installed() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let name = fixture.uniquely_named()?;
    let first = fixture.case_path("E2eProbe-1.msi");
    let built = fixture.build_package(&first)?;
    let upgrade_code = built.msi.expect("a package").upgrade_code.clone();
    let install_log = fixture.case_path("first-install.log");
    run_msiexec(
        &first,
        "/i",
        &[format!("INSTALLDIR={}", fixture.destination.display())],
        &install_log,
    )?;

    fixture.edit_config(|config| config["project"]["version"] = serde_json::json!("1.0.1"))?;
    let second = fixture.case_path("E2eProbe-2.msi");
    let rebuilt = fixture.build_package(&second)?;
    let rebuilt = rebuilt.msi.expect("a package");
    assert_eq!(
        rebuilt.upgrade_code, upgrade_code,
        "a new version has to keep the code that names the product across versions"
    );
    let upgrade_log = fixture.case_path("second-install.log");
    run_msiexec(
        &second,
        "/i",
        &[format!("INSTALLDIR={}", fixture.destination.display())],
        &upgrade_log,
    )?;

    let entry = fixture
        .read_uninstall_entry()?
        .expect("the newer product registered itself");
    assert_eq!(
        entry["DisplayVersion"],
        serde_json::json!("1.0.1"),
        "the machine still holds the older product"
    );
    assert_eq!(entry["DisplayName"], serde_json::json!(name));
    // The older product is gone rather than sitting beside the newer one: a
    // package whose product is still installed answers a removal, and one whose
    // product was taken away has nothing to remove.
    run_msiexec_expecting_failure(&first, "/x", &fixture.case_path("first-uninstall.log"))?;
    run_msiexec(
        &second,
        "/x",
        &[],
        &fixture.case_path("second-uninstall.log"),
    )?;
    // The product's own uninstaller does the removing, and it is still running
    // when `msiexec` returns.
    wait_for_removal(&fixture.destination);
    assert!(
        !fixture.destination.exists(),
        "the upgraded product is still on disk after the package was removed"
    );
    Ok(())
}

/// A package drives the setup with no window, so a project that never declared
/// a windowless flow has nothing for the package to run.
///
/// Refusing the build is what keeps a project from shipping a package that
/// cannot install: the failure names the setting the project has to turn on.
#[test]
fn a_project_that_cannot_run_without_a_window_is_refused_a_package() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, false, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let error = fixture
        .build_package(&fixture.case_path("E2eProbe.msi"))
        .expect_err("a project without a windowless flow cannot be packaged");
    let text = format!("{error:#}");
    assert!(
        text.contains("silent_mode_support"),
        "the failure does not name what the project is missing: {text}"
    );
    assert!(
        !fixture.case_path("E2eProbe.msi").exists(),
        "a refused build left a package behind"
    );
    Ok(())
}

/// The uninstall entry is the whole of what Windows shows a user, so it has to
/// carry the fields an installation list reads: the size as a number, a command
/// that removes the product without a window, and the two flags that keep
/// Windows from offering a repair or a modify step this installer does not
/// have. A string where a number belongs reads as an absent field.
#[test]
fn the_uninstall_entry_reports_the_size_the_quiet_uninstall_and_no_repair() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;
    fixture.install()?;
    let key = fixture.registry_key();

    // What a script or an administrator runs to remove the product unattended:
    // the deployed uninstaller, told to keep its window out of the way.
    let (kind, quiet) =
        read_registry_value(&key, "QuietUninstallString")?.expect("no quiet uninstall command");
    assert_eq!(kind, "REG_SZ", "the quiet command is stored as {kind}");
    assert!(
        quiet.contains("uninst.exe") && quiet.ends_with("--silent"),
        "the quiet command does not run the uninstaller silently: {quiet}"
    );

    // The size is what the directory takes: every file the installation owns,
    // the uninstaller included, in the kilobytes Windows counts in.
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(
        fixture.destination.join("nano-installer-manifest.json"),
    )?)?;
    let owned = manifest["files"]
        .as_array()
        .expect("the manifest lists the deployed files")
        .iter()
        .filter_map(|value| value.as_str())
        .map(|relative| fixture.destination.join(relative))
        .chain(std::iter::once(fixture.destination.join("uninst.exe")))
        .filter_map(|path| std::fs::metadata(path).ok())
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len())
        .sum::<u64>()
        / 1024;
    let (kind, size) = read_registry_value(&key, "EstimatedSize")?.expect("no estimated size");
    assert_eq!(kind, "REG_DWORD", "the size is stored as {kind}");
    let reported = u32::from_str_radix(size.trim_start_matches("0x"), 16)
        .unwrap_or_else(|_| panic!("the size is not a number: {size}"));
    assert_eq!(
        reported,
        u32::try_from(owned).unwrap_or(u32::MAX).max(1),
        "the entry reports {reported} KiB while the installation holds {owned} KiB"
    );

    // No repair and no modify step exists, and the flags say so: a button that
    // leads nowhere is worse than no button.
    for name in ["NoModify", "NoRepair"] {
        let (kind, value) = read_registry_value(&key, name)?.expect("a missing flag");
        assert_eq!(kind, "REG_DWORD", "{name} is stored as {kind}");
        assert_eq!(value, "0x1", "{name} is {value}");
    }
    Ok(())
}

/// A configured `%LOCALAPPDATA%` path has to be expanded before use, because an
/// unexpanded one is not absolute and an install refuses a relative directory.
/// This runs with no `--dir` at all, which is what a silent run without an
/// override does.
#[test]
fn a_configured_percent_path_is_expanded_and_used() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let name = format!("nano-installer-e2e-{}", fixture.id);
    let expected = fixture.set_configured_path(&format!("%TEMP%\\{name}"))?;
    // The fixture's own cleanup looks at `destination`, so point it at the path
    // this case actually installs into.
    let mut fixture = fixture;
    fixture.destination = expected.clone();
    fixture.build()?;

    run_silent(&fixture.setup, None)?;
    assert!(
        expected.join("E2eProbe.exe").is_file(),
        "nothing was installed into the configured path {}",
        expected.display()
    );
    Ok(())
}

/// The directory named on the command line wins over the configured one, which
/// is what lets a silent run choose where a product lands.
#[test]
fn an_explicit_directory_wins_over_the_configured_one() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let configured =
        fixture.set_configured_path(&format!("%TEMP%\\nano-installer-e2e-{}", fixture.id))?;
    fixture.build()?;

    fixture.install()?;
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "the explicit directory was not used"
    );
    assert!(
        !configured.join("E2eProbe.exe").exists(),
        "the configured path was used even though one was given: {}",
        configured.display()
    );
    let _ = std::fs::remove_dir_all(&configured);
    Ok(())
}

/// A project that never declared silent support must refuse a windowless run
/// rather than install unattended.
#[test]
fn a_project_without_silent_support_refuses_a_windowless_install() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, false, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;

    let result = fixture.install_expecting_failure()?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("silent_mode_support"),
        "the failure should name the switch to set: {stderr}"
    );
    assert!(
        !fixture.destination.exists(),
        "a refused run still created {}",
        fixture.destination.display()
    );
    Ok(())
}

/// A mistyped option has to stop the run. Installing into the configured default
/// instead would put files somewhere nobody asked for.
#[test]
fn an_unknown_silent_option_is_refused() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;

    let output = Command::new(&fixture.setup)
        .arg("--silent")
        .arg("--silnet")
        .output()?;
    assert!(!output.status.success(), "an unknown option was accepted");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--silnet"),
        "the error should name the offending option"
    );
    assert!(!fixture.destination.exists(), "files were written anyway");
    Ok(())
}

/// A windowless run leaves the record of itself where it was told to, and that
/// record holds what the wizard's own tail cannot.
///
/// The wizard keeps the last lines of a run in memory to explain a failure, and
/// a machine nobody can look at during an unattended deployment has no wizard at
/// all. The file is the whole run: which product went where, what the machine
/// was, and every line the project's own script wrote -- more of them than the
/// wizard would have kept.
#[test]
fn a_setup_writes_the_log_of_its_run_where_a_windowless_run_asks_for_it() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.write_script(
        "install.rhai",
        r#"
            let install_path = get_install_path();
            if !extract_payload_with_progress(0.0, 60.0) {
                return;
            }
            copy_uninstaller();
            for i in 1..=40 {
                log_info("script line " + i);
            }
            set_progress(90.0);
        "#,
    )?;
    fixture.write_script("uninstall.rhai", "run_tracked_uninstall(10.0, 90.0);")?;
    fixture.build()?;

    let installed_log = fixture.destination.with_extension("install.log");
    run_silent_logged(&fixture.setup, Some(&fixture.destination), &installed_log)?;
    let written = std::fs::read_to_string(&installed_log)?;
    for expected in [
        "nano-installer setup log",
        "run: install",
        "elevated: ",
        "windows: ",
        "machine: ",
        // The project's own name and version, which is what a support reader
        // needs to tell one product's log from another's.
        "product: E2eProbe 1.0.0",
        "install into: ",
        "info: preparing the installation",
        "info: running the project's own install script",
        "info: the installation is complete",
    ] {
        assert!(
            written.contains(expected),
            "{expected} is missing:\n{written}"
        );
    }
    assert!(
        written.contains(&format!("install into: {}", fixture.destination.display())),
        "the log does not say where the product went:\n{written}"
    );
    // Forty lines, where the wizard would have kept the last thirty-two: the
    // file is the whole run and not the tail of one.
    let script_lines = written
        .lines()
        .filter(|line| line.contains("info: script line "))
        .count();
    assert_eq!(script_lines, 40, "the script's own lines are not all here");

    // An uninstall logs the same way, and says which of the two it is.
    let removed_log = fixture.destination.with_extension("uninstall.log");
    run_silent_logged(&fixture.destination.join("uninst.exe"), None, &removed_log)?;
    let written = std::fs::read_to_string(&removed_log)?;
    for expected in [
        "run: uninstall",
        "product: E2eProbe 1.0.0",
        "info: running the project's own uninstall script",
        "info: the product is removed",
    ] {
        assert!(
            written.contains(expected),
            "{expected} is missing:\n{written}"
        );
    }
    assert!(
        written.contains(&format!("remove from: {}", fixture.destination.display())),
        "the log does not say what was removed:\n{written}"
    );
    Ok(())
}

/// A run that fails leaves its log behind and names it to whoever started it.
///
/// This is the file a user is asked for: the run is over, the machine is back
/// the way it was, and the only thing left that says what happened is the log
/// the setup wrote -- which is why it may not live inside the installation the
/// failed run removed.
#[test]
fn a_failing_run_leaves_its_log_behind_and_names_it() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.write_script(
        "install.rhai",
        r#"
            log_info("about to fail");
            throw "the probe refuses to install";
        "#,
    )?;
    fixture.build()?;

    let log = fixture.destination.with_extension("failure.log");
    let output =
        silent_command_logged(&fixture.setup, Some(&fixture.destination), &log).output()?;
    assert!(!output.status.success(), "the failing script was accepted");

    // The caller is told where the log is, because that is the one thing it can
    // pass on.
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("A log of this run is at:") && stderr.contains(&log.display().to_string()),
        "the failure does not name its log: {stderr}"
    );

    let written = std::fs::read_to_string(&log)?;
    for expected in [
        "product: E2eProbe 1.0.0",
        "info: preparing the installation",
        "info: about to fail",
        "error: project script failed",
        "the probe refuses to install",
    ] {
        assert!(
            written.contains(expected),
            "{expected} is missing:\n{written}"
        );
    }
    assert!(
        !written.contains("info: the run finished"),
        "a failed run reported itself as finished:\n{written}"
    );
    // The log outlives the failure even though the failed run took the
    // installation with it.
    assert!(
        !fixture.destination.exists(),
        "a failed run left {} behind",
        fixture.destination.display()
    );
    assert!(log.is_file(), "the log did not survive the rollback");
    Ok(())
}

// ---------------------------------------------------------------------------
// Upgrade
// ---------------------------------------------------------------------------

/// A project that drives its own install can be installed over its own previous
/// version.
///
/// The built-in flow knows what it deployed because it deployed it; a script
/// deploys through the same primitives, so the run has to be able to say what
/// those wrote. A run that only compared the directory before and after saw
/// nothing new on a re-install and refused the whole thing with "the install
/// script did not deploy E2eProbe.exe", which is what Windows 7 acceptance
/// found when it put a second release over the first.
#[test]
fn a_script_driven_install_replaces_its_own_previous_version() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.write_script(
        "install.rhai",
        r#"
        copy_uninstaller();
        if !extract_payload() {
            return;
        }
        "#,
    )?;
    fixture.build()?;
    let log = fixture.destination.with_extension("install.log");
    let first = run_silent_logged(&fixture.setup, Some(&fixture.destination), &log);
    anyhow::ensure!(
        first.is_ok(),
        "the first install failed:\n{}",
        std::fs::read_to_string(&log).unwrap_or_else(|_| "no log".to_string())
    );
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "the first install did not deploy the product"
    );

    // Over the top of itself: every file the payload carries is already there.
    let second = run_silent_logged(&fixture.setup, Some(&fixture.destination), &log);
    anyhow::ensure!(
        second.is_ok(),
        "the second install failed:\n{}",
        std::fs::read_to_string(&log).unwrap_or_else(|_| "no log".to_string())
    );
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "the product went missing"
    );

    // And what it recorded is what an uninstall takes away again.
    fixture.uninstall()?;
    assert!(
        !fixture.destination.join("E2eProbe.exe").is_file(),
        "the uninstall left the product behind"
    );
    Ok(())
}

/// Installing this version over the previous one replaces the product and drops
/// the files the new payload no longer ships.
#[test]
fn installing_over_an_existing_installation_drops_stale_files() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    // The first payload carries a file the second one will not.
    fixture.archive_with(PayloadFormat::Zip, true, &[("stale/old.txt", b"obsolete")])?;
    fixture.build()?;
    fixture.install()?;
    let stale = fixture.destination.join("stale/old.txt");
    assert!(
        stale.is_file(),
        "the first install did not deploy the extra file"
    );

    // Rebuild without it, and install over the top.
    fixture.archive_payload(PayloadFormat::Zip, true)?;
    fixture.build()?;
    fixture.install()?;

    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "the product went missing"
    );
    assert!(
        !stale.exists(),
        "the upgrade left the dropped file behind: {}",
        stale.display()
    );
    Ok(())
}

/// A local settings file the product wrote is not part of the payload, so an
/// upgrade must leave it alone.
#[test]
fn an_upgrade_keeps_a_file_the_payload_does_not_own() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;
    fixture.install()?;

    let user_file = fixture.destination.join("user-settings.ini");
    std::fs::write(&user_file, b"[user]\nvalue=1\n")?;

    fixture.build()?;
    fixture.install()?;

    assert!(
        user_file.is_file(),
        "the upgrade deleted a file it does not own: {}",
        user_file.display()
    );
    assert_eq!(std::fs::read(&user_file)?, b"[user]\nvalue=1\n");
    Ok(())
}

/// An update package is a setup built from the release it replaces: it carries
/// only the files whose bytes changed, installs over exactly that release, and
/// leaves the files it did not carry where the first install put them.
#[test]
fn an_update_package_carries_only_what_changed() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    // A file both releases ship unchanged, large enough that carrying it again
    // would be visible in the size of the setup. The bytes come from a hash of
    // the offset, so the archiver cannot squeeze them away.
    let runtime = (0..512 * 1024u32)
        .map(|index| (index.wrapping_mul(2_654_435_761) ^ (index >> 7)) as u8)
        .collect::<Vec<u8>>();
    // The release the update is built from: what the next version keeps, and one
    // file it drops.
    fixture.archive_with(
        PayloadFormat::Zip,
        true,
        &[
            ("data/runtime.bin", runtime.as_slice()),
            ("data/legacy.bin", b"dropped in the next release"),
        ],
    )?;
    let previous = fixture.keep_payload("app-v1.archive")?;
    fixture.build()?;
    fixture.install()?;
    let kept = fixture.destination.join("data/expected.bin");
    let installed_runtime = fixture.destination.join("data/runtime.bin");
    assert_eq!(
        std::fs::read(&kept)?,
        (0u8..=255).collect::<Vec<u8>>(),
        "the first install did not deploy the payload as it was archived"
    );
    assert_eq!(
        std::fs::read(&installed_runtime)?,
        runtime,
        "the first install did not deploy the large file as it was archived"
    );

    // The next version: a new product exe, one new file, and the file the
    // release before it shipped is gone.
    fixture.archive_with(
        PayloadFormat::Zip,
        true,
        &[
            ("data/runtime.bin", runtime.as_slice()),
            ("E2eProbe.exe", SECOND_RELEASE_EXE),
            ("data/added.bin", b"added in this release"),
        ],
    )?;
    fixture.edit_config(|config| config["project"]["version"] = serde_json::json!("1.1.0"))?;

    // The same release as a full setup as well, so the size the update package
    // came to is measured against what it saves rather than against a number.
    let full = fixture.build_to(&fixture.setup)?;
    assert!(
        full.update.is_none(),
        "a full setup reported an update package"
    );
    let update_setup = fixture.case_path("E2eProbe_Update.exe");
    let update = fixture.build_update(&previous, &update_setup)?;
    let summary = update
        .update
        .context("the build reported no update summary")?;
    assert_eq!(
        summary.kept, 2,
        "the two releases share the payload file and the large file, and nothing else"
    );
    assert_eq!(
        summary.changed, 2,
        "the update carries the product exe and the file this release adds"
    );
    let full_size = std::fs::metadata(&fixture.setup)?.len();
    let update_size = std::fs::metadata(&update_setup)?.len();
    assert!(
        update_size < full_size,
        "the update package ({update_size} bytes) is no smaller than the full setup ({full_size} bytes)"
    );

    // What the update does on the machine it was built for.
    let log = fixture.case_path("update.log");
    run_silent_logged(&update_setup, Some(&fixture.destination), &log)?;
    assert_eq!(
        std::fs::read(fixture.destination.join("E2eProbe.exe"))?,
        SECOND_RELEASE_EXE,
        "the update did not deploy the new product exe"
    );
    assert!(
        fixture.destination.join("data/added.bin").is_file(),
        "the update did not deploy the file this release adds"
    );
    assert!(
        !fixture.destination.join("data/legacy.bin").exists(),
        "the update left the file this release drops behind"
    );
    // The files the update does not carry are the ones the first install wrote,
    // byte for byte and untouched.
    assert_eq!(std::fs::read(&kept)?, (0u8..=255).collect::<Vec<u8>>());
    assert_eq!(std::fs::read(&installed_runtime)?, runtime);
    let written = std::fs::read_to_string(&log)?;
    assert!(
        written.contains("update package: 2 file(s) verified in place, 2 deployed"),
        "the log does not report what the update did:\n{written}"
    );

    // What the update kept is part of the installation, so an uninstall takes it
    // back along with the files it wrote.
    fixture.uninstall()?;
    assert!(
        !kept.exists() && !installed_runtime.exists(),
        "the uninstall left a file the update had kept behind"
    );
    Ok(())
}

/// An update package installs over one release, and says so where the files it
/// expects are missing or hold something else.
#[test]
fn an_update_package_refuses_a_machine_it_does_not_fit() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let previous = fixture.keep_payload("app-v1.archive")?;
    fixture.build()?;

    fixture.archive_with(
        PayloadFormat::Zip,
        true,
        &[("E2eProbe.exe", SECOND_RELEASE_EXE)],
    )?;
    let update_setup = fixture.case_path("E2eProbe_Update.exe");
    fixture.build_update(&previous, &update_setup)?;

    // A machine with nothing installed: an update replaces a release, and there
    // is nothing here for it to replace.
    let empty = fixture.case_path("empty-machine");
    let refused = run_expecting_failure(&update_setup, Some(&empty))?;
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("full setup"),
        "the refusal should say which setup to run instead: {stderr}"
    );
    assert!(
        !empty.exists(),
        "a refused update created {}",
        empty.display()
    );

    // A machine holding another release of the same product: the file the plan
    // expects is there, and it is not the file the plan was built from.
    fixture.install()?;
    std::fs::write(
        fixture.destination.join("data/expected.bin"),
        b"someone else's bytes",
    )?;
    let refused = run_expecting_failure(&update_setup, Some(&fixture.destination))?;
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("data/expected.bin") && stderr.contains("full"),
        "the refusal should name the file that does not fit and the way out: {stderr}"
    );
    assert_eq!(
        std::fs::read(fixture.destination.join("E2eProbe.exe"))?,
        b"MZ end-to-end probe executable\r\n",
        "a refused update wrote part of the next release anyway"
    );
    Ok(())
}

/// An update package is built from a project whose content is one payload.
///
/// A project that cuts its content into components has no one archive to compare
/// against, so it is told to ship the full setup rather than given an update
/// package that would install part of a product.
#[test]
fn a_component_project_is_refused_an_update_package() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let previous = fixture.keep_payload("app-v1.archive")?;
    fixture.components_project()?;
    for (name, entry) in [
        ("core.archive", ("core/runtime.txt", b"core".as_slice())),
        ("docs.archive", ("docs/readme.txt", b"docs".as_slice())),
        ("tools.archive", ("tools/tool.txt", b"tools".as_slice())),
        (
            "samples.archive",
            ("samples/sample.txt", b"samples".as_slice()),
        ),
    ] {
        fixture.archive_component(name, PayloadFormat::Zip, &[entry])?;
    }

    let update_setup = fixture.case_path("E2eProbe_Update.exe");
    let error = fixture
        .build_update(&previous, &update_setup)
        .expect_err("a project cut into components was given an update package");
    let message = format!("{error:#}");
    assert!(
        message.contains("components") && message.contains("full setup"),
        "the refusal should name the reason and the way out: {message}"
    );
    assert!(
        !update_setup.exists(),
        "a refused build left a setup behind: {}",
        update_setup.display()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Uninstall
// ---------------------------------------------------------------------------

/// Uninstall removes what it deployed, removes the registration, and removes the
/// installation directory itself.
#[test]
fn uninstalling_removes_the_product_the_registration_and_the_directory() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;
    fixture.install()?;
    assert!(
        fixture.read_uninstall_entry()?.is_some(),
        "nothing was registered to uninstall"
    );

    fixture.uninstall()?;
    // The directory goes once the cleaner copy exits, a moment after the
    // uninstaller itself returns.
    wait_for_removal(&fixture.destination);

    assert!(
        !fixture.destination.exists(),
        "the installation directory survived uninstall: {}",
        fixture.destination.display()
    );
    assert!(
        fixture.read_uninstall_entry()?.is_none(),
        "the uninstall registration survived uninstall"
    );
    Ok(())
}

/// A file the user put in the installation directory keeps the directory, which
/// is the promise the manifest cleanup makes, while the deployed files still go.
#[test]
fn uninstall_keeps_a_directory_that_still_holds_user_files() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;
    fixture.install()?;

    let keep = fixture.destination.join("user-notes.txt");
    std::fs::write(&keep, b"a file the user added")?;

    fixture.uninstall()?;
    wait_for_uninstaller_removal(&fixture.destination);

    assert!(keep.is_file(), "the user's own file was deleted");
    assert!(
        !fixture.destination.join("E2eProbe.exe").exists(),
        "the deployed product was not removed"
    );
    assert!(
        fixture.destination.exists(),
        "the directory holding a user file was removed anyway"
    );
    Ok(())
}

/// Uninstalling a project that never declared silent support is refused, so a
/// product cannot be removed unattended by a flag its author did not agree to.
#[test]
fn a_project_without_silent_support_refuses_a_windowless_uninstall() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;
    fixture.install()?;

    // Rewrite only the uninstall switch, leaving the install one on.
    let path = fixture.project.join("installer_config.json");
    let mut config: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    config["advanced"]["uninstall_mode_support"] = serde_json::Value::from(false);
    std::fs::write(&path, serde_json::to_vec_pretty(&config)?)?;
    fixture.build()?;
    // The deployed uninstaller still carries the old project, so install again
    // to deploy one built from the edited project.
    fixture.install()?;

    let output = Command::new(fixture.destination.join("uninst.exe"))
        .arg("--silent")
        .output()?;
    assert!(
        !output.status.success(),
        "a project without uninstall support was removed anyway"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("uninstall_mode_support"),
        "the failure should name the switch to set"
    );
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "the product was removed despite the refusal"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Project scripts
// ---------------------------------------------------------------------------

/// A project that ships its own steps has them carried into the setup and run
/// by the real runtime.
///
/// The in-process script tests drive the driver directly. What sits between the
/// project folder and that driver is packaging `scripts/` into the bundle and
/// finding it again from the stub, and a setup that loses either still passes
/// every one of them.
#[test]
fn a_setup_runs_the_projects_own_install_and_uninstall_scripts() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.write_script(
        "install.rhai",
        r#"
            let install_path = get_install_path();
            if !extract_payload_with_progress(0.0, 60.0) {
                return;
            }
            copy_uninstaller();
            write_file(path_join(install_path, "script-note.txt"), "written by the project script");
            reg_write_string(get_config_value("test.registry_key"), "InstallPath", install_path);
            set_status_key("status.installing_uninstaller");
            set_progress(80.0);
        "#,
    )?;
    fixture.write_script("uninstall.rhai", "run_tracked_uninstall(10.0, 90.0);")?;
    fixture.build()?;
    fixture.install()?;

    // The script's own file, the payload it extracted, and its registry value.
    assert_eq!(
        std::fs::read_to_string(fixture.destination.join("script-note.txt"))?,
        "written by the project script",
        "the project's install script never ran"
    );
    assert!(
        fixture.destination.join("data/expected.bin").is_file(),
        "extract_payload inside the script deployed nothing"
    );
    assert_eq!(
        read_registry_string(&fixture.test_key, "InstallPath")?,
        Some(fixture.destination.display().to_string()),
        "the value the script wrote is not in the registry"
    );

    fixture.uninstall()?;
    wait_for_removal(&fixture.destination);
    assert!(
        read_registry_string(&fixture.test_key, "InstallPath")?.is_none(),
        "uninstall left the value the script wrote behind"
    );
    Ok(())
}

/// A setup's script stores every type the machine keeps and reads back what it
/// stored.
///
/// The in-process cases drive the same primitives. What sits between them and a
/// real setup is packaging: the script travels through the bundle and runs inside
/// the stub, and the type it wrote is read here through `reg query`, which is the
/// machine's own reading rather than the primitive's.
#[test]
fn a_setup_stores_every_registry_type_its_script_names() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.write_script(
        "install.rhai",
        r#"
            let install_path = get_install_path();
            if !extract_payload_with_progress(0.0, 50.0) {
                return;
            }
            copy_uninstaller();
            let key = get_config_value("test.registry_key");
            let report = "";
            report += "string=" + reg_write_string(key, "Text", "plain").to_string() + "\n";
            report += "expand=" + reg_write_expand_string(key, "Home", "%TEMP%\\nano-installer").to_string() + "\n";
            report += "multi=" + reg_write_multi_string(key, "List", ["alpha", "beta"]).to_string() + "\n";
            report += "dword=" + reg_write_dword(key, "Count", 12).to_string() + "\n";
            report += "qword=" + reg_write_qword(key, "Big", 4294967297).to_string() + "\n";
            report += "binary=" + reg_write_binary(key, "Blob", [222, 173, 190, 239]).to_string() + "\n";
            report += "read_text=" + reg_read(key, "Text") + "\n";
            report += "read_home=" + reg_read_expand_string(key, "Home") + "\n";
            report += "read_list=" + (reg_read_multi_string(key, "List") == ["alpha", "beta"]).to_string() + "\n";
            report += "read_count=" + reg_read_dword(key, "Count").to_string() + "\n";
            report += "read_big=" + reg_read_qword(key, "Big").to_string() + "\n";
            report += "read_blob=" + (reg_read_binary(key, "Blob") == [222, 173, 190, 239]).to_string() + "\n";
            report += "type_list=" + reg_read_type(key, "List") + "\n";
            // The case's own key reached through the name of a view: what a project
            // writes below `HKCU64\` is what that name reads back and takes away.
            let viewed = "HKCU64\\" + key.sub_string(5) + "\\viewed";
            report += "view_written=" + reg_write_string(viewed, "View", "64").to_string() + "\n";
            report += "view_read=" + reg_read(viewed, "View") + "\n";
            report += "view_deleted=" + reg_delete_key(viewed).to_string() + "\n";
            report += "view_gone=" + reg_key_exists(viewed).to_string() + "\n";
            // Where the machine keeps a branch in one view only, the two names part
            // company: the branch a 32-bit product left is in the copy a 32-bit
            // program reads and in no other.
            report += "marker32=" + reg_key_exists("HKLM32\\SOFTWARE\\Microsoft\\EdgeUpdate").to_string() + "\n";
            report += "marker64=" + reg_key_exists("HKLM64\\SOFTWARE\\Microsoft\\EdgeUpdate").to_string() + "\n";
            write_file(path_join(install_path, "registry-report.txt"), report);
        "#,
    )?;
    fixture.build()?;
    fixture.install()?;

    let report = std::fs::read_to_string(fixture.destination.join("registry-report.txt"))?;
    let value = |name: &str| -> String {
        report
            .lines()
            .find_map(|line| {
                line.split_once('=')
                    .filter(|(field, _)| *field == name)
                    .map(|(_, value)| value)
            })
            .unwrap_or_default()
            .to_string()
    };
    for name in ["string", "expand", "multi", "dword", "qword", "binary"] {
        assert_eq!(value(name), "true", "{name} was not written");
    }
    assert_eq!(value("read_text"), "plain");
    let expanded = value("read_home");
    assert!(
        !expanded.contains('%'),
        "the reference was handed back unexpanded: {expanded}"
    );
    assert_eq!(
        std::path::PathBuf::from(&expanded),
        std::env::temp_dir().join("nano-installer"),
        "`%TEMP%` was not expanded on the way out of the registry"
    );
    assert_eq!(value("read_list"), "true");
    assert_eq!(value("read_count"), "12");
    assert_eq!(value("read_big"), "4294967297");
    assert_eq!(value("read_blob"), "true");
    assert_eq!(value("type_list"), "REG_MULTI_SZ");
    assert_eq!(value("view_written"), "true");
    assert_eq!(value("view_read"), "64");
    assert_eq!(value("view_deleted"), "true");
    assert_eq!(value("view_gone"), "false");
    // The machine's own answer about the branch, taken with the view as a flag,
    // decides what the two names had to report. A machine that keeps the branch
    // in both views, or a 32-bit Windows, has one copy and nothing to tell apart.
    let marker = r"HKLM\SOFTWARE\Microsoft\EdgeUpdate";
    let thirty_two = registry_key_exists_in_view(marker, 32);
    let sixty_four = registry_key_exists_in_view(marker, 64);
    if thirty_two != sixty_four {
        assert_eq!(value("marker32"), thirty_two.to_string());
        assert_eq!(value("marker64"), sixty_four.to_string());
    }

    // What the machine holds, rather than only what the script read back.
    assert_eq!(
        read_registry_value(&fixture.test_key, "Text")?,
        Some(("REG_SZ".to_string(), "plain".to_string()))
    );
    assert_eq!(
        read_registry_value(&fixture.test_key, "Home")?,
        Some((
            "REG_EXPAND_SZ".to_string(),
            r"%TEMP%\nano-installer".to_string()
        )),
        "an expandable value is stored as it was written, references and all"
    );
    assert_eq!(
        read_registry_value(&fixture.test_key, "List")?,
        Some(("REG_MULTI_SZ".to_string(), r"alpha\0beta".to_string()))
    );
    assert_eq!(
        read_registry_value(&fixture.test_key, "Count")?,
        Some(("REG_DWORD".to_string(), "0xc".to_string()))
    );
    assert_eq!(
        read_registry_value(&fixture.test_key, "Big")?,
        Some(("REG_QWORD".to_string(), "0x100000001".to_string()))
    );
    assert_eq!(
        read_registry_value(&fixture.test_key, "Blob")?,
        Some(("REG_BINARY".to_string(), "DEADBEEF".to_string()))
    );

    // Every one of them is in the manifest, so removing the product takes them
    // away without the project saying anything about them.
    fixture.uninstall()?;
    wait_for_removal(&fixture.destination);
    for name in ["Text", "Home", "List", "Count", "Big", "Blob"] {
        assert!(
            read_registry_value(&fixture.test_key, name)?.is_none(),
            "the uninstall left {name} behind"
        );
    }
    Ok(())
}

/// A setup's script reads what a program it ran wrote.
///
/// The words a tool prints are the only answer a project can get from one, and
/// the exit code alone does not say which of two failures it was.
#[test]
fn a_setup_reads_what_a_command_its_script_ran_wrote() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.write_script(
        "install.rhai",
        r#"
            let install_path = get_install_path();
            if !extract_payload_with_progress(0.0, 50.0) {
                return;
            }
            copy_uninstaller();
            let ran = run_command_output(get_env("ComSpec"), ["/C", "echo captured& echo failed 1>&2& exit 5"]);
            let report = "";
            report += "code=" + ran.code.to_string() + "\n";
            report += "stdout=" + ran.stdout + "|";
            report += "stderr=" + ran.stderr + "|";
            write_file(path_join(install_path, "command-report.txt"), report);
        "#,
    )?;
    fixture.build()?;
    fixture.install()?;

    assert_eq!(
        std::fs::read_to_string(fixture.destination.join("command-report.txt"))?,
        "code=5\nstdout=captured\r\n|stderr=failed \r\n|",
        "the setup did not read what the command it ran wrote"
    );
    Ok(())
}

/// A project script installs a service, and the uninstall takes it away again.
///
/// A service is not a file of the installation but an entry the machine keeps
/// pointing at one, so this is the seam between a script and the service control
/// manager: the name the setup installed is the one the machine answers for, and
/// the name the manifest recorded is the one the uninstaller deletes. Installing
/// a service needs an elevated process; where the run has none, the Windows
/// refusal has to come back as a failed call rather than as a service nobody
/// asked for. Either way the case holds the same thing -- the machine keeps the
/// service exactly when the script reported installing one, and nothing of it is
/// left after the uninstall -- and both are asked of the machine directly rather
/// than of the script's own answer.
///
/// That the service then runs is not held: the program a service runs is the
/// product's own, and no test can ship one.
#[test]
fn a_setup_installs_a_service_the_uninstall_takes_away() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let service = format!("nano-installer-e2e-service-{}", fixture.id);
    fixture.edit_config(|config| {
        config["test"]["service_name"] = serde_json::json!(&service);
    })?;
    fixture.write_script(
        "install.rhai",
        r#"
            let install_path = get_install_path();
            if !extract_payload_with_progress(0.0, 60.0) {
                return;
            }
            copy_uninstaller();
            let name = get_config_value("test.service_name");
            let installed = service_install(name, "nano-installer e2e service", "E2eProbe.exe", "--serve");
            let report = "";
            report += "installed=" + installed.to_string() + "\n";
            report += "exists=" + service_exists(name).to_string() + "\n";
            report += "running=" + service_running(name).to_string() + "\n";
            write_file(path_join(install_path, "service-report.txt"), report);
        "#,
    )?;
    fixture.build()?;
    fixture.install()?;

    let report = std::fs::read_to_string(fixture.destination.join("service-report.txt"))?;
    let observed = |key: &str| -> Option<String> {
        report
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{key}=")).map(str::to_string))
    };
    let installed = observed("installed").as_deref() == Some("true");
    // What the script's own two calls said, and what the machine says when
    // asked from outside the setup, all have to agree.
    assert_eq!(
        observed("exists").as_deref(),
        Some(if installed { "true" } else { "false" }),
        "the script's install and its lookup disagree: {report}"
    );
    assert_eq!(
        service_exists(&service),
        installed,
        "the machine does not hold the service the setup reported: {report}"
    );
    // Installing a service does not start it: the script never asked it to run.
    assert_eq!(
        observed("running").as_deref(),
        Some("false"),
        "the service started on its own: {report}"
    );

    fixture.uninstall()?;
    assert!(
        !service_exists(&service),
        "the service the manifest recorded outlived the uninstall"
    );
    Ok(())
}

/// Whether the machine keeps a service of this name.
///
/// Asked of the service control manager through the tool Windows ships for it,
/// so the answer comes from the machine rather than from the setup that
/// installed the service. A name nothing owns is answered with an error, which
/// is what makes this a yes or no rather than "it depends on the wording".
fn service_exists(name: &str) -> bool {
    Command::new("sc.exe")
        .args(["query", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// A project that bundles helper programs has them carried into the setup and
/// unpacked where its script can run them.
///
/// The in-process cases prove the build bundles the directory and that the
/// primitive unpacks it. What sits between them is a real setup: the tools have
/// to survive packaging and reach the script through the bundle, because the
/// project folder is not beside the installation when it runs.
#[test]
fn a_setup_unpacks_the_tools_its_project_bundles() -> anyhow::Result<()> {
    // A batch file is a program Windows runs through the command shell every
    // machine has, so the case needs no second executable of its own.
    const TOOL: &[u8] = b"@echo off\r\necho tool ran\r\nexit /b 7\r\n";
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    std::fs::create_dir_all(fixture.project.join("tools/bin"))?;
    std::fs::write(fixture.project.join("tools/bin/hello.cmd"), TOOL)?;
    fixture.edit_config(|config| {
        config["resources"]["tools_dir"] = serde_json::json!("tools");
    })?;
    fixture.write_script(
        "install.rhai",
        r#"
            let install_path = get_install_path();
            if !extract_payload_with_progress(0.0, 60.0) {
                return;
            }
            copy_uninstaller();
            let tool = path_join(path_join(get_tools_dir(), "bin"), "hello.cmd");
            copy_file(tool, path_join(install_path, "bundled-tool.cmd"));
            let code = run_command(get_env("ComSpec"), ["/C", tool]);
            write_file(path_join(install_path, "tool-exit.txt"), code.to_string());
        "#,
    )?;
    fixture.build()?;
    fixture.install()?;

    // Byte for byte the file the project shipped: a tool the setup never
    // carried, or carried under another name, cannot match this.
    assert_eq!(
        std::fs::read(fixture.destination.join("bundled-tool.cmd"))?,
        TOOL,
        "the tool get_tools_dir returned is not the one the project bundled"
    );
    // And it runs: the exit code is what a script checks before it leans on a
    // helper it shipped.
    assert_eq!(
        std::fs::read_to_string(fixture.destination.join("tool-exit.txt"))?,
        "7",
        "the tool the setup unpacked did not run"
    );
    Ok(())
}

/// A project script fetches a file of its own, checks what arrived against the
/// digest it names, and reads the digest of a file it holds.
///
/// The built-in dependency flow and a script go through the same fetch, and the
/// dependency cases prove the flow. This is the half a script reaches for when
/// the project decides for itself when to fetch what it does not ship, and it
/// runs against a real server answering on the loopback interface.
#[test]
fn a_script_downloads_a_file_and_checks_what_arrived() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    // Real bytes from a real server: the archiver the fixtures already write
    // payloads with, answered over HTTP.
    let program = workspace_root().join("tools/7za.exe");
    anyhow::ensure!(program.is_file(), "tools/7za.exe is missing");
    let digest = sha256_of(&program)?;
    let server = LocalServer::serve(&program)?;
    fixture.write_script(
        "install.rhai",
        &format!(
            r#"
            let install_path = get_install_path();
            if !extract_payload_with_progress(0.0, 60.0) {{
                return;
            }}
            copy_uninstaller();
            let fetched = path_join(install_path, "fetched.exe");
            let arrived = download_file_with_hash("{0}", fetched, "{1}");
            write_file(path_join(install_path, "report.txt"), arrived.to_string() + "\n" + sha256_of_file(fetched));
            "#,
            server.url, digest
        ),
    )?;
    fixture.build()?;
    fixture.install()?;

    // Byte for byte what the server answered with, and the digest the script
    // read back is the one the project recorded.
    assert_eq!(
        std::fs::read(fixture.destination.join("fetched.exe"))?,
        std::fs::read(&program)?,
        "the file the script downloaded is not the one the server answered with"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.destination.join("report.txt"))?,
        format!("true\n{digest}"),
        "the script's download, or its own hash of the result, did not come out right"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Shortcuts and autostart
// ---------------------------------------------------------------------------

/// A windowless install has no checkboxes to read, so it follows the project's
/// defaults for shortcuts and autostart, and the manifest it writes names every
/// file and value it created outside the installation directory.
///
/// These entries are what the user meets before ever launching the product, and
/// they are the only things an install writes outside its own directory. A
/// setup that skips them still installs correctly and leaves a Start menu entry
/// that nothing will ever take back.
#[test]
fn a_silent_install_writes_the_shortcuts_and_the_autostart_entry() -> anyhow::Result<()> {
    let Some(mut fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    // Every name here is unique to this case: the files land on the real
    // desktop and in the real Start menu, and the value lands in the Run key the
    // rest of the machine shares, so a name another run also used would either
    // fail this case or leave something behind.
    let name = format!("E2eProbe-{}", fixture.id);
    let folder = name.clone();
    fixture.edit_config(|config| {
        config["project"]["name"] = serde_json::Value::from(name.clone());
        config["shortcuts"] = serde_json::json!({
            "desktop_shortcut": true,
            "desktop_default": true,
            "start_menu": true,
            "start_menu_folder": folder,
        });
        config["autostart"] = serde_json::json!({
            "enabled": true,
            "default": true,
            "registry_key": RUN_KEY,
            "registry_value_name": name.clone(),
        });
    })?;
    fixture.remember_registry_value(RUN_KEY, &name);
    fixture.build()?;
    fixture.install()?;

    let desktop = desktop_directory()?.join(format!("{name}.lnk"));
    let programs = programs_directory()?.join(&name);
    let start_menu = programs.join(format!("{name}.lnk"));
    let uninstall_link = programs.join(format!("Uninstall {name}.lnk"));
    assert!(
        desktop.is_file(),
        "the desktop shortcut is not at {}",
        desktop.display()
    );
    assert!(
        start_menu.is_file(),
        "the Start menu shortcut is not at {}",
        start_menu.display()
    );
    assert!(
        uninstall_link.is_file(),
        "the Start menu uninstall entry is not at {}",
        uninstall_link.display()
    );

    // The manifest is what uninstall replays, so an artifact the manifest does
    // not name is an artifact nothing will take back.
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(
        fixture.destination.join("nano-installer-manifest.json"),
    )?)?;
    let recorded: Vec<String> = manifest["shortcuts"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    for expected in [&desktop, &start_menu, &uninstall_link] {
        let expected = expected.to_string_lossy();
        assert!(
            recorded
                .iter()
                .any(|entry| entry.eq_ignore_ascii_case(&expected)),
            "the manifest does not list {expected}: {recorded:?}"
        );
    }
    assert_eq!(
        manifest["autostart"]["value_name"].as_str(),
        Some(name.as_str()),
        "the manifest does not record the autostart value it wrote"
    );

    // Windows starts this command at sign-in, so it has to name the installed
    // executable, and quoting it is what keeps a path with a space working.
    assert_eq!(
        read_registry_string(RUN_KEY, &name)?,
        Some(format!(
            "\"{}\"",
            fixture.destination.join("E2eProbe.exe").display()
        )),
        "the autostart entry does not start the installed executable"
    );

    fixture.uninstall()?;
    wait_for_removal(&fixture.destination);
    assert!(!desktop.exists(), "the desktop shortcut survived uninstall");
    assert!(
        !programs.exists(),
        "the Start menu folder survived uninstall: {}",
        programs.display()
    );
    assert!(
        read_registry_string(RUN_KEY, &name)?.is_none(),
        "the autostart entry survived uninstall"
    );
    // The Run key holds other products' entries, so uninstall removes the value
    // it wrote and not the key around it.
    assert!(
        registry_key_exists(RUN_KEY),
        "uninstall removed the Run key the machine shares"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// A running product
// ---------------------------------------------------------------------------

/// A project can ask for running copies of its product to be closed first,
/// which is what lets an in-place upgrade run while the application is open.
#[test]
fn an_install_closes_a_running_copy_of_the_product() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.edit_config(|config| {
        config["install"]["kill_process_on_install"] = serde_json::Value::from(true);
    })?;
    fixture.build()?;

    let stand_in = tempfile::tempdir()?;
    let mut running = start_stand_in_product(&stand_in.path().join("product"))?;
    // Give it the moment it needs to reach the process list the install takes
    // its snapshot from.
    std::thread::sleep(Duration::from_millis(500));
    let alive = running.try_wait()?.is_none();

    let installed = fixture.install();
    let closed = wait_for_exit(&mut running, Duration::from_secs(30));
    let _ = running.kill();

    // A stand-in that died on its own would make "the install closed it" true
    // for the wrong reason, so that is reported before anything else.
    anyhow::ensure!(alive, "the stand-in product exited before the install ran");
    installed?;
    assert!(
        closed,
        "the install left a running copy of the product alone"
    );
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "the product was not installed after the running copy was closed"
    );
    Ok(())
}

/// Starts a process whose image name is the one the payload deploys.
///
/// Only the file name matters, because that is what the runtime matches on.
/// `ping` is copied because it is on every Windows and keeps running for as long
/// as it is asked to, so the case can tell "the install closed it" apart from
/// "it was never running".
fn start_stand_in_product(directory: &Path) -> anyhow::Result<Child> {
    let system_root = std::env::var("SystemRoot")?;
    std::fs::create_dir_all(directory)?;
    let image = directory.join("E2eProbe.exe");
    std::fs::copy(Path::new(&system_root).join("System32/ping.exe"), &image)?;
    let child = Command::new(&image)
        .arg("-n")
        .arg("120")
        .arg("127.0.0.1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(child)
}

/// Waits for a process to end, which is what the install is supposed to bring
/// about.
fn wait_for_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

// ---------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------

/// A windowless run has no boxes to read, so the project's own answer decides:
/// the required component installs, the default one installs, and the component
/// with neither stays out.
///
/// Each component carries one file, so what the run installed is readable on
/// the disk afterwards rather than only in the manifest.
#[test]
fn a_silent_run_installs_the_components_the_project_defaults_to() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.components_project()?;
    fixture.archive_component(
        "core.archive",
        PayloadFormat::Zip,
        &[("core/runtime.txt", b"core")],
    )?;
    fixture.archive_component(
        "docs.archive",
        PayloadFormat::Zip,
        &[("docs/readme.txt", b"docs")],
    )?;
    fixture.archive_component(
        "tools.archive",
        PayloadFormat::Zip,
        &[("tools/tool.txt", b"tools")],
    )?;
    fixture.archive_component(
        "samples.archive",
        PayloadFormat::Zip,
        &[("samples/sample.txt", b"samples")],
    )?;
    fixture.build()?;
    fixture.install()?;

    assert!(
        fixture.destination.join("core/runtime.txt").is_file(),
        "the required component did not install"
    );
    assert!(
        fixture.destination.join("tools/tool.txt").is_file(),
        "the component the project defaults to did not install"
    );
    assert!(
        !fixture.destination.join("docs/readme.txt").exists()
            && !fixture.destination.join("samples/sample.txt").exists(),
        "a component nobody asked for was installed"
    );
    Ok(())
}

/// Two payloads that carry one path are refused rather than unpacked over each
/// other: which of the two the user ends up with would otherwise depend on the
/// order the project happens to declare them in.
#[test]
fn two_payloads_that_carry_one_file_are_refused() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.components_project()?;
    fixture.archive_component(
        "core.archive",
        PayloadFormat::Zip,
        &[("core/runtime.txt", b"core")],
    )?;
    fixture.archive_component(
        "docs.archive",
        PayloadFormat::Zip,
        &[("docs/readme.txt", b"docs")],
    )?;
    // The same file the product payload carries: a case that would install
    // whichever archive happened to be unpacked second.
    fixture.archive_component(
        "tools.archive",
        PayloadFormat::Zip,
        &[("data/expected.bin", b"clash")],
    )?;
    fixture.archive_component(
        "samples.archive",
        PayloadFormat::Zip,
        &[("samples/sample.txt", b"samples")],
    )?;
    fixture.build()?;

    let result = fixture.install_expecting_failure()?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("component tools carries")
            && stderr.contains("already installed by another payload"),
        "the failure should name the component and the file both payloads carry: {stderr}"
    );
    assert!(
        !fixture.destination.exists(),
        "a refused install still created {}",
        fixture.destination.display()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// A payload that cannot be installed
// ---------------------------------------------------------------------------

/// `install.exe_name` names the application the payload has to contain. A setup
/// that deployed a payload without it would install a product that cannot
/// start, so the run stops before it writes anything at all.
#[test]
fn a_payload_without_the_declared_executable_is_refused() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, false) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;

    let result = fixture.install_expecting_failure()?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("E2eProbe.exe"),
        "the failure should name the missing executable: {stderr}"
    );
    assert!(
        !fixture.destination.exists(),
        "a refused install still created {}",
        fixture.destination.display()
    );
    Ok(())
}

/// The offset and length of one bundle entry inside a built setup.
///
/// The bundle is read here the way the runtime reads it: the footer is searched
/// for near the end of the file rather than taken to be the last thing in it,
/// because a project's own finalize command may have appended a signature
/// behind it.
fn bundle_entry(image: &Path, name: &str) -> anyhow::Result<(usize, usize)> {
    let bytes = std::fs::read(image)?;
    let window = bytes.len().min(1 << 20);
    let window_start = bytes.len() - window;
    let footer = (window_start + 8..=bytes.len() - 8)
        .rev()
        .find(|at| &bytes[*at..*at + 8] == b"NATVEND1")
        .context("the setup has no bundle footer")?;
    let size = u64::from_le_bytes(bytes[footer - 8..footer].try_into()?) as usize;
    let start = footer
        .checked_sub(size + 8)
        .context("implausible bundle size")?;
    anyhow::ensure!(
        &bytes[start..start + 8] == b"NATVRS01",
        "the setup's bundle header is wrong"
    );
    // The digest the runtime checks an entry against sits behind its length.
    let version = u16::from_le_bytes(bytes[start + 8..start + 10].try_into()?);
    anyhow::ensure!(version == 2, "unexpected bundle version {version}");
    let count = u32::from_le_bytes(bytes[start + 10..start + 14].try_into()?);
    let mut cursor = start + 14;
    for _ in 0..count {
        let name_length = u16::from_le_bytes(bytes[cursor..cursor + 2].try_into()?) as usize;
        cursor += 2;
        let entry_name = std::str::from_utf8(&bytes[cursor..cursor + name_length])?;
        cursor += name_length;
        let entry_size = u64::from_le_bytes(bytes[cursor..cursor + 8].try_into()?) as usize;
        cursor += 8 + 32;
        if entry_name == name {
            return Ok((cursor, entry_size));
        }
        cursor += entry_size;
    }
    anyhow::bail!("the setup carries no {name} entry")
}

/// Damage inside the setup is damage to the product: a payload that no longer
/// hashes to what the build recorded is refused by name, before the machine is
/// touched at all, rather than unpacked into a half-broken installation.
#[test]
fn a_setup_whose_payload_was_damaged_in_transit_installs_nothing() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;

    // One byte of the payload flipped and nothing else: the footer, the entry
    // table, and the digest stay exactly as the build wrote them, which is what
    // a truncated download or a bad sector leaves behind.
    let at = bundle_entry(&fixture.setup, "payload/app.archive")?.0;
    let mut bytes = std::fs::read(&fixture.setup)?;
    bytes[at] ^= 0xFF;
    std::fs::write(&fixture.setup, &bytes)?;

    let result = fixture.install_expecting_failure()?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("payload/app.archive") && stderr.contains("is damaged"),
        "the failure should name the damaged entry: {stderr}"
    );
    assert!(
        !fixture.destination.exists(),
        "a refused install still created {}",
        fixture.destination.display()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// What the product needs from the machine
// ---------------------------------------------------------------------------

/// The SHA-256 of a file, computed by a program that is not the one under test.
///
/// `certutil` ships with Windows and hashes a file its own way, so the digest a
/// case hands the setup to check against is an independent answer rather than
/// the runtime's own arithmetic read back to itself.
fn sha256_of(path: &Path) -> anyhow::Result<String> {
    let output = Command::new("certutil")
        .arg("-hashfile")
        .arg(path)
        .arg("SHA256")
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "certutil failed on {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    let digest = text
        .lines()
        .nth(1)
        .unwrap_or_default()
        .trim()
        .replace(' ', "")
        .to_ascii_lowercase();
    anyhow::ensure!(
        digest.len() == 64
            && digest
                .chars()
                .all(|character| character.is_ascii_hexdigit()),
        "certutil did not report a digest: {text}"
    );
    Ok(digest)
}

/// Serves one file over the loopback for the length of one case.
///
/// A download is only a download when something answers it, so a case that
/// checks one puts a server on the other end: the bytes travel through the same
/// stack a product's own update would use, over a socket that answers the way a
/// release host does.
struct LocalServer {
    url: String,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl LocalServer {
    fn serve(path: &Path) -> anyhow::Result<Self> {
        let body = std::fs::read(path)?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_flag = std::sync::Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            // How many connections a download makes is the client's business,
            // so the server answers whatever arrives until dropped (or a safety
            // deadline passes under slow parallel builds).
            let deadline = Instant::now() + Duration::from_secs(180);
            while !stop_flag.load(std::sync::atomic::Ordering::Acquire) && Instant::now() < deadline
            {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                };
                // The whole request is read before the answer is written. A
                // connection closed with bytes still unread is reset rather
                // than ended, and a client that has already received the answer
                // reports that reset instead of the answer: WinHTTP calls it
                // error 12030. An accepted socket inherits the listener's
                // non-blocking mode, so a request that has not arrived yet is
                // waited for rather than mistaken for one that has ended.
                let mut request: Vec<u8> = Vec::new();
                let mut chunk = [0u8; 1024];
                while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                    match std::io::Read::read(&mut stream, &mut chunk) {
                        Ok(0) => break,
                        Ok(read) => request.extend_from_slice(&chunk[..read]),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if stop_flag.load(std::sync::atomic::Ordering::Acquire)
                                || Instant::now() >= deadline
                            {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
                let mut response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                response.extend_from_slice(&body);
                let _ = std::io::Write::write_all(&mut stream, &response);
                let _ = std::io::Write::flush(&mut stream);
            }
        });
        Ok(Self {
            url: format!("http://127.0.0.1:{port}/tool.exe"),
            stop,
            thread: Some(thread),
        })
    }
}

/// What the archiver is told to do: write `archive` out of `source`.
fn archive_arguments(source: &Path, archive: &Path) -> serde_json::Value {
    serde_json::json!([
        "a",
        "-tzip",
        archive.display().to_string(),
        source.display().to_string()
    ])
}

/// A machine missing what the product needs is given it, and the product lands
/// afterwards.
///
/// The dependency's rule looks for a file its installer leaves behind, so the
/// case reads the same thing the setup read: the file is not there before the
/// run, and is after it. Nothing about the check is simulated -- a real program
/// is run with the arguments the project declares.
#[test]
fn a_silent_run_installs_the_dependency_the_machine_is_missing() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.bundle_dependency_program()?;
    let source = fixture.case_path("marker.txt");
    std::fs::write(&source, b"the dependency ran")?;
    let archive = fixture.case_path("dependency.zip");
    fixture.dependency_project(serde_json::json!({
        "id": "probe",
        "detect": { "file": archive.display().to_string() },
        "payload": "payload/dependency.exe",
        "arguments": archive_arguments(&source, &archive),
        "required": true
    }))?;
    fixture.build()?;
    assert!(
        !archive.exists(),
        "the case has to start with the machine missing the dependency"
    );

    fixture.install()?;

    assert!(
        archive.is_file(),
        "the dependency's installer never ran, so the machine was left without it"
    );
    assert!(
        fixture.destination.join("E2eProbe.exe").is_file(),
        "the product did not install after the dependency it needs did"
    );
    Ok(())
}

/// A machine that already has what the product needs is not given it again.
///
/// The rule finds the file, so the installer must not run at all: it is shipped
/// with an argument no archiver understands, and the project marks the
/// dependency required, so a run that decided to install it anyway would stop
/// with the installer's own failure instead of passing quietly.
#[test]
fn a_dependency_the_machine_already_has_is_not_installed_again() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.bundle_dependency_program()?;
    let archive = fixture.case_path("dependency.zip");
    std::fs::write(&archive, b"already installed")?;
    fixture.dependency_project(serde_json::json!({
        "id": "probe",
        "detect": { "file": archive.display().to_string() },
        "payload": "payload/dependency.exe",
        "arguments": ["__not_a_command__"],
        "required": true
    }))?;
    fixture.build()?;

    fixture.install()?;

    assert_eq!(
        std::fs::read(&archive)?,
        b"already installed",
        "the dependency was installed over what the machine already had"
    );
    Ok(())
}

/// A dependency that cannot be installed stops the run before the product is
/// written.
///
/// This is also what says the check happens before the payload: the destination
/// the payload would have been unpacked into does not exist afterwards, so a
/// machine that cannot be given what the product needs is told so instead of
/// being left with a product that will not start.
#[test]
fn a_dependency_that_cannot_be_installed_stops_the_install() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.bundle_dependency_program()?;
    let source = fixture.case_path("marker.txt");
    std::fs::write(&source, b"the dependency ran")?;
    let archive = fixture.case_path("dependency.zip");
    fixture.dependency_project(serde_json::json!({
        "id": "probe",
        "detect": { "file": archive.display().to_string() },
        "payload": "payload/dependency.exe",
        "arguments": ["__not_a_command__"],
        "required": true
    }))?;
    fixture.build()?;

    let result = fixture.install_expecting_failure()?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("dependency probe failed with exit code 7"),
        "the failure should name the dependency and what its installer returned: {stderr}"
    );
    assert!(
        !fixture.destination.exists(),
        "a refused install still created {}",
        fixture.destination.display()
    );
    Ok(())
}

/// A dependency the project cannot ship is fetched, checked, and only then run.
#[test]
fn a_downloaded_dependency_is_checked_before_it_runs() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let program = workspace_root().join("tools/7za.exe");
    anyhow::ensure!(program.is_file(), "tools/7za.exe is missing");
    let digest = sha256_of(&program)?;
    let server = LocalServer::serve(&program)?;
    let source = fixture.case_path("marker.txt");
    std::fs::write(&source, b"the downloaded dependency ran")?;
    let archive = fixture.case_path("downloaded.zip");
    fixture.dependency_project(serde_json::json!({
        "id": "probe",
        "detect": { "file": archive.display().to_string() },
        "download": { "url": server.url.clone(), "sha256": digest },
        "arguments": archive_arguments(&source, &archive),
        "required": true
    }))?;
    fixture.build()?;

    fixture.install()?;

    assert!(
        archive.is_file(),
        "the downloaded program never ran, so the machine was left without it"
    );
    Ok(())
}

/// A download that is not the file the project recorded never runs.
///
/// The URL answers with a real executable and the digest is the right shape but
/// not the file's, which is what a tampered or truncated release looks like
/// from the machine installing it.
#[test]
fn a_download_that_is_not_the_recorded_file_is_refused() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let program = workspace_root().join("tools/7za.exe");
    anyhow::ensure!(program.is_file(), "tools/7za.exe is missing");
    let server = LocalServer::serve(&program)?;
    let source = fixture.case_path("marker.txt");
    std::fs::write(&source, b"the downloaded dependency ran")?;
    let archive = fixture.case_path("downloaded.zip");
    // A digest of the right shape and not the file's, so what fails is the
    // check rather than the way the check was written down.
    let wrong = "0".repeat(64);
    fixture.dependency_project(serde_json::json!({
        "id": "probe",
        "detect": { "file": archive.display().to_string() },
        "download": { "url": server.url.clone(), "sha256": wrong },
        "arguments": archive_arguments(&source, &archive),
        "required": true
    }))?;
    fixture.build()?;

    let result = fixture.install_expecting_failure()?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("arrived as sha256") && stderr.contains("but the project expects"),
        "the failure should say what arrived and what was expected: {stderr}"
    );
    assert!(
        !archive.exists(),
        "a download that failed its check was run anyway"
    );
    assert!(
        !fixture.destination.exists(),
        "a refused install still created {}",
        fixture.destination.display()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

/// Opens the real setup without `--silent` and waits for its GPUI wizard window.
///
/// This is the one seam no windowless case can reach. A layout that fails to
/// load or a bundle that lost its assets still leaves a silent install working,
/// so the window itself is launched once without clicking anything and closed
/// as soon as it appears.
///
/// Opening a window needs an interactive desktop session with Direct3D / WARP
/// support. On a headless service session the case skips cleanly unless
/// `NANO_INSTALLER_E2E_REQUIRE_DESKTOP=1` is set.
#[test]
fn the_setup_opens_its_wizard_window() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::SevenZip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    fixture.build()?;

    let mut setup = SetupGuard::spawn(&fixture.setup)?;
    let waited = wait_for_runtime_window(&mut setup, Instant::now() + Duration::from_secs(30));

    let measured = match &waited {
        WindowWait::Found(window) => Some(client_size(*window)),
        WindowWait::Exited(_) | WindowWait::Timeout => None,
    };
    let _ = setup.kill();
    let _ = setup.wait();

    let Some((width, height)) = measured else {
        let reason = match waited {
            WindowWait::Exited(status) => format!("the setup {status} instead of opening a window"),
            WindowWait::Timeout => "no window appeared within 30 seconds".to_string(),
            WindowWait::Found(_) => "the window could not be measured".to_string(),
        };
        return skip_missing_desktop(&reason);
    };

    assert!(
        width >= 360 && height >= 240,
        "the wizard window client area {width}x{height} is unexpectedly small"
    );
    assert!(
        !fixture.destination.exists(),
        "looking at the wizard installed something"
    );
    Ok(())
}

fn sample_plugin() -> Option<PathBuf> {
    let dll = workspace_root().join("target/debug/sample.dll");
    dll.is_file().then_some(dll)
}

/// Reports that a case cannot run because the sample plugin is not built.
///
/// The same variable the missing stubs answer to turns this skip into a failure:
/// one script builds both, so a job that built them on purpose means it.
fn skip_missing_plugin() -> anyhow::Result<()> {
    let required =
        std::env::var_os("NANO_INSTALLER_E2E_REQUIRE_STUBS").is_some_and(|value| value != "0");
    anyhow::ensure!(
        !required,
        "the sample plugin is missing; build it first with `cargo build -p nano-installer-plugin-sample`"
    );
    eprintln!("skipping: the sample plugin is not built");
    Ok(())
}

/// The C sample plugin, which the suite's own script builds with the MSVC tools.
fn c_plugin() -> Option<PathBuf> {
    let dll = workspace_root().join("target/debug/plugin-c.dll");
    dll.is_file().then_some(dll)
}

/// Reports that a case cannot run because the C sample plugin is not built.
///
/// The C sample needs the MSVC developer tools, which the machine running the
/// suite may not have. The script that builds it sets this variable only when it
/// actually produced the DLL, so a skip here stays a skip: it is not the same
/// statement as a machine that was supposed to build it and did not.
fn skip_missing_c_plugin() -> anyhow::Result<()> {
    let required =
        std::env::var_os("NANO_INSTALLER_E2E_REQUIRE_CPLUGIN").is_some_and(|value| value != "0");
    anyhow::ensure!(
        !required,
        "the C sample plugin is missing; build it with the MSVC tools, as examples/plugin-c/README.md says"
    );
    eprintln!("skipping: the C sample plugin is not built");
    Ok(())
}

/// A Rust string as a Rhai string literal, so a Windows path or registry key
/// survives being embedded in a script.
fn script_literal(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A plugin is third-party code inside the installer process, and what a script
/// asks it for is what it gets back.
///
/// The sample plugin answers with its own version, adds up what it is given,
/// echoes its arguments in order, says where the installation is going, and
/// writes two lines into the run's log. Every one of those is the ABI: text in,
/// text out, and nothing about the answer left to a guess.
#[test]
fn a_plugin_answers_the_script_that_calls_it() -> anyhow::Result<()> {
    let Some(dll) = sample_plugin() else {
        skip_missing_plugin()?;
        return Ok(());
    };
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let report = fixture.case_path("plugin-report.txt");
    let out = script_literal(&report.to_string_lossy());
    let script = format!(
        r#"
let out = {out};
extract_payload();
copy_uninstaller();
write_file(out, "about=" + plugin_call("sample::About", []) + "\n");
write_file(out, read_text_file(out) + "sum=" + plugin_call("sample::Add", ["20", "22"]) + "\n");
write_file(out, read_text_file(out) + "echo=" + plugin_values("sample::Echo", ["a", "b", "c"]).reduce(|sum, value| sum + value, "") + "\n");
write_file(out, read_text_file(out) + "where=" + plugin_call("sample::Where", []) + "\n");
write_file(out, read_text_file(out) + "note=" + plugin_call("sample::Note", ["1", "2"]) + "\n");
write_file(out, read_text_file(out) + "abi=" + plugin_call("sample::RequiresAbi", ["1"]) + "\n");
"#
    );
    fixture.plugin_project(&script, &dll)?;
    fixture.build()?;
    let output = fixture.install()?;
    anyhow::ensure!(
        output.status.success(),
        "the install failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let written = std::fs::read_to_string(&report)?;
    assert!(
        written.contains("about=nano-plugin-sample 1.0"),
        "{written}"
    );
    assert!(written.contains("sum=42"), "{written}");
    assert!(written.contains("echo=abc"), "{written}");
    assert!(
        written.contains(&format!("where={}", fixture.destination.display())),
        "{written}"
    );
    assert!(written.contains("note=logged"), "{written}");
    assert!(written.contains("abi=abi 1"), "{written}");
    Ok(())
}

/// What a plugin writes is what the uninstall takes back.
///
/// The sample plugin writes a file and a registry value through the host, and
/// the host refuses a path outside the installation. Both halves matter: a file
/// the manifest does not name is a file this product leaves on the machine, and
/// refusing the outside path is what keeps that promise from being a matter of
/// the plugin's good behaviour.
#[test]
fn a_plugins_writes_are_taken_back_by_the_uninstall() -> anyhow::Result<()> {
    let Some(dll) = sample_plugin() else {
        skip_missing_plugin()?;
        return Ok(());
    };
    let Some(mut fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let report = fixture.case_path("plugin-report.txt");
    let out = script_literal(&report.to_string_lossy());
    let outside = fixture.case_path("outside.txt");
    let away = script_literal(&outside.to_string_lossy());
    // Two spellings of the same key: the script gets the literal, and the case
    // reads the machine with the key itself.
    let key = fixture.test_key.clone();
    let key_literal = script_literal(&key);
    let script = format!(
        r#"
extract_payload();
copy_uninstaller();
write_file({out}, plugin_call("sample::Install", [{key_literal}, "Sample", "hello from the plugin"]) + "\n");
let refused = plugin_call("sample::WriteOutside", [{away}]);
write_file({out}, read_text_file({out}) + "refused=" + refused + "\n");
"#
    );
    fixture.plugin_project(&script, &dll)?;
    fixture.build()?;
    let output = fixture.install()?;
    anyhow::ensure!(
        output.status.success(),
        "the install failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    fixture.remember_registry_value(&key, "Sample");

    let placed = fixture.destination.join("plugin-sample.txt");
    assert!(
        placed.is_file(),
        "the plugin's file is not in the installation"
    );
    assert_eq!(
        read_registry_string(&key, "Sample")?.as_deref(),
        Some("hello from the plugin"),
        "the plugin's registry value is not what it wrote"
    );
    let written = std::fs::read_to_string(&report)?;
    assert!(written.contains("installed"), "{written}");
    assert!(
        written.contains("outside the installation directory"),
        "writing outside the installation was not refused: {written}"
    );
    assert!(
        !Path::new(&outside).exists(),
        "the plugin wrote outside the installation after all"
    );

    let uninstalled = fixture.uninstall()?;
    anyhow::ensure!(
        uninstalled.status.success(),
        "the uninstall failed: {}",
        String::from_utf8_lossy(&uninstalled.stderr)
    );
    wait_for_removal(&fixture.destination);
    assert!(
        !placed.exists(),
        "the file a plugin wrote survived the uninstall"
    );
    assert_eq!(
        read_registry_string(&key, "Sample")?,
        None,
        "the registry value a plugin wrote survived the uninstall"
    );
    Ok(())
}

/// A plugin that fails or refuses the host is reported rather than guessed at.
///
/// Two ways for third-party code to go wrong are covered here: a plugin that
/// explains itself and answers a failure code, and one that refuses an ABI it
/// does not know. The script catches both, because a failed call has to be
/// something a script can decide about rather than a run that ends with a
/// sentence nobody can act on. Two more are the call itself: an export the DLL
/// does not have, and a plugin the setup does not ship.
///
/// A plugin that panics is deliberately not here, because there is nothing to
/// assert. Rust aborts the process when a panic would cross the boundary of an
/// `extern "system"` function, so an installer whose plugin panics ends as a
/// crash and the host never gets to report anything -- measured while writing
/// this case, and why `include/nano_plugin.h` tells an author not to let one
/// escape.
#[test]
fn a_plugin_that_fails_is_reported_to_the_script() -> anyhow::Result<()> {
    let Some(dll) = sample_plugin() else {
        skip_missing_plugin()?;
        return Ok(());
    };
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let report = fixture.case_path("plugin-report.txt");
    let out = script_literal(&report.to_string_lossy());
    let script = format!(
        r#"
let out = {out};
extract_payload();
copy_uninstaller();
write_file(out, "");
try {{ plugin_call("sample::Fail", []); }} catch (error) {{ write_file(out, read_text_file(out) + "fail=" + error.to_string() + "\n"); }}
try {{ plugin_call("sample::RequiresAbi", ["99"]); }} catch (error) {{ write_file(out, read_text_file(out) + "abi=" + error.to_string() + "\n"); }}
try {{ plugin_call("sample::NothingHere", []); }} catch (error) {{ write_file(out, read_text_file(out) + "missing=" + error.to_string() + "\n"); }}
try {{ plugin_call("nowhere::Add", []); }} catch (error) {{ write_file(out, read_text_file(out) + "unshipped=" + error.to_string() + "\n"); }}
"#
    );
    fixture.plugin_project(&script, &dll)?;
    fixture.build()?;
    let output = fixture.install()?;
    anyhow::ensure!(
        output.status.success(),
        "the install failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let written = std::fs::read_to_string(&report)?;
    assert!(
        written.contains("fail=the plugin sample.dll answered 3 from `Fail`"),
        "{written}"
    );
    assert!(
        written.contains("abi=the plugin sample.dll answered 5 from `RequiresAbi`"),
        "{written}"
    );
    assert!(
        written.contains("missing=the plugin sample.dll does not export `NothingHere`"),
        "{written}"
    );
    assert!(
        written.contains("unshipped=the setup ships no plugin called `nowhere`"),
        "{written}"
    );
    Ok(())
}

/// The ABI is the header, not the language it was first written in.
///
/// This case installs a setup that ships a plugin written in C -- the same
/// contract as the sample crate next to it, compiled by MSVC alone from
/// `examples/plugin-c/sample.c`, with no Rust toolchain involved. It answers
/// values, reports the installation directory and the argument count through
/// the services, writes a file and a registry value through the host with the
/// uninstall taking both back, and fails with a code of its own. The uninstall
/// script calls it as well, which is a different run of a different image: the
/// uninstaller carries its own bundle, so a plugin has to travel in that one
/// too. A second implementation is what says the layout and the calling
/// convention are the header's and not one compiler's.
#[test]
fn a_plugin_written_in_c_is_called_the_same_way() -> anyhow::Result<()> {
    let Some(dll) = c_plugin() else {
        skip_missing_c_plugin()?;
        return Ok(());
    };
    let Some(mut fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let report = fixture.case_path("c-plugin-report.txt");
    let out = script_literal(&report.to_string_lossy());
    let key = fixture.test_key.clone();
    let key_literal = script_literal(&key);
    let script = format!(
        r#"
let out = {out};
extract_payload();
copy_uninstaller();
write_file(out, "hello=" + plugin_call("plugin-c::Hello", []) + "\n");
write_file(out, read_text_file(out) + "sum=" + plugin_call("plugin-c::Sum", ["7", "8", "-2"]) + "\n");
let described = plugin_values("plugin-c::Describe", ["a"]);
write_file(out, read_text_file(out) + "args=" + described[0] + "\n");
write_file(out, read_text_file(out) + "dir=" + described[1] + "\n");
write_file(out, read_text_file(out) + "install=" + plugin_call("plugin-c::Install", [{key_literal}, "Sample", "written by C"]) + "\n");
try {{ plugin_call("plugin-c::Refuse", []); }} catch (error) {{ write_file(out, read_text_file(out) + "refuse=" + error.to_string() + "\n"); }}
"#
    );
    fixture.plugin_project(&script, &dll)?;
    // A plugin is callable from the uninstall script too, which is a different
    // run of a different image: the uninstaller carries its own bundle, and what
    // this proves is that the plugins travel in that one as well.
    let uninstall_report = fixture.case_path("c-plugin-uninstall-report.txt");
    let uninstall_out = script_literal(&uninstall_report.to_string_lossy());
    fixture.write_script(
        "uninstall.rhai",
        &format!(
            r#"
write_file({uninstall_out}, "uninstall=" + plugin_call("plugin-c::Sum", ["40", "2"]) + "\n");
run_tracked_uninstall(10.0, 90.0);
"#
        ),
    )?;
    fixture.build()?;
    let output = fixture.install()?;
    anyhow::ensure!(
        output.status.success(),
        "the install failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    fixture.remember_registry_value(&key, "Sample");

    let placed = fixture.destination.join("c-plugin.txt");
    assert!(
        placed.is_file(),
        "the C plugin's file is not in the installation"
    );
    assert_eq!(
        std::fs::read_to_string(&placed)
            .unwrap_or_else(|_| String::from("the C plugin wrote no file")),
        "written by the C plugin\n",
        "the file the C plugin wrote is not what it wrote"
    );
    assert_eq!(
        read_registry_string(&key, "Sample")?.as_deref(),
        Some("written by C"),
        "the registry value the C plugin wrote is not what it wrote"
    );

    let written = std::fs::read_to_string(&report)?;
    assert!(written.contains("hello=hello from C"), "{written}");
    assert!(written.contains("sum=13"), "{written}");
    assert!(written.contains("args=1"), "{written}");
    assert!(
        written.contains(&format!("dir={}", fixture.destination.display())),
        "{written}"
    );
    assert!(written.contains("install=installed by C"), "{written}");
    assert!(
        written.contains("refuse=the plugin plugin-c.dll answered 7 from `Refuse`"),
        "{written}"
    );

    let uninstalled = fixture.uninstall()?;
    anyhow::ensure!(
        uninstalled.status.success(),
        "the uninstall failed: {}",
        String::from_utf8_lossy(&uninstalled.stderr)
    );
    wait_for_removal(&fixture.destination);
    assert!(
        !placed.exists(),
        "the file the C plugin wrote survived the uninstall"
    );
    assert_eq!(
        read_registry_string(&key, "Sample")?,
        None,
        "the registry value the C plugin wrote survived the uninstall"
    );
    let uninstalled_report = std::fs::read_to_string(&uninstall_report).unwrap_or_default();
    assert_eq!(
        uninstalled_report, "uninstall=42\n",
        "the uninstall script could not call the plugin"
    );
    Ok(())
}

struct SetupGuard(Child);

impl SetupGuard {
    fn spawn(setup: &Path) -> anyhow::Result<Self> {
        Ok(Self(Command::new(setup).spawn()?))
    }
}

impl std::ops::Deref for SetupGuard {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.0
    }
}

impl std::ops::DerefMut for SetupGuard {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.0
    }
}

impl Drop for SetupGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn skip_missing_desktop(reason: &str) -> anyhow::Result<()> {
    let required =
        std::env::var_os("NANO_INSTALLER_E2E_REQUIRE_DESKTOP").is_some_and(|value| value != "0");
    anyhow::ensure!(!required, "the wizard window never appeared: {reason}");
    eprintln!("skipping: no wizard window ({reason})");
    Ok(())
}

enum WindowWait {
    Found(HWND),
    Exited(ExitStatus),
    Timeout,
}

fn wait_for_runtime_window(setup: &mut Child, deadline: Instant) -> WindowWait {
    while Instant::now() < deadline {
        if let Some(status) = setup.try_wait().expect("the setup process can be polled") {
            return WindowWait::Exited(status);
        }
        if let Some(window) = runtime_window(setup.id()) {
            return WindowWait::Found(window);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    WindowWait::Timeout
}

struct WindowLookup {
    process_id: u32,
    found: Option<HWND>,
}

fn runtime_window(process_id: u32) -> Option<HWND> {
    let mut lookup = WindowLookup {
        process_id,
        found: None,
    };
    let parameter = LPARAM(&mut lookup as *mut WindowLookup as isize);
    let _ = unsafe { EnumWindows(Some(visit_window), parameter) };
    lookup.found
}

unsafe extern "system" fn visit_window(window: HWND, parameter: LPARAM) -> BOOL {
    let lookup = unsafe { &mut *(parameter.0 as *mut WindowLookup) };
    let mut owner = 0u32;
    unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
    if owner == lookup.process_id && unsafe { IsWindowVisible(window).as_bool() } {
        let (width, height) = client_size(window);
        if width > 0 && height > 0 {
            lookup.found = Some(window);
            return BOOL(0);
        }
    }
    BOOL(1)
}

fn client_size(window: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    if unsafe { GetClientRect(window, &mut rect) }.is_err() {
        return (0, 0);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

#[test]
fn build_overrides_export_and_reuse_uninstaller_end_to_end() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let scripts_dir = fixture.project.join("scripts");
    std::fs::create_dir_all(&scripts_dir)?;
    std::fs::write(
        scripts_dir.join("install.rhai"),
        r#"
            extract_payload();
            copy_uninstaller();
            let channel = get_config_value("tap.channel");
            write_file(path_join(get_install_path(), "channel.conf"), channel);
        "#,
    )?;

    let exported_uninst = fixture.case_path("exported-uninst.exe");
    let mut first = BuildRequest::new(&fixture.project);
    first.stub_directory = Some(fixture.stubs.clone());
    first.output = Some(fixture.case_path("Setup-default.exe"));
    first.config_overrides = vec![
        ("project.comments".to_string(), "ch:default".to_string()),
        ("tap.channel".to_string(), "default".to_string()),
    ];
    first.export_uninstaller = Some(exported_uninst.clone());
    build_project(first)?;
    anyhow::ensure!(exported_uninst.is_file(), "exported uninstaller is missing");
    let exported_bytes = std::fs::read(&exported_uninst)?;

    // Configure a failing `finalize.uninstaller` to prove `--reuse-uninstaller`
    // bypasses rebuilding/re-finalizing `uninst.exe` on subsequent channel builds.
    fixture.edit_config(|config| {
        config["finalize"] = serde_json::json!({
            "uninstaller": "exit /b 99"
        });
    })?;
    let second_setup = fixture.case_path("Setup-sem.exe");
    let mut second = BuildRequest::new(&fixture.project);
    second.stub_directory = Some(fixture.stubs.clone());
    second.output = Some(second_setup.clone());
    second.config_overrides = vec![
        ("project.comments".to_string(), "ch:sem-151502".to_string()),
        ("tap.channel".to_string(), "sem-151502".to_string()),
    ];
    second.reuse_uninstaller = Some(exported_uninst.clone());
    build_project(second)?;

    let install_dir = fixture.case_path("installed-sem");
    let output = Command::new(&second_setup)
        .arg("--silent")
        .arg("--dir")
        .arg(&install_dir)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "second channel setup failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(install_dir.join("channel.conf"))?,
        "sem-151502"
    );
    let deployed_uninst = std::fs::read(install_dir.join("uninst.exe"))?;
    assert_eq!(
        deployed_uninst, exported_bytes,
        "deployed uninstaller must match reused uninstaller byte-for-byte"
    );

    // Clean up uninstall registry entry via silent uninstall.
    let uninstall_out = Command::new(install_dir.join("uninst.exe"))
        .arg("--silent")
        .output()?;
    anyhow::ensure!(
        uninstall_out.status.success(),
        "silent uninstall failed: {}",
        String::from_utf8_lossy(&uninstall_out.stderr)
    );
    Ok(())
}

#[test]
fn bootstrap_script_drives_custom_cli_exit_codes_headless_mode_and_append_log() -> anyhow::Result<()>
{
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let scripts_dir = fixture.project.join("scripts");
    std::fs::create_dir_all(&scripts_dir)?;
    std::fs::write(
        scripts_dir.join("bootstrap.rhai"),
        r#"
            if get_mode() == "uninstall" {
                return;
            }
            let args = get_cli_args();
            let silent = false;
            let mode = "";
            let target = "";
            let log_path = "";
            let i = 0;
            while i < args.len() {
                if args[i] == "/S" {
                    silent = true;
                } else if args[i] == "--mode" && i + 1 < args.len() {
                    mode = args[i + 1];
                    i += 1;
                } else if args[i] == "--target" && i + 1 < args.len() {
                    target = args[i + 1];
                    i += 1;
                } else if args[i] == "--log-path" && i + 1 < args.len() {
                    log_path = args[i + 1];
                    i += 1;
                } else {
                    exit_with(10);
                }
                i += 1;
            }
            if log_path != "" {
                set_log_file(log_path);
            }
            if !silent || (mode != "install" && mode != "fail-precheck") {
                log_error("invalid mode combination");
                exit_with(10);
            }
            if target != "" {
                set_install_dir(target);
            }
            set_state("cli_mode", mode);
            set_state("channel", get_config_value("tap.channel"));
            log_info("bootstrap accepted mode=" + mode);
            set_run_mode("headless");
        "#,
    )?;
    std::fs::write(
        scripts_dir.join("install.rhai"),
        r#"
            if get_state("cli_mode") == "fail-precheck" {
                log_error("simulated precheck failure");
                exit_with(20);
            }
            extract_payload();
            copy_uninstaller();
            write_file(path_join(get_install_path(), "channel.conf"), get_state("channel"));
        "#,
    )?;

    let setup_path = fixture.case_path("Setup-bootstrap.exe");
    let mut request = BuildRequest::new(&fixture.project);
    request.stub_directory = Some(fixture.stubs.clone());
    request.output = Some(setup_path.clone());
    request.config_overrides = vec![("tap.channel".to_string(), "sem-e2e".to_string())];
    build_project(request)?;

    let log_file = fixture.case_path("logs").join("install.log");
    let install_dir = fixture.case_path("headless-install");

    // 1. Invalid CLI flag exits immediately with exact exit code 10.
    let invalid = Command::new(&setup_path).arg("--unknown-flag").output()?;
    assert_eq!(invalid.status.code(), Some(10));

    // 2. Simulated precheck failure inside install.rhai exits with exact code 20
    // and leaves no installed executable behind.
    let precheck_fail = Command::new(&setup_path)
        .args(["/S", "--mode", "fail-precheck", "--target"])
        .arg(&install_dir)
        .arg("--log-path")
        .arg(&log_file)
        .output()?;
    assert_eq!(precheck_fail.status.code(), Some(20));
    assert!(!install_dir.join("E2eProbe.exe").exists());

    // 3. Valid headless install succeeds (exit 0), writes channel.conf from
    // shared bootstrap state, and appends to the same log file.
    let ok = Command::new(&setup_path)
        .args(["/S", "--mode", "install", "--target"])
        .arg(&install_dir)
        .arg("--log-path")
        .arg(&log_file)
        .output()?;
    anyhow::ensure!(
        ok.status.success(),
        "bootstrap headless install failed (code {:?}): {}",
        ok.status.code(),
        String::from_utf8_lossy(&ok.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(install_dir.join("channel.conf"))?,
        "sem-e2e"
    );
    let log_text = std::fs::read_to_string(&log_file)?;
    assert!(
        log_text.contains("bootstrap accepted mode=fail-precheck"),
        "append log lost earlier session:\n{log_text}"
    );
    assert!(
        log_text.contains("bootstrap accepted mode=install"),
        "append log missing second session:\n{log_text}"
    );

    // Clean up registry via silent uninstall.
    let uninst = Command::new(install_dir.join("uninst.exe"))
        .arg("--silent")
        .output()?;
    anyhow::ensure!(uninst.status.success());
    Ok(())
}

/// Verifies `registry.help_link`, `autostart.arguments`, and the PR 2 system,
/// network, and verification script primitives end-to-end.
#[test]
fn install_writes_help_link_autostart_arguments_and_runs_net_verify_primitives()
-> anyhow::Result<()> {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let Some(mut fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let autostart_key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let autostart_value = format!("E2eProbeArgs-{}", std::process::id());
    fixture.remember_registry_value(autostart_key, &autostart_value);
    fixture.edit_config(|config| {
        config["registry"]["help_link"] = serde_json::json!("https://example.test/help");
        config["autostart"] = serde_json::json!({
            "enabled": true,
            "default": true,
            "registry_key": autostart_key,
            "registry_value_name": autostart_value,
            "arguments": "--background --minimized"
        });
    })?;

    // Part A: built-in install writes HelpLink and autostart arguments.
    fixture.build()?;
    fixture.install()?;
    let reg_key = fixture.registry_key();
    assert_eq!(
        read_registry_string(&reg_key, "HelpLink")?.as_deref(),
        Some("https://example.test/help")
    );
    let run_cmd = read_registry_string(autostart_key, &autostart_value)?
        .context("autostart value missing")?;
    assert!(
        run_cmd.ends_with("--background --minimized"),
        "expected autostart arguments in `{run_cmd}`"
    );
    fixture.uninstall()?;
    assert!(read_registry_string(autostart_key, &autostart_value)?.is_none());

    // Part B: script install exercises HTTP GET, hashing, regex, INI, UUID, and registry enum.
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let server = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let body = "hello-http";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });

    let ini_path = fixture.case_path("probe.ini");
    std::fs::write(&ini_path, "[Meta]\nChannel=sem-99\n")?;
    let report_path = fixture.case_path("primitives.txt");
    let scripts_dir = fixture.project.join("scripts");
    std::fs::create_dir_all(&scripts_dir)?;
    let ini_escaped = ini_path.to_string_lossy().replace('\\', "\\\\");
    let report_escaped = report_path.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        scripts_dir.join("install.rhai"),
        format!(
            r#"
            extract_payload();
            copy_uninstaller();
            let resp = http_get("http://{addr}/ping");
            let caps = regex_captures("sem-(\\d+)", read_ini("{ini_escaped}", "Meta", "Channel"));
            let exe = path_join(get_install_path(), "E2eProbe.exe");
            let md5 = hash_file(exe, "md5");
            let sig = verify_signature(exe);
            let uid = generate_uuid();
            let encoded = url_encode("a b");
            let os = get_os_version();
            let scr = get_screen_resolution();
            let folder = get_known_folder("local_appdata");
            let out = "status=" + resp["status"].to_string()
                + "\nbody=" + resp["body"]
                + "\ncap=" + caps[1]
                + "\nmd5_len=" + md5.len().to_string()
                + "\nsig=" + sig.to_string()
                + "\nuuid_len=" + uid.len().to_string()
                + "\nenc=" + encoded
                + "\nos_major=" + os["major"].to_string()
                + "\nscr_ok=" + (scr["width"] >= 0 && scr["height"] >= 0).to_string()
                + "\nfolder_ok=" + (folder != "").to_string()
                + "\n";
            write_file("{report_escaped}", out);
            "#
        ),
    )?;

    let script_setup = fixture.case_path("Setup-pr2.exe");
    fixture.build_to(&script_setup)?;
    let run = Command::new(&script_setup)
        .args(["--silent", "--dir"])
        .arg(&fixture.destination)
        .output()?;
    let _ = server.join();
    anyhow::ensure!(
        run.status.success(),
        "script setup failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let text = std::fs::read_to_string(&report_path)?;
    assert!(text.contains("status=200\n"), "{text}");
    assert!(text.contains("body=hello-http\n"), "{text}");
    assert!(text.contains("cap=99\n"), "{text}");
    assert!(text.contains("md5_len=32\n"), "{text}");
    assert!(text.contains("sig=false\n"), "{text}");
    assert!(text.contains("uuid_len=36\n"), "{text}");
    assert!(text.contains("enc=a%20b\n"), "{text}");
    assert!(text.contains("os_major=10\n"), "{text}");
    assert!(text.contains("scr_ok=true\n"), "{text}");
    assert!(text.contains("folder_ok=true\n"), "{text}");
    assert_eq!(
        read_registry_string(&reg_key, "HelpLink")?.as_deref(),
        Some("https://example.test/help")
    );
    fixture.uninstall()?;
    Ok(())
}

/// Builds and runs the standalone payload-less `updater-bootstrapper` example
/// end-to-end: confirms no uninstaller is embedded, downloads and verifies a
/// payload over loopback HTTP, exits with code 0 on valid SHA-256 and exact
/// code 30 on hash mismatch without writing any manifest or uninstall key.
#[test]
fn payloadless_updater_downloads_verifies_and_exits_without_uninstaller_or_registry()
-> anyhow::Result<()> {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let example_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/updater-bootstrapper");
    let updater_exe = fixture.case_path("UpdateTool.exe");
    let mut request = BuildRequest::new(&example_dir);
    request.stub_directory = Some(fixture.stubs.clone());
    request.output = Some(updater_exe.clone());
    let mut events = Vec::new();
    build_project_with_progress(request, |event| events.push(event.message))?;
    assert!(
        events
            .iter()
            .any(|msg| msg.contains("skipping uninstaller build")),
        "expected standalone bootstrapper to skip uninstaller build; events: {events:?}"
    );
    let exe_bytes = std::fs::read(&updater_exe)?;
    assert!(
        !exe_bytes
            .windows(b"runtime/uninst.exe".len())
            .any(|window| window == b"runtime/uninst.exe"),
        "payload-less standalone updater must not embed an unused uninstaller"
    );

    let payload_bytes = b"abc";
    let expected_sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut req = [0u8; 2048];
            let _ = stream.read(&mut req);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload_bytes.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.write_all(payload_bytes);
        }
    });

    let downloaded = fixture.case_path("downloaded.bin");
    let log_file = fixture.case_path("updater.log");
    let ok = Command::new(&updater_exe)
        .args([
            "--silent",
            "--url",
            &format!("http://{addr}/update.bin"),
            "--sha256",
            expected_sha256,
            "--out",
        ])
        .arg(&downloaded)
        .arg("--log")
        .arg(&log_file)
        .output()?;
    anyhow::ensure!(
        ok.status.success(),
        "updater failed (code {:?}): {}",
        ok.status.code(),
        String::from_utf8_lossy(&ok.stderr)
    );
    assert_eq!(std::fs::read(&downloaded)?, payload_bytes);
    assert!(
        !fixture.case_path("nano-installer-manifest.json").exists(),
        "standalone updater should not write an install manifest"
    );

    let bad_target = fixture.case_path("bad-download.bin");
    // Standalone bootstrappers have no install directory (defaulting to `%TEMP%`),
    // so a failing run's rollback must never prune unrelated empty directories
    // inside `%TEMP%`.
    let sibling_empty = fixture.project.join("assets");
    anyhow::ensure!(
        sibling_empty.is_dir(),
        "expected empty sibling directory under temp before updater failure"
    );
    let mismatch = Command::new(&updater_exe)
        .args([
            "--silent",
            "--url",
            &format!("http://{addr}/update.bin"),
            "--sha256",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "--out",
        ])
        .arg(&bad_target)
        .output()?;
    let _ = server.join();
    assert_eq!(mismatch.status.code(), Some(30));
    assert!(!bad_target.exists(), "hash-mismatched file must be removed");
    assert!(
        sibling_empty.is_dir(),
        "standalone updater failure must not delete unrelated empty directories in %TEMP%"
    );
    Ok(())
}

/// A project shipping `scripts/uninstall.rhai` can still uninstall a legacy
/// directory (such as a prior NSIS installation) when `nano-installer-manifest.json`
/// is absent.
#[test]
fn legacy_uninstaller_script_runs_without_manifest() -> anyhow::Result<()> {
    let Some(fixture) = Fixture::new(PayloadFormat::Zip, true, true) else {
        skip_missing_stubs()?;
        return Ok(());
    };
    let scripts_dir = fixture.project.join("scripts");
    std::fs::create_dir_all(&scripts_dir)?;
    let marker = fixture.case_path("legacy-uninstalled.txt");
    let marker_escaped = marker.to_string_lossy().replace('\\', "\\\\");
    std::fs::write(
        scripts_dir.join("uninstall.rhai"),
        format!(
            r#"
            let legacy_file = path_join(get_install_path(), "legacy-nsis.dat");
            if file_exists(legacy_file) {{
                delete_file(legacy_file);
            }}
            write_file("{marker_escaped}", "cleaned");
            "#
        ),
    )?;

    fixture.build()?;
    fixture.install()?;

    // Simulate a legacy installation without a nano-installer manifest.
    let manifest_path = fixture.destination.join("nano-installer-manifest.json");
    if manifest_path.is_file() {
        std::fs::remove_file(&manifest_path)?;
    }
    let legacy_file = fixture.destination.join("legacy-nsis.dat");
    std::fs::write(&legacy_file, b"legacy")?;

    let status = Command::new(fixture.destination.join("uninst.exe"))
        .arg("--silent")
        .output()?;
    anyhow::ensure!(
        status.status.success(),
        "legacy script uninstall failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    assert!(
        !legacy_file.exists(),
        "uninstall.rhai should remove legacy file"
    );
    assert_eq!(std::fs::read_to_string(&marker)?, "cleaned");
    Ok(())
}
