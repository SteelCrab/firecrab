#!/bin/sh
# Run only in a disposable Linux install job.
set -eu
entry=/usr/share/applications/firecrab-desktop.desktop
icon=/usr/share/icons/hicolor/256x256/apps/firecrab-desktop.png
licenses=/usr/share/licenses/firecrab-desktop
copyright=/usr/share/doc/firecrab-desktop/copyright
if [ "${1:-}" != --window ]; then
    test "${GITHUB_ACTIONS:-}" = true
    runuser -u desktop-test -- dbus-run-session -- xvfb-run -a -s '-screen 0 1600x1000x24' \
        sh "$0" --window
    if command -v dpkg >/dev/null; then
        dpkg --remove firecrab-desktop
    else
        rpm -e firecrab-desktop
    fi
    for path in /usr/bin/firecrab-desktop /usr/bin/firecrab-ui "$entry" "$icon" "$licenses" "$copyright"; do
        test ! -e "$path"
    done
    exit 0
fi
desktop-file-validate "$entry"
program=$(sed -n 's/^Exec=//p' "$entry")
# Fedora links /usr/sbin to /usr/bin, so the same file can have two names.
found=$(command -v "$program")
test "$(readlink -f "$found")" = "$(readlink -f /usr/bin/firecrab-desktop)"
test -s "$icon"
for file in LICENSE THIRD_PARTY_NOTICES; do
    test -s "$licenses/$file"
    test -s "$licenses/fc-screen/$file"
    test -s "$licenses/fc-window/$file"
    test -s "$licenses/fc-wire/$file"
done
for program in fc-screen fc-window; do
    grep -Fq 'Rich Felker' "$licenses/$program/THIRD_PARTY_NOTICES"
    grep -Fq 'The Rust Project Developers' "$licenses/$program/THIRD_PARTY_NOTICES"
done
if command -v dpkg >/dev/null && [ -e "$copyright" ]; then
    test -s "$copyright"
fi
firecrab-ui --mock --version
"$program" --mock --version
"$program" --mock &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
window=$(timeout 45 xdotool search --sync --onlyvisible --name '^Firecrab$' | head -n 1)
test -n "$window"
shot=$(mktemp --suffix=.png)
colors=0
for _ in $(seq 1 45); do
    if import -window "$window" "$shot" 2>/dev/null; then
        colors=$(identify -format '%k' "$shot")
        [ "$colors" -le 8 ] || break
    fi
    sleep 1
done
test "${colors:-0}" -gt 8
sleep 3
kill -0 "$pid"
