# Guest runtime

Firecrab injects guest services during image import and specializes VM disks at start.
Host `/etc/firecrab/api.env` configures the API; guest `/etc/firecrab` contains runtime files.

## Init and boot

OCI imports preserve a supported systemd or OpenRC installation.
Other images use BusyBox init.
The decision is recorded in `/etc/firecrab/init-system`.
Older imported templates retain their previous behavior until re-imported.
See [OCI activation](oci-import.md#guest-activation) for detection rules.

Before a start writes to the disk, the host checks it with `e2fsck -p`, which makes only safe repairs.
If the disk cannot be read after that, the host runs `e2fsck -f -p`.
A start that did not finish its writes leaves a mark next to the disk.
The next start then runs `e2fsck -f -p`, and `e2fsck -f -y` if that refuses the disk.
A used disk gets the same two checks before it becomes larger.
Older versions damaged disks with a linked `/usr/local/sbin`, as in Fedora.
Such a disk gets `e2fsck -f -y` at its first start with this version, also in a new sandbox.
It gets this check again after a start with an older version.

| Guest path | Purpose |
| --- | --- |
| `/etc/firecrab/busybox` | Static utilities; PID 1 only for the fallback init path |
| `/etc/firecrab/rc.boot` | Fallback mounts, metrics, DHCP, readiness, and service startup |
| `/etc/firecrab/rc.console`, `/etc/firecrab/rc.serial` | Fallback / native-init serial console wrappers |
| `/etc/firecrab/dhcp.script` | Apply DHCP address, route, and DNS |
| `/etc/firecrab/services.d/app` | OCI Entrypoint, Cmd, Env, and WorkingDir as a service |
| `/etc/firecrab/services.d/sshd` | Key-only root SSH service |
| `/etc/firecrab/base-packages.ok` | Successful first-boot package-install marker |
| `/etc/firecrab/shutdown`, `/etc/firecrab/rc.shutdown` | Orderly stop, started by the host over SSH |
| `/etc/firecrab/offline-ok` | Present when this start may continue without DNS |
| `/etc/firecrab/guest-files` | Version of the guest files that each start rewrites |
| `/var/lib/firecrab/boots` | One line per start, with the verdict on the shutdown before it |
| `/usr/local/sbin/firecrab-guest-agent` | CPU and memory sampling |
| `/usr/local/sbin/firecrab-console-resize` | Host-only vsock requests to update ttyS0 dimensions |

Native init owns mounts and service supervision.
BusyBox uses `/etc/inittab` to run boot setup once and respawn the console.

In a BusyBox guest, a package can bring its own `/sbin/init`.
`systemd-sysv` does this, and many desktop packages need it.
When `/sbin/init` leads to systemd or is missing, each start puts Firecrab's init back.
Any other init stays.
So systemd does not run in such a VM.
To use systemd, import an image that has it.

Both init paths publish one network result on the console:

| Marker | Meaning |
| --- | --- |
| `FIRECRAB_NETWORK_READY` | The VM has an IPv4 address and resolves names |
| `FIRECRAB_NETWORK_OFFLINE` | It has an address and an SSH server, but does not resolve names; the VM runs with a warning |
| `FIRECRAB_NETWORK_FAILED` | The start fails |

`OFFLINE` needs `/etc/firecrab/offline-ok`. The host writes or removes that file before each start.
Only VMs that a user or a stack created may use it, and only on networks without private DNS.
VMs of databases, services, queues, pools, image builds, clusters, and AI environments still fail without DNS.
The host decides this itself; creating the file inside a guest has no effect.
The guest must already have OpenSSH (`/usr/sbin/sshd`); its DNS check then takes only a few seconds.
An image without OpenSSH downloads it on its first boot. That boot makes up to 15 DNS tries and fails without DNS.

The image's app runs after the network result and is never PID 1.
Before starting services on each boot, Firecrab runs `systemd-tmpfiles` when available
to recreate directories declared by the image under `/run` and `/var/run`.
This restores paths such as MariaDB's `/run/mysqld` after tmpfs is cleared.
A failed runtime preparation reports `FIRECRAB_RUNTIME_FAILED tmpfiles` and does not start app services.

Inspect the running init from inside the guest:

```sh
readlink -f /proc/1/exe
tr '\0' ' ' < /proc/1/cmdline; echo
cat /etc/firecrab/init-system
```

`/sbin/init` alone does not prove which executable is running.

`/dev/shm` is a shared memory filesystem that every user can write to, also in images whose init does not mount one.

`rc.boot` writes the VM's address and name to `/etc/hosts` on each boot, on one line that ends with `# firecrab`.
It keeps the other lines. When the new file does not fit on the disk, the old file stays as it was.
The console welcome (fastfetch) appears only in an interactive login, and not when `FIRECRAB_SANDBOX` is set.

`/etc/firecrab/guest-files` holds `1` after a start by an API that knows these files.
Disks from the image catalog get this mark too, but they do not run `rc.boot`, so a start adds no line to their `/etc/hosts`.
The mark does not prove that every guest file of that start was written:
a start continues with only a warning when some of them do not fit on the disk.

## `firecrab shell` account

[`firecrab shell`](../guides/shell.md) prepares one account in a Debian or Ubuntu guest, as `root` over SSH.
A guest without `/etc/firecrab/guest-files` must be restarted first.

| Path | Purpose |
| --- | --- |
| `/var/lib/firecrab/shell-account` | Account name and the version of the finished preparation |
| `/etc/sudoers.d/firecrab-shell` | `sudo` without a password for that account |
| `~/.firecrab-job-*` | Process group of a command without a terminal, so that signals reach it |

It installs `bash`, `sudo`, `git` and `less` when they are missing.
It sets the set-user-ID bit of `sudo`, which an image import removes.
It also adds the VM's name to `/etc/hosts` when the name is not there.
In the prompt of the new account, the sandbox name replaces the host name.
The host name of the VM does not change.

## Orderly stop

A stop runs `/etc/firecrab/shutdown` in the guest over SSH.
Programs get `TERM`, then up to 3 seconds (5 with systemd) to end, then `KILL`.
The guest then writes its files to the disk, makes its filesystems read-only, and reboots, which ends Firecracker.
The guest gets 15 seconds for this, or 10 during a [host shutdown](../guides/operations.md#host-shutdown).

Firecrab ends the VM by force after that time, and also when the guest cannot answer:

- The VM is paused.
- The guest has no running SSH server.
- Its systemd is frozen.

Both files are written again at each start; changes to them are lost.

## Boot list

`/var/lib/firecrab/boots` holds the last 200 starts, oldest first:

```text
4f0c1c0e-6f0e-4d53-9a0e-0d6f6b1f7a52 clean
```

`clean` means that the shutdown before this start closed the root filesystem.
After `unclean`, files written shortly before can be empty or missing.
A program that copies files out of the guest should check every line after the last start it knows.
If that start is not in the list, treat the files as unsafe.
The list is replaced when it is damaged, and removed when the disk has no room for it.
It says nothing about data volumes.

## Environment

VM `env` is stored in `/etc/firecrab/vm.env` in plaintext.
For images with `services.d/app`, VM startup inserts this block after image exports and before `exec`:

```sh
# >>> firecrab vm env
. /etc/firecrab/vm.env
# <<< firecrab vm env
```

VM values override image values.
An empty map removes the source block.
A running VM environment update rewrites the file and restarts the app service.
Images without that service ignore runtime environment changes; check `hasGuestService` on the image record.

## Shell revisions

Selecting `shellIds` pins each shell's latest revision to the VM.
At start, the API injects those revisions into `/var/lib/firecrab/shells`.
A boot oneshot runs them after guest networking is ready.
Catalog Alpine uses OpenRC; Ubuntu/Rocky use systemd.
Prefer POSIX `/bin/sh` scripts.

## Metrics

The guest agent emits `FIRECRAB_USAGE` lines on the serial console.
Memory used is `MemTotal - MemAvailable`.
The API parses those samples and removes them from interactive terminals and console logs.
Without an agent, usage is null and startup still succeeds.
Stop/start refreshes the injected agent after an API upgrade.

## Console dimensions

The metrics service starts the static console resize helper and stops it on exit.
Its private vsock port is 47100; it accepts only the host CID and changes only ttyS0.
Connected browser viewers share the minimum reported rows and columns.
A complete host installation and a guest kernel with virtio-vsock support are required.
Stop/start injects the helper after an upgrade; unsupported guests keep a working serial console.
See [console resize](../development/console-resize.md) for protocol and validation.

## SSH

VM creation generates an operator ed25519 key pair under the VM's host-side `ssh/` directory.
At start, the public key is injected into `/root/.ssh/authorized_keys` and per-VM host keys into `/etc/ssh/`.
The same public key in `/etc/firecrab/ssh/authorized_keys` permits logins as any other guest user.
sshd can refuse an account whose password field in `/etc/shadow` starts with `!`; use `*` for a user without a password.
`sftp` and `scp` work without extra options.
The dashboard downloads the private key and displays the guest host-key fingerprint.
Check that fingerprint before connecting.
See the [dashboard SSH procedure](../guides/dashboard.md#console-and-ssh) and [API endpoints](api.md#vm-endpoints).

Missing `sshd` can reflect incomplete first-boot package installation.
Keep the guest console log and distinguish network readiness from SSH readiness.

## Related

- [OCI import pipeline](oci-import.md)
- [API VM fields](api.md#vm-fields)
- [Storage paths](../guides/storage.md#installed-microvm-state)
