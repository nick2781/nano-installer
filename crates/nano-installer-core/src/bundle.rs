//! Binary resource bundle reader and footer scanner.
//!
//! A built setup or uninstaller appends a versioned, SHA-256-verified resource
//! bundle behind the executable image. On startup the runtime scans backwards
//! for the footer marker (allowing Authenticode certificate tables appended
//! after the bundle), reads the entry table without loading the payload, and
//! verifies every entry's SHA-256 digest on read or stream.

use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::net;

pub(crate) const BUNDLE_MAGIC: &[u8; 8] = b"NATVRS01";
pub(crate) const FOOTER_MAGIC: &[u8; 8] = b"NATVEND1";
/// Magic header identifying a self-patching bundle entry that reconstructs an
/// embedded executable (such as `uninst.exe`) by copying matching immutable
/// sections from the enclosing setup executable.
pub(crate) const SELF_PATCH_MAGIC: &[u8; 8] = b"NVPATCH1";
/// Bundle entry naming the execution mode for dual-mode stubs.
pub(crate) const RUNTIME_MODE_ENTRY: &str = "runtime/mode";
/// Value stored in `RUNTIME_MODE_ENTRY` when a stub runs as an uninstaller.
pub(crate) const RUNTIME_MODE_UNINSTALL: &[u8] = b"uninstall";
const SELF_PATCH_OP_COPY: u8 = 1;
const SELF_PATCH_OP_LITERAL: u8 = 2;
/// Skip the first 4 KiB PE header page when referencing host bytes so
/// post-build Authenticode signing of `Setup.exe` (which mutates PE CheckSum
/// and the Security DataDirectory) never invalidates copied section blocks.
#[cfg(any(feature = "builder", test))]
const SELF_PATCH_HEADER_SKIP: usize = 4096;
#[cfg(any(feature = "builder", test))]
const SELF_PATCH_BLOCK: usize = 512;
const SELF_PATCH_MAX_TARGET: u64 = 256 * 1024 * 1024;
/// Version 2 carries a SHA-256 beside every entry, so a setup whose bundle was
/// damaged after the build refuses the damaged entry instead of deploying it.
/// Version 1 entries have no digest and are refused as unsupported.
pub(crate) const BUNDLE_VERSION: u16 = 2;
/// Length of the digest an index entry records for its bytes.
pub(crate) const BUNDLE_DIGEST: usize = 32;

/// A file stored in the bundle appended to a setup or uninstaller executable.
///
/// Only the offset, length, and digest are kept; contents are read from the
/// executable on demand so a large payload never lands in the process address
/// space, and every read is checked against the digest the build recorded.
pub(crate) struct BundleEntry {
    offset: u64,
    size: u64,
    digest: [u8; BUNDLE_DIGEST],
}

/// Index of the bundle appended to an executable.
pub(crate) struct BundleIndex {
    pub(crate) exe: PathBuf,
    pub(crate) files: HashMap<String, BundleEntry>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl BundleIndex {
    /// Reads the bundle index from `exe`. Returns `None` when the executable
    /// carries no bundle footer.
    pub(crate) fn read(exe: &Path) -> Result<Option<Self>> {
        let mut file = std::fs::File::open(exe)
            .with_context(|| format!("failed to open {}", exe.display()))?;
        let length = file.metadata()?.len();
        let Some((start, size)) = read_bundle_footer(&mut file, length)? else {
            return Ok(None);
        };
        let files = parse_bundle_index(&mut file, start, size)?;
        Ok(Some(Self {
            exe: exe.to_path_buf(),
            files,
        }))
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.files.contains_key(name)
    }

    /// A bundle with nothing in it, for a caller that never reads a file from
    /// it: the page hook decides where the wizard goes, and the primitives that
    /// would read the bundle are not registered against it.
    pub(crate) fn empty() -> Self {
        Self {
            exe: PathBuf::new(),
            files: HashMap::new(),
        }
    }

    pub(crate) fn read_file(&self, name: &str) -> Result<Vec<u8>> {
        let entry = self.entry(name)?;
        let mut file = std::fs::File::open(&self.exe)?;
        file.seek(SeekFrom::Start(entry.offset))?;
        let mut contents = vec![0u8; entry.size as usize];
        file.read_exact(&mut contents)?;
        check_entry_digest(name, &entry.digest, &net::sha256_bytes(&contents)?)?;
        if contents.starts_with(SELF_PATCH_MAGIC) {
            return decode_self_patch(&self.exe, &contents);
        }
        Ok(contents)
    }

    /// The index entry for `name`.
    pub(crate) fn entry(&self, name: &str) -> Result<&BundleEntry> {
        self.files
            .get(name)
            .with_context(|| format!("missing from native bundle: {name}"))
    }

    /// Every entry stored under `directory`, in path order.
    ///
    /// A project ships its tools as a tree rather than a list, so a script gets
    /// them the same way: it names the directory once instead of every file
    /// inside it, which would break the moment the tools change.
    pub(crate) fn read_directory(&self, directory: &str) -> Result<Vec<(String, Vec<u8>)>> {
        let prefix = format!("{}/", directory.trim_end_matches(['/', '\\']));
        let mut names: Vec<&String> = self
            .files
            .keys()
            .filter(|name| name.starts_with(&prefix))
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|name| Ok((name.clone(), self.read_file(name)?)))
            .collect()
    }

