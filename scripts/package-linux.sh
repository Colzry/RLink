#!/bin/sh
# Build three packages from the same release binary and desktop entry.
set -eu
cd "$(dirname "$0")/.."
[ "$(uname -sm)" = "Linux x86_64" ] || { echo "Requires x86_64 Linux" >&2; exit 1; }
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
root="$stage/root"
mkdir -p "$root/usr/share/applications" "$root/usr/share/doc/rlink" dist
cargo build --locked --release --bin rlink
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/rlink" "$root/usr/bin/rlink"
install -Dm644 docs/images/logo.png "$root/usr/share/pixmaps/rlink.png"
cp -R LICENSE licenses "$root/usr/share/doc/rlink/"
cat > "$root/usr/share/applications/rlink.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=RLink
Exec=rlink
Icon=rlink
Terminal=false
Categories=Network;FileTransfer;
EOF
desktop-file-validate "$root/usr/share/applications/rlink.desktop"

# Keep Debian metadata outside the shared tree.
cp -a "$root" "$stage/deb"
mkdir "$stage/deb/DEBIAN"
cat > "$stage/deb/DEBIAN/control" <<EOF
Package: rlink
Version: $version
Architecture: amd64
Maintainer: Colzry <Colzry@users.noreply.github.com>
Section: net
Priority: optional
Depends: libc6 (>= 2.35), libgcc-s1, libssl3, fuse3, xdg-utils, libxkbcommon0, libfontconfig1, fonts-dejavu-core, default-dbus-session-bus | dbus-session-bus
Recommends: gnome-keyring, xdg-desktop-portal, fonts-noto-cjk
Description: Mount remote folders and share local folders over WebDAV
EOF
dpkg-deb --root-owner-group --build "$stage/deb" "dist/RLink-$version-linux-amd64.deb"

export RLINK_ROOT="$root"
rpmbuild -bb --define "_topdir $stage/rpm" --define "rlink_version $version" scripts/rlink.spec
cp "$stage/rpm/RPMS/x86_64/rlink-$version-1.x86_64.rpm" "dist/RLink-$version-linux-x86_64.rpm"

# AppImage type 2 uses an ELF runtime followed by a SquashFS filesystem.
runtime="$stage/runtime"
curl -fsSL --retry 3 https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 -o "$runtime"
echo "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  $runtime" | sha256sum -c -
ln -s usr/share/applications/rlink.desktop "$root/rlink.desktop"
ln -s usr/share/pixmaps/rlink.png "$root/rlink.png"
ln -s rlink.png "$root/.DirIcon"
cat > "$root/AppRun" <<'EOF'
#!/bin/sh
set -eu
base=$(dirname "$(readlink -f "$0")")
export LD_LIBRARY_PATH="$base/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$base/usr/bin/rlink" "$@"
EOF
chmod 755 "$root/AppRun"
mkdir -p "$root/usr/lib"
ldd "$root/usr/bin/rlink" > "$stage/libs"
for lib in libssl.so.3 libcrypto.so.3; do
    path=$(awk -v name="$lib" '$1 == name {print $3}' "$stage/libs")
    if [ -n "$path" ]; then cp -L "$path" "$root/usr/lib/$lib"; fi
done
mksquashfs "$root" "$stage/root.sqfs" -noappend -all-root -comp gzip -no-progress
cat "$runtime" "$stage/root.sqfs" > "$stage/rlink.AppImage"
install -m755 "$stage/rlink.AppImage" "dist/RLink-$version-linux-x86_64.AppImage"
