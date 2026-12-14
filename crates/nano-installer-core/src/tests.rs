use super::builder::{
    BundleContents, installer_version_info, locale_scale_warnings, pack_project,
    pack_project_with_progress, read_project_config, uninstaller_bundle_contents,
    uninstaller_version_info,
};
use super::{
    BUNDLE_MAGIC, BUNDLE_VERSION, BundleIndex, COLORREF, DialogKind, DialogState, DpiContext,
    DpiSettings, FOOTER_MAGIC, FieldState, FlowAxis, FlowItem, FocusRegion, ImageLayer, Insets,
    InteractionState, LayerRect, LayoutContext, LayoutOutput, LiveRegionKind, MoveTrouble, POINT,
    PayloadFormat, RuntimeMode, RuntimeUi, TextAlignment, TextHit, TextInputRegion, TextSnapshot,
    WindowAction, anchored_left, anchored_top, button_enabled, button_image, byte_index,
    caret_layer, centered_bounds, clamped_bounds, cleanup_after_uninstall, composition_points,
    container_intrinsic_size, contrast, control_name, cross_alignment, cross_alignment_for_item,
    disk_free_bytes, disk_root, field_state, flow_axis, flow_item_for_node, flow_widths,
    format_size_bytes, forward_page, initial_interaction, insets_for_node, inspect_project,
    load_layout, main_alignment, mask_matches, measure_layout_text_width, next_focus_index,
    next_reachable_focus_index, page_id, page_index_of_id, parse_bundle, parse_color,
    parse_image_style, parse_text_runs, pick_directory_target, push_action, push_border_layer,
    push_hover_region, push_node_border, push_node_text, query_disk_free_bytes, render_flow,
    render_flow_item, render_progress_bar, resolve_asset_path, resolve_link_target,
    resolve_value_source, resolved_text_for_node, restore_snapshot, runtime_layout_path_at,
    runtime_page_count, runtime_page_index_for_role, scale_value, selection_layers, size_attribute,
    validate_output_filename, word_end_after, word_range, word_start_before, wrap_lines, wraps,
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
        br#"{"project":{"name":"Marked"},"resources":{"payload_file":"payload/app.7z"},"wizard":{"pages":[{"layout":"layouts/config.xml"}]}}"#,
    );
    std::fs::write(project.join("installer_config.json"), &config)?;
    std::fs::write(
        project.join("layouts/config.xml"),
        br#"<Page width="720" height="450" />"#,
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
        br#"{"project":{"name":"Icons"},"output":{"installer_icon":"assets/logo.ico","uninstaller_icon":"assets/uninst.ico"},"resources":{"payload_file":"payload/app.7z"},"wizard":{"pages":[{"layout":"layouts/config.xml"}]}}"#,
    )?;
    std::fs::write(
        project.join("layouts/config.xml"),
        br#"<Page width="720" height="450" />"#,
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
        br#"{"project":{"name":"Scoped"},"resources":{"payload_file":"payload/app.7z"},"wizard":{"pages":[{"layout":"layouts/config.xml"}],"uninstall_pages":[{"layout":"layouts/uninstall.xml"}]}}"#,
    )?;
    std::fs::write(
        project.join("layouts/config.xml"),
        br#"<Page width="720" height="450" background-image="assets/install_only.png" />"#,
    )?;
    std::fs::write(
        project.join("layouts/uninstall.xml"),
        br#"<Page width="720" height="450" background-image="assets/used.png" />"#,
    )?;
    std::fs::write(project.join("assets/install_only.png"), b"png")?;
    std::fs::write(project.join("assets/used.png"), b"png")?;
    std::fs::write(project.join("assets/used@2x.png"), b"png")?;
    std::fs::write(project.join("assets/never_named.png"), b"png")?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let config = read_project_config(project)?;
    let contents = uninstaller_bundle_contents(project, &config)?;
    let packed = pack_project_with_progress(project, Vec::new(), None, false, contents, |_| {})?;
    let files = parse_bundle(&packed)?;
    // What the uninstall page names travels, and the high-DPI pair with it.
    assert!(files.contains_key("layouts/uninstall.xml"));
    assert!(files.contains_key("assets/used.png"));
    assert!(files.contains_key("assets/used@2x.png"));
    // The installer's own page and picture, and one nothing names, stay out.
    assert!(!files.contains_key("layouts/config.xml"));
    assert!(!files.contains_key("assets/install_only.png"));
    assert!(!files.contains_key("assets/never_named.png"));

    // The setup can open every page, so it still carries all of them.
    let setup = parse_bundle(&pack_project(project, None)?)?;
    assert!(setup.contains_key("layouts/config.xml"));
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
        br#"{"resources":{"payload_file":"payload/app.7z"},"wizard":{"pages":[{"layout":"layouts/config.xml"}]}}"#,
    )?;
    std::fs::write(
        project.join("layouts/config.xml"),
        br#"<Page width="720" height="450" />"#,
    )?;
    std::fs::write(project.join("assets/background.png"), b"png")?;
    std::fs::write(project.join("locales/zh-CN.json"), b"{}")?;
    std::fs::create_dir(project.join("payload"))?;
    std::fs::write(project.join("payload/app.7z"), b"payload")?;

    let packed = pack_project(project, None)?;
    let files = parse_bundle(&packed)?;

    assert_eq!(files.len(), 5);
    assert!(files.contains_key("installer_config.json"));
    assert!(files.contains_key("layouts/config.xml"));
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
    std::fs::write(project.join("layouts/config.xml"), b"layout")?;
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
    assert!(ui.contains_key("layouts/config.xml"));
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
    std::fs::write(project.join("layouts/config.xml"), b"layout")?;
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
    assert_eq!(index.read_file("layouts/config.xml")?, b"layout");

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
    std::fs::write(project.join("layouts/config.xml"), b"layout")?;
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
fn image_style_supports_plain_path_destination_and_fade() {
    let plain = parse_image_style("assets/button.png");
    assert_eq!(plain.source, "assets/button.png");
    assert!(plain.destination.is_none());
    assert_eq!(plain.alpha, 255);

    let styled = parse_image_style("file='assets/button.png' dest='7,7,27,27' fade='160'");
    let destination = styled.destination.unwrap();
    assert_eq!(styled.source, "assets/button.png");
    assert_eq!(
        (
            destination.left,
            destination.top,
            destination.width,
            destination.height
        ),
        (7, 7, 20, 20)
    );
    assert_eq!(styled.alpha, 160);
}

#[test]
fn dpi_asset_resolution_prefers_requested_density_and_falls_back() {
    let mut files = HashMap::new();
    files.insert("assets/logo.png".to_string(), Vec::new());
    files.insert("assets/logo@2x.png".to_string(), Vec::new());
    files.insert("assets/base-only.png".to_string(), Vec::new());

    assert_eq!(
        resolve_asset_path(&files, "assets/logo.png", false),
        Some("assets/logo.png")
    );
    assert_eq!(
        resolve_asset_path(&files, "assets/logo.png", true),
        Some("assets/logo@2x.png")
    );
    assert_eq!(
        resolve_asset_path(&files, "assets/logo@2x.png", false),
        Some("assets/logo.png")
    );
    assert_eq!(
        resolve_asset_path(&files, "assets/base-only.png", true),
        Some("assets/base-only.png")
    );
}

#[test]
fn dpi_scaling_rounds_layout_coordinates() {
    assert_eq!(scale_value(720, 1.5), 1080);
    assert_eq!(scale_value(13, 1.5), 20);
    assert_eq!(scale_value(-3, 2.0), -6);
}

#[test]
fn bottom_hbox_distributes_fixed_and_flexible_items() {
    let widths = flow_widths(
        &[
            FlowItem {
                fixed_width: None,
                flex_grow: 1.0,
                flex_shrink: 1.0,
                min_width: 0,
                flex_basis: 0,
            },
            FlowItem {
                fixed_width: None,
                flex_grow: 1.0,
                flex_shrink: 1.0,
                min_width: 0,
                flex_basis: 0,
            },
            FlowItem {
                fixed_width: Some(184),
                flex_grow: 0.0,
                flex_shrink: 0.0,
                min_width: 0,
                flex_basis: 0,
            },
        ],
        640,
        32,
    );
    assert_eq!(widths, [196, 196, 184]);
}

#[test]
fn hbox_shrinks_text_before_fixed_button() {
    let widths = flow_widths(
        &[
            FlowItem {
                fixed_width: Some(500),
                flex_grow: 1.0,
                flex_shrink: 1.0,
                min_width: 0,
                flex_basis: 0,
            },
            FlowItem {
                fixed_width: None,
                flex_grow: 1.0,
                flex_shrink: 1.0,
                min_width: 0,
                flex_basis: 0,
            },
            FlowItem {
                fixed_width: Some(184),
                flex_grow: 0.0,
                flex_shrink: 0.0,
                min_width: 0,
                flex_basis: 0,
            },
        ],
        640,
        32,
    );
    assert_eq!(widths, [392, 0, 184]);
}

#[test]
fn a_border_layer_paints_a_ring_and_leaves_the_center_empty() {
    let mut layers = Vec::new();
    push_border_layer(
        &mut layers,
        LayerRect {
            left: 10,
            top: 20,
            width: 12,
            height: 12,
        },
        "#FF00C4B2",
        2,
        0,
    )
    .expect("border draws");
    assert_eq!(layers.len(), 1);
    let layer = &layers[0];
    assert_eq!(
        (layer.left, layer.top, layer.width, layer.height),
        (10, 20, 12, 12)
    );
    let alpha_at = |x: usize, y: usize| layer.image.pixels[(y * 12 + x) * 4 + 3];
    // Edge pixels are painted, the interior is untouched.
    assert_eq!(alpha_at(0, 0), 255);
    assert_eq!(alpha_at(11, 11), 255);
    assert_eq!(alpha_at(6, 6), 0);
    assert_eq!(alpha_at(2, 5), 0);

    // A control with no `border-color` must not add any layer at all.
    let document = roxmltree::Document::parse(r#"<Page><Box width="10" height="10" /></Page>"#)
        .expect("layout parses");
    let box_node = document
        .descendants()
        .find(|node| node.has_tag_name("Box"))
        .expect("box exists");
    let files = HashMap::new();
    let translations = HashMap::new();
    let config = serde_json::json!({});
    let interaction = InteractionState::default();
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &translations,
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let mut layers = Vec::new();
    push_node_border(
        box_node,
        LayerRect {
            left: 0,
            top: 0,
            width: 10,
            height: 10,
        },
        &context,
        &mut layers,
    )
    .expect("no border is not an error");
    assert!(layers.is_empty());
}

/// A layout and the translation table a dialog test needs.
fn dialog_fixture() -> (HashMap<String, Vec<u8>>, serde_json::Value) {
    let config = serde_json::json!({
        "ui": { "dialog_layout": "layouts/msgBox.xml" },
        "resources": { "locales_dir": "locales" },
        "wizard": { "pages": [{ "layout": "layouts/page.xml" }] }
    });
    let mut files = HashMap::new();
    files.insert(
        "installer_config.json".to_string(),
        serde_json::to_vec(&config).expect("config serialises"),
    );
    files.insert(
        "layouts/page.xml".to_string(),
        br##"<Page width="720" height="450" background="#FF000000" />"##.to_vec(),
    );
    files.insert(
        "layouts/msgBox.xml".to_string(),
        br##"<Page width="400" height="230" background="#FF2A3844" border-radius="16">
             <Label id="lblMsg" text="placeholder" value-source="dialog:message" width="336" height="24" />
             <Button id="btnCancel" action="dialog_cancel" visible-with="dismiss"
                     text="@cancel" value-source="dialog:dismiss" width="160" height="40" />
             <Button id="btnOK" action="dialog_ok" text="@ok" value-source="dialog:accept"
                     width="160" height="40" />
           </Page>"##
            .to_vec(),
    );
    files.insert(
        "locales/zh-CN.json".to_string(),
        br##"{"ok":"Exit","cancel":"Keep going","close_confirm_message":"Leave the wizard?"}"##
            .to_vec(),
    );
    (files, config)
}

/// A dialog card whose two buttons are placed where a case can click them.
///
/// The shipped layout is a flow of spacers, which is right for a product and
/// unusable for a test that has to know where a button is: the two buttons
/// here sit on one line at fixed coordinates.
const CARD: &str = r##"<Page width="400" height="180" background="#FF2A3844">
  <Label id="lblMsg" text="@ok" value-source="dialog:message"
     position="absolute" left="20" top="20" width="360" height="60" wrap="true" />
  <Button id="btnNo" action="dialog_cancel" visible-with="dismiss"
      text="@cancel" value-source="dialog:dismiss"
      position="absolute" left="40" top="120" width="140" height="36" />
  <Button id="btnYes" action="dialog_ok"
      text="@ok" value-source="dialog:accept"
      position="absolute" left="220" top="120" width="140" height="36" />
</Page>"##;

/// The interaction state with a dialog open, which is what makes a layout
/// render its dialog branch.
fn interaction_with_dialog(dialog: DialogState) -> InteractionState {
    InteractionState {
        dialog: Some(dialog),
        ..Default::default()
    }
}

fn notice() -> DialogState {
    DialogState {
        kind: DialogKind::Notice,
        title: String::new(),
        message: "Everything finished".to_string(),
        accept_label: "OK".to_string(),
        dismiss_label: String::new(),
        buttons: Vec::new(),
    }
}

fn close_question() -> DialogState {
    DialogState {
        kind: DialogKind::CloseConfirm,
        title: String::new(),
        message: "Leave the wizard?".to_string(),
        accept_label: "Exit".to_string(),
        dismiss_label: "Keep going".to_string(),
        buttons: Vec::new(),
    }
}

#[test]
fn a_dialog_is_drawn_over_the_page_and_centred() -> anyhow::Result<()> {
    let (files, _) = dialog_fixture();
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction_with_dialog(close_question()),
        RuntimeMode::Installer,
        None,
    )?;
    let dialog = ui.dialog.expect("the layout reported a dialog");

    // The question is drawn with the dialog's own text, not the placeholder
    // the layout was authored with.
    let question = ui
        .overlay_texts
        .iter()
        .map(visible_text)
        .any(|text| text == "Leave the wizard?");
    assert!(question, "the dialog question was not drawn");

    // A dialog smaller than its page is centred inside it, so its own layout
    // can use the ordinary coordinate system.
    let expected_left = (720 - 400) / 2;
    let expected_top = (450 - 230) / 2;
    assert!(
        dialog
            .actions
            .iter()
            .any(|region| region.left >= expected_left && region.top >= expected_top)
    );
    for region in &dialog.actions {
        assert!(region.left >= expected_left && region.right <= 720 - expected_left);
        assert!(region.top >= expected_top && region.bottom <= 450 - expected_top);
    }
    Ok(())
}

/// A question a project script asks is drawn with both of its answers, in
/// the words the script and the locale give it.
///
/// `ask_yes_no` waits for the answer, so the card it waits on has to carry
/// both buttons: a question whose second answer was not drawn would leave
/// the script with one answer and no way to give the other.
#[test]
fn a_question_a_script_asks_is_drawn_with_both_of_its_answers() -> anyhow::Result<()> {
    let (mut files, _) = dialog_fixture();
    files.insert("layouts/msgBox.xml".to_string(), CARD.as_bytes().to_vec());
    let question = DialogState {
        kind: DialogKind::Question,
        title: String::new(),
        message: "Install this product?".to_string(),
        accept_label: "Yes".to_string(),
        dismiss_label: "No".to_string(),
        buttons: Vec::new(),
    };
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction_with_dialog(question),
        RuntimeMode::Installer,
        None,
    )?;
    let dialog = ui.dialog.expect("the layout reported a dialog");
    let yes = dialog
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::DialogOk))
        .context("the question drew no button that agrees")?;
    let no = dialog
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::DialogCancel))
        .context("the question drew no button that refuses")?;
    // The card is centred on the 720x450 page, which puts the button the
    // layout places at 220,120 inside the card at 220 + 160, 120 + 135.
    assert_eq!((yes.left, yes.top), (380, 255));
    assert_eq!((no.left, no.top), (200, 255));
    let words: Vec<String> = ui.overlay_texts.iter().map(visible_text).collect();
    assert!(
        words.contains(&"Install this product?".to_string()),
        "the question the script asked is not what the card shows: {words:?}"
    );
    assert!(
        words.contains(&"Yes".to_string()) && words.contains(&"No".to_string()),
        "the two answers are not the words the script gave them: {words:?}"
    );
    Ok(())
}

#[test]
fn a_dialog_button_answers_with_its_own_action() -> anyhow::Result<()> {
    let (files, _) = dialog_fixture();
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction_with_dialog(close_question()),
        RuntimeMode::Installer,
        None,
    )?;
    let dialog = ui.dialog.expect("the layout reported a dialog");
    assert!(
        dialog
            .actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::DialogOk))
    );
    assert!(
        dialog
            .actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::DialogCancel))
    );
    Ok(())
}

#[test]
fn a_notice_hides_the_secondary_button() -> anyhow::Result<()> {
    // A notice has only one answer, so the layout's cancel button is not
    // drawn and cannot be clicked. That is how one dialog layout serves both
    // a question and a notice.
    let (files, _) = dialog_fixture();
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction_with_dialog(notice()),
        RuntimeMode::Installer,
        None,
    )?;
    let dialog = ui.dialog.expect("the layout reported a dialog");
    assert!(
        !dialog
            .actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::DialogCancel))
    );
    assert!(
        dialog
            .actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::DialogOk))
    );

    // The close question draws it again.
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction_with_dialog(close_question()),
        RuntimeMode::Installer,
        None,
    )?;
    let dialog = ui.dialog.expect("the layout reported a dialog");
    assert!(
        dialog
            .actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::DialogCancel))
    );
    Ok(())
}

#[test]
fn a_page_without_a_dialog_draws_no_overlay() -> anyhow::Result<()> {
    let (files, _) = dialog_fixture();
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &InteractionState::default(),
        RuntimeMode::Installer,
        None,
    )?;
    assert!(ui.dialog.is_none());
    assert!(ui.overlay_layers.is_empty());
    assert!(ui.overlay_texts.is_empty());
    Ok(())
}

#[test]
fn a_project_without_a_dialog_layout_still_opens() -> anyhow::Result<()> {
    // A project that ships no dialog layout keeps working: the page draws on
    // its own and the caller falls back to closing without asking.
    let (mut files, _) = dialog_fixture();
    files.remove("layouts/msgBox.xml");
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction_with_dialog(close_question()),
        RuntimeMode::Installer,
        None,
    )?;
    assert!(ui.dialog.is_none());
    assert!(ui.overlay_layers.is_empty());
    Ok(())
}

#[test]
fn the_example_dialog_places_its_message_and_both_buttons() -> anyhow::Result<()> {
    // The example's own dialog layout, so a change to either the layout or
    // the flow measurement that drops a percentage-sized row shows up here
    // rather than only on screen.
    let (mut files, _) = dialog_fixture();
    files.insert(
        "layouts/msgBox.xml".to_string(),
        include_bytes!("../../../examples/custom-skin/layouts/msgBox.xml").to_vec(),
    );
    files.insert(
        "assets/btn_dialog.png".to_string(),
        include_bytes!("../../../examples/custom-skin/assets/btn_dialog.png").to_vec(),
    );
    files.insert(
        "assets/btn_dialog_primary.png".to_string(),
        include_bytes!("../../../examples/custom-skin/assets/btn_dialog_primary.png").to_vec(),
    );
    // The example's own translations, read the way the runtime reads them
    // when it opens the question.
    let locale: HashMap<String, String> = serde_json::from_slice(include_bytes!(
        "../../../examples/custom-skin/locales/zh-CN.json"
    ))?;
    let question = locale
        .get("close_confirm_message")
        .context("the locale has no close question")?
        .clone();
    let dialog = DialogState {
        kind: DialogKind::CloseConfirm,
        title: String::new(),
        message: question.clone(),
        accept_label: locale.get("ok").cloned().unwrap_or_default(),
        dismiss_label: locale.get("cancel").cloned().unwrap_or_default(),
        buttons: Vec::new(),
    };
    files.insert(
        "locales/zh-CN.json".to_string(),
        include_bytes!("../../../examples/custom-skin/locales/zh-CN.json").to_vec(),
    );
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction_with_dialog(dialog),
        RuntimeMode::Installer,
        None,
    )?;

    // The question is one wrapped line with real height, not a collapsed
    // row, and it sits above the buttons.
    let message = ui
        .overlay_texts
        .iter()
        .find(|layer| visible_text(layer) == question)
        .with_context(|| format!("the dialog question {question:?} was not drawn"))?;
    assert!(
        message.height > 0,
        "the question was laid out with no height"
    );
    assert!(
        message.width > 0 && message.left > 0,
        "the question was not placed inside the dialog"
    );

    // Both answers are drawn, and they are side by side rather than stacked
    // on top of each other.
    let dialog = ui.dialog.expect("the layout reported a dialog");
    let ok = dialog
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::DialogOk))
        .context("no accept button")?;
    let cancel = dialog
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::DialogCancel))
        .context("no dismiss button")?;
    assert!(ok.right > ok.left && ok.bottom > ok.top);
    assert!(cancel.right > cancel.left && cancel.bottom > cancel.top);
    assert!(
        cancel.right <= ok.left || ok.right <= cancel.left,
        "the dialog buttons overlap: cancel={}..{} and accept={}..{}",
        cancel.left,
        cancel.right,
        ok.left,
        ok.right
    );
    // The question is not covered by its own answers.
    assert!(
        message.top + message.height <= ok.top.max(cancel.top),
        "the question overlaps the buttons"
    );
    Ok(())
}

/// The dialog answers have to stay inside the card around them.
///
/// The question a dialog shows comes from the product's own translations,
/// so a longer sentence wraps onto another line. The card used to be a
/// fixed height with the answers flush against its bottom edge, which a
/// two-line question pushed out through the frame. Every shipped locale is
/// checked here, because the ones with the longest sentences are exactly
/// the ones that only break on a user's machine.
#[test]
fn every_shipped_question_keeps_its_answers_inside_the_card() -> anyhow::Result<()> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/custom-skin");
    let layout = std::fs::read(project.join("layouts/msgBox.xml"))?;
    let mut checked = 0;
    for entry in std::fs::read_dir(project.join("locales"))? {
        let path = entry?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let locale_name = path
            .file_stem()
            .and_then(|value| value.to_str())
            .context("locale file name is not Unicode")?
            .to_string();
        // The example's own translations, read the way the runtime reads
        // them when it opens the question.
        let locale: HashMap<String, String> = serde_json::from_slice(&std::fs::read(&path)?)?;
        let (mut files, _) = dialog_fixture();
        files.insert("layouts/msgBox.xml".to_string(), layout.clone());
        files.insert(
            "assets/btn_dialog.png".to_string(),
            std::fs::read(project.join("assets/btn_dialog.png"))?,
        );
        files.insert(
            "assets/btn_dialog_primary.png".to_string(),
            std::fs::read(project.join("assets/btn_dialog_primary.png"))?,
        );
        files.insert(format!("locales/{locale_name}.json"), std::fs::read(&path)?);
        let dialog = DialogState {
            kind: DialogKind::CloseConfirm,
            title: String::new(),
            message: locale
                .get("close_confirm_message")
                .cloned()
                .unwrap_or_default(),
            accept_label: locale.get("ok").cloned().unwrap_or_default(),
            dismiss_label: locale.get("cancel").cloned().unwrap_or_default(),
            buttons: Vec::new(),
        };
        let ui = load_layout(
            &files,
            DpiContext {
                scale: 1.0,
                use_2x: false,
            },
            &locale_name,
            None,
            &interaction_with_dialog(dialog),
            RuntimeMode::Installer,
            None,
        )?;

        let question = ui
            .overlay_texts
            .iter()
            .find(|layer| layer.wrap)
            .with_context(|| format!("{locale_name}: the question was not drawn"))?;
        assert!(
            question.height > 0,
            "{locale_name}: the question was laid out with no height"
        );

        // The card is the fill the layout paints behind its controls.
        let card = ui
            .overlay_layers
            .iter()
            .find(|layer| layer.width == 400)
            .with_context(|| format!("{locale_name}: the dialog card was not drawn"))?;
        let regions = ui.dialog.expect("the layout reported a dialog");
        let ok = regions
            .actions
            .iter()
            .find(|region| matches!(region.action, WindowAction::DialogOk))
            .with_context(|| format!("{locale_name}: no accept button"))?;
        let cancel = regions
            .actions
            .iter()
            .find(|region| matches!(region.action, WindowAction::DialogCancel))
            .with_context(|| format!("{locale_name}: no dismiss button"))?;
        let answers_top = ok.top.min(cancel.top);
        let answers_bottom = ok.bottom.max(cancel.bottom);

        // The reported bug: the answers sat on the card's bottom edge, so
        // the space below them was the border rather than a margin.
        assert!(
            card.top + card.height - answers_bottom >= 16,
            "{locale_name}: the answers are flush with the card bottom \
             (card ends at {}, answers end at {answers_bottom})",
            card.top + card.height
        );
        // Both answers are inside the card horizontally too.
        for region in &regions.actions {
            assert!(
                region.left >= card.left && region.right <= card.left + card.width,
                "{locale_name}: an answer is outside the card horizontally"
            );
        }
        // A wrapped question never runs into the answers below it, and a
        // taller question makes the card grow instead of moving them down.
        assert!(
            question.top + question.height <= answers_top,
            "{locale_name}: the question overlaps the answers"
        );
        assert!(
            card.height >= 180,
            "{locale_name}: the card dropped below its declared height"
        );
        // The card stays centred on the page it covers.
        let page = (ui.width, ui.height);
        assert_eq!(
            card.left,
            (page.0 - card.width) / 2,
            "{locale_name}: the card is not horizontally centred"
        );
        assert_eq!(
            card.top,
            (page.1 - card.height) / 2,
            "{locale_name}: the card is not vertically centred"
        );
        checked += 1;
    }
    assert!(checked >= 11, "only {checked} locales were checked");
    Ok(())
}

