set -eu
# The app runs these scripts with this setting too (see `elevated`).
export LC_ALL=C
export family="$1" PATH="$root:/usr/bin:/bin:/usr/sbin:/sbin"
if ! command -v sha256sum >/dev/null; then sha256sum() { shasum -a 256; }; fi
sync() { :; }

account_ready() { [ -f "$root/user" ]; }
make_account() { touch "$root/user"; }

apt_run() { apt-get -y "$@"; }
mozilla() { echo mozilla >> "$root/actions"; echo key > mozilla.gpg; }
mkdir work local
cd work
echo test > "$root/boot"
echo fontconfig > "$root/installed"
printf 'MemAvailable: 3300000 kB\n' > "$root/memory"
ln -s /bin/sh "$root/init"
touch "$root/actions"
trap 'firecrab_init_restore || exit 1' EXIT
case "$family" in ubuntu) firecrab_init_guard apt;; *) firecrab_init_guard "$family";; esac
screen_job "$1" ko scan none || exit 10
grep -q '^packages 1048576 2097152 0 ' outcome || exit 11
grep -q " $2" "$root/actions" && grep -q "$3" "$root/actions" || exit 12
[ "$(cat "$root/installed")" = fontconfig ] || exit 13
proof=$(awk '{print $5}' outcome)
if [ "$family" = apt ] || [ "$family" = ubuntu ]; then
    touch "$root/bad"
    screen_job "$1" ko install "$proof" || exit 14
    [ "$(cat outcome)" = unsupported ] || exit 15
    rm "$root/bad"
fi
touch "$root/pause"
if screen_job "$1" ko install "$proof"; then exit 16; fi
[ "$(cat phase)" = stopped ] && grep -qx sway "$root/installed" || exit 17
if [ "$family" != pacman ]; then ! grep -qx "$3" "$root/installed" || exit 18; fi
rm "$root/pause" stop
screen_job "$1" ko scan none || exit 19
proof=$(awk '{print $5}' outcome)
screen_job "$1" ko install "$proof" || exit 20
grep -q '^ready ' outcome && grep -qx "$3" "$root/installed" || exit 21
account_ready || exit 26
rm "$root/user"
screen_job "$1" ko scan none || exit 27
grep -q '^packages 0 0 ' outcome || exit 28
screen_job "$1" ko install "$(awk '{print $5}' outcome)" || exit 29
account_ready || exit 30
screen_job "$1" ko scan none || exit 22
grep -q '^ready ' outcome || exit 23
screen_job "$1" ko remove none || exit 24
[ "$(cat "$root/installed")" = fontconfig ] || exit 25
firecrab_init_ours
