#!/usr/bin/env bash
# Usage: packaging/macos.sh <binary> <version> <output.dmg>
set -euo pipefail
bin=$1 version=$2 out=$3
here=$(cd "$(dirname "$0")" && pwd)
stage=$(mktemp -d)
app="$stage/rustydownload.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
cp "$bin" "$app/MacOS/rustydownload"
cp "$here/icon.icns" "$app/Resources/icon.icns"
cat > "$app/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>rustydownload</string>
<key>CFBundleDisplayName</key><string>rustydownload</string>
<key>CFBundleIdentifier</key><string>app.rustydownload</string>
<key>CFBundleExecutable</key><string>rustydownload</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
codesign --force --deep --sign - "$stage/rustydownload.app"
ln -s /Applications "$stage/Applications"
hdiutil create -volname rustydownload -srcfolder "$stage" -ov -format UDZO "$out"
rm -rf "$stage"
