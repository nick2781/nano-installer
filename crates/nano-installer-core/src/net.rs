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

use anyhow::{bail, Context, Result};
use std::io::Write;
use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::GetLastError;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_REFRESH,
    WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WINHTTP_OPTION_SECURE_PROTOCOLS,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows::Win32::Security::Cryptography::{
    CryptAcquireContextW, CryptCreateHash, CryptDestroyHash, CryptGetHashParam, CryptHashData,
    CryptReleaseContext, CALG_SHA_256, CRYPT_VERIFYCONTEXT, HP_HASHVAL, MS_ENH_RSA_AES_PROV,
    PROV_RSA_AES,
};

use crate::install::{check_cancelled, wide, Cancellation};

/// What every request says it comes from, so a server's logs name the product
/// rather than an anonymous client.
const USER_AGENT: &str = concat!("nano-installer/", env!("CARGO_PKG_VERSION"));

/// How much of a response is read at a time.
const CHUNK: usize = 64 * 1024;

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

/// The SHA-256 of a file, in lower-case hexadecimal.
pub(super) fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("cannot read {} to check its SHA-256", path.display()))?;
    let mut hasher = Sha256::new()?;
    let mut buffer = vec![0u8; CHUNK];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)
            .with_context(|| format!("cannot read {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read])?;
    }
    Ok(hex_digest(&hasher.finish()?))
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
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The SHA-256 of `bytes`, in lower-case hexadecimal.
#[cfg(test)]
pub(super) fn sha256_hex(bytes: &[u8]) -> Result<String> {
    Ok(hex_digest(&sha256_bytes(bytes)?))
}

fn fetch(
    url: &str,
    target: &Path,
    expected_sha256: Option<&str>,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
    task: &Cancellation,
) -> Result<()> {
    let endpoint = endpoint(url)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let agent = wide(USER_AGENT);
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
    // Bound synchronous WinHTTP operations so a stalled peer cannot hang the
    // installer indefinitely and cancellation checkpoints stay reachable.
    unsafe { WinHttpSetTimeouts(session.0, 30_000, 30_000, 30_000, 60_000) }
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
    // A release is normally announced behind a redirect, so the request follows
    // one rather than reporting the server that answered first, while refusing
    // HTTPS-to-HTTP downgrades.
    let policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP.to_ne_bytes();
    unsafe {
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy),
        )
    }
    .map_err(|_| last_error("setting the redirect policy"))?;
    if endpoint.secure {
        // WinHTTP's own default on older systems can leave out TLS 1.2, while
        // Windows 7 rejects the TLS 1.3 flag. Prefer TLS 1.2+1.3 and fall back
        // to TLS 1.2 when the host OS does not recognize TLS 1.3.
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
    unsafe { WinHttpSendRequest(request.0, None, None, 0, 0, 0) }
        .map_err(|_| last_error(&format!("asking for {url}")))?;
    unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) }
        .map_err(|_| last_error(&format!("reading the answer from {url}")))?;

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
    if let Some(announced) = announced {
        if read_total != announced {
            bail!("{url} stopped after {read_total} of {announced} bytes");
        }
    }
    let digest = hex_digest(&hasher.finish()?);
    if let Some(expected) = expected_sha256 {
        if !expected.trim().eq_ignore_ascii_case(&digest) {
            bail!("{url} arrived as sha256 {digest}, but the project expects {expected}");
        }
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

/// A running SHA-256, backed by the machine's own cryptographic provider.
///
/// A bundle entry is hashed while it is streamed out of the setup, so the
/// hasher is shared with the bundler rather than kept to this module.
pub(super) struct Sha256 {
    provider: usize,
    hash: usize,
}

impl Sha256 {
    pub(super) fn new() -> Result<Self> {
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
        .context("the machine has no SHA-256 provider")?;
        let mut hash = 0usize;
        match unsafe { CryptCreateHash(provider, CALG_SHA_256, 0, 0, &mut hash) } {
            Ok(()) => Ok(Self { provider, hash }),
            Err(error) => {
                unsafe {
                    let _ = CryptReleaseContext(provider, 0);
                }
                Err(error).context("cannot start a SHA-256")
            }
        }
    }

    pub(super) fn update(&mut self, data: &[u8]) -> Result<()> {
        unsafe { CryptHashData(self.hash, data, 0) }.context("cannot hash the bytes")
    }

    pub(super) fn finish(self) -> Result<[u8; 32]> {
        let mut digest = [0u8; 32];
        let mut length = digest.len() as u32;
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
            return Err(error).context("cannot finish the SHA-256");
        }
        if length as usize != digest.len() {
            bail!("the machine's provider returned a {length}-byte SHA-256");
        }
        Ok(digest)
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        unsafe {
            let _ = CryptDestroyHash(self.hash);
            let _ = CryptReleaseContext(self.provider, 0);
        }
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
}
