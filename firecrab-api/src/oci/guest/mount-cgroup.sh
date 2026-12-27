# Native init may already own a unified or legacy hierarchy.
if $BB grep -q '[[:space:]]cgroup2$' /proc/filesystems &&
   $BB awk '$2 == "/sys/fs/cgroup" { exit 1 }' /proc/mounts; then
  $BB mount -t cgroup2 -o nosuid,nodev,noexec cgroup2 /sys/fs/cgroup 2>/dev/null || :
fi
