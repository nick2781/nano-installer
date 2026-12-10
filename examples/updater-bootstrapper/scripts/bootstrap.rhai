// Pre-UI bootstrapper hook for UpdateTool.exe.
//
// Supported arguments:
//   --url <http(s)://...>       Remote package URL to download
//   --sha256 <hex>              Optional expected SHA-256 digest
//   --out <path>                Destination file path
//   --log <path>                Optional append log file path
//   --silent                    Run headlessly without opening a window
//   --launch <exe>              Optional executable to launch as the desktop user on success
//
// Exit codes:
//   0  - success
//   10 - invalid command-line arguments
//   11 - another updater instance is already running

let args = get_cli_args();
let url = "";
let sha256 = "";
let out_path = "";
let log_path = "";
let launch_exe = "";
let silent = false;

let i = 0;
while i < args.len() {
    let flag = args[i];
    if flag == "--silent" || flag == "/S" {
        silent = true;
    } else if flag == "--url" && i + 1 < args.len() {
        url = args[i + 1];
        i += 1;
    } else if flag == "--sha256" && i + 1 < args.len() {
        sha256 = args[i + 1];
        i += 1;
    } else if flag == "--out" && i + 1 < args.len() {
        out_path = args[i + 1];
        i += 1;
    } else if flag == "--log" && i + 1 < args.len() {
        log_path = args[i + 1];
        i += 1;
    } else if flag == "--launch" && i + 1 < args.len() {
        launch_exe = args[i + 1];
        i += 1;
    } else {
        exit_with(10);
    }
    i += 1;
}

if log_path != "" {
    set_log_file(log_path);
}

if url == "" || out_path == "" {
    log_error("missing required --url or --out argument");
    exit_with(10);
}

let mutex = get_config_value("updater.mutex_name");
if mutex != "" && !try_acquire_mutex(mutex) {
    log_warn("another updater instance is already running");
    exit_with(11);
}

set_state("url", url);
set_state("sha256", sha256);
set_state("out_path", out_path);
set_state("launch_exe", launch_exe);
set_state("phase", "Downloading");

if silent {
    set_run_mode("headless");
} else {
    set_run_mode("auto_progress");
    set_auto_close(true);
}
