//! Fetching a file over the machine's own HTTP stack.
//!
//! A setup that has to bring along something it cannot ship inside itself -- a
//! runtime the product depends on, a payload that is too large to bundle --
//! asks WinHTTP for it. That is the HTTP stack every supported Windows already
//! carries, so the machine's proxy settings, its certificate store and its TLS
//! configuration are the ones a browser on that machine would use, and the
//! product adds no client library of its own.
//!
//! What arrives is not trusted because it arrived: the caller names the SHA-256
//! it expects, the bytes are hashed while they are streamed, and a file that
//! does not match never stays on the disk.

use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{GetLastError, HANDLE, HWND};
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_REFRESH,
    WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_CONTENT_TYPE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{
    ALG_ID, CALG_MD5, CALG_SHA_256, CERT_FIND_SUBJECT_CERT, CERT_INFO,
    CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
    CERT_QUERY_FORMAT_FLAG_BINARY, CERT_QUERY_OBJECT_FILE, CMSG_SIGNER_INFO,
    CMSG_SIGNER_INFO_PARAM, CRYPT_VERIFYCONTEXT, CertCloseStore, CertFindCertificateInStore,
    CertFreeCertificateContext, CertGetNameStringW, CryptAcquireContextW, CryptCreateHash,
    CryptDestroyHash, CryptGenRandom, CryptGetHashParam, CryptHashData, CryptMsgClose,
    CryptMsgGetParam, CryptQueryObject, CryptReleaseContext, HCERTSTORE, HP_HASHVAL,
    MS_ENH_RSA_AES_PROV, PKCS_7_ASN_ENCODING, PROV_RSA_AES, X509_ASN_ENCODING,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
    WINTRUST_DATA_PROVIDER_FLAGS, WINTRUST_DATA_UICONTEXT, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
    WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WinVerifyTrust,
};
use windows::core::{PCWSTR, PWSTR};

use crate::install::{Cancellation, check_cancelled, wide};

/// What every request says it comes from, so a server's logs name the product
/// rather than an anonymous client.
const USER_AGENT: &str = concat!("nano-installer/", env!("CARGO_PKG_VERSION"));

/// How much of a response is read at a time.
const CHUNK: usize = 64 * 1024;

/// Default cap on in-memory `http_get` responses so an unexpectedly large
/// server payload cannot exhaust memory.
const DEFAULT_MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

/// Number of fire-and-forget HTTP requests currently in flight.
static IN_FLIGHT_HTTP: AtomicUsize = AtomicUsize::new(0);

/// Options governing a script-driven HTTP GET request.
#[derive(Clone, Debug)]
pub(super) struct HttpOptions {
    pub(super) timeout_ms: u32,
    pub(super) connect_timeout_ms: Option<u32>,
    pub(super) receive_timeout_ms: Option<u32>,
    pub(super) headers: Vec<(String, String)>,
    pub(super) follow_redirects: bool,
    pub(super) max_body_bytes: Option<u64>,
}

impl Default for HttpOptions {
    fn default() -> Self {
        Self {
            timeout_ms: 30_000,
            connect_timeout_ms: None,
            receive_timeout_ms: None,
            headers: Vec::new(),
            follow_redirects: true,
            max_body_bytes: None,
        }
    }
}

/// Response returned by [`http_get`].
#[derive(Clone, Debug)]
pub(super) struct HttpResponse {
    pub(super) status: u32,
    pub(super) body: String,
    pub(super) content_type: String,
}

/// Fetches `url` into `target`, checking the SHA-256 when one is named.
///
/// `on_progress` is told how many bytes have arrived and, when the server
/// announced a length, how many are coming. A download the user cancels, a
/// download that fails, and a download whose hash does not match all leave the
/// target absent: the step that would have used the file must not be able to
/// run against half of it.
pub(super) fn download(
    url: &str,
    target: &Path,
    expected_sha256: Option<&str>,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
    task: &Cancellation,
) -> Result<()> {
    let outcome = fetch(url, target, expected_sha256, on_progress, task);
    if outcome.is_err() {
        let _ = std::fs::remove_file(target);
    }
    outcome
}

