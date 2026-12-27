case "$DBUS_SESSION_BUS_ADDRESS" in
    unix:path=*) bus=${DBUS_SESSION_BUS_ADDRESS#unix:path=}; ln -s "${bus%%,*}" "$XDG_RUNTIME_DIR/bus" ;;
esac
export FIRECRAB_APP="$1"
shift
unset WAYLAND_DEBUG
identity "$$" > "$XDG_RUNTIME_DIR/pid" || exit 1
exec "$@"
