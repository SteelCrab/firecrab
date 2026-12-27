if ! command -v curl >/dev/null || ! command -v bash >/dev/null || { [ -n "@alpine@" ] && command -v apk >/dev/null; }; then
    if command -v apk >/dev/null; then firecrab_family=apk
    elif command -v apt-get >/dev/null; then firecrab_family=apt
    elif command -v dnf >/dev/null; then firecrab_family=dnf
    else exit 1; fi
    export firecrab_family
    @life@
    submit() {
        set +eu
@job@
    }
    job="$root/jobs/@id@"
    deadline=$(( $(date +%s) + 900 ))
    waiting=no
    while :; do
        if [ "$(date +%s)" -ge "$deadline" ]; then
            printf '%s\n' '"wait-expired"'
            exit 1
        fi
        if ! working >/dev/null; then
            printf '%s\n' '"packages"'
            IFS= read -r decision && [ "$decision" = '"start"' ] || exit 1
            submitted=$(submit) || exit 1
            case "$submitted" in
                started) break;;
                busy|working\ *|loading\ *)
                    # This attempt lost the lock before it could start a worker.
                    rm -f "$job/log" "$job/gone" "$job/work" "$job/pid" "$job/id"
                    rmdir "$job" || exit 1
                    waiting=no;;
                *) exit 1;;
            esac
        fi
        if [ "$waiting" = no ]; then printf '%s\n' '"waiting"'; waiting=yes; fi
        sleep 1
    done
    while [ ! -s "$job/result" ] && alive "$job"; do sleep 1; done
    if [ ! -s "$job/result" ] || [ "$(cat "$job/result")" != 0 ]; then
        tail -n 8 "$job/recent" >&2
        exit 1
    fi
    printf '%s\n' '"packages-done"'
    IFS= read -r decision && [ "$decision" = '"continue"' ] || exit 1
fi
