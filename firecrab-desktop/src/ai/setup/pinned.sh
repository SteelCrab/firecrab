set -eu
umask 077
printf '%s\n' '"check"'
@platform@
case "$arch-$libc" in
@choices@
    *) exit 1 ;;
esac
@packages@
root="$HOME/.local/share/firecrab/agents/@name@"
mkdir -p "$root"
cd "$root"
find . -maxdepth 1 -type d -name '.stage.*' -mmin +15 -exec rm -rf -- {} \;
stage=$(mktemp -d .stage.XXXXXXXX)
trap 'rm -rf -- "$stage"' EXIT
trap 'exit 1' HUP INT TERM PIPE
mkdir "$stage/bin" "$stage/home"
printf '%s\n' '"download"'
printf '{"downloaded":0,"total":%s}\n' "$size"
(
    trap - EXIT HUP INT TERM PIPE
    while [ -d "$stage" ] && [ ! -f "$stage/end" ] && kill -0 "$$" 2>/dev/null; do
        if [ -f "$stage/pkg" ]; then
            printf '{"downloaded":%s,"total":%s}\n' "$(wc -c <"$stage/pkg")" "$size"
        fi
        sleep 0.25
    done
) &
watcher=$!
curl -q -fsSL --proto '=https' --proto-redir '=https' --max-time 600 -o "$stage/pkg" "$url"
touch "$stage/end"
wait "$watcher"
[ "$(wc -c <"$stage/pkg")" -eq "$size" ]
printf '{"downloaded":%s,"total":%s}\n' "$size" "$size"
printf '%s  %s\n' "$sha" "$stage/pkg" | sha256sum -c - >/dev/null
printf '%s\n' '"install"'
@unpack@
chmod 755 "$stage/bin/@bin@"
base="$PWD/$stage/home"
env -i PATH="$PATH" HOME="$PWD/$stage/home" @settings@ "$stage/bin/@bin@" --version >/dev/null
if [ ! -d '@version@' ]; then
    mv -T "$stage/bin" '@version@'
fi
test -x '@version@/@bin@'
for old in [0-9]*; do
    case "$old" in '@version@'|*[!0-9a-zA-Z.-]*) continue;; esac
    [ ! -f "$old/.firecrab" ] || rm -rf -- "$old"
done
touch '@version@/.firecrab'
