#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
arch=$(dpkg --print-architecture)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
chmod 755 "$stage"
mkdir -p "$stage/DEBIAN" "$stage/usr/share/applications" "$stage/usr/share/doc/rlink" dist
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/rlink" "$stage/usr/bin/rlink"
install -Dm644 docs/images/logo.png "$stage/usr/share/pixmaps/rlink.png"
cp -R LICENSE licenses "$stage/usr/share/doc/rlink/"
cat > "$stage/DEBIAN/control" <<EOF
Package: rlink
Version: $version
Architecture: $arch
Maintainer: Colzry <Colzry@users.noreply.github.com>
Section: net
Priority: optional
Depends: libc6 (>= 2.35), libgcc-s1, libssl3, fuse3, xdg-utils, libxkbcommon0, libfontconfig1, fonts-dejavu-core, default-dbus-session-bus | dbus-session-bus
Recommends: gnome-keyring, xdg-desktop-portal, fonts-noto-cjk
Description: Mount remote folders and share local folders over WebDAV
EOF
cat > "$stage/usr/share/applications/rlink.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=RLink
Exec=/usr/bin/rlink
Icon=rlink
Terminal=false
Categories=Network;FileTransfer;
EOF
deb="dist/RLink-$version-linux-$arch.deb"
dpkg-deb --root-owner-group --build "$stage" "$deb"
dpkg-deb --info "$deb"
dpkg-deb --contents "$deb"
