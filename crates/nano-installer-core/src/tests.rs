use super::builder::{
    BundleContents, installer_version_info, locale_scale_warnings, pack_project,
    pack_project_with_progress, read_project_config, uninstaller_bundle_contents,
    uninstaller_version_info,
};
use super::{
    BUNDLE_MAGIC, BUNDLE_VERSION, BundleIndex, FOOTER_MAGIC, InteractionState, MoveTrouble,
    PayloadFormat, RuntimeMode, cleanup_after_uninstall, disk_root, format_size_bytes,
    forward_page, initial_interaction, inspect_project, mask_matches, page_id, page_index_of_id,
    parse_bundle, query_disk_free_bytes, runtime_layout_path_at, runtime_page_count,
    runtime_page_index_for_role, validate_output_filename,
};
use anyhow::Context;
use std::collections::HashMap;
use std::path::Path;

#[test]
fn a_byte_order_mark_on_a_project_json_file_is_taken_off() -> anyhow::Result<()> {
    // A Windows editor writes a UTF-8 byte order mark, and PowerShell's own
    // `Set-Content -Encoding UTF8` does too. A project saved that way used to
    // be refused with `expected value at line 1 column 1`.
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales"] {
        std::fs::create_dir(project.join(directory))?;
    }
    let mark: &[u8] = &[0xEF, 0xBB, 0xBF];
    let mut config = mark.to_vec();
    config.extend_from_slice(
        br#"{"project":{"name":"Marked"},"resources":{"payload_file":"payload/app.7z"},"wizard":{"pages":[{"layout":"layouts/welcome.json"}]}}"#,
    );
    std::fs::write(project.join("installer_config.json"), &config)?;
    std::fs::write(
        project.join("layouts/welcome.json"),
        br#"{"width":720,"height":450,"body":[]}"#,
    )?;
    std::fs::write(project.join("assets/background.png"), b"png")?;
    let mut locale = mark.to_vec();
    locale.extend_from_slice(br#"{"hello":"Hello"}"#);
    std::fs::write(project.join("locales/zh-CN.json"), &locale)?;
    std::fs::create_dir(project.join("payload"))?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    // The builder's own read of the configuration.
    let parsed = read_project_config(project)?;
    assert_eq!(parsed["project"]["name"], "Marked");
    // The pass that reads every locale file, which fails on JSON it cannot parse.
    locale_scale_warnings(project, &parsed)?;

    // What a setup carries: the runtime parses these bytes the same way, so the
    // mark may not travel into the bundle.
    let packed = pack_project(project, None)?;
    let files = parse_bundle(&packed)?;
    for name in ["installer_config.json", "locales/zh-CN.json"] {
        let data = files.get(name).expect("packed file is there");
        assert!(!data.starts_with(mark), "{name} carries the mark");
        serde_json::from_slice::<serde_json::Value>(data)
            .with_context(|| format!("{name} does not parse after packing"))?;
    }
    Ok(())
}

#[test]
fn a_bundle_does_not_carry_an_icon_the_build_injects_as_a_resource() -> anyhow::Result<()> {
    // The icon travels into the executable's resources, which is where Windows
    // looks for it. The copy in the bundle is the same bytes a second time,
    // and nothing opens it.
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales", "payload"] {
        std::fs::create_dir(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"project":{"name":"Icons"},"output":{"installer_icon":"assets/logo.ico","uninstaller_icon":"assets/uninst.ico"},"resources":{"payload_file":"payload/app.7z"},"wizard":{"pages":[{"layout":"layouts/welcome.json"}]}}"#,
    )?;
    std::fs::write(
        project.join("layouts/welcome.json"),
        br#"{"width":720,"height":450,"body":[]}"#,
    )?;
    std::fs::write(project.join("assets/logo.ico"), b"icon")?;
    std::fs::write(project.join("assets/uninst.ico"), b"icon")?;
    std::fs::write(project.join("assets/background.png"), b"png")?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let files = parse_bundle(&pack_project(project, None)?)?;
    assert!(files.contains_key("assets/background.png"));
    assert!(!files.contains_key("assets/logo.ico"));
    assert!(!files.contains_key("assets/uninst.ico"));
    Ok(())
}