#[test]
fn a_display_scales_the_layout_by_its_own_dpi() {
    let aware = DpiSettings {
        aware: true,
        threshold: 144,
    };
    let base = DpiContext::for_dpi(96, aware);
    assert_eq!(base.scale, 1.0);
    assert!(!base.use_2x);

    // 150% and 200% displays, the two the runtime has to look right on.
    let middle = DpiContext::for_dpi(144, aware);
    assert_eq!(middle.scale, 1.5);
    assert!(middle.use_2x);
    let large = DpiContext::for_dpi(192, aware);
    assert_eq!(large.scale, 2.0);
    assert!(large.use_2x);

    // Below the threshold the 1x artwork is still the sharper choice.
    let just_under = DpiContext::for_dpi(120, aware);
    assert_eq!(just_under.scale, 1.25);
    assert!(!just_under.use_2x);

    // A project that turned scaling off stays on the 96 DPI baseline
    // whichever display it lands on, so the shell does the scaling.
    let unaware = DpiSettings {
        aware: false,
        threshold: 144,
    };
    let off = DpiContext::for_dpi(384, unaware);
    assert_eq!(off.scale, 1.0);
    assert!(!off.use_2x);
}

#[test]
fn a_placed_window_is_pulled_back_inside_its_work_area() {
    let work = (0, 0, 1920, 1080);
    // A suggestion that already fits is left where it is, so a window the
    // user dragged to a second display does not jump back to a corner.
    assert_eq!(
        clamped_bounds(work, 400, 200, 720, 450),
        (400, 200, 720, 450)
    );
    // A window hanging off the right and bottom edges is pulled in.
    assert_eq!(
        clamped_bounds(work, 1800, 1000, 720, 450),
        (1200, 630, 720, 450)
    );
    // A negative suggestion, as a monitor left of the primary produces.
    let left_monitor = (-1920, 0, 0, 1080);
    assert_eq!(
        clamped_bounds(left_monitor, -2000, -50, 720, 450),
        (-1920, 0, 720, 450)
    );
    // A window larger than the work area is shrunk to it rather than
    // sticking out of an edge.
    assert_eq!(
        clamped_bounds(work, 100, 100, 4000, 3000),
        (0, 0, 1920, 1080)
    );
}

#[test]
fn a_window_is_centred_and_clamped_to_its_work_area() {
    // An ordinary desktop: the window sits in the middle.
    assert_eq!(
        centered_bounds((0, 0, 1920, 1080), 720, 450),
        (600, 315, 720, 450)
    );
    // A work area that does not start at the origin, as a second monitor or
    // a taskbar on the left produces, keeps its own offset.
    assert_eq!(
        centered_bounds((-1920, 0, 0, 1040), 720, 450),
        (-1320, 295, 720, 450)
    );
    // A layout larger than the desktop is clamped instead of hanging off an
    // edge. This is the case that used to resolve to the top-left corner.
    assert_eq!(
        centered_bounds((0, 0, 1440, 900), 2880, 1800),
        (0, 0, 1440, 900)
    );
    // Only one axis overflowing still centres the other.
    assert_eq!(
        centered_bounds((0, 0, 1440, 1000), 2000, 400),
        (0, 300, 1440, 400)
    );
}

#[test]
fn action_attributes_map_to_window_actions() {
    let document = roxmltree::Document::parse(
        r#"<Page>
             <Button id="close" action="close_confirm" />
             <Button id="terms" action="open_url:terms_of_service" />
             <Button id="direct" action="open_url:https://example.test/help" />
             <Button id="missing" action="open_url:not_configured" />
             <Button id="browse" action="pick_directory" target="editDir" />
           </Page>"#,
    )
    .expect("layout parses");
    let config = serde_json::json!({
        "links": { "terms_of_service": "https://example.test/terms" }
    });
    let files = HashMap::new();
    let translations = HashMap::new();
    let interaction = InteractionState::default();
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &translations,
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let action_for = |id: &str| {
        let node = document
            .descendants()
            .find(|node| node.attribute("id") == Some(id))
            .expect("control exists");
        let mut actions = Vec::new();
        push_action(
            node,
            LayerRect {
                left: 0,
                top: 0,
                width: 10,
                height: 10,
            },
            &mut actions,
            &mut Vec::new(),
            &context,
        );
        actions.into_iter().next().map(|region| region.action)
    };
    assert!(matches!(
        action_for("close"),
        Some(WindowAction::CloseConfirm)
    ));
    assert!(matches!(
        action_for("terms"),
        Some(WindowAction::OpenLink(ref target)) if target == "https://example.test/terms"
    ));
    assert!(matches!(
        action_for("direct"),
        Some(WindowAction::OpenLink(ref target)) if target == "https://example.test/help"
    ));
    // A key that is not configured stays inert instead of opening nothing.
    assert!(action_for("missing").is_none());
    assert!(matches!(
        action_for("browse"),
        Some(WindowAction::PickDirectory { ref id }) if id == "editDir"
    ));
}

/// A control with no words of its own can still say what it is called.
///
/// The example's buttons draw their labels as artwork, so there is no text
/// for a screen reader to read: the reading the Windows 7 acceptance run
/// took found four buttons that announced nothing at all. `accessible-name`
/// is how a layout says what such a control is, and it wins over the words
/// whenever a control declares both.
#[test]
fn a_control_is_named_by_what_it_declares_when_it_draws_no_words() {
    let config = serde_json::Value::Null;
    let files = HashMap::new();
    let translations = HashMap::from([
        ("install_now".to_string(), "立即安装".to_string()),
        (
            "agree".to_string(),
            "我同意[《协议》](agreement)与[《政策》](policy)".to_string(),
        ),
    ]);
    let interaction = InteractionState::default();
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &translations,
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let layout = roxmltree::Document::parse(
        r##"<Page width="100" height="100">
             <Button id="install" accessible-name="@install_now" position="absolute" left="0" top="0" width="10" height="10" />
             <Button id="painted" text="@agree" linkcolor="#00C4B2" position="absolute" left="0" top="20" width="10" height="10" />
             <Button id="silent" position="absolute" left="0" top="40" width="10" height="10" />
           </Page>"##,
    )
    .expect("layout parses");
    let name_of = |id: &str| {
        let node = layout
            .descendants()
            .find(|node| node.attribute("id") == Some(id))
            .expect("the control is on the page");
        control_name(node, &context)
    };
    // Artwork draws no words, so the layout supplies the ones to read.
    assert_eq!(name_of("install"), "立即安装");
    // A link is drawn as its words, and a client is told those rather than
    // the markup they were written in.
    assert_eq!(name_of("painted"), "我同意《协议》与《政策》");
    // A control that draws nothing and declares nothing stays unnamed, which
    // is what a layout has to notice.
    assert_eq!(name_of("silent"), "");
}

#[test]
fn agreement_links_resolve_through_the_project_links_table() {
    let config: serde_json::Value = serde_json::from_str(
        r#"{"links":{"terms_of_service":"https://example.test/terms","privacy_policy":"https://example.test/privacy"}}"#,
    )
    .expect("config parses");
    let files = HashMap::new();
    let translations = HashMap::new();
    let interaction = InteractionState::default();
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &translations,
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    // The example locales name their links `agreement` and `policy`, so both
    // spellings must reach the configured URLs.
    assert_eq!(
        resolve_link_target("agreement", &context).as_deref(),
        Some("https://example.test/terms")
    );
    assert_eq!(
        resolve_link_target("policy", &context).as_deref(),
        Some("https://example.test/privacy")
    );
    assert_eq!(
        resolve_link_target("terms_of_service", &context).as_deref(),
        Some("https://example.test/terms")
    );
    // Absolute targets bypass the table, and unknown names stay inert.
    assert_eq!(
        resolve_link_target("https://example.test/help", &context).as_deref(),
        Some("https://example.test/help")
    );
    assert!(resolve_link_target("missing", &context).is_none());
}

#[test]
fn pick_directory_falls_back_to_the_layout_text_input() {
    let interaction = InteractionState::default();
    let document = roxmltree::Document::parse(
        r#"<Page>
             <TextInput id="readOnly" readonly="true" />
             <TextInput id="editDir" />
             <Button id="browse" action="pick_directory" />
           </Page>"#,
    )
    .expect("layout parses");
    let button = document
        .descendants()
        .find(|node| node.has_tag_name("Button"))
        .expect("button exists");
    assert_eq!(
        pick_directory_target(button, &interaction).as_deref(),
        Some("editDir")
    );
}

#[test]
fn link_runs_carry_their_target_and_plain_runs_do_not() {
    let runs = parse_text_runs(
        "agree to [Terms](agreement) now",
        COLORREF(0),
        Some(COLORREF(1)),
    );
    assert_eq!(runs.len(), 3);
    assert!(runs[0].link.is_none());
    assert_eq!(runs[1].link.as_deref(), Some("agreement"));
    assert!(runs[2].link.is_none());
}

#[test]
fn agreement_markdown_becomes_colored_visible_runs() {
    let base = parse_color("#CCFFFFFF");
    let link = parse_color("#00C4B2");
    let runs = parse_text_runs(
        "我已阅读并同意[《服务协议》](agreement)＆[《隐私政策》](policy)",
        base,
        Some(link),
    );
    assert_eq!(
        runs.iter().map(|run| run.text.as_str()).collect::<String>(),
        "我已阅读并同意《服务协议》＆《隐私政策》"
    );
    assert_eq!(runs.len(), 4);
    assert_eq!(runs[1].color.0, link.0);
    assert_eq!(runs[3].color.0, link.0);
}

#[test]
fn a_container_measures_the_edge_its_children_are_asked_for() -> anyhow::Result<()> {
    // An HBox stretches its children vertically, so asking it for a height
    // has to report the tallest child height. Reading the children's own
    // cross sizes instead reported the width, which collapsed every row in
    // a dialog: the row was laid out at zero height and its text was lost.
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let translations = HashMap::new();
    let config = serde_json::json!({});
    let interaction = InteractionState::default();
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &translations,
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let document = roxmltree::Document::parse(
        r##"<Page width="400" height="200">
              <HBox width="336" padding="0 32">
                <Label id="lblMsg" text="hi" wrap="true" width="272" height="24" />
              </HBox>
            </Page>"##,
    )?;
    let hbox = document
        .descendants()
        .find(|node| node.has_tag_name("HBox"))
        .context("hbox missing")?;

    // Height: the row is as tall as its content plus its vertical padding.
    assert_eq!(
        container_intrinsic_size(hbox, FlowAxis::Vertical, &context),
        24
    );
    // Width: the row reports what its children ask for along the width.
    assert_eq!(
        container_intrinsic_size(hbox, FlowAxis::Horizontal, &context),
        272 + 64
    );

    // A container nested in the row is measured through its own children, so
    // the outer row is not resized by a percentage-sized inner wrapper.
    let document = roxmltree::Document::parse(
        r##"<Page width="400" height="200">
              <HBox width="336" padding="0 32">
                <VBox width="100%">
                  <Label id="lblMsg" text="hi" height="24" />
                </VBox>
              </HBox>
            </Page>"##,
    )?;
    let hbox = document
        .descendants()
        .find(|node| node.has_tag_name("HBox"))
        .context("hbox missing")?;
    assert_eq!(
        container_intrinsic_size(hbox, FlowAxis::Vertical, &context),
        24
    );
    Ok(())
}

#[test]
fn custom_skin_first_page_places_controls_at_192_dpi() -> anyhow::Result<()> {
    let mut files = HashMap::new();
    files.insert(
        "installer_config.json".to_string(),
        include_bytes!("../../../examples/custom-skin/installer_config.json").to_vec(),
    );
    files.insert(
        "layouts/configpage.xml".to_string(),
        include_bytes!("../../../examples/custom-skin/layouts/configpage.xml").to_vec(),
    );
    files.insert(
        "locales/zh-CN.json".to_string(),
        include_bytes!("../../../examples/custom-skin/locales/zh-CN.json").to_vec(),
    );
    files.insert(
        "locales/en-US.json".to_string(),
        include_bytes!("../../../examples/custom-skin/locales/en-US.json").to_vec(),
    );
    files.insert(
        "locales/ru.json".to_string(),
        include_bytes!("../../../examples/custom-skin/locales/ru.json").to_vec(),
    );
    let assets: [(&str, &[u8]); 15] = [
        (
            "bg_main@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/bg_main@2x.png"),
        ),
        (
            "btn_minimize@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/btn_minimize@2x.png"),
        ),
        (
            "btn_close@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/btn_close@2x.png"),
        ),
        (
            "logo@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/logo@2x.png"),
        ),
        (
            "v2_logo_tagline@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/v2_logo_tagline@2x.png"),
        ),
        (
            "btn_primary@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/btn_primary@2x.png"),
        ),
        (
            "btn_disabled@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/btn_disabled@2x.png"),
        ),
        (
            "btn_hover@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/btn_hover@2x.png"),
        ),
        (
            "checkbox-2@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/checkbox-2@2x.png"),
        ),
        (
            "checkbox-0@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/checkbox-0@2x.png"),
        ),
        (
            "folder-icon@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/folder-icon@2x.png"),
        ),
        (
            "arrow-down@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/arrow-down@2x.png"),
        ),
        (
            "arrow-up@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/arrow-up@2x.png"),
        ),
        (
            "select-arrow@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/select-arrow@2x.png"),
        ),
        (
            "select-arrow-up@2x.png",
            include_bytes!("../../../examples/custom-skin/assets/select-arrow-up@2x.png"),
        ),
    ];
    for (name, data) in assets {
        files.insert(format!("assets/{name}"), data.to_vec());
    }
    let default_interaction = initial_interaction(&files, RuntimeMode::Installer)?;

    let ui = load_layout(
        &files,
        DpiContext {
            scale: 2.0,
            use_2x: true,
        },
        "zh-CN",
        None,
        &default_interaction,
        RuntimeMode::Installer,
        None,
    )?;

    assert_eq!((ui.width, ui.height), (1440, 900));
    // In order: the page fill, the page background image, the page outline,
    // then each control as the document lists it.
    assert_eq!(ui.layers.len(), 13);
    let page_fill = &ui.layers[0];
    assert_eq!(
        (
            page_fill.left,
            page_fill.top,
            page_fill.width,
            page_fill.height
        ),
        (0, 0, 1440, 900)
    );
    let select_border = &ui.layers[3];
    assert_eq!(
        (
            select_border.left,
            select_border.top,
            select_border.width,
            select_border.height
        ),
        (1056, 32, 192, 52)
    );
    let minimize = &ui.layers[5];
    assert_eq!(
        (minimize.left, minimize.top, minimize.width, minimize.height),
        (1294, 38, 40, 40)
    );
    assert_eq!(minimize.alpha, 160);
    let close = &ui.layers[6];
    assert_eq!(
        (close.left, close.top, close.width, close.height),
        (1362, 38, 40, 40)
    );
    assert_eq!(close.alpha, 160);
    let checkbox = &ui.layers[10];
    assert_eq!(
        (checkbox.left, checkbox.top, checkbox.width, checkbox.height),
        (80, 796, 32, 32)
    );
    let badge = &ui.layers[11];
    assert_eq!(
        (badge.left, badge.top, badge.width, badge.height),
        (1312, 788, 48, 48)
    );
    let arrow = &ui.layers[12];
    assert_eq!(
        (arrow.left, arrow.top, arrow.width, arrow.height),
        (1324, 800, 24, 24)
    );
    assert_eq!(ui.texts.len(), 5);
    assert!(ui.texts[3].wrap);
    // The agreement control grows and measures to its own text, so it keeps
    // the whole sentence on one line while the spacer absorbs what is left.
    assert!(ui.texts[3].width > 450);
    assert!(matches!(ui.texts[4].alignment, TextAlignment::Right));
    // The agreement label renders two links, and each one registers a click
    // region carrying the URL its `links` key resolves to.
    let link_hits: Vec<&TextHit> = ui
        .text_hits
        .iter()
        .filter(|hit| matches!(hit.action, WindowAction::OpenLink(_)))
        .collect();
    assert_eq!(link_hits.len(), 2);
    let targets: Vec<&str> = link_hits
        .iter()
        .filter_map(|hit| match &hit.action {
            WindowAction::OpenLink(target) => Some(target.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        targets,
        [
            "https://example.com/prism-studio/terms",
            "https://example.com/prism-studio/privacy"
        ]
    );
    // A hit is the link run's own box, inside the label and smaller than it.
    let label = &ui.texts[3];
    for hit in &link_hits {
        assert!(hit.left >= label.left && hit.right <= label.left + label.width);
        assert!(hit.top >= label.top && hit.bottom <= label.top + label.height);
        assert!(hit.right - hit.left < label.width);
    }
    // The two links do not overlap and read left to right.
    assert!(link_hits[0].right <= link_hits[1].left);
    assert!(ui.overlay_layers.is_empty());
    assert!(ui.overlay_texts.is_empty());
    assert!(ui.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::ToggleCheckbox {
            ref id,
            checked: false
        } if id == "chkAgree"
    )));
    assert!(
        !ui.actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::Install))
    );

    let open_menu = load_layout(
        &files,
        DpiContext {
            scale: 2.0,
            use_2x: true,
        },
        "zh-CN",
        Some("langSelect"),
        &default_interaction,
        RuntimeMode::Installer,
        None,
    )?;
    assert_eq!(open_menu.overlay_layers.len(), 2);
    // The rows the keyboard walks are the layout's own option order.
    let menu = open_menu.menu.as_ref().expect("the menu was open");
    assert_eq!(menu.values, ["zh-CN", "en-US", "ru"]);
    assert!(menu.language);
    assert_eq!(menu.chosen, Some(0));
    assert_eq!(open_menu.overlay_texts.len(), 3);
    assert_eq!(visible_text(&open_menu.overlay_texts[0]), "简体中文");
    assert_eq!(visible_text(&open_menu.overlay_texts[1]), "English");
    assert_eq!(visible_text(&open_menu.overlay_texts[2]), "Русский");

    let english = load_layout(
        &files,
        DpiContext {
            scale: 2.0,
            use_2x: true,
        },
        "en-US",
        None,
        &default_interaction,
        RuntimeMode::Installer,
        None,
    )?;
    assert_eq!(visible_text(&english.texts[0]), "English");
    assert_eq!(visible_text(&english.texts[1]), "Install Now");
    assert!(visible_text(&english.texts[3]).contains("Terms of Service"));

    let mut interaction = initial_interaction(&files, RuntimeMode::Installer)?;
    interaction
        .checkbox_states
        .insert("chkAgree".to_string(), true);
    interaction
        .panel_visibility
        .insert("moreconfiginfo".to_string(), true);
    let expanded = load_layout(
        &files,
        DpiContext {
            scale: 2.0,
            use_2x: true,
        },
        "zh-CN",
        None,
        &interaction,
        RuntimeMode::Installer,
        None,
    )?;
    assert!(expanded.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::ToggleCheckbox {
            ref id,
            checked: true
        } if id == "chkAgree"
    )));
    assert!(
        expanded
            .actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::Install))
    );
    assert!(expanded.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::SetPanelVisibility {
            ref id,
            visible: false
        } if id == "moreconfiginfo"
    )));
    let expanded_text = expanded.texts.iter().map(visible_text).collect::<Vec<_>>();
    assert!(!expanded_text.iter().any(|text| text == "立即安装"));
    assert!(!expanded_text.iter().any(|text| text.starts_with("版本号")));
    assert!(expanded_text.iter().any(|text| text == "开始安装"));
    assert!(expanded_text.iter().any(|text| text == "收起"));
    assert!(
        expanded_text
            .iter()
            .any(|text| text == "C:\\Program Files\\PrismStudio")
    );
    assert!(expanded_text.iter().any(|text| text == "所需空间：200 MB"));
    assert!(
        expanded_text
            .iter()
            .any(|text| text.starts_with("可用空间：") && !text.ends_with("--")),
        "expanded text: {expanded_text:?}"
    );
    for layer in expanded.texts.iter().filter(|layer| {
        let text = visible_text(layer);
        text.starts_with("所需空间：") || text.starts_with("可用空间：")
    }) {
        let text = visible_text(layer);
        assert!(
            layer.width >= measure_layout_text_width(&text, layer.font_size, layer.bold),
            "label clips measured text: {text}"
        );
    }

    let russian = load_layout(
        &files,
        DpiContext {
            scale: 2.0,
            use_2x: true,
        },
        "ru",
        None,
        &interaction,
        RuntimeMode::Installer,
        None,
    )?;
    let agreement = russian
        .texts
        .iter()
        .find(|layer| visible_text(layer).starts_with("Принимаю"))
        .context("Russian agreement text")?;
    let collapse = russian
        .actions
        .iter()
        .find(|region| {
            matches!(
                region.action,
                WindowAction::SetPanelVisibility { visible: false, .. }
            )
        })
        .context("Russian collapse action")?;
    assert!(agreement.left + agreement.width <= collapse.left);
    assert!(collapse.right <= russian.width);
    let start_install = russian
        .texts
        .iter()
        .find(|layer| visible_text(layer) == "Начать установку")
        .context("Russian start install text")?;
    assert!(
        start_install.width
            >= measure_layout_text_width(
                "Начать установку",
                start_install.font_size,
                start_install.bold,
            )
    );
    Ok(())
}

fn visible_text(layer: &super::TextLayer) -> String {
    layer.runs.iter().map(|run| run.text.as_str()).collect()
}

#[test]
fn install_button_uses_xml_images_for_interaction_state() -> anyhow::Result<()> {
    let document = roxmltree::Document::parse(
        r#"<Button id="btnInstall" action="install" enabled-when="terms:checked"
                   normal-image="normal.png" hover-image="hover.png"
                   pressed-image="pressed.png" disabled-image="disabled.png" />"#,
    )?;
    let button = document.root_element();
    let mut interaction = InteractionState::default();
    interaction
        .checkbox_states
        .insert("terms".to_string(), false);
    assert_eq!(
        button_image(button, &interaction, &HashMap::new()),
        Some("disabled.png")
    );

    interaction
        .checkbox_states
        .insert("terms".to_string(), true);
    assert_eq!(
        button_image(button, &interaction, &HashMap::new()),
        Some("normal.png")
    );
    interaction.hovered_control = Some("btnInstall".to_string());
    assert_eq!(
        button_image(button, &interaction, &HashMap::new()),
        Some("hover.png")
    );
    interaction.pressed_control = Some("btnInstall".to_string());
    assert_eq!(
        button_image(button, &interaction, &HashMap::new()),
        Some("pressed.png")
    );

    let independent_document = roxmltree::Document::parse(
        r#"<Button id="standalone" action="install" normal-image="normal.png"
                   disabled-image="disabled.png" />"#,
    )?;
    assert_eq!(
        button_image(
            independent_document.root_element(),
            &InteractionState::default(),
            &HashMap::new()
        ),
        Some("normal.png")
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
        "layouts/configpage.xml"
    );
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Uninstaller, 0)?,
        "layouts/uninstallpage.xml"
    );
    Ok(())
}

#[test]
fn a_page_role_finds_the_page_that_holds_it() {
    let config = serde_json::json!({
        "wizard": {
            "pages": [
                {"id": "licence", "layout": "layouts/licence.xml"},
                {"id": "options", "layout": "layouts/options.xml"},
                {"id": "task", "layout": "layouts/installingpage.xml", "role": "progress"},
                {"id": "done", "layout": "layouts/finishpage.xml", "role": "finish"}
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
                {"layout": "layouts/configpage.xml"},
                {"layout": "layouts/installingpage.xml"},
                {"layout": "layouts/finishpage.xml"}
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
        "wizard": { "pages": [{"layout": "layouts/configpage.xml"}] }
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
        {"id": "welcome", "layout": "layouts/welcome.xml"},
        {"id": "licence", "layout": "layouts/licence.xml"},
        {"id": "options", "layout": "layouts/options.xml"},
        {"id": "tasks", "layout": "layouts/tasks.xml", "role": "progress"}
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
    let anonymous = serde_json::json!([{"layout": "layouts/a.xml"}]);
    assert_eq!(page_id(anonymous.as_array().unwrap(), 0), "");
}

#[test]
fn custom_skin_uninstaller_buttons_have_distinct_hit_regions() -> anyhow::Result<()> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/custom-skin");
    let bundle = pack_project_with_progress(
        &project,
        Vec::new(),
        None,
        false,
        BundleContents::default(),
        |_| {},
    )?;
    let files = parse_bundle(&bundle)?;
    let interaction = initial_interaction(&files, RuntimeMode::Uninstaller)?;
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction,
        RuntimeMode::Uninstaller,
        None,
    )?;
    let uninstall = ui
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::Uninstall))
        .context("uninstall button is not clickable")?;
    let close = ui
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::Close))
        .context("cancel button is not clickable")?;
    assert!(uninstall.left >= close.right);
    Ok(())
}

/// Loads one wizard page of the custom-skin example at 96 DPI.
fn custom_skin_page(
    mode: RuntimeMode,
    page_index: usize,
    interaction: &InteractionState,
) -> anyhow::Result<RuntimeUi> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/custom-skin");
    let bundle = pack_project_with_progress(
        &project,
        Vec::new(),
        None,
        false,
        BundleContents::default(),
        |_| {},
    )?;
    let files = parse_bundle(&bundle)?;
    let mut interaction = interaction.clone();
    interaction.page_index = page_index;
    load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction,
        mode,
        None,
    )
}

