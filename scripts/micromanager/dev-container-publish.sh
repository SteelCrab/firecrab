#!/bin/bash
set -Eeuo pipefail

# Keep the API's loopback-only security policy. Docker publishes this relay on
# the container's private interface, and only 127.0.0.1 on the client host.
# The address of a Firecrab bridge in this container is never that interface.
address=$(ip -4 -o address show scope global \
  | awk '!found && $2 != "fcbr0" && $2 !~ /^mnb/ { sub(/\/.*/, "", $4); print $4; found = 1 }')
[[ "$address" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]] \
  || { echo '[FAIL] private Docker interface has no IPv4 address' >&2; exit 1; }

# Only the other side of the container's own network may use the relay: a
# packet that comes in from a Firecrab bridge (a VM in this container) never
# reaches it. The table is this relay's own; `add`, `delete` and the new
# table make every start leave exactly one copy.
table=firecrab_dev_publish
if ! nft -f - <<EOF
add table inet $table
delete table inet $table
table inet $table {
	chain input {
		type filter hook input priority filter; policy accept;
		iifname "fcbr0" ip daddr $address tcp dport 5523 drop
		iifname "mnb*" ip daddr $address tcp dport 5523 drop
	}
}
EOF
then
  echo "[FAIL] nft could not add the relay rules (table inet $table); the relay does not start" >&2
  exit 1
fi
exec socat "TCP4-LISTEN:5523,bind=$address,reuseaddr,fork" TCP4:127.0.0.1:5523
