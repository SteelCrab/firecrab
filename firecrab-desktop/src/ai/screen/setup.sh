screen_step() {
    if [ -f stop ]; then
        printf '%s\n' stopped > phase
        return 1
    fi
    printf '%s\n' "$1" > next && mv next phase
}

# Stop only between transactions. Interrupting dpkg can strand half-installed packages.
manager() {
    firecrab_init_check || return 1
    (umask 022; "$@")
    manager_rc=$?
    firecrab_init_check || return 1
    return "$manager_rc"
}

snapshot() {
    installed_names > names && [ -s names ] &&
        LC_ALL=C sort -u names > "$1"
}

source_directory() {
    mkdir sources || return 1
    for file in /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
        [ -f "$file" ] && [ "$file" != "$source_file" ] || continue
        ln -s "$file" sources/ || return 1
    done
}

# The preview uses an isolated source list. Only authenticated Mozilla releases qualify.
mozilla() {
    rm -rf sources certificates || return 1
    rm -f mozilla.asc mozilla.gpg signing ca.pem ca-certificates_*.deb || return 1
    if mozilla_owner; then
        source_directory || return 1
        opts="-o Dir::Etc::sourceparts=$PWD/sources"
        manager apt-get $opts -o APT::Update::Error-Mode=any update
        return $?
    fi
    trust=
    if [ ! -s /etc/ssl/certs/ca-certificates.crt ]; then
        manager apt-get download ca-certificates || return 1
        dpkg-deb -x ./ca-certificates_*.deb certificates || return 1
        cat certificates/usr/share/ca-certificates/mozilla/*.crt > ca.pem || return 1
        trust="-o Acquire::https::CaInfo=$PWD/ca.pem"
    fi
    manager /usr/lib/apt/apt-helper $trust download-file \
        https://packages.mozilla.org/apt/repo-signing-key.gpg "$PWD/mozilla.asc" || return 1
    awk '/^$/{data=1;next} /^=|^-----END/{exit} data{print}' mozilla.asc |
        base64 -d > mozilla.gpg || return 1
    [ -s mozilla.gpg ] || return 1
    source_directory || return 1
    cat > sources/firecrab-browser.sources <<EOF
Types: deb
URIs: https://packages.mozilla.org/apt
Suites: mozilla
Components: main
Signed-By:
EOF
    awk '{if (!$0) print " ."; else print " " $0}' mozilla.asc >> sources/firecrab-browser.sources || return 1
    opts="$trust -o Dir::Etc::sourceparts=$PWD/sources"
    manager apt-get $opts -o APT::Update::Error-Mode=any update || return 1
    gpgv --quiet --keyring "$PWD/mozilla.gpg" --status-fd=1 /var/lib/apt/lists/packages.mozilla.org_apt_dists_mozilla_InRelease > signing || return 1
    awk -v f="$fingerprint" '$2=="VALIDSIG" && ($3==f || $NF==f){ok=1} END{exit !ok}' signing
}

refresh_lists() {
    opts=
    case "$family" in
        apt|ubuntu)
            if [ "$family" = ubuntu ] && mozilla_owner; then mozilla; return $?; fi
            manager apt-get -o APT::Update::Error-Mode=any update || return 1
            if [ "$family" = ubuntu ]; then mozilla || return 1; fi;;
        dnf|dnf5) manager "$family" --refresh makecache;;
        apk) manager apk update;;
        pacman)
            db="$root/pacman/preview"
            mkdir -p "$db" || return 1
            [ -L "$db/local" ] || ln -s /var/lib/pacman/local "$db/local" || return 1
            manager pacman -Sy --dbpath "$db";;
        zypper) manager zypper -n refresh;;
    esac
}

amounts() {
    awk '
    function bytes(s,    n,unit,u) {
        sub(/^[^0-9]*/, "", s)
        n=s+0
        sub(/^[0-9.]+[[:space:]]*/, "", s)
        split(s,u," ")
        unit=toupper(substr(u[1],1,1))
        if (unit=="B") return n
        if (unit=="K") return n*1024
        if (unit=="M") return n*1048576
        if (unit=="G") return n*1073741824
        failed=1
    }
    /^Total size:/ {have=1}
    /Total download size:|Need to download / {
        sub(/^.*(Total download size:|Need to download )/,"")
        download=bytes($0); have=1
    }
    /^Installed size:|^After this operation, / {
        disk=bytes($0); space=1
    }
    END {if(failed || !have || !space) exit 1; printf "%.0f %.0f\n",download,disk}' "$1"
}

