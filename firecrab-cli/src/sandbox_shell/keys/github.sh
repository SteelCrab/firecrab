set -eu
umask 077
export LC_ALL=C
action=$1
box=$2
case $answer in
    unsupported) user=root ;;
    'ready '*) user=${answer#ready } ;;
    *) exit 32 ;;
esac
case $user in ''|-*|*[!a-z0-9_-]*) exit 32;; esac
home=$(awk -F: -v u="$user" '$1==u {print $6; exit}' /etc/passwd)
case $home in /*) ;; *) exit 32 ;; esac
dir=/etc/firecrab/ssh
conf=/etc/ssh/ssh_config.d/50-firecrab-github.conf
hosts=$dir/github_known_hosts
record=$dir/github.pub
key=firecrab_github
account=$home/.ssh
root=/root/.ssh
mark='# Firecrab GitHub key'
end='# End Firecrab GitHub key'
visit() {
    "$1" "$root" root
    if [ "$user" != root ]; then "$1" "$account" "$user"; fi
}
absent() { [ ! -e "$1" ] && [ ! -L "$1" ]; }
check_paths() {
    [ ! -L "$1" ] && absent "$1/$key" && absent "$1/$key.pub" || exit 34
}
as_user() {
    login=$1
    shift
    if [ "$login" = root ]; then "$@"
    elif command -v setpriv >/dev/null; then
        setpriv --reuid="$login" --regid="$(id -g "$login")" --init-groups env HOME="$home" USER="$login" LOGNAME="$login" "$@"
    else
        runuser -u "$login" -- "$@"
    fi
}
make_pair() {
    place=$1
    owner=$2
    if absent "$place"; then
        mkdir -m 700 "$place"
        chown "$owner:$(id -g "$owner")" "$place"
        touch "$tmp/new-$owner"
    fi
    [ ! -L "$place" ] && [ -d "$place" ] || exit 34
    as_user "$owner" chmod 700 "$place"
    for part in '' .pub; do
        dest=$place/$key$part
        as_user "$owner" sh -ec '
            t=$(mktemp "$1.XXXXXXXX")
            trap "rm -f \"\$t\"" EXIT
            cat > "$t"
            chmod 600 "$t"
            ln "$t" "$1"
        ' sh "$dest" < "$tmp/key$part"
        touch "$tmp/made-$owner$part"
    done
}
fallback() {
    place=$1
    owner=$2
    if as_user "$owner" ssh -G -F /etc/ssh/ssh_config github.com </dev/null 2>/dev/null | grep -Fq "identityfile ~/.ssh/$key"; then return; fi
    file=$place/config
    [ ! -L "$file" ] || exit 34
    if absent "$file"; then
        as_user "$owner" touch "$file"
        echo "new-$owner" >> "$tmp/fallback"
    fi
    [ -f "$file" ] && ! grep -Fqx "$mark" "$file" || exit 34
    { echo; cat "$conf"; echo "$end"; } | as_user "$owner" sh -c 'cat >> "$1"' sh "$file"
    echo "apply-$owner" >> "$tmp/fallback"
    touch "$tmp/fallback-$owner"
}
unmark() {
    file=$1/config
    [ -f "$file" ] && [ ! -L "$file" ] && grep -Fqx "$mark" "$file" || return 0
    grep -Fqx "$end" "$file" || exit 34
    as_user "$2" sh -ec '
        f=$1
        t=$(mktemp "$f.XXXXXXXX")
        trap "rm -f \"\$t\"" EXIT
        cp -p "$f" "$t"
        n=$(LC_ALL=C grep -b -F -x "$2" "$f" | head -n 1 | cut -d: -f1)
        [ "$n" -ge 1 ] || exit 1
        head -c $((n-1)) "$f" > "$t"
        sed "1,/^# End Firecrab GitHub key\$/d" "$f" >> "$t"
        mv -f "$t" "$f"
    ' sh "$file" "$mark"
    if [ ! -s "$file" ] && grep -qx "new-$2" "$3" 2>/dev/null; then rm "$file"; fi
}
rollback() {
    for part in '' .pub; do
        if [ -f "$tmp/made-$2$part" ]; then rm -f "$1/$key$part"; fi
    done
    if [ -f "$tmp/fallback-$2" ]; then unmark "$1" "$2" "$tmp/fallback"; fi
    if [ -f "$tmp/new-$2" ]; then rmdir "$1" 2>/dev/null || :; fi
}
check_pair() {
    [ ! -L "$1" ] && [ ! -L "$1/$key" ] && [ ! -L "$1/$key.pub" ] || exit 34
    if absent "$1/$key" && absent "$1/$key.pub"; then return; fi
    [ -f "$1/$key.pub" ] && cmp -s "$record" "$1/$key.pub" || exit 34
    if ! absent "$1/$key"; then
        # Only remove a private file that still matches our public record.
        as_user "$2" ssh-keygen -y -P "" -f "$1/$key" </dev/null 2>/dev/null |
            awk '{print $1, $2}' | cmp -s - "$tmp/public" || exit 34
    fi
}
remove_key() {
    if grep -qx "apply-$2" "$dir/github_fallback" 2>/dev/null; then unmark "$1" "$2" "$dir/github_fallback"; fi
    rm -f "$1/$key" "$1/$key.pub"
    if grep -qx "dir-$2" "$dir/github_fallback" 2>/dev/null; then rmdir "$1" 2>/dev/null || :; fi
}
if [ "$action" = remove ]; then
    [ -f "$record" ] && [ ! -L "$record" ] || exit 35
    tmp=$(mktemp -d "$dir/github.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    awk '{print $1, $2}' "$record" > "$tmp/public"
    visit check_pair
    visit remove_key
    if [ -f "$conf" ] && grep -Fqx "$mark" "$conf"; then rm "$conf"; fi
    rm -f "$hosts" "$record" "$dir/github_fallback"
    echo removed
    exit 0
fi
if [ "$action" = new ] && [ -f "$record" ] && [ ! -L "$record" ] &&
    [ -f "$account/$key.pub" ] && [ ! -L "$account/$key.pub" ] && cmp -s "$record" "$account/$key.pub"; then
    action=show
fi
if [ "$action" = new ]; then
    command -v ssh >/dev/null && command -v ssh-keygen >/dev/null || exit 33
    visit check_paths
    absent "$record" && absent "$hosts" && absent "$conf" && absent "$dir/github_fallback" || exit 34
    mkdir -p -m 755 /etc/ssh/ssh_config.d
    tmp=$(mktemp -d "$dir/github.XXXXXXXX")
    trap 'if [ ! -f "$tmp/ok" ]; then visit rollback; rm -f "$hosts" "$conf" "$record" "$dir/github_fallback"; fi; rm -rf "$tmp"' EXIT
    ssh-keygen -q -t ed25519 -C "Firecrab $box" -N '' -f "$tmp/key" </dev/null >/dev/null
    visit make_pair
    cp "$tmp/key.pub" "$record"
    printf '%s' @hosts@ > "$hosts"
    printf '%s\n' "$mark" 'Host github.com' '  User git' '  IdentityFile ~/.ssh/firecrab_github' \
        '  IdentitiesOnly yes' "  GlobalKnownHostsFile $hosts" '  StrictHostKeyChecking yes' > "$conf"
    chmod 644 "$conf" "$hosts"
    touch "$tmp/fallback"
    visit fallback
    for owner in root "$user"; do
        if [ -f "$tmp/new-$owner" ]; then echo "dir-$owner" >> "$tmp/fallback"; fi
    done
    mv "$tmp/fallback" "$dir/github_fallback"
    touch "$tmp/ok"
fi
[ -f "$record" ] && [ ! -L "$record" ] && [ -f "$account/$key.pub" ] && [ ! -L "$account/$key.pub" ] && cmp -s "$record" "$account/$key.pub" || exit 35
read -r kind data rest < "$record"
case $data in AAAAC3NzaC1lZDI1NTE5AAAAI*) ;; *) exit 35;; esac
[ "$kind" = ssh-ed25519 ] && [ "${#data}" -eq 68 ] || exit 35
printf 'ssh-ed25519 %s Firecrab %s\n' "$data" "$box"
if [ "$action" = check ]; then
    command -v ssh >/dev/null || exit 33
    as_user "$user" timeout 10 sh -c @check@ sh "$conf" "$account/$key" || echo network
fi
