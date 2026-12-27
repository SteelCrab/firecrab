#!/usr/bin/env bash
# QA orderly stop (public-docs/development/qa.md R8–R11): a stop keeps files the
# guest did not sync, the list of boots tells a clean shutdown from a crash, a
# VM starts without DNS, and the host's stop unit ends every VM in order.
#
# Usage: scripts/ci-qa-shutdown.sh [OCI_REFERENCE=INIT ...]
#   INIT is busybox, systemd or openrc: the init system the imported image must
#   boot with. Default: alpine:3.21=busybox
#
# R10 and R11 run on the first image only. R10 blocks DNS for the QA VM on the
# host, and R11 stops every VM and restarts the API, so both are skipped while a
# VM runs that this script did not make.
#
# An image whose alias was not installed yet is deleted again afterwards.
#
# Root commands run through sudo on Linux, directly in a root WSL shell on
# Windows, or over management VM SSH when FIRECRAB_QA_MANAGER_HOST and
# FIRECRAB_QA_MANAGER_KEY are set (macOS). There the API must be able to reach
# the registry of every image, so one on the Mac's loopback does not work.
set -euo pipefail

API=${FIRECRAB_API:-http://127.0.0.1:5523}
API=${API%/}
WAIT_FACTOR=${FIRECRAB_QA_WAIT_FACTOR:-1}
SUBNET=${FIRECRAB_QA_SHUTDOWN_SUBNET:-10.232.0.0/24}
ROUNDS=5
BB=/etc/firecrab/busybox
BOOTS=/var/lib/firecrab/boots
GUEST_DIR=/root/qa-shutdown
WRITER_PID=/run/qa-shutdown-writer.pid
DNS_TABLE=firecrab_qa_dns_$$
STOP_UNIT=firecrab-vms-stop.service

[ $# -gt 0 ] || set -- alpine:3.21=busybox
for argument in "$@"; do
    case "$argument" in
        ?*=busybox | ?*=systemd | ?*=openrc) ;;
        *)
            printf 'usage: %s [OCI_REFERENCE=busybox|systemd|openrc ...]\n' "$0" >&2
            exit 2
            ;;
    esac
done
if [ -n "${FIRECRAB_QA_MANAGER_HOST:-}" ] || [ "$(uname -s)" != Linux ]; then
    if [ -z "${FIRECRAB_QA_MANAGER_HOST:-}" ] || [ ! -r "${FIRECRAB_QA_MANAGER_KEY:-}" ]; then
        printf '%s\n' 'FIRECRAB_QA_MANAGER_HOST and a readable FIRECRAB_QA_MANAGER_KEY are needed together, and always outside Linux' >&2
        exit 2
    fi
fi

NET=
VM=
IMPORTED=
CODE=
BODY=
KEY=$(mktemp)
KNOWN_HOSTS=$(mktemp)
DNS_BLOCKED=0
VMS_STOPPED=0

pass() { printf 'PASS %s\n' "$1"; }
warning() { printf 'WARNING %s: %s\n' "$1" "$2"; }
fail() {
    printf 'FAILED %s: %s\n' "$1" "$2" >&2
    if [ -n "$VM" ]; then
        # The cleanup removes the console log together with the VM.
        curl -sS --max-time 15 "$API/api/vms/$VM/log" | python3 -c '
import json, sys
try:
    log = json.load(sys.stdin).get("consoleLog") or ""
    sys.stderr.write("Guest console tail:\n" + log[-8000:] + "\n")
except (ValueError, AttributeError):
    pass
' || true
    fi
    exit 1
}

# Runs one root shell command on the API host and prints its output.
host() {
    if [ -n "${FIRECRAB_QA_MANAGER_HOST:-}" ]; then
        local key=$FIRECRAB_QA_MANAGER_KEY
        ssh -i "$key" \
            -o BatchMode=yes \
            -o ConnectTimeout=10 \
            -o StrictHostKeyChecking=accept-new \
            -o "UserKnownHostsFile=\"$(dirname -- "$key")/known_hosts\"" \
            "root@${FIRECRAB_QA_MANAGER_HOST}" "set -e; $1" </dev/null
    elif [ "$(id -u)" -eq 0 ]; then
        sh -ec "$1" </dev/null
    else
        sudo sh -ec "$1" </dev/null
    fi
}

