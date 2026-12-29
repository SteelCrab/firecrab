# Connect public addresses to Nginx

Firecrab connects an existing public domain or a Cloudflare Quick Tunnel URL to
Nginx. Nginx forwards requests to VM apps by hostname and path and balances
requests across the selected apps.

```text
Public domain ─── DNS / Cloudflare Tunnel ─┐
                                         ├→ Nginx → VM apps
Temporary trycloudflare.com URL ──────────┘
```

The steps below cover user-owned public domains and temporary Quick Tunnel URLs.
User-owned domains use the existing Cloudflare Tunnel flow.

## Use an existing domain

1. Read the current configuration with `GET /api/pipe`.
2. Add a route for the full domain, such as `my-app.example.com`.
   Specify a path and the addresses and ports of the VM apps.
   Add more paths as needed. Nginx balances requests across the apps on a path.
3. Send the updated [manifest](pipe.md) with `PUT /api/pipe`.
4. For an existing public ingress, point DNS to that ingress and configure HTTPS there.
   For a private management VM, [connect a Cloudflare domain](cloudflare-tunnel.md#use-a-stable-cloudflare-domain).
5. Open the public hostname with each saved path and check the app response.

Saving a route configures Nginx. It does not by itself create DNS records or make
a loopback listener reachable from the Internet. The Cloudflare setup uses the
real Cloudflare API for domain lookup, tunnel creation and DNS registration.
Existing DNS records are preserved. A real account token and domain permissions
are required for that provider-managed setup.

## Connect VM apps to a temporary address

Use `POST /api/pipe/quick-tunnels`. Set the target type to `apps` for VM ports
or `routes` for a saved domain and its paths. See the [Quick Tunnel API](cloudflare-tunnel.md#api)
for the request format and connector controls.

## CLI and verification

`firecrab pipe status` shows the independent Nginx and connector services. On
macOS and Windows these services run inside the management VM.

A request such as the following checks the Nginx route inside that VM:

```sh
./target/debug/firecrab service shell curl -fsS \
  -H 'Host: my-app.example.com' http://127.0.0.1:8080/
```

This checks routing, not public DNS or HTTPS. Verify the actual public hostname
separately after its DNS and connection path are configured. See the
[Cloudflare and Quick Tunnel guide](cloudflare-tunnel.md) for provider setup and
the [Pipe guide](pipe.md) for unit ownership and traffic continuity.