    /// Streams one bundle entry to `destination`, checking its digest.
    ///
    /// A payload is far larger than the address space this runs in, so the
    /// digest is taken while the bytes go past rather than over a buffer that
    /// holds them all. A copy that does not check out is removed: the step that
    /// would have unpacked it must not be able to run against damaged bytes.
    pub(crate) fn copy_file_to(&self, name: &str, destination: &Path) -> Result<u64> {
        let outcome = self.stream_file_to(name, destination);
        if outcome.is_err() {
            let _ = std::fs::remove_file(destination);
        }
        outcome
    }

    fn stream_file_to(&self, name: &str, destination: &Path) -> Result<u64> {
        let entry = self.entry(name)?;
        let mut source = std::fs::File::open(&self.exe)?;
        source.seek(SeekFrom::Start(entry.offset))?;
        let mut target = std::fs::File::create(destination)
            .with_context(|| format!("failed to create {}", destination.display()))?;
        let mut hasher = net::Sha256::new()?;
        let mut buffer = vec![0u8; 1024 * 1024];
        let mut remaining = entry.size;
        while remaining > 0 {
            let chunk = remaining.min(buffer.len() as u64) as usize;
            source.read_exact(&mut buffer[..chunk])?;
            hasher.update(&buffer[..chunk])?;
            target.write_all(&buffer[..chunk])?;
            remaining -= chunk as u64;
        }
        target.flush()?;
        drop(target);
        check_entry_digest(name, &entry.digest, &hasher.finish()?)?;
        Ok(entry.size)
    }

    /// Parses `installer_config.json` from the bundle.
    pub(crate) fn read_config(&self) -> Result<serde_json::Value> {
        serde_json::from_slice(&self.read_file("installer_config.json")?)
            .context("invalid installer configuration")
    }
    /// Reads only the configuration, layout, asset, and locale entries that the
    /// runtime UI needs, leaving the payload on disk.
    #[cfg_attr(not(feature = "gpui-ui"), allow(dead_code))]
    pub(crate) fn read_ui_files(&self) -> Result<HashMap<String, Vec<u8>>> {
        let config: serde_json::Value =
            serde_json::from_slice(&self.read_file("installer_config.json")?)
                .context("invalid installer configuration")?;
        let prefixes = [
            config["resources"]["layouts_dir"]
                .as_str()
                .unwrap_or("layouts"),
            config["resources"]["assets_dir"]
                .as_str()
                .unwrap_or("assets"),
            config["resources"]["locales_dir"]
                .as_str()
                .unwrap_or("locales"),
        ]
        .map(|directory| format!("{}/", directory.trim_end_matches(['/', '\\'])));
        let mut files = HashMap::new();
        files.insert(
            "installer_config.json".to_string(),
            self.read_file("installer_config.json")?,
        );
        for name in self.files.keys() {
            if name == "installer_config.json" {
                continue;
            }
            if prefixes.iter().any(|prefix| name.starts_with(prefix)) {
                files.insert(name.clone(), self.read_file(name)?);
            }
        }
        Ok(files)
    }
}

