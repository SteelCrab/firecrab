# Firecrab Desktop

Firecrab Desktop manages local Linux sandboxes from a window, a terminal or a
browser. All three interfaces share the same session, command catalog, guest
operations and translations. The installed `firecrab` command talks to the service.
On first start, choose **Start setup** to install the command and service.
For installation and first use, see [Firecrab Desktop](../public-docs/getting-started/desktop.md).

## Run with sample data

Use the repository's Rust toolchain. The desktop app and the guest screen tool
each have their own Cargo workspace and lockfile. Run these commands from
`firecrab-desktop/`. Choose one interface at a time.

```sh
cargo run --locked --bin firecrab-desktop -- --mock
cargo run --locked --bin firecrab-ui -- --mock
cargo run --locked --bin firecrab-ui -- --mock --web
```

The **Sample** label identifies fictional sandboxes. Opening a sample terminal
can open a real terminal window with a simulated shell. Omit `--mock` to work
with real sandboxes. Set `FIRECRAB_CLI` to use a specific command.
Use `--no-default-features --bin firecrab-ui` for a build without the window.

The window uses the included [podbag-ui](podbag-ui/) crate. On Linux, install `libgtk-3-dev` and
`libayatana-appindicator3-dev` on Ubuntu to build with `--features linux-tray`.
The Linux packages enable this feature. The window has every action in the tray.
With a visible tray, closing the window leaves the app there. Without a tray,
the app exits and asks first if work is unfinished.

## Screen tool

The app sends a static Linux executable to the sandbox when a screen is needed.
The two processors are independent of the computer running the app.
Keep the `rust-lld` linker settings in `fc-screen/.cargo/config.toml`.

```sh
rustup target add aarch64-unknown-linux-musl x86_64-unknown-linux-musl
packaging/screen.sh guest-tools
export FC_SCREEN_DIR="$PWD/guest-tools"
python3 packaging/screen.py "$FC_SCREEN_DIR"
```

Debug builds can omit this folder when working on other features. A release
build needs both files. On Windows, use the `desktop-guest-tools` artifact from the
Desktop workflow and set `FC_SCREEN_DIR` to the extracted directory.
Keep `SHA256SUMS` next to the two files.

## Test a change

```sh
cargo fmt -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --no-default-features --bin firecrab-ui -- -D warnings
cargo test --locked --workspace
node --test tests/web/input.cjs
(cd fc-screen && cargo test --locked)
```

On Linux, add `--features linux-tray` to the first Clippy command and the app
tests. The browser tests use Node 22. Window tests draw offscreen. Mock tests
use sample data or a stand-in for the command. Run the helper tests on Linux.
The CI job also runs the Arm tests with QEMU.

## Build a package

Use Python 3.11 or later on the target system. Prepare the screen folder first.
Run `python3 packaging/build.py` (on Windows, `python packaging/build.py`).
It verifies the screen checksums, checks runtime licenses for the selected
features and builds both release programs. Keep the same Cargo target directory
for the next step. The packages leave the CLI and service to first setup.

| Target | Command | Tools |
| --- | --- | --- |
| Apple silicon | `python3 packaging/dmg.py dist` | Xcode command line tools |
| Debian 12 amd64 or arm64 | `packaging/linux.sh dist` | dpkg-deb, rpmbuild, GTK and AppIndicator |
| Windows x64 | `./packaging/build-msi.ps1 -Out dist` | PowerShell 7, .NET SDK, WiX 6.0.2 |

CI builds both Linux packages on Debian 12 for glibc 2.36 or later.
The Windows build links the MSVC runtime into both programs.
Keep the target flags in `.cargo/config.toml` when building an installer.

Use `packaging/check-dmg.sh dist/firecrab-desktop-aarch64-macos.dmg` to mount
the disk image read-only and check the signature, links, versions and notices.
Only run the Linux and Windows install tests in disposable test environments.

The disk image uses an ad-hoc app signature by default. On a release tag,
Developer ID signing and notarization use the repository secrets
`MACOS_CERTIFICATE_P12` (base64), `MACOS_CERTIFICATE_PASSWORD`, `APPLE_ID`,
`APPLE_TEAM_ID` and `APPLE_APP_PASSWORD`. Fork checks need no signing secrets.

## Licenses and artwork

Each package includes `LICENSE` and `THIRD_PARTY_NOTICES` for the desktop
and a second pair under `fc-screen/`. The package script uses
[`release_compliance.py`](../scripts/release_compliance.py) and target-filtered
Cargo metadata. It checks the same features it builds.
Both programs use the Rust standard library. The static guest tool also
includes musl. Keep [the Rust notice](packaging/rust-std.txt) and
[the musl copyright](packaging/musl.txt) with their notices. See
[assets.txt](packaging/assets.txt) for the Simple Icons marks (CC0 1.0),
the provider marks from LobeHub (MIT) and the two fonts used to render
lettering on the sample screen. The marks belong to their owners. The
interface reads fonts from the operating system.
