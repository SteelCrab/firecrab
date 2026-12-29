# start.sh ID ROWS COLS ACCOUNT [COMMAND...]: one terminal of the app on its remote terminal.
# It becomes the program, which so leads the session: when the terminal closes, the program
# gets the hangup and passes it on to its jobs. The file names the terminal device and that
# program, so that a resize can find it.
set -u
id=$1 rows=$2 cols=$3 account=$4
shift 4
case $id in '' | *[!0-9a-f]*) exit 2 ;; esac
dir=/run/firecrab/terminals
mkdir -p "$dir" && chmod 700 "$dir" || exit 2
# The files of terminals whose program is gone.
for old in "$dir"/*; do
    [ -f "$old" ] || continue
    pid=
    read -r _ pid < "$old" 2>/dev/null
    case $pid in '' | *[!0-9]*) rm -f -- "$old" ;; *) kill -0 "$pid" 2>/dev/null || rm -f -- "$old" ;; esac
done
device=$(tty) || exit 2
printf '%s %s\n' "$device" "$$" > "$dir/$id" || exit 2
stty rows "$rows" cols "$cols" 2>/dev/null
TERM=xterm-256color COLORTERM=truecolor
export TERM COLORTERM
unset LC_ALL
[ -n "${LANG:-}" ] || LANG=C.UTF-8
export LANG
notice=
if [ "${1:-}" = --notice ]; then
    notice=$2
    shift 2
    if [ -z "$account" ]; then printf '\033[2m%s\033[0m\n' "$notice"; fi
fi
# Change directory after dropping privileges, including when deciding to use home.
if [ "${1:-}" = --folder ]; then
    set -- sh -c '
        if [ -z "$1" ] || ! cd -- "$1" 2>/dev/null; then
            cd -- "$HOME" || exit 2
            printf "\033[2m%s\033[0m\n" "$2"
        fi
        exec "${SHELL:-/bin/sh}" -l
    ' sh "$2" "$3"
    [ -n "$account" ] || exec "$@"
else
    [ "$#" -eq 0 ] || exec "$@"
    [ -n "$account" ] || exec "${SHELL:-/bin/sh}" -l
    set --
fi
entry=$(getent passwd "$account") || exit 2
IFS=: read -r name _ uid gid _ home login <<EOF
$entry
EOF
case $uid:$gid in *[!0-9:]* | 0:* | :* | *:) exit 2 ;; esac
case $home in /*) ;; *) exit 2 ;; esac
chown -- "$account" "$device" || exit 2
cd -- "$home" || exit 2
if [ -n "$notice" ] && rmdir .firecrab-earlier-files 2>/dev/null; then
    printf '\033[2m%s\033[0m\n' "$notice"
fi
login=${login:-/bin/sh}
[ "$#" -ne 0 ] || set -- "$login" -l
exec setpriv --reuid="$uid" --regid="$gid" --init-groups \
    env HOME="$home" USER="$name" LOGNAME="$name" SHELL="$login" "$@"