/// How far back from the end of the file the bundle footer is looked for.
///
/// The build writes the footer last, but it is not the last thing in a setup
/// that has been signed: Authenticode appends its certificate table behind the
/// whole file, a few kilobytes of signature and timestamp. Nothing else follows
/// a build, so this window covers a signature with room to spare.
const FOOTER_SEARCH_WINDOW: u64 = 1 << 20;

/// The offset and length of the appended bundle, read from the footer that ends
/// it. Returns `None` when the file carries no footer.
fn read_bundle_footer(file: &mut std::fs::File, length: u64) -> Result<Option<(u64, u64)>> {
    let window = length.min(FOOTER_SEARCH_WINDOW);
    if window < 16 {
        return Ok(None);
    }
    let window_start = length - window;
    let mut tail = vec![0u8; window as usize];
    file.seek(SeekFrom::Start(window_start))?;
    file.read_exact(&mut tail)?;
    // Backwards, because the footer that describes this bundle is the last one
    // in the file, whatever an integrator has appended behind it. If trailing
    // bytes happen to contain `NATVEND1` without pointing to a valid
    // `BUNDLE_MAGIC` header, keep scanning backwards before reporting failure.
    let mut saw_invalid_footer = false;
    let mut magic = [0u8; 8];
    for magic_at in (8..=tail.len() - 8).rev() {
        if &tail[magic_at..magic_at + 8] != FOOTER_MAGIC {
            continue;
        }
        let size = u64::from_le_bytes(tail[magic_at - 8..magic_at].try_into()?);
        // checked arithmetic: a corrupt footer can carry a size that runs past
        // the start of the file.
        let Some(start) = (window_start + magic_at as u64 - 8).checked_sub(size) else {
            saw_invalid_footer = true;
            continue;
        };
        if size >= BUNDLE_MAGIC.len() as u64
            && file.seek(SeekFrom::Start(start)).is_ok()
            && file.read_exact(&mut magic).is_ok()
            && &magic == BUNDLE_MAGIC
        {
            return Ok(Some((start, size)));
        }
        saw_invalid_footer = true;
    }
    if saw_invalid_footer {
        bail!("invalid native bundle size");
    }
    Ok(None)
}

/// Reads the bundle directory without loading any file contents.
fn parse_bundle_index(
    file: &mut std::fs::File,
    start: u64,
    size: u64,
) -> Result<HashMap<String, BundleEntry>> {
    let end = start
        .checked_add(size)
        .context("invalid native bundle size")?;
    let mut header = [0u8; 14];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut header)?;
    if &header[..8] != BUNDLE_MAGIC {
        bail!("invalid native bundle magic");
    }
    let version = u16::from_le_bytes(header[8..10].try_into()?);
    if version != BUNDLE_VERSION {
        bail!(
            "this setup carries native bundle version {version}, and this runtime understands \
             version {BUNDLE_VERSION}; setup and runtime must come from the same build"
        );
    }
    let count = u32::from_le_bytes(header[10..14].try_into()?);
    let mut cursor = start + 14;
    let mut files = HashMap::with_capacity(count as usize);
    for _ in 0..count {
        let mut length = [0u8; 2];
        file.seek(SeekFrom::Start(cursor))?;
        file.read_exact(&mut length)?;
        let name_length = u16::from_le_bytes(length) as u64;
        cursor += 2;
        let mut name = vec![0u8; name_length as usize];
        file.seek(SeekFrom::Start(cursor))?;
        file.read_exact(&mut name)?;
        cursor += name_length;
        let mut length = [0u8; 8];
        file.seek(SeekFrom::Start(cursor))?;
        file.read_exact(&mut length)?;
        let entry_size = u64::from_le_bytes(length);
        cursor += 8;
        let mut digest = [0u8; BUNDLE_DIGEST];
        file.seek(SeekFrom::Start(cursor))?;
        file.read_exact(&mut digest)?;
        cursor += BUNDLE_DIGEST as u64;
        let offset = cursor;
        cursor = cursor
            .checked_add(entry_size)
            .context("native bundle entry size overflow")?;
        if cursor > end {
            bail!("native bundle entry exceeds the bundle boundary");
        }
        files.insert(
            String::from_utf8(name)?,
            BundleEntry {
                offset,
                size: entry_size,
                digest,
            },
        );
    }
    Ok(files)
}