SSH_TRANSPORT=()
if [ -n "${FIRECRAB_QA_MANAGER_HOST:-}" ]; then
    printf -v proxy '%q ' ssh -i "$FIRECRAB_QA_MANAGER_KEY" -o BatchMode=yes \
        -o StrictHostKeyChecking=accept-new \
        -o "UserKnownHostsFile=\"$(dirname -- "$FIRECRAB_QA_MANAGER_KEY")/known_hosts\"" \
        "root@$FIRECRAB_QA_MANAGER_HOST"
    proxy+='-W %h:%p'
    SSH_TRANSPORT=(-o "ProxyCommand=$proxy")
fi
guest() {
    # An empty array counts as unset in the bash of macOS. The log level hides
    # the banner that a systemd guest sends while it boots.
    ssh ${SSH_TRANSPORT[@]+"${SSH_TRANSPORT[@]}"} -i "$KEY" -o IdentitiesOnly=yes \
        -o BatchMode=yes -o StrictHostKeyChecking=yes \
        -o "UserKnownHostsFile=$KNOWN_HOSTS" -o ConnectTimeout=5 \
        -o ServerAliveInterval=5 -o ServerAliveCountMax=3 -o LogLevel=ERROR \
        "root@$IPV4" "$1" </dev/null
}

# Sets CODE and BODY.
http() {
    local method=$1 path=$2 body=${3-} out
    out=$(mktemp)
    if [ -n "$body" ]; then
        CODE=$(curl -sS -o "$out" -w '%{http_code}' --connect-timeout 5 --max-time 300 \
            -X "$method" -H 'content-type: application/json' --data "$body" "$API$path") || CODE=000
    else
        CODE=$(curl -sS -o "$out" -w '%{http_code}' --connect-timeout 5 --max-time 300 \
            -X "$method" "$API$path") || CODE=000
    fi
    BODY=$(cat "$out")
    rm -f "$out"
}

# http, but any answer other than 2xx fails the case named first.
request() {
    local id=$1
    shift
    http "$@"
    case "$CODE" in
        2??) ;;
        *) fail "$id" "$1 $2 HTTP $CODE $BODY" ;;
    esac
}

# Prints a top-level field of BODY, or nothing when it is absent or null.
field() {
    printf '%s' "$BODY" | python3 -c '
import json, sys
value = json.load(sys.stdin).get(sys.argv[1])
print("" if value is None else str(value).lower() if isinstance(value, bool) else value)
' "$1"
}

api_ready() {
    local deadline=$((SECONDS + 60 * WAIT_FACTOR))
    while [ "$SECONDS" -lt "$deadline" ]; do
        curl -fsS --max-time 5 "$API/api/host" >/dev/null 2>&1 && return 0
        sleep 1
    done
    return 1
}

cleanup() {
    if [ "$DNS_BLOCKED" = 1 ]; then host "nft delete table inet $DNS_TABLE" || true; fi
    if [ "$VMS_STOPPED" = 1 ]; then
        host "systemctl reset-failed firecrab-api; systemctl restart firecrab-api" || true
        api_ready || true
        host "systemctl start $STOP_UNIT" || true
    fi
    if [ -n "$VM" ]; then
        curl -sS -o /dev/null --max-time 120 -X POST "$API/api/vms/$VM/stop" || true
        curl -sS -o /dev/null --max-time 30 -X DELETE "$API/api/vms/$VM" || true
    fi
    if [ -n "$IMPORTED" ]; then
        # An import that still runs would bring the image back.
        for _ in $(seq 1 30); do
            BODY=$(curl -fsS --max-time 5 "$API/api/oci/import/$IMPORTED") || break
            [ "$(field status)" = running ] || break
            sleep 2
        done
        curl -sS -o /dev/null --max-time 60 -X DELETE "$API/api/images/$IMPORTED" || true
    fi
    if [ -n "$NET" ]; then
        curl -sS -o /dev/null --max-time 15 -X DELETE "$API/api/micro-networks/$NET" || true
    fi
    rm -f "$KEY" "$KNOWN_HOSTS"
}
trap cleanup EXIT

# Sets TEMPLATE and DISK_GB for an OCI reference, importing it when needed.
install_image() {
    local id=$1 reference=$2 status=
    BODY=$(curl -fsS --max-time 60 -G "$API/api/oci/inspect" --data-urlencode "reference=$reference") \
        || fail "$id" "could not inspect the image"
    TEMPLATE=$(field alias)
    [ -n "$TEMPLATE" ] || fail "$id" "the image has no alias"
    http GET "/api/images/$TEMPLATE"
    if [ "$CODE" != 200 ] || [ "$(field installed)" != true ]; then
        request "$id" POST /api/oci/import \
            "$(python3 -c 'import json,sys; print(json.dumps({"reference": sys.argv[1]}))' "$reference")"
        IMPORTED=$TEMPLATE
        for _ in $(seq 1 240); do
            request "$id" GET "/api/oci/import/$TEMPLATE"
            status=$(field status)
            case "$status" in
                succeeded) break ;;
                failed) fail "$id" "the import failed: $(field log)" ;;
                *) sleep 5 ;;
            esac
        done
        [ "$status" = succeeded ] || fail "$id" "timed out importing the image"
        request "$id" GET "/api/images/$TEMPLATE"
    fi
    DISK_GB=$(field minDiskGb)
    # The first boot installs packages too.
    [ "${DISK_GB:-0}" -ge 2 ] || DISK_GB=2
}

