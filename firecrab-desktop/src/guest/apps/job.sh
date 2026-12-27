@life@
job=$root/jobs/@id@
mkdir -p "$root/jobs" && mkdir "$job" || exit 1
command -v setsid >/dev/null || exit 1
: > "$job/log" || exit 1
printf '%s\n' '@gone@' > "$job/gone" || exit 1
if [ "@loading@" = yes ]; then : > "$job/loading"; fi
cat > "$job/work" <<'FIRECRAB_TASK'
export LC_ALL=C DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a COLUMNS=512
umask 077
@life@
cd "$root/jobs/@id@" || exit 1
@init@
finish() {
    rc=$?
    firecrab_init_restore || rc=1
    rm -f approved check actual expected sorted after auto attempt attempt.code work
    tail -n 200 log | cut -c 1-800 > recent
    printf '%s\n' "$rc" > result.new && mv result.new result
    rm -f "$root/working"
    exit "$rc"
}
trap finish EXIT
identity "$$" > pid.new && mv pid.new pid || exit 1
firecrab_init_guard @family@ || exit 1

ledger() {
    old="$root/apps.json"
    [ -s "$old" ] || old=/dev/null
    [ "$(wc -c < "$old")" -lt 1048576 ] || old=/dev/null
    awk -v stamp='@stamp@' -v add='@add@' -v prepare='@prepare@' -v gone='@gone@' '
@ledger@
' "$old"
}
if [ -n "@gone@" ]; then ledger > /dev/null || exit "$?"; fi

apt_run() {
    apt-get -y -o DPkg::Lock::Timeout=120 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "$@"
}
normalize() {
    case @family@ in
        Dnf4|Dnf5) awk '/^[[:space:]]*(Removing|Installing|Upgrading):/ {table=1} table {print} END {if (!table) exit 1}' "$1";;
        *) cat "$1";;
    esac
}
holder() {
    for f in /run/dnf/rpmtransaction.lock /run/dnf.pid /run/zypp.pid; do
        if [ -s "$f" ]; then
            awk '/^[0-9]+$/ || /^pid[ \t]*=/ {print FILENAME, $0}' "$f"
        fi
    done
    if command -v lslocks >/dev/null; then
        lslocks -r -n -o PID,COMMAND,PATH | awk '$3 ~ /\/(rpmtransaction.lock|db.lck|apk\/db\/lock|dpkg\/lock.*)$/'
    fi
    for f in /proc/[0-9]*/comm; do
        [ -r "$f" ] || continue
        case "$(cat "$f" 2>/dev/null)" in
            pacman|packagekitd|pamac-daemon|dnf|dnf5|zypper|apk|apt-get|dpkg) echo "$f $(cat "$f")";;
        esac
    done
}
retry() {
    case "@family@:$1" in
        Apt:*) return 1;;
        Dnf4:200|Zypper:7) ;;
        *) grep -Eiq 'unable to lock|could not lock|failed to obtain .*lock|database is locked|system management is locked|another (app|process)|lock.*(held|busy|temporarily unavailable)' "$2" || return 1;;
    esac
    if [ "$(date +%s)" -ge "$until_time" ]; then holder; return 1; fi
    sleep 5
}
printf '%s' '@approved@' | base64 -d > approved || exit 1
until_time=$(( $(date +%s) + 120 ))
locks=
case "@family@:@loading@" in
    Pacman:yes) locks="$root/pacman/preview/db.lck";;
    Pacman:*) locks=/var/lib/pacman/db.lck;;
    pacman:*) locks="/var/lib/pacman/db.lck $root/pacman/preview/db.lck";;
