# Operations

An installed host runs two systemd services.
The API manages VMs and the helper manages host networking.

## Services

| Service | Job |
| --- | --- |
| `firecrab-api` | HTTP, WebSocket, SQLite, and Firecracker |
| `firecrab-helper` | Bridge, TAP, DHCP, NAT, and firewall |

The helper should start before the API.

An explicitly configured [Pipe](pipe.md) also runs `firecrab-ingress.service` (Nginx) and optionally `firecrab-tunnel.service` (cloudflared).
These units keep running across API/helper restarts.
Stopping the host or management VM interrupts traffic.

## Status and logs

```sh
systemctl status firecrab-helper firecrab-api
journalctl -u firecrab-api -f
journalctl -u firecrab-helper -f
```

Run the host doctor after a failure.

```sh
firecrab doctor
```

## API configuration

Installed settings live in `/etc/firecrab/api.env`.
Restart the API after changing them.

```sh
systemctl restart firecrab-api
```

| Variable | Default | Job |
| --- | --- | --- |
| `FIRECRAB_BIND_ADDR` | `127.0.0.1:5523` | HTTP listen address |
| `FIRECRAB_ALLOWED_ORIGINS` | Development origin | Browser origin list |
| `FIRECRAB_IMAGE_ROOT` | Installed image path | Kernels and rootfs files |
| `FIRECRAB_IMAGE_BASE_URL` | Public MicroRegistry | Image package base URL; `none` disables remote installs |
| `FIRECRAB_OCI_MAX_BLOB_BYTES` | 16 GiB | Maximum compressed size of one downloaded OCI config or layer blob |
| `FIRECRAB_OCI_MAX_UNCOMPRESSED_LAYER_BYTES` | 64 GiB | Maximum decoded size of one OCI layer tar stream |
| `FIRECRAB_OCI_MAX_ROOTFS_BYTES` | 32 GiB | Maximum size of one OCI-imported ext4 image |
| `FIRECRAB_OCI_FASTFETCH_PATH` | (unset) | Host path of a fastfetch binary to copy into glibc guests |
| `FIRECRAB_OCI_KERNEL_PATH` | (unset) | Host path of an architecture-compatible OCI kernel, copied and hashed before use |
| `FIRECRAB_KERNEL_BASE_URL` | `https://registry.firecrab.dev` | Prebuilt kernel registry; `none` disables kernel downloads |
| `FIRECRAB_STATIC_ROOT` | Installed dashboard | Static UI path |
| `FIRECRAB_STORAGE_ROOTS` | `default=data` | Fixed storage roots |
| `FIRECRAB_NET_HELPER_SOCK` | `/run/firecrab/net-helper.sock` | Helper socket |

Do not expose an unprotected listener to another network.

## Network helper

The helper socket is protected by file permissions and peer UID checks.
The helper derives interface names from UUIDs.

| Variable | Default | Job |
| --- | --- | --- |
| `FIRECRAB_NET_HELPER_SOCK` | `/run/firecrab/net-helper.sock` | Socket path |
| `FIRECRAB_NET_HELPER_ALLOWED_UID` | Helper UID | Extra API peer UID |
| `FIRECRAB_BRIDGE_MTU` | Uplink MTU | Bridge MTU |

The API and helper must use the same socket path.

### Optional IPv4 DHCP lease retirement

On a Linux systemd host, dnsmasq may retain a deleted VM's active lease until
expiry, preventing immediate reuse. The existing DHCPRELEASE path remains
best-effort and is the default. An experimental opt-in path uses dnsmasq's
D-Bus control interface to retire unassigned IPv4 leases and verify removal.

Before enabling it, verify dnsmasq has D-Bus support and the installed version
provides the DeleteDhcpLease method (validated with dnsmasq 2.92). The host
must have a running system bus and busctl. Use a planned maintenance window;
drain workloads where possible and preserve the existing runtime lease files.
Do not enable this on untested platforms or delete a live guest's lease.

The installer stages the matching policy at
`/usr/local/share/firecrab/firecrab-dhcp-control.conf` (adjust for PREFIX).
It does not activate the policy or feature. For an existing installation
updated only with the binary updater, use the policy from the matching verified
release bundle or source checkout.

On a host using the usual D-Bus policy directory:

```sh
sudo install -o root -g root -m 0644 \
  /usr/local/share/firecrab/firecrab-dhcp-control.conf \
  /etc/dbus-1/system.d/firecrab-dhcp-control.conf
sudo busctl --system call org.freedesktop.DBus /org/freedesktop/DBus \
  org.freedesktop.DBus ReloadConfig
```