#[test]
fn an_uninstaller_carries_only_the_pictures_its_own_pages_name() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales", "payload"] {
        std::fs::create_dir(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"project":{"name":"Scoped"},"resources":{"payload_file":"payload/app.7z"},"ui":{"dialog":{"accept_image":"assets/dlg_ok.png"}},"wizard":{"pages":[{"layout":"layouts/welcome.json"}],"uninstall_pages":[{"layout":"layouts/uninstall.json"}]}}"#,
    )?;
    std::fs::write(
        project.join("layouts/welcome.json"),
        br#"{"width":720,"height":450,"background_image":"assets/install_only.png","body":[]}"#,
    )?;
    std::fs::write(
        project.join("layouts/uninstall.json"),
        br#"{"width":720,"height":450,"background_image":"assets/used.png","body":[]}"#,
    )?;
    std::fs::write(project.join("assets/install_only.png"), b"png")?;
    std::fs::write(project.join("assets/used.png"), b"png")?;
    std::fs::write(project.join("assets/used@2x.png"), b"png")?;
    std::fs::write(project.join("assets/dlg_ok.png"), b"png")?;
    std::fs::write(project.join("assets/never_named.png"), b"png")?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let config = read_project_config(project)?;
    let contents = uninstaller_bundle_contents(project, &config)?;
    let packed = pack_project_with_progress(project, Vec::new(), None, false, contents, |_| {})?;
    let files = parse_bundle(&packed)?;
    // What the uninstall page and dialog style name travels, and the high-DPI pair with it.
    assert!(files.contains_key("layouts/uninstall.json"));
    assert!(files.contains_key("assets/used.png"));
    assert!(files.contains_key("assets/used@2x.png"));
    assert!(files.contains_key("assets/dlg_ok.png"));
    // The installer's own page and picture, and one nothing names, stay out.
    assert!(!files.contains_key("layouts/welcome.json"));
    assert!(!files.contains_key("assets/install_only.png"));
    assert!(!files.contains_key("assets/never_named.png"));

    // The setup can open every page, so it still carries all of them.
    let setup = parse_bundle(&pack_project(project, None)?)?;
    assert!(setup.contains_key("layouts/welcome.json"));
    assert!(setup.contains_key("assets/install_only.png"));
    Ok(())
}

#[test]
fn project_bundle_roundtrips_layout_assets_and_locales() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales"] {
        std::fs::create_dir(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z"},"wizard":{"pages":[{"layout":"layouts/welcome.json"}]}}"#,
    )?;
    std::fs::write(
        project.join("layouts/welcome.json"),
        br#"{"width":720,"height":450,"body":[]}"#,
    )?;
    std::fs::write(project.join("assets/background.png"), b"png")?;
    std::fs::write(project.join("locales/zh-CN.json"), b"{}")?;
    std::fs::create_dir(project.join("payload"))?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let packed = pack_project(project, None)?;
    let files = parse_bundle(&packed)?;

    assert_eq!(files.len(), 5);
    assert!(files.contains_key("installer_config.json"));
    assert!(files.contains_key("layouts/welcome.json"));
    assert!(files.contains_key("assets/background.png"));
    assert!(files.contains_key("locales/zh-CN.json"));
    assert_eq!(files.get("payload/app.7z").unwrap(), b"payload");
    Ok(())
}

/// A project that names a tools directory ships the whole tree inside its
/// setup, subdirectories and their relative paths included.
#[test]
fn a_project_bundles_the_tools_directory_it_names() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales", "payload", "tools/bin"] {
        std::fs::create_dir_all(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z","tools_dir":"tools"}}"#,
    )?;
    std::fs::write(project.join("tools/7za.exe"), b"seven zip")?;
    std::fs::write(project.join("tools/bin/helper.dll"), b"helper")?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let packed = pack_project(project, None)?;
    let files = parse_bundle(&packed)?;

    // The whole tree travels, subdirectories included, under the paths the
    // project's own directory gives it: that is what a script unpacks and
    // runs.
    assert_eq!(files.get("tools/7za.exe").unwrap(), b"seven zip");
    assert_eq!(files.get("tools/bin/helper.dll").unwrap(), b"helper");
    Ok(())
}

