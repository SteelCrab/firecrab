#!/usr/bin/env bash
# QA V8: operator key, host-key fingerprint, live check=match, ssh login,
# file transfer, and a login as an ordinary user.
# Usage: scripts/ci-qa-ssh.sh <vm-id> [ipv4]
# Optional FIRECRAB_QA_SSH_KEY: keep the PEM at that path (caller deletes it).
set -euo pipefail

API=${FIRECRAB_API:-http://127.0.0.1:5523}
API=${API%/}
VM_ID=${1:?vm id required}
IPV4=${2-}

pass() { printf 'PASS %s\n' "$1"; }
warning() { printf 'WARNING %s\n' "$1"; }
fail() {
    printf 'FAILED %s: %s\n' "$1" "$2" >&2
    if [ -n "${BODY:-}" ]; then
        printf '%s\n' "$BODY" >&2
    fi
    exit 1
}

CODE=
BODY=
OWN_KEY=0
KEY=${FIRECRAB_QA_SSH_KEY-}
KNOWN_HOSTS=${FIRECRAB_QA_KNOWN_HOSTS-}
# Hosts with slow guest first boots (a nested lab) scale every guest wait.
WAIT_FACTOR=${FIRECRAB_QA_WAIT_FACTOR:-1}
OWN_KNOWN_HOSTS=0
HOST_PUBLIC_KEY=
SSH_TRANSPORT=()
TRANSFER_DIR=
GUEST_USER=

cleanup() {
    if [ -n "$GUEST_USER" ]; then
        remove_guest_user >/dev/null 2>&1 || true
    fi
    if [ -n "$TRANSFER_DIR" ]; then
        rm -rf "$TRANSFER_DIR"
    fi
    if [ "$OWN_KEY" = 1 ] && [ -n "${KEY:-}" ]; then
        rm -f "$KEY"
    fi
    if [ "$OWN_KNOWN_HOSTS" = 1 ] && [ -n "${KNOWN_HOSTS:-}" ]; then
        rm -f "$KNOWN_HOSTS"
    fi
}
trap cleanup EXIT

http() {
    local method path out
    method=$1
    path=$2
    out=$(mktemp)
    CODE=$(curl -sS -o "$out" -w '%{http_code}' --connect-timeout 5 --max-time 45 \
        -X "$method" \
        -H "Origin: ${API}" \
        "${API}${path}") || CODE=000
    BODY=$(cat "$out")
    rm -f "$out"
}

json_get() {
    local expr=$1
    printf '%s' "$BODY" | python3 -c "import json,sys; d=json.load(sys.stdin); print($expr)"
}

configure_guest_transport() {
    local manager_host=${FIRECRAB_QA_MANAGER_HOST:-}
    local manager_key=${FIRECRAB_QA_MANAGER_KEY:-}
    local manager_known_hosts proxy
    local -a proxy_command

    if [ "$(uname -s)" = Linux ]; then
        return
    fi
    if [ -z "$manager_host" ] || [ -z "$manager_key" ]; then
        if [ "${FIRECRAB_QA_REQUIRE_LIVE_GUEST:-0}" = 1 ]; then
            fail V8d "management VM SSH proxy is required for live guest login"
        fi
        return
    fi
    [ -r "$manager_key" ] || fail V8d "management VM SSH key is not readable: ${manager_key}"
    manager_known_hosts="$(dirname -- "$manager_key")/known_hosts"
    proxy_command=(
        /usr/bin/ssh -i "$manager_key"
        -o BatchMode=yes
        -o ConnectTimeout=5
        -o StrictHostKeyChecking=accept-new
        -o "UserKnownHostsFile=$manager_known_hosts"
        "root@$manager_host"
    )
    printf -v proxy '%q ' "${proxy_command[@]}"
    proxy+='-W %h:%p'
    SSH_TRANSPORT=(-o "ProxyCommand=$proxy")
}

# Runs ssh, scp or sftp ($1) with this VM's key and host key.
guest_client() {
    local client=$1
    shift
    # An empty array counts as unset in the bash of macOS.
    "$client" ${SSH_TRANSPORT[@]+"${SSH_TRANSPORT[@]}"} -i "$KEY" \
        -o StrictHostKeyChecking=yes \
        -o UserKnownHostsFile="$KNOWN_HOSTS" \
        -o IdentitiesOnly=yes \
        -o ConnectTimeout=5 \
        -o BatchMode=yes \
        "$@"
}

guest_ssh() {
    guest_client ssh "root@${IPV4}" "$@"
}

# V8e: scp as it comes, without -O, needs the sftp subsystem too.
check_file_transfer() {
    local name remote
    TRANSFER_DIR=$(mktemp -d)
    for name in scp sftp; do
        head -c 100000 /dev/urandom > "$TRANSFER_DIR/$name"
        remote="/tmp/firecrab-qa-$name-$$"
        case "$name" in
            scp)
                guest_client scp -q "$TRANSFER_DIR/$name" "root@${IPV4}:$remote" \
                    || fail V8e "scp could not send a file"
                ;;
            sftp)
                printf 'put %s %s\n' "$TRANSFER_DIR/$name" "$remote" \
                    | guest_client sftp -q -b - "root@${IPV4}" >/dev/null \
                    || fail V8e "sftp could not send a file"
                ;;
        esac
        guest_ssh "cat $remote; rm -f $remote" > "$TRANSFER_DIR/$name.back" \
            || fail V8e "could not read the file that $name sent"
        cmp -s "$TRANSFER_DIR/$name" "$TRANSFER_DIR/$name.back" \
            || fail V8e "the file that $name sent arrived changed"
    done
    rm -rf "$TRANSFER_DIR"
    TRANSFER_DIR=
    pass "V8e scp and sftp"
}