Create a dedicated helper drop-in using
`sudo systemctl edit firecrab-helper`:

```ini
[Service]
Environment=FIRECRAB_DHCP_DBUS=1
RuntimeDirectoryPreserve=restart
```

Apply with `sudo systemctl daemon-reload` and restart only the helper during
the maintenance window. Inspect helper logs and the resolver bus names after
the next network reconciliation. Only root may own or call the dedicated
private and legacy resolver names. The helper does not delete a lease by
address when that address is already reserved for a different MAC; it falls
back to DHCPRELEASE for the previous client. A failure of that fallback is
logged and does not fail reconciliation, so a VM start is not blocked.
On the opt-in path that fallback is limited to the time remaining in the
pool's retirement budget. If `dhcp_release` is still running when the budget
runs out, the helper kills it, logs a warning, and retries that retirement
on the next reconciliation without failing VM start.
Other retirement failures are logged after reservations are written, retried
on the next reconciliation, and do not fail VM start. A failure in one pool
does not skip the other pool. If `dnsmasq --version` has no D-Bus support or
lists `no-DBus`, or the system bus policy does not allow the resolver name,
the helper omits `enable-dbus` and keeps DHCPRELEASE, so a running DHCP/DNS
daemon is not replaced by one that exits immediately. The ownership check
reads `/etc/dbus-1/system.conf`, or `/usr/share/dbus-1/system.conf` when the
`/etc` file is absent, and the `<include>` and `<includedir>` entries in
that file, in the order dbus-daemon loads them. Within one class a later
rule wins, including a deny in `/etc/dbus-1/system-local.conf`. Classes apply
as `context="default"`, then `user`/`group`, then `context="mandatory"`. If
that configuration is missing, unreadable, or not valid, `enable-dbus` is
left out. If a D-Bus-enabled
resolver exits during startup, the helper restores the non-D-Bus configuration
and starts the resolver without D-Bus so DHCP and DNS keep working. Before
`DeleteDhcpLease` it waits for a replaced daemon to exit and confirms the
new process owns the bus name; otherwise it uses DHCPRELEASE. Lease-file
reads have to agree twice in a row, so a rewrite in progress is not treated
as a successful retirement. Do not edit active lease files.

To roll back, disable only `FIRECRAB_DHCP_DBUS` and restart the helper.
Keep `RuntimeDirectoryPreserve=restart` in the drop-in. The packaged unit
sets `RuntimeDirectory=firecrab` without preservation, so removing that
setting makes systemd delete `/run/firecrab`, including the DHCP lease
files, when the helper stops. Leave the drop-in as:

```ini
[Service]
RuntimeDirectoryPreserve=restart
```

Reload systemd and restart the helper, then run `POST /api/network/reconcile`
before removing the policy or reloading the bus. Restarting the helper stops
its dnsmasq children, and the helper does not start dnsmasq on startup, so
live VMs have no DNS or DHCP until that reconcile runs. After the
D-Bus-enabled resolver has stopped, remove the policy installed above and
reload the bus configuration.
Remove any remaining operator-installed policy and drop-in when uninstalling;
the installer does not manage those active files.


## Backup

