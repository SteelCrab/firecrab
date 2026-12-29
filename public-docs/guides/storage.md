# Storage

A MicroStorage is a named host directory for VM disks, optionally on a separate mounted device.
Firecrab does not partition, format, or mount host devices.
It can create ext4 image files for [persistent data volumes](volumes.md).
Paths belong to the API host: native Linux or managed Debian on macOS/Windows.

## Register and select

The app has no screen for storage locations. Use `GET /api/micro-storages` to list them and `POST /api/micro-storages` to register a directory.

Inspect available roots and mounted filesystems:

```sh
curl -fsS http://127.0.0.1:5523/api/storage
curl -fsS http://127.0.0.1:5523/api/storage/devices
```

Register an absolute directory and use its returned ID as VM `storageRoot`:

```sh
curl -fsS -X POST http://127.0.0.1:5523/api/micro-storages \
  -H 'Content-Type: application/json' \
  -d '{"name":"fast","path":"/mnt/fast"}'
```

The API checks free space before disk preparation.
VM requests accept registered IDs, not arbitrary host paths.
Fixed roots can also be configured with `FIRECRAB_STORAGE_ROOTS='local=data:fast=/mnt/fast'`.
The default root is `data/` under the API working directory.

## Reassign or delete

Storage can change only while a VM is inactive and has no prepared disk.

```sh
curl -fsS -X PUT http://127.0.0.1:5523/api/vms/VM_ID/storage \
  -H 'Content-Type: application/json' \
  -d '{"storageRoot":"STORAGE_ID"}'
```

An existing rootfs returns `409`; Firecrab does not move prepared disks between pools.
A pool cannot be deleted while a VM uses it or it contains data volumes.
Deleting a pool does not unmount or format its filesystem.

## Installed MicroVM state

A default Linux installation uses this layout:

```text
/var/lib/firecrab/
  data/
    firecrab.db                  resource records
    firecrab.db-wal, -shm        SQLite WAL companion files
    volumes/<volume-id>/data.ext4 independent persistent data disks
    vms/<vm-id>/
      vm.lock
      d/<generation>.ext4       persistent writable disk
      d/<generation>.unrecorded evidence of an unclean shutdown
      r/<runtime-id>/           per-start configuration, sockets, console, exit
      ssh/                      per-VM SSH keys
  images/
    .templates.json             template registrations
    kernel/, rootfs/            source artifacts
    .packages/                  staged archives and job scratch files
    .microboot/                 builder boot assets
    .oci/                       verified blob, layer, toolbox, and kernel caches
```

SQLite stores lifecycle, resource settings, leases, disk generations, shell pins, and forwarding rules.
Guest filesystems live in ext4 files, outside SQLite.
Selecting another storage root changes VM artifact placement; the database stays in the data directory.
Disk generations survive stop/start; each start has a new runtime directory.
Replacing a source image does not change existing VM disks.

OCI caches keep raw registry bytes separate from verified decoded layers and rehash entries before reuse.
Managed kernels are shared with OCI import and image pairing; remove them through [Kernels](kernels.md).
Metadata-only OCI inspection does not fill the caches.

Inspect installed records with:

```sh
sudo sqlite3 /var/lib/firecrab/data/firecrab.db \
  'SELECT id, name, state, storage_root, disk_generation FROM vms;'
```

## Disk creation

New disks use a copy-on-write reflink when available, otherwise a byte copy.
The resulting disk contents are identical.
Reflinks require XFS or Btrfs on the host and cannot cross filesystems.
Keep source images and VM storage on one filesystem to use them.
`firecrab doctor` checks default/environment roots for a split layout, but not API-registered pools.

## Guest flushes

Root disks of VMs that a user or a stack created use Firecracker's `Writeback` cache setting.
A `sync` or `fsync` in the guest then waits until the host has written the data to its disk.
Programs that flush after many small writes run slower than without it.
Root disks of database, service, queue, image build, cluster, and AI environment VMs do not wait.
A VM gets the setting at its next start.

## Backup and retention

For a consistent offline backup, stop workload VMs first, then stop the API.
VMs survive API stops, so stopping only the API leaves their disks writable.
Back up these together:

- SQLite database and any WAL companion files.
- Every storage root containing VM artifacts.
- Image directory and `/etc/firecrab/api.env`.

If you restore a single root disk by hand, restore the `.unrecorded` file with the same name too.
It tells the next start that the guest was cut off.

A normal upgrade and ordinary uninstall preserve data and configuration.
`--uninstall --purge` deletes the configured data directory, including default-root disks.
See [Operations](operations.md#uninstall) for the full cleanup behavior.

## Related

- [Installation paths](../getting-started/installation.md#default-linux-paths)
- [Architecture](../reference/architecture.md#persistent-and-runtime-state)
- [Troubleshooting](troubleshooting.md)
