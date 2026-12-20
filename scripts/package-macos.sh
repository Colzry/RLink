#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
[ "$(uname -s)" = Darwin ] || { echo "Run on macOS" >&2; exit 1; }
export PKG_CONFIG_PATH="/usr/local/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
pkg-config --atleast-version=2.6 fuse || { echo "Install macFUSE and pkg-config first" >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-13.0}
target=${RLINK_TARGET:-$(rustc -vV | awk '/^host:/ {print $2}')}
cargo build --locked --release --target "$target" --bin rlink
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
binary=${CARGO_TARGET_DIR:-target}/$target/release/rlink
arch=$(lipo -archs "$binary" | tr ' ' '-')
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/image/RLink.app"
res="$app/Contents/Resources"
icons="$stage/RLink.iconset"
mkdir -p dist "$app/Contents/MacOS" "$res" "$icons"
install -m 755 "$binary" "$app/Contents/MacOS/rlink"
cp -R LICENSE licenses "$res/"
for n in 16 32 128 256 512; do
    sips -z "$n" "$n" docs/images/logo.png --out "$icons/icon_${n}x${n}.png" >/dev/null
    double=$((n*2))
    sips -z "$double" "$double" docs/images/logo.png --out "$icons/icon_${n}x${n}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$res/RLink.icns"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>io.github.Colzry.RLink</string>
    <key>CFBundleName</key><string>RLink</string>
    <key>CFBundleExecutable</key><string>rlink</string>
    <key>CFBundleIconFile</key><string>RLink.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSLocalNetworkUsageDescription</key><string>Connect to remote folders and share selected folders over WebDAV.</string>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign "${RLINK_SIGN_IDENTITY:--}" "$app"
codesign --verify --strict "$app"
ln -s /Applications "$stage/image/Applications"
hdiutil create -ov -volname RLink -srcfolder "$stage/image" -format UDZO "dist/RLink-$version-macos-$arch.dmg"