/// Refuses bytes that are not the ones the build recorded for `name`.
///
/// A bundle travels inside the setup, so damage to it is damage to the product:
/// naming the entry and both digests says which file arrived wrong, which a
/// failed extraction of anonymous bytes does not.
fn check_entry_digest(
    name: &str,
    expected: &[u8; BUNDLE_DIGEST],
    actual: &[u8; BUNDLE_DIGEST],
) -> Result<()> {
    if expected == actual {
        return Ok(());
    }
    bail!(
        "{name} is damaged: this setup records {}, the bytes inside it hash to {}; \
         copy the setup again or download it once more",
        net::hex_digest(expected),
        net::hex_digest(actual)
    );
}

/// In-memory bundle parser used by tests to inspect a freshly packed bundle.
#[cfg(test)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_bundle(data: &[u8]) -> Result<HashMap<String, Vec<u8>>> {
    let mut cursor = std::io::Cursor::new(data);
    let mut magic = [0u8; 8];
    cursor.read_exact(&mut magic)?;
    if &magic != BUNDLE_MAGIC {
        bail!("invalid native bundle magic");
    }
    let mut version = [0u8; 2];
    cursor.read_exact(&mut version)?;
    if u16::from_le_bytes(version) != BUNDLE_VERSION {
        bail!("unsupported native bundle version");
    }
    let mut count = [0u8; 4];
    cursor.read_exact(&mut count)?;
    let count = u32::from_le_bytes(count);
    let mut files = HashMap::with_capacity(count as usize);
    for _ in 0..count {
        let mut length = [0u8; 2];
        cursor.read_exact(&mut length)?;
        let mut name = vec![0u8; u16::from_le_bytes(length) as usize];
        cursor.read_exact(&mut name)?;
        let mut length = [0u8; 8];
        cursor.read_exact(&mut length)?;
        let mut digest = [0u8; BUNDLE_DIGEST];
        cursor.read_exact(&mut digest)?;
        let mut contents = vec![0u8; u64::from_le_bytes(length) as usize];
        cursor.read_exact(&mut contents)?;
        let name = String::from_utf8(name)?;
        // The same check the runtime makes, so a test that reads a packed
        // bundle back also says the digests in it are the right ones.
        check_entry_digest(&name, &digest, &net::sha256_bytes(&contents)?)?;
        files.insert(name, contents);
    }
    Ok(files)
}

