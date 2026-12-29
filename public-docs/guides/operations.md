# Operations

An installed host runs two systemd services and one stop unit.
The API manages VMs and the helper manages host networking.

## Services

| Service | Job |
| --- | --- |
| `firecrab-api` | HTTP, WebSocket, SQLite, and Firecracker |
| `firecrab-helper` | Bridge, TAP, DHCP, NAT, and firewall |
| `firecrab-vms-stop` | Runs no process; asks the API to stop every VM before the host shuts down |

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

## Host shutdown

When the host or the management VM shuts down, `firecrab-vms-stop.service` stops first.
It asks all guests at the same time to shut themselves down and gives them 10 seconds together.
Then systemd ends the VMs that are left.
Your own VMs stay stopped after the next boot.

- Do not stop or restart this unit by hand: that stops every VM.
  Starts are refused with `host_stopping` for up to 120 seconds.
  Afterwards run `sudo systemctl start firecrab-vms-stop`, or the next host shutdown does not ask the guests.
- The unit calls the API over plain HTTP at `FIRECRAB_BIND_ADDR`.
  A host with [mutual TLS](mtls.md) therefore ends its VMs without asking the guests.
- `firecrab update --apply` on Linux does not install the unit.
  Run `install.sh` or `firecrab service install` once.
- A VM that already runs during that installation is covered after its next start.
- Windows hosts are not covered yet. Stop the VMs first.

## API configuration

Installed settings live in `/etc/firecrab/api.env`.
Restart the API after changing them.

```sh
systemctl restart firecrab-api
```

| Variable | Default | Job |
| --- | --- | --- |
| `FIRECRAB_BIND_ADDR` | `127.0.0.1:5523` | HTTP listen address |
| `FIRECRAB_ALLOWED_ORIGINS` | Empty | Comma-separated full browser origins for a trusted proxy |
| `FIRECRAB_IMAGE_ROOT` | Installed image path | Kernels and rootfs files |
| `FIRECRAB_IMAGE_BASE_URL` | Not set | Base URL of your own image package mirror. Use `none` to disable it |
| `FIRECRAB_OCI_MAX_BLOB_BYTES` | 16 GiB | Maximum compressed size of one downloaded OCI config or layer blob |
| `FIRECRAB_OCI_MAX_UNCOMPRESSED_LAYER_BYTES` | 64 GiB | Maximum decoded size of one OCI layer tar stream |
| `FIRECRAB_OCI_MAX_ROOTFS_BYTES` | 32 GiB | Maximum size of one OCI-imported ext4 image |
| `FIRECRAB_OCI_FASTFETCH_PATH` | (unset) | Host path of a fastfetch binary to copy into glibc guests |
| `FIRECRAB_OCI_KERNEL_PATH` | (unset) | Host path of an architecture-compatible OCI kernel, copied and hashed before use |
| `FIRECRAB_KERNEL_BASE_URL` | `https://registry.firecrab.dev` | Prebuilt kernel registry; `none` disables kernel downloads |
| `FIRECRAB_STORAGE_ROOTS` | `default=data` | Fixed storage roots |
| `FIRECRAB_NET_HELPER_SOCK` | `/run/firecrab/net-helper.sock` | Helper socket |

Do not expose an unprotected listener to another network.

## Proxy and browser origins

The local service accepts IP addresses, `localhost` and names ending in `.localhost`.
For a trusted browser proxy, set `FIRECRAB_ALLOWED_ORIGINS=https://operator.example.org` in `api.env`.
Use the exact scheme and host the browser sends. Include the port except for HTTPS 443 and HTTP 80.
Entries without `http://` or `https://` are ignored. Separate multiple origins with commas.
Restart the API after changing the list. On macOS and Windows keep the browser and API on the same origin.
A cross-site request cannot wake the management VM.

## Network helper

The helper socket is protected by file permissions and peer UID checks.
The helper derives interface names from UUIDs.

| Variable | Default | Job |
| --- | --- | --- |
| `FIRECRAB_NET_HELPER_SOCK` | `/run/firecrab/net-helper.sock` | Socket path |
| `FIRECRAB_NET_HELPER_ALLOWED_UID` | Helper UID | Extra API peer UID |
| `FIRECRAB_BRIDGE_MTU` | Uplink MTU | Bridge MTU |

The API and helper must use the same socket path.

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

Applying an update replaces the binaries and restarts both services.
The 0.5.3 helper skips the new Linux interface during its first update.
If `firecrab status` reports a missing `firecrab-ui`, run the install command it shows, including any `PREFIX` setting.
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
3. Remove the binaries, kernel extraction scripts, licenses and library directory.
4. Restore recorded KVM ACL and forwarding changes from `/etc/firecrab/host-baseline.env`.

Forwarding remains enabled while another bridge or container network needs it.