/// Issues an HTTP GET and returns the status, `Content-Type`, and UTF-8 body.
///
/// Unlike [`download`], non-2xx status codes are returned inside [`HttpResponse`]
/// so scripts can branch on `304`, `404`, or API error payloads directly.
pub(super) fn http_get(
    url: &str,
    options: &HttpOptions,
    task: &Cancellation,
) -> Result<HttpResponse> {
    let (_session, _connection, request) = open_and_send_get(url, options)?;
    let status = query_u32(request.0, WINHTTP_QUERY_STATUS_CODE)?;
    let content_type = query_string(request.0, WINHTTP_QUERY_CONTENT_TYPE).unwrap_or_default();
    let max_body_bytes = options
        .max_body_bytes
        .and_then(|limit| usize::try_from(limit).ok())
        .unwrap_or(DEFAULT_MAX_BODY_BYTES);
    let mut body = Vec::new();
    let mut buffer = vec![0u8; CHUNK];
    loop {
        check_cancelled(task)?;
        let mut available = 0u32;
        if unsafe { WinHttpQueryDataAvailable(request.0, &mut available) }.is_err() {
            return Err(last_error(&format!("reading {url}")));
        }
        if available == 0 {
            break;
        }
        let remaining = max_body_bytes.saturating_sub(body.len());
        if remaining == 0 {
            bail!("{url} response exceeded {max_body_bytes} bytes");
        }
        let wanted = available.min(CHUNK as u32).min(remaining as u32);
        let mut read = 0u32;
        if unsafe { WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), wanted, &mut read) }
            .is_err()
        {
            return Err(last_error(&format!("reading {url}")));
        }
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buffer[..read as usize]);
    }
    Ok(HttpResponse {
        status,
        body: String::from_utf8_lossy(&body).into_owned(),
        content_type,
    })
}

/// Issues an HTTP GET and streams the response body to `target`.
///
/// Returns the HTTP status code. Removes `target` if the request fails or the
/// status code is not 2xx.
pub(super) fn http_get_to_file(
    url: &str,
    target: &Path,
    options: &HttpOptions,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
    task: &Cancellation,
) -> Result<u32> {
    let outcome = fetch_to_file(url, target, options, on_progress, task);
    match &outcome {
        Ok(status) if (200..300).contains(status) => {}
        _ => {
            let _ = std::fs::remove_file(target);
        }
    }
    outcome
}

fn fetch_to_file(
    url: &str,
    target: &Path,
    options: &HttpOptions,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
    task: &Cancellation,
) -> Result<u32> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let (_session, _connection, request) = open_and_send_get(url, options)?;
    let status = query_u32(request.0, WINHTTP_QUERY_STATUS_CODE)?;
    if !(200..300).contains(&status) {
        return Ok(status);
    }
    let announced = query_u64(request.0, WINHTTP_QUERY_CONTENT_LENGTH)
        .ok()
        .filter(|length| *length > 0);
    if let (Some(max_bytes), Some(expected)) = (options.max_body_bytes, announced)
        && expected > max_bytes
    {
        bail!("{url} announced {expected} bytes, exceeding limit of {max_bytes} bytes");
    }
    let mut file = std::fs::File::create(target)
        .with_context(|| format!("cannot write {}", target.display()))?;
    let mut buffer = vec![0u8; CHUNK];
    let mut read_total = 0u64;
    loop {
        check_cancelled(task)?;
        let mut available = 0u32;
        if unsafe { WinHttpQueryDataAvailable(request.0, &mut available) }.is_err() {
            return Err(last_error(&format!("reading {url}")));
        }
        if available == 0 {
            break;
        }
        if let Some(max_bytes) = options.max_body_bytes
            && read_total >= max_bytes
        {
            bail!("{url} response exceeded {max_bytes} bytes");
        }
        let wanted = available.min(CHUNK as u32);
        let mut read = 0u32;
        if unsafe { WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), wanted, &mut read) }
            .is_err()
        {
            return Err(last_error(&format!("reading {url}")));
        }
        if read == 0 {
            break;
        }
        if let Some(max_bytes) = options.max_body_bytes
            && read_total.saturating_add(u64::from(read)) > max_bytes
        {
            bail!("{url} response exceeded {max_bytes} bytes");
        }
        let chunk = &buffer[..read as usize];
        file.write_all(chunk)
            .with_context(|| format!("cannot write {}", target.display()))?;
        read_total += u64::from(read);
        on_progress(read_total, announced);
    }
    file.flush()?;
    if let Some(announced) = announced
        && read_total != announced
    {
        bail!("{url} stopped after {read_total} of {announced} bytes");
    }
    Ok(status)
}