esac
for lock in $locks; do
    [ -e "$lock" ] || continue
    [ -r /proc/1/comm ] || exit 1
    while [ -e "$lock" ]; do
        busy=no
        for file in /proc/[0-9]*/comm; do
            [ -r "$file" ] || continue
            case "$(cat "$file" 2>/dev/null)" in
                pacman|packagekitd|pamac-daemon) busy=yes; break;;
            esac
        done
        if [ "$busy" = no ]; then
            for fd in /proc/[0-9]*/fd/*; do
                if [ "$fd" -ef "$lock" ]; then busy=yes; break; fi
            done
        fi
        if [ "$busy" = no ]; then rm -f "$lock" || exit 1; break; fi
        if [ "$(date +%s)" -ge "$until_time" ]; then holder; exit 1; fi
        sleep 5
    done
done
while :; do
    ( @dry@ ) > check 2>&1
    rc=$?
    if [ "$rc" != 0 ]; then
        if retry "$rc" check; then continue; fi
        case "@family@:$rc" in
            Dnf4:1|Dnf5:1) grep -q 'Transaction Summary' check || { cat check; exit "$rc"; };;
            *) cat check; exit "$rc";;
        esac
    fi
    if [ "@loading@" = yes ]; then :
    elif [ "@remove@" = yes ]; then
        awk '/essential packages|^Purg |^Inst / {exit 1}
             /^Remv / {gsub(/[][]/,"",$3); print $2,$3; n++}
             / newly installed, / {for(i=1;i<=NF;i++) if($i=="to" && $(i+1) ~ /^remove/) total=$(i-1)}
             END {if(!n || n!=total) exit 1}' check > actual || exit 93
        sort actual > sorted && cmp -s approved sorted || exit 93
    else
        normalize approved > expected && normalize check > actual && cmp -s expected actual || exit 93
    fi
    if [ "@auto@" = yes ]; then apt-mark showauto > auto || exit 1; fi
    rm -f attempt.code
    ( @run@; echo "$?" > attempt.code ) 2>&1 | tee attempt
    firecrab_init_check || exit 1
    [ -s attempt.code ] || exit 1
    rc=$(cat attempt.code)
    if [ "$rc" = 0 ]; then break; fi
    retry "$rc" attempt || exit "$rc"
done
if [ "@auto@" = yes ] && [ -s auto ]; then
    apt-mark showauto | sort > after
    sort auto | comm -23 - after | xargs -r apt-mark auto || exit 1
fi
if [ "@loading@" = yes ]; then
    found=no
    for file in @indexes@; do
        if [ -s "$file" ]; then found=yes; break; fi
    done
    [ "$found" = yes ] || exit 1
    date +%s > lists && mv lists "$root/lists" || exit 1
elif [ -n "@add@@gone@@prepare@" ]; then
    ledger > apps.new && [ "$(wc -c < apps.new)" -lt 1048576 ] &&
        mv apps.new "$root/apps.json" || exit 1
fi
FIRECRAB_TASK
identity "$$" > "$job/pid" && printf '%s\n' '@id@' > "$job/id" || exit 1
if [ -d "$root/working" ]; then
    if alive "$root/working"; then echo busy; exit 0; fi
    mv "$root/working" "$job/legacy" || exit 1
fi
# Publish the owner in one operation. Only one contender can retire the old link.
if ! ln "$job/id" "$root/working" 2>/dev/null; then
    if working; then exit 0; fi
    if [ -z "$active" ] || ! ln "$root/working" "$active/retired" 2>/dev/null ||
        { [ ! "$active/retired" -ef "$active/id" ] && [ "$(cat "$active/retired")" != "$owner" ]; }; then
        echo busy
        exit 0
    fi
    rm -f "$root/working" && ln "$job/id" "$root/working" || { echo busy; exit 0; }
fi
trap 'rm -f "$root/working"' EXIT
cp "$job/id" "$job/current" && mv "$job/current" "$root/current" || exit 1
sync "$job/id" "$job/pid" "$root/current" "$job" "$root/jobs" "$root" || sync || exit 1
trap - EXIT
setsid sh "$job/work" "$@" 8<&- </dev/null >>"$job/log" 2>&1 &
while [ ! -f "$job/result" ] && [ "$(cat "$job/pid")" = "$(identity "$$")" ]; do
    kill -0 "$!" 2>/dev/null || break
    sleep 0.05
done
echo started
