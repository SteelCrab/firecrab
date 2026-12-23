#!/etc/firecrab/busybox sh
# Firecrab: stop every process, make the disks read-only, then reboot.
# Firecracker exits on a guest reboot; on x86_64 it does not exit on poweroff.
BB=/etc/firecrab/busybox; [ -x "$BB" ] || BB=
trap '' TERM HUP INT PIPE
# systemd has its own sequence. Once it accepts the request, only cut off what
# ignores its TERM. If it does not, go on like for any other init.
case "$($BB readlink /proc/1/exe 2>/dev/null)" in
  */systemd)
    # A frozen systemd never answers. systemctl inherits the ignored TERM.
    if $BB timeout -s KILL 3 systemctl --no-block reboot; then
      $BB sleep 5; kill -KILL -1; $BB sync; exit 0
    fi ;;
esac
alive() {
  for p in /proc/[0-9]*; do
    p=${p#/proc/}
    [ "$p" = 1 ] || [ "$p" = $$ ] || [ ! -e "/proc/$p/exe" ] || return 0
  done
  return 1
}
wait_gone() { n=$1; while alive && [ "$n" -gt 0 ]; do $BB sleep 0.1; n=$((n - 1)); done; }
kill -TERM -1; kill -CONT -1; wait_gone 30
kill -KILL -1; wait_gone 10
$BB swapoff -a 2>/dev/null
$BB sync
$BB awk '$2 != "/" && $3 ~ /^(ext[234]|xfs|btrfs|f2fs|vfat|exfat|ntfs3|overlay)$/ { m[n++] = $2 } END { while (n--) print m[n] }' /proc/mounts |
while read -r at; do
  at=$(printf '%b' "$at")
  $BB umount "$at" 2>/dev/null || $BB mount -o remount,ro "$at" 2>/dev/null
done
root=failed; n=10
while [ "$n" -gt 0 ]; do
  $BB mount -o remount,ro / 2>/dev/null && { root=ok; break; }
  kill -KILL -1; $BB sync; $BB sleep 0.2; n=$((n - 1))
done
echo "FIRECRAB_SHUTDOWN root-ro $root" >/dev/console
$BB sync
exec $BB reboot -f