/// Dispatches a non-blocking, best-effort HTTP GET on a background thread.
///
/// Errors are silently discarded; designed for telemetry beacons and event
/// pings that must never stall or fail an install.
pub(super) fn http_fire_and_forget(url: String, timeout_ms: u32) {
    if endpoint(&url).is_err() {
        return;
    }
    let timeout_ms = timeout_ms.clamp(200, 10_000);
    IN_FLIGHT_HTTP.fetch_add(1, Ordering::AcqRel);
    let spawned = std::thread::Builder::new()
        .name("nano-http-ping".to_string())
        .spawn(move || {
            let options = HttpOptions {
                timeout_ms,
                connect_timeout_ms: Some(timeout_ms),
                receive_timeout_ms: Some(timeout_ms),
                headers: Vec::new(),
                follow_redirects: true,
                max_body_bytes: Some(64 * 1024),
            };
            let _ = http_get(&url, &options, &Cancellation::default());
            IN_FLIGHT_HTTP.fetch_sub(1, Ordering::AcqRel);
        });
    if spawned.is_err() {
        IN_FLIGHT_HTTP.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Waits briefly for any in-flight fire-and-forget requests to finish before
/// process exit, bounded by `max_wait` so a stalled network never delays exit.
pub(super) fn flush_background_http(max_wait: Duration) {
    if IN_FLIGHT_HTTP.load(Ordering::Acquire) == 0 {
        return;
    }
    let deadline = Instant::now() + max_wait;
    while IN_FLIGHT_HTTP.load(Ordering::Acquire) > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Computes a file digest using the named algorithm (`"sha256"` or `"md5"`),
/// returned in lower-case hexadecimal.
pub(super) fn hash_file(path: &Path, algorithm: &str) -> Result<String> {
    let alg = match algorithm.trim().to_ascii_lowercase().as_str() {
        "sha256" | "sha-256" => HashAlgorithm::Sha256,
        "md5" => HashAlgorithm::Md5,
        other => bail!("unsupported hash algorithm '{other}' (expected sha256 or md5)"),
    };
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("cannot read {} to compute {algorithm}", path.display()))?;
    let mut hasher = CryptoHash::new(alg)?;
    let mut buffer = vec![0u8; CHUNK];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)
            .with_context(|| format!("cannot read {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read])?;
    }
    Ok(hex_slice(&hasher.finish()?))
}

/// Verifies a file's embedded Authenticode signature via Windows `WinVerifyTrust`.
///
/// When `expected_subject` is `Some` and non-empty, also extracts the signer
/// certificate's simple display name and requires a case-insensitive substring
/// match.
pub(super) fn verify_authenticode_signature(
    path: &Path,
    expected_subject: Option<&str>,
) -> Result<bool> {
    if !path.is_file() {
        return Ok(false);
    }
    let wide_path = wide(&path.to_string_lossy());
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide_path.as_ptr()),
        hFile: HANDLE::default(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        pPolicyCallbackData: std::ptr::null_mut(),
        pSIPClientData: std::ptr::null_mut(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        hWVTStateData: HANDLE::default(),
        pwszURLReference: PWSTR::null(),
        dwProvFlags: WINTRUST_DATA_PROVIDER_FLAGS(0),
        dwUIContext: WINTRUST_DATA_UICONTEXT(0),
        pSignatureSettings: std::ptr::null_mut(),
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast(),
        )
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    let _ = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast(),
        )
    };
    if status != 0 {
        return Ok(false);
    }
    let Some(expected) = expected_subject.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(true);
    };
    let Some(signer) = signer_display_name(&wide_path)? else {
        return Ok(false);
    };
    Ok(signer
        .to_ascii_lowercase()
        .contains(&expected.to_ascii_lowercase()))
}

