#!/usr/bin/env bash
set -euo pipefail

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo"

arch="${1:-$(uname -m)}"
case "$arch" in
    arm64|aarch64)
        target="aarch64-apple-darwin"
        arch_label="arm64"
        ;;
    x86_64|x64)
        target="x86_64-apple-darwin"
        arch_label="x64"
        ;;
    *)
        echo "Unsupported macOS architecture: $arch" >&2
        exit 2
        ;;
esac

output="${2:-$repo/dist}"
profile="${NANO_BUILD_PROFILE:-release}"
cargo_cmd="${CARGO:-cargo}"
mkdir -p "$output"
output="$(cd -- "$output" && pwd)"

version="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')"
staging="$(mktemp -d "$output/.nano-installer.XXXXXXXX")"
trap 'rm -rf -- "$staging"' EXIT

payload="$staging/payload"
app="$payload/Nano Installer.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

build_icns() {
    local src="$1"
    local out_icns="$2"
    local iconset="$staging/NanoInstaller.iconset"
    mkdir -p "$iconset"
    for size in 16 32 128 256 512; do
        sips -z "$size" "$size" "$src" --out "$iconset/icon_${size}x${size}.png" >/dev/null
        local doubled=$((size * 2))
        sips -z "$doubled" "$doubled" "$src" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$iconset" -o "$out_icns"
}

build_icns "assets/nano-technology.png" "$app/Contents/Resources/NanoInstaller.icns"

cargo_flags=(--locked --target "$target" -p nano-installer-gui -p nano-installer-native-cli)
if [[ "$profile" == "release" ]]; then
    cargo_flags+=(--release)
fi

MACOSX_DEPLOYMENT_TARGET=13.0 "$cargo_cmd" build "${cargo_flags[@]}"

bin_dir="${CARGO_TARGET_DIR:-$repo/target}/$target/$profile"
install -m 755 "$bin_dir/nano-installer-gui" "$app/Contents/MacOS/nano-installer-gui"
install -m 755 "$bin_dir/nano-installer-native-x64" "$app/Contents/MacOS/nano-installer-cli"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleIdentifier</key><string>dev.nano-installer.gui</string>
    <key>CFBundleName</key><string>Nano Installer</string>
    <key>CFBundleDisplayName</key><string>Nano Installer</string>
    <key>CFBundleIconFile</key><string>NanoInstaller.icns</string>
    <key>CFBundleExecutable</key><string>nano-installer-gui</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF

plutil -lint "$app/Contents/Info.plist"

identity="${NANO_CODESIGN_IDENTITY:--}"
codesign --force --sign "$identity" "$app/Contents/MacOS/nano-installer-cli"
codesign --force --sign "$identity" "$app/Contents/MacOS/nano-installer-gui"
codesign --force --sign "$identity" "$app"
codesign --verify --deep --strict "$app"

zip_name="Nano-Installer-$version-macos-$arch_label.zip"
zip_path="$output/$zip_name"
rm -f "$zip_path"
ditto -c -k --sequesterRsrc --keepParent "$app" "$zip_path"
(cd "$output" && shasum -a 256 "$zip_name" > "$zip_name.sha256")

ln -s /Applications "$payload/Applications"
dmg_name="Nano-Installer-$version-macos-$arch_label.dmg"
dmg_path="$output/$dmg_name"
rm -f "$dmg_path"
hdiutil create -quiet -format UDZO -volname "Nano Installer" -srcfolder "$payload" "$staging/$dmg_name"
mv -f "$staging/$dmg_name" "$dmg_path"

if [[ -n "${NANO_NOTARY_PROFILE:-}" ]]; then
    xcrun notarytool submit "$dmg_path" --keychain-profile "$NANO_NOTARY_PROFILE" --wait
    xcrun stapler staple "$dmg_path"
fi

(cd "$output" && shasum -a 256 "$dmg_name" > "$dmg_name.sha256")

cli_name="nano-installer-cli-$version-macos-$arch_label"
cli_path="$output/$cli_name"
install -m 755 "$bin_dir/nano-installer-native-x64" "$cli_path"
codesign --force --sign "$identity" "$cli_path"
(cd "$output" && shasum -a 256 "$cli_name" > "$cli_name.sha256")

cat "$zip_path.sha256" "$dmg_path.sha256" "$cli_path.sha256"
