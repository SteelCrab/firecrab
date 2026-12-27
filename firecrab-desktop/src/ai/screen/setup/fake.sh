#!/bin/sh
set -eu
name=${0##*/}
if [ "$name" = dpkg-divert ]; then
    if [ "$1" = --truename ]; then echo "$2.distrib"; else echo diverted >> "$root/actions"; fi
    exit 0
fi
if [ "$name" = fc-cache ]; then exit 0; fi
if [ "$name" = df ]; then echo "disk 1 0 9088000 0 /"; exit 0; fi
[ "$(readlink "$root/init")" = /bin/sh ] || exit 80
if [ "$family" = apt ] || [ "$family" = ubuntu ]; then grep -q diverted "$root/actions" || exit 81; fi
printf '%s %s\n' "$name" "$*" >> "$root/actions"
goals() {
    for p do
        case "$p" in -*|install|in|add|"%"*|"$root"/*) continue;; esac
        printf '%s\n' "${p%/mozilla}"
    done
}
case "$name $*" in
    'dpkg --audit'|'rpm -qf '*|'pacman -Qqo '*|'apk info --who-owns '*) exit 0;;
    'dpkg-query '*Version*) echo '123.0';;
    'dpkg-query '*) awk '{print "installed\t" $0 "\t"}' "$root/installed";;
    'rpm -qa '*|'pacman -Qq'|'apk info') cat "$root/installed";;
    'apt-get '*'-s --no-install-recommends install '*)
        if [ -f "$root/bad" ]; then echo "Inst systemd-sysv:arm64 (1.2 Debian:13/stable [arm64])"; fi
        goals "$@" | awk '{
            arch = /^fonts-/ ? "all" : "arm64"
            print "Inst", $1, "(1.2 Ubuntu:26.04/resolute-updates, Ubuntu:26.04/resolute-security [" arch "])"
        }';;
    'apt-cache show '*) shift; for p do
        if [ "$p" = "$1" ]; then printf 'Size: 1048576\nInstalled-Size: 2048\n'
        else printf 'Size: 0\nInstalled-Size: 0\n'; fi
    done;;
    'dnf '*--assumeno*|'dnf5 '*--assumeno*)
        echo Installing:
        goals "$@" | awk '{print "  "$1,"aarch64 1.2 main 12 B"}'
        if [ "$family" = dnf5 ]; then
            printf 'Transaction Summary:\nTotal size of inbound packages is 1 MiB. Need to download 1 MiB.\nAfter this operation, 2 MiB extra will be used.\n'
        else
            printf 'Transaction Summary\nTotal download size: 1 M\nInstalled size: 2 M\n'
        fi
        exit 1;;
    'apk -s -vv add '*)
        goals "$@" | awk '{print "(1/2) Installing",$1,"(1.2)"}'
        printf 'Need to download 1 MiB of packages.\nAfter this operation, 2 MiB of additional disk space will be used.\n';;
    'zypper '*'-D '*)
        echo '<install-summary download-size="1048576" space-usage-diff="2097152"><to-install>'
        goals "$@" | awk '{print "<solvable name=\"" $1 "\"/>"}'
        echo '</to-install></install-summary>';;
    'pacman -Sup '*) goals "$@" | awk '{print $1, (NR==1 ? 1048576 : 0)}';;
    'pacman -Si '*) echo 'Installed Size  : 2 MiB';;
    'apt-get -s --no-auto-remove remove '*) shift 3; for p do echo "Remv $p [1]"; done;;
    'apk -s -v del '*) shift 3; for p do echo "(1/1) Purging $p (1)"; done;;
    'pacman -R --print '*) shift 4; printf '%s\n' "$@";;
    'rpm -e --test '*) exit 0;;
    'apt-get '*remove*|'apk del '*|'rpm -e '*|'pacman -R '*)
        for p do
            [ "$p" != fontconfig ] || exit 82
            awk -v p="$p" '$0!=p' "$root/installed" > "$root/left"
            mv "$root/left" "$root/installed"
        done;;
    'apt-get '*install*|'apk add '*|'dnf '*install*|'dnf5 '*install*|'zypper '*" in "*|'pacman -Syu '*)
        [ "$family" != ubuntu ] || ! echo " $* " | grep -q ' firefox '
        for p do
            case "$p" in -*|install|in|add) continue;; esac
            echo "${p%/mozilla}" >> "$root/installed"
        done
        ln -sf /replaced "$root/init"
        if [ -f "$root/pause" ]; then touch stop; fi;;
    *update*|*makecache*|*refresh*|*' -Sy '*) :;;
    *) exit 83;;
esac