apt_changes() {
    downgrade=
    awk '/^Inst / && $3 ~ /^\[/ {gsub(/[\[\]]/,"",$3); sub(/^\(/,"",$4); print $2,$3,$4}' plan > changes || return 1
    while read -r name current next; do
        if dpkg --compare-versions "$current" gt "$next"; then
            [ "$family" = ubuntu ] && [ "${name%%:*}" = firefox ] && [ -z "$downgrade" ] || return 1
            case "$current" in *snap*) downgrade=--allow-downgrades;; *) return 1;; esac
        else
            [ "$?" = 1 ] || return 1
        fi
    done < changes
    # APT also reports the total, even if an installed version was not printed.
    awk -v allowed="${downgrade:+1}" '
        /[0-9]+ downgraded/ {for (i=2;i<=NF;i++) if($i~/^downgraded/ && $(i-1)+0!=allowed+0) exit 1}
    ' plan
}

simulate() {
    case "$family" in
        apt|ubuntu)
            manager apt-get $opts -s --no-install-recommends install "$@" $(firecrab_apt_session "$@") > plan || return 1
            apt_changes || return 1
            awk '/^Inst (systemd-sysv|dbus-user-session|libpam-systemd)(:| )|^Remv / {exit 1}
                 /^Inst / {for(i=3;i<=NF;i++) if(substr($i,1,1)=="(") {print $2 "=" substr($i,2); break}}' plan > versions || return 1
            [ -s versions ] || return 1
            manager apt-cache $opts show $(cat versions) > sizes || return 1
            awk -v n="$(wc -l < versions)" '
                /^Size: /{load+=$2; a++}
                /^Installed-Size: /{disk+=$2*1024; b++}
                END{if(n!=a || a!=b) exit 1; printf "%.0f %.0f\n",load,disk}' sizes;;
        dnf|dnf5)
            manager "$family" --cacheonly --assumeno --setopt=install_weak_deps=False install "$@" > plan 2>&1 || [ "$?" = 1 ] || return 1
            grep -q 'Transaction Summary' plan && ! grep -Eq '^(Removing|Replacing|Skipping)' plan && amounts plan;;
        apk)
            manager apk -s -vv add "$@" > plan 2>&1 && ! grep -q 'Purging ' plan && amounts plan;;
        zypper)
            manager zypper -n --no-refresh -x in --no-recommends -D "$@" > plan || return 1
            awk -v RS='>' '/<install-summary / {
                n=split($0,f,"\"")
                for(i=1;i<n;i++){
                    if(f[i]~/download-size=$/) d=f[i+1]
                    if(f[i]~/space-usage-diff=$/) s=f[i+1]
                }
            } /<to-remove$/{bad=1}
            END {if (bad || d!~/^[0-9]+$/ || s!~/^[0-9]+$/) exit 1; print d,s}' plan;;
        pacman)
            manager pacman -Sup --needed --print-format '%n %s' --dbpath "$db" "$@" > plan || return 1
            [ -s plan ] || return 1
            manager pacman -Si --dbpath "$db" $(awk '{print $1}' plan) > sizes || return 1
            awk '/^Installed Size/ {size=$4; if ($5=="KiB") size*=1024; else if ($5=="MiB") size*=1048576; else if ($5=="GiB") size*=1073741824; else if ($5!="B") exit 1; disk+=size; n++}
                END{if(!n) exit 1; printf "%.0f\n",disk}' sizes > bytes || return 1
            awk -v disk="$(cat bytes)" 'NF!=2||$2!~/^[0-9]+$/ {exit 1} {d+=$2} END{printf "%.0f %s\n",d,disk}' plan;;
    esac
}

# The Apps ledger owns the timestamps. Keep only matching receipts for this screen.
screen_ledger() {
    old="$root/apps.json"
    [ -s "$old" ] || old=/dev/null
    [ "$(wc -c < "$old")" -lt 1048576 ] || return 1
    awk -v stamp="$stamp" -v add="$1" -v gone="$2" '
@ledger@
' "$old" > screen.json && [ "$(wc -c < screen.json)" -lt 1048576 ]
}

