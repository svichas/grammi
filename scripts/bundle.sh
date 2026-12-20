#!/usr/bin/env bash
# Builds target/release/grammi.app. macOS opens a bare executable inside Terminal.app;
# a bundle opens as an app of its own, with no terminal window behind it.
# shortcut: no icon yet (BRIEF M7); add Contents/Resources/grammi.icns and CFBundleIconFile.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release
app=target/release/grammi.app
version=$(cargo pkgid -p grammi | sed 's/.*@//')
mkdir -p "$app/Contents/MacOS"
cp target/release/grammi "$app/Contents/MacOS/grammi"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>grammi</string>
    <key>CFBundleIdentifier</key><string>dev.grammi</string>
    <key>CFBundleName</key><string>grammi</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
echo "$app"