# The user's session can outlive its ssh client for a moment, and userdel
# refuses while it does.
remove_guest_user() {
    guest_ssh "for _ in 1 2 3 4 5; do
        userdel -r $GUEST_USER 2>/dev/null || deluser --remove-home $GUEST_USER 2>/dev/null
        grep -q '^$GUEST_USER:' /etc/passwd || exit 0
        sleep 1
    done
    exit 1"
}

# V8f: a user without a password logs in with the operator key, resolves names
# from /etc/passwd and uses shared memory.
check_ordinary_user() {
    local name="fcqa$$" uid
    guest_ssh "! grep -q '^$name:' /etc/passwd" || fail V8f "the guest already has a user $name"
    GUEST_USER=$name
    # sshd refuses a locked account ("!"), which is what both tools create.
    guest_ssh "if command -v useradd >/dev/null 2>&1; then useradd -m $name; else adduser -D $name; fi
        bb=/etc/firecrab/busybox; [ -x \$bb ] || bb=
        \$bb sed -i 's/^$name:[^:]*:/$name:*:/' /etc/shadow
        grep -q '^$name:\*:' /etc/shadow" >/dev/null || fail V8f "could not create an ordinary user"
    uid=$(guest_client ssh "$name@${IPV4}" "grep -q '^root:' /etc/passwd \
        && echo qa > /dev/shm/$name && grep -q qa /dev/shm/$name && rm /dev/shm/$name && id -u") \
        || fail V8f "$name cannot log in, read /etc/passwd or write to /dev/shm"
    case "$uid" in
        '' | 0 | *[!0-9]*) fail V8f "$name has user ID '$uid', expected an ordinary one" ;;
    esac
    remove_guest_user || fail V8f "could not remove $name again"
    GUEST_USER=
    pass "V8f ssh ${name}@${IPV4} uid=${uid}"
}

if [ -z "$KEY" ]; then
    KEY=$(mktemp)
    chmod 600 "$KEY"
    OWN_KEY=1
fi

curl -sS --connect-timeout 5 --max-time 30 -o "$KEY" "${API}/api/vms/${VM_ID}/ssh-key" \
    || fail V8a "GET /ssh-key failed"
