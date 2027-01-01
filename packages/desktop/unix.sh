#!/usr/bin/env bash
set -euo pipefail
root="$RUNNER_TOOL_CACHE/superbean-desktop"
export RUSTUP_HOME="$root/rustup" CARGO_HOME="$root/cargo"
export PATH="$CARGO_HOME/bin:$PATH"
if [[ ! -x "$CARGO_HOME/bin/rustup" ]]; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
    sh -s -- -y --no-modify-path --profile minimal --default-toolchain none
fi
rustup toolchain install 1.95.0 --profile minimal
export RUSTUP_TOOLCHAIN=1.95.0 CARGO_TARGET_DIR="$PWD/target/desktop"
export SUPERBEAN_PYTHON_CACHE="${SUPERBEAN_PYTHON_CACHE:-$RUNNER_TOOL_CACHE/superbean-python-3.15.3}"
eval "$(scripts/python-env)"
if [[ $(uname) == Linux ]] && ! command -v patchelf >/dev/null 2>&1; then
  "$PYO3_PYTHON" -m pip install --target "$PWD/tools-local" patchelf==0.17.2.4
  export PATH="$PWD/tools-local/bin:$PATH"
fi
cargo build --locked --release -p superbean-cli -p superbean-python -p superbean-uniffi --features superbean-cli/python,superbean-uniffi/bindgen
"$PYO3_PYTHON" packages/desktop/package.py
