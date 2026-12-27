#!/etc/firecrab/busybox sh
export LC_ALL=C
if ! grep -q ' /sys/fs/cgroup cgroup2 ' /proc/mounts; then
    [ -r /proc/mounts ] || exit 51
    grep -q ' /sys/fs/cgroup ' /proc/mounts && exit 51
    mkdir -p /sys/fs/cgroup || exit 51
    entries=$(ls -A /sys/fs/cgroup) || exit 51
    [ -z "$entries" ] || exit 51
    mount -t cgroup2 -o nosuid,nodev,noexec none /sys/fs/cgroup || exit 51
fi
/usr/local/bin/podbag engine --target podbag list container >/dev/null || :
for entry in /var/lib/firecrab/podbag/running/*; do
    [ -f "$entry" ] || continue
    id=$(basename "$entry")
    case "$id" in ''|*[!a-f0-9]*) continue ;; esac
    [ "$(printf %s "$id" | wc -c)" -eq 64 ] || continue
    /usr/local/bin/podbag start "$id" >/dev/null || :
done