plan_names() {
    case "$family" in
        apt|ubuntu) awk -F '[:=]' '{print $1}' versions;;
        apk) awk '$2=="Installing" || $2=="Upgrading" {print $3}' plan;;
        dnf|dnf5)
            awk '/^Transaction Summary/{exit}
                 /^(Installing|Upgrading|Downgrading|Reinstalling)/{table=1; next}
                 table && /^ +[A-Za-z0-9]/ && $0!~/: *$/ {print $1}' plan;;
        zypper)
            awk -v RS='>' -F '"' '/<to-(install|upgrade|downgrade)( |$)/{table=1}
                /<\/to-/{table=0}
                table && /<solvable /{for(i=1;i<NF;i++) if($i~/ name=$/) print $(i+1)}' plan;;
        pacman)
            : > pairs || return 1
            awk 'FILENAME==ARGV[1] {seen[$1]=1;next}
                 FILENAME==ARGV[2] && /^Name +:/ {name=$3;next}
                 FILENAME==ARGV[2] && /^Replaces +:/ {
                    for(i=3;i<=NF;i++) {
                        sub(/[<>=].*/,"",$i)
                        if ($i!=name && $i in seen) print name,$i >> "pairs"
                    }
                 }
                 FILENAME==ARGV[3] {print $1}' before sizes plan || return 1
            awk '{print "gone",$2}' pairs | sort -u > replacements;;
    esac
}

safe_init() {
    case "$family" in
        apt|ubuntu) return 0;;
        dnf|dnf5|zypper) owners=$(rpm -qf --qf '%{NAME}\n' /sbin/init /usr/sbin/init 2>/dev/null |
            awk '/^[A-Za-z0-9][A-Za-z0-9+._-]*$/');;
        pacman) owners=$(pacman -Qqo /sbin/init /usr/sbin/init 2>/dev/null || :);;
        apk) owners=$(apk info --who-owns /sbin/init /usr/sbin/init 2>/dev/null |
            awk '/ owned by / {sub(/-[0-9][^-]*-r[0-9]+$/, "", $NF); print $NF}');;
        *) return 1;;
    esac
    for owner in $owners systemd-sysvcompat systemd-sysvinit openrc-init; do
        if grep -Fxq -- "$owner" planned; then return 1; fi
        if [ "$family" = pacman ] && awk -v owner="$owner" '
            /^Replaces +:/ { for(i=3;i<=NF;i++){sub(/[<>=].*/,"",$i); if($i==owner) found=1} }
            END { exit !found }' sizes; then return 1; fi
    done
    return 0
}

# Keep only planned names that were absent before the transaction. A new job
# can finish the receipt after a power loss, even if the old job is gone.
save_plan() {
    boot=$(cat /proc/sys/kernel/random/boot_id) && since=$(date +%s) || return 1
    comm -13 before planned > additions || return 1
    # A replacement belongs to the owner of the old package.
    if [ -s pairs ]; then
        awk 'FILENAME==ARGV[1] {skip[$1]=1;next} !($1 in skip)' pairs additions > own &&
            mv own additions || return 1
    fi
    printf 'boot %s %s\n' "$boot" "$since" > pending &&
        cat additions >> pending && mv pending "$root/screen.pending" || return 1
    sync "$root/screen.pending" "$root" 2>/dev/null || sync
}

installed_before_boot() {
    case "$family" in
        apt|ubuntu)
            if [ -f "/var/lib/dpkg/info/$1.list" ]; then
                installed=$(stat -c %Y "/var/lib/dpkg/info/$1.list") || return 1
            else
                installed=$(stat -c %Y /var/lib/dpkg/info/"$1":*.list 2>/dev/null) || return 1
            fi;;
        dnf|dnf5|zypper) installed=$(rpm -q --qf '%{INSTALLTIME}\n' "$1") || return 1;;
        *) return 1;;
    esac
    case "$installed:$since:$started" in *[!0-9:]*|:*|*::*) return 1;; esac
    [ "$installed" -ge "$since" ] && [ "$installed" -lt "$started" ]
}