/// A PE image with only the parts the plugin check reads, so a case can
/// build an x64 DLL, a 32-bit one, or an executable by changing one field.
fn plugin_image(machine: u16, characteristics: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x100];
    bytes[0..2].copy_from_slice(b"MZ");
    bytes[0x3c..0x40].copy_from_slice(&(0x80u32).to_le_bytes());
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
    bytes[0x96..0x98].copy_from_slice(&characteristics.to_le_bytes());
    bytes
}

/// A project that names a plugins directory ships every file in it: the DLLs
/// a script calls, and whatever those DLLs need beside them.
#[test]
fn a_project_bundles_the_plugins_directory_it_names() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales", "payload", "plugins"] {
        std::fs::create_dir_all(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z","plugins_dir":"plugins"}}"#,
    )?;
    std::fs::write(
        project.join("plugins/sample.dll"),
        plugin_image(0x8664, 0x2000),
    )?;
    // Something a plugin ships beside itself: it is not called by name, and
    // it still has to travel with the setup.
    std::fs::write(project.join("plugins/sample.dat"), b"data")?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let packed = pack_project(project, None)?;
    let files = parse_bundle(&packed)?;

    assert_eq!(
        files.get("plugins/sample.dll").unwrap(),
        &plugin_image(0x8664, 0x2000)
    );
    assert_eq!(files.get("plugins/sample.dat").unwrap(), b"data");
    Ok(())
}

/// A plugin this runtime could never load is refused where it is built.
///
/// A 32-bit DLL cannot be loaded by a 64-bit process, and finding that out
/// from a machine that tried to install is finding it out too late: the
/// build says which file, and why.
#[test]
fn a_project_that_ships_a_32_bit_plugin_is_refused() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales", "payload", "plugins"] {
        std::fs::create_dir_all(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z","plugins_dir":"plugins"}}"#,
    )?;
    std::fs::write(
        project.join("plugins/legacy.dll"),
        plugin_image(0x014c, 0x2000),
    )?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let error = pack_project(project, None).unwrap_err();
    let said = format!("{error:#}");
    assert!(said.contains("legacy.dll"), "{said}");
    assert!(said.contains("32-bit"), "{said}");
    Ok(())
}

/// A file in the plugins directory that is not an image at all is refused by
/// name as well, rather than being loaded and failing obscurely.
#[test]
fn a_plugin_that_is_not_an_image_is_refused() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales", "payload", "plugins"] {
        std::fs::create_dir_all(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z","plugins_dir":"plugins"}}"#,
    )?;
    std::fs::write(project.join("plugins/notes.dll"), b"not an image")?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let error = pack_project(project, None).unwrap_err();
    assert!(format!("{error:#}").contains("notes.dll"));
    Ok(())
}

/// A project that names no tools directory bundles none, however that
/// directory looks in its own tree: a setup carries what the project asks
/// for, not what happens to sit beside it.
#[test]
fn a_project_that_names_no_tools_bundles_none() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales", "payload", "tools"] {
        std::fs::create_dir_all(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z"}}"#,
    )?;
    // The directory sits in the project whatever the configuration says;
    // only the setting puts it in the bundle.
    std::fs::write(project.join("tools/7za.exe"), b"seven zip")?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let packed = pack_project(project, None)?;
    let files = parse_bundle(&packed)?;

    assert!(
        !files.keys().any(|name| name.starts_with("tools/")),
        "a tools directory the project never named ended up in the bundle"
    );
    Ok(())
}

fn write_setup_image(path: &Path, bundle: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;

    let mut file = std::fs::File::create(path)?;
    file.write_all(b"stub-image")?;
    file.write_all(bundle)?;
    file.write_all(&(bundle.len() as u64).to_le_bytes())?;
    file.write_all(FOOTER_MAGIC)?;
    file.flush()?;
    Ok(())
}

