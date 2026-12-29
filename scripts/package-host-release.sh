#!/usr/bin/env bash
# Assemble a FireCrab host bundle from binaries, host files, and
# release-compliance material.
set -euo pipefail

usage() {
    printf 'Usage: %s <arch> <bin-dir> <output.tar.gz> [compliance-dir]\n' "$0" >&2
    exit 2
}

if (( $# < 3 || $# > 4 )); then
    usage
fi
arch=$1
bin_dir=$2
output=$3
compliance_dir=${4:-}

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
# shellcheck disable=SC1091
. "$root/scripts/firecrab-release.sh"

case "$arch" in
    x86_64|aarch64) ;;
    *) printf 'unsupported arch: %s\n' "$arch" >&2; exit 1 ;;
esac

[ -x "$bin_dir/firecrab-api" ] || { printf 'missing %s\n' "$bin_dir/firecrab-api" >&2; exit 1; }
[ -x "$bin_dir/firecrab-helper" ] || { printf 'missing %s\n' "$bin_dir/firecrab-helper" >&2; exit 1; }
[ -x "$bin_dir/firecrab" ] || { printf 'missing %s\n' "$bin_dir/firecrab" >&2; exit 1; }
[ -x "$bin_dir/firecrab-ingress" ] || { printf 'missing %s\n' "$bin_dir/firecrab-ingress" >&2; exit 1; }
firecrab_assert_binary_arch "$bin_dir/firecrab-ingress" "$arch" || {
    printf 'firecrab-ingress is not a %s ELF\n' "$arch" >&2; exit 1;
}
for name in LICENSE.nginx LICENSE.pcre2 LICENSE.musl sources.json; do
    [ -f "$bin_dir/ingress/$name" ] || { printf 'missing ingress/%s\n' "$name" >&2; exit 1; }
done
if ! firecrab_assert_binary_arch "$bin_dir/firecrab-api" "$arch"; then
    printf '%s is not a %s ELF (wrong architecture)\n' "$bin_dir/firecrab-api" "$arch" >&2
    exit 1
fi
if ! firecrab_assert_binary_arch "$bin_dir/firecrab-helper" "$arch"; then
    printf '%s is not a %s ELF (wrong architecture)\n' "$bin_dir/firecrab-helper" "$arch" >&2
    exit 1
fi
if ! firecrab_assert_binary_arch "$bin_dir/firecrab" "$arch"; then
    printf '%s is not a %s ELF (wrong architecture)\n' "$bin_dir/firecrab" "$arch" >&2
    exit 1
fi
[ -x "$bin_dir/firecrab-ui" ] && firecrab_assert_binary_arch "$bin_dir/firecrab-ui" "$arch" || {
    printf 'missing or wrong architecture: %s\n' "$bin_dir/firecrab-ui" >&2
    exit 1
}
[ -f "$root/LICENSE" ] || { printf 'missing %s/LICENSE\n' "$root" >&2; exit 1; }
[ -f "$root/licenses/GPL-2.0-only.txt" ] || {
    printf 'missing %s/licenses/GPL-2.0-only.txt\n' "$root" >&2
    exit 1
}

if [ -n "$compliance_dir" ]; then
    [ -f "$compliance_dir/THIRD_PARTY_NOTICES.txt" ] || {
        printf 'missing %s/THIRD_PARTY_NOTICES.txt\n' "$compliance_dir" >&2
        exit 1
    }
    [ -f "$compliance_dir/release-license-inventory.json" ] || {
        printf 'missing %s/release-license-inventory.json\n' "$compliance_dir" >&2
        exit 1
    }
fi

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/systemd" "$stage/licenses"

install -m 0755 "$bin_dir/firecrab-api" "$stage/firecrab-api"
install -m 0755 "$bin_dir/firecrab-helper" "$stage/firecrab-helper"
# Older installers and running helpers require this regular-file member.
# Their self-update extractor deliberately rejects symlinks and hardlinks.
install -m 0755 "$bin_dir/firecrab-helper" "$stage/firecrab-net-helper"
install -m 0755 "$bin_dir/firecrab" "$stage/firecrab"
install -m 0755 "$bin_dir/firecrab-ui" "$stage/firecrab-ui"
install -m 0755 "$root/packaging/firecrab-ui.sh" "$stage/firecrab-ui.sh"
install -m 0755 "$bin_dir/firecrab-ingress" "$stage/firecrab-ingress"
cp -R "$bin_dir/ingress" "$stage/ingress"
if [ -f "$bin_dir/firecrab-guest-console" ]; then
    firecrab_assert_binary_arch "$bin_dir/firecrab-guest-console" "$arch" || exit 1
    [ -f "$bin_dir/guest-console/LICENSE.musl" ] || { echo 'missing guest console musl license' >&2; exit 1; }
    install -m 0755 "$bin_dir/firecrab-guest-console" "$stage/firecrab-guest-console"
    cp -R "$bin_dir/guest-console" "$stage/guest-console"
fi
install -m 0755 "$root/scripts/firecracker-menual/extract-vmlinux" "$stage/extract-vmlinux"
install -m 0755 "$root/scripts/firecracker-menual/extract-arm64-image" "$stage/extract-arm64-image"
install -m 0644 "$root/LICENSE" "$stage/LICENSE"
install -m 0644 "$root/licenses/GPL-2.0-only.txt" "$stage/licenses/GPL-2.0-only.txt"
if [ -n "$compliance_dir" ]; then
    install -m 0644 "$compliance_dir/THIRD_PARTY_NOTICES.txt" "$stage/THIRD_PARTY_NOTICES.txt"
    install -m 0644 "$compliance_dir/release-license-inventory.json" "$stage/release-license-inventory.json"
fi
cp "$root/packaging/systemd/"*.service "$stage/systemd/"
# A pre-rename installer only installs the legacy unit. Its API dependency
# must use that name too; current installers render it back to the new name.
sed -e 's/firecrab-helper/firecrab-net-helper/g' -e '/^Alias=/d' \
    "$root/packaging/systemd/firecrab-helper.service" \
    > "$stage/systemd/firecrab-net-helper.service"
sed 's/firecrab-helper/firecrab-net-helper/g' "$stage/systemd/firecrab-api.service" > "$stage/systemd/firecrab-api.service.tmp"
mv "$stage/systemd/firecrab-api.service.tmp" "$stage/systemd/firecrab-api.service"

# The installer embedded in 0.5.3 requires this file. Remove it after one release.
mkdir -p "$stage/dashboard"
tr '\n' ' ' <"$root/firecrab-api/src/server/service.html" >"$stage/dashboard/index.html"
printf '\n' >>"$stage/dashboard/index.html"

mkdir -p "$(dirname -- "$output")"
members=(
    firecrab-api firecrab-helper firecrab-net-helper extract-vmlinux extract-arm64-image
    firecrab firecrab-ui firecrab-ui.sh firecrab-ingress ingress systemd LICENSE licenses dashboard
)
if [ -f "$stage/firecrab-guest-console" ]; then members+=(firecrab-guest-console guest-console); fi
if [ -n "$compliance_dir" ]; then
    members+=(THIRD_PARTY_NOTICES.txt release-license-inventory.json)
fi
tar -C "$stage" -czf "$output" "${members[@]}"
printf '%s\n' "$output"
