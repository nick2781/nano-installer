//! Acquisition primitives: fetching what the setup does not carry.
//!
//! A product whose payload is too large to ship inside itself, or which needs
//! something from a server it maintains, asks for it while it installs. What
//! arrives is written where the script says and, when the script names a
//! SHA-256, checked against it: a file that does not match is taken away again
//! rather than left for the next step to run.

use rhai::{Dynamic, Engine, Map};
use std::path::{Path, PathBuf};

use super::context::{ScriptContext, log};
use crate::install::Cancellation;
use crate::net::{self, HttpOptions};

/// Registers read-only / bootstrap-safe HTTP, hashing, and signature
/// verification primitives.
pub(super) fn register_queries(engine: &mut Engine) {
    engine.register_fn("sha256_of_file", |path: &str| -> String {
        match net::sha256_file(Path::new(path)) {
            Ok(digest) => digest,
            Err(error) => {
                log("error", &format!("sha256_of_file {path} failed: {error:#}"));
                String::new()
            }
        }
    });

    engine.register_fn("hash_file", |path: &str, algorithm: &str| -> String {
        match net::hash_file(Path::new(path), algorithm) {
            Ok(digest) => digest,
            Err(error) => {
                log(
                    "error",
                    &format!("hash_file({algorithm}) {path} failed: {error:#}"),
                );
                String::new()
            }
        }
    });

    engine.register_fn("verify_signature", |path: &str| -> bool {
        match net::verify_authenticode_signature(Path::new(path), None) {
            Ok(valid) => valid,
            Err(error) => {
                log(
                    "warn",
                    &format!("verify_signature {path} failed: {error:#}"),
                );
                false
            }
        }
    });

    engine.register_fn(
        "verify_signature",
        |path: &str, expected_subject: &str| -> bool {
            match net::verify_authenticode_signature(Path::new(path), Some(expected_subject)) {
                Ok(valid) => valid,
                Err(error) => {
                    log(
                        "warn",
                        &format!("verify_signature {path} failed: {error:#}"),
                    );
                    false
                }
            }
        },
    );

    engine.register_fn("http_get", |url: &str| -> Map {
        run_http_get(url, &HttpOptions::default(), &Cancellation::default())
    });

    engine.register_fn("http_get", |url: &str, options: Map| -> Map {
        let parsed = parse_http_options(&options);
        run_http_get(url, &parsed, &Cancellation::default())
    });

    engine.register_fn("http_get_to_file", |url: &str, path: &str| -> i64 {
        run_http_get_to_file(
            url,
            Path::new(path),
            &HttpOptions::default(),
            &mut |_, _| {},
            &Cancellation::default(),
        )
    });

    engine.register_fn(
        "http_get_to_file",
        |url: &str, path: &str, options: Map| -> i64 {
            let parsed = parse_http_options(&options);
            run_http_get_to_file(
                url,
                Path::new(path),
                &parsed,
                &mut |_, _| {},
                &Cancellation::default(),
            )
        },
    );

    engine.register_fn("http_fire_and_forget", |url: &str| {
        net::http_fire_and_forget(url.to_string(), 2_000);
    });

    engine.register_fn("http_fire_and_forget", |url: &str, timeout_ms: i64| {
        let timeout = u32::try_from(timeout_ms.clamp(200, 10_000)).unwrap_or(2_000);
        net::http_fire_and_forget(url.to_string(), timeout);
    });
}

