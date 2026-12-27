firecrab_init_ours() {
    [ -L /sbin/init ] || return 1
    fc_init_target=$(readlink -n /sbin/init && printf .) || return 2
    [ "$fc_init_target" = /etc/firecrab/busybox. ]
}

firecrab_init_guard() {
    fc_init_saved=no
    firecrab_init_ours || {
        [ "$?" = 1 ] && return 0
        printf '%s\n' 'Cannot read /sbin/init.' >&2
        return 1
    }
    fc_init_saved=yes
    trap 'exit 1' HUP INT QUIT TERM PIPE ALRM USR1 USR2
    firecrab_init_check || return 1
    case "$1" in apt|apt-get|Apt|dpkg) ;; *) return 0;; esac

    # The dpkg database distinguishes both spellings even on merged /usr.
    for fc_init_path in /sbin/init /usr/sbin/init; do
        if ! dpkg-divert --local --no-rename --add --divert "$fc_init_path.distrib" "$fc_init_path" >/dev/null ||
           [ "$(dpkg-divert --truename "$fc_init_path")" != "$fc_init_path.distrib" ]; then
            printf 'dpkg-divert failed for %s. Cannot protect /sbin/init.\n' "$fc_init_path" >&2
            return 1
        fi
    done
}

firecrab_init_check() {
    [ "${fc_init_saved:-no}" = yes ] || return 0
    if ! firecrab_init_ours; then
        fc_init_tmp=/sbin/init.firecrab.$$
        if [ ! -d /sbin/init ] && [ ! -d "$fc_init_tmp" ] && ln -s /etc/firecrab/busybox "$fc_init_tmp"; then
            mv -f "$fc_init_tmp" /sbin/init || rm -f "$fc_init_tmp"
        fi
        if ! firecrab_init_ours; then
            printf '%s\n' 'Cannot restore /sbin/init -> /etc/firecrab/busybox.' >&2
            return 1
        fi
    fi
    if [ ! -x /etc/firecrab/busybox ]; then
        printf '%s\n' 'Cannot execute /etc/firecrab/busybox.' >&2
        return 1
    fi
}

firecrab_init_restore() {
    [ "${fc_init_saved:-no}" = yes ] || return 0
    trap '' HUP INT QUIT TERM PIPE ALRM USR1 USR2
    firecrab_init_check
}

# Only this fixed extra argument may be added to the installation.
firecrab_apt_session() {
    firecrab_init_ours || return 0
    case " $* " in *" dbus-x11 "*|*" dbus-user-session "*) return 0;; esac
    dpkg-query -W -f='${db:Status-Status}\t${Package}\t${Provides}\n' |
        awk -F '\t' '$1 == "installed" {
            seen=1
            if ($2 == "dbus-user-session" || $2 == "dbus-x11" || $3 ~ /(^|, *)dbus-session-bus([ ,:]|$)/) found=1
        }
        END {if (seen && !found) print "dbus-x11"}'
}