#[test]
fn bundle_index_streams_entries_without_loading_the_payload() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    for directory in ["layouts", "assets", "locales", "payload"] {
        std::fs::create_dir_all(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z"}}"#,
    )?;
    std::fs::write(project.join("layouts/welcome.json"), b"{\"body\":[]}")?;
    std::fs::write(project.join("assets/background.png"), b"png")?;
    std::fs::write(project.join("locales/zh-CN.json"), b"{}")?;
    // Larger than the streaming chunk size, so the copy loop wraps.
    let payload = vec![0xABu8; 3 * 1024 * 1024 + 7];
    std::fs::write(project.join("payload/app.7z"), &payload)?;

    let bundle = pack_project(&project, None)?;
    let image = temp.path().join("setup.exe");
    write_setup_image(&image, &bundle)?;

    let index = BundleIndex::read(&image)?.context("setup image carries a bundle")?;
    assert!(index.contains("payload/app.7z"));

    // Reading one entry returns exactly the packed bytes.
    assert_eq!(index.read_file("payload/app.7z")?, payload);

    // The UI file set excludes the payload, which is the whole point of the
    // change: the payload is never materialized in memory.
    let ui = index.read_ui_files()?;
    assert_eq!(ui.len(), 4);
    assert!(ui.contains_key("installer_config.json"));
    assert!(ui.contains_key("layouts/welcome.json"));
    assert!(ui.contains_key("assets/background.png"));
    assert!(ui.contains_key("locales/zh-CN.json"));
    assert!(!ui.contains_key("payload/app.7z"));

    // Streaming copy reproduces the payload byte for byte.
    let streamed = temp.path().join("streamed.7z");
    assert_eq!(
        index.copy_file_to("payload/app.7z", &streamed)?,
        payload.len() as u64
    );
    assert_eq!(std::fs::read(&streamed)?, payload);

    let missing = temp.path().join("missing.7z");
    assert!(index.copy_file_to("payload/absent.7z", &missing).is_err());
    assert!(!missing.exists());
    Ok(())
}

/// An entry whose bytes changed after the build is refused by name, and a
/// streamed copy of it leaves no file behind: the step that would have
/// unpacked it must not run against bytes nobody vouched for.
#[test]
fn a_damaged_bundle_entry_is_refused_and_leaves_no_copy() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("project");
    for directory in ["layouts", "assets", "locales", "payload"] {
        std::fs::create_dir_all(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z"}}"#,
    )?;
    std::fs::write(project.join("layouts/welcome.json"), b"{\"body\":[]}")?;
    std::fs::write(project.join("assets/background.png"), b"png")?;
    std::fs::write(project.join("locales/zh-CN.json"), b"{}")?;
    let payload = b"the payload as the build stored it";
    std::fs::write(project.join("payload/app.7z"), payload)?;

    let image = temp.path().join("setup.exe");
    write_setup_image(&image, &pack_project(&project, None)?)?;

    // One byte flipped, the way a bad sector or a truncated transfer leaves
    // a setup: the index still describes the payload exactly as the build
    // recorded it, so the entry is found and its own bytes are what fails.
    let mut bytes = std::fs::read(&image)?;
    let at = bytes
        .windows(payload.len())
        .position(|window| window == &payload[..])
        .context("the payload is in the image")?;
    bytes[at] ^= 0x20;
    std::fs::write(&image, &bytes)?;

    let index = BundleIndex::read(&image)?.context("the damaged setup still carries a bundle")?;
    assert!(index.contains("payload/app.7z"));
    let error = index
        .read_file("payload/app.7z")
        .expect_err("damaged bytes are not handed to a caller")
        .to_string();
    assert!(
        error.contains("payload/app.7z") && error.contains("is damaged"),
        "the failure should name the entry and what is wrong with it: {error}"
    );
    // The entries that arrived intact still read, so one damaged file does
    // not put the rest of the bundle out of reach.
    assert_eq!(index.read_file("layouts/welcome.json")?, b"{\"body\":[]}");

    let streamed = temp.path().join("streamed.7z");
    assert!(index.copy_file_to("payload/app.7z", &streamed).is_err());
    assert!(
        !streamed.exists(),
        "a damaged copy stayed at {}",
        streamed.display()
    );
    Ok(())
}

#[test]
fn bundle_index_ignores_images_without_a_footer() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let plain = temp.path().join("plain.exe");
    std::fs::write(&plain, b"not a setup image")?;
    assert!(BundleIndex::read(&plain)?.is_none());

    // A footer marker whose length field is larger than the file must not
    // be accepted as a valid bundle.
    let truncated = temp.path().join("truncated.exe");
    let mut bytes = b"stub".to_vec();
    bytes.extend_from_slice(&u64::MAX.to_le_bytes());
    bytes.extend_from_slice(FOOTER_MAGIC);
    std::fs::write(&truncated, &bytes)?;
    assert!(BundleIndex::read(&truncated).is_err());
    Ok(())
}

