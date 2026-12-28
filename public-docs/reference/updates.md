# Updates

```sh
firecrab update --check
firecrab update --check --json
firecrab update --check --app --json
firecrab update --apply --app --json
```

With no flag, `update` checks for a stable release without installing it.
A successful check exits `0` even when nothing is newer. A failure exits `1`
and reports an `error`. The JSON report includes `current`, `latest`,
`updateAvailable`, `releaseUrl`, `notes`, the three `versions` (service,
command and app), `sizes` by filename and `total` bytes. The oldest installed
part determines `current`. Add `--app` to request verified feature descriptions
and animations when a new release is available. `firecrab-desktop --news`
prints the built-in history as JSON.

`--apply` installs the service and the command. Add `--app` as a normal user
to include the desktop app. The app closes and reopens. Finish terminal and
AI work first. The [Update page](../getting-started/desktop.md#updates)
can wait for this work to finish. With `--apply --json`, each line is an event
with `event`, `step`, `bytes`, `total` and `error`. Steps are `fetch`, `check`,
`service` and `app`. The final event is `end` or `failure`.

## Linux updates

On a server, use `sudo firecrab update --apply`. Apply stages a SHA-256-verified host bundle under `$DATADIR/updates/<uuid>`.
`--apply` displays each stage with a gauge and overall percent.
The helper rechecks it and replaces binaries/dashboard in the installed layout.
To update the systemd unit files, rerun the installer. See [Operations](../guides/operations.md#upgrade).

| Variable | Default |
| --- | --- |
| `FIRECRAB_RELEASE_REPO` | `SteelCrab/firecrab` |
| `FIRECRAB_RELEASE_API` | GitHub latest-release endpoint |
| `FIRECRAB_RELEASE_BASE` | GitHub release asset root |
| `FIRECRAB_LIBC` | Build target (`gnu` or `musl`) |

## macOS and Windows

The same flags target the running managed guest.
The command verifies the release installer and upgrades the API, CLI, helper, dashboard and systemd units together.
An active development build blocks the update.
The update removes development overrides.
If installation fails, it restores the previous development settings and keeps VM data.

The installed native command and its Mac helper update together.
Update custom command installations separately.
See [macOS](../getting-started/macos.md#service-commands) and [Windows](../getting-started/windows.md#known-limitation).
