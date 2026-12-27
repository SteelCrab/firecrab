<p align="center">
  <a href="https://firecrab.dev/zh-Hans/"><img src="firecrab-desktop/assets/icon.png" width="112" alt="Firecrab"></a>
</p>

<h1 align="center">Firecrab</h1>

<p align="center">
  <strong>在你的电脑上运行一个小型 Linux 环境</strong><br>
  选好 Linux，它就会自动启动。出了问题，删掉再建一个就行。你的电脑还是原来的样子。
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
  <a href="README.zh.md">中文</a> ·
  <a href="README.id.md">Bahasa Indonesia</a>
</p>

<p align="center">
  <a href="https://firecrab.dev/zh-Hans/"><img src="assets/readme/firecrab.en.gif" width="880" alt="短片：选择 Linux，打开终端，启动应用和容器，再把任务交给沙盒里的 AI"></a>
</p>

<p align="center">
  <a href="https://firecrab.dev/zh-Hans/">网站</a> ·
  <a href="https://github.com/SteelCrab/firecrab/releases/latest">下载</a> ·
  <a href="https://firecrab.dev/zh-Hans/docs/">文档</a> ·
  <a href="CHANGELOG.md">更新日志</a>
</p>

## 能做什么

- **选好就能用**：名称、CPU 和内存都已设好。输入几个字，Firecrab 就会列出匹配的镜像和图标。
- **真正的 Linux**：沙盒是一台有独立内核的小电脑。一个沙盒出了问题，其他沙盒照常运行。
- **在 Mac、Windows 和 Linux 上用法相同**：同一个应用，同一套命令，运行同样的 Linux。Windows 版和 Linux 版仍处于预览阶段。
- **Linux 应用也有自己的窗口**：点击沙盒里的应用，它就会在你的屏幕上打开一个窗口。
- **一键启动容器**：直接使用 Docker Hub 的镜像。容器启动后，通过 localhost 地址就能打开。
- **AI 在沙盒里工作**：把任务交给 Codex 或 Claude。你来决定哪些操作可以直接执行。其他操作都会先征求你的同意。
- **你的文件留在外面**：沙盒看不到你的照片、文档和密码。删除沙盒后，它们也都还在。
- **窗口、终端、浏览器**：在哪个界面都能看到同一组沙盒。通过 SSH 连接服务器时，可以用终端界面。
- **看懂它们怎么连接**：应用里的动画展示网络和存储空间如何连接。

应用还提供定时任务、网络和数据卷，每条命令都有简短的演示动画。界面支持 18 种语言。

## 下载

| 电脑 | 要求 | 文件 |
| --- | --- | --- |
| **Mac** | Apple M3 或更新的芯片，macOS 15 或更高版本 | [`.dmg`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-aarch64-macos.dmg) |
| **Linux（预览）** | x86_64 或 arm64，`/dev/kvm`。Debian 12、Ubuntu 24.04、Fedora 40 或更高版本 | [`.deb` 或 `.rpm`](https://github.com/SteelCrab/firecrab/releases/latest) |
| **Windows（预览）** | Intel 或 AMD（x64），WSL2，硬件虚拟化 | [`.msi`](https://github.com/SteelCrab/firecrab/releases/latest/download/firecrab-desktop-x86_64-windows.msi) |

首次启动时，应用会检查你的电脑是否满足要求。请用 [`SHA256SUMS`](https://github.com/SteelCrab/firecrab/releases/latest/download/SHA256SUMS) 校验下载的文件。

> [!NOTE]
> 这个应用还没有经过 Apple 检查，所以 macOS 会阻止首次打开。先尝试打开一次 Firecrab，然后前往**系统设置** > **隐私与安全**，点击**仍要打开**。

## 第一个沙盒

沙盒是在你的电脑里运行的一台小型 Linux 电脑。

1. 打开 **Firecrab**，点击**开始设置**。
2. 点击**沙盒**旁边的 <kbd>+</kbd>，选择一个 Linux。
3. 点击**创建并启动**。
4. 点击**打开终端**，就进入 Linux 了。

[入门引导](https://firecrab.dev/zh-Hans/docs/start)介绍了每个步骤。文档里还有 Linux 应用、容器和 AI 的用法。

## 在终端里使用

在 Mac 上，一条命令就能打开 Ubuntu shell。第一次运行时，它会为你创建沙盒。

```sh
firecrab shell
```

`--` 后面的命令会在沙盒里执行一次：

```sh
firecrab shell -- uname -a
```

另请参阅 [shell 指南](public-docs/guides/shell.md)和[全部命令](public-docs/reference/cli.md)。

## 在 Linux 服务器上使用

不装应用也可以只使用命令行和服务。这部分不是预览版。服务器需要 systemd 和 `/dev/kvm`。请以普通用户身份运行安装程序，不要加 `sudo`。

```sh
curl -fsSL https://firecrab.dev/install.sh | bash
```

安装后，在 `http://127.0.0.1:5523/` 打开仪表盘。你可以创建 microVM、网络和镜像，也可以[把容器镜像部署为服务](public-docs/guides/microservices.md)。运行 `sudo firecrab update --apply` 即可安装新版本。

更多内容：[安装](public-docs/getting-started/installation.md)、[仪表盘](public-docs/guides/dashboard.md)、[运维](public-docs/guides/operations.md)、[REST API](public-docs/reference/api.md)。

## 工作原理

每个沙盒都是一台 [Firecracker](https://firecracker-microvm.github.io/) microVM，有独立的内核和磁盘。在 Linux 上，Firecrab 直接使用 KVM。在 macOS 和 Windows 上，Firecrab 会管理一个小型 Debian，并在其中启动沙盒。

![Linux 直接运行 Firecrab，macOS 和 Windows 在受管理的 Debian 中运行](assets/architecture/firecrab-runs-anywhere.en.svg)

<sub>徽标：Linux、Apple 和 Debian 来自 simple-icons（CC0），齿轮图标来自 Lucide（ISC）。所有徽标和商标归各自所有者所有。</sub>

详细说明见[架构文档](public-docs/reference/architecture.md)。

## 已知限制

- Linux 版和 Windows 版应用仍处于预览阶段。这个版本的 Windows 应用和 Linux 窗口还没有在实体电脑上测试过。
- 你的电脑和沙盒之间还不能共享文件夹。
- 需要 X11 的 Linux 程序无法打开。Linux 应用的窗口里也还不能使用中文、日文、韩文等输入法。
- `firecrab shell` 只能在 macOS 上使用，并且只能创建 Ubuntu 沙盒。

[查看全部已知限制](https://firecrab.dev/zh-Hans/docs/known-limits)

## 文档

| | |
| --- | --- |
| [入门引导](https://firecrab.dev/zh-Hans/docs/start) | 从安装到打开第一个终端 |
| [命令](https://firecrab.dev/zh-Hans/docs/commands) | 常用命令及演示动画 |
| [沙盒内部结构](https://firecrab.dev/zh-Hans/docs/sandbox) | 沙盒、内核、网络和存储 |
| [AI 的权限范围](https://firecrab.dev/zh-Hans/docs/ai) | AI 在沙盒里可以做什么 |
| [服务器和 API 指南](public-docs/README.md) | 安装、运维和故障排查（英文） |
| [DeepWiki](https://deepwiki.com/SteelCrab/firecrab) | 关于源代码的问题 |

## 参与贡献

欢迎报告问题、改进文档或提交代码。如何从源代码运行和测试，请看 [CONTRIBUTING.md](CONTRIBUTING.md)。

Firecrab 是免费的开源软件，采用 [Apache License 2.0](LICENSE) 许可证。
