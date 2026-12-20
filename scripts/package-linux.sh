#!/bin/sh
# Run on Linux, or pass an already built Linux ELF and its architecture.
set -eu
cd "$(dirname "$0")/.."
if [ "$#" -eq 2 ]; then
    binary=$1
    arch=$2
else
    [ "$(uname -s)" = Linux ] || { echo "Build on Linux or supply a Linux binary and architecture" >&2; exit 1; }
    cargo build --locked --release --bin rlink
    binary=${CARGO_TARGET_DIR:-target}/release/rlink
    arch=$(uname -m)
fi
case "$arch" in ''|*[!a-zA-Z0-9_-]*) exit 1;; esac
version=$(awk -F '"' '/^version = / {print $2; exit}' Cargo.toml)
name="RLink-$version-linux-$arch"
mkdir -p dist
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/$name"
cp -R README.md README.en.md LICENSE licenses docs "$stage/$name/"
install -m 755 "$binary" "$stage/$name/rlink"
# Preserve the executable bit even when cross-packaging on an NTFS host.
tar --owner=0 --group=0 --numeric-owner --exclude="$name/rlink" -cf "$stage/archive.tar" -C "$stage" "$name"
tar --owner=0 --group=0 --numeric-owner --mode=0755 -rf "$stage/archive.tar" -C "$stage" "$name/rlink"
gzip -n -c "$stage/archive.tar" > "dist/$name.tar.gz"
echo "dist/$name.tar.gz"
