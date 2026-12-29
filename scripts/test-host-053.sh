#!/usr/bin/env bash
# Run as root inside an empty, disposable systemd-nspawn machine with the host
# prerequisites, including Firecracker. No network or guest boot is needed.
# From the checkout, copy the tagged installer and its sibling into the machine:
#   mkdir -p tag/scripts
#   git show v0.5.3:install.sh > tag/install.sh
#   git show v0.5.3:scripts/firecrab-release.sh > tag/scripts/firecrab-release.sh
# Inside the machine run test-host-053.sh tag/install.sh OLD.tar.gz NEW.tar.gz.
set -euo pipefail
[[ $# == 3 && $EUID == 0 && $(cat /run/systemd/container) == systemd-nspawn ]]
[[ ! -e /etc/systemd/system/firecrab-api.service && ! -e /usr/local/bin/firecrab ]]
[[ ! -e /etc/firecrab && ! -e /var/lib/firecrab ]]
installer=$(realpath "$1")
old=$(realpath "$2")
new=$(realpath "$3")
[[ -f "$installer" && -f "$old" && -f "$new" ]]
export PREFIX=/usr/local
base=http://127.0.0.1:5523

install_bundle() {
    local digest
    digest=$(sha256sum "$1")
    FIRECRAB_UPDATE_BUNDLE=$1 FIRECRAB_UPDATE_SHA256=${digest%% *} bash "$installer" --no-deps
    systemctl is-active --quiet firecrab-helper
    systemctl is-active --quiet firecrab-api
    curl -fsS "$base/api/host" >/dev/null
}

check_new_host() {
    install_bundle "$new"
    local index="$PREFIX/share/firecrab/dashboard/index.html"
    grep -q 'firecrab-ui --web' "$index"
    # Leave proof on disk that the server uses only the compiled page.
    printf 'obsolete\n' >"$index"
    curl -fsS "$base/" | grep -q 'Open in a browser'
    test "$(curl -sS -o /dev/null -w '%{http_code}' "$base/index.html")" = 404
    test "$(curl -sS -o /dev/null -w '%{http_code}' "$base/firecrab.png")" = 404
}

check_new_host
echo '0.5.3 installer on an empty host passed'
bash "$installer" --uninstall --purge
install_bundle "$old"
curl -fsS "$base/firecrab.png" >/dev/null
check_new_host
echo '0.5.3 installer on a 0.5.3 host passed'
bash "$installer" --uninstall --purge
install_bundle "$old"
curl -fsS "$base/firecrab.png" >/dev/null
bash "$installer" --uninstall
test ! -e "$PREFIX/share/firecrab/dashboard"
check_new_host
echo '0.5.3 uninstall and reinstall passed'
bash "$installer" --uninstall --purge