#[test]
fn editable_text_fields_are_recorded_and_readonly_ones_are_not() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({ "resources": { "locales_dir": "locales" } });
    let document = roxmltree::Document::parse(
        r##"<Page width="400" height="300">
              <TextInput id="path" value="AppsDir" />
              <TextInput id="hint" value="read only" readonly="true" />
            </Page>"##,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &HashMap::new(),
        interaction: &InteractionState::default(),
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let mut output = LayoutOutput::default();
    for node in page.children().filter(|node| node.is_element()) {
        render_flow_item(
            node,
            LayerRect {
                left: 10,
                top: 10,
                width: 200,
                height: 20,
            },
            &context,
            &mut output,
        )?;
    }

    // Only the writable field takes typed text, so only it is recorded.
    assert_eq!(output.text_inputs.len(), 1);
    assert_eq!(output.text_inputs[0].id, "path");
    assert_eq!(output.text_inputs[0].text, "AppsDir");
    Ok(())
}

/// An interaction state with a populated, focused text field.
fn focused_field(id: &str, text: &str, caret: usize) -> InteractionState {
    let mut values = HashMap::new();
    values.insert(id.to_string(), text.to_string());
    InteractionState {
        focused_text_input: Some(id.to_string()),
        text_input_values: values,
        caret_index: caret,
        ..Default::default()
    }
}

#[test]
fn a_selection_is_ordered_from_whichever_end_the_caret_is_at() {
    let mut interaction = InteractionState {
        caret_index: 2,
        selection_anchor: Some(6),
        ..Default::default()
    };
    assert_eq!(interaction.selection_range(), Some((2, 6)));

    // Dragging the other way selects the same range, not an inverted one.
    interaction.caret_index = 6;
    interaction.selection_anchor = Some(2);
    assert_eq!(interaction.selection_range(), Some((2, 6)));

    // A caret sitting on its anchor is not a selection at all.
    interaction.selection_anchor = Some(6);
    assert_eq!(interaction.selection_range(), None);

    interaction.clear_selection();
    assert_eq!(interaction.selection_range(), None);
}

#[test]
fn typing_coalesces_into_one_undo_step() {
    let mut interaction = focused_field("path", "C:", 2);

    // The first keystroke of a run is remembered.
    interaction.remember_for_undo(true);
    assert_eq!(interaction.undo_stack.len(), 1);
    assert_eq!(interaction.undo_stack[0].text, "C:");
    assert_eq!(interaction.undo_stack[0].caret, 2);

    // Later keystrokes of the same run share that snapshot, so Ctrl+Z comes
    // back to the value the run started from.
    interaction
        .text_input_values
        .insert("path".to_string(), "C:\\Apps".to_string());
    interaction.remember_for_undo(true);
    assert_eq!(interaction.undo_stack.len(), 1);

    // A different kind of edit starts its own step.
    interaction.remember_for_undo(false);
    assert_eq!(interaction.undo_stack.len(), 2);
}

#[test]
fn undo_remembers_the_caret_that_belongs_to_the_value() {
    let mut interaction = focused_field("path", "C:\\Apps", 7);
    interaction.remember_for_undo(false);
    let snapshot = interaction.undo_stack.remove(0);

    // The caret of a later value does not survive the restore, and a caret
    // past the end of the restored text is pulled back into it.
    interaction.caret_index = 99;
    interaction.selection_anchor = Some(0);
    restore_snapshot(&mut interaction, &snapshot);
    assert_eq!(
        interaction
            .text_input_values
            .get("path")
            .map(String::as_str),
        Some("C:\\Apps")
    );
    assert_eq!(interaction.caret_index, 7);
    assert_eq!(interaction.selection_range(), None);

    // A snapshot whose caret is past a shortened value comes back in range.
    let shortened = TextSnapshot {
        id: "path".to_string(),
        text: "C:".to_string(),
        caret: 7,
    };
    restore_snapshot(&mut interaction, &shortened);
    assert_eq!(interaction.caret_index, 2);
}

#[test]
fn removing_a_selection_keeps_the_text_around_it() {
    let mut interaction = focused_field("path", "C:\\Apps\\Game", 0);
    // Nothing is selected yet, so there is nothing to remove.
    assert!(!interaction.remove_selection());
    assert_eq!(
        interaction
            .text_input_values
            .get("path")
            .map(String::as_str),
        Some("C:\\Apps\\Game")
    );

    // Selecting the "Apps" in `C:\\Apps\\Game` leaves the separators.
    interaction.selection_anchor = Some(3);
    interaction.caret_index = 7;
    assert!(interaction.remove_selection());
    assert_eq!(
        interaction
            .text_input_values
            .get("path")
            .map(String::as_str),
        Some("C:\\\\Game")
    );
    assert_eq!(interaction.caret_index, 3);
    assert_eq!(interaction.selection_range(), None);
}

#[test]
fn a_selection_band_covers_the_characters_it_selects() {
    let field = TextInputRegion {
        id: "path".to_string(),
        text: "C:\\Apps".to_string(),
        color: COLORREF(0x00FF_FFFF),
        font_size: 12,
        bold: false,
        left: 100,
        top: 50,
        width: 200,
        height: 20,
        clip: None,
    };
    // A collapsed range draws nothing, so a plain click leaves no band.
    assert!(selection_layers(&field, 3, 3).is_empty());
    assert!(selection_layers(&field, 5, 2).is_empty());

    let bands = selection_layers(&field, 0, 7);
    assert_eq!(bands.len(), 1);
    let band = &bands[0];
    assert_eq!(band.left, 100);
    // The band stops inside the field even when the range runs past its end
    // and spans fewer pixels than the text does.
    assert!(band.left + band.width <= 300);
    assert!(band.width > 0);
    assert!(band.top > field.top);
    assert!(band.top + band.height <= field.top + field.height);
}

#[test]
fn a_double_click_selects_the_word_under_the_pointer() {
    let words = "C:\\Program Files\\PrismStudio";
    // A word: letters and digits run together, so the directory name is one
    // selection rather than one character.
    assert_eq!(word_range(words, 3), (3, 10));
    assert_eq!(word_range(words, 12), (11, 16));
    // A path separator stands alone, which is what a user clicking it means.
    assert_eq!(word_range(words, 2), (2, 3));
    assert_eq!(word_range(words, 10), (10, 11));
    // Whitespace groups with whitespace, so the gap between names is one run.
    assert_eq!(word_range("a  b", 1), (1, 3));
    // An underscore is part of the word it joins.
    assert_eq!(word_range("install_dir", 4), (0, 11));
    // Presses outside the text have nothing to select.
    let end = words.chars().count();
    assert_eq!(word_range(words, end), (end, end));
    assert_eq!(word_range("", 0), (0, 0));
}

#[test]
fn word_keys_stop_at_the_boundaries_they_delete() {
    let text = "C:\\Program Files\\PrismStudio";
    // Ctrl+Backspace from the end takes the last name and stops at the
    // separator, leaving the separator in place.
    assert_eq!(word_start_before(text, text.chars().count()), 17);
    // A second one takes the separator on its own.
    assert_eq!(word_start_before(text, 17), 16);
    // Repeated presses walk the whole path down to its start and stop there.
    assert_eq!(word_start_before(text, 16), 11);
    assert_eq!(word_start_before("abc", 0), 0);
    // Trailing whitespace is skipped before the word itself is taken.
    assert_eq!(word_start_before("one two ", 8), 4);

    // Ctrl+Delete removes the word after the caret, keeping the separator.
    assert_eq!(word_end_after(text, 3), 10);
    // A caret sitting in front of a name first takes the gap, then the name.
    assert_eq!(word_end_after(text, 10), 16);
    // Whitespace alone is consumed when the caret sits in front of it.
    assert_eq!(word_end_after("one   two", 3), 9);
    assert_eq!(word_end_after("abc", 3), 3);
}

#[test]
fn a_caret_sits_after_the_characters_before_it() {
    let field = TextInputRegion {
        id: "path".to_string(),
        text: "C:\\Apps".to_string(),
        color: COLORREF(0x00FF_FFFF),
        font_size: 12,
        bold: false,
        left: 100,
        top: 50,
        width: 200,
        height: 20,
        clip: None,
    };
    let at_start = caret_layer(&field, 0);
    let at_end = caret_layer(&field, 7);

    assert_eq!(at_start.left, 100);
    assert!(at_end.left > at_start.left);
    // The caret stays inside the field even when the index runs past the
    // end of the text.
    assert!(caret_layer(&field, 99).left <= 300);
    assert_eq!(at_start.height, 14);
}

#[test]
fn an_input_method_anchors_at_the_caret_the_page_drew() -> anyhow::Result<()> {
    // An East Asian input method keeps windows of its own and only asks the
    // runtime where the caret is. The composition starts at that caret and
    // the candidate list sits one caret's height below it, which is where a
    // user looks for the candidates while typing.
    let files = one_page_project(
        r##"<Page width="400" height="200">
              <TextInput id="path" position="absolute" left="40" top="60" width="300" height="26" />
            </Page>"##,
        "{}",
    );
    let empty = drawn_at_96(&files, &focused_field("path", "", 0))?;
    let at_start = empty.caret_rect.context("a focused field has a caret")?;
    assert_eq!(at_start.left, 40);
    assert_eq!(at_start.height, 18);
    assert_eq!(at_start.top, 64);
    assert_eq!(
        composition_points(at_start),
        (POINT { x: 40, y: 64 }, POINT { x: 40, y: 82 })
    );

    // A caret further along the line takes both windows with it, so the
    // candidate list stays under the character being composed rather than
    // under the first one.
    let typed = drawn_at_96(&files, &focused_field("path", "C:\\Apps", 7))?;
    let at_end = typed.caret_rect.context("a focused field has a caret")?;
    assert!(at_end.left > at_start.left);
    let (composition, candidate) = composition_points(at_end);
    assert_eq!(
        composition,
        POINT {
            x: at_end.left,
            y: at_end.top
        }
    );
    assert_eq!(
        candidate,
        POINT {
            x: at_end.left,
            y: at_end.top + at_end.height
        }
    );
    Ok(())
}

#[test]
fn byte_index_walks_characters_not_bytes() {
    // Editing a multi-byte field has to split on character boundaries or the
    // inserted text would corrupt the surrounding characters.
    let text = "C:\\安装";
    assert_eq!(byte_index(text, 0), 0);
    assert_eq!(byte_index(text, 3), 3);
    assert_eq!(byte_index(text, 4), 3 + "安".len());
    assert_eq!(byte_index(text, 99), text.len());
}

#[test]
fn a_wrapping_row_starts_a_new_line_when_the_next_item_does_not_fit() {
    let item = |width: i32| FlowItem {
        fixed_width: Some(width),
        flex_grow: 0.0,
        flex_shrink: 1.0,
        min_width: 0,
        flex_basis: 0,
    };
    // Three 40px cards and an 8px gap fit two per 100px line.
    let items = [item(40), item(40), item(40), item(40)];
    assert_eq!(wrap_lines(&items, 100, 8), vec![vec![0, 1], vec![2, 3]]);

    // Everything fits, so nothing wraps.
    assert_eq!(wrap_lines(&items, 400, 8), vec![vec![0, 1, 2, 3]]);

    // An item wider than the line gets a line of its own instead of being
    // dropped, so an oversized control is still drawn.
    let wide = [item(400), item(10)];
    assert_eq!(wrap_lines(&wide, 100, 8), vec![vec![0], vec![1]]);

    // An empty container has no lines at all.
    assert!(wrap_lines(&[], 100, 8).is_empty());
}

#[test]
fn flex_wrap_is_opt_in_per_container() {
    let document = roxmltree::Document::parse(
        r##"<Page>
              <HBox id="wrapped" flex-wrap="true" />
              <HBox id="plain" />
              <HBox id="spelled" flex-wrap="wrap" />
              <HBox id="off" flex-wrap="false" />
            </Page>"##,
    )
    .unwrap();
    let named = |id: &str| {
        document
            .descendants()
            .find(|node| node.attribute("id") == Some(id))
            .expect("node missing")
    };
    assert!(wraps(named("wrapped")));
    assert!(wraps(named("spelled")));
    assert!(!wraps(named("plain")));
    assert!(!wraps(named("off")));
}

#[test]
fn flow_items_honour_align_self_basis_and_anchored_edges() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({ "resources": { "locales_dir": "locales" } });
    let document = roxmltree::Document::parse(
        r##"<Page width="400" height="300">
              <HBox position="absolute" left="0" top="0" width="400" height="100"
                    align-items="center" item-spacing="10">
                <Button id="tall" text="a" action="minimize" width="80" height="60" />
                <Button id="short" text="b" action="close" width="80" height="20"
                        align-self="start" />
                <Spacer flex-grow="1" />
              </HBox>
              <Button id="pinned" text="c" action="finish" right="10" bottom="20"
                      width="60" height="30" />
            </Page>"##,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &HashMap::new(),
        interaction: &InteractionState::default(),
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let mut output = LayoutOutput::default();
    for node in page.children().filter(|node| node.is_element()) {
        let rect = LayerRect {
            left: 0,
            top: 0,
            width: 400,
            height: 100,
        };
        match flow_axis(node) {
            Some(axis) => render_flow(node, rect, axis, &context, &mut output)?,
            None => {
                let rect = LayerRect {
                    height: 300,
                    ..rect
                };
                // `render_flow_item` applies the anchoring rules itself.
                let left = super::anchored_left(node, rect.left, 60, rect.width, &context);
                let top = super::anchored_top(node, rect.top, 30, rect.height, &context);
                let placed = LayerRect {
                    left,
                    top,
                    width: 60,
                    height: 30,
                };
                render_flow_item(node, placed, &context, &mut output)?;
            }
        }
    }

    // `align-items="center"` centres the 60px button in the 100px row,
    // while `align-self="start"` pins the second one to the top edge.
    let centred = output
        .actions
        .iter()
        .find(|region| region.bottom - region.top == 60)
        .context("centred button missing")?;
    assert_eq!(centred.top, 20);
    let to_start = output
        .actions
        .iter()
        .find(|region| region.bottom - region.top == 20)
        .context("start-aligned button missing")?;
    assert_eq!(to_start.top, 0);
    // `right` and `bottom` measure from the far edges of the page.
    let pinned = output
        .actions
        .iter()
        .find(|region| region.right - region.left == 60)
        .context("pinned button missing")?;
    assert_eq!((pinned.left, pinned.top), (330, 250));
    Ok(())
}

#[test]
fn vbox_stacks_children_vertically_with_padding_and_margins() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({
        "resources": { "locales_dir": "locales" }
    });
    let document = roxmltree::Document::parse(
        r##"<Page width="400" height="300">
              <VBox position="absolute" left="0" top="0" width="100%" height="300"
                    padding="10 20" align-items="center">
                <Spacer height="60" />
                <Label text="hello" font-size="14" color="#FFFFFFFF" />
                <Button id="ok" action="install" text="ok" width="120" height="30"
                        margin-top="16" />
              </VBox>
            </Page>"##,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let vbox = page
        .descendants()
        .find(|node| node.has_tag_name("VBox"))
        .context("vbox missing")?;
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &HashMap::new(),
        interaction: &InteractionState::default(),
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let mut output = LayoutOutput::default();
    render_flow(
        vbox,
        LayerRect {
            left: 0,
            top: 0,
            width: 400,
            height: 300,
        },
        FlowAxis::Vertical,
        &context,
        &mut output,
    )?;

    // Padding insets the content box: 20 left/right, 10 top/bottom. The
    // label follows the 60px spacer, keeping only its own line height.
    let label = output.texts.first().context("label text missing")?;
    assert_eq!(label.top, 70);
    assert_eq!(label.height, 20);
    // `align-items="center"` centres the cross axis, which a VBox measures
    // horizontally, so the label sits in the middle of the content box.
    assert_eq!(label.left, 20 + (360 - label.width) / 2);
    // The button is centred the same way, and `margin-top` pushes it below
    // the label instead of overlapping it. A button without artwork still
    // registers its hit region.
    let button = output
        .actions
        .first()
        .context("button action region missing")?;
    assert_eq!(button.left, 20 + (360 - 120) / 2);
    assert_eq!(button.right - button.left, 120);
    assert_eq!(button.top, 10 + 60 + label.height + 16);
    assert_eq!(button.bottom - button.top, 30);
    Ok(())
}

#[test]
fn control_padding_insets_what_the_control_draws() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    // The pause button pairs a fixed width with `padding="25 0 0 0"`, so its
    // label must start 25px below the top of its own flow slot.
    let document = roxmltree::Document::parse(
        r##"<Page width="400" height="200">
              <HBox position="absolute" left="0" top="0" width="400" height="40">
                <Label text="hello" padding="25 0 0 0" color="#FFFFFFFF" />
              </HBox>
            </Page>"##,
    )?;
    let node = document
        .descendants()
        .find(|node| node.has_tag_name("Label"))
        .context("label missing")?;
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &HashMap::new(),
        interaction: &InteractionState::default(),
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let mut output = LayoutOutput::default();
    render_flow_item(
        node,
        LayerRect {
            left: 10,
            top: 0,
            width: 100,
            height: 40,
        },
        &context,
        &mut output,
    )?;
    let label = output.texts.first().context("label text missing")?;
    assert_eq!((label.left, label.top), (10, 25));
    // The padding also caps the height the text may occupy.
    assert_eq!(label.height, 15);
    Ok(())
}

#[test]
fn percentage_and_pixel_extents_scale_with_the_layout() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let document = roxmltree::Document::parse(
        r#"<Page width="200" height="100">
             <Box position="absolute" left="0" top="0" width="50%" height="20" />
           </Page>"#,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &HashMap::new(),
        interaction: &InteractionState::default(),
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let node = page
        .descendants()
        .find(|node| node.has_tag_name("Box"))
        .context("box missing")?;
    // A percentage resolves against the parent extent; the pixel value is
    // unaffected by the percentage handling.
    assert_eq!(size_attribute(node, "width", 200, &context), Some(100));
    assert_eq!(size_attribute(node, "height", 100, &context), Some(20));
    // At 2x the absolute extent doubles while the percentage stays relative.
    let scaled = LayoutContext {
        dpi: DpiContext {
            scale: 2.0,
            use_2x: true,
        },
        ..context
    };
    assert_eq!(size_attribute(node, "width", 400, &scaled), Some(200));
    assert_eq!(size_attribute(node, "height", 200, &scaled), Some(40));
    Ok(())
}

#[test]
fn progress_bar_clips_its_sprite_to_the_completed_share() -> anyhow::Result<()> {
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    files.insert(
        "assets/bar.png".to_string(),
        include_bytes!("../../../examples/custom-skin/assets/bar_installing.png").to_vec(),
    );
    let config = serde_json::json!({});
    let document = roxmltree::Document::parse(
        r##"<Page width="600" height="100">
              <ProgressBar id="bar" position="absolute" left="10" top="20"
                           width="600" height="10" progress="0"
                           background="#FF4C5868"
                           bar-image="assets/bar.png" />
            </Page>"##,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let node = page
        .descendants()
        .find(|node| node.has_tag_name("ProgressBar"))
        .context("progress bar missing")?;
    let interaction = InteractionState {
        progress: Some(25),
        ..Default::default()
    };
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &HashMap::new(),
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let mut output = LayoutOutput::default();
    // The track paints first, then the clipped sprite on top of it.
    let rect = LayerRect {
        left: 10,
        top: 20,
        width: 600,
        height: 10,
    };
    render_progress_bar(node, rect, &context, &mut output)?;
    assert_eq!(output.layers.len(), 2);
    let track = &output.layers[0];
    assert_eq!(
        (track.left, track.top, track.width, track.height),
        (10, 20, 600, 10)
    );
    let fill = &output.layers[1];
    // A quarter of the control, drawn from the leading quarter of a 576px sprite.
    assert_eq!((fill.left, fill.width), (10, 150));
    let source = fill.source.context("fill must clip the sprite")?;
    assert_eq!((source.left, source.width), (0, 144));
    Ok(())
}

/// What a running task publishes is described as what it is, and never as a
/// control: a user who cannot see the page listens to these two while there
/// is nothing left to reach, and neither of them answers the keyboard.
#[test]
fn a_page_describes_what_a_running_task_publishes() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let document = roxmltree::Document::parse(
        r##"<Page width="600" height="100">
              <Label id="status" text="Working" value-source="status"
                     position="absolute" left="10" top="10" width="580" height="20" />
              <ProgressBar id="bar" position="absolute" left="10" top="40"
                           width="580" height="10" progress="0" />
            </Page>"##,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let interaction = InteractionState {
        progress: Some(40),
        status_text: Some("Copying files".to_string()),
        ..Default::default()
    };
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &HashMap::new(),
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let mut output = LayoutOutput::default();
    let label = page
        .descendants()
        .find(|node| node.has_tag_name("Label"))
        .context("status label missing")?;
    push_node_text(
        label,
        LayerRect {
            left: 10,
            top: 10,
            width: 580,
            height: 20,
        },
        &context,
        &mut output,
    );
    let bar = page
        .descendants()
        .find(|node| node.has_tag_name("ProgressBar"))
        .context("progress bar missing")?;
    render_progress_bar(
        bar,
        LayerRect {
            left: 10,
            top: 40,
            width: 580,
            height: 10,
        },
        &context,
        &mut output,
    )?;
    let described: Vec<_> = output
        .live_regions
        .iter()
        .map(|region| (region.kind, region.text.clone(), region.left, region.top))
        .collect();
    assert_eq!(
        described,
        vec![
            (LiveRegionKind::Status, "Copying files".to_string(), 10, 10),
            (LiveRegionKind::Progress, "40".to_string(), 10, 40),
        ]
    );
    // Neither of them is a control: what a user cannot click is not a place
    // the keyboard can reach either.
    assert!(output.focus_regions.is_empty());
    Ok(())
}

/// The rule a field's value breaks is described against the field it
/// explains, and only while it is broken: a page draws the hint for as long
/// as the value is unacceptable and nothing at all once it is fine.
#[test]
fn a_page_describes_the_rule_a_field_breaks() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let document = roxmltree::Document::parse(
        r##"<Page width="600" height="100">
              <Label id="hint" value-source="field-error:dir"
                     position="absolute" left="10" top="10" width="580" height="20" />
            </Page>"##,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let label = page
        .descendants()
        .find(|node| node.has_tag_name("Label"))
        .context("hint missing")?;
    let rect = LayerRect {
        left: 10,
        top: 10,
        width: 580,
        height: 20,
    };
    let translations = HashMap::from([("dir_needed".to_string(), "Choose a folder".to_string())]);
    let described = |fields: HashMap<String, FieldState>| -> anyhow::Result<Vec<(LiveRegionKind, Option<String>, String)>> {
        let mut output = LayoutOutput::default();
        push_node_text(
            label,
            rect,
            &LayoutContext {
                dpi: DpiContext {
                    scale: 1.0,
                    use_2x: false,
                },
                files: &files,
                config: &config,
                locale: "zh-CN",
                translations: &translations,
                interaction: &InteractionState::default(),
                fields,
                open_select: None,
                contrast: None,
            },
            &mut output,
        );
        Ok(output
            .live_regions
            .iter()
            .map(|region| (region.kind, region.field.clone(), region.text.clone()))
            .collect())
    };
    // The value breaks a rule, so the page says which one, against the field.
    assert_eq!(
        described(HashMap::from([(
            "dir".to_string(),
            FieldState {
                valid: false,
                message: Some("@dir_needed".to_string()),
            },
        )]))?,
        vec![(
            LiveRegionKind::Hint,
            Some("dir".to_string()),
            "Choose a folder".to_string()
        )]
    );
    // A value the project accepts draws nothing, so there is nothing for a
    // client to be told about either.
    assert!(
        described(HashMap::from([(
            "dir".to_string(),
            FieldState {
                valid: true,
                message: None,
            },
        )]))?
        .is_empty()
    );
    Ok(())
}
#[test]
fn out_of_range_pages_fall_back_to_the_first_layout() -> anyhow::Result<()> {
    let config: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../examples/custom-skin/installer_config.json"
    ))?;
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Installer, 1)?,
        "layouts/installingpage.xml"
    );
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Installer, 2)?,
        "layouts/finishpage.xml"
    );
    // Past the end of the list, the first page is the safe fallback.
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Installer, 9)?,
        "layouts/configpage.xml"
    );
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Uninstaller, 1)?,
        "layouts/uninstallingpage.xml"
    );
    assert_eq!(
        runtime_layout_path_at(&config, RuntimeMode::Uninstaller, 7)?,
        "layouts/uninstallpage.xml"
    );
    assert_eq!(runtime_page_count(&config, RuntimeMode::Installer), 3);
    assert_eq!(runtime_page_count(&config, RuntimeMode::Uninstaller), 3);
    Ok(())
}

#[test]
fn progress_pages_render_every_control_they_declare() -> anyhow::Result<()> {
    let interaction = {
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/custom-skin");
        let bundle = pack_project_with_progress(
            &project,
            Vec::new(),
            None,
            false,
            BundleContents::default(),
            |_| {},
        )?;
        initial_interaction(&parse_bundle(&bundle)?, RuntimeMode::Installer)?
    };
    let ui = custom_skin_page(RuntimeMode::Installer, 1, &interaction)?;
    // The installing page is fully absolute: a background, two window
    // buttons, the progress fill and its track.
    assert!(
        ui.layers
            .iter()
            .any(|layer| layer.top == 326 && layer.height == 10),
        "progress track is missing: {:?}",
        ui.layers
            .iter()
            .map(|layer| (layer.left, layer.top, layer.width, layer.height))
            .collect::<Vec<_>>()
    );
    assert!(
        ui.texts.iter().any(|text| text.top == 359),
        "progress label is missing"
    );

    // The uninstalling page uses a VBox, which has to stack its children.
    let uninstall = custom_skin_page(RuntimeMode::Uninstaller, 1, &interaction)?;
    assert!(
        uninstall.layers.iter().any(|layer| layer.height == 6),
        "uninstall progress bar is missing: {:?}",
        uninstall
            .layers
            .iter()
            .map(|layer| (layer.left, layer.top, layer.width, layer.height))
            .collect::<Vec<_>>()
    );
    assert!(
        uninstall.texts.iter().any(|text| text.top > 260),
        "uninstall progress label is missing"
    );
    Ok(())
}