/// A signed setup is still a setup. Authenticode appends its certificate
/// table behind everything the build wrote, and a footer read from the last
/// bytes of the file reported exactly that as "no bundle at all".
#[test]
fn bundle_index_reads_a_bundle_that_a_signature_follows() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let image = temp.path().join("setup.exe");
    let mut bundle = BUNDLE_MAGIC.to_vec();
    bundle.extend_from_slice(&BUNDLE_VERSION.to_le_bytes());
    bundle.extend_from_slice(&0u32.to_le_bytes());
    write_setup_image(&image, &bundle)?;

    let mut signed = std::fs::read(&image)?;
    signed.extend_from_slice(&[0x5Au8; 1024]);
    // Even if trailing bytes contain a decoy footer marker with an invalid
    // length, scanning continues backwards to the real bundle.
    signed.extend_from_slice(&u64::MAX.to_le_bytes());
    signed.extend_from_slice(FOOTER_MAGIC);
    std::fs::write(&image, signed)?;

    let index = BundleIndex::read(&image)?.context("the bundle is behind the signature")?;
    assert!(index.files.is_empty());
    Ok(())
}

#[test]
fn project_pack_progress_describes_assets_payload_and_uninstaller() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    for directory in ["layouts", "assets", "locales", "payload"] {
        std::fs::create_dir(project.join(directory))?;
    }
    std::fs::write(
        project.join("installer_config.json"),
        br#"{"resources":{"payload_file":"payload/app.7z"}}"#,
    )?;
    std::fs::write(project.join("layouts/welcome.json"), b"{\"body\":[]}")?;
    std::fs::write(project.join("assets/background.png"), b"png")?;
    std::fs::write(project.join("locales/zh-CN.json"), b"{}")?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let mut messages = Vec::new();
    let bundle = pack_project_with_progress(
        project,
        vec![(
            "runtime/uninst-stub-native.exe".to_string(),
            b"uninstaller".to_vec(),
        )],
        None,
        true,
        BundleContents::default(),
        |message| messages.push(message),
    )?;
    let files = parse_bundle(&bundle)?;

    assert!(files.contains_key("runtime/uninst-stub-native.exe"));
    assert!(
        messages
            .iter()
            .any(|message| message.contains("Collected assets/: 1 files"))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("no intermediate skins.zip"))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("Added payload payload/app.7z"))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("Embedded runtime/uninst-stub-native.exe"))
    );
    Ok(())
}

#[test]
fn formats_bound_disk_sizes() {
    assert_eq!(format_size_bytes(200 * 1024 * 1024), "200 MB");
    assert_eq!(format_size_bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
}

#[test]
fn resolves_and_queries_windows_disk_root() -> anyhow::Result<()> {
    let root =
        disk_root(std::path::Path::new("C:\\Program Files\\PrismStudio")).expect("drive root");
    assert_eq!(root, std::path::PathBuf::from("C:\\"));
    let available = query_disk_free_bytes(&root)?;
    assert!(available > 0);
    Ok(())
}

#[test]
fn wildcard_masks_match_filenames_and_drive_paths() {
    assert!(mask_matches("*.exe", ".exe"));
    assert!(mask_matches("*.exe", "setup.exe"));
    assert!(!mask_matches("*.exe", "setup"));
    assert!(mask_matches("?.exe", "a.exe"));
    assert!(!mask_matches("?.exe", "ab.exe"));
    assert!(mask_matches("?:*", "C:\\Program Files\\Demo"));
    assert!(!mask_matches("?:*", "Program Files"));
    assert!(!mask_matches("?:*", ""));
}

#[test]
fn project_file_version_overrides_release_version_for_pe() -> anyhow::Result<()> {
    let config: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../examples/custom-skin/installer_config.json"
    ))?;
    let info = installer_version_info(&config, std::path::Path::new("dist/PrismStudio_Setup.exe"))?;
    assert_eq!(config["project"]["version"], "2026.12.14-rel.1");
    assert_eq!(info.file_version, "2026.12.14");
    assert_eq!(info.product_version, "2026.12.14");
    Ok(())
}

