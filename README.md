<p align="center">
  <a href="https://firecrab.dev/en/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>A little Linux inside your computer</strong><br>
  Pick a Linux and it starts. Break it, delete it, make another. Your computer stays as it is.
</p>

<p align="center">
  <a href="https://github.com/SteelCrab/firecrab/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/SteelCrab/firecrab?color=e5432d"></a>
  <img alt="Platform" src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-22211d">
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
  <a href="https://codecov.io/gh/SteelCrab/firecrab"><img alt="Codecov" src="https://codecov.io/gh/SteelCrab/firecrab/branch/main/graph/badge.svg"></a>
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.ko.md">한국어</a> ·
  <a href="README.ja.md">日本語</a> ·
  <a href="README.zh.md">简体中文</a> ·
  <a href="README.zh-Hant.md">繁體中文</a> ·
  <a href="README.es.md">Español</a> ·
  <a href="README.fr.md">Français</a> ·
  <a href="README.de.md">Deutsch</a> ·
  <a href="README.it.md">Italiano</a><br>
  <a href="README.pt-BR.md">Português</a> ·
  <a href="README.ru.md">Русский</a> ·
  <a href="README.pl.md">Polski</a> ·
  <a href="README.tr.md">Türkçe</a> ·
  <a href="README.ar.md">العربية</a> ·
  <a href="README.hi.md">हिन्दी</a> ·
  <a href="README.id.md">Bahasa Indonesia</a> ·
  <a href="README.vi.md">Tiếng Việt</a> ·
  <a href="README.th.md">ไทย</a>
</p>

<p align="center">
  <a href="https://firecrab.dev/en/"><img src="assets/readme/firecrab.en.gif" width="880" alt="Pick a Linux, open its terminal, start its apps and containers, and give work to an AI agent in the sandbox"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/en/">Website</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">Download</a> ·
  <a href="https://firecrab.dev/en/docs/">Documentation</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

## What it does

- **Just pick.** Name, CPU and memory are set for you. Type a few letters and Firecrab finds the images that fit, with their icons.
- **A real Linux.** A sandbox is a small computer with its own kernel. When one breaks, the others go on.
- **Change it later.** Edit the name, CPU, memory, disk, networks and ports of a sandbox, and give it an icon.
- **The same on Mac, Windows and Linux.** One app, one set of commands, the same Linux. The apps for Windows and Linux are still a preview.
- **Linux apps in ordinary windows.** Click an app in the sandbox and it opens as a window on your screen.
- **Terminals inside the app.** Open a sandbox in a tab. You need no other terminal app.
- **Containers start with a click.** Images from Docker Hub work as they are. Open them at a localhost address.
- **AI works inside the sandbox.** Sign in to Codex, Claude, Cursor, GitHub Copilot and other providers, and choose a model in the chat. You and the agent can use the sandbox at the same time. You decide what the agent may do.
- **SSH keys.** Make keys in the app to [connect to a sandbox](public-docs/guides/ssh-keys.md), and from a sandbox to GitHub.
- **Updates in the app.** Firecrab shows a new version and installs it when you choose Update. A short film shows each new feature.
- **Your files stay outside.** A sandbox cannot see your photos, documents or passwords. Delete it, and they are still there.
- **Window, terminal, browser.** See the same sandboxes where it suits you. On a server over SSH, use the terminal screen.
- **See how it fits together.** Moving pictures in the app show how networks and storage connect.

The app also has schedules, networks, volumes and a short how-to film for every command. It speaks 18 languages.

## Download

| Computer | What it needs | File |
| --- | --- | --- |
| **Mac** | Apple M3 or later, macOS 15 or later | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux (preview)** | x86_64 or arm64 with `/dev/kvm`. Debian 12, Ubuntu 24.04, Fedora 40 or later | [`.deb` or `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows (preview)** | Intel or AMD (x64), WSL2, hardware virtualization | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

The app checks your computer when it starts for the first time. Check the file you downloaded against [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS).

> [!NOTE]
> Apple has not checked this build, so macOS blocks the first start. Try to open Firecrab once. Then go to **System Settings** > **Privacy & Security** and choose **Open Anyway**.

## Your first sandbox

A sandbox is a small Linux computer that runs on yours.

1. Open **Firecrab** and choose **Start setup**.
2. Choose <kbd>+</kbd> beside **Sandboxes** and pick a Linux.
3. Choose **Create and start**.
4. Choose **Open a terminal**. You are in Linux.

[Get started](https://firecrab.dev/en/docs/start) shows each step, also for Linux apps, containers and AI.

## From the terminal

On a Mac, one command opens an Ubuntu shell. The first time, it makes the sandbox for you.

```sh
firecrab shell
```

Words after `--` run as one command in the sandbox:

```sh
firecrab shell -- uname -a
```

See the [shell guide](public-docs/guides/shell.md) and [all commands](public-docs/reference/cli.md).

## On a Linux server

The command and the service work without the app. They are not a preview. The server needs systemd and `/dev/kvm`. Run the installer as your normal user, without `sudo`.

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

Then open the dashboard at `http://127.0.0.1:5523/`. It creates microVMs, networks and images, and [deploys container images as services](public-docs/guides/microservices.md). `sudo firecrab update --apply` installs a new version.

More: [installation](public-docs/getting-started/installation.md), [dashboard](public-docs/guides/dashboard.md), [operations](public-docs/guides/operations.md), [REST API](public-docs/reference/api.md).

## How it works

Every sandbox is a [Firecracker](https://firecracker-microvm.github.io/) microVM with its own kernel and its own disk. On Linux, Firecrab uses KVM directly. On macOS and Windows, it looks after a small Debian and starts the sandboxes inside it.

![Linux runs Firecrab directly. macOS and Windows run it in a managed Debian.](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>Logos: Linux, Apple and Debian from simple-icons (CC0). The gear icon is from Lucide (ISC). All logos and trademarks belong to their owners.</sub>

The [architecture guide](public-docs/reference/architecture.md) has the details.

## Known limits

- The apps for Linux and Windows are still a preview. We have not tested the Windows app and the Linux window on physical computers for this release.
- Your computer and a sandbox cannot share a folder yet.
- Firecrab opens Linux apps in their own windows. Apps that require X11 cannot open.
- For some AI providers the agent cannot run in Alpine: Antigravity, Cursor and Kimi.
- Some AI agents read files or run commands without asking. The permissions in the app mark what they do.
- `firecrab shell` works on macOS only and makes Ubuntu sandboxes only.

[All known limits](https://firecrab.dev/en/docs/known-limits)

## Documentation

| | |
| --- | --- |
| [Get started](https://firecrab.dev/en/docs/start) | From the install to your first terminal |
| [Commands](https://firecrab.dev/en/docs/commands) | The commands you use most, with their films |
| [Inside a sandbox](https://firecrab.dev/en/docs/sandbox) | Sandboxes, kernels, networks and storage |
| [AI and its limits](https://firecrab.dev/en/docs/ai) | What an agent may do in a sandbox |
| [Server and API guides](public-docs/README.md) | Installation, operations, troubleshooting |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | Questions about the source code |

## Contributing

Bug reports, documents and code are all welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to run Firecrab from source and how to test a change.

Firecrab is free and open source, under the [Apache License 2.0](LICENSE).
