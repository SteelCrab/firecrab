# Independent service data plane

The data-plane slice of [#335](https://github.com/SteelCrab/firecrab/issues/335) adds independent Nginx PipeIngress and cloudflared PipeTunnel systemd units.

```text
Public domain or Quick Tunnel URL → Cloudflare connector / public ingress
  → firecrab-ingress.service (Nginx) → app in a MicroVM
```

The API manages configuration. systemd owns Nginx and each tunnel connector. API stop/restart does not stop those units. They start at boot after an explicit
apply and restart after failure. They have no API `PartOf`, `BindsTo`, or
`Requires` dependency. Stopping the whole host or management VM interrupts traffic.

VM continuity still requires a compatible VM shim protocol from #123. Startup reconciliation stops incompatible shims. This does not guarantee traffic across
incompatible VM protocol upgrades.

This slice routes to existing reachable app addresses. The MicroService model,
app deployment automation, secret store, and automatic VM replacement are separate
#335 work.

## Public address connections

An existing public domain or a generated Quick Tunnel URL connects to the local
Nginx ingress. Nginx applies the saved domain/path routes and app pools.
[Public address setup](public-addresses.md) covers direct DNS with an existing
public ingress and real Cloudflare Tunnel setup for the private listener.

## Requirements

- Linux with systemd 247 or later. On macOS/Windows, a running managed Linux guest.
- Matching Firecrab API, helper and CLI builds.
- The bundled `firecrab-ingress` engine, built from pinned Nginx and PCRE2 sources
  and installed in `$FIRECRAB_LIBDIR` (default `/usr/local/lib/firecrab`).
  No OS Nginx package or compiler is required. `apply --nginx` remains an explicit
  override for operators who manage their own engine.
- Reachable app ports. Existing VM port forwards can provide loopback upstreams
  such as `127.0.0.1:18081`.
- For temporary public access, a reachable Cloudflare Quick Tunnel connection.
  A Cloudflare account, API token, and domain are not required.
- Existing locally managed named tunnels remain compatible through CLI manifests.
  Omit `tunnel` and `quickTunnel`, and leave `quickTunnels` empty, for ingress-only operation.

The public-origin listener is HTTP on loopback, on port >= 1024. Public TLS terminates at Cloudflare. Deployment-owned `.internal` routes use separate
MicroNetwork gateway listeners on port 80 with source-subnet and security-group checks. These private hosts are excluded from public tunnel configuration.
See [internal service addresses](internal-service-routing.md).
Direct public HTTPS remains separate work.

## Install and configure

```sh
# Linux: the normal host install already includes firecrab-ingress.
# Install the optional Cloudflare connector when using tunnels:
sudo firecrab pipe install

# macOS/Windows: the host bundle in the managed guest includes the engine.
firecrab pipe install
```

`pipe install` checks the bundled ingress engine and downloads the pinned cloudflared
release. It verifies SHA-256 before replacing the executable and skips unchanged verified downloads. Installing does not start Firecrab traffic units or apply
routes. `install.sh --with-pipe` also installs the connector during host setup.

Cloudflared versions and release digests are in
[pipe-engines.json](../../packaging/pipe-engines.json). Run `pipe install` explicitly
to update the connector. Firecrab host releases update the bundled ingress engine.
Firecrab uses its own Nginx config and unit. It does not edit the host's nginx.conf.

### Building the bundled engine

Release builds run `scripts/build-ingress.sh OUTPUT_DIR` on each Linux architecture
with `musl-tools`, a C toolchain, Python 3 and curl. The source versions and SHA-256
digests are pinned in `packaging/ingress-sources.json`. Nginx and PCRE2 are linked
statically with musl; the build rejects a dynamic executable. HTTPS terminates at
the tunnel, so OpenSSL is not included. Compression is left to the application.
The engine retains the rewrite, map, proxy and upstream modules used by Pipe.
It includes the HTTP/2 module for private clients. The ingress unit grants only
`CAP_NET_BIND_SERVICE` so its dynamic user can bind private gateway port 80.

The host bundle includes `firecrab-ingress` and an `ingress/` attribution directory
with upstream licenses and source identities. Source installs must build these beside the API, helper and CLI before running `install.sh --bin-dir`.
`firecrab service install` on Linux invokes the same host installer.
Routes remain in `$CONFDIR/pipe` across engine replacement. An engine update replaces the on-disk executable; an already-running master keeps its old version
until an explicit ingress restart. Plan that restart when updating the engine.

For an existing installation whose old self-update helper does not know about the
ingress bundle, rerun the new host installer once to install the engine and notices.
Applying routes then switches the unit to the private engine; switching an active
unit from an external nginx requires the existing disable/apply procedure.

Source development builds and stages the same private engine. Restoring the
release API/helper preserves a source engine still referenced by the ingress unit,
so Pipe can continue running independently. Disable and apply with the release CLI
to move that unit back to the release engine.

Copy [the manifest example](../../packaging/pipe.example.json). Set the hostnames,
app addresses, and optional tunnel UUID and credentials file. Relative credential
paths resolve beside the manifest.

```sh
# Render without changing services.
firecrab pipe render --config pipe.json
firecrab pipe render --config pipe.json --tunnel

# Linux: validate, persist config, enable/start units and apply routes.
sudo firecrab pipe apply --config pipe.json
firecrab pipe status
sudo firecrab pipe disable
```

On macOS/Windows, run apply/status/disable without host sudo. The native CLI
reads the manifest and credential file, then streams them through stdin to the
managed guest over SSH or WSL. Executable overrides refer to guest paths.
`firecrab service dev` builds and installs the matching guest CLI.

`pipe status` shows a table with the Nginx and Cloudflare Tunnel runtime states,
PIDs, and executable availability. An installed connector can be available while
its tunnel is not configured. Status works without the API and does not read
the protected manifest. Read saved routes with `GET /api/pipe`.

## Manage routes and tunnels

Use `GET /api/pipe` to inspect the current configuration and service states.
Apply a manifest with `PUT /api/pipe`. Use `POST /api/pipe/service` for lifecycle changes.
Start and restart are unavailable until the service has saved configuration and
its executable is installed. Start is unavailable while already active. Stop is
unavailable while inactive. Lifecycle actions are unavailable during a transition.
The service controls retain saved routes and tunnel credentials.

Removing the last explicit route removes that domain/path forwarding. App-target
Quick Tunnels retain their separate app pools. A domain referenced by a
route-target tunnel must retain at least one route.
Use `POST /api/pipe/quick-tunnels` for temporary connectors. A route group with only `/api` can return 404 at its root.
For a stable public address, configure a named tunnel with a scoped token and a saved route.
Named tunnels can run alongside Quick Tunnels.

The API uses the authenticated helper socket for apply, inspect, service control, and disable.
API requests cannot supply executable paths or arbitrary commands.
The helper invokes the matching root-owned CLI. This keeps API and CLI operations
on the same validation, persistence, reload, and rollback path.

| Endpoint | Action |
| --- | --- |
| `GET /api/pipe` | Saved manifest, engine availability, unit states, and Quick Tunnel list with current URLs |
| `PUT /api/pipe` | Apply `{config, credentials}`; null credentials retains the saved file |
| `POST /api/pipe/quick-tunnels` | Create or edit `{id, name, target}` while retaining other definitions |
| `DELETE /api/pipe/quick-tunnels/{id}` | Stop and remove one Quick Tunnel |
| `POST /api/pipe/quick-tunnels/{id}/service` | Start, stop, or restart one Quick Tunnel |
| `POST /api/pipe/service` | Request `{service: "ingress" or "tunnel", action: "start", "stop" or "restart"}` for one unit |
| `POST /api/pipe/disable` | Stop traffic units and retain saved config |

The helper accepts manifests and requests of up to 48 KiB.

## Database connections

Use `POST /api/pipe/databases` to connect a local MySQL or PostgreSQL database,
Supabase or Amazon RDS. See [Database connections](pipe-databases.md) for
URI formats, TLS, table browsing and preview limits.

## Routing and reload

Hosts are lowercase literal DNS names. `/api` matches `/api` and `/api/users`,
but not `/apiculture`. Nginx selects the longest matching path. Original request
paths and queries are forwarded. Unknown hosts and unmatched paths return 404.
WebSocket upgrade headers and forwarded client addresses are preserved.

Nginx uses round-robin across each route's app addresses. Passive checks remember
failed connections, timeouts, and configured 5xx responses. `max_fails=1` and
`fail_timeout=30s` exclude a failing peer without involving the API. A single-peer
upstream has no alternative and Nginx ignores passive exclusion for that case.
Periodic active HTTP health checks are not provided by this OSS Nginx slice.
The former Caddy `healthPath` field is not accepted.

Apply validates the candidate before changing files. It writes config atomically,
then asks systemd to reload Nginx. Nginx replaces workers while keeping its master
PID and processing existing requests. A private Unix status endpoint confirms
that the new generation was accepted. A failed apply restores persisted config
and enabled states. The CLI reports any rollback failure. Old workers have a
five-minute shutdown limit for long-lived connections.

Changing only app addresses or routes under existing named tunnel hostnames keeps
the connector PID. Updating a Quick Tunnel target or its referenced paths reloads
Nginx without changing that connector's URL. Each list entry uses its own systemd
unit. Removing an entry stops only that connector. Listener or connector changes
can interrupt connections. Named tunnel credentials remain managed separately. Disable first before
changing the Nginx executable path or config directory of an active pipe.

## Credentials and operations

Non-secret Nginx config is root-owned and readable by its dynamic service user,
so reload reads the latest file. The saved manifest is root-only. Tunnel secrets
live in `$CONFDIR/pipe/secrets` with directory mode 0700 and file mode 0600.
systemd passes the connector its credentials through `LoadCredential`. Secrets
are not placed in command arguments. The local status socket only returns a generation hash. Its runtime directory
is searchable but cannot be modified by other users. Nginx temporary files remain
private. A directory bind gives Nginx read-only access to its route config while
retaining the installed config directory permissions. Apply and disable share a host lock.

For an existing locally managed named tunnel, the CLI still accepts account
credentials and DNS routes prepared separately.

```sh
cloudflared tunnel login
cloudflared tunnel create firecrab-services
cloudflared tunnel route dns <tunnel-uuid> app.example.com
sudo journalctl -u firecrab-ingress -u firecrab-tunnel -b
```

The credential's `TunnelID` must match `tunnel.id`. Linux service restart,
reinstall, and self-update operate on API/helper units and preserve traffic units.
Native `service dev restart` restarts only the guest API/helper. Whole management
VM restart interrupts traffic. Linux uninstall removes pipe units and managed
cloudflared binaries. Saved config remains until purge. OS Nginx and external
executables are not removed.

## Validation

- `test-pipe-runtime.py`: real Nginx domain/path boundaries, request distribution,
  passive failure exclusion, multiple isolated Quick hosts, cloned route paths,
  target update/removal, public Host/HTTPS forwarding, and in-flight reloads.
- `test-pipe-cli.py`: real systemd apply, stdin bundles, rollback, connector lifetime,
  private credentials, tunnel removal, and disable. Tunnel connections use a fixture.
- `test-pipe-api.py`: real unprivileged API → helper → CLI → Nginx, traffic and stable
  ingress PID across actual API stop/restart, persisted routes, individual ingress
  stop/start/restart, and API disable.
The privileged scripts refuse existing Firecrab traffic units and require a
disposable host. Actual public Quick Tunnel connectivity still needs acceptance with external
HTTPS requests. These local tests do not claim that external connection.

References: [Nginx reload](https://nginx.org/en/docs/control.html),
[Nginx upstreams](https://nginx.org/en/docs/http/ngx_http_upstream_module.html),
and [locally managed Cloudflare tunnels](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/local-management/).

## Pipe Registry

Use `POST /api/pipe/registry-transfers` to pull OCI images from Docker Hub, GHCR or Amazon ECR.
See [Pipe Registry](pipe-registry.md) for logins, transfers, and its API.