pub(super) fn register(engine: &mut Engine, context: ScriptContext) {
    register_queries(engine);

    let c = context.clone();
    engine.register_fn("download_file", move |url: &str, path: &str| -> bool {
        download(&c, url, path, None, None)
    });

    let c = context.clone();
    engine.register_fn(
        "download_file_with_hash",
        move |url: &str, path: &str, sha256: &str| -> bool {
            download(&c, url, path, Some(sha256), None)
        },
    );

    let c = context.clone();
    engine.register_fn(
        "download_file_with_progress",
        move |url: &str, path: &str, start: f64, end: f64| -> bool {
            download(&c, url, path, None, Some((start, end)))
        },
    );

    let c = context.clone();
    engine.register_fn(
        "download_file_with_hash_and_progress",
        move |url: &str, path: &str, sha256: &str, start: f64, end: f64| -> bool {
            download(&c, url, path, Some(sha256), Some((start, end)))
        },
    );

    // Task-script overloads of http_get / http_get_to_file honour task cancellation
    // and optional progress reporting.
    let c = context.clone();
    engine.register_fn("http_get", move |url: &str| -> Map {
        run_http_get(url, &HttpOptions::default(), c.cancellation())
    });

    let c = context.clone();
    engine.register_fn("http_get", move |url: &str, options: Map| -> Map {
        let parsed = parse_http_options(&options);
        run_http_get(url, &parsed, c.cancellation())
    });

    let c = context.clone();
    engine.register_fn("http_get_to_file", move |url: &str, path: &str| -> i64 {
        let target = PathBuf::from(path);
        if let Err(error) = c.record_write(&target) {
            log("error", &format!("cannot journal {path}: {error:#}"));
            return -1;
        }
        run_http_get_to_file(
            url,
            &target,
            &HttpOptions::default(),
            &mut |_, _| {},
            c.cancellation(),
        )
    });

    let c = context.clone();
    engine.register_fn(
        "http_get_to_file",
        move |url: &str, path: &str, options: Map| -> i64 {
            let target = PathBuf::from(path);
            if let Err(error) = c.record_write(&target) {
                log("error", &format!("cannot journal {path}: {error:#}"));
                return -1;
            }
            let parsed = parse_http_options(&options);
            run_http_get_to_file(url, &target, &parsed, &mut |_, _| {}, c.cancellation())
        },
    );

    let c = context.clone();
    engine.register_fn(
        "http_get_to_file_with_progress",
        move |url: &str, path: &str, options: Map, start: f64, end: f64| -> i64 {
            let target = PathBuf::from(path);
            if let Err(error) = c.record_write(&target) {
                log("error", &format!("cannot journal {path}: {error:#}"));
                return -1;
            }
            let parsed = parse_http_options(&options);
            let span = (end - start).max(0.0);
            let mut last_percent = start;
            let mut last_reported_bytes = 0u64;
            let status = run_http_get_to_file(
                url,
                &target,
                &parsed,
                &mut |downloaded, total| {
                    let should_update_bytes = downloaded == 0
                        || downloaded.saturating_sub(last_reported_bytes) >= 256 * 1024
                        || total.is_some_and(|t| downloaded >= t);
                    if should_update_bytes {
                        last_reported_bytes = downloaded;
                        c.set_shared_state("download_bytes", &downloaded.to_string());
                        c.set_shared_state("download_total_bytes", &total.unwrap_or(0).to_string());
                        c.set_shared_state(
                            "download_text",
                            &format_transfer_progress(downloaded, total),
                        );
                    }
                    if let Some(total) = total
                        && total > 0
                    {
                        let ratio = (downloaded as f64 / total as f64).clamp(0.0, 1.0);
                        let current = start + span * ratio;
                        if (current - last_percent).abs() >= 0.5 || downloaded >= total {
                            last_percent = current;
                            c.progress(current);
                        }
                    }
                },
                c.cancellation(),
            );
            if (200..300).contains(&status) {
                c.progress(end.max(start));
            }
            status
        },
    );
}

fn format_transfer_progress(downloaded: u64, total: Option<u64>) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    let dl_mb = downloaded as f64 / MIB;
    match total {
        Some(total) if total > 0 => format!("{dl_mb:.1} MB / {:.1} MB", total as f64 / MIB),
        _ => format!("{dl_mb:.1} MB"),
    }
}

fn parse_http_options(map: &Map) -> HttpOptions {
    let mut options = HttpOptions::default();
    if let Some(timeout) = map.get("timeout_ms").and_then(|v| v.as_int().ok()) {
        options.timeout_ms = u32::try_from(timeout.clamp(100, 600_000)).unwrap_or(30_000);
    }
    if let Some(connect) = map.get("connect_timeout_ms").and_then(|v| v.as_int().ok()) {
        options.connect_timeout_ms =
            Some(u32::try_from(connect.clamp(100, 120_000)).unwrap_or(5_000));
    }
    if let Some(receive) = map.get("receive_timeout_ms").and_then(|v| v.as_int().ok()) {
        options.receive_timeout_ms =
            Some(u32::try_from(receive.clamp(100, 600_000)).unwrap_or(30_000));
    }
    if let Some(follow) = map.get("follow_redirects").and_then(|v| v.as_bool().ok()) {
        options.follow_redirects = follow;
    }
    if let Some(max_bytes) = map.get("max_body_bytes").and_then(|v| v.as_int().ok())
        && max_bytes > 0
    {
        options.max_body_bytes = u64::try_from(max_bytes).ok();
    }
    if let Some(headers) = map.get("headers").and_then(|v| v.clone().try_cast::<Map>()) {
        for (k, v) in headers {
            if let Ok(text) = v.into_string() {
                options.headers.push((k.to_string(), text));
            }
        }
    }
    options
}

