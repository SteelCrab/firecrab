set -eu
file=/etc/firecrab/ssh/authorized_keys
[ -f "$file" ] && [ ! -L "$file" ] || exit 1
umask 077
tmp=$(mktemp "$file.XXXXXXXX")
trap 'rm -f "$tmp"' EXIT
awk '
  /^# BEGIN Firecrab SSH keys$/ { if (ours) exit 1; ours=1; next }
  /^# END Firecrab SSH keys$/ { if (!ours) exit 1; ours=0; next }
  !ours { print }
  END { if (ours) exit 1 }
' "$file" > "$tmp"
[ -s "$tmp" ] || exit 1
printf '%s' @keys@ >> "$tmp"
chown 0:0 "$tmp"
chmod 644 "$tmp"
mv -f "$tmp" "$file"
