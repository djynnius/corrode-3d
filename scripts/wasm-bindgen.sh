# Part of the build scripts: make sure of the wasm-bindgen tool. Run from the
# top of the repository.

# The wasm-bindgen tool must be the same version as the wasm-bindgen crate.
wanted=$(awk '$0 == "name = \"wasm-bindgen\"" { getline; gsub(/[^0-9.]/, ""); print; exit }' Cargo.lock)
if [ -z "$wanted" ]; then
    echo "error: wasm-bindgen is not in Cargo.lock" >&2
    exit 1
fi
have=$(wasm-bindgen --version 2>/dev/null | awk '{ print $2 }' || true)
if [ "$have" != "$wanted" ]; then
    echo "Installing wasm-bindgen-cli $wanted"
    cargo install wasm-bindgen-cli --version "$wanted" --locked
fi
