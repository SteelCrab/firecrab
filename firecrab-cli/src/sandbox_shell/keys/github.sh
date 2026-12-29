set -eu
umask 077
export LC_ALL=C
action=$1
box=$2
kind=${3:-ed25519}
comment=${4:-Firecrab $box}
locked=${5:-false}
replace=${6:-false}
public=${7:-}
expected=${8:-}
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
digest() {
    if command -v sha256sum >/dev/null; then sha256sum | awk '{print $1}'
    else shasum -a 256 | awk '{print $1}'; fi
}
# Minimal RPM images can lack diffutils.
if ! cmp -s /dev/null /dev/null 2>/dev/null; then
    cmp() { /etc/firecrab/busybox cmp "$@"; }
fi
check_pair() {
    [ ! -L "$1" ] && [ ! -L "$1/$key" ] && [ ! -L "$1/$key.pub" ] || exit 34
    if absent "$1/$key" && absent "$1/$key.pub"; then return; fi
    [ -f "$1/$key.pub" ] && cmp -s "$record" "$1/$key.pub" || exit 34
    if ! absent "$1/$key"; then
        [ -f "$1/$key" ] || exit 34
        # The digest also identifies encrypted keys, without asking for a passphrase.
        if grep -q '^digest ' "$dir/github_fallback" 2>/dev/null; then
            saved=$(sed -n 's/^digest //p' "$dir/github_fallback")
            [ -n "$saved" ] && [ "$(digest < "$1/$key")" = "$saved" ] || exit 34
        else
            as_user "$2" ssh-keygen -y -P "" -f "$1/$key" </dev/null 2>/dev/null |
                awk '{print $1, $2}' | cmp -s - "$tmp/public" || exit 34
        fi
    fi
}
remove_key() {
    if grep -qx "apply-$2" "$dir/github_fallback" 2>/dev/null; then unmark "$1" "$2" "$dir/github_fallback"; fi
    rm -f "$1/$key" "$1/$key.pub"
    if grep -qx "dir-$2" "$dir/github_fallback" 2>/dev/null; then rmdir "$1" 2>/dev/null || :; fi
}
if [ "$action" = migrate ]; then
    # Older sandboxes put the managed pair in root's home only.
    [ "$user" != root ] && [ -f "$record" ] && [ ! -L "$record" ] || exit 0
    [ -f "$root/$key" ] && [ -f "$conf" ] && [ ! -L "$conf" ] && grep -Fqx "$mark" "$conf" || exit 0
    [ ! -L "$dir/github_fallback" ] && [ ! -L "$home" ] || exit 0
    tmp=$(mktemp -d "$dir/github.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    awk '{print $1, $2}' "$record" > "$tmp/public"
    (check_pair "$root" root) || exit 0
    (check_paths "$account") || exit 0
    cp "$root/$key" "$tmp/key"
    cp "$record" "$tmp/key.pub"
    touch "$tmp/fallback"
    if [ -f "$dir/github_fallback" ]; then cp "$dir/github_fallback" "$tmp/fallback"; fi
    trap 'if [ ! -f "$tmp/ok" ]; then rollback "$account" "$user"; fi; rm -rf "$tmp"' EXIT
    make_pair "$account" "$user"
    fallback "$account" "$user"
    if [ -f "$tmp/new-$user" ]; then echo "dir-$user" >> "$tmp/fallback"; fi
    mv "$tmp/fallback" "$dir/github_fallback"
    touch "$tmp/ok"
    exit 0
fi
if [ "$action" = remove ]; then
    [ -f "$record" ] && [ ! -L "$record" ] || exit 35
    tmp=$(mktemp -d "$dir/github.XXXXXXXX")
    trap 'rm -rf "$tmp"' EXIT
    awk '{print $1, $2}' "$record" > "$tmp/public"
    visit check_pair
    visit remove_key
    if [ -f "$conf" ] && grep -Fqx "$mark" "$conf"; then rm "$conf"; fi
    echo removed
    if grep -qx imported "$dir/github_fallback" 2>/dev/null; then echo imported; fi
    rm -f "$hosts" "$record" "$dir/github_fallback"
    exit 0
fi
restore() {
    for part in '' .pub; do
        if [ -f "$tmp/old-$2$part" ]; then
            rm -f "$1/$key$part"
            cp -p "$tmp/old-$2$part" "$1/$key$part"
        fi
    done
}
backup() {
    for part in '' .pub; do
        [ -f "$1/$key$part" ] || exit 34
        cp -p "$1/$key$part" "$tmp/copy"
        mv "$tmp/copy" "$tmp/old-$2$part"
        rm "$1/$key$part"
    done
}
finish() {
    if [ ! -f "$tmp/ok" ]; then
        if [ -f "$tmp/replacing" ]; then
            visit restore
            cp "$tmp/record" "$record"
            cp "$tmp/settings" "$dir/github_fallback"
        elif [ -f "$tmp/creating" ]; then
            visit rollback
            rm -f "$hosts" "$conf" "$record" "$dir/github_fallback"
        fi
    fi
    rm -rf "$tmp"
}
# A copied guest can have a record without a local cache, or vice versa.
existing=false
if [ "$action" = new ] || [ "$action" = import ]; then
    if absent "$record"; then
        replace=false
    elif [ "$replace" != true ]; then
        [ -f "$record" ] && [ ! -L "$record" ] && [ -f "$account/$key.pub" ] && [ ! -L "$account/$key.pub" ] && cmp -s "$record" "$account/$key.pub" || exit 34
        existing=true
        action=show
    fi
fi
if [ "$action" = new ] || [ "$action" = import ]; then
    command -v ssh >/dev/null && command -v ssh-keygen >/dev/null || exit 33
    tmp=$(mktemp -d "$dir/github.XXXXXXXX")
    trap finish EXIT
    if [ "$replace" = true ]; then
        [ -f "$record" ] && [ ! -L "$record" ] && [ -f "$dir/github_fallback" ] && [ ! -L "$dir/github_fallback" ] || exit 34
        [ -n "$expected" ] && [ "$(awk '{print $2}' "$record")" = "$expected" ] || exit 34
        awk '{print $1, $2}' "$record" > "$tmp/public"
        visit check_pair
    else
        visit check_paths
        absent "$record" && absent "$hosts" && absent "$conf" && absent "$dir/github_fallback" || exit 34
        mkdir -p -m 755 /etc/ssh/ssh_config.d
    fi
    if [ "$action" = import ]; then
        cat > "$tmp/key"
        printf '%s %s\n' "$public" "$comment" > "$tmp/key.pub.new"
        if [ "$locked" = true ]; then
            actual=$(ssh-keygen -l -E sha256 -f "$tmp/key" 2>/dev/null | awk '{print $2}')
            wanted=$(ssh-keygen -l -E sha256 -f "$tmp/key.pub.new" 2>/dev/null | awk '{print $2}')
            [ -n "$actual" ] && [ "$actual" = "$wanted" ] || exit 38
        else
            actual=$(ssh-keygen -y -P "" -f "$tmp/key" </dev/null 2>/dev/null | awk '{print $1, $2}')
            [ "$actual" = "$public" ] || exit 38
        fi
        mv "$tmp/key.pub.new" "$tmp/key.pub"
    else
        set -- -q -C "$comment" -f "$tmp/key"
        if [ "$kind" = rsa ]; then set -- "$@" -t rsa -b 4096; else set -- "$@" -t ed25519; fi
        if [ "$locked" = true ]; then
            printf '%s\n' '#!/bin/sh' 'IFS= read -r line && printf "%s\n" "$line"' > "$tmp/ask"
            chmod 700 "$tmp/ask"
            SSH_ASKPASS_REQUIRE=force DISPLAY=firecrab SSH_ASKPASS="$tmp/ask" ssh-keygen "$@" >/dev/null
            if ssh-keygen -y -P '' -f "$tmp/key" </dev/null >/dev/null 2>&1; then exit 38; fi
        else
            ssh-keygen "$@" -N '' </dev/null >/dev/null
        fi
    fi
    if [ "$replace" = true ]; then
        cp "$record" "$tmp/record"
        cp "$dir/github_fallback" "$tmp/settings"
        sed -e '/^digest /d' -e '/^locked$/d' -e '/^imported$/d' "$tmp/settings" > "$tmp/fallback"
        touch "$tmp/replacing"
        visit backup
    else
        touch "$tmp/creating"
    fi
    visit make_pair
    cp "$tmp/key.pub" "$record"
    if [ "$replace" != true ]; then
        printf '%s' @hosts@ > "$hosts"
        printf '%s\n' "$mark" 'Host github.com' '  User git' '  IdentityFile ~/.ssh/firecrab_github' \
            '  IdentitiesOnly yes' "  GlobalKnownHostsFile $hosts" '  StrictHostKeyChecking yes' > "$conf"
        chmod 644 "$conf" "$hosts"
        touch "$tmp/fallback"
        visit fallback
        for owner in root "$user"; do
            if [ -f "$tmp/new-$owner" ]; then echo "dir-$owner" >> "$tmp/fallback"; fi
        done
    fi
    sum=$(digest < "$tmp/key")
    [ -n "$sum" ] || exit 34
    echo "digest $sum" >> "$tmp/fallback"
    if [ "$locked" = true ]; then echo locked >> "$tmp/fallback"; fi
    if [ "$action" = import ]; then echo imported >> "$tmp/fallback"; fi
    mv "$tmp/fallback" "$dir/github_fallback"
    touch "$tmp/ok"
fi
[ -f "$record" ] && [ ! -L "$record" ] && [ -f "$account/$key.pub" ] && [ ! -L "$account/$key.pub" ] && cmp -s "$record" "$account/$key.pub" || exit 35
read -r kind data rest < "$record"
case $kind in ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp256|ecdsa-sha2-nistp384|ecdsa-sha2-nistp521) ;; *) exit 35;; esac
printf '%s %s %s\n' "$kind" "$data" "$rest"
if grep -qx locked "$dir/github_fallback" 2>/dev/null; then
    echo locked
    [ "$action" != check ] || exit 37
else
    echo plain
fi
if grep -qx imported "$dir/github_fallback" 2>/dev/null; then echo imported; fi
if [ "$existing" = true ]; then echo existing; fi
if [ "$action" = check ]; then
    command -v ssh >/dev/null || exit 33
    as_user "$user" timeout 10 sh -c @check@ sh "$conf" "$account/$key" || echo network
fi
