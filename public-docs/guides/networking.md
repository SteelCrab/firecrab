# Networking

A MicroNetwork provides an IPv4 subnet, bridge, DHCP, NAT, and firewall policy.
IPv6 is optional. Each sandbox starts with one network and can have up to four.

## Create

```sh
curl -fsS -X POST http://127.0.0.1:5523/api/micro-networks \
  -H 'Content-Type: application/json' \
  -d '{"name":"lab","subnetCidr":"172.31.0.0/24","internetEnabled":true}'
```

You can send just `{"name":"lab"}`. Firecrab chooses the first available /24
in `172.30.0.0/16`. It skips existing networks, host addresses and host routes.
When you specify a CIDR, use a private range that does not overlap host routes or another network.
The first usable address is the gateway.
Pass the returned UUID as VM `microNetworkId`.

## Address lifecycle

Each card keeps its IPv4 address and MAC across stops, crashes and API restarts.
Its runtime TAP and firewall policy are removed when inactive.
Later starts reuse the reserved lease unless an orphaned host VM still holds it or the operator changes the VM's MicroNetwork.
Removing a card or deleting its VM frees the address immediately. The next allocation uses the lowest free address.

## Change a VM's network

Stop the sandbox before you edit its networks. Read `GET /api/vms/VM_ID`
and check `networks`, `maxNetworks` and `networkLock`. A managed sandbox
must be changed through its owner. Wait for any running workspace setup to finish.

Send the whole list in the order you want to see. Replace each example ID
with a different network UUID. Keep every network that should stay attached.

```sh
curl -fsS -X PUT http://127.0.0.1:5523/api/vms/VM_ID/networks \
  -H 'Content-Type: application/json' \
  -d '{"networks":[
    {"networkId":"LAB_ID","internet":true},
    {"networkId":"BACKEND_ID","ipv4":"10.10.0.20","internet":false}
  ]}'
```

Omit `ipv4` to keep the address on an existing network or request a free
address on a new network. Omit `securityGroupId` to keep the group on the
same network. Set it to `null` to detach the group before moving the card.
To remove a network, leave it out of the next list. Keep at least one.

The first card whose own switch and network both allow internet access becomes
`eth0`. If none qualify, the first listed card becomes `eth0`. Firecrab
checks again on each start. The address and MAC stay with each retained
network. The display order stays the same.

Only `eth0` gets DHCP, a DNS name, a default route and port forwarding.
SSH uses its address. Additional cards use static addresses. Use those addresses
to reach peers on the same network. If you change or remove an address, first
update any Pipe route or Quick Tunnel that uses it. Check the response for
`warnings` about security group rules that still mention the released address.

For a VM with one network, `PUT /api/vms/{id}` also accepts `microNetworkId`
or `ipv4` with the resource settings. Use the list endpoint for multiple cards.
An older service omits `networks`. Reduce the list to one before downgrading.
Version 0.5.2 only starts the primary card.

DHCP synchronization follows the commit.
If it fails, `503` states that the change was saved. Read the VM to confirm its network.
Starting the VM retries synchronization.

## Internet policy

The network must allow internet access with `internetEnabled`. The card must also have `internet` set to `true`. The VM field `egressPolicy` reflects the primary card.
An isolated VM keeps DHCP and gateway DNS.
Use [security groups](security-groups.md) to restrict connections within an IPv4-only MicroNetwork.

```sh
curl -fsS -X PATCH http://127.0.0.1:5523/api/micro-networks/NETWORK_ID \
  -H 'Content-Type: application/json' \
  -d '{"internetEnabled":false}'
```

`uplink` selects the host interface used for NAT.
Omit it or use null on create to select the default-route interface.
PATCH with a name pins the interface; PATCH with `""` resets it to automatic selection.
`GET /api/network` lists eligible interfaces.
Different networks can use different uplinks without extra routing tables.

The helper allows DHCP, DNS, and forwarding on each bridge in the enforcing host firewall.
It supports UFW, firewalld's trusted zone, iptables/ip6tables, and supported nftables host chains.
A later host drop rule can still block traffic; inspect the active firewall when diagnosis requires it.

### Start without internet

