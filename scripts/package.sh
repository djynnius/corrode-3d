#!/bin/sh
# Package release binaries for one target into dist/.
#
# Usage: scripts/package.sh <target-triple>
# Expects `cargo build --release --target <target-triple>` to have run.
set -eu

cd "$(dirname "$0")/.."

target=${1:?usage: scripts/package.sh <target-triple>}
name="corrode-$target"
stage="dist/$name"

case "$target" in
    *windows*) exe=.exe ;;
    *) exe= ;;
esac

rm -rf "$stage"
mkdir -p "$stage"
cp "target/$target/release/corrode$exe" "target/$target/release/corrode-view$exe" "$stage/"
cp LICENSE README.md "$stage/"

cd dist
case "$target" in
    *windows*)
        rm -f "$name.zip"
        7z a -bso0 "$name.zip" "$name"
        echo "dist/$name.zip"
        ;;
    *)
        tar -czf "$name.tar.gz" "$name"
        echo "dist/$name.tar.gz"
        ;;
esac
rm -rf "$name"
