#!/bin/sh
# Build both static guest programs from the helper's own workspace.
set -eu
[ "$#" = 1 ] || { echo "usage: screen.sh OUT" >&2; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
cd "$(dirname "$0")/../fc-screen"
target_dir=${CARGO_TARGET_DIR:-$PWD/target}
for arch in aarch64 x86_64; do
    target="$arch-unknown-linux-musl"
    cargo build --locked --release --target "$target" --target-dir "$target_dir"
    cp "$target_dir/$target/release/fc-screen" "$out/fc-screen-$arch"
done
python3 ../packaging/screen.py "$out" --write