#[cfg(any(feature = "builder", test))]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Encodes `target` (typically a finalized `uninst.exe`) as a compact
/// `NVPATCH1` self-patch referencing immutable PE sections (`4096..`) of
/// `host_pe` (`Setup.exe` prior to bundle append).
///
/// Falls back to returning `target` verbatim when the host is too small or the
/// encoded patch would not save space.
#[cfg(any(feature = "builder", test))]
pub(crate) fn encode_self_patch(host_pe: &[u8], target: &[u8]) -> Result<Vec<u8>> {
    if host_pe.len() < SELF_PATCH_HEADER_SKIP + SELF_PATCH_BLOCK || target.is_empty() {
        return Ok(target.to_vec());
    }

    let mut block_index: HashMap<u64, usize> =
        HashMap::with_capacity((host_pe.len() - SELF_PATCH_HEADER_SKIP) / SELF_PATCH_BLOCK);
    let mut offset = SELF_PATCH_HEADER_SKIP;
    while offset + SELF_PATCH_BLOCK <= host_pe.len() {
        let hash = fnv1a_64(&host_pe[offset..offset + SELF_PATCH_BLOCK]);
        block_index.entry(hash).or_insert(offset);
        offset += SELF_PATCH_BLOCK;
    }

    enum PatchOp {
        Copy { host_offset: u64, len: u64 },
        Literal(usize, usize),
    }

    let mut ops: Vec<PatchOp> = Vec::new();
    let mut literal_start: Option<usize> = None;
    let mut pos = 0usize;

    while pos < target.len() {
        let matched = if pos + SELF_PATCH_BLOCK <= target.len() {
            let hash = fnv1a_64(&target[pos..pos + SELF_PATCH_BLOCK]);
            block_index.get(&hash).copied().and_then(|host_off| {
                if host_pe[host_off..host_off + SELF_PATCH_BLOCK]
                    == target[pos..pos + SELF_PATCH_BLOCK]
                {
                    let mut len = SELF_PATCH_BLOCK;
                    while pos + len < target.len()
                        && host_off + len < host_pe.len()
                        && host_pe[host_off + len] == target[pos + len]
                    {
                        len += 1;
                    }
                    Some((host_off, len))
                } else {
                    None
                }
            })
        } else {
            None
        };

        if let Some((host_off, len)) = matched {
            if let Some(start) = literal_start.take() {
                ops.push(PatchOp::Literal(start, pos));
            }
            match ops.last_mut() {
                Some(PatchOp::Copy {
                    host_offset: prev_off,
                    len: prev_len,
                }) if *prev_off + *prev_len == host_off as u64 => {
                    *prev_len += len as u64;
                }
                _ => ops.push(PatchOp::Copy {
                    host_offset: host_off as u64,
                    len: len as u64,
                }),
            }
            pos += len;
        } else {
            literal_start.get_or_insert(pos);
            let rem = SELF_PATCH_BLOCK - (pos % SELF_PATCH_BLOCK);
            pos += rem.min(target.len() - pos);
        }
    }
    if let Some(start) = literal_start.take() {
        ops.push(PatchOp::Literal(start, target.len()));
    }

    let target_digest = net::sha256_bytes(target)?;
    let mut out = Vec::with_capacity(48 + ops.len() * 17);
    out.extend_from_slice(SELF_PATCH_MAGIC);
    out.extend_from_slice(&(target.len() as u64).to_le_bytes());
    out.extend_from_slice(&target_digest);
    for op in ops {
        match op {
            PatchOp::Copy { host_offset, len } => {
                out.push(SELF_PATCH_OP_COPY);
                out.extend_from_slice(&host_offset.to_le_bytes());
                out.extend_from_slice(&len.to_le_bytes());
            }
            PatchOp::Literal(start, end) => {
                out.push(SELF_PATCH_OP_LITERAL);
                out.extend_from_slice(&((end - start) as u64).to_le_bytes());
                out.extend_from_slice(&target[start..end]);
            }
        }
    }

    if out.len() >= target.len() {
        return Ok(target.to_vec());
    }
    Ok(out)
}

