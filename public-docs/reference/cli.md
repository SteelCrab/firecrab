# CLI

For authenticated hosts, drain, and durable VM placement, use
[`firecrab cluster`](../guides/multihost.md#cli-and-dashboard). Existing
`firecrab host` commands continue to manage saved API profiles.

`firecrab` manages the same REST API as the dashboard on Linux, macOS, and Windows.
Install it with the [CLI installer](../getting-started/installation.md#cli-only-installation).
Use `firecrab --help` or `firecrab COMMAND --help` for flags.

## Schedules

`firecrab schedule` creates and manages time-based MicroVM start and stop operations.
Use `create`, `list`, `get`, `update`, `enable`, `disable`, `runs`, and `delete`.
See [Schedules](../guides/schedules.md) for examples, time zones, and recovery behavior.

## Host profiles

Save a host, then select it by name.
For a remote Linux host, forward its loopback API through SSH first:

```sh
ssh -fN -L 15523:127.0.0.1:5523 user@firecrab-host
firecrab host add dev http://127.0.0.1:15523 --use
firecrab host list
firecrab host show
firecrab --host dev vm list
firecrab host use dev
firecrab host remove dev
```

The first added host becomes current automatically.
Profiles are written atomically to `~/.firecrab/config.toml`.
On Windows, `~` means `%USERPROFILE%`; `FIRECRAB_CONFIG_DIR` overrides the directory.

```toml
current_host = "dev"

[hosts.dev]
url = "http://127.0.0.1:15523"
```

Endpoint selection, in priority order:

1. `--api URL`
2. `FIRECRAB_API`
3. `--host NAME`
4. `current_host` in the config
5. `http://127.0.0.1:5523`

Global flags work before or after a subcommand.
`host show [NAME]` also probes `/api/host`.
Names allow letters, digits, `.`, `_`, and `-`.
URLs require HTTP or HTTPS and reject credentials, queries, and fragments.
The config stores only endpoints; unknown TOML keys block profile changes.

## Private CA and mutual TLS

`firecrab ca init [--dir PATH]` creates a private root CA offline.
`firecrab ca issue-host-cert HOST_UUID [--dir PATH] [--san DNS_OR_IP] [--days 365]`
issues a certificate for an API host or authenticated caller. Repeat `--san` for
additional server names. Existing CA and host output directories are never replaced.
The default directory is `~/.firecrab/pki`, or `FIRECRAB_CONFIG_DIR/pki`.

For HTTPS API and WSS console connections, set `FIRECRAB_TLS_CERT`,
`FIRECRAB_TLS_KEY`, and `FIRECRAB_TLS_CA` to the caller's certificate, private key,
and private CA certificate. Unix files must have mode `0600`.
See [mutual TLS setup](../guides/mtls.md) for issuance, server configuration,
client examples, and certificate renewal. Linux `firecrab doctor` checks the
configured leaf and CA and fails when either expires within 30 days.

## Linux shell on macOS

`firecrab shell` works only with the service of this Mac, not with a selected remote host.
It returns the exit code of the command; see [Linux shell on macOS](../guides/shell.md).

## Resource commands

`firecrab stack validate --file stack.yaml [--json]` checks a declarative YAML stack offline.
It does not read host profiles or contact the API, even when `--api` or `--host` is set.
Exit `0` means the declared schema and local constraints passed; failures exit `1`.
With `--json`, both outcomes produce a JSON report on stdout.
See [Stack validation](../guides/stacks.md) for the experimental schema and its limits.
`stack register --name NAME`, `list`, `status NAME`, `bind`, and `unbind` manage host-local ownership metadata.
`stack delete NAME --id STACK_UUID` removes an empty registration after matching its exact UUID; bound resources and disks are never deleted.
`stack plan --file YAML [--json]` compares a manifest to explicitly bound resource UUIDs without applying it.
`stack apply --file YAML [--expected-plan PLAN_JSON] [--operation-id UUID] [--allow-stop] [--no-wait] [--timeout SECONDS] [--json]` executes supported changes with durable status.
`stack apply-status NAME --id OPERATION_UUID` reads redacted progress as JSON.
`stack source configure NAME --file SOURCE_JSON --expected-generation N` configures a GitHub source separately from its resource manifest.
`stack source status NAME`, `history NAME`, and `check NAME --generation N` expose read-only exact-commit comparisons.
`stack source sync NAME --generation N [--recover-operation-id UUID]` resolves Git and applies supported changes. A failed/interrupted apply requires its operation ID before fresh recovery.
`stack source pause|resume NAME --generation N` controls periodic checks and opt-in automatic synchronization. See [Git source synchronization](../guides/stack-git-source.md).
See [Native YAML stack apply](../guides/stack-apply.md) for recovery and [lifecycle permissions](../guides/stack-lifecycle.md) for replacement, pruning and disk retention.
These commands use normal host selection; see [Stack ownership and planning](../guides/stack-planning.md) for the full workflow.

| Resource | Commands |
| --- | --- |
| VM | `vm list`, `show VM`, `update VM`, `create`, `run`, `start VM`, `pause VM`, `resume VM`, `stop VM`, `delete VM`, `logs VM`; `VM` is a UUID or a name |
| MicroService | `microservice list`, `get ID`, `create --file JSON`, `update ID --file JSON`, `delete ID`, `deploy ID [--host-port PORT]`, `status ID`, `stop ID`; `--host-port` may be omitted only for services with a domain; see [MicroService](../guides/microservices.md) |
| Deploy | `microservice rollout ID --file JSON`, `releases ID`, `rollback ID --release UUID`, `retry ID`; rollout and rollback accept `--strategy rolling\|blue_green`, `--operation-id UUID`, `--expected-release UUID`, `--no-wait`, and `--timeout SECONDS`; see [Deploy](../guides/deploy.md) |
| Console | `vm console VM` (`terminal` alias) |
| Network | `network list`, `create NAME [--subnet CIDR]`, `delete ID` |
| Image | `image list`, `inspect REFERENCE`, `import REFERENCE`, `import-status ALIAS`, `delete ALIAS` |
| Host profile | `host add`, `list`, `use`, `show`, `remove` |
| Pipe AI | `ai login`, `login-status`, `connect`, `list`, `verify`, `get-default`, `set-default`, `respond`, `disconnect`; see [Pipe AI](../guides/pipe-ai.md) |
| Local MCP | `mcp`; serves typed tools over stdio through the selected REST host |

Resource commands use the selected API for validation and host operations.
Use `--json` for machine-readable resource output.
Success exits `0`; connection and API errors exit `1`.
API errors retain the HTTP status, response body, and request ID.

### OCI import

Inspect the architecture and alias, then start the import on the target host.

```sh
firecrab image inspect alpine:3.24
firecrab image import alpine:3.24
firecrab image import-status alpine-3.24
```

Import runs in the background. Repeat `import-status` until `succeeded` or `failed`.
A failed status exits `1` and includes the last nonempty log line.
See [OCI images](../guides/oci.md) for registry access and import limits.

### Create a VM

`image list` and `image list --json` show installed templates and packages staged on this host.
Only installed templates can create VMs. After a successful import, create the network and VM.

```sh
firecrab image list
firecrab network create app --subnet 172.31.20.0/24
firecrab vm create --name app-1 --template alpine-3.24 --network app
firecrab vm start app-1
firecrab vm pause app-1 --json
firecrab vm resume app-1 --json
```

VM commands take a VM UUID or name; `--network` takes a MicroNetwork UUID or name.
Defaults are one vCPU, 512 MiB RAM, and 2 GiB disk; override with `--cpu`, `--ram`, and `--disk-gb`.
Use `--egress internet|isolated` and `--storage-root ID` for policy and disk placement.
Use repeated `--volume NAME_OR_UUID:/guest/path` options for independent data disks.
Manage them with `firecrab volume list|create|inspect|attach|detach|delete`.
`vm pause` keeps guest RAM, `vm stop` discards it; see [pause and resume](../guides/operations.md#pause-and-resume-a-microvm).
See [Persistent volumes](../guides/volumes.md) for the full workflow.
See [Run and inspect](../guides/oci.md#run-and-inspect) for `vm run`, `--publish`, `--env`, `vm logs`, and `image delete`.

### Change a VM

Use a VM name or UUID. Supply at least one change. A new name or port rule
takes effect while the VM runs. Use the new name in later commands.

```sh
firecrab vm show app-1
firecrab vm update app-1 --name web -p 8080:80
firecrab vm update web -p 8080:3000
firecrab vm update web --unpublish 8080
```

Repeat `-p HOST:GUEST[/PROTO]` or `--unpublish HOST[/PROTO]` to edit more
ports. TCP is the default. Use `/udp` on Linux. A rule replaces the previous
rule for that host port and protocol. The command checks new TCP ports on the
local computer when using the local service. See [who can reach a published
port](../guides/operations.md#connect-to-a-server).

A running or paused VM needs `--restart` for CPU, memory, disk and network
changes. This stops the VM once, writes the changes and waits for startup.
Leave out `--restart` when the VM is off. RAM uses MiB and disk size uses GiB.
The disk can grow only.

```sh
firecrab vm update web --cpu 4 --ram 4096 --disk-gb 32 --address 172.31.20.8 --restart
firecrab network create test
firecrab vm update web --network test,internet=off --restart
firecrab vm update web --network app,address=172.31.20.9 --remove-network test --restart
firecrab vm show web
```

Use `--address` with one network. With several networks, repeat
`--network NAME[,address=IPV4][,internet=on|off]` and `--remove-network NAME`.
Each accepts a name or UUID. Omitted settings stay unchanged. A new attachment
inherits internet access from the primary network. To replace the last network,
specify both `--network NEW` and `--remove-network OLD` in one command.
The service can choose the subnet when you omit `--subnet`.

If a write fails after a stop, the command attempts to start the VM again.
It reports any settings already saved before a port error. Check `vm show`
before retrying. Use `--json` to read the resulting VM in a script. The JSON
can include environment values. Keep it out of logs.

### Console

```sh
firecrab vm console app-1
```

The stream includes up to 256 KiB of backlog, then live serial output.
Ctrl+C reaches the guest; Ctrl+] detaches without stopping it.
`exit` ends the login session and exits the client successfully while the VM keeps running.
Local terminal settings are restored on exit and errors.
The console requires a running VM.

## Local service commands

`firecrab service` controls native systemd on Linux and managed Debian on macOS/Windows.
Use the [macOS](../getting-started/macos.md#service-commands) or [Windows](../getting-started/windows.md#service-commands) command table for managed services.
Use [service dev](../development/micromanager.md) to deploy source-built API/helper binaries.
`firecrab service dev --port 8098` selects the development dashboard port (default 8080).
Development start/restart controls reuse the saved port; the API port stays unchanged.
Git-linked worktrees use [independent development instances](../development/worktree-dev.md).
Backend API/resource ports are allocated and saved separately from the manual dashboard port.
Linux `service dev` uses a private Docker runtime from both primary and linked checkouts.

On macOS and Windows, lifecycle controls have separate scopes:

| Commands | Scope |
| --- | --- |
| `firecrab service start` / `stop` / `restart` | The management VM and its resident host service |
| `firecrab service dev start` / `stop` / `restart` | The selected checkout's development backend and dashboard |
| `firecrab service dev clean` | Restore that environment's release, remove development files, and clear its dashboard state |

Non-development service controls retain their primary scope, even inside a linked worktree.
General VM/API commands do not automatically select the worktree API.
Pass the development command's printed API URL with `--api URL`.
Docker `dev clean` and `--restore` preserve its named data volume and runtime resources.

## Pipe ingress and tunnel

`pipe` manages Nginx routing and the optional Cloudflare Tunnel connector.
It operates on the local Linux host or the managed macOS/Windows guest.
It does not select a remote API through `--host`.

```sh
firecrab pipe install
firecrab pipe render --config pipe.json
firecrab pipe apply --config pipe.json
firecrab pipe status
firecrab pipe disable
```

On Linux, install/apply/disable require root.
On macOS and Windows, run them without host sudo.
See [Pipe ingress and tunnel](../guides/pipe.md) for Nginx installation, manifest fields, dashboard controls, and reload behavior.

## Linux host diagnostics

These commands inspect the Linux machine where the CLI runs.
They cannot diagnose a remote host selected by `--host`.

```sh
firecrab doctor
firecrab doctor --json
firecrab doctor --digest
firecrab info --json
firecrab status --json
```

`doctor` prints a summary plus failed/skipped checks; passing checks stay silent.
Any failed check returns nonzero.

| Check | Verifies |
| --- | --- |
| `kvm` | Read/write access to `/dev/kvm` |
| `firecracker` | Runtime binary and version |
| `ip_forward` | IPv4 forwarding enabled |
| `nft` | Firecrab nftables table |
| `dnsmasq` | Serving process for every bridge |
| `helper_socket` | API account can reach the helper |
| `ufw` | DHCP, DNS, and forwarding permitted |
| `data_root` | One reachable database |
| `images` | An installed guest rootfs. If skipped, run `firecrab image import alpine:3.24` |
| `image_install_tools` | `tar` and `zstd` |
| `selinux_domain` | Services are outside systemd's `init_t` domain |
| `registry_egress` | API account access to Docker Hub, the enabled kernel catalog and any configured image mirror |
| `reflink` | Image and configured disk roots share a filesystem |

`info` reports `version`, `prefix`, `datadir`, `confdir`, `unitdir`, and `apiBase`.
Path defaults follow the installer and the same-named environment overrides.
`status` reports systemd service states plus `/api/host`; it still prints service states when the API is down.
An unavailable API produces `host: null` with `hostError`.

## Updates

Use `firecrab update --check` to check for a release.
Run `firecrab update --apply --app` as a normal user to include the desktop app.
Finish terminal and AI work before you update.
See [Update options and JSON events](updates.md).

### Linux updates

On a server, run `sudo firecrab update --apply`.
See [Linux installation and release settings](updates.md#linux-updates).

## Related

- [API](api.md)
- [SSH keys](../guides/ssh-keys.md) with `firecrab ssh-key`
- [Operations](../guides/operations.md)
- [Build from source](../../CONTRIBUTING.md#run-from-source)

## Warm pools

| Command | Endpoint |
| --- | --- |
| `firecrab pool list [--json]` | `GET /api/pools` |
| `firecrab pool create --name NAME --template ALIAS --network UUID --min-ready N --max-size N [--lease-ttl SECONDS] [--cpu N] [--ram MIB] [--disk-gb GIB] [--egress internet\|isolated] [--storage-root ID] [--json]` | `POST /api/pools` |
| `firecrab pool show POOL [--json]` | `GET /api/pools/{id}` |
| `firecrab pool update POOL [--min-ready N] [--max-size N] [--lease-ttl SECONDS] [--json]` | `PATCH /api/pools/{id}` |
| `firecrab pool delete POOL [--json]` | `DELETE /api/pools/{id}` |
| `firecrab pool acquire POOL [--idempotency-key KEY] [--json]` | `POST /api/pools/{id}/acquire` |
| `firecrab pool leases POOL [--json]` | `GET /api/pools/{id}/leases` |
| `firecrab pool release POOL LEASE_ID [--json]` | `DELETE /api/pools/{id}/leases/{leaseId}` |

`POOL` is a pool UUID or name. `pool acquire --idempotency-key KEY` makes a retry return the same
lease instead of a second VM; the printed lease names the `firecrab vm console` command for its VM.
See [API: Pools](api.md#pools) for sizing, TTL, and release rules.

Pool acquire always sends an idempotency key. If `--idempotency-key` is omitted, the CLI generates
one. On failure it prints a retry command with that key; use it to recover the same lease.

## AI Sandbox

`firecrab sandbox` uses the shared durable Sandbox REST lifecycle. See the [AI Sandbox guide](../guides/ai-sandbox.md#cli-and-local-stdio-mcp) for model verification, project/task JSON, cancellation, review and selected-file apply. `firecrab mcp` exposes the corresponding `sandbox_*` tools. Operator-only `sandbox get-access`, `set-access`, and `revoke-access` manage [host resource grants](../guides/sandbox-access.md) through the same API.

## Controller services

`firecrab cluster service` provides `create`, `update`, `stop`, `list`, `show`, `reconcile` and `operations`.
Mutations require `--idempotency-key`. Update and Stop also require `--expected-generation`. Create and Update read `--file service.json`.
See [controller services](../guides/multihost.md#controller-services) for examples.
