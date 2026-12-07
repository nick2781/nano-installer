# gpui-modern Example

Demonstrates a Windows 10 (build 1803+) installer and uninstaller authored with **declarative JSON pages** (`layouts/*.json`) and rendered natively with **`gpui-kit`**.

## Key Settings

- `ui.renderer`: `"gpui"` (also selected automatically whenever a page layout ends with `.json`)
- `ui.theme`: `"system"` (`"system"` | `"light"` | `"dark"`)
- `ui.accent`: `"#009789"` (custom primary brand color)

## Build

Place a ZIP archive containing `demo.exe` at `examples/gpui-modern/payload/app.zip`, then run:

```powershell
.\scripts\build.ps1 -Project examples\gpui-modern
```