fn signer_display_name(wide_path: &[u16]) -> Result<Option<String>> {
    let mut store = HCERTSTORE::default();
    let mut msg: *mut core::ffi::c_void = std::ptr::null_mut();
    let queried = unsafe {
        CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            wide_path.as_ptr().cast(),
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            None,
            None,
            None,
            Some(&mut store),
            Some(&mut msg),
            None,
        )
    };
    if queried.is_err() {
        return Ok(None);
    }
    let result = (|| -> Result<Option<String>> {
        let mut signer_size = 0u32;
        unsafe {
            CryptMsgGetParam(msg, CMSG_SIGNER_INFO_PARAM, 0, None, &mut signer_size)?;
        }
        if signer_size == 0 {
            return Ok(None);
        }
        let mut signer_buf = vec![0u8; signer_size as usize];
        unsafe {
            CryptMsgGetParam(
                msg,
                CMSG_SIGNER_INFO_PARAM,
                0,
                Some(signer_buf.as_mut_ptr().cast()),
                &mut signer_size,
            )?;
        }
        if signer_buf.len() < std::mem::size_of::<CMSG_SIGNER_INFO>() {
            return Ok(None);
        }
        let signer_info = unsafe { &*(signer_buf.as_ptr().cast::<CMSG_SIGNER_INFO>()) };
        let mut cert_info: CERT_INFO = unsafe { std::mem::zeroed() };
        cert_info.Issuer = signer_info.Issuer;
        cert_info.SerialNumber = signer_info.SerialNumber;
        let cert_ctx = unsafe {
            CertFindCertificateInStore(
                store,
                X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
                0,
                CERT_FIND_SUBJECT_CERT,
                Some((&cert_info as *const CERT_INFO).cast()),
                None,
            )
        };
        if cert_ctx.is_null() {
            return Ok(None);
        }
        let needed =
            unsafe { CertGetNameStringW(cert_ctx, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, None) };
        let name = if needed > 1 {
            let mut buf = vec![0u16; needed as usize];
            let written = unsafe {
                CertGetNameStringW(
                    cert_ctx,
                    CERT_NAME_SIMPLE_DISPLAY_TYPE,
                    0,
                    None,
                    Some(&mut buf),
                )
            };
            if written > 1 {
                Some(String::from_utf16_lossy(&buf[..(written as usize - 1)]))
            } else {
                None
            }
        } else {
            None
        };
        unsafe {
            let _ = CertFreeCertificateContext(Some(cert_ctx));
        }
        Ok(name)
    })();
    unsafe {
        if !msg.is_null() {
            let _ = CryptMsgClose(Some(msg));
        }
        if !store.0.is_null() {
            let _ = CertCloseStore(Some(store), 0);
        }
    }
    result
}

/// Fills `buffer` with cryptographically strong random bytes from the Windows
/// cryptographic provider.
pub(super) fn random_bytes(buffer: &mut [u8]) -> Result<()> {
    let mut provider = 0usize;
    unsafe {
        CryptAcquireContextW(
            &mut provider,
            PCWSTR::null(),
            MS_ENH_RSA_AES_PROV,
            PROV_RSA_AES,
            CRYPT_VERIFYCONTEXT,
        )
    }
    .context("cannot acquire cryptographic provider for random bytes")?;
    let result = unsafe { CryptGenRandom(provider, buffer) }.context("CryptGenRandom failed");
    unsafe {
        let _ = CryptReleaseContext(provider, 0);
    }
    result
}

/// The SHA-256 of a file, in lower-case hexadecimal.
pub(super) fn sha256_file(path: &Path) -> Result<String> {
    hash_file(path, "sha256")
}

/// The SHA-256 of `bytes`, as the raw digest the bundle index stores.
///
/// The bundler hashes every entry it writes, so this is the one place a digest
/// is computed outside a stream.
pub(super) fn sha256_bytes(bytes: &[u8]) -> Result<[u8; 32]> {
    let mut hasher = Sha256::new()?;
    hasher.update(bytes)?;
    hasher.finish()
}

/// A digest as the lower-case hexadecimal a project writes in its configuration
/// and a message shows a user.
pub(super) fn hex_digest(digest: &[u8; 32]) -> String {
    hex_slice(digest)
}

