# Kernels

Firecrab downloads prebuilt guest kernels from `https://registry.firecrab.dev/kernel/catalog.json`.
The catalog supplies versions, architecture, package checksum, publication date, and EOL status.
**Manage → Kernels** lists the three newest published versions for the host architecture.
Locally installed versions remain visible for rollback.
Versions are read from the catalog, not hardcoded in the application.

## In the window, browser or terminal

Find **Kernels** under **Manage**, below **Sandbox images**. You can also search for “kernel”.
The play button shows how Firecrab loads and restores a kernel.
Each row lists the sandboxes using that version. An arrow marks a selection for the next start.
The last row groups sandboxes that use the kernel supplied by their Linux distribution.
If the service is too old to make changes, you can still read its list.

On a sandbox overview, choose **Update to** beside **Kernel**, below **Disk**.
For a running sandbox, choose **At next start** or **Update now**.
A stopped sandbox gets the new version at its next start.
You can cancel during the download. Once the restart begins, wait for the startup check.
In the terminal press `+` to start, `p` to defer, `y` to confirm or `Esc` to cancel.
If a newer kernel provides missing container features, **Update kernel** opens the same controls on the containers page.

Use **Update** on a version row to update its sandboxes.
**Update all** covers all eligible sandboxes. Check the names before confirming a restart.
Automatic updates are on by default. The switch below the list changes the setting for the service.
Use **… → Delete** on an unused version or **Clean up unused kernels** below the list.
Firecrab keeps kernels that an image or sandbox still needs.
An offline list has no **Newest** label. Only verified installed kernels can be selected offline.

After a rollback, **Show why** opens the log of the failed start. You can retry the same version manually.
To see the ordinary console output at any time, choose **… → Show the log** below **Restart** on the sandbox.

## Update a sandbox from the command line

Firecrab supplies the kernel from the host each time a sandbox starts.
Installing a kernel in the guest does not change the file that Firecrab boots.
Check the version used on the last successful start and choose when to switch.

```sh
firecrab vm show dev
firecrab kernel list
firecrab kernel update dev
firecrab kernel update dev --restart
```

The first update downloads the newest supported release and marks it for the next start.
The second restarts a running sandbox to apply it now.
A restart closes terminals and stops programs and containers. Save your work first.
The sandbox keeps its disk, files, network settings and image.
A stopped sandbox stays stopped until you start it.

Automatic updates are on by default. Use `firecrab kernel auto off` to turn them off.
An explicit choice takes priority for one start. Otherwise Firecrab tries the newest
verified installed release if it is newer than the current one. It skips releases
marked end-of-life. If the registry has a newer release, Firecrab downloads it
in the background after the sandbox starts. The next start can use it.
Pausing and resuming keep the same running kernel.

Only user sandboxes with a Firecrab-managed kernel can switch.
Stacks, service-owned machines, distribution kernels and custom kernels keep their image settings.

## Command reference

```sh
firecrab kernel list [--json]
firecrab kernel update NAME... [--restart] [--version V] [--json]
firecrab kernel update --all [--restart] [--version V] [--json]
firecrab kernel auto [on|off]
firecrab kernel delete VERSION...
firecrab kernel delete --unused
```

`list` shows versions, size, use and sandbox names. Distribution kernels appear last.
JSON includes `kernels`, `distribution` and `autoUpdate`.
`auto` without an argument prints the current setting.
`update` selects the newest supported release unless you specify a version.
A downgrade requires an installed version. With `--restart`, running sandboxes
restart one at a time. Save your work first. Other sandboxes use the selection
at their next start. `--all` skips sandboxes with a fixed kernel.

`update --json` prints one object per line. Steps are `download` (with
`downloadedBytes` and `totalBytes`), `restart`, `check`, `done`, `back` or `failed`.
A `done` event with `next: true` marks a pending change. `changed: false` means
there was nothing to update. A rollback, failure or unsupported service exits
with status 1. If nothing changes, the command exits with status 0.
Ctrl+C cancels only a download started by this command. During a restart,
Ctrl+C lets the current sandbox finish and skips the remaining sandboxes.
The command prints a notice on standard error, including with `--json`.
Press Ctrl+C again to exit immediately with status 130.
The service continues a start it has already accepted.

`vm show NAME` includes the current and pending kernels. `vm start` and `shell`
report a rollback. Read the rejected kernel's console with
`firecrab vm logs NAME --refused-kernel`.

## If a kernel fails to boot

