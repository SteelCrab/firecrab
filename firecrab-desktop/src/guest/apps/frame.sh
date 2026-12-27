case "$DBUS_SESSION_BUS_ADDRESS" in
    unix:path=*) bus=${DBUS_SESSION_BUS_ADDRESS#unix:path=}; ln -s "${bus%%,*}" "$XDG_RUNTIME_DIR/bus" ;;
esac
export FIRECRAB_APP="$1"
shift
unset WAYLAND_DEBUG
# Waypipe hides the exit code, so this shell keeps it. The pid file names the app itself.
# Bash would add its own line about a signal to the app's output.
exec 3>&2 2>/dev/null
(
    exec 2>&3 3>&-
    read -r self _ < /proc/self/stat && identity "$self" > "$XDG_RUNTIME_DIR/pid" || exit 1
    exec "$@"
)
printf '%s\n' "$?" > "$XDG_RUNTIME_DIR/code"