record_new() {
    [ -f "$root/screen.pending" ] || return 0
    snapshot after || return 1
    # Older receipts have no boot ID and cannot prove who installed a package.
    if ! read -r tag saved since < "$root/screen.pending" || [ "$tag" != boot ] || [ -z "$since" ]; then
        unlink "$root/screen.pending"
        return $?
    fi
    boot=$(cat /proc/sys/kernel/random/boot_id) || return 1
    if [ "$boot" != "$saved" ]; then
        started=$(awk '$1=="btime" {print $2}' /proc/stat) || return 1
    fi
    tail -n +2 "$root/screen.pending" > claims || return 1
    comm -12 claims after > added || return 1
    stamp=$(date +%s)
    while read -r package; do
        case "$package" in ''|[!A-Za-z0-9]*|*[!A-Za-z0-9+._:-]*) return 1;; esac
        if [ "$boot" != "$saved" ] && ! installed_before_boot "$package"; then continue; fi
        screen_ledger "$package" '' && mv screen.json "$root/apps.json" || return 1
        printf '%s %s\n' "$package" "$stamp" >> "$root/screen.owned" || return 1
    done < added
    mv after before || return 1
    sync "$root/apps.json" "$root/screen.owned" "$root" 2>/dev/null || sync || return 1
    if [ "${1:-}" = repair ]; then
        head -n 1 "$root/screen.pending" > pending && comm -23 claims before >> pending &&
            mv pending "$root/screen.pending"
    else
        rm -f "$root/screen.pending"
    fi
}

install_group() {
    [ "$#" -gt 0 ] || return 0
    save_plan || return 1
    case "$family" in
        apt|ubuntu)
            allow=
            case " $* " in *" firefox/mozilla "*) allow=${downgrade:-};; esac
            manager apt_run $opts $allow --no-install-recommends install "$@" $(firecrab_apt_session "$@");;
        apk) manager apk add "$@";;
        dnf|dnf5) manager "$family" -y --setopt=install_weak_deps=False install "$@";;
        zypper) manager zypper -n --no-refresh in --no-recommends "$@";;
        pacman) manager pacman -Syu --needed --noconfirm "$@";;
    esac
    install_rc=$?
    record_new && [ "$install_rc" = 0 ]
}

# Return one for a dependency conflict and two for an inconclusive simulation.
removal_plan() {
    printf '%s\n' "$@" | sort -u > requested || return 2
    case "$family" in
        apt|ubuntu)
            manager apt-get -s --no-auto-remove remove "$@" > removal || return 2
            awk '/^Inst |essential packages/ {exit 1} /^Remv /{print $2}' removal > actual.remove || return 1;;
        dnf|dnf5|zypper)
            if manager rpm -e --test "$@" > removal 2>&1; then return 0; fi
            grep -Eiq 'failed dependencies|is needed by' removal && return 1
            cat removal >&2
            return 2;;
        pacman)
            if ! manager pacman -R --print --print-format '%n' "$@" > actual.remove 2> removal; then
                grep -Eiq 'dependenc|required by' removal && return 1
                cat removal >&2
                return 2
            fi;;
    esac
    sort -u actual.remove > sorted.remove || return 2
    cmp -s requested sorted.remove
}

# apk also purges orphan dependencies. Only request roots and check the entire purge.
apk_removable() {
    awk -F '[@=<>~]' '{print $1}' /etc/apk/world > roots && sort -u roots > world || return 1
    comm -12 targets world > candidates || return 1
    : > accepted || return 1
    apk_roots=
    while read -r pkg; do
        manager apk -s -v del $apk_roots "$pkg" </dev/null > removal 2>&1 || return 1
        awk '$2=="Purging" {print $3}' removal > purged && sort -u purged > proposed || return 1
        [ -s proposed ] || continue
        comm -23 proposed targets > outside || return 1
        [ ! -s outside ] || continue
        apk_roots="$apk_roots $pkg"
        mv proposed accepted || return 1
    done < candidates
    comm -23 targets accepted > remaining && mv accepted targets
}

# Try all receipts first. If another app uses some of them, grow a set that
# the manager can remove together, including dependencies of selected apps.
removable() {
    [ -s targets ] || return 0
    if [ "$family" = apk ]; then apk_removable; return $?; fi
    if removal_plan $(cat targets); then return 0; else [ "$?" = 1 ] || return 1; fi
    selected=
    cp targets remaining || return 1
    while :; do
        : > retained || return 1
        changed=no
        while read -r pkg; do
            if removal_plan $selected "$pkg" </dev/null; then
                selected="$selected $pkg"
                changed=yes
            else
                [ "$?" = 1 ] || return 1
                echo "$pkg" >> retained || return 1
            fi
        done < remaining
        [ "$changed" = yes ] || break
        mv retained remaining || return 1
    done
    comm -23 targets remaining > accepted && mv accepted targets
}

