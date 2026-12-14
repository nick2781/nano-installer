# Custom-Skin Example (`Prism Studio`)

A complete, original custom-skinned installer and uninstaller example demonstrating:

- Frameless declarative JSON GPUI layouts (`720×450`) with a slide-up custom options drawer and branded `ui.dialog` modal styling
- 11 localized language packs (`locales/*.json`) with an in-window language selector
- Matched `1x` and `@2x` DPI artwork pairs and multi-resolution `.ico` icons (all original MIT-licensed assets)
- Custom Rhai `scripts/install.rhai` and `scripts/uninstall.rhai` hooks

## Building

Place any `.7z` payload archive at `examples/custom-skin/payload/app.7z`, or pass `--payload <path>` directly:

```powershell
nano-installer-cli build --project examples/custom-skin --payload path\to\app.7z
```

All sample artwork, layouts, icons, and scripts in this directory are original to `nano-installer` and licensed under the repository's MIT License.
