# Publish apps and Nginx routes with Quick Tunnels

Cloudflare Quick Tunnel creates temporary HTTPS addresses such as
`https://random-name.trycloudflare.com`. A Cloudflare account, API token, and
personal domain are not required. The address changes when its connector is
started again. See [Cloudflare Quick Tunnels](https://developers.cloudflare.com/tunnel/get-started/quick-tunnels/).

Firecrab manages a list of tunnels. Each entry has a name, a target, its own
connector service, and its own current URL.

## Requirements

- A running Firecrab Linux host or managed guest with the bundled ingress engine.
- For VM app targets, running VMs with IPv4 addresses and registered TCP ports.
- For Nginx route targets, a saved domain/path route group.
- Outbound access for Cloudflare Tunnel. Firecrab installs its pinned,
  checksum-verified cloudflared connector if it is missing.

On macOS and Windows, the connector runs inside the managed Linux guest.

## Manage connectors

Use the API below to provision or manage independent Quick Tunnels. Each has a
name, target, unit and temporary public URL. Saving an existing ID changes only
that connector. Omitting the ID creates one. Targets are VM app addresses or a
saved Nginx hostname. A route group must retain at least one saved path while
referenced by its connector.

Stop/start/restart operate on one saved connector. Starting it again changes its
temporary URL. Other connectors and Nginx routes remain.

Fixed `*.firecrab.dev` addresses are no longer available. After the update the
helper deletes the connectors that earlier releases made for them; connectors
that you made stay. If a `Firecrab: NAME` connector is still in this list, the
cleanup could not finish. Remove it with `DELETE /api/pipe/quick-tunnels/{id}`.

## Troubleshooting

| Result | Action |
| --- | --- |
| Target is invalid | Supply a name and running app ports or a saved route domain. |
| No VM targets | Check VM state, IPv4, TCP ports and API availability. |
| No route domains | Save an Nginx domain and path before using a route target. |
| Base link returns 404 | Append a path listed for that route domain, such as `/api`. |
| No URL yet | Read the connector state with `GET /api/pipe` and check its logs. |
| Cloudflare rate limited URL creation (HTTP 429) | Wait for automatic retries. Send the `stop` action to pause retries. |
| Old link fails after restart | Read the new `publicUrl` with `GET /api/pipe`. |
| Removing a domain is rejected | Change or delete tunnels targeting that domain first. |

Failed provisioning retries start after 60 seconds. On systemd 254 or later,
the delay increases to at most 15 minutes. Older systemd versions use the
60-second delay.

## API

| Endpoint | Request | Result |
| --- | --- | --- |
| `POST /api/pipe/quick-tunnels` | `{id: null, name, target}` | Create an entry with a generated UUID |
| `POST /api/pipe/quick-tunnels` | `{id, name, target}` | Update that entry |
| `DELETE /api/pipe/quick-tunnels/{id}` | None | Delete that entry |
| `POST /api/pipe/quick-tunnels/{id}/service` | `{action: "start", "stop" or "restart"}` | Control that connector |

An app target is `{type: "apps", upstreams: ["VM_IP:PORT"]}`. A route target is
`{type: "routes", host: "pipe.test"}`. These operations use the server's saved
configuration and retain unrelated tunnels and routes.

`GET /api/pipe` includes `quickTunnels` entries with their name, target, unit
state, and current `publicUrl`. A URL can be null while it is being issued.
An optional `error` contains a sanitized provisioning failure for the current
connector invocation. Stopped connectors do not retain earlier failures.
The saved manifest stores definitions in `config.quickTunnels`. The legacy
`quickTunnel` field remains compatible.

The endpoints use the existing authentication, origin controls, and fixed helper
operations. Check external HTTPS access separately for each generated URL.

## Use a stable Cloudflare domain

A regular Cloudflare Tunnel publishes saved Nginx routes under a domain you own.
Its address stays the same across restarts. Quick Tunnels can run alongside it.
If a legacy `quickTunnel` is still configured, save its target with the
[Quick Tunnel API](#api) first. Migration changes the temporary URL.

1. Register your domain in Cloudflare and complete nameserver activation.
2. Save an Nginx route for an unused hostname such as `app.example.com`.
3. Create a scoped token with Account / Cloudflare Tunnel / Edit, Zone / DNS / Edit,
   and Zone / Zone / Read. Keep it out of command lines and logs.
4. Use the zones request below to find the zone ID.
5. Send the connect request with that ID, the hostname and the saved configuration.
   Firecrab creates a tunnel and DNS record, installs the verified connector if
   needed and checks its connection. It preserves existing DNS records.
6. Wait for DNS to become available, then open the HTTPS address.

Only the connector credentials remain on the Linux host.
See [Cloudflare setup](https://developers.cloudflare.com/tunnel/get-started/).
Use `POST /api/pipe/service` with `service` set to `tunnel` and `action` set to
`start`, `stop` or `restart`. Disconnecting removes local credentials and
the regular connector unit. Nginx routes and Quick Tunnels stay in place.
Manage the remote Cloudflare DNS and tunnel records separately.

`POST /api/pipe/cloudflare/zones` lists available domains using `{apiToken}`.
`POST /api/pipe/cloudflare/connect` accepts `{apiToken, zoneId, hostname, config}`.
The helper retains the latest saved listener, unrelated routes, and Quick Tunnels.
`POST /api/pipe/cloudflare/disconnect` removes only the local regular connector.
The setup endpoints retain authentication and origin checks while allowing their
bounded installation and provider operations to complete.

Real account and owned-domain acceptance checks require a user-provided token.
Automated tests use provider fixtures and do not create resources in user accounts.