#[test]
fn uninstaller_metadata_uses_project_version_and_configured_name() -> anyhow::Result<()> {
    let config: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../examples/custom-skin/installer_config.json"
    ))?;
    let info = uninstaller_version_info(&config, "uninst.exe");
    assert_eq!(info.file_version, "2026.12.14");
    assert_eq!(info.original_filename, "uninst.exe");
    assert_eq!(info.file_description, "Prism Studio Uninstaller");
    assert_eq!(info.company_name.as_deref(), Some("Prism Studio Labs"));
    Ok(())
}

#[test]
fn uninstaller_name_rejects_directory_components() {
    assert!(validate_output_filename("uninst.exe", "test").is_ok());
    assert!(validate_output_filename("runtime/uninst.exe", "test").is_err());
    assert!(validate_output_filename("..\\uninst.exe", "test").is_err());
}

/// The uninstaller goes first, and the installation directory follows it out
/// only when the uninstall left nothing else behind.
#[test]
fn the_uninstaller_is_deleted_and_the_empty_directory_follows_it() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let directory = temp.path().join("installed");
    std::fs::create_dir(&directory)?;
    let uninstaller = directory.join("uninst.exe");
    std::fs::write(&uninstaller, b"uninstaller")?;
    // A file the user put in the installation directory, which is the one
    // thing that keeps the directory itself alive: the same promise the
    // manifest cleanup makes.
    let kept = directory.join("notes.txt");
    std::fs::write(&kept, b"kept")?;

    cleanup_after_uninstall(&directory, &uninstaller);

    assert!(!uninstaller.exists(), "the uninstaller is gone");
    assert!(
        directory.exists(),
        "a directory still holding a user file stays where it is"
    );

    // Nothing is left to keep it, so the same call takes the directory too.
    std::fs::remove_file(&kept)?;
    cleanup_after_uninstall(&directory, &uninstaller);
    assert!(
        !directory.exists(),
        "an empty directory goes with the uninstaller"
    );
    Ok(())
}

#[test]
fn runtime_modes_select_distinct_layout_lists() -> anyhow::Result<()> {
    let config: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../examples/custom-skin/installer_config.json"
    ))?;
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Installer, 0)?,
        "layouts/welcome.json"
    );
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Uninstaller, 0)?,
        "layouts/uninstall.json"
    );
    Ok(())
}

#[test]
fn a_page_role_finds_the_page_that_holds_it() {
    let config = serde_json::json!({
        "wizard": {
            "pages": [
                {"id": "licence", "layout": "layouts/licence.json"},
                {"id": "options", "layout": "layouts/options.json"},
                {"id": "task", "layout": "layouts/installing.json", "role": "progress"},
                {"id": "done", "layout": "layouts/finish.json", "role": "finish"}
            ]
        }
    });
    // The task reports on the page that says so, not on the second one.
    assert_eq!(
        runtime_page_index_for_role(&config, RuntimeMode::Installer, "progress"),
        Some(2)
    );
    assert_eq!(
        runtime_page_index_for_role(&config, RuntimeMode::Installer, "finish"),
        Some(3)
    );
}

#[test]
fn a_page_list_without_roles_keeps_its_positions() {
    let config = serde_json::json!({
        "wizard": {
            "pages": [
                {"layout": "layouts/welcome.json"},
                {"layout": "layouts/installing.json"},
                {"layout": "layouts/finish.json"}
            ]
        }
    });
    assert_eq!(
        runtime_page_index_for_role(&config, RuntimeMode::Installer, "progress"),
        Some(1)
    );
    assert_eq!(
        runtime_page_index_for_role(&config, RuntimeMode::Installer, "finish"),
        Some(2)
    );
    // One page has nowhere to report to and nothing to finish.
    let single = serde_json::json!({
        "wizard": { "pages": [{"layout": "layouts/welcome.json"}] }
    });
    assert_eq!(
        runtime_page_index_for_role(&single, RuntimeMode::Installer, "progress"),
        None
    );
    assert_eq!(
        runtime_page_index_for_role(&single, RuntimeMode::Installer, "finish"),
        None
    );
}

/// The pages the cases below walk, with the ids a page hook addresses.
fn hook_pages() -> Vec<serde_json::Value> {
    serde_json::json!([
        {"id": "welcome", "layout": "layouts/welcome.json"},
        {"id": "licence", "layout": "layouts/licence.json"},
        {"id": "options", "layout": "layouts/options.json"},
        {"id": "tasks", "layout": "layouts/tasks.json", "role": "progress"}
    ])
    .as_array()
    .cloned()
    .unwrap_or_default()
}

