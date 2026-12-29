#!/usr/bin/env bash
# The terminal and browser also need both static guest programs for AI screens.
set -euo pipefail
cd "$(dirname -- "$0")/.."
screen_dir=$(mktemp -d)
trap 'rm -rf "$screen_dir"' EXIT
./firecrab-desktop/packaging/screen.sh "$screen_dir"
FC_SCREEN_DIR="$(cd "$screen_dir" && pwd)" cargo build --release --locked \
    --manifest-path firecrab-desktop/Cargo.toml --target-dir "${CARGO_TARGET_DIR:-target}" \
    --no-default-features --bin firecrab-ui "$@"