grep -q 'BEGIN OPENSSH PRIVATE KEY\|BEGIN.*PRIVATE KEY' "$KEY" \
    || fail V8a "ssh-key is not a PEM"
pass V8a

http GET "/api/vms/${VM_ID}/ssh-host-key"
[ "$CODE" = 200 ] || fail V8b "GET /ssh-host-key HTTP ${CODE}"
fp=$(json_get 'd.get("fingerprint") or ""')
[ -n "$fp" ] || fail V8b "missing fingerprint"
HOST_PUBLIC_KEY=$(json_get 'd.get("publicKey") or ""')
[ -n "$HOST_PUBLIC_KEY" ] || fail V8b "missing publicKey"
pass "V8b ${fp}"

check_ok=0
status=
for _ in $(seq 1 $((40 * WAIT_FACTOR))); do
    http GET "/api/vms/${VM_ID}/ssh-host-key/check"
    if [ "$CODE" = 200 ]; then
        status=$(json_get 'd.get("status") or ""')
        printf 'ssh-host-key/check status=%s\n' "$status"
        if [ "$status" = match ]; then
            check_ok=1
            break
        fi
    fi
    # The boot worker is finished when both markers are present. Waiting for
    # another SSH probe cannot recover a missing daemon until the next boot.
    check_body=$BODY
    check_code=$CODE
    http GET "/api/vms/${VM_ID}/log"
    if [ "$CODE" = 200 ] && printf '%s' "$BODY" | python3 -c '
import json, sys
log = json.load(sys.stdin).get("consoleLog") or ""
if "FIRECRAB_PACKAGES_FAILED" not in log or "FIRECRAB_SSHD skipped: no /usr/sbin/sshd" not in log:
    sys.exit(1)
# The caller removes its VM on exit; retain the failure before cleanup.
print("Guest console (last 80 lines, at most 16000 characters):", file=sys.stderr)
print("\n".join(log.splitlines()[-80:])[-16000:], file=sys.stderr)
'; then
        # Do not print the API's ssh-key response on this failure path.
        BODY=
        fail V8c "guest package installation failed and sshd is missing; inspect the guest console"
    fi
    BODY=$check_body
    CODE=$check_code
    sleep 3
done
[ "$check_ok" = 1 ] || fail V8c "GET /ssh-host-key/check expected match got ${status:-HTTP ${CODE}}"
pass V8c

if [ -z "$IPV4" ]; then
    http GET "/api/vms/${VM_ID}"
    [ "$CODE" = 200 ] || fail V8d "GET vm HTTP ${CODE}"
    IPV4=$(json_get 'd.get("ipv4") or ""')
fi
[ -n "$IPV4" ] || fail V8d "no ipv4 for ssh"

if [ -z "$KNOWN_HOSTS" ]; then
    KNOWN_HOSTS=$(mktemp)
    chmod 600 "$KNOWN_HOSTS"
    OWN_KNOWN_HOSTS=1
fi
printf '%s %s\n' "$IPV4" "$HOST_PUBLIC_KEY" > "$KNOWN_HOSTS"

configure_guest_transport
if [ "$(uname -s)" = Linux ] || [ ${#SSH_TRANSPORT[@]} -gt 0 ]; then
    ssh_ok=0
    for _ in $(seq 1 $((30 * WAIT_FACTOR))); do
        if guest_ssh true >/dev/null 2>&1; then
            ssh_ok=1
            break
        fi
        sleep 3
    done
    [ "$ssh_ok" = 1 ] || fail V8d "ssh root@${IPV4} never became ready"
    uname_out=$(guest_ssh uname -s)
    [ -n "$uname_out" ] || fail V8d "ssh uname empty"
    pass "V8d ssh root@${IPV4} ${uname_out}"
    check_file_transfer
    check_ordinary_user
else
    warning "V8d V8e V8f skip live ssh on $(uname -s)"
fi
