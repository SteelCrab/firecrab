printf '%s  %s\n' "$1" "$file" | sha256sum -c - >/dev/null || exit 49
chmod 755 "$file"
same_version() {
    if command -v podbag >/dev/null; then
        [ "$(podbag --version)" = "podbag $3" ] || exit 52
    elif [ ! -e /usr/local/bin/podbag ]; then
        [ -z "$3" ] || exit 52
    fi
    if [ -e /usr/local/bin/podbag ]; then
        [ "$(/usr/local/bin/podbag --version)" = "podbag $3" ] || exit 52
    fi
}
same_version "$@"
mkdir -p /etc/podbag /etc/firecrab/services.d /var/lib/firecrab/podbag/running
if ! grep -q ' /sys/fs/cgroup cgroup2 ' /proc/mounts; then
    [ -r /proc/mounts ] || exit 51
    grep -q ' /sys/fs/cgroup ' /proc/mounts && exit 51
    mkdir -p /sys/fs/cgroup || exit 51
    entries=$(ls -A /sys/fs/cgroup) || exit 51
    [ -z "$entries" ] || exit 51
    mount -t cgroup2 -o nosuid,nodev,noexec none /sys/fs/cgroup || exit 51
fi
config=/etc/podbag/config.toml
if [ ! -e "$config" ]; then
    limit=$(df -Pk /var/lib | awk 'NR == 2 {n=$4*512; if (n>10737418240) n=10737418240; printf "%.0f",n}')
    [ -n "$limit" ] && [ "$limit" -gt 0 ] || exit 50
    (set -C; printf 'store_limit = %s\nmemory_budget = "75%%"\n' "$limit" >"$config")
fi
same_version "$@"
mv -f "$file" /usr/local/bin/podbag
boot=/etc/firecrab/services.d/firecrab-podbag
mode=755
if [ -f "$boot" ] && [ ! -x "$boot" ]; then mode=644; fi