/// What a page hook answered: a page it named, nothing, or a failure.
fn named(id: &str) -> anyhow::Result<Option<String>> {
    Ok(Some(id.to_string()))
}

fn silent() -> anyhow::Result<Option<String>> {
    Ok(None)
}

fn failed() -> anyhow::Result<Option<String>> {
    Err(anyhow::anyhow!("scripts/pages.rhai failed: no page"))
}

#[test]
fn a_page_hook_sends_the_wizard_to_the_page_it_names() {
    // The hook skips the licence page from the welcome page.
    let (target, trouble) = forward_page(&hook_pages(), 0, named("options"));
    assert_eq!(target, Some(2));
    assert!(trouble.is_none());
    // A page the hook says nothing about keeps the declared order.
    let (target, trouble) = forward_page(&hook_pages(), 2, silent());
    assert_eq!(target, Some(3));
    assert!(trouble.is_none());
}

/// A hook that names a page the project does not declare, or the page the
/// wizard is already on, is a mistake: the wizard says so and walks on, so
/// that a project's bug never traps the person running it.
#[test]
fn a_page_hook_that_names_no_page_keeps_the_declared_order() {
    for chosen in [named("nothing"), named("welcome"), failed()] {
        let (target, trouble) = forward_page(&hook_pages(), 0, chosen);
        assert_eq!(
            target,
            Some(1),
            "the wizard did not fall back to the next page"
        );
        assert!(
            matches!(trouble, Some(MoveTrouble::Hook(_))),
            "the hook's mistake was not reported"
        );
    }
}

/// The last declared page is the end of the walk, and the wizard says so
/// rather than moving somewhere the project never declared.
#[test]
fn the_end_of_the_declared_order_is_an_end() {
    let (target, trouble) = forward_page(&hook_pages(), 3, silent());
    assert_eq!(target, None);
    assert!(matches!(trouble, Some(MoveTrouble::End(_))));
    // A hook that names a page still moves the wizard from the last one.
    let (target, trouble) = forward_page(&hook_pages(), 3, named("licence"));
    assert_eq!(target, Some(1));
    assert!(trouble.is_none());
}

#[test]
fn a_page_id_finds_the_page_that_carries_it() {
    assert_eq!(page_index_of_id(&hook_pages(), "options"), Some(2));
    assert_eq!(page_index_of_id(&hook_pages(), "tasks"), Some(3));
    assert_eq!(page_index_of_id(&hook_pages(), "nothing"), None);
    assert_eq!(page_id(&hook_pages(), 1), "licence");
    // A page a project gave no id is not one a hook can name.
    let anonymous = serde_json::json!([{"layout": "layouts/a.json"}]);
    assert_eq!(page_id(anonymous.as_array().unwrap(), 0), "");
}

#[test]
fn out_of_range_pages_fall_back_to_the_first_layout() -> anyhow::Result<()> {
    let config: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../examples/custom-skin/installer_config.json"
    ))?;
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Installer, 1)?,
        "layouts/installing.json"
    );
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Installer, 2)?,
        "layouts/finish.json"
    );
    // Past the end of the list, the first page is the safe fallback.
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Installer, 9)?,
        "layouts/welcome.json"
    );
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Uninstaller, 1)?,
        "layouts/uninstalling.json"
    );
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Uninstaller, 7)?,
        "layouts/uninstall.json"
    );
    assert_eq!(runtime_page_count(&config, RuntimeMode::Installer), 3);
    assert_eq!(runtime_page_count(&config, RuntimeMode::Uninstaller), 3);
    Ok(())
}