# Sets VM, IPV4 and UNIT, and fetches the operator key for `guest`.
create_vm() {
    local id=$1
    request "$id" POST /api/vms \
        "{\"name\":\"qa-shutdown-$$\",\"template\":\"$TEMPLATE\",\"cpu\":1,\"ram\":${FIRECRAB_QA_RAM:-1024},\"diskGb\":$DISK_GB,\"microNetworkId\":\"$NET\"}"
    VM=$(field id)
    [ -n "$VM" ] || fail "$id" "the VM has no id"
    SIMPLE=$(printf '%s' "$VM" | tr -d -)
    UNIT="firecrab-vm-$SIMPLE.service"
    request "$id" GET "/api/vms/$VM"
    IPV4=$(field ipv4)
    [ -n "$IPV4" ] || fail "$id" "the VM has no IPv4 address"
    curl -fsS --max-time 30 -o "$KEY" "$API/api/vms/$VM/ssh-key" || fail "$id" "could not get the SSH key"
}

# Starts the VM and waits until it runs and accepts SSH. Sets the notices of
# this start: PREVIOUS_SHUTDOWN and NETWORK_WARNING.
boot() {
    local id=$1 ssh_wait=${2:-120} deadline public_key state=
    request "$id" POST "/api/vms/$VM/start"
    deadline=$((SECONDS + 240 * WAIT_FACTOR))
    while [ "$SECONDS" -lt "$deadline" ]; do
        request "$id" GET "/api/vms/$VM"
        state=$(field state)
        [ "$state" = starting ] || break
        sleep 1
    done
    [ "$state" = running ] || fail "$id" "the VM is $state after a start, expected running"
    PREVIOUS_SHUTDOWN=$(field previousShutdown)
    NETWORK_WARNING=$(field networkWarning)
    # The first start makes the host key; before it the API answers 404.
    request "$id" GET "/api/vms/$VM/ssh-host-key"
    public_key=$(field publicKey)
    [ -n "$public_key" ] || fail "$id" "the VM has no SSH host key"
    printf '%s %s\n' "$IPV4" "$public_key" > "$KNOWN_HOSTS"
    deadline=$((SECONDS + ssh_wait * WAIT_FACTOR))
    until guest true >/dev/null 2>&1; do
        [ "$SECONDS" -lt "$deadline" ] || fail "$id" "SSH did not become ready"
        sleep 1
    done
}

# Stops the VM through the API and sets LAST_STOP.
stop_vm() {
    local id=$1
    request "$id" POST "/api/vms/$VM/stop"
    [ "$(field state)" = stopped ] || fail "$id" "the VM is $(field state) after a stop, expected stopped"
    LAST_STOP=$(field lastStop)
}

# A stop in the middle of the installation would leave half-installed packages,
# and a later failure would look like a fault of the stop.
wait_for_packages() {
    local id=$1 deadline=$((SECONDS + 300 * WAIT_FACTOR))
    until guest 'test -e /etc/firecrab/base-packages.ok' >/dev/null 2>&1; do
        [ "$SECONDS" -lt "$deadline" ] \
            || fail "$id" "the first boot did not finish installing its packages; no orderly stop was tried yet, check the guest's network and package mirror"
        sleep 3
    done
}

# Prints the names of live VMs that this script did not make.
other_live_vms() {
    request "$1" GET /api/vms
    printf '%s' "$BODY" | python3 -c '
import json, sys
idle = ("created", "stopped", "error")
print(" ".join(vm["name"] for vm in json.load(sys.stdin)
               if vm["id"] != sys.argv[1] and vm["state"] not in idle))
' "$VM"
}

