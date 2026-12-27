screen_packages() {
    case "$1" in
        apt|ubuntu)
            programs='dbus-x11 sway fontconfig xkb-data'
            if [ "$1" = ubuntu ]; then
                programs="$programs ca-certificates firefox/mozilla"
            else
                programs="$programs firefox-esr"
            fi
            fonts='fonts-dejavu-core fonts-noto-color-emoji'
            case "$2" in
                ko) fonts="$fonts fonts-nanum";;
                ja|zh-*) fonts="$fonts fonts-noto-cjk";;
                ar|hi|th) fonts="$fonts fonts-noto-core";;
            esac;;
        dnf|dnf5|zypper)
            if [ "$1" = zypper ]; then
                programs='sway dbus-1-daemon MozillaFirefox fontconfig xkeyboard-config'
                fonts='dejavu-fonts google-noto-coloremoji-fonts'
                korean=nanum-fonts
            else
                programs='sway dbus-daemon firefox fontconfig xkeyboard-config'
                fonts='dejavu-sans-fonts google-noto-color-emoji-fonts'
                korean=naver-nanum-gothic-fonts
            fi
            case "$2" in
                ko) fonts="$fonts $korean";;
                ja|zh-*) fonts="$fonts google-noto-sans-cjk-fonts";;
                ar) fonts="$fonts google-noto-sans-arabic-fonts";;
                hi) fonts="$fonts google-noto-sans-devanagari-fonts";;
                th) fonts="$fonts google-noto-sans-thai-fonts";;
            esac;;
        apk)
            programs='sway dbus firefox fontconfig xkeyboard-config'
            fonts='font-dejavu font-noto-emoji'
            case "$2" in
                ko|ja|zh-*) fonts="$fonts font-noto-cjk";;
                ar) fonts="$fonts font-noto-arabic";;
                hi) fonts="$fonts font-noto-devanagari";;
                th) fonts="$fonts font-noto-thai";;
            esac;;
        pacman)
            programs='sway dbus firefox fontconfig xkeyboard-config'
            fonts='ttf-dejavu noto-fonts-emoji'
            case "$2" in
                ko|ja|zh-*) fonts="$fonts noto-fonts-cjk";;
                ar|hi|th) fonts="$fonts noto-fonts";;
            esac;;
        *) return 1;;
    esac
}

installed_names() {
    case "$family" in
        apt|ubuntu)
            inventory=$(manager dpkg-query -W -f='${db:Status-Status}\t${Package}\n') || return 1
            printf '%s\n' "$inventory" | awk '$1=="installed" {print $2}';;
        dnf|dnf5|zypper) manager rpm -qa --qf '%{NAME}\n';;
        pacman) manager pacman -Qq;;
        apk) manager apk info;;
    esac
}

pin=/etc/apt/preferences.d/firecrab-screen

source_file=/etc/apt/sources.list.d/firecrab-browser.sources
key_file=/etc/apt/keyrings/firecrab-screen.gpg
fingerprint=35BAA0B33E9EB396F59CA838C0BA5CE6DC6315A3

snap_rule() {
    printf '%s\n' 'Package: firefox' 'Pin: version /.*snap.*/' 'Pin-Priority: -1'
}

firefox_pin() {
    snap_rule
    printf '\n%s\n%s\n%s\n' 'Package: firefox' 'Pin: origin packages.mozilla.org' 'Pin-Priority: 1000'
}

firefox_rule() {
    firefox_pin
    printf '\n%s\n%s\n%s\n' 'Package: *' 'Pin: origin packages.mozilla.org' 'Pin-Priority: -1'
}

firefox_source() {
    printf '%s\n' 'Types: deb' 'URIs: https://packages.mozilla.org/apt' 'Suites: mozilla' 'Components: main' \
        "Signed-By: $key_file $fingerprint"
}

