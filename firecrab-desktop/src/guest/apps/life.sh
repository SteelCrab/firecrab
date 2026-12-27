root=/var/lib/firecrab
identity() {
    case "$1" in ''|*[!0-9]*) return 1;; esac
    boot=$(cat /proc/sys/kernel/random/boot_id) || return 1
    started=$(awk '{sub(/^.*\) /,""); if ($1!="Z" && $20 ~ /^[0-9]+$/) print $20}' "/proc/$1/stat" 2>/dev/null) || return 1
    [ -n "$boot" ] && [ -n "$started" ] || return 1
    printf '%s %s %s\n' "$boot" "$1" "$started"
}
alive() {
    [ -s "$1/pid" ] && [ ! -L "$1/pid" ] && read -r boot_id pid ticks < "$1/pid" || return 1
    now=$(identity "$pid") && [ "$now" = "$boot_id $pid $ticks" ]
}
working() {
    active=
    [ -f "$root/working" ] || return 1
    owner_file=$root/working
    # A hard stop can leave the owner inode intact but its contents empty.
    [ -s "$owner_file" ] || owner_file=$root/current
    [ -s "$owner_file" ] && read -r owner < "$owner_file" || return 1
    case "$owner" in ''|[!a-zA-Z0-9]*|*[!a-zA-Z0-9._-]*) return 1;; esac
    [ "$owner_file" = "$root/working" ] || [ "$root/working" -ef "$root/jobs/$owner/id" ] || return 1
    active="$root/jobs/$owner"
    alive "$active" || return 1
    if [ -f "$active/loading" ]; then echo "loading $owner"; else echo "working $owner"; fi
}
