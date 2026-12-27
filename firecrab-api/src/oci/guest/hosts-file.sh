# sudo, databases and Java look up this VM's own name. Without a line here, each
# lookup waits for DNS to give up.
$BB touch /etc/hosts
{
  $BB grep -q '[[:space:]]localhost' /etc/hosts ||
    $BB printf '127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n'
  $BB grep -v '[[:space:]]# firecrab$' /etc/hosts
  $BB printf '%s\t%s # firecrab\n' "$ipv4" "$($BB hostname)"
} > /etc/hosts.firecrab
if $BB grep -q '[[:space:]]# firecrab$' /etc/hosts.firecrab && ! $BB cmp -s /etc/hosts.firecrab /etc/hosts; then
  $BB mv -f /etc/hosts.firecrab /etc/hosts
else
  $BB rm -f /etc/hosts.firecrab
fi