remove_group() {
    case "$family" in
        apt|ubuntu) manager apt_run --no-auto-remove remove "$@";;
        apk) manager apk del $apk_roots;;
        dnf|dnf5|zypper) manager rpm -e "$@";;
        pacman) manager pacman -R --noconfirm "$@";;
    esac
}

clear_screen_settings() {
    home=/var/lib/fc-screen
    [ -d "$home" ] && account_ready || return 0
    device=$(stat -c %d "$home") || return 1
    for dir in "$home/.cache" "$home/.config"; do
        [ -d "$dir" ] && [ ! -L "$dir" ] || continue
        [ "$(stat -c %u:%d "$dir")" = "$uid:$device" ] || continue
        # A bind mount can have the same device number as its parent.
        awk -v home="$home" -v dir="$dir" '
            $5==home || $5==dir || index($5,dir "/")==1 {mounted=1}
            END {exit mounted || !NR}' /proc/self/mountinfo || continue
        find "$dir" -xdev \( -type l -o ! -user "$uid" \) -print > unsafe.paths || return 1
        [ ! -s unsafe.paths ] || continue
        find "$dir" -xdev -depth -user "$uid" ! -type l -delete || return 1
    done
}

retire_screen() {
    if [ -x "$bin" ] && "$bin" retire >/dev/null 2>&1; then return 0; fi
    # Older helpers have no retire command. A stale socket has no listener.
    sock=/run/fc-screen/sock
    [ -e "$sock" ] || return 0
    if awk -v sock="$sock" '$8==sock && $4=="00010000" {live=1}
        END {exit live || !NR}' /proc/net/unix; then return 0; fi
    if "$bin" check 2>/dev/null | grep -Eq '"holder": *"(agent|nobody)"'; then
        echo "in-use agent" > outcome
    else
        echo "in-use screen" > outcome
    fi
    return 1
}

screen_remove() {
    screen_step removing || return 1
    bin=/usr/local/lib/firecrab/fc-screen
    [ ! -L "$bin" ] || return 1
    if [ -e "$bin" ]; then
        [ ! -L /usr/local/lib/firecrab ] && [ "$(stat -c %u /usr/local/lib/firecrab)" = 0 ] || return 1
        exec 8</usr/local/lib/firecrab
        flock -n 8 || { echo "in-use screen" > outcome; return 0; }
        [ -f "$bin" ] && [ ! -L "$bin" ] && [ "$(stat -c %u "$bin")" = 0 ] || return 1
        case "$(stat -c %a /usr/local/lib/firecrab)" in *[2367]?|*[2367]|'') return 1;; esac
        case "$(stat -c %a "$bin")" in *[2367]?|*[2367]|'') return 1;; esac
        retire_screen || return 0
        if [ -d /run/fc-screen ]; then
            exec 9</run/fc-screen
            flock -w 3 9 || { echo "in-use screen" > outcome; return 0; }
        fi
        for exe in /proc/[0-9]*/exe; do
            if [ "$exe" -ef "$bin" ]; then
                holder=screen
                args=$(dirname "$exe")/cmdline
                if [ -r "$args" ] && [ "$(tr '\000' '\n' < "$args" | sed -n '2p')" = mcp ]; then holder=agent; fi
                echo "in-use $holder" > outcome
                return 0
            fi
        done
    fi
    : > remaining || return 1
    if [ -s "$root/screen.owned" ] && [ -s "$root/apps.json" ]; then
        snapshot before || return 1
        tr '{},' '\n' < "$root/apps.json" > entries
        awk 'FILENAME==ARGV[1]{seen[$1]=1;next}
             FILENAME==ARGV[2]{ledger[$0]=1;next}
             NF==2 && $1~/^[a-zA-Z0-9][a-zA-Z0-9+._:-]*$/ && $2~/^[0-9]+$/ &&
             ($1 in seen) && (("\"" $1 "\":" $2) in ledger) {print $1}' \
            before entries "$root/screen.owned" | sort -u > targets
        removable || return 1
        if [ -s targets ]; then
            stamp=0
            gone=$(tr '\n' ' ' < targets)
            screen_ledger '' "$gone" || return 1
            remove_group $gone || return 1
            mv screen.json "$root/apps.json" || return 1
        fi
    fi
    kept=$(awk 'END {print NR}' remaining) || return 1
    if [ "$kept" -gt 0 ]; then
        awk 'NR==FNR {keep[$1]=1;next} $1 in keep' remaining "$root/screen.owned" > owned &&
            mv owned "$root/screen.owned" || return 1
    elif [ -f "$root/screen.owned" ]; then
        unlink "$root/screen.owned" || return 1
    fi
    if [ "$family" = ubuntu ] && ! grep -Fxq firefox remaining; then unpin_firefox || return 1; fi
    clear_screen_settings || return 1
    if [ -e "$bin" ]; then unlink "$bin" || return 1; fi
    sync "$root/apps.json" "$root" /usr/local/lib/firecrab 2>/dev/null || sync || return 1
    echo "removed $kept" > outcome
}

