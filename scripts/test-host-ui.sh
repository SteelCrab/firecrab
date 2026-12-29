#!/usr/bin/env bash
# Exercise the host installer's actual functions in a private prefix.
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
load_function() {
    local body
    body=$(sed -n "/^$1() {\$/,/^}\$/p" "$root/install.sh")
    [ -n "$body" ] || exit 1
    eval "$body"
}
# Every release entry point must build the same UI with both guest architectures.
for source in .github/workflows/release.yml scripts/ci-prepare-install-payload.sh install.sh; do
    grep -Fq './scripts/build-host-ui.sh' "$root/$source"
    grep -Fq 'rustup target add aarch64-unknown-linux-musl x86_64-unknown-linux-musl' "$root/$source"
done
# Check the build order and Cargo environment without downloading guest toolchains.
(
    cd "$scratch"
    mkdir -p scripts firecrab-desktop/packaging
    cp "$root/scripts/build-host-ui.sh" scripts/
    cat >firecrab-desktop/packaging/screen.sh <<'GUEST'
#!/bin/sh
echo prepared >"$1/SHA256SUMS"
GUEST
    cat >cargo <<'HOST'
#!/bin/sh
set -eu
grep -qx prepared "$FC_SCREEN_DIR/SHA256SUMS"
case "$*" in
    *"--no-default-features --bin firecrab-ui --target aarch64-unknown-linux-gnu") ;;
    *) exit 1 ;;
esac
touch checked
HOST
    chmod +x cargo firecrab-desktop/packaging/screen.sh
    PATH="$PWD:$PATH" ./scripts/build-host-ui.sh --target aarch64-unknown-linux-gnu
    test -e checked
)
load_function wait_for_api
FIRECRAB_BIND_ADDR=127.0.0.1:12345
curl() { printf '%s\n' "$*" >"$scratch/request"; }
wait_for_api
grep -q 'http://127.0.0.1:12345/api/host$' "$scratch/request"
load_function install_ui
load_function uninstall_ui
SUDO=
PREFIX="$scratch/prefix"
LIBDIR="$PREFIX/lib/firecrab"
PAYLOAD_BIN="$scratch/source"
REPO_ROOT="$root"
package="$scratch/usr/bin/firecrab-ui"
mkdir -p "$PREFIX/bin" "$LIBDIR" "$PAYLOAD_BIN" "$(dirname "$package")"
# Run the launcher against a fake distribution package in both install orders.
sed "s|/usr/bin/firecrab-ui|$package|g" "$root/packaging/firecrab-ui.sh" >"$PAYLOAD_BIN/firecrab-ui.sh"
printf '#!/bin/sh\necho "terminal $*"\n' >"$PAYLOAD_BIN/firecrab-ui"
chmod +x "$PAYLOAD_BIN/firecrab-ui"
export PATH="$PREFIX/bin:$(dirname "$package"):$PATH"
log() { :; }
die() { echo "$*" >&2; exit 1; }
install_ui "$package"
[ "$(firecrab-ui --web)" = 'terminal --web' ]
printf '#!/bin/sh\necho "window $*"\n' >"$package"
chmod +x "$package"
[ "$(firecrab-ui --window)" = 'window --window' ]
uninstall_ui
[ ! -L "$PREFIX/bin/firecrab-ui" ]
[ ! -e "$LIBDIR/firecrab-ui" ]
install_ui "$package"
[ ! -e "$PREFIX/bin/firecrab-ui" ]
[ "$(firecrab-ui --window)" = 'window --window' ]
uninstall_ui
[ -x "$package" ]
rm "$package"
install_ui "$package"
rm "$PREFIX/bin/firecrab-ui"
printf 'unmanaged\n' >"$PREFIX/bin/firecrab-ui"
install_ui "$package"
uninstall_ui
grep -qx unmanaged "$PREFIX/bin/firecrab-ui"
bash "$root/install.sh" --no-frontend --dashboard-dir /missing --help >"$scratch/help" 2>"$scratch/options"
[ "$(grep -c 'ignored' "$scratch/options")" -eq 2 ]
if grep -Eq 'frontend|dashboard' "$scratch/help"; then
    echo 'The installer help still names the dashboard' >&2
    exit 1
fi
echo 'Host readiness, UI selection, ownership and compatibility passed'