Firecracker and the `firecrab` account/group remain, including `kvm` membership.
Without `--purge`, configuration and data also remain.
A host installed before the record existed has none to restore, so it keeps the ACL and forwarding as they are until a reboot.
The checks are [UN1–UN7](../development/testing.md#uninstall).

## Console and SSH

Run `firecrab vm console NAME` for the serial console. Press Ctrl+] to detach.
The `exit` command closes the guest login session. The VM keeps running.

For normal SSH access use the [guest SSH setup](../reference/guest-runtime.md).
For manual access, request `GET /api/vms/{id}/ssh-key` through a trusted connection.
Save the private key in a file readable only by you (mode `0600`).
Read the expected fingerprint with `GET /api/vms/{id}/ssh-host-key`.
Check the running guest with `GET /api/vms/{id}/ssh-host-key/check` and require a match.
Compare the fingerprint with the first SSH prompt before accepting it.
Use `ssh -i KEY USER@GUEST_IP`. For a remote guest, use `-J USER@HOST` or a TCP port forward.
Check any router forwarding needed to reach the host.

## Change a sandbox

Open **Overview** and choose **Edit**. Enter a unique name or pick the CPU,
memory and disk sizes. A disk can grow only. The file system grows on the next
start. Files on the disk remain in place.

Choose **Save**. The name changes immediately. If the sandbox is off, Firecrab
writes the other changes now. If it is running, the app keeps them with the
sandbox ID, even after you close the app. The pending values appear in amber.
Choose **Undo** to discard them or **Restart** to apply them together.
Save open work before restarting. A restart ends running processes.
If the sandbox stops another way, the app applies pending changes when it
sees the stopped sandbox. Keep the app open until it sees the stop.

### Change an address

In **Networks**, select an address to copy it. Choose **Edit** beside a network
to enter a free IPv4 address in its subnet. Leave the gateway and broadcast
addresses free. Use **+** to attach another network. A sandbox needs at least
one network. The internet switch affects this sandbox only. A network with no
internet access keeps the switch off.

Check the address again after starting. If the host already uses it, Firecrab
can assign another address and show a warning. Check any external clients that
use the old address. See [network recovery](#retry-vm-network-recovery).

### Connect to a server

Start the server inside the sandbox and open **Ports**. Choose **Connect**
next to a detected server, or use **+** to enter the port on your computer
and the port in the sandbox. For example, use 8080 and 80 for a web server
that listens on port 80. Open the page at `http://127.0.0.1:8080`.
Use the row menu to change, copy or remove a rule. Port changes take effect
without a restart.

On macOS and Windows the app forwards TCP ports on this computer. On Linux
the host network can also reach published ports through the network uplink
when the network has internet access. Check the host firewall before sharing
a port. For a server bound to `127.0.0.1` or `::1` inside a sandbox, **Open**
creates a temporary connection through the app. Closing the app ends it.

In the terminal interface, press `e` to edit, `a` for attached networks or `p` for ports.
Use the arrow keys to choose a value. Press Enter to save or Esc to cancel.

### Update a VM from the CLI

Start with the [rename and port example](../reference/cli.md#change-a-vm).
Repeat `-p HOST:GUEST[/PROTO]` or `--unpublish HOST[/PROTO]` to edit several ports.
TCP is the default. Linux also accepts `/udp`. A new rule replaces the old one for
that host port and protocol. With a local service the CLI checks new TCP ports on this computer.

A running or paused VM needs `--restart` for CPU, RAM (MiB), disk (GiB) or network changes.
The command stops the VM once, saves the settings and waits for startup. Disks can only grow.
Omit `--restart` when the VM is off. The service picks a subnet if you omit `--subnet`.

```sh
firecrab vm update web -p 8080:3000
firecrab vm update web --unpublish 8080
firecrab vm update web --cpu 4 --ram 4096 --disk-gb 32 --address 172.31.20.8 --restart
firecrab network create test
firecrab vm update web --network test,internet=off --restart
firecrab vm update web --network app,address=172.31.20.9 --remove-network test --restart
firecrab vm show web
```

Use `--address` with one network. With several, repeat `--network NAME[,address=IPV4][,internet=on|off]`
and `--remove-network NAME`. Both take names or UUIDs. Omitted settings stay unchanged.
New attachments inherit internet access from the primary network. To replace the last
network, pass `--network NEW` and `--remove-network OLD` in the same command.

If a write fails after a stop, the CLI tries to start the VM again. A port error lists
settings already saved. Check `vm show` before retrying. Scripts can read the resulting
VM with `--json`. Keep the output out of logs because it can contain environment values.

### Change an existing sandbox’s environment

The app has no screen for this change. Read `GET /api/vms/{id}`.
Send `PUT /api/vms/{id}` with the current `cpu`, `ram`, `diskGb` and `egressPolicy` and the complete replacement `env` map.
Preserve the actual egress policy. Omitting it can enable internet access.
Omit `env` to keep its values or send `"env":{}` to clear them.
Values are plain text in the guest. Keep secrets out of the map and responses out of logs.
A running guest restarts its application service if it has one.
See the [VM fields](../reference/api.md#vm-endpoints).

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

See [Pause and resume](pause.md) for commands, memory use and recovery.