Firecrab waits for the guest to report that its network is ready. If the new guest
ends first or never reports readiness, Firecrab stops that attempt and tries the
previous kernel once. This can take two startup waits. After a successful rollback
automatic updates skip the rejected version. You can inspect the failed boot,
retry it explicitly or choose another installed release.

```sh
firecrab vm logs dev --refused-kernel
firecrab kernel update dev --version 7.3.11 --restart
firecrab kernel update dev --version 7.3.7 --restart
```

If both attempts fail, inspect `firecrab vm logs dev` for the second attempt.
The pending selection stays in place. A host disk or network setup failure stops
the start immediately. Firecrab does not mark that kernel as rejected.

## Installation

Choosing a kernel update downloads the package if needed. The progress bar shows
the bytes received and the total size when available.

Start an installation with POST. Poll the same path with GET to track package resolution, download, verification and extraction.

The API supports concrete catalog versions and the `stable` alias.

```sh
curl -s http://127.0.0.1:5523/api/kernels
curl -s -X POST http://127.0.0.1:5523/api/kernels/stable/install
curl -s http://127.0.0.1:5523/api/kernels/stable/install
```

The POST returns `202`. GET returns status, log, timing, and download bytes.
After reconnecting, resume polling the existing installation.

Installation verifies the compressed package SHA256, image architecture, and built-in runtime drivers.
Vsock drivers are required for VM terminal communication.
Packages with missing or modular required drivers are rejected before publication to the local cache.
No compiler, source download, initrd, or guest module installation is required.

Each successful installation stores an image, its `.config`, and a `.json` receipt.
The receipt records package URL, package SHA256, upstream source SHA256, image SHA256, and architecture.
Previously verified native builds and pinned legacy kernels remain usable.
The image keeps its original kernel as a fallback for sandboxes created from it.

## Containers in OCI guests

Firecrab kernel 7.3.7 revision 2 includes OverlayFS, FUSE, file-backed EROFS,
bridges, veth pairs, IPv4 and IPv6 nftables, NAT, namespaces, seccomp filters,
and cgroup controllers. These features work without a guest module directory.
At each boot the OCI script mounts cgroup v2 at `/sys/fs/cgroup` if the kernel
supports it and the mount point is free. This preserves mounts from systemd
and OpenRC. Check `/proc/mounts` and `/sys/fs/cgroup/cgroup.controllers`
inside the guest before setting container limits.

The installed kernel cache uses the upstream version. A verified copy of
7.3.7 revision 1 can still satisfy a request for 7.3.7. Check the package URL
for `/7.3.7/r2/` or use a newer version with the container features.
Use `firecrab kernel update NAME --restart` to change an eligible sandbox independently.
Changing the kernel assigned to the image itself still requires the image to be unused.

## Registry and offline operation

`FIRECRAB_KERNEL_BASE_URL` selects the kernel registry base URL.
Set it to `none` to disable downloads and use verified cached kernels or an operator override.
The legacy setting `FIRECRAB_KERNEL_RELEASES_URL=none` also disables downloads unless the new setting is explicit.
The old source metadata URL and `FIRECRAB_KERNEL_BUILD_JOBS` no longer control API installations.

The optional `FIRECRAB_IMAGE_BASE_URL` sets a separate mirror for image packages.
Leaving it unset has no effect on kernel downloads.

Registry metadata is cached for five minutes and reused during network outages.
Catalog caches are bound to their registry URL.
A verified installed version can be reused without network access.
OCI import resolves a published kernel or reuses a verified installed fallback.
The operator override `FIRECRAB_OCI_KERNEL_PATH` remains available.

The API includes the following fields.

- `catalogOnline` indicates whether registry metadata was available at the last refresh.
- `installSource: "registry"` identifies the prebuilt installation path.
- `publishedAt` is the registry package publication timestamp.
- `releasedAt`, when present from an older service, is the upstream release date.
- `packageUrl` and `packageSha256` identify the registry archive.
- `imageSha256` identifies the installed kernel image.

## Cancellation and deletion

`DELETE /api/kernels/{version}/install` requests cancellation.
The job remains `running` with `cancelling: true` until temporary files are removed.
Its final status is `cancelled` unless the short final publication already completed.

`DELETE /api/kernels/{version}` stops an unfinished installation and removes that version's managed files.
It preserves other versions and manually named files.
Deletion returns `409 in_use` for an image pin, a sandbox’s current or pending kernel, or a boot in progress.
Use `firecrab kernel delete --unused` to remove unused installed kernels.
Deleting an image does not remove the independent kernel cache.

## Related

- [Images](images.md)
- [OCI images](oci.md)
- [API](../reference/api.md)
- [Operations](operations.md)
