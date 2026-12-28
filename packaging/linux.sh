#!/usr/bin/env bash
# Usage: packaging/linux.sh <binary> <version> <output.deb>
set -euo pipefail
bin=$1 version=$2 out=$3
here=$(cd "$(dirname "$0")" && pwd)
root=$(mktemp -d)
install -Dm755 "$bin" "$root/usr/bin/rustydownload"
install -Dm644 "$here/icon.png" "$root/usr/share/icons/hicolor/256x256/apps/rustydownload.png"
install -Dm644 "$here/../LICENSE" "$root/usr/share/doc/rustydownload/copyright"
mkdir -p "$root/usr/share/applications" "$root/DEBIAN"
cat > "$root/usr/share/applications/rustydownload.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=rustydownload
Comment=A fast download manager
Exec=rustydownload %U
Icon=rustydownload
Terminal=false
Categories=Network;FileTransfer;
MimeType=x-scheme-handler/magnet;application/x-bittorrent;
StartupWMClass=rustydownload
EOF
cat > "$root/DEBIAN/control" <<EOF
Package: rustydownload
Version: $version
Architecture: amd64
Maintainer: rustydownload <https://github.com/bolindsey750-arch/rustydownload>
Depends: libc6, libgtk-3-0t64 | libgtk-3-0, libxkbcommon0, libgl1, libegl1
Recommends: ffmpeg
Section: net
Priority: optional
Homepage: https://github.com/bolindsey750-arch/rustydownload
Description: A fast download manager
 rustydownload downloads files over HTTP, FTP and BitTorrent.
EOF
chmod 755 "$root"
dpkg-deb --build --root-owner-group "$root" "$out"
rm -rf "$root"
