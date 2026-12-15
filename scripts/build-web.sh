#!/bin/sh
# Build the browser viewer into dist/web.
#
# Usage: scripts/build-web.sh [--debug]
set -eu

cd "$(dirname "$0")/.."

profile=release
flag=--release
if [ "${1:-}" = "--debug" ]; then
    profile=debug
    flag=
fi

. scripts/wasm-bindgen.sh

# wasm-bindgen reads a section of the file that full stripping removes, so
# strip only the debug information here.
# shellcheck disable=SC2086
CARGO_PROFILE_RELEASE_STRIP=debuginfo cargo build -p corrode-view --lib --target wasm32-unknown-unknown $flag

rm -rf dist/web
mkdir -p dist/web
wasm-bindgen --target web --no-typescript \
    --out-dir dist/web --out-name corrode_view \
    "target/wasm32-unknown-unknown/$profile/corrode_view.wasm"
cp crates/corrode-view/web/index.html dist/web/

echo "Built dist/web. Serve that folder over HTTP to try it."
