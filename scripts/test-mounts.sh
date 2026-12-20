#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "$(uname -s)" = Darwin ]; then
    export PKG_CONFIG_PATH="/usr/local/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
fi
npm install --prefix target/ftp-test --ignore-scripts --no-audit --no-fund ftp-srv@4.6.3
fixture=target/smb-fixture
mkdir -p "$fixture"
cp scripts/smb-test.go "$fixture/"
if [ ! -f "$fixture/go.mod" ]; then
    go -C "$fixture" mod init rlink-smb-test
fi
go -C "$fixture" mod edit -require=github.com/jfjallid/go-smb@v0.12.0
go -C "$fixture" build -mod=mod -o "$PWD/target/go-smb2" smb-test.go
cargo test --locked --release --test unix_mount -- --include-ignored --test-threads=1
