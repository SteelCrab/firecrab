# A user's own VM may run without internet. The host leaves this file on the
# disk before such a start, and the check then has to be short. An image whose
# sshd was not there to start keeps the long check: its first boot has to
# download the package, and nobody could log in without it.
attempts=15
limit=""
if [ -f /etc/firecrab/offline-ok ] && [ -n "$prestarted_sshd_pid" ]; then
  attempts=3
  limit="$BB timeout 2"
fi
dns_probe=example.com
if [ -r /etc/firecrab/dns-probe ]; then
  dns_probe=$($BB cat /etc/firecrab/dns-probe)
fi
dns_ok=0
tries=0
while [ "$tries" -lt "$attempts" ]; do
  if $limit $BB nslookup "$dns_probe" >/dev/null 2>&1; then
    dns_ok=1
    break
  fi
  tries=$((tries + 1))
  [ -n "$limit" ] && [ "$tries" -eq "$attempts" ] || $BB sleep 1
done

# Without DNS the VM is only useful when somebody can log in. Any listener on
# port 22 will do: under systemd the image's own ssh.socket can hold the port,
# and then our sshd has ended. sshd creates host keys before it listens, so it
# gets a moment.
ssh_ok=0
tries=0
while [ "$dns_ok" -eq 0 ] && [ -n "$limit" ] && [ "$tries" -lt 5 ]; do
  if $BB cat /proc/net/tcp /proc/net/tcp6 2>/dev/null | $BB grep -q ':0016 [0-9A-F]*:0000 0A '; then
    ssh_ok=1
    break
  fi
  tries=$((tries + 1))
  $BB sleep 1
done

if [ "$dns_ok" -eq 1 ]; then
  echo "FIRECRAB_NETWORK_READY $ipv4" >/dev/console
elif [ "$ssh_ok" -eq 1 ]; then
  echo "FIRECRAB_NETWORK_OFFLINE $ipv4 dns-unreachable" >/dev/console
else
  # An image that has no sshd yet needs the internet on its first boot, because
  # the package is downloaded then.
  echo "FIRECRAB_NETWORK_FAILED dns-unreachable" >/dev/console
  exit 0
fi