#[test]
fn initial_interaction_seeds_defaults_from_json_pages() -> anyhow::Result<()> {
    let config = serde_json::json!({
        "install": { "default_path": "C:\\Program Files\\Demo" },
        "shortcuts": { "desktop_default": true },
        "wizard": {
            "pages": [
                { "id": "welcome", "layout": "layouts/welcome.json" }
            ]
        }
    });
    let mut files = HashMap::new();
    files.insert(
        "installer_config.json".to_string(),
        serde_json::to_vec(&config)?,
    );
    files.insert(
        "layouts/welcome.json".to_string(),
        br#"{
            "width": 680,
            "height": 440,
            "body": [
                { "type": "input", "id": "editDir", "bind": "install_path" },
                { "type": "checkbox", "id": "chkDesktop", "bind": "desktop_shortcut", "label": "Desktop" }
            ]
        }"#
        .to_vec(),
    );
    let interaction = initial_interaction(&files, RuntimeMode::Installer)?;
    assert_eq!(
        interaction
            .text_input_values
            .get("editDir")
            .map(String::as_str),
        Some("C:\\Program Files\\Demo")
    );
    assert_eq!(interaction.checkbox_states.get("chkDesktop"), Some(&true));
    Ok(())
}

#[test]
fn a_built_in_step_clears_a_script_step_text() {
    // The built-in steps name themselves from the locale table, so text a
    // project script published must not survive into them.
    let mut interaction = InteractionState {
        status_text: Some("Extracting archive files".to_string()),
        status_key: Some("status.checking_processes".to_string()),
        progress: Some(2),
        ..Default::default()
    };
    interaction.begin_step(150, "status.deploying");
    assert_eq!(interaction.status_text, None);
    assert_eq!(interaction.status_key.as_deref(), Some("status.deploying"));
    // Progress is clamped, so a script cannot push the bar past its end.
    assert_eq!(interaction.progress, Some(100));
}

#[test]
fn inspects_custom_skin_project_without_dpi_warnings() -> anyhow::Result<()> {
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("examples")
        .join("custom-skin");
    let payload = project.join("payload").join("app.7z");
    if !payload.is_file() {
        eprintln!(
            "skipping custom-skin inspection: {} is absent; example payloads are not tracked",
            payload.display()
        );
        return Ok(());
    }
    let summary = inspect_project(project)?;
    assert_eq!(summary.project_name, "Prism Studio");
    assert_eq!(summary.project_version, "2026.12.14-rel.1");
    assert_eq!(summary.file_version, "2026.12.14");
    assert_eq!(summary.payload_format, PayloadFormat::SevenZip);
    assert_eq!(summary.ui_renderer, "gpui");
    assert_eq!(summary.layout_format, "json");
    assert_eq!(summary.uninstaller_name, "uninst.exe");
    assert_eq!(
        summary.default_install_path.as_deref(),
        Some("C:\\Program Files\\PrismStudio")
    );
    assert_eq!(
        summary
            .uninstaller_icon
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str()),
        Some("uninst.ico")
    );
    assert!(summary.payload_size > 100 * 1024 * 1024);
    assert!(summary.warnings.is_empty(), "{:?}", summary.warnings);
    Ok(())
}

#[test]
fn config_overrides_preserve_existing_scalar_types_and_create_custom_sections() -> anyhow::Result<()>
{
    let mut config = serde_json::json!({
        "project": {
            "name": "Prism Studio",
            "version": "1.0.0"
        },
        "install": {
            "require_admin": true,
            "required_space_mb": 500
        }
    });
    let overrides = vec![
        crate::parse_config_override("project.version=2026.9")?,
        crate::parse_config_override("project.comments=ch:sem-151502")?,
        crate::parse_config_override("install.require_admin=false")?,
        crate::parse_config_override("install.required_space_mb=750")?,
        crate::parse_config_override("tap.channel=sem-151502")?,
        crate::parse_config_override("tap.ver_code=2026092202")?,
        crate::parse_config_override("tap.flags.canary=json:true")?,
    ];
    crate::builder::apply_config_overrides(&mut config, &overrides)?;

    assert_eq!(config["project"]["version"], serde_json::json!("2026.9"));
    assert_eq!(
        config["project"]["comments"],
        serde_json::json!("ch:sem-151502")
    );
    assert_eq!(config["install"]["require_admin"], serde_json::json!(false));
    assert_eq!(
        config["install"]["required_space_mb"],
        serde_json::json!(750)
    );
    assert_eq!(config["tap"]["channel"], serde_json::json!("sem-151502"));
    assert_eq!(config["tap"]["ver_code"], serde_json::json!("2026092202"));
    assert_eq!(config["tap"]["flags"]["canary"], serde_json::json!(true));

    assert!(crate::parse_config_override("missing_equals").is_err());
    assert!(crate::parse_config_override("project..version=1").is_err());
    Ok(())
}
