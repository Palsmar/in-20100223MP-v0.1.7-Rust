#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

target=wasm32-unknown-unknown
cargo build --locked --release --target "$target" --bin indev
# Use the WebGL loader from the exact Miniquad version Cargo compiled.
metadata=$(cargo metadata --locked --format-version 1 --filter-platform "$target")
root=$(jq -er '.target_directory' <<<"$metadata")
manifest=$(jq -er '.packages[] | select(.name == "miniquad") | .manifest_path' <<<"$metadata")
mkdir -p "$root/web"
cp "${manifest%/*}/js/gl.js" "$root/$target/release/indev.wasm" web/index.html web/*.js "$root/web/"
echo "Serve locally: python3 -m http.server 8080 --bind 127.0.0.1 --directory '$root/web'"