Stop workload VMs, then the API, before an offline backup.
Back up SQLite, every storage root, images, and configuration together.
See [Storage backup](storage.md#backup-and-retention).

## Upgrade

Update in place from the latest GitHub Release.

```sh
firecrab update --check
sudo firecrab update --apply
```

`--check` is read-only and needs no privilege.
It is also the default when no flag is given.
`--apply` needs root or the `firecrab` service account, because the binary swap goes through the network helper's socket.
`--apply` prints a line for each stage (check, download, verify, apply, restart) with a gauge and the overall percent; off a terminal it prints one plain line per stage.
The dashboard's bottom-left indicator runs the same two steps: its dialog lists what the release changes, then shows a gauge, the percent, and the stage until the API is back on the new version.

The apply replaces binaries and the dashboard, then restarts both services.
The helper accepts only the install layout derived from its service units.
For a non-default `PREFIX`, rerun `install.sh` once so both units record it.
It does **not** update the systemd unit files.
A release whose notes say a unit changed needs `install.sh` re-run once.

```sh
curl -fsSL https://github.com/SteelCrab/firecrab/releases/latest/download/install.sh | bash
```

`install.sh` also remains the way to install local builds, with `--bin-dir`.
Both paths preserve VM data and `api.env`.

Check both services and run the doctor after an upgrade.

## Uninstall

`./install.sh --uninstall` and `firecrab service uninstall` do the same on a Linux host, in this order:

1. Stop every running MicroVM unit (`firecrab-vm-*`).
2. Stop/remove services and tear down Firecrab-owned bridges, TAPs, firewall, and NAT state.
3. Remove binaries, kernel extraction scripts, dashboard, licenses, and the library directory.
4. Restore recorded KVM ACL and forwarding changes from `/etc/firecrab/host-baseline.env`.

Forwarding remains enabled while another bridge or container network needs it.

Firecracker and the `firecrab` account/group remain, including `kvm` membership.
Without `--purge`, configuration and data also remain.
A host installed before the record existed has none to restore, so it keeps the ACL and forwarding as they are until a reboot.
The checks are [UN1–UN7](../development/testing.md#uninstall).

## Retry VM network recovery

The API unit permits startup while the helper runtime directory is absent;
existing installations must rerun `install.sh` once to apply this unit change.
A surviving VM can report `networkFailed` after API startup. Inspect its
`reconciliation.detail` and helper logs, repair the reported host/helper problem,
then retry without restarting the VM:

```sh
curl -fsS -X POST http://127.0.0.1:5523/api/network/reconcile
curl -fsS http://127.0.0.1:5523/api/vms
```

The retry returns `204` on success or `503 network_recovery_failed` on failure.
It makes up to three attempts and refreshes running VMs' diagnostics/check times.
Stopped or exited VMs' historical results are retained. Verification covers owned
nft state, TAP attachment, bridge state/MTU/gateway, forwarding, DHCP files and
serving-process liveness. Traffic acceptance is tested separately by lifetime QA.

Helper service names and upgrade compatibility are described in
[Helper service migration](#helper-service-migration).
`firecrab status --json` retains `netHelperService` and adds `helperUnit` to
identify the unit actually queried.

## Helper service migration

`firecrab-helper.service` is the canonical unit.
Rerunning the installer replaces a real legacy `firecrab-net-helper.service` with an alias.
Both names then control one process, and legacy-name drop-ins remain effective.
Database, disks, and `api.env` are preserved.

The legacy executable path remains usable.
Bundles contain both executable names for old installers/update helpers; new installers accept old bundles too.
`firecrab update` replaces binaries without rewriting units, so legacy services work until migrated.

The socket, `FIRECRAB_NET_HELPER_*` variables, protocol, and `netHelperService` JSON stay compatible.
CLI and managed-guest service checks accept either unit name.
`helperUnit` identifies the unit queried.

## Related

- [Installation](../getting-started/installation.md)
- [CLI](../reference/cli.md)
- [Troubleshooting](troubleshooting.md)

## Pause and resume a MicroVM

Use the MicroVM row or detail panel's **Pause** and **Resume** buttons, the CLI,
or the VM REST endpoints:

```sh
firecrab vm pause VM_ID --json
firecrab vm resume VM_ID --json
```

Pause keeps the VMM alive. Its guest RAM, CPU/device state, disk lock, IP/MAC,
and network allocation remain owned by the same VM. The guest cannot handle
requests or console input while paused. Console history remains readable;
keystrokes during pause are discarded. The Dashboard hides new console/SSH actions.
Memory is still allocated; pause does not reclaim RAM.

The initial feature supports standalone VM instances. MicroService-owned replicas
and internal image builders reject pause/resume so their controllers do not
replace a deliberately paused workload. Pools are not part of this delivery.

Pause/resume requires the Firecracker native execution-state API. Validate the
installed Firecracker version on each supported architecture; the managed runtime
uses v1.17.0. Include fresh SSH/HTTP and any configured vsock connection in QA.
Older versions may have [vsock resume defects](https://github.com/firecracker-microvm/firecracker/pull/6100).
External connections, application deadlines, leases, and timers can expire during
a pause. Guest clocks/timers may catch up after resume. In-flight host disk I/O
can finish after pause; this is not a consistent disk checkpoint.

After an API restart, Firecrab queries a surviving VMM and restores its actual
Running or Paused state. It does not resume a paused VM automatically.
If verification fails, the VM stays in an active intermediate state with diagnostics.
Retry Pause/Resume or use **Stop**. Never run a second VMM against its disk.
Paused VMs prevent Sleepy from shutting down their management VM.

**Stop** ends the VMM and loses its in-memory workload. A later **Start** boots
the guest again. Host reboot or VMM failure also loses memory. Disk-backed
suspend, snapshot restore, RAM reclamation, and migration are separate features.