publish() {
    tmp=$(mktemp "$2.XXXXXX") || return 1
    cat "$1" > "$tmp" && chmod 644 "$tmp" && mv "$tmp" "$2" || return 1
    sync "$2" "$(dirname "$2")" 2>/dev/null || sync
}

source_matches() {
    firefox_source | cmp -s - "$source_file" && return 0
    grep -Eiq '^Enabled:[[:space:]]*no[[:space:]]*$' "$source_file" || return 1
    grep -Eiv '^Enabled:[[:space:]]*no[[:space:]]*$' "$source_file" > enabled || return 1
    firefox_source | cmp -s - enabled
}

changed_file() {
    for file in "$source_file" "$key_file" "$pin"; do
        if [ -L "$file" ]; then echo "$file"; return; fi
        [ -e "$file" ] || continue
        if [ -f "$file" ]; then
            case "$file" in
                "$source_file") source_matches && continue;;
                "$key_file")
                    [ -f "$root/screen.mozilla" ] &&
                        sha256sum < "$key_file" | cmp -s - "$root/screen.mozilla" && continue;;
                "$pin")
                    firefox_rule | cmp -s - "$pin" && continue
                    firefox_pin | cmp -s - "$pin" && continue
                    snap_rule | cmp -s - "$pin" && continue;;
            esac
        fi
        echo "$file"
        return
    done
    return 0
}

pin_firefox() {
    pin_ready && return 0
    [ ! -L "$pin" ] && [ ! -L "$key_file" ] && [ ! -L "$source_file" ] || return 1
    if mozilla_owner; then
        if [ -f "$source_file" ] && source_matches; then unlink "$source_file" || return 1; fi
        unpin_firefox || return 1
        [ ! -e "$pin" ] || return 1
        firefox_pin > pin.new && publish pin.new "$pin"
        return $?
    fi
    firefox_source > source.new && firefox_rule > pin.new || return 1
    if [ -e "$pin" ]; then
        cmp -s pin.new "$pin" || firefox_pin | cmp -s - "$pin" || snap_rule | cmp -s - "$pin" || return 1
    fi
    [ ! -e "$source_file" ] || source_matches || return 1
    [ ! -e "$key_file" ] || cmp -s mozilla.gpg "$key_file" || return 1
    [ -s mozilla.gpg ] || return 1
    (umask 022; mkdir -p /etc/apt/keyrings /etc/apt/sources.list.d) || return 1
    sha256sum < mozilla.gpg > "$root/screen.mozilla" || return 1
    publish mozilla.gpg "$key_file" && publish pin.new "$pin" && publish source.new "$source_file"
}

unpin_firefox() {
    if [ ! -L "$source_file" ] && [ -f "$source_file" ] && firefox_source | cmp -s - "$source_file"; then
        unlink "$source_file" || return 1
    fi
    if [ ! -L "$key_file" ] && [ -f "$key_file" ] && [ -f "$root/screen.mozilla" ] &&
        sha256sum < "$key_file" | cmp -s - "$root/screen.mozilla"; then
        unlink "$key_file" || return 1
    fi
    if [ ! -L "$pin" ] && [ -f "$pin" ] &&
        { firefox_rule | cmp -s - "$pin" || firefox_pin | cmp -s - "$pin" || snap_rule | cmp -s - "$pin"; }; then
        unlink "$pin" || return 1
    fi
    if [ -f "$root/screen.mozilla" ]; then unlink "$root/screen.mozilla" || return 1; fi
}

