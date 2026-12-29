# Images

An M2Image is a kernel and rootfs template for new VM disks.
Only installed images can create VMs.

## Sandbox images in the app

Open **Manage** → **Sandbox images** in the window, browser or terminal.
Select **Add** and choose a distribution or enter a registry address.
The download row shows progress, speed and, when the speed is steady, time left.
After downloading, Firecrab unpacks the layers and builds a disk.
Use **Try again** if the download stops.

The **…** menu creates a sandbox with the selected image. It also shows why
an image is still in use. Images with the same root disk share one row.
Hover over it to see the aliases, kernel and sandbox names. In the terminal,
press Enter on the row. Removing a row removes all its unused aliases.

**Clean up unused images** lists the images for review. The estimate counts
each file once and excludes files needed by other images. If an image comes
into use, Firecrab keeps it and continues with the others.

## Import

Import an OCI image to create a template on this host.

```sh
firecrab image import alpine:3.24 --wait
```

Omit `--wait` to return as soon as the host accepts the job. Check it later
with `firecrab image import-status alpine-3.24`.
After success, `firecrab image list` shows the installed
template `alpine-3.24`. See [OCI import](oci.md) for registry access and limits.

Firecrab verifies image files under `FIRECRAB_IMAGE_ROOT` before use.
Deleting an installed image keeps any staged package. You can reinstall that
package on this host without a mirror.

To use [your own package mirror](../development/image-builds.md), set
`FIRECRAB_IMAGE_BASE_URL` to its base URL and restart the API. Package installation
requires `tar` and `zstd`. No image mirror is configured by default.

[Kernels](kernels.md) must match the host architecture. ARM64 uses the distro
PE32+ `Image`. x86_64 uses ELF `vmlinux`.

## Build a pulled image

List sources with `GET /api/pipe/registry-images` after a [registry pull](pipe-registry.md).
Use the digest-pinned reference with `firecrab image import REF --wait`.
The build reuses verified local blobs. Check the installed alias before creating a VM.

## Register

Register an installed custom image to keep a reusable package in this host's catalog.

```sh
curl -fsS -X POST http://127.0.0.1:5523/api/microregistry/register \
  -H 'Content-Type: application/json' \
  -d '{"alias":"alpine-3.24","version":"1"}'
curl -fsS http://127.0.0.1:5523/api/microregistry/register/alpine-3.24
```

Wait for `succeeded`.
Registration stores a local archive, checksum, and SQLite catalog row.
The registration survives API restarts and stays available offline.
It publishes nothing remotely.
After template deletion, install from the local row to restore its verified package.
See [MicroRegistry contracts](../reference/api.md#microregistry) for collisions and cleanup.

## Bootstrap

MicroBoot builds an image in a temporary VM through the API.
It requires neither Docker nor a host chroot.

| Method | Route | Effect |
| --- | --- | --- |
| POST | `/api/images/{alias}/bootstrap` | Start |
| GET | `/api/images/bootstrap` | Active job or `null` |
| GET | `/api/images/bootstrap/{bootstrapId}` | Progress |
| DELETE | `/api/images/bootstrap/{bootstrapId}` | Cancel and remove builder |

Only one bootstrap can run at a time.
The builder stops before its disk is packaged and is removed after success, failure, or cancellation.
Rocky bootstrap downloads the pinned Container-Base archive without an installed Rocky template.

## Related

- [Guest runtime](../reference/guest-runtime.md)
- [Troubleshooting](troubleshooting.md)