# R8: a program that ignores TERM keeps writing, and a file is written without
# a sync right before the stop. The file must be there after the next start.
check_orderly_stops() {
    local id=$1 round token before
    for round in $(seq 1 "$ROUNDS"); do
        guest "mkdir -p $GUEST_DIR; rm -f $WRITER_PID
            $BB setsid $BB sh -c 'trap \"\" TERM HUP; echo \$\$ > $WRITER_PID
                while :; do $BB dd if=/dev/zero of=$GUEST_DIR/noise bs=64k count=16 2>/dev/null; $BB sleep 0.05; done' \
                </dev/null >/dev/null 2>&1 &" || fail "$id" "round $round: could not start the writer"
        guest "for _ in 1 2 3 4 5; do [ -s $WRITER_PID ] && break; $BB sleep 1; done
            pid=\$(cat $WRITER_PID) && [ \"\$pid\" -gt 1 ] || exit 1
            kill -TERM \"\$pid\"; $BB sleep 1; kill -0 \"\$pid\"" \
            || fail "$id" "round $round: the writer does not run or ended on TERM"
        token="$VM-$round"
        guest "printf '%s\n' '$token' > $GUEST_DIR/round-$round" || fail "$id" "round $round: could not write the file"
        before=$SECONDS
        stop_vm "$id"
        printf '%s round %s: %s stop after %s s\n' "$id" "$round" "${LAST_STOP:-unknown}" "$((SECONDS - before))"
        [ "$LAST_STOP" = orderly ] || fail "$id" "round $round: lastStop is '$LAST_STOP', expected orderly"
        boot "$id"
        [ "$(guest "cat $GUEST_DIR/round-$round" || true)" = "$token" ] \
            || fail "$id" "round $round: the file written before the stop is lost"
    done
    pass "$id $ROUNDS orderly stops kept files that were not synced"
}

# R9: the list of boots after an orderly stop and after a crash. Whether a file
# survives the crash is not checked: it may.
check_boot_record() {
    local id=$1 last mode vmm deadline state
    last=$(guest "$BB tail -n 1 $BOOTS") || fail "$id" "could not read $BOOTS"
    printf '%s\n' "$last" | grep -Eq '^[0-9a-f-]{36} clean$' \
        || fail "$id" "the last boot is '$last', expected clean"
    mode=$(guest "$BB stat -c %a $BOOTS") || fail "$id" "could not read the mode of $BOOTS"
    [ "$mode" = 644 ] || fail "$id" "$BOOTS has mode $mode, expected 644"
    [ "$PREVIOUS_SHUTDOWN" = clean ] || fail "$id" "previousShutdown is '$PREVIOUS_SHUTDOWN', expected clean"

    # Only the one child of this VM's own shim, never a process found by name.
    vmm=$(host "shim=\$(systemctl show -p MainPID --value $UNIT); test \"\$shim\" -gt 1; pgrep -P \"\$shim\"") \
        || fail "$id" "$UNIT runs no Firecracker"
    case "$vmm" in
        '' | 0 | 1 | *[!0-9]*) fail "$id" "expected one process below the shim of $UNIT, got '$vmm'" ;;
    esac
    host "tr '\\0' ' ' < /proc/$vmm/cmdline | grep -q '/$SIMPLE/' && kill -9 $vmm" \
        || fail "$id" "process $vmm is not the Firecracker of $VM"
    deadline=$((SECONDS + 30 * WAIT_FACTOR))
    while :; do
        request "$id" GET "/api/vms/$VM"
        state=$(field state)
        [ "$state" = running ] || break
        [ "$SECONDS" -lt "$deadline" ] || break
        sleep 1
    done
    [ "$state" = error ] || fail "$id" "the VM is $state after a crash, expected error"

    boot "$id"
    last=$(guest "$BB tail -n 1 $BOOTS") || fail "$id" "could not read $BOOTS after the crash"
    printf '%s\n' "$last" | grep -Eq '^[0-9a-f-]{36} unclean$' \
        || fail "$id" "the last boot is '$last' after a crash, expected unclean"
    [ "$PREVIOUS_SHUTDOWN" = unclean ] || fail "$id" "previousShutdown is '$PREVIOUS_SHUTDOWN', expected unclean"
    pass "$id the list of boots shows the orderly stop as clean and the crash as unclean"
}

