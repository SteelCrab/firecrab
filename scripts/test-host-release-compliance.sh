#!/usr/bin/env bash
# Host release compliance contract. No root or network access required.
set -euo pipefail

ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$ROOT"

write_elf64() {
    local dest=$1 machine=$2
    python3 - "$dest" "$machine" <<'PY'
import sys
path, machine = sys.argv[1], int(sys.argv[2])
header = bytearray(64)
header[0:4] = b"\x7fELF"
header[4] = 2
header[5] = 1
header[6] = 1
header[18:20] = machine.to_bytes(2, "little")
open(path, "wb").write(header)
PY
    chmod +x "$dest"
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
bins="$work/bins"
compliance="$work/compliance"
unpacked="$work/unpacked"
mkdir -p "$bins" "$compliance" "$unpacked"

write_elf64 "$bins/firecrab-api" 62
write_elf64 "$bins/firecrab-helper" 62
write_elf64 "$bins/firecrab" 62
write_elf64 "$bins/firecrab-ui" 62
write_elf64 "$bins/firecrab-ingress" 62
mkdir -p "$bins/ingress"
for name in LICENSE.nginx LICENSE.pcre2 LICENSE.musl sources.json; do
    printf 'fixture\n' >"$bins/ingress/$name"
done
printf 'third-party notices\n' >"$compliance/THIRD_PARTY_NOTICES.txt"
printf '{"schemaVersion":1,"runtime":[],"buildTestOnly":[]}\n' \
    >"$compliance/release-license-inventory.json"

bundle="$work/firecrab-host-x86_64-gnu.tar.gz"
"$ROOT/scripts/package-host-release.sh" \
    x86_64 "$bins" "$bundle" "$compliance" >/dev/null

members=$(tar -tzf "$bundle")
for need in \
    firecrab-ui firecrab-ui.sh \
    LICENSE \
    THIRD_PARTY_NOTICES.txt \
    release-license-inventory.json \
    licenses/GPL-2.0-only.txt \
    extract-vmlinux firecrab-ingress ingress/LICENSE.nginx ingress/LICENSE.pcre2 \
    ingress/LICENSE.musl ingress/sources.json; do
    printf '%s\n' "$members" | grep -qx -- "$need" || {
        printf 'missing compliance member: %s\n' "$need" >&2
        exit 1
    }
done

tar -xzf "$bundle" -C "$unpacked"
test -f "$unpacked/firecrab-helper" && test ! -L "$unpacked/firecrab-helper"
test -f "$unpacked/firecrab-net-helper" && test ! -L "$unpacked/firecrab-net-helper"
cmp "$unpacked/firecrab-helper" "$unpacked/firecrab-net-helper"
grep -q 'ExecStart=@LIBDIR@/firecrab-net-helper' "$unpacked/systemd/firecrab-net-helper.service"
grep -q 'Wants=firecrab-net-helper.service' "$unpacked/systemd/firecrab-api.service"
# install.sh skips this unit where it is missing, so nothing else would tell.
cmp "$ROOT/packaging/systemd/firecrab-vms-stop.service" "$unpacked/systemd/firecrab-vms-stop.service"

# The embedded 0.5.3 installer requires this file even on an empty host.
test "$(find "$unpacked/dashboard" -type f)" = "$unpacked/dashboard/index.html"
test "$(wc -l <"$unpacked/dashboard/index.html")" -eq 1
tr '\n' ' ' <firecrab-api/src/server/service.html >"$work/page"
printf '\n' >>"$work/page"
cmp "$work/page" "$unpacked/dashboard/index.html"

cmp "$bins/firecrab-ui" "$unpacked/firecrab-ui"
test -x "$unpacked/firecrab-ui"
cmp "$ROOT/LICENSE" "$unpacked/LICENSE"
cmp "$ROOT/licenses/GPL-2.0-only.txt" "$unpacked/licenses/GPL-2.0-only.txt"
cmp "$compliance/THIRD_PARTY_NOTICES.txt" "$unpacked/THIRD_PARTY_NOTICES.txt"
cmp "$compliance/release-license-inventory.json" "$unpacked/release-license-inventory.json"
cmp "$bins/firecrab-ingress" "$unpacked/firecrab-ingress"
cmp "$bins/ingress/LICENSE.nginx" "$unpacked/ingress/LICENSE.nginx"

write_elf64 "$bins/firecrab-ui" 183
if "$ROOT/scripts/package-host-release.sh" x86_64 "$bins" "$work/wrong.tar.gz" "$compliance" 2>"$work/error"; then
    echo 'packager accepted a foreign firecrab-ui' >&2
    exit 1
fi
grep -q firecrab-ui "$work/error"
write_elf64 "$bins/firecrab-ui" 62

rm "$compliance/THIRD_PARTY_NOTICES.txt"
if "$ROOT/scripts/package-host-release.sh" \
    x86_64 "$bins" "$work/missing.tar.gz" "$compliance" \
    >/dev/null 2>"$work/error"; then
    echo 'packager accepted a missing THIRD_PARTY_NOTICES.txt' >&2
    exit 1
fi
grep -q 'missing .*THIRD_PARTY_NOTICES.txt' "$work/error"

printf 'host release compliance tests passed\n'
