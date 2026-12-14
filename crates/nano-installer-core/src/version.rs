use anyhow::{Context, Result, bail};
use std::path::Path;

const UNICODE_CODE_PAGE: u16 = 1200;

pub struct VersionInfo {
    pub product_name: String,
    pub product_version: String,
    pub file_description: String,
    pub file_version: String,
    /// Optional free-form display string for `StringFileInfo.FileVersion` (for
    /// example a CI run ID) while `VS_FIXEDFILEINFO` keeps numeric `file_version`.
    pub file_version_string: Option<String>,
    pub company_name: Option<String>,
    pub copyright: Option<String>,
    pub comments: Option<String>,
    pub internal_name: String,
    pub original_filename: String,
    pub language_id: u16,
}

/// Opens, updates, and commits PE resources on `exe_path`, retrying briefly
/// when Windows Defender or another real-time scanner transiently locks the
/// freshly written executable during `BeginUpdateResourceW`/`EndUpdateResourceW`.
#[cfg(windows)]
pub(crate) fn update_pe_resources<F>(exe_path: &Path, mut apply: F) -> Result<()>
where
    F: FnMut(windows::Win32::Foundation::HANDLE) -> Result<()>,
{
    use std::os::windows::ffi::OsStrExt;
    use std::time::Duration;
    use windows::Win32::System::LibraryLoader::{BeginUpdateResourceW, EndUpdateResourceW};
    use windows::core::PCWSTR;

    const RETRY_DELAYS_MS: [u64; 6] = [100, 200, 400, 600, 1_000, 1_500];
    let exe_path_wide: Vec<u16> = exe_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut retry_delays = RETRY_DELAYS_MS.iter().copied();
    loop {
        let result: std::result::Result<(), (anyhow::Error, bool)> = unsafe {
            match BeginUpdateResourceW(PCWSTR::from_raw(exe_path_wide.as_ptr()), false) {
                Err(error) => {
                    let retryable = is_transient_pe_lock(&error);
                    Err((
                        anyhow::Error::from(error).context(format!(
                            "failed to open PE resources: {}",
                            exe_path.display()
                        )),
                        retryable,
                    ))
                }
                Ok(handle) => match apply(handle) {
                    Err(error) => {
                        let _ = EndUpdateResourceW(handle, true);
                        Err((error, false))
                    }
                    Ok(()) => match EndUpdateResourceW(handle, false) {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            let retryable = is_transient_pe_lock(&error);
                            Err((
                                anyhow::Error::from(error).context(format!(
                                    "failed to commit PE resources: {}",
                                    exe_path.display()
                                )),
                                retryable,
                            ))
                        }
                    },
                },
            }
        };
        match result {
            Ok(()) => return Ok(()),
            Err((error, retryable)) => {
                if retryable && let Some(delay_ms) = retry_delays.next() {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                    continue;
                }
                return Err(error);
            }
        }
    }
}

#[cfg(windows)]
fn is_transient_pe_lock(error: &windows::core::Error) -> bool {
    let code = error.code().0 as u32;
    matches!(
        code,
        0x8007_0005 // ERROR_ACCESS_DENIED
            | 0x8007_0020 // ERROR_SHARING_VIOLATION
            | 0x8007_0021 // ERROR_LOCK_VIOLATION
            | 0x8007_006E // ERROR_OPEN_FAILED (common under Windows Defender scans)
    )
}

