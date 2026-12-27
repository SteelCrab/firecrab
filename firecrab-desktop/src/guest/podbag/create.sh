name=$1 owner=$2
shift 2
data=$name-data
made=no
reserved=' '
mkdir -p "$store/containers" "$store/running"
cleanup() {
    if [ "$made" = yes ] && podbag volume inspect "$data" 2>/dev/null | grep -Fq "\"io.firecrab.owner\": \"$owner\""; then
        podbag volume rm "$data" >/dev/null || :
    fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
make_data() {
    podbag volume create --label "io.firecrab.owner=$owner" "$data" >/dev/null
    podbag volume inspect "$data" | grep -Fq "\"io.firecrab.owner\": \"$owner\"" || exit 45
    made=yes
}
busy() {
    case "$reserved" in *" $3:$1 "*) return 0 ;; esac
    hex=$(printf '%04X' "$1")
    for table in /proc/net/"$3" /proc/net/"$3"6; do
        [ -r "$table" ] || continue
        if awk -v port=":$hex" '$2 ~ port "$" {found=1} END {exit !found}' "$table"; then return 0; fi
    done
    return 1
}
port() {
    outside=$1
    while busy "$outside" "$2" "$3"; do
        [ "$outside" -lt 65535 ] || exit 46
        outside=$((outside+1))
    done
    reserved="$reserved$3:$outside "
    binding="$outside:$2/$3"
    printf 'port %s\n' "$outside"
}
finish() {
    case "$id" in ''|*[!a-f0-9]*) exit 47 ;; esac
    [ "$(printf %s "$id" | wc -c)" -eq 64 ] || exit 47
    if ! printf '%s\n' "$owner" >"$store/containers/$id.new" ||
       ! mv "$store/containers/$id.new" "$store/containers/$id" ||
       ! remember "$id"; then
        podbag rm -f "$id" >/dev/null || :
        rm -f "$store/containers/$id.new" "$store/containers/$id"
        exit 48
    fi
    made=no
}
