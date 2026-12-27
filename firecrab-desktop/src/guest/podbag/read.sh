export LC_ALL=C
unset DOCKER_HOST DOCKER_CONTEXT
word=$1 mode=$2
sock=/run/podbag/docker.sock
command -v podbag >/dev/null 2>&1 || exit 41
if [ "$mode" != act ] && [ "$3" != wake ] && [ -e "$sock.standby" ]; then exit 42; fi
version=$(podbag --version) || exit 43
case "$version" in
    'podbag 0.'[0-5].*|'podbag 0.6.0') printf '%s\n' "$version"; exit 44 ;;
esac
if [ "$mode" = act ] || [ "$3" = wake ]; then
    podbag engine --target podbag list container >/dev/null || exit 43
fi
umask 077
dir=$(mktemp -d) || exit 43
trap 'rm -rf "$dir"' EXIT

part() {
    title=$1
    shift
    printf '\n%s BEGIN %s\n' "$word" "$title"
    "$@" 2>/dev/null
    code=$?
    printf '\n%s END %s %s\n' "$word" "$title" "$code"
    [ "$code" != 42 ] || exit 42
}
api() {
    printf 'GET %s HTTP/1.0\r\nX-Podbag-Observe: 1\r\nConnection: close\r\n\r\n' "$1" |
        podbag system dial-stdio --socket "$sock" |
        awk '
            NR == 1 { status=$2; next }
            !body { if ($0 ~ /^\r?$/) body=1; next }
            status == 503 && /entering sleep mode/ { asleep=1 }
            status ~ /^2[0-9][0-9]$/ && length($0) { print; got=1 }
            END {
                if (NR == 0 || asleep || (status == 200 && !got)) exit 42
                if (!got) exit 43
            }
        '
}
containers() {
    api '/containers/json?all=1' >"$dir/list" || return $?
    cat "$dir/list"
}
images() {
    api /images/json >"$dir/images" || return $?
    cat "$dir/images"
}
pins() {
    # The local store lists actual names. The API also synthesizes digests.
    podbag images >"$dir/names" || return $?
    awk 'NR > 1 && $1 ~ /@/ {print $1}' "$dir/names"
}
engine() {
    printf '%s\n' "$version"
    df -Pk /var/lib/podbag 2>/dev/null | tail -n 1
    [ ! -x /etc/firecrab/services.d/firecrab-podbag ] || echo boot
    if [ -f /etc/podbag/config.toml ]; then
        sed -n 's/^[[:blank:]]*store_limit[[:blank:]]*=[[:blank:]]*"\{0,1\}\([^"#]*\).*/limit \1/p' /etc/podbag/config.toml
    fi
}
files() {
    # Podbag records only whole seconds. An inode can be reused on the next create.
    for f in /var/lib/podbag/volumes/*/meta.json; do
        [ -f "$f" ] && [ ! -L "$f" ] || continue
        volume_dir=${f%/*}
        name=${volume_dir##*/}
        case "$name" in *[!A-Za-z0-9_.-]*) continue ;; esac
        stamp=$(stat -c '%d:%i:%z' "$f") || continue
        printf 'volume\t%s\t%s\n' "$name" "$stamp"
    done
    for f in /var/lib/firecrab/podbag/containers/*; do
        [ -f "$f" ] && [ ! -L "$f" ] || continue
        IFS= read -r owner <"$f" || continue
        printf 'id\t%s\t%s\n' "${f##*/}" "$owner"
    done
    for f in /var/lib/firecrab/podbag/projects/*; do
        [ -f "$f" ] && [ ! -L "$f" ] || continue
        IFS= read -r path <"$f" || continue
        printf 'project\t%s\t%s\n' "${f##*/}" "$path"
    done
}

part containers containers
part images images
if grep -q '@' "$dir/images"; then part pins pins; fi
part volumes api /volumes
part networks api /networks
part engine engine
part files files
if [ "$mode" = stats ] && grep -Eq '"State":[[:space:]]*"(running|paused)"' "$dir/list"; then
    part stats podbag stats --no-stream
fi
if [ "$mode" = measure ]; then
    part disk api /system/df
fi
exit 0