#[test]
fn status_source_replaces_placeholder_text_with_the_published_step() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let document = roxmltree::Document::parse(
        r#"<Page width="200" height="100">
             <Label text="@installing_text" value-source="status" />
           </Page>"#,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let node = page
        .descendants()
        .find(|node| node.has_tag_name("Label"))
        .context("label missing")?;
    let mut translations = HashMap::new();
    translations.insert("installing_text".to_string(), "正在安装 0%".to_string());
    translations.insert(
        "status.extracting".to_string(),
        "正在解压文件...".to_string(),
    );
    let interaction = InteractionState {
        status_key: Some("status.extracting".to_string()),
        ..Default::default()
    };
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &translations,
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let (text, _) = resolved_text_for_node(node, &context).context("label text missing")?;
    assert_eq!(text, "正在解压文件...");

    // Without a published step the authored placeholder stays in place.
    let idle = LayoutContext {
        interaction: &InteractionState::default(),
        ..context
    };
    let (text, _) = resolved_text_for_node(node, &idle).context("label text missing")?;
    assert_eq!(text, "正在安装 0%");
    Ok(())
}

#[test]
fn a_script_step_text_wins_over_the_locale_key() -> anyhow::Result<()> {
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let document = roxmltree::Document::parse(
        r#"<Page width="200" height="100">
             <Label text="@installing_text" value-source="status" />
           </Page>"#,
    )?;
    let page = document
        .descendants()
        .find(|node| node.has_tag_name("Page"))
        .context("page missing")?;
    let node = page
        .descendants()
        .find(|node| node.has_tag_name("Label"))
        .context("label missing")?;
    let mut translations = HashMap::new();
    translations.insert("installing_text".to_string(), "正在安装 0%".to_string());
    translations.insert(
        "status.extracting".to_string(),
        "正在解压文件...".to_string(),
    );
    // A script that publishes literal text keeps it on screen even while a
    // locale key from an earlier step is still recorded.
    let interaction = InteractionState {
        status_key: Some("status.extracting".to_string()),
        status_text: Some("Extracting archive files".to_string()),
        ..Default::default()
    };
    let context = LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files: &files,
        config: &config,
        locale: "zh-CN",
        translations: &translations,
        interaction: &interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    };
    let (text, _) = resolved_text_for_node(node, &context).context("label text missing")?;
    assert_eq!(text, "Extracting archive files");
    Ok(())
}

#[test]
fn a_built_in_step_clears_a_script_step_text() {
    // The built-in steps name themselves from the locale table, so text a
    // project script published must not survive into them.
    let interaction = InteractionState {
        status_text: Some("Extracting archive files".to_string()),
        status_key: Some("status.checking_processes".to_string()),
        progress: Some(2),
        ..Default::default()
    };
    let mut interaction = interaction;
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

// Behaviour the layout guide documents, tested attribute by attribute.
//
// The guide is a contract with the projects that write these layouts, so a
// row it marks as supported has to keep working: these cases pin each claim
// down rather than leaving it to the example layouts, which only cover the
// combinations that particular product chose.

/// One PNG from the example project, which is what the image cases draw.
///
/// The example ships both densities for every file it uses, which is what
/// lets the same artwork prove both sides of the density choice.
fn example_asset(name: &str) -> Vec<u8> {
    let bytes: &[u8] = match name {
        "logo.png" => include_bytes!("../../../examples/custom-skin/assets/logo.png"),
        "logo@2x.png" => include_bytes!("../../../examples/custom-skin/assets/logo@2x.png"),
        "bg_main.png" => include_bytes!("../../../examples/custom-skin/assets/bg_main.png"),
        "checkbox-0.png" => include_bytes!("../../../examples/custom-skin/assets/checkbox-0.png"),
        "checkbox-2.png" => include_bytes!("../../../examples/custom-skin/assets/checkbox-2.png"),
        "bar_installing.png" => {
            include_bytes!("../../../examples/custom-skin/assets/bar_installing.png")
        }
        "select-arrow.png" => {
            include_bytes!("../../../examples/custom-skin/assets/select-arrow.png")
        }
        "select-arrow-up.png" => {
            include_bytes!("../../../examples/custom-skin/assets/select-arrow-up.png")
        }
        other => panic!("the example project ships no asset called {other}"),
    };
    bytes.to_vec()
}

/// An in-memory project with one page and one locale file, which is the
/// smallest thing a layout can be loaded from.
fn one_page_project_with(
    config: serde_json::Value,
    layout: &str,
    locale: &str,
) -> HashMap<String, Vec<u8>> {
    let mut files = HashMap::new();
    files.insert(
        "installer_config.json".to_string(),
        serde_json::to_vec(&config).expect("the config serialises"),
    );
    files.insert("layouts/page.xml".to_string(), layout.as_bytes().to_vec());
    files.insert("locales/zh-CN.json".to_string(), locale.as_bytes().to_vec());
    files
}

/// The project file every layout case that does not care about it starts
/// from: one page, and the locale directory the runtime reads.
fn one_page_config() -> serde_json::Value {
    serde_json::json!({
        "resources": { "locales_dir": "locales" },
        "wizard": { "pages": [{ "layout": "layouts/page.xml" }] }
    })
}

fn one_page_project(layout: &str, locale: &str) -> HashMap<String, Vec<u8>> {
    one_page_project_with(one_page_config(), layout, locale)
}

/// Draws a project on a display of the given scale, which is what the
/// density and scaling claims are about.
fn drawn_for_display(
    files: &HashMap<String, Vec<u8>>,
    interaction: &InteractionState,
    scale: f32,
    use_2x: bool,
) -> anyhow::Result<RuntimeUi> {
    load_layout(
        files,
        DpiContext { scale, use_2x },
        "zh-CN",
        None,
        interaction,
        RuntimeMode::Installer,
        None,
    )
}

/// Draws a project at 96 DPI, the scale a layout is authored at.
fn drawn_at_96(
    files: &HashMap<String, Vec<u8>>,
    interaction: &InteractionState,
) -> anyhow::Result<RuntimeUi> {
    drawn_for_display(files, interaction, 1.0, false)
}

/// Draws a project with one select's menu open, which is how a click on
/// that control reaches the runtime.
fn drawn_with_menu(
    files: &HashMap<String, Vec<u8>>,
    interaction: &InteractionState,
    select: &str,
) -> anyhow::Result<RuntimeUi> {
    load_layout(
        files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        Some(select),
        interaction,
        RuntimeMode::Installer,
        None,
    )
}

/// A layout context over an in-memory project, for the measuring helpers
/// that are called with one node instead of a whole page.
fn context_for<'a>(
    files: &'a HashMap<String, Vec<u8>>,
    config: &'a serde_json::Value,
    translations: &'a HashMap<String, String>,
    interaction: &'a InteractionState,
) -> LayoutContext<'a> {
    LayoutContext {
        dpi: DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        files,
        config,
        locale: "zh-CN",
        translations,
        interaction,
        fields: HashMap::new(),
        open_select: None,
        contrast: None,
    }
}

/// The `(top, right, bottom, left)` of an inset set, in the order the
/// shorthand is written and read.
fn inset_edges(insets: Insets) -> (i32, i32, i32, i32) {
    (insets.top, insets.right, insets.bottom, insets.left)
}

/// Parses a small layout and hands back its document, so a case can reach
/// the node it is about without a temporary being dropped under it.
fn parsed_layout(markup: &str) -> roxmltree::Document<'_> {
    roxmltree::Document::parse(markup).expect("layout parses")
}

/// The one node of a small layout that carries `id`, so a case can hand the
/// measuring helpers the element it is about.
fn node_with_id<'a, 'input>(
    document: &'a roxmltree::Document<'input>,
    id: &str,
) -> roxmltree::Node<'a, 'input> {
    document
        .descendants()
        .find(|node| node.attribute("id") == Some(id))
        .unwrap_or_else(|| panic!("no element with id {id}"))
}

#[test]
fn a_page_paints_its_fill_under_its_image_and_its_outline_over_them() -> anyhow::Result<()> {
    // The page decoration in the order the guide lists it: the base colour,
    // the background image stretched over it, then the outline grown inwards
    // from the edges. `border-radius` becomes the window region, so it is
    // reported as a radius rather than drawn into a layer.
    let mut files = one_page_project(
        r##"<Page width="400" height="200" background="#FF181B22"
                   background-image="assets/bg_main.png"
                   border-color="#FF00FF00" border-width="2" border-radius="12" />"##,
        "{}",
    );
    files.insert(
        "assets/bg_main.png".to_string(),
        example_asset("bg_main.png"),
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;

    assert_eq!((ui.width, ui.height), (400, 200));
    assert_eq!(ui.corner_radius, 12);
    assert_eq!(ui.layers.len(), 3);
    let fill = &ui.layers[0];
    assert_eq!(
        (fill.left, fill.top, fill.width, fill.height),
        (0, 0, 400, 200)
    );

    // The image keeps its own decoded size and is stretched over the client
    // area, which is wider than the 400px page.
    let background = &ui.layers[1];
    assert_eq!(
        (
            background.left,
            background.top,
            background.width,
            background.height
        ),
        (0, 0, 400, 200)
    );
    assert_eq!(
        (background.image.width, background.image.height),
        (720, 450)
    );

    // The outline is a ring: two device pixels at the edge are painted and
    // the interior is left clear, so the fill below it still shows through.
    let outline = &ui.layers[2];
    assert_eq!((outline.width, outline.height), (400, 200));
    let alpha = |x: usize, y: usize| outline.image.pixels[(y * 400 + x) * 4 + 3];
    assert_eq!(alpha(200, 0), 255);
    assert_eq!(alpha(200, 1), 255);
    assert_eq!(alpha(200, 2), 0);
    assert_eq!(alpha(200, 100), 0);
    // The corner is cut away, which is what the window region does with the
    // same radius.
    assert_eq!(alpha(0, 0), 0);

    // A scaled display gets a scaled radius, so the region and the page art
    // are rounded by the same amount.
    let scaled = drawn_for_display(&files, &InteractionState::default(), 2.0, true)?;
    assert_eq!(scaled.corner_radius, 24);
    assert_eq!((scaled.width, scaled.height), (800, 400));

    // A page that declares no extent at all falls back to the documented
    // client area rather than to a window of nothing.
    let default_size = drawn_at_96(
        &one_page_project("<Page />", "{}"),
        &InteractionState::default(),
    )?;
    assert_eq!((default_size.width, default_size.height), (720, 450));
    Ok(())
}

#[test]
fn an_absolute_image_and_icon_draw_at_the_rectangle_they_declare() -> anyhow::Result<()> {
    // `Image` and `Icon` are the tags that draw artwork of their own. The
    // guide's claim is that an absolute position with an extent is what makes
    // them appear at all, so a control without one has nothing to draw.
    let mut files = one_page_project(
        r##"<Page width="400" height="200">
              <Image id="logo" src="assets/logo.png" position="absolute"
                     left="10" top="20" width="100" height="30" />
              <Icon id="badge" src="assets/checkbox-2.png" position="absolute"
                    left="200" top="120" width="24" height="24" />
              <Image id="unplaced" src="assets/logo.png" position="absolute" left="0" top="0" />
            </Page>"##,
        "{}",
    );
    files.insert("assets/logo.png".to_string(), example_asset("logo.png"));
    files.insert(
        "assets/checkbox-2.png".to_string(),
        example_asset("checkbox-2.png"),
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;

    assert_eq!(ui.layers.len(), 2);
    let logo = &ui.layers[0];
    assert_eq!(
        (logo.left, logo.top, logo.width, logo.height),
        (10, 20, 100, 30)
    );
    // The PNG is decoded at its own size and drawn into the declared extent.
    assert_eq!((logo.image.width, logo.image.height), (200, 58));
    let badge = &ui.layers[1];
    assert_eq!(
        (badge.left, badge.top, badge.width, badge.height),
        (200, 120, 24, 24)
    );
    Ok(())
}

#[test]
fn a_layout_picks_the_image_density_the_display_asks_for() -> anyhow::Result<()> {
    // A project names one file and the runtime chooses the variant: the 1x
    // artwork below the threshold and the `@2x` one at or above it, in both
    // directions and with a fallback when only one of the two shipped.
    let layout = r##"<Page width="400" height="200">
              <Image id="logo" src="assets/logo.png" position="absolute"
                     left="0" top="0" width="200" height="58" />
            </Page>"##;
    let spelled_out = r##"<Page width="400" height="200">
              <Image id="logo" src="assets/logo@2x.png" position="absolute"
                     left="0" top="0" width="200" height="58" />
            </Page>"##;
    let both = |layout: &str| {
        let mut files = one_page_project(layout, "{}");
        files.insert("assets/logo.png".to_string(), example_asset("logo.png"));
        files.insert(
            "assets/logo@2x.png".to_string(),
            example_asset("logo@2x.png"),
        );
        files
    };

    // Both variants shipped: the display decides which one is decoded.
    let one_x = drawn_at_96(&both(layout), &InteractionState::default())?;
    assert_eq!(one_x.layers[0].image.width, 200);
    let two_x = drawn_for_display(&both(layout), &InteractionState::default(), 2.0, true)?;
    assert_eq!(two_x.layers[0].image.width, 400);

    // A layout that names the dense file is normalized the same way, so a
    // project never maintains two copies of one layout.
    let named_dense = drawn_at_96(&both(spelled_out), &InteractionState::default())?;
    assert_eq!(named_dense.layers[0].image.width, 200);
    let named_dense_at_2x =
        drawn_for_display(&both(spelled_out), &InteractionState::default(), 2.0, true)?;
    assert_eq!(named_dense_at_2x.layers[0].image.width, 400);

    // Only the 1x artwork shipped, and only the dense one shipped.
    let mut base_only = one_page_project(layout, "{}");
    base_only.insert("assets/logo.png".to_string(), example_asset("logo.png"));
    let dense_display = drawn_for_display(&base_only, &InteractionState::default(), 2.0, true)?;
    assert_eq!(dense_display.layers[0].image.width, 200);
    let mut dense_only = one_page_project(layout, "{}");
    dense_only.insert(
        "assets/logo@2x.png".to_string(),
        example_asset("logo@2x.png"),
    );
    let plain_display = drawn_at_96(&dense_only, &InteractionState::default())?;
    assert_eq!(plain_display.layers[0].image.width, 400);
    Ok(())
}

#[test]
fn a_button_state_image_falls_back_to_the_normal_one() {
    // A layout that paints only some states still has to draw the button: a
    // missing `hover-image`, `pressed-image` or `disabled-image` falls back to
    // `normal-image` instead of leaving a hole in the page.
    let document = roxmltree::Document::parse(
        r#"<Button id="next" action="install" normal-image="normal.png" hover-image="hover.png" />"#,
    )
    .expect("layout parses");
    let button = document.root_element();
    let mut interaction = InteractionState::default();
    assert_eq!(
        button_image(button, &interaction, &HashMap::new()),
        Some("normal.png")
    );

    // Hovering has artwork of its own; pressing does not, so the press is
    // drawn with the normal image rather than with the hover one.
    interaction.hovered_control = Some("next".to_string());
    assert_eq!(
        button_image(button, &interaction, &HashMap::new()),
        Some("hover.png")
    );
    interaction.pressed_control = Some("next".to_string());
    assert_eq!(
        button_image(button, &interaction, &HashMap::new()),
        Some("normal.png")
    );

    // A button held back by its condition is drawn from `disabled-image` when
    // it declares one, whatever the pointer is doing.
    let document = roxmltree::Document::parse(
        r#"<Button id="gated" action="install" enabled-when="terms:checked"
                   normal-image="normal.png" hover-image="hover.png"
                   disabled-image="disabled.png" />"#,
    )
    .expect("layout parses");
    let gated = document.root_element();
    assert_eq!(
        button_image(gated, &InteractionState::default(), &HashMap::new()),
        Some("disabled.png")
    );
    let gated_interaction = InteractionState {
        hovered_control: Some("gated".to_string()),
        ..Default::default()
    };
    assert_eq!(
        button_image(gated, &gated_interaction, &HashMap::new()),
        Some("disabled.png")
    );

    // A control with no id cannot be hovered or pressed at all, which is how
    // an unbound button behaves.
    let document = roxmltree::Document::parse(
        r#"<Button action="install" normal-image="normal.png" hover-image="hover.png" />"#,
    )
    .expect("layout parses");
    let unbound = InteractionState {
        hovered_control: Some("next".to_string()),
        pressed_control: Some("next".to_string()),
        ..Default::default()
    };
    assert_eq!(
        button_image(document.root_element(), &unbound, &HashMap::new()),
        Some("normal.png")
    );
}

#[test]
fn a_button_waits_for_each_state_its_condition_can_name() {
    // `enabled-when` is what makes one control depend on another. The four
    // states the guide lists decide on the checkbox or the panel they name,
    // and a condition the runtime does not understand holds the button back
    // rather than letting a click through.
    let document = roxmltree::Document::parse(
        r#"<Page>
             <Button id="checked" enabled-when="terms:checked" />
             <Button id="unchecked" enabled-when="terms:unchecked" />
             <Button id="visible" enabled-when="panel:visible" />
             <Button id="hidden" enabled-when="panel:hidden" />
             <Button id="elsewhere" enabled-when="anything:checked" />
             <Button id="unknown_state" enabled-when="terms:whenever" />
             <Button id="no_state" enabled-when="terms" />
             <Button id="both" enabled-when="terms:checked, panel:visible" />
             <Button id="spaced" enabled-when="terms:checked , panel:visible" />
             <Button id="trailing" enabled-when="terms:checked," />
             <Button id="unconditional" />
           </Page>"#,
    )
    .expect("layout parses");

    let fields = HashMap::new();
    let mut interaction = InteractionState::default();
    interaction
        .checkbox_states
        .insert("terms".to_string(), false);
    assert!(button_enabled(
        node_with_id(&document, "unchecked"),
        &interaction,
        &fields
    ));
    assert!(!button_enabled(
        node_with_id(&document, "checked"),
        &interaction,
        &fields
    ));
    assert!(button_enabled(
        node_with_id(&document, "hidden"),
        &interaction,
        &fields
    ));
    assert!(!button_enabled(
        node_with_id(&document, "visible"),
        &interaction,
        &fields
    ));

    interaction
        .checkbox_states
        .insert("terms".to_string(), true);
    assert!(button_enabled(
        node_with_id(&document, "checked"),
        &interaction,
        &fields
    ));
    assert!(!button_enabled(
        node_with_id(&document, "unchecked"),
        &interaction,
        &fields
    ));
    interaction
        .panel_visibility
        .insert("panel".to_string(), true);
    assert!(button_enabled(
        node_with_id(&document, "visible"),
        &interaction,
        &fields
    ));
    assert!(!button_enabled(
        node_with_id(&document, "hidden"),
        &interaction,
        &fields
    ));

    // The runtime carries no rules about which control a condition names, so
    // any id works; only the state has to be one it knows.
    interaction
        .checkbox_states
        .insert("anything".to_string(), true);
    assert!(button_enabled(
        node_with_id(&document, "elsewhere"),
        &interaction,
        &fields
    ));
    assert!(!button_enabled(
        node_with_id(&document, "unknown_state"),
        &interaction,
        &fields
    ));
    assert!(!button_enabled(
        node_with_id(&document, "no_state"),
        &interaction,
        &fields
    ));
    // One control may wait for several others: a condition that lists
    // more than one `id:state` holds only when every one of them does.
    interaction
        .panel_visibility
        .insert("panel".to_string(), true);
    assert!(button_enabled(
        node_with_id(&document, "both"),
        &interaction,
        &fields
    ));
    assert!(button_enabled(
        node_with_id(&document, "spaced"),
        &interaction,
        &fields
    ));
    interaction
        .panel_visibility
        .insert("panel".to_string(), false);
    assert!(!button_enabled(
        node_with_id(&document, "both"),
        &interaction,
        &fields
    ));
    // A comma with nothing after it is not a condition that holds.
    assert!(!button_enabled(
        node_with_id(&document, "trailing"),
        &interaction,
        &fields
    ));

    // A button without a condition is enabled, which is what makes the
    // attribute opt-in.
    assert!(button_enabled(
        node_with_id(&document, "unconditional"),
        &interaction,
        &fields
    ));
}

#[test]
fn a_field_checks_the_value_the_project_asks_it_to() {
    // The rules a TextInput declares about the value the user gives it: it
    // may be required, it may have to be this long, and it may have to fit a
    // mask. A field with no rules, and an optional field left empty, are
    // valid; a broken rule names the message the layout wrote for it.
    let document = parsed_layout(
        r#"<Page>
             <TextInput id="plain" />
             <TextInput id="needed" required="true" required-message="@need_it" />
             <TextInput id="shortest" min-length="3" min-length-message="@longer" />
             <TextInput id="longest" max-length="3" max-length-message="@shorter" />
             <TextInput id="named" pattern="*.exe" pattern-message="@exe_only" />
             <TextInput id="letter" pattern="?.exe" />
             <TextInput id="optional" required="false" pattern="*.exe" />
           </Page>"#,
    );
    let state = |id: &str, value: &str| field_state(node_with_id(&document, id), value);

    assert!(state("plain", "").valid);
    assert!(state("plain", "anything").valid);
    assert!(!state("needed", "").valid);
    assert_eq!(state("needed", "").message.as_deref(), Some("@need_it"));
    assert!(state("needed", "x").valid);
    assert!(state("needed", "x").message.is_none());

    // Lengths count characters, so a Chinese name is not measured in bytes.
    assert!(!state("shortest", "安装").valid);
    assert!(state("shortest", "安装包").valid);
    assert_eq!(
        state("shortest", "安装").message.as_deref(),
        Some("@longer")
    );
    assert!(!state("longest", "abcd").valid);
    assert!(state("longest", "abc").valid);
    assert_eq!(
        state("longest", "abcd").message.as_deref(),
        Some("@shorter")
    );

    // The mask is not a regular expression: `*` is any run of characters,
    // `?` exactly one, and the whole value has to match.
    assert!(state("named", "setup.exe").valid);
    assert!(!state("named", "setup").valid);
    assert_eq!(
        state("named", "setup").message.as_deref(),
        Some("@exe_only")
    );
    assert!(state("letter", "a.exe").valid);
    assert!(!state("letter", "ab.exe").valid);
    // A rule without a message leaves the field invalid without words: the
    // control that waits for it is the whole answer.
    assert!(state("letter", "ab.exe").message.is_none());
    assert!(mask_matches("*.exe", ".exe"));
    // `?:*` is what a project writes for "a drive letter and whatever
    // follows it", which is how an install directory is asked for.
    assert!(mask_matches("?:*", "C:\\Program Files\\Demo"));
    assert!(!mask_matches("?:*", "Program Files"));
    assert!(!mask_matches("?:*", ""));

    // An optional field the user left empty passes the rules that speak
    // about the value it would hold.
    assert!(state("optional", "").valid);
}

#[test]
fn a_button_waits_for_the_field_its_condition_names() -> anyhow::Result<()> {
    // A condition names a text field the way it names a checkbox, so a
    // button that starts an install waits for a value the project accepts.
    let files = one_page_project(
        r#"<Page width="200" height="100">
             <TextInput id="dir" required="true" pattern="?:*" required-message="@dir_needed"
                        position="absolute" left="0" top="0" width="120" height="20" />
             <Button id="go" action="install" enabled-when="dir:valid" text="Go"
                     position="absolute" left="0" top="40" width="60" height="20" />
             <Button id="explain" action="install" enabled-when="dir:invalid" text="?"
                     position="absolute" left="80" top="40" width="60" height="20" />
           </Page>"#,
        r#"{"dir_needed": "请填写安装目录"}"#,
    );
    let clickable = |ui: &RuntimeUi, left: i32, top: i32| {
        ui.actions
            .iter()
            .any(|region| region.left == left && region.top == top)
    };
    let holding = |value: &str| {
        let mut interaction = InteractionState::default();
        interaction
            .text_input_values
            .insert("dir".to_string(), value.to_string());
        interaction
    };

    // An empty field is what `required` speaks about, so the button that
    // starts the install is inert and carries no hover either.
    let empty = drawn_at_96(&files, &InteractionState::default())?;
    assert!(
        !clickable(&empty, 0, 40),
        "a click reached a waiting button"
    );
    assert!(clickable(&empty, 80, 40));
    assert!(
        !empty
            .hover_regions
            .iter()
            .any(|region| region.left == 0 && region.top == 40)
    );

    // A path the project accepts hands the button back.
    let filled = drawn_at_96(&files, &holding("C:\\Program Files\\Demo"))?;
    assert!(clickable(&filled, 0, 40));
    assert!(!clickable(&filled, 80, 40));

    // Clearing the field takes the click away again, which is what the
    // keystroke path does when it rebuilds the page.
    let cleared = drawn_at_96(&files, &holding(""))?;
    assert!(!clickable(&cleared, 0, 40));
    Ok(())
}

#[test]
fn a_hint_shows_the_rule_the_value_breaks() -> anyhow::Result<()> {
    // The label that names a field draws the words of the rule its value
    // breaks first, in the language the project ships, and nothing at all
    // while the value is one the project accepts.
    let files = one_page_project(
        r##"<Page width="200" height="100">
             <TextInput id="dir" required="true" pattern="?:*"
                        required-message="@dir_needed" pattern-message="@dir_absolute"
                        position="absolute" left="0" top="0" width="120" height="20" />
             <Label id="hint" value-source="field-error:dir"
                    position="absolute" left="0" top="30" width="200" height="16"
                    color="#FFFFFFFF" />
             <Label id="unknown" value-source="field-error:nowhere"
                    position="absolute" left="0" top="50" width="200" height="16"
                    color="#FFFFFFFF" />
           </Page>"##,
        r#"{"dir_needed": "请填写安装目录", "dir_absolute": "安装目录要写完整"}"#,
    );
    let hint = |ui: &RuntimeUi| {
        ui.texts
            .iter()
            .find(|layer| layer.top == 30)
            .map(visible_text)
    };
    let holding = |value: &str| {
        let mut interaction = InteractionState::default();
        interaction
            .text_input_values
            .insert("dir".to_string(), value.to_string());
        interaction
    };

    let empty = drawn_at_96(&files, &InteractionState::default())?;
    assert_eq!(hint(&empty).as_deref(), Some("请填写安装目录"));
    // A label naming a field the page does not declare has nothing to say.
    assert!(!empty.texts.iter().any(|layer| layer.top == 50));

    let partial = drawn_at_96(&files, &holding("Program Files"))?;
    assert_eq!(hint(&partial).as_deref(), Some("安装目录要写完整"));

    let complete = drawn_at_96(&files, &holding("C:\\Program Files\\Demo"))?;
    assert_eq!(hint(&complete), None);
    Ok(())
}

#[test]
fn a_select_offers_the_options_the_page_declares() -> anyhow::Result<()> {
    // A select is a choice the page offers, not only the language control:
    // its rows are the `<Option>` children the layout declares, the closed
    // control reads the value in use, and a click records the row the user
    // picks. An option the layout hides is not offered.
    let files = one_page_project(
        r##"<Page width="400" height="200">
             <Select id="mode" position="absolute" left="10" top="10" width="140" height="24">
               <Option value="quick" text="@mode_quick" />
               <Option value="full" text="@mode_full" />
               <Option value="secret" text="Hidden" visible="false" />
             </Select>
             <Button id="go" action="install" enabled-when="mode:full" text="Go"
                     position="absolute" left="10" top="60" width="80" height="24" />
           </Page>"##,
        r#"{"mode_quick": "快速安装", "mode_full": "完整安装"}"#,
    );
    let holding = |value: &str| {
        let mut interaction = InteractionState::default();
        interaction
            .choices
            .insert("mode".to_string(), value.to_string());
        interaction
    };
    let started = |ui: &RuntimeUi| {
        ui.actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::Install))
    };

    // Closed, the control reads the option in use: the first one until the
    // user picks another, the picked one afterwards. Clicking it asks the
    // runtime for its own menu rather than the language list.
    let closed = drawn_at_96(&files, &InteractionState::default())?;
    assert_eq!(visible_text(&closed.texts[0]), "快速安装");
    assert!(closed.menu.is_none(), "a closed select recorded a menu");
    assert!(closed.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::ToggleSelectMenu { ref id } if id == "mode"
    )));

    // The value the button beside it waits for is the one the user picked,
    // which is what makes a select worth more than its own text.
    assert!(!started(&closed), "the install started on the first option");
    let picked = drawn_at_96(&files, &holding("full"))?;
    assert_eq!(visible_text(&picked.texts[0]), "完整安装");
    assert!(
        started(&picked),
        "the picked value never reached the button"
    );

    // Open, it lists the options in the order the layout declares them,
    // each in its own words, with the row in use marked.
    let open = drawn_with_menu(&files, &holding("full"), "mode")?;
    let rows = open.menu.as_ref().expect("the menu was open");
    assert_eq!(
        rows.values,
        ["quick", "full"],
        "a hidden option was offered"
    );
    assert!(!rows.language, "a project's own select listed locales");
    assert_eq!(rows.chosen, Some(1));
    assert_eq!(
        open.overlay_texts
            .iter()
            .map(visible_text)
            .collect::<Vec<_>>(),
        ["快速安装", "完整安装"]
    );
    assert!(open.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::ChooseOption { ref id, ref value } if id == "mode" && value == "quick"
    )));
    Ok(())
}

