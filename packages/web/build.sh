#!/usr/bin/env bash
set -euo pipefail
if [[ -n "${CARGO_TARGET_DIR:-}" && "$CARGO_TARGET_DIR" != /* ]]; then
  CARGO_TARGET_DIR="$PWD/$CARGO_TARGET_DIR"
fi
cd "$(dirname "$0")/../.."
eval "$(scripts/python-env)"
: "${CARGO_TARGET_DIR:=$PWD/target/web}"
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR="$(cd "$CARGO_TARGET_DIR" && pwd)"
export CARGO_TARGET_DIR CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-6}"
export CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
cargo build --locked --release --target wasm32-unknown-unknown -p beancore-wasm
cd packages/web
version=0.2.131
if [[ "$(uname -sm)" == "Darwin arm64" ]]; then
  name=wasm-bindgen-$version-aarch64-apple-darwin
  archive="$CARGO_TARGET_DIR/bindgen.tar.gz"
  [[ -f "$archive" ]] || curl -fsSL "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$version/$name.tar.gz" -o "$archive"
  echo "b3aa94863df5fda275ba85dd57b3efbe594adf3112d2c21b869d6621da964c0a  $archive" | shasum -a 256 -c -
  tar -C "$CARGO_TARGET_DIR" -xzf "$archive"
  bindgen="$CARGO_TARGET_DIR/$name/wasm-bindgen"
else
  bindgen=wasm-bindgen
  [[ "$(wasm-bindgen --version)" == "wasm-bindgen $version" ]]
fi
"$bindgen" --target web --out-dir dist --out-name core "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/beancore_wasm.wasm"
node node_modules/binaryen/bin/wasm-opt -Oz dist/core_bg.wasm -o dist/core_bg.wasm
node build.mjs