# R10: without DNS the VM still runs, accepts SSH and says what is wrong.
check_offline_start() {
    local id=$1 others
    others=$(other_live_vms "$id") || fail "$id" "could not list the VMs"
    if [ -n "$others" ]; then
        warning "$id" "skipped, other VMs run on this host: $others"
        return
    fi
    stop_vm "$id"
    DNS_BLOCKED=1
    host "nft add table inet $DNS_TABLE
        nft add chain inet $DNS_TABLE block '{ type filter hook prerouting priority -300; policy accept; }'
        nft add rule inet $DNS_TABLE block ip saddr $IPV4 udp dport 53 drop
        nft add rule inet $DNS_TABLE block ip saddr $IPV4 tcp dport 53 drop" || fail "$id" "could not block DNS"
    boot "$id"
    [ "$NETWORK_WARNING" = dnsUnreachable ] \
        || fail "$id" "networkWarning is '$NETWORK_WARNING' without DNS, expected dnsUnreachable"
    host "nft delete table inet $DNS_TABLE" || fail "$id" "could not allow DNS again"
    DNS_BLOCKED=0
    stop_vm "$id"
    boot "$id"
    [ -z "$NETWORK_WARNING" ] || fail "$id" "networkWarning is '$NETWORK_WARNING' with DNS, expected none"
    pass "$id a start without DNS reached running and SSH with a warning; the next one has none"
}

# R11: what systemd does at a host shutdown, without the shutdown.
check_host_stop() {
    local id=$1 others code
    [ "$(host "systemctl is-active $STOP_UNIT" || true)" = active ] \
        || fail "$id" "$STOP_UNIT is not active; run install.sh"
    others=$(other_live_vms "$id") || fail "$id" "could not list the VMs"
    if [ -n "$others" ]; then
        warning "$id" "skipped, other VMs run on this host: $others"
        return
    fi
    VMS_STOPPED=1
    host "systemctl stop $STOP_UNIT" || fail "$id" "could not stop $STOP_UNIT"
    request "$id" GET "/api/vms/$VM"
    [ "$(field state)" = stopped ] || fail "$id" "the VM is $(field state) after the host stop, expected stopped"
    [ "$(field lastStop)" = orderly ] || fail "$id" "lastStop is '$(field lastStop)', expected orderly"
    http POST "/api/vms/$VM/start"
    [ "$CODE" = 503 ] || fail "$id" "a start during the host stop got HTTP $CODE, expected 503"
    code=$(printf '%s' "$BODY" | python3 -c 'import json,sys; print(json.load(sys.stdin)["error"]["code"])') \
        || fail "$id" "the refused start has no error code"
    [ "$code" = host_stopping ] || fail "$id" "the refused start says '$code', expected host_stopping"
    host "systemctl reset-failed firecrab-api; systemctl restart firecrab-api" || fail "$id" "could not restart the API"
    api_ready || fail "$id" "the API did not come back"
    host "systemctl start $STOP_UNIT" || fail "$id" "could not start $STOP_UNIT again"
    VMS_STOPPED=0
    boot "$id"
    pass "$id the host stop ended the VM in order and refused a start until the API restarted"
}

check_image() {
    local reference=$1 init=$2 first=$3 found
    printf 'Orderly stop: image=%s init=%s api=%s\n' "$reference" "$init" "$API"
    install_image "R8/$reference" "$reference"
    create_vm "R8/$reference"
    # An image without an SSH server installs one on its first boot.
    boot "R8/$reference" 300
    # Without this check a systemd case could pass on BusyBox.
    found=$(guest 'cat /etc/firecrab/init-system') || fail "R8/$reference" "could not read the init system"
    [ "$found" = "$init" ] || fail "R8/$reference" "the guest boots with '$found', expected $init"
    wait_for_packages "R8/$reference"
    # This image brings its own sshd with PAM and its own sudo, unlike the images
    # of the guest boot check.
    if [ "$init" = systemd ]; then
        FIRECRAB_API=$API python3 "$(dirname -- "${BASH_SOURCE[0]}")/ci-qa-shell.py" "$VM" "$IPV4" \
            || fail "SH/$reference" "the scripts of firecrab shell do not work on this guest"
    fi

    check_orderly_stops "R8/$reference"
    check_boot_record "R9/$reference"
    if [ "$first" = 1 ]; then
        check_offline_start "R10/$reference"
        check_host_stop "R11/$reference"
    fi

    stop_vm "X5/$reference"
    request "X5/$reference" DELETE "/api/vms/$VM"
    VM=
    if [ -n "$IMPORTED" ]; then
        request "X5/$reference" DELETE "/api/images/$IMPORTED"
        IMPORTED=
    fi
}

request R8 POST /api/micro-networks \
    "{\"name\":\"qa-shutdown-$$\",\"subnetCidr\":\"$SUBNET\",\"internetEnabled\":true}"
NET=$(field id)
[ -n "$NET" ] || fail R8 "the network has no id"

first=1
for argument in "$@"; do
    check_image "${argument%=*}" "${argument##*=}" "$first"
    first=0
done

request X5 DELETE "/api/micro-networks/$NET"
NET=
pass "X5 removed the VMs, images and network of this run"