#[test]
fn a_radio_group_holds_one_value_at_a_time() -> anyhow::Result<()> {
    // A radio button answers for its group rather than for itself: the
    // layout may mark one as the default, a click on either names the group
    // and the value it picks, and the rest of the page reads that choice the
    // way it reads a select's.
    let project = |checked: &str| {
        let mut files = one_page_project(
            &format!(
                r##"<Page width="400" height="200">
                      <RadioButton id="quick" group="mode" value="quick" text="@mode_quick"
                                   checked="{checked}"
                                   position="absolute" left="10" top="10" width="140" height="20"
                                   unchecked-image="file='assets/checkbox-0.png' dest='0,1,16,17'"
                                   checked-image="file='assets/checkbox-2.png' dest='0,1,16,17'" />
                      <RadioButton id="full" group="mode" value="full" text="@mode_full"
                                   position="absolute" left="10" top="40" width="140" height="20"
                                   unchecked-image="file='assets/checkbox-0.png' dest='0,1,16,17'"
                                   checked-image="file='assets/checkbox-2.png' dest='0,1,16,17'" />
                      <Button id="go" action="install" enabled-when="mode:full" text="Go"
                              position="absolute" left="10" top="80" width="80" height="24" />
                    </Page>"##
            ),
            r#"{"mode_quick": "快速安装", "mode_full": "完整安装"}"#,
        );
        for name in ["checkbox-0.png", "checkbox-2.png"] {
            files.insert(format!("assets/{name}"), example_asset(name));
        }
        files
    };
    let picked = |value: &str| {
        let mut interaction = InteractionState::default();
        interaction
            .choices
            .insert("mode".to_string(), value.to_string());
        interaction
    };
    let artwork = |ui: &RuntimeUi| {
        ui.layers
            .iter()
            .map(|layer| layer.image.pixels.clone())
            .collect::<Vec<_>>()
    };
    let on = super::decode_image(&example_asset("checkbox-2.png"))?.pixels;
    let off = super::decode_image(&example_asset("checkbox-0.png"))?.pixels;
    let started = |ui: &RuntimeUi| {
        ui.actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::Install))
    };

    // The layout's own default stands until the user picks another row,
    // and only one radio of the group is on at a time.
    let fresh = drawn_at_96(&project("true"), &InteractionState::default())?;
    assert_eq!(visible_text(&fresh.texts[0]), "快速安装");
    assert_eq!(visible_text(&fresh.texts[1]), "完整安装");
    assert_eq!(artwork(&fresh), [on.clone(), off.clone()]);
    assert!(
        !started(&fresh),
        "the install started on the row the layout defaults to"
    );
    // A click on either radio names the group and the value it stands for.
    assert!(fresh.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::ChooseOption { ref id, ref value } if id == "mode" && value == "full"
    )));

    // A group the layout marks nowhere holds no value at all: no row of it
    // carries a mark, and a condition naming one of its values stays unmet.
    let unmarked = drawn_at_96(&project("false"), &InteractionState::default())?;
    assert_eq!(artwork(&unmarked), [off.clone(), off.clone()]);
    assert!(!started(&unmarked), "an unset group let the install start");

    // The choice replaces the layout's default for the whole group, which
    // is what hands the button beside them the value it waits for.
    let chosen = drawn_at_96(&project("true"), &picked("full"))?;
    assert_eq!(artwork(&chosen), [off.clone(), on.clone()]);
    assert!(
        started(&chosen),
        "the picked value never reached the button"
    );

    // Picking the other row moves the mark back and takes the click away
    // again, so the group always holds exactly one value.
    let flipped = drawn_at_96(&project("false"), &picked("quick"))?;
    assert_eq!(artwork(&flipped), [on.clone(), off.clone()]);
    assert!(
        !started(&flipped),
        "a button stayed live after the group moved off its value"
    );
    Ok(())
}

/// A rectangle to compare a hit region or a layer against.
fn area(left: i32, top: i32, width: i32, height: i32) -> LayerRect {
    LayerRect {
        left,
        top,
        width,
        height,
    }
}

/// A page holding one scrollable list, with a button that is not part of it.
///
/// Every row is tall enough that six of them need more room than the list
/// has, which is what makes it scrollable at all.
fn scrollable_project(rows: usize) -> HashMap<String, Vec<u8>> {
    let mut layout = String::from(
        r##"<Page width="400" height="300">
             <VBox id="list" scrollable="true" position="absolute" left="10" top="10"
                   width="200" height="100">"##,
    );
    for index in 0..rows {
        layout.push_str(&format!(
            r#"<Button id="row{index}" action="install" text="Row {index}"
                       width="200" height="30" />"#
        ));
    }
    layout.push_str(
        r##"</VBox>
             <Button id="outside" action="close" text="Outside"
                     position="absolute" left="10" top="200" width="100" height="20" />
           </Page>"##,
    );
    one_page_project(&layout, "{}")
}

/// The same page, with the list declared without an id.
fn nameless_list_project() -> HashMap<String, Vec<u8>> {
    one_page_project(
        r##"<Page width="400" height="300">
             <VBox scrollable="true" position="absolute" left="10" top="10"
                   width="200" height="100">
               <Button id="row0" action="install" text="Row 0" width="200" height="30" />
               <Button id="row1" action="install" text="Row 1" width="200" height="30" />
               <Button id="row2" action="install" text="Row 2" width="200" height="30" />
               <Button id="row3" action="install" text="Row 3" width="200" height="30" />
             </VBox>
           </Page>"##,
        "{}",
    )
}

/// A page whose list is scrolled to one offset, which is the state a wheel
/// or a click on the scrollbar leaves behind.
fn scrolled(offset: i32) -> InteractionState {
    let mut interaction = InteractionState::default();
    interaction
        .scroll_offsets
        .insert("list".to_string(), offset);
    interaction
}

/// Every click region that starts an install, in the order they were laid
/// out.
fn install_regions(ui: &RuntimeUi) -> Vec<LayerRect> {
    ui.actions
        .iter()
        .filter(|region| matches!(region.action, WindowAction::Install))
        .map(|region| {
            area(
                region.left,
                region.top,
                region.right - region.left,
                region.bottom - region.top,
            )
        })
        .collect()
}

/// Every region that pages the list through its scrollbar, tagged with the
/// direction it moves in.
fn page_regions(ui: &RuntimeUi) -> Vec<(bool, LayerRect)> {
    ui.actions
        .iter()
        .filter_map(|region| match region.action {
            WindowAction::ScrollPage { ref id, forward } if id == "list" => Some((
                forward,
                area(
                    region.left,
                    region.top,
                    region.right - region.left,
                    region.bottom - region.top,
                ),
            )),
            _ => None,
        })
        .collect()
}

/// Whether the page drew a layer exactly filling `rect`.
fn drew_layer(ui: &RuntimeUi, rect: LayerRect) -> bool {
    ui.layers
        .iter()
        .chain(ui.overlay_layers.iter())
        .any(|layer| {
            layer.left == rect.left
                && layer.top == rect.top
                && layer.width == rect.width
                && layer.height == rect.height
        })
}

/// The words every text layer on the page draws, in the order they were laid
/// out.
fn drawn_words(ui: &RuntimeUi) -> Vec<String> {
    ui.texts.iter().map(visible_text).collect()
}

#[test]
fn a_scrollable_container_shows_the_part_it_is_scrolled_to() -> anyhow::Result<()> {
    // A list taller than the room it has shows one window onto its rows: the
    // offset moves them, a row that moved past the container's edge is
    // neither drawn nor clicked, and an offset past the end of the list
    // stops there instead of showing blank space.
    let files = scrollable_project(6);

    let top = drawn_at_96(&files, &InteractionState::default())?;
    assert_eq!(top.scroll_views.len(), 1, "the page kept no scroll view");
    let view = &top.scroll_views[0];
    assert_eq!(view.id, "list");
    assert_eq!(view.area, area(10, 10, 200, 100));
    assert_eq!(view.viewport, area(10, 10, 200, 100));
    assert_eq!(view.content, 180, "the list did not say what it holds");
    assert_eq!(view.offset, 0);
    assert_eq!(view.max_offset(), 80);
    // Rows four and five lie past the edge, and the row that only half fits
    // is drawn and clicked only in the part that shows.
    assert_eq!(
        install_regions(&top),
        [
            area(10, 10, 200, 30),
            area(10, 40, 200, 30),
            area(10, 70, 200, 30),
            area(10, 100, 200, 10),
        ],
        "the rows past the edge stayed clickable"
    );
    assert_eq!(
        drawn_words(&top),
        ["Row 0", "Row 1", "Row 2", "Row 3", "Outside"]
    );

    // Scrolled by sixty pixels the rows move up together, and what left the
    // view through the top is gone the same way.
    let middle = drawn_at_96(&files, &scrolled(60))?;
    assert_eq!(middle.scroll_views[0].offset, 60);
    assert_eq!(
        install_regions(&middle),
        [
            area(10, 10, 200, 30),
            area(10, 40, 200, 30),
            area(10, 70, 200, 30),
            area(10, 100, 200, 10),
        ],
    );
    assert_eq!(
        drawn_words(&middle),
        ["Row 2", "Row 3", "Row 4", "Row 5", "Outside"]
    );

    // An offset past the end of the list is clamped to the end, so the last
    // row comes to rest against the container's bottom edge.
    let end = drawn_at_96(&files, &scrolled(1000))?;
    assert_eq!(end.scroll_views[0].offset, 80);
    let end_rows = install_regions(&end);
    assert_eq!(end_rows.first(), Some(&area(10, 10, 200, 10)));
    assert_eq!(
        end_rows.last(),
        Some(&area(10, 80, 200, 30)),
        "the last row did not come to rest at the edge"
    );
    assert_eq!(end_rows.last().map(|row| row.bottom()), Some(110));
    Ok(())
}

#[test]
fn a_scrollbar_says_where_the_list_stands() -> anyhow::Result<()> {
    // The bar is drawn where the view ends and as long as the share of the
    // list the view shows, and a click on either part of the track moves the
    // view by one of its own pages -- which is what makes the bar usable
    // without dragging the thumb.
    let files = scrollable_project(6);

    let top = drawn_at_96(&files, &InteractionState::default())?;
    // A hundred of the list's hundred and eighty pixels fit the view, so the
    // thumb covers a little over half the track and starts at its top.
    assert!(
        drew_layer(&top, area(202, 10, 8, 100)),
        "no track was drawn"
    );
    assert!(
        drew_layer(&top, area(202, 10, 8, 56)),
        "the thumb did not say how much of the list is in view"
    );
    assert_eq!(page_regions(&top), [(true, area(202, 66, 8, 44))]);

    // At the end of the list the thumb reaches the other end of the track,
    // and the part that pages back is the one that is left.
    let end = drawn_at_96(&files, &scrolled(80))?;
    assert!(drew_layer(&end, area(202, 54, 8, 56)));
    assert_eq!(page_regions(&end), [(false, area(202, 10, 8, 44))]);

    // A list whose rows fit its view gets no bar at all, and nothing to page
    // through: there is nowhere to scroll to.
    let short = drawn_at_96(&scrollable_project(2), &InteractionState::default())?;
    assert_eq!(short.scroll_views[0].max_offset(), 0);
    assert!(
        page_regions(&short).is_empty(),
        "a short list offered a bar"
    );
    assert!(!drew_layer(&short, area(202, 10, 8, 100)));

    // A container that asks to scroll without an id has no name to keep a
    // position under, so it stays a plain container rather than sharing one
    // with every other nameless list on the page.
    let nameless = drawn_at_96(&nameless_list_project(), &InteractionState::default())?;
    assert!(nameless.scroll_views.is_empty());
    assert_eq!(
        install_regions(&nameless).len(),
        4,
        "a nameless container hid rows it should have shown"
    );
    Ok(())
}

#[test]
fn a_disabled_button_registers_no_click_and_no_hover() {
    // While the condition is unmet the button is inert: no action region, so
    // the click that would start an install cannot land, and no hover region,
    // so it does not light up either.
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let translations = HashMap::new();
    let document = roxmltree::Document::parse(
        r#"<Page>
             <Button id="install" action="install" enabled-when="terms:checked"
                     normal-image="normal.png" hover-image="hover.png"
                     disabled-image="disabled.png" />
           </Page>"#,
    )
    .expect("layout parses");
    let button = node_with_id(&document, "install");
    let rect = LayerRect {
        left: 10,
        top: 20,
        width: 100,
        height: 30,
    };

    let mut interaction = InteractionState::default();
    interaction
        .checkbox_states
        .insert("terms".to_string(), false);
    let context = context_for(&files, &config, &translations, &interaction);
    let mut actions = Vec::new();
    let mut hovers = Vec::new();
    push_action(button, rect, &mut actions, &mut Vec::new(), &context);
    push_hover_region(button, rect, &context, &mut hovers);
    assert!(actions.is_empty());
    assert!(hovers.is_empty());

    // Once the condition holds it answers with the action it declares, over
    // the rectangle it was placed at.
    let mut interaction = InteractionState::default();
    interaction
        .checkbox_states
        .insert("terms".to_string(), true);
    let context = context_for(&files, &config, &translations, &interaction);
    let mut actions = Vec::new();
    let mut hovers = Vec::new();
    push_action(button, rect, &mut actions, &mut Vec::new(), &context);
    push_hover_region(button, rect, &context, &mut hovers);
    assert_eq!(actions.len(), 1);
    assert!(matches!(actions[0].action, WindowAction::Install));
    assert_eq!(
        (
            actions[0].left,
            actions[0].top,
            actions[0].right,
            actions[0].bottom
        ),
        (10, 20, 110, 50)
    );
    assert_eq!(hovers.len(), 1);
    assert_eq!(hovers[0].id, "install");
}

