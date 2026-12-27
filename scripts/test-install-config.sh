#!/usr/bin/env bash
# A second run of install.sh by an ordinary user must keep the files in the
# configuration folder. Only root and the service account can look into it.
set -euo pipefail
[ "$(id -u)" -ne 0 ] || { printf 'run as an ordinary user: root can look into every folder\n' >&2; exit 1; }
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
scratch=$(mktemp -d)
CONFDIR="$scratch/config"
trap 'chmod 700 "$CONFDIR"; rm -rf "$scratch"' EXIT
mkdir -m 000 "$CONFDIR"

# Stands in for sudo: opens the folder for one command only.
cat >"$scratch/as-root" <<'SH'
#!/bin/sh
chmod 700 "$CONFDIR"
"$@"
status=$?
chmod 000 "$CONFDIR"
exit "$status"
SH
chmod +x "$scratch/as-root"
export CONFDIR
SUDO="$scratch/as-root"
export FIRECRAB_GROUP=firecrab KVM_ACL_ADDED=0
log() { printf '%s\n' "$*" >>"$scratch/log"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }
systemctl() { return 1; }
chown() { :; }

for name in config_file_exists record_host_baseline install_config; do
    body=$(sed -n "/^$name() {\$/,/^}\$/p" "$root/install.sh")
    [ -n "$body" ] || die "install.sh has no $name"
    # The owner of the files is not what this test is about.
    # shellcheck disable=SC2016
    eval "$(printf '%s\n' "$body" | sed 's/\$SUDO chown/chown/')"
done

record_host_baseline
install_config
for name in host-baseline.env api.env; do
    "$SUDO" test -s "$CONFDIR/$name" || die "the first run did not write $name"
    # shellcheck disable=SC2016
    "$SUDO" sh -c 'printf "%s\n" "# set by the operator" >>"$1"' sh "$CONFDIR/$name"
done
record_host_baseline
install_config
for name in host-baseline.env api.env; do
    "$SUDO" grep -qx '# set by the operator' "$CONFDIR/$name" \
        || die "a second run replaced $name"
done
grep -q 'keeping existing .*api.env' "$scratch/log" || die 'the second run did not say that it keeps api.env'

# A folder that cannot be read is an error and not an empty folder.
refused=$(SUDO=false; config_file_exists api.env 2>&1) || true
case "$refused" in
    *'cannot read'*) ;;
    *) die 'a refused sudo counted as a missing file' ;;
esac
printf 'PASS a second run keeps api.env and host-baseline.env\n'
