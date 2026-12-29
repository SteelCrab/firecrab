#!/usr/bin/env bash
# Build the --bin-dir payload used by CI installer jobs.
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

(
    if [[ ${FIRECRAB_QA_COVERAGE:-0} == 1 ]]; then
        # shellcheck source=/dev/null
        source <(cargo llvm-cov show-env --sh)
        # Keep counters after systemd stops/restarts the API with SIGTERM.
        export RUSTFLAGS="${RUSTFLAGS:-} -C llvm-args=-runtime-counter-relocation"
        cargo llvm-cov clean --workspace
    fi
    cargo build --release --locked -p firecrab-api -p firecrab-helper -p firecrab-cli
)
./scripts/build-ingress.sh target/release
./scripts/build-guest-console.sh target/release
rustup target add aarch64-unknown-linux-musl x86_64-unknown-linux-musl
./scripts/build-host-ui.sh

# Prepare the same target-complete attribution payload installed from releases.
cargo fetch --locked
cargo fetch --locked --manifest-path firecrab-desktop/Cargo.toml
cargo fetch --locked --manifest-path firecrab-desktop/fc-screen/Cargo.toml
cargo fetch --locked --manifest-path firecrab-desktop/fc-window/Cargo.toml
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
metadata_args=()
for target in \
    x86_64-unknown-linux-musl \
    x86_64-unknown-linux-gnu \
    aarch64-unknown-linux-musl \
    aarch64-unknown-linux-gnu; do
    path="$tmp/cargo-metadata-${target}.json"
    cargo metadata --format-version=1 --locked --filter-platform "$target" > "$path"
    metadata_args+=(--cargo-metadata "$path")
    path="$tmp/ui-metadata-$target.json"
    cargo metadata --format-version=1 --locked --no-default-features \
        --manifest-path firecrab-desktop/Cargo.toml --filter-platform "$target" > "$path"
    metadata_args+=(--cargo-metadata "$path")
    [[ $target == *-linux-musl ]] || continue
    for guest in fc-screen fc-window; do
        path="$tmp/$guest-metadata-$target.json"
        cargo metadata --format-version=1 --locked \
            --manifest-path "firecrab-desktop/$guest/Cargo.toml" --filter-platform "$target" > "$path"
        metadata_args+=(--cargo-metadata "$path")
    done
done
python3 scripts/release_compliance.py \
    "${metadata_args[@]}" \
    --notices-out dist/compliance/THIRD_PARTY_NOTICES.txt \
    --inventory-out dist/compliance/release-license-inventory.json \
    --deny-incompatible