fn hex_slice(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The SHA-256 of `bytes`, in lower-case hexadecimal.
#[cfg(test)]
pub(super) fn sha256_hex(bytes: &[u8]) -> Result<String> {
    Ok(hex_digest(&sha256_bytes(bytes)?))
}

fn open_and_send_get(url: &str, options: &HttpOptions) -> Result<(Handle, Handle, Handle)> {
    let endpoint = endpoint(url)?;
    let custom_ua = options
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
        .map(|(_, v)| v.as_str());
    let agent = wide(custom_ua.unwrap_or(USER_AGENT));
    let session = Handle::open(
        unsafe {
            WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        },
        "starting an HTTP session",
    )?;
    let timeout = i32::try_from(options.timeout_ms.max(100)).unwrap_or(30_000);
    let connect_timeout = options
        .connect_timeout_ms
        .and_then(|ms| i32::try_from(ms.max(100)).ok())
        .unwrap_or(timeout);
    let recv_timeout = options
        .receive_timeout_ms
        .and_then(|ms| i32::try_from(ms.max(100)).ok())
        .unwrap_or_else(|| timeout.saturating_mul(2).max(timeout));
    unsafe {
        WinHttpSetTimeouts(
            session.0,
            connect_timeout,
            connect_timeout,
            timeout,
            recv_timeout,
        )
    }
    .map_err(|_| last_error("configuring HTTP timeouts"))?;
    let host = wide(&endpoint.host);
    let connection = Handle::open(
        unsafe { WinHttpConnect(session.0, PCWSTR(host.as_ptr()), endpoint.port, 0) },
        &format!("connecting to {}", endpoint.host),
    )?;
    let verb = wide("GET");
    let object = wide(&endpoint.path);
    let secure = if endpoint.secure {
        WINHTTP_FLAG_SECURE.0
    } else {
        0
    };
    let request = Handle::open(
        unsafe {
            WinHttpOpenRequest(
                connection.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(object.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_OPEN_REQUEST_FLAGS(secure | WINHTTP_FLAG_REFRESH.0),
            )
        },
        &format!("preparing the request for {url}"),
    )?;
    let policy_val = if options.follow_redirects {
        WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP
    } else {
        WINHTTP_OPTION_REDIRECT_POLICY_NEVER
    };
    let policy = policy_val.to_ne_bytes();
    unsafe {
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy),
        )
    }
    .map_err(|_| last_error("setting the redirect policy"))?;
    if endpoint.secure {
        let modern: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        let modern_result = unsafe {
            WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                Some(&modern.to_ne_bytes()),
            )
        };
        if modern_result.is_err() {
            let tls12: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            unsafe {
                WinHttpSetOption(
                    Some(request.0),
                    WINHTTP_OPTION_SECURE_PROTOCOLS,
                    Some(&tls12.to_ne_bytes()),
                )
            }
            .map_err(|_| last_error("enabling TLS 1.2"))?;
        }
    }
    for (name, value) in &options.headers {
        if name.eq_ignore_ascii_case("user-agent") {
            continue;
        }
        let header_line = format!("{name}: {value}\r\n");
        let utf16: Vec<u16> = header_line.encode_utf16().collect();
        unsafe { WinHttpAddRequestHeaders(request.0, &utf16, WINHTTP_ADDREQ_FLAG_ADD) }
            .map_err(|_| last_error(&format!("adding header {name}")))?;
    }
    unsafe { WinHttpSendRequest(request.0, None, None, 0, 0, 0) }
        .map_err(|_| last_error(&format!("asking for {url}")))?;
    unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) }
        .map_err(|_| last_error(&format!("reading the answer from {url}")))?;
    Ok((session, connection, request))
}

fn fetch(
    url: &str,
    target: &Path,
    expected_sha256: Option<&str>,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
    task: &Cancellation,
) -> Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let (_session, _connection, request) = open_and_send_get(url, &HttpOptions::default())?;

    let status = query_u32(request.0, WINHTTP_QUERY_STATUS_CODE)?;
    if !(200..300).contains(&status) {
        bail!("{url} answered HTTP {status}");
    }
    let announced = query_u64(request.0, WINHTTP_QUERY_CONTENT_LENGTH)
        .ok()
        .filter(|length| *length > 0);

    let mut file = std::fs::File::create(target)
        .with_context(|| format!("cannot write {}", target.display()))?;
    let mut hasher = Sha256::new()?;
    let mut buffer = vec![0u8; CHUNK];
    let mut read_total = 0u64;
    loop {
        check_cancelled(task)?;
        let mut available = 0u32;
        if unsafe { WinHttpQueryDataAvailable(request.0, &mut available) }.is_err() {
            return Err(last_error(&format!("reading {url}")));
        }
        if available == 0 {
            break;
        }
        let wanted = available.min(CHUNK as u32);
        let mut read = 0u32;
        if unsafe { WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), wanted, &mut read) }
            .is_err()
        {
            return Err(last_error(&format!("reading {url}")));
        }
        if read == 0 {
            break;
        }
        let chunk = &buffer[..read as usize];
        file.write_all(chunk)
            .with_context(|| format!("cannot write {}", target.display()))?;
        hasher.update(chunk)?;
        read_total += u64::from(read);
        on_progress(read_total, announced);
    }
    file.flush()?;
    drop(file);
    if let Some(announced) = announced
        && read_total != announced
    {
        bail!("{url} stopped after {read_total} of {announced} bytes");
    }
    let digest = hex_digest(&hasher.finish()?);
    if let Some(expected) = expected_sha256
        && !expected.trim().eq_ignore_ascii_case(&digest)
    {
        bail!("{url} arrived as sha256 {digest}, but the project expects {expected}");
    }
    Ok(())
}

