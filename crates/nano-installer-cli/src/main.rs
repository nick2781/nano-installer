// Native project builder CLI. Runtime stubs live in a separate Cargo package.

const USAGE: &str = "\
usage:
  nano-installer-native-x64.exe build --project <directory> [--output <exe>] [--stubs <directory>] [--delta-from <archive>] [--msi <package>]
  nano-installer-native-x64.exe inspect --project <directory>
  nano-installer-native-x64.exe --version
  nano-installer-native-x64.exe --help";

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn take_path(
    flag: &str,
    args: &mut impl Iterator<Item = std::ffi::OsString>,
) -> anyhow::Result<std::path::PathBuf> {
    let Some(value) = args.next() else {
        anyhow::bail!("{flag} requires a path value");
    };
    let text = value.to_string_lossy();
    if text.is_empty() || text.starts_with("--") {
        anyhow::bail!("{flag} requires a path value, got `{text}`");
    }
    Ok(std::path::PathBuf::from(value))
}

fn run() -> anyhow::Result<()> {
    use anyhow::{bail, Context};

    let mut args = std::env::args_os().skip(1);
    let Some(command) = args.next() else {
        bail!("{USAGE}");
    };
    match command.to_string_lossy().as_ref() {
        "-h" | "--help" => {
            println!("{USAGE}");
            return Ok(());
        }
        "-V" | "--version" => {
            println!("nano-installer {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        "inspect" => {
            let mut project = None;
            while let Some(arg) = args.next() {
                match arg.to_string_lossy().as_ref() {
                    "--project" => project = Some(take_path("--project", &mut args)?),
                    "-h" | "--help" => {
                        println!("{USAGE}");
                        return Ok(());
                    }
                    value => bail!("unsupported argument: {value}"),
                }
            }
            let summary =
                nano_installer_core::inspect_project(project.context("--project is required")?)?;
            println!(
                "{} {} (file version: {}, payload: {}, runtime: {})",
                summary.project_name,
                summary.project_version,
                summary.file_version,
                summary.payload_format.label(),
                summary.payload_format.stub_name()
            );
            println!("output: {}", summary.output_path.display());
            for warning in &summary.warnings {
                eprintln!("warning: {warning}");
            }
            return Ok(());
        }
        "build" => {}
        _ => bail!("{USAGE}"),
    }

    let mut project = None;
    let mut output = None;
    let mut stubs = None;
    let mut delta_from = None;
    let mut msi = None;
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--project" => project = Some(take_path("--project", &mut args)?),
            "--output" => output = Some(take_path("--output", &mut args)?),
            "--stubs" => stubs = Some(take_path("--stubs", &mut args)?),
            "--delta-from" => delta_from = Some(take_path("--delta-from", &mut args)?),
            "--msi" => msi = Some(take_path("--msi", &mut args)?),
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            value => bail!("unsupported argument: {value}"),
        }
    }
    let mut request =
        nano_installer_core::BuildRequest::new(project.context("--project is required")?);
    request.output = output;
    request.stub_directory = stubs;
    request.delta_from = delta_from;
    request.msi = msi;
    let result = nano_installer_core::build_project_with_progress(request, |event| {
        eprintln!("{}", event.message);
    })?;
    println!("{}", result.summary.output_path.display());
    if let Some(msi) = result.msi {
        println!("{}", msi.output_path.display());
    }
    Ok(())
}
