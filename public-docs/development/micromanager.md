# microManager development

Build the CLI on the host and the Linux API/helper inside managed Debian.
Run commands from the checkout root with the pinned Rust toolchain.
The managed Debian examples below describe the primary checkout on macOS and Windows.
Linked worktrees select [independent development instances](worktree-dev.md): a separate VM on macOS and a private Docker runtime on Windows.
Linux `service dev` also uses a private Docker runtime, including from the primary checkout.
See [Contributing](../../CONTRIBUTING.md#run-from-source) for manual native Linux development.

## macOS

```sh
cargo build -p firecrab-cli --locked
scripts/build-micromanager-macos.sh target/debug/firecrab-micromanager-macos
./target/debug/firecrab service dev
./target/debug/firecrab service debug --logs --tail 100
curl -fsS http://127.0.0.1:5523/api/host
```

The helper build script applies the Virtualization entitlement and ad-hoc signature.
The checkout CLI finds its signed sibling helper.
`FIRECRAB_MICROMANAGER_HELPER` can select another helper explicitly.

To replace installed CLI/helper binaries, use `./target/debug/firecrab service reinstall`.
This reprovisions the OS and preserves managed data.
See [macOS setup](../getting-started/macos.md) for host requirements.

## Windows

Run in PowerShell:

```powershell
cargo build -p firecrab-cli --locked
.\target\debug\firecrab.exe service dev
.\target\debug\firecrab.exe service debug --logs --tail 100
Invoke-RestMethod http://127.0.0.1:5523/api/host
```

The CLI uses `tar.exe` and `wsl.exe` to transfer the snapshot and build script.
It normalizes CRLF shell scripts and builds for the Debian architecture.
Continue using the checkout executable to test CLI edits.
Windows `service reinstall` does not copy it into the user's installed binary path.
See [Windows setup and release limits](../getting-started/windows.md).

## Build and deploy

In the primary macOS or Windows checkout, `service dev` installs microManager if missing, then starts its resident service.
It uploads a source snapshot, installs compiler prerequisites on the first run, and builds `firecrab-api` and `firecrab-helper` with `--locked`.
Sources and compiler caches persist under `/var/lib/firecrab/dev`.
Local configuration, `.env` files, nested checkouts, and build output are excluded.

After a successful build, deployment switches the two systemd executable overrides and checks guest and host API readiness.
Use the printed API URL with `firecrab --api URL vm list`.
A build failure leaves services running; an ordinary deployment failure restores previous executables.
Ctrl+C or a lost development-command connection cancels that command's guest build
and compiler descendants. Cleanup releases its deployment lock before another build
can proceed. Cancelling compilation preserves the running API/helper. Cancelling
activation restores the previous executables. Compiler caches remain available for
the next build. Do not delete `deploy.lock` to bypass a running deployment.
Before uploading, starting, or deploying, macOS checks the guest's writable OS/data mounts and critical OS executables.
The shared macOS/WSL deployment script repeats these checks after compilation and before reporting success.
An HTTP response from `/api/host` alone does not establish that the guest filesystem is healthy.
If the filesystem becomes unhealthy, deployment stops and preserves its archive and rollback files for recovery.
Inspect `service debug --logs`, then run `service repair` before retrying.
`service dev stop` skips the filesystem health check so services can still be stopped.
Run `service dev` again after each edit; it does not watch files.
Guest service restarts interrupt API/helper requests, so stop workloads before changing their runtime.

| Command or option | Effect |
| --- | --- |
| `service dev --source PATH` | Select another checkout |
| `service dev --release` | Optimize the source build |
| `service dev --yes` | Skip pending-download confirmation |
| `service dev start` / `stop` / `restart` | Control guest API and helper without rebuilding |
| `service dev clean` | Restore installed release services and remove development files, including legacy UI state |
| `service dev --restore` | Remove development overrides and restart installed release binaries |
| `service shell` | Open a root shell in managed Debian |

`dev start`, `dev restart`, and `dev clean` require a running management VM.
`start`, `stop`, and `restart` preserve deployed binaries and overrides.
`dev clean` and `--restore` stop workload MicroVM units before restoring installed services.
They wait for the old Firecracker processes to release their TAP devices and disks.
The installed API may be older than the development runtime and unable to adopt those VMs.
A failure to list or stop the units cancels restoration and preserves development files.
VM disks and application data remain available for the next start.
After `dev clean`, `dev start` uses the installed release; `service dev` builds and deploys sources again.
Development subcommands cannot be combined with build/restore options.
`service start`, `stop`, and `restart` keep their primary management VM scope, including when run from a linked worktree.
`service repair` also keeps its primary scope. Use `service dev` controls for the selected development environment.
`service restart` stops the VM, starts it again, and waits for the local API.
Stopping or restarting the management VM also stops its guest services and workload MicroVMs.
`--restore` needs no checkout and cannot be combined with `--source`, `--release` or `--yes`.
Overrides persist across `service stop` and `start` until restored.
`service start` resumes selected binaries; it does not build edited sources.

## macOS disk I/O

The signed helper attaches writable Linux disks with host caching enabled and full synchronization for guest flush requests.
This applies to provisioning, normal boots, and offline OS repair.
It follows the filesystem corruption workaround adopted by [Lima](https://github.com/lima-vm/lima/pull/2026) and [UTM](https://github.com/utmapp/UTM/pull/5919).
Matching symptoms do not establish that every guest I/O error has the same cause.
After updating the helper, stop and start the management VM to apply the attachment policy.
Repair an already damaged OS filesystem before resuming development.

Run the deployment transaction regression tests without a VM:

```sh
python3 scripts/test-micromanager-dev.py
```

On a healthy installed macOS VM, verify that read-only OS, data, and executable mounts reject both start and build operations:

```sh
python3 scripts/ci-qa-macos-dev.py --cli ./target/debug/firecrab
```

The QA script injects failures in private mount namespaces.
It requires the host mounts, API response, and running service PIDs to remain unchanged.

## Related

- [Architecture](../reference/architecture.md)
- [CI and runtime E2E](ci.md)
- [Repair QA](macos-repair.md)
- [Worktree development instances](worktree-dev.md)
