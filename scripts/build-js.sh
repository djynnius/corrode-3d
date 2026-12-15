#!/bin/sh
# Build the JavaScript library into dist/js, with an example page.
#
# Usage: scripts/build-js.sh [--debug]
set -eu

cd "$(dirname "$0")/.."

profile=release
flag=--release
if [ "${1:-}" = "--debug" ]; then
    profile=debug
    flag=
fi

. scripts/wasm-bindgen.sh

# shellcheck disable=SC2086
CARGO_PROFILE_RELEASE_STRIP=debuginfo cargo build -p corrode-3d --lib --target wasm32-unknown-unknown $flag

rm -rf dist/js
mkdir -p dist/js
wasm-bindgen --target web \
    --out-dir dist/js --out-name corrode_3d \
    "target/wasm32-unknown-unknown/$profile/corrode_3d.wasm"
cp crates/corrode-3d/web/index.html crates/corrode-3d/README.md LICENSE dist/js/
version=$(awk -F'"' '/^version = /{ print $2; exit }' Cargo.toml)
cat > dist/js/package.json <<JSON
{
  "name": "corrode-3d",
  "version": "$version",
  "description": "A small 3D engine for film previsualisation, on WebGPU.",
  "license": "MIT",
  "repository": "https://github.com/djynnius/corrode-3d",
  "type": "module",
  "main": "corrode_3d.js",
  "types": "corrode_3d.d.ts"
}
JSON

echo "Built dist/js. Serve that folder over HTTP to try it."