#[test]
fn a_styled_image_draws_into_a_sub_rectangle_at_the_opacity_it_declares() -> anyhow::Result<()> {
    // `file='...' dest='...' fade='...'` is the form the example's window
    // buttons use: artwork inset inside a larger hit area, faded into the
    // page. The destination is relative to the control, not to the page.
    let mut files = one_page_project(
        r##"<Page width="400" height="200">
              <Button id="close" action="close" position="absolute" left="100" top="50"
                      width="34" height="34"
                      normal-image="file='assets/checkbox-2.png' dest='7,7,27,27' fade='160'" />
            </Page>"##,
        "{}",
    );
    files.insert(
        "assets/checkbox-2.png".to_string(),
        example_asset("checkbox-2.png"),
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    assert_eq!(ui.layers.len(), 1);
    let layer = &ui.layers[0];
    assert_eq!(
        (layer.left, layer.top, layer.width, layer.height),
        (107, 57, 20, 20)
    );
    assert_eq!(layer.alpha, 160);

    // The destination follows the control onto a scaled display.
    let scaled = drawn_for_display(&files, &InteractionState::default(), 2.0, true)?;
    let layer = &scaled.layers[0];
    assert_eq!(
        (layer.left, layer.top, layer.width, layer.height),
        (214, 114, 40, 40)
    );
    assert_eq!(layer.alpha, 160);
    Ok(())
}

#[test]
fn flow_attributes_become_the_item_a_container_shares_space_with() {
    // The container reads its children through these fields, so an attribute
    // that stopped being read would silently drop the sizing a layout asked
    // for, and the row would be laid out at the wrong widths.
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let translations = HashMap::new();
    let interaction = InteractionState::default();
    let context = context_for(&files, &config, &translations, &interaction);
    let document = roxmltree::Document::parse(
        r##"<Page>
              <Button id="sized" width="100" padding="0 10" margin-left="5"
                      flex-grow="1" flex-shrink="0.5" min-width="20" flex-basis="30" />
              <Button id="fixed" width="80" padding="4" margin="2" />
              <Button id="tall" height="60" padding="2" min-height="30" />
              <Spacer id="grow" flex-grow="1" />
            </Page>"##,
    )
    .expect("layout parses");

    // `flex-basis` reserves room before free space is shared out, so an item
    // that declares one keeps growing instead of freezing at that size.
    let sized = flow_item_for_node(
        node_with_id(&document, "sized"),
        FlowAxis::Horizontal,
        400,
        &context,
    );
    assert_eq!(sized.fixed_width, None);
    assert_eq!(sized.flex_basis, 30 + 10 + 10 + 5);
    assert_eq!(sized.flex_grow, 1.0);
    assert_eq!(sized.flex_shrink, 0.5);
    assert_eq!(sized.min_width, 20);

    // Without a basis the item claims its width, padding and margin included.
    let fixed = flow_item_for_node(
        node_with_id(&document, "fixed"),
        FlowAxis::Horizontal,
        400,
        &context,
    );
    assert_eq!(fixed.fixed_width, Some(80 + 4 + 4 + 2 + 2));
    assert_eq!(fixed.flex_basis, 0);

    // `Spacer` declares no size at all: growing is the whole of what it does.
    let grow = flow_item_for_node(
        node_with_id(&document, "grow"),
        FlowAxis::Horizontal,
        400,
        &context,
    );
    assert_eq!(grow.fixed_width, None);
    assert_eq!(grow.flex_grow, 1.0);
    assert_eq!(grow.flex_shrink, 1.0);

    // A vertical container reads the same attributes off the other edge:
    // `height` is its main axis and `min-height` its floor.
    let tall = flow_item_for_node(
        node_with_id(&document, "tall"),
        FlowAxis::Vertical,
        400,
        &context,
    );
    assert_eq!(tall.fixed_width, Some(60 + 2 + 2));
    assert_eq!(tall.min_width, 30);
}

#[test]
fn a_shrinking_row_stops_at_the_minimum_its_items_declare() {
    // `flex-shrink` is how a row fits a fixed button beside text, and
    // `min-width` is what keeps a control readable: a row overflows before it
    // squeezes an item past the floor its layout declared.
    let item = |fixed: i32, shrink: f32, min_width: i32| FlowItem {
        fixed_width: Some(fixed),
        flex_grow: 0.0,
        flex_shrink: shrink,
        min_width,
        flex_basis: 0,
    };

    // 684px of content in a 400px row, and no floor to hold the text back.
    assert_eq!(
        flow_widths(&[item(500, 1.0, 0), item(184, 0.0, 0)], 400, 0),
        [216, 184]
    );
    // The 500px item can only give up 200px, so the row stays overflowing
    // rather than shrinking it past `min-width`.
    assert_eq!(
        flow_widths(&[item(500, 1.0, 300), item(184, 0.0, 0)], 400, 0),
        [300, 184]
    );
    // `flex-shrink="0"` is what keeps a button at its designed width, so the
    // item that may shrink carries the whole overflow.
    assert_eq!(
        flow_widths(&[item(500, 0.0, 0), item(400, 1.0, 0)], 400, 0),
        [500, 0]
    );
}

#[test]
fn item_spacing_and_gap_leave_the_same_distance_between_items() -> anyhow::Result<()> {
    // `gap` is the spelling the dialog layouts use and `item-spacing` the one
    // the example pages use; both have to leave the same distance, and a
    // layout that writes both gets the specific one.
    let layout = |attributes: &str| {
        format!(
            r##"<Page width="400" height="100">
              <HBox position="absolute" left="0" top="0" width="400" height="40" {attributes}>
                <Button id="first" action="install" width="100" height="40" />
                <Button id="second" action="close" width="100" height="40" />
              </HBox>
            </Page>"##
        )
    };
    let second_left = |attributes: &str| -> anyhow::Result<i32> {
        let files = one_page_project(&layout(attributes), "{}");
        let ui = drawn_at_96(&files, &InteractionState::default())?;
        let second = ui
            .actions
            .iter()
            .find(|region| matches!(region.action, WindowAction::Close))
            .expect("the close button is clickable");
        Ok(second.left)
    };

    assert_eq!(second_left("")?, 100);
    assert_eq!(second_left(r#"gap="16""#)?, 116);
    assert_eq!(second_left(r#"item-spacing="16""#)?, 116);
    assert_eq!(second_left(r#"item-spacing="16" gap="40""#)?, 116);
    Ok(())
}

#[test]
fn padding_and_margin_take_one_to_four_values_and_their_single_side_forms() {
    // Both shorthands promise CSS semantics and the example layouts mix them
    // with the single-side forms, which stand alone and override whatever the
    // shorthand said about that edge.
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let translations = HashMap::new();
    let interaction = InteractionState::default();
    let context = context_for(&files, &config, &translations, &interaction);
    let insets = |markup: &str, name: &str| {
        let document = roxmltree::Document::parse(markup).expect("layout parses");
        insets_for_node(document.root_element(), name, &context)
    };

    assert_eq!(
        inset_edges(insets(r#"<Box padding="8" />"#, "padding")),
        (8, 8, 8, 8)
    );
    assert_eq!(
        inset_edges(insets(r#"<Box padding="10 20" />"#, "padding")),
        (10, 20, 10, 20)
    );
    assert_eq!(
        inset_edges(insets(r#"<Box padding="1 2 3" />"#, "padding")),
        (1, 2, 3, 2)
    );
    assert_eq!(
        inset_edges(insets(r#"<Box padding="1 2 3 4" />"#, "padding")),
        (1, 2, 3, 4)
    );
    // A single side overrides the shorthand it is written beside.
    assert_eq!(
        inset_edges(insets(r#"<Box margin="10 20" margin-top="4" />"#, "margin")),
        (4, 20, 10, 20)
    );
    assert_eq!(
        inset_edges(insets(r#"<Box margin-left="6" />"#, "margin")),
        (0, 0, 0, 6)
    );
    assert_eq!(
        inset_edges(insets(r#"<Box padding-right="7" />"#, "padding")),
        (0, 7, 0, 0)
    );
    // Padding and margin are read apart from each other, so one attribute
    // never moves the other.
    assert_eq!(
        inset_edges(insets(r#"<Box padding="8" />"#, "margin")),
        (0, 0, 0, 0)
    );

    // Every value assumes 96 DPI and scales with the display.
    let scaled = LayoutContext {
        dpi: DpiContext {
            scale: 2.0,
            use_2x: true,
        },
        ..context
    };
    let document =
        roxmltree::Document::parse(r#"<Box margin="1 2 3 4" />"#).expect("layout parses");
    assert_eq!(
        inset_edges(insets_for_node(document.root_element(), "margin", &scaled)),
        (2, 4, 6, 8)
    );
}

#[test]
fn justify_content_places_the_run_inside_the_room_it_has() -> anyhow::Result<()> {
    // Centring a row is how the dialogs and the uninstall page keep their
    // content in the middle whatever a translation does to its width.
    let layout = |attributes: &str| {
        format!(
            r##"<Page width="400" height="100">
              <HBox position="absolute" left="0" top="0" width="400" height="40" {attributes}>
                <Button id="first" action="minimize" width="100" height="40" />
                <Button id="second" action="close" width="100" height="40" />
              </HBox>
            </Page>"##
        )
    };
    let first_left = |attributes: &str| -> anyhow::Result<i32> {
        let files = one_page_project(&layout(attributes), "{}");
        let ui = drawn_at_96(&files, &InteractionState::default())?;
        let first = ui
            .actions
            .iter()
            .find(|region| matches!(region.action, WindowAction::Minimize))
            .expect("the first button is clickable");
        Ok(first.left)
    };

    // Two 100px items leave 200px, which the run shares by its alignment.
    assert_eq!(first_left("")?, 0);
    assert_eq!(first_left(r#"justify-content="center""#)?, 100);
    assert_eq!(first_left(r#"justify-content="end""#)?, 200);
    // `horizontal-align` is the same idea under the spelling the example uses.
    assert_eq!(first_left(r#"horizontal-align="right""#)?, 200);
    Ok(())
}

#[test]
fn align_self_overrides_the_alignment_of_its_container() -> anyhow::Result<()> {
    // `align-items` centres on the cross axis and one item can step out of
    // that with `align-self`, which is how a row keeps its text centred and
    // one control on the bottom edge.
    let files = one_page_project(
        r##"<Page width="400" height="100">
              <HBox position="absolute" left="0" top="0" width="400" height="100"
                    align-items="center" item-spacing="10">
                <Button id="middle" action="minimize" width="80" height="40" />
                <Button id="bottom" action="close" width="80" height="40" align-self="end" />
                <Button id="top" action="install" width="80" height="40" align-self="start" />
              </HBox>
            </Page>"##,
        "{}",
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    let top_of = |action: fn(&WindowAction) -> bool| -> i32 {
        ui.actions
            .iter()
            .find(|region| action(&region.action))
            .expect("the button is clickable")
            .top
    };
    assert_eq!(
        top_of(|action| matches!(action, WindowAction::Minimize)),
        30
    );
    assert_eq!(top_of(|action| matches!(action, WindowAction::Close)), 60);
    assert_eq!(top_of(|action| matches!(action, WindowAction::Install)), 0);

    // A vertical container measures its cross axis across the page instead, so
    // `align-self="end"` pushes the item to the right edge.
    let files = one_page_project(
        r##"<Page width="400" height="100">
              <VBox position="absolute" left="0" top="0" width="400" height="100">
                <Button id="left" action="minimize" width="80" height="20" />
                <Button id="right" action="close" width="80" height="20" align-self="end" />
              </VBox>
            </Page>"##,
        "{}",
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    let left_of = |action: fn(&WindowAction) -> bool| -> i32 {
        ui.actions
            .iter()
            .find(|region| action(&region.action))
            .expect("the button is clickable")
            .left
    };
    assert_eq!(
        left_of(|action| matches!(action, WindowAction::Minimize)),
        0
    );
    assert_eq!(left_of(|action| matches!(action, WindowAction::Close)), 320);
    Ok(())
}

#[test]
fn each_container_tag_accepts_the_alignment_spelling_it_documents() {
    // The two spellings mean the main and the cross axis of the tag that
    // carries them, not a fixed direction, and `Content` stacks vertically
    // only when it says so.
    let document = roxmltree::Document::parse(
        r##"<Page>
              <HBox id="row" />
              <VBox id="column" horizontal-align="center" />
              <Content id="default" layout="horizontal" horizontal-align="right"
                       vertical-align="center" />
              <Content id="vertical" layout="vertical" />
            </Page>"##,
    )
    .expect("layout parses");
    assert!(matches!(
        flow_axis(node_with_id(&document, "row")),
        Some(FlowAxis::Horizontal)
    ));
    assert!(matches!(
        flow_axis(node_with_id(&document, "column")),
        Some(FlowAxis::Vertical)
    ));
    assert!(matches!(
        flow_axis(node_with_id(&document, "default")),
        Some(FlowAxis::Horizontal)
    ));
    assert!(matches!(
        flow_axis(node_with_id(&document, "vertical")),
        Some(FlowAxis::Vertical)
    ));

    // A horizontal row reads both spellings: the main axis first.
    let content = node_with_id(&document, "default");
    assert_eq!(main_alignment(content, FlowAxis::Horizontal), Some("right"));
    assert_eq!(
        cross_alignment(content, FlowAxis::Horizontal),
        Some("center")
    );
    // A vertical column has no horizontal main axis, so the same attribute
    // there is its cross alignment instead.
    let column = node_with_id(&document, "column");
    assert_eq!(main_alignment(column, FlowAxis::Vertical), None);
    assert_eq!(cross_alignment(column, FlowAxis::Vertical), Some("center"));
    // One item steps out of whatever the container asked for.
    let document = roxmltree::Document::parse(
        r##"<Page><HBox id="row" align-items="center" /><Box id="item" align-self="end" /></Page>"##,
    )
    .expect("layout parses");
    assert_eq!(
        cross_alignment_for_item(
            node_with_id(&document, "item"),
            node_with_id(&document, "row"),
            FlowAxis::Horizontal
        ),
        Some("end")
    );
    assert_eq!(
        cross_alignment_for_item(
            node_with_id(&document, "row"),
            node_with_id(&document, "row"),
            FlowAxis::Horizontal
        ),
        Some("center")
    );
}

#[test]
fn a_wrapping_row_gives_each_line_the_height_of_its_tallest_item() -> anyhow::Result<()> {
    // A narrow window reflows a wrapping row, and the next line starts below
    // the tallest item of the current one, so cards of different heights do
    // not overlap each other.
    let files = one_page_project(
        r##"<Page width="260" height="200">
              <HBox position="absolute" left="0" top="0" width="260" height="200"
                    flex-wrap="true" gap="10">
                <Button id="first" action="minimize" width="120" height="40" />
                <Button id="taller" action="close" width="120" height="70" />
                <Button id="next_line" action="install" width="120" height="30" />
              </HBox>
            </Page>"##,
        "{}",
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    let region = |action: fn(&WindowAction) -> bool| -> (i32, i32) {
        let region = ui
            .actions
            .iter()
            .find(|region| action(&region.action))
            .expect("the button is clickable");
        (region.left, region.top)
    };
    // Two 120px buttons and the gap fill the row, so the third wraps.
    assert_eq!(
        region(|action| matches!(action, WindowAction::Minimize)),
        (0, 0)
    );
    assert_eq!(
        region(|action| matches!(action, WindowAction::Close)),
        (130, 0)
    );
    // The line was 70px tall, the tallest card on it, and the gap follows it.
    assert_eq!(
        region(|action| matches!(action, WindowAction::Install)),
        (0, 80)
    );
    Ok(())
}

#[test]
fn a_spacer_takes_what_the_fixed_items_leave() -> anyhow::Result<()> {
    // `Spacer` draws nothing: what it does is push the items after it to the
    // far end, which is how the example keeps its agreement row and its
    // buttons apart.
    let files = one_page_project(
        r##"<Page width="400" height="60">
              <HBox position="absolute" left="0" top="0" width="400" height="60"
                    align-items="center">
                <Button id="near" action="minimize" width="100" height="40" />
                <Spacer flex-grow="1" />
                <Button id="far" action="close" width="100" height="40" />
              </HBox>
            </Page>"##,
        "{}",
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    let near = ui
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::Minimize))
        .expect("the first button is clickable");
    let far = ui
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::Close))
        .expect("the second button is clickable");
    assert_eq!((near.left, near.right), (0, 100));
    // The spacer absorbed the 200px between the two fixed buttons.
    assert_eq!((far.left, far.right), (300, 400));
    Ok(())
}

#[test]
fn a_nested_container_reports_the_extent_its_children_need() {
    // A panel without a declared size is as big as what it holds: along its
    // own axis its children add up with their gaps, across it the largest
    // child wins, and its own padding is counted exactly once. Measuring the
    // wrong edge is what used to collapse a dialog row.
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let translations = HashMap::new();
    let interaction = InteractionState::default();
    let context = context_for(&files, &config, &translations, &interaction);
    let document = roxmltree::Document::parse(
        r##"<Page>
              <VBox id="panel" padding="2">
                <Label id="one" text="one" height="20" width="60" />
                <Label id="two" text="two" height="30" width="90" />
              </VBox>
            </Page>"##,
    )
    .expect("layout parses");
    let panel = node_with_id(&document, "panel");
    // Stacked: 20 + 30, plus the container's own top and bottom padding.
    assert_eq!(
        container_intrinsic_size(panel, FlowAxis::Vertical, &context),
        50 + 4
    );
    // Across: the tallest child, and the padding is added once and not twice.
    assert_eq!(
        container_intrinsic_size(panel, FlowAxis::Horizontal, &context),
        90 + 4
    );

    // An outer row places that panel with the same measurement, so a layout
    // does not have to declare a size for a wrapper.
    let document = roxmltree::Document::parse(
        r##"<Page>
              <HBox id="row">
                <VBox id="wrap" padding="2">
                  <Label id="only" text="one" height="20" width="60" />
                </VBox>
              </HBox>
            </Page>"##,
    )
    .expect("layout parses");
    assert_eq!(
        container_intrinsic_size(node_with_id(&document, "row"), FlowAxis::Vertical, &context),
        24
    );
}

#[test]
fn an_element_is_pinned_by_the_edge_attribute_it_carries() {
    // `right` and `bottom` measure from the far edge and `inset` is the
    // shorthand for the near ones. A declared near edge wins over both,
    // because the layout has already said where the element starts.
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let config = serde_json::json!({});
    let translations = HashMap::new();
    let interaction = InteractionState::default();
    let context = context_for(&files, &config, &translations, &interaction);

    let from_the_right = parsed_layout(r#"<Box width="60" right="10" />"#);
    assert_eq!(
        anchored_left(from_the_right.root_element(), 0, 60, 400, &context),
        330
    );
    let from_the_bottom = parsed_layout(r#"<Box height="30" bottom="20" />"#);
    assert_eq!(
        anchored_top(from_the_bottom.root_element(), 0, 30, 200, &context),
        150
    );
    // The shorthand insets every edge at once.
    let shorthand = parsed_layout(r#"<Box width="60" inset="8" />"#);
    assert_eq!(
        anchored_left(shorthand.root_element(), 0, 60, 400, &context),
        8
    );
    assert_eq!(
        anchored_top(shorthand.root_element(), 0, 30, 200, &context),
        8
    );
    // A single side stands on its own, and `left` beats the shorthand.
    let one_side = parsed_layout(r#"<Box width="60" inset-left="12" />"#);
    assert_eq!(
        anchored_left(one_side.root_element(), 0, 60, 400, &context),
        12
    );
    // The far edge has single-side forms too, and they measure the way the
    // edge attribute they name does.
    let far_side = parsed_layout(r#"<Box width="60" inset-right="18" />"#);
    assert_eq!(
        anchored_left(far_side.root_element(), 0, 60, 400, &context),
        322
    );
    let below = parsed_layout(r#"<Box height="30" inset-bottom="26" />"#);
    assert_eq!(
        anchored_top(below.root_element(), 0, 30, 200, &context),
        144
    );
    let both_edges = parsed_layout(r#"<Box width="60" left="25" inset="8" />"#);
    assert_eq!(
        anchored_left(both_edges.root_element(), 0, 60, 400, &context),
        25
    );
    // The base the page placed the element at is added to the inset, not
    // replaced by it.
    assert_eq!(
        anchored_left(shorthand.root_element(), 100, 60, 400, &context),
        108
    );
    // The page itself is the parent an absolutely positioned control is
    // measured against, so the far edge is the page's own width.
    let at_the_far_edge = parsed_layout(r#"<Box width="100" right="0" />"#);
    assert_eq!(
        anchored_left(at_the_far_edge.root_element(), 0, 100, 400, &context),
        300
    );
}

#[test]
fn a_label_takes_its_text_font_and_alignment_from_the_layout() -> anyhow::Result<()> {
    // A Label is the control whose whole content is text, so its attributes
    // are the ones a project tunes per language. `value` is accepted where
    // `text` is, and the alignment is what keeps a centred line centred
    // instead of starting at its left edge.
    let files = one_page_project(
        r##"<Page width="400" height="200">
              <Label id="version" position="absolute" left="10" top="10" width="380" height="18"
                     value="@version_label" font-size="16" font-weight="bold"
                     color="#CCFFFFFF" textalign="center" />
              <Label id="plain" position="absolute" left="10" top="40" width="100" height="18"
                     text="plain" />
            </Page>"##,
        r##"{"version_label":"v2026.9.17-r2"}"##,
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;

    assert_eq!(ui.texts.len(), 2);
    let version = &ui.texts[0];
    assert_eq!(visible_text(version), "v2026.9.17-r2");
    assert_eq!(version.font_size, 16);
    assert!(version.bold);
    assert!(matches!(version.alignment, TextAlignment::Center));
    // Text is drawn with the RGB part of the colour, alpha ignored.
    assert_eq!(version.runs[0].color.0, parse_color("#FFFFFF").0);
    // A label without an alignment starts at its own left edge, unlike a
    // button whose text is centred by default.
    assert!(matches!(ui.texts[1].alignment, TextAlignment::Left));

    // The font size follows the display like every other measurement.
    let scaled = drawn_for_display(&files, &InteractionState::default(), 2.0, true)?;
    assert_eq!(scaled.texts[0].font_size, 32);
    Ok(())
}

#[test]
fn value_sources_read_the_config_the_disk_and_the_running_step() -> anyhow::Result<()> {
    // The three sources the guide lists. `config:` walks the project file,
    // `disk-free:` asks Windows about the volume a field points at, and the
    // two formats turn the number they find into text a user reads.
    let config = serde_json::json!({
        "project": { "version": "2026.9.17-r2" },
        "install": { "required_space_mb": 200, "default_path": "C:\\Program Files\\Demo" }
    });
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let translations = HashMap::new();
    let mut interaction = InteractionState::default();
    interaction
        .text_input_values
        .insert("editDir".to_string(), "C:\\Program Files\\Demo".to_string());
    let context = context_for(&files, &config, &translations, &interaction);

    assert_eq!(
        resolve_value_source("config:project.version", None, &context).as_deref(),
        Some("2026.9.17-r2")
    );
    assert_eq!(
        resolve_value_source("config:install.default_path", None, &context).as_deref(),
        Some("C:\\Program Files\\Demo")
    );
    // `size-mb` reads the configured mebibytes; without a format the number
    // is shown as it stands.
    assert_eq!(
        resolve_value_source(
            "config:install.required_space_mb",
            Some("size-mb"),
            &context
        )
        .as_deref(),
        Some("200 MB")
    );
    assert_eq!(
        resolve_value_source("config:install.required_space_mb", None, &context).as_deref(),
        Some("200")
    );
    // A path the project file does not have has nothing to show.
    assert_eq!(
        resolve_value_source("config:install.missing", None, &context),
        None
    );

    // `disk-free:` measures the volume the named field points at, and `size`
    // formats the bytes it reports.
    let free = disk_free_bytes(Path::new("C:\\Program Files\\Demo"))
        .context("the demo drive reports no free space")?;
    let formatted = format_size_bytes(free);
    assert_eq!(
        resolve_value_source("disk-free:editDir", Some("size"), &context).as_deref(),
        Some(formatted.as_str())
    );
    // A field the user has not filled in yet has no path to measure, and a
    // source nothing recognises resolves to nothing.
    assert_eq!(
        resolve_value_source("disk-free:nothing", Some("size"), &context),
        None
    );
    assert_eq!(resolve_value_source("something:else", None, &context), None);
    Ok(())
}

#[test]
fn a_bound_label_shows_its_own_text_beside_the_value_it_reads() -> anyhow::Result<()> {
    // A layout writes a localized label and the runtime appends the value, so
    // the same markup reads in every language: "Required: 200 MB". A source
    // with nothing to show leaves a placeholder rather than an empty line.
    let layout = r##"<Page width="400" height="100">
              <Label id="space" position="absolute" left="0" top="0" width="300" height="18"
                     text="@required_space" value-source="config:install.required_space_mb"
                     value-format="size-mb" />
              <Label id="none" position="absolute" left="0" top="20" width="300" height="18"
                     text="@available_space" value-source="config:install.missing" />
            </Page>"##;
    let locale = r##"{"required_space":"Required: ","available_space":"Available: "}"##;
    let files = one_page_project_with(
        serde_json::json!({
            "resources": { "locales_dir": "locales" },
            "install": { "required_space_mb": 200 },
            "wizard": { "pages": [{ "layout": "layouts/page.xml" }] }
        }),
        layout,
        locale,
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    assert_eq!(visible_text(&ui.texts[0]), "Required: 200 MB");
    assert_eq!(visible_text(&ui.texts[1]), "Available: --");
    Ok(())
}

#[test]
fn a_hidden_element_takes_its_whole_subtree_with_it() -> anyhow::Result<()> {
    // `visible="false"` on an ancestor hides everything under it, which is how
    // a project keeps an alternative panel out of the window until it is
    // asked for. The rest of the page is unaffected.
    let layout = |visible: &str| {
        format!(
            r##"<Page width="400" height="200">
              <Box id="panel" position="absolute" left="0" top="0" width="200" height="100"
                   visible="{visible}" background="#FF303F4B">
                <Button id="inside" action="install" position="absolute" left="10" top="10"
                        width="100" height="30" />
                <Label id="caption" position="absolute" left="10" top="50" width="100"
                       height="18" text="caption" />
              </Box>
              <Button id="outside" action="close" position="absolute" left="10" top="120"
                      width="100" height="30" />
            </Page>"##
        )
    };
    let ui = drawn_at_96(
        &one_page_project(&layout("false"), "{}"),
        &InteractionState::default(),
    )?;
    assert!(
        !ui.actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::Install))
    );
    assert!(
        ui.actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::Close))
    );
    assert!(
        !ui.texts
            .iter()
            .map(visible_text)
            .any(|text| text == "caption")
    );
    // The panel's own fill is not painted either.
    assert!(
        !ui.layers
            .iter()
            .any(|layer| (layer.width, layer.height) == (200, 100))
    );

    // The same layout with the attribute turned on draws the branch again.
    let shown = drawn_at_96(
        &one_page_project(&layout("true"), "{}"),
        &InteractionState::default(),
    )?;
    assert!(
        shown
            .actions
            .iter()
            .any(|region| matches!(region.action, WindowAction::Install))
    );
    assert!(
        shown
            .layers
            .iter()
            .any(|layer| (layer.width, layer.height) == (200, 100))
    );
    assert!(
        shown
            .texts
            .iter()
            .map(visible_text)
            .any(|text| text == "caption")
    );
    Ok(())
}

#[test]
fn a_panel_pair_shows_the_panel_and_only_the_control_that_fits() -> anyhow::Result<()> {
    // `toggle_panel:<id>:show` and `:hide` are two controls on either side of
    // the same panel: while the panel is closed the show control is the one
    // drawn, and expanding the panel swaps them over.
    let files = one_page_project(
        r##"<Page width="400" height="200">
              <Box id="panel" position="absolute" left="0" top="40" width="400" height="80"
                   visible="false" background="#FF303F4B" />
              <Button id="show" action="toggle_panel:panel:show" position="absolute"
                      left="0" top="0" width="100" height="30" />
              <Button id="hide" action="toggle_panel:panel:hide" position="absolute"
                      left="120" top="0" width="100" height="30" />
            </Page>"##,
        "{}",
    );
    let collapsed = drawn_at_96(&files, &InteractionState::default())?;
    assert!(collapsed.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::SetPanelVisibility { ref id, visible: true } if id == "panel"
    )));
    assert!(!collapsed.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::SetPanelVisibility { visible: false, .. }
    )));
    assert!(
        !collapsed
            .layers
            .iter()
            .any(|layer| (layer.width, layer.height) == (400, 80))
    );

    let mut interaction = InteractionState::default();
    interaction
        .panel_visibility
        .insert("panel".to_string(), true);
    let expanded = drawn_at_96(&files, &interaction)?;
    assert!(expanded.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::SetPanelVisibility { ref id, visible: false } if id == "panel"
    )));
    assert!(!expanded.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::SetPanelVisibility { visible: true, .. }
    )));
    assert!(
        expanded
            .layers
            .iter()
            .any(|layer| (layer.width, layer.height) == (400, 80))
    );
    Ok(())
}

#[test]
fn a_progress_bar_paints_a_rounded_track_and_follows_the_live_value() -> anyhow::Result<()> {
    // `background` is the track and `border-radius` rounds it, so a thin bar
    // reads as a pill. The authored `progress` is what an idle wizard shows,
    // a running task overrides it, and the authored value comes back.
    let mut files = one_page_project(
        r##"<Page width="400" height="100">
              <ProgressBar id="bar" position="absolute" left="10" top="20" width="200"
                           height="10" progress="40" border-radius="5"
                           background="#FF4C5868" bar-image="assets/bar_installing.png" />
            </Page>"##,
        "{}",
    );
    files.insert(
        "assets/bar_installing.png".to_string(),
        example_asset("bar_installing.png"),
    );

    let idle = drawn_at_96(&files, &InteractionState::default())?;
    assert_eq!(idle.layers.len(), 2);
    let track = &idle.layers[0];
    assert_eq!(
        (track.left, track.top, track.width, track.height),
        (10, 20, 200, 10)
    );
    // The rounded corner is cut away and the middle of the track is painted.
    let alpha = |x: usize, y: usize| track.image.pixels[(y * 200 + x) * 4 + 3];
    assert_eq!(alpha(0, 0), 0);
    assert_eq!(alpha(100, 5), 255);
    // 40% of the 200px control.
    assert_eq!(idle.layers[1].width, 80);

    // A task that reports its own progress takes the bar over...
    let running = drawn_at_96(
        &files,
        &InteractionState {
            progress: Some(90),
            ..Default::default()
        },
    )?;
    assert_eq!(running.layers[1].width, 180);
    // ...and a task that has not started yet draws the track alone.
    let waiting = drawn_at_96(
        &files,
        &InteractionState {
            progress: Some(0),
            ..Default::default()
        },
    )?;
    assert_eq!(waiting.layers.len(), 1);

    // With nothing running the authored value is drawn again.
    let idle_again = drawn_at_96(&files, &InteractionState::default())?;
    assert_eq!(idle_again.layers[1].width, 80);
    Ok(())
}

#[test]
fn every_action_in_the_table_answers_with_its_own_window_action() {
    // The actions table is the contract for what a layout may ask the runtime
    // to do, so each row has to reach the action it names; a row that stopped
    // mapping would leave its button doing nothing at all.
    let document = roxmltree::Document::parse(
        r#"<Page>
             <Button id="minimize" action="minimize" />
             <Button id="close" action="close" />
             <Button id="close_confirm" action="close_confirm" />
             <Button id="cancel" action="cancel" />
             <Button id="pick_directory" action="pick_directory" target="editDir" />
             <Button id="open_key" action="open_url:help" />
             <Button id="open_url" action="open_url:https://example.test/help" />
             <Button id="install" action="install" />
             <Button id="uninstall" action="uninstall" />
             <Button id="launch_app" action="launch_app" />
             <Button id="finish" action="finish" />
             <Button id="switch_language" action="switch_language" />
             <Button id="next" action="next" />
             <Button id="back" action="back" />
             <Button id="show_panel" action="toggle_panel:panel:show" />
             <Button id="hide_panel" action="toggle_panel:panel:hide" />
             <Button id="dialog_ok" action="dialog_ok" />
             <Button id="dialog_cancel" action="dialog_cancel" />
             <Button id="invented" action="not_a_real_action" />
           </Page>"#,
    )
    .expect("layout parses");
    let config = serde_json::json!({
        "links": { "help": "https://example.test/help" }
    });
    let files: HashMap<String, Vec<u8>> = HashMap::new();
    let translations = HashMap::new();
    let interaction = InteractionState::default();
    let context = context_for(&files, &config, &translations, &interaction);
    let action = |id: &str| -> Option<WindowAction> {
        let mut actions = Vec::new();
        push_action(
            node_with_id(&document, id),
            LayerRect {
                left: 0,
                top: 0,
                width: 10,
                height: 10,
            },
            &mut actions,
            &mut Vec::new(),
            &context,
        );
        actions.into_iter().next().map(|region| region.action)
    };

    assert!(matches!(action("minimize"), Some(WindowAction::Minimize)));
    assert!(matches!(action("close"), Some(WindowAction::Close)));
    assert!(matches!(
        action("close_confirm"),
        Some(WindowAction::CloseConfirm)
    ));
    assert!(matches!(action("cancel"), Some(WindowAction::Cancel)));
    assert!(matches!(
        action("pick_directory"),
        Some(WindowAction::PickDirectory { ref id }) if id == "editDir"
    ));
    assert!(matches!(
        action("open_key"),
        Some(WindowAction::OpenLink(ref target)) if target == "https://example.test/help"
    ));
    assert!(matches!(
        action("open_url"),
        Some(WindowAction::OpenLink(ref target)) if target == "https://example.test/help"
    ));
    assert!(matches!(action("install"), Some(WindowAction::Install)));
    assert!(matches!(action("uninstall"), Some(WindowAction::Uninstall)));
    assert!(matches!(
        action("launch_app"),
        Some(WindowAction::LaunchApp)
    ));
    // The finish page closes the wizard, which is the same action as `close`.
    assert!(matches!(action("finish"), Some(WindowAction::Close)));
    assert!(matches!(
        action("switch_language"),
        Some(WindowAction::ToggleSelectMenu { ref id }) if id == "switch_language"
    ));
    assert!(matches!(action("next"), Some(WindowAction::NextPage)));
    assert!(matches!(action("back"), Some(WindowAction::PreviousPage)));
    assert!(matches!(
        action("show_panel"),
        Some(WindowAction::SetPanelVisibility { ref id, visible: true }) if id == "panel"
    ));
    assert!(matches!(
        action("hide_panel"),
        Some(WindowAction::SetPanelVisibility { ref id, visible: false }) if id == "panel"
    ));
    assert!(matches!(action("dialog_ok"), Some(WindowAction::DialogOk)));
    assert!(matches!(
        action("dialog_cancel"),
        Some(WindowAction::DialogCancel)
    ));
    // A row nothing implements leaves the control inert rather than closing
    // the wizard by accident.
    assert!(action("invented").is_none());
}

#[test]
fn an_element_answers_the_pointer_only_when_it_declares_an_action() -> anyhow::Result<()> {
    // The guide's rule for promoting artwork or a label into a link: without
    // an `action` a control is inert even when it covers a clickable area,
    // which is what stops a decoration from swallowing a click.
    let mut files = one_page_project(
        r##"<Page width="400" height="200">
              <Label id="link" action="open_url:https://example.test/help"
                     position="absolute" left="0" top="0" width="100" height="20" text="help" />
              <Label id="labelless" position="absolute" left="0" top="0" width="100"
                     height="20" text="decoration" />
              <Image id="inert_icon" src="assets/checkbox-0.png" position="absolute"
                     left="0" top="0" width="20" height="20" />
              <Button id="bare_button" position="absolute" left="0" top="0" width="40"
                      height="20" />
              <Image id="picker" action="pick_directory" target="editDir" cursor="hand"
                     src="assets/checkbox-0.png" position="absolute" left="120" top="0"
                     width="20" height="20" />
            </Page>"##,
        "{}",
    );
    files.insert(
        "assets/checkbox-0.png".to_string(),
        example_asset("checkbox-0.png"),
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;

    // Only the two controls that declare an action are in the list, even
    // though the others are drawn on top of the same spot.
    assert_eq!(ui.actions.len(), 2);
    assert!(ui.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::OpenLink(ref target) if target == "https://example.test/help"
    )));
    assert!(ui.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::PickDirectory { ref id } if id == "editDir"
    )));
    // The artwork is still drawn where the layout put it.
    assert!(
        ui.layers
            .iter()
            .any(|layer| (layer.width, layer.height) == (20, 20))
    );

    // A button that is in a flow container is clickable through the action it
    // declares; a select answers with the language menu, which is not an
    // `action` attribute value on a plain control.
    let files = one_page_project(
        r##"<Page width="400" height="200">
              <Select id="lang" action="switch_language" position="absolute" left="0" top="0"
                      width="96" height="26">
                <Option value="zh-CN" text="简体中文" />
                <Option value="en-US" text="English" />
              </Select>
            </Page>"##,
        "{}",
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    assert!(ui.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::ToggleSelectMenu { ref id } if id == "lang"
    )));
    // A page draws no menu until one is opened, so there is nothing to
    // walk yet.
    assert!(ui.menu.is_none());
    Ok(())
}

/// A checkbox that is given coordinates behaves like one in a flow: it draws
/// the image for its state, and it registers the click that flips that state.
///
/// The shipped uninstall page places its keep-data box absolutely, so a
/// page-level checkbox that reached neither the image nor the click region
/// left that box drawn as a caption that nobody could toggle.
#[test]
fn an_absolutely_placed_checkbox_draws_its_state_image_and_toggles() -> anyhow::Result<()> {
    let project = |checked: &str| {
        let mut files = one_page_project(
            &format!(
                r##"<Page width="400" height="200">
                      <Checkbox id="chkKeep" text="Keep my data" checked="{checked}"
                                position="absolute" left="20" top="30" width="240" height="20"
                                unchecked-image="file='assets/checkbox-0.png' dest='0,1,16,17'"
                                checked-image="file='assets/checkbox-2.png' dest='0,1,16,17'" />
                    </Page>"##
            ),
            "{}",
        );
        for name in ["checkbox-0.png", "checkbox-2.png"] {
            files.insert(format!("assets/{name}"), example_asset(name));
        }
        files
    };

    let checked = drawn_at_96(&project("true"), &InteractionState::default())?;
    let unchecked = drawn_at_96(&project("false"), &InteractionState::default())?;

    // Flipping a checkbox is a click, so the region and the state it reports
    // have to be there for a box the layout gave coordinates to.
    let region = checked
        .actions
        .iter()
        .find(|region| matches!(region.action, WindowAction::ToggleCheckbox { .. }))
        .context("an absolutely placed checkbox registers no click")?;
    assert!(matches!(
        &region.action,
        WindowAction::ToggleCheckbox { id, checked } if id == "chkKeep" && *checked
    ));
    assert_eq!(
        (region.left, region.top, region.right, region.bottom),
        (20, 30, 260, 50),
        "the region does not cover the control"
    );

    // The state chooses the artwork, so the two runs cannot draw the same
    // pixels where the box is.
    let artwork = |ui: &RuntimeUi| {
        ui.layers
            .iter()
            .map(|layer| layer.image.pixels.clone())
            .collect::<Vec<_>>()
    };
    assert!(
        !checked.layers.is_empty(),
        "the checkbox drew no state image"
    );
    assert_ne!(
        artwork(&checked),
        artwork(&unchecked),
        "both states drew the same artwork"
    );
    Ok(())
}

#[test]
fn a_closed_language_select_draws_its_arrow_over_its_fill_and_outline() -> anyhow::Result<()> {
    // The select is the one control a project skins with three pieces: a fill,
    // an outline, and the arrow that says the list opens. The arrow sits in
    // from the far edge and is centred, and both move with the display like
    // every other measurement in the layout.
    let markup = r##"<Page width="400" height="200">
              <Select id="lang" action="switch_language" position="absolute" left="10" top="10"
                      width="96" height="26" background="#FF303F4B" border-color="#1AFFFFFF"
                      border-width="1" border-radius="8" font-size="12"
                      dropdown-image="assets/select-arrow.png"
                      dropdown-open-image="assets/select-arrow-up.png"
                      dropdown-image-width="8" dropdown-image-height="6">
                <Option value="zh-CN" text="简体中文" />
                <Option value="en-US" text="English" />
              </Select>
            </Page>"##;
    let mut files = one_page_project(markup, "{}");
    files.insert(
        "assets/select-arrow.png".to_string(),
        example_asset("select-arrow.png"),
    );
    files.insert(
        "assets/select-arrow-up.png".to_string(),
        example_asset("select-arrow-up.png"),
    );
    // The second locale the layout offers, so the select can be read in it.
    files.insert("locales/en-US.json".to_string(), b"{}".to_vec());

    let ui = drawn_at_96(&files, &InteractionState::default())?;
    // The fill, the outline over it, then the arrow: 10px in from the far
    // edge, centred vertically in the control.
    assert_eq!(ui.layers.len(), 3);
    let fill = &ui.layers[0];
    assert_eq!(
        (fill.left, fill.top, fill.width, fill.height),
        (10, 10, 96, 26)
    );
    assert_eq!((ui.layers[1].width, ui.layers[1].height), (96, 26));
    let arrow = &ui.layers[2];
    assert_eq!(
        (arrow.left, arrow.top, arrow.width, arrow.height),
        (10 + 96 - 8 - 10, 10 + (26 - 6) / 2, 8, 6)
    );
    // The arrow pointing down is the one a closed list shows.
    let down = super::decode_image(&example_asset("select-arrow.png"))?;
    assert_eq!(arrow.image.pixels, down.pixels);
    // The option in use is the text the select reads, not the first one.
    assert_eq!(visible_text(&ui.texts[0]), "简体中文");
    assert_eq!(visible_text(&english_select(&files)?.texts[0]), "English");

    // An open list points the other way, and a scaled display draws the arrow
    // at twice the size, twice the inset from the edge.
    let open = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        Some("lang"),
        &InteractionState::default(),
        RuntimeMode::Installer,
        None,
    )?;
    let arrow = &open.layers[2];
    let up = super::decode_image(&example_asset("select-arrow-up.png"))?;
    assert_eq!(arrow.image.pixels, up.pixels);
    let scaled = drawn_for_display(&files, &InteractionState::default(), 2.0, true)?;
    let arrow = &scaled.layers[2];
    assert_eq!(
        (arrow.left, arrow.top, arrow.width, arrow.height),
        (2 * (10 + 96 - 8 - 10), 2 * (10 + (26 - 6) / 2), 16, 12)
    );
    Ok(())
}

/// The same select read in another locale, so the text on it is the language
/// the wizard is running in rather than the first option in the layout.
fn english_select(files: &HashMap<String, Vec<u8>>) -> anyhow::Result<RuntimeUi> {
    load_layout(
        files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "en-US",
        None,
        &InteractionState::default(),
        RuntimeMode::Installer,
        None,
    )
}

/// The colour a solid layer is filled with, read at its middle.
///
/// A fill is drawn inside a rounded rectangle, so its corners stay clear;
/// the middle is the one pixel a radius can never clip away.
fn fill_color(layer: &ImageLayer) -> [u8; 4] {
    let x = layer.image.width as usize / 2;
    let y = layer.image.height as usize / 2;
    let offset = (y * layer.image.width as usize + x) * 4;
    [
        layer.image.pixels[offset],
        layer.image.pixels[offset + 1],
        layer.image.pixels[offset + 2],
        layer.image.pixels[offset + 3],
    ]
}

#[test]
fn a_language_menu_lists_its_options_and_marks_the_one_in_use() -> anyhow::Result<()> {
    // The menu is drawn over the page, one row per option, and the row of the
    // language being read is filled so the list says where the user is. The
    // highlight a user moves with the arrow keys takes over that fill, and
    // falls back to it when the layout reserves no colour of its own.
    let markup = |highlight: &str| {
        format!(
            r##"<Page width="400" height="200">
              <Select id="lang" action="switch_language" position="absolute" left="10" top="10"
                      width="96" height="26" background="#FF303F4B" font-size="12"
                      popup-width="127" popup-row-height="26" popup-padding="2"
                      popup-background="#FF42515E"
                      popup-selected-background="#FF495A68" {highlight}>
                <Option value="zh-CN" text="简体中文" />
                <Option value="en-US" text="English" />
                <Option value="hidden" text="Hidden" visible="false" />
              </Select>
            </Page>"##
        )
    };
    let plain = one_page_project(&markup(""), "{}");
    let with_highlight =
        one_page_project(&markup(r##"popup-highlight-background="#FF00C4B2""##), "{}");
    let menu = |files: &HashMap<String, Vec<u8>>, interaction: &InteractionState| {
        load_layout(
            files,
            DpiContext {
                scale: 1.0,
                use_2x: false,
            },
            "zh-CN",
            Some("lang"),
            interaction,
            RuntimeMode::Installer,
            None,
        )
    };

    let ui = menu(&plain, &InteractionState::default())?;
    // Two options are offered, and the one hidden in the layout is not.
    let rows = ui.menu.as_ref().expect("the menu was open");
    assert_eq!(rows.values, ["zh-CN", "en-US"]);
    assert!(rows.language);
    assert_eq!(ui.overlay_texts.len(), 2);
    assert_eq!(visible_text(&ui.overlay_texts[0]), "简体中文");
    assert_eq!(visible_text(&ui.overlay_texts[1]), "English");
    // The popup is its own fill plus the row of the current locale, which
    // sits one padding step inside it.
    assert_eq!(ui.overlay_layers.len(), 2);
    let popup = &ui.overlay_layers[0];
    assert_eq!(
        (popup.left, popup.top, popup.width, popup.height),
        (10 + 96 - 127, 10 + 26 + 4, 127, 26 * 2 + 4)
    );
    assert_eq!(fill_color(popup), [0x5E, 0x51, 0x42, 0xFF]);
    let current = &ui.overlay_layers[1];
    assert_eq!(
        (current.left, current.top, current.width, current.height),
        (popup.left + 2, popup.top + 2, 127 - 4, 26)
    );
    assert_eq!(fill_color(current), [0x68, 0x5A, 0x49, 0xFF]);

    // Selecting a row switches to that locale, one region per option.
    assert!(ui.actions.iter().any(|region| matches!(
        region.action,
        WindowAction::SelectLanguage(ref locale) if locale == "en-US"
    )));
    assert_eq!(
        ui.actions
            .iter()
            .filter(|region| matches!(region.action, WindowAction::SelectLanguage(_)))
            .count(),
        2
    );

    // The row the arrow keys moved to is filled with the highlight colour,
    // while the language in use keeps its own.
    let moved = InteractionState {
        highlighted_option: Some(1),
        ..Default::default()
    };
    let highlighted = menu(&with_highlight, &moved)?;
    assert_eq!(highlighted.overlay_layers.len(), 3);
    let row = &highlighted.overlay_layers[2];
    assert_eq!((row.left, row.top), (popup.left + 2, popup.top + 2 + 26));
    assert_eq!(fill_color(row), [0xB2, 0xC4, 0x00, 0xFF]);

    // A layout that reserves no highlight colour gets the selected fill.
    let fallback = menu(&plain, &moved)?;
    assert_eq!(fallback.overlay_layers.len(), 3);
    let row = &fallback.overlay_layers[2];
    assert_eq!(fill_color(row), [0x68, 0x5A, 0x49, 0xFF]);
    Ok(())
}

#[test]
fn a_dialog_button_is_drawn_from_the_question_rather_than_the_layout() -> anyhow::Result<()> {
    // The dialog layout is written once and serves every question, so its
    // words come from the dialog state: the question itself, the confirming
    // label and the dismissing one. A role nothing provides draws nothing.
    let (mut files, _) = dialog_fixture();
    files.insert(
        "layouts/msgBox.xml".to_string(),
        br##"<Page width="400" height="230" background="#FF2A3844">
             <Label id="lblMsg" text="placeholder" value-source="dialog:message" width="336" height="24" />
             <Button id="btnCancel" action="dialog_cancel" visible-with="dismiss"
                     text="@cancel" value-source="dialog:dismiss" width="160" height="40" />
             <Button id="btnOK" action="dialog_ok" text="@ok" value-source="dialog:accept"
                     width="160" height="40" />
             <Button id="btnOdd" action="dialog_ok" text="@ok" value-source="dialog:something"
                     width="160" height="40" />
             <Label id="lblOdd" text="placeholder" value-source="dialog:something"
                    width="160" height="24" />
           </Page>"##
            .to_vec(),
    );
    let question = DialogState {
        kind: DialogKind::CloseConfirm,
        title: String::new(),
        message: "Discard the download?".to_string(),
        accept_label: "Continue".to_string(),
        dismiss_label: "Stay here".to_string(),
        buttons: Vec::new(),
    };
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        &interaction_with_dialog(question),
        RuntimeMode::Installer,
        None,
    )?;
    let texts: Vec<String> = ui.overlay_texts.iter().map(visible_text).collect();

    // The words come from the dialog, not from the locale table the layout
    // would otherwise read `@ok` and `@cancel` from.
    assert!(texts.iter().any(|text| text == "Discard the download?"));
    assert!(texts.iter().any(|text| text == "Continue"));
    assert!(texts.iter().any(|text| text == "Stay here"));
    assert!(!texts.iter().any(|text| text == "Exit"));
    assert!(!texts.iter().any(|text| text == "Keep going"));
    // A role the dialog does not answer leaves its control with no text, and
    // the authored placeholder is not shown in its place.
    assert!(!texts.iter().any(|text| text == "placeholder"));
    Ok(())
}

#[test]
fn a_link_the_project_does_not_configure_stays_plain_text() -> anyhow::Result<()> {
    // The guide's resolution order ends with a target that resolves to nothing
    // staying plain text: the words are still shown and nothing happens when
    // they are clicked, rather than the label failing to draw.
    let config = serde_json::json!({
        "resources": { "locales_dir": "locales" },
        "links": { "terms_of_service": "https://example.test/terms" },
        "wizard": { "pages": [{ "layout": "layouts/page.xml" }] }
    });
    let files = one_page_project_with(
        config,
        r##"<Page width="400" height="100">
              <Label id="terms" linkcolor="#00C4B2" color="#CCFFFFFF"
                     position="absolute" left="0" top="0" width="380" height="20"
                     text="read [the terms](agreement) and [the notes](missing)" />
            </Page>"##,
        "{}",
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;

    let runs = &ui.texts[0].runs;
    assert_eq!(runs.len(), 4);
    // The historical alias reaches the configured URL...
    assert_eq!(runs[1].text, "the terms");
    assert_eq!(runs[1].link.as_deref(), Some("https://example.test/terms"));
    // ...while a name the project does not carry stays a plain run: the words
    // are there, and they are not a click target.
    assert_eq!(runs[3].text, "the notes");
    assert_eq!(runs[3].link, None);
    assert_eq!(ui.text_hits.len(), 1);
    assert!(matches!(
        ui.text_hits[0].action,
        WindowAction::OpenLink(ref target) if target == "https://example.test/terms"
    ));
    // The whole sentence is drawn, link markup and all.
    assert_eq!(visible_text(&ui.texts[0]), "read the terms and the notes");
    Ok(())
}

#[test]
fn pick_directory_writes_to_the_field_the_page_offers_it() {
    // `target` names the field; without one the first writable TextInput is
    // used, a readonly field only as a last resort, and a page that declares
    // no field at all falls back to the one the runtime has recorded.
    let mut interaction = InteractionState::default();
    interaction
        .text_input_values
        .insert("editDir".to_string(), "C:\\Program Files\\Demo".to_string());

    // The target wins over the field order.
    let targeted = parsed_layout(
        r#"<Page><TextInput id="first" /><Button id="browse" action="pick_directory" target="editDir" /></Page>"#,
    );
    assert_eq!(
        pick_directory_target(node_with_id(&targeted, "browse"), &interaction).as_deref(),
        Some("editDir")
    );
    // Without one, the first field the user can type into is used.
    let two_fields = parsed_layout(
        r#"<Page><TextInput id="readonly" readonly="true" /><TextInput id="writable" /><Button id="browse" action="pick_directory" /></Page>"#,
    );
    assert_eq!(
        pick_directory_target(node_with_id(&two_fields, "browse"), &interaction).as_deref(),
        Some("writable")
    );
    // A page whose only field is a display field still gets the path, because
    // showing it somewhere is better than dropping the choice.
    let display_only = parsed_layout(
        r#"<Page><TextInput id="only" readonly="true" /><Button id="browse" action="pick_directory" /></Page>"#,
    );
    assert_eq!(
        pick_directory_target(node_with_id(&display_only, "browse"), &interaction).as_deref(),
        Some("only")
    );
    // A page with no field of its own falls back to what the runtime holds.
    let no_field = parsed_layout(r#"<Page><Button id="browse" action="pick_directory" /></Page>"#);
    assert_eq!(
        pick_directory_target(node_with_id(&no_field, "browse"), &interaction).as_deref(),
        Some("editDir")
    );
}

#[test]
fn text_colors_read_as_rgb_with_or_without_an_alpha_channel() {
    // The guide says colours accept both spellings and that text drawing
    // ignores alpha, so the two have to resolve to the same colour; anything
    // unreadable draws white rather than nothing.
    assert_eq!(parse_color("#00C4B2").0, parse_color("#FF00C4B2").0);
    assert_eq!(parse_color("#FFFFFF").0, parse_color("#00FFFFFF").0);
    let color = parse_color("#010203");
    assert_eq!(color.0 & 0xFF, 0x01);
    assert_eq!((color.0 >> 8) & 0xFF, 0x02);
    assert_eq!((color.0 >> 16) & 0xFF, 0x03);
    assert_eq!(parse_color("not a color").0, parse_color("#FFFFFF").0);
}

#[test]
fn a_typed_value_wins_over_the_bound_default() -> anyhow::Result<()> {
    // A field bound to the project file starts at the configured path, but a
    // value the user typed or picked has to stay on screen for the rest of
    // the run, and the field a `disk-free:` binding reads is the same one.
    let files = one_page_project_with(
        serde_json::json!({
            "resources": { "locales_dir": "locales" },
            "install": { "default_path": "C:\\Program Files\\Demo" },
            "wizard": { "pages": [{ "layout": "layouts/page.xml" }] }
        }),
        r##"<Page width="400" height="100">
              <TextInput id="editDir" position="absolute" left="10" top="10" width="200"
                         height="20" value-source="config:install.default_path" />
            </Page>"##,
        "{}",
    );
    let bound = drawn_at_96(&files, &InteractionState::default())?;
    assert_eq!(visible_text(&bound.texts[0]), "C:\\Program Files\\Demo");

    let mut interaction = InteractionState::default();
    interaction
        .text_input_values
        .insert("editDir".to_string(), "D:\\Games\\Demo".to_string());
    let typed = drawn_at_96(&files, &interaction)?;
    assert_eq!(visible_text(&typed.texts[0]), "D:\\Games\\Demo");
    Ok(())
}

#[test]
fn an_empty_field_is_one_a_user_can_click_into() -> anyhow::Result<()> {
    // A field with nothing in it draws no text, but it is still a field: it
    // takes the caret, which is how the value a page asks the user for gets
    // typed in at all. A readonly field stays out of it, as it does with
    // text.
    let files = one_page_project(
        r##"<Page width="400" height="200">
              <TextInput id="editDir" required="true"
                         position="absolute" left="10" top="10" width="200" height="20"
                         font-size="14" color="#FF00FF00" />
              <TextInput id="shown" readonly="true"
                         position="absolute" left="10" top="40" width="200" height="20" />
            </Page>"##,
        "{}",
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    assert!(ui.texts.is_empty(), "an empty field drew text");
    assert_eq!(ui.text_inputs.len(), 1);
    assert_eq!(ui.text_inputs[0].id, "editDir");
    assert_eq!(ui.text_inputs[0].text, "");
    // The caret follows the font and colour the field declares.
    assert_eq!(ui.text_inputs[0].font_size, 14);
    assert_eq!(ui.text_inputs[0].color, parse_color("#FF00FF00"));

    // A field inside a flow container is reached the same way.
    let flow = one_page_project(
        r#"<Page width="400" height="200">
             <VBox position="absolute" left="0" top="0" width="100%" height="100%" padding="8">
               <TextInput id="editDir" height="20" />
             </VBox>
           </Page>"#,
        "{}",
    );
    let ui = drawn_at_96(&flow, &InteractionState::default())?;
    assert_eq!(ui.text_inputs.len(), 1);
    assert_eq!(ui.text_inputs[0].id, "editDir");
    assert_eq!(ui.text_inputs[0].top, 8);
    Ok(())
}

#[test]
fn a_readonly_field_shows_its_value_without_taking_edits() -> anyhow::Result<()> {
    // `readonly="true"` is what makes a field display-only: it still draws its
    // text, but it takes no typed characters, so it is not recorded as an
    // editable field. `readonly="false"` says the opposite and stays editable.
    let files = one_page_project(
        r##"<Page width="400" height="200">
              <TextInput id="shown" value="C:\Program Files\Demo" readonly="true"
                         position="absolute" left="10" top="10" width="200" height="20" />
              <TextInput id="editable" value="readonly=false" readonly="false"
                         position="absolute" left="10" top="40" width="200" height="20" />
            </Page>"##,
        "{}",
    );
    let ui = drawn_at_96(&files, &InteractionState::default())?;
    // Both fields draw their value...
    assert_eq!(ui.texts.len(), 2);
    assert_eq!(visible_text(&ui.texts[0]), "C:\\Program Files\\Demo");
    // ...but only the one that accepts typing is recorded.
    assert_eq!(ui.text_inputs.len(), 1);
    assert_eq!(ui.text_inputs[0].id, "editable");
    Ok(())
}

/// A page whose controls are declared in an order a case can name, with the
/// ones that must stay out of the keyboard's way beside them.
///
/// The `gone` control is hidden by the panel state, so a case can check that
/// what the page hides is not reachable by Tab either.
const FOCUS_ORDER_PAGE: &str = r##"<Page width="400" height="200" background="#FF000000" focus-color="#FF00FF00">
              <Button id="first" action="next" text="Next"
                      position="absolute" left="20" top="20" width="120" height="30" />
              <TextInput id="field" position="absolute" left="20" top="60"
                         width="200" height="24" />
              <TextInput id="sealed" readonly="true" position="absolute" left="20" top="90"
                         width="200" height="24" />
              <TextInput position="absolute" left="20" top="120" width="200" height="24" />
              <Checkbox id="terms" position="absolute" left="240" top="20"
                        width="24" height="24" />
              <Button id="locked" action="next" enabled="false" text="Locked"
                      position="absolute" left="240" top="60" width="120" height="30" />
              <Button id="gone" action="next" text="Gone"
                      position="absolute" left="240" top="100" width="120" height="30" />
              <Label id="note" text="Just words"
                     position="absolute" left="240" top="140" width="120" height="20" />
            </Page>"##;

fn focus_order_project() -> HashMap<String, Vec<u8>> {
    one_page_project(FOCUS_ORDER_PAGE, "{}")
}

/// The same page in a project that declares the dialog layout a question is
/// drawn from, so a case can cover the page with one.
fn focus_order_project_with_dialog() -> HashMap<String, Vec<u8>> {
    let mut config = one_page_config();
    config["ui"] = serde_json::json!({ "dialog_layout": "layouts/msgBox.xml" });
    let mut files = one_page_project_with(config, FOCUS_ORDER_PAGE, "{}");
    files.insert(
        "layouts/msgBox.xml".to_string(),
        br##"<Page width="400" height="230" background="#FF2A3844">
              <Label id="lblMsg" text="placeholder" value-source="dialog:message"
                     position="absolute" left="20" top="20" width="360" height="40" />
              <Button id="btnOK" action="dialog_ok" text="@ok"
                      position="absolute" left="240" top="170" width="140" height="36" />
            </Page>"##
            .to_vec(),
    );
    files
}

/// The interaction state of `focus_order_project` with the panel that hides
/// `gone` closed, which is what keeps that control off the page.
fn focus_order_interaction() -> InteractionState {
    let mut interaction = InteractionState::default();
    interaction
        .panel_visibility
        .insert("gone".to_string(), false);
    interaction
}

/// The controls the keyboard walks, in the order it walks them, taken the
/// way the runtime takes them: the regions the page recorded, with the ones
/// it is holding back stepped over rather than dropped from the page. It is
/// one lap of the ring, so the control the walk starts at is not counted
/// twice.
///
/// A control that is waiting is still described to a screen reader, so a
/// case that asks what Tab reaches has to walk the same way the runtime
/// does; reading the recorded list straight off would count the controls the
/// keyboard goes past.
fn keyboard_order(regions: &[FocusRegion]) -> Vec<&str> {
    let reachable = regions.iter().filter(|region| region.enabled).count();
    let mut order = Vec::new();
    let mut current: Option<String> = None;
    for _ in 0..reachable {
        let Some(index) = next_reachable_focus_index(regions, current.as_deref(), false) else {
            break;
        };
        current = Some(regions[index].id.clone());
        order.push(regions[index].id.as_str());
    }
    order
}

/// The corner of a control, at an even coordinate, where a dotted ring draws
/// its first pixel.
///
/// The ring is dotted from the rectangle's own corner: every other pixel of
/// every edge, starting with the corner itself.
fn ring_corner(layer: &ImageLayer) -> [u8; 4] {
    [
        layer.image.pixels[0],
        layer.image.pixels[1],
        layer.image.pixels[2],
        layer.image.pixels[3],
    ]
}

/// What one pixel of a layer holds, as blue, green, red and alpha.
fn layer_pixel(layer: &ImageLayer, x: usize, y: usize) -> [u8; 4] {
    let offset = (y * layer.image.width as usize + x) * 4;
    [
        layer.image.pixels[offset],
        layer.image.pixels[offset + 1],
        layer.image.pixels[offset + 2],
        layer.image.pixels[offset + 3],
    ]
}

// The eight colours a case gives the scheme of its own, all different so a
// claim about which role a colour was painted with can be checked. The
// themes that ship with Windows paint a page and a control face in the same
// colour, which would leave a case unable to tell the two apart.
const SCHEME_SURFACE: u32 = 0x0001_0203;
const SCHEME_CONTROL: u32 = 0x0004_0506;
const SCHEME_HIGHLIGHT: u32 = 0x0007_0809;
const SCHEME_TEXT: u32 = 0x000A_0B0C;
const SCHEME_CONTROL_TEXT: u32 = 0x000D_0E0F;
const SCHEME_HIGHLIGHT_TEXT: u32 = 0x0010_1112;
const SCHEME_LINE: u32 = 0x0013_1415;
const SCHEME_SCROLLBAR: u32 = 0x0016_1718;

/// The scheme a case states instead of the machine's own.
fn scheme() -> contrast::Palette {
    contrast::Palette::named(
        SCHEME_SURFACE,
        SCHEME_CONTROL,
        SCHEME_HIGHLIGHT,
        SCHEME_TEXT,
        SCHEME_CONTROL_TEXT,
        SCHEME_HIGHLIGHT_TEXT,
        SCHEME_LINE,
        SCHEME_SCROLLBAR,
    )
}

/// The colour the scheme names for a role, read the way the renderer reads
/// it, so a case can compare text colours as well as pixels.
fn scheme_colour(role: contrast::Role) -> COLORREF {
    parse_color(&scheme().colour(role))
}

/// The pixel a colour the machine reports paints, in the order a layer holds
/// its components.
fn pixel(colour: u32) -> [u8; 4] {
    [
        (colour >> 16) as u8,
        (colour >> 8) as u8,
        colour as u8,
        0xFF,
    ]
}

/// Every colour painted over one rectangle, read at one pixel of it, in the
/// order it was painted, so a case can say what a surface was drawn with
/// without depending on where in the layer list it landed.
///
/// The pixel is named because a rectangle carries two layers at once: a fill
/// is read at the middle of the rectangle, where a rounded corner does not
/// reach, and a line where it runs along an edge.
fn painted_over(
    layers: &[ImageLayer],
    rect: (i32, i32, i32, i32),
    at: (usize, usize),
) -> Vec<[u8; 4]> {
    layers
        .iter()
        .filter(|layer| (layer.left, layer.top, layer.width, layer.height) == rect)
        .map(|layer| layer_pixel(layer, at.0, at.1))
        .collect()
}

/// The keyboard walks the page the way the page is written: the controls it
/// can reach are recorded in the order the layout lays them out, each over
/// the rectangle it was placed at, so Tab follows the order a reader reads
/// rather than a numbering the layout would have to keep in step by hand.
///
/// What carries an action carries what activating it does; a text field
/// carries none, because a keystroke there is typing and the caret is what
/// answers it.
#[test]
fn tab_reaches_every_control_in_the_order_the_page_lays_them_out() -> anyhow::Result<()> {
    // The keyboard walks the page the way the page is written, so the order
    // is the one a reader follows rather than a numbering the layout would
    // have to keep in step by hand.
    let files = focus_order_project();
    let ui = drawn_at_96(&files, &focus_order_interaction())?;
    // What the page records holds every control it draws, which now includes
    // the button it is holding back, in the place the page puts it.
    let recorded: Vec<&str> = ui
        .focus_regions
        .iter()
        .map(|region| region.id.as_str())
        .collect();
    assert_eq!(recorded, ["first", "field", "terms", "locked"]);
    // What the keyboard reaches is the controls the page is offering, in
    // that same order: the waiting button keeps its place in the description
    // and is not a place Tab stops.
    assert_eq!(
        keyboard_order(&ui.focus_regions),
        ["first", "field", "terms"]
    );

    // Each region is the rectangle the control was placed at, which is what
    // the ring is drawn over and what a case can find the control by.
    let first = &ui.focus_regions[0];
    assert_eq!(
        (first.left, first.top, first.right, first.bottom),
        (20, 20, 140, 50)
    );
    // A button carries what activating it does; a text field carries nothing,
    // because a keystroke there is typing.
    assert!(matches!(first.action, Some(WindowAction::NextPage)));
    assert!(ui.focus_regions[1].action.is_none());
    Ok(())
}

/// A control the keyboard must not stop on is not in the order: a button a
/// condition holds back answers nothing, a readonly field takes no typing, a
/// control the page hides is not on the page, and an element with no action
/// does nothing when it is activated.
///
/// A field the layout gives no id is left out too, because there would be
/// nowhere to say which control the ring is on.
///
/// A button the page draws while it holds it back is the one that is recorded
/// all the same: what the keyboard steps over is not the same as what the
/// page never drew.
#[test]
fn a_control_the_page_keeps_out_of_reach_is_not_in_the_tab_order() {
    // A disabled button answers nothing, a readonly field takes no typing,
    // and a control the page hides is not on the page: none of them is
    // somewhere Tab can land, or the keyboard would stop on a control that
    // does not answer.
    let files = focus_order_project();
    let ui = drawn_at_96(&files, &focus_order_interaction()).expect("the page draws");
    let reached = keyboard_order(&ui.focus_regions);
    for absent in ["sealed", "locked", "gone", "note"] {
        assert!(
            !reached.contains(&absent),
            "{absent} is in the Tab order: {reached:?}"
        );
    }
    // A field the layout gives no id cannot be named, so it is not reachable
    // either: the wizard would have nowhere to say where the keyboard is.
    assert_eq!(reached.len(), 3, "an unnamed field joined the order");
    // The disabled button is on the page, so it is recorded where it sits
    // with the mark that says the page is not offering it: a screen reader
    // describes it there, and the walk above steps over it.
    let recorded: Vec<(&str, bool)> = ui
        .focus_regions
        .iter()
        .map(|region| (region.id.as_str(), region.enabled))
        .collect();
    assert_eq!(
        recorded,
        [
            ("first", true),
            ("field", true),
            ("terms", true),
            ("locked", false)
        ]
    );
}

/// A disabled control is part of the page a screen reader describes, and it
/// says so in its state: a user who cannot see the button has to hear that it
/// is there, what it is called and that it is not available yet.
///
/// The keyboard is the one thing that still goes past it: it is not a place
/// Tab can land, and a client asking to press it is refused, because the page
/// draws the button to be seen rather than to be used.
#[test]
fn a_disabled_control_is_described_as_unavailable_even_though_the_keyboard_skips_it() {
    let files = focus_order_project();
    let interaction = focus_order_interaction();
    let ui = drawn_at_96(&files, &interaction).expect("the page draws");
    let described = crate::accessibility::page_controls(&ui, &interaction);
    // The waiting button keeps its own place among the controls around it,
    // rather than being left out or pushed to the end of the list.
    let ids: Vec<&str> = described
        .iter()
        .filter_map(|control| control.layout_id.as_deref())
        .collect();
    assert_eq!(ids, ["first", "field", "terms", "locked"]);
    let locked = described
        .iter()
        .find(|control| control.layout_id.as_deref() == Some("locked"))
        .expect("the waiting button is described");
    // Its name and its role are what they would be if the page were offering
    // it: what changed is only that it cannot be used.
    assert_eq!(locked.name, "Locked");
    assert_eq!(
        locked.role,
        windows::Win32::UI::Accessibility::ROLE_SYSTEM_PUSHBUTTON
    );
    assert!(locked.unavailable);
    assert!(!locked.focusable);
    // Nothing answers a press, so a client is offered no action to take.
    assert!(locked.action.is_none());
    // The keyboard walks the page as if the button were not there, which is
    // what makes the description the only place it can be heard.
    assert_eq!(
        keyboard_order(&ui.focus_regions),
        ["first", "field", "terms"]
    );

    // A page that switches the button off while the ring was already on it
    // leaves the keyboard nowhere: the button is not the one a client is told
    // the user is on, and no ring is drawn around it, because a ring says the
    // keyboard is somewhere and it is not.
    let mut switched_off = focus_order_interaction();
    switched_off.focused_control = Some("locked".to_string());
    let waiting = drawn_at_96(&files, &switched_off).expect("the page draws");
    assert_eq!(
        waiting.layers.len(),
        ui.layers.len(),
        "a ring was drawn on a button that answers nothing"
    );
    let described = crate::accessibility::page_controls(&waiting, &switched_off);
    let locked = described
        .iter()
        .find(|control| control.layout_id.as_deref() == Some("locked"))
        .expect("the waiting button is still described");
    assert!(
        !locked.focused,
        "the waiting button was reported as holding the keyboard"
    );
}

/// Tab walks one way and Shift+Tab the other, and either end wraps, so a page
/// with a control on it always has somewhere for the keyboard to go.
///
/// A keyboard that is nowhere yet starts at the end it is walking from, and
/// a page whose focus went away -- the control it was on belongs to the page
/// before this one -- starts the walk over the same way.
#[test]
fn the_walk_wraps_at_both_ends_of_the_control_order() {
    assert_eq!(next_focus_index(3, None, false), 0);
    assert_eq!(next_focus_index(3, None, true), 2);
    // Forward: through the order, then from the last one round to the first.
    assert_eq!(next_focus_index(3, Some(1), false), 2);
    assert_eq!(next_focus_index(3, Some(2), false), 0);
    // Backward: through the order, then from the first one round to the last.
    assert_eq!(next_focus_index(3, Some(1), true), 0);
    assert_eq!(next_focus_index(3, Some(0), true), 2);
    // One control is a page the keyboard stays on whichever way it walks.
    assert_eq!(next_focus_index(1, Some(0), false), 0);
    assert_eq!(next_focus_index(1, Some(0), true), 0);
}

/// The ring is one layer over the control's own rectangle, so the page is
/// drawn exactly as it is without it and the ring is the only difference.
///
/// It is dotted rather than solid -- the corner carries a colour and the
/// pixel beside it does not, and the middle of the control is left to the
/// control -- because a control may draw a border of its own, and a second
/// solid line over the first would say nothing about where the keyboard is.
#[test]
fn the_focus_ring_is_drawn_over_the_control_the_keyboard_is_on() -> anyhow::Result<()> {
    // The ring is one layer over the control's own rectangle: the page is
    // drawn the same either way, and the only difference is the ring.
    let files = focus_order_project();
    let plain = drawn_at_96(&files, &focus_order_interaction())?;
    let mut interaction = focus_order_interaction();
    interaction.focused_control = Some("field".to_string());
    let focused = drawn_at_96(&files, &interaction)?;

    assert_eq!(focused.layers.len(), plain.layers.len() + 1);
    let ring = focused.layers.last().expect("the ring was drawn");
    let field = focused
        .focus_regions
        .iter()
        .find(|region| region.id == "field")
        .expect("the field is reachable");
    assert_eq!(
        (ring.left, ring.top, ring.width, ring.height),
        (
            field.left,
            field.top,
            field.right - field.left,
            field.bottom - field.top
        )
    );
    // The colour is the one the page declares, and the edge is dotted: the
    // corner carries it and the pixel beside the corner does not.
    assert_eq!(ring_corner(ring), [0x00, 0xFF, 0x00, 0xFF]);
    assert_eq!(layer_pixel(ring, 1, 0), [0x00, 0x00, 0x00, 0x00]);
    assert_eq!(layer_pixel(ring, 2, 0), [0x00, 0xFF, 0x00, 0xFF]);
    // The middle of the control is left to the control itself.
    assert_eq!(layer_pixel(ring, 10, 10), [0x00, 0x00, 0x00, 0x00]);
    Ok(())
}

/// A control laid over artwork can name a ring colour the page's would
/// disappear into, and the page's own colour covers every control that says
/// nothing.
#[test]
fn a_control_names_the_colour_of_its_own_focus_ring() -> anyhow::Result<()> {
    // A control laid over artwork can ask for a ring the page's colour would
    // disappear into, and the page's own colour covers the controls that say
    // nothing.
    let files = one_page_project(
        r##"<Page width="400" height="200" focus-color="#FF00FF00">
              <Button id="one" action="next" text="One" focus-color="#FFFF0000"
                      position="absolute" left="20" top="20" width="120" height="30" />
              <Button id="two" action="next" text="Two"
                      position="absolute" left="20" top="80" width="120" height="30" />
            </Page>"##,
        "{}",
    );
    let mut interaction = InteractionState {
        focused_control: Some("one".to_string()),
        ..Default::default()
    };
    let first = drawn_at_96(&files, &interaction)?;
    // Red is the first component the layer holds last, and blue is first.
    assert_eq!(
        ring_corner(first.layers.last().expect("the ring was drawn")),
        [0x00, 0x00, 0xFF, 0xFF]
    );
    interaction.focused_control = Some("two".to_string());
    let second = drawn_at_96(&files, &interaction)?;
    assert_eq!(
        ring_corner(second.layers.last().expect("the ring was drawn")),
        [0x00, 0xFF, 0x00, 0xFF]
    );
    Ok(())
}

/// A dialog takes the keyboard while it is open, so the page behind it says
/// nothing about where a key would go: the ring is the one layer the dialog
/// takes away, and the page under it is otherwise drawn the same.
#[test]
fn a_dialog_covers_the_page_without_a_focus_ring_behind_it() -> anyhow::Result<()> {
    // A dialog takes the keyboard while it is open, so the page behind it
    // says nothing about where a key would go: no ring is drawn there.
    let files = focus_order_project_with_dialog();
    let mut interaction = focus_order_interaction();
    interaction.focused_control = Some("first".to_string());
    let without = drawn_at_96(&files, &interaction)?;
    let with_dialog = drawn_at_96(&files, &interaction_with_dialog(notice()))?;
    assert!(
        without.layers.len() > with_dialog.layers.len(),
        "the page behind the dialog drew no ring to leave out"
    );
    // The ring is the layer the dialog takes away, and nothing else.
    assert_eq!(without.layers.len(), with_dialog.layers.len() + 1);
    Ok(())
}

/// A page that declares one colour per role: the page's own fill and the
/// line around it, a card laid on the page with a line of its own, a label
/// whose words stand on the page, and a button whose words stand on a
/// control's own face.
const CONTRAST_PAGE: &str = r##"<Page width="400" height="200" background="#FF101010"
                                   border-color="#FF202020" focus-color="#FF303030">
              <Box id="card" position="absolute" left="20" top="20" width="200" height="60"
                   background="#FF404040" border-color="#FF505050">
                <Label text="Words" color="#FF606060"
                       position="absolute" left="8" top="8" width="180" height="24" />
              </Box>
              <Button id="next" action="next" text="Next" color="#FF707070"
                      border-color="#FF808080"
                      position="absolute" left="20" top="120" width="120" height="30" />
            </Page>"##;

/// Draws a project at 96 DPI with the colours a case states, which is what a
/// machine whose user turned high contrast on hands the renderer.
fn drawn_in_contrast(
    files: &HashMap<String, Vec<u8>>,
    interaction: &InteractionState,
    palette: Option<contrast::Palette>,
) -> anyhow::Result<RuntimeUi> {
    load_layout(
        files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        None,
        interaction,
        RuntimeMode::Installer,
        palette,
    )
}

/// High contrast replaces the colours a page declares with the ones the
/// scheme keeps for what they paint.
///
/// A page this runtime draws is a picture, so nothing in it follows the
/// user's scheme on its own: every surface, line, and word has to be painted
/// with the colour the machine names for it -- and by role, because a theme
/// may paint a page and a control face alike and still draw the words on a
/// control in a colour of their own.
#[test]
fn the_scheme_replaces_the_colours_a_page_declares() -> anyhow::Result<()> {
    let files = one_page_project(CONTRAST_PAGE, "{}");
    let ui = drawn_in_contrast(&files, &InteractionState::default(), Some(scheme()))?;

    // The page: its fill, and the line grown inwards from its edge.
    assert_eq!(
        painted_over(&ui.layers, (0, 0, 400, 200), (0, 0)),
        [pixel(SCHEME_SURFACE), pixel(SCHEME_LINE)]
    );
    // The card laid on the page, with the line around its own edge.
    assert_eq!(
        painted_over(&ui.layers, (20, 20, 200, 60), (0, 0)),
        [pixel(SCHEME_CONTROL), pixel(SCHEME_LINE)]
    );
    // The words of the label stand on the page and those of the button on
    // the control's face, which a scheme is free to colour apart.
    assert_eq!(ui.texts.len(), 2, "the page drew the words it declares");
    assert_eq!(
        ui.texts[0].runs[0].color,
        scheme_colour(contrast::Role::Text)
    );
    assert_eq!(
        ui.texts[1].runs[0].color,
        scheme_colour(contrast::Role::ControlText)
    );
    Ok(())
}

/// A machine that is not in high contrast paints the page it was given.
///
/// The setting belongs to the user, so the colours a project declared have
/// to come back the moment it is off: nothing about a page may depend on
/// what the machine happened to be set to.
#[test]
fn a_page_keeps_the_colours_it_declares_while_no_scheme_is_asked_for() -> anyhow::Result<()> {
    let files = one_page_project(CONTRAST_PAGE, "{}");
    let ui = drawn_in_contrast(&files, &InteractionState::default(), None)?;
    assert_eq!(
        painted_over(&ui.layers, (0, 0, 400, 200), (0, 0)),
        [pixel(0x0010_1010), pixel(0x0020_2020)]
    );
    assert_eq!(
        painted_over(&ui.layers, (20, 20, 200, 60), (0, 0)),
        [pixel(0x0040_4040), pixel(0x0050_5050)]
    );
    assert_eq!(ui.texts[0].runs[0].color, parse_color("#FF606060"));
    assert_eq!(ui.texts[1].runs[0].color, parse_color("#FF707070"));
    Ok(())
}

/// The ring around the control the keyboard is on takes the colour the
/// scheme keeps for where the user is.
///
/// A project's own ring colour is what it chose against its own artwork, and
/// under a scheme the page behind the ring is the scheme's own colour, so
/// the ring has to be the one the user picked to be seen.
#[test]
fn the_ring_follows_the_scheme_under_high_contrast() -> anyhow::Result<()> {
    let files = one_page_project(CONTRAST_PAGE, "{}");
    let interaction = InteractionState {
        focused_control: Some("next".to_string()),
        ..Default::default()
    };
    let ui = drawn_in_contrast(&files, &interaction, Some(scheme()))?;
    let ring = ui.layers.last().expect("the ring was drawn");
    assert_eq!((ring.left, ring.top), (20, 120));
    assert_eq!(ring_corner(ring), pixel(SCHEME_HIGHLIGHT));

    // The page without a scheme keeps the ring colour it declared, which is
    // the one the page and the control would each have asked for.
    let plain = drawn_in_contrast(&files, &interaction, None)?;
    assert_eq!(
        ring_corner(plain.layers.last().expect("the ring was drawn")),
        pixel(0x0030_3030)
    );
    Ok(())
}

/// An open menu under a scheme says where the keyboard is and what the user
/// chose, tells the two apart, and keeps a line of its own.
///
/// The popup is drawn over the page rather than inside the control, and a
/// scheme paints both in its window colour: without a line around the menu
/// the rows would lie on the page with nothing to say where the list starts.
#[test]
fn an_open_menu_marks_the_keyboard_and_the_choice_under_a_scheme() -> anyhow::Result<()> {
    let files = one_page_project(
        r##"<Page width="400" height="200" background="#FF101010">
              <Select id="edition" position="absolute" left="20" top="20"
                      width="180" height="26" background="#FF303030" color="#FF606060"
                      popup-background="#FF42515E" popup-selected-background="#FF495A68"
                      popup-highlight-background="#FF7050B0"
                      popup-row-height="26" popup-padding="2">
                <Option value="one" text="One" />
                <Option value="two" text="Two" />
              </Select>
            </Page>"##,
        "{}",
    );
    let mut interaction = InteractionState::default();
    interaction
        .choices
        .insert("edition".to_string(), "two".to_string());
    interaction.highlighted_option = Some(0);
    let ui = load_layout(
        &files,
        DpiContext {
            scale: 1.0,
            use_2x: false,
        },
        "zh-CN",
        Some("edition"),
        &interaction,
        RuntimeMode::Installer,
        Some(scheme()),
    )?;

    // The control's own face is a control face, and the menu it drops is a
    // list of its own: the fill of the popup, and the line drawn around it
    // where that line runs along the top edge.
    assert_eq!(
        painted_over(&ui.layers, (20, 20, 180, 26), (0, 0)),
        [pixel(SCHEME_CONTROL)]
    );
    assert_eq!(
        painted_over(&ui.overlay_layers, (20, 50, 180, 56), (90, 0)),
        [pixel(SCHEME_SURFACE), pixel(SCHEME_LINE)]
    );
    // The row the keyboard is on is where the user is, and the row in use is
    // a state of the control, so the two are still told apart.
    assert_eq!(
        painted_over(&ui.overlay_layers, (22, 52, 176, 26), (88, 0)),
        [pixel(SCHEME_HIGHLIGHT)]
    );
    assert_eq!(
        painted_over(&ui.overlay_layers, (22, 78, 176, 26), (88, 0)),
        [pixel(SCHEME_CONTROL)]
    );
    // Words on the highlight take the colour the scheme keeps for that, or
    // they would be drawn in the background's own colour and vanish.
    assert_eq!(ui.overlay_texts.len(), 2);
    assert_eq!(
        ui.overlay_texts[0].runs[0].color,
        scheme_colour(contrast::Role::HighlightText)
    );
    assert_eq!(
        ui.overlay_texts[1].runs[0].color,
        scheme_colour(contrast::Role::Text)
    );
    Ok(())
}

/// A scrollbar takes the two colours the scheme keeps for it: the track has
/// a colour of its own in Windows, and the thumb is a control.
#[test]
fn a_scrollbar_takes_the_colours_the_scheme_keeps_for_it() -> anyhow::Result<()> {
    let ui = drawn_in_contrast(
        &scrollable_project(6),
        &InteractionState::default(),
        Some(scheme()),
    )?;
    assert_eq!(
        painted_over(&ui.overlay_layers, (202, 10, 8, 100), (4, 50)),
        [pixel(SCHEME_SCROLLBAR)]
    );
    assert_eq!(
        painted_over(&ui.overlay_layers, (202, 10, 8, 56), (4, 28)),
        [pixel(SCHEME_CONTROL)]
    );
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