/// A URL split into the parts a WinHTTP request asks for.
struct Endpoint {
    secure: bool,
    host: String,
    port: u16,
    path: String,
}

fn endpoint(url: &str) -> Result<Endpoint> {
    if url.contains('#') {
        bail!("{url} carries a fragment, which a download URL cannot send");
    }
    let (secure, rest) = match url.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => (true, rest),
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => (false, rest),
        Some((scheme, _)) => bail!("{url} uses {scheme}, and a download can only be http or https"),
        None => bail!("{url} is not a URL"),
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(index) if rest.as_bytes()[index] == b'/' => {
            (&rest[..index], rest[index..].to_string())
        }
        Some(index) => (&rest[..index], format!("/{}", &rest[index..])),
        None => (rest, "/".to_string()),
    };
    let default_port = if secure { 443 } else { 80 };
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, remainder)) = after_open.split_once(']') else {
            bail!("{url} has an unclosed IPv6 address");
        };
        let port = if remainder.is_empty() {
            default_port
        } else if let Some(port_text) = remainder.strip_prefix(':') {
            port_text
                .parse::<u16>()
                .with_context(|| format!("{url} does not carry a port number"))?
        } else {
            bail!("{url} carries unexpected text after its IPv6 address");
        };
        (ipv6, port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (
                host,
                port.parse::<u16>()
                    .with_context(|| format!("{url} does not carry a port number"))?,
            ),
            None => (authority, default_port),
        }
    };
    if host.is_empty() || host.contains('@') || host.chars().any(char::is_whitespace) {
        bail!("{url} names no valid host");
    }
    Ok(Endpoint {
        secure,
        host: host.to_string(),
        port,
        path,
    })
}

/// An open WinHTTP handle, closed however the request ends.
struct Handle(*mut core::ffi::c_void);

impl Handle {
    fn open(handle: *mut core::ffi::c_void, what: &str) -> Result<Self> {
        if handle.is_null() {
            return Err(last_error(what));
        }
        Ok(Self(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// The last WinHTTP error, named with what was being attempted.
fn last_error(what: &str) -> anyhow::Error {
    let code = unsafe { GetLastError() };
    anyhow::anyhow!("{what} failed (WinHTTP error {})", code.0)
}

/// Reads a numeric response header, which is how the HTTP status code comes
/// back.
fn query_u32(request: *mut core::ffi::c_void, header: u32) -> Result<u32> {
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            header | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut value as *mut u32 as *mut core::ffi::c_void),
            &mut size,
            std::ptr::null_mut(),
        )?;
    }
    Ok(value)
}

/// Reads a 64-bit numeric response header as text so values over 4 GiB (such
/// as large `Content-Length` responses) do not overflow `u32` and still work
/// on Windows 7.
fn query_u64(request: *mut core::ffi::c_void, header: u32) -> Result<u64> {
    let mut buffer = [0u16; 32];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            header,
            PCWSTR::null(),
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
            std::ptr::null_mut(),
        )?;
    }
    let units = ((size as usize) / std::mem::size_of::<u16>()).min(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..units]);
    text.trim()
        .parse::<u64>()
        .with_context(|| format!("HTTP header is not an unsigned 64-bit integer: {text}"))
}

/// Reads a textual response header (such as `Content-Type`).
fn query_string(request: *mut core::ffi::c_void, header: u32) -> Result<String> {
    let mut buffer = [0u16; 256];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            header,
            PCWSTR::null(),
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
            std::ptr::null_mut(),
        )?;
    }
    let units = ((size as usize) / std::mem::size_of::<u16>()).min(buffer.len());
    Ok(String::from_utf16_lossy(&buffer[..units])
        .trim()
        .to_string())
}

