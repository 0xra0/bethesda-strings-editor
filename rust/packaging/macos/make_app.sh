#!/usr/bin/env bash
# Build `Bethesda Strings Editor.app` — the macOS counterpart of the PyInstaller
# spec. The .app is a plain directory structure, so this runs on any host to
# verify the layout; only the codesign step is macOS-only and is skipped
# gracefully elsewhere.
#
# Usage: scripts/make_app.sh [target-triple]
set -euo pipefail

cd "$(dirname "$0")/../.."

TARGET="${1:-}"
if [ -z "$TARGET" ]; then
    TARGET="$(rustc -vV | sed -n 's/^host: //p')"
fi

VERSION="${RELEASE_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
APP="target/package/Bethesda Strings Editor.app"
# cargo build --release (no --target) puts the binary at target/release
BIN="target/${TARGET}/release/bs-gui"
[ -x "$BIN" ] || BIN="target/release/bs-gui"

if [ ! -x "$BIN" ]; then
    echo "binary missing: $BIN — run 'cargo build --release' first" >&2
    exit 1
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/fonts"

install -m 755 "$BIN" "$APP/Contents/MacOS/bs-gui"
cp ../data/fonts/*.ttf "$APP/Contents/Resources/fonts/"
cp ../LICENSE "$APP/Contents/Resources/"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>            <string>Bethesda Strings Editor</string>
    <key>CFBundleDisplayName</key>     <string>Bethesda Strings Editor</string>
    <key>CFBundleIdentifier</key>      <string>io.github.0xra0.bethesda-strings-editor</string>
    <key>CFBundleVersion</key>         <string>${VERSION}</string>
    <key>CFBundleShortVersionString</key> <string>${VERSION}</string>
    <key>CFBundleExecutable</key>      <string>bs-gui</string>
    <key>CFBundlePackageType</key>     <string>APPL</string>
    <key>CFBundleIconFile</key>        <string>app_icon.icns</string>
    <key>NSHighResolutionCapable</key> <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Bethesda Strings File</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>io.github.0xra0.strings</string>
                <string>io.github.0xra0.dlstrings</string>
                <string>io.github.0xra0.ilstrings</string>
                <string>io.github.0xra0.plugin</string>
                <string>io.github.0xra0.ba2</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
PLIST

# zip the bundle the way Finder's "Compress" does (preserve the .app layout)
(
    cd target/package
    zip -qry "bethesda-strings-editor-macos-${VERSION}.zip" "Bethesda Strings Editor.app"
)

# codesign when on a Mac (ad-hoc identity keeps Gatekeeper's unsigned warning
# smaller); a missing codesign tool just skips
if command -v codesign >/dev/null 2>&1 && [ "$(uname)" = "Darwin" ]; then
    codesign --force --deep -s - "$APP" || echo "codesign failed; bundle left unsigned"
fi

echo "built: $APP"
