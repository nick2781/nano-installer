// Standalone payload-less updater task script.
//
// Exit codes:
//   0  - download & verification succeeded
//   30 - download or hash verification failed
//   31 - Authenticode signature verification failed

let url = get_state("url");
let expected_sha256 = get_state("sha256");
let out_path = get_state("out_path");
let launch_exe = get_state("launch_exe");

set_status("Downloading update package...");
set_progress(10.0);

let ok = if expected_sha256 != "" {
    download_file_with_hash_and_progress(url, out_path, expected_sha256, 10.0, 85.0)
} else {
    download_file_with_progress(url, out_path, 10.0, 85.0)
};

if !ok {
    log_error("failed to download or verify update package");
    exit_with(30);
}

let require_sig = get_config_value("updater.require_signature");
if require_sig == true {
    set_state("phase", "Verifying signature");
    set_status("Verifying digital signature...");
    let signer = get_config_value("updater.expected_signer");
    let valid = if signer != "" {
        verify_signature(out_path, signer)
    } else {
        verify_signature(out_path)
    };
    if !valid {
        delete_file(out_path);
        log_error("signature verification failed for downloaded update");
        exit_with(31);
    }
}

set_progress(95.0);
if launch_exe != "" && file_exists(launch_exe) {
    launch_as_user(launch_exe, "");
}
set_progress(100.0);
