# API

REST and console WebSocket share `127.0.0.1:5523` by default.
Keep the unauthenticated listener on a trusted loopback path.

## Contents

- [Request rules](#request-rules)
- [VM endpoints and fields](#vm-endpoints)
- [Shell access and workspace setups](#shell-access)
- [Startup reconciliation](#api-startup-reconciliation)
- [Schedules](../guides/schedules.md#rest-api)
- [Other endpoints](#other-endpoints)
- [Host responses](#host)
- [Update](#update)
- [Images and kernels](#images-and-kernels)
- [Security group](#security-group)
- [MicroNetwork](#micronetwork)
- [MicroRegistry](#microregistry)
- [Docker Hub login](#docker-hub-login)
- [Errors](#errors)

## Request rules

- JSON bodies require `Content-Type: application/json` and are limited to 64 KiB.
- Every response includes `X-Request-Id`.
- REST requests have a ten-second deadline, except `POST /api/network/reconcile`,
  `POST /api/host/stop-vms`, and `POST /api/vms/{id}/stop` and
  `POST /api/cluster/placements/{id}/reconcile` (60 seconds each).
- Invalid paths return a JSON error.
- Browser mutations must use an allowed origin.

## VM endpoints

| Method | Path | Effect |
| --- | --- | --- |
| GET, POST | `/api/vms` | List / create |
| GET, PUT, DELETE | `/api/vms/{id}` | Read / edit / delete |
| POST | `/api/vms/{id}/start`, `/stop` | Start / stop |
| POST | `/api/vms/{id}/pause`, `/resume` | Preserve guest execution state / continue it |
| GET | `/api/vms/{id}/log` | Full console transcript |
| GET | `/api/vms/{id}/ssh-key` | Operator private key (`firecrab-<name>.pem`) |
| GET | `/api/vms/{id}/ssh-host-key` | Guest fingerprint and public key |
| GET | `/api/vms/{id}/ssh-host-key/check` | Scan and compare the injected guest host key |
| PUT | `/api/vms/{id}/storage` | Assign storage before disk creation |
| PUT | `/api/vms/{id}/shells` | Pin shell revisions |
| PUT | `/api/vms/{id}/port-forwards` | Replace forwarding rules |
| GET | `/ws/vms/{id}/console` | Serial-console WebSocket |

### Create a VM

First [import the template](../guides/images.md#import) on the target host.

```sh
firecrab image import alpine:3.24
firecrab image import-status alpine-3.24
```

Repeat the status command until it reports `succeeded`.
Then [create a network](../guides/networking.md#create) and replace `NETWORK_ID` with its UUID.

```sh
curl -fsS -X POST http://127.0.0.1:5523/api/vms \
  -H 'Content-Type: application/json' \
  -d '{"name":"demo","template":"alpine-3.24","cpu":1,"ram":512,"diskGb":2,"microNetworkId":"NETWORK_ID"}'
```

Success returns `201` and the VM UUID.

### VM fields

| Field | Rule |
| --- | --- |
| `name` | 1–64 safe name characters |
| `template` | Installed image alias |
| `cpu` | 1–32 vCPUs |
| `ram` | Power of two, 128–32768 MiB |
| `diskGb` | Image minimum through 500 GiB; grow only |
| `microNetworkId` | Existing network UUID; required on create, optional on PUT; PUT omission preserves it and null is rejected |
| `securityGroupId` | Optional group UUID from the same IPv4-only network; PUT omission preserves it, null detaches it |
| `egressPolicy` | `internet` or `isolated` |
| `storageRoot` | Optional registered storage ID |
| `shellIds` | Optional shell IDs; latest revisions are pinned |
| `env` | Optional string map; create omission means `{}`, PUT omission preserves values, `{}` clears |

Environment keys use POSIX names; limits are 64 entries, 256 bytes per key, and 4096 bytes per value.
NUL is rejected.
Values are stored in plaintext in the guest.
Updating `env` while running restarts the app service; images without one ignore runtime environment changes.
See [Guest runtime](guest-runtime.md#environment).
CPU, RAM, disk, and egress edits require `created`, `stopped`, or `error`.

### Stop and start notices

`POST /api/vms/{id}/stop` asks the guest to shut itself down and waits up to 15 seconds.
Firecracker is ended by force when the guest does not answer or needs longer.
Allow the request at least a minute.
Paused VMs, pool members, and image builders are always ended by force.

VM responses carry these optional fields:

| Field | Values | Meaning |
| --- | --- | --- |
| `lastStop` | `orderly`, `forced` | `orderly`: the guest wrote its files to the disk and ended by itself. `forced`: files written just before the stop may be lost |
| `previousShutdown` | `clean`, `unclean`, `unknown` | What the latest start found on the root disk. `unclean`: check recently written files |
| `networkWarning` | `dnsUnreachable` | The VM runs, but could not resolve names when it started |

A field without a value is left out.
Accept unknown values; a newer API can send them.
A new start clears all three, and so does an end of the VM that nobody asked the API for, such as a crash. An API restart forgets them.
`previousShutdown` covers the root disk only, not [data volumes](../guides/volumes.md).

### Change a VM's MicroNetwork

`PUT /api/vms/{id}/networks` replaces the ordered list of one to four distinct
networks. Each card requires `networkId` and a boolean `internet`. Unknown fields
are rejected. Omit `ipv4` for the existing address or automatic allocation.
Omit `securityGroupId` to keep the current group on that network. Send `null`
to remove it. A repeated list returns `200` even while the VM runs.

VM responses include `maxNetworks` and `networks` in display order. Each entry
includes `networkId`, `ipv4`, `ipv6`, `mac`, `internet` and `securityGroupId`.
The single network fields identify eth0. A differing address reported at boot
appears in `guestIpv4`. If `networkLock` is present, treat edits as locked.
Its `kind` can be `firecrab`, `stack` (with `name`), `setup` or a future value.

A `409` response can report `vm_managed`, `stack_managed`, `setup_running`,
`network_in_use`, `security_group_in_use`, `address_taken` or `address_in_route`.
The error fields identify the stack, group or route where applicable.
`PUT /api/vms/{id}` also returns `409 stack_managed` with the stack name in `error.fields.stack` if you rename a VM owned by a stack.
Review any `warnings` in a successful response for exact address references in
security group rules. Releasing an address makes it available immediately.

The resource endpoint accepts `microNetworkId` or `ipv4` only for single-card VMs.
For several cards it returns `409 multiple_networks`.
Both endpoints update the name, size and primary network of a failed workspace setup.
Retry with the original setup request. The service resumes with the edited sandbox.

Send `microNetworkId` in `PUT /api/vms/{id}` with the current CPU, RAM, disk, and egress values.
A different UUID requires an inactive VM with no surviving runtime; otherwise the response is `409`.
Service-owned replicas and pool-managed VMs also return `409` for direct network changes.
An unchanged UUID does not rotate the lease and can accompany an otherwise valid running environment update.
Unknown networks and exhausted destination subnets return `400` with a `microNetworkId` field error.
To move a card with a security group, include `securityGroupId: null` on its replacement.

The VM record, card list and leases commit together. Allocation or storage failure preserves their previous values.
The next start attaches the TAP to the destination bridge and uses the new address.
If DHCP synchronization fails after commit, `503` explicitly reports that the change was saved.
Read the VM to confirm its network. Starting it retries synchronization.
See [network changes](../guides/networking.md#change-a-vms-network) for a request example.

### VM states and console

```text
created -> starting -> running -> stopping -> stopped
              |           |          |
              +-> error <-+----------+
```

Start accepts `created`, `stopped`, and `error`; delete requires an inactive VM.
Pause follows `running → pausing → paused`; resume follows `paused → resuming → running`.
The same VMM, RAM, disks, and network identity remain allocated.
Repeated pause/resume calls are safe and return a confirmed runtime state.
A lost VMM answer is checked through its instance API before success is reported.
An unconfirmed operation stays `pausing`/`resuming`; retry Pause/Resume or Stop.
API restarts query the VMM and preserve a surviving paused guest.
Stop works from paused or unconfirmed execution states and discards guest RAM.
Start, delete, resource/env edits, and shell/storage changes remain unavailable while paused.
MicroService-owned replicas and internal image builders return `409` for pause/resume.
Existing serial consoles can read history while paused; keystrokes are discarded until Running.
External requests and guest health probes cannot complete while paused.
The console closes when a VM stops.
Guest logout closes it with `4000 session_ended` while the VM keeps running.
A new attachment replays only the new login session; reconnecting before logout retains current history.
Complete terminal queries are omitted from replay; live queries still pass through.

## API startup reconciliation

VM list/detail responses include `reconciliation: null` or a snapshot:

```json
{
  "outcome": "networkFailed",
  "checkedAtMs": 1791000000000,
  "detail": "failed to re-attach TAP: helper unavailable"
}
```

| Outcome | Meaning |
| --- | --- |
| `reconnected` | Reattached to a running/stopping shim; pending stop resumes |
| `gone` | No live shim or exit record; recorded `stopped` |
| `mismatched` | Shim cannot be controlled; unit stop attempted, `error` if stop fails |
| `networkFailed` | Running VM reattached but host networking recovery failed; lifecycle unchanged |
| `interrupted` | API restart interrupted startup; stop attempted and `error` recorded |
| `exited` | Exit record found; clean/requested exit means `stopped`, otherwise `error` |

`checkedAtMs` is Unix milliseconds; `detail` is optional and nullable.
Only records left `starting`, `running`, or `stopping` are checked at startup.
Results stay in memory, clear on an accepted new start/deletion, and are recomputed after restart.
Older APIs omit this field.

`POST /api/network/reconcile` retries bridges, TAPs, owned nftables state, forwarding, and serving DHCP state up to three times.
It keeps VM processes running and updates running VMs' snapshots.
Stopped/exited VM results stay unchanged.
It returns `204` or `503 network_recovery_failed` and has no ten-second REST deadline.
Repeat after repairing the host/helper; this is an explicit check, not periodic monitoring.

## Other endpoints

| Resource | Paths |
| --- | --- |
| MicroService | `GET, POST /api/micro-services`, `GET, PUT, DELETE /api/micro-services/{id}` |
| Stack ownership and planning | `GET, POST /api/stacks`, `GET, DELETE /api/stacks/{name}`, `POST /api/stacks/{name}/bindings`, `/unbind`, `/plan`; empty-registration deletion requires `?id=STACK_UUID`; see [Stack planning](../guides/stack-planning.md#rest) |
| Native stack apply | `POST /api/stacks/{name}/apply`, `GET /api/stacks/{name}/applies/{id}`; durable, redacted execution with exact retry IDs; see [Stack apply](../guides/stack-apply.md#rest-and-limits) |
| Git source synchronization | `GET, PUT /api/stacks/{name}/source`, `POST /api/stacks/{name}/source/check`, `POST /api/stacks/{name}/source/sync`, `GET /api/stacks/{name}/source/history`; detect-only by default, opt-in automatic apply and explicit recovery; see [Git source synchronization](../guides/stack-git-source.md#rest) |

Stack plans and apply status expose redacted `inputs.templates` and `inputs.serviceDigests` identities.
Optional `lifecycle` permissions control replacement, pruning and VM disk deletion. Delete steps record `vmDisk`; replacement creates record `replacementFor`. See [lifecycle policies](../guides/stack-lifecycle.md).
Git VM declarations require `templatePin`; direct apply and service mutations return `409 stack_source_managed` while Git owns synchronization.
See [immutable inputs and controller ownership](../guides/stack-git-source.md#immutable-inputs-and-controller-ownership).
| MicroService deployment | `POST, GET /api/micro-services/{id}/deployment`, `POST /api/micro-services/{id}/deployment/check`, `POST /api/micro-services/{id}/stop` |
| Service CI Deploy | Operator: `GET, POST /api/micro-services/{id}/deploy-tokens`, `DELETE /api/micro-services/{id}/deploy-tokens/{tokenId}`. Scoped CI: `GET, POST /__firecrab/deploy`, `GET /__firecrab/deploy/{operationId}` on the service domain; see [CI Deploy](../guides/ci-deploy.md) |
| Service observations | Operator: `GET /api/micro-services/{id}/observability` and `PUT /api/micro-services/{id}/observability/otlp`; see [OTLP export](../guides/otlp.md) |
| MicroNetwork | `/api/micro-networks`, `/{id}` |
| Security group | `GET, POST /api/security-groups`, `GET, PUT, DELETE /api/security-groups/{id}`, `PUT /api/security-groups/{id}/rules` |
| Storage | `/api/storage`, `/api/storage/devices`, `/api/micro-storages` |
| Persistent data volumes | `/api/microblockstorage`, `/api/microblockstorage/{id}`, `/{id}/attach`, `/{id}/detach`; see [Volumes](../guides/volumes.md#api) |
| Shells | `/api/shells`, `/{id}`, `POST /{id}/revisions`, `GET /{id}/revisions/{revisionId}` |
| Images | `/api/images`, `/{alias}`, `/{alias}/package`, `/{alias}/install`, `/{alias}/kernel`, `/{alias}/bootstrap` |
| Kernels | `/api/kernels`, `/{version}/install`, `/{version}` |
| OCI | `GET /api/oci/inspect`, `GET /api/oci/import`, `POST /api/oci/import`, `GET /api/oci/import/{alias}` |
| Registry | `/api/microregistry`, `/register`, `/register/{alias}`, `/local/{alias}`, `/docker-hub` |
| Host | `/api/host`, `/api/network`, `/api/info` |
| Shell access | `GET /api/shell-access`; see [Shell access](#shell-access) |
| Workspace setups | `GET, POST /api/workspace-setups`, `GET, PATCH /api/workspace-setups/{id}`; see [Workspace setups](#workspace-setups) |
| Update | GET / POST `/api/update`, GET `/api/update/progress` |

See [MicroService](../guides/microservices.md) for configuration fields, validation, and deployment behavior.
See [Deploy](../guides/deploy.md#rest) for running updates, release history, rollback, queued cancellation, retry, and exact operation status.

## Shell access

`GET /api/shell-access` lists every VM and says who runs it.
`firecrab shell` uses it. An older API answers `404`.

```json
{
  "vms": [
    { "id": "VM_UUID", "name": "ubuntu", "state": "running", "owner": null }
  ]
}
```

The list is sorted by name, then ID.
`owner` is `null` for a user's own VM, including a VM that a stack made.
Else it is `builder`, `pool`, `queue`, `cluster`, `aiEnvironment`, `microService` or `messageBroker`.
Accept unknown values; a newer API can send them.
If an owner cannot be read, the request returns `500` and does not guess.

## Workspace setups

`POST /api/workspace-setups` prepares an Ubuntu 26.04 VM and starts it in the background.
It downloads the image and the kernel, and selects or creates a network with internet access.

```json
{ "id": "NEW_UUID", "name": "ubuntu", "cpu": 2, "ram": 4096, "diskGb": 16 }
```

| Field | Rule |
| --- | --- |
| `id` | New UUID; the same request again returns that preparation, and retries a failed one |
| `name` | VM name that starts with a letter or number; empty selects `workspace-` plus the first 8 characters of `id` |
| `cpu` | 1–32; default 2 |
| `ram` | 1024, 2048, 4096, 8192, 16384 or 32768 MiB; default 4096 |
| `diskGb` | 8–500; default 32 |
| `microNetworkId`, `storageRoot` | Optional |

The answer is `202` with `vmId`, `state`, `phase`, `error` and `log`.
Read `GET /api/workspace-setups/{id}` until `state` is `ready` or `failed`.

With `?uniqueName=true`, a new preparation returns `409 workspace_name_taken`
when a VM or a queued or running preparation already has the name.
Without it, names can repeat.

| Status and code | When |
| --- | --- |
| `409 workspace_queue_full` | Eight preparations are already queued or running |
| `409 workspace_request_changed` | The `id` was used before with other settings |

## Host

Authenticated host registration, drain, and durable cross-host VM placement use
`/api/cluster/hosts`, `/api/cluster/placements` and `/api/cluster/services`. See
[multi-host placement](../guides/multihost.md#rest) for the endpoint and recovery
contract. Existing `/api/host` and `/api/vms` remain host-local.

`GET /api/host` reports load, memory, disk, uptime, and `platform`:

```json
{
  "os": "windows",
  "name": "Windows 11",
  "version": "10.0.26200.9457",
  "architecture": "x86_64",
  "virtualization": "WSL2 2.7.14.0",
  "system": "Debian GNU/Linux 13 (trixie)",
  "kernel": "6.18.33.2-microsoft-standard-WSL2"
}
```

`os` is `linux`, `macos`, or `windows`; ARM64 is spelled `arm64`.
Native Linux uses os-release `PRETTY_NAME` for `name`/`system` and null `version`/`virtualization`.
Under microManager, `system`/`kernel` describe Debian; outer-host fields come from `/etc/firecrab/host-platform.json`.
Disk figures describe the filesystem holding the VM directory.
Older APIs omit `platform`.

`GET /api/info` reports:

| Fields | Source |
| --- | --- |
| `version`, `prefix`, `datadir`, `confdir`, `unitdir`, `apiBase` | Running API build, environment, and installer defaults |
| `firecrackerVersion` | Configured runtime's version, or `null` when unavailable |
| `apiService`, `netHelperService` | systemd `ActiveState`, or `unknown` |
| `helperUnit` | Canonical or legacy helper unit queried |

Runtime probes have two-second deadlines and cannot hide installation fields.
CLI `firecrab info --json` retains only the original six installation fields.

### Stop every VM

`POST /api/host/stop-vms?timeoutSecs=10` stops all VMs at the same time, whatever owns them.
`timeoutSecs` is 1–60 and is shared by all guests.
The answer counts the orderly stops and lists the other VMs:

```json
{ "orderly": 3, "forced": ["VM_UUID"] }
```

For the next 120 seconds, or until the API restarts, a start returns `503 host_stopping`.
The host's stop unit makes this call; see [host shutdown](../guides/operations.md#host-shutdown).

## Update

`GET /api/update` compares this build with the newest GitHub release, cached for 30 minutes.

```json
{
  "current": "0.3.0",
  "latest": "0.3.1",
  "updateAvailable": true,
  "notes": "Summary line.\n\n### Added\n\n- …",
  "releaseUrl": "https://github.com/SteelCrab/firecrab/releases/tag/v0.3.1"
}
```

- A failed check has `error` and no `latest`.
- `notes` is the Changelog section of the release notes, as Markdown cut to 16,000 characters. It is text from GitHub: show it as text, never as HTML.
- `releaseUrl` is always an `https://` URL. Both fields are omitted when there is no release or it has no notes, and by APIs before them.

`POST /api/update` starts `firecrab update --apply` detached and answers `202` with `{ "current", "pid" }`.
`GET /api/update/progress` says how far that run got; `idle` means none has run.

```json
{
  "phase": "downloading",
  "percent": 47,
  "target": "0.3.1",
  "downloadedBytes": 5242880,
  "totalBytes": 11178942,
  "pid": 4242,
  "updatedAtMs": 1791000000000
}
```

| Phase | Meaning | `percent` while in it |
| --- | --- | --- |
| `idle` | No run recorded | 0 |
| `checking` | Looking up the release | 0 |
| `downloading` | Fetching the host bundle; `downloadedBytes` and `totalBytes` count it | 5 to 80 |
| `verifying` | Comparing its SHA-256 with `SHA256SUMS` | 80 |
| `applying` | `firecrab-helper` replacing the binaries | 85 |
| `restarting` | The services are restarting | 97 to 99 |
| `done` | The API that answers runs `target` | 100 |
| `failed` | `error` says why; `percent` is where it stopped | as reached |

- `percent` is overall progress, not the stage's. A run is not `done` before the new API says so, so it never reads 100 early.
- The updater keeps the record in `$DATADIR/updates/progress.json` (its hidden `--progress-file`), so it survives the API restart that ends an update.
- `pid` is the updater's. It matches the `pid` of the `POST` that started the run, so a client can tell this run from an earlier one.
- A run still going when a process running `target` answers is `done`. One whose updater died before the helper took over, or that wrote nothing for 10 minutes, is `failed`.


## Images and kernels

`POST /api/oci/import` starts a job for a `reference` such as `fedora:44`.
`GET /api/oci/import` lists running imports and failures from the last ten minutes.
`GET /api/oci/import/{alias}` returns one job, including a completed job.
A service restart clears this in-memory history.

Each snapshot has `alias`, `status` and `log`. Optional fields include
`reference`, `startedAtMs`, `endedAtMs`, `step`, `downloadedBytes` and `totalBytes`.
The steps are `waiting`, `downloading`, `unpacking`, `building`, `kernel` and
`finishing`. Accept other values and missing counters. The image total counts
each config or layer digest once. Cached blobs count as complete.
During `kernel`, counters describe the toolbox or kernel transfer.
Deleting an image during its import returns `409 import_in_progress`.

Image list/detail records include installed state, kernel filename, artifact digests, and managed `kernelVersion` when present.
The optional `files` array reports an opaque `id` and allocated `bytes` per
image file. Count each ID once across aliases. The kernel cache is independent.
The kernel catalog lists upstream stable and local versions for the host architecture.
Inspect `GET /api/kernels`; `POST /api/kernels/stable/install` builds the current stable source on the host.

| Method | Path | Effect |
| --- | --- | --- |
| GET, POST | `/api/kernels/{version}/install` | Read / start a verified native source build |
| DELETE | `/api/kernels/{version}` | Delete an unused cache entry |
| PUT | `/api/images/{alias}/kernel` | Pair using `{"kernelVersion":"7.2.2-vsock1"}` |

Pairing preserves rootfs/initrd and requires an installed, verified kernel.
Missing/invalid cache returns `409 kernel_required`; referenced images return `409 in_use`.
Kernel deletion also returns `409 in_use` while an image references it.
Image deletion retains the independent kernel cache.
See [Images](../guides/images.md) and [Kernels](../guides/kernels.md) for task examples.

## Security group

POST accepts `{"name":"database","microNetworkId":"NETWORK_ID"}` and returns `201`.
PUT on the group replaces its name using `{"name":"new-name"}`.
Names must contain 1–64 bytes without control characters.
Responses contain `id`, `name`, `microNetworkId`, and `rules`.

PUT on `/rules` replaces the complete rule list using `{"rules":[...]}`.
Each rule requires `direction` (`ingress` or `egress`), `protocol` (`tcp` or `udp`), `portFrom`, `portTo`, and `peerCidr`.
Ports are inclusive destination ports; `1 <= portFrom <= portTo <= 65535`.
Peers must be IPv4 CIDRs; host bits are normalized.
At most 256 rules are allowed.
Unknown fields, invalid networks, and invalid rules return `400`.
An unknown group returns `404`.
Active VM runtimes or deployments block rule replacement with `409`.
DELETE returns `204`, or `409` while any VM or MicroService references the group.

VM create/update and MicroService configuration accept nullable `securityGroupId`.
MicroService PUT resets omission to null; VM PUT preserves omission.
The deployment snapshot and every new replica retain the selection.
See [security groups](../guides/security-groups.md) for traffic behavior and examples.

## MicroNetwork

Create requires `name`. Omit `subnetCidr` to select a free /24 in `172.30.0.0/16` after checking networks, host addresses and routes.
Optional fields are `internetEnabled` (default `true`), `uplink`, `ipv6Cidr`, and `ipv6AddressMode`.

| Field | Rules |
| --- | --- |
| Create `uplink` | Omitted/null uses default-route interface; empty string returns `400` |
| PATCH `uplink` | Omitted preserves it; a name pins it; `""` resets to auto |
| PATCH `internetEnabled` | Required |
| `ipv6Cidr` | Optional unique-local or global `/64` |
| `ipv6AddressMode` | `slaac` or `dhcpv6`; mode alone generates ULA `/64`, prefix alone selects SLAAC |

Omit both IPv6 fields for IPv4-only.
Responses expose stored `uplink`; detail `nat.uplink` is the effective interface.
IPv6 response fields are `ipv6Cidr`, `ipv6Gateway`, `ipv6AddressMode`, and `ipv6Egress` (`nat66`/`direct`).
All four and VM `ipv6` are null on IPv4-only networks.

`GET /api/network` reports the default uplink and eligible `/sys/class/net` interfaces, excluding `lo`, `fct*`, and `mnb*`.
An invalid or missing interface name returns `400 validation_failed` on `uplink`.

## MicroRegistry

`GET /api/microregistry` lists persistent registrations on this host.
If you set `FIRECRAB_IMAGE_BASE_URL`, it also lists packages for the host
architecture from your mirror. Local rows remain available if the mirror is down.
When no local rows exist and no catalog is available, the API returns `503`.

| Method | Path | Contract |
| --- | --- | --- |
| POST | `/api/microregistry/register` | Body `{"alias":"nginx-1.27","version":"1"}`; returns `202` job |
| GET | `/api/microregistry/register/{alias}` | `running`, `succeeded`, `failed`, or `idle` for unknown alias |
| DELETE | `/api/microregistry/local/{alias}` | `204`; unknown alias `404`; active job `409` |

Jobs contain `alias`, `status`, `log`, and timestamps.
Blank alias/version returns `400`; unknown, uninstalled, or `__microboot` alias returns `404`.
Name collisions return `409 alias_collision`; an active job returns `409 register_in_progress`.
Foreign/unsupported kernels fail without an archive or row; unclassifiable kernels are accepted.

Success stages `{alias}.tar.zst` and its SHA-256 locally and marks the row `downloadable`.
It publishes nothing remotely.
After template deletion, POST to `/api/images/{alias}/install` reinstalls the local package after verifying hash, alias, and version.
Poll the usual install endpoint; local aliases also support package-status GET.
Missing packages return `409 package_required`; modified packages fail without template registration.
The package download endpoint requires a configured mirror and a built-in alias.
Delete the installed image and staging package before removing its local registration.

## Docker Hub login

| Method | Path | Contract |
| --- | --- | --- |
| PUT | `/api/microregistry/docker-hub` | Body `username` and `secret`; use a personal access token |
| GET | Same | `configured` and `username`; secret is never returned |
| DELETE | Same | Forget login; always `204` |

PUT trims surrounding whitespace, rejects blank values with `400 validation_failed`, and replaces any saved login.
The host stores one login in owner-only (`0600`) SQLite.
It is used only for Docker Hub token exchanges, including the toolbox pull.
Other registries are anonymous.
Anonymous quota exhaustion returns `429`; see [OCI images](../guides/oci.md).

## Pipe and Cloudflare Tunnel

| Method | Path | Contract |
| --- | --- | --- |
| GET | `/api/pipe` | Saved routes, installed engines, and live systemd unit states; credentials are omitted |
| PUT | `/api/pipe` | Apply `{config, credentials}` through the helper; null credentials retains the saved tunnel credential |
| POST | `/api/pipe/disable` | Stop local ingress/tunnel units and keep saved configuration |
| POST | `/api/pipe/cloudflare/zones` | Accept `{apiToken}` and return accessible active domains |
| POST | `/api/pipe/cloudflare/connect` | Accept `{apiToken, zoneId, hostname, config}`; create a tunnel/DNS, install the connector if missing, apply units, and verify connection |

The API token is transient. It is not saved, echoed in responses, or included in
process arguments. Guided setup refuses existing DNS records. A failed local
apply or connection check restores previous local settings and attempts to remove
new Cloudflare resources. Account permissions, DNS conflicts, and setup errors
use `400 validation_failed` with a `cloudflare` field. An unavailable helper uses
`503 cloudflare_setup_unavailable`. Connection setup can take several minutes.
See [token issuance and connection](../guides/cloudflare-tunnel.md) for permissions
and manual verification. Actual public access requires a real Cloudflare domain.

## Pipe AI

These routes share the existing host REST policy and a 60-second request deadline.
Connections contain only metadata and separately inference-verified model IDs, which may be empty after account connection.
Credentials are stored only on the API host.
Pipe AI UI manages accounts only. Model verification, selection, and response routes are shared integration APIs for AI Sandbox.

| Method | Path | Contract |
| --- | --- | --- |
| GET | `/api/pipe/ai/connections` | Secret-free connections, verified `models`, `authentication`, `streaming`, and `toolCalls` |
| PUT | `/api/pipe/ai/connections/{id}` | Validate and save `{name, provider: "openai" \| "anthropic", apiKey, model?: string}`; check the provider's `/v1/models` without inference. Anthropic accepts no `model` and supports connection management only |
| POST | `/api/pipe/ai/connections/{id}/verify` | Verify inference with saved credentials and add `{model}` |
| DELETE | `/api/pipe/ai/connections/{id}` | Remove credentials/defaults; return `{deleted, remoteRevocationConfirmed}` |
| POST | `/api/pipe/ai/connections/{id}/login` | Start official ChatGPT login with `{name, model?: string}`; no inference unless `model` is supplied; return `{loginId, authorizationUrl, expiresIn}` |
| GET | `/api/pipe/ai/logins/{id}` | Return `{status, message}`; status is `pending`, `working`, `connected`, or `failed` |
| DELETE | `/api/pipe/ai/logins/{id}` | Cancel unconsumed sign-in without deleting a saved account; completed sign-in remains connected; callback processing shares the mutation gate |
| GET | `/auth/callback` | One-time state-bound OAuth callback; never returns tokens to the browser |
| GET | `/api/pipe/ai/projects/{id}/model` | Saved `{connectionId, model}` or null |
| PUT | `/api/pipe/ai/projects/{id}/model` | Persist a verified `{connectionId, model}` |
| POST | `/api/pipe/ai/responses` | Accept `{projectId, input, selection?: {connectionId, model}}`; return `{selection, text}` |

Login requires a local API authority and a reachable `127.0.0.1` callback.
The server validates OAuth state, PKCE, signed identity, and granted plan scopes before replacing a connection.
Account connection requires neither a model nor a project. Inference permission is checked separately; the optional `model` preserves API-client inference probes.
Project UUIDs identify model settings rather than newly created Project records.
An explicit response selection is a task/request override and leaves the project default unchanged.
Calls never fall back to another model or connection.
See [Pipe AI](../guides/pipe-ai.md) for capabilities, limits, CLI/MCP setup, and recovery.
Anthropic model verification, defaults, and responses return `409 ai_connection_only`. API key disconnect removes the local saved key; it does not revoke the key at the provider.

## AI Sandbox

The same origin, body-size and concurrency policy applies. Synchronous model verification and explicit guest reconciliation have a 180-second HTTP deadline. Task admission returns before background execution.
Credentials are referenced only through existing Pipe AI connection UUIDs.
Every operation checks [Sandbox caller/resource permissions](../guides/sandbox-access.md). Policy management requires the controller operator.

| Method | Path | Contract |
| --- | --- | --- |
| GET / PUT / DELETE | `/api/ai-sandbox/access/{principal}` | Operator-only host policy inspection/replacement/revocation; `{grants:[{resource,permissions}]}` |
| GET | `/api/ai-sandbox/projects` | Saved `SandboxProject[]` |
| GET / PUT / DELETE | `/api/ai-sandbox/projects/{id}` | Read/save `{name,sourcePath?,vmId?,selection?,instructions}` or delete only owned project metadata/copies |
| GET | `/api/ai-sandbox/connections/{id}/models?discover=false` | `{models:[{id,name,verified,toolsVerified}],discoveryAvailable}`; `discover=true` explicitly contacts the provider |
| POST | `/api/ai-sandbox/connections/{id}/verify` | `{model,tools}`; complete text probe and optional harmless native tool round trip |
| GET | `/api/ai-sandbox/projects/{id}/tasks` | Last 50 `SandboxTaskSummary` records without file contents/tool logs; `before=TASK_UUID` pages older records; `since=MILLISECONDS` returns updated records |
| PUT | `/api/ai-sandbox/projects/{project}/tasks/{id}` | `{kind:"chat"\|"code",input,selection?,retryOf?}`; durable, idempotent task admission; same id with different request conflicts |
| GET | `/api/ai-sandbox/tasks/{id}` | Complete `SandboxTask`: effective selection, immutable attempt, durable state, actual events, reviewable changes and apply flags |
| POST | `/api/ai-sandbox/tasks/{id}/cancel` | Request cancellation; poll until confirmed terminal state |
| POST | `/api/ai-sandbox/tasks/{id}/reconcile` | Explicitly recover an interrupted attempt without replaying commands |
| POST | `/api/ai-sandbox/tasks/{id}/apply` | `{paths:string[]}`; apply selected reviewed text files only if every selected source content/mode still matches |

State values are `waiting`, `accepted`, `in_progress`, `result`, `merged`, `failed`, `cancelled`, and `interrupted`.
Task summaries include `eventCount`, `changeCount`, and `lastTool`. Use task detail for full events and file contents.
Projects expose a server-derived `owner`. Tasks and summaries include the original `{vmId,runtimeId}` as `runtime`, or `null` for conversations and legacy attempts without a captured runtime.
Project settings and model overrides use `{connectionId,model}`. Tool-capable code tasks require the separate native-tool proof.
Source paths refer to the API host. Borrowed VMs require a current boot/network binding and authenticated operator SSH.
See [AI Sandbox](../guides/ai-sandbox.md) for provider contracts, limits, source isolation, and recovery.

## Errors

```json
{
  "error": {
    "code": "validation_failed",
    "message": "request validation failed",
    "fields": {},
    "requestId": "<uuid>"
  }
}
```

Common statuses: `400`, `404`, `409`, `413`, `415`, `429`, `500`, `503`, `504`.
Use `requestId` to locate the server log.

## Related

- [Guest runtime](guest-runtime.md)
- [CLI](cli.md)
- [Troubleshooting](../guides/troubleshooting.md)

## Pools

A pool keeps booted, never-used VMs ready to lease. A released or expired member is stopped,
deleted, and replaced; its disk is never handed to another caller. Pools are host-local.

| Method | Path | Job |
| --- | --- | --- |
| `GET`, `POST` | `/api/pools` | List or create pools |
| `GET`, `PATCH`, `DELETE` | `/api/pools/{id}` | Read, resize, or delete a pool |
| `POST` | `/api/pools/{id}/acquire` | Lease one ready VM |
| `GET` | `/api/pools/{id}/leases` | List leases, newest first |
| `GET`, `DELETE` | `/api/pools/{id}/leases/{leaseId}` | Read or release a lease |

`POST /api/pools`:

- `name` (1–40 characters), `template`, `cpu`, `ram`, `diskGb`, `microNetworkId`
- optional `egressPolicy`, `storageRoot`
- `minReady` (0 to `maxSize`), `maxSize` (1–32), `leaseTtlSeconds` (60–604800)
- The VM spec is validated like `POST /api/vms`
- The pool pins the image version `template` resolves to at creation; image and spec stay fixed
- Image deletion and kernel replacement return `409 in_use` while any pool references the image,
  including a pool with no members. Delete the pool first

`PATCH /api/pools/{id}` changes `minReady`, `maxSize`, and `leaseTtlSeconds`. A new TTL applies to
later leases. Lowering a limit drains the newest unleased members.

Acquire:

- `201` with the lease, including its `vm` (address, hostname, state)
- `Idempotency-Key` header (1–255 visible ASCII characters): a retry returns the original lease
  with `200`. Keys are per pool and kept until 24 hours after the lease ends
- `409 pool_exhausted` when no member is ready. The pool keeps booting replacements up to
  `maxSize`; retry with the same key
- `409 pool_deleting` once the pool is being deleted

Release (`DELETE /api/pools/{id}/leases/{leaseId}`) returns the ended lease; a repeat returns it
unchanged.

Members:

- `provisioning` → `ready` → `leased` → `draining` → deleted
- Members are listed on `GET /api/vms` with `purpose` `pool`.
- `GET /api/vms/{id}`, the console, and the SSH key still work for a member.
- `PUT`/`DELETE /api/vms/{id}`, start, stop, storage, shells, and port forwards answer `409 pool_owned` for a member.
- `maxSize` counts every member, draining ones included
- A lease ends as `expired` when its TTL passes or its VM stops. API startup reconnects surviving
  VM shims before pool reconciliation. Ready members and unexpired active leases survive a restart;
  missing or stopped VMs are replaced and their active leases expire
- `lastError` names the most recent member that failed to create or boot; the pool waits 30
  seconds before trying again

`DELETE /api/pools/{id}` answers `409 pool_in_use` while a lease is active. Otherwise it returns
`202` with `deleting: true`, and the pool disappears once its members are deleted.