#[derive(Clone, Copy)]
enum HashAlgorithm {
    Sha256,
    Md5,
}

impl HashAlgorithm {
    fn alg_id(self) -> ALG_ID {
        match self {
            Self::Sha256 => CALG_SHA_256,
            Self::Md5 => CALG_MD5,
        }
    }

    fn digest_len(self) -> usize {
        match self {
            Self::Sha256 => 32,
            Self::Md5 => 16,
        }
    }
}

struct CryptoHash {
    provider: usize,
    hash: usize,
    algorithm: HashAlgorithm,
}

impl CryptoHash {
    fn new(algorithm: HashAlgorithm) -> Result<Self> {
        let mut provider = 0usize;
        unsafe {
            CryptAcquireContextW(
                &mut provider,
                PCWSTR::null(),
                MS_ENH_RSA_AES_PROV,
                PROV_RSA_AES,
                CRYPT_VERIFYCONTEXT,
            )
        }
        .context("the machine has no cryptographic hash provider")?;
        let mut hash = 0usize;
        match unsafe { CryptCreateHash(provider, algorithm.alg_id(), 0, 0, &mut hash) } {
            Ok(()) => Ok(Self {
                provider,
                hash,
                algorithm,
            }),
            Err(error) => {
                unsafe {
                    let _ = CryptReleaseContext(provider, 0);
                }
                Err(error).context("cannot start cryptographic hash")
            }
        }
    }

    fn update(&mut self, data: &[u8]) -> Result<()> {
        unsafe { CryptHashData(self.hash, data, 0) }.context("cannot hash the bytes")
    }

    fn finish(self) -> Result<Vec<u8>> {
        let expected = self.algorithm.digest_len();
        let mut digest = vec![0u8; expected];
        let mut length = expected as u32;
        let result = unsafe {
            CryptGetHashParam(
                self.hash,
                HP_HASHVAL.0,
                Some(digest.as_mut_ptr()),
                &mut length,
                0,
            )
        };
        if let Err(error) = result {
            return Err(error).context("cannot finish cryptographic hash");
        }
        if length as usize != expected {
            bail!("the machine's provider returned a {length}-byte digest (expected {expected})");
        }
        Ok(digest)
    }
}

impl Drop for CryptoHash {
    fn drop(&mut self) {
        unsafe {
            let _ = CryptDestroyHash(self.hash);
            let _ = CryptReleaseContext(self.provider, 0);
        }
    }
}

/// A running SHA-256, backed by the machine's own cryptographic provider.
///
/// A bundle entry is hashed while it is streamed out of the setup, so the
/// hasher is shared with the bundler rather than kept to this module.
pub(super) struct Sha256 {
    inner: CryptoHash,
}

impl Sha256 {
    pub(super) fn new() -> Result<Self> {
        Ok(Self {
            inner: CryptoHash::new(HashAlgorithm::Sha256)?,
        })
    }

    pub(super) fn update(&mut self, data: &[u8]) -> Result<()> {
        self.inner.update(data)
    }