A VM that a user or a stack created also starts when it cannot resolve DNS names,
if the guest already has OpenSSH (`/usr/sbin/sshd`).
It reaches `running`, accepts SSH, and shows the warning **No internet**.
The check runs once per start: restore the connection, then stop and start the VM to clear the warning.
An image without OpenSSH downloads it on its first boot and fails to start without DNS.
VMs of databases, services, queues, pools, and other Firecrab features, and VMs on networks with private DNS,
still fail to start without DNS.

The host itself still needs a default route. A Linux or WSL host without one cannot start VMs.

### Custom host firewall policies (IPv4)

An independent nftables base chain with a default-drop policy can reject
traffic even when another chain has accepted it. Inspect all enforcing host
input chains, not just the Firecrab table.

If your custom policy blocks an isolated MicroNetwork, identify its bridge,
subnet, and gateway from the network details and host interface state.
Review the following narrowly scoped host-input allowances:

- DHCP: UDP source port 68 to destination port 67, arriving on that bridge
  from the guest subnet or the initial unspecified address (0.0.0.0),
  destined for the gateway or limited broadcast (255.255.255.255).
- Private DNS: TCP and UDP destination port 53, arriving on that bridge
  from the guest subnet and destined for that network's gateway.

Adapt the rules to the host's existing firewall management and ordering.
Do not add broad interface trust, enable forwarding or internet access,
expose DNS on public interfaces, or edit Firecrab-owned rules manually.
These are IPv4 requirements; review IPv6 separately if enabled.

To diagnose, inspect the complete active ruleset with
`sudo nft list ruleset`, check counters on the relevant input chains,
and confirm that the resolver is serving the intended bridge.
Observe the DHCP DISCOVER/OFFER/REQUEST/ACK exchange and then check
guest-side address configuration, gateway reachability, and private DNS.
A DHCP ACK observed on the host does not prove guest network readiness.

## IPv6

Choose IPv6 when creating the network.
IPv4 remains required.

| Create fields | Result |
| --- | --- |
| No IPv6 fields | IPv4-only |
| `ipv6AddressMode` only | Generated unique-local `/64` |
| `ipv6Cidr` only | Selected `/64` with SLAAC |
| Both fields | Selected `/64` with SLAAC or DHCPv6 |

```sh
curl -fsS -X POST http://127.0.0.1:5523/api/micro-networks \
  -H 'Content-Type: application/json' \
  -d '{"name":"lab-v6","subnetCidr":"172.28.0.0/24","ipv6AddressMode":"slaac"}'
```

Unique-local prefixes use NAT66; global prefixes use direct routing and need an ISP-routed `/64`.
`2001:db8::/32` is documentation space and cannot provide public connectivity.
The response reports `ipv6Egress: nat66` or `direct`.

SLAAC derives an EUI-64 address from the VM MAC.
DHCPv6 uses a reserved address per VM.
Both store the address before startup and pin it in firewall policy.
Guests disable temporary addresses and use `addr_gen_mode=0`.
IPv4-only networks return null IPv6 fields.
Network internet policy applies to both families.

## Inspect

```sh
curl -fsS http://127.0.0.1:5523/api/micro-networks
curl -fsS http://127.0.0.1:5523/api/micro-networks/NETWORK_ID
ip -br link show type bridge
ip -br addr
sudo nft list table inet firecrab
```

Details include address use, bridge state, NAT, policy, and member VMs.
Bridge names start with `mnb`; VM TAPs start with `fct`.
The helper uses dnsmasq for DHCP and nftables for NAT, isolation, and anti-spoofing.
VMs on the same network can use their leased IPv4 addresses over its bridge.
Traffic between different MicroNetworks is blocked in both families.

## Delete and recover

Delete a network with `DELETE /api/micro-networks/{id}`.
Attached VMs, leases, or security groups return `409`; delete those resources first.

SQLite is the desired-state source.
Services recreate runtime networking after restart.
Do not edit Firecrab-owned nftables state manually; reconciliation can replace it.
See [network recovery retry](operations.md#retry-vm-network-recovery) for a running VM with failed networking.

## Related

- [API network fields](../reference/api.md#micronetwork)
- [Architecture](../reference/architecture.md)
- [Troubleshooting](troubleshooting.md)
