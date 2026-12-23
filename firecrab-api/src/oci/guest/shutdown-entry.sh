#!/etc/firecrab/busybox sh
# Firecrab: begin an orderly stop once the host confirms that it is waiting.
BB=/etc/firecrab/busybox; [ -x "$BB" ] || BB=
echo firecrab_stopping_v1
read -r answer && [ "$answer" = go ] || exit 1
$BB mkdir -p /run/firecrab
# Not `: >`: when that redirection fails, the shell ends and nothing stops.
$BB touch /run/firecrab/stopping
# firecrab's own init runs rc.shutdown from its inittab and stops respawning.
if [ "$($BB readlink /proc/1/exe 2>/dev/null)" = /etc/firecrab/busybox ]; then
  kill -TERM 1
else
  $BB setsid $BB sh /etc/firecrab/rc.shutdown </dev/null >/dev/null 2>&1 &
fi
exit 0