mozilla_owner() {
    for source in /etc/apt/sources.list /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
        [ -f "$source" ] && [ "$source" != "$source_file" ] || continue
        case "$source" in
            *.sources)
                awk 'BEGIN {RS=""; FS="\n"}
                    { enabled=1; uri=0; found=0
                      for(i=1;i<=NF;i++) {
                          line=tolower($i)
                          sub(/#.*/, "", line)
                          if(line~/^enabled:[ \t]*no[ \t]*$/) enabled=0
                          if(line~/^[^ \t]/) uri=(line~/^uris:/)
                          sub(/^uris:/, "", line)
                          if(uri && line~/(^|[ \t])https?:\/\/packages\.mozilla\.org(\/|[ \t]|$)/) found=1
                      }
                      if(enabled && found) ok=1
                    } END {exit !ok}' "$source" && return 0;;
            *)
                grep -Eiq '^[[:space:]]*deb[[:space:]]+(\[[^]]*\][[:space:]]+)?https?://packages\.mozilla\.org(/|[[:space:]]|$)' "$source" && return 0;;
        esac
    done
    return 1
}

pin_ready() {
    if mozilla_owner; then
        [ ! -e "$source_file" ] && [ ! -e "$key_file" ] &&
            [ ! -L "$pin" ] && [ -f "$pin" ] && firefox_pin | cmp -s - "$pin"
        return $?
    fi
    [ ! -L "$key_file" ] && [ -s "$key_file" ] &&
        [ ! -L "$source_file" ] && [ -f "$source_file" ] && firefox_source | cmp -s - "$source_file" &&
        [ ! -L "$pin" ] && [ -f "$pin" ] && firefox_rule | cmp -s - "$pin"
}

missing() {
    for pkg in "$@"; do
        if ! printf '%s\n' "$inventory_names" | grep -Fxq "${pkg%/mozilla}"; then
            echo "$pkg"
        elif [ "$pkg" = firefox/mozilla ]; then
            case "$(manager dpkg-query -W -f='${Version}' firefox)" in *snap*) echo "$pkg";; esac
        fi
    done
}

screen_account() {
    uid=$(id -u fc-screen 2>/dev/null) && [ "$uid" -gt 0 ] &&
        awk -F: -v home=/var/lib/fc-screen -v uid="$uid" '$1=="fc-screen" && $3==uid && $4>0 && $6==home &&
            $7~/\/(false|nologin)$/ {ok=1} END{exit !ok}' /etc/passwd
}

account_ready() {
    screen_account &&
        [ ! -L /var/lib/fc-screen ] && [ -d /var/lib/fc-screen ] &&
        [ "$(stat -c %u:%a /var/lib/fc-screen)" = "$uid:700" ]
}

screen_status() {
    memory=$(awk '$1=="MemAvailable:" {print $2}' /proc/meminfo)
    [ "$memory" -ge 1048576 ] || { echo memory; return 0; }
    tight=0
    [ "$memory" -ge 2097152 ] || tight=1
    screen_packages "$family" "$language" || return 1
    programs=$(missing $programs)
    fonts=$(missing $fonts)
    if [ -z "$programs$fonts" ] && account_ready && { [ "$family" != ubuntu ] || pin_ready; }; then
        echo "ready $tight"
    else
        echo packages
    fi
}

screen_probe() {
    family=$1
    language=$2
    inventory_names=$(installed_names) && [ -n "$inventory_names" ] || return 1
    if [ "$family" = apt ] || [ "$family" = ubuntu ]; then
        audit=$(dpkg --audit) || return 1
        if [ -n "$audit" ]; then echo repair; return 0; fi
    fi
    status=$(screen_status) || return 1
    if [ "$status" = packages ] && [ "$family" = apt ]; then
        screen_status >/dev/null || return 1
        if [ -n "$programs$fonts" ] && cached_size $programs $fonts 2>/dev/null; then return 0; fi
    fi
    echo "$status"
}

# A simulation must neither rebuild APT caches nor take the package lock.
cached_size() {
    options='-o Debug::NoLocking=true -o Dir::Cache::pkgcache= -o Dir::Cache::srcpkgcache='
    preview=$(apt-get $options -s --no-install-recommends install "$@") || return 1
    packages=$(printf '%s\n' "$preview" | awk '/^Inst / {print $2}')
    [ -n "$packages" ] || return 1
    sizes=$(apt-cache $options --no-all-versions show $packages) || return 1
    printf '%s\n' "$sizes" | awk -v n="$(printf '%s\n' "$packages" | wc -l)" '
        /^Size: /{load+=$2; a++}
        /^Installed-Size: /{disk+=$2*1024; b++}
        END {if(!n || n!=a || a!=b) exit 1; printf "cached %.0f %.0f\n",load,disk}'
}
