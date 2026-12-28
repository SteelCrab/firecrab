set -eu
umask 077
mkdir -p /var/lib/firecrab/updates || exit 13
stage=$(mktemp -d /var/lib/firecrab/updates/desktop.XXXXXXXX) || exit 13
trap 'rm -rf -- "$stage"' EXIT
cd "$stage" || exit 13
if [ "$1" != none ]; then
    case "$1" in deb|rpm) ;; *) exit 12;; esac
    cp -- "$2" "x.$1" || exit 13
    printf '%s  %s\n' "$3" "x.$1" | sha256sum -c - >/dev/null || exit 12
fi
if [ -n "$4" ]; then
    case "$6" in
        *//*|*/../*|*/./*) exit 12 ;;
        /*/bin/firecrab) ;;
        *) exit 12 ;;
    esac
    [ -f "$6" ] && [ -x "$6" ] && [ ! -L "$6" ] || exit 10
    cp -- "$4" host.tar.gz || exit 13
    printf '%s  host.tar.gz\n' "$5" | sha256sum -c - >/dev/null || exit 12
    # A previous command may not understand --staged-bundle. Use the checked
    # member, never a program selected by the unprivileged caller.
    tar -xOzf host.tar.gz firecrab >firecrab || exit 12
    chmod 700 firecrab || exit 13
    PREFIX=${6%/bin/firecrab} ./firecrab update --apply --staged-bundle "$stage/host.tar.gz" --digest "$5" || exit 10
fi
case "$1" in
    deb) apt-get install -y ./x.deb || exit 11 ;;
    rpm) dnf install -y ./x.rpm || exit 11 ;;
esac