#[cfg(not(windows))]
pub(crate) fn update_pe_resources<F>(exe_path: &Path, mut apply: F) -> Result<()>
where
    F: FnMut(&mut editpe::ResourceDirectory) -> Result<()>,
{
    let mut image = editpe::Image::parse_file(exe_path)
        .with_context(|| format!("failed to parse PE image: {}", exe_path.display()))?;
    let mut resources = image.resource_directory().cloned().unwrap_or_default();
    apply(&mut resources)?;
    image.set_resource_directory(resources).with_context(|| {
        format!(
            "failed to update PE resource directory: {}",
            exe_path.display()
        )
    })?;
    image
        .write_file(exe_path)
        .with_context(|| format!("failed to write updated PE image: {}", exe_path.display()))?;
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn set_pe_resource(
    resources: &mut editpe::ResourceDirectory,
    type_id: u16,
    name_id: u16,
    lang_id: u16,
    bytes: Vec<u8>,
) -> Result<()> {
    use editpe::{ResourceData, ResourceEntry, ResourceEntryName, ResourceTable};

    let root = resources.root_mut();
    let type_key = ResourceEntryName::ID(u32::from(type_id));
    if !matches!(root.get(&type_key), Some(ResourceEntry::Table(_))) {
        root.insert(
            type_key.clone(),
            ResourceEntry::Table(ResourceTable::default()),
        );
    }
    let Some(ResourceEntry::Table(type_table)) = root.get_mut(&type_key) else {
        bail!("PE resource type table missing for type {type_id}");
    };

    let name_key = ResourceEntryName::ID(u32::from(name_id));
    if !matches!(type_table.get(&name_key), Some(ResourceEntry::Table(_))) {
        type_table.insert(
            name_key.clone(),
            ResourceEntry::Table(ResourceTable::default()),
        );
    }
    let Some(ResourceEntry::Table(name_table)) = type_table.get_mut(&name_key) else {
        bail!("PE resource name table missing for type {type_id} id {name_id}");
    };

    let mut data = ResourceData::default();
    data.set_data(bytes);
    name_table.insert(
        ResourceEntryName::ID(u32::from(lang_id)),
        ResourceEntry::Data(data),
    );
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn remove_pe_resource(
    resources: &mut editpe::ResourceDirectory,
    type_id: u16,
    name_id: u16,
    lang_id: u16,
) {
    use editpe::{ResourceEntry, ResourceEntryName};

    let root = resources.root_mut();
    let type_key = ResourceEntryName::ID(u32::from(type_id));
    let Some(ResourceEntry::Table(type_table)) = root.get_mut(&type_key) else {
        return;
    };
    let name_key = ResourceEntryName::ID(u32::from(name_id));
    let Some(ResourceEntry::Table(name_table)) = type_table.get_mut(&name_key) else {
        return;
    };
    name_table.remove(ResourceEntryName::ID(u32::from(lang_id)));
}

#[cfg(windows)]
pub fn replace_exe_version_info(exe_path: &Path, info: &VersionInfo) -> Result<()> {
    use windows::Win32::System::LibraryLoader::UpdateResourceW;

    let version_data = build_version_info(info)?;
    update_pe_resources(exe_path, |handle| unsafe {
        UpdateResourceW(
            handle,
            resource_id(16),
            resource_id(1),
            info.language_id,
            Some(version_data.as_ptr().cast()),
            version_data.len() as u32,
        )
        .context("failed to write version resource")
    })
}

#[cfg(not(windows))]
pub fn replace_exe_version_info(exe_path: &Path, info: &VersionInfo) -> Result<()> {
    let version_data = build_version_info(info)?;
    update_pe_resources(exe_path, |resources| {
        set_pe_resource(resources, 16, 1, info.language_id, version_data.clone())
            .context("failed to write version resource")
    })
}

pub fn language_id(locale: &str) -> u16 {
    match locale
        .trim()
        .replace('_', "-")
        .to_ascii_lowercase()
        .as_str()
    {
        "zh-cn" | "zh-hans" => 0x0804,
        "zh-tw" | "zh-hant" => 0x0404,
        "en" | "en-us" => 0x0409,
        "de" | "de-de" => 0x0407,
        "es" | "es-es" => 0x0c0a,
        "fr" | "fr-fr" => 0x040c,
        "id" | "id-id" => 0x0421,
        "ja" | "ja-jp" => 0x0411,
        "ko" | "ko-kr" => 0x0412,
        "pt-pt" => 0x0816,
        "pt" | "pt-br" => 0x0416,
        "ru" | "ru-ru" => 0x0419,
        "th" | "th-th" => 0x041e,
        "vi" | "vi-vn" => 0x042a,
        _ => 0x0409,
    }
}

#[cfg(windows)]
fn resource_id(id: u16) -> windows::core::PCWSTR {
    windows::core::PCWSTR::from_raw(id as usize as *const u16)
}

fn build_version_info(info: &VersionInfo) -> Result<Vec<u8>> {
    let file_version = parse_version(&info.file_version)?;
    let product_version = parse_version(&info.product_version)?;
    let file_version_display = info
        .file_version_string
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(info.file_version.as_str());
    let strings = [
        ("FileDescription", info.file_description.as_str()),
        ("FileVersion", file_version_display),
        ("InternalName", info.internal_name.as_str()),
        ("OriginalFilename", info.original_filename.as_str()),
        ("ProductName", info.product_name.as_str()),
        ("ProductVersion", info.product_version.as_str()),
    ]
    .into_iter()
    .chain(
        info.company_name
            .as_deref()
            .map(|value| ("CompanyName", value)),
    )
    .chain(
        info.copyright
            .as_deref()
            .map(|value| ("LegalCopyright", value)),
    )
    .chain(
        info.comments
            .as_deref()
            .filter(|value| !value.is_empty())
            .map(|value| ("Comments", value)),
    )
    .collect::<Vec<_>>();
    if strings
        .iter()
        .any(|(key, value)| key.contains('\0') || value.contains('\0'))
    {
        bail!("version resource strings must not contain NUL characters");
    }

    let mut buffer = Vec::new();
    let root = begin_block(&mut buffer, 52, 0, "VS_VERSION_INFO");
    pad_to_dword(&mut buffer);
    write_fixed_file_info(&mut buffer, file_version, product_version);
    pad_to_dword(&mut buffer);

    let string_file_info = begin_block(&mut buffer, 0, 1, "StringFileInfo");
    pad_to_dword(&mut buffer);
    let string_table = begin_block(
        &mut buffer,
        0,
        1,
        &format!("{:04X}{:04X}", info.language_id, UNICODE_CODE_PAGE),
    );
    pad_to_dword(&mut buffer);
    for (key, value) in strings {
        let value_length = u16::try_from(value.encode_utf16().count())
            .context("version resource string is too long")?;
        let string = begin_block(&mut buffer, value_length, 1, key);
        pad_to_dword(&mut buffer);
        write_wstring(&mut buffer, value);
        finish_block(&mut buffer, string)?;
        pad_to_dword(&mut buffer);
    }
    finish_block(&mut buffer, string_table)?;
    pad_to_dword(&mut buffer);
    finish_block(&mut buffer, string_file_info)?;
    pad_to_dword(&mut buffer);

    let var_file_info = begin_block(&mut buffer, 0, 1, "VarFileInfo");
    pad_to_dword(&mut buffer);
    let translation = begin_block(&mut buffer, 4, 0, "Translation");
    pad_to_dword(&mut buffer);
    write_u16(&mut buffer, info.language_id);
    write_u16(&mut buffer, UNICODE_CODE_PAGE);
    finish_block(&mut buffer, translation)?;
    pad_to_dword(&mut buffer);
    finish_block(&mut buffer, var_file_info)?;
    pad_to_dword(&mut buffer);
    finish_block(&mut buffer, root)?;
    Ok(buffer)
}

/// Reads a Windows version resource, which is strictly numeric.
///
/// A project version may carry a release suffix — CalVer uses one for a second
/// release on the same day, as in `2026.9.17-r2` — but a PE version resource has
/// room for four numbers and nothing else. The suffix is dropped here rather
/// than rejected, which is the same treatment `project.file_version` documents
/// for a suffixed `project.version`.
fn parse_version(value: &str) -> Result<[u16; 4]> {
    let numeric = value.split(['-', '+']).next().unwrap_or(value).trim();
    if numeric.is_empty() {
        bail!("version must start with numeric components: {value}");
    }
    let parts: Vec<_> = numeric.split('.').collect();
    if parts.len() > 4 || parts.iter().any(|part| part.is_empty()) {
        bail!("version must contain one to four numeric components: {value}");
    }
    let mut version = [0u16; 4];
    for (index, part) in parts.into_iter().enumerate() {
        version[index] = part
            .parse::<u16>()
            .with_context(|| format!("invalid numeric version component in {value}"))?;
    }
    Ok(version)
}

pub(crate) fn validate_version(value: &str) -> Result<()> {
    parse_version(value).map(|_| ())
}

/// The form of a version Windows Installer compares and reports.
///
/// An installer package carries `major.minor.build` and reads nothing else, so a
/// release suffix and a fourth field are dropped here rather than refused: a
/// project that versions itself `2026.9.17-r2` still has a package version, and
/// dropping the suffix is what the PE version resource already does with it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn installer_version(value: &str) -> Result<String> {
    let fields = parse_version(value)?;
    Ok(format!("{}.{}.{}", fields[0], fields[1], fields[2]))
}

fn begin_block(buffer: &mut Vec<u8>, value_length: u16, value_type: u16, key: &str) -> usize {
    let start = buffer.len();
    write_u16(buffer, 0);
    write_u16(buffer, value_length);
    write_u16(buffer, value_type);
    write_wstring(buffer, key);
    start
}

fn finish_block(buffer: &mut [u8], start: usize) -> Result<()> {
    let length =
        u16::try_from(buffer.len() - start).context("version resource block is too long")?;
    buffer[start..start + 2].copy_from_slice(&length.to_le_bytes());
    Ok(())
}

fn write_fixed_file_info(buffer: &mut Vec<u8>, file_version: [u16; 4], product_version: [u16; 4]) {
    write_u32(buffer, 0xFEEF04BD);
    write_u32(buffer, 0x00010000);
    write_u32(
        buffer,
        ((file_version[0] as u32) << 16) | file_version[1] as u32,
    );
    write_u32(
        buffer,
        ((file_version[2] as u32) << 16) | file_version[3] as u32,
    );
    write_u32(
        buffer,
        ((product_version[0] as u32) << 16) | product_version[1] as u32,
    );
    write_u32(
        buffer,
        ((product_version[2] as u32) << 16) | product_version[3] as u32,
    );
    write_u32(buffer, 0x0000003F);
    write_u32(buffer, 0);
    write_u32(buffer, 0x00040004);
    write_u32(buffer, 1);
    write_u32(buffer, 0);
    write_u32(buffer, 0);
    write_u32(buffer, 0);
}

fn write_wstring(buffer: &mut Vec<u8>, value: &str) {
    for character in value.encode_utf16() {
        write_u16(buffer, character);
    }
    write_u16(buffer, 0);
}

fn write_u16(buffer: &mut Vec<u8>, value: u16) {
    buffer.extend_from_slice(&value.to_le_bytes());
}

fn write_u32(buffer: &mut Vec<u8>, value: u32) {
    buffer.extend_from_slice(&value.to_le_bytes());
}

fn pad_to_dword(buffer: &mut Vec<u8>) {
    while !buffer.len().is_multiple_of(4) {
        buffer.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::{VersionInfo, build_version_info, language_id, parse_version};

    #[test]
    fn parses_numeric_windows_versions() -> anyhow::Result<()> {
        assert_eq!(parse_version("1.2.3")?, [1, 2, 3, 0]);
        assert!(parse_version("1.2.beta").is_err());
        assert!(parse_version("1.2.3.4.5").is_err());
        // A PE version resource is numeric, but a CalVer version may carry the
        // suffix used for a second release on one day.
        assert_eq!(parse_version("2026.9.17-r2")?, [2026, 9, 17, 0]);
        assert_eq!(parse_version("2026.9.17+notes")?, [2026, 9, 17, 0]);
        assert!(parse_version("-r2").is_err());
        Ok(())
    }

    #[test]
    fn builds_unicode_version_resource() -> anyhow::Result<()> {
        let data = build_version_info(&VersionInfo {
            product_name: "Prism Studio".to_string(),
            product_version: "1.0.0".to_string(),
            file_description: "Prism Studio Installer".to_string(),
            file_version: "1.0.0".to_string(),
            file_version_string: None,
            company_name: Some("棱镜工作室科技有限公司".to_string()),
            copyright: Some("© 2025 Prism Studio".to_string()),
            comments: Some("ch:sem".to_string()),
            internal_name: "Prism Studio".to_string(),
            original_filename: "PrismStudio_Setup.exe".to_string(),
            language_id: language_id("zh-CN"),
        })?;
        let company_utf16 = "棱镜工作室科技有限公司"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert!(
            data.windows(company_utf16.len())
                .any(|window| window == company_utf16)
        );
        let comments_utf16 = "ch:sem"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert!(
            data.windows(comments_utf16.len())
                .any(|window| window == comments_utf16)
        );
        assert!(data.len() > 52);
        Ok(())
    }

    #[test]
    fn uses_file_version_string_override_in_string_table() -> anyhow::Result<()> {
        let data = build_version_info(&VersionInfo {
            product_name: "Prism Studio".to_string(),
            product_version: "2.3.4".to_string(),
            file_description: "Prism Studio Installer".to_string(),
            file_version: "2.3.4.0".to_string(),
            file_version_string: Some("987654321".to_string()),
            company_name: None,
            copyright: None,
            comments: None,
            internal_name: "Prism Studio".to_string(),
            original_filename: "PrismStudio_Setup.exe".to_string(),
            language_id: language_id("en-US"),
        })?;
        let custom_utf16 = "987654321"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert!(
            data.windows(custom_utf16.len())
                .any(|window| window == custom_utf16)
        );
        Ok(())
    }

    #[test]
    fn maps_default_locale_to_version_language() {
        assert_eq!(language_id("zh-CN"), 0x0804);
        assert_eq!(language_id("zh_TW"), 0x0404);
        assert_eq!(language_id("de"), 0x0407);
        assert_eq!(language_id("fr"), 0x040c);
        assert_eq!(language_id("pt_PT"), 0x0816);
        assert_eq!(language_id("pt-BR"), 0x0416);
        assert_eq!(language_id("ru"), 0x0419);
        assert_eq!(language_id("unknown"), 0x0409);
    }
}