/// Reconstructs an executable from an `NVPATCH1` self-patch and the enclosing
/// `host_exe`, verifying the reconstructed bytes against the recorded SHA-256.
pub(crate) fn decode_self_patch(host_exe: &Path, patch: &[u8]) -> Result<Vec<u8>> {
    if patch.len() < 48 || &patch[..8] != SELF_PATCH_MAGIC {
        bail!("invalid self-patch header");
    }
    let target_size = u64::from_le_bytes(patch[8..16].try_into()?);
    if target_size > SELF_PATCH_MAX_TARGET {
        bail!("self-patch target size exceeds safety limit: {target_size}");
    }
    let expected_digest: [u8; BUNDLE_DIGEST] = patch[16..48].try_into()?;

    let mut host = std::fs::File::open(host_exe)
        .with_context(|| format!("failed to open host image {}", host_exe.display()))?;
    let host_len = host.metadata()?.len();
    let mut output = Vec::with_capacity(target_size as usize);
    let mut cursor = 48usize;

    while cursor < patch.len() {
        let opcode = patch[cursor];
        cursor += 1;
        match opcode {
            SELF_PATCH_OP_COPY => {
                if cursor + 16 > patch.len() {
                    bail!("truncated self-patch copy instruction");
                }
                let host_offset = u64::from_le_bytes(patch[cursor..cursor + 8].try_into()?);
                let len = u64::from_le_bytes(patch[cursor + 8..cursor + 16].try_into()?);
                cursor += 16;
                let end = host_offset
                    .checked_add(len)
                    .context("self-patch host offset overflow")?;
                if end > host_len {
                    bail!("self-patch copy range exceeds host image");
                }
                if (output.len() as u64)
                    .checked_add(len)
                    .is_none_or(|total| total > target_size)
                {
                    bail!("self-patch copy exceeds declared target size");
                }
                let start_len = output.len();
                output.resize(start_len + len as usize, 0);
                host.seek(SeekFrom::Start(host_offset))?;
                host.read_exact(&mut output[start_len..])?;
            }
            SELF_PATCH_OP_LITERAL => {
                if cursor + 8 > patch.len() {
                    bail!("truncated self-patch literal instruction");
                }
                let len = u64::from_le_bytes(patch[cursor..cursor + 8].try_into()?) as usize;
                cursor += 8;
                let end = cursor
                    .checked_add(len)
                    .context("self-patch literal length overflow")?;
                if end > patch.len() {
                    bail!("truncated self-patch literal payload");
                }
                if (output.len() as u64)
                    .checked_add(len as u64)
                    .is_none_or(|total| total > target_size)
                {
                    bail!("self-patch literal exceeds declared target size");
                }
                output.extend_from_slice(&patch[cursor..end]);
                cursor = end;
            }
            other => bail!("unsupported self-patch opcode: {other}"),
        }
    }

    if output.len() as u64 != target_size {
        bail!(
            "self-patch reconstructed {} bytes, expected {target_size}",
            output.len()
        );
    }
    check_entry_digest(
        "reconstructed uninstaller",
        &expected_digest,
        &net::sha256_bytes(&output)?,
    )?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_patch_deduplicates_matching_pe_sections_and_survives_header_signing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let host_path = dir.path().join("setup.exe");

        // Simulate a 64 KiB PE image: 4 KiB headers + 56 KiB immutable code/data + 4 KiB resources.
        let mut host_pe = vec![0u8; 64 * 1024];
        for (i, byte) in host_pe.iter_mut().enumerate() {
            *byte = ((i.wrapping_mul(31) ^ (i >> 3)) & 0xFF) as u8;
        }

        // Uninstaller shares the 56 KiB code/data region, has its own header, resources, and bundle.
        let mut target = host_pe.clone();
        target[..1024].fill(0xAA);
        target[60 * 1024..].fill(0xBB);
        target.extend_from_slice(b"uninstaller-bundle-and-authenticode-signature");

        let patch = encode_self_patch(&host_pe, &target)?;
        assert!(patch.starts_with(SELF_PATCH_MAGIC));
        assert!(
            patch.len() < target.len() / 4,
            "expected compact self-patch, got {} bytes for {} byte target",
            patch.len(),
            target.len()
        );

        // Mutate Setup.exe's PE header page (simulating Authenticode CheckSum + Security directory)
        // and append trailing bundle/signature bytes behind it.
        let mut signed_host = host_pe.clone();
        signed_host[88..92].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        signed_host[168..176].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        signed_host.extend_from_slice(b"installer-bundle-and-signature");
        std::fs::write(&host_path, &signed_host)?;

        let reconstructed = decode_self_patch(&host_path, &patch)?;
        assert_eq!(reconstructed, target);
        Ok(())
    }

    #[test]
    fn self_patch_rejects_corrupted_target_digest() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let host_path = dir.path().join("setup.exe");

        let mut host_pe = vec![0u8; 32 * 1024];
        for (i, byte) in host_pe.iter_mut().enumerate() {
            *byte = ((i.wrapping_mul(17) ^ (i >> 4)) & 0xFF) as u8;
        }
        let mut target = host_pe.clone();
        target[..512].fill(0xCC);
        let patch = encode_self_patch(&host_pe, &target)?;
        assert!(patch.starts_with(SELF_PATCH_MAGIC));

        // Corrupt a byte inside the copied code section of the host image.
        let mut damaged_host = host_pe;
        damaged_host[8192] ^= 0xFF;
        std::fs::write(&host_path, &damaged_host)?;

        let error = decode_self_patch(&host_path, &patch)
            .expect_err("corrupted host section must fail target SHA-256 verification");
        assert!(error.to_string().contains("damaged"), "{error:#}");
        Ok(())
    }
}
