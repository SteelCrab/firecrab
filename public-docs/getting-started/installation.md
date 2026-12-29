# Installation

Choose the installation that matches your task.

| Task | Install |
| --- | --- |
| Open local sandboxes in a window | [Firecrab Desktop](desktop.md) |
| Run VMs on Linux | [Full Linux host](#linux-host) |
| Run VMs on Apple silicon macOS | [CLI](#linux-and-macos), then [microManager](macos.md) |
| Run VMs on Windows | [CLI](#windows), then [microManager](windows.md) |
| Manage a remote host | [CLI only](#cli-only-installation) |

## Linux host

Use Linux with systemd, hardware virtualization, and `/dev/kvm`.
The installer supports `apt-get`, `dnf`, `zypper`, `pacman`, and `apk`.
Network access and a user with `sudo` access are required.

Run as your normal user; the installer requests privilege when needed.

```sh
curl -fsSL https://github.com/SteelCrab/firecrab/releases/latest/download/install.sh | bash
```

From a checkout, `./install.sh --check` checks readiness without changing the host.
The installer selects `x86_64` or `aarch64` and glibc (`gnu`) or `musl` automatically.

Check the result.

```sh
systemctl status firecrab-helper firecrab-api
firecrab doctor
curl -fsS http://127.0.0.1:5523/api/host
```

A new host has no network or guest image.
Create a [network](../guides/networking.md), then install an [image](../guides/images.md) or [import OCI](../guides/oci.md).

For direct remote API access, configure [mutual TLS](../guides/mtls.md).
The default loopback API also remains accessible through an SSH forward.

## Build the Linux host from source

From a Linux checkout with the pinned Rust toolchain, Python 3 and `musl-tools`,
build the server and the terminal and browser interfaces.
The UI build runs `firecrab-desktop/packaging/screen.sh` and sets `FC_SCREEN_DIR`
to include the static guest tools for AI screens on both architectures.

```sh
rustup target add aarch64-unknown-linux-musl x86_64-unknown-linux-musl
cargo build --release --locked -p firecrab-api -p firecrab-helper -p firecrab-cli
./scripts/build-host-ui.sh
./scripts/build-ingress.sh target/release
./scripts/build-guest-console.sh target/release
./install.sh --bin-dir target/release
```

## On a server without a screen

The Linux host bundle includes the terminal and browser interfaces.
If `firecrab-ui` is missing after an upgrade from 0.5.3, run the `firecrab service install` command shown by `firecrab status`. Keep the `PREFIX` setting if shown.
The installer preserves the window package at `/usr/bin/firecrab-ui`.
If you install that package later, the host launcher uses it automatically.

Connect over SSH and run `firecrab-ui` for the terminal interface.
For a browser, start the app on the server in that SSH session.

```sh
firecrab-ui --web --no-open --port 7777
```

In a second terminal on your computer, connect as the same server user.

```sh
ssh -L 7777:127.0.0.1:7777 server
```

Keep both sessions open. Open the private URL printed by the app in your local browser.
Keep the same port at both ends because the app checks the address and port.
Close the sessions when you finish. Do not share the URL.

## CLI-only installation

The standalone CLI manages a remote API from Linux, macOS, or Windows.
Its installers need no root access or Rust toolchain.
Download and verify the installer before running it.

### Linux and macOS

Supports Linux x86_64/ARM64 and Apple silicon macOS.

```sh
curl -fLO https://github.com/SteelCrab/firecrab/releases/latest/download/install-cli.sh
curl -fLO https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS
grep ' install-cli.sh$' SHA256SUMS > install-cli.sh.sha256
if command -v sha256sum >/dev/null; then
  sha256sum -c install-cli.sh.sha256
else
  shasum -a 256 -c install-cli.sh.sha256
fi
sh install-cli.sh
```

The default destination is `~/.local/bin`.
Follow the printed `PATH` instruction if needed.
Use a directory controlled by your user.

```sh
sh install-cli.sh --version v0.1.3 --install-dir "$HOME/bin"
sh install-cli.sh --uninstall
```

Uninstall keeps host profiles; add `--purge` to delete `~/.firecrab/config.toml`.
On macOS, remove the managed service before removing the CLI.

### Windows

```powershell
Invoke-WebRequest https://github.com/SteelCrab/firecrab/releases/latest/download/install-cli.ps1 -OutFile install-cli.ps1
Invoke-WebRequest https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS -OutFile SHA256SUMS
$expected = ((Get-Content SHA256SUMS | Where-Object { $_ -match ' install-cli\.ps1$' }) -split '\s+')[0]
if ((Get-FileHash install-cli.ps1 -Algorithm SHA256).Hash -ne $expected) { throw 'installer checksum mismatch' }
& ./install-cli.ps1
```

The installer selects x86_64 or ARM64 and adds `%LOCALAPPDATA%\Programs\firecrab\bin` to the user `PATH`.
Open a new terminal after installation.
Pass `-Version TAG` to pin the client archive.

After installing the CLI, set a [host profile](../reference/cli.md#host-profiles) or install the local [macOS](macos.md) / [Windows](windows.md) service.

## Linux installer options

| Option | Effect |
| --- | --- |
| `--check` / `--doctor` | Readiness check / runtime diagnostics |
| `--version TAG` | Pin the release |
| `--libc gnu` / `--libc musl` | Override libc detection |
| `--no-deps` | Skip system packages |
| `--with-pipe` | Also install the verified cloudflared connector; the ingress engine is included in the host bundle. Configure [Pipe routes](../guides/pipe.md) separately |
| `--bin-dir DIR` | Install locally built binaries |
| `--uninstall` | Remove services and binaries; retain data |
| `--uninstall --purge` | Also delete the configured data directory |

For the CLI installer, pass `--version TAG` or `-Version TAG` to select the archive version.
Changing only the installer download URL does not pin that archive.

## Default Linux paths

| Path | Content |
| --- | --- |
| `/usr/local/lib/firecrab/` | Service binaries |
| `/usr/local/bin/firecrab-ui` | Terminal and browser launcher when the window package is absent |
| `/var/lib/firecrab/data/` | Database and default VM artifacts |
| `/var/lib/firecrab/images/` | Kernels and root filesystems |
| `/etc/firecrab/api.env` | API settings |
| `/run/firecrab/net-helper.sock` | Helper socket |

Override paths with `PREFIX`, `DATADIR`, `CONFDIR`, and `UNITDIR`.

```sh
DATADIR=/srv/firecrab PREFIX=/opt ./install.sh
```

## Related

- [Firecrab app](desktop.md)
- [Operations: upgrades and removal](../guides/operations.md)
- [Build from a checkout](../../CONTRIBUTING.md#run-from-source)
- [Troubleshooting](../guides/troubleshooting.md)