make_account() {
    account_ready && return 0
    [ ! -L /var/lib/fc-screen ] || return 1
    if ! id fc-screen >/dev/null 2>&1; then
        [ ! -e /var/lib/fc-screen ] || return 1
        if [ "$family" = apk ]; then
            (umask 022; adduser -S -D -H -h /var/lib/fc-screen -s /bin/false -G nogroup fc-screen) || return 1
        else
            (umask 022; useradd -r -U -M -d /var/lib/fc-screen -s /bin/false fc-screen) || return 1
        fi
    fi
    screen_account || return 1
    [ -d /var/lib/fc-screen ] || mkdir -m 700 /var/lib/fc-screen || return 1
    chmod 700 /var/lib/fc-screen && chown fc-screen /var/lib/fc-screen && account_ready
}

screen_job() {
    family=$1
    language=$2
    operation=$3
    approved=$4
    screen_step check || return 1
    case "$family" in
        apt|ubuntu)
            audit=$(dpkg --audit) || return 1
            if [ -n "$audit" ]; then
                record_new repair || return 1
                echo repair > outcome
                return 0
            fi;;
    esac
    record_new || return 1
    if [ "$operation" = remove ]; then screen_remove; return "$?"; fi
    if [ "$family" = ubuntu ]; then
        changed=$(changed_file) || return 1
        if [ -n "$changed" ]; then echo "changed $changed" > outcome; return 0; fi
    fi
    snapshot before || return 1
    inventory_names=$(cat before)
    screen_status > outcome || return 1
    [ "$(cat outcome)" = packages ] || return 0
    load=0
    disk=0
    : > versions && : > planned && : > replacements || return 1
    repo=
    if [ "$family" = ubuntu ] && ! mozilla_owner && ! pin_ready; then repo=" mozilla"; fi
    if [ -n "$programs$fonts" ]; then
        screen_step lists || return 1
        refresh_lists || return 1
        screen_step check || return 1
        if ! simulate $programs $fonts > cost; then
            echo unsupported > outcome
            return 0
        fi
        read -r load disk < cost || return 1
        plan_names > names && [ -s names ] && sort -u names > planned || return 1
        if ! safe_init; then echo "unsupported init" > outcome; return 0; fi
    fi
    if [ -n "$repo" ] && [ -z "$programs$fonts" ]; then
        screen_step lists && refresh_lists || return 1
    fi
    case "$load:$disk" in *[!0-9:]*|:*|*:) return 1;; esac
    free=$(df -Pk /usr | awk 'END {printf "%.0f",$4*1024}')
    printf 'items %s %s %s\n' "$free" "$load" "$disk" > details && cat planned replacements >> details || return 1
    [ "$free" -ge "$((disk+500000000))" ] || { echo "disk $disk $free" > outcome; return 0; }
    versions_hash=none
    if [ -s versions ]; then versions_hash=$(sha256sum versions | cut -d ' ' -f1)
    elif [ -s planned ]; then versions_hash=$(cat planned replacements | sha256sum | cut -d ' ' -f1); fi
    proof=$(printf '%s\n' "$family" "$language" "$programs" "$fonts" "$load" "$disk" "$versions_hash" "$repo" | sha256sum | cut -d ' ' -f1)
    if [ "$operation" != install ] || [ "$approved" != "$proof" ]; then
        echo "packages $load $disk $tight $proof$repo" > outcome
        return 0
    fi
    screen_step packages || return 1
    if install_screen; then return 0; fi
    if [ "$family" = ubuntu ] && ! firefox_installed; then
        unpin_firefox || return 1
    fi
    return 1
}

firefox_installed() {
    grep -q '^firefox ' "$root/screen.owned" 2>/dev/null && return 0
    # Replacing Ubuntu's snap does not add a new package name to the ledger.
    manager dpkg-query -W -f='${db:Status-Status} ${Version}\n' firefox 2>/dev/null |
        awk '$1=="installed" && NF==2 && $2!~/snap/ {found=1} END {exit !found}'
}

install_screen() {
    if [ "$family" = ubuntu ]; then pin_firefox || return 1; fi
    if [ "$family" = pacman ] && [ -n "$programs$fonts" ]; then
        # Arch requires one complete upgrade with the transaction.
        install_group $programs $fonts || return 1
        screen_step fonts || return 1
        fc-cache || return 1
    else
        install_group $programs || return 1
        screen_step fonts || return 1
        install_group $fonts || return 1
    fi
    screen_step start || return 1
    make_account || return 1
    sync /var/lib/fc-screen /var/lib /etc/passwd /etc 2>/dev/null || sync || return 1
    echo "ready $tight" > outcome
}