    pub(super) fn finish(self) -> Result<[u8; 32]> {
        let bytes = self.inner.finish()?;
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_url_into_what_a_request_asks_for() {
        let plain = endpoint("http://example.test/releases/app.zip").expect("a URL");
        assert!(!plain.secure);
        assert_eq!(plain.host, "example.test");
        assert_eq!(plain.port, 80);
        assert_eq!(plain.path, "/releases/app.zip");

        let secure = endpoint("https://example.test").expect("a URL");
        assert!(secure.secure);
        assert_eq!(secure.port, 443);
        assert_eq!(secure.path, "/");

        let stated = endpoint("https://example.test:8443/a/b?c=d").expect("a URL");
        assert_eq!(stated.port, 8443);
        assert_eq!(stated.path, "/a/b?c=d");

        // The scheme is matched however it is written, because a project's
        // configuration is hand-written text.
        assert!(endpoint("HTTPS://example.test/x").expect("a URL").secure);

        let ipv6 = endpoint("https://[::1]:8443/pkg.exe").expect("an IPv6 URL");
        assert!(ipv6.secure);
        assert_eq!(ipv6.host, "::1");
        assert_eq!(ipv6.port, 8443);
        assert_eq!(ipv6.path, "/pkg.exe");

        let query_only = endpoint("https://example.test?v=1").expect("a query URL");
        assert_eq!(query_only.host, "example.test");
        assert_eq!(query_only.path, "/?v=1");
    }

    #[test]
    fn refuses_a_url_it_cannot_fetch() {
        for url in [
            "ftp://example.test/app.zip",
            "example.test/app.zip",
            "https:///app.zip",
            "https://example.test:not-a-port/app.zip",
            "https://[::1/app.zip",
            "https://example.test/app.zip#section",
            "https://user:pass@example.test/app.zip",
        ] {
            assert!(endpoint(url).is_err(), "{url} should be refused");
        }
    }

    #[test]
    fn hashes_to_the_published_digest() -> Result<()> {
        // The classic check value: a hasher that returns what the caller wants
        // to hear would pass anything, so the digest of a known answer is what
        // says otherwise.
        assert_eq!(
            sha256_hex(b"abc")?,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"")?,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        Ok(())
    }

    #[test]
    fn hashes_a_file_the_way_it_hashes_the_bytes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("payload.bin");
        // Larger than one read, so the stream is followed across chunks.
        let contents: Vec<u8> = (0..200_000u32).map(|index| index as u8).collect();
        std::fs::write(&path, &contents)?;
        assert_eq!(sha256_file(&path)?, sha256_hex(&contents)?);
        Ok(())
    }

    #[test]
    fn hashes_files_with_md5_and_sha256() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("sample.txt");
        std::fs::write(&path, b"abc")?;
        assert_eq!(hash_file(&path, "md5")?, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hash_file(&path, "SHA-256")?,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(hash_file(&path, "crc32").is_err());
        Ok(())
    }

    #[test]
    fn http_get_fetches_headers_body_and_non_2xx_status() -> Result<()> {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req = [0u8; 4096];
                let read = stream.read(&mut req).unwrap_or(0);
                let text = String::from_utf8_lossy(&req[..read]);
                if text.starts_with("GET /ok ") {
                    let has_header = text.to_ascii_lowercase().contains("x-probe: nano-check");
                    let body = if has_header {
                        "{\"ok\":true}"
                    } else {
                        "{\"ok\":false}"
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                } else {
                    let body = "missing";
                    let response = format!(
                        "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                }
            }
        });

        let options = HttpOptions {
            timeout_ms: 5_000,
            headers: vec![("X-Probe".to_string(), "nano-check".to_string())],
            ..HttpOptions::default()
        };
        let ok = http_get(
            &format!("http://{addr}/ok"),
            &options,
            &Cancellation::default(),
        )?;
        assert_eq!(ok.status, 200);
        assert_eq!(ok.body, "{\"ok\":true}");
        assert!(ok.content_type.contains("application/json"));

        let missing = http_get(
            &format!("http://{addr}/missing"),
            &HttpOptions::default(),
            &Cancellation::default(),
        )?;
        assert_eq!(missing.status, 404);
        assert_eq!(missing.body, "missing");

        let _ = server.join();
        Ok(())
    }

    #[test]
    fn http_get_to_file_enforces_max_body_bytes() -> Result<()> {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body = "0123456789abcdef0123456789abcdef";
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });

        let dir = tempfile::tempdir()?;
        let target = dir.path().join("capped.bin");
        let options = HttpOptions {
            timeout_ms: 5_000,
            max_body_bytes: Some(16),
            ..HttpOptions::default()
        };
        let err = http_get_to_file(
            &format!("http://{addr}/big"),
            &target,
            &options,
            &mut |_, _| {},
            &Cancellation::default(),
        )
        .expect_err("response exceeding max_body_bytes must fail");
        assert!(
            err.to_string().contains("exceeding") || err.to_string().contains("exceeded"),
            "unexpected error: {err:#}"
        );
        assert!(!target.exists());

        let _ = server.join();
        Ok(())
    }

    #[test]
    fn verify_signature_rejects_unsigned_file() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("unsigned.bin");
        std::fs::write(&path, b"not a signed PE binary")?;
        assert!(!verify_authenticode_signature(&path, None)?);
        assert!(!verify_authenticode_signature(&path, Some("Example"))?);
        Ok(())
    }
}