fn run_http_get(url: &str, options: &HttpOptions, task: &Cancellation) -> Map {
    let mut out = Map::new();
    match net::http_get(url, options, task) {
        Ok(resp) => {
            let ok = (200..300).contains(&resp.status);
            out.insert("ok".into(), Dynamic::from(ok));
            out.insert("status".into(), Dynamic::from(i64::from(resp.status)));
            out.insert("body".into(), Dynamic::from(resp.body));
            out.insert("content_type".into(), Dynamic::from(resp.content_type));
            out.insert("error".into(), Dynamic::from(String::new()));
        }
        Err(error) => {
            log("warn", &format!("http_get {url} failed: {error:#}"));
            out.insert("ok".into(), Dynamic::from(false));
            out.insert("status".into(), Dynamic::from(-1_i64));
            out.insert("body".into(), Dynamic::from(String::new()));
            out.insert("content_type".into(), Dynamic::from(String::new()));
            out.insert("error".into(), Dynamic::from(format!("{error:#}")));
        }
    }
    out
}

fn run_http_get_to_file(
    url: &str,
    target: &Path,
    options: &HttpOptions,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
    task: &Cancellation,
) -> i64 {
    if target.as_os_str().is_empty() {
        log("error", "http_get_to_file needs a destination path");
        return -1;
    }
    match net::http_get_to_file(url, target, options, on_progress, task) {
        Ok(status) => i64::from(status),
        Err(error) => {
            log("warn", &format!("http_get_to_file {url} failed: {error:#}"));
            -1
        }
    }
}

/// Fetches `url` into `path`, recovering nothing about where the file came from.
///
/// The target is journaled before the first byte is written, so a download into
/// the installation directory is undone with everything else when the run
/// fails.
fn download(
    context: &ScriptContext,
    url: &str,
    path: &str,
    sha256: Option<&str>,
    progress_range: Option<(f64, f64)>,
) -> bool {
    let target = PathBuf::from(path);
    if target.as_os_str().is_empty() {
        log("error", "download_file needs the path to write");
        return false;
    }
    if let Err(error) = context.record_write(&target) {
        log("error", &format!("cannot journal {path}: {error:#}"));
        return false;
    }
    let mut last_percent = progress_range.map(|(s, _)| s).unwrap_or(0.0);
    let outcome = net::download(
        url,
        &target,
        sha256,
        &mut |downloaded, total| {
            if let Some((start, end)) = progress_range
                && let Some(total) = total
                && total > 0
            {
                let span = (end - start).max(0.0);
                let ratio = (downloaded as f64 / total as f64).clamp(0.0, 1.0);
                let current = start + span * ratio;
                if (current - last_percent).abs() >= 0.5 || downloaded >= total {
                    last_percent = current;
                    context.progress(current);
                }
            }
        },
        context.cancellation(),
    );
    match outcome {
        Ok(()) => {
            if let Some((start, end)) = progress_range {
                context.progress(end.max(start));
            }
            true
        }
        Err(error) => {
            log("error", &format!("download_file {url} failed: {error:#}"));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{format_transfer_progress, parse_http_options};
    use rhai::{Dynamic, Map};

    #[test]
    fn parse_http_options_reads_timeouts_and_max_body_bytes() {
        let mut map = Map::new();
        map.insert("timeout_ms".into(), Dynamic::from(15_000_i64));
        map.insert("connect_timeout_ms".into(), Dynamic::from(2_500_i64));
        map.insert("receive_timeout_ms".into(), Dynamic::from(12_000_i64));
        map.insert("max_body_bytes".into(), Dynamic::from(1_048_576_i64));
        map.insert("follow_redirects".into(), Dynamic::from(false));
        let parsed = parse_http_options(&map);
        assert_eq!(parsed.timeout_ms, 15_000);
        assert_eq!(parsed.connect_timeout_ms, Some(2_500));
        assert_eq!(parsed.receive_timeout_ms, Some(12_000));
        assert_eq!(parsed.max_body_bytes, Some(1_048_576));
        assert!(!parsed.follow_redirects);
    }

    #[test]
    fn format_transfer_progress_handles_known_and_unknown_totals() {
        assert_eq!(
            format_transfer_progress(5 * 1024 * 1024, Some(20 * 1024 * 1024)),
            "5.0 MB / 20.0 MB"
        );
        assert_eq!(format_transfer_progress(1536 * 1024, None), "1.5 MB");
        assert_eq!(format_transfer_progress(1024 * 1024, Some(0)), "1.0 MB");
    }
}
